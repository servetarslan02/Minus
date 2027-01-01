//! Ortak önek: her sohbette aynı olan sistem istemi + araç listesi motorda bir kez okunur ve sabitlenir.
//! Yeni sohbet yalnızca kendi mesajını okutur.

use super::*;
use super::context_prep::load_system_prompt;
use super::stream_round::{chat_payload, is_model_loading_error};

const WARMUP_LIMIT: Duration = Duration::from_secs(300);

/// Motorda şu an sabit duran önekin özeti. Motor aynı anda tek önek tutar.
static PINNED: Mutex<Option<u64>> = Mutex::new(None);

fn pinned() -> std::sync::MutexGuard<'static, Option<u64>> {
    PINNED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Strata düşünme kapalıyken seviyeyi istemin başına, açıkken sonuna yazar; ikisinin öneki ayrıdır.
fn hash_of(system: &str, tools: &Value, thinking: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    system.hash(&mut h);
    tools.to_string().hash(&mut h);
    thinking.hash(&mut h);
    h.finish()
}

/// İsteğin öneki motorda yoksa sabitlenmesini ister. Zaten sabitse alan eklenmez: Strata, sabitleme isteyen
/// istekte yerini aldığı sohbeti saklamaz ve o sohbete dönüş baştan okunur.
pub(super) fn request_pin(payload: &mut Value, tools: &Value) -> Option<u64> {
    let first = payload.pointer("/messages/0")?;
    if first["role"] != "system" {
        return None;
    }
    let hash = hash_of(first["content"].as_str()?, tools, payload["chat_template_kwargs"]["enable_thinking"] != false);
    if *pinned() != Some(hash) {
        payload["strata_prefix"] = json!({ "messages": 1 });
    }
    Some(hash)
}

/// Yanıttaki önbellek sayısıyla kaydı doğrular. Önekten ötesi zaten önbellekteyse Strata sabitleme isteğini uygulamaz.
/// Önekin tamamı bulunamadıysa motor onu kaybetmiştir; sonraki istek yeniden sabitler.
pub(super) fn confirm(hash: u64, was_requested: bool, cached_tokens: u64, prefix_tokens: u64) {
    let held = if was_requested {
        cached_tokens * 100 <= prefix_tokens * 105
    } else {
        cached_tokens * 100 >= prefix_tokens * 85
    };
    *pinned() = held.then_some(hash);
}

/// Önekin gerçek token sayısı: tahminler, motorun bildirdiği toplam istem uzunluğuna oranlanır.
pub(super) fn prefix_tokens(messages: &[Value], tools: &Value, prompt_tokens: u64) -> u64 {
    let tools = estimate_tokens(&tools.to_string()) as u64;
    let prefix = estimate_messages_tokens(messages.get(..1).unwrap_or_default()) as u64 + tools;
    let total = estimate_messages_tokens(messages) as u64 + tools;
    prompt_tokens * prefix / total.max(1)
}

/// Motor kapandı ya da yeniden açıldı.
pub(crate) fn forget() {
    *pinned() = None;
}

/// Yeni açılan Strata hazır olunca ortak öneki arka planda okutur; ilk mesaj soğuk okumayı beklemez.
pub(crate) fn spawn_warmup(state: Arc<AppState>) {
    super::tool_runner::forget_blind_models();
    forget();
    tokio::spawn(async move {
        let tools = builtin_agent_tools_schema();
        let (model, ..) = read_active_model_from_yaml(&state.paths.qwen_yaml);
        let effort = default_reasoning_effort(&state, &model);
        let system = load_system_prompt(&state).await;
        let base = format!("http://127.0.0.1:{}", state.paths.strata_port);
        let messages = [json!({ "role": "system", "content": system }), json!({ "role": "user", "content": "." })];
        let mut payload = chat_payload(&model, &messages, &tools, &effort);
        payload["max_tokens"] = json!(1);
        let started = std::time::Instant::now();
        while started.elapsed() < WARMUP_LIMIT && is_strata_managed_by_minus(&state) {
            {
                let _turn = local_backend_turn_lock(&base).lock_owned().await;
                let Some(hash) = request_pin(&mut payload, &tools) else { return };
                if payload.get("strata_prefix").is_none() {
                    return;
                }
                if let Ok(resp) = send_llama_chat_stream(&state.http, &base, &payload).await {
                    let code = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    if code.is_success() {
                        confirm(hash, true, 0, 0);
                        return;
                    }
                    if !is_model_loading_error(code.as_u16(), &body) {
                        eprintln!("[minus-chat] ortak önek ısıtılamadı ({code}): {body}");
                        return;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_is_pinned_once_and_again_after_the_engine_loses_it() {
        let tools = json!([{ "name": "read_file" }]);
        let request = |system: &str| {
            let mut payload = json!({ "messages": [{ "role": "system", "content": system }, { "role": "user", "content": "a" }] });
            let hash = request_pin(&mut payload, &tools).unwrap();
            (hash, payload.get("strata_prefix").is_some())
        };
        forget();
        let (hash, asked) = request("kurallar");
        assert!(asked);
        confirm(hash, asked, 0, 7000);
        assert!(!request("kurallar").1, "sabit önek yeniden istenmemeli");
        assert!(request("yeni kurallar").1, "değişen önek sabitlenmeli");
        confirm(hash, false, 7900, 7000);
        assert!(!request("kurallar").1);
        confirm(hash, false, 0, 7000);
        assert!(request("kurallar").1, "motor öneki kaybettiyse yeniden sabitlenmeli");
        confirm(hash, true, 7900, 7000);
        assert!(request("kurallar").1, "sohbetin kendi önbelleğinden sürdüyse önek sabitlenmemiştir");
        confirm(hash, true, 3400, 7000);
        assert!(!request("kurallar").1);
        let mut off = json!({ "messages": [{ "role": "system", "content": "kurallar" }], "chat_template_kwargs": { "enable_thinking": false } });
        assert_ne!(request_pin(&mut off, &tools), Some(hash), "düşünme kapalıyken önek farklıdır");
        assert!(request_pin(&mut json!({ "messages": [{ "role": "user", "content": "a" }] }), &tools).is_none());
        forget();
    }
}
