//! Kullanıcının yazdığı ya da gördüğü metnin kaybolduğu durumlar. Sahte motoru ve hazır sohbeti `tests.rs` sağlar.

use super::*;

/// Her sohbet isteğine sıradaki ham SSE gövdesini veren motor.
async fn raw_engine(bodies: Vec<String>) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let chat = move |Json(body): Json<Value>| {
        let mut seen = seen.lock().unwrap();
        let answer = bodies[seen.len().min(bodies.len() - 1)].clone();
        seen.push(body);
        std::future::ready(([(axum::http::header::CONTENT_TYPE, "text/event-stream")], answer))
    };
    let models = || async { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": 32768 } }] })) };
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (port, requests, tokio::spawn(async move { let _ = axum::serve(listener, app).await; }))
}

fn chunk(delta: Value) -> String {
    format!("data: {}\n\n", json!({ "choices": [{ "delta": delta }] }))
}

fn rows(chat: &LongChat) -> Vec<Value> {
    let conn = open_sqlite_ro(&chat.state.paths.session_db).unwrap();
    let mut stmt = conn.prepare("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position").unwrap();
    stmt.query_map(params![chat.sid], |r| r.get::<_, String>(0)).unwrap().map(|raw| serde_json::from_str(&raw.unwrap()).unwrap()).collect()
}

#[test]
fn pasted_html_with_embedded_data_keeps_its_text() {
    let html = format!("Şu sayfayı düzelt: {} url(data:font/woff2;base64,{}) SON", "<p>satır</p>".repeat(2000), "A".repeat(9000));
    let mut user = json!({ "role": "user", "content": html, "llm_content": html });
    strip_heavy_base64_for_ui(&mut user);
    assert_eq!(user["content"], html, "kullanıcı metni hiç değişmez");
    let mut tool = json!({ "role": "tool", "content": html });
    strip_heavy_base64_for_ui(&mut tool);
    let shown = tool["content"].as_str().unwrap();
    assert!(shown.starts_with("Şu sayfayı düzelt") && shown.ends_with("url([Görsel]) SON") && shown.len() < html.len() - 8000, "{}", &shown[shown.len() - 60..]);
    let mut image = json!({ "role": "tool", "content": format!("data:image/png;base64,{}", "A".repeat(20_000)) });
    strip_heavy_base64_for_ui(&mut image);
    assert_eq!(image["content"], "[Görsel]");
}

#[tokio::test]
async fn a_sent_image_is_kept_and_counts_as_a_turn() {
    let chat = LongChat::with_engine("gorsel", 0, scripted_engine(32768, vec![json!({ "content": "Tamam." })]).await).await;
    chat.send("bir").await;
    let image = "data:image/png;base64,iVBORw0KGgo=";
    let post = |path: &str, body: Value| chat.client.post(format!("{}/{path}", chat.url)).json(&body).send();
    post("send", json!({ "content": "", "image_data_url": image })).await.unwrap().text().await.unwrap();
    chat.send("üç").await;

    let users: Vec<Value> = rows(&chat).into_iter().filter(|m| m["role"] == "user").collect();
    assert_eq!(users.len(), 3);
    let path = users[1].pointer("/multi_content/0/path").and_then(Value::as_str).expect("görselin yolu kayıtta olmalı");
    assert_eq!(fs::read(path).unwrap(), [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let history = load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All);
    assert!(history[2]["content"].as_str().unwrap().contains(path), "yeniden açılan sohbette model görselin yerini bilir");

    // Arayüz görselli mesajı da sayar: 2. sıradaki kullanıcı mesajı "üç"tür.
    let cut: Value = post("truncate", json!({ "user_turn_index": 2, "include_user": true })).await.unwrap().json().await.unwrap();
    assert_eq!(cut["ok"], true, "{cut}");
    let left = rows(&chat);
    assert!(left.iter().all(|m| m["content"] != "üç") && left.iter().filter(|m| m["role"] == "user").count() == 2, "{left:?}");
}

#[tokio::test]
async fn text_written_before_a_failed_file_check_is_saved() {
    let answers = vec![
        tool_call("c1", "write_file", json!({ "path": "bozuk.json", "content": "{bozuk" })),
        json!({ "content": "ILK_ACIKLAMA" }),
        tool_call("c2", "write_file", json!({ "path": "bozuk.json", "content": "{}" })),
        json!({ "content": "IKINCI" }),
    ];
    let chat = LongChat::with_engine("dogrulama", 0, scripted_engine(32768, answers).await).await;
    review_off(&chat.state);
    let events = chat.send("dosyayı yaz").await;
    assert!(events.contains("\"passed\":false"), "{events}");
    let texts: Vec<Value> = rows(&chat).iter().map(|m| m["content"].clone()).collect();
    assert!(texts.contains(&json!("ILK_ACIKLAMA")) && texts.contains(&json!("IKINCI")), "{texts:?}");
    // Modele giden geçmişte iki yardımcı mesaj art arda gelmez.
    let history = load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All);
    assert!(history.windows(2).all(|w| !(w[0]["role"] == "assistant" && w[1]["role"] == "assistant")), "{history:?}");
    let call = history.iter().find(|m| m.pointer("/tool_calls/0/id") == Some(&json!("c2"))).unwrap();
    assert_eq!(call["content"], "ILK_ACIKLAMA");
}

#[cfg(windows)]
#[tokio::test]
async fn a_message_sent_while_the_model_loads_survives_stop() {
    let chat = LongChat::with_engine("yukleme", 0, scripted_engine(32768, vec![json!({ "content": "x" })]).await).await;
    let mut paths = chat.state.paths.clone();
    paths.strata_port = 1;
    let state = Arc::new(AppState {
        paths, http: Client::new(), metrics_lock: Mutex::new(()), supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()), live_metrics: Mutex::new(LiveMetrics::default()),
    });
    let sleeper = std::process::Command::new("cmd").args(["/C", "ping -n 30 127.0.0.1 > nul"]).spawn().unwrap();
    state.supervisor.register_child("llama-server", sleeper, true);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/sessions/{}", listener.local_addr().unwrap(), chat.sid);
    let app = build_api_router(state.clone());
    let server = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
    let sending = tokio::spawn(chat.client.post(format!("{url}/send")).json(&json!({ "content": "KAYBOLMA" })).send());
    for _ in 0..200 {
        if !rows(&chat).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    chat.client.post(format!("{url}/stop")).send().await.unwrap();
    let events = sending.await.unwrap().unwrap().text().await.unwrap();
    assert!(events.contains("user_cancelled"), "{events}");
    let saved = rows(&chat);
    assert!(saved.len() == 1 && saved[0]["content"] == "KAYBOLMA", "{saved:?}");
    server.abort();
}

#[cfg(windows)]
#[tokio::test]
async fn a_stopped_command_stays_in_the_chat_as_stopped() {
    let answers = vec![tool_call("c1", "powershell", json!({ "command": "'BASLADI'; Start-Sleep 30; 'BITTI'" })), json!({ "content": "Durdurdun." })];
    let chat = LongChat::with_engine("durdurulan", 0, scripted_engine(32768, answers).await).await;
    let stop = async {
        while !crate::v4::system::global_tool_tasks().list().to_string().contains(&format!("{}:", chat.sid)) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        let asked = std::time::Instant::now();
        chat.client.post(format!("{}/stop", chat.url)).send().await.unwrap();
        asked
    };
    let (_, asked) = tokio::join!(chat.send("komutu çalıştır"), stop);
    assert!(asked.elapsed() < Duration::from_secs(4), "{:?}", asked.elapsed());
    chat.send("ne oldu?").await;
    let sent = chat.requests().last().unwrap()["messages"].as_array().unwrap().clone();
    let meta = rows(&chat).iter().find(|m| m["role"] == "tool").unwrap()["tool_meta"].clone();
    assert!(meta["stopped"] == true && meta["is_error"] == false, "durdurmak hata değildir: {meta}");
    let result = sent.iter().find(|m| m["role"] == "tool").unwrap_or_else(|| panic!("{sent:?}"))["content"].as_str().unwrap().to_string();
    assert!(result.contains("durduruldu") && result.contains("BASLADI") && !result.contains("BITTI"), "{result}");
}

/// İlk yanıt yazılmadan durdurulan istek, sonraki mesajla birlikte yapılacak iki iş gibi görünmez.
#[tokio::test]
async fn a_reply_stopped_before_its_first_word_is_marked() {
    let seen = Requests::default();
    let (log, models) = (seen.clone(), || async { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": 32768 } }] })) });
    let answer = move |Json(body): Json<Value>| {
        let first = { let mut log = log.lock().unwrap(); log.push(body); log.len() == 1 };
        async move {
            if first {
                tokio::time::sleep(Duration::from_secs(20)).await;
            }
            chunk(json!({ "content": "Tamam." })) + "data: [DONE]\n\n"
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/v1/chat/completions", axum::routing::post(answer)).route("/v1/models", axum::routing::get(models));
    let engine = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
    let chat = LongChat::with_engine("sozsuz", 0, (port, seen, engine)).await;
    let stop = async {
        while chat.requests().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        chat.client.post(format!("{}/stop", chat.url)).send().await.unwrap();
    };
    tokio::join!(chat.send("ESKİ_İŞ"), stop);
    chat.send("yeni iş").await;
    let sent = chat.requests().last().unwrap()["messages"].as_array().unwrap().clone();
    let old = sent.iter().position(|m| m["content"].as_str().is_some_and(|t| t.contains("ESKİ_İŞ"))).unwrap();
    assert!(sent[old + 1]["role"] == "assistant" && sent[old + 1]["content"].as_str().unwrap().contains("durduruldu"), "{sent:?}");
}

#[tokio::test]
async fn a_half_written_summary_never_replaces_the_conversation() {
    let (cut, done) = (chunk(json!({ "content": "## Goal\nYARI" })), chunk(json!({ "content": "Tamam." })) + "data: [DONE]\n\n");
    let chat = LongChat::with_engine("yarimozet", 24, raw_engine(vec![cut.clone(), cut.clone(), cut, done]).await).await;
    let events = chat.send("SON_İSTEK").await;
    assert!(events.contains("\"type\":\"context_compacted\"") && !events.contains("\"source\":\"llm\""), "{events}");
}

#[tokio::test]
async fn a_last_line_without_a_line_break_is_part_of_the_answer() {
    let end = json!({ "choices": [{ "delta": { "content": " dünya" }, "finish_reason": "stop" }] });
    let chat = LongChat::with_engine("sonsatir", 0, raw_engine(vec![chunk(json!({ "content": "Merhaba" })) + &format!("data: {end}")]).await).await;
    chat.send("selam").await;
    assert_eq!(rows(&chat).last().unwrap()["content"], "Merhaba dünya");
}

#[tokio::test]
async fn a_turn_that_ended_with_an_error_can_be_resumed() {
    let chat = LongChat::with_engine("hata", 0, raw_engine(vec![chunk(json!({ "content": "yarım" })) + "data: {\"error\":\"kota doldu\"}\n\n"]).await).await;
    chat.send("yap").await;
    let session: Value = chat.client.get(&chat.url).send().await.unwrap().json().await.unwrap();
    assert_eq!(session.pointer("/latest_checkpoint/status"), Some(&json!("error")), "{}", session["latest_checkpoint"]);
}

#[tokio::test]
async fn old_chats_are_searched_and_recently_used_ones_stay_on_top() {
    let chat = LongChat::with_engine("liste", 0, scripted_engine(32768, vec![json!({ "content": "x" })]).await).await;
    with_db_write(&chat.state.paths.session_db, |conn| {
        let tx = conn.transaction()?;
        for i in 0..600 {
            tx.execute("INSERT INTO sessions (id, created_at, title) VALUES (?1, ?2, ?3)", params![format!("yeni{i}"), format!("2026-06-01T{:02}:{:02}:00Z", i / 60, i % 60), format!("Sohbet {i}")])?;
        }
        tx.execute("INSERT INTO session_items (session_id, position, item_type, message_json) SELECT id, 0, 'message', '{}' FROM sessions WHERE id LIKE 'yeni%'", [])?;
        tx.execute("INSERT INTO sessions (id, created_at, title) VALUES ('eski', '2025-01-01T00:00:00Z', 'IĞDIR planı')", [])?;
        tx.execute("INSERT INTO session_items (session_id, position, item_type, message_json, usage_json) VALUES ('eski', 0, 'message', '{}', ?1)", params![json!({ "updated_at_ms": now_ms() }).to_string()])?;
        tx.commit()
    })
    .unwrap();
    let base = chat.url.rsplit_once('/').unwrap().0;
    let list = async |query: &str| -> Vec<String> {
        let v: Value = chat.client.get(format!("{base}?limit=90{query}")).send().await.unwrap().json().await.unwrap();
        v["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(list("&q=ığdır").await, ["eski"]);
    let all = list("").await;
    assert_eq!(all.len(), 90);
    assert!(all.contains(&"eski".to_string()), "bugün kullanılan eski sohbet listede kalır");
    assert!(!all.contains(&"yeni0".to_string()));
    let conn = open_sqlite_ro(&chat.state.paths.session_db).unwrap();
    let plan: String = conn.query_row("EXPLAIN QUERY PLAN SELECT COUNT(*) FROM session_items WHERE session_id = 'x'", [], |r| r.get(3)).unwrap();
    assert!(plan.contains("USING COVERING INDEX") || plan.contains("USING INDEX"), "{plan}");
}
