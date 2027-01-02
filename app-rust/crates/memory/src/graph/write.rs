//! İlişki kaydeder ve siler.

use super::*;

pub(super) struct Known {
    pub(super) id: i64,
    pub(super) object: String,
    pub(super) valid_from: String,
    pub(super) valid_until: Option<String>,
    pub(super) created_at: String,
}

impl Known {
    pub(super) fn covers(&self, moment: &str) -> bool {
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
