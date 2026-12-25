//! Belge çıkarıcılar (DOCX, PDF metin + Windows OCR yedeği) ve `conversation_archive` indeksleyici.

use crate::RagStore;
use minus_core::now_ms;
use minus_memory::open_sqlite_ro;
use serde_json::{json, Value};
use std::{path::Path, process::Command};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// `.docx` dosyasından `word/document.xml` içeriğini çıkarıp düz metne dönüştürür.
pub fn extract_docx_text(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("DOCX bulunamadı: {}", path.display()));
    }
    let ps_path = path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.IO.Compression.FileSystem; \
         $z = [System.IO.Compression.ZipFile]::OpenRead('{ps_path}'); \
         try {{ \
           $e = $z.GetEntry('word/document.xml'); \
           if (-not $e) {{ exit 2 }}; \
           $sr = New-Object System.IO.StreamReader($e.Open()); \
           $xml = $sr.ReadToEnd(); $sr.Close(); \
           $xml -replace '<w:p[^>]*>', \"`n\" -replace '<[^>]+>', ' ' -replace ' +', ' ' \
         }} finally {{ $z.Dispose() }}"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("DOCX okunamadı ({}): {}", path.display(), String::from_utf8_lossy(&out.stderr)));
    }
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if txt.is_empty() {
        return Err(format!("DOCX boş metin döndü: {}", path.display()));
    }
    Ok(txt)
}

/// PDF dosyasından temel metin çıkarır; boş veya taranmış PDF'te açık hata raporu döner.
pub fn extract_pdf_text_basic(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if !bytes.starts_with(b"%PDF") {
        return Err(format!("Geçerli PDF başlığı yok: {}", path.display()));
    }
    let raw = String::from_utf8_lossy(&bytes);
    let mut texts = Vec::new();
    let mut in_paren = false;
    let mut cur = String::new();
    let mut escaped = false;
    for c in raw.chars() {
        if in_paren {
            if escaped {
                cur.push(c);
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == ')' {
                in_paren = false;
                let t = cur.trim();
                if t.len() >= 3 && t.chars().any(|ch| ch.is_alphabetic()) {
                    texts.push(t.to_string());
                }
                cur.clear();
            } else if c.is_alphanumeric() || c.is_whitespace() || ".,:;!?-_/'\"".contains(c) {
                cur.push(c);
            }
        } else if c == '(' {
            in_paren = true;
            cur.clear();
        }
    }
    let joined = texts.join(" ");
    if joined.trim().len() < 16 {
        return Err(format!(
            "PDF metin katmanı boş veya taranmış (sayfa 1+): {} — Vision/Windows OCR gerekli.",
            path.display()
        ));
    }
    Ok(joined)
}

/// Geçmiş sohbetleri (`web-session.db`) `rag.db` içine `conversation_archive` olarak indeksler.
pub fn index_conversation_archive(rag: &RagStore, session_db: &Path, limit_sessions: usize) -> Value {
    if !session_db.exists() {
        return json!({ "ok": false, "error": "web-session.db bulunamadı" });
    }
    let Ok(conn) = open_sqlite_ro(session_db) else {
        return json!({ "ok": false, "error": "web-session.db açılamadı" });
    };
    let mut sessions_indexed = 0usize;
    let mut chunks_added = 0usize;

    let mut sids: Vec<(String, String)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, COALESCE(title, id) FROM sessions ORDER BY created_at DESC LIMIT ?1",
    ) {
        if let Ok(rows) = stmt.query_map([limit_sessions as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                sids.push(row);
            }
        }
    }

    for (sid, title) in sids {
        let mut lines = vec![format!("# Sohbet: {title} ({sid})")];
        if let Ok(mut stmt) = conn.prepare(
            "SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC",
        ) {
            if let Ok(rows) = stmt.query_map([&sid], |r| r.get::<_, Option<String>>(0)) {
                for raw in rows.flatten().flatten() {
                    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
                        if matches!(role, "user" | "assistant") {
                            if let Some(c) = v.get("content").and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty()) {
                                lines.push(format!("[{role}]: {}", c.trim()));
                            }
                        }
                    }
                }
            }
        }
        if lines.len() > 1 {
            let doc_key = format!("conversation://{sid}");
            if let Ok(added) = rag.ingest_text(&doc_key, "conversation", &lines.join("\n\n"), now_ms(), None) {
                sessions_indexed += 1;
                chunks_added += added;
            }
        }
    }

    json!({
        "ok": true,
        "sessions_indexed": sessions_indexed,
        "chunks_added": chunks_added
    })
}

/// Geçmiş sohbetleri yapılandırılmış embedding kaynağıyla (Gemini / Cloudflare / yerel GGUF / FTS5) indeksler.
pub async fn index_conversation_archive_async(
    rag: &RagStore,
    session_db: &Path,
    limit_sessions: usize,
    http: &reqwest::Client,
) -> Value {
    if !session_db.exists() {
        return json!({ "ok": false, "error": "web-session.db bulunamadı" });
    }
    let data_dir = rag
        .db_path()
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| Path::new("."));
    let mut docs: Vec<(String, String)> = Vec::new();
    if let Ok(conn) = open_sqlite_ro(session_db) {
        let mut sids: Vec<(String, String)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, COALESCE(title, id) FROM sessions ORDER BY created_at DESC LIMIT ?1",
        ) {
            if let Ok(rows) = stmt.query_map([limit_sessions as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for row in rows.flatten() {
                    sids.push(row);
                }
            }
        }
        for (sid, title) in sids {
            let mut lines = vec![format!("# Sohbet: {title} ({sid})")];
            if let Ok(mut stmt) = conn.prepare(
                "SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC",
            ) {
                if let Ok(rows) = stmt.query_map([&sid], |r| r.get::<_, Option<String>>(0)) {
                    for raw in rows.flatten().flatten() {
                        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                            let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
                            if matches!(role, "user" | "assistant") {
                                if let Some(c) = v.get("content").and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty()) {
                                    lines.push(format!("[{role}]: {}", c.trim()));
                                }
                            }
                        }
                    }
                }
            }
            if lines.len() > 1 {
                docs.push((format!("conversation://{sid}"), lines.join("\n\n")));
            }
        }
    }

    let mut sessions_indexed = 0usize;
    let mut chunks_added = 0usize;
    let mut last_mode: &str = "fts5_hash";
    for (doc_key, body) in docs {
        if rag.has_unchanged_document(&doc_key, &body) {
            continue;
        }
        let chunks = crate::chunk_text_smart(&body, 900, 120);
        let (vecs, mode) = crate::fetch_embeddings_smart(http, data_dir, &chunks).await;
        if mode != "none" {
            last_mode = mode;
        }
        if let Ok(added) = rag.ingest_text(&doc_key, "conversation", &body, now_ms(), vecs.as_deref()) {
            sessions_indexed += 1;
            chunks_added += added;
        }
    }
    json!({
        "ok": true,
        "sessions_indexed": sessions_indexed,
        "chunks_added": chunks_added,
        "embedding_mode": last_mode
    })
}
