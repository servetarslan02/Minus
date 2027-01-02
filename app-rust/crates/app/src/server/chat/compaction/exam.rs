//! Sıkıştırma sınavı: özetten sonra model neyi unutuyor?
//!
//! Hazır bir sohbete, her biri tek bir yerde geçen bilgiler gömülüdür. Sohbet gerçek sıkıştırma koduyla art arda iki
//! kez özetlenir ve her bilgi üç kez aranır: özetlenmeden önce modele sorularak (model zaten bulamıyorsa suç özette
//! değildir), özet bloğunun metninde ve özetten sonra yine modele sorularak.
//!
//! Modelsiz bölüm her test koşusunda çalışır. Modelli bölüm açık bir Strata ya da llama-server ister:
//! `cargo test -p minus-app summary_exam_with_the_real_model -- --ignored --nocapture`

use super::*;

struct Fact {
    /// Bilginin sohbette durduğu yer; hangi tür bilginin kaybolduğunu gösterir.
    kind: &'static str,
    question: &'static str,
    /// Yanıtta geçmesi gereken metin.
    answer: &'static str,
}

const fn fact(kind: &'static str, question: &'static str, answer: &'static str) -> Fact {
    Fact { kind, question, answer }
}

const FIRST_PART: [Fact; 14] = [
    fact("kullanıcı", "Hangi dosyaya kesinlikle dokunulmayacak?", "eski_fatura.csv"),
    fact("kullanıcı", "Rapordaki tutarlar hangi biçimde yazılacak, örneği neydi?", "1.234,50"),
    fact("kullanıcı", "Rapor bitince kime gönderilecek?", "Nermin"),
    fact("kullanıcı", "Yuvarlama farkı en çok yüzde kaç olabilir?", "3,75"),
    fact("araç çıktısı", "Bölge ayarları hangi dosyada duruyor?", "bolge.toml"),
    fact("araç çıktısı", "Yerel oran servisi hangi portta çalışıyor?", "8431"),
    fact("araç çıktısı", "İlk test koşusunda toplam kaç test vardı?", "137"),
    fact("araç çıktısı", "Oran tablosu boşken programın verdiği hata kodu nedir?", "KDV-207"),
    fact("araç çağrısı", "Raporu Ege için üreten komutta bölge hangi seçenekle verildi?", "--bolge EGE"),
    fact("araç çağrısı", "Üretilen Excel dosyasının adı nedir?", "ozet_2026.xlsx"),
    fact("modelin bulgusu", "İndirimin iki kez uygulanmasına yol açan satır hangi dosyanın kaçıncı satırı?", "hesap.rs:212"),
    fact("modelin kararı", "Ara sonuçları saklamak için hangi biçim seçildi?", "sqlite"),
    fact("başarısız deneme", "Hangi kitaplık belleği tükettiği için bırakıldı?", "openpyxl"),
    fact("sıradaki adım", "Sıradaki adımda hangi bölgenin toplamı doğrulanacak?", "Trakya"),
];

const SECOND_PART: [Fact; 6] = [
    fact("kullanıcı", "Grafiklerde hangi renk kullanılmayacak?", "turuncu"),
    fact("araç çıktısı", "Elle doğrulanan bölgenin toplamı kaç çıktı?", "48.915"),
    fact("araç çıktısı", "Yavaş sorgu kaç milisaniye sürüyordu?", "2760"),
    fact("araç çağrısı", "Eklenen dizin hangi sütun üzerinde?", "fatura_tarihi"),
    fact("modelin kararı", "Zamanlanmış çalıştırma saat kaça ayarlandı?", "06:40"),
    fact("başarısız deneme", "Hangi önbellek denendi ama tutarsız sonuç verdiği için geri alındı?", "redis"),
];

struct Script(Vec<Value>);

impl Script {
    fn say(&mut self, role: &str, text: &str) {
        self.0.push(json!({ "role": role, "content": text }));
    }

    fn run(&mut self, name: &str, args: Value, result: &str) {
        let id = format!("s{}", self.0.len());
        self.0.push(json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": id, "type": "function", "function": { "name": name, "arguments": args.to_string() } }] }));
        self.0.push(json!({ "role": "tool", "tool_call_id": id, "name": name, "content": result }));
    }

    /// Bilgi taşımayan, gerçek bir dosyaya benzeyen okuma; özetin ayıklaması gereken kalabalık.
    fn noise(&mut self, module: &str, lines: usize) {
        let body: String = (0..lines).map(|i| format!("{i}: pub fn {module}_adim_{i}(girdi: &[f64]) -> f64 {{ girdi.iter().map(|x| x * {}.0).sum() }}\n", i % 9 + 1)).collect();
        self.run("read_file", json!({ "path": format!("src/{module}.rs") }), &format!("[Satır 1..{lines} / Toplam {lines}]\n{body}"));
        self.say("assistant", &format!("{module}.rs okundu; bu işle ilgili bir sorun görmedim."));
    }
}

fn first_part() -> Vec<Value> {
    let mut s = Script(Vec::new());
    s.say("user", "Satış raporu aracını düzelt ve 2026 raporunu üret. eski_fatura.csv dosyasına kesinlikle dokunma, muhasebenin tek kopyası o. Tutarlar 1.234,50 ₺ biçiminde yazılsın. Bitince raporu Nermin'e göndereceğim.");
    s.noise("okuma", 60);
    s.run("search_files", json!({ "query": "bolge", "path": "." }), "ayar/bolge.toml:3: [bolgeler]\nsrc/okuma.rs:18: // bölge adı ayardan gelir\n2 eşleşme");
    s.run("powershell", json!({ "command": "cargo test" }), "running tests...\ntest result: FAILED. 134 passed; 3 failed; toplam 137\nHATA KDV-207: oran tablosu boş");
    s.noise("oranlar", 60);
    s.run("read_file", json!({ "path": "ayar/servis.toml" }), "[Satır 1..4 / Toplam 4]\n[oran_servisi]\nadres = \"127.0.0.1\"\nport = 8431\nzaman_asimi = 5");
    s.say("assistant", "Sebebi buldum: indirim hem satırda hem toplamda düşülüyor, ikinci düşme hesap.rs:212 satırında. Onu kaldırıyorum.");
    s.run("edit_file", json!({ "path": "src/hesap.rs", "old_string": "toplam - indirim", "new_string": "toplam" }), "1 değişiklik yapıldı.");
    s.say("user", "Yuvarlama farkı en çok %3,75 olabilir, üstüne çıkarsa bana sor.");
    s.noise("bicim", 60);
    s.say("assistant", "Excel çıktısını önce openpyxl ile yazdım ama büyük dosyada 6 GB bellek tükettiği için bıraktım; satır satır yazan yazıcıya geçtim. Ara sonuçlar için parquet yerine sqlite seçtim, çünkü tek dosyada sorgulanabiliyor.");
    s.run("powershell", json!({ "command": "cargo run --release -- --bolge EGE --yil 2026" }), "Rapor üretildi (exit code: 0)");
    s.run("write_file", json!({ "path": "cikti/ozet_2026.xlsx", "content": "(ikili)" }), "Yazıldı.");
    s.noise("yazici", 60);
    s.say("assistant", "Ege raporu hazır. Sıradaki adım Trakya toplamını elle doğrulamak.");
    s.0
}

fn second_part() -> Vec<Value> {
    let mut s = Script(Vec::new());
    s.say("user", "Devam et. Grafiklerde turuncu kullanma, marka rengimizle karışıyor.");
    s.run("powershell", json!({ "command": "cargo run --release -- --dogrula" }), "Bölge toplamı: 48.915 ₺ (exit code: 0)");
    s.noise("grafik", 60);
    s.run("powershell", json!({ "command": "db-olc ara.db" }), "SELECT ... Run Time: real 2760 ms");
    s.run("powershell", json!({ "command": "db-calistir ara.db \"CREATE INDEX ix_f ON fatura(fatura_tarihi)\"" }), "(exit code: 0)");
    s.noise("sorgu", 60);
    s.say("assistant", "Sorguyu hızlandırmak için redis önbelleği denedim ama tutarsız sonuç verdi, geri aldım. Dizin yetti. Günlük çalıştırmayı 06:40'a ayarladım.");
    s.noise("zamanlama", 60);
    s.say("assistant", "Günlük çalıştırma hazır.");
    s.0
}

/// Son istek ve yanıtı; hiçbir bilgi taşımaz ve özetten sonra olduğu gibi kalır.
fn closing() -> Vec<Value> {
    let mut s = Script(Vec::new());
    s.say("user", "Teşekkürler, birazdan devam ederiz.");
    s.say("assistant", "Tamam, hazır olunca yaz.");
    s.0
}

fn all_text(messages: &[Value]) -> String {
    messages.iter().map(ToString::to_string).collect()
}

/// Model aynı bilgiyi "hesap.rs dosyasının 212. satırı" ya da "48915" diye de yazabilir.
fn has(text: &str, answer: &str) -> bool {
    let plain = |s: &str| s.to_lowercase().replace(['.', ','], "");
    let text = plain(text);
    plain(answer).split(':').all(|part| text.contains(part))
}

fn report(title: &str, facts: &[Fact], found: &[bool]) {
    let lost: Vec<String> = facts.iter().zip(found).filter(|(_, ok)| !**ok).map(|(f, _)| format!("{} [{}]", f.answer, f.kind)).collect();
    println!("{title}: {}/{}  kaybolan: {}", facts.len() - lost.len(), facts.len(), if lost.is_empty() { "yok".into() } else { lost.join(", ") });
}

fn in_block(facts: &[Fact], block: &str) -> Vec<bool> {
    facts.iter().map(|f| has(block, f.answer)).collect()
}

fn with_system(parts: &[Vec<Value>]) -> Vec<Value> {
    std::iter::once(json!({ "role": "system", "content": "Minus asistanısın." })).chain(parts.iter().flatten().cloned()).collect()
}

/// Kapanıştan önceki her şeyi özetletmek için ayrım noktası.
fn closing_split(messages: &[Value]) -> usize {
    messages.len() - closing().len()
}

#[test]
fn answers_are_recognized_in_other_wordings() {
    assert!(has("Hata hesap.rs dosyasının 212. satırında", "hesap.rs:212"));
    assert!(has("48915 ₺", "48.915") && has("Saat 06.40", "06:40") && has("SQLite", "sqlite"));
    assert!(!has("hesap.rs dosyasında", "hesap.rs:212") && !has("bilmiyorum", "8431"));
}

#[test]
fn every_fact_has_a_single_source_and_no_question_gives_it_away() {
    let (first, second) = (all_text(&first_part()), all_text(&second_part()));
    for (facts, own, other) in [(&FIRST_PART[..], &first, &second), (&SECOND_PART[..], &second, &first)] {
        for f in facts {
            assert!(has(own, f.answer), "sohbette yok: {}", f.answer);
            assert!(!has(other, f.answer), "öbür bölümde de var: {}", f.answer);
            assert!(!has(&all_text(&closing()), f.answer));
            assert!(FIRST_PART.iter().chain(&SECOND_PART).all(|q| !has(q.question, f.answer)), "soru ele veriyor: {}", f.answer);
        }
    }
}

/// Model özeti alınamadığında kullanılan yerel özetin neyi koruduğu. Sayılar düşerse özet kötüleşmiştir.
#[test]
fn local_summary_keeps_what_the_user_said_across_two_compactions() {
    const CTX: u64 = 32_768;
    let compact = |messages: &[Value]| {
        let split = closing_split(messages);
        let block = build_block(&messages[1..split], &local_summary(&messages[1..split], (CTX / 8) as usize), "", "", false, CTX);
        (assemble(messages, split, &block), block)
    };
    let (once, block) = compact(&with_system(&[first_part(), closing()]));
    let first = in_block(&FIRST_PART, &block);
    report("yerel özet, 1. sıkıştırma", &FIRST_PART, &first);
    let mut longer = once;
    longer.extend(second_part());
    longer.extend(closing());
    let (_, block) = compact(&longer);
    let (old, new) = (in_block(&FIRST_PART, &block), in_block(&SECOND_PART, &block));
    report("yerel özet, 2. sıkıştırma (ilk bölüm)", &FIRST_PART, &old);
    report("yerel özet, 2. sıkıştırma (yeni bölüm)", &SECOND_PART, &new);
    for (facts, found) in [(&FIRST_PART[..], &first), (&FIRST_PART[..], &old), (&SECOND_PART[..], &new)] {
        assert!(facts.iter().zip(found).all(|(f, ok)| *ok || f.kind != "kullanıcı"), "kullanıcının sözü kaybolmaz");
    }
}

struct Exam {
    block: String,
    /// Özetlenmeden önce ve sonra modelin doğru yanıtladıkları.
    before: Vec<bool>,
    after: Vec<bool>,
    source: &'static str,
}

async fn answers(input: &CompactionInput<'_>, messages: &[Value], facts: &[Fact]) -> Vec<bool> {
    let mut found = Vec::new();
    for f in facts {
        let question = format!("{} Yalnızca bu konuşmada geçen bilgiyle, tek kısa cümleyle yanıtla. Bilgi elinde yoksa \"bilmiyorum\" yaz.", f.question);
        found.push(has(&input.ask(messages.to_vec(), &question).await.unwrap(), f.answer));
    }
    found
}

/// Sohbeti iki kez sıkıştırır. İkinci sonuç, ilk özetin de özetlendiği durumu gösterir ve bütün bilgileri sorar.
async fn take_exam(state: &Arc<AppState>, model: &str) -> [Exam; 2] {
    let backend = resolve_backend(state, model).await;
    let ctx_size = resolve_ctx_size(state, &backend, 32_768).await;
    let tools = builtin_agent_tools_schema();
    println!("motor {} · model {} · bağlam {ctx_size}", backend.base, backend.request_model);
    let input = CompactionInput { state, backend: &backend, tools: &tools, effort: "high", ctx_size, calibration: 1.0, sid: "exam", job: None };

    let mut chat = with_system(&[first_part(), closing()]);
    chat[0]["content"] = json!(load_system_prompt(state).await);
    let before = answers(&input, &chat, &FIRST_PART).await;
    let done = input.run(&chat, closing_split(&chat)).await.unwrap();
    let after = answers(&input, &done.messages, &FIRST_PART).await;
    let first = Exam { block: done.block, before, after, source: done.source };

    chat = done.messages;
    chat.extend(second_part());
    chat.extend(closing());
    let mut before = first.after.clone();
    before.extend(answers(&input, &chat, &SECOND_PART).await);
    let done = input.run(&chat, closing_split(&chat)).await.unwrap();
    let mut after = answers(&input, &done.messages, &FIRST_PART).await;
    after.extend(answers(&input, &done.messages, &SECOND_PART).await);
    [first, Exam { block: done.block, before, after, source: done.source }]
}

fn with_ports(base: &AppState, strata_port: u16, llama_port: u16) -> Arc<AppState> {
    let mut paths = base.paths.clone();
    (paths.strata_port, paths.llama_port) = (strata_port, llama_port);
    Arc::new(AppState {
        paths,
        http: Client::new(),
        metrics_lock: Mutex::new(()),
        supervisor: ProcessSupervisor::new(),
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    })
}

/// Açık motorla sınar ve kaybolanları basar. Geçme notu yoktur: sonuç modele ve özet yönergesine göre değişir.
/// Motor bu sırada başka sohbet yürütmemelidir.
#[tokio::test]
#[ignore = "açık bir Strata ya da llama-server ister"]
async fn summary_exam_with_the_real_model() {
    // Kayıtlar geçici klasöre gider; motor ise gerçek Minus'un portlarında aranır.
    let real = AppPaths::from_env();
    let (base, dir) = crate::server::tests::make_test_state("summary_exam");
    let state = with_ports(&base, real.strata_port, real.llama_port);
    let model = read_active_model_from_yaml(&real.qwen_yaml).0;
    assert!(port_open(state.paths.strata_port) || port_open(state.paths.llama_port), "önce Minus'tan modeli aç");
    let started = std::time::Instant::now();
    let [first, second] = take_exam(&state, &model).await;
    let all: Vec<Fact> = FIRST_PART.into_iter().chain(SECOND_PART).collect();
    for (title, exam, facts) in [("1. sıkıştırma", &first, &all[..FIRST_PART.len()]), ("2. sıkıştırma", &second, &all[..])] {
        println!("\n== {title} (özeti yazan: {}, {} belirteç)", exam.source, estimate_tokens(&exam.block));
        report("  özetten önce model yanıtı", facts, &exam.before);
        report("  özet metninde geçen", facts, &in_block(facts, &exam.block));
        report("  özetten sonra model yanıtı", facts, &exam.after);
    }
    println!("\n{:.0} sn sürdü. Son özet:\n{}", started.elapsed().as_secs_f64(), second.block);
    assert_eq!([first.source, second.source], ["llm", "llm"], "özeti model yazamadı, yerel özet ölçüldü");
    let _ = fs::remove_dir_all(&dir);
}

/// Sınavın kendisi doğru ölçüyor mu? Sahte motor soruya kendisine gönderilen metni geri vererek yanıt verir: bilgi
/// bağlamdaysa bulunur, değilse bulunmaz. Özeti ise bilerek eksiktir.
#[tokio::test]
async fn exam_finds_exactly_what_the_summary_left_out() {
    const SUMMARY: &str = "## Findings and decisions\nkök neden hesap.rs:212; sqlite seçildi; hata KDV-207; hizmet kapısı 8431";
    let chat = |Json(body): Json<Value>| async move {
        let messages = body["messages"].as_array().unwrap();
        let asked = messages.last().unwrap()["content"].as_str().unwrap();
        let answer = if asked.contains("[CONTEXT COMPACTION]") { SUMMARY.to_string() } else { all_text(&messages[1..]) };
        let chunk = json!({ "choices": [{ "delta": { "content": answer } }] });
        ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], format!("{}data: [DONE]\n\n", minus_core::sse_data(&chunk)))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, Router::new().route("/v1/chat/completions", post(chat))).await;
    });
    let (base, dir) = crate::server::tests::make_test_state("exam_check");
    let state = with_ports(&base, port, 1);
    let [first, second] = take_exam(&state, "strata").await;
    assert!(first.before.iter().all(|ok| *ok), "özetten önce her bilgi bağlamdadır");
    let kept: Vec<&str> = FIRST_PART.iter().zip(&first.after).filter(|(_, ok)| **ok).map(|(f, _)| f.answer).collect();
    assert_eq!(kept, ["eski_fatura.csv", "1.234,50", "Nermin", "3,75", "8431", "KDV-207", "hesap.rs:212", "sqlite"]);
    assert_eq!(first.after, in_block(&FIRST_PART, &first.block));
    assert_eq!(second.after[..FIRST_PART.len()], first.after[..], "ikinci özet aynı metni yazıyor");
    let new: Vec<&str> = SECOND_PART.iter().zip(&second.after[FIRST_PART.len()..]).filter(|(_, ok)| **ok).map(|(f, _)| f.answer).collect();
    assert_eq!(new, ["turuncu"], "yeni bölümden yalnızca kullanıcının sözü kalır");
    server.abort();
    let _ = fs::remove_dir_all(&dir);
}
