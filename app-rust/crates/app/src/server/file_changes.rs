//! Aracın dosyalarda yaptığı değişikliği, aracı çalıştırmadan önce ve sonra bakarak bulur.
//! Arayüzdeki değişiklik listesi buna dayanır; modele giden metne karışmaz.
use super::*;
use minus_tools::file_watch::{folder_changes, folder_state, line_delta, FileChange, FolderState};
use std::collections::HashSet;
use std::time::SystemTime;

const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FOLDER_FILES: usize = 4000;
const FOLDER_BUDGET: Duration = Duration::from_millis(150);
/// Toplu kopyalama yüzlerce satırı listeye doldurmasın.
const MAX_REPORTED: usize = 200;

/// Gezmesi uzun süren klasörler: her komutta yeniden denenmez.
static TOO_BIG: std::sync::LazyLock<Mutex<HashSet<PathBuf>>> = std::sync::LazyLock::new(Default::default);

pub(super) enum Watch {
    Off,
    File { path: PathBuf, before: Option<Content> },
    Folder { root: PathBuf, before: FolderState },
}

#[derive(PartialEq)]
pub(super) enum Content {
    Text(String),
    /// Metin değil ya da çok büyük: yalnız boyutu ve değişme zamanı karşılaştırılır.
    Opaque(u64, Option<SystemTime>),
}

fn read_content(path: &Path) -> Option<Content> {
    let meta = fs::metadata(path).ok().filter(|m| m.is_file())?;
    let text = if meta.len() <= MAX_TEXT_BYTES { fs::read(path).ok().and_then(|b| TextEncoding::decode(&b)).map(|(t, _)| t) } else { None };
    Some(text.map_or_else(|| Content::Opaque(meta.len(), meta.modified().ok()), Content::Text))
}

impl Watch {
    pub(super) fn start(state: &AppState, sid: Option<&str>, tool: &str, args: &Value) -> Self {
        match tool {
            "write_file" | "edit_file" => {
                let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
                match resolve_and_confine_fs_path(state, sid, raw, true) {
                    Ok(path) if !raw.is_empty() => Watch::File { before: read_content(&path), path },
                    _ => Watch::Off,
                }
            }
            "powershell" => resolve_command_cwd(state, sid, args).ok().and_then(scan).map_or(Watch::Off, |(root, before)| Watch::Folder { root, before }),
            _ => Watch::Off,
        }
    }

    pub(super) fn finish(self) -> Vec<Value> {
        match self {
            Watch::Off => Vec::new(),
            Watch::File { path, before } => file_change(&path, before).into_iter().collect(),
            Watch::Folder { root, before } => match scan(root) {
                Some((_, after)) => folder_changes(&before, &after).into_iter().take(MAX_REPORTED).map(shell_change).collect(),
                None => Vec::new(),
            },
        }
    }
}

fn scan(root: PathBuf) -> Option<(PathBuf, FolderState)> {
    let mut too_big = TOO_BIG.lock().unwrap_or_else(|e| e.into_inner());
    if too_big.contains(&root) {
        return None;
    }
    match folder_state(&root, MAX_FOLDER_FILES, FOLDER_BUDGET) {
        Some(files) => Some((root, files)),
        None => {
            too_big.insert(root);
            None
        }
    }
}

fn file_change(path: &Path, before: Option<Content>) -> Option<Value> {
    let after = read_content(path);
    if before == after {
        return None;
    }
    let (added, removed) = match (&before, &after) {
        (Some(Content::Text(b)), Some(Content::Text(a))) => Some(line_delta(b, a)),
        (None, Some(Content::Text(a))) => Some((a.lines().count(), 0)),
        _ => None,
    }
    .unzip();
    let kind = match (&before, &after) {
        (None, _) => "created",
        (_, None) => "deleted",
        _ => "modified",
    };
    let snapshot = before.and_then(|_| crate::v4::system::global_file_history().last_version(path));
    Some(json!({ "path": shown(path), "kind": kind, "added": added, "removed": removed, "snapshot": snapshot }))
}

/// Komutun değiştirdiği dosyanın önceki hâli saklı değildir: satır sayısı yalnız yeni dosyada bilinir.
fn shell_change(change: FileChange) -> Value {
    match change {
        FileChange::Created(p) => file_change(&p, None).unwrap_or_else(|| json!({ "path": shown(&p), "kind": "created" })),
        FileChange::Modified(p) => json!({ "path": shown(&p), "kind": "modified" }),
        FileChange::Deleted(p) => json!({ "path": shown(&p), "kind": "deleted" }),
        FileChange::Renamed { from, to } => json!({ "path": shown(&to), "from": shown(&from), "kind": "renamed" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_reports_what_it_did_to_the_files() {
        let (state, root) = super::super::tests::make_test_state("degisiklik");
        let file = root.join("Ürün (1).txt");
        let run = |tool: &str, args: Value| {
            let watch = Watch::start(&state, None, tool, &args);
            let _ = try_exec_fs_tool(&state, tool, &args);
            watch.finish()
        };
        let path = file.to_string_lossy().to_string();

        let made = run("write_file", json!({ "path": path, "content": "bir\niki\nüç\n" }));
        assert_eq!((&made[0]["kind"], &made[0]["added"], &made[0]["removed"]), (&json!("created"), &json!(3), &json!(0)));
        assert!(made[0]["path"].as_str().unwrap().ends_with("Ürün (1).txt") && made[0]["snapshot"].is_null(), "{made:?}");

        let edited = run("edit_file", json!({ "path": path, "old_text": "bir\niki\nüç", "new_text": "bir\n2\nüç" }));
        assert_eq!((&edited[0]["kind"], &edited[0]["added"], &edited[0]["removed"]), (&json!("modified"), &json!(1), &json!(1)));
        let version = edited[0]["snapshot"].as_u64().expect("düzenlenen dosyanın önceki hâli saklı");
        let history = crate::v4::system::global_file_history();
        assert_eq!(history.content_at(&file, version).as_deref(), Some("bir\niki\nüç\n".as_bytes()));

        let over = run("write_file", json!({ "path": path, "content": "bir\n" }));
        assert_eq!((&over[0]["kind"], &over[0]["added"], &over[0]["removed"]), (&json!("modified"), &json!(0), &json!(2)));

        assert!(run("edit_file", json!({ "path": path, "old_text": "yok", "new_text": "x" })).is_empty(), "başarısız düzenleme değişiklik değildir");
        assert!(history.undo_to(&file, version).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "bir\niki\nüç\n");
        let _ = fs::remove_dir_all(root);
    }
}
