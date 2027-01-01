//! Çift zamanlı bilgi grafı. Her ilişki iki ayrı zamanı taşır: gerçekte ne zaman geçerliydi (`valid_from`,
//! `valid_until`) ve biz bunu ne zaman öğrendik (`created_at`), ne zaman geçersiz saydık (`expired_at`).
//! Eski bilgi silinmez; "o gün ne doğruydu" ve "o gün ne biliyorduk" soruları ayrı ayrı yanıtlanır.

use crate::{
    normalize_workspace_key, open_sqlite_ro,
    search::{fold, words, Relevance, STOPWORDS},
    table_exists, with_db_write,
};
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension, Row, TransactionBehavior};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};

pub const MAX_EDGE_SUBJECT_CHARS: usize = 200;
pub const MAX_EDGE_PREDICATE_CHARS: usize = 120;
pub const MAX_EDGE_OBJECT_CHARS: usize = 400;

const TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%fZ";
/// Şemanın güncel olduğunun işareti; geçişin son adımında aynı işlem içinde kurulur.
const INDEX_TABLE: &str = "memory_edges_fts";
/// Arama çok sayıda dağınık sayfa okur; dosyayı belleğe eşlemek sistem çağrılarını kaldırır.
const MAP_FILE: &str = "PRAGMA mmap_size = 268435456;";

/// Yeni ilişki. Zamanlar boşsa bilgi şu andan başlayarak geçerlidir.
#[derive(Clone, Copy, Debug)]
pub struct EdgeInput<'a> {
    pub subject: &'a str,
    pub predicate: &'a str,
    pub object: &'a str,
    pub confidence: f64,
    pub workspace: &'a str,
    pub valid_from: Option<&'a str>,
    pub valid_until: Option<&'a str>,
}

#[derive(Clone, Copy, Debug)]
pub struct EdgeQuery<'a> {
    pub text: &'a str,
    pub workspace: &'a str,
    /// Geçersiz kalan ilişkiler de gelsin.
    pub history: bool,
    /// Bu anda geçerli olanlar.
    pub as_of: Option<&'a str>,
    /// O gün bildiğimiz hâliyle.
    pub known_at: Option<&'a str>,
    pub limit: usize,
    pub relevance: Relevance,
}

// ---- Şema ----

fn prepare(conn: &mut Connection) -> rusqlite::Result<()> {
    if table_exists(conn, INDEX_TABLE) {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !table_exists(&tx, INDEX_TABLE) {
        migrate(&tx)?;
    }
    tx.commit()
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_edges (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            subject TEXT NOT NULL,
            predicate TEXT NOT NULL,
            object TEXT NOT NULL,
            norm_subject TEXT NOT NULL,
            norm_predicate TEXT NOT NULL,
            norm_object TEXT NOT NULL,
            confidence REAL NOT NULL DEFAULT 0.85,
            status TEXT NOT NULL DEFAULT 'active',
            valid_from TEXT NOT NULL,
            valid_until TEXT,
            workspace TEXT NOT NULL DEFAULT '',
            recorded_at TEXT NOT NULL DEFAULT ''
        );",
    )?;
    let columns: HashSet<String> = conn.prepare("PRAGMA table_info(memory_edges)")?.query_map([], |r| r.get(1))?.collect::<Result<_, _>>()?;
    for (name, definition) in [
        ("workspace", "TEXT NOT NULL DEFAULT ''"),
        ("recorded_at", "TEXT NOT NULL DEFAULT ''"),
        ("created_at", "TEXT NOT NULL DEFAULT ''"),
        ("expired_at", "TEXT"),
    ] {
        if !columns.contains(name) {
            conn.execute_batch(&format!("ALTER TABLE memory_edges ADD COLUMN {name} {definition};"))?;
        }
    }
    // Eski sürümde geçerlilik başlangıcı hep kayıt anı, bitişi de geçersiz sayıldığı andı.
    conn.execute(
        "UPDATE memory_edges SET
            valid_from = COALESCE(strftime(?1, valid_from), valid_from),
            valid_until = COALESCE(strftime(?1, valid_until), valid_until),
            created_at = CASE WHEN created_at = '' THEN COALESCE(strftime(?1, valid_from), valid_from) ELSE created_at END,
            expired_at = CASE WHEN status = 'active' THEN expired_at ELSE COALESCE(expired_at, strftime(?1, valid_until), valid_until) END",
        [TIME_FORMAT],
    )?;
    let rows: Vec<(i64, String, String, String, String)> = conn
        .prepare("SELECT id, subject, predicate, object, workspace FROM memory_edges")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<_, _>>()?;
    let mut update = conn.prepare("UPDATE memory_edges SET norm_subject = ?1, norm_predicate = ?2, norm_object = ?3, workspace = ?4 WHERE id = ?5")?;
    for (id, subject, predicate, object, workspace) in rows {
        update.execute(params![entity_key(&subject), relation_key(&predicate), entity_key(&object), normalize_workspace_key(&workspace), id])?;
    }
    // Anahtarlar birleşince aynı ilişki iki kez açık kalabilir: en eskisi kalır, ötekiler geçmişe geçer.
    conn.execute_batch(
        "UPDATE memory_edges AS e SET confidence = MAX(e.confidence, COALESCE((SELECT MAX(d.confidence) FROM memory_edges d
            WHERE d.status = 'active' AND d.workspace = e.workspace AND d.norm_subject = e.norm_subject
              AND d.norm_predicate = e.norm_predicate AND d.norm_object = e.norm_object), 0)) WHERE e.status = 'active';
         UPDATE memory_edges SET status = 'superseded', valid_until = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), expired_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
          WHERE status = 'active' AND id NOT IN (
            SELECT MIN(id) FROM memory_edges WHERE status = 'active' GROUP BY workspace, norm_subject, norm_predicate, norm_object);
         DROP INDEX IF EXISTS idx_memory_edges_so;
         DROP INDEX IF EXISTS idx_memory_edges_status_id;
         CREATE INDEX IF NOT EXISTS idx_memory_edges_sp ON memory_edges(norm_subject, norm_predicate, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_pred ON memory_edges(norm_predicate, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_ws_status ON memory_edges(workspace, status);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_status_conf_id ON memory_edges(status, confidence DESC, id DESC);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_subject_conf ON memory_edges(norm_subject, confidence DESC);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_object_conf ON memory_edges(norm_object, confidence DESC);
         CREATE INDEX IF NOT EXISTS idx_memory_edges_predicate_conf ON memory_edges(norm_predicate, confidence DESC);
         CREATE VIRTUAL TABLE memory_edges_fts USING fts5(norm_subject, norm_predicate, norm_object,
            content='memory_edges', content_rowid='id', tokenize='unicode61');
         INSERT INTO memory_edges_fts(memory_edges_fts) VALUES('rebuild');
         CREATE TRIGGER memory_edges_fts_insert AFTER INSERT ON memory_edges BEGIN
            INSERT INTO memory_edges_fts(rowid, norm_subject, norm_predicate, norm_object)
            VALUES (new.id, new.norm_subject, new.norm_predicate, new.norm_object);
         END;
         CREATE TRIGGER memory_edges_fts_delete AFTER DELETE ON memory_edges BEGIN
            INSERT INTO memory_edges_fts(memory_edges_fts, rowid, norm_subject, norm_predicate, norm_object)
            VALUES ('delete', old.id, old.norm_subject, old.norm_predicate, old.norm_object);
         END;
         CREATE TRIGGER memory_edges_fts_update AFTER UPDATE OF norm_subject, norm_predicate, norm_object ON memory_edges BEGIN
            INSERT INTO memory_edges_fts(memory_edges_fts, rowid, norm_subject, norm_predicate, norm_object)
            VALUES ('delete', old.id, old.norm_subject, old.norm_predicate, old.norm_object);
            INSERT INTO memory_edges_fts(rowid, norm_subject, norm_predicate, norm_object)
            VALUES (new.id, new.norm_subject, new.norm_predicate, new.norm_object);
         END;",
    )
}

/// Okumak için açar; eski şema varsa önce taşır. Dosya ya da tablo yoksa `None`.
fn open(db_path: &Path) -> Result<Option<Connection>, String> {
    if !db_path.exists() {
        return Ok(None);
    }
    let conn = open_sqlite_ro(db_path).map_err(|e| e.to_string())?;
    // `table_exists` hatayı da "yok" sayar; bozuk dosya boş graf gibi görünmesin.
    let has_table = |name: &str| {
        conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(()))
            .optional()
            .map(|found| found.is_some())
            .map_err(|e| e.to_string())
    };
    if has_table(INDEX_TABLE)? {
        conn.execute_batch(MAP_FILE).map_err(|e| e.to_string())?;
        return Ok(Some(conn));
    }
    if !has_table("memory_edges")? {
        return Ok(None);
    }
    drop(conn);
    with_db_write(db_path, prepare)?;
    let conn = open_sqlite_ro(db_path).map_err(|e| e.to_string())?;
    conn.execute_batch(MAP_FILE).map_err(|e| e.to_string())?;
    Ok(Some(conn))
}

// ---- Anahtarlar ----

fn clean_field(raw: &str, max_chars: usize) -> String {
    let spaced: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    match joined.char_indices().nth(max_chars) {
        Some((end, _)) => joined[..end].trim_end().to_string(),
        None => joined,
    }
}

/// Varlığın kimliği: büyük küçük harf ve Türkçe aksan ayırmaz; noktalama kalır ("C" ile "C++" ayrıdır).
fn entity_key(name: &str) -> String {
    fold(name).chars().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect()
}

/// İlişkinin kimliği: "port_numarası", "Port numarası" ve "port-numarasi" aynıdır.
fn relation_key(name: &str) -> String {
    let key = words(name).join(" ");
    if key.is_empty() { entity_key(name) } else { key }
}

/// Aynı anda birden çok nesne alabilen ilişkiler: yeni nesne eskisini geçersiz kılmaz.
/// Listede olmayan ilişki tek değerlidir ("şehir", "port", "sürüm", "durum").
fn holds_many(relation: &str) -> bool {
    const PHRASES: &[&str] = &[
        "tercih eder", "takip eder", "ilgi alani", "bagli oldugu", "friend of", "depends on", "works with", "member of", "part of",
        "integrates with", "interested in", "related to", "iliskili",
    ];
    const LAST_WORDS: &[&str] = &[
        "kullanir", "kullaniyor", "kullanmaz", "kullanmiyor", "sever", "seviyor", "sevmez", "sevmiyor", "begenir", "begenmez", "bilir",
        "biliyor", "konusur", "konusuyor", "icerir", "iceriyor", "barindirir", "destekler", "destekliyor", "desteklemez", "gerektirir",
        "ister", "istiyor", "istemez", "istemiyor", "oynar", "oynuyor", "dinler", "izler", "okur", "okuyor", "ogreniyor", "calistirir",
        "uretir", "sahip", "sahiptir", "var", "bagimli", "baglanir", "arkadas", "arkadasi", "kardes", "kardesi", "cocugu", "oglu", "kizi",
        "uye", "uyesi", "hobi", "hobisi", "yetenek", "yetenegi", "etiket", "ozellik", "ozelligi", "bagimlilik", "eklenti", "eklentisi",
        "uses", "using", "likes", "loves", "dislikes", "hates", "knows", "speaks", "has", "have", "owns", "contains", "includes",
        "supports", "requires", "needs", "wants", "prefers", "avoids", "friend", "sibling", "child", "tag", "hobby", "skill", "interest",
        "feature", "member", "plays", "reads", "watches", "follows", "learned", "learning", "calls", "imports", "exports", "created",
        "built", "developed",
    ];
    let last = relation.rsplit(' ').next().unwrap_or(relation);
    let plural = last.chars().count() > 5 && ["lar", "ler", "lari", "leri"].iter().any(|e| last.ends_with(e));
    plural || LAST_WORDS.contains(&last) || PHRASES.iter().any(|p| relation == *p || relation.ends_with(&format!(" {p}")))
}

// ---- Yazma ----

fn parse_time(conn: &Connection, raw: Option<&str>) -> rusqlite::Result<Option<Result<String, String>>> {
    let Some(raw) = raw.map(str::trim).filter(|t| !t.is_empty()) else { return Ok(None) };
    // SQLite "now", tek sayı ve yalın saat gibi biçimleri de kabul eder; burada yalnızca tarih geçerlidir.
    let looks_like_date = raw.len() >= 10 && raw.is_ascii() && raw.as_bytes()[4] == b'-' && raw.as_bytes()[7] == b'-';
    let parsed: Option<String> = if looks_like_date { conn.query_row("SELECT strftime(?1, ?2)", [TIME_FORMAT, raw], |r| r.get(0))? } else { None };
    Ok(Some(parsed.ok_or_else(|| format!("Geçersiz tarih: {raw} (YYYY-AA-GG ya da ISO 8601 beklenir)"))))
}

fn time_or_error(conn: &Connection, raw: Option<&str>) -> Result<Option<String>, String> {
    parse_time(conn, raw).map_err(|e| e.to_string())?.transpose()
}

fn now(conn: &Connection) -> rusqlite::Result<String> {
    conn.query_row("SELECT strftime(?1, 'now')", [TIME_FORMAT], |r| r.get(0))
}

struct Known {
    id: i64,
    object: String,
    valid_from: String,
    valid_until: Option<String>,
    created_at: String,
}

impl Known {
    fn covers(&self, moment: &str) -> bool {
        self.valid_from.as_str() <= moment && self.valid_until.as_deref().is_none_or(|end| end > moment)
    }
}

/// İlişkiyi zaman çizgisine yerleştirir; `(kimlik, geçersiz kalan ilişki sayısı)` döner.
/// - Aynı bilgi zaten geçerliyse yeni satır açılmaz; bitiş tarihi verildiyse o yazılır.
/// - Tek değerli ilişkide yeni nesne, o andan başlayarak eskisinin yerini alır; eski satır geçmişte kalır.
/// - Geçmiş tarihli bilgi, kendinden sonra başlayan bilgiyi geçersiz kılmaz; araya girer.
pub fn record_memory_edge(db_path: &Path, edge: &EdgeInput<'_>) -> Result<(i64, usize), String> {
    let subject = clean_field(edge.subject, MAX_EDGE_SUBJECT_CHARS);
    let predicate = clean_field(edge.predicate, MAX_EDGE_PREDICATE_CHARS);
    let object = clean_field(edge.object, MAX_EDGE_OBJECT_CHARS);
    if subject.is_empty() || predicate.is_empty() || object.is_empty() {
        return Err("subject, predicate ve object boş olamaz".into());
    }
    let (subject_key, relation, object_key) = (entity_key(&subject), relation_key(&predicate), entity_key(&object));
    let workspace = normalize_workspace_key(edge.workspace);
    let confidence = if edge.confidence.is_finite() { edge.confidence.clamp(0.0, 1.0) } else { 0.85 };
    let many = holds_many(&relation);
    with_db_write(db_path, |conn| {
        prepare(conn)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now(&tx)?;
        let from = match parse_time(&tx, edge.valid_from)? {
            Some(Err(reason)) => return Ok(Err(reason)),
            given => given.and_then(Result::ok),
        };
        let until = match parse_time(&tx, edge.valid_until)? {
            Some(Err(reason)) => return Ok(Err(reason)),
            given => given.and_then(Result::ok),
        };
        let timeline: Vec<Known> = tx
            .prepare_cached(
                "SELECT id, norm_object, valid_from, valid_until, created_at FROM memory_edges
                 WHERE norm_subject = ?1 AND norm_predicate = ?2 AND workspace = ?3 AND (?4 = '' OR norm_object = ?4)
                 ORDER BY valid_from, id",
            )?
            .query_map(params![subject_key, relation, workspace, if many { object_key.as_str() } else { "" }], |r| {
                Ok(Known { id: r.get(0)?, object: r.get(1)?, valid_from: r.get(2)?, valid_until: r.get(3)?, created_at: r.get(4)? })
            })?
            .collect::<Result<_, _>>()?;
        // Bilgisayarın saati geri alındıysa yeni bilgi yine de eskisinden sonra gelir.
        let from = from.unwrap_or_else(|| {
            timeline.iter().filter(|k| k.valid_from <= k.created_at).map(|k| &k.valid_from).chain([&now]).max().unwrap_or(&now).clone()
        });
        if until.as_deref().is_some_and(|end| end < from.as_str()) && edge.valid_from.is_some() {
            return Ok(Err("Bitiş tarihi başlangıçtan önce olamaz".into()));
        }
        if let Some(same) = timeline.iter().rev().find(|k| k.object == object_key && k.covers(&from)) {
            tx.execute("UPDATE memory_edges SET confidence = MAX(confidence, ?1), recorded_at = ?2 WHERE id = ?3", params![confidence, now, same.id])?;
            let mut closed = 0;
            if let Some(end) = &until {
                if *end < same.valid_from {
                    return Ok(Err("Bitiş tarihi, bilginin başladığı tarihten önce olamaz".into()));
                }
                let over = *end <= now;
                closed = usize::from(over);
                tx.execute(
                    "UPDATE memory_edges SET valid_until = ?1, expired_at = ?2, status = CASE WHEN ?3 THEN 'superseded' ELSE status END WHERE id = ?4",
                    params![end, now, over, same.id],
                )?;
            }
            tx.commit()?;
            return Ok(Ok((same.id, closed)));
        }
        if until.as_deref().is_some_and(|end| end < from.as_str()) {
            return Ok(Err("Bitiş tarihi başlangıçtan önce olamaz".into()));
        }
        let mut replaced = 0;
        for known in timeline.iter().filter(|k| k.object != object_key && k.covers(&from)) {
            replaced += tx.execute(
                "UPDATE memory_edges SET valid_until = ?1, expired_at = ?2, status = 'superseded' WHERE id = ?3",
                params![from, now, known.id],
            )?;
        }
        let next = timeline.iter().find(|k| k.valid_from.as_str() > from.as_str()).map(|k| k.valid_from.clone());
        let until = match (until, next) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let status = if until.as_deref().is_some_and(|end| end <= now.as_str()) { "superseded" } else { "active" };
        tx.execute(
            "INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status,
                valid_from, valid_until, workspace, recorded_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
            params![subject, predicate, object, subject_key, relation, object_key, confidence, status, from, until, workspace, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Ok((id, replaced)))
    })?
}

/// Şu andan başlayarak geçerli olan genel ilişki.
pub fn upsert_memory_edge(db_path: &Path, subject: &str, predicate: &str, object: &str, confidence: f64) -> Result<(i64, usize), String> {
    record_memory_edge(db_path, &EdgeInput { subject, predicate, object, confidence, workspace: "", valid_from: None, valid_until: None })
}

/// İlişkiyi kalıcı siler; yalnızca kullanıcının açık isteğiyle çağrılır.
pub fn delete_memory_edge(db_path: &Path, id: i64) -> Result<usize, String> {
    if id <= 0 || !db_path.exists() {
        return Ok(0);
    }
    with_db_write(db_path, |conn| {
        if !table_exists(conn, "memory_edges") {
            return Ok(0);
        }
        prepare(conn)?;
        conn.execute("DELETE FROM memory_edges WHERE id = ?1", [id])
    })
}

/// `(geçerli, geçmişte kalan)` ilişki sayısı.
pub fn memory_edge_stats(db_path: &Path) -> (i64, i64) {
    let count = || -> Result<(i64, i64), String> {
        let Some(conn) = open(db_path)? else { return Ok((0, 0)) };
        conn.query_row(
            "SELECT COALESCE(SUM(status = 'active'), 0), COALESCE(SUM(status != 'active'), 0) FROM memory_edges",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())
    };
    count().unwrap_or_else(|e| {
        eprintln!("[minus-memory-graph] sayılar okunamadı: {e}");
        (0, 0)
    })
}

// ---- Kelime eşleme ----

/// Sondan eklemeli dilde kelimenin kökünden sonra gelebilecek ekler (aksansız). Zincir, bunların art arda gelmesidir.
const SUFFIXES: &[&str] = &[
    "a", "e", "i", "u", "n", "m", "ya", "ye", "yi", "yu", "na", "ne", "ni", "nu", "da", "de", "ta", "te", "dan", "den", "tan", "ten", "in",
    "un", "nin", "nun", "im", "um", "si", "su", "lar", "ler", "li", "lu", "siz", "suz", "lik", "luk", "ci", "cu", "ca", "ce", "la", "le",
    "yla", "yle", "ki", "miz", "muz", "niz", "nuz", "dir", "dur", "tir", "tur", "s", "es", "ing", "ed",
];
/// Fiil ekleri uzun köklerden sonra aranır; üç harfli köklerde ("sev-") rastlantı az olsun diye yalnızca belirgin olanlar.
const SHORT_VERB_SUFFIXES: &[&str] = &["er", "iyor", "uyor", "mek", "mak", "mez", "maz", "miyor", "muyor"];
const VERB_SUFFIXES: &[&str] = &[
    "ir", "ur", "ar", "er", "yor", "iyor", "uyor", "di", "du", "ti", "tu", "mis", "mus", "mak", "mek", "ma", "me", "maz", "mez", "miyor",
    "muyor", "digi", "dugu", "tigi", "tugu", "ecek", "acak", "an", "en", "yan", "yen",
];

fn is_suffix_chain(tail: &str, stem_length: usize) -> bool {
    if tail.is_empty() {
        return true;
    }
    if tail.len() > 14 || !tail.is_ascii() {
        return false;
    }
    let mut reachable = [false; 15];
    reachable[0] = true;
    for start in 0..tail.len() {
        if !reachable[start] {
            continue;
        }
        let verbs: &[&str] = if stem_length >= 4 { VERB_SUFFIXES } else { SHORT_VERB_SUFFIXES };
        for suffix in SUFFIXES.iter().chain(verbs) {
            if tail[start..].starts_with(suffix) {
                reachable[start + suffix.len()] = true;
            }
        }
    }
    reachable[tail.len()]
}

/// Ünsüz yumuşaması ("kitap" → "kitab-") ve ünlü düşmesi ("şehir" → "şehr-") sonrası kök biçimleri.
fn stem_variants(stem: &str) -> Vec<String> {
    let mut variants = Vec::new();
    let mut letters: Vec<char> = stem.chars().collect();
    let Some(&last) = letters.last() else { return variants };
    if let Some(soft) = match last {
        'k' => Some('g'),
        'p' => Some('b'),
        't' => Some('d'),
        _ => None,
    } {
        let end = letters.len() - 1;
        letters[end] = soft;
        variants.push(letters.iter().collect());
        letters[end] = last;
    }
    let length = letters.len();
    if length >= 5 && matches!(letters[length - 2], 'i' | 'u') && !is_vowel(last) && !is_vowel(letters[length - 3]) {
        letters.remove(length - 2);
        variants.push(letters.into_iter().collect());
    }
    variants
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// `long`, `stem` kelimesinin ekli hâli mi?
fn is_inflection(stem: &str, long: &str) -> bool {
    let length = stem.chars().count();
    if length < 3 {
        return false;
    }
    if long.strip_prefix(stem).is_some_and(|tail| is_suffix_chain(tail, length)) {
        return true;
    }
    stem_variants(stem).iter().any(|v| long.strip_prefix(v.as_str()).is_some_and(|tail| tail.starts_with(is_vowel) && is_suffix_chain(tail, length)))
}

/// Kelimenin ek atılmış olası kökleri, kısadan uzuna; kelimenin kendisi dahil.
fn possible_stems(word: &str) -> Vec<String> {
    let mut stems = Vec::new();
    if !word.chars().any(|c| c.is_ascii_digit()) {
        for (length, (cut, _)) in word.char_indices().enumerate().skip(3) {
            if !is_suffix_chain(&word[cut..], length) {
                continue;
            }
            let stem = &word[..cut];
            stems.push(stem.to_string());
            let hard = match stem.chars().next_back() {
                Some('g') => Some('k'),
                Some('b') => Some('p'),
                Some('d') => Some('t'),
                _ => None,
            };
            let vowel_follows = word[cut..].starts_with(is_vowel);
            if let Some(hard) = hard.filter(|_| vowel_follows) {
                stems.push(format!("{}{hard}", &stem[..stem.len() - 1]));
            }
            let ends: Vec<char> = stem.chars().rev().take(2).collect();
            if vowel_follows && length >= 4 && ends.iter().all(|c| !is_vowel(*c)) {
                let (head, tail) = stem.split_at(stem.len() - ends[0].len_utf8());
                stems.extend(["i", "u"].map(|v| format!("{head}{v}{tail}")));
            }
        }
    }
    stems.push(word.to_string());
    stems
}

struct Token {
    word: String,
    stems: Vec<String>,
}

impl Token {
    fn new(word: String) -> Self {
        Self { stems: possible_stems(&word), word }
    }

    /// Tam aynı 1, ekli hâli 0.9, yarım yazılmış kelime 0.5.
    fn matches(&self, other: &str) -> f64 {
        if self.word == other {
            1.0
        } else if !self.word.chars().take(2).eq(other.chars().take(2)) {
            // Ekler sondadır; başı tutmayan kelime hiçbir biçimde eşleşmez.
            0.0
        } else if self.stems.iter().any(|s| s == other || is_inflection(s, other)) {
            0.9
        } else if self.word.chars().count() >= 3 && other.starts_with(&self.word) {
            0.5
        } else {
            0.0
        }
    }

    /// Dizin sorgusu, aday toplamak içindir; kesin karar `matches` ile verilir.
    fn index_expression(&self) -> String {
        if self.word.chars().count() < 3 {
            return format!("\"{}\"", self.word);
        }
        let mut starts: Vec<String> = self.stems.iter().flat_map(|stem| stem_variants(stem).into_iter().chain([stem.clone()])).collect();
        // Kısa baş, onunla başlayan uzunları da kapsar; her baş ayrı bir dizin taramasıdır.
        starts.sort();
        starts.dedup_by(|longer, shorter| longer.starts_with(shorter.as_str()));
        starts.iter().map(|s| format!("\"{s}\"*")).collect::<Vec<_>>().join(" OR ")
    }
}

static STOP: LazyLock<HashSet<String>> = LazyLock::new(|| {
    const MORE: &[&str] = &["da", "de", "mi", "mu", "ne", "ya", "ki", "un", "in", "is", "on", "to", "of", "at", "by", "or", "an", "as", "it", "be", "do", "no", "if", "nerede", "nereden"];
    STOPWORDS.iter().chain(MORE).flat_map(|w| words(w)).collect()
});

/// Sorgunun ayırt edici kelimeleri. Uzun metinde soru başta ya da sondadır; ikisinden de alınır.
fn query_tokens(text: &str) -> Vec<Token> {
    const EACH_END: usize = 16;
    let mut seen = HashSet::new();
    let distinct: Vec<String> = words(text)
        .into_iter()
        .filter(|w| (w.chars().count() >= 2 || w.chars().all(|c| c.is_ascii_digit())) && w.chars().count() <= 64 && !STOP.contains(w) && seen.insert(w.clone()))
        .collect();
    let skipped = distinct.len().saturating_sub(2 * EACH_END);
    distinct.into_iter().enumerate().filter(|(i, _)| *i < EACH_END || *i >= EACH_END + skipped).map(|(_, w)| Token::new(w)).collect()
}

// ---- Sorgu ----

/// Zaman ve çalışma alanı koşulu; sorguların hepsinde aynıdır.
struct Scope {
    sql: String,
    values: Vec<SqlValue>,
}

impl Scope {
    fn new(conn: &Connection, query: &EdgeQuery<'_>) -> Result<Self, String> {
        let mut parts: Vec<&str> = Vec::new();
        let mut values = Vec::new();
        let as_of = time_or_error(conn, query.as_of)?;
        let known_at = time_or_error(conn, query.known_at)?;
        let now = now(conn).map_err(|e| e.to_string())?;
        let mut bind = |text: String| values.push(SqlValue::Text(text));
        if as_of.is_some() || known_at.is_some() {
            // Bitişi sonradan öğrenilen ilişki, o gün hâlâ geçerli biliniyordu.
            let known = known_at.unwrap_or_else(|| now.clone());
            let moment = as_of.unwrap_or_else(|| known.clone());
            parts.push("e.created_at <= ? AND e.valid_from <= ? AND (e.valid_until IS NULL OR e.valid_until > ? OR e.expired_at > ?)");
            bind(known.clone());
            bind(moment.clone());
            bind(moment);
            bind(known);
        } else if !query.history {
            parts.push("e.status = 'active' AND (e.valid_until IS NULL OR e.valid_until > ?) AND (e.valid_from <= ? OR e.valid_from <= e.created_at)");
            bind(now.clone());
            bind(now);
        }
        let workspace = normalize_workspace_key(query.workspace);
        if !workspace.is_empty() {
            parts.push("(e.workspace = '' OR e.workspace = ?)");
            bind(workspace);
        }
        Ok(Self { sql: if parts.is_empty() { "1".into() } else { parts.join(" AND ") }, values })
    }

    fn select(&self, conn: &Connection, from: &str, condition: &str, order: &str, values: Vec<SqlValue>, limit: usize) -> rusqlite::Result<Vec<Edge>> {
        let sql = format!(
            "SELECT e.id, e.subject, e.predicate, e.object, e.norm_subject, e.norm_predicate, e.norm_object, e.confidence, e.status,
                e.valid_from, e.valid_until, e.workspace, e.recorded_at, e.created_at, e.expired_at
             FROM {from} WHERE {condition} AND {} ORDER BY {order} LIMIT {limit}",
            self.sql
        );
        conn.prepare_cached(&sql)?.query_map(params_from_iter(values.iter().chain(&self.values)), Edge::read)?.collect()
    }
}

impl Scope {
    /// Alanı tam bu anahtar olan en güvenilir ilişkiler. Dizin açıkça seçilir: istatistik olmadığında SQLite
    /// `status` dizinini yeğler ve eşleşme bulana dek bütün tabloyu gezer.
    fn best_of(&self, conn: &Connection, field: &str, key: &str, limit: usize) -> rusqlite::Result<Vec<Edge>> {
        let from = format!("memory_edges e INDEXED BY idx_memory_edges_{field}_conf");
        self.select(conn, &from, &format!("e.norm_{field} = ?"), "e.confidence DESC", vec![SqlValue::Text(key.to_string())], limit)
    }
}

struct Edge {
    id: i64,
    shown: [String; 3],
    keys: [String; 3],
    confidence: f64,
    status: String,
    valid_from: String,
    valid_until: Option<String>,
    workspace: String,
    recorded_at: String,
    created_at: String,
    expired_at: Option<String>,
}

impl Edge {
    fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
        let confidence: f64 = r.get(7)?;
        Ok(Self {
            id: r.get(0)?,
            shown: [r.get(1)?, r.get(2)?, r.get(3)?],
            keys: [r.get(4)?, r.get(5)?, r.get(6)?],
            confidence: if confidence.is_finite() { confidence.clamp(0.0, 1.0) } else { 0.5 },
            status: r.get(8)?,
            valid_from: r.get(9)?,
            valid_until: r.get(10)?,
            workspace: r.get(11)?,
            recorded_at: r.get(12)?,
            created_at: r.get(13)?,
            expired_at: r.get(14)?,
        })
    }

    fn json(&self, hop: u8) -> Value {
        json!({
            "id": self.id,
            "subject": self.shown[0],
            "predicate": self.shown[1],
            "object": self.shown[2],
            "confidence": self.confidence,
            "status": self.status,
            "valid_from": self.valid_from,
            "valid_until": self.valid_until,
            "workspace": self.workspace,
            "recorded_at": if self.recorded_at.is_empty() { &self.valid_from } else { &self.recorded_at },
            "created_at": self.created_at,
            "expired_at": self.expired_at,
            "hop": hop
        })
    }
}

/// İlişkinin sorguyla kelime kelime karşılaştırması.
struct Matched {
    edge: Edge,
    /// Sorgu kelimelerinin her birinin en iyi eşleşmesi.
    tokens: Vec<f64>,
    /// Özne, ilişki ve nesnenin ne kadarının sorguda geçtiği.
    fields: [f64; 3],
}

fn compare(edge: Edge, tokens: &[Token], cache: &mut HashMap<String, Vec<f64>>) -> Matched {
    let mut best = vec![0.0f64; tokens.len()];
    let mut fields = [0.0; 3];
    for (field, key) in edge.keys.iter().enumerate() {
        let (mut total, mut covered) = (0usize, 0usize);
        for word in key.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
            let scores = match cache.get(word) {
                Some(scores) => scores,
                None => cache.entry(word.to_string()).or_insert_with(|| tokens.iter().map(|t| t.matches(word)).collect()),
            };
            for (slot, score) in best.iter_mut().zip(scores) {
                *slot = slot.max(*score);
            }
            if !STOP.contains(word) {
                total += 1;
                covered += usize::from(scores.iter().any(|s| *s >= 0.9));
            }
        }
        if total > 0 {
            fields[field] = covered as f64 / total as f64;
        }
    }
    Matched { edge, tokens: best, fields }
}

/// İstenmeden eklenen bağlam için: adı ya da ilişkisi sorguda bütünüyle geçmeli ya da en az iki kelimesi tutmalı.
fn is_certain(m: &Matched) -> bool {
    let sure = m.tokens.iter().filter(|s| **s >= 0.9).count();
    m.fields.iter().any(|f| *f >= 0.99) || (sure >= 2 && m.fields.iter().any(|f| *f >= 0.5))
}

/// Sorguyla eşleşen ilişkileri ve onların komşularını (2. adım) getirir.
pub fn find_memory_edges(db_path: &Path, query: &EdgeQuery<'_>) -> Result<Vec<Value>, String> {
    if query.limit == 0 {
        return Ok(Vec::new());
    }
    let Some(conn) = open(db_path)? else { return Ok(Vec::new()) };
    let scope = Scope::new(&conn, query)?;
    search(&conn, query, &scope).map_err(|e| e.to_string())
}

fn search(conn: &Connection, query: &EdgeQuery<'_>, scope: &Scope) -> rusqlite::Result<Vec<Value>> {
    const BY_CONFIDENCE: &str = "e.confidence DESC, e.id DESC";
    let text = query.text.trim();
    if text.is_empty() {
        let edges = scope.select(conn, "memory_edges e", "1", BY_CONFIDENCE, Vec::new(), query.limit)?;
        return Ok(edges.iter().map(|e| e.json(1)).collect());
    }
    let strict = query.relevance == Relevance::Strict;
    let tokens = query_tokens(text);
    let mut seen = HashSet::new();
    let mut found: Vec<Matched> = Vec::new();
    let mut cache = HashMap::new();
    let mut weights = vec![1.0; tokens.len()];
    if !tokens.is_empty() {
        let (edges, found_weights) = candidates(conn, scope, &tokens)?;
        weights = found_weights;
        for edge in edges {
            let matched = compare(edge, &tokens, &mut cache);
            if matched.tokens.iter().any(|s| *s > 0.0) && (!strict || is_certain(&matched)) && seen.insert(matched.edge.id) {
                found.push(matched);
            }
        }
    }
    if !strict {
        // Yalnızca noktalamayla ayrılan adlar ("C++") kelimeye bölününce kaybolur.
        let key = entity_key(text);
        let mut exact = scope.best_of(conn, "subject", &key, query.limit)?;
        exact.extend(scope.best_of(conn, "object", &key, query.limit)?);
        for edge in exact.into_iter().filter(|e| seen.insert(e.id)) {
            let fields = [f64::from(edge.keys[0] == key), 0.0, f64::from(edge.keys[2] == key)];
            found.push(Matched { edge, tokens: vec![1.0; tokens.len()], fields });
        }
        // Kelime ortasından arama ("trata"): dizin hiçbir şey bulamadıysa tablo bir kez taranır.
        let inner: Vec<&str> = tokens.iter().map(|t| t.word.as_str()).filter(|w| w.chars().count() >= 3).take(4).collect();
        if found.is_empty() && !inner.is_empty() {
            let any = vec!["instr(e.norm_subject || ' ' || e.norm_predicate || ' ' || e.norm_object, ?)"; inner.len()].join(" OR ");
            let values = inner.iter().map(|w| SqlValue::Text(w.to_string())).collect();
            for edge in scope.select(conn, "memory_edges e", &format!("({any})"), BY_CONFIDENCE, values, query.limit)? {
                let hits = tokens.iter().map(|t| if edge.keys.iter().any(|k| k.contains(&t.word)) { 0.4 } else { 0.0 }).collect();
                found.push(Matched { edge, tokens: hits, fields: [0.0; 3] });
            }
        }
    }

    let all_weight: f64 = weights.iter().sum::<f64>().max(f64::MIN_POSITIVE);
    let own_workspace = normalize_workspace_key(query.workspace);
    let mut direct: Vec<Direct> = found
        .into_iter()
        .map(|m| {
            let words = if tokens.is_empty() { 1.0 } else { m.tokens.iter().zip(&weights).map(|(s, w)| s * w).sum::<f64>() / all_weight };
            let named = 0.4 * m.fields[0] + 0.2 * m.fields[1] + 0.3 * m.fields[2];
            let own = if !own_workspace.is_empty() && m.edge.workspace == own_workspace { 0.05 } else { 0.0 };
            Direct { score: words + named + 0.15 * m.edge.confidence + own, names_entity: m.fields[0].max(m.fields[2]) >= 0.99, edge: m.edge }
        })
        .collect();
    direct.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.edge.id.cmp(&a.edge.id)));
    direct.truncate(query.limit);

    let neighbours = if query.limit >= 2 { neighbours(conn, scope, &direct, strict)? } else { Vec::new() };
    // Doğrudan eşleşmeler bütün yeri doldurmasın; zincirin ikinci halkasına da yer kalsın.
    if direct.len() >= query.limit && query.limit >= 3 {
        let reserved = if query.limit >= 5 { 2 } else { 1 };
        direct.truncate(query.limit - neighbours.len().min(reserved));
    }
    let room = query.limit - direct.len();
    let mut out: Vec<Value> = direct.iter().map(|d| d.edge.json(1)).collect();
    out.extend(neighbours.iter().take(room).map(|e| e.json(2)));
    Ok(out)
}

/// Sorgu kelimelerinden en az birini taşıyan ilişkiler ve her kelimenin ayırt ediciliği.
/// Az geçen kelimenin bütün ilişkileri okunur. Binlerce ilişkide geçen kelime tek başına ayırt etmez: yalnızca en yenileri,
/// adı o kelime olan düğümün en güvenilirleri ve kelimelerin birlikte geçtiği ilişkiler aday olur.
fn candidates(conn: &Connection, scope: &Scope, tokens: &[Token]) -> rusqlite::Result<(Vec<Edge>, Vec<f64>)> {
    const PER_WORD: usize = 1000;
    const MOST: usize = 300;
    const COMMON: usize = 200;
    const BEST_OF_NODE: usize = 50;
    let total: f64 = conn.query_row("SELECT COALESCE(MAX(id), 0) FROM memory_edges", [], |r| r.get::<_, i64>(0))? as f64;
    let mut by_word =
        conn.prepare_cached(&format!("SELECT rowid FROM memory_edges_fts WHERE memory_edges_fts MATCH ?1 ORDER BY rowid DESC LIMIT {PER_WORD}"))?;
    let mut ids_of = |expression: &str| -> rusqlite::Result<Vec<i64>> { by_word.query_map([expression], |r| r.get(0))?.collect() };
    let mut hits: HashMap<i64, f64> = HashMap::new();
    let mut weights = Vec::with_capacity(tokens.len());
    let mut common: Vec<&Token> = Vec::new();
    for token in tokens {
        let ids = ids_of(&token.index_expression())?;
        // Sayım sınıra takıldıysa gerçek sıklık bilinmez; yaygın kelime sayılır.
        let frequency = if ids.len() == PER_WORD { (total * 0.2).max(PER_WORD as f64) } else { ids.len() as f64 };
        let weight = (1.0 + total / (1.0 + frequency)).ln();
        weights.push(weight);
        if ids.len() >= COMMON {
            common.push(token);
        }
        for id in ids {
            *hits.entry(id).or_default() += weight;
        }
    }
    let mut edges: Vec<Edge> = Vec::new();
    if common.len() >= 2 {
        let all = common.iter().map(|t| format!("({})", t.index_expression())).collect::<Vec<_>>().join(" AND ");
        for id in ids_of(&all)? {
            *hits.entry(id).or_default() += common.len() as f64;
        }
    }
    for token in &common {
        for stem in &token.stems {
            for column in ["subject", "predicate", "object"] {
                edges.extend(scope.best_of(conn, column, stem, BEST_OF_NODE)?);
            }
        }
    }
    let mut ranked: Vec<(i64, f64)> = hits.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
    ranked.truncate(MOST);
    let ids = serde_json::to_string(&ranked.iter().map(|(id, _)| *id).collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into());
    edges.extend(scope.select(conn, "json_each(?) j CROSS JOIN memory_edges e ON e.id = j.value", "1", "j.key", vec![SqlValue::Text(ids)], MOST)?);
    Ok((edges, weights))
}

struct Direct {
    score: f64,
    /// Özne ya da nesnenin adı sorguda bütünüyle geçiyor.
    names_entity: bool,
    edge: Edge,
}

/// Bulunan ilişkilerin uçlarına bağlı öteki ilişkiler. Çok bağlantılı düğümün ("Kullanıcı") komşusu az şey anlatır, geri düşer.
fn neighbours(conn: &Connection, scope: &Scope, direct: &[Direct], strict: bool) -> rusqlite::Result<Vec<Edge>> {
    const NODES: usize = 24;
    const HUB: i64 = 1000;
    let mut seen: HashSet<i64> = direct.iter().map(|d| d.edge.id).collect();
    let mut nodes: Vec<(f64, &str)> = Vec::new();
    for found in direct.iter().filter(|d| !strict || d.names_entity) {
        for key in [&found.edge.keys[2], &found.edge.keys[0]] {
            if nodes.len() < NODES && !nodes.iter().any(|(_, k)| k == key) {
                nodes.push((found.score, key));
            }
        }
    }
    let mut scored: Vec<(f64, Edge)> = Vec::new();
    let mut degree = conn.prepare_cached(
        "SELECT (SELECT COUNT(*) FROM (SELECT 1 FROM memory_edges WHERE norm_subject = ?1 LIMIT ?2)) + (SELECT COUNT(*) FROM (SELECT 1 FROM memory_edges WHERE norm_object = ?1 LIMIT ?2))",
    )?;
    for (score, key) in nodes {
        let degree: i64 = degree.query_row(params![key, HUB], |r| r.get(0))?;
        if strict && degree > 40 {
            continue;
        }
        let weight = 0.5 * score / (1.0 + (degree.max(1) as f64).ln());
        for column in ["subject", "object"] {
            let edges = scope.best_of(conn, column, key, 16)?;
            scored.extend(edges.into_iter().filter(|e| seen.insert(e.id)).map(|e| (weight * (0.25 + e.confidence), e)));
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.id.cmp(&a.1.id)));
    let most = if strict { 2 } else { usize::MAX };
    Ok(scored.into_iter().take(most).map(|(_, e)| e).collect())
}

/// Bütün alanlarda arar; hata günlüğe yazılır ve sonuç boş döner.
pub fn query_memory_edges(db_path: &Path, query: &str, include_history: bool, limit: usize) -> Vec<Value> {
    find_memory_edges(
        db_path,
        &EdgeQuery { text: query, workspace: "", history: include_history, as_of: None, known_at: None, limit, relevance: Relevance::Loose },
    )
    .unwrap_or_else(|e| {
        eprintln!("[minus-memory-graph] sorgu başarısız: {e}");
        Vec::new()
    })
}

/// Testlerin kısa yazımı.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub(crate) fn upsert_memory_edge_scoped(db: &Path, subject: &str, predicate: &str, object: &str, confidence: f64, workspace: &str) -> Result<(i64, usize), String> {
        record_memory_edge(db, &EdgeInput { subject, predicate, object, confidence, workspace, valid_from: None, valid_until: None })
    }

    pub(crate) fn query_memory_edges_scoped(db: &Path, text: &str, history: bool, limit: usize, workspace: &str) -> Vec<Value> {
        find_memory_edges(db, &EdgeQuery { text, workspace, history, as_of: None, known_at: None, limit, relevance: Relevance::Loose }).unwrap()
    }
}

#[cfg(test)]
mod p13_graph_tests {
    use super::*;
    use super::test_support::*;

    #[test]
    fn p13_graph_indexes_high_confidence_survival_recorded_at_and_single_query_stats() {
        let dir = std::env::temp_dir().join(format!("minus_p13_graph_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("graph.db");

        // 1. İlk yüksek güvenilirlikli kenarı ekle
        let (old_hi_id, sup) = upsert_memory_edge_scoped(&db, "Rust", "hedef", "Performans", 0.99, "projA").unwrap();
        assert_eq!(sup, 0);

        // 2. İndekslerin varlığını doğrula
        let conn = open_sqlite_ro(&db).unwrap();
        let idx_names: HashSet<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='memory_edges'")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .flatten()
            .collect();
        assert!(idx_names.contains("idx_memory_edges_ws_status"), "workspace index eksik: {idx_names:?}");
        assert!(idx_names.contains("idx_memory_edges_pred"), "predicate index eksik: {idx_names:?}");
        assert!(idx_names.contains("idx_memory_edges_status_conf_id"), "conf_id index eksik: {idx_names:?}");
        let rec_before: String = conn
            .query_row("SELECT recorded_at FROM memory_edges WHERE id = ?1", params![old_hi_id], |r| r.get(0))
            .unwrap();
        drop(conn);

        // 3. Aktif kenar tekilleştirmede recorded_at güncellenmeli
        std::thread::sleep(std::time::Duration::from_millis(15));
        let (dedup_id, sup2) = upsert_memory_edge_scoped(&db, "Rust", "hedef", "Performans", 0.99, "projA").unwrap();
        assert_eq!(dedup_id, old_hi_id);
        assert_eq!(sup2, 0);
        let rec_after: String = open_sqlite_ro(&db)
            .unwrap()
            .query_row("SELECT recorded_at FROM memory_edges WHERE id = ?1", params![old_hi_id], |r| r.get(0))
            .unwrap();
        assert_ne!(rec_before, rec_after, "Aktif dedup UPDATE recorded_at değerini yenilemeli");

        // 4. 620 adet düşük güvenilirlikli yeni kenar ekle (eski LIMIT 600 ORDER BY id DESC ile eski 0.99 kenar düşüyordu)
        with_db_write(&db, |c| {
            let tx = c.transaction()?;
            for i in 0..620 {
                let obj = format!("dusuk_hedef_{i}");
                tx.execute(
                    "INSERT INTO memory_edges (subject, predicate, object, norm_subject, norm_predicate, norm_object, confidence, status, valid_from, valid_until, workspace, recorded_at)
                     VALUES ('Rust', 'hedef', ?1, 'rust', 'hedef', ?1, 0.2, 'active', '2026-01-01T00:00:00.000Z', NULL, 'proja', '2026-01-01T00:00:00.000Z')",
                    params![obj],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .unwrap();

        let hits = query_memory_edges_scoped(&db, "Rust hedef", false, 5, "projA");
        assert!(
            hits.iter().any(|h| h["id"] == json!(old_hi_id)),
            "Yüksek güvenilirlikli eski kenar 600 satır sınırı yüzünden düşmemeli: {hits:?}"
        );

        // 5. Superseded kenar + tek sorgulu memory_edge_stats doğrulaması
        let (_, sup3) = upsert_memory_edge_scoped(&db, "Motor", "durum", "aktif", 0.9, "projA").unwrap();
        assert_eq!(sup3, 0);
        let (_, sup4) = upsert_memory_edge_scoped(&db, "Motor", "durum", "bakim", 0.95, "projA").unwrap();
        assert_eq!(sup4, 1);
        let (active_cnt, sup_cnt) = memory_edge_stats(&db);
        assert_eq!(active_cnt, 622);
        assert_eq!(sup_cnt, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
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
}
