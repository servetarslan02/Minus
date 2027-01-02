//! v1.0 ve v1.1 sohbeti, hafızayı ve notları ana klasöre yazıyordu; Minus artık yalnız `data` altına bakıyor.
//! Açılışta eski yerde kalanlar `data` altına taşınır, var olan dolu bir dosyanın üstüne yazılmaz.

use super::*;

const SIDECARS: [&str; 2] = ["-wal", "-shm"];

fn beside(path: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", path.display()))
}

/// Tabloda satır var mı; tablo yoksa ya da dosya okunamıyorsa `None`.
fn has_rows(db: &Path, table: &str) -> Option<bool> {
    let conn = rusqlite::Connection::open(db).ok()?;
    conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table})"), [], |r| r.get(0)).ok()
}

/// Yeni yerdeki dosya henüz boş, eskisi doluysa eskisi geçerlidir.
fn replaces_empty(old: &Path, new: &Path) -> bool {
    let table = match old.file_name().and_then(|n| n.to_str()) {
        Some("web-session.db") => "sessions",
        Some("minus-memory.db") => "memory_items",
        _ => return false,
    };
    has_rows(old, table) == Some(true) && has_rows(new, table) != Some(true)
}

fn move_file(old: &Path, new: &Path) -> io::Result<()> {
    if new.exists() {
        if !replaces_empty(old, new) {
            return Ok(());
        }
        let stamp = now_ms();
        for suffix in SIDECARS.into_iter().chain([""]) {
            let path = beside(new, suffix);
            if path.exists() {
                fs::rename(&path, beside(new, &format!("{suffix}.bos-{stamp}")))?;
            }
        }
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent)?;
    }
    // Yan dosyalar önce gider: veritabanı yerine varmadan yarıda kalırsa sonraki açılış yeniden dener.
    for suffix in SIDECARS {
        let side = beside(old, suffix);
        if side.exists() {
            fs::rename(&side, beside(new, suffix))?;
        }
    }
    fs::rename(old, new)
}

fn move_tree(old: &Path, new: &Path) {
    if old.is_file() {
        let name = old.to_string_lossy();
        if SIDECARS.iter().any(|s| name.ends_with(s)) {
            return;
        }
        if let Err(e) = move_file(old, new) {
            eprintln!("[minus] eski dosya taşınamadı ({}): {e}", old.display());
        }
        return;
    }
    let Ok(entries) = fs::read_dir(old) else { return };
    for entry in entries.flatten() {
        move_tree(&entry.path(), &new.join(entry.file_name()));
    }
    // Yalnız boşaldıysa silinir.
    let _ = fs::remove_dir(old);
}

/// Veritabanlarını hiçbir şey açmadan önce çağrılır.
pub fn adopt_legacy_data(paths: &AppPaths) {
    for part in ["sohbet", "memory", "notlar", "veri/todos.json", "veri/web-todos.json", "tarayici-ayar.json"] {
        move_tree(&paths.root.join(part), &paths.data_dir.join(part));
    }
}
