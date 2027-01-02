//! İşin sürecini başlatır ve çıktısını toplar.

use super::*;

pub(super) const POLL: Duration = Duration::from_millis(100);

/// Süreç çıktıktan sonra borularda kalan çıktının beklenme süresi. Alt süreç boruyu açık tutabilir, o yüzden sınırlıdır.
pub(super) const DRAIN: Duration = Duration::from_secs(2);

/// Yeni işin ilk sonucu: hemen çöken komut "çalışıyor" görünmesin, sunucunun yazdığı adres ayrı çağrı istemesin.
pub(super) const FIRST_LOOK: Duration = Duration::from_secs(3);

/// Çıktı bu kadar susunca ilk bakış biter.
pub(super) const FIRST_LOOK_QUIET: Duration = Duration::from_millis(600);

pub(super) const MAX_HELD_LINE_BYTES: usize = 4096;

pub(in super::super) fn append_shared_output(buf: &Arc<Mutex<String>>, chunk: &str) {
    if chunk.is_empty() {
        return;
    }
    let mut out = locked(buf);
    out.push_str(chunk);
    if out.len() > MAX_BG_OUTPUT_BYTES {
        let mut cut = out.len() - MAX_BG_OUTPUT_BYTES;
        while !out.is_char_boundary(cut) {
            cut += 1;
        }
        out.drain(..cut);
    }
}

/// stderr satır satır ayıklanır: PowerShell'in hata süsü parça sınırında bölünürse tanınmaz.
pub(super) fn spawn_pipe_reader<R: Read + Send + 'static>(mut reader: R, output: Arc<Mutex<String>>, is_stderr: bool) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let (mut undecoded, mut held, mut labeled) = (Vec::new(), String::new(), false);
        loop {
            let n = match reader.read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                read => read.unwrap_or(0),
            };
            let text = decode_ps_utf8_streaming(&mut undecoded, &buf[..n], n == 0);
            if is_stderr {
                held.push_str(&text);
                let ready = if n == 0 || held.len() > MAX_HELD_LINE_BYTES { held.len() } else { held.rfind('\n').map_or(0, |i| i + 1) };
                let lines: String = held.drain(..ready).collect();
                let cleaned = hooks::strip_ps_error_noise(&lines);
                if !cleaned.trim().is_empty() {
                    if !std::mem::replace(&mut labeled, true) {
                        append_shared_output(&output, "\n[STDERR]\n");
                    }
                    append_shared_output(&output, cleaned.trim_end());
                    append_shared_output(&output, "\n");
                }
            } else {
                append_shared_output(&output, &text);
            }
            if n == 0 {
                return;
            }
        }
    })
}

pub(super) fn tail_utf8_chars(s: &str, max_chars: usize) -> String {
    let Some((start, _)) = s.char_indices().rev().nth(max_chars.saturating_sub(1)).filter(|(start, _)| *start > 0) else {
        return s.to_string();
    };
    format!("...[önceki {} karakter kırpıldı]...\n{}", s[..start].chars().count(), &s[start..])
}

/// Süresi dolan kabuk komutunu arka plan işine çevirir; süreç kesilmez.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn promote_child_to_bg_job(
    state: Option<&Arc<AppState>>,
    sid: Option<&str>,
    command: &str,
    cwd: &Path,
    child: Child,
    output: Arc<Mutex<String>>,
    readers: Vec<JoinHandle<()>>,
    started_ms: i64,
) -> (String, u32) {
    let job = BgJob::track(state, sid, command, cwd, child, output, readers, started_ms);
    (job.id.clone(), job.pid)
}

pub(super) fn start_job(state_arc: Option<&Arc<AppState>>, state: &AppState, sid: Option<&str>, args: &Value) -> Result<Arc<BgJob>, String> {
    let command = text_arg(args, &["command", "cmd"]).ok_or("command gerekli")?;
    guard::check_command(command).map_err(|reason| format!("Güvenlik engeli: {reason}"))?;
    if let Some(error) = super::super::shell_host::too_long(command) {
        return Err(error);
    }
    let cwd = resolve_command_cwd(state, sid, args)?;
    // Sayım ile kayıt arasında başka iş açılmasın.
    static STARTING: Mutex<()> = Mutex::new(());
    let _starting = locked(&STARTING);
    if all_jobs().iter().filter(|j| j.is_running()).count() >= MAX_CONCURRENT_BG_JOBS {
        return Err(format!(
            "Eşzamanlı arka plan işi sınırına ({MAX_CONCURRENT_BG_JOBS}) ulaşıldı; önce bitenleri bekleyin veya stop_background_job ile durdurun."
        ));
    }
    // İşin değiştireceği dosyaların eski hâli iş bitince geçmişe yazılır.
    let kept = super::super::tools_fs::NamedFiles::keep(&cwd, command, None);
    let turn = super::super::tools_fs::turn_id(state, sid);
    let mut child = super::super::shell_host::command(command, &cwd, sid).spawn().map_err(|e| format!("Başlatma hatası: {e}"))?;
    // Sıra önemlidir: önce uygulamanın işi, sonra bu işin kendi alt işi. Ters sırada alt iş
    // uygulamanınkinin üstü olur ve kapatılınca bütün süreçleri götürür.
    let _ = minus_core::assign_child_to_global_job(&child);
    let output = Arc::new(Mutex::new(String::new()));
    let readers = [
        child.stdout.take().map(|pipe| spawn_pipe_reader(pipe, output.clone(), false)),
        child.stderr.take().map(|pipe| spawn_pipe_reader(pipe, output.clone(), true)),
    ];
    let job = BgJob::track(state_arc, sid, command, &cwd, child, output, readers.into_iter().flatten().collect(), now_ms());
    let running = job.clone();
    std::thread::spawn(move || {
        drop(running.finished.wait_while(locked(&running.state), |s| s.status == Status::Running));
        kept.save(&turn);
    });
    Ok(job)
}
