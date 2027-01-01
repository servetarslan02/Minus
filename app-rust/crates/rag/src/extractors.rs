//! Dosyadan metin: PDF (`pdf_oxide`), DOCX (`zip` + `quick-xml`) ve her kodlamadaki düz metin. Excel ve PowerPoint `office` modülündedir.

use crate::office::{extract_sheet_text, extract_slides_text};
use quick_xml::events::{BytesStart, Event};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

/// PDF, Office ve resim için en büyük dosya.
pub const MAX_DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(120);

/// Metni özel bir okuyucuyla çıkarılan türler (küçük harfli uzantı).
pub fn is_document(extension: &str) -> bool {
    matches!(extension, "pdf" | "docx" | "docm" | "xlsx" | "xlsm" | "xlsb" | "xls" | "pptx" | "pptm" | "ppsx")
}

/// `is_document` türündeki dosyanın metni.
pub fn extract_document(path: &Path) -> Result<String, String> {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "pdf" => extract_pdf_text_basic(path),
        "docx" | "docm" => extract_docx_text(path),
        "xlsx" | "xlsm" | "xlsb" | "xls" => extract_sheet_text(path),
        "pptx" | "pptm" | "ppsx" => extract_slides_text(path),
        other => Err(format!("Bu dosya türü okunamıyor: {other}")),
    }
}

/// Bozuk dosyada takılan ya da çöken okuyucu uygulamayı etkilemesin diye iş ayrı iş parçacığında yapılır.
pub(crate) fn guarded(path: &Path, kind: &str, work: impl FnOnce() -> Result<String, String> + Send + 'static) -> Result<String, String> {
    let (send, receive) = mpsc::channel();
    let thread = std::thread::Builder::new().name(kind.to_string()).stack_size(32 * 1024 * 1024).spawn(move || send.send(work()));
    thread.map_err(|e| e.to_string())?;
    let text = match receive.recv_timeout(PATIENCE + Duration::from_secs(30)) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err("okuma çok uzun sürdü".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("dosya bozuk".into()),
    };
    text.map_err(|e| format!("{kind} okunamadı ({}): {e}", path.display()))
}

pub(crate) fn read_document(path: &Path, kind: &str) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(|e| format!("{kind} okunamadı ({}): {e}", path.display()))?.len();
    if size == 0 {
        return Err(format!("{kind} dosyası boş (0 bayt): {}", path.display()));
    }
    if size > MAX_DOCUMENT_BYTES {
        return Err(format!("{kind} boyutu 32 MB sınırını aşıyor ({size} bayt): {}", path.display()));
    }
    fs::read(path).map_err(|e| format!("{kind} okunamadı ({}): {e}", path.display()))
}

/// UTF-8, UTF-16 ve eski Türkçe Windows (1254) dosyalarını çözer; metin değilse `None`.
pub fn decode_text(bytes: &[u8]) -> Option<String> {
    if let Some((encoding, mark)) = encoding_rs::Encoding::for_bom(bytes) {
        return Some(encoding.decode_without_bom_handling(&bytes[mark..]).0.into_owned());
    }
    let head = &bytes[..bytes.len().min(4096)];
    if head.contains(&0) {
        // İşaretsiz UTF-16'da Latin harflerinin bir baytı hep sıfırdır.
        let zeros = |from: usize| head.iter().skip(from).step_by(2).filter(|b| **b == 0).count() * 10 / (head.len() / 2).max(1);
        let encoding = match (zeros(0), zeros(1)) {
            (0..=1, 5..) => encoding_rs::UTF_16LE,
            (5.., 0..=1) => encoding_rs::UTF_16BE,
            _ => return None,
        };
        return Some(encoding.decode_without_bom_handling(bytes).0.into_owned());
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        Err(_) if head.iter().filter(|b| **b < 9 || (14..32).contains(*b)).count() * 50 > head.len() => None,
        Err(_) => Some(encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes).0.into_owned()),
    }
}

/// Office dosyasının (zip) parçaları; açılan toplam boyut sınırlıdır.
pub(crate) struct Package {
    archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    left: u64,
}

impl Package {
    pub(crate) fn open(bytes: Vec<u8>) -> Result<Self, String> {
        // Parolalı Office dosyası zip değil, eski biçimdeki bir kabın içindedir.
        if bytes.starts_with(b"\xD0\xCF\x11\xE0") {
            return Err("parola ile korunuyor ya da eski Office biçiminde; parolasız ve yeni biçimde bir kopyasını ekleyin".into());
        }
        let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        Ok(Self { archive, left: MAX_XML_BYTES })
    }

    pub(crate) fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.archive.file_names().flatten().map(|n| n.into_owned()).collect();
        names.sort();
        names
    }

    pub(crate) fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let entry = self.archive.by_name(name).map_err(|e| format!("{name}: {e}"))?;
        let mut xml = Vec::new();
        entry.take(self.left + 1).read_to_end(&mut xml).map_err(|e| format!("{name}: {e}"))?;
        self.left = self.left.checked_sub(xml.len() as u64).ok_or("açılmış boyutu 64 MB sınırını aşıyor")?;
        Ok(xml)
    }

    /// Parçanın bağlı olduğu öteki parçalar: kimlik → (türün son sözcüğü, zip içindeki yol). Bağlantısı yoksa boş.
    pub(crate) fn relations(&mut self, part: &str) -> Result<HashMap<String, (String, String)>, String> {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = format!("{folder}/_rels/{file}.rels");
        let mut found = HashMap::new();
        if self.archive.index_for_name(&name).is_none() {
            return Ok(found);
        }
        let xml = self.read(&name)?;
        let mut reader = quick_xml::Reader::from_reader(xml.as_slice());
        loop {
            match reader.read_event().map_err(|e| format!("{name}: {e}"))? {
                Event::Start(t) | Event::Empty(t) if t.local_name().as_ref() == "Relationship" => {
                    let (Some(id), Some(kind), Some(target)) = (attribute(&t, "Id"), attribute(&t, "Type"), attribute(&t, "Target")) else { continue };
                    if attribute(&t, "TargetMode").as_deref() != Some("External") {
                        found.insert(id, (kind.rsplit('/').next().unwrap_or("").to_string(), resolve(folder, &target)));
                    }
                }
                Event::Eof => return Ok(found),
                _ => {}
            }
        }
    }
}

/// `ppt/slides` içindeki `../charts/a.xml` bağlantısı `ppt/charts/a.xml` olur.
fn resolve(folder: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { Vec::new() } else { folder.split('/').collect() };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

pub(crate) fn attribute(tag: &BytesStart, name: &str) -> Option<String> {
    let found = tag.attributes().flatten().find(|a| a.key.as_ref() == name)?;
    Some(quick_xml::escape::unescape(&found.value).map_or_else(|_| found.value.to_string(), |v| v.into_owned()))
}

/// `&amp;` ya da `&#160;` gibi bir başvurunun karşılığı.
pub(crate) fn push_reference(r: &quick_xml::events::BytesRef, out: &mut String) {
    match r.resolve_char_ref() {
        Ok(Some(c)) => out.push(c),
        _ => out.push_str(quick_xml::escape::resolve_predefined_entity(r).unwrap_or("")),
    }
}

/// Word belgesinin metni: gövde, tablolar, üst ve alt bilgi, dipnotlar. Başlıklar Markdown başlığı olur, silinmiş metin alınmaz.
pub fn extract_docx_text(path: &Path) -> Result<String, String> {
    let bytes = read_document(path, "DOCX")?;
    let bad = |e: String| format!("DOCX açılamadı ({}): {e}", path.display());
    let mut package = Package::open(bytes).map_err(bad)?;
    let extra = package.names().into_iter().filter(|n| {
        ["header", "footer", "footnotes", "endnotes", "comments"].iter().any(|part| n.strip_prefix("word/").is_some_and(|f| f.starts_with(part) && f.ends_with(".xml")))
    });
    let mut parts = Vec::new();
    for name in std::iter::once("word/document.xml".to_string()).chain(extra) {
        // Her sayfa türünün üst bilgisi ayrı dosyadadır, çoğu birbirinin aynısıdır.
        let text = package.read(&name).and_then(|xml| word_text(&xml)).map_err(bad)?;
        if !text.is_empty() && !parts.contains(&text) {
            parts.push(text);
        }
    }
    let text = parts.join("\n\n").trim().to_string();
    if text.is_empty() { Err(format!("DOCX içinde metin yok: {}", path.display())) } else { Ok(text) }
}

fn word_text(xml: &[u8]) -> Result<String, String> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let (mut out, mut line, mut cells): (String, String, Vec<String>) = Default::default();
    let (mut in_text, mut skipping, mut table_depth, mut heading) = (false, 0usize, 0usize, 0usize);
    loop {
        let event = reader.read_event().map_err(|e| format!("XML bozuk: {e}"))?;
        // Metin kutuları dosyada iki kez durur; eski sürümler için olan `Fallback` kopyası atlanır.
        if skipping > 0 {
            match &event {
                Event::Start(t) if t.name().as_ref() == "mc:Fallback" => skipping += 1,
                Event::End(t) if t.name().as_ref() == "mc:Fallback" => skipping -= 1,
                Event::Eof => break,
                _ => {}
            }
            continue;
        }
        match &event {
            Event::Start(t) | Event::Empty(t) => match t.name().as_ref() {
                "mc:Fallback" if matches!(event, Event::Start(_)) => skipping = 1,
                "w:t" => in_text = matches!(event, Event::Start(_)),
                "w:tab" if !line.is_empty() => line.push(' '),
                "w:br" | "w:cr" => line.push(if table_depth > 0 { ' ' } else { '\n' }),
                "w:noBreakHyphen" => line.push('-'),
                "w:tbl" => table_depth += 1,
                "w:tr" if table_depth == 1 => cells.clear(),
                "w:pStyle" => {
                    let style = attribute(t, "w:val").unwrap_or_default().to_lowercase();
                    let level = style.trim_start_matches(|c: char| !c.is_ascii_digit());
                    if ["heading", "balk", "başlık"].iter().any(|name| style.starts_with(name)) {
                        heading = level.parse().unwrap_or(1).clamp(1, 6);
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_text => line.push_str(t),
            Event::GeneralRef(r) if in_text => push_reference(r, &mut line),
            Event::CData(t) if in_text => line.push_str(t),
            Event::End(t) => match t.name().as_ref() {
                "w:t" => in_text = false,
                "w:p" if table_depth > 0 => line.push(' '),
                "w:p" => {
                    let text = std::mem::take(&mut line);
                    if !text.trim().is_empty() {
                        out.push_str(if out.is_empty() { "" } else { "\n\n" });
                        if heading > 0 {
                            out.push_str(&"#".repeat(heading));
                            out.push(' ');
                        }
                        out.push_str(text.trim());
                    }
                    heading = 0;
                }
                "w:tc" if table_depth == 1 => cells.push(std::mem::take(&mut line).split_whitespace().collect::<Vec<_>>().join(" ")),
                "w:tr" if table_depth == 1 => {
                    if cells.iter().any(|c| !c.is_empty()) {
                        out.push('\n');
                        out.push_str(&cells.join(" | "));
                    }
                    cells.clear();
                }
                "w:tbl" => {
                    table_depth = table_depth.saturating_sub(1);
                    if table_depth == 0 {
                        heading = 0;
                        out.push('\n');
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        if out.len() > MAX_TEXT_BYTES {
            return Err("metni 16 MB sınırını aşıyor".into());
        }
    }
    Ok(out.trim().to_string())
}

/// PDF metni. Parola isteyen, metin katmanı olmayan (taranmış) ve okunamayan dosya açık bir hatadır.
pub fn extract_pdf_text_basic(path: &Path) -> Result<String, String> {
    read_pdf(path, false)
}

/// Aynı metin, her sayfanın başında `--- Sayfa 3 / 12 ---` satırıyla.
pub fn extract_pdf_pages(path: &Path) -> Result<String, String> {
    read_pdf(path, true)
}

fn read_pdf(path: &Path, numbered: bool) -> Result<String, String> {
    let bytes = read_document(path, "PDF")?;
    // Başlık dosyanın ilk 1 KB'ı içinde herhangi bir yerde olabilir.
    if !bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return Err(format!("Geçerli PDF başlığı yok: {}", path.display()));
    }
    guarded(path, "PDF", move || pdf_text(bytes, numbered))
}

fn pdf_text(bytes: Vec<u8>, numbered: bool) -> Result<String, String> {
    let started = Instant::now();
    let document = pdf_oxide::PdfDocument::from_bytes(bytes).map_err(|e| e.to_string())?;
    if document.is_encrypted() && !document.authenticate(b"").unwrap_or(false) {
        return Err("parola ile korunuyor; parolasız bir kopyasını ekleyin".into());
    }
    let pages = document.page_count().map_err(|e| e.to_string())?;
    let mut out = String::new();
    let (mut read, mut failed, mut letters) = (0, 0, 0);
    for page in 0..pages {
        if started.elapsed() > PATIENCE || out.len() > MAX_TEXT_BYTES {
            break;
        }
        read += 1;
        match document.extract_text(page) {
            Ok(text) if !text.trim().is_empty() => {
                out.push_str(if out.is_empty() { "" } else { "\n\n" });
                if numbered {
                    out.push_str(&format!("--- Sayfa {} / {pages} ---\n", page + 1));
                }
                letters += text.chars().filter(|c| c.is_alphanumeric()).count();
                out.push_str(text.trim());
            }
            Ok(_) => {}
            Err(_) => failed += 1,
        }
    }
    if letters < 16 {
        let why = if failed > 0 { format!("{failed} sayfa çözülemedi") } else { "metin katmanı yok, taranmış olabilir; sayfaları resim olarak ekleyin".into() };
        return Err(why);
    }
    if failed > 0 || read < pages {
        out.push_str(&format!("\n\n[Bu belgenin {pages} sayfasından {} tanesi okunabildi.]", read - failed));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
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

    fn sample(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)
    }

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("minus_cikar_{}_{name}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        path
    }

    fn docx(name: &str, parts: &[(&str, String)]) -> std::path::PathBuf {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (part, xml) in parts {
            zip.start_file(*part, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        }
        temp(name, zip.finish().unwrap().get_ref())
    }

    #[test]
    fn word_headings_tables_and_notes_are_read_but_deleted_text_is_not() {
        let body = r#"<w:document><w:body>
            <w:p><w:pPr><w:pStyle w:val="Balk2"/></w:pPr><w:r><w:t>Kazan dairesi</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Basınç </w:t></w:r><w:r><w:t>1,5&#160;bar</w:t></w:r><w:del><w:r><w:delText>SILINMIS</w:delText></w:r></w:del><w:r><w:instrText>HYPERLINK "http://gizli"</w:instrText></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Kalem</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Tutar</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:p><w:r><w:t>Boru</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>55.000</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <mc:AlternateContent><mc:Choice><w:p><w:r><w:t>KUTU</w:t></w:r></w:p></mc:Choice><mc:Fallback><w:p><w:r><w:t>KUTU</w:t></w:r></w:p></mc:Fallback></mc:AlternateContent>
            </w:body></w:document>"#;
        let note = |text: &str| format!("<w:x><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:x>");
        let path = docx("tam.docx", &[("word/document.xml", body.into()), ("word/footnotes.xml", note("dipnot metni")), ("word/header1.xml", note("üst bilgi")), ("word/header2.xml", note("üst bilgi"))]);
        let text = extract_docx_text(&path).unwrap();
        assert!(text.starts_with("## Kazan dairesi\n\nBasınç 1,5\u{a0}bar"), "{text}");
        assert!(text.contains("Kalem | Tutar\nBoru | 55.000"), "{text}");
        assert!(text.contains("dipnot metni") && text.matches("üst bilgi").count() == 1 && text.matches("KUTU").count() == 1, "{text}");
        assert!(!text.contains("SILINMIS") && !text.contains("gizli"), "{text}");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn broken_or_empty_word_files_are_errors() {
        for (name, body) in [("yarim.docx", "<w:document><w:p><w:t>Merhaba</w:t></w:q>"), ("bos.docx", "<w:document/>")] {
            let path = docx(name, &[("word/document.xml", body.into())]);
            assert!(extract_docx_text(&path).is_err(), "{name}");
            let _ = fs::remove_file(path);
        }
        for bytes in [&b""[..], b"zip degil"] {
            let path = temp("kotu.docx", bytes);
            assert!(extract_docx_text(&path).is_err() && extract_pdf_text_basic(&path).is_err());
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn a_word_file_that_unpacks_too_big_is_refused() {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        let block = vec![b' '; 1024 * 1024];
        for _ in 0..=MAX_XML_BYTES / 1024 / 1024 {
            zip.write_all(&block).unwrap();
        }
        let path = temp("bomba.docx", zip.finish().unwrap().get_ref());
        assert!(extract_docx_text(&path).unwrap_err().contains("64 MB"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn pdf_keeps_turkish_letters_and_table_rows() {
        let text = extract_pdf_text_basic(&sample("rapor.pdf")).unwrap();
        assert!(text.contains("Isıtma Sistemi Raporu") && text.contains("İstanbul'daki ığdır ve şırnak"), "{text}");
        assert!(text.lines().any(|l| l.contains("Kazan") && l.contains("90.000")), "tablo satırı bölündü: {text}");
    }

    #[test]
    fn password_scan_and_broken_pdfs_say_why() {
        assert!(extract_pdf_text_basic(&sample("parolali.pdf")).unwrap_err().contains("parola"));
        assert!(extract_pdf_text_basic(&sample("taranmis.pdf")).unwrap_err().contains("taranmış"));
        let path = temp("cop.pdf", b"%PDF-1.7\n1 0 obj << /Type /Catalog (metin gibi gorunen cop veri) >>");
        assert!(extract_pdf_text_basic(&path).is_err());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_pdf_cut_off_at_the_end_is_still_read() {
        let bytes = fs::read(sample("rapor.pdf")).unwrap();
        let path = temp("kesik.pdf", &bytes[..bytes.len() - 400]);
        assert!(extract_pdf_text_basic(&path).unwrap().contains("Kazan"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn text_in_old_and_wide_encodings_is_decoded() {
        let text = "Şırnak'ta ığdır çayı için ölçüm";
        let (windows, ..) = encoding_rs::WINDOWS_1254.encode(text);
        let wide = |mark: &[u8], bytes: fn(u16) -> [u8; 2]| [mark, &text.encode_utf16().flat_map(bytes).collect::<Vec<u8>>()].concat();
        for bytes in [text.as_bytes().to_vec(), windows.to_vec(), [b"\xef\xbb\xbf", text.as_bytes()].concat(), wide(b"\xff\xfe", u16::to_le_bytes), wide(b"", u16::to_le_bytes), wide(b"", u16::to_be_bytes)] {
            assert_eq!(decode_text(&bytes).as_deref(), Some(text));
        }
        assert!(decode_text(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\x01\x02\xff\xfe\x03").is_none());
        assert_eq!(decode_text(b"").as_deref(), Some(""));
    }
}
