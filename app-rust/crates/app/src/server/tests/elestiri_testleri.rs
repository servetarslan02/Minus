//! Denetimin sohbetteki davranışı, sahte motorla baştan sona. Ne olduğunu `--nocapture` ile yazar.

use super::*;

fn write(id: &str, path: &str, text: &str) -> Value {
    tool_call(id, "write_file", json!({ "path": path, "content": text }))
}

fn run(id: &str, command: &str) -> Value {
    tool_call(id, "powershell", json!({ "command": command }))
}

fn say(text: &str) -> Value {
    json!({ "content": text })
}

fn code(lines: usize, tag: &str) -> String {
    (0..lines).map(|i| format!("x{i} = '{tag}{i}'\n")).collect()
}

async fn chat_with(tag: &str, answers: Vec<Value>) -> LongChat {
    LongChat::with_engine(tag, 0, scripted_engine(32_768, answers).await).await
}

fn rows(chat: &LongChat) -> Vec<Value> {
    let conn = open_sqlite_ro(&chat.state.paths.session_db).unwrap();
    let mut stmt = conn.prepare("SELECT message_json FROM session_items WHERE session_id = ?1 ORDER BY position").unwrap();
    stmt.query_map(params![chat.sid], |r| r.get::<_, String>(0)).unwrap().map(|raw| serde_json::from_str(&raw.unwrap()).unwrap()).collect()
}

fn history(chat: &LongChat) -> Vec<Value> {
    load_session_messages(&chat.state.paths.session_db, &chat.sid, None, HistoryRange::All)
}

fn messages(request: &Value) -> Vec<Value> {
    request["messages"].as_array().unwrap().clone()
}

/// Modele verilen denetim notları.
fn notes(chat: &LongChat) -> Vec<String> {
    let last = |r: &Value| messages(r).last().and_then(|m| m["content"].as_str().map(String::from));
    chat.requests().iter().filter_map(last).filter(|t| t.starts_with("[SELF-REVIEW")).collect()
}

fn finished(events: &str) -> Value {
    events.lines().filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok()).find(|e| e["type"] == "self_review" && e["phase"] == "finished").unwrap_or_default()
}

/// Kullanıcının gördüğü son satır ve asıl yanıtın kaç kez göründüğü.
fn shown(chat: &LongChat, answer: &str) -> (String, usize) {
    let rows = rows(chat);
    let seen = rows.iter().filter(|m| m["role"] == "assistant" && m["content"].as_str().is_some_and(|t| t.contains(answer))).count();
    (rows.last().unwrap()["content"].as_str().unwrap_or_default().to_string(), seen)
}

/// Her istek, kendinden öncekini başında birebir taşır; araçlar ve düşünme düzeyi değişmez.
fn assert_prefix_kept(requests: &[Value]) {
    for (i, pair) in requests.windows(2).enumerate() {
        let (before, after) = (messages(&pair[0]), messages(&pair[1]));
        for (k, (a, b)) in before.iter().zip(&after).enumerate() {
            assert_eq!(a, b, "{}. istekten sonra {k}. mesaj değişti", i + 1);
        }
        assert!(after.len() > before.len());
        for key in ["tools", "reasoning_effort", "chat_template_kwargs"] {
            assert_eq!(pair[0][key], pair[1][key], "{key}");
        }
    }
}

#[tokio::test]
async fn talk_and_small_jobs_cost_nothing() {
    let list = |id: &str| tool_call(id, "list_directory", json!({ "path": "." }));
    let jobs: Vec<(&str, Vec<Value>)> = vec![
        ("Nasılsın?", vec![say("İyiyim.")]),
        ("Klasörde ne var, say", vec![list("a"), tool_call("b", "find_files", json!({ "pattern": "*.py" })), tool_call("c", "read_file", json!({ "path": "yok.txt" })), say("Boş.")]),
        ("not al: süt", vec![tool_call("a", "call_expert_tool", json!({ "tool": "note_write", "args": { "name": "alinacak", "content": "süt" } })), say("Aldım.")]),
        ("a.txt yaz", vec![write("a", "a.txt", "merhaba"), say("Yazdım.")]),
        ("a.py içindeki 1'i 2 yap", vec![write("a", "a.py", "x = 2\n"), say("Yaptım.")]),
        ("hızlıca bir betik yap", vec![write("a", "b.py", &code(60, "q")), say("Yaptım.")]),
    ];
    for (i, (request, answers)) in jobs.into_iter().enumerate() {
        let due = answers.len();
        let chat = chat_with(&format!("dnt_kucuk{i}"), answers).await;
        let events = chat.send(request).await;
        println!("küçük iş: model isteği {}/{due}, denetim {} · {request}", chat.requests().len(), notes(&chat).len());
        assert_eq!(chat.requests().len(), due);
        assert!(!events.contains("self_review") && !json!(chat.requests()).to_string().contains("WORK_NOTE"), "{request}");
    }
}

#[tokio::test]
async fn real_work_is_tried_and_the_answer_stays_whole() {
    let answers = vec![
        write("c1", "stok.py", &code(80, "a")),
        say("ASIL_YANIT: stok.py hazır."),
        write("t1", ".minus-deneme\\dene.py", "import stok\n"),
        run("t2", "python .minus-deneme\\dene.py; python stok.py"),
        say("Boş ve bozuk dosyayla denedim, ikisi de geçti; çok büyük dosyayı denemedim."),
        say("Rica ederim."),
        say("Evet."),
    ];
    let chat = chat_with("dnt_saglam", answers).await;
    let events = chat.send("stok takip betiği yaz").await;
    let end = finished(&events);
    println!("gerçek iş: {end}");
    assert!(end["level"] == "thorough" && end["completed"] == true && end["files_changed"] == 0 && end["untested_claim"] == false, "{end}");
    let (last, seen) = shown(&chat, "ASIL_YANIT");
    assert_eq!(last, "ASIL_YANIT: stok.py hazır.\n\nBoş ve bozuk dosyayla denedim, ikisi de geçti; çok büyük dosyayı denemedim.");
    assert_eq!(seen, 1, "yanıt kayıtta bir kez görünür");
    assert!(notes(&chat)[0].contains("already holds fresh copies"), "{}", notes(&chat)[0]);
    assert!(!session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap().join(".minus-deneme").exists(), "deneme klasörü kalmaz");

    chat.send("sağ ol").await;
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("orada mısın?").await;
    assert_eq!(notes(&chat).len(), 1);
    assert_prefix_kept(&chat.requests());
}

#[tokio::test]
async fn a_found_flaw_ends_in_one_corrected_answer() {
    let answers = vec![write("c1", "stok.py", &code(80, "a")), say("Hazır, sorunsuz."), write("c2", "stok.py", &code(81, "b")), run("c3", "python stok.py"), say("Boş dosyada çöküyordu, düzelttim. stok.py hazır."), say("Tamam."), say("Tamam.")];
    let chat = chat_with("dnt_duzelt", answers).await;
    let events = chat.send("stok takip betiği yaz").await;
    assert_eq!(finished(&events)["files_changed"], 1, "{events}");
    let (last, seen) = shown(&chat, "Hazır, sorunsuz.");
    assert_eq!((last.as_str(), seen), ("Boş dosyada çöküyordu, düzelttim. stok.py hazır.", 0), "yanlış çıkan ilk yanıt yeniden açılan sohbette görünmez");
    chat.send("sağ ol").await;
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("orada mısın?").await;
    assert_prefix_kept(&chat.requests());
}

#[tokio::test]
async fn an_empty_claim_goes_back_once() {
    let answers = vec![write("c1", "stok.py", &code(80, "a")), say("ASIL_YANIT hazır."), say("Her şeyi test ettim, sorun yok."), say("Yine test ettim."), say("x")];
    let chat = chat_with("dnt_uydurma", answers).await;
    let events = chat.send("stok takip betiği yaz").await;
    assert_eq!(chat.requests().len(), 4, "ikinci kez geri çevrilmez, tur biter");
    assert!(notes(&chat)[1].contains("no command ran after the last change"));
    assert_eq!(finished(&events)["untested_claim"], true, "düzeltilmeyen asılsız söz arayüze bildirilir");
    let (last, _) = shown(&chat, "ASIL_YANIT");
    assert_eq!(last, "ASIL_YANIT hazır.\n\nYine test ettim.");
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("devam").await;
    assert_prefix_kept(&chat.requests());
}

#[tokio::test]
async fn a_check_that_goes_on_and_on_is_ended() {
    // Hep yeni düzeltme yapan, hiç düzeltmeden deneyen ve aynı komutu yineleyen model.
    let fixing = (0..60).map(|i| write(&format!("d{i}"), "stok.py", &code(80, &format!("s{i}")))).collect::<Vec<_>>();
    let trying = (0..60).map(|i| run(&format!("r{i}"), &format!("python stok.py {i}"))).collect();
    let repeating = (0..60).map(|i| run(&format!("e{i}"), "python stok.py")).collect();
    for (name, steps, most) in [("dnt_hep_duzeltir", fixing, 12), ("dnt_hep_dener", trying, 6), ("dnt_hep_ayni", repeating, 6)] {
        let mut answers = vec![write("c1", "stok.py", &code(80, "a")), say("ASIL_YANIT hazır.")];
        answers.extend(steps);
        let chat = chat_with(name, answers).await;
        let events = chat.send("stok takip betiği yaz").await;
        let (requests, added) = (chat.requests(), finished(&events)["tool_calls"].clone());
        println!("{name}: denetimde {added} araç, toplam {} model isteği", requests.len());
        assert!(requests.len() <= 2 + most + 1, "{}", requests.len());
        assert!(events.contains("\"reason\":\"completed\""), "{events}");
        assert!(shown(&chat, "ASIL_YANIT").0.contains("ASIL_YANIT"), "{:?}", rows(&chat).last());
    }
}

/// Denetim isteğinde beklenen bozulma.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Hangs,
    HangsAfterTool,
    Fails,
    SaysNothing,
    Overflows,
    Cut,
}

async fn faulty_engine(fault: Fault) -> (u16, Requests, tokio::task::JoinHandle<()>) {
    let requests = Requests::default();
    let seen = requests.clone();
    let chat = move |Json(body): Json<Value>| {
        let (turn, seen) = (seen.lock().unwrap().len(), seen.clone());
        seen.lock().unwrap().push(body);
        async move {
            let bad_turn = if fault == Fault::HangsAfterTool { 3 } else { 2 };
            let delta = match turn {
                0 => write("c1", "stok.py", &code(80, "a")),
                1 => say("ASIL_YANIT hazır."),
                2 if fault == Fault::HangsAfterTool => run("r1", "python stok.py"),
                t if t == bad_turn => match fault {
                    Fault::Hangs | Fault::HangsAfterTool => {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        say("geç")
                    }
                    Fault::Fails => return (StatusCode::BAD_REQUEST, "olmadı").into_response(),
                    Fault::Overflows => return (StatusCode::BAD_REQUEST, "request exceeds the available context size (32768 tokens)").into_response(),
                    Fault::SaysNothing => json!({}),
                    Fault::Cut => {
                        let half = format!("data: {}\n\ndata: {{\"error\":\"kota doldu\"}}\n\n", json!({ "choices": [{ "delta": { "content": "yarım söz" } }] }));
                        return ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], half).into_response();
                    }
                },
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
async fn whatever_breaks_the_answer_is_kept() {
    for fault in [Fault::Hangs, Fault::HangsAfterTool, Fault::Fails, Fault::SaysNothing, Fault::Overflows, Fault::Cut] {
        let chat = LongChat::with_engine(&format!("dnt_bozulma_{fault:?}"), 0, faulty_engine(fault).await).await;
        let started = std::time::Instant::now();
        let sending = tokio::spawn(chat.client.post(format!("{}/send", chat.url)).json(&json!({ "content": "stok takip betiği yaz" })).send());
        let stop_at = match fault { Fault::Hangs => 3, Fault::HangsAfterTool => 4, _ => 0 };
        if stop_at > 0 {
            while chat.requests().len() < stop_at {
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            // Uygulama tam bu anda kapansaydı kayıtta ne kalırdı?
            let (saved, loaded) = (shown(&chat, "ASIL_YANIT"), history(&chat));
            assert_eq!(saved.1, 1, "{fault:?}: yanıt denetim sürerken de kayıtlıdır");
            assert_ne!(loaded.last().unwrap()["role"], "user", "{fault:?}: yarım denetimin notu geçmişe girmez: {loaded:?}");
            chat.client.post(format!("{}/stop", chat.url)).send().await.unwrap();
        }
        tokio::time::timeout(Duration::from_secs(25), sending).await.expect("tur biter").unwrap().unwrap().text().await.unwrap();
        // Durdurulan turun kaydı akış kapandıktan hemen sonra yazılır.
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (last, seen) = shown(&chat, "ASIL_YANIT");
        println!("bozulma {fault:?}: {} ms, son satır {last:?}", started.elapsed().as_millis());
        assert!(last.starts_with("ASIL_YANIT hazır.") && seen == 1, "{fault:?}: {:?}", rows(&chat));
        chat.send("devam").await;
        let sent = messages(chat.requests().last().unwrap());
        assert_eq!(json!(sent).to_string().matches("ASIL_YANIT").count(), 1, "{fault:?}");
        assert!(sent.windows(2).all(|w| !(w[0]["role"] == "user" && w[1]["role"] == "user")), "{fault:?}");
        assert!(!sent.last().unwrap()["content"].as_str().unwrap().contains("[SELF-REVIEW"), "{fault:?}: yarım denetim yeni mesaja karışmaz");
    }
}

#[tokio::test]
async fn compaction_at_that_very_moment_loses_nothing() {
    let long = format!("UZUN_YANIT {}", "satır ".repeat(5000));
    let answers = vec![write("c1", "stok.py", &code(80, "a")), say(&long), say("## Done\nMODEL_ÖZETİ"), run("r1", "python stok.py"), say("Denedim, geçti."), say("Devam.")];
    let chat = LongChat::with_engine("dnt_sikistirma", 7, scripted_engine(32_768, answers).await).await;
    let events = chat.send("SON_İSTEK stok takip betiği yaz").await;
    let at = |needle: &str| events.find(needle).unwrap_or_else(|| panic!("{needle}: {}", &events[events.len().saturating_sub(3000)..]));
    assert!(at("\"phase\":\"started\"") < at("\"type\":\"context_compacted\""));
    assert!(json!(chat.requests()[3]).to_string().contains("SON_İSTEK"));
    let (last, seen) = shown(&chat, "UZUN_YANIT");
    assert!(last.starts_with("UZUN_YANIT") && last.ends_with("Denedim, geçti.") && seen == 1);
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("devam").await;
    let text = json!(messages(chat.requests().last().unwrap())).to_string();
    assert!(text.contains("MODEL_ÖZETİ") && text.contains("UZUN_YANIT") && text.contains("Denedim, geçti."));
}

#[tokio::test]
async fn the_users_own_folder_is_never_removed() {
    let chat = chat_with("dnt_klasor", vec![write("c1", "stok.py", &code(80, "a")), say("Hazır."), write("t", ".minus-deneme\\x.py", "y"), say("Denenmedi.")]).await;
    let dir = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap().join(".minus-deneme");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("onceden.txt"), "x").unwrap();
    chat.send("stok takip betiği yaz").await;
    assert!(dir.join("onceden.txt").exists(), "denetimden önce var olan klasör silinmez");
}

#[tokio::test]
async fn file_checks_come_first_and_open_plans_are_named() {
    let answers = vec![
        tool_call("p", "manage_todos", json!({ "action": "batch_create", "tasks": ["json yaz", "belge yaz"] })),
        write("c1", "a.json", "{bozuk"),
        say("Yazdım."),
        write("c2", "a.json", "{}"),
        say("Bitti."),
        say("Belge adımı açık kaldı."),
    ];
    let chat = chat_with("dnt_sira", answers).await;
    let events = chat.send("a.json ve belge yaz").await;
    let at = |needle: &str| events.find(needle).unwrap_or_else(|| panic!("{needle}: {events}"));
    assert!(at("\"passed\":false") < at("\"passed\":true") && at("\"passed\":true") < at("\"level\":\"light\""));
    assert!(notes(&chat)[0].contains("your plan still has open steps: json yaz; belge yaz"), "{}", notes(&chat)[0]);
}

#[tokio::test]
async fn turned_off_means_off() {
    let chat = chat_with("dnt_kapali", vec![write("c1", "stok.py", &code(80, "a")), say("Test ettim.")]).await;
    let config = format!("{}/api/self-review/config", chat.url.split("/api/").next().unwrap());
    let get = async || -> Value { chat.client.get(&config).send().await.unwrap().json().await.unwrap() };
    assert_eq!(get().await["enabled"], true);
    assert_eq!(chat.client.post(&config).json(&json!({})).send().await.unwrap().status(), 400);
    chat.client.post(&config).json(&json!({ "enabled": false })).send().await.unwrap();
    assert_eq!(get().await["enabled"], false);
    let events = chat.send("stok takip betiği yaz").await;
    assert!(!events.contains("self_review") && chat.requests().len() == 2, "{events}");
    assert!(!json!(chat.requests()).to_string().contains("WORK_NOTE"));
    fs::write(chat.state.paths.data_dir.join("self-review-config.json"), "{bozuk").unwrap();
    assert_eq!(get().await["enabled"], true, "varsayılan açıktır");
}

#[tokio::test]
async fn the_work_note_comes_early_and_only_once() {
    let asked = chat_with("dnt_not1", vec![write("c1", "stok.py", &code(80, "a")), say("Hazır."), say("Denenmedi.")]).await;
    asked.send("bana stok takip uygulaması yap").await;
    assert!(messages(&asked.requests()[0]).last().unwrap()["content"].as_str().unwrap().contains("WORK_NOTE"));
    // İstekten anlaşılmıyorsa ilk büyük yazmadan sonra, araç sonucunun sonunda.
    let grown = chat_with("dnt_not2", vec![write("c1", "stok.py", &code(80, "a")), write("c2", "stok.py", &code(90, "a")), say("Hazır."), say("Denenmedi."), say("Tamam.")]).await;
    grown.send("depodaki ürünleri takip etmek istiyorum").await;
    grown.send("sağ ol").await;
    for chat in [&asked, &grown] {
        let all = json!(messages(chat.requests().last().unwrap())).to_string();
        assert_eq!(all.matches("WORK_NOTE").count(), 1, "{all}");
        assert_prefix_kept(&chat.requests());
    }
}

#[tokio::test]
async fn a_helper_agent_gets_no_notes_of_its_own() {
    let chat = chat_with("dnt_altajan", vec![tool_call("s", "spawn_subagent", json!({ "task": "stok betiği için kod yaz" })), json!({}), say("Bitti.")]).await;
    chat.send("yardımcıya sor").await;
    let helper = chat.requests().into_iter().find(|r| messages(r)[0]["content"].as_str().is_some_and(|t| t.contains("alt-ajan"))).expect("alt ajan isteği");
    assert!(!helper.to_string().contains("SELF-REVIEW") && !helper.to_string().contains("WORK_NOTE"));
}

#[tokio::test]
async fn cloud_models_are_checked_the_same_way() {
    let chat = chat_with("dnt_bulut", vec![write("c1", "stok.py", &code(80, "a")), say("ASIL_YANIT hazır."), run("r1", "python stok.py"), say("Denedim, geçti."), say("Tamam.")]).await;
    let base = format!("{}/v1", minus_core::local_url(chat.state.paths.strata_port));
    let provider = json!([{ "id": "p", "provider": "custom", "name": "Deneme", "base_url": base, "api_key": "sahte", "model": "bulut-m", "context_size": 32768, "enabled": true, "active": true }]);
    fs::write(chat.state.paths.data_dir.join("cloud-providers.json"), provider.to_string()).unwrap();
    let events = chat.send("stok takip betiği yaz").await;
    assert!(events.contains("\"engine\":\"cloud-custom\""), "{events}");
    assert_eq!(finished(&events)["level"], "thorough");
    assert_eq!(chat.requests().len(), 4, "işin iki isteğine denetimin iki isteği eklenir; bulutta ikisi de ücretlidir");
    assert_eq!(shown(&chat, "ASIL_YANIT").0, "ASIL_YANIT hazır.\n\nDenedim, geçti.");
}

/// Denetim sürerken işin dışındaki dosyaya yazılmaz, silinmez; deneme klasörü ve işin kendi dosyası açıktır.
#[tokio::test]
async fn the_check_cannot_touch_other_files() {
    let other = env::temp_dir().join(format!("minus_dokunma_{}.txt", std::process::id()));
    fs::write(&other, "kullanıcının").unwrap();
    let path = other.to_string_lossy().into_owned();
    let answers = vec![
        write("c1", "stok.py", &code(80, "a")),
        say("ASIL_YANIT"),
        write("t1", &path, "ezildi"),
        write("t2", ".minus-deneme\\..\\kacis.txt", "x"),
        tool_call("t3", "call_expert_tool", json!({ "tool": "note_write", "args": { "name": "denetim", "content": "x" } })),
        write("t4", ".minus-deneme\\dene.py", "x"),
        write("t5", "stok.py", &code(81, "b")),
        say("Düzelttim ASIL_YANIT"),
    ];
    let chat = chat_with("dnt_dokunma", answers).await;
    chat.send("stok takip betiği yaz").await;
    let results: HashMap<String, bool> = rows(&chat).iter().filter(|m| m["role"] == "tool").map(|m| (m["tool_call_id"].as_str().unwrap().to_string(), m["tool_meta"]["is_error"] == true)).collect();
    println!("reddedilenler: {results:?}");
    assert_eq!(fs::read_to_string(&other).unwrap(), "kullanıcının");
    let _ = fs::remove_file(&other);
    for (id, refused) in [("c1", false), ("t1", true), ("t2", true), ("t3", true), ("t4", false), ("t5", false)] {
        assert_eq!(results[id], refused, "{id}");
    }
}

/// Hız istenmiş büyük iş: araç çalışmaz, tek kısa istekle yalnızca denenmediği söylenir.
#[tokio::test]
async fn quick_big_work_only_says_it_was_not_run() {
    let answers = vec![write("c1", "site.html", &code(200, "a")), say("ASIL_YANIT"), say("Bu kod henüz çalıştırılmadı.")];
    let chat = chat_with("dnt_soyle", answers).await;
    let events = chat.send("hızlıca bir blog sitesi yap").await;
    assert_eq!((chat.requests().len(), finished(&events)["level"].clone()), (3, json!("tell")));
    assert!(notes(&chat)[0].chars().count() < 300, "{}", notes(&chat)[0]);
    assert_eq!(shown(&chat, "ASIL_YANIT").0, "ASIL_YANIT\n\nBu kod henüz çalıştırılmadı.");
}

/// Denetim sırasında işe ait olmayan bir dosya değişirse model bunu öğrenir ve arayüze bildirilir.
#[tokio::test]
async fn a_side_effect_is_reported_to_the_model() {
    let mut answers = vec![write("c1", "stok.py", &code(80, "a")), say("ASIL_YANIT"), write("t1", ".minus-deneme\\dene.py", "x")];
    answers.extend((0..4).map(|i| write(&format!("t2{i}"), ".minus-deneme\\dene.py", &format!("x{i}"))));
    answers.extend([say("veri.csv de değişti."), say("Rica ederim."), say("Evet.")]);
    let chat = chat_with("dnt_yanetki", answers).await;
    let dir = session_sandbox_dir(&chat.state.paths.root, &chat.sid).unwrap();
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("veri.csv"), "1").unwrap();
    let (file, sign) = (dir.join("veri.csv"), dir.join(".minus-deneme").join("dene.py"));
    let program = std::thread::spawn(move || {
        while !sign.exists() {
            std::thread::sleep(Duration::from_millis(1));
        }
        fs::write(file, "22").unwrap();
    });
    let events = chat.send("stok takip betiği yaz").await;
    program.join().unwrap();
    let told = json!(chat.requests().last()).to_string();
    assert_eq!(told.matches("changed files that are not part of this job").count(), 1);
    assert_eq!(finished(&events)["side_effects"].as_array().unwrap().len(), 1, "{}", finished(&events));
    chat::invalidate_session_prefix_cache(&chat.sid);
    chat.send("sağ ol").await;
    assert_prefix_kept(&chat.requests());
}
