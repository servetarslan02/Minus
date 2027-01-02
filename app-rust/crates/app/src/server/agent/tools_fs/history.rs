//! Yazmadan ve komuttan önce geri alma kaydı tutar.

use super::*;

/// Süren sohbet turunun adı; tur yoksa boş.
pub(in super::super) fn turn_id(state: &AppState, sid: Option<&str>) -> String {
    sid.and_then(|sid| {
        let job = state.active_streams.locked().get(sid).cloned()?;
        let start = job.inner.locked().start_ts;
        Some(format!("{sid}:{start}"))
    })
    .unwrap_or_default()
}

/// Kabuk komutunu çalıştırır; değiştirdiği ve sildiği metin dosyaları geri alınabilir olur, bütün değişiklikler sonuca yazılır.
pub(in super::super) fn with_shell_history(state: &AppState, sid: Option<&str>, cwd: &Path, command: &str, run: impl FnOnce() -> ToolExecResult) -> ToolExecResult {
    static WATCH: std::sync::LazyLock<minus_tools::shell_watch::ShellWatch> = std::sync::LazyLock::new(Default::default);
    let Ok(root) = fs::canonicalize(cwd) else { return run() };
    let before = WATCH.before(&root, protected_path_filter());
    let named = NamedFiles::keep(cwd, command, Some(&root));
    let mut result = run();
    let history = crate::v4::system::global_file_history();
    let turn = turn_id(state, sid);
    let (_, changes) = before.after(&root, &turn, history, protected_path_filter());
    result.file_changes = file_changes::shell_changes(changes, &root, cwd);
    result.file_changes.extend(named.save(&turn));
    result
}

/// Komutun adıyla andığı dosya ve klasörlerin komuttan önceki içeriği.
pub(in super::super) struct NamedFiles(pub(super) Vec<(PathBuf, Vec<u8>)>);

impl NamedFiles {
    pub(super) const MAX_FILES: usize = 500;
    pub(super) const MAX_BYTES: u64 = 32 * 1024 * 1024;
    pub(super) const PATIENCE: std::time::Duration = std::time::Duration::from_millis(700);

    /// `watched` klasörünün altı ayrıca izlendiğinden atlanır. `None` ise komutun klasörü de saklanır (arka plan işi).
    pub(in super::super) fn keep(cwd: &Path, command: &str, watched: Option<&Path>) -> Self {
        let blocked = protected_path_filter();
        let mut wanted = super::chat::named_paths(command, cwd);
        if watched.is_none() {
            wanted.push(cwd.to_path_buf());
        }
        // Adıyla anılan dosyalar, klasör içeriklerinden önce saklanır.
        wanted.sort_by_key(|p| p.is_dir());
        let deadline = std::time::Instant::now() + Self::PATIENCE;
        let (mut kept, mut seen, mut bytes) = (Vec::new(), std::collections::HashSet::new(), 0u64);
        // Sürücünün kökü gezilmez.
        let mut stack: Vec<PathBuf> = wanted.into_iter().filter(|p| p.parent().is_some()).rev().collect();
        while let Some(path) = stack.pop() {
            if kept.len() >= Self::MAX_FILES || std::time::Instant::now() > deadline {
                break;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() {
                for entry in fs::read_dir(&path).into_iter().flatten().flatten() {
                    if ![".git", "node_modules", "target"].iter().any(|skip| entry.file_name() == *skip) {
                        stack.push(entry.path());
                    }
                }
                continue;
            }
            if !meta.is_file() || meta.len() > minus_tools::sandbox::FILE_HISTORY_MAX_BYTES || bytes + meta.len() > Self::MAX_BYTES || blocked(&path) {
                continue;
            }
            let Ok(real) = fs::canonicalize(&path) else { continue };
            if watched.is_some_and(|root| real.starts_with(root)) || !seen.insert(real) {
                continue;
            }
            if let Ok(content) = fs::read(&path) {
                bytes += meta.len();
                kept.push((path, content));
            }
        }
        Self(kept)
    }

    /// Komuttan sonra: değişen ve silinenlerin eski hâlini geçmişe yazar, arayüz için listeler.
    pub(in super::super) fn save(self, turn: &str) -> Vec<Value> {
        let (mut listed, mut edits) = (Vec::new(), Vec::new());
        for (path, old) in self.0 {
            let now = match fs::read(&path) {
                Ok(now) if now[..] == old[..] => continue,
                Ok(now) => Some(minus_tools::sandbox::content_fingerprint(&now)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => continue,
            };
            listed.push(json!({ "path": shown(&path), "kind": if now.is_some() { "modified" } else { "deleted" } }));
            edits.push((path, std::sync::Arc::from(old), now));
        }
        if !edits.is_empty() {
            crate::v4::system::global_file_history().record_outside_edits(turn, &edits);
        }
        listed
    }
}

/// Dosyayı geçmişe kaydederek yazar. Aynı sohbet turundaki düzenlemeler birlikte geri alınabilir.
pub(super) fn write_with_history(state: &AppState, sid: Option<&str>, path: &Path, content: &[u8]) -> std::io::Result<()> {
    let history = crate::v4::system::global_file_history();
    let turn = turn_id(state, sid);
    let taken = history.snapshot_before_turn_edit(path, &turn).unwrap_or_else(|e| {
        eprintln!("[tools_fs] dosya geçmişi kaydedilemedi ({}): {e}", shown(path));
        false
    });
    let written = write_atomic(path, content);
    if taken {
        match written {
            Ok(()) => history.record_written(path, content),
            Err(_) => history.discard_last(path),
        }
    }
    written
}
