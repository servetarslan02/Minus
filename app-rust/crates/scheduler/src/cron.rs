//! Çalışma zamanı, yerel saate göre: beş alanlı cron ifadesi (`dakika saat gün ay haftanın_günü`) ya da bir kezlik
//! tarih (`@2027-01-05T09:30`).
//! Ayrıştırma ve yaz saati geçişleri `croner` paketindedir.

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use croner::{
    parser::{CronParser, FixedTimeRule, Seconds, Year},
    Cron,
};

pub(crate) const MINUTE_MS: i64 = 60_000;

const ONCE_FORMAT: &str = "@%Y-%m-%dT%H:%M";

#[derive(Clone, Debug)]
pub enum Schedule {
    Every(Box<Cron>),
    /// Bir kez, bu dakikada.
    Once(i64),
}

impl Schedule {
    /// Hiç gelmeyecek tarihler (31 Şubat) de geçersizdir.
    pub fn parse(expr: &str) -> Option<Self> {
        if let Ok(at) = NaiveDateTime::parse_from_str(expr.trim(), ONCE_FORMAT) {
            return Local.from_local_datetime(&at).earliest().map(|t| Self::Once(t.timestamp_millis()));
        }
        let fields: Vec<&str> = expr.split_whitespace().collect();
        // `@daily` gibi kısaltmalar ve altıncı alan bugüne dek kabul edilmedi, arayüz de beş alan ister.
        if fields.len() != 5 {
            return None;
        }
        // `*/1` ile `*` aynı şeydir; croner gün alanında ikisini ayırır ve "ya gün ya haftanın günü" kuralı devreye girerdi.
        let expr = fields.iter().map(|f| if *f == "*/1" { "*" } else { f }).collect::<Vec<_>>().join(" ");
        let cron = CronParser::builder()
            .seconds(Seconds::Disallowed)
            .year(Year::Disallowed)
            .fixed_time_rule(FixedTimeRule::NoWildcard)
            .build()
            .parse(&expr)
            .ok()?;
        let schedule = Self::Every(Box::new(cron));
        schedule.next_in(&Local::now(), true).map(|_| schedule)
    }

    fn next_in<Tz: TimeZone>(&self, from: &DateTime<Tz>, inclusive: bool) -> Option<DateTime<Tz>> {
        match self {
            Self::Every(cron) => cron.find_next_occurrence(from, inclusive).ok(),
            Self::Once(at) => from.timezone().timestamp_millis_opt(*at).single().filter(|t| if inclusive { t >= from } else { t > from }),
        }
    }

    /// `from_ms`'in içinde bulunduğu dakikadan başlayarak ilk çalışma zamanı.
    pub fn next_at_or_after(&self, from_ms: i64) -> Option<i64> {
        let minute = Local.timestamp_millis_opt(from_ms.div_euclid(MINUTE_MS) * MINUTE_MS).single()?;
        self.next_in(&minute, true).map(|t| t.timestamp_millis())
    }

    /// Verilen anın dakikasında bir kez çalışacak ifade.
    pub fn once_at(at_ms: i64) -> Option<String> {
        Local.timestamp_millis_opt(at_ms).single().map(|t| t.format(ONCE_FORMAT).to_string())
    }

    /// İçinde bulunulan dakika bittikten sonraki ilk çalışma zamanı.
    pub fn next_after(&self, now_ms: i64) -> Option<i64> {
        self.next_at_or_after(now_ms + MINUTE_MS)
    }
}

pub fn is_valid_cron(expr: &str) -> bool {
    Schedule::parse(expr).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, FixedOffset, Timelike, Utc};

    /// 2026'da verilen dakika ifadeye uyuyor mu.
    fn matches(expr: &str, minute: u32, hour: u32, day: u32, month: u32) -> bool {
        let at = Utc.with_ymd_and_hms(2026, month, day, hour, minute, 0).unwrap();
        Schedule::parse(expr).unwrap().next_in(&at, true) == Some(at)
    }

    #[test]
    fn wildcards_steps_ranges_and_names() {
        // 24.12.2026 Perşembe
        assert!(matches("* * * * *", 15, 10, 24, 12) && matches("*/5 * * * *", 15, 10, 24, 12));
        assert!(!matches("*/5 * * * *", 14, 10, 24, 12));
        assert!(matches("0 9-17 * * 1-5", 0, 12, 24, 12) && !matches("0 9-17 * * 1-5", 0, 12, 26, 12));
        assert!(matches("0 10 * * 7", 0, 10, 27, 12) && matches("0 10 * * 0", 0, 10, 27, 12), "pazar hem 0 hem 7'dir");
        assert!(matches("0-30/5 8-18/2 * * *", 15, 10, 24, 12));
        assert!(!matches("0-30/5 8-18/2 * * *", 35, 10, 24, 12) && !matches("0-30/5 8-18/2 * * *", 15, 11, 24, 12));
        assert!(matches("0 9 * DEC THU", 0, 9, 24, 12) && matches("0 9 L * *", 0, 9, 31, 12));
    }

    #[test]
    fn day_of_month_or_day_of_week_when_both_are_given() {
        // 12.05.2026 Salı, 15.05.2026 Cuma
        assert!(matches("0 9 12 * 5", 0, 9, 12, 5) && matches("0 9 12 * 5", 0, 9, 15, 5) && !matches("0 9 12 * 5", 0, 9, 13, 5));
        assert!(!matches("0 9 */1 * 1", 0, 9, 12, 5) && matches("0 9 */1 * 2", 0, 9, 12, 5), "`*/1` yıldızdır");
        assert!(matches("0 9 15 * */1", 0, 9, 15, 5) && !matches("0 9 15 * */1", 0, 9, 16, 5));
    }

    #[test]
    fn validation() {
        for ok in ["0 9 * * *", "*/15 8-18 1,15 * 1-5", "0-30/5 8-18/2 * * 1-5", "59 23 31 12 7", "0 9 29 2 *"] {
            assert!(is_valid_cron(ok), "{ok}");
        }
        for bad in [
            "", "0 9 * *", "0 9 * * * *", "abc 9 * * *", "*/0 * * * *", "0-30/0 * * * *", "0 10-5 * * *", "60 9 * * *", "0 24 * * *", "0 9 0 * *", "0 9 32 * *", "0 9 * 13 *",
            "0 9 * * 8", "0 9 31 2 *", "0 9 30 2 *", "0 9 31 4 *", "0 9 31 6 *", "0 9 31 9 *", "0 9 31 11 *", "@daily",
        ] {
            assert!(!is_valid_cron(bad), "{bad}");
        }
    }

    #[test]
    fn a_one_time_schedule_comes_only_once() {
        let at = Local.with_ymd_and_hms(2026, 5, 12, 9, 30, 0).unwrap().timestamp_millis();
        let expr = Schedule::once_at(at + 42_000).unwrap();
        assert_eq!(expr, "@2026-05-12T09:30");
        let once = Schedule::parse(&expr).unwrap();
        assert!(once.next_at_or_after(at - 86_400_000) == Some(at) && once.next_at_or_after(at + 30_000) == Some(at));
        assert!(once.next_after(at).is_none() && Schedule::parse("@2026-02-31T09:30").is_none() && Schedule::parse("@2026-05-12").is_none());
    }

    #[test]
    fn next_times_are_whole_minutes_in_local_time() {
        let daily = Schedule::parse("0 9 * * *").unwrap();
        let now = Local.with_ymd_and_hms(2026, 5, 12, 9, 0, 30).unwrap().timestamp_millis();
        assert_eq!(daily.next_at_or_after(now), Some(now - 30_000), "içinde bulunulan dakika sayılır");
        let next = Local.timestamp_millis_opt(daily.next_after(now).unwrap()).unwrap();
        assert_eq!((next.day(), next.hour(), next.minute(), next.second()), (13, 9, 0, 0));
        let plus3 = FixedOffset::east_opt(3 * 3600).unwrap().with_ymd_and_hms(2026, 1, 1, 8, 0, 0).unwrap();
        assert_eq!(daily.next_in(&plus3, true).unwrap().with_timezone(&Utc).hour(), 6);
    }
}
