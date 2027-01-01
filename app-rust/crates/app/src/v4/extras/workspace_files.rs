use axum::{extract::{Query, State}, Json};
use minus_agent::AppState;
use minus_core::now_ms;
use minus_rag::{decode_text, extract_docx_text, extract_image_ocr_windows, extract_pdf_text_basic};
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

fn has_symlink_to_root(path: &std::path::Path, stop_at: &std::path::Path) -> bool {
    let mut cur = path;
    loop {
        if let Ok(meta) = std::fs::symlink_metadata(cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
        if cur == stop_at {
            break;
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    false
}

fn is_sensitive_workspace_file(path: &std::path::Path) -> bool {
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    minus_rag::is_sensitive_filename(fname)
}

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
    let needle = q.get("q").map(|s| minus_core::fold_tr_lower(s.trim())).unwrap_or_default();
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
        let Ok(canon_default) = std::fs::canonicalize(&default_root) else {
            return json!({ "ok": false, "error": "Çalışma alanı kökü çözülemedi." });
        };
        let root = if let Some(req_r) = req_root {
            let cand = if req_r.is_absolute() { req_r } else { default_root.join(req_r) };
            if crate::server::is_protected_windows_path(&cand) || has_symlink_to_root(&cand, &default_root) {
                return json!({ "ok": false, "error": "Korumalı veya sembolik bağ içeren dizin listelenemez." });
            }
            let Ok(canon_req) = std::fs::canonicalize(&cand) else {
                return json!({ "ok": false, "error": "İstenen kök dizin bulunamadı." });
            };
            if !canon_req.starts_with(&canon_default) || !canon_req.is_dir() {
                return json!({ "ok": false, "error": "Güvenlik engeli: yalnızca çalışma alanı kökü içindeki dizinler listelenebilir." });
            }
            canon_req
        } else {
            canon_default
        };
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
                if crate::server::is_protected_windows_path(&p) || is_sensitive_workspace_file(&p) {
                    continue;
                }
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if ft.is_dir() {
                    if depth < 6 && !ignored.contains(name) && !name.starts_with('.') {
                        stack.push((p, depth + 1));
                    }
                    continue;
                }
                if !ft.is_file() {
                    continue;
                }
                let rel = p
                    .strip_prefix(&root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if !needle.is_empty() && !minus_core::fold_tr_lower(&rel).contains(&needle) {
                    continue;
                }
                let fname_match =
                    !needle.is_empty() && minus_core::fold_tr_lower(name).contains(&needle);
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
        let Ok(canon_root) = std::fs::canonicalize(&root) else {
            return json!({ "ok": false, "error": "Çalışma alanı kökü çözülemedi." });
        };
        let raw_p = PathBuf::from(&path_str);
        let p = if raw_p.is_absolute() {
            raw_p
        } else {
            root.join(&path_str)
        };
        if crate::server::is_protected_windows_path(&p) || is_sensitive_workspace_file(&p) {
            return json!({ "ok": false, "error": "Korumalı veya hassas dosya okunamaz." });
        }
        if has_symlink_to_root(&p, &root) {
            return json!({ "ok": false, "error": "Sembolik bağ (symlink) dosyası okunamaz." });
        }
        let Ok(canon) = std::fs::canonicalize(&p) else {
            return json!({ "ok": false, "error": format!("Dosya bulunamadı: {path_str}") });
        };
        if !canon.starts_with(&canon_root)
            || crate::server::is_protected_windows_path(&canon)
            || is_sensitive_workspace_file(&canon)
        {
            return json!({ "ok": false, "error": "Güvenlik engeli: çalışma alanı dışındaki veya korumalı dosya okunamaz." });
        }
        let p = canon;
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
            _ => std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| decode_text(&b).ok_or_else(|| "Dosya metin değil.".to_string())),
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
    const MAX_BASE64_INPUT_BYTES: usize = 32 * 1024 * 1024;
    if input.len() > MAX_BASE64_INPUT_BYTES {
        return Err("Base64 verisi 32 MB boyut sınırını aşıyor".to_string());
    }
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if cleaned.len() % 4 == 1 {
        return Err("Geçersiz base64 uzunluğu".to_string());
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
    let total_chunks = cleaned.len().div_ceil(4);
    let mut out = Vec::with_capacity(cleaned.len() * 3 / 4);
    for (idx, chunk) in cleaned.chunks(4).enumerate() {
        let is_last = idx + 1 == total_chunks;
        let a = val(chunk[0]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
        let b = val(chunk[1]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
        out.push((a << 2) | (b >> 4));
        match chunk.len() {
            2 => {}
            3 => {
                if chunk[2] == b'=' {
                    return Err("Geçersiz base64 dolgusu (padding)".to_string());
                }
                let c = val(chunk[2]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
                out.push((b << 4) | (c >> 2));
            }
            4 => {
                if chunk[2] == b'=' {
                    if !is_last || chunk[3] != b'=' {
                        return Err("Geçersiz base64 dolgusu (padding)".to_string());
                    }
                } else {
                    let c = val(chunk[2]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
                    out.push((b << 4) | (c >> 2));
                    if chunk[3] == b'=' {
                        if !is_last {
                            return Err("Geçersiz base64 dolgusu (padding)".to_string());
                        }
                    } else {
                        let d = val(chunk[3]).ok_or_else(|| "Geçersiz base64 karakteri".to_string())?;
                        out.push((c << 6) | d);
                    }
                }
            }
            _ => return Err("Geçersiz base64 bloğu".to_string()),
        }
    }
    Ok(out)
}

struct TempAttachGuard(PathBuf);

impl Drop for TempAttachGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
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
        let tmp_dir = minus_core::minus_temp_dir().join("attach");
        if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
            return json!({ "ok": false, "error": format!("Geçici ek klasörü oluşturulamadı: {e}") });
        }
        use std::io::Write as _;
        let seq = ATTACH_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = tmp_dir.join(format!("{}_{}_{}_{}", now_ms(), std::process::id(), seq, safe_name));
        let mut tmp_file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(f) => f,
            Err(e) => return json!({ "ok": false, "error": e.to_string() }),
        };
        let _tmp_guard = TempAttachGuard(tmp_path.clone());
        if let Err(e) = tmp_file.write_all(&bytes).and_then(|_| tmp_file.flush()) {
            return json!({ "ok": false, "error": e.to_string() });
        }
        drop(tmp_file);
        let ext = tmp_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let extracted = match ext.as_str() {
            "pdf" => extract_pdf_text_basic(&tmp_path),
            "docx" => extract_docx_text(&tmp_path),
            "png" | "jpg" | "jpeg" | "bmp" | "webp" => extract_image_ocr_windows(&tmp_path),
            _ => decode_attached_text(&bytes),
        };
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

/// Eklenen düz metin: UTF-8, BOM'lu UTF-16 (PowerShell çıktısı) ya da Windows'un Türkçe ANSI'si.
/// Excel ve arşiv gibi ikili dosya modele anlamsız işaret olarak gitmez.
fn decode_attached_text(bytes: &[u8]) -> Result<String, String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return Ok(encoding.decode(bytes).0.into_owned());
    }
    if bytes.iter().take(64 * 1024).any(|b| *b == 0) || bytes.starts_with(b"PK\x03\x04") {
        return Err("Bu dosya türünün metni okunamıyor. PDF, Word ya da düz metin olarak ekle.".to_string());
    }
    Ok(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::WINDOWS_1254.decode(bytes).0.into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::{decode_attached_text, decode_base64_simple, take_chars_with_truncated};

    #[test]
    fn attached_text_is_readable_in_the_encodings_windows_writes() {
        let text = "ışık, ğüşiöç İĞÜŞÖÇ";
        assert_eq!(decode_attached_text(text.as_bytes()).unwrap(), text);
        assert_eq!(decode_attached_text(&encoding_rs::WINDOWS_1254.encode(text).0).unwrap(), text);
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode_attached_text(&utf16).unwrap(), text);
        assert!(decode_attached_text(b"PK\x03\x04\x14\x00 xl/workbook.xml").is_err());
        assert!(decode_attached_text(&[1, 0, 2, 0]).is_err());
    }

    #[test]
    fn decode_base64_simple_roundtrip_and_invalid() {
        assert_eq!(decode_base64_simple("").unwrap(), b"");
        assert_eq!(decode_base64_simple("TWVyaGFiYQ==").unwrap(), b"Merhaba");
        assert_eq!(decode_base64_simple("TWVy aGFi YQ==\n").unwrap(), b"Merhaba");
        assert!(decode_base64_simple("***!").is_err());
        assert!(decode_base64_simple("A").is_err());
        assert!(decode_base64_simple("TWVyA").is_err());
        assert!(decode_base64_simple("TW==TWVy").is_err());
        assert!(decode_base64_simple("TW=A").is_err());
    }

    #[test]
    fn take_chars_with_truncated_single_pass_handles_turkish_utf8() {
        let (s1, n1, t1) = take_chars_with_truncated("İğüşöç", 6);
        assert_eq!((s1.as_str(), n1, t1), ("İğüşöç", 6, false));
        let (s2, n2, t2) = take_chars_with_truncated("İğüşöç!", 6);
        assert_eq!((s2.as_str(), n2, t2), ("İğüşöç", 6, true));
    }
}
