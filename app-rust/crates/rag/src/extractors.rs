//! Belge çıkarıcılar (saf Rust DOCX/ZIP + `lopdf` FlateDecode PDF + Windows OCR yedeği) ve `conversation_archive` indeksleyici.

use crate::RagStore;
use minus_core::now_ms;
use minus_memory::open_sqlite_ro;
use serde_json::{json, Value};
use std::{io::Read, path::Path};

const MAX_EXTRACTOR_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DOCX_XML_BYTES: u64 = 16 * 1024 * 1024;

fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded: Option<char> = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                s if s.starts_with("#x") || s.starts_with("#X") => {
                    u32::from_str_radix(&s[2..], 16).ok().and_then(char::from_u32)
                }
                s if s.starts_with('#') => s[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn docx_xml_to_plain_text(xml: &str) -> String {
    const MAX_TAG_BUF_BYTES: usize = 64;
    let mut out = String::with_capacity(xml.len() / 2);
    let mut in_tag = false;
    let mut tag_buf = String::with_capacity(MAX_TAG_BUF_BYTES);
    for ch in xml.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let t = tag_buf.trim();
                let name = t
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");
                if matches!(name, "w:p" | "w:br" | "w:cr" | "w:tr") {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                } else if name == "w:tab" || name == "w:tc" {
                    out.push('\t');
                }
                tag_buf.clear();
            } else if tag_buf.len() + ch.len_utf8() <= MAX_TAG_BUF_BYTES {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else {
            out.push(ch);
        }
    }
    let decoded = decode_xml_entities(&out);
    decoded
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `.docx` dosyasından `word/document.xml` içeriğini saf Rust `zip` ile (sıfır alt-süreç, zip-bomb korumalı) çıkarır.
pub fn extract_docx_text(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("DOCX bulunamadı: {}", path.display()));
    }
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() == 0 {
        return Err(format!("DOCX dosyası boş (0 bayt): {}", path.display()));
    }
    if meta.len() > MAX_EXTRACTOR_FILE_BYTES {
        return Err(format!(
            "DOCX boyutu 32 MB sınırını aşıyor ({} bayt): {}",
            meta.len(),
            path.display()
        ));
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Geçersiz DOCX/ZIP arşivi ({}): {e}", path.display()))?;
    let entry = archive
        .by_name("word/document.xml")
        .map_err(|e| format!("DOCX içinde word/document.xml yok ({}): {e}", path.display()))?;
    if entry.size() > MAX_DOCX_XML_BYTES {
        return Err(format!(
            "DOCX XML zip-bomb sınırı (16 MB) aşıldı: {}",
            path.display()
        ));
    }
    let mut limited = entry.take(MAX_DOCX_XML_BYTES + 1);
    let mut xml_bytes = Vec::new();
    limited.read_to_end(&mut xml_bytes).map_err(|e| e.to_string())?;
    if (xml_bytes.len() as u64) > MAX_DOCX_XML_BYTES {
        return Err(format!(
            "DOCX XML açılmış boyutu 16 MB sınırını aştı: {}",
            path.display()
        ));
    }
    let xml = String::from_utf8_lossy(&xml_bytes);
    let txt = docx_xml_to_plain_text(&xml);
    if txt.trim().is_empty() {
        return Err(format!("DOCX boş metin döndü: {}", path.display()));
    }
    Ok(txt)
}

const MAX_PDF_PAGES: usize = 500;
const MAX_PDF_EXTRACTED_CHARS: usize = 16 * 1024 * 1024;

fn extract_pdf_literal_fallback(bytes: &[u8]) -> String {
    let raw = String::from_utf8_lossy(bytes);
    let mut texts = Vec::new();
    let mut total_chars = 0usize;
    let mut in_paren = false;
    let mut cur = String::new();
    let mut escaped = false;
    for c in raw.chars() {
        if total_chars >= MAX_PDF_EXTRACTED_CHARS {
            break;
        }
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
                    let remaining = MAX_PDF_EXTRACTED_CHARS.saturating_sub(total_chars);
                    if remaining == 0 {
                        break;
                    }
                    let take_str: String = t.chars().take(remaining).collect();
                    total_chars += take_str.len() + 1;
                    texts.push(take_str);
                }
                cur.clear();
            } else if (c.is_alphanumeric() || c.is_whitespace() || ".,:;!?-_/'\"".contains(c))
                && cur.len() < 64 * 1024
            {
                cur.push(c);
            }
        } else if c == '(' {
            in_paren = true;
            cur.clear();
        }
    }
    texts.join(" ")
}

/// PDF dosyasından saf Rust `lopdf` ile (`FlateDecode` sıkıştırılmış akışlar ve çoklu sayfa dahil) metin çıkarır;
/// bozuk PDF'te temel parantez yedeğine düşer, taranmış/boş PDF'te açık OCR uyarısı döner.
pub fn extract_pdf_text_basic(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() == 0 {
        return Err(format!("PDF dosyası boş (0 bayt): {}", path.display()));
    }
    if meta.len() > MAX_EXTRACTOR_FILE_BYTES {
        return Err(format!(
            "PDF boyutu 32 MB sınırını aşıyor ({} bayt): {}",
            meta.len(),
            path.display()
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if !bytes.starts_with(b"%PDF") {
        return Err(format!("Geçerli PDF başlığı yok: {}", path.display()));
    }

    let mut extracted_pages: Vec<String> = Vec::new();
    let mut total_chars = 0usize;
    if let Ok(doc) = lopdf::Document::load_mem(&bytes) {
        let mut page_nums: Vec<u32> = doc.get_pages().keys().copied().collect();
        page_nums.sort_unstable();
        for pno in page_nums.into_iter().take(MAX_PDF_PAGES) {
            if total_chars >= MAX_PDF_EXTRACTED_CHARS {
                break;
            }
            if let Ok(t) = doc.extract_text(&[pno]) {
                let cleaned = t.trim();
                if !cleaned.is_empty() {
                    let remaining = MAX_PDF_EXTRACTED_CHARS.saturating_sub(total_chars);
                    let page_text: String = if cleaned.len() > remaining {
                        cleaned.chars().take(remaining).collect()
                    } else {
                        cleaned.to_string()
                    };
                    total_chars += page_text.len();
                    extracted_pages.push(page_text);
                }
            }
        }
    }

    let joined = if !extracted_pages.is_empty() {
        extracted_pages.join("\n\n")
    } else {
        extract_pdf_literal_fallback(&bytes)
    };
    if joined.trim().len() < 16 {
        return Err(format!(
            "PDF metin katmanı boş veya taranmış (sayfa 1+): {} — Vision/Windows OCR gerekli.",
            path.display()
        ));
    }
    Ok(joined)
}

const MAX_CONVERSATION_INDEX_SESSIONS: usize = 10_000;

fn extract_parts_text(parts: &[Value], out: &mut Vec<String>) {
    for part in parts {
        if let Some(s) = part.as_str() {
            let t = s.trim();
            if !t.is_empty() {
                out.push(t.to_string());
            }
        } else if let Some(obj) = part.as_object() {
            for key in ["text", "content", "caption"] {
                if let Some(s) = obj.get(key).and_then(|x| x.as_str()) {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                        break;
                    }
                }
            }
        }
    }
}

fn extract_message_text(v: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = v.get("content") {
        if let Some(s) = c.as_str() {
            let t = s.trim();
            if !t.is_empty() {
                parts.push(t.to_string());
            }
        } else if let Some(arr) = c.as_array() {
            extract_parts_text(arr, &mut parts);
        }
    }
    if parts.is_empty()
        && let Some(arr) = v.get("multi_content").and_then(|x| x.as_array())
    {
        extract_parts_text(arr, &mut parts);
    }
    parts.join("\n")
}

/// Geçmiş sohbetleri (`web-session.db`) `rag.db` içine `conversation_archive` olarak indeksler.
pub fn index_conversation_archive(rag: &RagStore, session_db: &Path, limit_sessions: usize) -> Value {
    if !session_db.exists() {
        return json!({ "ok": false, "error": "web-session.db bulunamadı" });
    }
    if limit_sessions == 0 {
        return json!({ "ok": true, "sessions_indexed": 0, "chunks_added": 0 });
    }
    let safe_limit = limit_sessions.min(MAX_CONVERSATION_INDEX_SESSIONS) as i64;
    let Ok(conn) = open_sqlite_ro(session_db) else {
        return json!({ "ok": false, "error": "web-session.db açılamadı" });
    };
    let mut sessions_indexed = 0usize;
    let mut chunks_added = 0usize;

    let mut sids: Vec<(String, String)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, COALESCE(title, id) FROM sessions ORDER BY created_at DESC LIMIT ?1",
    )
        && let Ok(rows) = stmt.query_map([safe_limit], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            let hidden = minus_memory::remote_marks::Hidden::load(session_db);
            sids.extend(rows.flatten().filter(|(sid, _)| !hidden.contains(sid)));
        }

    for (sid, title) in sids {
        let mut lines = vec![format!("# Sohbet: {title} ({sid})")];
        if let Ok(mut stmt) = conn.prepare(
            "SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC",
        )
            && let Ok(rows) = stmt.query_map([&sid], |r| r.get::<_, Option<String>>(0)) {
                for raw in rows.flatten().flatten() {
                    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
                        if matches!(role, "user" | "assistant") {
                            let text = extract_message_text(&v);
                            if !text.is_empty() {
                                lines.push(format!("[{role}]: {text}"));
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
) -> Value {
    if !session_db.exists() {
        return json!({ "ok": false, "error": "web-session.db bulunamadı" });
    }
    if limit_sessions == 0 {
        return json!({
            "ok": true,
            "sessions_indexed": 0,
            "chunks_added": 0,
            "embedding_mode": "fts5_hash"
        });
    }
    let safe_limit = limit_sessions.min(MAX_CONVERSATION_INDEX_SESSIONS) as i64;
    let data_dir = rag
        .db_path()
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| Path::new("."));
    let cfg = crate::load_embed_config(data_dir);
    let embed_sig = RagStore::embed_sig_for_config(&cfg);
    let mut docs: Vec<(String, String)> = Vec::new();
    if let Ok(conn) = open_sqlite_ro(session_db) {
        let mut sids: Vec<(String, String)> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, COALESCE(title, id) FROM sessions ORDER BY created_at DESC LIMIT ?1",
        )
            && let Ok(rows) = stmt.query_map([safe_limit], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                let hidden = minus_memory::remote_marks::Hidden::load(session_db);
                sids.extend(rows.flatten().filter(|(sid, _)| !hidden.contains(sid)));
            }
        for (sid, title) in sids {
            let mut lines = vec![format!("# Sohbet: {title} ({sid})")];
            if let Ok(mut stmt) = conn.prepare(
                "SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position ASC",
            )
                && let Ok(rows) = stmt.query_map([&sid], |r| r.get::<_, Option<String>>(0)) {
                    for raw in rows.flatten().flatten() {
                        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                            let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("");
                            if matches!(role, "user" | "assistant")
                                && let Some(c) = v.get("content").and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty()) {
                                    lines.push(format!("[{role}]: {}", c.trim()));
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
        if rag.unchanged_doc_matches_sig(&doc_key, &body, &embed_sig) {
            continue;
        }
        let chunks = crate::chunk_text_smart(&body, 900, 120);
        let embedded = crate::embed_texts(data_dir, crate::EmbedRole::Document, &chunks).await;
        let mode = embedded.as_ref().map_or("fts5_hash", |e| e.source.label());
        let vecs = embedded.map(|e| e.vectors);
        if mode != "none" {
            last_mode = mode;
        }
        let mark_sig = vecs.is_some() || cfg.provider == "disabled";
        if let Ok(added) = rag.ingest_text_with_sig(
            &doc_key,
            "conversation",
            &body,
            now_ms(),
            vecs.as_deref(),
            if mark_sig { Some(embed_sig.as_str()) } else { None },
        ) {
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

#[cfg(test)]
mod extractor_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn pure_rust_docx_extracts_turkish_paragraphs_and_xml_entities_without_powershell() {
        let tmp = std::env::temp_dir().join(format!("minus_docx_test_{}.docx", std::process::id()));
        {
            let f = std::fs::File::create(&tmp).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("word/document.xml", opts).unwrap();
            let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>İstanbul &amp; Ankara &lt;RAG&gt; Raporu</w:t></w:r></w:p>
    <w:p><w:r><w:t>İkinci paragraf: ğüşöçıİ karakterleri tam korunur.</w:t></w:r></w:p>
  </w:body>
</w:document>"#;
            zw.write_all(xml.as_bytes()).unwrap();
            zw.finish().unwrap();
        }
        let text = extract_docx_text(&tmp).expect("saf Rust DOCX çıkarımı başarılı olmalı");
        assert!(text.contains("İstanbul & Ankara <RAG> Raporu"), "got: {text}");
        assert!(text.contains("ğüşöçıİ karakterleri tam korunur."), "got: {text}");
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn pure_rust_lopdf_extracts_flatedecode_compressed_pdf_streams() {
        use lopdf::{dictionary, Document, Object, Stream};
        let tmp = std::env::temp_dir().join(format!("minus_pdf_flate_{}.pdf", std::process::id()));
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let mut content = Stream::new(
            dictionary! {},
            b"BT /F1 12 Tf 72 720 Td (Minus Hybrid RAG FlateDecode Compressed PDF 2026 - repeating payload for zlib compression: alpha beta gamma delta epsilon alpha beta gamma delta epsilon alpha beta gamma delta epsilon) Tj ET".to_vec(),
        );
        // Gerçek FlateDecode (zlib) sıkıştırma uygula: ham baytta düz metin artık görünmez!
        content.compress().unwrap();
        let content_id = doc.add_object(content);
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.compress();
        doc.save(&tmp).unwrap();

        // Ham baytların gerçekten sıkıştırıldığını (eski basit okuyucunun bunu okuyamayacağını) doğrula
        let raw_bytes = std::fs::read(&tmp).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw_bytes).contains("FlateDecode Compressed PDF 2026"),
            "Test PDF akışı gerçekten FlateDecode ile sıkıştırılmış olmalı"
        );

        let extracted = extract_pdf_text_basic(&tmp).expect("lopdf FlateDecode PDF'i çözmeli");
        assert!(
            extracted.contains("Minus Hybrid RAG FlateDecode Compressed PDF 2026"),
            "Çıkarılan metin beklenen cümleyi içermeli: {extracted}"
        );
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn pdf_literal_fallback_enforces_max_extracted_chars() {
        let chunk = format!("({}) ", "Abcdefghij".repeat(500));
        let huge_pdf = format!("%PDF-1.4\n{}", chunk.repeat(4000));
        let extracted = extract_pdf_literal_fallback(huge_pdf.as_bytes());
        assert!(extracted.len() <= MAX_PDF_EXTRACTED_CHARS + 16);
    }

    #[test]
    fn p15_06_08_docx_tag_buf_bounded_and_conversation_limit_safe() {
        // P15-6: 200 KB kapanmayan sahte XML etiketi bellek patlatmadan temiz işlenmeli
        let hostile = format!("<w:p><w:t>Merhaba</w:t></w:p><unclosed_{}", "a".repeat(200_000));
        let plain = docx_xml_to_plain_text(&hostile);
        assert_eq!(plain, "Merhaba");

        // P15-8: limit_sessions = 0 erken dönmeli; usize::MAX i64 taşması (LIMIT -1) yaratmamalı
        let dir = std::env::temp_dir().join(format!("minus_p15_conv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rag = RagStore::new(&dir);
        let sdb = dir.join("web-session.db");
        {
            let conn = rusqlite::Connection::open(&sdb).unwrap();
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, position INTEGER, message_json TEXT);
                 INSERT INTO sessions VALUES ('s1', 'Test', '2026-01-01 00:00:00');
                 INSERT INTO session_items (session_id, position, message_json) VALUES ('s1', 1, '{\"role\":\"user\",\"content\":\"Selam\"}');",
            )
            .unwrap();
        }
        let r0 = index_conversation_archive(&rag, &sdb, 0);
        assert_eq!(r0["ok"], json!(true));
        assert_eq!(r0["sessions_indexed"], json!(0));

        let rmax = index_conversation_archive(&rag, &sdb, usize::MAX);
        assert_eq!(rmax["ok"], json!(true));
        assert_eq!(rmax["sessions_indexed"], json!(1));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
