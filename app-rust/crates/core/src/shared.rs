//! Her yerde aynı biçimde yapılan küçük işlerin tek kaynağı.

use std::sync::{Mutex, MutexGuard};

/// Alt süreç açılırken konsol penceresi görünmesin (`CREATE_NO_WINDOW`).
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Kullanıcının ev klasörü (`USERPROFILE`, yoksa `HOME`).
pub fn home_var() -> Result<String, std::env::VarError> {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
}

/// Akışa yazılan tek bir olay satırı.
pub fn sse_data(event: impl std::fmt::Display) -> String {
    format!("data: {event}\n\n")
}

/// Bir iş parçacığı kilidi tutarken çökse de veri kullanılmaya devam eder.
pub trait Locked<T> {
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T> Locked<T> for Mutex<T> {
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Bu bilgisayardaki bir hizmetin kök adresi.
pub fn local_url(port: impl std::fmt::Display) -> String {
    format!("http://127.0.0.1:{port}")
}

/// Bir anın 1970'ten beri geçen süresi; daha eski anlar sıfır sayılır.
pub fn since_epoch(time: std::time::SystemTime) -> std::time::Duration {
    time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
}

/// Başarısız bir işin gövdesi; her uç ve araç aynı biçimi döndürür.
pub fn fail(error: impl serde::Serialize) -> serde_json::Value {
    serde_json::json!({ "ok": false, "error": error })
}

/// Alt sürecin bir çıkışını ayrı iş parçacığında okur: en çok `max` bayt saklanır, kalanı okunup atılır
/// ki süreç dolu boruda takılmasın. İkinci değer kırpılıp kırpılmadığıdır.
pub fn drain_limited(pipe: Option<impl std::io::Read + Send + 'static>, max: usize) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let mut truncated = false;
        if let Some(mut r) = pipe {
            let _ = r.by_ref().take((max + 1) as u64).read_to_end(&mut buf);
            if buf.len() > max {
                buf.truncate(max);
                truncated = true;
            }
            let _ = std::io::copy(&mut r, &mut std::io::sink());
        }
        (buf, truncated)
    })
}

/// Sürecin bitmesini en çok `limit` kadar bekler. Süre dolarsa `Err(None)`, durum okunamazsa `Err(Some(..))`;
/// iki durumda da süreç ağacı kapatılır.
pub fn wait_with_deadline(child: &mut std::process::Child, limit: std::time::Duration) -> Result<std::process::ExitStatus, Option<std::io::Error>> {
    let deadline = std::time::Instant::now() + limit;
    loop {
        let error = match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
                continue;
            }
            Ok(None) => None,
            Err(e) => Some(e),
        };
        crate::kill_process_tree(child);
        return Err(error);
    }
}
