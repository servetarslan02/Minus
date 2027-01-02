//! Açılışta bozuk sohbet ya da hafıza veritabanını onarır: bozuk dosya silinmez, kenara alınır ve son sağlam yedek
//! yerine konur.

use super::*;

const HEADER: &[u8] = b"SQLite format 3\0";

/// İçinde bir şey olup SQLite başlığıyla başlamayan dosya. Açılamayan dosyaya dokunulmaz.
fn is_broken(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = File::open(path).and_then(|f| io::Read::read_to_end(&mut io::Read::take(f, HEADER.len() as u64), &mut head));
    read.is_ok() && !head.is_empty() && head != HEADER
}

fn move_aside(path: &Path) -> io::Result<PathBuf> {
    let stamp = now_ms();
    let aside = |suffix: &str| PathBuf::from(format!("{}{suffix}.bozuk-{stamp}", path.display()));
    // Yan dosyalar yeni veritabanına uygulanmasın.
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", path.display()));
        if side.exists() {
            fs::rename(&side, aside(suffix))?;
        }
    }
    fs::rename(path, aside(""))?;
    Ok(aside(""))
}

/// Veritabanlarını hiçbir şey açmadan önce çağrılır.
pub fn heal_broken_dbs(paths: &AppPaths) {
    for (part, path) in [("chats", &paths.session_db), ("memory", &paths.memory_db)] {
        if !is_broken(path) {
            continue;
        }
        let aside = match move_aside(path) {
            Ok(aside) => aside,
            Err(e) => {
                eprintln!("[minus] bozuk veritabanı kenara alınamadı ({}): {e}", path.display());
                continue;
            }
        };
        eprintln!("[minus] veritabanı bozuktu, kenara alındı: {}", aside.display());
        match restore(paths, "", Some(&[part.to_string()])) {
            Ok(report) => eprintln!("[minus] son yedekten geri getirildi: {}", report["backup"]),
            Err(e) => eprintln!("[minus] yedekten geri getirilemedi, boş başlanıyor: {e}"),
        }
    }
}
