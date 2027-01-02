use super::*;
use minus_memory::{open_sqlite_ro, with_db_write};

pub(super) fn app(name: &str) -> AppPaths {
    let root = std::env::temp_dir().join(format!("minus_tamyedek_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let mut paths = AppPaths::from_env();
    paths.data_dir = root.join("data");
    paths.session_db = paths.data_dir.join("sohbet").join("web-session.db");
    paths.memory_db = paths.data_dir.join("memory").join("minus-memory.db");
    paths.skills_dir = paths.data_dir.join("beceriler");
    paths.notes_dir = paths.data_dir.join("notlar");
    paths.root = root;
    for (file, content) in [
        ("kurallar.md", "Kısa yaz."),
        ("auth.json", r#"{"api_keys":["x"]}"#),
        ("mcps.json", r#"{"mcps":{"a":{"command":"npx","args":["--token=GIZLI1"],"env":{"GITHUB":"GIZLI2"},"enable":false}}}"#),
        ("cloud-providers.json", r#"[{"name":"b","apiKey":"GIZLI3","max_tokens":5}]"#),
        ("veri/web-todos.json", r#"[{"title":"Şişli"}]"#),
        ("veri/session-todos/s1.json", "[]"),
        ("beceriler/çizim/SKILL.md", "# Çizim"),
        ("notlar/İş.md", "not"),
    ] {
        put(&paths.data_dir.join(file), content);
    }
    for db in [&paths.session_db, &paths.memory_db, &paths.data_dir.join("veri").join("scheduled_tasks.db")] {
        add_row(db);
    }
    paths
}

fn put(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn add_row(db: &Path) {
    with_db_write(db, |c| c.execute_batch("CREATE TABLE IF NOT EXISTS t (x); INSERT INTO t VALUES (1);")).unwrap();
}

fn rows(db: &Path) -> i64 {
    open_sqlite_ro(db).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
}

fn names(report: &Value) -> Vec<String> {
    read_manifest(Path::new(report["backup_dir"].as_str().unwrap())).unwrap().files.into_iter().map(|f| f.path).collect()
}

#[test]
fn everything_comes_back_after_a_restore() {
    let paths = app("donus");
    let report = back_up_everything(&paths).unwrap();
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(names(&report), [
        "beceriler/çizim/SKILL.md", "cloud-providers.json", "kurallar.md", "mcps.json", "memory/minus-memory.db", "notlar/İş.md",
        "sohbet/web-session.db", "veri/scheduled_tasks.db", "veri/session-todos/s1.json", "veri/web-todos.json",
    ]);

    let data = &paths.data_dir;
    add_row(&paths.session_db);
    fs::write(&paths.memory_db, b"cop".repeat(4000)).unwrap();
    fs::remove_file(data.join("veri").join("scheduled_tasks.db")).unwrap();
    fs::remove_dir_all(data.join("beceriler")).unwrap();
    put(&data.join("kurallar.md"), "yanlış");
    put(&data.join("notlar").join("yeni.md"), "sonradan");
    put(&data.join("cloud-providers.json"), r#"[{"name":"c","apiKey":"GIZLI4","max_tokens":9}]"#);
    fs::remove_file(data.join("mcps.json")).unwrap();

    let name = Path::new(report["backup_dir"].as_str().unwrap()).file_name().unwrap().to_str().unwrap();
    let back = restore(&paths, name, None).unwrap();
    assert_eq!(back["ok"], true, "{back}");
    assert_eq!([rows(&paths.session_db), rows(&paths.memory_db), rows(&data.join("veri").join("scheduled_tasks.db"))], [1, 1, 1]);
    assert_eq!(fs::read_to_string(data.join("kurallar.md")).unwrap(), "Kısa yaz.");
    assert_eq!(fs::read_to_string(data.join("beceriler").join("çizim").join("SKILL.md")).unwrap(), "# Çizim");
    assert!(data.join("notlar").join("yeni.md").exists(), "yedekte olmayan dosya silinmez");
    let cloud = fs::read_to_string(data.join("cloud-providers.json")).unwrap();
    assert!(cloud.contains("GIZLI4") && cloud.contains("\"b\""), "anahtar bugünkü dosyadan gelir: {cloud}");
    assert_eq!(back["secrets_to_reenter"], 2, "silinen mcps.json içindeki iki değer yeniden girilmeli");
    assert!(!fs::read_to_string(data.join("mcps.json")).unwrap().contains("REDACTED"));
    // Geri yüklemeden önceki durum da yedektedir.
    let undo = back["previous_state"].as_str().unwrap();
    let chats = paths.root.join("onceki.db");
    unpack(&Path::new(undo).join("sohbet").join("web-session.db.zst"), None, File::create(&chats).unwrap()).unwrap();
    assert_eq!(rows(&chats), 2);
    let _ = fs::remove_dir_all(&paths.root);
}

#[test]
fn secrets_never_reach_the_backup() {
    let paths = app("sir");
    let set = PathBuf::from(back_up_everything(&paths).unwrap()["backup_dir"].as_str().unwrap());
    for file in ["mcps.json", "cloud-providers.json"] {
        let mut text = Vec::new();
        unpack(&set.join(format!("{file}.zst")), None, &mut text).unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(!text.contains("GIZLI") && text.contains(MASK), "{text}");
    }
    assert!(!set.join("auth.json.zst").exists());
    let _ = fs::remove_dir_all(&paths.root);
}

#[test]
fn a_broken_database_is_reported_and_old_backups_stay() {
    let paths = app("eksik");
    for day in 0..12 {
        let old = backups_dir(&paths).join(format!("{PREFIX}{}", now_ms() - day * 86_400_000));
        fs::create_dir_all(old).unwrap();
    }
    fs::write(&paths.memory_db, b"cop".repeat(4000)).unwrap();
    let report = back_up_everything(&paths).unwrap();
    assert_eq!((&report["ok"], &report["old_backups_removed"]), (&json!(false), &json!(0)), "{report}");
    assert!(report["error"].as_str().unwrap().contains("minus-memory.db"));
    assert_eq!(rows(&paths.session_db), 1);
    assert!(names(&report).contains(&CHATS.to_string()), "sağlam olanlar yine alınır");
    assert_eq!(sets(&paths).len(), 13);

    fs::remove_file(&paths.memory_db).unwrap();
    let report = back_up_everything(&paths).unwrap();
    assert_eq!(report["ok"], true, "{report}");
    assert!(report["old_backups_removed"].as_u64().unwrap() > 0);
    let _ = fs::remove_dir_all(&paths.root);
}

#[test]
fn a_damaged_backup_changes_nothing() {
    let paths = app("bozuk");
    let report = back_up_everything(&paths).unwrap();
    let archive = Path::new(report["backup_dir"].as_str().unwrap()).join("notlar").join("İş.md.zst");
    let mut bytes = fs::read(&archive).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&archive, bytes).unwrap();
    put(&paths.kurallar(), "bugünkü");
    add_row(&paths.session_db);
    let error = restore(&paths, "", None).unwrap_err();
    assert!(error.contains("hiçbir şey değiştirilmedi") && error.contains("İş.md"), "{error}");
    assert_eq!((rows(&paths.session_db), fs::read_to_string(paths.kurallar()).unwrap().as_str()), (2, "bugünkü"));
    for name in ["../kacis", "tam-yedek-1/../../x", "C:/x"] {
        assert!(restore(&paths, name, None).is_err());
    }
    for name in ["../a", "a/../../b", "C:/a", "/a", "a\\..\\b", ""] {
        assert!(inside(&paths.data_dir, name).is_none(), "{name}");
    }
    let _ = fs::remove_dir_all(&paths.root);
}

#[test]
fn backups_of_the_previous_version_can_be_restored() {
    let paths = app("eski");
    let set = backups_dir(&paths).join(format!("{PREFIX}1700000000000"));
    fs::create_dir_all(set.join("notlar")).unwrap();
    let copy = paths.root.join("k.db");
    snapshot_db(&paths.session_db, &copy).unwrap();
    pack(File::open(&copy).unwrap(), &set.join("web-session.db.zst"), false).unwrap();
    pack("eski kural".as_bytes(), &set.join("kurallar.md.zst"), false).unwrap();
    fs::write(set.join("notlar").join("eski.md"), "eski not").unwrap();
    add_row(&paths.session_db);
    let back = restore(&paths, "tam-yedek-1700000000000", None).unwrap();
    assert_eq!(back["ok"], true, "{back}");
    assert_eq!(rows(&paths.session_db), 1);
    assert_eq!(fs::read_to_string(paths.kurallar()).unwrap(), "eski kural");
    assert_eq!(fs::read_to_string(paths.data_dir.join("notlar").join("eski.md")).unwrap(), "eski not");
    let _ = fs::remove_dir_all(&paths.root);
}

#[test]
fn the_daily_backup_is_taken_once_and_clears_what_was_left_half_done() {
    let paths = app("gunluk");
    let half = backups_dir(&paths).join(".hazirlanan-1");
    fs::create_dir_all(&half).unwrap();
    assert_eq!(back_up_daily(&paths).unwrap()["ok"], true);
    assert!(!half.exists());
    let _running = Turn::take(&paths).unwrap();
    assert!(back_up_everything(&paths).unwrap_err().contains("sürüyor"));
    assert!(back_up_daily(&paths).is_none());
    let _ = fs::remove_dir_all(&paths.root);
}

trait Rules {
    fn kurallar(&self) -> PathBuf;
}
impl Rules for AppPaths {
    fn kurallar(&self) -> PathBuf {
        self.data_dir.join("kurallar.md")
    }
}

#[test]
fn a_broken_database_is_set_aside_and_brought_back() {
    let paths = app("onarim");
    back_up_everything(&paths).unwrap();
    fs::write(&paths.session_db, b"bozuk icerik, veritabani degil").unwrap();
    heal_broken_dbs(&paths);
    assert_eq!(rows(&paths.session_db), 1);
    let kept = fs::read_dir(paths.session_db.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".db.bozuk-")).count();
    assert_eq!(kept, 1);
    // Sağlam veritabanına dokunulmaz.
    add_row(&paths.session_db);
    heal_broken_dbs(&paths);
    assert_eq!(rows(&paths.session_db), 2);
    let _ = fs::remove_dir_all(&paths.root);
}

#[test]
fn chats_left_in_the_old_place_move_under_data_without_overwriting() {
    let paths = app("eski-yer");
    let old = paths.root.join("sohbet").join("web-session.db");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::rename(&paths.session_db, &old).unwrap();
    with_db_write(&old, |c| c.execute_batch("CREATE TABLE sessions (id TEXT); INSERT INTO sessions VALUES ('eski');")).unwrap();
    // Yeni sürüm bir kez açılmışsa yerinde boş bir veritabanı vardır.
    let empty = rusqlite::Connection::open(&paths.session_db).unwrap();
    empty.execute_batch("CREATE TABLE sessions (id TEXT)").unwrap();
    drop(empty);
    put(&paths.root.join("notlar").join("a.md"), "eski not");
    put(&paths.root.join("tarayici-ayar.json"), "eski");
    put(&paths.data_dir.join("tarayici-ayar.json"), "yeni");

    adopt_legacy_data(&paths);

    assert_eq!(rows(&paths.session_db), 1);
    assert_eq!(fs::read_to_string(paths.notes_dir.join("a.md")).unwrap(), "eski not");
    assert_eq!(fs::read_to_string(paths.data_dir.join("tarayici-ayar.json")).unwrap(), "yeni");
    assert!(!old.exists() && paths.root.join("tarayici-ayar.json").exists());

    // Dolu sohbetin üstüne ikinci bir eski dosya yazılmaz.
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::copy(&paths.session_db, &old).unwrap();
    add_row(&paths.session_db);
    adopt_legacy_data(&paths);
    assert_eq!(rows(&paths.session_db), 2);
    assert!(old.exists());
}
