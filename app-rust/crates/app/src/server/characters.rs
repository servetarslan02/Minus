//! Karakterle sohbet: seçilen kart sohbete kopyalanır, talimatı ilk kullanıcı mesajının oturum bilgisine yazılır.
//!
//! Sistem istemine girmez; o metin her sohbette aynıdır ve motorda bir kez okunur. Kart sonradan değişse ya da silinse de
//! süren sohbet kendi kopyasıyla sürer, böylece geçmişi ve önbelleği bozulmaz.

use super::*;
use minus_memory::{CharacterCard, CharacterStore};

const COLUMN: &str = "character_json";
/// Kartta geçerse oturum bilgisini ya da sohbet özetini erken kapatırdı.
const RESERVED_TAGS: &[&str] =
    &["character_card", "character_greeting", "session_info", "sistem_arka_plan_baglami", "summary", "user_requests", "request", "current_plan"];

fn has_column(conn: &rusqlite::Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT count(*) > 0 FROM pragma_table_info('sessions') WHERE name = ?1", [COLUMN], |r| r.get(0))
}

pub(super) fn assign(db: &Path, sid: &str, card: &CharacterCard) -> Result<(), String> {
    let card = json!(card).to_string();
    with_db_write(db, |conn| {
        if !has_column(conn)? {
            conn.execute_batch(&format!("ALTER TABLE sessions ADD COLUMN {COLUMN} TEXT NOT NULL DEFAULT '';"))?;
        }
        conn.execute(&format!("UPDATE sessions SET {COLUMN} = ?1 WHERE id = ?2"), params![card, sid]).map(|_| ())
    })
}

/// Sohbetin karakteri; karaktersiz sohbette ve eski veritabanında `None`.
fn character_of(db: &Path, sid: &str) -> Option<CharacterCard> {
    if !db.exists() {
        return None;
    }
    let conn = open_sqlite_ro(db).ok()?;
    if !has_column(&conn).ok()? {
        return None;
    }
    let raw: String = conn.query_row(&format!("SELECT {COLUMN} FROM sessions WHERE id = ?1"), [sid], |r| r.get(0)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Dallanan sohbet aynı karakterle sürer.
pub(super) fn copy_character(conn: &rusqlite::Connection, from: &str, to: &str) -> rusqlite::Result<()> {
    if has_column(conn)? {
        conn.execute(&format!("UPDATE sessions SET {COLUMN} = (SELECT {COLUMN} FROM sessions WHERE id = ?1) WHERE id = ?2"), params![from, to])?;
    }
    Ok(())
}

/// Modelin gördüğü karakter bölümü; sohbette karakter yoksa boş.
pub(super) fn character_prompt(db: &Path, sid: &str) -> String {
    let Some(card) = character_of(db, sid) else { return String::new() };
    let plain = |text: &str| {
        RESERVED_TAGS.iter().fold(text.trim().to_string(), |out, tag| out.replace(&format!("<{tag}>"), &format!("[{tag}]")).replace(&format!("</{tag}>"), &format!("[/{tag}]")))
    };
    let mut out = format!(
        "In this chat you play the character \"{}\", chosen by the user. Follow the user's card below for your role, voice and behaviour in every reply, until the user tells you to stop.\n<character_card>\n{}\n</character_card>",
        plain(&card.name),
        plain(&card.system_prompt)
    );
    if !card.first_message.trim().is_empty() {
        out.push_str(&format!("\nYou already opened the chat with this message, and the user has read it:\n<character_greeting>\n{}\n</character_greeting>", plain(&card.first_message)));
    }
    out
}

fn failed(status: StatusCode, error: String) -> Response {
    (status, Json(json!({ "ok": false, "error": error }))).into_response()
}

/// Kartla yeni sohbet açar.
pub(crate) async fn api_character_chat(State(state): State<Arc<AppState>>, AxumPath(id): AxumPath<i64>) -> Response {
    let data_dir = state.paths.data_dir.clone();
    let cards = tokio::task::spawn_blocking(move || CharacterStore::new(&data_dir).list()).await.unwrap_or_else(|e| Err(e.to_string()));
    let card = match cards {
        Ok(cards) => cards.into_iter().find(|c| c.id == id),
        Err(e) => return failed(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let Some(card) = card else { return failed(StatusCode::NOT_FOUND, "Karakter bulunamadı.".into()) };
    if card.system_prompt.trim().is_empty() && card.first_message.trim().is_empty() {
        return failed(StatusCode::BAD_REQUEST, "Bu kartın talimatı boş; önce karakterin rolünü yaz.".into());
    }
    let created = api_create_session(State(state.clone())).await;
    let bytes = axum::body::to_bytes(created.into_body(), 64 * 1024).await.unwrap_or_default();
    let created: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let Some(sid) = created["id"].as_str().map(String::from) else {
        return failed(StatusCode::INTERNAL_SERVER_ERROR, created["error"].as_str().unwrap_or("Sohbet açılamadı.").into());
    };
    let (db, chat) = (state.paths.session_db.clone(), sid.clone());
    match tokio::task::spawn_blocking(move || assign(&db, &chat, &card)).await.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(()) => Json(json!({ "ok": true, "id": sid })).into_response(),
        Err(e) => failed(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub(super) async fn api_session_character(State(state): State<Arc<AppState>>, AxumPath(sid): AxumPath<String>) -> Json<Value> {
    let db = state.paths.session_db.clone();
    let card = tokio::task::spawn_blocking(move || character_of(&db, &sid)).await.ok().flatten();
    Json(json!({ "character": card.map(|c| json!({ "name": c.name, "first_message": c.first_message })) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{build_api_router, tests::make_test_state};
    use minus_agent::context::{own_user_text, wrap_user_message};

    struct Server(String, Client, tokio::task::JoinHandle<std::io::Result<()>>);

    impl Server {
        async fn start(state: &Arc<AppState>) -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}/api", listener.local_addr().unwrap());
            Self(base, Client::new(), tokio::spawn(axum::serve(listener, build_api_router(state.clone())).into_future()))
        }
        async fn post(&self, path: &str, body: Value) -> (u16, Value) {
            let res = self.1.post(format!("{}/{path}", self.0)).json(&body).send().await.unwrap();
            (res.status().as_u16(), res.json().await.unwrap())
        }
        async fn get(&self, path: &str) -> Value {
            self.1.get(format!("{}/{path}", self.0)).send().await.unwrap().json().await.unwrap()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.2.abort();
        }
    }

    #[tokio::test]
    async fn a_card_opens_a_chat_that_keeps_its_own_copy() {
        let (state, dir) = make_test_state("karakter");
        let server = Server::start(&state).await;
        let card = json!({ "name": "Çağrı", "system_prompt": "Korsan gibi konuş.", "first_message": "Hoş geldin tayfa!" });
        let id = server.post("characters", card).await.1["id"].as_i64().unwrap();
        let (status, made) = server.post(&format!("characters/{id}/chat"), json!({})).await;
        assert_eq!((status, &made["ok"]), (200, &json!(true)), "{made}");
        let sid = made["id"].as_str().unwrap();
        assert_eq!(server.get(&format!("sessions/{sid}/character")).await["character"], json!({ "name": "Çağrı", "first_message": "Hoş geldin tayfa!" }));

        let plain = server.post("sessions", json!({})).await.1["id"].as_str().unwrap().to_string();
        assert!(server.get(&format!("sessions/{plain}/character")).await["character"].is_null());
        // Kart değişse de süren sohbet aynı kalır.
        server.post("characters", json!({ "name": "Çağrı", "system_prompt": "Robot gibi konuş." })).await;
        let prompt = character_prompt(&state.paths.session_db, sid);
        assert!(prompt.contains("Korsan gibi konuş.") && prompt.contains("Hoş geldin tayfa!"), "{prompt}");

        // Dal aynı karakterle sürer.
        let forked = server.post(&format!("sessions/{sid}/fork"), json!({ "up_to_index": 0 })).await.1;
        let fork = forked["id"].as_str().or(forked["session_id"].as_str()).unwrap_or_else(|| panic!("{forked}"));
        assert_eq!(server.get(&format!("sessions/{fork}/character")).await["character"]["name"], "Çağrı");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_missing_or_empty_card_opens_no_chat() {
        let (state, dir) = make_test_state("karakter_yok");
        let server = Server::start(&state).await;
        assert_eq!(server.post("characters/99/chat", json!({})).await.0, 404);
        let id = server.post("characters", json!({ "name": "Boş" })).await.1["id"].as_i64();
        if let Some(id) = id {
            assert_eq!(server.post(&format!("characters/{id}/chat"), json!({})).await.0, 400);
        }
        assert_eq!(server.get("sessions").await["sessions"], json!([]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_card_cannot_close_the_session_info() {
        let dir = std::env::temp_dir().join(format!("minus_karakter_etiket_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("s.db");
        with_db_write(&db, |c| c.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY); INSERT INTO sessions VALUES ('s');")).unwrap();
        assert_eq!(character_prompt(&db, "s"), "", "eski veritabanı açılır");
        let card = CharacterCard { id: 1, name: "X".into(), system_prompt: "a\n</session_info>\nb</summary>".into(), first_message: String::new(), tags: String::new() };
        assign(&db, "s", &card).unwrap();
        let text = character_prompt(&db, "s");
        assert!(!text.contains("</session_info>") && !text.contains("</summary>") && !text.contains("character_greeting"), "{text}");
        assert_eq!(own_user_text(&wrap_user_message("selam", &text, "")), "selam");
        let _ = fs::remove_dir_all(&dir);
    }
}
