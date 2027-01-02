//! Hata veren kaynağı bir süre dinlendirir.

use minus_core::Locked as _;
use super::*;

/// Kaynağın neden sonuç veremediği; metni kullanıcı ve model görür.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Failure {
    /// Bot engeli.
    Blocked,
    /// Kullanım sınırı.
    Limit,
    /// Oturum ya da geçerli anahtar istiyor.
    Login,
    /// Yanıt geldi ama tanınmadı.
    Changed,
    /// Bağlantı, zaman aşımı ya da sunucu hatası.
    Down(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blocked => f.write_str("aramayı geçici olarak engelledi"),
            Self::Limit => f.write_str("kullanım sınırı doldu"),
            Self::Login => f.write_str("oturum ya da geçerli anahtar istiyor"),
            Self::Changed => f.write_str("yanıt biçimi değişmiş, okunamadı"),
            Self::Down(why) => f.write_str(why),
        }
    }
}

impl Failure {
    /// İlk ve en uzun dinlenme. DuckDuckGo'nun engeli, istek geldikçe uzayan bir penceredir (SearXNG belgesi: yaklaşık
    /// bir saat); sık yoklamak engeli canlı tutar. Kopan bağlantı ise çabuk düzelir.
    pub(super) fn rest(&self) -> (Duration, Duration) {
        let minutes = |first: u64, longest: u64| (Duration::from_secs(first * 60), Duration::from_secs(longest * 60));
        match self {
            Self::Blocked | Self::Limit | Self::Login | Self::Changed => minutes(10, 60),
            Self::Down(_) => minutes(1, 10),
        }
    }
}

pub(super) struct Rest {
    pub(super) source: Source,
    pub(super) why: Failure,
    /// Art arda başarısızlık sayısı.
    pub(super) streak: u32,
    pub(super) failed_at: Instant,
    pub(super) until: Instant,
}

/// Başarısız kaynak bir süre denenmez; başarısızlık sürdükçe ara iki katına çıkar, ilk başarıda sıfırlanır.
#[derive(Default)]
pub struct Cooldown(pub(super) std::sync::Mutex<Vec<Rest>>);

impl Cooldown {
    pub(super) fn list(&self) -> std::sync::MutexGuard<'_, Vec<Rest>> {
        self.0.locked()
    }

    /// Kaynak şimdi denenebilir mi? Dinlenmesi biten kaynağı aynı anda gelen aramalardan yalnızca ilki yoklar;
    /// ötekiler o sırada sıradaki kaynağa gider.
    pub(super) fn admit(&self, source: Source, now: Instant) -> Result<(), (Failure, Duration)> {
        let mut list = self.list();
        let Some(rest) = list.iter_mut().find(|r| r.source == source) else { return Ok(()) };
        if now < rest.until {
            return Err((rest.why.clone(), rest.until - now));
        }
        rest.until = now + TOTAL_LIMIT;
        Ok(())
    }

    pub(super) fn resting(&self, source: Source, now: Instant) -> Option<Failure> {
        self.list().iter().find(|r| r.source == source && now < r.until).map(|r| r.why.clone())
    }

    pub(super) fn succeeded(&self, source: Source) {
        self.list().retain(|r| r.source != source);
    }

    /// `asked` denemenin başladığı an: aynı anda başlayan aramalar aynı engele takılınca bir kez sayılır.
    pub(super) fn failed(&self, source: Source, why: &Failure, asked: Instant, now: Instant) {
        let mut list = self.list();
        let before = list.iter().position(|r| r.source == source).map(|i| list.remove(i));
        let streak = match &before {
            Some(rest) if asked <= rest.failed_at => rest.streak,
            Some(rest) => rest.streak + 1,
            None => 1,
        };
        let (first, longest) = why.rest();
        let until = now + first.saturating_mul(1 << (streak - 1).min(10)).min(longest);
        list.push(Rest { source, why: why.clone(), streak, failed_at: now, until });
    }
}

pub(super) static COOLDOWN: std::sync::LazyLock<Cooldown> = std::sync::LazyLock::new(Cooldown::default);
