use axum::{extract::{Query, State}, Json};
use minus_agent::AppState;
use minus_core::now_ms;
use minus_rag::{extract_docx_text, extract_image_ocr_windows, extract_pdf_text_basic};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

static ATTACH_SEQ: AtomicU64 = AtomicU64::new(1);

fn take_chars_with_truncated(raw: &str, limit: usize) -> (String, usize, bool) {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for ch in raw.chars() {
        if count == limit {
            truncated = true;
            break;
        }
        out.push(ch);
        count += 1;
    }
    (out, count, truncated)
}

pub async fn api_workspace_files(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let req_root = q
        .get("root")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let default_root = state.paths.root.clone();
    let needle = q.get("q").map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(25)
        .clamp(1, 60);

    if let Some(ref r) = req_root
        && crate::server::is_protected_windows_path(r) {
            return Json(json!({ "ok": false, "error": "Korumalı sistem dizini listelenemez." }));
        }
    let res = tokio::task::spawn_blocking(move || {
        let root = req_root.filter(|p| p.is_dir()).unwrap_or(default_root);
        let ignored: HashSet<&str> = [
            ".git",
            "node_modules",
            "target",
            "dist",
            "build",
            "__pycache__",
            ".venv",
            "araclar",
            "yedekler",
            "cdp-profile",
            "Minus.exe.WebView2",
            "ui-dist",
            "_arsiv",
            "logs",
            "sohbet",
        ]
        .into_iter()
        .collect();

        let scan_cap = limit.saturating_mul(4).max(40);
        let mut candidates: Vec<(bool, usize, String, Value)> = Vec::new();
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if candidates.len() >= scan_cap {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                if candidates.len() >= scan_cap {
                    break;
                }
                let p = entry.path();
                if crate::server::is_protected_windows_path(&p) {
                    continue;
                }
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if p.is_dir() {
                    if depth < 6 && !ignored.contains(name) && !name.starts_with('.') {
                        stack.push((p, depth + 1));
                    }
                    continue;
                }
                if !p.is_file() {
                    continue;
                }
                let rel = p
                    .strip_prefix(&root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if !needle.is_empty() && !rel.to_ascii_lowercase().contains(&needle) {
                    continue;
                }
                let fname_match =
                    !needle.is_empty() && name.to_ascii_lowercase().contains(&needle);
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let rel_len = rel.len();
                candidates.push((
                    !fname_match,
                    rel_len,
                    rel.clone(),
                    json!({
                        "path": p.to_string_lossy(),
                        "rel": rel,
                        "size": size
                    }),
                ));
            }
        }
        candidates.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
        let files: Vec<Value> = candidates.into_iter().take(limit).map(|(_, _, _, v)| v).collect();
        json!({
            "ok": true,
            "root": root.to_string_lossy(),
            "files": files
        })
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub async fn api_workspace_file_read(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let path_str = q.get("path").map(|s| s.as_str()).unwrap_or("").trim().to_string();
    if path_str.is_empty() {
        return Json(json!({ "ok": false, "error": "Dosya yolu gerekli." }));
    }
    let root = state.paths.root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let raw_p = PathBuf::from(&path_str);
        let p = if raw_p.is_absolute() {
            if crate::server::is_protected_windows_path(&raw_p) {
                return json!({ "ok": false, "error": "Korumalı sistem dosyası okunamaz." });
            }
            raw_p
        } else {
            match minus_core::safe_resolve_under(&root, &path_str) {
                Some(resolved) => resolved,
                None => {
                    return json!({ "ok": false, "error": "Geçersiz veya çalışma dizini dışına taşan yol." });
                }
            }
        };
        if let Ok(canon) = std::fs::canonicalize(&p)
            && crate::server::is_protected_windows_path(&canon) {
                return json!({ "ok": false, "error": "Korumalı sistem dosyası okunamaz." });
            }
        if !p.is_file() {
            return json!({ "ok": false, "error": format!("Dosya bulunamadı: {path_str}") });
        }
        if let Ok(meta) = std::fs::metadata(&p) {
            const MAX_WORKSPACE_READ_BYTES: u64 = 10 * 1024 * 1024;
            if meta.len() > MAX_WORKSPACE_READ_BYTES {
                return json!({ "ok": false, "error": "Dosya 10 MB önizleme sınırını aşıyor." });
            }
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let extracted = match ext.as_str() {
            "pdf" => extract_pdf_text_basic(&p),
            "docx" => extract_docx_text(&p),
            "png" | "jpg" | "jpeg" | "bmp" | "webp" => extract_image_ocr_windows(&p),
            _ => std::fs::read_to_string(&p).map_err(|e| e.to_string()),
        };
        match extracted {
            Ok(raw) => {
                let (text, chars, truncated) = take_chars_with_truncated(&raw, 24_000);
                let filename = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&path_str)
                    .to_string();
                json!({
                    "ok": true,
                    "path": path_str,
                    "filename": filename,
                    "chars": chars,
                    "truncated": truncated,
                    "text": text
                })
            }
            Err(e) => json!({ "ok": false, "error": e }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

pub(crate) fn decode_base64_simple(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(cleaned.len() * 3 / 4);
    for chunk in cleaned.chunks(4) {
        if chunk.len() < 2 {
            break;
        }
        let a = val(chunk[0]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
        let b = val(chunk[1]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
        out.push((a << 2) | (b >> 4));
        if chunk.len() >= 3 && chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
            out.push((b << 4) | (c >> 2));
            if chunk.len() == 4 && chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

pub async fn api_chat_extract_attachment(
    State(_state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let filename = body
        .get("filename")
        .and_then(|v| v.as_str())
        .unwrap_or("dosya.txt")
        .trim();
    let raw_name = std::path::Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dosya.txt");
    let safe_name: String = raw_name
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, ':' | '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    let safe_name = if safe_name.trim().is_empty() {
        "dosya.txt".to_string()
    } else {
        safe_name
    };
    let raw_b64 = body
        .get("content_base64")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if raw_b64.is_empty() {
        return Json(json!({ "ok": false, "error": "Dosya içeriği boş." }));
    }
    let res = tokio::task::spawn_blocking(move || {
        let b64_body = raw_b64.split_once(',').map(|(_, r)| r).unwrap_or(&raw_b64);
        if b64_body.is_empty() {
            return json!({ "ok": false, "error": "Dosya içeriği boş." });
        }
        const MAX_ATTACH_B64_BYTES: usize = 32 * 1024 * 1024;
        if b64_body.len() > MAX_ATTACH_B64_BYTES {
            return json!({ "ok": false, "error": "Ek dosya boyutu 24 MB sınırını aşıyor." });
        }
        let bytes = match decode_base64_simple(b64_body) {
            Ok(b) => b,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let tmp_dir = minus_core::jarvis_temp_dir().join("attach");
        if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
            return json!({ "ok": false, "error": format!("Geçici ek klasörü oluşturulamadı: {e}") });
        }
        let seq = ATTACH_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = tmp_dir.join(format!("{}_{}_{}", now_ms(), seq, safe_name));
        if let Err(e) = std::fs::write(&tmp_path, &bytes) {
            return json!({ "ok": false, "error": e.to_string() });
        }
        let ext = tmp_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let extracted = match ext.as_str() {
            "pdf" => extract_pdf_text_basic(&tmp_path),
            "docx" => extract_docx_text(&tmp_path),
            "png" | "jpg" | "jpeg" | "bmp" | "webp" => extract_image_ocr_windows(&tmp_path),
            _ => std::fs::read_to_string(&tmp_path)
                .or_else(|_| Ok(String::from_utf8_lossy(&bytes).into_owned())),
        };
        let _ = std::fs::remove_file(&tmp_path);
        match extracted {
            Ok(raw_text) => {
                let (text, chars, truncated) = take_chars_with_truncated(&raw_text, 24_000);
                json!({
                    "ok": true,
                    "filename": safe_name,
                    "chars": chars,
                    "truncated": truncated,
                    "text": text
                })
            }
            Err(e) => json!({ "ok": false, "error": e }),
        }
    })
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
    Json(res)
}

#[cfg(test)]
mod tests {
    use super::{decode_base64_simple, take_chars_with_truncated};

    #[test]
    fn decode_base64_simple_roundtrip_and_invalid() {
        assert_eq!(decode_base64_simple("").unwrap(), b"");
        assert_eq!(decode_base64_simple("TWVyaGFiYQ==").unwrap(), b"Merhaba");
        assert_eq!(decode_base64_simple("TWVy aGFi YQ==\n").unwrap(), b"Merhaba");
        assert!(decode_base64_simple("***!").is_err());
    }

    #[test]
    fn take_chars_with_truncated_single_pass_handles_turkish_utf8() {
        let (s1, n1, t1) = take_chars_with_truncated("İğüşöç", 6);
        assert_eq!((s1.as_str(), n1, t1), ("İğüşöç", 6, false));
        let (s2, n2, t2) = take_chars_with_truncated("İğüşöç!", 6);
        assert_eq!((s2.as_str(), n2, t2), ("İğüşöç", 6, true));
    }
}
