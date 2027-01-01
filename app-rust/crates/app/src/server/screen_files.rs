//! Ekran aracının sohbetlerin `medya` klasörüne kendi adıyla (`ekran_<zaman>_<sıra>.png`) kaydettiği resimleri temizler.
//! Yalnızca iki günden eski olan ve Minus'un hiçbir kaydında adı geçmeyen resim silinir: sohbeti duran resim kalır, silinen
//! sohbetinki gider. Kayıtların biri bile okunamazsa hiçbir şey silinmez.
use super::*;
use std::collections::HashSet;

const OLD: Duration = Duration::from_secs(48 * 3600);
const MAX_FILES: usize = 50_000;
const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

/// `ekran_1798825789223_5.png`: yalnızca aracın verdiği ad. Kişinin seçtiği ad buna uymaz.
fn is_ours(name: &str) -> bool {
    let Some((time, seq)) = name.strip_prefix("ekran_").and_then(|r| r.strip_suffix(".png")).and_then(|r| r.split_once('_')) else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    time.len() == 13 && digits(time) && digits(seq)
}

/// Metinde geçen ekran resmi adları.
fn names_in(text: &[u8], out: &mut HashSet<String>) {
    for at in (0..text.len()).filter(|&i| text[i] == b'e' && text[i..].starts_with(b"ekran_")) {
        let rest = &text[at..];
        let end = rest.iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))).unwrap_or(rest.len()).min(64);
        let Some(png) = rest[..end].windows(4).position(|w| w == b".png") else { continue };
        out.insert(String::from_utf8_lossy(&rest[..png + 4]).into_owned());
    }
}

fn names_in_db(path: &Path, out: &mut HashSet<String>) -> Result<(), String> {
    let fail = |e: rusqlite::Error| format!("{}: {e}", path.display());
    let conn = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(fail)?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(fail)?;
    let quote = |n: &str| format!("\"{}\"", n.replace('"', "\"\""));
    let tables: Vec<String> = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND sql NOT LIKE 'CREATE VIRTUAL%'").and_then(|mut q| q.query_map([], |r| r.get(0))?.collect()).map_err(fail)?;
    for table in tables {
        let columns: Vec<String> = conn.prepare(&format!("PRAGMA table_info({})", quote(&table))).and_then(|mut q| q.query_map([], |r| r.get(1))?.collect()).map_err(fail)?;
        for column in columns {
            let column = quote(&column);
            let sql = format!("SELECT CAST({column} AS BLOB) FROM {} WHERE instr(CAST({column} AS BLOB), CAST('ekran_' AS BLOB)) > 0", quote(&table));
            let mut query = conn.prepare(&sql).map_err(fail)?;
            let mut rows = query.query([]).map_err(fail)?;
            while let Some(row) = rows.next().map_err(fail)? {
                names_in(row.get_ref(0).and_then(|v| Ok(v.as_blob()?)).map_err(fail)?, out);
            }
        }
    }
    Ok(())
}

/// Minus'un verisinde ve çalışma klasöründe adı geçen bütün ekran resimleri.
fn names_in_use(folders: &[&Path], session_db: &Path) -> Result<HashSet<String>, String> {
    let mut out = HashSet::new();
    if session_db.exists() {
        names_in_db(session_db, &mut out)?;
    }
    let mut count = 0;
    let mut open: Vec<PathBuf> = folders.iter().filter(|f| f.is_dir()).map(|f| f.to_path_buf()).collect();
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            count += 1;
            if count > MAX_FILES {
                return Err("klasörde güvenle taranamayacak kadar çok dosya var".into());
            }
            if kind.is_dir() {
                open.push(entry.path());
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let path = entry.path();
            let path = path.as_path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            match ext.as_str() {
                "db" | "sqlite" | "sqlite3" => {
                    let mut head = [0u8; 16];
                    let is_db = fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && head.starts_with(b"SQLite format 3");
                    if is_db {
                        names_in_db(path, &mut out)?;
                    }
                }
                "md" | "txt" | "json" | "jsonl" | "html" | "htm" | "csv" | "yml" | "yaml" | "xml" | "svg" | "js" | "jsx" | "ts" | "tsx" | "css" | "py" | "rs" | "log" | "tex" | "rtf" => {
                    if entry.metadata().map_err(|e| e.to_string())?.len() > MAX_TEXT_BYTES {
                        return Err(format!("{} taranamayacak kadar büyük", path.display()));
                    }
                    names_in(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?, &mut out);
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

fn clean(root: &Path, data_dir: &Path, session_db: &Path, now: std::time::SystemTime) -> Result<usize, String> {
    let work = root.join("calismalar");
    let old = |e: &fs::DirEntry| e.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > OLD)));
    let chats = fs::read_dir(work.join("sohbetler")).into_iter().flatten().flatten();
    let candidates: Vec<(String, PathBuf)> = chats.filter_map(|chat| fs::read_dir(chat.path().join("medya")).ok()).flatten().flatten().filter(|e| is_ours(&e.file_name().to_string_lossy()) && old(e)).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    if candidates.is_empty() {
        return Ok(0);
    }
    let used = names_in_use(&[data_dir, &work], session_db)?;
    Ok(candidates.into_iter().filter(|(name, path)| !used.contains(name) && fs::remove_file(path).is_ok()).count())
}

/// Ekran aracı kullanılınca günde en çok bir kez, arka planda çalışır.
pub(super) fn clean_in_background(state: &AppState) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(24 * 3600)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    let (root, data, db) = (state.paths.root.clone(), state.paths.data_dir.clone(), state.paths.session_db.clone());
    std::thread::spawn(move || {
        if let Err(e) = clean(&root, &data, &db, std::time::SystemTime::now()) {
            eprintln!("[ekran] eski resimler silinmedi: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_forgotten_pictures_of_the_screen_tool_are_removed() {
        let root = std::env::temp_dir().join(format!("minus_ekran_temizlik_{}", std::process::id()));
        let (data, media) = (root.join("data"), root.join("calismalar").join("sohbetler").join("s1").join("medya"));
        fs::create_dir_all(&media).unwrap();
        fs::create_dir_all(data.join("sohbet")).unwrap();
        let name = |n: usize| format!("ekran_179882578922{n}_5.png");
        for n in 0..5 {
            fs::write(media.join(name(n)), b"png").unwrap();
        }
        for other in ["ekran_tatil.png", "ekran_1798825789220_5_kopya.png", "mcp_1798825789220_5.png", "foto.png"] {
            fs::write(media.join(other), b"png").unwrap();
        }
        let db = data.join("sohbet").join("web-session.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE session_items (id INTEGER PRIMARY KEY, message_json TEXT);").unwrap();
        // Uzun iletide ad, veritabanı sayfalarının arasına düşebilir.
        let long = format!("{}![Ekran](C:\\\\Minus\\\\calismalar\\\\medya\\\\{})", "x".repeat(9000), name(0));
        conn.execute("INSERT INTO session_items (message_json) VALUES (?1)", [json!({ "content": long }).to_string()]).unwrap();
        fs::write(data.join("not.md"), format!("bkz. {}", name(1))).unwrap();
        fs::write(root.join("calismalar").join("rapor.html"), format!("<img src='medya/{}'>", name(2))).unwrap();

        let now = std::time::SystemTime::now();
        assert_eq!(clean(&root, &data, &db, now), Ok(0), "yeni resme dokunulmaz");
        let later = now + OLD + Duration::from_secs(60);
        // Okunamayan bir kayıt varken hiçbir şey silinmez.
        let broken = data.join("bozuk.db");
        fs::write(&broken, [b"SQLite format 3\0".as_slice(), &[7u8; 4096]].concat()).unwrap();
        assert!(clean(&root, &data, &db, later).is_err() && media.join(name(3)).exists());
        fs::remove_file(&broken).unwrap();

        assert_eq!(clean(&root, &data, &db, later), Ok(2));
        let left: HashSet<String> = fs::read_dir(&media).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let want = [name(0), name(1), name(2), "ekran_tatil.png".into(), "ekran_1798825789220_5_kopya.png".into(), "mcp_1798825789220_5.png".into(), "foto.png".into()];
        assert_eq!(left, want.into_iter().collect());
        drop(conn);
        let _ = fs::remove_dir_all(&root);
    }
}
