//! Kabuk komutunu çalıştırır: çıktıyı akarken toplar, süre dolarsa arka plan işine çevirir.

use super::*;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

/// Komutun ve okuyucu iş parçacıklarının paylaştığı çıktı tamponları.
#[derive(Clone, Default)]
struct Output {
    all: Arc<Mutex<String>>,
    stdout: Arc<Mutex<String>>,
    stderr: Arc<Mutex<String>>,
    /// Komut arka plana alındıktan sonra yalnız ortak tampon dolar.
    promoted: Arc<AtomicBool>,
    cmdlet_error: Arc<AtomicBool>,
}

/// Çalışan komutun değişmeyen bilgileri.
struct Run<'a> {
    state_arc: Option<&'a Arc<AppState>>,
    sid: Option<&'a str>,
    cmd_str: &'a str,
    cwd: &'a Path,
    started: std::time::Instant,
    started_ms: i64,
    timeout_secs: u64,
}

pub(super) fn run_shell_command(
    state_arc: Option<&Arc<AppState>>,
    state: &AppState,
    sid: Option<&str>,
    args: &Value,
    started: std::time::Instant,
) -> ToolExecResult {
    let cmd_str = args
        .get("command")
        .or_else(|| args.get("cmd"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if cmd_str.is_empty() {
        return ToolExecResult::error_only("Hata: command boş".to_string(), started.elapsed().as_millis() as u64);
}
if let Err(reason) = guard::check_command(cmd_str) {
    return ToolExecResult::error_only(format!("Güvenlik engeli: {reason}"), started.elapsed().as_millis() as u64);
}
if let Some(error) = super::super::super::shell_host::too_long(cmd_str) {
    return ToolExecResult::error_only(error, started.elapsed().as_millis() as u64);
}
let cwd = match resolve_command_cwd(state, sid, args) {
    Ok(p) => p,
    Err(reason) => return ToolExecResult::error_only(reason, started.elapsed().as_millis() as u64),
};
let timeout_secs = args
    .get("timeout_secs")
    .and_then(|v| v.as_u64())
    .unwrap_or(60)
    .clamp(1, 60);
    let mut cmd = super::super::super::shell_host::command(cmd_str, &cwd, sid);
    let run = Run { state_arc, sid, cmd_str, cwd: &cwd, started, started_ms: now_ms(), timeout_secs };
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return ToolExecResult::error_only(format!("Çalıştırma hatası: {e}"), started.elapsed().as_millis() as u64),
    };
    let _ = minus_core::assign_shell_to_job(&child);
    let output = Output::default();
    let out_handle = child.stdout.take().map(|r| {
        let o = output.clone();
        std::thread::spawn(move || read_stdout(r, &o))
    });
    let err_handle = child.stderr.take().map(|r| {
        let o = output.clone();
        std::thread::spawn(move || read_stderr(r, &o))
    });

    let task_id = args.get("_task_id").and_then(|v| v.as_str()).unwrap_or("");
    let deadline = started + std::time::Duration::from_secs(timeout_secs);
    let Ok(exited_code) = wait_for_command(&mut child, deadline, task_id) else {
        let partial = trim_head_tail(output.all.locked().trim_end(), 4000);
        return ToolExecResult::error_only(
            format!("Komut kullanıcı tarafından durduruldu; süreçleri kapatıldı.\n{partial}").trim_end().to_string(),
            started.elapsed().as_millis() as u64,
        );
    };
    match exited_code {
        Some(exit_code) => finished(&run, child, exit_code, &output, out_handle, err_handle),
        None => keep_in_background(&run, child, &output, [out_handle, err_handle].into_iter().flatten().collect()),
    }
}

fn read_stdout(mut r: impl Read, o: &Output) {
        let (s_all, s_out, prom) = (&o.all, &o.stdout, &o.promoted);
    let mut buf = [0u8; 4096];
    let mut pending = Vec::new();
    loop {
        match r.read(&mut buf) {
            Ok(0) => {
                let tail = decode_ps_utf8_streaming(&mut pending, &[], true);
                if !tail.is_empty() {
                    bg_jobs::append_shared_output(s_all, &tail);
                    if !prom.load(Ordering::Relaxed) {
                        bg_jobs::append_shared_output(s_out, &tail);
                    }
                }
                break;
            }
            Ok(n) => {
                let txt = decode_ps_utf8_streaming(&mut pending, &buf[..n], false);
                if !txt.is_empty() {
                    bg_jobs::append_shared_output(s_all, &txt);
                    if !prom.load(Ordering::Relaxed) {
                        bg_jobs::append_shared_output(s_out, &txt);
                    }
                }
            }
            Err(_) => break,
        }
}
}

fn read_stderr(mut r: impl Read, o: &Output) {
        let (s_all, s_err, prom, failed) = (&o.all, &o.stderr, &o.promoted, &o.cmdlet_error);
    let mut buf = [0u8; 4096];
    let mut pending = Vec::new();
    let mut filter = hooks::PsErrorFilter::default();
    let mut first = true;
    while let Ok(n) = r.read(&mut buf) {
        let raw = decode_ps_utf8_streaming(&mut pending, &buf[..n], n == 0);
        let mut cleaned = filter.push(&raw);
        if n == 0 {
            cleaned.push_str(&filter.finish());
        }
        failed.store(filter.cmdlet_error, Ordering::Relaxed);
        // Baştaki boş satırlar tek başına [STDERR] başlığı açtırmaz.
        if !cleaned.is_empty() && !(first && cleaned.trim().is_empty()) {
            if first {
                bg_jobs::append_shared_output(s_all, "\n[STDERR]\n");
                first = false;
            }
            bg_jobs::append_shared_output(s_all, &cleaned);
            if !prom.load(Ordering::Relaxed) {
                bg_jobs::append_shared_output(s_err, &cleaned);
            }
        }
        if n == 0 {
            break;
        }
}
}

/// Süreç bitti; okuyucular kalan çıktıyı alsın diye kısa süre beklenir.
fn drain_readers(out_handle: Option<JoinHandle<()>>, err_handle: Option<JoinHandle<()>>) {
    let drain_deadline = std::time::Instant::now() + std::time::Duration::from_millis(2000);
    while std::time::Instant::now() < drain_deadline {
        let out_done = out_handle.as_ref().map(|h| h.is_finished()).unwrap_or(true);
        let err_done = err_handle.as_ref().map(|h| h.is_finished()).unwrap_or(true);
        if out_done && err_done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
}
if let Some(h) = out_handle && h.is_finished() { let _ = h.join(); }
if let Some(h) = err_handle && h.is_finished() { let _ = h.join(); }
}

/// Biten komutun sonucu: çıktı, çıkış kodu ve gerçek hata kararı.
fn finished(
    run: &Run<'_>,
    mut child: std::process::Child,
    exit_code: Option<i32>,
    output: &Output,
    out_handle: Option<JoinHandle<()>>,
    err_handle: Option<JoinHandle<()>>,
) -> ToolExecResult {
        let Run { cmd_str, started, .. } = *run;
        let (stdout_buf, stderr_buf, cmdlet_error) = (&output.stdout, &output.stderr, &output.cmdlet_error);
    let _ = child.wait();
    drain_readers(out_handle, err_handle);
    let duration_ms = started.elapsed().as_millis() as u64;
    let stdout_raw = stdout_buf.locked().trim_end().to_string();
    // `2>&1` hatayı çıktıya katar; kimlik satırları orada da gürültüdür. Başka çıktıya dokunulmaz.
    let stdout_raw = if cmd_str.contains(">&1") && stdout_raw.contains("+ FullyQualifiedErrorId") { hooks::strip_ps_error_noise(&stdout_raw) } else { stdout_raw };
    let stderr_raw = stderr_buf.locked().trim_end().to_string();
    // Cargo/git/npm gibi araclar ilerleme satirlarini (Compiling, Doc-tests vb.)
    // stderr'e yazar ama exit_code 0 doner; yalnizca sifirdan farkli cikis kodu
    // veya PowerShell'in non-terminating hata imzalari gercek hata sayilir.
    // İmza satırları metinden ayıklandığı için kararı süzgeç verir (bkz. hooks::PsErrorFilter).
    let ps_non_terminating_err = cmdlet_error.load(Ordering::Relaxed)
        || (!stderr_raw.contains("NativeCommandError") && stderr_raw.contains("ParserError"));
    let is_error = exit_code.unwrap_or(-1) != 0 || ps_non_terminating_err;
    let mut combined = String::new();
    if !stdout_raw.trim().is_empty() {
        combined.push_str(&stdout_raw);
}
if !stderr_raw.trim().is_empty() {
    if !combined.is_empty() {
        combined.push_str("\n[STDERR]\n");
    }
    combined.push_str(&stderr_raw);
}
if combined.is_empty() {
    combined = format!("(exit code: {})", exit_code.unwrap_or(-1));
}
let mut combined = trim_head_tail(&combined, 400_000);
if let Some(hint) = native_file_tool_hint(cmd_str) {
    combined.push_str("\n\n");
    combined.push_str(hint);
}
ToolExecResult {
    stdout: trim_head_tail(&stdout_raw, 12000),
    stderr: trim_head_tail(&stderr_raw, 6000),
    exit_code,
    is_error,
    duration_ms,
    // Tam metin dosyaya taşınıp modele bütçeli özet verilir (bkz. minus_agent::tool_output).
    combined,
    cached: false,
    file_changes: Vec::new(),
}
}

/// Süre sınırını aşan komut iptal edilmez, arka plan işi olur.
fn keep_in_background(run: &Run<'_>, child: std::process::Child, output: &Output, readers: Vec<JoinHandle<()>>) -> ToolExecResult {
        let Run { state_arc, sid, cmd_str, cwd, started, started_ms, timeout_secs } = *run;
        let (shared_out, stdout_buf, stderr_buf, promoted) = (&output.all, &output.stdout, &output.stderr, &output.promoted);
    promoted.store(true, Ordering::Relaxed);
    stdout_buf.locked().clear();
    stderr_buf.locked().clear();
    let (job_id, pid) = bg_jobs::promote_child_to_bg_job(
        state_arc,
        sid,
        cmd_str,
        cwd,
        child,
        shared_out.clone(),
        readers,
        started_ms,
    );
    let partial = shared_out.locked().trim_end().to_string();
    let msg = if partial.is_empty() {
        format!("Komut {} sn sınırını aştığı için iptal edilmeden arka plan işine ({}) dönüştürüldü (PID: {}). İş bitince sonuç kendiliğinden bildirilecektir.", timeout_secs, job_id, pid)
    } else {
        format!("Komut {} sn sınırını aştığı için iptal edilmeden arka plan işine ({}) dönüştürüldü (PID: {}). İş bitince sonuç kendiliğinden bildirilecektir.\nŞu ana kadarki çıktı:\n{}", timeout_secs, job_id, pid, trim_head_tail(&partial, 4000))
    };
    ToolExecResult::from_text(msg, started.elapsed().as_millis() as u64)
}
