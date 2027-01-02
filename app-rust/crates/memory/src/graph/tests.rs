use super::test_support::*;
use super::*;
use std::path::PathBuf;

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("minus_graf_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("graf.db")
}

fn objects(edges: &[Value]) -> Vec<&str> {
    edges.iter().filter_map(|e| e["object"].as_str()).collect()
}

fn at<'a>(text: &'a str, as_of: Option<&'a str>, known_at: Option<&'a str>) -> EdgeQuery<'a> {
    EdgeQuery { text, workspace: "", history: false, as_of, known_at, limit: 10, relevance: Relevance::Loose }
}

fn dated<'a>(object: &'a str, from: &'a str, until: Option<&'a str>) -> EdgeInput<'a> {
    EdgeInput { subject: "Kullanıcı", predicate: "şehir", object, confidence: 0.9, workspace: "", valid_from: Some(from), valid_until: until }
}

#[test]
fn a_relation_that_holds_many_things_keeps_all_of_them() {
    let db = temp_db("cok");
    for language in ["Rust", "Python", "TypeScript"] {
        assert_eq!(upsert_memory_edge(&db, "Kullanıcı", "kullanır", language, 0.9).unwrap().1, 0);
    }
    upsert_memory_edge(&db, "Kullanıcı", "projeleri", "Minus", 0.9).unwrap();
    assert_eq!(upsert_memory_edge(&db, "Kullanıcı", "projeleri", "ALPHA", 0.9).unwrap().1, 0);
    assert_eq!(memory_edge_stats(&db), (5, 0));
    // Tek değerli ilişki eskisinin yerini almayı sürdürür.
    upsert_memory_edge(&db, "Kullanıcı", "şehir", "İzmir", 0.9).unwrap();
    assert_eq!(upsert_memory_edge(&db, "Kullanıcı", "sehir", "Bursa", 0.9).unwrap().1, 1);
}

#[test]
fn both_time_axes_answer_their_own_question() {
    let db = temp_db("zaman");
    record_memory_edge(&db, &dated("Ankara", "2020-01-01", None)).unwrap();
    record_memory_edge(&db, &dated("İstanbul", "2023-06-01", None)).unwrap();
    // Geç öğrenilen eski bilgi araya girer, bugünküne dokunmaz.
    assert_eq!(record_memory_edge(&db, &dated("Eskişehir", "2015-09-01", None)).unwrap().1, 0);
    let on = |day| objects(&find_memory_edges(&db, &at("şehir", Some(day), None)).unwrap()).join(",");
    assert_eq!(on("2014-01-01"), "");
    assert_eq!(on("2018-01-01"), "Eskişehir");
    assert_eq!(on("2022-01-01"), "Ankara");
    assert_eq!(on("2024-01-01"), "İstanbul");
    assert_eq!(objects(&query_memory_edges(&db, "şehir", false, 10)), ["İstanbul"]);

    // Ankara'nın bittiği bugün öğrenildi: dün sorulsaydı hâlâ geçerli sanılıyordu.
    let conn = crate::open_sqlite_wal(&db).unwrap();
    conn.execute("UPDATE memory_edges SET created_at = '2021-01-01T00:00:00.000Z' WHERE object = 'Ankara'", []).unwrap();
    conn.execute("UPDATE memory_edges SET created_at = '2024-05-01T00:00:00.000Z' WHERE object = 'İstanbul'", []).unwrap();
    conn.execute("UPDATE memory_edges SET expired_at = '2024-05-01T00:00:00.000Z' WHERE object = 'Ankara'", []).unwrap();
    drop(conn);
    let believed = |day| objects(&find_memory_edges(&db, &at("şehir", None, Some(day))).unwrap()).join(",");
    assert_eq!(believed("2024-04-01"), "Ankara");
    assert_eq!(believed("2024-06-01"), "İstanbul");
    let then_about = find_memory_edges(&db, &at("şehir", Some("2024-04-01"), Some("2024-06-01"))).unwrap();
    assert_eq!(objects(&then_about), ["İstanbul"], "sonradan öğrenilen gerçek, o günkü durumu düzeltir");
}

#[test]
fn a_fact_can_be_closed_and_bad_dates_are_refused() {
    let db = temp_db("kapat");
    let (id, _) = record_memory_edge(&db, &dated("Ankara", "2020-01-01", None)).unwrap();
    let again = EdgeInput { valid_from: None, valid_until: Some("2024-02-03"), ..dated("ankara", "", None) };
    assert_eq!(record_memory_edge(&db, &again).unwrap(), (id, 1));
    assert!(query_memory_edges(&db, "şehir", false, 5).is_empty());
    let old = query_memory_edges(&db, "şehir", true, 5);
    assert_eq!(old[0]["valid_until"], "2024-02-03T00:00:00.000Z");
    for bad in ["dün", "now", "2024-13-45", "12:30", "2024"] {
        assert!(record_memory_edge(&db, &dated("İzmir", bad, None)).is_err(), "{bad} tarih sayıldı");
        assert!(find_memory_edges(&db, &at("şehir", Some(bad), None)).is_err());
    }
    assert!(record_memory_edge(&db, &dated("İzmir", "2024-05-01", Some("2023-01-01"))).is_err());
    assert_eq!(memory_edge_stats(&db), (0, 1), "reddedilen istek iz bırakmamalı");
}

#[test]
fn old_database_is_upgraded_without_losing_a_row() {
    let db = temp_db("gecis");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE memory_edges (id INTEGER PRIMARY KEY AUTOINCREMENT, subject TEXT NOT NULL, predicate TEXT NOT NULL, object TEXT NOT NULL,
                norm_subject TEXT NOT NULL, norm_predicate TEXT NOT NULL, norm_object TEXT NOT NULL, confidence REAL NOT NULL DEFAULT 0.85,
                status TEXT NOT NULL DEFAULT 'active', valid_from TEXT NOT NULL, valid_until TEXT);
             INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until) VALUES
                ('Kullanıcı', 'şehir', 'Ankara', 'kullanici', 'şehir', 'ankara', 0.9, 'superseded', '2024-01-01 10:00:00', '2025-01-01 10:00:00'),
                ('Kullanıcı', 'şehir', 'İstanbul', 'kullanici', 'şehir', 'istanbul', 0.8, 'active', '2025-01-01 10:00:00', NULL),
                ('Kullanıcı', 'sehir', 'Istanbul', 'kullanici', 'sehir', 'istanbul', 0.95, 'active', '2025-02-01 10:00:00', NULL);",
    )
    .unwrap();
    drop(conn);
    let active = query_memory_edges(&db, "kullanıcının şehri", false, 5);
    assert_eq!(objects(&active), ["İstanbul"], "aynı bilginin iki yazımı birleşmeli");
    assert_eq!(active[0]["confidence"], 0.95);
    assert_eq!(active[0]["valid_from"], "2025-01-01T10:00:00.000Z");
    assert_eq!(query_memory_edges(&db, "", true, 10).len(), 3, "hiçbir satır silinmemeli");
    let before = find_memory_edges(&db, &at("şehir", Some("2024-06-01"), None)).unwrap();
    assert_eq!(objects(&before), ["Ankara"]);
    assert_eq!(upsert_memory_edge(&db, "kullanici", "ŞEHİR", "Bursa", 0.9).unwrap().1, 1);
}

#[test]
fn workspace_is_the_same_however_the_path_is_written() {
    let db = temp_db("alan");
    upsert_memory_edge_scoped(&db, "Proje", "motor", "Strata", 0.9, r"C:\Work\ProjeA\").unwrap();
    assert_eq!(query_memory_edges_scoped(&db, "proje motoru", false, 5, "c:/work/projea").len(), 1);
    assert!(query_memory_edges_scoped(&db, "proje motoru", false, 5, "c:/work/projeb").is_empty());
}

#[test]
fn inflected_turkish_questions_find_the_plain_fact() {
    let db = temp_db("ek");
    for (s, p, o) in [
        ("Minus", "motor", "Strata"), ("Strata", "port", "18081"), ("Yedekler", "konum", "E:"), ("Kulüp", "kitap", "Huzur"),
        ("Kullanıcı", "sever", "filtre kahve"), ("Rapor aracı", "dil", "C++"), ("Ofis", "adres", "Kadıköy"),
    ] {
        upsert_memory_edge(&db, s, p, o, 0.9).unwrap();
    }
    for (question, answer) in [
        ("Minus'un motoru hangi portta çalışıyor", "18081"), ("yedeklerin konumu", "E:"), ("kulübün kitabını söyle", "Huzur"),
        ("neleri seviyorum", "filtre kahve"), ("C++", "C++"), ("OFİSİN ADRESİ", "Kadıköy"), ("trat", "Strata"),
    ] {
        let found = query_memory_edges(&db, question, false, 5);
        assert!(objects(&found).contains(&answer), "{question}: {found:?}");
    }
}

#[test]
fn unrelated_prompts_get_no_edges() {
    let db = temp_db("gurultu");
    upsert_memory_edge(&db, "Strata", "port", "18081", 0.9).unwrap();
    upsert_memory_edge(&db, "Sunucu", "kap", "Docker", 0.9).unwrap();
    for prompt in ["support ekibine bir e-posta hazırla", "transport maliyetini tabloya dök", "kapital ve faiz farkını anlat", "portakal suyu tarifi ver"] {
        let found = find_memory_edges(&db, &EdgeQuery { relevance: Relevance::Strict, ..at(prompt, None, None) }).unwrap();
        assert!(found.is_empty(), "{prompt}: {found:?}");
    }
}

#[test]
fn hostile_and_huge_text_is_only_text() {
    let db = temp_db("dusman");
    upsert_memory_edge(&db, "Ağ \" OR 1=1 --", "not", "a* NEAR(b) {x} : ^", 0.9).unwrap();
    for text in ["\"", "*", "NEAR(", "a OR b AND", "'); DROP TABLE memory_edges;--", "😀", "\0", "norm_subject : x", "İIıi"] {
        find_memory_edges(&db, &at(text, None, None)).unwrap();
    }
    let huge = "şişirilmiş kelime yığını ".repeat(40_000);
    find_memory_edges(&db, &at(&huge, None, None)).unwrap();
    upsert_memory_edge(&db, &huge, &huge, &huge, f64::NAN).unwrap();
    assert_eq!(memory_edge_stats(&db).0, 2);
}

#[test]
fn a_damaged_file_is_an_error_not_an_empty_graph() {
    let db = temp_db("bozuk");
    std::fs::write(&db, vec![b'x'; 8192]).unwrap();
    assert!(find_memory_edges(&db, &at("şehir", None, None)).is_err());
    assert!(upsert_memory_edge(&db, "a", "b", "c", 0.9).is_err());
    assert_eq!(std::fs::read(&db).unwrap().len(), 8192, "bozuk dosyanın üstüne yazılmamalı");
}

#[test]
fn simultaneous_writers_leave_exactly_one_current_value() {
    let db = temp_db("yaris");
    std::thread::scope(|scope| {
        for writer in 0..8 {
            let db = &db;
            scope.spawn(move || {
                for i in 0..5 {
                    upsert_memory_edge(db, "Sunucu", "durum", &format!("değer {writer}-{i}"), 0.9).unwrap();
                    upsert_memory_edge(db, "Sunucu", "etiket", "ortak", 0.9).unwrap();
                }
            });
        }
    });
    assert_eq!(memory_edge_stats(&db), (2, 39));
}

#[test]
fn deleted_edges_leave_the_index_too() {
    let db = temp_db("sil");
    let (id, _) = upsert_memory_edge(&db, "Gizli", "kod adı", "Karanfil", 0.9).unwrap();
    assert_eq!(delete_memory_edge(&db, id).unwrap(), 1);
    assert!(query_memory_edges(&db, "karanfil", true, 5).is_empty());
    crate::open_sqlite_wal(&db).unwrap().execute("INSERT INTO memory_edges_fts(memory_edges_fts) VALUES('integrity-check')", []).unwrap();
}

#[test]
fn two_steps_work_in_the_past_too() {
    let db = temp_db("zincir");
    let fact = |subject, predicate, object, from| EdgeInput { subject, predicate, object, confidence: 0.9, workspace: "", valid_from: Some(from), valid_until: None };
    record_memory_edge(&db, &fact("Minus", "motor", "llama.cpp", "2024-01-01")).unwrap();
    record_memory_edge(&db, &fact("llama.cpp", "port", "8080", "2024-01-01")).unwrap();
    record_memory_edge(&db, &fact("Minus", "motor", "Strata", "2026-01-01")).unwrap();
    let past = find_memory_edges(&db, &at("minus", Some("2025-01-01"), None)).unwrap();
    assert_eq!(objects(&past), ["llama.cpp", "8080"]);
    assert_eq!(past[1]["hop"], 2);
}
