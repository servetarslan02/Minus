//! İstem şablonları.

use super::*;

#[derive(Clone, Debug)]
pub struct LibraryStore {
    pub(super) db_path: PathBuf,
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
