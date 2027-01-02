//! Bilgi grafı tabloları ve alan temizliği.

use super::*;

pub const MAX_EDGE_SUBJECT_CHARS: usize = 200;

pub const MAX_EDGE_PREDICATE_CHARS: usize = 120;

pub const MAX_EDGE_OBJECT_CHARS: usize = 400;

pub(super) const TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%fZ";

/// Şemanın güncel olduğunun işareti; geçişin son adımında aynı işlem içinde kurulur.
pub(super) const INDEX_TABLE: &str = "memory_edges_fts";

/// Arama çok sayıda dağınık sayfa okur; dosyayı belleğe eşlemek sistem çağrılarını kaldırır.
pub(super) const MAP_FILE: &str = "PRAGMA mmap_size = 268435456;";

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

pub(super) fn prepare(conn: &mut Connection) -> rusqlite::Result<()> {
    if table_exists(conn, INDEX_TABLE) {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !table_exists(&tx, INDEX_TABLE) {
        migrate(&tx)?;
    }
    tx.commit()
}

pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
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
pub(super) fn open(db_path: &Path) -> Result<Option<Connection>, String> {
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

pub(super) fn clean_field(raw: &str, max_chars: usize) -> String {
    let spaced: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    match joined.char_indices().nth(max_chars) {
        Some((end, _)) => joined[..end].trim_end().to_string(),
        None => joined,
    }
}

/// Varlığın kimliği: büyük küçük harf ve Türkçe aksan ayırmaz; noktalama kalır ("C" ile "C++" ayrıdır).
pub(super) fn entity_key(name: &str) -> String {
    fold(name).chars().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect()
}

/// İlişkinin kimliği: "port_numarası", "Port numarası" ve "port-numarasi" aynıdır.
pub(super) fn relation_key(name: &str) -> String {
    let key = words(name).join(" ");
    if key.is_empty() { entity_key(name) } else { key }
}

/// Aynı anda birden çok nesne alabilen ilişkiler: yeni nesne eskisini geçersiz kılmaz.
/// Listede olmayan ilişki tek değerlidir ("şehir", "port", "sürüm", "durum").
pub(super) fn holds_many(relation: &str) -> bool {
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

pub(super) fn parse_time(conn: &Connection, raw: Option<&str>) -> rusqlite::Result<Option<Result<String, String>>> {
    let Some(raw) = raw.map(str::trim).filter(|t| !t.is_empty()) else { return Ok(None) };
    // SQLite "now", tek sayı ve yalın saat gibi biçimleri de kabul eder; burada yalnızca tarih geçerlidir.
    let looks_like_date = raw.len() >= 10 && raw.is_ascii() && raw.as_bytes()[4] == b'-' && raw.as_bytes()[7] == b'-';
    let parsed: Option<String> = if looks_like_date { conn.query_row("SELECT strftime(?1, ?2)", [TIME_FORMAT, raw], |r| r.get(0))? } else { None };
    Ok(Some(parsed.ok_or_else(|| format!("Geçersiz tarih: {raw} (YYYY-AA-GG ya da ISO 8601 beklenir)"))))
}

pub(super) fn time_or_error(conn: &Connection, raw: Option<&str>) -> Result<Option<String>, String> {
    parse_time(conn, raw).map_err(|e| e.to_string())?.transpose()
}

pub(super) fn now(conn: &Connection) -> rusqlite::Result<String> {
    conn.query_row("SELECT strftime(?1, 'now')", [TIME_FORMAT], |r| r.get(0))
}
