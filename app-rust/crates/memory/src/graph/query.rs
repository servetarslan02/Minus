//! Bilgi grafında arama ve komşu ilişkiler.

use super::*;

/// Zaman ve çalışma alanı koşulu; sorguların hepsinde aynıdır.
pub(super) struct Scope {
    pub(super) sql: String,
    pub(super) values: Vec<SqlValue>,
}

impl Scope {
    pub(super) fn new(conn: &Connection, query: &EdgeQuery<'_>) -> Result<Self, String> {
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

    pub(super) fn select(&self, conn: &Connection, from: &str, condition: &str, order: &str, values: Vec<SqlValue>, limit: usize) -> rusqlite::Result<Vec<Edge>> {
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
    pub(super) fn best_of(&self, conn: &Connection, field: &str, key: &str, limit: usize) -> rusqlite::Result<Vec<Edge>> {
        let from = format!("memory_edges e INDEXED BY idx_memory_edges_{field}_conf");
        self.select(conn, &from, &format!("e.norm_{field} = ?"), "e.confidence DESC", vec![SqlValue::Text(key.to_string())], limit)
    }
}

pub(super) struct Edge {
    pub(super) id: i64,
    pub(super) shown: [String; 3],
    pub(super) keys: [String; 3],
    pub(super) confidence: f64,
    pub(super) status: String,
    pub(super) valid_from: String,
    pub(super) valid_until: Option<String>,
    pub(super) workspace: String,
    pub(super) recorded_at: String,
    pub(super) created_at: String,
    pub(super) expired_at: Option<String>,
}

impl Edge {
    pub(super) fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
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

    pub(super) fn json(&self, hop: u8) -> Value {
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
pub(super) struct Matched {
    pub(super) edge: Edge,
    /// Sorgu kelimelerinin her birinin en iyi eşleşmesi.
    pub(super) tokens: Vec<f64>,
    /// Özne, ilişki ve nesnenin ne kadarının sorguda geçtiği.
    pub(super) fields: [f64; 3],
}

pub(super) fn compare(edge: Edge, tokens: &[Token], cache: &mut HashMap<String, Vec<f64>>) -> Matched {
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
pub(super) fn is_certain(m: &Matched) -> bool {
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

pub(super) fn search(conn: &Connection, query: &EdgeQuery<'_>, scope: &Scope) -> rusqlite::Result<Vec<Value>> {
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
pub(super) fn candidates(conn: &Connection, scope: &Scope, tokens: &[Token]) -> rusqlite::Result<(Vec<Edge>, Vec<f64>)> {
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

pub(super) struct Direct {
    pub(super) score: f64,
    /// Özne ya da nesnenin adı sorguda bütünüyle geçiyor.
    pub(super) names_entity: bool,
    pub(super) edge: Edge,
}

/// Bulunan ilişkilerin uçlarına bağlı öteki ilişkiler. Çok bağlantılı düğümün ("Kullanıcı") komşusu az şey anlatır, geri düşer.
pub(super) fn neighbours(conn: &Connection, scope: &Scope, direct: &[Direct], strict: bool) -> rusqlite::Result<Vec<Edge>> {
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

#[cfg(test)]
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
