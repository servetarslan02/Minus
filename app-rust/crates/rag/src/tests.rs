use crate::*;
use minus_memory::{open_sqlite_ro, with_db_write, QueryVector, Relevance};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

struct Library {
    dir: PathBuf,
    rag: RagStore,
}

impl Library {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("minus_rag_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("belgeler")).unwrap();
        let rag = RagStore::new(&dir);
        save_embed_config(&dir, &EmbedConfig { provider: "disabled".into(), ..Default::default() }).unwrap();
        Self { dir, rag }
    }

    fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.dir.join("belgeler").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn sync(&self) -> Value {
        self.rag.sync_folder(&self.dir.join("belgeler")).unwrap()
    }

    fn paths(&self, query: &str) -> Vec<String> {
        let hits = self.rag.search(query, &[], 10, Relevance::Loose).unwrap();
        hits.into_iter().map(|h| h.doc_path.rsplit(['/', '\\']).next().unwrap().to_string()).collect()
    }

    fn one<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        open_sqlite_ro(self.rag.db_path()).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn use_server(&self, server: &Server, model: &str) {
        save_embed_config(&self.dir, &EmbedConfig { provider: "cloud".into(), api_url: server.url.clone(), api_key: "anahtar".into(), model: model.into(), ..Default::default() }).unwrap();
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Konusu aynı olan metinlere yakın vektör veren sahte hizmet.
struct Server {
    url: String,
    asked: Arc<AtomicUsize>,
    inputs: Arc<Mutex<Vec<String>>>,
    fail: Arc<std::sync::atomic::AtomicBool>,
}

const TOPICS: [&[&str]; 3] = [&["kazan", "ısıtma", "kalorifer", "soğuk"], &["bütçe", "para", "maliyet"], &["kedi", "köpek", "hayvan"]];

impl Server {
    async fn start() -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Self { url: format!("http://{}/v1", listener.local_addr().unwrap()), asked: Arc::default(), inputs: Arc::default(), fail: Arc::default() };
        let (asked, seen, fail) = (server.asked.clone(), server.inputs.clone(), server.fail.clone());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (asked, seen, fail) = (asked.clone(), seen.clone(), fail.clone());
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let body = loop {
                        let mut part = [0u8; 8192];
                        let n = socket.read(&mut part).await.unwrap_or(0);
                        raw.extend_from_slice(&part[..n]);
                        let text = String::from_utf8_lossy(&raw);
                        let size = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok()).unwrap_or(0);
                        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n").filter(|at| raw.len() >= at + 4 + size) {
                            break raw[at + 4..].to_vec();
                        }
                        if n == 0 {
                            return;
                        }
                    };
                    asked.fetch_add(1, Ordering::SeqCst);
                    let inputs: Vec<String> = serde_json::from_slice::<Value>(&body).unwrap()["input"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
                    let data: Vec<Value> = inputs
                        .iter()
                        .enumerate()
                        .map(|(index, text)| {
                            let text = text.to_lowercase();
                            let vector: Vec<f32> = TOPICS.iter().map(|words| words.iter().filter(|w| text.contains(**w)).count() as f32 + 0.01).collect();
                            json!({ "index": index, "embedding": vector })
                        })
                        .collect();
                    seen.lock().unwrap().extend(inputs);
                    let (status, reply) = if fail.load(Ordering::SeqCst) { ("500 Hata", "{}".to_string()) } else { ("200 OK", json!({ "data": data }).to_string()) };
                    let _ = socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes()).await;
                });
            }
        });
        server
    }
}

#[test]
fn words_are_found_whatever_their_case_accents_or_ending() {
    let lib = Library::new("sozcuk");
    for (path, text) in [
        ("isi.md", "# Isıtma\n\nKazan dairesindeki ısıtma kazanları Iğdır'da yenilendi."),
        ("corba.md", "Mercimek çorbası için kırmızı mercimek, soğan ve tereyağı gerekir."),
        ("kod.rs", "fn run_scheduled_task() { syncFolderAsync(); }"),
        ("su.md", "Su faturası her ayın beşinde ödenir."),
    ] {
        lib.rag.ingest_text(path, "api", text, 0).unwrap();
    }
    for (query, path) in [("IĞDIR", "isi.md"), ("ISITMA", "isi.md"), ("kazanlarımız", "isi.md"), ("çorbaya ne konur", "corba.md"), ("run_scheduled_task", "kod.rs"), ("sync folder", "kod.rs"), ("su", "su.md")] {
        assert_eq!(lib.paths(query).first().map(String::as_str), Some(path), "{query}");
    }
    assert_eq!(lib.paths("isi.md")[0], "isi.md", "belge adıyla da bulunur");
}

#[test]
fn hostile_queries_neither_fail_nor_reach_the_query_language() {
    let lib = Library::new("dusman");
    lib.rag.ingest_text("a.md", "api", "sıradan bir metin", 0).unwrap();
    for query in ["\"'()* OR 1=1 --", "NEAR/0 \"açık tırnak AND NOT ()))", "", "   ", "title:metin^9 -*", "\0", &"uzun ".repeat(20_000), "😀😀"] {
        assert!(lib.rag.search(query, &[], 5, Relevance::Loose).is_ok(), "{query:.40}");
    }
    assert!(lib.rag.search("metin", &[], 0, Relevance::Loose).unwrap().is_empty());
}

#[test]
fn a_changed_document_replaces_its_old_words() {
    let lib = Library::new("degisen");
    assert_eq!(lib.rag.ingest_text("not.md", "api", "zümrüt burada.", 1).unwrap(), 1);
    assert_eq!(lib.rag.ingest_text("not.md", "api", "zümrüt burada.", 2).unwrap(), 0, "değişmeyen belge yazılmaz");
    lib.rag.ingest_text("not.md", "api", "safir burada.", 3).unwrap();
    assert!(lib.paths("zümrüt").is_empty());
    assert_eq!(lib.paths("safir"), ["not.md"]);
    lib.rag.ingest_text("not.md", "api", "  \n ", 4).unwrap();
    assert_eq!(lib.rag.stats()["documents"], 0, "boşaltılan belgenin eski metni kalmaz");
}

#[test]
fn copies_give_way_to_other_documents_and_one_document_does_not_fill_the_list() {
    let lib = Library::new("kopya");
    let same = "Rust bellek güvenliği sahiplik ve ödünç alma kurallarıyla sağlanır.";
    lib.rag.ingest_text("kopya1.md", "api", same, 0).unwrap();
    lib.rag.ingest_text("kopya2.md", "api", same, 0).unwrap();
    let long: String = (0..12).map(|i| format!("# Bölüm {i}\n\nRust bellek {}\n\n", format!("konu{i} ").repeat(80))).collect();
    lib.rag.ingest_text("uzun.md", "api", &long, 0).unwrap();
    lib.rag.ingest_text("kisa.md", "api", "Bellek ölçümü Rust ile yapıldı, sonuç tabloda.", 0).unwrap();
    let found = lib.rag.search("rust bellek", &[], 5, Relevance::Loose).unwrap();
    let count = |name: &str| found.iter().filter(|h| h.doc_path.starts_with(name)).count();
    assert_eq!((count("kopya"), count("kisa.md")), (1, 1), "{found:#?}");
    assert!(found.len() == 5 && found.windows(2).all(|w| w[0].score >= w[1].score));
    assert!(found.iter().all(|h| (0.0..=1.0).contains(&h.score)));
}

#[test]
fn a_deleted_file_leaves_results_at_once_and_the_index_at_the_next_sync() {
    let lib = Library::new("silinen");
    let gone = lib.file("giden.md", "kuantum algoritma anahtar");
    lib.file("kalan.md", "kuantum algoritma");
    lib.sync();
    fs::remove_file(&gone).unwrap();
    assert_eq!(lib.paths("kuantum"), ["kalan.md"]);
    assert_eq!(lib.sync()["pruned_missing"], 1);
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM documents"), 1);
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM chunk_words"), 1);
}

#[test]
fn syncing_one_folder_keeps_documents_of_an_absent_disk() {
    let lib = Library::new("disk");
    lib.rag.save(&[Document { path: "Q:\\arsiv\\rapor.md".into(), kind: "file".into(), text: "takılı olmayan disk".into(), mtime_ms: 1, size_bytes: 9 }]).unwrap();
    lib.file("a.md", "burada");
    assert_eq!(lib.sync()["pruned_missing"], 0);
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM documents"), 2, "disk geri takılınca belgeler durmalı");
}

#[test]
fn sync_reads_only_what_changed_and_skips_what_it_should() {
    let lib = Library::new("esitle");
    lib.file("src/main.rs", "fn ozel_motor() { /* KuvarsMotor */ }");
    lib.file("target/cikti.rs", "fn GorulmemeliHedef() {}");
    lib.file("node_modules/x.js", "GorulmemeliNpm");
    lib.file(".git/config.txt", "GorulmemeliGit");
    lib.file("auth.json", "{\"gizli\":1}");
    lib.file(".env", "GIZLI=1");
    lib.file("cop.txt", b"\x00\x01\x02\xff\x00\x00\x03\x04");
    lib.file("eski.txt", encoding_rs::WINDOWS_1254.encode("Şırnak ölçümü").0);
    fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/rapor.pdf"), lib.dir.join("belgeler/rapor.pdf")).unwrap();
    let first = lib.sync();
    assert_eq!((first["files_scanned"].as_u64(), first["skipped_count"].as_u64()), (Some(4), Some(1)), "{first}");
    assert_eq!(lib.paths("KuvarsMotor"), ["main.rs"]);
    assert_eq!(lib.paths("şırnak ölçümü")[0], "eski.txt");
    assert!(lib.paths("yoğuşmalı cihaz").contains(&"rapor.pdf".to_string()));
    assert!(lib.paths("GorulmemeliHedef GorulmemeliNpm GorulmemeliGit gizli").is_empty());
    let second = lib.sync();
    assert_eq!((second["chunks_added"].as_u64(), second["files_changed"].as_u64()), (Some(0), Some(1)), "yalnızca okunamayan dosya yeniden denenir: {second}");

    lib.file("eski.txt", "");
    lib.file("src/main.rs", vec![b'x'; 3 * 1024 * 1024]);
    lib.sync();
    assert!(lib.paths("KuvarsMotor").is_empty() && !lib.paths("şırnak ölçümü").contains(&"eski.txt".to_string()), "boşalan ve sınırı aşan dosyanın eski metni kalmaz");
}

#[test]
fn system_and_key_folders_are_refused() {
    for path in ["C:\\", "C:\\Windows", "C:\\Windows\\System32", "Z:\\olmayan\\klasor"] {
        assert!(canonicalize_and_validate_sync_root(std::path::Path::new(path)).is_err(), "{path}");
    }
}

fn old_database(lib: &Library) -> PathBuf {
    let path = lib.rag.db_path().to_path_buf();
    for end in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{end}", path.display()));
    }
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        r"PRAGMA foreign_keys = OFF;
        CREATE TABLE documents (id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL UNIQUE, source_kind TEXT NOT NULL DEFAULT 'file', content_hash TEXT NOT NULL, mtime_ms INTEGER NOT NULL DEFAULT 0, updated_at_ms INTEGER NOT NULL);
        CREATE TABLE chunks (id INTEGER PRIMARY KEY AUTOINCREMENT, doc_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE, chunk_index INTEGER NOT NULL, content TEXT NOT NULL, embedding BLOB NOT NULL);
        CREATE VIRTUAL TABLE chunks_fts USING fts5(content, content='chunks', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
        CREATE TABLE sync_roots (path TEXT PRIMARY KEY, enabled INTEGER NOT NULL DEFAULT 1, last_sync_ms INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX idx_chunks_doc ON chunks(doc_id);
        CREATE TABLE doc_embed_sig (doc_path TEXT PRIMARY KEY, content_hash TEXT NOT NULL, embed_sig TEXT NOT NULL);
        INSERT INTO documents VALUES (1, 'not.md', 'api', 'x', 1, 1), (2, '\\?\C:\x\y.md', 'md', 'x', 1, 1), (3, 'C:\x\y.md', 'file', 'x', 1, 1), (4, '\\?\C:\x\z.md', 'file', 'x', 1, 1);
        INSERT INTO chunks (doc_id, chunk_index, content, embedding) VALUES (1, 0, 'Iğdır ısıtma kazanları', zeroblob(512)), (1, 1, 'ikinci parça', zeroblob(3072)), (2, 0, 'çift kayıt', zeroblob(512)), (3, 0, 'çift kayıt', zeroblob(512)), (4, 0, 'tek kayıt', zeroblob(512)), (99, 0, 'sahipsiz', zeroblob(4));
        INSERT INTO chunks_fts(chunks_fts) VALUES ('rebuild');
        INSERT INTO sync_roots VALUES ('\\?\C:\x', 1, 5);",
    )
    .unwrap();
    path
}

#[test]
fn an_old_database_opens_with_its_documents_and_a_copy_is_kept() {
    let lib = Library::new("eski");
    let path = old_database(&lib);
    // Bu süreçte dosya daha önce hazırlandı; uygulama yeni açılmış gibi başka adla sınanır.
    let other = lib.dir.join("baska").join("veri");
    fs::create_dir_all(&other).unwrap();
    fs::copy(&path, other.join("rag.db")).unwrap();
    let rag = RagStore::new(&lib.dir.join("baska"));
    let lib2 = Library { dir: lib.dir.join("baska"), rag };
    assert_eq!(lib2.paths("ığdır kazan"), ["not.md"]);
    assert_eq!(lib2.one::<i64>("SELECT count(*) FROM documents"), 3);
    assert_eq!(lib2.one::<i64>("SELECT count(*) FROM chunks"), 4);
    assert_eq!(lib2.one::<i64>("SELECT count(*) FROM documents WHERE path LIKE '%z.md' AND path LIKE 'C:%'"), 1);
    assert_eq!(lib2.one::<String>("SELECT path FROM sync_roots"), "C:\\x");
    assert_eq!(lib2.one::<i64>("SELECT count(*) FROM chunks WHERE model <> '' OR length(embedding) > 0"), 0, "modeli bilinmeyen vektörler karşılaştırılamaz");
    assert_eq!(lib2.one::<i64>("SELECT count(*) FROM sqlite_master WHERE name IN ('chunks_fts', 'doc_embed_sig')"), 0);
    let copy = rusqlite::Connection::open(other.join("rag-v1.db")).unwrap();
    assert_eq!(copy.query_row("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'kazanları'", [], |r| r.get::<_, i64>(0)).unwrap(), 1, "eski sürüm kopyayı açabilmeli");
}

#[test]
fn a_destroyed_database_is_set_aside_and_work_goes_on() {
    let dir = std::env::temp_dir().join(format!("minus_rag_bozuk_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("veri")).unwrap();
    fs::write(dir.join("veri").join("rag.db"), b"bu bir veritabani degil ".repeat(400)).unwrap();
    let rag = RagStore::new(&dir);
    assert_eq!(rag.ingest_text("a.md", "api", "yeniden başladı", 0).unwrap(), 1);
    assert_eq!(fs::read_dir(dir.join("veri")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("rag-bozuk-")).count(), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn many_writers_lose_nothing() {
    let lib = Library::new("yazanlar");
    std::thread::scope(|scope| {
        for writer in 0..6 {
            let rag = &lib.rag;
            scope.spawn(move || {
                for i in 0..10 {
                    rag.ingest_text(&format!("{writer}-{i}.md"), "api", &format!("yazar{writer} kayıt{i}"), 0).unwrap();
                    rag.search("yazar1", &[], 3, Relevance::Loose).unwrap();
                }
            });
        }
    });
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM documents"), 60);
    assert_eq!(lib.one::<String>("PRAGMA integrity_check"), "ok");
}

#[test]
fn a_private_key_is_not_stored_even_when_it_would_be_split() {
    let lib = Library::new("pem");
    let key = format!("giriş\n\n-----BEGIN RSA {}-----\n{}\n-----END RSA PRIVATE KEY-----\n\nson", "PRIVATE KEY", "MIIEowIBAAKCAQEA\n".repeat(200));
    lib.rag.ingest_text("anahtar.md", "api", &key, 0).unwrap();
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM chunks WHERE content LIKE '%MIIEow%'"), 0);
    assert_eq!(lib.paths("giriş son"), ["anahtar.md"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn meaning_finds_what_words_cannot_and_the_model_is_stored() {
    let (lib, server) = (Library::new("anlam"), Server::start().await);
    lib.use_server(&server, "model-a");
    for (path, text) in [("isi.md", "Kazan dairesi yenilendi."), ("para.md", "Yıllık bütçe onaylandı."), ("hayvan.md", "Kedi aşısı yapıldı.")] {
        let done = lib.rag.ingest(path, "api", text, 0).await.unwrap();
        assert_eq!((done.chunks, done.mode, done.dim), (1, "cloud_api", 3));
    }
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM chunks WHERE model = 'model-a'"), 3);
    assert!(server.inputs.lock().unwrap()[0].starts_with("isi.md\n"), "vektör belgenin adını da bilir");
    assert!(lib.paths("ev çok soğuk").is_empty(), "sözcükle bulunamaz");
    let vectors = lib.rag.query_vectors("ev çok soğuk").await;
    let found = lib.rag.search("ev çok soğuk", &vectors, 3, Relevance::Loose).unwrap();
    assert_eq!(found.iter().map(|h| h.doc_path.as_str()).collect::<Vec<_>>(), ["isi.md"], "ilgisiz belgeler gelmez");
    assert!(lib.rag.search("ev çok soğuk", &vectors, 3, Relevance::Strict).unwrap().is_empty(), "istenmeden eklenecek bağlam sözcük de ister");
    // Kendi vektörünü üreten eşzamanlı çağrı (MCP sunucusu) aynı sonucu verir.
    let rag = lib.rag.clone();
    assert_eq!(tokio::task::spawn_blocking(move || rag.search_hybrid("ev çok soğuk", None, 3)).await.unwrap()[0].doc_path, "isi.md");
    assert!(lib.rag.search("kazan", &[QueryVector { model: "model-a".into(), values: vec![f32::NAN; 3] }], 3, Relevance::Loose).unwrap().len() == 1);
    lib.rag.forget("isi.md").unwrap();
    assert!(lib.rag.search("ev çok soğuk", &vectors, 3, Relevance::Loose).unwrap().is_empty(), "silinen belgenin vektörü bellekte kalmaz");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_model_of_the_same_size_refreshes_every_vector() {
    let (lib, server) = (Library::new("model"), Server::start().await);
    lib.use_server(&server, "model-a");
    lib.file("a.md", "Kazan dairesi");
    let root = lib.dir.join("belgeler");
    assert_eq!(lib.rag.sync_folder_async(&root).await.unwrap()["embedding_mode"], "cloud_api");
    let asked = server.asked.load(Ordering::SeqCst);
    lib.rag.sync_folder_async(&root).await.unwrap();
    assert_eq!(server.asked.load(Ordering::SeqCst), asked, "değişmeyen belge yeniden gönderilmez");
    lib.use_server(&server, "model-b");
    assert!(lib.rag.query_vectors("kazan").await.is_empty(), "başka modelin vektörüyle karşılaştırılmaz");
    lib.rag.sync_folder_async(&root).await.unwrap();
    assert_eq!(lib.one::<String>("SELECT group_concat(DISTINCT model) FROM chunks"), "model-b");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outage_never_loses_text_or_vectors() {
    let (lib, server) = (Library::new("kesinti"), Server::start().await);
    lib.use_server(&server, "model-a");
    lib.rag.ingest("a.md", "api", "Kazan dairesi", 0).await.unwrap();
    server.fail.store(true, Ordering::SeqCst);
    let done = lib.rag.ingest("b.md", "api", "Yedek belge", 0).await.unwrap();
    assert_eq!((done.chunks, done.mode), (1, WORDS_ONLY));
    assert_eq!(lib.paths("yedek belge"), ["b.md"]);
    lib.file("c.md", "Yeni dosya");
    lib.sync();
    assert_eq!(lib.one::<i64>("SELECT count(*) FROM chunks WHERE model = 'model-a'"), 1, "kayıtlı vektör silinmez");
    server.fail.store(false, Ordering::SeqCst);
    assert_eq!(lib.rag.embed_missing(None).await, 2, "kesinti bitince eksikler tamamlanır");
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_one_section_sends_only_that_section() {
    let (lib, server) = (Library::new("bolum"), Server::start().await);
    lib.use_server(&server, "model-a");
    let text = |last: &str| (0..6).map(|i| format!("# Bölüm {i}\n\n{}\n\n", format!("içerik{i} ").repeat(60))).collect::<String>() + last;
    let first = lib.rag.ingest("uzun.md", "api", &text("# Son\n\neski"), 0).await.unwrap();
    assert!(first.chunks >= 6);
    server.inputs.lock().unwrap().clear();
    lib.rag.ingest("uzun.md", "api", &text("# Son\n\nyeni"), 0).await.unwrap();
    assert_eq!(server.inputs.lock().unwrap().len(), 1, "değişmeyen bölümlerin vektörü korunur");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_very_long_document_is_stored_whole() {
    let (lib, server) = (Library::new("dev"), Server::start().await);
    lib.use_server(&server, "model-a");
    let text: String = (0..900).map(|i| format!("# Bölüm {i}\n\n{}\n\n", format!("satır{i} ").repeat(60))).collect::<String>() + "# Son\n\nEnSondakiAnahtar";
    let done = lib.rag.ingest("dev.md", "web", &text, 0).await.unwrap();
    assert!(done.chunks > 500, "{}", done.chunks);
    assert_eq!(lib.paths("EnSondakiAnahtar"), ["dev.md"]);
}

fn sessions(lib: &Library) -> PathBuf {
    let db = lib.dir.join("web-session.db");
    with_db_write(&db, |conn| {
        conn.execute_batch(
            r#"CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
            CREATE TABLE session_items (session_id TEXT, position INTEGER, message_json TEXT);
            INSERT INTO sessions VALUES ('s1', 'Mimari', '2026-01-01'), ('s2', 'Resimli', '2026-01-02'), ('s3', 'Boş', '2026-01-03');
            INSERT INTO session_items VALUES ('s1', 0, '{"role":"user","content":"OpalArsiv ayrıntısı"}'), ('s1', 1, 'bozuk json'), ('s1', 2, '{"role":"tool","content":"GizliAracCiktisi"}'),
                ('s2', 0, '{"role":"user","content":[{"type":"text","text":"KuvarsParca ilk"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AAA"}}]}'),
                ('s2', 1, '{"role":"assistant","multi_content":[{"type":"text","text":"SafirYanit"}]}');"#,
        )
    })
    .unwrap();
    db
}

#[tokio::test]
async fn past_chats_are_searchable_and_leave_with_the_chat() {
    let lib = Library::new("sohbet");
    let db = sessions(&lib);
    assert_eq!(lib.rag.archive_conversations(&db, 0).await["sessions_indexed"], 0);
    let done = lib.rag.archive_conversations(&db, usize::MAX).await;
    assert_eq!((done["ok"].as_bool(), done["sessions_indexed"].as_u64()), (Some(true), Some(2)), "{done}");
    for (query, id) in [("OpalArsiv", "s1"), ("KuvarsParca", "s2"), ("SafirYanit", "s2")] {
        assert_eq!(lib.paths(query), [id], "{query}");
    }
    assert!(lib.paths("GizliAracCiktisi").is_empty());
    with_db_write(&db, |conn| conn.execute("DELETE FROM sessions WHERE id = 's2'", [])).unwrap();
    let again = lib.rag.archive_conversations(&db, 1).await;
    assert_eq!((again["sessions_indexed"].as_u64(), again["sessions_removed"].as_u64()), (Some(0), Some(1)), "{again}");
    assert_eq!((lib.paths("KuvarsParca").len(), lib.paths("OpalArsiv").len()), (0, 1), "sınırın dışında kalan sohbet silinmez");
    assert_eq!(lib.rag.archive_conversations(&lib.dir.join("yok.db"), 5).await["ok"], false);
}

#[test]
fn office_files_in_a_folder_are_searched_and_lock_files_are_skipped() {
    let lib = Library::new("office");
    let sample = |name: &str| fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)).unwrap();
    for name in ["satis.xlsx", "satis.xls", "sunum.pptx", "parolali.xlsx"] {
        lib.file(name, sample(name));
    }
    lib.file("~$satis.xlsx", [0u8; 165]);
    let synced = lib.sync();
    assert_eq!((&synced["files_scanned"], &synced["skipped_count"]), (&json!(4), &json!(1)), "{synced}");
    assert!(synced["skipped"][0]["error"].as_str().unwrap().contains("parola"), "{synced}");
    for (query, name) in [("IĞDIR radyatör", "satis.xlsx"), ("18.250 lira", "satis.xlsx"), ("mart ayındaki kombi", "satis.xlsx"), ("garanti kaç yıl", "sunum.pptx"), ("55.000 boru", "sunum.pptx")] {
        assert!(lib.paths(query).iter().take(2).any(|p| p == name || p == &name.replace("xlsx", "xls")), "{query}: {:?}", lib.paths(query));
    }
    let hits = lib.rag.search("yoğuşmalı kazan", &[], 1, Relevance::Loose).unwrap();
    assert!(hits[0].heading.contains("Slayt"), "{hits:?}");
    assert_eq!(lib.sync()["files_changed"], json!(1), "değişmeyen dosya yeniden okunmaz, okunamayan yeniden denenir");
}

#[test]
fn a_database_of_the_previous_index_learns_the_new_words() {
    let lib = Library::new("dizin2");
    lib.rag.ingest_text("fatura.md", "api", "# Gider\n\nÖdeme 05.03.2026, tutar 55.000 TL", 0).unwrap();
    with_db_write(lib.rag.db_path(), |conn| conn.execute_batch("DELETE FROM chunk_words; INSERT INTO chunk_words (rowid, words, stems, title) VALUES (1, 'odeme', 'odeme', ''); PRAGMA user_version = 2;")).unwrap();
    // Bu süreçte dosya daha önce hazırlandı; uygulama yeni açılmış gibi başka adla sınanır.
    let other = lib.dir.join("baska");
    fs::create_dir_all(other.join("veri")).unwrap();
    rusqlite::Connection::open(lib.rag.db_path()).unwrap().execute("VACUUM INTO ?1", [other.join("veri").join("rag.db").to_string_lossy()]).unwrap();
    let rag = RagStore::new(&other);
    let new = Library { dir: other.clone(), rag };
    for query in ["mart", "55000", "gider", "ödeme"] {
        assert_eq!(new.paths(query), ["fatura.md"], "{query}");
    }
    assert!(!other.join("veri").join("rag-v1.db").exists(), "yalnızca ilk sürümün kopyası alınır");
}
