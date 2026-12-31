//! Tek kopya kilidi. Kilidi işletim sistemi tutar: süreç çökse de anında bırakılır ve
//! kilit dosyası hiç silinmez, böylece iki süreç aynı adlı iki ayrı dosyayı kilitleyemez.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
};

/// Çalışan kopyanın kimliği; ikinci açılış pencereyi bununla bulur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub pid: u32,
    pub port: u16,
    /// Pencere açmadan, yalnızca sunucu olarak çalışıyor.
    pub headless: bool,
}

#[derive(Debug)]
pub enum InstanceError {
    /// Başka bir kopya çalışıyor. Bilgi dosyası henüz yazılmamışsa `None` gelir.
    Running(Option<InstanceInfo>),
    Io(io::Error),
}

pub struct InstanceLock {
    _lock: File,
    info_path: PathBuf,
}

impl InstanceLock {
    pub fn acquire(dir: &Path) -> Result<Self, InstanceError> {
        fs::create_dir_all(dir).map_err(InstanceError::Io)?;
        let info_path = dir.join("minus-instance.json");
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("minus.lock"))
            .map_err(InstanceError::Io)?;
        match lock.try_lock() {
            Ok(()) => {
                // Çöken önceki kopyanın bilgisi yenisininkiyle karışmasın.
                let _ = fs::remove_file(&info_path);
                Ok(Self { _lock: lock, info_path })
            }
            Err(TryLockError::WouldBlock) => Err(InstanceError::Running(
                fs::read(&info_path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()),
            )),
            Err(TryLockError::Error(e)) => Err(InstanceError::Io(e)),
        }
    }

    pub fn publish(&self, info: &InstanceInfo) -> io::Result<()> {
        crate::write_atomic(&self.info_path, &serde_json::to_vec(info)?)
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.info_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("minus-instance-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn second_copy_learns_who_is_running() {
        let dir = temp_dir("info");
        let first = InstanceLock::acquire(&dir).unwrap();
        assert!(matches!(InstanceLock::acquire(&dir), Err(InstanceError::Running(None))));
        let info = InstanceInfo { pid: 7, port: 8765, headless: false };
        first.publish(&info).unwrap();
        match InstanceLock::acquire(&dir) {
            Err(InstanceError::Running(Some(seen))) => assert_eq!(seen, info),
            _ => panic!("ikinci kopya ilkini görmeliydi"),
        }
        drop(first);
        assert!(InstanceLock::acquire(&dir).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_one_holder_under_contention() {
        let dir = temp_dir("race");
        let (active, peak, total) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..25 {
                        if let Ok(_lock) = InstanceLock::acquire(&dir) {
                            peak.fetch_max(active.fetch_add(1, SeqCst) + 1, SeqCst);
                            total.fetch_add(1, SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            active.fetch_sub(1, SeqCst);
                        }
                    }
                });
            }
        });
        assert!(total.load(SeqCst) > 0);
        assert_eq!(peak.load(SeqCst), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
