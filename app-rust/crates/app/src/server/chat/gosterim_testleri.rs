//! Görünmeyen içerik yüzünden modele geri gönderilen yanıt: kullanıcının canlı gördüğü ile sohbeti yeniden açınca
//! gördüğü aynı olmalı, hiçbir söz kaybolmamalı ya da iki kez çıkmamalı.

use super::*;

const PICTURE: &str = "![Gün](medya/gün.png)";
const FIRST: &str = "Satışlar mayısta arttı.\n\n![Gün](medya/yok.png)\n\nEn iyi ay mayıs oldu.";
const MENDED: &str = "Satışlar mayısta arttı.\n\nEn iyi ay mayıs oldu.";

fn say(text: &str) -> Value {
    json!({ "content": text })
}

fn look(id: &str) -> Value {
    tool_call(id, "list_directory", json!({ "path": "." }))
}

async fn chat_with(tag: &str, answers: Vec<Value>) -> LongChat {
    chat_on(tag, scripted_engine(32_768, answers).await).await
}

async fn chat_on(tag: &str, engine: (u16, Requests, tokio::task::JoinHandle<()>)) -> LongChat {
    let chat = LongChat::with_engine(tag, 0, engine).await;
    let folder = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap().join("medya");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("gün.png"), b"x").unwrap();
    chat
}

/// Ekranda görünen sıra: yazı parçaları ve araya giren araçlar (`#ad`).
fn add_text(screen: &mut Vec<String>, text: &str) {
    match screen.last_mut().filter(|s| !s.starts_with('#')) {
        Some(last) => last.push_str(text),
        None => screen.push(text.to_string()),
    }
}

fn tidy(screen: Vec<String>) -> Vec<String> {
    screen.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// Arayüzün akıştan kurduğu ekran (`sseEventBatch.js` ile aynı kurallar).
fn live_screen(events: &str) -> Vec<String> {
    let mut screen: Vec<String> = Vec::new();
    for line in events.lines().filter_map(|l| l.strip_prefix("data: ")) {
        let Ok(ev) = serde_json::from_str::<Value>(line) else { continue };
        match ev["type"].as_str().unwrap_or("") {
            "agent_choice" => add_text(&mut screen, ev["content"].as_str().unwrap()),
            "tool_call" => screen.push(format!("#{}", ev.pointer("/tool_call/function/name").and_then(Value::as_str).unwrap())),
            "answer_mended" => {
                let (from, to) = (ev["from"].as_str().unwrap(), ev["to"].as_str().unwrap());
                let part = screen.iter_mut().rev().find(|s| s.contains(from)).expect("değişecek metin ekranda olmalı");
                let at = part.rfind(from).unwrap();
                part.replace_range(at..at + from.len(), to);
            }
            _ => {}
        }
    }
    tidy(screen)
}

/// Sohbet yeniden açılınca sunucunun verdiği satırlardan kurulan ekran (`useSessionCrud.js` ile aynı kurallar).
async fn reopened_screen(chat: &LongChat) -> Vec<String> {
    let session: Value = chat.client.get(&chat.url).send().await.unwrap().json().await.unwrap();
    let mut screen: Vec<String> = Vec::new();
    for m in session["messages"].as_array().unwrap().iter().map(|i| &i["message"]).filter(|m| m["role"] == "assistant") {
        let text = m["content"].as_str().unwrap_or("");
        if !text.is_empty() && screen.last().is_some_and(|s| !s.starts_with('#')) {
            add_text(&mut screen, "\n\n");
        }
        add_text(&mut screen, text);
        for call in m["tool_calls"].as_array().into_iter().flatten() {
            screen.push(format!("#{}", call.pointer("/function/name").and_then(Value::as_str).unwrap()));
        }
    }
    tidy(screen)
}

/// Sohbet yeniden açılınca modele giden geçmiş art arda iki yardımcı mesajı taşımaz.
fn assert_history_is_clean(chat: &LongChat) {
    let history = load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All);
    assert!(history.windows(2).all(|w| !(w[0]["role"] == "assistant" && w[1]["role"] == "assistant")), "{history:#?}");
}

async fn assert_same(chat: &LongChat, events: &str, wanted: &[&str]) {
    assert_eq!(live_screen(events), wanted, "canlı ekran\n{events}");
    assert_eq!(reopened_screen(chat).await, wanted, "yeniden açılan ekran");
    assert_history_is_clean(chat);
}

#[tokio::test]
async fn the_answer_survives_a_fix_after_tools() {
    let chat = chat_with("g_arac", vec![look("c1"), say(FIRST), say(PICTURE), say("Tamam.")]).await;
    let events = chat.send("göster").await;
    assert_eq!(chat.requests().len(), 3);
    assert_same(&chat, &events, &["#list_directory", &format!("{MENDED}\n\n{PICTURE}")]).await;
    // Sonraki tur, modelin gördüğü konuşmanın üstünden sürer.
    chat.send("sağ ol").await;
    let sent = chat.requests().last().unwrap()["messages"].to_string();
    assert!(sent.contains("En iyi ay mayıs oldu") && sent.contains("medya/gün.png"), "{sent}");
}

#[tokio::test]
async fn the_answer_survives_a_fix_without_tools() {
    let chat = chat_with("g_aracsiz", vec![say(FIRST), say(PICTURE)]).await;
    let events = chat.send("göster").await;
    assert_same(&chat, &events, &[&format!("{MENDED}\n\n{PICTURE}")]).await;
}

#[tokio::test]
async fn tools_used_for_the_fix_keep_their_place() {
    for (tag, before) in [("g_sonra_arac", vec![]), ("g_arada_arac", vec![look("c0")])] {
        let mut wanted = if before.is_empty() { vec![] } else { vec!["#list_directory"] };
        let answers = [before, vec![say(FIRST), json!({ "content": "Arıyorum.", "tool_calls": look("c1")["tool_calls"] }), say(PICTURE)]].concat();
        let chat = chat_with(tag, answers).await;
        let events = chat.send("göster").await;
        let text = format!("{MENDED}\n\nArıyorum.");
        wanted.extend([text.as_str(), "#list_directory", PICTURE]);
        assert_same(&chat, &events, &wanted).await;
    }
}

#[tokio::test]
async fn an_empty_fix_leaves_the_first_answer() {
    let chat = chat_with("g_bos", vec![look("c1"), say(FIRST), say("")]).await;
    let events = chat.send("göster").await;
    assert_same(&chat, &events, &["#list_directory", FIRST]).await;
    chat.send("sonra").await;
    let sent = chat.requests().last().unwrap()["messages"].as_array().unwrap().clone();
    assert!(!sent.iter().any(|m| m.to_string().contains("GÖSTERİLEMEDİ")), "karşılıksız uyarı geçmişte kalmaz: {sent:#?}");
    assert!(sent.windows(2).all(|w| w[0]["role"] != w[1]["role"]), "{sent:#?}");
}

#[tokio::test]
async fn a_rewritten_answer_replaces_the_first() {
    let again = FIRST.replace("yok.png", "gün.png");
    let chat = chat_with("g_bastan", vec![look("c1"), say(FIRST), say(&again)]).await;
    let events = chat.send("göster").await;
    assert_same(&chat, &events, &["#list_directory", &again]).await;
}

#[tokio::test]
async fn text_before_a_failed_file_check_is_kept() {
    let write = |id: &str, text: &str| tool_call(id, "write_file", json!({ "path": "veri.json", "content": text }));
    let chat = chat_with("g_dogrula", vec![write("c1", "{bozuk"), say("İlk açıklama."), write("c2", "{}"), say("Dosya düzeldi.")]).await;
    let events = chat.send("yaz").await;
    assert!(events.contains("\"passed\":false"), "{events}");
    assert_same(&chat, &events, &["#write_file", "İlk açıklama.", "#write_file", "Dosya düzeldi."]).await;
}

/// İlk yanıtlardan sonra `last` gövdesini verip akışı kapatan ya da açık tutan motor.
async fn breaking_engine(answers: Vec<Value>, last: &'static str, hold: bool) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let chat = move |Json(body): Json<Value>| {
        let mut seen = seen.lock().unwrap();
        let first = answers.get(seen.len()).map(|delta| format!("data: {}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": delta }] })));
        seen.push(body);
        let wait = hold && first.is_none();
        let head = Bytes::from(first.unwrap_or_else(|| last.to_string()));
        let tail = async move {
            if wait {
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
            Ok::<Bytes, std::io::Error>(Bytes::new())
        };
        let body = futures_util::stream::once(std::future::ready(Ok(head))).chain(futures_util::stream::once(tail));
        std::future::ready(([(axum::http::header::CONTENT_TYPE, "text/event-stream")], axum::body::Body::from_stream(body)))
    };
    let models = || async { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": 32768 } }] })) };
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (port, requests, tokio::spawn(async move { let _ = axum::serve(listener, app).await; }))
}

const HALF: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"Düzeltiyorum ![Gün](medya/gün.png) ve\"}}]}\n\n";

#[tokio::test]
async fn stopping_during_the_fix_keeps_everything_seen() {
    for (tag, last) in [("g_dur_yarim", HALF), ("g_dur_bos", ": bekle\n\n")] {
        let chat = chat_on(tag, breaking_engine(vec![look("c1"), say(FIRST)], last, true).await).await;
        let sending = tokio::spawn(chat.client.post(format!("{}/send", chat.url)).json(&json!({ "content": "göster" })).send());
        while chat.requests().len() < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        chat.client.post(format!("{}/stop", chat.url)).send().await.unwrap();
        let events = sending.await.unwrap().unwrap().text().await.unwrap();
        assert!(events.contains("user_cancelled"), "{events}");
        let text = if last == HALF { format!("{FIRST}\n\nDüzeltiyorum ![Gün](medya/gün.png) ve") } else { FIRST.to_string() };
        assert_same(&chat, &events, &["#list_directory", &text]).await;
    }
}

#[tokio::test]
async fn a_stream_error_during_the_fix_keeps_everything_seen() {
    let chat = chat_on("g_hata", breaking_engine(vec![look("c1"), say(FIRST)], "data: {\"error\":\"kota doldu\"}\n\n", false).await).await;
    let events = chat.send("göster").await;
    assert!(events.contains("kota doldu"), "{events}");
    assert_same(&chat, &events, &["#list_directory", FIRST]).await;
}

/// Gösterim düzeltmesi ve iş denetimi aynı turda: önce içerik düzelir, denetim bütün yanıtı görür, hiçbir söz yinelenmez.
#[tokio::test]
async fn a_fix_and_a_work_review_in_one_turn_keep_one_answer() {
    let code: String = (0..80).map(|i| format!("x{i} = {i}\n")).collect();
    let work = || tool_call("c1", "write_file", json!({ "path": "stok.py", "content": code }));
    for (tag, fix) in [("g_denetim", vec![say(PICTURE)]), ("g_denetim_arac", vec![look("c2"), say(PICTURE)])] {
        let with_tool = fix.len() == 2;
        let answers = [vec![work(), say(FIRST)], fix, vec![look("c3"), say("Listeye baktım, sorun yok.")]].concat();
        let chat = chat_with(tag, answers).await;
        let events = chat.send("stok takip betiği yaz").await;
        assert_eq!(events.matches("\"phase\":\"started\"").count(), 1, "{events}");
        let whole = format!("{MENDED}\n\n{PICTURE}");
        let last = format!("{}\n\nListeye baktım, sorun yok.", if with_tool { PICTURE } else { &whole });
        let rows = reopened_screen(&chat).await;
        assert_eq!(rows.last().unwrap(), &last, "{rows:#?}");
        let all = rows.join("\n");
        for once in ["Satışlar mayısta", "gün.png", "Listeye baktım"] {
            assert_eq!(all.matches(once).count(), 1, "{once}: {rows:#?}");
        }
        assert!(!all.contains("yok.png"));
        let live = live_screen(&events).join("\n");
        for once in ["Satışlar mayısta", "gün.png", "Listeye baktım"] {
            assert_eq!(live.matches(once).count(), 1, "{once}: {live}");
        }
        assert!(!live.contains("yok.png"));
        assert_history_is_clean(&chat);
    }
}
