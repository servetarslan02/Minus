use crate::{open_sqlite_ro, table_exists, with_db_write};
use minus_core::safe_resolve_under;
use rusqlite::params;
use serde_json::{json, Value};
use std::{fs, path::Path};
/// YAML frontmatter içinden `description` alanını çıkarır (yoksa boş string döner).
pub fn extract_skill_description(content: &str) -> String {
    let trimmed = content.trim_start_matches('\u{feff}');
    let Some(rest) = trimmed.strip_prefix("---") else {
        return String::new();
    };
    let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')).unwrap_or(rest);
    let end_idx = rest
        .find("\n---")
        .or_else(|| rest.find("\r\n---"));
    let frontmatter = match end_idx {
        Some(idx) => &rest[..idx],
        None => return String::new(),
    };
    for line in frontmatter.lines() {
        let l = line.trim();
        if let Some(val) = l.strip_prefix("description:") {
            let v = val.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(v);
            return v.trim().to_string();
        }
    }
    String::new()
}

/// Maksimum beceri dosya boyutu (512 KB).
pub const MAX_SKILL_BYTES: usize = 512 * 1024;

/// Yalnızca tek segmentli, güvenli beceri adlarını kabul eder (`[a-zA-Z0-9_-]`, 1..=64 krk, `/` veya `..` yasak).
pub fn is_valid_skill_name(name: &str) -> bool {
    let t = name.trim();
    !t.is_empty()
        && t.len() <= 64
        && !t.starts_with('.')
        && !t.starts_with('-')
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Beceri metnindeki `${CLAUDE_SKILL_DIR}` yerine becerinin gerçek klasörünü yazar. Sohbetler kendi klasöründe
/// çalıştığı için becerideki betiklere ancak tam yolla ulaşılır; yol dosyada değil, okunurken belirlenir.
pub fn resolve_skill_dir(text: &str, skill_dir: &Path) -> String {
    text.replace("${CLAUDE_SKILL_DIR}", &skill_dir.to_string_lossy().replace('\\', "/"))
}

/// Beceri klasörü ve `SKILL.md` dosyası için symlink/junction kaçışı, dosya türü ve `MAX_SKILL_BYTES` doğrulaması yapar.
/// Geçerliyse dosya boyutunu (bayt) döndürür.
pub(crate) fn validate_skill_entry(
    skills_dir: &Path,
    dir_path: &Path,
    skill_md: &Path,
) -> Option<u64> {
    let dir_meta = fs::symlink_metadata(dir_path).ok()?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return None;
    }
    let md_meta = fs::symlink_metadata(skill_md).ok()?;
    if md_meta.file_type().is_symlink() || !md_meta.is_file() {
        return None;
    }
    let len = md_meta.len();
    if len > MAX_SKILL_BYTES as u64 {
        return None;
    }
    let canon_root = fs::canonicalize(skills_dir).ok()?;
    let canon_md = fs::canonicalize(skill_md).ok()?;
    if !canon_md.starts_with(&canon_root) {
        return None;
    }
    Some(len)
}

pub fn list_skills(skills_dir: &Path) -> Vec<Value> {
    let mut skills = Vec::new();
    if let Ok(entries) = fs::read_dir(skills_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if !is_valid_skill_name(&name) {
                continue;
            }
            let skill_md = p.join("SKILL.md");
            if validate_skill_entry(skills_dir, &p, &skill_md).is_none() {
                continue;
            }
            let Ok(content) = fs::read_to_string(&skill_md) else {
                continue;
            };
            let description = extract_skill_description(&content);
            skills.push(json!({
                "name": name,
                "description": description,
                "path": skill_md.to_string_lossy(),
                "editable": true,
                "content": content
            }));
        }
    }
    skills.sort_by(|a, b| {
        let na = crate::normalize_tr_lower(a.get("name").and_then(|v| v.as_str()).unwrap_or(""));
        let nb = crate::normalize_tr_lower(b.get("name").and_then(|v| v.as_str()).unwrap_or(""));
        na.cmp(&nb)
    });
    skills
}

pub fn save_skill(skills_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let clean = name.trim();
    if !is_valid_skill_name(clean) {
        return Err("Geçersiz beceri adı (yalnızca tek segment a-z, 0-9, '-', '_' kullanılabilir)".to_string());
    }
    if content.trim().is_empty() {
        return Err("Beceri içeriği boş olamaz".to_string());
    }
    if content.len() > MAX_SKILL_BYTES {
        return Err(format!("Beceri içeriği en fazla {} KB olabilir", MAX_SKILL_BYTES / 1024));
    }
    let dir = safe_resolve_under(skills_dir, clean)
        .filter(|d| d != skills_dir)
        .ok_or_else(|| "Geçersiz beceri adı".to_string())?;
    if let Ok(meta) = fs::symlink_metadata(&dir)
        && meta.file_type().is_symlink()
    {
        return Err("Symlink beceri dizinine yazılamaz".to_string());
    }
    fs::create_dir_all(&dir).map_err(|e| format!("Beceri klasörü oluşturulamadı: {e}"))?;
    let skill_md = dir.join("SKILL.md");
    if let Ok(meta) = fs::symlink_metadata(&skill_md)
        && meta.file_type().is_symlink()
    {
        return Err("Symlink SKILL.md üzerine yazılamaz".to_string());
    }
    minus_core::write_atomic(&skill_md, content.as_bytes())
        .map_err(|e| format!("Beceri atomik kaydedilemedi: {e}"))?;
    Ok(())
}

pub fn delete_skill(skills_dir: &Path, name: &str) -> Result<bool, &'static str> {
    let clean = name.trim();
    if !is_valid_skill_name(clean) {
        return Err("Geçersiz beceri adı");
    }
    let dir = safe_resolve_under(skills_dir, clean)
        .filter(|d| d != skills_dir)
        .ok_or("Geçersiz beceri adı")?;
    let meta = match fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("Beceri dizini okunamadı"),
    };
    if meta.file_type().is_symlink() {
        fs::remove_dir(&dir)
            .or_else(|_| fs::remove_file(&dir))
            .map_err(|_| "Beceri bağlantısı silinemedi")?;
        return Ok(true);
    }
    if meta.is_dir() {
        fs::remove_dir_all(&dir).map_err(|_| "Beceri silinemedi")?;
        return Ok(true);
    }
    Ok(false)
}

/// `arac-index.db` içindeki `beceriler` ve `beceri_fts` tablolarını tek işlemde (atomik transaction) günceller.
pub fn upsert_skill_index(
    arac_index_db: &Path,
    name: &str,
    skill_md_path: &Path,
    content: &str,
) -> Result<(), String> {
    let ozet = extract_skill_description(content);
    let yol = skill_md_path.to_string_lossy().to_string();
    let ad = name.trim().to_string();
    let icerik = content.to_string();
    with_db_write(arac_index_db, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS beceriler(ad TEXT PRIMARY KEY, yol TEXT, ozet TEXT, icerik TEXT, ekler TEXT DEFAULT '');\
             CREATE VIRTUAL TABLE IF NOT EXISTS beceri_fts USING fts5(ad UNINDEXED, ozet, icerik);",
        )?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO beceriler (ad, yol, ozet, icerik, ekler) VALUES (?1, ?2, ?3, ?4, '[]') \
             ON CONFLICT(ad) DO UPDATE SET yol = excluded.yol, ozet = excluded.ozet, icerik = excluded.icerik",
            params![ad, yol, ozet, icerik],
        )?;
        tx.execute("DELETE FROM beceri_fts WHERE ad = ?1", params![ad])?;
        tx.execute(
            "INSERT INTO beceri_fts (ad, ozet, icerik) VALUES (?1, ?2, ?3)",
            params![ad, ozet, icerik],
        )?;
        tx.commit()?;
        Ok(())
    })
}

/// `arac-index.db` içindeki `beceriler` ve `beceri_fts` tablolarından beceri kaydını atomik olarak siler.
pub fn delete_skill_index(arac_index_db: &Path, name: &str) -> Result<(), String> {
    if !arac_index_db.exists() {
        return Ok(());
    }
    let ad = name.trim().to_string();
    with_db_write(arac_index_db, |conn| {
        let has_beceriler = crate::table_exists(conn, "beceriler");
        let has_fts = crate::table_exists(conn, "beceri_fts");
        if !has_beceriler && !has_fts {
            return Ok(());
        }
        let tx = conn.transaction()?;
        if has_beceriler {
            tx.execute("DELETE FROM beceriler WHERE ad = ?1", params![ad])?;
        }
        if has_fts {
            tx.execute("DELETE FROM beceri_fts WHERE ad = ?1", params![ad])?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// Maksimum not dosya boyutu (2 MB; `search_notes` bellek korumasıyla uyumlu).
pub const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;

fn is_valid_single_segment_note_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty()
        || t.contains('/')
        || t.contains('\\')
        || t.contains('\0')
        || t == "."
        || t == ".."
        || t.starts_with('.')
        || t.ends_with('.')
        || t.ends_with(' ')
    {
        return false;
    }
    if t.chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return false;
    }
    let stem = t.split('.').next().unwrap_or(t).to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn list_notes(notes_dir: &Path) -> Vec<Value> {
    let mut notes = Vec::new();
    if let Ok(entries) = fs::read_dir(notes_dir) {
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let low = name.to_ascii_lowercase();
            if name.starts_with('.') || !(low.ends_with(".md") || low.ends_with(".txt")) {
                continue;
            }
            let size = meta.len();
            notes.push(json!({ "name": name, "size": size }));
        }
    }
    notes.sort_by(|a, b| {
        let na = crate::normalize_tr_lower(a.get("name").and_then(|v| v.as_str()).unwrap_or(""));
        let nb = crate::normalize_tr_lower(b.get("name").and_then(|v| v.as_str()).unwrap_or(""));
        na.cmp(&nb)
    });
    notes
}

pub fn read_note(notes_dir: &Path, name: &str) -> Result<String, &'static str> {
    if !is_valid_single_segment_note_name(name) {
        return Err("Geçersiz not");
    }
    let trimmed = name.trim();
    let p = safe_resolve_under(notes_dir, trimmed).ok_or("Geçersiz not")?;
    if let Ok(meta) = fs::symlink_metadata(&p) {
        if meta.file_type().is_symlink() {
            return Err("Geçersiz not");
        }
        if meta.is_file() {
            if meta.len() > MAX_NOTE_BYTES as u64 {
                return Err("Not boyutu 2 MB sınırını aşıyor");
            }
            return fs::read_to_string(&p).map_err(|_| "Not okunamadı");
        }
    }
    let low_trimmed = trimmed.to_ascii_lowercase();
    if !low_trimmed.ends_with(".md") && !low_trimmed.ends_with(".txt") {
        for ext in [".md", ".txt"] {
            if let Some(alt) = safe_resolve_under(notes_dir, &format!("{trimmed}{ext}"))
                && let Ok(meta) = fs::symlink_metadata(&alt)
            {
                if meta.file_type().is_symlink() {
                    return Err("Geçersiz not");
                }
                if meta.is_file() {
                    if meta.len() > MAX_NOTE_BYTES as u64 {
                        return Err("Not boyutu 2 MB sınırını aşıyor");
                    }
                    return fs::read_to_string(&alt).map_err(|_| "Not okunamadı");
                }
            }
        }
    }
    Ok(String::new())
}

pub fn save_note(notes_dir: &Path, raw_name: &str, content: &str) -> Result<String, String> {
    let mut name = raw_name.trim().to_string();
    if name.is_empty() {
        return Err("Dosya adı gerekli".to_string());
    }
    if !is_valid_single_segment_note_name(&name) {
        return Err("Geçersiz dosya adı (alt klasör veya özel karakter içeremez)".to_string());
    }
    if content.len() > MAX_NOTE_BYTES {
        return Err(format!("Not içeriği {} MB sınırını aşıyor", MAX_NOTE_BYTES / (1024 * 1024)));
    }
    let low = name.to_ascii_lowercase();
    if !low.ends_with(".md") && !low.ends_with(".txt") {
        name.push_str(".md");
    }
    let p = safe_resolve_under(notes_dir, &name).ok_or_else(|| "Geçersiz dosya adı".to_string())?;
    if let Ok(meta) = fs::symlink_metadata(&p)
        && meta.file_type().is_symlink()
    {
        return Err("Symlink not üzerine yazılamaz".to_string());
    }
    fs::create_dir_all(notes_dir).map_err(|e| format!("Not klasörü oluşturulamadı: {e}"))?;
    minus_core::write_atomic(&p, content.as_bytes())
        .map_err(|e| format!("Not atomik kaydedilemedi: {e}"))?;
    Ok(name)
}

/// `notlar/` klasöründeki bir `.md`/`.txt` not dosyasını güvenli biçimde siler.
pub fn delete_note(notes_dir: &Path, raw_name: &str) -> Result<bool, &'static str> {
    if !is_valid_single_segment_note_name(raw_name) {
        return Err("Geçersiz not");
    }
    let trimmed = raw_name.trim();
    let p = safe_resolve_under(notes_dir, trimmed).ok_or("Geçersiz not")?;
    if let Ok(meta) = fs::symlink_metadata(&p) {
        if meta.file_type().is_symlink() {
            return Err("Geçersiz not");
        }
        if meta.is_file() {
            fs::remove_file(&p).map_err(|_| "Not silinemedi")?;
            return Ok(true);
        }
    }
    let low_trimmed = trimmed.to_ascii_lowercase();
    if !low_trimmed.ends_with(".md") && !low_trimmed.ends_with(".txt") {
        for ext in [".md", ".txt"] {
            if let Some(alt) = safe_resolve_under(notes_dir, &format!("{trimmed}{ext}"))
                && let Ok(meta) = fs::symlink_metadata(&alt)
            {
                if meta.file_type().is_symlink() {
                    return Err("Geçersiz not");
                }
                if meta.is_file() {
                    fs::remove_file(&alt).map_err(|_| "Not silinemedi")?;
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// `notlar/` klasöründeki `.md`/`.txt` dosyalarda Türkçe `İ/ı` duyarsız tam metin araması yapar.
pub fn search_notes(notes_dir: &Path, query: &str, limit: usize) -> Vec<Value> {
    if limit == 0 || !notes_dir.is_dir() {
        return Vec::new();
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut seen_tok = std::collections::HashSet::new();
    for w in crate::normalize_tr_lower(query.trim()).split(|c: char| !c.is_alphanumeric()) {
        if w.chars().count() >= 2 && seen_tok.insert(w.to_string()) {
            tokens.push(w.to_string());
        }
    }
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(f64, Value)> = Vec::new();
    if let Ok(entries) = fs::read_dir(notes_dir) {
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let low_name = name.to_ascii_lowercase();
            if !(low_name.ends_with(".md") || low_name.ends_with(".txt")) {
                continue;
            }
            // 2 MB üstü ham dosyaları belleğe yükleyip arama gecikmesi / OOM yaratma
            if meta.len() > MAX_NOTE_BYTES as u64 {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let norm_name = crate::normalize_tr_lower(&name);
            let norm_text = crate::normalize_tr_lower(&text);
            let mut score = 0.0f64;
            for t in &tokens {
                if norm_name.contains(t) {
                    score += 3.0;
                }
                if norm_text.contains(t) {
                    score += 2.0;
                }
            }
            if score <= 0.0 {
                continue;
            }
            let mut snippet = String::new();
            for line in text.lines() {
                let nl = crate::normalize_tr_lower(line);
                if tokens.iter().any(|t| nl.contains(t)) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        let (cut, _) = crate::truncate_chars(trimmed, 220);
                        snippet = cut;
                        break;
                    }
                }
            }
            if snippet.is_empty() {
                let (cut, _) = crate::truncate_chars(text.trim(), 220);
                snippet = cut;
            }
            hits.push((
                score,
                json!({
                    "name": name,
                    "score": score,
                    "snippet": snippet
                }),
            ));
        }
    }
    hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    hits.into_iter().take(limit).map(|(_, v)| v).collect()
}

pub struct GlobalSummary {
    pub content: String,
    pub updated_at: String,
}

pub fn load_global_summary(db_path: &Path) -> Option<GlobalSummary> {
    if !db_path.exists() {
        return None;
    }
    let conn = open_sqlite_ro(db_path).ok()?;
    if !table_exists(&conn, "global_summary") {
        return None;
    }
    let summary = conn
        .query_row("SELECT content, COALESCE(updated_at, '') FROM global_summary WHERE id = 1", [], |r| {
            Ok(GlobalSummary { content: r.get::<_, String>(0)?.trim().to_string(), updated_at: r.get(1)? })
        })
        .ok()?;
    (!summary.content.is_empty()).then_some(summary)
}

/// Büyük Özet'i yeniler; önceki sürüm `global_summary_history` tablosunda kalır.
pub fn save_global_summary(db_path: &Path, content: &str) -> Result<(), String> {
    with_db_write(db_path, |conn| {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS global_summary (id INTEGER PRIMARY KEY, content TEXT NOT NULL, updated_at TEXT);
             CREATE TABLE IF NOT EXISTS global_summary_history (id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL, updated_at TEXT);
             INSERT INTO global_summary_history (content, updated_at) SELECT content, updated_at FROM global_summary WHERE id = 1 AND content != '';
             DELETE FROM global_summary_history WHERE id NOT IN (SELECT id FROM global_summary_history ORDER BY id DESC LIMIT 20);",
        )?;
        tx.execute(
            "INSERT INTO global_summary (id, content, updated_at) VALUES (1, ?1, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET content = excluded.content, updated_at = excluded.updated_at",
            params![content.trim()],
        )?;
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use crate::test_support::*;
    use crate::*;

    #[test]
    fn turkish_dotted_i_matches_in_memory_search_and_auto_context() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_tr_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();
        add_memory(&db, "İstanbul ofisinde İşlem sunucusu çalışıyor", "not", "İçerik", 0.9).unwrap();

        assert_eq!(list_memories(&db, "istanbul", "", 10).len(), 1);
        assert_eq!(list_memories(&db, "İSTANBUL", "", 10).len(), 1);
        assert_eq!(list_memories(&db, "içerik", "", 10).len(), 1);
        let ctx = find(&db, "istanbul islem durumu", "", 3);
        assert_eq!(ctx.len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn add_memory_deduplicates_and_auto_context_ignores_stopwords() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_dedup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        let id1 = add_memory(&db, "Vulkan motoru aktif", "tech", "gpu", 0.5).unwrap();
        let id2 = add_memory(&db, "vulkan motoru aktif", "tech", "render", 0.9).unwrap();
        assert_eq!(id1, id2);
        let rows = list_memories(&db, "", "", 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["importance"], json!(0.9));
        assert!(rows[0]["keywords"].as_str().unwrap().contains("gpu"));
        assert!(rows[0]["keywords"].as_str().unwrap().contains("render"));

        add_memory(&db, "Sadece alakasız bir not daha var", "genel", "", 0.8).unwrap();
        let ctx = find(&db, "bu bir vulkan için nasıl nedir", "", 2);
        assert_eq!(ctx.len(), 1);
        assert!(ctx[0]["content"].as_str().unwrap().contains("Vulkan"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bitemporal_graph_supersedes_and_prompt_context_surfaces_active_edges() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_graph_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        let (e1, sup1) = upsert_memory_edge(&db, "Kullanıcı", "şehir", "İstanbul", 0.9).unwrap();
        assert_eq!(sup1, 0);
        let (e1_dup, sup_dup) = upsert_memory_edge(&db, "kullanıcı", "şehir", "istanbul", 0.9).unwrap();
        assert_eq!(e1, e1_dup);
        assert_eq!(sup_dup, 0);

        let (_e2, sup2) = upsert_memory_edge(&db, "Kullanıcı", "şehir", "Ankara", 0.95).unwrap();
        assert_eq!(sup2, 1);

        let active = query_memory_edges(&db, "kullanıcı şehir", false, 5);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0]["object"], json!("Ankara"));

        let all = query_memory_edges(&db, "kullanıcı şehir", true, 5);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|x| x["status"] == json!("superseded") && x["valid_until"].is_string()));

        let ctx = build_prompt_context(&db, "kullanıcı şehir bilgisi nedir?", "", None).0;
        assert!(ctx.contains("[MINUS BİLGİ GRAFI — AKTİF İLİŞKİLER]"));
        assert!(ctx.contains("Ankara"));
        assert!(!ctx.contains("İstanbul"));

        let old_id = add_memory(&db, "Varsayılan motor CPU", "cfg", "engine", 0.6).unwrap();
        let new_id = supersede_memory(&db, old_id, "Varsayılan motor RTX 4080 CUDA", None, Some(0.95)).unwrap();
        assert_ne!(old_id, new_id);
        let active_mem = list_memories(&db, "", "", 10);
        assert_eq!(active_mem.len(), 1);
        assert!(active_mem[0]["content"].as_str().unwrap().contains("CUDA"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn p13_notes_skills_turkish_sort_and_invalid_utf8_read_error() {
        let tmp = std::env::temp_dir().join(format!("minus_p13_ns_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let ndir = tmp.join("notlar");
        fs::create_dir_all(&ndir).unwrap();

        fs::write(ndir.join("İzmir.md"), "ege").unwrap();
        fs::write(ndir.join("ankara.md"), "baskent").unwrap();
        fs::write(ndir.join("bozuk.md"), [0xFFu8, 0xFE, 0x00, 0x80]).unwrap();

        let listed = list_notes(&ndir);
        let names: Vec<&str> = listed.iter().filter_map(|v| v["name"].as_str()).collect();
        assert_eq!(names, vec!["ankara.md", "bozuk.md", "İzmir.md"], "Türkçe normalize_tr_lower sıralaması korunmalı");

        // Geçersiz UTF-8 notu sessizce Ok("") yerine Err dönmeli
        let err = read_note(&ndir, "bozuk.md").expect_err("Bozuk UTF-8 notu Err dönmeli");
        assert_eq!(err, "Not okunamadı");
        assert_eq!(read_note(&ndir, "ankara.md").unwrap(), "baskent");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn two_hop_graph_embedding_migration_and_delete_edge() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_2hop_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        let (e1, _) = upsert_memory_edge(&db, "Proje", "motor", "llama.cpp", 0.9).unwrap();
        let (_e2, _) = upsert_memory_edge(&db, "llama.cpp", "port", "18081", 0.9).unwrap();
        let chain = query_memory_edges(&db, "Proje", false, 5);
        assert_eq!(chain.len(), 2, "expected both hop-1 and hop-2 edges");
        assert!(chain.iter().any(|x| x["predicate"] == json!("motor") && x["hop"] == json!(1)));
        assert!(chain.iter().any(|x| x["predicate"] == json!("port") && x["hop"] == json!(2)));

        let removed = delete_memory_edge(&db, e1).unwrap();
        assert_eq!(removed, 1);

        let mid = add_memory(&db, "Kullanıcı koyu tema tercih ediyor", "tercih", "arayuz", 0.8).unwrap();
        set_memory_vector(&db, mid, &vector(&[1.0, 0.0, 0.0, 0.0])).unwrap();
        let hyb = build_prompt_context(&db, "ekran renk görünümü nasıl olsun?", "", Some(&vector(&[0.98, 0.02, 0.0, 0.0]))).0;
        assert!(hyb.contains("koyu tema"), "vector similarity should surface memory even with zero lexical overlap");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn list_memories_filters_category_and_search_before_limit() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_lim_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let db = tmp.join("minus-memory.db");
        with_db_write(&db, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();

        for i in 0..15 {
            add_memory(&db, &format!("Yüksek öncelikli genel kayıt {i}"), "genel", "other", 0.99).unwrap();
        }
        add_memory(&db, "Hedef Rust derleyici ayarı", "kod", "cargo", 0.30).unwrap();

        let by_cat = list_memories(&db, "", "kod", 5);
        assert_eq!(by_cat.len(), 1);
        let by_search = list_memories(&db, "derleyici", "", 5);
        assert_eq!(by_search.len(), 1);
        assert!(by_search[0]["content"].as_str().unwrap().contains("Rust"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skill_guard_blocks_root_deletion_and_clean_old_images_handles_mimetype() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_guard_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let skills = tmp.join("beceriler");
        fs::create_dir_all(skills.join("ornek")).unwrap();
        fs::write(skills.join("ornek").join("SKILL.md"), "# Örnek").unwrap();

        assert!(delete_skill(&skills, "").is_err());
        assert!(delete_skill(&skills, ".").is_err());
        assert!(delete_skill(&skills, "..").is_err());
        assert!(save_skill(&skills, ".", "bad").is_err());
        assert!(skills.join("ornek").join("SKILL.md").exists(), "kök skills_dir korunmalı");

        let sdb = tmp.join("web-session.db");
        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, message_json TEXT);
                 INSERT INTO sessions (id, created_at) VALUES ('s1', '2020-01-01 00:00:00');",
            )?;
            let msg = json!({
                "role": "user",
                "multi_content": [
                    { "type": "document", "document": { "mimeType": "image/png", "data": "AAAA" } },
                    { "type": "text", "text": "ekran" }
                ]
            });
            conn.execute(
                "INSERT INTO session_items (session_id, message_json) VALUES ('s1', ?1)",
                params![serde_json::to_string_pretty(&msg).unwrap()],
            )?;
            Ok(())
        })
        .unwrap();

        let res = clean_old_images(&sdb, 1.0, Some("s1"));
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["images_removed"], json!(1));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backup_memory_db_rotates_and_retention_cleans_only_summarized_sessions() {
        let tmp = std::env::temp_dir().join(format!("minus_mem_ret_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let mdb = tmp.join("minus-memory.db");
        with_db_write(&mdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE memory_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    memory_type TEXT, category TEXT, content TEXT,
                    normalized_content TEXT, keywords TEXT,
                    importance REAL, confidence REAL, status TEXT,
                    valid_from TEXT, created_at TEXT, updated_at TEXT
                );",
            )
        })
        .unwrap();
        add_memory(&mdb, "Yedek testi kaydı", "test", "backup", 0.9).unwrap();

        let bdir = tmp.join("yedekler");
        fs::create_dir_all(&bdir).unwrap();
        for d in ["20200101", "20200102", "20200103", "20200104", "20200105"] {
            fs::create_dir_all(bdir.join(format!("minus-memory-{d}"))).unwrap();
        }
        let snap_path = backup_memory_db(&mdb, &bdir).expect("VACUUM INTO yedeği alınamadı");
        assert!(Path::new(&snap_path).is_file());
        let kept = fs::read_dir(&bdir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("minus-memory-"))
            .count();
        assert_eq!(kept, MAX_BACKUPS, "MAX_BACKUPS rotasyonu 4 yedek tutmalı");

        let sdb = tmp.join("web-session.db");
        with_db_write(&sdb, |conn| {
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, created_at TEXT);
                 CREATE TABLE session_items (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, item_type TEXT, summary_text TEXT, message_json TEXT);
                 INSERT INTO sessions (id, title, created_at) VALUES ('old_sum', 'Özetli Eski', '2020-01-01 00:00:00');
                 INSERT INTO sessions (id, title, created_at) VALUES ('old_nosum', 'Özetsiz Eski', '2020-01-01 00:00:00');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('old_sum', 'summary', 'Tamamlanan özet', '{}');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('old_sum', 'message', NULL, '{\"role\":\"user\"}');
                 INSERT INTO session_items (session_id, item_type, summary_text, message_json) VALUES ('old_nosum', 'message', NULL, '{\"role\":\"user\"}');",
            )
        })
        .unwrap();

        let dry = retention_clean_sessions(&sdb, &bdir, 30, true);
        assert_eq!(dry["sessions"], json!(1), "yalnızca özetli eski oturum seçilmeli");
        assert_eq!(dry["deleted_items"], json!(0));

        let real = retention_clean_sessions(&sdb, &bdir, 30, false);
        assert_eq!(real["ok"], json!(true));
        assert_eq!(real["sessions"], json!(1));
        assert_eq!(real["deleted_items"], json!(2));

        let remaining_nosum: i64 = open_sqlite_ro(&sdb)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM session_items WHERE session_id = 'old_nosum'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining_nosum, 1, "özetsiz oturuma asla dokunulmamalı");
        assert!(Path::new(&snap_path).is_file(), "hafıza yedeği korunmalı");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn p1_notes_skills_windows_reserved_case_insensitive_md_and_forbidden_chars() {
        let dir = std::env::temp_dir().join(format!("minus_notes_p1_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        for bad in ["CON", "con.md", "PRN", "AUX", "NUL", "COM1", "LPT9.txt", "a<b", "a>b", "a:b", "a\"b", "a|b", "a?b", "a*b", "trail."] {
            assert!(save_note(&dir, bad, "x").is_err(), "Yasaklı not adı reddedilmeli: {bad}");
        }

        // Case-insensitive .MD uzantısı çift .MD.md olmamalı
        let saved = save_note(&dir, "Notum.MD", "Büyük harf uzantı testi").unwrap();
        assert_eq!(saved, "Notum.MD");
        assert!(dir.join("Notum.MD").is_file());
        assert!(!dir.join("Notum.MD.md").exists());
        assert_eq!(read_note(&dir, "Notum.MD").unwrap(), "Büyük harf uzantı testi");
        assert!(delete_note(&dir, "Notum.MD").unwrap());

        let _ = fs::remove_dir_all(&dir);
    }
}
