use super::*;

pub(super) async fn api_workspace_symbols(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let root_raw = q.get("root").map(|s| s.trim()).unwrap_or("");
    let query_raw = q.get("q").map(|s| s.trim()).unwrap_or("").to_string();
    let query = minus_memory::normalize_tr_lower(&query_raw);
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(20)
        .clamp(1, 60);
    let base = if root_raw.is_empty() {
        state.paths.root.clone()
    } else {
        PathBuf::from(root_raw)
    };
    if is_protected_windows_path(&base)
        || has_symlink_component(&base, Some(&state.paths.root))
        || !base.exists()
    {
        return Json(json!({ "ok": true, "symbols": [] }));
    }

    let symbols = tokio::task::spawn_blocking(move || {
        let all = match minus_tools::symbols::list_all_symbols(&base) {
            Ok(list) => list,
            Err(_) => return Vec::new(),
        };

        let mut ranked: Vec<(u8, minus_tools::symbols::Symbol, String)> = Vec::new();
        for sym in all {
            if is_protected_windows_path(&sym.file) || is_sensitive_filename(&sym.file) {
                continue;
            }
            let rel = sym
                .file
                .strip_prefix(&base)
                .unwrap_or(&sym.file)
                .to_string_lossy()
                .replace('\\', "/");
            if query.is_empty() {
                ranked.push((0, sym, rel));
                continue;
            }
            let name_lower = minus_memory::normalize_tr_lower(&sym.name);
            let rel_lower = minus_memory::normalize_tr_lower(&rel);
            let tier = if name_lower == query {
                0
            } else if name_lower.starts_with(&query) {
                1
            } else if name_lower.contains(&query) {
                2
            } else if rel_lower.contains(&query) {
                3
            } else {
                continue;
            };
            ranked.push((tier, sym, rel));
        }

        if !query.is_empty() {
            ranked.sort_by(|(ta, a, _), (tb, b, _)| {
                ta.cmp(tb)
                    .then_with(|| a.name.len().cmp(&b.name.len()))
                    .then_with(|| a.file.cmp(&b.file))
                    .then_with(|| a.line.cmp(&b.line))
            });
        }

        ranked
            .into_iter()
            .take(limit)
            .map(|(_, s, rel)| {
                json!({
                    "name": s.name,
                    "kind": s.kind.as_str(),
                    "rel": rel,
                    "path": s.file.display().to_string(),
                    "line": s.line,
                    "preview": truncate_utf8_chars(&s.signature, 90)
                })
            })
            .collect::<Vec<Value>>()
    })
    .await
    .unwrap_or_default();

    Json(json!({ "ok": true, "symbols": symbols }))
}

pub(super) async fn api_workspace_symbol_body(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let raw_path = q.get("path").map(|s| s.trim()).unwrap_or("");
    let line = q
        .get("line")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let span = q
        .get("lines")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(45)
        .clamp(10, 120);
    if raw_path.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "path gerekli" })),
        )
            .into_response();
    }
    let raw_pb = PathBuf::from(raw_path);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        state.paths.root.join(raw_pb)
    };
    if is_protected_windows_path(&pb)
        || is_sensitive_filename(&pb)
        || has_symlink_component(&pb, Some(&state.paths.root))
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" })),
        )
            .into_response();
    }
    const MAX_SYMBOL_FILE_BYTES: u64 = 16 * 1024 * 1024;
    match tokio::fs::symlink_metadata(&pb).await {
        Ok(meta) if meta.file_type().is_symlink() => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Sembolik bağ (symlink) okunamaz" })),
            )
                .into_response();
        }
        Ok(meta) if !meta.is_file() => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" })),
            )
                .into_response();
        }
        Ok(meta) if meta.len() > MAX_SYMBOL_FILE_BYTES => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({ "ok": false, "error": "Dosya çok büyük (>16 MB)" })),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" })),
            )
                .into_response();
        }
        _ => {}
    }
    let canon = match tokio::fs::canonicalize(&pb).await {
        Ok(c) => c,
        Err(_) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Dosya okunamadı veya engellendi" })),
            )
                .into_response();
        }
    };
    let Ok(canon_root) = tokio::fs::canonicalize(&state.paths.root).await else {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "Çalışma alanı kökü çözülemedi" })),
        )
            .into_response();
    };
    if !canon.starts_with(&canon_root)
        || is_protected_windows_path(&canon)
        || is_sensitive_filename(&canon)
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "Çalışma alanı dışındaki dosya okunamaz" })),
        )
            .into_response();
    }

    // Sembolün gerçek bitiş satırı varsa gövdeyi ona göre sınırla.
    let canon_for_outline = canon.clone();
    let sym_end = tokio::task::spawn_blocking(move || {
        minus_tools::symbols::outline(&canon_for_outline)
            .ok()
            .and_then(|syms| {
                syms.into_iter()
                    .find(|s| s.line == line)
                    .map(|s| s.end_line)
            })
    })
    .await
    .ok()
    .flatten();

    match tokio::fs::read_to_string(&canon).await {
        Ok(content) => {
            let lines: Vec<&str> = content.lines().collect();
            let start = line.saturating_sub(2).min(lines.len());
            let default_end = (start + span).min(lines.len());
            let end = sym_end
                .map(|se| se.min(start + 120).min(lines.len()).max(start + 1))
                .unwrap_or(default_end)
                .min(lines.len());
            let body = lines[start..end]
                .iter()
                .enumerate()
                .map(|(i, l)| format!("{:>4} | {l}", start + i + 1))
                .collect::<Vec<_>>()
                .join("\n");
            Json(json!({
                "ok": true,
                "path": canon.display().to_string(),
                "line": start + 1,
                "end_line": end,
                "chars": body.chars().count(),
                "text": body
            }))
            .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e.to_string() })),
        )
            .into_response(),
    }
}
