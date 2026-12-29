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
    let mut out = String::with_capacity(xml.len() / 2);
    let mut in_tag = false;
    let mut tag_buf = String::new();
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
            } else {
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

fn extract_pdf_literal_fallback(bytes: &[u8]) -> String {
    let raw = String::from_utf8_lossy(bytes);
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
    if let Ok(doc) = lopdf::Document::load_mem(&bytes) {
        let mut page_nums: Vec<u32> = doc.get_pages().keys().copied().collect();
        page_nums.sort_unstable();
        for pno in page_nums {
            if let Ok(t) = doc.extract_text(&[pno]) {
                let cleaned = t.trim();
                if !cleaned.is_empty() {
                    extracted_pages.push(cleaned.to_string());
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
    )
        && let Ok(rows) = stmt.query_map([limit_sessions as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                sids.push(row);
            }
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
        )
            && let Ok(rows) = stmt.query_map([limit_sessions as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for row in rows.flatten() {
                    sids.push(row);
                }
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
}
