//! Ölçüm programı (ürüne girmez): her aracı gerçek yürütücüden geçirir, süre ve çıktıyı dosyaya yazar.
use super::tests::make_test_state;
use super::*;

struct Olcum { out: PathBuf, rows: Vec<Value> }
impl Olcum {
    fn one(&mut self, name: &str, tool: &str, n: usize, mut f: impl FnMut(usize) -> String) -> String {
        let mut ms = Vec::new();
        let mut last = String::new();
        for i in 0..n {
            let t = std::time::Instant::now();
            last = f(i);
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        ms.sort_by(f64::total_cmp);
        let budget = minus_agent::tool_output::call_char_budget(tool, 131_072, 20, 1);
        let (ctx, _) = minus_agent::tool_output::fit_tool_output(tool, name, &last, budget);
        fs::write(self.out.join(format!("{name}.txt")), &ctx).unwrap();
        self.rows.push(json!({"case": name, "tool": tool, "ms": ms[ms.len() / 2], "max_ms": ms[ms.len() - 1], "raw_chars": last.chars().count(), "ctx_chars": ctx.chars().count()}));
        last
    }
}

#[test]
#[ignore]
fn olc() {
    let out = PathBuf::from(env::var("OLCUM_OUT").unwrap_or_else(|_| r"Z:\tmp\olcum".into()));
    fs::create_dir_all(&out).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let _enter = rt.enter();
    let (state, dir) = make_test_state("olcum");
    let sid = "olcum";
    let repo = r"Z:\tmp\korpus";
    let mut o = Olcum { out: out.clone(), rows: Vec::new() };
    fs::write(out.join("schema.json"), builtin_agent_tools_schema().to_string()).unwrap();
    let st = state.clone();
    let run = move |tool: &str, args: Value| execute_agent_tool_with_ctx(&st, Some(sid), tool, &args).combined;

    // Dosya okuma
    let big: String = (1..=20_000).map(|i| format!("satır {i}: İstanbul'da ölçüm değeri {}\n", i * 7)).collect();
    fs::write(dir.join("buyuk.txt"), &big).unwrap();
    fs::write(dir.join("dev.log"), "x kayıt satırı 12345\n".repeat(900_000)).unwrap();
    fs::write(dir.join("ansi.txt"), encoding_rs::WINDOWS_1254.encode("İğne ışık şoför çığ\n").0).unwrap();
    fs::write(dir.join("tek.json"), format!("[{}]", "{\"a\":1},".repeat(20_000))).unwrap();
    let p = |n: &str| dir.join(n).to_string_lossy().to_string();
    let src = format!(r"{repo}\crates\app\src\server\tools_fs.rs");
    o.one("read_kucuk", "read_file", 9, |_| run("read_file", json!({"path": format!(r"{repo}\crates\tools\src\lib.rs")})));
    o.one("read_buyuk", "read_file", 9, |_| run("read_file", json!({"path": p("buyuk.txt")})));
    o.one("read_aralik", "read_file", 9, |_| run("read_file", json!({"path": p("buyuk.txt"), "start_line": 15000, "end_line": 15100})));
    o.one("read_dev_aralik", "read_file", 3, |_| run("read_file", json!({"path": p("dev.log"), "start_line": 500000, "end_line": 500010})));
    o.one("read_ansi", "read_file", 3, |_| run("read_file", json!({"path": p("ansi.txt")})));
    o.one("read_tek_satir", "read_file", 3, |_| run("read_file", json!({"path": p("tek.json")})));
    o.one("read_yok", "read_file", 3, |_| run("read_file", json!({"path": format!(r"{repo}\crates\app\src\server\tool_fs.rs")})));
    if Path::new(r"Z:\tmp\ornek.pdf").exists() {
        o.one("read_pdf", "read_file", 3, |_| run("read_file", json!({"path": r"Z:\tmp\ornek.pdf"})));
    }
    // Yazma ve düzenleme
    o.one("write_200satir", "write_file", 9, |i| run("write_file", json!({"path": p("yeni.txt"), "content": format!("{i}\n{}", "içerik satırı\n".repeat(200))})));
    fs::copy(&src, dir.join("kod.rs")).unwrap();
    let block: String = (0..40).map(|i| format!("    let deger_{i} = hesapla({i});\n")).collect();
    let text = fs::read_to_string(dir.join("kod.rs")).unwrap().replace("\r\n", "\n");
    fs::write(dir.join("kod.rs"), format!("{text}\nfn olcum_blok() {{\n{block}}}\n")).unwrap();
    o.one("edit_tek_satir", "edit_file", 9, |i| run("edit_file", json!({"path": p("kod.rs"), "old_text": format!("hesapla({})", if i == 0 { "3".to_string() } else { format!("3{}", i - 1 + 100) }), "new_text": format!("hesapla(3{})", i + 100)})));
    let b2 = fs::read_to_string(dir.join("kod.rs")).unwrap();
    let b2 = &b2[b2.find("fn olcum_blok").unwrap()..];
    let (mut old, mut new) = (b2.to_string(), b2.replacen("deger_7 ", "deger_yedi ", 1));
    o.one("edit_40satirda_1", "edit_file", 5, |_| { let r = run("edit_file", json!({"path": p("kod.rs"), "old_text": old, "new_text": new})); std::mem::swap(&mut old, &mut new); r });
    o.one("edit_bulunamadi", "edit_file", 5, |_| run("edit_file", json!({"path": p("kod.rs"), "old_text": "fn olcum_blokk() {\n", "new_text": "x"})));
    // Arama
    o.one("search_literal", "search_files", 9, |_| run("search_files", json!({"path": repo, "query": "truncate_utf8_chars"})));
    o.one("search_cok", "search_files", 9, |_| run("search_files", json!({"path": repo, "query": "fn "})));
    o.one("search_yok", "search_files", 9, |_| run("search_files", json!({"path": repo, "query": "boyle_bir_sey_yok_ki"})));
    o.one("search_turkce", "search_files", 9, |_| run("search_files", json!({"path": repo, "query": "İZİN|güvenlik engeli"})));
    o.one("search_baglam", "search_files", 9, |_| run("search_files", json!({"path": repo, "query": "fn find_edit_spans", "context_lines": 3})));
    o.one("find_glob", "find_files", 9, |_| run("find_files", json!({"path": repo, "pattern": "*.rs"})));
    o.one("find_ad", "find_files", 9, |_| run("find_files", json!({"path": repo, "pattern": "tool_runner"})));
    fs::create_dir_all(dir.join("kalabalik")).unwrap();
    for i in 0..1500 { fs::write(dir.join("kalabalik").join(format!("dosya_{i:04}.txt")), "x").unwrap(); }
    o.one("list_normal", "list_directory", 9, |_| run("list_directory", json!({"path": format!(r"{repo}\crates\app\src\server")})));
    o.one("list_1500", "list_directory", 5, |_| run("list_directory", json!({"path": p("kalabalik")})));
    o.one("tree_depo", "directory_tree", 5, |_| run("directory_tree", json!({"path": repo})));
    o.one("tree_derinlik1", "directory_tree", 5, |_| run("directory_tree", json!({"path": repo, "max_depth": 1})));
    o.one("analyze", "analyze_project", 5, |_| run("analyze_project", json!({"path": repo})));
    o.one("ast", "ast_search", 3, |_| run("ast_search", json!({"path": repo, "pattern": "fn $N() { $$$ }", "lang": "rust"})));
    // Kabuk komutuna eklenen dosya izlemesi: ilk ve sonraki komutların ek süresi
    for (name, n) in [("izleme_ilk", 1), ("izleme_sonra", 9)] {
        o.one(name, "powershell", n, |_| tools_fs::with_shell_history(&state, Some(sid), Path::new(repo), || ToolExecResult::success(String::new(), 0)).combined);
    }
    // Beceriler
    let skills = PathBuf::from(r"Z:\tmp\beceriler");
    fn copy(a: &Path, b: &Path) { fs::create_dir_all(b).unwrap(); for e in fs::read_dir(a).unwrap().flatten() { let t = b.join(e.file_name()); if e.path().is_dir() { copy(&e.path(), &t) } else { fs::copy(e.path(), t).unwrap(); } } }
    copy(&skills, &state.paths.skills_dir);
    o.one("read_skill", "read_skill", 5, |_| run("read_skill", json!({"name": "kodlama"})));
    o.one("read_skill_sculta", "read_skill", 5, |_| run("read_skill", json!({"name": "sculta"})));
    o.one("search_skills", "search_skills", 5, |_| run("search_skills", json!({"query": "web sitesi yayınla"})));
    o.one("create_skill", "create_skill", 3, |i| run("create_skill", json!({"name": format!("deneme-{i}"), "description": "Deneme becerisi", "content": "# Deneme\nAdımlar"})));
    // Araç bulma: MCP dizini
    fs::create_dir_all(state.paths.arac_index_db.parent().unwrap()).unwrap();
    with_db_write(&state.paths.arac_index_db, |c| c.execute_batch("CREATE TABLE IF NOT EXISTS araclar(ns TEXT, ad TEXT, baslik TEXT, aciklama TEXT, semajson TEXT, kategori TEXT, guncelleme REAL, PRIMARY KEY(ns, ad))")).unwrap();
    for q in ["belgelerimde ara", "create a note", "geçmiş sohbetlerde bul", "klasör ağacı göster", "unuttur hafızadan sil"] {
        let tag = format!("find_tool_{}", q.split(' ').next().unwrap());
        o.one(&tag, "find_tool", 5, |_| run("find_tool", json!({"query": q})));
    }
    // Hafıza, graf, notlar, sohbetler
    let konu = ["kahve", "araba", "yedek", "sunucu", "Python", "Rust", "toplantı", "tatil", "kira", "spor"];
    for i in 0..300 {
        let _ = add_memory_scoped(&state.paths.memory_db, &format!("Kullanıcı {} konusunda {i}. tercihini belirtti: seçenek {}", konu[i % 10], i * 3), "tercih", konu[i % 10], 0.6, "");
    }
    o.one("memory_add", "memory_add", 5, |i| run("memory_add", json!({"content": format!("Kullanıcının {i}. kedisinin adı Pamuk{i}"), "category": "aile"})));
    o.one("memory_search", "memory_search", 9, |_| run("memory_search", json!({"query": "araba tercihi"})));
    o.one("memory_search_yok", "memory_search", 5, |_| run("memory_search", json!({"query": "zürafa"})));
    o.one("memory_status", "memory_status", 5, |_| run("memory_status", json!({})));
    o.one("memory_update", "memory_update", 3, |i| run("memory_update", json!({"id": i + 1, "content": format!("Kullanıcı kahveyi sütsüz içer {i}")})));
    o.one("memory_delete", "memory_delete", 3, |i| run("memory_delete", json!({"id": i + 20})));
    for i in 0..300 { run("memory_graph_add", json!({"subject": format!("Proje{}", i % 30), "relation": "kullanır", "object": format!("Araç{i}")})); }
    o.one("graph_add", "memory_graph_add", 5, |i| run("memory_graph_add", json!({"subject": "Servis", "relation": "kullanır", "object": format!("Kutu{i}")})));
    o.one("graph_query", "memory_graph_query", 9, |_| run("memory_graph_query", json!({"query": "Proje7 ne kullanıyor"})));
    for i in 0..200 { run("note_write", json!({"name": format!("not-{i:03}"), "content": format!("# {} notu {i}\n{}", konu[i % 10], "Bugün şunları konuştuk ve karar verdik.\n".repeat(20))})); }
    o.one("note_write", "note_write", 5, |i| run("note_write", json!({"name": format!("yeni-{i}"), "content": "kısa not"})));
    o.one("notes_list", "notes_list", 5, |_| run("notes_list", json!({})));
    o.one("note_search", "note_search", 5, |_| run("note_search", json!({"query": "toplantı"})));
    o.one("note_read", "note_read", 5, |_| run("note_read", json!({"name": "not-006"})));
    let call = |i: usize| vec![
        json!({"role": "assistant", "content": null, "tool_calls": [{"id": format!("c{i}"), "type": "function", "function": {"name": "read_file", "arguments": "{\"path\":\"a.rs\"}"}}]}),
        json!({"role": "tool", "tool_call_id": format!("c{i}"), "name": "read_file", "content": "kod satırı\n".repeat(400)}),
    ];
    for s in 0..120 { for t in 0..3 {
        save_direct_turn_to_session_db(&state.paths.session_db, &format!("sohbet-{s:03}"), "minus", "m", &format!("{} hakkında soru {t}", konu[s % 10]), &call(t), &format!("{} için yanıt: karar {s}-{t} verildi.", konu[s % 10]), "", 10, 10);
    } }
    o.one("list_sessions", "list_sessions", 5, |_| run("list_sessions", json!({})));
    o.one("read_session", "read_session", 5, |_| run("read_session", json!({"id": "sohbet-005"})));
    o.one("session_search", "session_search", 5, |_| run("session_search", json!({"query": "toplantı karar"})));
    // Görev listesi
    let st2 = state.clone();
    let todo = move |a: Value| { let mut a = a; a["_session_id"] = json!(sid); execute_agent_tool_with_ctx(&st2, Some(sid), "manage_todos", &a).combined };
    o.one("todos_create", "manage_todos", 1, |_| todo(json!({"action": "batch_create", "tasks": ["Kodu oku", "Hatayı bul", "Test yaz", "Düzelt", "Testleri koş"]})));
    o.one("todos_update", "manage_todos", 1, |_| todo(json!({"action": "update", "id": "todo_1", "status": "done"})));
    o.one("todos_list", "manage_todos", 5, |_| todo(json!({"action": "list"})));
    // Belge arama
    for e in fs::read_dir(r"Z:\tmp\korpus\crates\app\src\server").unwrap().flatten().filter(|e| e.path().is_file()).take(40) {
        let t = fs::read_to_string(e.path()).unwrap_or_default();
        let _ = RagStore::new(&state.paths.data_dir).ingest_text(&e.file_name().to_string_lossy(), "agent", &t, 1);
    }
    o.one("rag_ingest", "rag_ingest", 3, |i| rt.block_on(async { format!("{:?}", RagStore::new(&state.paths.data_dir).ingest(&format!("belge{i}.md"), "agent", &"Kira sözleşmesi 12 ay sürer.\n".repeat(200), 1).await.map(|d| d.chunks)) }));
    o.one("rag_search", "rag_search", 9, |_| rt.block_on(async {
        let rag = RagStore::new(&state.paths.data_dir);
        let v = rag.query_vectors("SSRF koruması nasıl çalışıyor").await;
        rag_cikti(&rag.search("SSRF koruması nasıl çalışıyor", &v, 5, minus_memory::Relevance::Loose).unwrap())
    }));
    // Web
    for e in fs::read_dir(r"Z:\tmp\web").into_iter().flatten().flatten() {
        let bytes = fs::read(e.path()).unwrap();
        let tag = format!("web_{}", e.path().file_stem().unwrap().to_string_lossy());
        o.one(&tag, "web_fetch_content", 5, |_| sayfa_cikti(&bytes));
    }
    // Tarayıcı görüntüsü
    for e in fs::read_dir(r"Z:\tmp\snap").into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        o.one(&format!("snap_{}", name.trim_end_matches(".yml")), "browser_control", 5, |_| agent_mcp_bridge::expand_playwright_snapshot_links(&format!("### Page\n- [Snapshot]({name})"), Path::new(r"Z:\tmp\snap")));
    }
    fs::write(out.join("sonuc.json"), serde_json::to_string_pretty(&o.rows).unwrap()).unwrap();
    let _ = fs::remove_dir_all(dir);
}

fn rag_cikti(hits: &[minus_rag::RagHit]) -> String { short_results::documents(hits) }
fn sayfa_cikti(bytes: &[u8]) -> String { minus_tools::web_page::page_text(bytes, "text/html", "https://ornek.test/sayfa") }
