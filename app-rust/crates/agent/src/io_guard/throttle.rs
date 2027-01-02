//! Disk hızına göre motorun ne kadar bekletileceğini hesaplar.

use super::*;

/// Bu süre dolana kadar okuma ve yazma sınırsızdır; koruma yalnızca daha uzun süren yüklenmede, disk ısınmışsa devreye girer.
pub const IO_GUARD_BURST_GRACE_MS: u64 = 6_000;

pub(super) const MAX_SINGLE_PAUSE_MS: u64 = 60;

pub(super) const MIN_SINGLE_PAUSE_MS: u64 = 20;

pub(super) const RATE_WINDOW_MS: u64 = 1200;

/// Disk, üreticisinin uyarı sıcaklığına bu kadar derece yaklaşınca sıcak sayılır; ancak ikinci değer kadar soğuyunca bırakılır.
pub(super) const HOT_MARGIN_C: i32 = 8;

pub(super) const COOL_MARGIN_C: i32 = 12;

/// Sürekli limit aşımı sayacı (6 sn sınırsız süre için saf fonksiyon).
pub fn update_sustained_over_ms(
    sustained_over_ms: u64,
    total_mb_s: f64,
    max_mb_s: u32,
    dt_ms: u64,
) -> u64 {
    let limit = max_mb_s.clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S) as f64;
    if total_mb_s > limit {
        sustained_over_ms
            .saturating_add(dt_ms)
            .min(IO_GUARD_BURST_GRACE_MS.saturating_add(60_000))
    } else if total_mb_s <= limit * 0.85 {
        sustained_over_ms.saturating_sub(dt_ms.saturating_mul(2))
    } else {
        sustained_over_ms
    }
}

/// Motorun SSD'den gerçekten aktardığı bayt. Süreç sayacı tek başına yanıltır: bellek eşlemeyle okunan modeli hiç saymaz,
/// diske inmeden önbellekten gelen okumayı ise sayar. Bu yüzden diskin kendi sayacı tavandır; motor sayfa hatasıyla
/// okuyorsa disk trafiği ona yazılır. Diskin sayacı okunamıyorsa süreç sayacı kullanılır.
pub fn engine_disk_bytes(counted: u64, paged: u64, disk: Option<u64>) -> u64 {
    match disk {
        Some(disk) => counted.saturating_add(paged).min(disk),
        None => counted,
    }
}

/// Frenleme gerekir mi? Disk sıcaklığını bildiriyorsa yalnızca uyarı sınırına yaklaşınca; bildirmiyorsa yük süresi tek ölçüdür.
pub fn disk_needs_rest(was_hot: bool, heat: Option<(i32, i32)>) -> bool {
    heat.is_none_or(|(now, limit)| limit - now <= if was_hot { COOL_MARGIN_C } else { HOT_MARGIN_C })
}

/// Token-bucket frenleme süresi hesabı (birim test edilebilir saf fonksiyon).
pub fn compute_throttle_step(
    debt_bytes: f64,
    delta_total_bytes: u64,
    dt_sec: f64,
    max_mb_s: u32,
) -> (f64, u64) {
    let limit_bps = (max_mb_s.clamp(IO_GUARD_MIN_MB_S, IO_GUARD_MAX_MB_S) as f64) * 1024.0 * 1024.0;
    let allowed = limit_bps * dt_sec.max(0.02);
    let mut next_debt = (debt_bytes + delta_total_bytes as f64 - allowed).clamp(0.0, limit_bps * 1.8);
    if next_debt > limit_bps * 0.05 {
        let pause_ms = ((next_debt / limit_bps) * 1000.0)
            .clamp(MIN_SINGLE_PAUSE_MS as f64, MAX_SINGLE_PAUSE_MS as f64)
            .round() as u64;
        next_debt = (next_debt - limit_bps * (pause_ms as f64 / 1000.0)).max(0.0);
        (next_debt, pause_ms)
    } else {
        (next_debt, 0)
    }
}
