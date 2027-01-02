//! İlerleme bekçisi: aynı argümanlı tekrarı yakalayan `RepetitionGuard`'ı tamamlar.
//! Argümanları değiştirerek yerinde sayan ajanı (zaten okunan satırlar, aynı sonuçlar, art arda hatalar) saptar.

use minus_core::tool_names as tool;
use serde_json::Value;
use std::collections::{HashMap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};

const NUDGE_AT: u32 = 4;
const SECOND_NUDGE_AT: u32 = 7;
const STOP_AT: u32 = 10;
/// Bağlam boşaltıldıktan sonra yalnızca eskiden okunmuş satırları yeniden okuyan turlar.
const REREAD_NUDGE_AT: [u32; 2] = [3, 8];
const REREAD_STOP_AT: u32 = 14;

pub struct ToolObservation<'a> {
    pub name: &'a str,
    pub args: &'a Value,
    pub result: &'a str,
    pub is_error: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProgressVerdict {
    Continue,
    Nudge(String),
    Stop(String),
}

#[derive(Default)]
pub struct ProgressGuard {
    seen: HashSet<u64>,
    read_ranges: HashMap<String, Vec<(u64, u64)>>,
    /// Bağlamdan düşmüş okumalar; yeniden okumak meşrudur ama döngüye dönüşmemelidir.
    lost_ranges: HashMap<String, Vec<(u64, u64)>>,
    stale_rounds: u32,
    reread_rounds: u32,
}

fn hash_of(parts: &[&str]) -> u64 {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// Gösterilen gerçek satır aralığı: `[Satır a..b / Toplam N]`; başlık yoksa dosyanın tamamı.
fn shown_range(result: &str) -> (u64, u64) {
    result
        .strip_prefix("[Satır ")
        .and_then(|r| r.split_once(" / "))
        .and_then(|(range, _)| range.split_once(".."))
        .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))
        .unwrap_or((1, u64::MAX))
}

/// `(a, b)` aralığının en az yarısı `ranges` içindeki tek bir aralıkta görülmüş mü?
fn mostly_covered(ranges: &[(u64, u64)], (a, b): (u64, u64)) -> bool {
    let covered = ranges.iter().map(|&(x, y)| y.min(b).saturating_add(1).saturating_sub(x.max(a))).max().unwrap_or(0);
    covered.saturating_mul(2) >= b.saturating_sub(a).saturating_add(1)
}

fn read_path(args: &Value) -> String {
    args.get("path").and_then(|v| v.as_str()).unwrap_or("").replace('/', "\\").to_lowercase()
}

fn is_miss(result: &str) -> bool {
    ["Eşleşme bulunamadı", "Dosya bulunamadı", "Tekrar koruması"].iter().any(|p| result.starts_with(p))
}

impl ProgressGuard {
    /// Bağlam sıkıştırıldığında çağrılır: eski sonuçlar artık görünmediğinden yeniden okumak meşrudur.
    pub fn reset_seen(&mut self) {
        self.seen.clear();
        for (path, ranges) in self.read_ranges.drain() {
            self.lost_ranges.entry(path).or_default().extend(ranges);
        }
    }

    /// `None`: plan/bekleme gibi ilerlemeyi ne kanıtlayan ne çürüten çağrı.
    fn is_fresh(&mut self, o: &ToolObservation<'_>) -> Option<bool> {
        match o.name {
            tool::MANAGE_TODOS | tool::MEMORY_ADD => return None,
            _ if o.is_error || is_miss(o.result) => return Some(false),
            tool::READ_FILE => {
                let shown = shown_range(o.result);
                let ranges = self.read_ranges.entry(read_path(o.args)).or_default();
                let fresh = !mostly_covered(ranges, shown);
                ranges.push(shown);
                return Some(fresh);
            }
            tool::WRITE_FILE | tool::EDIT_FILE => {
                let path = read_path(o.args);
                self.read_ranges.remove(&path);
                self.lost_ranges.remove(&path);
                self.reread_rounds = 0;
            }
            tool::POWERSHELL => {
                self.read_ranges.clear();
                self.reread_rounds = 0;
            }
            _ => {}
        }
        // Yazma ve komutlarda argüman da ayırt edicidir; salt okumada yalnızca sonuç önemlidir.
        let args = match o.name {
            tool::WRITE_FILE | tool::EDIT_FILE | tool::POWERSHELL | tool::RUN_BACKGROUND_JOB => o.args.to_string(),
            _ => String::new(),
        };
        Some(self.seen.insert(hash_of(&[o.name, &args, o.result])))
    }

    /// Turdaki tüm okumalar bağlamdan düşmüş satırlara mı ait? Okuma yoksa `None`.
    fn only_rereads(&self, calls: &[ToolObservation<'_>]) -> Option<bool> {
        let mut reads = calls.iter().filter(|c| c.name == tool::READ_FILE && !c.is_error).peekable();
        reads.peek()?;
        Some(reads.all(|c| self.lost_ranges.get(&read_path(c.args)).is_some_and(|r| mostly_covered(r, shown_range(c.result)))))
    }

    pub fn observe_round(&mut self, calls: &[ToolObservation<'_>]) -> ProgressVerdict {
        let reread = self.only_rereads(calls) == Some(true);
        let verdicts: Vec<bool> = calls.iter().filter_map(|c| self.is_fresh(c)).collect();
        if verdicts.is_empty() {
            return ProgressVerdict::Continue;
        }
        if verdicts.contains(&true) {
            self.stale_rounds = 0;
            if reread {
                self.reread_rounds += 1;
                let n = self.reread_rounds;
                if REREAD_NUDGE_AT.contains(&n) {
                    return ProgressVerdict::Nudge(format!(
                        "[YENİDEN OKUMA UYARISI: {n} turdur, daha önce okuduğun ama bağlamdan düşen satırları okuyorsun. Bu dosyalar bağlama birlikte sığmıyor; baştan okumak aynı yere döndürür. Şu ana kadarki bulgularını dosya:satır ile şimdi metin olarak yaz, eksik kalan noktalar için search_files ve dar satır aralığı kullan, yeterliyse yanıtı ver.]"
                    ));
                }
                if n >= REREAD_STOP_AT {
                    return ProgressVerdict::Stop(format!("{n} tur boyunca bağlama sığmayan aynı dosyalar yeniden okundu"));
                }
            }
            return ProgressVerdict::Continue;
        }
        self.stale_rounds += 1;
        let n = self.stale_rounds;
        match n {
            NUDGE_AT => ProgressVerdict::Nudge(format!(
                "[İLERLEME UYARISI: son {n} tur yeni bilgi getirmedi (tekrar okuma, boş arama veya hata). Elindeki sonuçları kullan; farklı bir araç ya da yaklaşım seç. Arka plan işini bekliyorsan turu bitir, iş bitince haber verilir.]"
            )),
            SECOND_NUDGE_AT => ProgressVerdict::Nudge(format!(
                "[SON UYARI: {n} turdur ilerleme yok. Şimdi ya işi tamamlayacak somut adımı at ya da neyin engellediğini kullanıcıya yaz. Devam ederse araçlar kapatılacak.]"
            )),
            _ if n >= STOP_AT => ProgressVerdict::Stop(format!("{n} tur boyunca araçlardan yeni bilgi veya ilerleme gelmedi")),
            _ => ProgressVerdict::Continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round(g: &mut ProgressGuard, name: &str, args: Value, result: &str, is_error: bool) -> ProgressVerdict {
        g.observe_round(&[ToolObservation { name, args: &args, result, is_error }])
    }

    #[test]
    fn overlapping_rereads_are_nudged_then_stopped() {
        let mut g = ProgressGuard::default();
        let mut nudges = 0;
        for i in 0..20u64 {
            let res = format!("[Satır {}..{} / Toplam 700]\nx", 1 + i, 120 + i);
            match round(&mut g, "read_file", json!({"path": "a.rs", "start_line": 1 + i}), &res, false) {
                ProgressVerdict::Nudge(_) => nudges += 1,
                ProgressVerdict::Stop(_) => {
                    assert_eq!((nudges, i), (2, 10));
                    return;
                }
                ProgressVerdict::Continue => {}
            }
        }
        panic!("durdurulmadı");
    }

    #[test]
    fn long_productive_work_is_never_interrupted() {
        let mut g = ProgressGuard::default();
        for i in 0..400u64 {
            let r = format!("[Satır {}..{} / Toplam 99999]\nx", i * 100 + 1, i * 100 + 100);
            assert_eq!(round(&mut g, "read_file", json!({"path": "b.rs"}), &r, false), ProgressVerdict::Continue);
        }
        // düzenle → aynı aralığı yeniden oku → test et döngüsü meşrudur
        for i in 0..50 {
            let e = json!({"path": "b.rs", "old_text": i});
            assert_eq!(round(&mut g, "edit_file", e, &format!("Düzenlendi {i}"), false), ProgressVerdict::Continue);
            round(&mut g, "read_file", json!({"path": "b.rs"}), "[Satır 1..50 / Toplam 99999]\nx", false);
            assert_eq!(round(&mut g, "powershell", json!({"command": "cargo test"}), &format!("1 failed; {i}"), false), ProgressVerdict::Continue);
        }
    }

    #[test]
    fn rereading_after_context_clear_is_nudged_then_stopped_but_edits_reset_it() {
        let read = |g: &mut ProgressGuard, i: u64| {
            let r = format!("[Satır {}..{} / Toplam 9000]\nx", i * 100 + 1, i * 100 + 100);
            round(g, "read_file", json!({"path": "c.rs"}), &r, false)
        };
        let mut g = ProgressGuard::default();
        for i in 0..30 {
            assert_eq!(read(&mut g, i), ProgressVerdict::Continue);
        }
        g.reset_seen();
        assert_eq!(read(&mut g, 40), ProgressVerdict::Continue, "yeni bölüm yeniden okuma değildir");
        let verdicts: Vec<_> = (0..14).map(|i| read(&mut g, i)).collect();
        assert!(matches!(verdicts[2], ProgressVerdict::Nudge(_)) && matches!(verdicts[7], ProgressVerdict::Nudge(_)));
        assert_eq!(verdicts.iter().filter(|v| **v != ProgressVerdict::Continue).count(), 3);
        assert!(matches!(verdicts[13], ProgressVerdict::Stop(_)));

        let mut g = ProgressGuard::default();
        for step in 0..40 {
            read(&mut g, 0);
            g.reset_seen();
            assert_eq!(read(&mut g, 0), ProgressVerdict::Continue, "adım {step}");
            round(&mut g, "edit_file", json!({"path": "c.rs", "old_text": step}), &format!("ok {step}"), false);
        }
    }

    #[test]
    fn alternating_identical_results_and_errors_count_as_stale() {
        let mut g = ProgressGuard::default();
        let mut last = ProgressVerdict::Continue;
        for i in 0..14 {
            let (n, r) = if i % 2 == 0 { ("list_directory", "file\ta") } else { ("find_tool", "yok") };
            last = round(&mut g, n, json!({"q": i}), r, false);
            if matches!(last, ProgressVerdict::Stop(_)) {
                break;
            }
        }
        assert!(matches!(last, ProgressVerdict::Stop(_)));
        assert_eq!(round(&mut g, "manage_todos", json!({}), "x", false), ProgressVerdict::Continue);
    }
}
