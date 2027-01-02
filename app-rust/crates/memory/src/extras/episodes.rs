//! Tamamlanan işlerin kaydı ve beceriye çevrilmesi.

use super::*;

/// `episodic_runs` tablosunu `minus-memory.db` içinde idempotent oluşturur.
pub(super) fn ensure_episodic_runs_schema(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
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
    let ts = minus_core::since_epoch(std::time::SystemTime::now()).as_millis() as i64;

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
