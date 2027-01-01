//! `library.db` (hazır komut şablonları), `characters.db` (karakter kartları) ve epizodik görev kayıtları.

use crate::{open_sqlite_ro, with_db_write};
use minus_core::now_ms;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MAX_TEMPLATE_TITLE_CHARS: usize = 200;
pub const MAX_TEMPLATE_CATEGORY_CHARS: usize = 64;
pub const MAX_TEMPLATE_CONTENT_CHARS: usize = 64_000;
pub const MAX_CHARACTER_NAME_CHARS: usize = 120;
pub const MAX_CHARACTER_SYSTEM_PROMPT_CHARS: usize = 32_000;
pub const MAX_CHARACTER_FIRST_MSG_CHARS: usize = 16_000;
pub const MAX_CHARACTER_TAGS_CHARS: usize = 512;

/// Başlık gibi kısa alanlar: tek satıra iner, uzunu kırpılır.
fn clip_single_line(s: &str, max_chars: usize) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        collapsed.chars().take(max_chars).collect::<String>().trim_end().to_string()
    }
}

/// Uzun metin alanları sessizce kırpılmaz: kullanıcı sonunun kaybolduğunu fark etmezdi.
fn bounded_text(what: &str, s: &str, max_chars: usize) -> Result<String, String> {
    let cleaned: String = s
        .chars()
        .filter(|&c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .collect();
    let text = cleaned.trim();
    let length = text.chars().count();
    if length > max_chars {
        return Err(format!("{what} en fazla {max_chars} karakter olabilir ({length} karakter verildi)."));
    }
    Ok(text.to_string())
}

/// Tablodaki satırlar. Dosya ya da tablo henüz yoksa liste boştur; okunamıyorsa hata döner ki kayıtlar silinmiş sanılmasın.
fn read_rows<T>(db_path: &Path, table: &str, sql: &str, row: impl Fn(&rusqlite::Row) -> rusqlite::Result<T>) -> Result<Vec<T>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let failed = |e: rusqlite::Error| format!("{} okunamadı: {e}", db_path.file_name().unwrap_or_default().to_string_lossy());
    let conn = open_sqlite_ro(db_path).map_err(failed)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).map_err(failed)?;
    if !crate::table_exists(&conn, table) {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(sql).map_err(failed)?;
    stmt.query_map([], |r| row(r)).and_then(Iterator::collect).map_err(failed)
}

fn delete_row(db_path: &Path, table: &str, id: i64) -> Result<usize, String> {
    if id <= 0 || !db_path.exists() {
        return Ok(0);
    }
    with_db_write(db_path, |conn| {
        if crate::table_exists(conn, table) {
            conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])
        } else {
            Ok(0)
        }
    })
}

#[derive(Clone, Debug)]
pub struct LibraryStore {
    db_path: PathBuf,
}

impl LibraryStore {
    /// Hafif kurucu: salt okunur listeleme SQLite yazma kilidi almaz, dosya da oluşturmaz.
    pub fn new(data_dir: &Path) -> Self {
        Self { db_path: data_dir.join("veri").join("library.db") }
    }

    /// Aynı başlık ve içerik ikinci kez eklenmez, var olanın kimliği döner.
    pub fn add_template(&self, title: &str, category: &str, content: &str) -> Result<i64, String> {
        let content = bounded_text("Şablon içeriği", content, MAX_TEMPLATE_CONTENT_CHARS)?;
        if content.is_empty() {
            return Err("Şablon içeriği boş olamaz.".to_string());
        }
        let or = |text: String, fallback: &str| if text.is_empty() { fallback.to_string() } else { text };
        let title = or(clip_single_line(title, MAX_TEMPLATE_TITLE_CHARS), "Şablon");
        let category = or(clip_single_line(category, MAX_TEMPLATE_CATEGORY_CHARS), "genel");
        with_db_write(&self.db_path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS prompt_templates (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    category TEXT NOT NULL DEFAULT 'genel',
                    content TEXT NOT NULL,
                    created_at_ms INTEGER NOT NULL
                );",
            )?;
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let same: Option<i64> = tx
                .query_row("SELECT id FROM prompt_templates WHERE title = ?1 AND content = ?2", params![title, content], |r| r.get(0))
                .optional()?;
            let id = match same {
                Some(id) => {
                    tx.execute("UPDATE prompt_templates SET category = ?2 WHERE id = ?1", params![id, category])?;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO prompt_templates (title, category, content, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
                        params![title, category, content, now_ms()],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            tx.commit()?;
            Ok(id)
        })
    }

    pub fn delete_template(&self, id: i64) -> Result<usize, String> {
        delete_row(&self.db_path, "prompt_templates", id)
    }

    pub fn templates(&self) -> Result<Vec<Value>, String> {
        read_rows(&self.db_path, "prompt_templates", "SELECT id, title, category, content, created_at_ms FROM prompt_templates ORDER BY id DESC", |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "title": r.get::<_, String>(1)?,
                "category": r.get::<_, String>(2)?,
                "content": r.get::<_, String>(3)?,
                "created_at_ms": r.get::<_, i64>(4)?,
            }))
        })
    }

    /// `templates`'in hatayı günlüğe yazıp boş liste dönen hâli; hata gösteremeyen çağıranlar için.
    pub fn list_templates(&self) -> Vec<Value> {
        self.templates().inspect_err(|e| eprintln!("[minus-library] {e}")).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterCard {
    pub id: i64,
    pub name: String,
    pub system_prompt: String,
    pub first_message: String,
    /// Kısa tanıtım: karakterin ne işe yaradığı.
    pub tags: String,
    /// Arayüzdeki çizimin adı; boşsa adının baş harfi gösterilir.
    #[serde(default)]
    pub face: String,
}

#[derive(Clone, Debug)]
pub struct CharacterStore {
    db_path: PathBuf,
}

impl CharacterStore {
    /// Hafif kurucu: salt okunur listeleme SQLite yazma kilidi almaz, dosya da oluşturmaz.
    pub fn new(data_dir: &Path) -> Self {
        Self { db_path: data_dir.join("veri").join("characters.db") }
    }

    /// Karakteri ekler; aynı adda karakter varsa onu günceller.
    pub fn upsert(&self, name: &str, system_prompt: &str, first_message: &str, tags: &str, face: &str) -> Result<i64, String> {
        let name = clip_single_line(name, MAX_CHARACTER_NAME_CHARS);
        if name.is_empty() {
            return Err("Karakter adı gerekli.".to_string());
        }
        let system_prompt = bounded_text("Karakter talimatı", system_prompt, MAX_CHARACTER_SYSTEM_PROMPT_CHARS)?;
        let first_message = bounded_text("İlk mesaj", first_message, MAX_CHARACTER_FIRST_MSG_CHARS)?;
        let tags = clip_single_line(tags, MAX_CHARACTER_TAGS_CHARS);
        let face = clip_single_line(face, MAX_CHARACTER_NAME_CHARS);
        with_db_write(&self.db_path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS characters (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL UNIQUE,
                    system_prompt TEXT NOT NULL,
                    first_message TEXT NOT NULL DEFAULT '',
                    tags TEXT NOT NULL DEFAULT '',
                    face TEXT NOT NULL DEFAULT ''
                );",
            )?;
            if conn.prepare("SELECT face FROM characters").is_err() {
                conn.execute_batch("ALTER TABLE characters ADD COLUMN face TEXT NOT NULL DEFAULT '';")?;
            }
            conn.query_row(
                "INSERT INTO characters (name, system_prompt, first_message, tags, face) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(name) DO UPDATE SET system_prompt = excluded.system_prompt, first_message = excluded.first_message, tags = excluded.tags, face = excluded.face
                 RETURNING id",
                params![name, system_prompt, first_message, tags, face],
                |r| r.get(0),
            )
        })
    }

    pub fn delete(&self, id: i64) -> Result<usize, String> {
        delete_row(&self.db_path, "characters", id)
    }

    pub fn list(&self) -> Result<Vec<CharacterCard>, String> {
        let mut cards = read_rows(&self.db_path, "characters", "SELECT * FROM characters", |r| {
            Ok(CharacterCard {
                id: r.get("id")?,
                name: r.get("name")?,
                system_prompt: r.get("system_prompt")?,
                first_message: r.get("first_message")?,
                tags: r.get("tags")?,
                face: r.get("face").unwrap_or_default(), // eski dosyada bu sütun yok
            })
        })?;
        // SQLite'ın sırası bayt sırasıdır: `Çağla` ve `İpek` en sona düşerdi.
        cards.sort_by_cached_key(|c| crate::sort_key_tr(&c.name));
        Ok(cards)
    }
}

/// `episodic_runs` tablosunu `minus-memory.db` içinde idempotent oluşturur.
fn ensure_episodic_runs_schema(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS episodic_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            workspace TEXT NOT NULL DEFAULT '',
            goal TEXT NOT NULL,
            tools_used_json TEXT NOT NULL DEFAULT '[]',
            outcome TEXT NOT NULL DEFAULT 'success',
            lessons TEXT NOT NULL DEFAULT '',
            created_at_ms INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_episodic_runs_ws ON episodic_runs(workspace, created_at_ms DESC);",
    )
}

/// Çok adımlı bir görev tamamlandığında epizodik hafıza kaydı ekler (0 LLM çağrısı).
pub fn record_episodic_run(
    db_path: &Path,
    workspace: &str,
    goal: &str,
    tools_used: &[String],
    outcome: &str,
    lessons: &str,
) -> Result<i64, String> {
    let goal_clean: String = goal.trim().chars().take(320).collect();
    if goal_clean.is_empty() {
        return Err("Epizodik görev hedefi boş olamaz.".to_string());
    }
    let ws_norm = crate::context::normalize_workspace_key(workspace);
    let mut dedup_tools: Vec<String> = Vec::new();
    for t in tools_used {
        let s = t.trim();
        if !s.is_empty() && !dedup_tools.iter().any(|x| x == s) {
            dedup_tools.push(s.to_string());
            if dedup_tools.len() >= 20 {
                break;
            }
        }
    }
    let tools_json = serde_json::to_string(&dedup_tools).unwrap_or_else(|_| "[]".to_string());
    let outcome_clean = match outcome.trim().to_ascii_lowercase().as_str() {
        "failed" | "error" => "failed",
        "partial" => "partial",
        _ => "success",
    };
    let lessons_clean: String = lessons.trim().chars().take(600).collect();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    with_db_write(db_path, |conn| {
        ensure_episodic_runs_schema(conn)?;
        conn.execute(
            "INSERT INTO episodic_runs (workspace, goal, tools_used_json, outcome, lessons, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ws_norm, goal_clean, tools_json, outcome_clean, lessons_clean, ts],
        )?;
        let id = conn.last_insert_rowid();
        // En fazla 300 epizodik kayıt tut
        let _ = conn.execute(
            "DELETE FROM episodic_runs WHERE id NOT IN (SELECT id FROM episodic_runs ORDER BY id DESC LIMIT 300)",
            [],
        );
        Ok(id)
    })
}

/// Epizodik görev kayıtlarını listeler (workspace verilirse yalnızca ilgili proje + global).
pub fn list_episodic_runs(db_path: &Path, workspace: &str, limit: usize) -> Vec<Value> {
    if !db_path.exists() || limit == 0 {
        return Vec::new();
    }
    let ws_norm = crate::context::normalize_workspace_key(workspace);
    let Ok(conn) = open_sqlite_ro(db_path) else {
        return Vec::new();
    };
    let Ok(mut st) = conn.prepare(
        "SELECT id, workspace, goal, tools_used_json, outcome, lessons, created_at_ms
         FROM episodic_runs ORDER BY created_at_ms DESC, id DESC LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let scan = (limit.saturating_mul(4)).clamp(40, 300) as i64;
    let Ok(rows) = st.query_map(params![scan], |r| {
        let tools_raw: String = r.get(3)?;
        let tools: Vec<String> = serde_json::from_str(&tools_raw).unwrap_or_default();
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "workspace": r.get::<_, String>(1)?,
            "goal": r.get::<_, String>(2)?,
            "tools_used": tools,
            "outcome": r.get::<_, String>(4)?,
            "lessons": r.get::<_, String>(5)?,
            "created_at_ms": r.get::<_, i64>(6)?,
        }))
    }) else {
        return Vec::new();
    };
    rows.flatten()
        .filter(|v| {
            if ws_norm.is_empty() {
                return true;
            }
            let rws = v.get("workspace").and_then(|x| x.as_str()).unwrap_or("");
            rws.is_empty() || rws == ws_norm
        })
        .take(limit)
        .collect()
}

/// Benzer bir önceki başarılı görevin özeti. Modelin bağlamı ilgisiz geçmişle dolmasın diye iki görevin ayırt edici
/// sözcüklerinin en az yarısı ortak olmalıdır.
pub fn recall_similar_episodic_run(db_path: &Path, workspace: &str, query: &str) -> Option<String> {
    const LEAST_SHARED: usize = 2;
    const LEAST_SHARE: f64 = 0.5;
    let asked = crate::search::query_stems(query);
    if asked.len() < LEAST_SHARED {
        return None;
    }
    let mut best: Option<(f64, Value)> = None;
    for run in list_episodic_runs(db_path, workspace, 300) {
        if run["outcome"] != "success" {
            continue;
        }
        let goal = crate::search::query_stems(run["goal"].as_str().unwrap_or(""));
        let shared = asked.iter().filter(|w| goal.contains(w)).count();
        let share = 2.0 * shared as f64 / (asked.len() + goal.len()) as f64;
        // Liste yeniden eskiye sıralıdır; eşitlikte yenisi kalır.
        if shared >= LEAST_SHARED && share >= LEAST_SHARE && best.as_ref().is_none_or(|(b, _)| share > *b) {
            best = Some((share, run));
        }
    }
    let (_, chosen) = best?;
    let goal = chosen.get("goal").and_then(|v| v.as_str()).unwrap_or("");
    let tools: Vec<&str> = chosen
        .get("tools_used")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let lessons = chosen.get("lessons").and_then(|v| v.as_str()).unwrap_or("");
    let mut out = format!("[BENZER ÖNCEKİ GÖREV ÇÖZÜMÜ]\nHedef: {goal}");
    if !tools.is_empty() {
        out.push_str(&format!("\nKullanılan Araçlar: {}", tools.join(", ")));
    }
    if !lessons.is_empty() {
        out.push_str(&format!("\nÖzet/Ders: {lessons}"));
    }
    Some(out)
}

/// Başarılı bir epizodik görev kaydından `skills_dir/<slug>/SKILL.md` prosedürel beceri taslağı üretir.
pub fn episodic_run_to_skill(
    db_path: &Path,
    skills_dir: &Path,
    run_id: i64,
) -> Result<Value, String> {
    let conn = open_sqlite_ro(db_path).map_err(|e| format!("DB açılamadı: {e}"))?;
    let (goal, tools_raw, lessons): (String, String, String) = conn
        .query_row(
            "SELECT goal, tools_used_json, lessons FROM episodic_runs WHERE id = ?1",
            params![run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| format!("Epizodik kayıt bulunamadı: #{run_id}"))?;
    let tools: Vec<String> = serde_json::from_str(&tools_raw).unwrap_or_default();

    let slug = crate::skill_slug(&goal);
    let slug = slug.split(['-', '_']).filter(|w| !w.is_empty()).take(4).collect::<Vec<_>>().join("-");
    let skill_name = if slug.is_empty() { format!("gorev-{run_id}") } else { format!("ep-{run_id}-{slug}") };
    let desc: String = goal.chars().take(200).collect();
    let tools_md = if tools.is_empty() {
        "- (Araç kaydı yok)".to_string()
    } else {
        tools
            .iter()
            .enumerate()
            .map(|(i, t)| format!("{}. `{t}`", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let skill_md = format!(
        "# {skill_name}\n\n## Amaç\n{goal}\n\n## Başarılı Araç Akışı\n{tools_md}\n\n## Notlar & Öğrenilenler\n{}\n",
        if lessons.trim().is_empty() {
            "Benzer görevlerde yukarıdaki araç sırasını izle ve sonucu doğrula."
        } else {
            lessons.trim()
        }
    );
    let skill_name = crate::create_skill(skills_dir, &skill_name, &desc, &skill_md)?.name;
    Ok(json!({
        "ok": true,
        "skill_name": skill_name,
        "path": skills_dir.join(&skill_name).join("SKILL.md").to_string_lossy(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_skill_catalog, list_skill_catalog_entries, resolve_skill_mentions};
    use std::fs;

    #[test]
    fn library_characters_and_skill_mentions_work() {
        let tmp = std::env::temp_dir().join(format!("minus_ext_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let lib = LibraryStore::new(&tmp);
        lib.add_template("Kod İnceleme", "kod", "Kodu incele").unwrap();
        assert_eq!(lib.list_templates().len(), 1);

        let chars = CharacterStore::new(&tmp);
        with_db_write(&tmp.join("veri").join("characters.db"), |c| {
            c.execute_batch(
                "CREATE TABLE characters (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, system_prompt TEXT NOT NULL, first_message TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '');
                 INSERT INTO characters (name, system_prompt) VALUES ('Eski', 'Kısa konuş.');",
            )
        })
        .unwrap();
        assert_eq!(chars.list().unwrap()[0].face, "", "resimsiz eski dosya okunur");
        let old = chars.list().unwrap()[0].id;
        chars.upsert("Mimar", "Sen kıdemli Rust mimarısın.", "Merhaba!", "rust", "kedi").unwrap();
        assert_eq!(chars.list().unwrap().iter().find(|c| c.name == "Mimar").unwrap().face, "kedi");
        chars.delete(old).unwrap();
        assert_eq!(chars.list().unwrap().len(), 1);

        let sdir = tmp.join("skills");
        fs::create_dir_all(sdir.join("kodlama")).unwrap();
        fs::write(sdir.join("kodlama").join("SKILL.md"), "# Kodlama").unwrap();
        let found = resolve_skill_mentions("Lütfen @kodlama ile bak, user@kodlama.com hariç", &sdir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "kodlama");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn build_skill_catalog_sorts_extracts_frontmatter_and_caps_budget() {
        let tmp = std::env::temp_dir().join(format!("minus_skillcat_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("zeta")).unwrap();
        fs::write(
            tmp.join("zeta").join("SKILL.md"),
            "---\nname: zeta\ndescription: \"Zeta otomasyon aracı\"\n---\n# İçerik",
        )
        .unwrap();
        fs::create_dir_all(tmp.join("alpha")).unwrap();
        fs::write(
            tmp.join("alpha").join("SKILL.md"),
            "# Alpha rehber başlığı\nDetaylar...",
        )
        .unwrap();
        let cat = build_skill_catalog(&tmp, 1200);
        let pos_a = cat.find("- alpha: Alpha rehber başlığı").expect("alpha missing");
        let pos_z = cat.find("- zeta: Zeta otomasyon aracı").expect("zeta missing");
        assert!(pos_a < pos_z, "catalog must be alphabetically sorted for KV-cache");

        let tight = build_skill_catalog(&tmp, 95);
        assert!(tight.chars().count() <= 95);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn notes_library_and_characters_audit_all_p0_p1_p2_regression() {
        let tmp = std::env::temp_dir().join(format!("minus_nlc_audit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let notes_dir = tmp.join("notlar");
        fs::create_dir_all(&notes_dir).unwrap();

        // P0-2: Alt klasör ve gizli dosya adı reddi + 2 MB üstü içerik reddi + atomik yazma
        assert!(crate::save_note(&notes_dir, "alt/not.md", "icerik").is_err());
        assert!(crate::save_note(&notes_dir, ".gizli.md", "icerik").is_err());
        let over_2mb = "a".repeat(crate::MAX_NOTE_BYTES + 1);
        assert!(crate::save_note(&notes_dir, "dev.md", &over_2mb).is_err());

        // Atomik yazma + filtrelenmiş/alfabetik list_notes + gizli/non-md izolasyonu
        fs::write(notes_dir.join(".tmp_hidden"), "x").unwrap();
        fs::write(notes_dir.join("resim.png"), "x").unwrap();
        let n_z = crate::save_note(&notes_dir, "zeta", "Zeta notu İstanbul").unwrap();
        let n_a = crate::save_note(&notes_dir, "alpha.md", "Alpha notu").unwrap();
        assert_eq!(n_z, "zeta.md");
        assert_eq!(n_a, "alpha.md");
        let listed = crate::list_notes(&notes_dir);
        assert_eq!(listed.len(), 2, "Yalnızca .md/.txt görünmeli: {listed:?}");
        assert_eq!(listed[0]["name"], "alpha.md", "Alfabetik sıralı olmalı");
        assert_eq!(listed[1]["name"], "zeta.md");

        // P2-2: search_notes tekrarlı tokenlarla skoru şişirmemeli
        let s1 = crate::search_notes(&notes_dir, "istanbul", 5);
        let s2 = crate::search_notes(&notes_dir, "istanbul istanbul istanbul", 5);
        assert_eq!(s1.len(), 1);
        assert_eq!(s1[0]["score"], s2[0]["score"], "Tekrarlı sorgu skoru şişirmemeli");

        // P1-1: delete_note
        assert_eq!(crate::delete_note(&notes_dir, "zeta.md"), Ok(true));
        assert_eq!(crate::delete_note(&notes_dir, "zeta.md"), Ok(false));
        assert!(crate::delete_note(&notes_dir, "../kacis.md").is_err());
        assert_eq!(crate::list_notes(&notes_dir).len(), 1);

        // P0-1: Salt-okunur LibraryStore/CharacterStore::list DB dosyası oluşturmamalı (yazma kilidi yok)
        let lib = LibraryStore::new(&tmp);
        assert!(lib.list_templates().is_empty());
        assert!(!tmp.join("veri").join("library.db").exists(), "GET list DB oluşturmamalı");
        let chars = CharacterStore::new(&tmp);
        assert!(chars.list().unwrap().is_empty());
        assert!(!tmp.join("veri").join("characters.db").exists(), "GET list DB oluşturmamalı");

        // P1-2 & P1-1: LibraryStore doğrulama + uzunluk tavanı + delete_template
        assert!(lib.add_template("Başlık", "kod", "   ").is_err());
        let tid = lib.add_template(&"T".repeat(400), "kod", "Kodu incele").unwrap();
        let tlist = lib.list_templates();
        assert_eq!(tlist.len(), 1);
        assert_eq!(tlist[0]["title"].as_str().unwrap().chars().count(), MAX_TEMPLATE_TITLE_CHARS);
        assert_eq!(lib.delete_template(tid).unwrap(), 1);
        assert_eq!(lib.delete_template(0).unwrap(), 0);
        assert!(lib.list_templates().is_empty());

        // P1-2 & P1-1: CharacterStore doğrulama + uzunluk tavanı + delete
        assert!(chars.upsert("   ", "sys", "", "", "").is_err());
        assert!(chars.upsert("Mimar", &"S".repeat(MAX_CHARACTER_SYSTEM_PROMPT_CHARS + 1), "", "", "").is_err(), "uzun metin sessizce kırpılmaz");
        let cid = chars.upsert("Mimar", &"S".repeat(MAX_CHARACTER_SYSTEM_PROMPT_CHARS), "Selam", "rust", "").unwrap();
        let clist = chars.list().unwrap();
        assert_eq!(clist.len(), 1);
        assert_eq!(clist[0].system_prompt.chars().count(), MAX_CHARACTER_SYSTEM_PROMPT_CHARS);
        assert_eq!(chars.delete(cid).unwrap(), 1);
        assert!(chars.list().unwrap().is_empty());

        // P2-1: UTF-8 BOM + CRLF frontmatter extract_skill_description
        let bom_skill = "\u{feff}---\r\ndescription: \"BOM ve CRLF açıklaması\"\r\n---\r\n# Başlık";
        assert_eq!(crate::extract_skill_description(bom_skill), "BOM ve CRLF açıklaması");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skills_module13_audit_regression() {
        let tmp = std::env::temp_dir().join(format!("minus_m13_skills_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let sdir = tmp.join("beceriler");
        fs::create_dir_all(&sdir).unwrap();

        // Atomik save_skill + geride .tmp artığı kalmamalı
        crate::save_skill(
            &sdir,
            "kodlama",
            "---\nname: kodlama\ndescription: \"Rust kodlama rehberi\"\n---\n# Kodlama\n",
        )
        .unwrap();
        let dir_entries: Vec<String> = fs::read_dir(sdir.join("kodlama"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(dir_entries, vec!["SKILL.md".to_string()]);

        // P2 #10: Satır içi tekli/çiftli backtick içindeki @kodlama yüklenmemeli, düz @kodlama yüklenmeli
        let only_inline = resolve_skill_mentions("Örnek olarak `@kodlama` veya ``@kodlama`` yazılır", &sdir);
        assert!(only_inline.is_empty(), "Satır içi backtick içindeki @mention yüklenmemeli: {only_inline:?}");
        let real_mention = resolve_skill_mentions("Lütfen `@kodlama` değil @kodlama ile ilerle", &sdir);
        assert_eq!(real_mention.len(), 1);
        assert_eq!(real_mention[0].0, "kodlama");

        // P1 #3: MAX_SKILL_BYTES (512 KB) üstü dosyalar list_skills, katalog ve mention tarafından atlanmalı
        let huge_dir = sdir.join("dev-beceri");
        fs::create_dir_all(&huge_dir).unwrap();
        let huge_body = "a".repeat(crate::MAX_SKILL_BYTES + 128);
        fs::write(huge_dir.join("SKILL.md"), &huge_body).unwrap();

        let listed = crate::list_skills(&sdir);
        assert_eq!(listed.len(), 1, "512 KB üstü beceri list_skills çıktısına girmemeli");
        assert_eq!(listed[0]["name"], "kodlama");

        let entries = list_skill_catalog_entries(&sdir);
        assert_eq!(entries.len(), 1, "512 KB üstü beceri katalogda olmamalı");
        assert_eq!(entries[0].0, "kodlama");
        assert!(resolve_skill_mentions("@dev-beceri ile yap", &sdir).is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn p13_extras_control_char_sanitization_strict_mentions_and_corrupt_catalog_skip() {
        let tmp = std::env::temp_dir().join(format!("minus_p13_extras_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Kontrol karakterleri tek satırlı alanlardan temizlenmeli, çok satırlı içerikte \n korunmalı
        let lib = LibraryStore::new(&tmp);
        lib.add_template("Başlık\x00\x07\nYeniSatır", "kat\x1b\tegori", "Satır1\nSatır2\x00\x07")
            .unwrap();
        let tlist = lib.list_templates();
        assert_eq!(tlist.len(), 1);
        assert_eq!(tlist[0]["title"], json!("Başlık YeniSatır"));
        assert_eq!(tlist[0]["category"], json!("kat egori"));
        assert_eq!(tlist[0]["content"], json!("Satır1\nSatır2"));

        let chars = CharacterStore::new(&tmp);
        chars
            .upsert("Mimar\x00\nBot", "Sistem\nSatır2\x07", "Selam\x00", "rust\x1b\ntag", "")
            .unwrap();
        let clist = chars.list().unwrap();
        assert_eq!(clist.len(), 1);
        assert_eq!(clist[0].name, "Mimar Bot");
        assert_eq!(clist[0].system_prompt, "Sistem\nSatır2");
        assert_eq!(clist[0].tags, "rust tag");

        // Geçersiz beceri adları (@con, @-bad) ve bozuk UTF-8 SKILL.md katalogdan atlanmalı
        let sdir = tmp.join("skills");
        fs::create_dir_all(sdir.join("valid-skill")).unwrap();
        fs::write(sdir.join("valid-skill").join("SKILL.md"), "# Geçerli Beceri").unwrap();
        fs::create_dir_all(sdir.join("corrupt-utf8")).unwrap();
        fs::write(sdir.join("corrupt-utf8").join("SKILL.md"), [0xFFu8, 0xFE, 0x00]).unwrap();

        let mentions = resolve_skill_mentions("@con @nul @valid-skill", &sdir);
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].0, "valid-skill");

        let catalog = list_skill_catalog_entries(&sdir);
        assert_eq!(catalog.len(), 1, "Bozuk UTF-8 SKILL.md kataloga sahte kayıt olarak girmemeli: {catalog:?}");
        assert_eq!(catalog[0].0, "valid-skill");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn episodic_to_procedural_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "minus_episodic_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("mem.db");
        let skills_dir = dir.join("beceriler");

        let id = record_episodic_run(
            &db,
            r"C:\Work\Minus",
            "Rust derleme uyarılarını temizle ve release paketle",
            &["search_files".into(), "edit_file".into(), "powershell".into()],
            "success",
            "cargo check --workspace --all-targets ile 0 uyarı doğrulandı.",
        )
        .unwrap();
        assert!(id > 0);

        let recalled = recall_similar_episodic_run(
            &db,
            "c:/work/minus",
            "Rust derleme uyarılarını temizle",
        )
        .expect("benzer epizodik çözüm dönmeli");
        assert!(recalled.contains("[BENZER ÖNCEKİ GÖREV ÇÖZÜMÜ]"));
        assert!(recalled.contains("edit_file"));

        // Birkaç ortak sözcük yetmez, başarısız iş örnek gösterilmez.
        assert!(recall_similar_episodic_run(&db, "c:/work/minus", "Rust ile release notlarını anlatan uzun bir blog yazısı hazırla, görsel ekle").is_none());
        record_episodic_run(&db, r"C:\Work\Minus", "Kaggle defterini çalıştır", &["powershell".into()], "failed", "").unwrap();
        assert!(recall_similar_episodic_run(&db, "c:/work/minus", "Kaggle defterini çalıştır").is_none());

        // Farklı projeden sızıntı olmamalı
        assert!(
            recall_similar_episodic_run(&db, "c:/work/baska", "Rust derleme uyarılarını temizle")
                .is_none()
        );

        let created = episodic_run_to_skill(&db, &skills_dir, id).unwrap();
        assert_eq!(created["ok"], json!(true));
        let sname = created["skill_name"].as_str().unwrap();
        let md = fs::read_to_string(skills_dir.join(sname).join("SKILL.md")).unwrap();
        assert!(md.contains("name: ep-"));
        assert!(md.contains("edit_file"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn templates_and_characters_report_damage_instead_of_looking_empty() {
        let tmp = std::env::temp_dir().join(format!("minus_ext_damage_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("veri")).unwrap();
        for file in ["library.db", "characters.db"] {
            fs::write(tmp.join("veri").join(file), "bu bir veritabanı değil, bozulmuş bir dosya ".repeat(200)).unwrap();
        }
        assert!(LibraryStore::new(&tmp).templates().unwrap_err().contains("library.db okunamadı"));
        assert!(CharacterStore::new(&tmp).list().unwrap_err().contains("characters.db okunamadı"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn long_text_is_refused_and_repeated_templates_stay_single() {
        let tmp = std::env::temp_dir().join(format!("minus_ext_long_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let lib = LibraryStore::new(&tmp);
        let long = "ş".repeat(40_000);
        lib.add_template("Uzun", "kod", &long).unwrap();
        assert_eq!(lib.list_templates()[0]["content"].as_str().unwrap().chars().count(), 40_000, "sonu kesilmemeli");
        assert!(lib.add_template("Çok uzun", "kod", &"ş".repeat(MAX_TEMPLATE_CONTENT_CHARS + 1)).is_err());
        let first = lib.add_template("A", "genel", "x").unwrap();
        assert_eq!(lib.add_template("A", "kod", "x").unwrap(), first);
        assert_eq!(lib.list_templates().len(), 2);
        let chars = CharacterStore::new(&tmp);
        for name in ["Zeki", "İpek", "ahmet", "Çağla"] {
            chars.upsert(name, "", "", "", "").unwrap();
        }
        let id = chars.upsert("İpek", "yeni", "", "", "").unwrap();
        let list = chars.list().unwrap();
        assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["ahmet", "Çağla", "İpek", "Zeki"]);
        assert!(list.iter().any(|c| c.id == id && c.system_prompt == "yeni"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
