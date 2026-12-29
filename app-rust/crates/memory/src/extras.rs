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

pub const MAX_TEMPLATE_TITLE_CHARS: usize = 200;
pub const MAX_TEMPLATE_CATEGORY_CHARS: usize = 64;
pub const MAX_TEMPLATE_CONTENT_CHARS: usize = 32_000;
pub const MAX_CHARACTER_NAME_CHARS: usize = 120;
pub const MAX_CHARACTER_SYSTEM_PROMPT_CHARS: usize = 16_000;
pub const MAX_CHARACTER_FIRST_MSG_CHARS: usize = 4_000;
pub const MAX_CHARACTER_TAGS_CHARS: usize = 400;

fn clip_trimmed(s: &str, max_chars: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max_chars {
        t.to_string()
    } else {
        t.chars().take(max_chars).collect()
    }
}

#[derive(Clone, Debug)]
pub struct LibraryStore {
    db_path: PathBuf,
}

impl LibraryStore {
    /// Hafif kurucu: salt-okunur `list_templates()` çağrılarında SQLite yazma kilidi almaz.
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("library.db");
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
        let clean_content = clip_trimmed(content, MAX_TEMPLATE_CONTENT_CHARS);
        if clean_content.is_empty() {
            return Err("Şablon içeriği boş olamaz.".to_string());
        }
        let clean_title = {
            let t = clip_trimmed(title, MAX_TEMPLATE_TITLE_CHARS);
            if t.is_empty() { "Şablon".to_string() } else { t }
        };
        let clean_cat = {
            let c = clip_trimmed(category, MAX_TEMPLATE_CATEGORY_CHARS);
            if c.is_empty() { "genel".to_string() } else { c }
        };
        Self::ensure_schema(&self.db_path)?;
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO prompt_templates (title, category, content, created_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![clean_title, clean_cat, clean_content, now_ms()],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }

    pub fn delete_template(&self, id: i64) -> Result<usize, String> {
        if id <= 0 || !self.db_path.exists() {
            return Ok(0);
        }
        with_db_write(&self.db_path, |conn| {
            if crate::table_exists(conn, "prompt_templates") {
                conn.execute("DELETE FROM prompt_templates WHERE id = ?1", params![id])
            } else {
                Ok(0)
            }
        })
    }

    pub fn list_templates(&self) -> Vec<Value> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let conn = match open_sqlite_ro(&self.db_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-library] library.db okuma hatası: {e}");
                return Vec::new();
            }
        };
        if !crate::table_exists(&conn, "prompt_templates") {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, title, category, content, created_at_ms FROM prompt_templates ORDER BY id DESC",
        )
            && let Ok(rows) = stmt.query_map([], |r| {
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
    /// Hafif kurucu: salt-okunur `list()` çağrılarında SQLite yazma kilidi almaz.
    pub fn new(data_dir: &Path) -> Self {
        let db_path = data_dir.join("veri").join("characters.db");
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
        let clean_name = clip_trimmed(name, MAX_CHARACTER_NAME_CHARS);
        if clean_name.is_empty() {
            return Err("Karakter adı gerekli.".to_string());
        }
        let clean_sys = clip_trimmed(system_prompt, MAX_CHARACTER_SYSTEM_PROMPT_CHARS);
        let clean_first = clip_trimmed(first_message, MAX_CHARACTER_FIRST_MSG_CHARS);
        let clean_tags = clip_trimmed(tags, MAX_CHARACTER_TAGS_CHARS);
        Self::ensure_schema(&self.db_path)?;
        with_db_write(&self.db_path, |conn| {
            conn.execute(
                "INSERT INTO characters (name, system_prompt, first_message, tags) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(name) DO UPDATE SET system_prompt = excluded.system_prompt, first_message = excluded.first_message, tags = excluded.tags",
                params![clean_name, clean_sys, clean_first, clean_tags],
            )?;
            let id: i64 = conn.query_row(
                "SELECT id FROM characters WHERE name = ?1",
                params![clean_name],
                |r| r.get(0),
            )?;
            Ok(id)
        })
    }

    pub fn delete(&self, id: i64) -> Result<usize, String> {
        if id <= 0 || !self.db_path.exists() {
            return Ok(0);
        }
        with_db_write(&self.db_path, |conn| {
            if crate::table_exists(conn, "characters") {
                conn.execute("DELETE FROM characters WHERE id = ?1", params![id])
            } else {
                Ok(0)
            }
        })
    }

    pub fn list(&self) -> Vec<CharacterCard> {
        if !self.db_path.exists() {
            return Vec::new();
        }
        let conn = match open_sqlite_ro(&self.db_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-characters] characters.db okuma hatası: {e}");
                return Vec::new();
            }
        };
        if !crate::table_exists(&conn, "characters") {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT id, name, system_prompt, first_message, tags FROM characters ORDER BY name ASC")
            && let Ok(rows) = stmt.query_map([], |r| {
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
        out
    }
}

/// Satır içi `` `...` `` kod parçalarını boşlukla maskeler (fenced dışındaki teknik örnekler `@beceri` tetiklemesin).
fn strip_inline_code_spans(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '`' {
            let mut ticks = 0usize;
            while i + ticks < chars.len() && chars[i + ticks] == '`' {
                ticks += 1;
            }
            let start_body = i + ticks;
            let mut j = start_body;
            let mut found_close = None;
            while j < chars.len() {
                if chars[j] == '`' {
                    let mut close_ticks = 0usize;
                    while j + close_ticks < chars.len() && chars[j + close_ticks] == '`' {
                        close_ticks += 1;
                    }
                    if close_ticks == ticks {
                        found_close = Some(j + close_ticks);
                        break;
                    }
                    j += close_ticks;
                } else {
                    j += 1;
                }
            }
            if let Some(end_idx) = found_close {
                out.push(' ');
                i = end_idx;
            } else {
                for _ in 0..ticks {
                    out.push('`');
                }
                i = start_body;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `@beceri` mention kontratı: kod bloğu, satır içi backtick, e-posta ve URL dışındaki küçük harf
/// tam eşleşmeleri `skills_dir/<ad>/SKILL.md` içinden 32.000 UTF-8 bayt bütçesiyle yükler.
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
        let cleaned_line = strip_inline_code_spans(line);
        for tok in cleaned_line.split_whitespace() {
            let trimmed_tok = tok.trim_start_matches(|c: char| "([\"'".contains(c));
            let Some(raw) = trimmed_tok.strip_prefix('@') else { continue };
            if raw.contains('@') || raw.contains("://") {
                continue;
            }
            let name: String = raw
                .trim_end_matches(|c: char| ".,;:!?)]\"'".contains(c))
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
            let skill_dir = skills_dir.join(&name);
            let skill_md = skill_dir.join("SKILL.md");
            let Some(file_len_u64) =
                crate::notes_skills::validate_skill_entry(skills_dir, &skill_dir, &skill_md)
            else {
                continue;
            };
            let file_len = file_len_u64 as usize;
            if file_len == 0 || used_bytes.saturating_add(file_len) > MAX_BYTES {
                continue;
            }
            if let Ok(content) = fs::read_to_string(&skill_md)
                && used_bytes.saturating_add(content.len()) <= MAX_BYTES
            {
                used_bytes += content.len();
                loaded.push((name, content));
            }
        }
    }
    loaded
}

fn extract_catalog_skill_description(content: &str) -> String {
    let fm = crate::notes_skills::extract_skill_description(content);
    if !fm.is_empty() {
        return fm.chars().take(100).collect();
    }
    let trimmed = content.trim_start_matches('\u{feff}').trim_start();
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

type SkillCatalogFingerprint = Vec<(String, Option<std::time::SystemTime>, u64)>;
type SkillCatalogCacheEntry = (SkillCatalogFingerprint, Vec<(String, String)>);

fn skill_catalog_cache()
-> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, SkillCatalogCacheEntry>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, SkillCatalogCacheEntry>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Beceri kataloğundaki `(ad, kısa_açıklama)` çiftlerini alfabetik sıralı ve RAM önbellekli döndürür.
/// Hem üst dizin hem `SKILL.md` için symlink/junction ve `MAX_SKILL_BYTES` doğrulaması uygular.
pub fn list_skill_catalog_entries(skills_dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = fs::read_dir(skills_dir) else {
        return Vec::new();
    };
    let mut fp: SkillCatalogFingerprint = Vec::new();
    let mut skill_paths: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if !crate::notes_skills::is_valid_skill_name(&name) {
            continue;
        }
        let skill_md = p.join("SKILL.md");
        let Some(file_len) = crate::notes_skills::validate_skill_entry(skills_dir, &p, &skill_md) else {
            continue;
        };
        let modified = fs::symlink_metadata(&skill_md).ok().and_then(|m| m.modified().ok());
        fp.push((name.clone(), modified, file_len));
        skill_paths.push((name, skill_md));
    }
    if fp.is_empty() {
        if let Ok(mut g) = skill_catalog_cache().lock() {
            g.remove(skills_dir);
        }
        return Vec::new();
    }
    fp.sort_by(|a, b| a.0.cmp(&b.0));

    if let Ok(g) = skill_catalog_cache().lock()
        && let Some((cached_fp, cached_skills)) = g.get(skills_dir)
        && *cached_fp == fp
    {
        return cached_skills.clone();
    }

    skill_paths.sort_by(|a, b| a.0.cmp(&b.0));
    let mut parsed: Vec<(String, String)> = Vec::with_capacity(skill_paths.len());
    for (name, skill_md) in skill_paths {
        let content = fs::read_to_string(&skill_md).unwrap_or_default();
        let desc = extract_catalog_skill_description(&content);
        parsed.push((name, desc));
    }
    if let Ok(mut g) = skill_catalog_cache().lock() {
        if g.len() >= 16 && !g.contains_key(skills_dir) {
            g.clear();
        }
        g.insert(skills_dir.to_path_buf(), (fp, parsed.clone()));
    }
    parsed
}

/// Progressive Disclosure Beceri Kataloğu:
/// Tüm becerilerin tam metnini bağlama yüklemek yerine yalnızca alfabetik sıralı
/// `ad: kısa açıklama` özetini sabit önek (`system_prefix`) bütçesiyle döndürür.
/// Dosya `(ad, mtime, len)` parmak iziyle RAM'de önbelleklenir; değişiklik yoksa disk okumaz.
pub fn build_skill_catalog(skills_dir: &Path, max_chars: usize) -> String {
    let skills = list_skill_catalog_entries(skills_dir);
    if skills.is_empty() {
        return String::new();
    }
    let total = skills.len();
    let mut out = String::from("[MINUS BECERİ KATALOĞU — İhtiyaç halinde read_skill ile oku]");
    let mut shown = 0usize;
    for (name, desc) in skills {
        let line = format!("\n- {name}: {desc}");
        if out.chars().count() + line.chars().count() > max_chars {
            break;
        }
        out.push_str(&line);
        shown += 1;
    }
    let remaining = total.saturating_sub(shown);
    if remaining > 0 {
        let footer = format!("\n- ... (+{remaining} beceri daha; search_skills ile ara)");
        if out.chars().count() + footer.chars().count() <= max_chars {
            out.push_str(&footer);
        }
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

    #[test]
    fn notes_library_and_characters_audit_all_p0_p1_p2_regression() {
        let tmp = std::env::temp_dir().join(format!("jarvis_nlc_audit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let notes_dir = tmp.join("notlar");
        fs::create_dir_all(&notes_dir).unwrap();

        // P0-2: Alt klasör ve gizli dosya adı reddi + 2 MB üstü içerik reddi + atomik yazma
        assert!(crate::save_note(&notes_dir, "alt/not.md", "icerik").is_err());
        assert!(crate::save_note(&notes_dir, ".gizli.md", "icerik").is_err());
        let over_2mb = "a".repeat(crate::notes_skills::MAX_NOTE_BYTES + 1);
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
        assert!(chars.list().is_empty());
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
        assert!(chars.upsert("   ", "sys", "", "").is_err());
        let cid = chars.upsert("Mimar", &"S".repeat(20_000), "Selam", "rust").unwrap();
        let clist = chars.list();
        assert_eq!(clist.len(), 1);
        assert_eq!(clist[0].system_prompt.chars().count(), MAX_CHARACTER_SYSTEM_PROMPT_CHARS);
        assert_eq!(chars.delete(cid).unwrap(), 1);
        assert!(chars.list().is_empty());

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
        let huge_body = "a".repeat(crate::notes_skills::MAX_SKILL_BYTES + 128);
        fs::write(huge_dir.join("SKILL.md"), &huge_body).unwrap();

        let listed = crate::list_skills(&sdir);
        assert_eq!(listed.len(), 1, "512 KB üstü beceri list_skills çıktısına girmemeli");
        assert_eq!(listed[0]["name"], "kodlama");

        let entries = list_skill_catalog_entries(&sdir);
        assert_eq!(entries.len(), 1, "512 KB üstü beceri katalogda olmamalı");
        assert_eq!(entries[0].0, "kodlama");
        assert!(resolve_skill_mentions("@dev-beceri ile yap", &sdir).is_empty());

        // P2 #9: beceriler/beceri_fts tablosu olmayan mevcut arac-index.db üzerinde delete_skill_index Ok(()) dönmeli
        let db = tmp.join("arac-index.db");
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute("CREATE TABLE dummy(id INTEGER)", []).unwrap();
        }
        crate::delete_skill_index(&db, "kodlama").expect("eksik tabloda delete_skill_index hata vermemeli");

        // upsert_skill_index + delete_skill_index tam döngüsü
        crate::upsert_skill_index(&db, "kodlama", &sdir.join("kodlama").join("SKILL.md"), "# Kodlama").unwrap();
        crate::delete_skill_index(&db, "kodlama").unwrap();

        let _ = fs::remove_dir_all(&tmp);
    }
}
