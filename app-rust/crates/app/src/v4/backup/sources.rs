//! Neyin yedekleneceğini belirler ve gizli değerleri maskeler.

use super::*;

pub(super) fn backups_dir(paths: &AppPaths) -> PathBuf {
    paths.data_dir.join("yedekler")
}

pub(super) fn live_path(paths: &AppPaths, name: &str) -> Option<PathBuf> {
    match name {
        CHATS => Some(paths.session_db.clone()),
        MEMORY => Some(paths.memory_db.clone()),
        _ => match name.split_once('/') {
            Some(("beceriler", file)) => inside(&paths.skills_dir, file),
            Some(("notlar", file)) => inside(&paths.notes_dir, file),
            _ => inside(&paths.data_dir, name),
        },
    }
}

/// Listeden okunan ad klasörün dışını gösteremez.
pub(super) fn inside(dir: &Path, name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty() && !name.contains([':', '\\']) && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)));
    plain.then(|| name.split('/').fold(dir.to_path_buf(), |path, part| path.join(part)))
}

pub(super) fn sources(paths: &AppPaths) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = [(CHATS, &paths.session_db), (MEMORY, &paths.memory_db)]
        .into_iter()
        .filter(|(_, path)| path.is_file())
        .map(|(name, path)| (name.to_string(), path.clone()))
        .collect();
    let data = &paths.data_dir;
    let mut folders = vec![
        (String::new(), data.clone(), false),
        ("veri/".into(), data.join("veri"), false),
        ("sohbet/".into(), data.join("sohbet"), false),
        ("memory/".into(), data.join("memory"), false),
        ("veri/session-todos/".into(), data.join("veri").join("session-todos"), true),
        ("beceriler/".into(), paths.skills_dir.clone(), true),
        ("notlar/".into(), paths.notes_dir.clone(), true),
    ];
    while let Some((folder, dir, deep)) = folders.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(file) = entry.file_name().into_string() else { continue };
            let (Ok(kind), name) = (entry.file_type(), format!("{folder}{file}")) else { continue };
            if kind.is_dir() && deep && file != "__pycache__" {
                folders.push((format!("{name}/"), entry.path(), true));
            }
            let extension = Path::new(&file).extension().unwrap_or_default().to_string_lossy().to_lowercase();
            // `rag-…` yeniden kurulan belge dizininin artıklarıdır.
            let wanted = deep || (KINDS.contains(&extension.as_str()) && !NEVER.contains(&file.as_str()) && !file.contains(".example.") && !file.starts_with("rag-"));
            if kind.is_file() && wanted && entry.path() != paths.session_db && entry.path() != paths.memory_db {
                found.push((name, entry.path()));
            }
        }
    }
    found.sort();
    found
}

pub(super) fn is_db(name: &str) -> bool {
    name.ends_with(".db")
}

/// Ayar dosyasındaki anahtarları maskeler; değişen değer sayısını döner.
pub(super) fn hide_secrets(value: &mut Value, secret: bool) -> usize {
    match value {
        Value::Object(map) => map.iter_mut().map(|(name, v)| {
            if matches!(name.as_str(), "args" | "url" | "command") && !secret {
                return mask_texts(v);
            }
            hide_secrets(v, secret || is_secret_name(name) || matches!(name.as_str(), "env" | "headers"))
        }).sum(),
        Value::Array(items) => items.iter_mut().map(|v| hide_secrets(v, secret)).sum(),
        Value::String(text) if secret && !text.is_empty() => {
            *text = MASK.into();
            1
        }
        _ => 0,
    }
}

pub(super) fn mask_texts(value: &mut Value) -> usize {
    match value {
        Value::Array(items) => items.iter_mut().map(mask_texts).sum(),
        Value::String(text) => {
            let clean = mask_secrets(text);
            let changed = usize::from(clean != *text);
            *text = clean;
            changed
        }
        _ => 0,
    }
}

/// Yedekte maskeli duran değerleri bugünkü dosyadan alır; orada da yoksa boş bırakır ve sayar.
pub(super) fn bring_secrets_back(saved: &mut Value, current: Option<&Value>) -> usize {
    match saved {
        Value::Object(map) => map.iter_mut().map(|(name, v)| bring_secrets_back(v, current.and_then(|c| c.get(name)))).sum(),
        Value::Array(items) => {
            let current = current.and_then(Value::as_array).filter(|c| c.len() == items.len());
            items.iter_mut().enumerate().map(|(i, v)| bring_secrets_back(v, current.map(|c| &c[i]))).sum()
        }
        Value::String(text) if text.contains(MASK) => match current.and_then(Value::as_str) {
            Some(now) => {
                *text = now.into();
                0
            }
            None => {
                *text = text.replace(MASK, "");
                1
            }
        },
        _ => 0,
    }
}
