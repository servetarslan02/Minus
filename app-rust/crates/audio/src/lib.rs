//! Yerel ses hattı (`minus-audio`):
//! - `whisper-server.exe` (STT) ve `audiocpp_server.exe` (TTS/VAD) yan süreç yönetimi (`ProcessSupervisor` ile)
//! - Akışlı canlı seslendirme için cümle sınırı ayırıcı (`SentenceStreamBuffer`)

use minus_core::{port_open, AppPaths, ProcessSupervisor};
use serde_json::{json, Value};
use std::{
    process::{Command, Stdio},
    sync::Arc,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const DEFAULT_WHISPER_PORT: u16 = 18082;
pub const DEFAULT_AUDIO_TTS_PORT: u16 = 18083;

pub fn start_whisper_server(
    paths: &AppPaths,
    supervisor: &Arc<ProcessSupervisor>,
    model_path: Option<&str>,
    port: u16,
) -> Value {
    if port_open(port) {
        return json!({ "ok": true, "already_running": true, "port": port });
    }
    if !paths.whisper_server_exe.exists() {
        return json!({
            "ok": false,
            "error": format!("whisper-server.exe bulunamadı: {}", paths.whisper_server_exe.display())
        });
    }
    let mut cmd = Command::new(&paths.whisper_server_exe);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
    if let Some(m) = model_path.filter(|s| !s.trim().is_empty()) {
        if !std::path::Path::new(m).is_file() {
            return json!({
                "ok": false,
                "error": format!("Whisper model dosyası bulunamadı: {m}")
            });
        }
        cmd.args(["-m", m]);
    }
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => {
            let pid = supervisor.register_child("whisper-server", child, true);
            json!({ "ok": true, "started": true, "pid": pid, "port": port })
        }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

pub fn start_audio_tts_server(
    paths: &AppPaths,
    supervisor: &Arc<ProcessSupervisor>,
    port: u16,
) -> Value {
    if port_open(port) {
        return json!({ "ok": true, "already_running": true, "port": port });
    }
    if !paths.audio_server_exe.exists() {
        return json!({
            "ok": false,
            "error": format!("audiocpp_server.exe bulunamadı: {}", paths.audio_server_exe.display())
        });
    }
    let mut cmd = Command::new(&paths.audio_server_exe);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    match cmd.spawn() {
        Ok(child) => {
            let pid = supervisor.register_child("audiocpp-server", child, true);
            json!({ "ok": true, "started": true, "pid": pid, "port": port })
        }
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

    fn find_sentence_boundary(&self) -> Option<usize> {
        let bytes = self.buf.as_bytes();
        for (i, ch) in self.buf.char_indices() {
            if matches!(ch, '.' | '!' | '?' | '\n') {
                let end = i + ch.len_utf8();
                let followed_by_space = if ch == '\n' {
                    true
                } else if end < bytes.len() {
                    matches!(bytes[end], b' ' | b'\n' | b'\r' | b'\t')
                } else {
                    false
                };
                let min_len = if ch == '.' { 6 } else { 2 };
                if followed_by_space && i >= min_len {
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
}
