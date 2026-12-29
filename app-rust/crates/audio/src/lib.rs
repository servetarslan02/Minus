//! Yerel ses hattı (`minus-audio`):
//! - `whisper-server.exe` (STT) ve `audiocpp_server.exe` (TTS/VAD) yan süreç yönetimi (`ProcessSupervisor` ile)
//! - Akışlı canlı seslendirme için cümle sınırı ayırıcı (`SentenceStreamBuffer`)

use minus_core::{port_open, AppPaths, ProcessSupervisor};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

static AUDIO_START_LOCK: Mutex<()> = Mutex::new(());

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const DEFAULT_WHISPER_PORT: u16 = 18082;
pub const DEFAULT_AUDIO_TTS_PORT: u16 = 18083;

fn read_log_tail(path: &Path, max_chars: usize) -> String {
    const MAX_READ_BYTES: u64 = 8192;
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return String::new();
    }
    let read_from = len.saturating_sub(MAX_READ_BYTES);
    if read_from > 0 && file.seek(SeekFrom::Start(read_from)).is_err() {
        return String::new();
    }
    let mut buf = Vec::with_capacity((len - read_from) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let txt = String::from_utf8_lossy(&buf);
    let trimmed = txt.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() > max_chars {
        chars[chars.len() - max_chars..].iter().collect()
    } else {
        trimmed.to_string()
    }
}

fn verify_spawned_server(
    mut child: Child,
    supervisor_name: &str,
    label: &str,
    port: u16,
    stderr_log: &Path,
    wait_ms: u64,
    supervisor: &Arc<ProcessSupervisor>,
) -> Value {
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    loop {
        if port_open(port) {
            minus_core::invalidate_port_cache(port);
            let pid = supervisor.register_child(supervisor_name, child, true);
            return json!({
                "ok": true,
                "started": true,
                "port_ready": true,
                "pid": pid,
                "port": port
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let tail = read_log_tail(stderr_log, 400);
                let detail = if tail.is_empty() {
                    format!("süreç hemen kapandı (çıkış kodu {:?})", status.code())
                } else {
                    format!("çıkış kodu {:?}: {}", status.code(), tail)
                };
                return json!({
                    "ok": false,
                    "started": false,
                    "port_ready": false,
                    "exit_code": status.code(),
                    "port": port,
                    "error": format!("{label} başlatılamadı ({detail})")
                });
            }
            Ok(None) => {}
            Err(e) => {
                let pid = supervisor.register_child(supervisor_name, child, true);
                return json!({
                    "ok": false,
                    "started": false,
                    "port_ready": false,
                    "pid": pid,
                    "port": port,
                    "error": format!("{label} durum kontrolü hatası: {e}")
                });
            }
        }
        if Instant::now() >= deadline {
            let pid = supervisor.register_child(supervisor_name, child, true);
            return json!({
                "ok": true,
                "started": true,
                "port_ready": false,
                "pid": pid,
                "port": port
            });
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn find_default_whisper_model(paths: &AppPaths) -> Option<PathBuf> {
    let mut candidates = vec![
        paths.data_dir.join("models").join("ggml-base.bin"),
        paths.data_dir.join("models").join("ggml-base.en.bin"),
        paths.data_dir.join("models").join("ggml-small.bin"),
        paths.data_dir.join("models").join("ggml-tiny.bin"),
    ];
    if let Some(bin_dir) = paths.whisper_server_exe.parent() {
        candidates.push(bin_dir.join("models").join("ggml-base.bin"));
        candidates.push(bin_dir.join("models").join("ggml-base.en.bin"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn start_whisper_server(
    paths: &AppPaths,
    supervisor: &Arc<ProcessSupervisor>,
    model_path: Option<&str>,
    port: u16,
) -> Value {
    if port == 0 {
        return json!({ "ok": false, "error": "Geçersiz Whisper portu (0)." });
    }
    let _guard = AUDIO_START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if port_open(port) {
        return json!({ "ok": true, "already_running": true, "port_ready": true, "port": port });
    }
    if !paths.whisper_server_exe.exists() {
        return json!({
            "ok": false,
            "error": format!("whisper-server.exe bulunamadı: {}", paths.whisper_server_exe.display())
        });
    }
    let resolved_model = if let Some(m) = model_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(m);
        if !p.is_file() {
            return json!({
                "ok": false,
                "error": format!("Whisper model dosyası bulunamadı: {m}")
            });
        }
        p
    } else if let Some(found) = find_default_whisper_model(paths) {
        found
    } else {
        return json!({
            "ok": false,
            "error": "Whisper model dosyası (.bin) bulunamadı. İsteğe 'model_path' ekleyin veya data\\models\\ggml-base.bin dosyasını yerleştirin."
        });
    };

    let _ = fs::create_dir_all(&paths.logs_dir);
    let log_path = paths.logs_dir.join("whisper-server.log");
    let stderr_stdio = fs::File::create(&log_path)
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());

    let mut cmd = Command::new(&paths.whisper_server_exe);
    cmd.args([
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "-m",
        &resolved_model.to_string_lossy(),
    ]);
    cmd.stdout(Stdio::null()).stderr(stderr_stdio);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => verify_spawned_server(
            child,
            "whisper-server",
            "Whisper STT",
            port,
            &log_path,
            1500,
            supervisor,
        ),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

pub fn start_audio_tts_server(
    paths: &AppPaths,
    supervisor: &Arc<ProcessSupervisor>,
    port: u16,
) -> Value {
    start_audio_tts_server_with_opts(paths, supervisor, port, None, None, None, false)
}

#[allow(clippy::too_many_arguments)]
pub fn start_audio_tts_server_with_opts(
    paths: &AppPaths,
    supervisor: &Arc<ProcessSupervisor>,
    port: u16,
    config_path: Option<&str>,
    model_path: Option<&str>,
    family: Option<&str>,
    use_ui: bool,
) -> Value {
    if port == 0 {
        return json!({ "ok": false, "error": "Geçersiz Audio.cpp TTS portu (0)." });
    }
    let _guard = AUDIO_START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if port_open(port) {
        return json!({ "ok": true, "already_running": true, "port_ready": true, "port": port });
    }
    if !paths.audio_server_exe.exists() {
        return json!({
            "ok": false,
            "error": format!("audiocpp_server.exe bulunamadı: {}", paths.audio_server_exe.display())
        });
    }

    let mut extra_args: Vec<String> = Vec::new();
    if let Some(cfg) = config_path.map(str::trim).filter(|s| !s.is_empty()) {
        if !Path::new(cfg).is_file() {
            return json!({
                "ok": false,
                "error": format!("Audio.cpp config dosyası bulunamadı: {cfg}")
            });
        }
        extra_args.push("--config".into());
        extra_args.push(cfg.into());
    } else if let Some(m) = model_path.map(str::trim).filter(|s| !s.is_empty()) {
        if !Path::new(m).is_file() {
            return json!({
                "ok": false,
                "error": format!("Audio.cpp model dosyası bulunamadı: {m}")
            });
        }
        let fam = family.map(str::trim).unwrap_or("");
        if fam.is_empty() {
            return json!({
                "ok": false,
                "error": "Audio.cpp için 'model_path' ile birlikte 'family' parametresi gereklidir."
            });
        }
        extra_args.push("--model".into());
        extra_args.push(m.into());
        extra_args.push("--family".into());
        extra_args.push(fam.into());
    } else if use_ui {
        extra_args.push("--ui".into());
    } else {
        let default_cfg = paths.data_dir.join("audiocpp-server.json");
        if default_cfg.is_file() {
            extra_args.push("--config".into());
            extra_args.push(default_cfg.to_string_lossy().to_string());
        } else {
            return json!({
                "ok": false,
                "error": "Audio.cpp başlatmak için config_path (veya data\\audiocpp-server.json), model_path + family ya da ui:true gereklidir."
            });
        }
    }

    let _ = fs::create_dir_all(&paths.logs_dir);
    let log_path = paths.logs_dir.join("audiocpp-server.log");
    let stderr_stdio = fs::File::create(&log_path)
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());

    let mut cmd = Command::new(&paths.audio_server_exe);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .args(&extra_args)
        .stdout(Stdio::null())
        .stderr(stderr_stdio);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => verify_spawned_server(
            child,
            "audiocpp-server",
            "Audio.cpp TTS",
            port,
            &log_path,
            1800,
            supervisor,
        ),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

/// Akışlı canlı seslendirme (Streaming Read-Aloud): LLM yanıt üretirken tamamlanan
/// her cümleyi gecikmesiz olarak TTS kuyruğuna çıkarır.
#[derive(Default, Debug)]
pub struct SentenceStreamBuffer {
    buf: String,
}

impl SentenceStreamBuffer {
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut ready = Vec::new();
        loop {
            let split_at = self.find_sentence_boundary();
            match split_at {
                Some(idx) => {
                    let s = self.buf[..idx].trim().to_string();
                    self.buf.drain(..idx);
                    if !s.is_empty() {
                        ready.push(s);
                    }
                }
                None => break,
            }
        }
        ready
    }

    pub fn flush(&mut self) -> Option<String> {
        let rem = self.buf.trim().to_string();
        self.buf.clear();
        if rem.is_empty() {
            None
        } else {
            Some(rem)
        }
    }

    fn is_common_abbreviation(prefix: &str) -> bool {
        let last_word = prefix
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '\''))
            .next_back()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_lowercase()
            .chars()
            .filter(|&c| c != '\u{0307}')
            .collect::<String>();
        matches!(
            last_word.as_str(),
            "dr" | "prof" | "doç" | "doc" | "av" | "vb" | "vs" | "ör" | "or" | "bkz" | "mr" | "mrs" | "ms" | "st" | "no" | "sn"
        )
    }

    fn find_sentence_boundary(&self) -> Option<usize> {
        let bytes = self.buf.as_bytes();
        let mut char_count = 0usize;
        for (i, ch) in self.buf.char_indices() {
            char_count += 1;
            if matches!(ch, '.' | '!' | '?' | '\n') {
                let end = i + ch.len_utf8();
                let followed_by_space = if ch == '\n' {
                    true
                } else if end < bytes.len() {
                    matches!(bytes[end], b' ' | b'\n' | b'\r' | b'\t')
                } else {
                    false
                };
                if !followed_by_space {
                    continue;
                }
                if ch == '.' {
                    // Üç nokta ("...") ve yaygın kısaltmalarda ("Dr. ", "vb. ") erken bölme yapma
                    if i > 0 && bytes[i - 1] == b'.' {
                        continue;
                    }
                    if char_count < 6 || Self::is_common_abbreviation(&self.buf[..i]) {
                        continue;
                    }
                    return Some(end);
                }
                if char_count >= 3 {
                    return Some(end);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_stream_buffer_yields_sentences_incrementally() {
        let mut b = SentenceStreamBuffer::default();
        assert!(b.push("Merhaba dünya").is_empty());
        let s1 = b.push(". İkinci cümle! ");
        assert_eq!(s1, vec!["Merhaba dünya.", "İkinci cümle!"]);
        assert_eq!(b.flush(), None);
    }

    #[test]
    fn sentence_stream_buffer_does_not_split_decimals_and_handles_short_exclamations() {
        let mut b = SentenceStreamBuffer::default();
        assert!(b.push("Toplam tutar 3.").is_empty());
        assert!(b.push("14 TL").is_empty());
        let out = b.push(". Evet! Tamam?\nSon satır");
        assert_eq!(out, vec!["Toplam tutar 3.14 TL.", "Evet!", "Tamam?"]);
        assert_eq!(b.flush().as_deref(), Some("Son satır"));
    }

    #[test]
    fn sentence_stream_buffer_keeps_abbreviations_and_ellipsis_intact() {
        let mut b = SentenceStreamBuffer::default();
        let out = b.push("Dr. Ahmet geldi. Elma, armut vb. meyveler... Neyse bitti. ");
        assert_eq!(
            out,
            vec![
                "Dr. Ahmet geldi.",
                "Elma, armut vb. meyveler... Neyse bitti."
            ]
        );
        assert_eq!(b.flush(), None);
    }

    #[test]
    fn read_log_tail_handles_large_file_and_port_zero_rejected() {
        let tmp = std::env::temp_dir().join(format!("minus_audio_tail_{}.log", std::process::id()));
        let mut content = "A".repeat(20_000);
        content.push_str("TAIL_OK");
        fs::write(&tmp, content).unwrap();
        let tail = read_log_tail(&tmp, 32);
        assert!(tail.ends_with("TAIL_OK"));
        assert!(tail.chars().count() <= 32);
        let _ = fs::remove_file(&tmp);

        let paths = AppPaths::from_env();
        let sup = Arc::new(ProcessSupervisor::new());
        assert_eq!(start_whisper_server(&paths, &sup, None, 0)["ok"], json!(false));
        assert_eq!(start_audio_tts_server(&paths, &sup, 0)["ok"], json!(false));
    }
}
