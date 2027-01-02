//! MCP yanıtını metne ve resme çevirir.

use super::*;

/// Köprülerin modele verdiği metnin üst sınırı (karakter).
pub(super) const BRIDGE_TEXT_MAX: usize = 14000;

/// Uzun metni kısaltır ama sondaki resim bağlantılarını düşürmez; modele giden resim bu bağlantıdan bulunur.
pub(super) fn cut_keeping_images(text: &str) -> String {
    if text.chars().count() <= BRIDGE_TEXT_MAX {
        return text.to_string();
    }
    let cut = truncate_utf8_chars(text, BRIDGE_TEXT_MAX);
    let lost = text.lines().filter(|l| l.starts_with("![") && !cut.contains(l)).collect::<Vec<_>>().join("\n");
    if lost.is_empty() { cut } else { format!("{cut}\n{lost}") }
}

pub(super) const MAX_MCP_IMAGE_B64_BYTES: usize = 28 * 1024 * 1024;

pub(in super::super) static MCP_IMAGE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(super) fn save_mcp_image_bytes(
    home: &FileHome,
    bytes: &[u8],
    mime: &str,
    explicit_path: Option<&str>,
    file_prefix: &str,
) -> Result<std::path::PathBuf, String> {
    let ext = if mime.contains("jpeg") || mime.contains("jpg") {
        "jpg"
    } else if mime.contains("webp") {
        "webp"
    } else {
        "png"
    };
    let ts = minus_core::since_epoch(std::time::SystemTime::now()).as_millis();
    let seq = MCP_IMAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out_path = resolve_safe_mcp_output_path(home, explicit_path, format!("{file_prefix}_{ts}_{seq}.{ext}"))?;
    std::fs::write(&out_path, bytes).map_err(|e| format!("Dosya yazılamadı: {e}"))?;
    Ok(out_path)
}

/// MCP yanıtını modele verilecek metne çevirir: görseller dosyaya yazılıp bağlantısı verilir, gömülü belgeler metin olur.
pub(in super::super) fn mcp_content_text(home: &FileHome, val: &Value, explicit_save: Option<&str>, file_prefix: &str, img_label: &str) -> String {
    let text = |item: &Value, field: &str| item.pointer(field).and_then(Value::as_str).map(String::from);
    let image = |b64: &str, mime: &str| -> Result<String, String> {
        if b64.len() > MAX_MCP_IMAGE_B64_BYTES {
            return Err(format!("{img_label} boyutu üst sınırı aşıyor (en fazla 20 MiB)."));
        }
        let bytes = crate::v4::extras::decode_base64_simple(b64).map_err(|e| format!("{img_label} base64 çözülemedi: {e}"))?;
        let saved = save_mcp_image_bytes(home, &bytes, mime, explicit_save, file_prefix).map_err(|e| format!("{img_label} kaydedilemedi: {e}"))?;
        Ok(format!("{img_label} kaydedildi: {0}\n\n![{img_label}]({0})", saved.display()))
    };
    let parts: Vec<String> = val["content"].as_array().into_iter().flatten().filter_map(|item| match item["type"].as_str() {
        Some("image") => Some(image(item["data"].as_str().unwrap_or_default(), item["mimeType"].as_str().unwrap_or("image/png")).unwrap_or_else(|e| format!("Hata: {e}"))),
        Some("resource") if item["resource"]["blob"].is_string() && item["resource"]["mimeType"].as_str().is_some_and(|m| m.starts_with("image/")) => {
            let file = &item["resource"];
            Some(image(file["blob"].as_str().unwrap_or_default(), file["mimeType"].as_str().unwrap_or_default()).unwrap_or_else(|e| format!("Hata: {e}")))
        }
        Some("resource") => text(item, "/resource/text").or_else(|| Some(format!("[gömülü dosya: {}]", text(item, "/resource/uri")?))),
        Some("resource_link") => Some(format!("{}: {}", text(item, "/name").unwrap_or_default(), text(item, "/uri")?)),
        kind => text(item, "/text").or_else(|| Some(format!("[{} içerik döndü]", kind?))),
    }).collect();
    if !parts.is_empty() {
        return parts.join("\n");
    }
    let value = val.get("structuredContent").or_else(|| val.get("content").is_none().then_some(val));
    value.and_then(|v| serde_json::to_string_pretty(v).ok()).unwrap_or_default()
}

pub(super) fn is_error_result(val: &Value) -> bool {
    val["isError"] == json!(true)
}

#[derive(Clone, Debug)]
pub(in super::super) struct ToolExecResult {
    pub(in super::super) stdout: String,
    pub(in super::super) stderr: String,
    pub(in super::super) exit_code: Option<i32>,
    pub(in super::super) is_error: bool,
    pub(in super::super) duration_ms: u64,
    pub(in super::super) combined: String,
    pub(in super::super) cached: bool,
    /// Aracın dosyalara yaptıkları (`file_changes.rs`); yalnız arayüze gider, modele verilmez.
    pub(in super::super) file_changes: Vec<Value>,
}

impl ToolExecResult {
    pub(in super::super) fn error_only(msg: String, duration_ms: u64) -> Self {
        Self {
            stdout: String::new(),
            stderr: msg.clone(),
            exit_code: Some(1),
            is_error: true,
            duration_ms,
            combined: msg,
            cached: false,
            file_changes: Vec::new(),
        }
    }

    /// Sonucu metninden tahmin etmeden başarılı sayar (`Result` döndüren çağrılar için).
    pub(in super::super) fn success(txt: String, duration_ms: u64) -> Self {
        Self {
            stdout: txt.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            is_error: false,
            duration_ms,
            combined: txt,
            cached: false,
            file_changes: Vec::new(),
        }
    }

    pub(in super::super) fn from_cached_text(txt: String, duration_ms: u64) -> Self {
        let mut r = Self::from_text(txt, duration_ms);
        r.cached = true;
        r
    }

    pub(in super::super) fn from_text(txt: String, duration_ms: u64) -> Self {
        let trimmed = txt.trim_start();
        let is_err = trimmed.starts_with("Hata:")
            || trimmed.starts_with("Error:")
            || trimmed.starts_with("ERROR:")
            || trimmed.starts_with("Okuma hatası")
            || trimmed.starts_with("Yazma hatası")
            || trimmed.starts_with("Güvenlik engeli")
            || trimmed.starts_with("Bağlantı hatası")
            || trimmed.starts_with("Sayfa okuma hatası")
            || trimmed.starts_with("Unity MCP hatası")
            || trimmed.starts_with("Playwright aracı hatası")
            || trimmed.starts_with("Playwright MCP başlatma hatası")
            || trimmed.starts_with("Terminator hatası")
            || trimmed.starts_with("Terminator MCP hatası")
            || trimmed.starts_with("Sculta hatası")
            || trimmed.starts_with("AST hatası")
            || trimmed.starts_with("Beceri hatası")
            || trimmed.starts_with("Beceri yazma hatası")
            || trimmed.starts_with("Dizin okuma hatası")
            || trimmed.starts_with("Düzenleme hatası")
            || trimmed.starts_with("Tarayıcı açma hatası")
            || trimmed.starts_with("RAG hatası")
            || trimmed.starts_with("Araç hatası")
            || trimmed.starts_with("Çalıştırma hatası");
        Self {
            stdout: if is_err { String::new() } else { txt.clone() },
            stderr: if is_err { txt.clone() } else { String::new() },
            exit_code: Some(if is_err { 1 } else { 0 }),
            is_error: is_err,
            duration_ms,
            combined: txt,
            cached: false,
            file_changes: Vec::new(),
        }
    }
}
