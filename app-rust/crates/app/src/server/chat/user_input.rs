//! Kullanıcının iletisi ve resimleri kaydedilmeden önce hazırlanır.

use super::*;

pub(super) const MAX_USER_IMAGE_BYTES: usize = 8 * 1024 * 1024;

pub(super) fn validate_image_data_url(raw: &str) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let rest = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,", "data:image/gif;base64,"]
        .iter()
        .find_map(|p| trimmed.strip_prefix(p))
        .ok_or_else(|| "Geçersiz image_data_url: yalnızca data:image/(png|jpeg|webp|gif);base64, desteklenir.".to_string())?;
    let max_b64_len = (MAX_USER_IMAGE_BYTES / 3 + 1) * 4 + 4;
    if rest.len() > max_b64_len {
        return Err("Görsel boyutu 8 MB sınırını aşıyor.".to_string());
    }
    let decoded = B64_STD
        .decode(rest)
        .map_err(|_| "Geçersiz base64 görsel verisi.".to_string())?;
    if decoded.is_empty() || decoded.len() > MAX_USER_IMAGE_BYTES {
        return Err("Görsel boyutu 1..8 MB aralığında olmalıdır.".to_string());
    }
    Ok(())
}

/// Gönderilen görseli sohbetin klasörüne yazar. Veritabanına yalnızca yolu girer: görsel uygulama yeniden açılınca da
/// bulunur, sohbet kaydı şişmez ve görsel göremeyen bir modele geçince eski mesajlar hata vermez.
pub(super) fn save_user_image(state: &AppState, sid: &str, data_url: &str) -> Option<PathBuf> {
    use base64::Engine as _;
    let (kind, data) = data_url.trim().strip_prefix("data:image/")?.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    let path = session_sandbox_dir(&state.paths.root, sid)?.join("gorseller").join(format!("{}.{}", now_ms(), if kind == "jpeg" { "jpg" } else { kind }));
    minus_core::write_atomic(&path, &bytes).map_err(|e| eprintln!("[minus-chat] görsel saklanamadı ({}): {e}", path.display())).ok()?;
    Some(path)
}

/// `messages` sonundaki mesaj zaten `role: "user"` ise metni içine birleştirir (string veya multimodal dizi);
/// aksi halde yeni bir `role: "user"` mesajı ekler (ardışık `user/user` HTTP 400 hatasını önler).
pub(super) fn append_user_message_merged(messages: &mut Vec<Value>, text: &str) {
    if messages
        .last()
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("user")
        && let Some(last) = messages.last_mut()
    {
        if let Some(existing) = last.get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
            last["content"] = json!(format!("{existing}\n\n{text}"));
            return;
        }
        if let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut()) {
            arr.push(json!({ "type": "text", "text": format!("\n\n{text}") }));
            return;
        }
    }
    messages.push(json!({ "role": "user", "content": text }));
}

pub(super) fn append_user_multimodal_merged(messages: &mut Vec<Value>, text: &str, image_data_url: &str) {
    if messages
        .last()
        .and_then(|m| m.get("role"))
        .and_then(|v| v.as_str())
        == Some("user")
        && let Some(last) = messages.last_mut()
    {
        if let Some(existing) = last.get("content").and_then(|v| v.as_str()).map(|s| s.to_string()) {
            let mut parts = vec![json!({ "type": "text", "text": existing })];
            if !text.is_empty() {
                parts.push(json!({ "type": "text", "text": text }));
            }
            parts.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
            last["content"] = json!(parts);
            return;
        }
        if let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut()) {
            if !text.is_empty() {
                arr.push(json!({ "type": "text", "text": text }));
            }
            arr.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
            return;
        }
    }
    let mut parts: Vec<Value> = Vec::new();
    if !text.is_empty() {
        parts.push(json!({ "type": "text", "text": text }));
    }
    parts.push(json!({ "type": "image_url", "image_url": { "url": image_data_url } }));
    messages.push(json!({ "role": "user", "content": parts }));
}
