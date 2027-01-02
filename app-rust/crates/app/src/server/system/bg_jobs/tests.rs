use super::*;
use crate::server::tests::{bg_job_test_lock, make_test_state};

pub(in crate::server) struct TestDirGuard(pub PathBuf);
impl Drop for TestDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Her isteğe `delay` sonra `answer` diyen sahte modele bağlı uygulama ve modele giden istekler.
pub(in crate::server) async fn app_with_model(tag: &str, delay: Duration, answer: &'static str) -> (Arc<AppState>, TestDirGuard, Arc<Mutex<Vec<Value>>>) {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let requests = seen.clone();
    let model = axum::Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(move |Json(body): Json<Value>| {
            locked(&requests).push(body);
            async move {
                tokio::time::sleep(delay).await;
                let text = json!({ "choices": [{ "delta": { "content": answer }, "finish_reason": null }] });
                let sse = format!("data: {text}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n");
                ([(header::CONTENT_TYPE, "text/event-stream")], sse)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, model).await });
    let (base, dir) = make_test_state(tag);
    let mut paths = base.paths.clone();
    paths.strata_port = port;
    let state = Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });
    (state, TestDirGuard(dir), seen)
}

async fn new_session(state: &Arc<AppState>) -> String {
    let created = api_create_session(State(state.clone())).await;
    let bytes = axum::body::to_bytes(created.into_body(), 64 * 1024).await.unwrap();
    serde_json::from_slice::<Value>(&bytes).unwrap()["id"].as_str().unwrap().to_string()
}

pub(in crate::server) async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("beklenen olmadı: {what}");
}

fn saved_text(state: &AppState, sid: &str) -> String {
    let conn = open_sqlite_ro(&state.paths.session_db).unwrap();
    let mut rows = conn.prepare("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position").unwrap();
    let all: Vec<String> = rows.query_map([sid], |r| r.get(0)).unwrap().flatten().collect();
    all.join("\n")
}

/// Kabuk kurmadan gerçek bir süreci iş olarak izler.
fn run_cmd(script: &str) -> Arc<BgJob> {
    let mut child = Command::new("cmd.exe").args(["/d", "/c", script]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let output = Arc::new(Mutex::new(String::new()));
    let reader = spawn_pipe_reader(child.stdout.take().unwrap(), output.clone(), false);
    BgJob::track(None, None, script, Path::new("."), child, output, vec![reader], now_ms())
}

fn wait_done(job: &BgJob) -> Value {
    view_report(None, &json!({ "job_id": job.id, "wait_ms": 10_000 })).unwrap()
}

const LONG: &str = "ping -n 60 127.0.0.1 > nul";

#[test]
fn the_result_is_complete_and_survives_a_late_stop() {
    let _serial = locked(bg_job_test_lock());
    let job = run_cmd("(for /l %i in (1,1,3000) do @echo satir %i) & exit /b 3");
    let report = wait_done(&job);
    assert_eq!((&report["status"], &report["exit_code"]), (&json!("failed"), &json!(3)));
    assert!(report["output"].as_str().unwrap().ends_with("satir 3000"), "son satır eksik");
    let finished = locked(&job.state).finished_ms;
    assert!(!stop_bg_job_by_id(&job.id), "biten iş durdurulamaz");
    let late = stop_report(&json!({ "job_id": job.id })).unwrap();
    assert_eq!(late["status"], "failed");
    assert_eq!(locked(&job.state).finished_ms, finished);
}

#[test]
fn stopping_ends_the_process_and_releases_the_slot() {
    let _serial = locked(bg_job_test_lock());
    assert!(!stop_bg_job_by_id("") && !stop_bg_job_by_id("yok"));
    kill_all_bg_jobs();
    let jobs: Vec<_> = (0..MAX_CONCURRENT_BG_JOBS).map(|_| run_cmd(LONG)).collect();
    let (state, dir) = make_test_state("bg_slots");
    let _dir = TestDirGuard(dir);
    let refused = run_bg_job_tool(None, &state, None, "run_background_job", &json!({ "command": "echo 1" })).unwrap();
    assert!(refused.unwrap_err().contains("sınırına"), "zaman aşımıyla arka plana alınan işler de sayılır");
    let listed = list_bg_jobs_for_ui();
    assert_eq!((&listed[0]["status"], &listed[0]["source"]), (&json!("running"), &json!("bg_job")));
    for job in &jobs {
        assert!(stop_bg_job_by_id(&job.id));
    }
    assert_eq!(bg_telemetry_snapshot().0, 0);
    assert_eq!(wait_done(&jobs[0])["status"], "killed");
}

/// Kabuğun başlattığı asıl süreç (sunucu, izleyici) durdurma sonrası ayakta kalmamalı.
#[cfg(windows)]
#[test]
fn stopping_a_job_kills_the_whole_process_tree() {
    // Ayrı adres: boşalan portu aynı anda koşan başka bir testin sunucusu alamaz.
    let host = "127.0.0.77";
    let port = std::net::TcpListener::bind((host, 0)).unwrap().local_addr().unwrap().port();
    let _serial = crate::server::tests::bg_job_test_lock().locked();
    kill_all_bg_jobs();
    let (state, _dir) = crate::server::tests::make_test_state("bg_tree");
    let script = format!("python -m http.server {port} --bind {host}");
    let started = try_exec_bg_job_tool(&state, "run_background_job", &json!({ "command": script, "cwd": std::env::temp_dir() })).unwrap();
    let id = serde_json::from_str::<Value>(&started).unwrap()["job_id"].as_str().unwrap_or_else(|| panic!("{started}")).to_string();
    let up = |want: bool| (0..100).any(|_| {
        let ok = std::net::TcpStream::connect((host, port)).is_ok() == want;
        if !ok { std::thread::sleep(Duration::from_millis(100)); }
        ok
    });
    assert!(up(true), "sunucu açılmalı");
    try_exec_bg_job_tool(&state, "stop_background_job", &json!({ "job_id": id })).unwrap();
    assert!(up(false), "sunucu durdurma sonrası kapanmalı");
}

#[test]
fn waiting_on_a_job_returns_as_soon_as_it_ends() {
    let _serial = locked(bg_job_test_lock());
    let job = run_cmd("ping -n 2 127.0.0.1 > nul");
    let started = Instant::now();
    assert_eq!(wait_done(&job)["status"], "done");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[test]
fn the_start_report_tells_what_happened_first() {
    let _serial = locked(bg_job_test_lock());
    let started = Instant::now();
    let crashed = first_report(&run_cmd("echo port dolu& exit /b 4"), None);
    assert_eq!((&crashed["ok"], &crashed["status"], &crashed["exit_code"]), (&json!(false), &json!("failed"), &json!(4)), "{crashed:?}");
    assert!(crashed["output"].as_str().unwrap().contains("port dolu"));
    assert!(started.elapsed() < Duration::from_secs(2), "biten iş beklenmez: {:?}", started.elapsed());
    let server = run_cmd(&format!("echo http://localhost:5173& {LONG}"));
    let up = first_report(&server, None);
    assert_eq!((&up["ok"], &up["status"]), (&json!(true), &json!("running")));
    assert!(up["output"].as_str().unwrap().contains("localhost:5173"), "adres için ikinci çağrı gerekmesin: {up:?}");
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    server.stop();
}

/// Modelin sonucunu gördüğü iş, tur sonunda aynı çıktıyla bir tur daha açtırmamalı.
#[allow(clippy::await_holding_lock)]
#[tokio::test(flavor = "multi_thread")]
async fn a_result_the_model_has_seen_is_not_sent_again() {
    let _serial = locked(bg_job_test_lock());
    let (state, _dir, requests) = app_with_model("bg_gorulen", Duration::from_secs(3), "tamam").await;
    let sid = new_session(&state).await;
    let track = |script: &str| {
        let child = Command::new("cmd.exe").args(["/d", "/c", script]).stdin(std::process::Stdio::null()).spawn().unwrap();
        BgJob::track(Some(&state), Some(&sid), script, Path::new("."), child, Arc::default(), Vec::new(), now_ms())
    };
    // Sohbette yanıt sürüyor: haber tur sonunu bekler.
    let _turn = start_turn(&state, &sid, &json!({ "content": "soru" }), TurnStart::ReplaceActive).await;
    let (seen, unseen) = (track("ping -n 2 127.0.0.1 > nul"), track("ping -n 2 127.0.0.1 > nul"));
    let id = seen.id.clone();
    let view_sid = sid.clone();
    let report = tokio::task::spawn_blocking(move || view_report(Some(&view_sid), &json!({ "job_id": id, "wait_ms": 10_000 })).unwrap()).await.unwrap();
    assert_eq!(report["status"], "done");
    assert!(report.get("command").is_none(), "modelin kendi komutu geri gönderilmez");
    let told = |job: &BgJob| locked(&requests).iter().any(|r| r["messages"].to_string().contains(&job.recall_title()));
    eventually("görülmeyen işin haberi modele gitti", || told(&unseen)).await;
    assert!(!told(&seen), "aynı sonuç ikinci kez gönderildi");
}

#[test]
fn jobs_are_listed_in_start_order_with_ids_unique_to_this_run() {
    let _serial = locked(bg_job_test_lock());
    let ids: Vec<String> = (0..12).map(|_| run_cmd("exit").id.clone()).collect();
    let listed: Vec<String> = list_report()["jobs"].as_array().unwrap().iter().map(|j| j["job_id"].as_str().unwrap().to_string()).filter(|id| ids.contains(id)).collect();
    assert_eq!(listed, ids);
    assert!(ids[0].matches('_').count() == 2, "yeniden açılışta `job_1` başka işi gösterirdi: {}", ids[0]);
}

#[test]
fn stderr_is_cleaned_by_line_even_when_it_arrives_in_pieces() {
    struct Pieces(Vec<&'static [u8]>);
    impl Read for Pieces {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let piece = self.0.remove(0);
            buf[..piece.len()].copy_from_slice(piece);
            Ok(piece.len())
        }
    }
    let output = Arc::new(Mutex::new(String::new()));
    let text = "Dosya bulunamad\u{131}\r\n    + Category";
    let (a, b) = text.as_bytes().split_at(15);
    let pieces = Pieces(vec![a, b, b"Info          : ObjectNotFound\r\n    + FullyQualified", b"ErrorId : PathNotFound\r\n", b"son"]);
    spawn_pipe_reader(pieces, output.clone(), true).join().unwrap();
    assert_eq!(*locked(&output), "\n[STDERR]\nDosya bulunamadı\nson\n");
}

#[test]
fn long_output_keeps_its_end() {
    assert_eq!(tail_utf8_chars("şğüö", 4), "şğüö");
    assert_eq!(tail_utf8_chars("abcşğ", 2), "...[önceki 3 karakter kırpıldı]...\nşğ");
    let output = Arc::new(Mutex::new(String::new()));
    for _ in 0..3 {
        append_shared_output(&output, &"ğ".repeat(MAX_BG_OUTPUT_BYTES / 4));
    }
    append_shared_output(&output, "son");
    assert!(locked(&output).len() <= MAX_BG_OUTPUT_BYTES && locked(&output).ends_with("ğson"));
}

#[test]
fn pending_recalls_are_capped_per_session() {
    let mut map = HashMap::new();
    for i in 0..25 {
        push_bg_recall_capped(&mut map, "s1", format!("m{i}"));
    }
    assert_eq!((map["s1"].len(), map["s1"][0].as_str()), (MAX_BG_RECALLS_PER_SESSION, "m9"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_job_wakes_the_chat_without_cutting_the_user_off() {
    let (state, _dir, seen) = app_with_model("bg_recall_busy", Duration::from_millis(900), "tamam").await;
    let sid = new_session(&state).await;
    let user_turn = start_turn(&state, &sid, &json!({ "content": "uzun soru" }), TurnStart::ReplaceActive).await.ok().unwrap();
    let refused = start_turn(&state, &sid, &json!({ "content": "araya giren" }), TurnStart::OnlyIfIdle).await.err().unwrap();
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    eventually("istek modele gitti", || !locked(&seen).is_empty()).await;
    deliver_recall(&state, &tokio::runtime::Handle::current(), &sid, "[Arka Plan İşi Tamamlandı: job_x] derleme bitti".into());
    eventually("haber modele ulaştı", || locked(&seen).iter().any(|r| r["messages"].to_string().contains("derleme bitti"))).await;
    assert!(!locked(&user_turn.inner).cancelled, "kullanıcının turu kesildi");
    eventually("iki yanıt da kaydedildi", || saved_text(&state, &sid).contains("uzun soru") && saved_text(&state, &sid).matches("tamam\"").count() >= 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_waits_for_the_next_message_when_there_is_no_model_or_the_user_stopped() {
    let (state, dir) = make_test_state("bg_recall_offline");
    let _dir = TestDirGuard(dir);
    let sid = new_session(&state).await;
    deliver_recall(&state, &tokio::runtime::Handle::current(), &sid, "haber".into());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(take_pending_bg_recalls(&sid), ["haber"], "model yokken haber kayboldu");

    let (state, _dir, seen) = app_with_model("bg_recall_stopped", Duration::from_secs(5), "tamam").await;
    let sid = new_session(&state).await;
    let turn = start_turn(&state, &sid, &json!({ "content": "soru" }), TurnStart::ReplaceActive).await.ok().unwrap();
    eventually("istek modele gitti", || !locked(&seen).is_empty()).await;
    deliver_recall(&state, &tokio::runtime::Handle::current(), &sid, "haber".into());
    locked(&turn.inner).cancelled = true;
    turn.notify.notify_waiters();
    eventually("tur kapandı", || locked(&turn.inner).done && !locked(&state.active_streams).contains_key(&sid)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(locked(&state.active_streams).is_empty(), "durdurulan sohbet kendiliğinden yeniden başladı");
    assert_eq!(take_pending_bg_recalls(&sid), ["haber"]);
}

#[tokio::test]
async fn news_for_a_deleted_chat_is_dropped() {
    let (state, _dir, seen) = app_with_model("bg_recall_deleted", Duration::ZERO, "tamam").await;
    deliver_recall(&state, &tokio::runtime::Handle::current(), "silinmis", "haber".into());
    eventually("bekleyen silindi", || !locked(&BG_RECALLS).contains_key("silinmis")).await;
    assert!(locked(&seen).is_empty() && !session_exists_in_db(&state.paths.session_db, "silinmis"));
}
