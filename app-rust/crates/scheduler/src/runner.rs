//! 5-alanlı cron eşleştirici (`*`, `*/N`, `N`, `A,B`, `A-B`) ve aktif arka plan döngüsü.

use crate::ScheduledTaskStore;
use std::{
    collections::HashSet,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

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

/// Verilen 5-alanlı cron ifadesinin (`dk sa gün ay haftanın_günü`) belirtilen UTC zamana uyup uymadığını kontrol eder.
pub fn cron_matches_utc(expr: &str, minute: u32, hour: u32, day: u32, month: u32, dow: u32) -> bool {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return false;
    }
    let day_wild = parts[2].trim() == "*";
    let dow_wild = parts[4].trim() == "*";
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
    parts
        .iter()
        .zip(bounds.iter())
        .all(|(p, &(lo, hi))| field_ok(p, lo, hi))
}

/// Sistem yerel saatini `(minute, hour, day, month, dow)` olarak döndürür (Windows'ta `GetLocalTime`, diğerlerinde UTC).
#[cfg(windows)]
pub fn local_time_parts(_secs: u64) -> (u32, u32, u32, u32, u32) {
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
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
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
        GetLocalTime(&mut st);
    }
    (
        st.w_minute as u32,
        st.w_hour as u32,
        st.w_day as u32,
        st.w_month as u32,
        st.w_day_of_week as u32,
    )
}

#[cfg(not(windows))]
pub fn local_time_parts(secs: u64) -> (u32, u32, u32, u32, u32) {
    unix_to_utc_parts(secs)
}

fn in_flight_tasks() -> &'static Mutex<HashSet<i64>> {
    static IN_FLIGHT: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

struct InFlightGuard(i64);

impl InFlightGuard {
    fn try_acquire(task_id: i64) -> Option<Self> {
        let mut set = in_flight_tasks().lock().unwrap_or_else(|e| e.into_inner());
        if set.insert(task_id) {
            Some(Self(task_id))
        } else {
            None
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut set = in_flight_tasks().lock().unwrap_or_else(|e| e.into_inner());
        set.remove(&self.0);
    }
}

/// Dakikada bir zamanı gelen görevleri **yerel saate göre** kontrol edip `on_due` geri çağrısını tetikler.
/// Aynı dakikada daha önce çalışmış veya hâlen çalışmakta olan (`in_flight`) görevleri tekrar tetiklemez.
pub fn tick_due_tasks<F>(data_dir: &Path, mut on_due: F) -> usize
where
    F: FnMut(&crate::ScheduledTask) -> Result<String, String>,
{
    let store = ScheduledTaskStore::new(data_dir);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let current_minute_bucket = (secs / 60) as i64;
    let (min, hr, day, mon, dow) = local_time_parts(secs);
    let mut ran = 0usize;
    for task in store.list() {
        if !task.enabled {
            continue;
        }
        if task.last_run_ms > 0 && (task.last_run_ms / 60_000) == current_minute_bucket {
            continue;
        }
        if cron_matches_utc(&task.schedule, min, hr, day, mon, dow) {
            let Some(_in_flight) = InFlightGuard::try_acquire(task.id) else {
                continue;
            };
            let started_at_ms = minus_core::now_ms();
            let res = match on_due(&task) {
                Ok(out) => store.record_run_with_start(task.id, started_at_ms, true, &out),
                Err(err) => store.record_run_with_start(task.id, started_at_ms, false, &err),
            };
            if let Err(e) = res {
                eprintln!("[minus-scheduler] record_run_with_start hatası (task_id={}): {e}", task.id);
            }
            ran += 1;
        }
    }
    ran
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

        let mut count = 0usize;
        let ran1 = tick_due_tasks(&tmp, |_t| {
            count += 1;
            Ok("tamam".to_string())
        });
        let ran2 = tick_due_tasks(&tmp, |_t| {
            count += 1;
            Ok("tekrar".to_string())
        });
        assert_eq!(ran1, 1);
        assert_eq!(ran2, 0, "aynı UTC dakikasında ikinci kez çalışmamalı");
        assert_eq!(count, 1);

        store.delete(id).unwrap();
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn in_flight_guard_prevents_concurrent_double_trigger() {
        let g1 = InFlightGuard::try_acquire(999_001);
        assert!(g1.is_some(), "İlk in_flight kilidi alınabilmeli");
        assert!(
            InFlightGuard::try_acquire(999_001).is_none(),
            "Aynı görev çalışırken ikinci kez tetiklenmemeli"
        );
        drop(g1);
        assert!(
            InFlightGuard::try_acquire(999_001).is_some(),
            "Görev bittikten sonra kilit serbest bırakılmalı"
        );
    }
}
