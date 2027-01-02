//! Sağlayıcı dosyasını kilitli ve bütün olarak okur, yazar.

use minus_core::Locked as _;
use super::*;

pub(super) static CLOUD_PROVIDERS_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub(super) fn cloud_providers_lock() -> &'static Mutex<()> {
    CLOUD_PROVIDERS_LOCK.get_or_init(|| Mutex::new(()))
}

pub(super) fn cloud_providers_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud-providers.json")
}

/// Yazma yolları için katı yükleyici: bozuk veya okunamayan JSON durumunda asla
/// `seed_defaults()` dönüp mevcut kayıtlı API anahtarlarını ezmez; bozuk dosyayı yedekler ve `Err` döner.
pub fn load_cloud_providers_raw_strict(data_dir: &Path) -> Result<Vec<CloudProviderConfig>, String> {
    let p = cloud_providers_path(data_dir);
    let raw = match fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut list = Vec::new();
            for def in seed_defaults() {
                list.push(def);
            }
            return Ok(list);
        }
        Err(e) => {
            return Err(format!("cloud-providers.json okunamadı: {e}"));
        }
    };
    let mut list: Vec<CloudProviderConfig> = if raw.trim().is_empty() {
        seed_defaults()
    } else {
        match serde_json::from_str::<Vec<CloudProviderConfig>>(&raw) {
            Ok(v) if !v.is_empty() => v,
            Ok(_) => seed_defaults(),
            Err(e) => {
                // Dosya her durum sorgusunda okunur: aynı bozuk içerik tek yedek bırakır.
                let mut hash = std::hash::DefaultHasher::new();
                std::hash::Hash::hash(&raw, &mut hash);
                let backup = p.with_file_name(format!("cloud-providers.json.corrupt.{:016x}", std::hash::Hasher::finish(&hash)));
                if !backup.exists() {
                    let _ = fs::copy(&p, &backup);
                }
                return Err(format!(
                    "cloud-providers.json bozuk ({e}); veri kaybını önlemek için yazma durduruldu (yedek: {}).",
                    backup.display()
                ));
            }
        }
    };
    for def in seed_defaults() {
        if !list.iter().any(|x| x.id == def.id) {
            list.push(def);
        }
    }
    Ok(list)
}

/// `data/cloud-providers.json` dosyasını ortam değişkeni enjekte etmeden ham olarak yükler (salt-okunur görünüm için).
pub fn load_cloud_providers_raw(data_dir: &Path) -> Vec<CloudProviderConfig> {
    match load_cloud_providers_raw_strict(data_dir) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[minus-cloud] {e}");
            seed_defaults()
        }
    }
}

/// `data/cloud-providers.json` dosyasını yükler; boş anahtarları ortam değişkenleri ile doldurur.
pub fn load_cloud_providers(data_dir: &Path) -> Vec<(CloudProviderConfig, bool)> {
    load_cloud_providers_raw(data_dir)
        .into_iter()
        .map(|mut cfg| {
            let (ek, eacc) = env_key_for(&cfg.provider);
            let mut env_used = false;
            if cfg.api_key.trim().is_empty() && !ek.is_empty() {
                cfg.api_key = ek;
                env_used = true;
            }
            if cfg.account_id.trim().is_empty() && !eacc.is_empty() {
                cfg.account_id = eacc;
            }
            (cfg, env_used)
        })
        .collect()
}

/// Atomik read-modify-write: `CLOUD_PROVIDERS_LOCK` altında okur, değiştirir ve kaydeder.
/// Bozuk/okunamayan JSON durumunda mevcut anahtarları ezmeden `Err` döner.
pub fn mutate_cloud_providers<F, R>(data_dir: &Path, f: F) -> Result<R, String>
where
    F: FnOnce(&mut Vec<CloudProviderConfig>) -> Result<R, String>,
{
    let _g = cloud_providers_lock().locked();
    let mut list = load_cloud_providers_raw_strict(data_dir)?;
    let out = f(&mut list)?;
    save_cloud_providers_locked(data_dir, &list)?;
    Ok(out)
}

pub(super) fn save_cloud_providers_locked(data_dir: &Path, items: &[CloudProviderConfig]) -> Result<(), String> {
    use std::io::Write;
    let p = cloud_providers_path(data_dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    }
    let json_str = serde_json::to_string_pretty(items).map_err(|e| e.to_string())?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = p.with_file_name(format!(".cloud-providers.{}.{seq}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
        }
        f.write_all(json_str.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(&tmp, &p) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(15 * (attempt + 1)));
                }
            }
        }
    }
    if let Some(e) = last_err {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cloud-providers.json atomik olarak kaydedilemedi: {e}"));
    }
    Ok(())
}
