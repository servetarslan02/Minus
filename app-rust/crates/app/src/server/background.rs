//! Sunucuyla birlikte açılan arka plan işleri: yerel model, embedding sunucusu, zamanlanmış görevler ve bakım.

use super::*;
use minus_scheduler::ScheduledTask;

const MAINTENANCE_EVERY_TICKS: u64 = 360;

fn env_is_on(key: &str) -> bool {
    env::var(key).is_ok_and(|v| v == "1")
}

pub(super) fn spawn_all(state: &Arc<AppState>) {
    if !env_is_on("MINUS_WEB_NO_AUTO_LLAMA") {
        tokio::spawn(start_local_model(state.clone()));
    }
    tokio::spawn(engine_watch::run(state.clone()));
    // İşlemciyi boşuna meşgul etmesin diye varsayılan olarak kapalıdır; arayüzden de açılabilir.
    if env_is_on("MINUS_AUTO_EMBED") {
        let st = state.clone();
        tokio::task::spawn_blocking(move || start_embedding_server(&st.paths, &st.supervisor));
    }
    spawn_kaggle_startup_notifier(state.clone());
    crate::memory::index_in_background(crate::memory::Memory::new(&state.paths));
    tokio::spawn(run_schedule(state.paths.clone()));
}

/// Etkin model `modeller.ini` içinde tanımlı bir llama.cpp modeliyse onu açar.
/// Strata modelini kullanıcı açar; Minus açık Strata'ya kendiliğinden bağlanır.
async fn start_local_model(state: Arc<AppState>) {
    let st = state.clone();
    let started = tokio::task::spawn_blocking(move || {
        if llama_model_to_start(&st.paths).is_none() {
            return false;
        }
        let res = start_llama_server(&st);
        if let Some(e) = res.get("error").and_then(|v| v.as_str()) {
            eprintln!("[minus] llama-server açılamadı: {e}");
        }
        port_open(st.paths.llama_port)
    });
    if started.await.unwrap_or(false) {
        load_active_llama_model(state).await;
    }
}

/// Etkin modeli açık llama-server'a yükletir; ilk mesaj yüklemeyi beklemez.
pub(super) async fn load_active_llama_model(state: Arc<AppState>) {
    let st = state.clone();
    let model = tokio::task::spawn_blocking(move || llama_model_to_start(&st.paths)).await;
    let Some(model) = model.ok().flatten() else { return };
    let loaded = state
        .http
        .post(format!("{}/models/load", state.paths.llama_base()))
        .json(&json!({ "model": model }))
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .and_then(|r| r.error_for_status());
    if let Err(e) = loaded {
        eprintln!("[minus] '{model}' modeli yüklenemedi: {e}");
    }
}

fn llama_model_to_start(paths: &AppPaths) -> Option<String> {
    let config = ModelConfig::load(&paths.qwen_yaml);
    let active = config.active_model();
    if config.provider(active).is_some_and(|p| p.eq_ignore_ascii_case("strata")) {
        return None;
    }
    let sections = parse_ini_sections(&fs::read_to_string(&paths.modeller_ini).unwrap_or_default());
    sections
        .iter()
        .find(|(name, keys)| {
            // `model` bir adresse motor zaten başka yerde çalışıyordur.
            name.eq_ignore_ascii_case(active) && keys.get("model").is_some_and(|path| !path.contains("://"))
        })
        .map(|(name, _)| name.clone())
}

async fn run_schedule(paths: AppPaths) {
    tokio::time::sleep(Duration::from_secs(15)).await;
    let mut interval = tokio::time::interval(Duration::from_secs(60));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ticks: u64 = 0;
    loop {
        interval.tick().await;
        // İlk bakım açılıştan hemen sonra, kalanı altı saatte bir. Sohbet sürerken sıra ona aittir.
        let admission = crate::v4::engine::global_admission().clone();
        if ticks > 0 && admission.should_preempt_low() {
            continue;
        }
        let _permit = admission.acquire_low().await;
        let run_maintenance = ticks.is_multiple_of(MAINTENANCE_EVERY_TICKS);
        ticks += 1;
        let p = paths.clone();
        let done = tokio::task::spawn_blocking(move || {
            if run_maintenance {
                crate::v4::system::run_auto_maintenance(&p);
            }
            tick_due_tasks(&p.data_dir, |task| run_scheduled_task(&p, task));
        })
        .await;
        if let Err(e) = done {
            eprintln!("[minus] zamanlanmış iş turu yarıda kaldı: {e}");
        }
    }
}

fn run_scheduled_task(paths: &AppPaths, task: &ScheduledTask) -> Result<String, String> {
    let payload = serde_json::from_str::<Value>(&task.payload_json).unwrap_or_default();
    let text = |key: &str| payload.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    match task.action_kind.as_str() {
        "rag_sync" => {
            let root = text("root")
                .or_else(|| text("prompt"))
                .map_or_else(|| paths.notes_dir.clone(), PathBuf::from);
            if is_protected_windows_path(&root) {
                return Err("Güvenlik engeli: korumalı dizinde cron rag_sync çalıştırılamaz.".into());
            }
            RagStore::new(&paths.data_dir).sync_folder(&root).map(|res| res.to_string())
        }
        "prompt" => {
            let prompt = text("prompt").ok_or("Prompt içeriği boş.")?;
            let id = GenerationRunStore::new(&paths.data_dir).enqueue_prompt("default", prompt)?;
            Ok(format!("Kuyruğa eklendi (#{id}): {prompt}"))
        }
        "health" => {
            let store = paths.data_dir.join("veri");
            let report: Map<String, Value> = [
                ("session.db", paths.session_db.clone()),
                ("memory.db", paths.memory_db.clone()),
                ("rag.db", store.join("rag.db")),
                ("scheduled_tasks.db", store.join("scheduled_tasks.db")),
            ]
            .into_iter()
            .map(|(label, p)| {
                let bytes = fs::metadata(&p).map(|m| m.len()).ok();
                (label.to_string(), json!({ "exists": bytes.is_some(), "bytes": bytes.unwrap_or(0) }))
            })
            .collect();
            Ok(json!({ "ok": true, "dbs": report }).to_string())
        }
        other => Err(format!("Bilinmeyen görev türü: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_defined_llama_model_is_started() {
        let dir = std::env::temp_dir().join(format!("minus-autostart-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut paths = AppPaths::from_env();
        paths.qwen_yaml = dir.join("qwen4.yaml");
        paths.modeller_ini = dir.join("modeller.ini");
        fs::write(&paths.modeller_ini, "[*]\nctx-size = 4096\n[Yerel]\nmodel = C:\\m\\a.gguf\n").unwrap();
        let started = |provider: &str, model: &str| {
            let yaml = format!("models:\n  {model}:\n    provider: {provider}\nagents:\n  minus:\n    model: {model}\n");
            fs::write(&paths.qwen_yaml, yaml).unwrap();
            llama_model_to_start(&paths)
        };
        assert_eq!(started("llama", "yerel").as_deref(), Some("Yerel"));
        assert_eq!(started("strata", "yerel"), None);
        assert_eq!(started("llama", "tanimsiz"), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
