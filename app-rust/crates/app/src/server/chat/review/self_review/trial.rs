//! Denetim için geçici deneme klasörü.

use super::*;

pub(in super::super) fn trial_dir(state: &AppState, sid: &str) -> PathBuf {
    session_workspace(state, Some(sid)).join(TRIAL_DIR)
}

/// Deneme klasörünü açar ve işin kopyasını içine koyar: model kopyalamakla uğraşmaz, olmayan bir klasöre geçemediği
/// için komutları yanlış yerde çalıştırmaz. Sohbetin kendi klasöründeki iş komşu dosyalarıyla, başka yerdeki iş
/// komşu kod dosyalarıyla birlikte kopyalanır; sınırı aşan klasörde yalnız değişen dosyalar gider. Dönen metin nota eklenir.
pub(in super::super) fn prepare_trial(trial: &Path, folder: &Path, own: &[PathBuf]) -> String {
    const MAX_FILES: usize = 200;
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    if fs::create_dir_all(trial).is_err() {
        return String::new();
    }
    let files: Vec<&PathBuf> = own.iter().filter(|f| f.is_file() && !f.starts_with(trial)).collect();
    let Some(mut base) = files.first().and_then(|f| f.parent()).map(Path::to_path_buf) else { return String::new() };
    while !files.iter().all(|f| f.starts_with(&base)) {
        if !base.pop() {
            return String::new();
        }
    }
    let inside = same_file(&base, folder) || base.starts_with(folder);
    // Dışarıdaki projenin testleri denemede çalışsın diye komşu kod dosyaları da gelir; yazı ve veri dosyaları
    // (kişisel olabilir) gelmez. Sürücü kökü ve kullanıcı klasörü gezilmez.
    let around = (inside || base.components().count() > 4).then(|| files_below(&base, trial, MAX_FILES, MAX_BYTES)).flatten();
    let mut all: Vec<PathBuf> = files.iter().filter(|f| fs::metadata(f).is_ok_and(|m| m.len() <= MAX_BYTES)).map(|f| (*f).clone()).collect();
    let others: Vec<PathBuf> = around.unwrap_or_default().into_iter().filter(|f| (inside || super::code_read::is_code(f)) && !all.iter().any(|own| same_file(own, f))).collect();
    all.extend(others);
    let mut copied = Vec::new();
    for from in all.iter().take(MAX_FILES) {
        let Ok(name) = from.strip_prefix(&base) else { continue };
        let to = trial.join(name);
        if to.parent().is_some_and(|d| fs::create_dir_all(d).is_ok()) && fs::copy(from, &to).is_ok() {
            copied.push(name.display().to_string());
        }
    }
    if copied.is_empty() {
        return String::new();
    }
    let more = copied.len().saturating_sub(MAX_LISTED);
    let shown = copied.iter().take(MAX_LISTED).map(String::as_str).collect::<Vec<_>>().join(", ");
    format!("\nIt exists and already holds fresh copies from `{}`: {shown}{}. Run there by passing it as `cwd`; do not copy these again.", base.display(), if more > 0 { format!(" and {more} more") } else { String::new() })
}

/// Klasörün bütün dosyaları; kurulu paketler ve derleme çıktıları dışında. Sınır aşılırsa `None`.
pub(super) fn files_below(base: &Path, trial: &Path, max_files: usize, max_bytes: u64) -> Option<Vec<PathBuf>> {
    let (mut out, mut bytes, mut stack) = (Vec::new(), 0, vec![base.to_path_buf()]);
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).ok()?.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if entry.path() != trial && !review_guard::SKIPPED.iter().any(|s| entry.file_name() == *s) {
                    stack.push(entry.path());
                }
            } else if kind.is_file() {
                bytes += entry.metadata().map_or(0, |m| m.len());
                out.push(entry.path());
                if out.len() > max_files || bytes > max_bytes {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// Denetimin bıraktıklarını toplar: durdurulmamış işler ve denetimin açtığı deneme klasörü.
pub(in super::super) fn clean_up(jobs: &[String], trial_dir: Option<&Path>) {
    for job in jobs {
        bg_jobs::stop_bg_job_by_id(job);
    }
    let Some(dir) = trial_dir.filter(|d| fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())) else { return };
    // Yeni kapanan süreç dosyayı kısa süre daha tutabilir.
    for _ in 0..5 {
        if fs::remove_dir_all(dir).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("[minus] deneme klasörü silinemedi: {}", dir.display());
}
