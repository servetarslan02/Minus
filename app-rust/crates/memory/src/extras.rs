//! `library.db` (prompt şablonları & sohbet klasörleri), `characters.db` (karakter kartları)
//! ve `@skill` katı mention kontratı (kod/e-posta/URL hariç, 32 KB bütçe).

use crate::{open_sqlite_ro, with_db_write};
use minus_core::now_ms;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct LibraryStore {
    db_path: PathBuf,
}

impl LibraryStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("library.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS prompt_templates (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    category TEXT NOT NULL DEFAULT 'genel',
                    content TEXT NOT NULL,
                    created_at_ms INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS sidebar_sections (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL UNIQUE,
                    sort_order INTEGER NOT NULL DEFAULT 0
                );",
            )
        })
    }

    pub fn add_template(&self, title: &str, category: &str, content: &str) -> Result<i64, String> {
        let _ = Self::ensure_schema(&self.db_path);
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO prompt_templates (title, category, content, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![title, category, content, now_ms()],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn list_templates(&self) -> Vec<Value> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else { return Vec::new() };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, title, category, content, created_at_ms FROM prompt_templates ORDER BY id DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "category": r.get::<_, String>(2)?,
                    "content": r.get::<_, String>(3)?,
                    "created_at_ms": r.get::<_, i64>(4)?,
                }))
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterCard {
    pub id: i64,
    pub name: String,
    pub system_prompt: String,
    pub first_message: String,
    pub tags: String,
}

#[derive(Clone, Debug)]
pub struct CharacterStore {
    db_path: PathBuf,
}

impl CharacterStore {
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("characters.db");
        let _ = Self::ensure_schema(&db_path);
        Self { db_path }
    }

    fn ensure_schema(path: &Path) -> Result<(), String> {
        with_db_write(path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS characters (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL UNIQUE,
                    system_prompt TEXT NOT NULL,
                    first_message TEXT NOT NULL DEFAULT '',
                    tags TEXT NOT NULL DEFAULT ''
                );",
            )
        })
    }

    pub fn upsert(&self, name: &str, system_prompt: &str, first_message: &str, tags: &str) -> Result<i64, String> {
        let _ = Self::ensure_schema(&self.db_path);
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO characters (name, system_prompt, first_message, tags) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(name) DO UPDATE SET system_prompt = excluded.system_prompt, first_message = excluded.first_message, tags = excluded.tags",
                params![name, system_prompt, first_message, tags],
            )?;
            let id: i64 = conn.query_row(
                "SELECT id FROM characters WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )?;
            Ok(id)
        })
    }

    pub fn list(&self) -> Vec<CharacterCard> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let Ok(conn) = open_sqlite_ro(&self.db_path) else { return Vec::new() };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT id, name, system_prompt, first_message, tags FROM characters ORDER BY name ASC") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(CharacterCard {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    system_prompt: r.get(2)?,
                    first_message: r.get(3)?,
                    tags: r.get(4)?,
                })
            }) {
                for row in rows.flatten() {
                    out.push(row);
                }
            }
        }
        out
    }
}

/// `@beceri` mention kontratı: kod bloğu/e-posta/URL dışındaki küçük harf tam eşleşmeleri
/// `skills_dir/<ad>/SKILL.md` içinden 32.000 UTF-8 bayt bütçesiyle yükler.
pub fn resolve_skill_mentions(text: &str, skills_dir: &Path) -> Vec<(String, String)> {
    const MAX_BYTES: usize = 32_000;
    let mut loaded = Vec::new();
    let mut used_bytes = 0usize;
    let mut in_code = false;

    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        for tok in line.split_whitespace() {
            let Some(raw) = tok.strip_prefix('@') else { continue };
            if raw.contains('@') || raw.contains("://") {
                continue;
            }
            let name: String = raw
                .trim_end_matches(|c: char| ".,;:!?)\"'".contains(c))
                .to_string();
            if name.is_empty() || name != name.to_lowercase() {
                continue;
            }
            if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
                continue;
            }
            if loaded.iter().any(|(n, _): &(String, String)| n == &name) {
                continue;
            }
            let skill_md = skills_dir.join(&name).join("SKILL.md");
            if let Ok(content) = fs::read_to_string(&skill_md) {
                if used_bytes + content.len() <= MAX_BYTES {
                    used_bytes += content.len();
                    loaded.push((name, content));
                }
            }
        }
    }
    loaded
}

fn extract_skill_description(content: &str) -> String {
    let trimmed = content.trim_start();
    if let Some(after_open) = trimmed.strip_prefix("---") {
        if let Some(end_idx) = after_open.find("\n---") {
            let frontmatter = &after_open[..end_idx];
            for line in frontmatter.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("description") {
                        let d = v.trim().trim_matches('"').trim_matches('\'').trim();
                        if !d.is_empty() {
                            return d.chars().take(100).collect();
                        }
                    }
                }
            }
        }
    }
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l == "---" {
            continue;
        }
        let cleaned = l.trim_start_matches('#').trim();
        if !cleaned.is_empty() {
            return cleaned.chars().take(100).collect();
        }
    }
    "Kullanılabilir beceri".to_string()
}

/// Progressive Disclosure Beceri Kataloğu:
/// Tüm becerilerin tam metnini bağlama yüklemek yerine yalnızca alfabetik sıralı
/// `ad: kısa açıklama` özetini sabit önek (`system_prefix`) bütçesiyle döndürür.
pub fn build_skill_catalog(skills_dir: &Path, max_chars: usize) -> String {
    let Ok(entries) = fs::read_dir(skills_dir) else {
        return String::new();
    };
    let mut skills: Vec<(String, String)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let skill_md = p.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let content = fs::read_to_string(&skill_md).unwrap_or_default();
        let desc = extract_skill_description(&content);
        skills.push((name, desc));
    }
    if skills.is_empty() {
        return String::new();
    }
    skills.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::from("[JARVIS BECERİ KATALOĞU — İhtiyaç halinde beceri_oku ile oku]");
    for (name, desc) in skills {
        let line = format!("\n- {name}: {desc}");
        if out.chars().count() + line.chars().count() > max_chars {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_characters_and_skill_mentions_work() {
        let tmp = std::env::temp_dir().join(format!("jarvis_ext_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let lib = LibraryStore::new(&tmp);
        lib.add_template("Kod İnceleme", "kod", "Kodu incele").unwrap();
        assert_eq!(lib.list_templates().len(), 1);

        let chars = CharacterStore::new(&tmp);
        chars.upsert("Mimar", "Sen kıdemli Rust mimarısın.", "Merhaba!", "rust").unwrap();
        assert_eq!(chars.list().len(), 1);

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
        let tmp = std::env::temp_dir().join(format!("jarvis_skillcat_{}", std::process::id()));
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
}
