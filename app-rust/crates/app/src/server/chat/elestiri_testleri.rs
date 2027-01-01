//! Biten işten sonraki denetim turu, sahte motorla baştan sona.

use super::*;

const WRITE: &str = "write_file";

fn write(id: &str, path: &str, text: &str) -> Value {
    tool_call(id, WRITE, json!({ "path": path, "content": text }))
}

fn say(text: &str) -> Value {
    json!({ "content": text })
}

async fn chat_with(tag: &str, answers: Vec<Value>) -> LongChat {
    LongChat::with_engine(tag, 0, scripted_engine(32_768, answers).await).await
}

fn history(chat: &LongChat) -> Vec<Value> {
    load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All)
}

fn rows(chat: &LongChat) -> Vec<Value> {
    let conn = open_sqlite_ro(&chat.state.paths.session_db).unwrap();
    let mut stmt = conn.prepare("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position").unwrap();
    stmt.query_map(params![chat.sid], |r| r.get::<_, String>(0)).unwrap().map(|raw| serde_json::from_str(&raw.unwrap()).unwrap()).collect()
}

fn messages(request: &Value) -> Vec<Value> {
    request["messages"].as_array().unwrap().clone()
}

fn reviews(requests: &[Value]) -> usize {
    requests.iter().filter(|r| messages(r).last().is_some_and(|m| m["content"].as_str().is_some_and(|t| t.starts_with("[SELF-REVIEW]")))).count()
}

fn finished(events: &str) -> Value {
    events.lines().filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok()).find(|e| e["type"] == "self_review" && e["phase"] == "finished").unwrap_or_default()
}

#[tokio::test]
async fn clean_work_is_reviewed_once_and_keeps_the_engine_cache() {
    let chat = chat_with("elestiri_temiz", vec![write("c1", "a.txt", "merhaba"), say("Dosyayı yazdım."), say("İstekle karşılaştırdım, kusur yok."), say("İyiyim."), say("Yine iyiyim.")]).await;
    let events = chat.send("a.txt dosyasına merhaba yaz").await;
    assert!(events.contains("\"phase\":\"started\"") && events.contains("kusur yok"), "{events}");
    let end = finished(&events);
    assert!(end["completed"] == true && end["tool_calls"] == 0 && end["files_changed"] == 0, "{end}");

    chat.send("Nasılsın?").await;
    // Uygulama yeniden açılınca da motor aynı metni görür.
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("Peki şimdi?").await;

    let requests = chat.requests();
    assert_eq!(requests.len(), 5, "düz sohbet denetlenmez");
    assert_eq!(reviews(&requests), 1);
    for pair in requests.windows(2) {
        let (before, after) = (messages(&pair[0]), messages(&pair[1]));
        assert_eq!(after[..before.len()], before[..], "önceki istek, sonrakinin başında birebir durur");
        for key in ["tools", "reasoning_effort", "chat_template_kwargs", "tool_choice"] {
            assert_eq!(pair[0][key], pair[1][key], "{key}");
        }
    }
    let saved = rows(&chat);
    let last = saved.iter().rfind(|m| m["self_review"].is_object()).unwrap();
    assert_eq!(last["content"], "Dosyayı yazdım.\n\nİstekle karşılaştırdım, kusur yok.", "son satır yanıtın bütünüdür");
    assert_eq!(saved.iter().filter(|m| m["content"].as_str().is_some_and(|t| t.contains("Dosyayı yazdım."))).count(), 1, "{saved:?}");
}

#[tokio::test]
async fn a_flaw_found_in_review_is_fixed_and_the_corrected_answer_is_last() {
    let answers = vec![write("c1", "a.txt", "merhab"), say("Yazdım."), write("c2", "a.txt", "merhaba"), say("Harf eksikti, düzelttim. Dosyada 'merhaba' yazıyor."), say("Rica ederim.")];
    let chat = chat_with("elestiri_duzelt", answers).await;
    let events = chat.send("a.txt dosyasına merhaba yaz").await;
    let end = finished(&events);
    assert!(end["tool_calls"] == 1 && end["files_changed"] == 1 && end["completed"] == true, "{end}");
    assert_eq!(rows(&chat).last().unwrap()["content"], "Harf eksikti, düzelttim. Dosyada 'merhaba' yazıyor.");
    let live = messages(&chat.requests()[3]);
    assert_eq!(reviews(&chat.requests()), 1, "düzeltmeden sonra ikinci denetim olmaz");
    assert_eq!(history(&chat)[..live.len() - 1], live[1..], "kayıttan yüklenen geçmiş canlı turla aynıdır");
    let file = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap().join("belgeler").join("a.txt");
    assert_eq!(fs::read_to_string(file).unwrap(), "merhaba");
}

#[tokio::test]
async fn review_can_be_turned_off() {
    let chat = chat_with("elestiri_kapali", vec![write("c1", "a.txt", "x"), say("Yazdım.")]).await;
    let config = format!("{}/api/self-review/config", chat.url.split("/api/").next().unwrap());
    let get = async || -> Value { chat.client.get(&config).send().await.unwrap().json().await.unwrap() };
    assert_eq!(get().await["enabled"], true);
    assert_eq!(chat.client.post(&config).json(&json!({})).send().await.unwrap().status(), 400);
    chat.client.post(&config).json(&json!({ "enabled": false })).send().await.unwrap();
    assert_eq!(get().await["enabled"], false);
    let events = chat.send("yaz").await;
    assert!(!events.contains("self_review"), "{events}");
    assert_eq!(chat.requests().len(), 2);
    fs::write(chat.state.paths.data_dir.join("self-review-config.json"), "{bozuk").unwrap();
    assert_eq!(get().await["enabled"], true, "varsayılan açıktır");
}

#[tokio::test]
async fn review_that_never_ends_is_cut_off() {
    let mut answers = vec![write("c1", "a.txt", "0"), say("Yazdım.")];
    answers.extend((1..40).map(|i| write(&format!("d{i}"), "a.txt", &i.to_string())));
    let chat = chat_with("elestiri_sonsuz", answers).await;
    let events = chat.send("yaz").await;
    let requests = chat.requests();
    assert_eq!(requests.len(), 2 + 8 + 1, "sekiz araç turu ve kapanış");
    assert_eq!(requests.last().unwrap()["tool_choice"], "none");
    assert!(events.contains("\"reason\":\"completed\""), "{events}");
}

/// Denetim isteğine yanıt vermeyen ya da hata dönen motor.
async fn stuck_engine(fail: bool) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let chat = move |Json(body): Json<Value>| {
        let (turn, seen) = (seen.lock().unwrap().len(), seen.clone());
        seen.lock().unwrap().push(body);
        async move {
            let delta = match turn {
                0 => write("c1", "a.txt", "x"),
                1 => say("ASIL_YANIT"),
                2 if fail => return (StatusCode::BAD_REQUEST, "olmadı").into_response(),
                2 => {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    say("geç")
                }
                _ => say("Devam."),
            };
            let body = format!("data: {}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": delta, "finish_reason": "stop" }] }));
            ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], body).into_response()
        }
    };
    let models = || async { Json(json!({ "data": [{ "id": "m", "meta": { "n_ctx": 32768 } }] })) };
    let app = Router::new().route("/v1/chat/completions", post(chat)).route("/v1/models", get(models));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (port, requests, tokio::spawn(async move { let _ = axum::serve(listener, app).await; }))
}

#[tokio::test]
async fn a_stopped_or_failed_review_leaves_the_answer_as_it_was() {
    for fail in [false, true] {
        let chat = LongChat::with_engine(if fail { "elestiri_hata" } else { "elestiri_dur" }, 0, stuck_engine(fail).await).await;
        let sending = tokio::spawn(chat.client.post(format!("{}/send", chat.url)).json(&json!({ "content": "yaz" })).send());
        if !fail {
            while chat.requests().len() < 3 {
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            chat.client.post(format!("{}/stop", chat.url)).send().await.unwrap();
        }
        let events = tokio::time::timeout(Duration::from_secs(20), sending).await.expect("durdurma beklemez").unwrap().unwrap().text().await.unwrap();
        // Durdurunca akış hemen kapanır; bitiş olayını yalnız hata hâlinde arayüz görür.
        assert!(if fail { finished(&events)["completed"] == false } else { events.contains("user_cancelled") }, "{events}");
        let saved = rows(&chat);
        assert_eq!(saved.last().unwrap()["content"], "ASIL_YANIT", "{saved:?}");
        assert!(saved.iter().all(|m| m["self_review"].is_null()), "{saved:?}");
        assert_eq!(saved.iter().filter(|m| m["content"] == "ASIL_YANIT").count(), 1);
        chat.send("devam").await;
        let text = json!(chat.requests().last().unwrap()["messages"]).to_string();
        assert!(!text.contains("[SELF-REVIEW]") && text.contains("ASIL_YANIT"), "{text}");
    }
}

#[tokio::test]
async fn file_checks_come_before_the_review() {
    // Bozuk dosya önce kendi denetiminden geçer; kendini eleştirme ondan sonra bir kez gelir.
    let answers = vec![write("c1", "a.json", "{bozuk"), say("Yazdım."), write("c2", "a.json", "{}"), say("Düzelttim."), say("Kusur yok.")];
    let chat = chat_with("elestiri_sira", answers).await;
    let events = chat.send("a.json yaz").await;
    let at = |needle: &str| events.find(needle).unwrap_or_else(|| panic!("{needle}: {events}"));
    assert!(at("\"passed\":false") < at("\"passed\":true") && at("\"passed\":true") < at("\"phase\":\"started\""));
    assert_eq!(chat.requests().len(), 5);
    let note = messages(&chat.requests()[4]).last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(note.contains("a.json: new, 1 lines, written 2 times"), "{note}");
}

#[tokio::test]
async fn review_survives_a_compaction_that_starts_with_it() {
    // Uzun yanıt bağlamı doldurur; sıkıştırma tam denetim isteğinden önce çalışır.
    let long = format!("UZUN_YANIT {}", "satır ".repeat(5000));
    let answers = vec![write("c1", "a.txt", "x"), say(&long), say("## Done\nMODEL_ÖZETİ"), say("Kusur yok."), say("Devam.")];
    let chat = LongChat::with_engine("elestiri_sikistirma", 7, scripted_engine(32_768, answers).await).await;
    let events = chat.send("SON_İSTEK a.txt yaz").await;
    let at = |needle: &str| events.find(needle).unwrap_or_else(|| panic!("{needle}: {}", &events[events.len().saturating_sub(3000)..]));
    assert!(at("\"phase\":\"started\"") < at("\"type\":\"context_compacted\""));
    let asked = messages(&chat.requests()[3]);
    assert!(asked.last().unwrap()["content"].as_str().unwrap().starts_with("[SELF-REVIEW]"));
    assert!(json!(asked).to_string().contains("SON_İSTEK"));
    assert!(rows(&chat).last().unwrap()["content"].as_str().unwrap().ends_with("Kusur yok."));
    // Sonraki turda ve yeniden açılışta not yeni istek sanılmaz, konuşma kaybolmaz.
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("devam").await;
    let text = json!(messages(chat.requests().last().unwrap())).to_string();
    assert!(text.contains("MODEL_ÖZETİ") && text.contains("UZUN_YANIT") && text.contains("Kusur yok."), "{}", &text[..2000.min(text.len())]);
}
