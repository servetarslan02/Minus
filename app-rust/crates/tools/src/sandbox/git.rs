//! Git'i yalnız okuma için güvenli çalıştırır.

use super::*;

/// Proje klasörü için güvenli salt-okunur Git yardımcıları (`status`, `diff`, `log`, `branch`, `show`, `rev-parse`).
/// Yazma/yapılandırma enjeksiyon bayraklarını (`-c`, `-D`, `--delete`, `--force`, vb.) reddeder.
pub fn run_git_readonly(repo_dir: &Path, args: &[&str]) -> Value {
    const ALLOWED_SUBCOMMANDS: &[&str] = &["status", "diff", "log", "branch", "show", "rev-parse"];
    let Some(first) = args.first().copied() else {
        return minus_core::fail("Git alt komutu gerekli.");
    };
    if !ALLOWED_SUBCOMMANDS.contains(&first) {
        return minus_core::fail(format!("Güvenlik engeli: '{first}' salt-okunur git izin listesinde değil."));
    }
    if let Err(refusal) = check_git_args(first, &args[1..]) {
        return minus_core::fail(refusal);
    }
    let mut cmd = readonly_command(repo_dir, first, &args[1..]);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return minus_core::fail(e.to_string()),
    };
    let out_t = minus_core::drain_limited(child.stdout.take(), MAX_GIT_OUTPUT_BYTES);
    let err_t = minus_core::drain_limited(child.stderr.take(), MAX_GIT_OUTPUT_BYTES);
    let status = minus_core::wait_with_deadline(&mut child, std::time::Duration::from_secs(20))
        .map_err(|e| e.map_or_else(|| "git komutu 20 sn zaman aşımına uğradı.".to_string(), |e| e.to_string()));
    let (stdout_buf, out_trunc) = out_t.join().unwrap_or_default();
    let (stderr_buf, _err_trunc) = err_t.join().unwrap_or_default();
    let status = match status {
        Ok(status) => status,
        Err(e) => return minus_core::fail(e),
    };
    json!({
        "ok": status.success(),
        "exit_code": status.code(),
        "stdout": String::from_utf8_lossy(&stdout_buf).to_string(),
        "stderr": String::from_utf8_lossy(&stderr_buf).to_string(),
        "truncated": out_trunc,
    })
}

/// Yazma ya da ayar enjeksiyonu yapabilen bayrak mı.
fn is_forbidden_flag(arg: &str) -> bool {
        let low = arg.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "-c" | "-d"
            | "-m"
            | "-f"
            | "-u"
            | "--delete"
            | "--force"
            | "--move"
            | "--copy"
            | "--edit-description"
            | "--output"
            | "--no-index"
            | "--ext-diff"
            | "--textconv"
            | "--set-upstream-to"
            | "--unset-upstream"
            | "--track"
            | "--no-track"
    ) || low.starts_with("--config-env")
        || low.starts_with("--exec-path")
        || low.starts_with("--git-dir")
        || low.starts_with("--work-tree")
        || low.starts_with("--output=")
        || low.starts_with("--upload-pack")
        || low.starts_with("--receive-pack")
        || low.starts_with("--set-upstream-to=")
        || low.starts_with("--unset-upstream")
        || low.starts_with("--track=")
        || low.starts_with("--del")
        || low.starts_with("--forc")
        || low.starts_with("--mov")
        || low.starts_with("--cop")
        || (arg.starts_with("-c") && arg.len() > 2 && arg.contains('='))
        || (arg.starts_with("-C") && arg.len() > 2)
        || arg == "-D"
        || arg == "-M"
        || arg == "-C"
}

fn check_git_args(first: &str, rest: &[&str]) -> Result<(), String> {
    if let Some(arg) = rest.iter().find(|arg| is_forbidden_flag(arg)) {
        return Err(format!("Güvenlik engeli: '{arg}' bayrağı salt-okunur git modunda yasaktır."));
    }
    if first == "branch" {
        let mut saw_list_mode = false;
        for &arg in rest {
            if matches!(arg, "--list" | "-l" | "--contains" | "--no-contains" | "--points-at") {
                saw_list_mode = true;
                continue;
            }
            if !arg.starts_with('-') && !saw_list_mode {
                return Err(format!("Güvenlik engeli: 'git branch {arg}' yeni dal oluşturabileceği için salt-okunur modda yasaktır."));
            }
        }
    }
    Ok(())
}

/// Kanca, sayfalayıcı, ağ ve dış araçları kapatılmış git komutu.
fn readonly_command(repo_dir: &Path, first: &str, rest: &[&str]) -> Command {
    let null_cfg = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut cmd = Command::new("git");
    cmd.args([
        "--no-pager",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.pager=",
        "-c",
        "protocol.allow=never",
        "-c",
        "core.hooksPath=",
        "-c",
        "core.sshCommand=false",
        "-c",
        "credential.helper=",
    ])
    .arg(first);
    if matches!(first, "diff" | "show" | "log") {
        cmd.args(["--no-ext-diff", "--no-textconv"]);
    }
    cmd.args(rest)
    .current_dir(repo_dir)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", null_cfg)
    .env_remove("GIT_EXTERNAL_DIFF")
    .env_remove("GIT_DIFF_OPTS")
    .env("GIT_PAGER", "")
    .env("PAGER", "")
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
    }
    cmd
}

const MAX_GIT_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
