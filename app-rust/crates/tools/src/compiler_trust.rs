//! Kullanıcının derlenmesine izin verdiği projeler (`data/compiler-trust.json`).
//!
//! Derleyici projenin kendi kodunu çalıştırır; izin bu yüzden projenin içinden okunmaz, yalnız kullanıcının
//! Minus'ta verdiği cevaptan doğar.

use serde_json::{Value, json};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("compiler-trust.json")
}

/// Aynı klasörün farklı yazımları (büyük/küçük harf, `\\?\`, kısayol) tek izne karşılık gelir.
pub(crate) fn normal(path: &Path) -> String {
    let text = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned();
    if cfg!(windows) { text.trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase() } else { text }
}

/// İzinli projeler. Dosya yoksa ya da bozuksa hiçbir projeye izin yoktur.
pub fn allowed(data_dir: &Path) -> Vec<PathBuf> {
    fs::read_to_string(file(data_dir))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| Some(v["projects"].as_array()?.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()))
        .unwrap_or_default()
}

/// Projeye izin verir ya da izni geri alır; kalan izinleri döner.
pub fn set(data_dir: &Path, project: &Path, allow: bool) -> io::Result<Vec<PathBuf>> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let key = normal(project);
    let mut projects = allowed(data_dir);
    projects.retain(|p| normal(p) != key);
    if allow {
        projects.push(project.to_path_buf());
    }
    minus_core::write_atomic(&file(data_dir), json!({ "projects": projects }).to_string().as_bytes())?;
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_allowed_until_the_user_says_so() {
        let data = std::env::temp_dir().join(format!("minus_izin_{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let project = data.join("Proje ığüş");
        fs::create_dir_all(&project).unwrap();
        assert!(allowed(&data).is_empty());
        set(&data, &project, true).unwrap();
        assert_eq!(set(&data, &project.join("."), true).unwrap().len(), 1, "aynı klasör bir kez yazılır");
        assert_eq!(normal(&allowed(&data)[0]), normal(&project));
        assert!(set(&data, &project, false).unwrap().is_empty() && allowed(&data).is_empty());
        fs::write(file(&data), "{bozuk").unwrap();
        assert!(allowed(&data).is_empty());
        let _ = fs::remove_dir_all(&data);
    }
}
