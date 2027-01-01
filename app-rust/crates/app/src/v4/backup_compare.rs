//! Yedekle bugünkü durumun farkı: geri yüklenirse ne kaybolur, ne değişir, ne geri gelir.

use super::{final_content, is_db, Opened};
use minus_memory::open_sqlite_ro;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};

/// Ayrı ayrı geri yüklenebilen bölümler, ekrandaki sırasıyla.
pub(super) const PARTS: &[(&str, &str)] = &[
    ("chats", "Sohbetler"),
    ("memory", "Hafıza"),
    ("notes", "Notlar"),
    ("skills", "Beceriler"),
    ("library", "Şablonlar ve karakterler"),
    ("tasks", "Zamanlanmış görevler"),
    ("documents", "Belge araması"),
    ("settings", "Ayarlar ve diğerleri"),
];
const NAMES_SHOWN: usize = 50;

pub(super) fn part_of(name: &str) -> &'static str {
    match name {
        "veri/chat_generation_runs.db" => "chats",
        "veri/library.db" | "veri/characters.db" => "library",
        "veri/scheduled_tasks.db" => "tasks",
        "veri/rag.db" => "documents",
        _ => match name.split_once('/') {
            Some(("sohbet", _)) => "chats",
            Some(("veri", file)) if file.starts_with("session-todos/") => "chats",
            Some(("memory", _)) => "memory",
            Some(("notlar", _)) => "notes",
            Some(("beceriler", _)) => "skills",
            _ => "settings",
        },
    }
}

/// Veritabanındaki kayıtları sayan sorgular: kimlik, görünen ad, içeriğin özeti.
fn queries(name: &str) -> &'static [&'static str] {
    match name {
        super::CHATS => &["SELECT s.id, coalesce(nullif(trim(s.title), ''), 'Adsız sohbet'), count(i.id) || '-' || coalesce(max(i.id), 0)
            FROM sessions s LEFT JOIN session_items i ON i.session_id = s.id GROUP BY s.id"],
        super::MEMORY => &[
            "SELECT 'm' || id, content, status || content FROM memory_items",
            "SELECT 'e' || id, 'Sohbet özeti: ' || title, summary FROM episodes",
            "SELECT 'g' || id, 'Genel özet', content FROM global_summary",
        ],
        "veri/library.db" => &["SELECT id, title, category || char(0) || content FROM prompt_templates"],
        "veri/characters.db" => &["SELECT id, name, name || char(0) || system_prompt || char(0) || first_message || char(0) || tags FROM characters"],
        "veri/scheduled_tasks.db" => &["SELECT id, name, name || char(0) || schedule || char(0) || action_kind || char(0) || payload_json || enabled FROM scheduled_tasks"],
        "veri/rag.db" => &["SELECT path, path, content_hash FROM documents"],
        "veri/mcp_servers.db" => &["SELECT name, name, command || args_json || permission_mode || enabled FROM mcp_servers"],
        _ => &[],
    }
}

type Rows = HashMap<String, (String, String)>;

/// Olmayan dosya ve olmayan tablo boştur; okunamayan dosya hatadır.
fn rows(db: &Path, queries: &[&str]) -> Result<Rows, String> {
    let mut found = Rows::new();
    if !db.exists() || fs::metadata(db).is_ok_and(|m| m.len() == 0) {
        return Ok(found);
    }
    let conn = open_sqlite_ro(db).map_err(|e| e.to_string())?;
    let text = |r: &rusqlite::Row, i: usize| -> rusqlite::Result<String> {
        r.get::<_, rusqlite::types::Value>(i).map(|v| match v {
            rusqlite::types::Value::Text(t) => t,
            rusqlite::types::Value::Integer(n) => n.to_string(),
            _ => String::new(),
        })
    };
    for query in queries {
        let mut statement = match conn.prepare(query) {
            Err(e) if e.to_string().contains("no such table") => continue,
            made => made.map_err(|e| e.to_string())?,
        };
        let all = statement.query_map([], |r| Ok((text(r, 0)?, (text(r, 1)?, text(r, 2)?)))).map_err(|e| e.to_string())?;
        for row in all {
            let (id, row) = row.map_err(|e| e.to_string())?;
            found.insert(id, row);
        }
    }
    Ok(found)
}

#[derive(Default)]
struct Names(Vec<String>);

impl Names {
    fn add(&mut self, name: &str) {
        let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
        self.0.push(if line.chars().count() > 120 { line.chars().take(119).chain(['…']).collect() } else { line });
    }
}

impl Serialize for Names {
    fn serialize<S: serde::Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        let mut names: Vec<&String> = self.0.iter().collect();
        names.sort_by_key(|n| n.to_lowercase());
        json!({ "count": names.len(), "names": &names[..names.len().min(NAMES_SHOWN)] }).serialize(out)
    }
}

#[derive(Default, Serialize)]
struct Diff {
    /// Bugün var, yedekte yok: veritabanı bütün değiştiği için silinir.
    lost: Names,
    changed: Names,
    /// Yedekte var, bugün yok.
    returned: Names,
    same: usize,
    /// İçeriği karşılaştırılmadan bütünüyle değişen yardımcı veritabanları.
    replaced: Names,
    /// Bugünkü hâli okunamadığı için karşılaştırılamayanlar.
    unreadable: Names,
    secrets_to_reenter: usize,
}

impl Diff {
    fn add_db(&mut self, file: &Opened) -> Result<(), String> {
        let shown = file.name.rsplit('/').next().unwrap_or(&file.name);
        let queries = queries(&file.name);
        if queries.is_empty() {
            self.replaced.add(shown);
            return Ok(());
        }
        let saved = rows(&file.opened, queries).map_err(|e| format!("Yedek okunamadı, {}: {e}", file.name))?;
        let Ok(mut now) = rows(&file.target, queries) else {
            self.unreadable.add(shown);
            return Ok(());
        };
        for (id, (title, content)) in saved {
            match now.remove(&id) {
                None => self.returned.add(&title),
                Some((_, today)) if today == content => self.same += 1,
                Some((title, _)) => self.changed.add(&title),
            }
        }
        for (title, _) in now.values() {
            self.lost.add(title);
        }
        Ok(())
    }

    fn add_file(&mut self, file: &Opened) -> Result<(), String> {
        let (content, missing) = final_content(&file.opened, &file.target)?;
        self.secrets_to_reenter += missing;
        let shown = match file.name.split_once('/') {
            Some(("notlar" | "beceriler" | "veri" | "sohbet", rest)) => rest,
            _ => &file.name,
        };
        match fs::read(&file.target) {
            Ok(today) if same_content(shown, &today, &content) => self.same += 1,
            Ok(_) => self.changed.add(shown),
            Err(_) if file.target.exists() => self.unreadable.add(shown),
            Err(_) => self.returned.add(shown),
        }
        Ok(())
    }
}

/// Anahtarları yerine konan ayar yeniden biçimlenir; boşluk farkı değişiklik sayılmaz.
fn same_content(name: &str, a: &[u8], b: &[u8]) -> bool {
    let value = |raw| serde_json::from_slice::<Value>(raw).ok();
    a == b || (name.ends_with(".json") && value(a).is_some_and(|a| Some(a) == value(b)))
}

pub(super) fn compare(files: &[Opened]) -> Result<Value, String> {
    let mut parts: BTreeMap<&str, Diff> = BTreeMap::new();
    for file in files {
        let diff = parts.entry(part_of(&file.name)).or_default();
        if is_db(&file.name) { diff.add_db(file)? } else { diff.add_file(file)? }
    }
    let list: Vec<Value> = PARTS.iter().filter_map(|(id, label)| {
        let mut part = serde_json::to_value(parts.get(id)?).ok()?;
        part["id"] = (*id).into();
        part["label"] = (*label).into();
        Some(part)
    }).collect();
    Ok(json!({ "parts": list }))
}

#[cfg(test)]
mod tests {
    use super::super::{back_up_everything, preview, restore, sets, tests::app, OPENED};
    use super::*;
    use minus_memory::{with_db_write, CharacterStore};

    fn chats(db: &Path, sql: &str) {
        with_db_write(db, |c| {
            c.execute_batch("CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, title TEXT); CREATE TABLE IF NOT EXISTS session_items (id INTEGER PRIMARY KEY, session_id TEXT);")?;
            c.execute_batch(sql)
        })
        .unwrap();
    }

    fn part<'a>(report: &'a Value, id: &str) -> &'a Value {
        report["parts"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("{id} yok: {report}"))
    }

    #[test]
    fn the_preview_names_what_a_restore_would_change_and_changes_nothing() {
        let paths = app("onizleme");
        chats(&paths.session_db, "INSERT INTO sessions VALUES ('a', 'Aynı'), ('b', 'Büyüyen'), ('c', 'Silinecek'); INSERT INTO session_items VALUES (1, 'a'), (2, 'b');");
        CharacterStore::new(&paths.data_dir).upsert("Işık", "Kısa konuş.", "", "", "").unwrap();
        assert_eq!(back_up_everything(&paths).unwrap()["ok"], true);

        chats(&paths.session_db, "DELETE FROM sessions WHERE id = 'c'; INSERT INTO sessions VALUES ('d', ''); INSERT INTO session_items VALUES (3, 'b');");
        fs::write(paths.notes_dir.join("İş.md"), "yeni metin").unwrap();
        fs::write(paths.notes_dir.join("sonra.md"), "yedekte yok").unwrap();
        fs::remove_dir_all(&paths.skills_dir).unwrap();
        fs::remove_file(paths.data_dir.join("mcps.json")).unwrap();
        let before = fs::read(&paths.session_db).unwrap();

        let report = preview(&paths, "").unwrap();
        let chats = part(&report, "chats");
        assert_eq!(chats["lost"], json!({ "count": 1, "names": ["Adsız sohbet"] }), "{report}");
        assert_eq!(chats["changed"]["names"], json!(["Büyüyen"]));
        assert_eq!(chats["returned"]["names"], json!(["Silinecek"]));
        assert_eq!((&part(&report, "notes")["changed"]["names"], &part(&report, "notes")["lost"]["count"]), (&json!(["İş.md"]), &json!(0)));
        assert_eq!(part(&report, "skills")["returned"]["names"], json!(["çizim/SKILL.md"]));
        assert_eq!(part(&report, "library")["same"], 1);
        let settings = part(&report, "settings");
        assert_eq!((&settings["returned"]["names"], &settings["secrets_to_reenter"]), (&json!(["mcps.json"]), &json!(2)), "{settings}");
        assert_eq!(settings["changed"]["count"], 0, "maskelenen anahtar değişiklik sayılmaz: {settings}");

        assert_eq!(fs::read(&paths.session_db).unwrap(), before);
        assert_eq!(fs::read_to_string(paths.notes_dir.join("İş.md")).unwrap(), "yeni metin");
        assert!(!paths.skills_dir.exists());
        assert_eq!(sets(&paths).len(), 1, "önizleme yedek almaz");
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_restore_brings_back_only_the_chosen_parts() {
        let paths = app("parca");
        back_up_everything(&paths).unwrap();
        fs::write(paths.notes_dir.join("İş.md"), "yeni").unwrap();
        fs::write(paths.data_dir.join("kurallar.md"), "yeni").unwrap();
        let only = |ids: &[&str]| restore(&paths, "", Some(&ids.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        assert!(only(&["notlar"]).unwrap_err().contains("Bilinmeyen"));
        assert!(only(&[]).is_err() && only(&["documents"]).is_err());
        assert_eq!(fs::read_to_string(paths.notes_dir.join("İş.md")).unwrap(), "yeni");
        let back = only(&["notes"]).unwrap();
        assert_eq!(back["restored"], json!(["notlar/İş.md"]), "{back}");
        assert_eq!(fs::read_to_string(paths.notes_dir.join("İş.md")).unwrap(), "not");
        assert_eq!(fs::read_to_string(paths.data_dir.join("kurallar.md")).unwrap(), "yeni");
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_broken_live_database_is_reported_and_left_files_are_cleared() {
        let paths = app("okunmaz");
        back_up_everything(&paths).unwrap();
        fs::write(&paths.memory_db, b"cop".repeat(4000)).unwrap();
        let left = paths.data_dir.join("yedekler").join(format!("{OPENED}1"));
        fs::create_dir_all(&left).unwrap();
        let report = preview(&paths, "").unwrap();
        assert_eq!(part(&report, "memory")["unreadable"]["names"], json!(["minus-memory.db"]));
        assert!(!left.exists());
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn every_saved_file_belongs_to_one_part() {
        for (name, part) in [
            ("sohbet/web-session.db", "chats"), ("veri/session-todos/s1.json", "chats"), ("memory/minus-memory.db", "memory"), ("veri/rag.db", "documents"),
            ("veri/characters.db", "library"), ("kurallar.md", "settings"), ("veri/web-todos.json", "settings"), ("beceriler/a/SKILL.md", "skills"),
        ] {
            assert_eq!(part_of(name), part, "{name}");
        }
    }
}
