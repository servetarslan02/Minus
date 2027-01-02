//! Araç sonuçlarının geçmişe eklenmesi.

use super::*;

/// Araç sonuçlarını geçmişe ekler; açılan ve üretilen görselleri modele gösterir.
#[allow(clippy::too_many_arguments)]
pub(super) async fn append_results(state_bg: &Arc<AppState>, session_id: &str, request_model: &str, cloud_provider: Option<&minus_agent::cloud::CloudProviderConfig>, ctx_size: u64, messages: &mut Vec<Value>, db_tool_history: &mut Vec<Value>, tool_msgs: Vec<Value>, mut outside_images: Vec<PathBuf>) {
    let mut allowed_image_roots: Vec<PathBuf> = Vec::new();
    if let Ok(c) = std::fs::canonicalize(&state_bg.paths.root) {
        allowed_image_roots.push(c);
    }
    if let Some(sb) = session_sandbox_dir(&state_bg.paths.root, session_id)
        && let Ok(c) = std::fs::canonicalize(&sb)
        && !allowed_image_roots.contains(&c)
    {
        allowed_image_roots.push(c);
    }
    let mut tool_image_paths: Vec<PathBuf> = Vec::new();
    let screen = newest_screen_image(&tool_msgs, &allowed_image_roots);
    for tm in tool_msgs {
        // Modelin `read_file` ile açtığı görsel bilgisayarın neresinde olursa olsun gösterilir. Okuduğu bir
        // metnin içinde anılan görsel ise yalnızca çalışma alanındaysa eklenir.
        let tm_name = tm.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if tm_name == tool::READ_FILE
            && let Some(txt) = tm.get("content").and_then(|v| v.as_str()) {
                let opened = txt.starts_with(crate::server::tools_fs::IMAGE_OPENED);
                collect_markdown_image_paths(txt, (!opened).then_some(&allowed_image_roots), &mut tool_image_paths);
            }
        db_tool_history.push(tm.clone());
        // `load_session_messages` aynı alanları yükler; fark olursa yeniden açılan sohbet önbellekten sürmez.
        messages.push(json!({
            "role": "tool",
            "tool_call_id": tm.get("tool_call_id").cloned().unwrap_or(Value::Null),
            "name": tm_name,
            "content": tm.get("content").cloned().unwrap_or(json!(""))
        }));
    }
    if !tool_image_paths.is_empty() {
        if sees_no_images(request_model) {
            append_user_message_merged(messages, NO_VISION_NOTE);
        } else if let Some(vision_msg) = build_tool_images_user_message(&tool_image_paths) {
            messages.push(vision_msg);
        }
    }
    outside_images.retain(|p| allowed_image_roots.iter().any(|root| p.starts_with(root)));
    if !outside_images.is_empty() {
        if sees_no_images(request_model) {
            append_user_message_merged(messages, NO_VISION_NOTE);
        } else {
            let local = cloud_provider.is_none();
            let message = tokio::task::spawn_blocking(move || outside_images_message(outside_images, local)).await;
            messages.extend(message.ok());
            drop_old_screens(messages, ctx_size);
        }
    }
    if let Some(path) = screen {
        if sees_no_images(request_model) {
            append_user_message_merged(messages, NO_VISION_NOTE);
        } else if let Some(shot) = build_tool_images_user_message(&[path]) {
            messages.push(as_screen_message(shot));
            drop_old_screens(messages, ctx_size);
        }
    }
}
