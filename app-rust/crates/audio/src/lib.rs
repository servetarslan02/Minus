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

static WHISPER_START_LOCK: Mutex<()> = Mutex::new(());
static TTS_START_LOCK: Mutex<()> = Mutex::new(());

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const DEFAULT_WHISPER_PORT: u16 = 18082;
pub const DEFAULT_AUDIO_TTS_PORT: u16 = 18083;
pub const MAX_UNPUNCTUATED_CHARS: usize = 400;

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
        minus_core::invalidate_port_cache(port);
        if port_open(port) {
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

pub fn validate_audio_family(raw: &str) -> Result<String, String> {
    let fam = raw.trim();
    if fam.is_empty() {
        return Err("Audio.cpp için 'family' parametresi boş olamaz.".into());
    }
    if fam.starts_with('-') || fam.len() > 32 || !fam.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("Geçersiz Audio.cpp 'family' parametresi (yalnızca harf, rakam, '_' ve '-' kabul edilir).".into());
    }
    Ok(fam.to_string())
}

pub fn validate_audio_file_path(
    raw: &str,
    paths: &AppPaths,
    allowed_exts: &[&str],
    label: &str,
) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err(format!("Geçersiz {label} yolu."));
    }
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err(format!("{label} için ağ/UNC yollarına izin verilmez."));
    }
    let candidate = PathBuf::from(trimmed);
    if candidate.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("{label} yolunda üst dizin ('..') kullanımına izin verilmez."));
    }
    let ext_ok = candidate
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| allowed_exts.iter().any(|a| e.eq_ignore_ascii_case(a)))
        .unwrap_or(false);
    if !ext_ok {
        return Err(format!("{label} için izin verilmeyen dosya uzantısı."));
    }
    let mut roots: Vec<PathBuf> = vec![paths.data_dir.clone()];
    if let Some(p) = paths.whisper_server_exe.parent() {
        roots.push(p.to_path_buf());
    }
    if let Some(p) = paths.audio_server_exe.parent() {
        roots.push(p.to_path_buf());
    }
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        paths.data_dir.join(&candidate)
    };
    let canon = fs::canonicalize(&resolved).map_err(|_| format!("{label} bulunamadı veya erişilemiyor."))?;
    if !canon.is_file() {
        return Err(format!("{label} geçerli bir dosya değil."));
    }
    let inside_allowed = roots.iter().any(|root| {
        fs::canonicalize(root)
            .map(|r| canon.starts_with(&r))
            .unwrap_or(false)
    });
    if !inside_allowed {
        return Err(format!("{label} yalnızca Minus veri/model veya uygulama dizini altından yüklenebilir."));
    }
    Ok(canon)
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
    let _guard = WHISPER_START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    minus_core::invalidate_port_cache(port);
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
        match validate_audio_file_path(m, paths, &["bin", "gguf", "onnx"], "Whisper model dosyası") {
            Ok(p) => p,
            Err(err) => return json!({ "ok": false, "error": err }),
        }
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
    let _guard = TTS_START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    minus_core::invalidate_port_cache(port);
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
        let valid_cfg = match validate_audio_file_path(cfg, paths, &["json", "yaml", "yml", "toml"], "Audio.cpp config dosyası") {
            Ok(p) => p,
            Err(err) => return json!({ "ok": false, "error": err }),
        };
        extra_args.push("--config".into());
        extra_args.push(valid_cfg.to_string_lossy().to_string());
    } else if let Some(m) = model_path.map(str::trim).filter(|s| !s.is_empty()) {
        let valid_model = match validate_audio_file_path(m, paths, &["bin", "gguf", "onnx"], "Audio.cpp model dosyası") {
            Ok(p) => p,
            Err(err) => return json!({ "ok": false, "error": err }),
        };
        let fam = match validate_audio_family(family.unwrap_or("")) {
            Ok(f) => f,
            Err(err) => return json!({ "ok": false, "error": err }),
        };
        extra_args.push("--model".into());
        extra_args.push(valid_model.to_string_lossy().to_string());
        extra_args.push("--family".into());
        extra_args.push(fam);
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
        let mut last_ws_end: Option<usize> = None;
        let mut max_char_byte_end: Option<usize> = None;
        for (i, ch) in self.buf.char_indices() {
            char_count += 1;
            let end = i + ch.len_utf8();
            if ch.is_whitespace() && char_count <= MAX_UNPUNCTUATED_CHARS {
                last_ws_end = Some(end);
            }
            if char_count == MAX_UNPUNCTUATED_CHARS {
                max_char_byte_end = Some(end);
            }
            if matches!(ch, '.' | '!' | '?' | '\n') {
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
        if char_count >= MAX_UNPUNCTUATED_CHARS {
            return last_ws_end.or(max_char_byte_end);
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

    #[test]
    fn validate_audio_family_rejects_flags_and_accepts_clean_names() {
        assert_eq!(validate_audio_family("kokoro_v1").unwrap(), "kokoro_v1");
        assert_eq!(validate_audio_family("orpheus-3b").unwrap(), "orpheus-3b");
        assert!(validate_audio_family("").is_err());
        assert!(validate_audio_family("--host").is_err());
        assert!(validate_audio_family("kokoro --port 9999").is_err());
        assert!(validate_audio_family(&"a".repeat(33)).is_err());
    }

    #[test]
    fn validate_audio_file_path_blocks_traversal_unc_flags_and_bad_ext() {
        let paths = AppPaths::from_env();
        assert!(validate_audio_file_path("", &paths, &["bin"], "model").is_err());
        assert!(validate_audio_file_path("-m", &paths, &["bin"], "model").is_err());
        assert!(validate_audio_file_path(r"\\evil\share\m.bin", &paths, &["bin"], "model").is_err());
        assert!(validate_audio_file_path(r"..\secret.bin", &paths, &["bin"], "model").is_err());

        // İzinli kök (data_dir/models) altında geçerli .bin kabul, .exe reddedilmeli
        let test_dir = paths.data_dir.join("models");
        let _ = fs::create_dir_all(&test_dir);
        let ok_file = test_dir.join(format!("_minus_audio_test_{}.bin", std::process::id()));
        let bad_ext = test_dir.join(format!("_minus_audio_test_{}.exe", std::process::id()));
        let _ = fs::write(&ok_file, b"test");
        let _ = fs::write(&bad_ext, b"test");

        assert!(validate_audio_file_path(ok_file.to_str().unwrap(), &paths, &["bin", "gguf"], "model").is_ok());
        assert!(validate_audio_file_path(bad_ext.to_str().unwrap(), &paths, &["bin", "gguf"], "model").is_err());

        // İzinli kök dışındaki dosya reddedilmeli
        let outside = std::env::temp_dir().join(format!("_minus_audio_outside_{}.bin", std::process::id()));
        let _ = fs::write(&outside, b"test");
        assert!(validate_audio_file_path(outside.to_str().unwrap(), &paths, &["bin", "gguf"], "model").is_err());

        let _ = fs::remove_file(&ok_file);
        let _ = fs::remove_file(&bad_ext);
        let _ = fs::remove_file(&outside);
    }

    #[test]
    fn sentence_stream_buffer_bounds_long_unpunctuated_text() {
        let mut b = SentenceStreamBuffer::default();
        let long_text = "kelime ".repeat(90); // 630 karakter, noktalama yok
        let chunks = b.push(&long_text);
        assert!(!chunks.is_empty(), "Uzun noktalıksız metin parçalanmalı");
        assert!(chunks.iter().all(|c| c.chars().count() <= MAX_UNPUNCTUATED_CHARS));
        let rem = b.flush();
        assert!(rem.is_some());
    }
}
