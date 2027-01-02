//! Sunucuyla birlikte açılan arka plan işleri: yerel model, embedding sunucusu, zamanlanmış görevler ve bakım.

use super::*;
use minus_scheduler::{DueTask, ScheduledTask, ScheduledTaskStore};
use std::time::Instant;

/// Açılışın yoğun anı geçsin.
const SETTLE: Duration = Duration::from_secs(15);
const MAINTENANCE_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Zamanlanmış komutun çalışan modeli ve boş sırayı bekleme sınırı.
const WAIT_FOR_MODEL: Duration = Duration::from_secs(30 * 60);
const RETRY_EVERY: Duration = Duration::from_secs(5);
const MAX_TURN: Duration = Duration::from_secs(2 * 3600);

fn env_is_on(key: &str) -> bool {
    env::var(key).is_ok_and(|v| v == "1")
}

pub(super) fn spawn_all(state: &Arc<AppState>) {
    if !env_is_on("MINUS_WEB_NO_AUTO_LLAMA") {
        tokio::spawn(start_local_model(state.clone()));
    }
    tokio::spawn(engine_watch::run(state.clone()));
    tokio::spawn(free_idle_browser(state.clone()));
    // İşlemciyi boşuna meşgul etmesin diye varsayılan olarak kapalıdır; arayüzden de açılabilir.
    if env_is_on("MINUS_AUTO_EMBED") {
        let st = state.clone();
        tokio::task::spawn_blocking(move || start_embedding_server(&st.paths, &st.supervisor));
    }
    spawn_kaggle_startup_notifier(state.clone());
    crate::memory::index_in_background(crate::memory::Memory::new(&state.paths));
    tokio::spawn(run_schedule(state.clone()));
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

/// Sohbet sıra beklerken başlamaz; başladıktan sonra da sohbeti bekletmez.
async fn wait_for_chat_queue() {
    drop(crate::v4::engine::global_admission().acquire_low().await);
}

async fn run_maintenance(paths: AppPaths) {
    loop {
        wait_for_chat_queue().await;
        let p = paths.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || crate::v4::system::run_auto_maintenance(&p)).await {
            eprintln!("[minus] otomatik bakım yarıda kaldı: {e}");
        }
        tokio::time::sleep(MAINTENANCE_EVERY).await;
    }
}

/// Her dakikanın başında zamanı gelen görevleri başlatır. Görevler birbirini ve saati bekletmez.
async fn run_schedule(state: Arc<AppState>) {
    tokio::time::sleep(SETTLE).await;
    tokio::spawn(run_maintenance(state.paths.clone()));
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    let opened = store.clone();
    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || opened.close_interrupted()).await {
        eprintln!("[minus] yarım kalan görevler kapatılamadı: {e}");
    }
    loop {
        let due = store.clone();
        match tokio::task::spawn_blocking(move || due.take_due(now_ms())).await {
            Ok(Ok(due)) => {
                for task in due {
                    launch(&state, &store, task);
                }
            }
            Ok(Err(e)) => eprintln!("[minus] zamanlanmış görevler okunamadı: {e}"),
            Err(e) => eprintln!("[minus] zamanlanmış iş turu yarıda kaldı: {e}"),
        }
        let to_next_minute = 60_000 - now_ms().rem_euclid(60_000);
        tokio::time::sleep(Duration::from_millis(to_next_minute as u64 + 20)).await;
    }
}

fn launch(state: &Arc<AppState>, store: &ScheduledTaskStore, task: DueTask) {
    let (state, store) = (state.clone(), store.clone());
    tokio::spawn(async move {
        let result = run_scheduled_task(&state, &store, &task.task).await;
        let _ = tokio::task::spawn_blocking(move || task.finish(result)).await;
    });
}

/// Görevi zamanını beklemeden başlatır; sonucu beklemez, geçmişe yazılır.
pub(crate) async fn run_task_now(state: &Arc<AppState>, id: i64) -> Result<(), String> {
    let store = ScheduledTaskStore::new(&state.paths.data_dir);
    let taking = store.clone();
    let task = tokio::task::spawn_blocking(move || taking.take_now(id)).await.map_err(|e| e.to_string())??;
    launch(state, &store, task);
    Ok(())
}

async fn run_scheduled_task(state: &Arc<AppState>, store: &ScheduledTaskStore, task: &ScheduledTask) -> Result<String, String> {
    let payload = serde_json::from_str::<Value>(&task.payload_json).unwrap_or_default();
    let text = |key: &str| payload.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    match task.action_kind.as_str() {
        "rag_sync" => {
            let root = text("root").or_else(|| text("prompt")).map_or_else(|| state.paths.notes_dir.clone(), PathBuf::from);
            if is_protected_windows_path(&root) {
                return Err("Güvenlik engeli: korumalı dizinde cron rag_sync çalıştırılamaz.".into());
            }
            wait_for_chat_queue().await;
            RagStore::new(&state.paths.data_dir).sync_folder_async(&root).await.map(|res| res.to_string())
        }
        "prompt" => run_prompt_task(state, store, task, text("prompt").ok_or("Prompt içeriği boş.")?).await,
        "health" => {
            let paths = state.paths.clone();
            tokio::task::spawn_blocking(move || check_databases(&paths)).await.map_err(|e| e.to_string())?
        }
        other => Err(format!("Bilinmeyen görev türü: {other}")),
    }
}

/// Bütün veritabanlarını SQLite'ın kendi denetiminden geçirir.
fn check_databases(paths: &AppPaths) -> Result<String, String> {
    let mut files = vec![paths.session_db.clone(), paths.memory_db.clone()];
    files.extend(fs::read_dir(paths.data_dir.join("veri")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "db")));
    files.sort();
    files.dedup();
    let mut healthy = true;
    let report: Map<String, Value> = files
        .iter()
        .filter(|p| p.exists())
        .map(|p| {
            let state = open_sqlite_ro(p).and_then(|conn| conn.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))).unwrap_or_else(|e| e.to_string());
            healthy &= state == "ok";
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (name, json!({ "check": state, "bytes": fs::metadata(p).map_or(0, |m| m.len()) }))
        })
        .collect();
    let report = json!({ "ok": healthy, "dbs": report }).to_string();
    if healthy { Ok(report) } else { Err(report) }
}

/// Komutu görevin kendi sohbetinde gerçek bir tur olarak çalıştırır ve yanıtını döner.
/// Aynı anda tek görev modele gider; süren sohbetler bölünmez, model kapalıysa bir süre beklenir.
async fn run_prompt_task(state: &Arc<AppState>, store: &ScheduledTaskStore, task: &ScheduledTask, prompt: &str) -> Result<String, String> {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ONE_AT_A_TIME.lock().await;
    let sid = task_session(state, store, task).await?;
    let body = json!({ "content": prompt });
    let deadline = Instant::now() + WAIT_FOR_MODEL;
    let job = loop {
        let refused = if chat_is_active(state) {
            (StatusCode::CONFLICT, Json(json!({ "error": "Başka bir sohbet sürüyordu, görev sıra bulamadı." }))).into_response()
        } else {
            match start_turn(state, &sid, &body, TurnStart::OnlyIfIdle).await {
                Ok(job) => break job,
                Err(refused) => refused,
            }
        };
        let may_pass = matches!(refused.status(), StatusCode::CONFLICT | StatusCode::SERVICE_UNAVAILABLE);
        if !may_pass || Instant::now() >= deadline {
            let bytes = axum::body::to_bytes(refused.into_body(), 64 * 1024).await.unwrap_or_default();
            let error = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v.get("error")?.as_str().map(String::from));
            return Err(error.unwrap_or_else(|| "Sohbet turu başlatılamadı.".into()));
        }
        tokio::time::sleep(RETRY_EVERY).await;
    };
    if tokio::time::timeout(MAX_TURN, turn_finished(&job)).await.is_err() {
        job.inner.locked().cancelled = true;
        job.notify.notify_waiters();
        return Err("Görev süre sınırını aştığı için durduruldu.".into());
    }
    if let Some(error) = turn_error(&job) {
        return Err(error);
    }
    let db = state.paths.session_db.clone();
    let answer = tokio::task::spawn_blocking(move || last_answer(&db, &sid)).await.unwrap_or_default();
    if answer.is_empty() { Err("Model boş yanıt verdi.".into()) } else { Ok(answer) }
}

fn chat_is_active(state: &AppState) -> bool {
    let streams = state.active_streams.locked();
    streams.values().any(|turn| !turn.inner.locked().done)
}

async fn turn_finished(job: &StreamJob) {
    loop {
        let notified = job.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if job.inner.locked().done {
            return;
        }
        notified.await;
    }
}

fn turn_error(job: &StreamJob) -> Option<String> {
    let turn = job.inner.locked();
    if turn.cancelled {
        return Some("Yanıt yarıda durduruldu.".into());
    }
    turn.events.iter().rev().find_map(|event| {
        let event: Value = serde_json::from_slice(event.strip_prefix(b"data: ")?).ok()?;
        (event["type"] == "error").then(|| event["error"].as_str().unwrap_or("Yanıt hatayla bitti.").to_string())
    })
}

fn last_answer(db: &Path, sid: &str) -> String {
    let newest = open_sqlite_ro(db).and_then(|conn| {
        conn.query_row("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position DESC, id DESC LIMIT 1", [sid], |r| r.get::<_, String>(0))
    });
    newest
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(|message| message["role"] == "assistant")
        .and_then(|message| message["content"].as_str().map(|text| text.trim().to_string()))
        .unwrap_or_default()
}

/// Görevin sohbeti; yoksa ya da silindiyse görevin adıyla yenisi açılır.
async fn task_session(state: &Arc<AppState>, store: &ScheduledTaskStore, task: &ScheduledTask) -> Result<String, String> {
    let (db, sid) = (state.paths.session_db.clone(), task.session_id.clone());
    if tokio::task::spawn_blocking(move || session_exists_in_db(&db, &sid)).await.unwrap_or(false) {
        return Ok(task.session_id.clone());
    }
    let created = api_create_session(State(state.clone())).await;
    let bytes = axum::body::to_bytes(created.into_body(), 64 * 1024).await.unwrap_or_default();
    let created: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let sid = created["id"].as_str().ok_or_else(|| format!("Görev sohbeti açılamadı: {}", created["error"].as_str().unwrap_or("bilinmeyen hata")))?.to_string();
    let (db, store, id, title, new_sid) = (state.paths.session_db.clone(), store.clone(), task.id, task.name.clone(), sid.clone());
    tokio::task::spawn_blocking(move || {
        with_db_write(&db, |conn| conn.execute("UPDATE sessions SET title = ?1 WHERE id = ?2", params![title, new_sid]))?;
        store.set_session(id, &new_sid)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(sid)
}

/// Yanıt sürerken model tarayıcıya dönebilir; yalnız boşta iken kapatılır.
async fn free_idle_browser(state: Arc<AppState>) {
    loop {
        tokio::select! {
            _ = lifecycle::wait_for_shutdown() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
        if state.active_streams.locked().is_empty() {
            crate::window::send_window_cmd(crate::window::WindowCmd::TrimBrowser);
            let st = state.clone();
            let _ = tokio::task::spawn_blocking(move || close_idle_browser(&st.supervisor)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::bg_jobs::tests::app_with_model;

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

    fn store_with(state: &AppState, kind: &str, payload: Value) -> (ScheduledTaskStore, i64) {
        let store = ScheduledTaskStore::new(&state.paths.data_dir);
        let id = store.create("Sabah özeti", "* * * * *", kind, &payload).unwrap();
        (store, id)
    }

    async fn run_due(state: &Arc<AppState>, store: &ScheduledTaskStore) {
        for due in store.take_due(now_ms()).unwrap() {
            let result = run_scheduled_task(state, store, &due.task).await;
            due.finish(result);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_scheduled_prompt_runs_as_a_real_turn_in_its_own_chat() {
        let (state, _dir, seen) = app_with_model("sched_prompt", Duration::from_millis(50), "Özet hazır.").await;
        let (store, id) = store_with(&state, "prompt", json!({ "prompt": "Günün özetini çıkar" }));
        run_due(&state, &store).await;
        let run = store.runs(id, 1).unwrap().remove(0);
        assert!(run.ok && run.output == "Özet hazır.", "{run:?}");
        assert!(seen.lock().unwrap()[0]["messages"].to_string().contains("Günün özetini çıkar"));
        let sid = store.tasks().unwrap()[0].session_id.clone();
        let title: String = open_sqlite_ro(&state.paths.session_db).unwrap().query_row("SELECT title FROM sessions WHERE id = ?1", [&sid], |r| r.get(0)).unwrap();
        assert_eq!(title, "Sabah özeti");
        // Sonraki çalışma aynı sohbette sürer; silinmişse yenisi açılır.
        let task = store.tasks().unwrap().remove(0);
        assert_eq!(task_session(&state, &store, &task).await.unwrap(), sid);
        with_db_write(&state.paths.session_db, |c| c.execute("DELETE FROM sessions", [])).unwrap();
        assert_ne!(task_session(&state, &store, &task).await.unwrap(), sid);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_scheduled_prompt_waits_for_the_running_chat() {
        let (state, _dir, seen) = app_with_model("sched_wait", Duration::from_secs(2), "tamam").await;
        let (store, id) = store_with(&state, "prompt", json!({ "prompt": "zamanlanmış iş" }));
        let chat = start_turn(&state, "kullanici", &json!({ "content": "kullanıcı sorusu" }), TurnStart::ReplaceActive).await.ok().unwrap();
        run_due(&state, &store).await;
        assert!(!chat.inner.lock().unwrap().cancelled);
        assert!(store.runs(id, 1).unwrap()[0].ok);
        let order: Vec<bool> = seen.lock().unwrap().iter().map(|r| r["messages"].to_string().contains("zamanlanmış iş")).collect();
        assert_eq!((order.first(), order.last()), (Some(&false), Some(&true)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn run_now_answers_at_once_and_writes_the_result_to_the_history() {
        let (state, _dir, _seen) = app_with_model("sched_now", Duration::from_millis(400), "Hemen bitti.").await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/scheduled-tasks", listener.local_addr().unwrap());
        let server = tokio::spawn(axum::serve(listener, build_api_router(state.clone())).into_future());
        let client = Client::new();
        let store = ScheduledTaskStore::new(&state.paths.data_dir);
        let id = store.create("Yıllık", "0 0 1 1 *", "prompt", &json!({ "prompt": "özetle" })).unwrap();
        let run = async |id: i64| -> Value { client.post(format!("{base}/{id}/run")).send().await.unwrap().json().await.unwrap() };
        let listed = async || -> Value { client.get(&base).send().await.unwrap().json().await.unwrap() };
        assert_eq!(run(id + 1).await["ok"], false);
        assert_eq!(run(id).await["ok"], true);
        assert_eq!(listed().await["tasks"][0]["running"], true);
        assert!(run(id).await["error"].as_str().unwrap().contains("zaten çalışıyor"));
        for _ in 0..600 {
            if !store.is_running(id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let history: Value = client.get(format!("{base}/{id}/runs")).send().await.unwrap().json().await.unwrap();
        assert_eq!((&history["runs"][0]["ok"], &history["runs"][0]["output"]), (&json!(true), &json!("Hemen bitti.")), "{history}");
        assert_eq!(listed().await["tasks"][0]["running"], false);
        server.abort();
    }

    #[tokio::test]
    async fn health_checks_the_content_of_every_database() {
        let (state, dir) = crate::server::tests::make_test_state("sched_health");
        let _dir = crate::server::bg_jobs::tests::TestDirGuard(dir);
        let (store, id) = store_with(&state, "health", json!({}));
        run_due(&state, &store).await;
        assert!(store.runs(id, 1).unwrap()[0].ok);
        fs::write(state.paths.data_dir.join("veri").join("rag.db"), "bozuk ".repeat(2000)).unwrap();
        let report = check_databases(&state.paths).unwrap_err();
        assert!(report.contains("\"ok\":false") && report.contains("rag.db"), "{report}");
    }

    #[test]
    fn a_failed_or_stopped_turn_is_not_a_success() {
        let turn = |events: &[&str], cancelled| StreamJob {
            inner: Mutex::new(StreamJobInner { events: events.iter().map(|e| Bytes::from(e.to_string())).collect(), done: true, cancelled, local: false, start_ts: 0, user_text: String::new() }),
            notify: Notify::new(),
        };
        assert_eq!(turn_error(&turn(&["data: {\"type\":\"text\"}\n\n", ": keepalive\n\n"], false)), None);
        let failed = ["data: {\"type\":\"error\",\"error\":\"kota doldu\"}\n\n", "data: [DONE]\n\n"];
        assert_eq!(turn_error(&turn(&failed, false)).as_deref(), Some("kota doldu"));
        assert!(turn_error(&turn(&[], true)).is_some());
    }
}
