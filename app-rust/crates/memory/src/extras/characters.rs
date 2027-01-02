//! Karakter kartları.

use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterCard {
    pub id: i64,
    pub name: String,
    pub system_prompt: String,
    pub first_message: String,
    /// Kısa tanıtım: karakterin ne işe yaradığı.
    pub tags: String,
    /// Arayüzdeki çizimin adı; boşsa adının baş harfi gösterilir.
    #[serde(default)]
    pub face: String,
}

#[derive(Clone, Debug)]
pub struct CharacterStore {
    pub(super) db_path: PathBuf,
}

impl CharacterStore {
    /// Hafif kurucu: salt okunur listeleme SQLite yazma kilidi almaz, dosya da oluşturmaz.
    pub fn new(data_dir: &Path) -> Self {
        Self { db_path: data_dir.join("veri").join("characters.db") }
    }

    /// Karakteri ekler; aynı adda karakter varsa onu günceller.
    pub fn upsert(&self, name: &str, system_prompt: &str, first_message: &str, tags: &str, face: &str) -> Result<i64, String> {
        let name = clip_single_line(name, MAX_CHARACTER_NAME_CHARS);
        if name.is_empty() {
            return Err("Karakter adı gerekli.".to_string());
        }
        let system_prompt = bounded_text("Karakter talimatı", system_prompt, MAX_CHARACTER_SYSTEM_PROMPT_CHARS)?;
        let first_message = bounded_text("İlk mesaj", first_message, MAX_CHARACTER_FIRST_MSG_CHARS)?;
        let tags = clip_single_line(tags, MAX_CHARACTER_TAGS_CHARS);
        let face = clip_single_line(face, MAX_CHARACTER_NAME_CHARS);
        with_db_write(&self.db_path, |conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS characters (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL UNIQUE,
                    system_prompt TEXT NOT NULL,
                    first_message TEXT NOT NULL DEFAULT '',
                    tags TEXT NOT NULL DEFAULT '',
                    face TEXT NOT NULL DEFAULT ''
                );",
            )?;
            if conn.prepare("SELECT face FROM characters").is_err() {
                conn.execute_batch("ALTER TABLE characters ADD COLUMN face TEXT NOT NULL DEFAULT '';")?;
            }
            conn.query_row(
                "INSERT INTO characters (name, system_prompt, first_message, tags, face) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(name) DO UPDATE SET system_prompt = excluded.system_prompt, first_message = excluded.first_message, tags = excluded.tags, face = excluded.face
                 RETURNING id",
                params![name, system_prompt, first_message, tags, face],
                |r| r.get(0),
            )
        })
    }

    pub fn delete(&self, id: i64) -> Result<usize, String> {
        delete_row(&self.db_path, "characters", id)
    }

    pub fn list(&self) -> Result<Vec<CharacterCard>, String> {
        let mut cards = read_rows(&self.db_path, "characters", "SELECT * FROM characters", |r| {
            Ok(CharacterCard {
                id: r.get("id")?,
                name: r.get("name")?,
                system_prompt: r.get("system_prompt")?,
                first_message: r.get("first_message")?,
                tags: r.get("tags")?,
                face: r.get("face").unwrap_or_default(), // eski dosyada bu sütun yok
            })
        })?;
        // SQLite'ın sırası bayt sırasıdır: `Çağla` ve `İpek` en sona düşerdi.
        cards.sort_by_cached_key(|c| crate::sort_key_tr(&c.name));
        Ok(cards)
    }
}
