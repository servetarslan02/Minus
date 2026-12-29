//! Windows OS Sandbox (`Low/Medium/High`), `file_history` (undo/diff),
//! Git entegrasyonu ve Computer Use politika katmanı (adım bütçesi + acil durdurma).

use minus_core::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Mutex,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SandboxPolicy {
    pub mode: SandboxMode,
    pub allowed_write_root: Option<PathBuf>,
    pub allow_egress: bool,
    pub timeout_secs: u64,
    pub max_memory_mb: usize,
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self {
            mode: SandboxMode::Medium,
            allowed_write_root: None,
            allow_egress: true,
            timeout_secs: 60,
            max_memory_mb: 2048,
        }
    }
}

fn resolve_normalized_path(path: &Path) -> PathBuf {
    use std::path::Component;
    // Bileşenleri kökten itibaren adım adım birleştir; mevcut her ara klasörü
    // `..` çözümlemesinden ÖNCE canonicalize ederek symlink/junction + `..` kaçışını engelle.
    let mut cur = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if cur.exists()
                    && let Ok(canon) = fs::canonicalize(&cur)
                {
                    cur = canon;
                }
                if !cur.pop() {
                    cur.push(comp.as_os_str());
                }
            }
            Component::Normal(s) => {
                cur.push(s);
                if cur.exists()
                    && let Ok(canon) = fs::canonicalize(&cur)
                {
                    cur = canon;
                }
            }
        }
    }
    cur
}

/// Yüksek sandbox modunda yalnızca izinli çalışma klasörüne yazmaya izin verir.
/// Kırık symlink, NUL baytı ve NTFS Alternate Data Stream (`:`) kaçışlarını reddeder.
pub fn validate_write_path(policy: &SandboxPolicy, target: &Path) -> Result<(), String> {
    if policy.mode != SandboxMode::High {
        return Ok(());
    }
    let Some(root) = &policy.allowed_write_root else {
        return Err("Yüksek sandbox modunda izinli çalışma klasörü tanımlı değil.".into());
    };
    let raw_str = target.to_string_lossy();
    if raw_str.contains('\0') {
        return Err("Sandbox ihlali: hedef yol NUL karakteri içeremez.".into());
    }
    // Windows sürücü harfi (C:) dışındaki ':' NTFS Alternate Data Stream kaçışını engelle
    for comp in target.components() {
        if let std::path::Component::Normal(s) = comp
            && s.to_string_lossy().contains(':')
        {
            return Err("Sandbox ihlali: NTFS Alternate Data Stream (':') izinli değil.".into());
        }
    }
    // Hedefin kendisi veya ara klasörlerinden biri kırık (dangling) symlink ise reddet
    let mut probe = Some(target);
    while let Some(p) = probe {
        if let Ok(meta) = fs::symlink_metadata(p)
            && meta.file_type().is_symlink()
            && !p.exists()
        {
            return Err(format!(
                "Sandbox ihlali: '{}' kırık sembolik bağdır.",
                p.display()
            ));
        }
        if p.exists() {
            break;
        }
        probe = p.parent();
    }
    let root_canon = resolve_normalized_path(root);
    let target_canon = resolve_normalized_path(target);
    if !target_canon.starts_with(&root_canon) {
        return Err(format!(
            "Sandbox ihlali: '{}' izinli klasör ('{}') dışında.",
            target.display(),
            root.display()
        ));
    }
    Ok(())
}

type SnapshotHistoryMap = HashMap<PathBuf, Vec<(i64, Vec<u8>)>>;

/// Her araç düzenlemesinden önce zstd-sıkıştırılmış anlık görüntü alır ve tek tıkla geri alma (`undo`) sağlar.
/// Bellek sınırları: dosya başına en fazla 2 MiB ham boyut, 10 sürüm, toplamda en fazla 64 takip edilen dosya.
#[derive(Default)]
pub struct FileHistory {
    snapshots: Mutex<SnapshotHistoryMap>,
}

pub const FILE_HISTORY_MAX_BYTES: u64 = 2 * 1024 * 1024;
const FILE_HISTORY_MAX_VERSIONS: usize = 10;
const FILE_HISTORY_MAX_FILES: usize = 64;

impl FileHistory {
    pub fn snapshot_before_edit(&self, path: &Path) -> Result<bool, String> {
        let sym_meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.to_string()),
        };
        if sym_meta.file_type().is_symlink() {
            return Err("Sembolik bağ (symlink) için snapshot alınamaz.".into());
        }
        if !sym_meta.is_file() {
            return Ok(false);
        }
        if sym_meta.len() > FILE_HISTORY_MAX_BYTES {
            return Ok(false);
        }
        let content = fs::read(path).map_err(|e| e.to_string())?;
        let compressed = zstd::bulk::compress(&content, 3).map_err(|e| e.to_string())?;
        let key = resolve_normalized_path(path);
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(&key) && map.len() >= FILE_HISTORY_MAX_FILES
            && let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, vers)| vers.last().map(|(ts, _)| *ts).unwrap_or(0))
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            }
        let entry = map.entry(key).or_default();
        if entry.len() >= FILE_HISTORY_MAX_VERSIONS {
            entry.remove(0);
        }
        entry.push((now_ms(), compressed));
        Ok(true)
    }

    pub fn undo_last_edit(&self, path: &Path) -> Result<bool, String> {
        use std::sync::atomic::AtomicU64;
        static UNDO_SEQ: AtomicU64 = AtomicU64::new(0);

        if let Ok(meta) = fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            return Err("Sembolik bağ (symlink) üzerine geri alma yapılamaz.".into());
        }
        let peeked = {
            let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
            let norm = resolve_normalized_path(path);
            let key = if map.contains_key(&norm) {
                norm
            } else {
                path.to_path_buf()
            };
            map.get(&key)
                .and_then(|v| v.last().cloned())
                .map(|(ts, bytes)| (key, ts, bytes))
        };
        let Some((key, expected_ts, compressed)) = peeked else {
            return Ok(false);
        };
        let raw = zstd::stream::decode_all(&compressed[..]).map_err(|e| e.to_string())?;
        let seq = UNDO_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            ".{}.undo.{}.{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
            std::process::id(),
            seq
        );
        let tmp = path.with_file_name(tmp_name);
        fs::write(&tmp, &raw).map_err(|e| e.to_string())?;
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
            fs::write(path, raw).map_err(|e| e.to_string())?;
        }
        // Yalnızca disk yazımı başarıyla tamamlandıktan sonra snapshot yığından düşürülür.
        let mut map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(vers) = map.get_mut(&key) {
            if vers.last().is_some_and(|(ts, _)| *ts == expected_ts) {
                vers.pop();
            }
            if vers.is_empty() {
                map.remove(&key);
            }
        }
        Ok(true)
    }

    pub fn latest_snapshot(&self, path: &Path) -> Option<String> {
        let compressed = {
            let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
            let norm = resolve_normalized_path(path);
            map.get(&norm)
                .or_else(|| map.get(path))
                .and_then(|v| v.last())
                .map(|(_, bytes)| bytes.clone())
        }?;
        let raw = zstd::stream::decode_all(&compressed[..]).ok()?;
        String::from_utf8(raw).ok()
    }

    pub fn snapshot_count(&self, path: &Path) -> usize {
        let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let norm = resolve_normalized_path(path);
        map.get(&norm)
            .or_else(|| map.get(path))
            .map(|v| v.len())
            .unwrap_or(0)
    }

    pub fn list_snapshots(&self) -> Vec<Value> {
        let map = self.snapshots.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<(i64, Value)> = map
            .iter()
            .filter_map(|(path, vers)| {
                let last_ts = vers.last()?.0;
                Some((
                    last_ts,
                    json!({
                        "path": path.to_string_lossy(),
                        "count": vers.len(),
                        "last_ts_ms": last_ts
                    }),
                ))
            })
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.0));
        items.into_iter().map(|(_, v)| v).collect()
    }
}

/// Proje klasörü için güvenli salt-okunur Git yardımcıları (`status`, `diff`, `log`, `branch`, `show`, `rev-parse`).
/// Yazma/yapılandırma enjeksiyon bayraklarını (`-c`, `-D`, `--delete`, `--force`, vb.) reddeder.
pub fn run_git_readonly(repo_dir: &Path, args: &[&str]) -> Value {
    const ALLOWED_SUBCOMMANDS: &[&str] = &["status", "diff", "log", "branch", "show", "rev-parse"];
    let Some(first) = args.first().copied() else {
        return json!({ "ok": false, "error": "Git alt komutu gerekli." });
    };
    if !ALLOWED_SUBCOMMANDS.contains(&first) {
        return json!({
            "ok": false,
            "error": format!("Güvenlik engeli: '{first}' salt-okunur git izin listesinde değil.")
        });
    }
    for &arg in &args[1..] {
        let low = arg.to_ascii_lowercase();
        let forbidden = matches!(
            low.as_str(),
            "-c" | "-d"
                | "-m"
                | "-f"
                | "--delete"
                | "--force"
                | "--move"
                | "--copy"
                | "--edit-description"
                | "--output"
                | "--no-index"
                | "--ext-diff"
                | "--textconv"
        ) || low.starts_with("--config-env")
            || low.starts_with("--exec-path")
            || low.starts_with("--git-dir")
            || low.starts_with("--work-tree")
            || low.starts_with("--output=")
            || low.starts_with("--upload-pack")
            || low.starts_with("--receive-pack")
            || (arg.starts_with("-c") && arg.len() > 2 && arg.contains('='))
            || (arg.starts_with("-C") && arg.len() > 2)
            || arg == "-D"
            || arg == "-M"
            || arg == "-C";
        if forbidden {
            return json!({
                "ok": false,
                "error": format!("Güvenlik engeli: '{arg}' bayrağı salt-okunur git modunda yasaktır.")
            });
        }
    }
    if first == "branch" {
        let mut saw_list_mode = false;
        for &arg in &args[1..] {
            if matches!(arg, "--list" | "-l" | "--contains" | "--no-contains" | "--points-at") {
                saw_list_mode = true;
                continue;
            }
            if !arg.starts_with('-') && !saw_list_mode {
                return json!({
                    "ok": false,
                    "error": format!("Güvenlik engeli: 'git branch {arg}' yeni dal oluşturabileceği için salt-okunur modda yasaktır.")
                });
            }
        }
    }
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(repo_dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(out) => json!({
            "ok": out.status.success(),
            "exit_code": out.status.code(),
            "stdout": String::from_utf8_lossy(&out.stdout).to_string(),
            "stderr": String::from_utf8_lossy(&out.stderr).to_string(),
        }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

/// Computer Use politika katmanı: adım bütçesi + anında acil durdurma kilidi.
pub struct ComputerUsePolicy {
    max_steps: u32,
    used_steps: AtomicU32,
    emergency_stopped: AtomicBool,
}

impl ComputerUsePolicy {
    pub fn new(max_steps: u32) -> Self {
        Self {
            max_steps: max_steps.max(1),
            used_steps: AtomicU32::new(0),
            emergency_stopped: AtomicBool::new(false),
        }
    }

    pub fn trigger_emergency_stop(&self) {
        self.emergency_stopped.store(true, Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.used_steps.store(0, Ordering::SeqCst);
        self.emergency_stopped.store(false, Ordering::SeqCst);
    }

    pub fn consume_step(&self, action: &str) -> Result<u32, String> {
        if self.emergency_stopped.load(Ordering::SeqCst) {
            return Err("Computer Use acil durdurma ile kesildi.".into());
        }
        match self.used_steps.try_update(Ordering::SeqCst, Ordering::SeqCst, |cur| {
            if cur < self.max_steps {
                Some(cur + 1)
            } else {
                None
            }
        }) {
            Ok(prev) => Ok(prev + 1),
            Err(_) => Err(format!(
                "Computer Use adım bütçesi ({}) aşıldı ('{action}' engellendi).",
                self.max_steps
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_sandbox_blocks_writes_outside_working_dir() {
        let root = std::env::temp_dir().join(format!("jarvis_sbx_{}", std::process::id()));
        let _ = fs::create_dir_all(&root);
        let policy = SandboxPolicy {
            mode: SandboxMode::High,
            allowed_write_root: Some(root.clone()),
            ..Default::default()
        };
        assert!(validate_write_path(&policy, &root.join("ok.txt")).is_ok());
        assert!(validate_write_path(&policy, &root.join("yeni_alt").join("ic").join("ok.txt")).is_ok());
        assert!(validate_write_path(&policy, &root.join("yeni_alt").join("..").join("ok.txt")).is_ok());
        assert!(validate_write_path(&policy, &root.join("yeni_alt").join("..").join("..").join("kacis.txt")).is_err());
        assert!(validate_write_path(&policy, Path::new("C:\\Windows\\System32\\bad.txt")).is_err());
        // P0-1 regresyon: NTFS ADS ':' ve NUL engellenmeli
        assert!(validate_write_path(&policy, &root.join("ok.txt:evil")).is_err());
        // P0-2 regresyon: run_git_readonly yazma/enjeksiyon komutlarını reddetmeli
        assert_eq!(run_git_readonly(&root, &["reset", "--hard"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["-c", "core.pager=calc", "log"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "-D", "main"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["branch", "yeni_dal"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["diff", "--output", "evil.txt"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["diff", "--no-index", "NUL", "secret.txt"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["diff", "--ext-diff"])["ok"], json!(false));
        assert_eq!(run_git_readonly(&root, &["log", "-ccore.pager=calc"])["ok"], json!(false));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn file_history_snapshots_and_restores_original() {
        let p = std::env::temp_dir().join(format!("jarvis_hist_{}.txt", std::process::id()));
        let original = "eski icerik ".repeat(200);
        fs::write(&p, &original).unwrap();
        let hist = FileHistory::default();
        assert!(hist.snapshot_before_edit(&p).unwrap());
        {
            let norm = resolve_normalized_path(&p);
            let map = hist.snapshots.lock().unwrap();
            let comp_len = map.get(&norm).unwrap()[0].1.len();
            assert!(comp_len < original.len() / 5, "zstd must shrink repeated text ({comp_len} vs {})", original.len());
        }
        fs::write(&p, "yeni icerik").unwrap();
        assert!(hist.undo_last_edit(&p).unwrap());
        assert_eq!(fs::read_to_string(&p).unwrap(), original);
        assert_eq!(hist.snapshot_count(&p), 0);
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn file_history_preserves_snapshot_on_failed_undo_and_supports_non_utf8() {
        let dir = std::env::temp_dir().join(format!("jarvis_hist_rollback_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("binary.dat");
        let raw_bytes: Vec<u8> = vec![0xFF, 0xFE, 0x00, 0x42, 0x80, 0x99];
        fs::write(&p, &raw_bytes).unwrap();
        let hist = FileHistory::default();
        assert!(hist.snapshot_before_edit(&p).unwrap());
        assert_eq!(hist.snapshot_count(&p), 1);
        // Hedef bir dizine dönüştürüldüğünde yazma başarısız olur ama snapshot kaybolmamalıdır
        fs::remove_file(&p).unwrap();
        fs::create_dir(&p).unwrap();
        assert!(hist.undo_last_edit(&p).is_err());
        assert_eq!(hist.snapshot_count(&p), 1);
        // Dizin kaldırıldığında aynı snapshot başarıyla geri yüklenebilmelidir
        fs::remove_dir(&p).unwrap();
        assert!(hist.undo_last_edit(&p).unwrap());
        assert_eq!(fs::read(&p).unwrap(), raw_bytes);
        assert_eq!(hist.snapshot_count(&p), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn computer_use_enforces_step_budget_and_emergency_stop() {
        let pol = ComputerUsePolicy::new(2);
        assert_eq!(pol.consume_step("click").unwrap(), 1);
        assert_eq!(pol.consume_step("type").unwrap(), 2);
        assert!(pol.consume_step("click").is_err());
        pol.reset();
        pol.trigger_emergency_stop();
        assert!(pol.consume_step("click").is_err());
    }
}
