//! `library.db` (hazır komut şablonları), `characters.db` (karakter kartları)
//! ve `@skill` katı mention kontratı (kod/e-posta/URL hariç, 32 KB bütçe).

use crate::{open_sqlite_ro, with_db_write};
use minus_core::now_ms;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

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
    pub tags: String,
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
    pub fn upsert(&self, name: &str, system_prompt: &str, first_message: &str, tags: &str) -> Result<i64, String> {
        let name = clip_single_line(name, MAX_CHARACTER_NAME_CHARS);
        if name.is_empty() {
            return Err("Karakter adı gerekli.".to_string());
        }
        let system_prompt = bounded_text("Karakter talimatı", system_prompt, MAX_CHARACTER_SYSTEM_PROMPT_CHARS)?;
        let first_message = bounded_text("İlk mesaj", first_message, MAX_CHARACTER_FIRST_MSG_CHARS)?;
        let tags = clip_single_line(tags, MAX_CHARACTER_TAGS_CHARS);
        with_db_write(&self.db_path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS characters (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL UNIQUE,
                    system_prompt TEXT NOT NULL,
                    first_message TEXT NOT NULL DEFAULT '',
                    tags TEXT NOT NULL DEFAULT ''
                );",
            )?;
            conn.query_row(
                "INSERT INTO characters (name, system_prompt, first_message, tags) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(name) DO UPDATE SET system_prompt = excluded.system_prompt, first_message = excluded.first_message, tags = excluded.tags
                 RETURNING id",
                params![name, system_prompt, first_message, tags],
                |r| r.get(0),
            )
        })
    }

    pub fn delete(&self, id: i64) -> Result<usize, String> {
        delete_row(&self.db_path, "characters", id)
    }

    pub fn list(&self) -> Result<Vec<CharacterCard>, String> {
        let mut cards = read_rows(&self.db_path, "characters", "SELECT id, name, system_prompt, first_message, tags FROM characters", |r| {
            Ok(CharacterCard { id: r.get(0)?, name: r.get(1)?, system_prompt: r.get(2)?, first_message: r.get(3)?, tags: r.get(4)? })
        })?;
        // SQLite'ın sırası bayt sırasıdır: `Çağla` ve `İpek` en sona düşerdi.
        cards.sort_by_cached_key(|c| crate::sort_key_tr(&c.name));
        Ok(cards)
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
            if name.is_empty()
                || name != name.to_ascii_lowercase()
                || !crate::notes_skills::is_valid_skill_name(&name)
            {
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
                let content = crate::notes_skills::resolve_skill_dir(&content, &skill_dir);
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
        let content = match fs::read_to_string(&skill_md) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[minus-skills] '{name}' SKILL.md okunamadı: {e}");
                continue;
            }
        };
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

/// Benzer bir önceki başarılı görevi deterministik token kesişimiyle bulup bağlama enjekte edilecek özeti döndürür.
pub fn recall_similar_episodic_run(db_path: &Path, workspace: &str, query: &str) -> Option<String> {
    let q_low = crate::normalize_tr_lower(query);
    let q_tokens: std::collections::HashSet<&str> = q_low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .collect();
    if q_tokens.len() < 2 {
        return None;
    }
    let runs = list_episodic_runs(db_path, workspace, 40);
    let mut best: Option<(usize, Value)> = None;
    for r in runs {
        if r.get("outcome").and_then(|v| v.as_str()) != Some("success") {
            continue;
        }
        let goal = r.get("goal").and_then(|v| v.as_str()).unwrap_or("");
        let g_low = crate::normalize_tr_lower(goal);
        let overlap = q_tokens
            .iter()
            .filter(|&&tok| g_low.contains(tok))
            .count();
        if overlap >= 2 && best.as_ref().is_none_or(|(b, _)| overlap > *b) {
            best = Some((overlap, r));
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

    let slug_body: String = crate::normalize_tr_lower(&goal)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(4)
        .collect::<Vec<_>>()
        .join("-");
    let skill_name = if slug_body.is_empty() {
        format!("gorev-{run_id}")
    } else {
        format!("ep-{run_id}-{slug_body}")
    };
    if !crate::notes_skills::is_valid_skill_name(&skill_name) {
        return Err(format!("Geçersiz beceri adı üretildi: {skill_name}"));
    }
    let desc: String = goal
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '"' { ' ' } else { c })
        .take(120)
        .collect();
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
        "---\nname: {skill_name}\ndescription: \"{desc}\"\n---\n\n# {skill_name}\n\n## Amaç\n{goal}\n\n## Başarılı Araç Akışı\n{tools_md}\n\n## Notlar & Öğrenilenler\n{}\n",
        if lessons.trim().is_empty() {
            "Benzer görevlerde yukarıdaki araç sırasını izle ve sonucu doğrula."
        } else {
            lessons.trim()
        }
    );
    crate::notes_skills::save_skill(skills_dir, &skill_name, &skill_md)?;
    Ok(json!({
        "ok": true,
        "skill_name": skill_name,
        "path": skills_dir.join(&skill_name).join("SKILL.md").to_string_lossy(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_characters_and_skill_mentions_work() {
        let tmp = std::env::temp_dir().join(format!("minus_ext_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let lib = LibraryStore::new(&tmp);
        lib.add_template("Kod İnceleme", "kod", "Kodu incele").unwrap();
        assert_eq!(lib.list_templates().len(), 1);

        let chars = CharacterStore::new(&tmp);
        chars.upsert("Mimar", "Sen kıdemli Rust mimarısın.", "Merhaba!", "rust").unwrap();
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
        assert!(chars.upsert("   ", "sys", "", "").is_err());
        assert!(chars.upsert("Mimar", &"S".repeat(MAX_CHARACTER_SYSTEM_PROMPT_CHARS + 1), "", "").is_err(), "uzun metin sessizce kırpılmaz");
        let cid = chars.upsert("Mimar", &"S".repeat(MAX_CHARACTER_SYSTEM_PROMPT_CHARS), "Selam", "rust").unwrap();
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
            .upsert("Mimar\x00\nBot", "Sistem\nSatır2\x07", "Selam\x00", "rust\x1b\ntag")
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
            chars.upsert(name, "", "", "").unwrap();
        }
        let id = chars.upsert("İpek", "yeni", "", "").unwrap();
        let list = chars.list().unwrap();
        assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["ahmet", "Çağla", "İpek", "Zeki"]);
        assert!(list.iter().any(|c| c.id == id && c.system_prompt == "yeni"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
