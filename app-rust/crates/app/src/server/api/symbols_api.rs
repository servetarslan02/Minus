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
        use minus_tools::symbols;
        let blocked = |p: &Path| is_protected_windows_path(p) || is_sensitive_filename(p);
        let rel = |s: &symbols::Symbol| s.file.strip_prefix(&base).unwrap_or(&s.file).to_string_lossy().replace('\\', "/");
        let all = match symbols::list_all_symbols(&base, &blocked) {
            Ok(all) => all.items,
            Err(e) => {
                eprintln!("[symbols] {e}");
                return Vec::new();
            }
        };
        let mut ranked: Vec<(u8, symbols::Symbol)> = all
            .into_iter()
            .filter_map(|s| {
                let near = if query.is_empty() { Some(0) } else { symbols::closeness(&s, &query_raw, &query) };
                near.or_else(|| minus_memory::normalize_tr_lower(&rel(&s)).contains(&query).then_some(4)).map(|near| (near, s))
            })
            .collect();
        if !query.is_empty() {
            ranked.sort_by(|(ta, a), (tb, b)| ta.cmp(tb).then(a.name.len().cmp(&b.name.len())));
        }
        ranked
            .iter()
            .take(limit)
            .map(|(_, s)| {
                json!({
                    "name": s.name,
                    "kind": s.kind.as_str(),
                    "rel": rel(s),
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

/// Okunmasına izin verilen dosyanın çözülmüş yolu; değilse dönülecek hata yanıtı.
async fn readable_symbol_file(root: &std::path::Path, pb: &std::path::Path) -> Result<PathBuf, Response> {
    if is_protected_windows_path(pb)
        || is_sensitive_filename(pb)
        || has_symlink_component(pb, Some(root))
    {
        return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Dosya okunamadı veya engellendi"));
    }
    const MAX_SYMBOL_FILE_BYTES: u64 = 16 * 1024 * 1024;
    match tokio::fs::symlink_metadata(pb).await {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Sembolik bağ (symlink) okunamaz"));
        }
        Ok(meta) if !meta.is_file() => {
            return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Dosya okunamadı veya engellendi"));
        }
        Ok(meta) if meta.len() > MAX_SYMBOL_FILE_BYTES => {
            return Err(crate::server::api_error(StatusCode::PAYLOAD_TOO_LARGE, "Dosya çok büyük (>16 MB)"));
        }
        Err(_) => {
            return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Dosya okunamadı veya engellendi"));
        }
        _ => {}
    }
    let canon = match tokio::fs::canonicalize(pb).await {
        Ok(c) => c,
        Err(_) => {
            return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Dosya okunamadı veya engellendi"));
        }
    };
    let Ok(canon_root) = tokio::fs::canonicalize(root).await else {
        return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Çalışma alanı kökü çözülemedi"));
    };
    if !canon.starts_with(&canon_root)
        || is_protected_windows_path(&canon)
        || is_sensitive_filename(&canon)
    {
        return Err(crate::server::api_error(StatusCode::FORBIDDEN, "Çalışma alanı dışındaki dosya okunamaz"));
    }
    Ok(canon)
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
        return crate::server::api_error(StatusCode::BAD_REQUEST, "path gerekli");
    }
    let raw_pb = PathBuf::from(raw_path);
    let pb = if raw_pb.is_absolute() {
        raw_pb
    } else {
        state.paths.root.join(raw_pb)
    };
    let canon = match readable_symbol_file(&state.paths.root, &pb).await {
        Ok(c) => c,
        Err(reply) => return reply,
    };

    // Sembolün gerçek bitiş satırı varsa gövdeyi ona göre sınırla.
    let canon_for_outline = canon.clone();
    let sym_end = tokio::task::spawn_blocking(move || {
        minus_tools::symbols::outline(&canon_for_outline)
            .ok()
            .and_then(|syms| syms.iter().find(|s| s.line == line).map(|s| s.end_line))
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
        Err(e) => crate::server::api_error(StatusCode::BAD_REQUEST, e.to_string()),
    }
}
