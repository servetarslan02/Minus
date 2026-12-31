//! 5-alanlı cron eşleştirici (`*`, `*/N`, `N`, `A,B`, `A-B`) ve aktif arka plan döngüsü.

use crate::ScheduledTaskStore;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
#[cfg(not(windows))]
use std::time::{SystemTime, UNIX_EPOCH};

fn field_matches(field: &str, value: u32, min_val: u32) -> bool {
    let f = field.trim();
    if f == "*" {
        return true;
    }
    for part in f.split(',') {
        let p = part.trim();
        let (base, step_opt) = match p.split_once('/') {
            Some((b, s)) => {
                let Ok(step) = s.parse::<u32>() else { continue };
                if step == 0 {
                    continue;
                }
                (b.trim(), Some(step))
            }
            None => (p, None),
        };
        if base == "*" {
            let step = step_opt.unwrap_or(1);
            if value >= min_val && (value - min_val).is_multiple_of(step) {
                return true;
            }
        } else if let Some((a, b)) = base.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a.parse::<u32>(), b.parse::<u32>())
                && lo <= hi
                && value >= lo
                && value <= hi
                && step_opt.map(|st| (value - lo).is_multiple_of(st)).unwrap_or(true)
            {
                return true;
            }
        } else if step_opt.is_none()
            && let Ok(exact) = base.parse::<u32>()
            && value == exact
        {
            return true;
        }
    }
    false
}

fn is_unrestricted_cron_field(field: &str) -> bool {
    let f = field.trim();
    f == "*" || f == "*/1"
}

fn max_days_in_month(month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 29,
        _ => 0,
    }
}

/// Verilen 5-alanlı cron ifadesinin (`dk sa gün ay haftanın_günü`) belirtilen UTC zamana uyup uymadığını kontrol eder.
pub fn cron_matches_utc(expr: &str, minute: u32, hour: u32, day: u32, month: u32, dow: u32) -> bool {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return false;
    }
    if !(1..=12).contains(&month) || day < 1 || day > max_days_in_month(month) {
        return false;
    }
    let day_wild = is_unrestricted_cron_field(parts[2]);
    let dow_wild = is_unrestricted_cron_field(parts[4]);
    let day_match = field_matches(parts[2], day, 1);
    let dow_match = field_matches(parts[4], dow, 0) || (dow == 0 && field_matches(parts[4], 7, 0));
    let date_match = if !day_wild && !dow_wild {
        day_match || dow_match
    } else {
        day_match && dow_match
    };
    field_matches(parts[0], minute, 0)
        && field_matches(parts[1], hour, 0)
        && field_matches(parts[3], month, 1)
        && date_match
}

/// Unix saniyeyi `(minute, hour, day, month, dow)` UTC bileşenlerine çevirir.
pub fn unix_to_utc_parts(secs: u64) -> (u32, u32, u32, u32, u32) {
    let minute = ((secs / 60) % 60) as u32;
    let hour = ((secs / 3600) % 24) as u32;
    let days = (secs / 86400) as i64;
    let dow = ((days + 4).rem_euclid(7)) as u32; // 1970-01-01 = Perşembe (4)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (minute, hour, day, month, dow)
}

/// Verilen cron ifadesinin geçerli 5-alanlı (`dk sa gün ay haftanın_günü`) yapıda ve sınırlar içinde olup olmadığını kontrol eder.
pub fn is_valid_cron(expr: &str) -> bool {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return false;
    }
    let bounds = [(0u32, 59u32), (0, 23), (1, 31), (1, 12), (0, 7)];
    let field_ok = |f: &str, lo_lim: u32, hi_lim: u32| {
        if f == "*" {
            return true;
        }
        f.split(',').all(|part| {
            let p = part.trim();
            if p.is_empty() {
                return false;
            }
            let (base, step_opt) = match p.split_once('/') {
                Some((b, s)) => {
                    let Ok(st) = s.parse::<u32>() else { return false };
                    if st == 0 || st > hi_lim.max(1) {
                        return false;
                    }
                    (b.trim(), Some(st))
                }
                None => (p, None),
            };
            if base == "*" {
                return true;
            }
            if let Some((a, b)) = base.split_once('-') {
                matches!(
                    (a.parse::<u32>(), b.parse::<u32>()),
                    (Ok(lo), Ok(hi)) if lo <= hi && lo >= lo_lim && hi <= hi_lim
                )
            } else {
                step_opt.is_none()
                    && base
                        .parse::<u32>()
                        .map(|v| v >= lo_lim && v <= hi_lim)
                        .unwrap_or(false)
            }
        })
    };
    if !parts
        .iter()
        .zip(bounds.iter())
        .all(|(p, &(lo, hi))| field_ok(p, lo, hi))
    {
        return false;
    }
    // 31 Şubat / 31 Nisan gibi takvimde hiç gerçekleşmeyecek (gün, ay) kombinasyonlarını reddet
    let mut possible_calendar_date = false;
    for m in 1..=12 {
        if !field_matches(parts[3], m, 1) {
            continue;
        }
        for d in 1..=max_days_in_month(m) {
            if field_matches(parts[2], d, 1) {
                possible_calendar_date = true;
                break;
            }
        }
        if possible_calendar_date {
            break;
        }
    }
    possible_calendar_date
}

/// Sistem yerel saatini `(minute, hour, day, month, dow)` olarak döndürür.
/// Windows'ta `FILETIME` -> `FileTimeToLocalFileTime` -> `FileTimeToSystemTime` kullanır;
/// Unix'te `localtime_r` kullanır.
#[cfg(windows)]
fn filetime_to_local_parts(ft_utc: u64) -> (u32, u32, u32, u32, u32) {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }
    #[repr(C)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToLocalFileTime(
            lp_file_time: *const FileTime,
            lp_local_file_time: *mut FileTime,
        ) -> i32;
        fn FileTimeToSystemTime(
            lp_file_time: *const FileTime,
            lp_system_time: *mut SystemTimeWin,
        ) -> i32;
    }
    let ft = FileTime {
        dw_low_date_time: (ft_utc & 0xffff_ffff) as u32,
        dw_high_date_time: (ft_utc >> 32) as u32,
    };
    let mut local_ft = FileTime {
        dw_low_date_time: 0,
        dw_high_date_time: 0,
    };
    let mut st = SystemTimeWin {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local_ft) != 0
            && FileTimeToSystemTime(&local_ft, &mut st) != 0
        {
            return (
                st.w_minute as u32,
                st.w_hour as u32,
                st.w_day as u32,
                st.w_month as u32,
                st.w_day_of_week as u32,
            );
        }
    }
    let unix_secs = (ft_utc / 10_000_000).saturating_sub(11_644_473_600);
    unix_to_utc_parts(unix_secs)
}

#[cfg(windows)]
pub fn local_time_parts(secs: u64) -> (u32, u32, u32, u32, u32) {
    let ft_utc = secs.saturating_add(11_644_473_600).saturating_mul(10_000_000);
    filetime_to_local_parts(ft_utc)
}

#[cfg(windows)]
fn sample_clock_parts() -> (i64, (u32, u32, u32, u32, u32)) {
    #[repr(C)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimeAsFileTime(lp_system_time_as_file_time: *mut FileTime);
    }
    let mut ft = FileTime {
        dw_low_date_time: 0,
        dw_high_date_time: 0,
    };
    unsafe {
        GetSystemTimeAsFileTime(&mut ft);
    }
    let ft_u64 = ((ft.dw_high_date_time as u64) << 32) | (ft.dw_low_date_time as u64);
    let unix_secs = (ft_u64 / 10_000_000).saturating_sub(11_644_473_600);
    let minute_bucket = (unix_secs / 60) as i64;
    (minute_bucket, filetime_to_local_parts(ft_u64))
}

#[cfg(not(windows))]
pub fn local_time_parts(secs: u64) -> (u32, u32, u32, u32, u32) {
    #[repr(C)]
    struct Tm {
        tm_sec: std::ffi::c_int,
        tm_min: std::ffi::c_int,
        tm_hour: std::ffi::c_int,
        tm_mday: std::ffi::c_int,
        tm_mon: std::ffi::c_int,
        tm_year: std::ffi::c_int,
        tm_wday: std::ffi::c_int,
        tm_yday: std::ffi::c_int,
        tm_isdst: std::ffi::c_int,
        tm_gmtoff: std::ffi::c_long,
        tm_zone: *const std::ffi::c_char,
    }
    unsafe extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }
    let t = secs as i64;
    let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
    let ptr = unsafe { localtime_r(&t, tm.as_mut_ptr()) };
    if ptr.is_null() {
        return unix_to_utc_parts(secs);
    }
    let tm = unsafe { tm.assume_init() };
    (
        tm.tm_min.max(0) as u32,
        tm.tm_hour.max(0) as u32,
        tm.tm_mday.max(1) as u32,
        (tm.tm_mon + 1).max(1) as u32,
        tm.tm_wday.max(0) as u32,
    )
}

#[cfg(not(windows))]
fn sample_clock_parts() -> (i64, (u32, u32, u32, u32, u32)) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((secs / 60) as i64, local_time_parts(secs))
}

fn in_flight_tasks() -> &'static Mutex<HashSet<(PathBuf, i64)>> {
    static IN_FLIGHT: OnceLock<Mutex<HashSet<(PathBuf, i64)>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

struct InFlightGuard {
    key: (PathBuf, i64),
}

impl InFlightGuard {
    fn try_acquire(data_dir: &Path, task_id: i64) -> Option<Self> {
        let canon = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
        let key = (canon, task_id);
        let mut set = in_flight_tasks().lock().unwrap_or_else(|e| e.into_inner());
        if set.insert(key.clone()) {
            Some(Self { key })
        } else {
            None
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut set = in_flight_tasks().lock().unwrap_or_else(|e| e.into_inner());
        set.remove(&self.key);
    }
}

const MAX_CONCURRENT_TICK_TASKS: usize = 8;

/// Dakikada bir zamanı gelen görevleri **yerel saate göre** kontrol edip `on_due` geri çağrısını
/// sınırlı eşzamanlılık ve panik yalıtımı ile tetikler.
/// Aynı dakikada daha önce çalışmış veya hâlen çalışmakta olan (`in_flight`) görevleri tekrar tetiklemez.
pub fn tick_due_tasks<F>(data_dir: &Path, on_due: F) -> usize
where
    F: Fn(&crate::ScheduledTask) -> Result<String, String> + Sync,
{
    let store = ScheduledTaskStore::new(data_dir);
    let (current_minute_bucket, (min, hr, day, mon, dow)) = sample_clock_parts();
    let mut due_tasks = Vec::new();
    let mut guards = Vec::new();

    for task in store.list() {
        if !task.enabled {
            continue;
        }
        if task.last_run_ms > 0 && (task.last_run_ms / 60_000) == current_minute_bucket {
            continue;
        }
        if cron_matches_utc(&task.schedule, min, hr, day, mon, dow)
            && let Some(guard) = InFlightGuard::try_acquire(data_dir, task.id)
        {
            due_tasks.push(task);
            guards.push(guard);
        }
    }

    if due_tasks.is_empty() {
        return 0;
    }

    let ran = std::sync::atomic::AtomicUsize::new(0);
    let on_due_ref = &on_due;
    let store_ref = &store;
    let ran_ref = &ran;

    for chunk in due_tasks.chunks(MAX_CONCURRENT_TICK_TASKS) {
        std::thread::scope(|s| {
            for task in chunk {
                s.spawn(move || {
                    let started_at_ms = minus_core::now_ms();
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        on_due_ref(task)
                    }));
                    let res = match outcome {
                        Ok(Ok(out)) => {
                            store_ref.record_run_with_start(task.id, started_at_ms, true, &out)
                        }
                        Ok(Err(err)) => {
                            store_ref.record_run_with_start(task.id, started_at_ms, false, &err)
                        }
                        Err(_) => store_ref.record_run_with_start(
                            task.id,
                            started_at_ms,
                            false,
                            "Görev çalıştırılırken panik oluştu.",
                        ),
                    };
                    if let Err(e) = res {
                        eprintln!(
                            "[minus-scheduler] record_run_with_start hatası (task_id={}): {e}",
                            task.id
                        );
                    }
                    ran_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                });
            }
        });
    }

    drop(guards);
    ran.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_matcher_handles_wildcards_steps_and_ranges() {
        assert!(cron_matches_utc("* * * * *", 15, 10, 24, 12, 4));
        assert!(cron_matches_utc("*/5 * * * *", 15, 10, 24, 12, 4));
        assert!(!cron_matches_utc("*/5 * * * *", 14, 10, 24, 12, 4));
        assert!(cron_matches_utc("0 9-17 * * 1-5", 0, 12, 24, 12, 3));
        assert!(cron_matches_utc("0 10 * * 7", 0, 10, 27, 12, 0));
        // Aralık+adım (A-B/N) desteği
        assert!(cron_matches_utc("0-30/5 8-18/2 * * *", 15, 10, 24, 12, 4));
        assert!(!cron_matches_utc("0-30/5 8-18/2 * * *", 35, 10, 24, 12, 4));
        assert!(!cron_matches_utc("0-30/5 8-18/2 * * *", 15, 11, 24, 12, 4));
    }

    #[test]
    fn cron_validator_accepts_valid_and_rejects_invalid() {
        assert!(is_valid_cron("0 9 * * *"));
        assert!(is_valid_cron("*/15 8-18 1,15 * 1-5"));
        assert!(is_valid_cron("0-30/5 8-18/2 * * 1-5"));
        assert!(is_valid_cron("59 23 31 12 7"));
        assert!(!is_valid_cron("0 9 * *"));
        assert!(!is_valid_cron("0 9 * * * *"));
        assert!(!is_valid_cron("abc 9 * * *"));
        assert!(!is_valid_cron("*/0 * * * *"));
        assert!(!is_valid_cron("0-30/0 * * * *"));
        assert!(!is_valid_cron("5/2 * * * *"));
        assert!(!is_valid_cron("0 10-5 * * *"));
        assert!(!is_valid_cron("60 9 * * *"));
        assert!(!is_valid_cron("0 24 * * *"));
        assert!(!is_valid_cron("0 9 0 * *"));
        assert!(!is_valid_cron("0 9 32 * *"));
        assert!(!is_valid_cron("0 9 * 13 *"));
        assert!(!is_valid_cron("0 9 * * 8"));
    }

    #[test]
    fn tick_due_tasks_deduplicates_within_same_minute() {
        let tmp = std::env::temp_dir().join(format!("jarvis_sched_tick_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        let id = store
            .create("Her Dakika", "* * * * *", "noop", &serde_json::json!({}))
            .unwrap();

        let count = std::sync::atomic::AtomicUsize::new(0);
        let ran1 = tick_due_tasks(&tmp, |_t| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok("tamam".to_string())
        });
        let ran2 = tick_due_tasks(&tmp, |_t| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok("tekrar".to_string())
        });
        assert_eq!(ran1, 1);
        assert_eq!(ran2, 0, "aynı UTC dakikasında ikinci kez çalışmamalı");
        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 1);

        store.delete(id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn in_flight_guard_prevents_concurrent_double_trigger_and_isolates_dirs() {
        let d1 = std::env::temp_dir().join("jarvis_sched_dir_a");
        let d2 = std::env::temp_dir().join("jarvis_sched_dir_b");
        let g1 = InFlightGuard::try_acquire(&d1, 999_001);
        assert!(g1.is_some(), "İlk in_flight kilidi alınabilmeli");
        assert!(
            InFlightGuard::try_acquire(&d1, 999_001).is_none(),
            "Aynı dizin+görev çalışırken ikinci kez tetiklenmemeli"
        );
        assert!(
            InFlightGuard::try_acquire(&d2, 999_001).is_some(),
            "Farklı data_dir aynı task_id için bloke olmamalı"
        );
        drop(g1);
        assert!(
            InFlightGuard::try_acquire(&d1, 999_001).is_some(),
            "Görev bittikten sonra kilit serbest bırakılmalı"
        );
    }

    #[test]
    fn tick_due_tasks_isolates_panics_and_runs_concurrently() {
        let tmp = std::env::temp_dir().join(format!("jarvis_sched_panic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        let _id1 = store.create("Panikleyen", "* * * * *", "panic", &serde_json::json!({})).unwrap();
        let _id2 = store.create("Sağlam", "* * * * *", "ok", &serde_json::json!({})).unwrap();

        let ran = tick_due_tasks(&tmp, |t| {
            if t.action_kind == "panic" {
                panic!("beklenmeyen görev paniği");
            }
            Ok("basarili".into())
        });
        assert_eq!(ran, 2);
        let tasks = store.list();
        assert!(tasks.iter().any(|t| t.action_kind == "ok" && t.last_status == "ok"));
        assert!(tasks.iter().any(|t| t.action_kind == "panic" && t.last_status == "error"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn p09_cron_step_one_no_vixie_or_and_impossible_calendar_dates_rejected() {
        // P09-8: `*/1` wildcard sayılmalı, Vixie OR ile Salı gününü eşleştirmemeli
        assert!(cron_matches_utc("0 9 */1 * 1", 0, 9, 12, 5, 1), "Pazartesi eşleşmeli");
        assert!(!cron_matches_utc("0 9 */1 * 1", 0, 9, 13, 5, 2), "Salı eşleşmemeli");
        assert!(cron_matches_utc("0 9 15 * */1", 0, 9, 15, 5, 3), "Ayın 15'i eşleşmeli");
        assert!(!cron_matches_utc("0 9 15 * */1", 0, 9, 16, 5, 4), "Ayın 16'sı eşleşmemeli");

        // P09-8: 31 Şubat / 30 Şubat / 31 Nisan imkânsız tarihler reddedilmeli
        assert!(!is_valid_cron("0 9 31 2 *"));
        assert!(!is_valid_cron("0 9 30 2 *"));
        assert!(!is_valid_cron("0 9 31 4 *"));
        assert!(!is_valid_cron("0 9 31 6 *"));
        assert!(!is_valid_cron("0 9 31 9 *"));
        assert!(!is_valid_cron("0 9 31 11 *"));
        assert!(is_valid_cron("0 9 29 2 *"), "29 Şubat artık yıl için geçerli olmalı");
        assert!(!cron_matches_utc("0 9 31 2 *", 0, 9, 31, 2, 1));
    }
}
