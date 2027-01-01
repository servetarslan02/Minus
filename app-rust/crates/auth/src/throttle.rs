//! Yanlış deneme ve istek sayısı sınırları. Zamanı çağıran verir.

use std::{
    collections::HashMap,
    hash::Hash,
    net::IpAddr,
    time::{Duration, Instant},
};

const FREE_TRIES: u32 = 5;
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
/// Bu kadar sessizlikten sonra eski denemeler unutulur.
const FORGET: Duration = Duration::from_secs(60 * 60);
const MAX_SOURCES: usize = 512;

struct Tries {
    count: u32,
    last: Instant,
}

impl Tries {
    fn wait(&self) -> Duration {
        match self.count.checked_sub(FREE_TRIES) {
            None => Duration::ZERO,
            Some(extra) => Duration::from_secs(1 << extra.min(10)).min(LONGEST_WAIT),
        }
    }
}

/// Kaynak başına yanlış denemeler: ilk beşi beklemesiz, sonrası her seferinde iki kat bekleme.
#[derive(Default)]
pub struct Throttle(HashMap<IpAddr, Tries>);

/// IPv6'da bir ev ya da sunucu en az bir /64 alır; adres değiştirerek sıfırdan başlayamasın.
fn source(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & (u128::MAX << 64)).into()),
        v4 => v4,
    }
}

impl Throttle {
    /// Kaynağın daha ne kadar bekleyeceği.
    pub fn blocked(&self, ip: IpAddr, now: Instant) -> Option<Duration> {
        let tries = self.0.get(&source(ip))?;
        (tries.last + tries.wait()).checked_duration_since(now).filter(|left| !left.is_zero())
    }

    /// Yanlış denemeyi yazar; kaynağın toplam denemesini döner.
    pub fn failed(&mut self, ip: IpAddr, now: Instant) -> u32 {
        let ip = source(ip);
        if self.0.len() >= MAX_SOURCES && !self.0.contains_key(&ip) {
            self.0.retain(|_, t| now.saturating_duration_since(t.last) < FORGET);
            // Hâlâ doluysa en az deneyen gider: çok kaynaktan gelen saldırgan kendi cezasını sildiremez.
            if self.0.len() >= MAX_SOURCES
                && let Some(mildest) = self.0.iter().min_by_key(|(_, t)| (t.count, t.last)).map(|(ip, _)| *ip)
            {
                self.0.remove(&mildest);
            }
        }
        let tries = self.0.entry(ip).or_insert(Tries { count: 0, last: now });
        if now.saturating_duration_since(tries.last) >= FORGET {
            tries.count = 0;
        }
        tries.count = tries.count.saturating_add(1);
        tries.last = now;
        tries.count
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Anahtar başına istek payı: kova `size` kadar birikir, `refill` sürede yeniden dolar.
pub struct Bucket<K> {
    size: f64,
    refill: Duration,
    left: HashMap<K, (f64, Instant)>,
}

impl<K: Hash + Eq> Bucket<K> {
    pub fn new(size: u32, refill: Duration) -> Self {
        Self { size: size.into(), refill, left: HashMap::new() }
    }

    pub fn take(&mut self, key: K, now: Instant) -> bool {
        let (size, rate) = (self.size, self.size / self.refill.as_secs_f64());
        let full = |left: f64, at: Instant| (left + now.saturating_duration_since(at).as_secs_f64() * rate).min(size);
        if self.left.len() >= MAX_SOURCES {
            self.left.retain(|_, (left, at)| full(*left, *at) < size);
        }
        // Dolu kovalar atıldığı hâlde yer yoksa yeni gelen bekler; eskilerin sayacı silinmez.
        if self.left.len() >= MAX_SOURCES && !self.left.contains_key(&key) {
            return false;
        }
        let slot = self.left.entry(key).or_insert((size, now));
        *slot = (full(slot.0, slot.1), now);
        let ok = slot.0 >= 1.0;
        if ok {
            slot.0 -= 1.0;
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn waiting_grows_and_is_per_source() {
        let (mut t, start) = (Throttle::default(), Instant::now());
        let (bad, good) = (ip("192.168.1.66"), ip("192.168.1.50"));
        for _ in 0..4 {
            t.failed(bad, start);
            assert_eq!(t.blocked(bad, start), None);
        }
        let mut waits = Vec::new();
        for _ in 0..14 {
            t.failed(bad, start);
            waits.push(t.blocked(bad, start).unwrap().as_secs());
        }
        assert_eq!(waits[..5], [1, 2, 4, 8, 16]);
        assert_eq!(waits.last(), Some(&900));
        assert_eq!(t.blocked(good, start), None, "başka cihaz etkilenmez");
        assert_eq!(t.blocked(bad, start + Duration::from_secs(901)), None);
        assert_eq!(t.failed(bad, start + FORGET), 1);
    }

    #[test]
    fn changing_ipv6_suffix_or_flooding_does_not_reset_the_count() {
        let (mut t, now) = (Throttle::default(), Instant::now());
        for i in 1..=20u16 {
            t.failed(ip(&format!("2001:db8:1:2::{i:x}")), now);
        }
        assert!(t.blocked(ip("2001:db8:1:2:ffff::1"), now).is_some());
        assert!(t.blocked(ip("2001:db8:1:3::1"), now).is_none());
        for i in 0..5000u32 {
            t.failed(IpAddr::from((0x0a00_0000 + i).to_be_bytes()), now);
        }
        assert!(t.0.len() <= MAX_SOURCES);
        assert!(t.blocked(ip("2001:db8:1:2::9"), now).is_some());
        assert!(t.blocked(ip("::ffff:10.0.0.1"), now).is_none());
    }

    #[test]
    fn a_bucket_refills_over_time() {
        let (mut b, now) = (Bucket::new(3, Duration::from_secs(60)), Instant::now());
        assert_eq!([(); 5].map(|()| b.take("a", now)), [true, true, true, false, false]);
        assert!(b.take("b", now));
        assert!(!b.take("a", now + Duration::from_secs(19)) && b.take("a", now + Duration::from_secs(40)));
    }
}
