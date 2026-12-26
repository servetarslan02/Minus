//! 5-alanlı cron eşleştirici (`*`, `*/N`, `N`, `A,B`, `A-B`) ve aktif arka plan döngüsü.

use crate::ScheduledTaskStore;
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn field_matches(field: &str, value: u32) -> bool {
    let f = field.trim();
    if f == "*" {
        return true;
    }
    for part in f.split(',') {
        let p = part.trim();
        if let Some(step_str) = p.strip_prefix("*/") {
            if let Ok(step) = step_str.parse::<u32>() {
                if step > 0 && value % step == 0 {
                    return true;
                }
            }
        } else if let Some((a, b)) = p.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a.parse::<u32>(), b.parse::<u32>()) {
                if value >= lo && value <= hi {
                    return true;
                }
            }
        } else if let Ok(exact) = p.parse::<u32>() {
            if value == exact {
                return true;
            }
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
    let dow_match = field_matches(parts[4], dow) || (dow == 0 && field_matches(parts[4], 7));
    field_matches(parts[0], minute)
        && field_matches(parts[1], hour)
        && field_matches(parts[2], day)
        && field_matches(parts[3], month)
        && dow_match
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

/// Dakikada bir zamanı gelen görevleri kontrol edip `on_due` geri çağrısını tetikler.
/// Aynı UTC dakikasında daha önce çalışmış görevleri tekrar tetiklemez.
pub fn tick_due_tasks<F>(data_dir: &PathBuf, mut on_due: F) -> usize
where
    F: FnMut(&crate::ScheduledTask) -> Result<String, String>,
{
    let store = ScheduledTaskStore::new(data_dir);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let current_minute_bucket = (secs / 60) as i64;
    let (min, hr, day, mon, dow) = unix_to_utc_parts(secs);
    let mut ran = 0usize;
    for task in store.list() {
        if !task.enabled {
            continue;
        }
        if task.last_run_ms > 0 && (task.last_run_ms / 60_000) == current_minute_bucket {
            continue;
        }
        if cron_matches_utc(&task.schedule, min, hr, day, mon, dow) {
            let mut attempt = 0;
            loop {
                match on_due(&task) {
                    Ok(out) => {
                        let _ = store.record_run(task.id, true, &out);
                        break;
                    }
                    Err(_err) if attempt == 0 => {
                        attempt += 1;
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    Err(err) => {
                        let _ = store.record_run(task.id, false, &err);
                        break;
                    }
                }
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
    fn tick_due_tasks_retries_once_on_transient_error() {
        let tmp = std::env::temp_dir().join(format!("minus_sched_retry_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let store = ScheduledTaskStore::new(&tmp);
        let id = store
            .create("RetryGorev", "* * * * *", "noop", &serde_json::json!({}))
            .unwrap();
        let mut attempts = 0usize;
        let ran = tick_due_tasks(&tmp, |_t| {
            attempts += 1;
            if attempts == 1 {
                Err("gecici ag hatasi".to_string())
            } else {
                Ok("ikinci denemede basarili".to_string())
            }
        });
        assert_eq!(ran, 1);
        assert_eq!(attempts, 2);
        let tasks = store.list();
        assert_eq!(tasks[0].last_status, "ok");
        store.delete(id).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cron_matcher_rejects_malformed_and_handles_lists_and_epoch() {
        assert!(!cron_matches_utc("* * *", 0, 0, 1, 1, 1));
        assert!(!cron_matches_utc("* * * * * *", 0, 0, 1, 1, 1));
        assert!(!cron_matches_utc("*/0 * * * *", 0, 0, 1, 1, 1));
        assert!(!cron_matches_utc("abc * * * *", 0, 0, 1, 1, 1));
        assert!(cron_matches_utc("0,15,30,45 8,20 * * 0", 30, 20, 10, 5, 0));
        assert!(!cron_matches_utc("0,15,30,45 8,20 * * 0", 31, 20, 10, 5, 0));

        // Unix epoch 0 = 1970-01-01 00:00 UTC (Perşembe = dow 4)
        assert_eq!(unix_to_utc_parts(0), (0, 0, 1, 1, 4));
    }
}
