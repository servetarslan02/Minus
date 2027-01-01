//! Cihaz eşleştirme: bilgisayar kısa ömürlü bir kod gösterir, telefon kodu yazar, bilgisayardaki kullanıcı onaylar, telefon
//! onayı bir kez teslim alır; anahtarı ancak o an üretilir, alınmayan onaydan geriye anahtar kalmaz. Aynı anda tek eşleştirme yürür. Zamanı çağıran verir.

use crate::{clean_name, constant_time_eq, generate_ephemeral_secret, sha256_hex, Level};

pub const CODE_TTL_MS: i64 = 2 * 60 * 1000;
/// Kod yazıldıktan sonra bilgisayardaki onay için verilen süre.
const APPROVAL_TTL_MS: i64 = 3 * 60 * 1000;
const MAX_WRONG: u32 = 5;
/// 0/O ve 1/I/L karışmasın diye 32 karakter (Crockford); 8 karakter 40 bit eder.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Kodu doğru yazan, onay bekleyen cihaz.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub id: String,
    pub name: String,
    pub from: String,
    /// İki ekranda da görünür; kullanıcı aynı cihaz olduğunu bundan anlar.
    pub check: String,
    /// Telefon şifreli bir yoldan mı geldi?
    pub encrypted: bool,
    pub expires_ms: i64,
}

/// Kullanıcının bilgisayarda verdiği izin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub name: String,
    pub level: Level,
    pub days: i64,
}

enum Stage {
    Idle,
    /// Kodun özeti tutulur.
    Code { hash: String, wrong: u32, expires_ms: i64 },
    Waiting { claim: Claim, token: String },
    /// Onaylandı; ilk soruşta teslim edilir ve silinir.
    Ready { grant: Grant, token: String, expires_ms: i64 },
    Refused { token: String, expires_ms: i64 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairError {
    /// Kod yok, yanlış, süresi dolmuş ya da kullanılmış. Hangisi olduğu dışarıya söylenmez.
    Code,
    Random,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    Waiting,
    Approved(Grant),
    Refused,
    Gone,
}

pub struct Pairing(Stage);

impl Default for Pairing {
    fn default() -> Self {
        Self(Stage::Idle)
    }
}

fn normal(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(64)
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect()
}

fn same(a: &str, b: &str) -> bool {
    constant_time_eq(a.as_bytes(), b.as_bytes())
}

impl Pairing {
    fn settle(&mut self, now: i64) {
        let end = match &self.0 {
            Stage::Idle => return,
            Stage::Code { expires_ms, .. } | Stage::Ready { expires_ms, .. } | Stage::Refused { expires_ms, .. } => *expires_ms,
            Stage::Waiting { claim, .. } => claim.expires_ms,
        };
        if now >= end {
            self.0 = Stage::Idle;
        }
    }

    /// Yeni kod üretir; önceki kod ve onay bekleyen cihaz düşer. Kod `ABCD-EFGH` biçimindedir.
    pub fn start(&mut self, now: i64) -> Result<String, PairError> {
        self.0 = Stage::Idle;
        let secret = generate_ephemeral_secret().map_err(|_| PairError::Random)?;
        let bits = u64::from_str_radix(&secret[..10], 16).map_err(|_| PairError::Random)?;
        let code: String = (0..8).map(|i| ALPHABET[(bits >> (i * 5)) as usize & 31] as char).collect();
        self.0 = Stage::Code { hash: sha256_hex(code.as_bytes()), wrong: 0, expires_ms: now + CODE_TTL_MS };
        Ok(format!("{}-{}", &code[..4], &code[4..]))
    }

    /// Telefonun yazdığı kod. Doğruysa kod biter; telefon, onayı soracağı gizli belirteci ve eşleştirme sayısını alır.
    pub fn claim(&mut self, code: &str, name: &str, from: &str, encrypted: bool, now: i64) -> Result<(String, Claim), PairError> {
        self.settle(now);
        let Stage::Code { hash, wrong, .. } = &mut self.0 else { return Err(PairError::Code) };
        if !same(hash, &sha256_hex(normal(code).as_bytes())) {
            *wrong += 1;
            if *wrong >= MAX_WRONG {
                self.0 = Stage::Idle;
            }
            return Err(PairError::Code);
        }
        let token = generate_ephemeral_secret().map_err(|_| PairError::Random)?;
        let other = generate_ephemeral_secret().map_err(|_| PairError::Random)?;
        let number = u32::from_str_radix(&other[32..40], 16).map_err(|_| PairError::Random)? % 10_000;
        let claim = Claim { id: other[..16].to_string(), name: clean_name(name), from: clean_name(from), check: format!("{number:04}"), encrypted, expires_ms: now + APPROVAL_TTL_MS };
        self.0 = Stage::Waiting { claim: claim.clone(), token: token.clone() };
        Ok((token, claim))
    }

    /// Onay bekleyen cihaz.
    pub fn waiting(&mut self, now: i64) -> Option<Claim> {
        self.settle(now);
        if let Stage::Waiting { claim, .. } = &self.0 { Some(claim.clone()) } else { None }
    }

    /// Geçerli kodun bitişi.
    pub fn code_expires(&mut self, now: i64) -> Option<i64> {
        self.settle(now);
        if let Stage::Code { expires_ms, .. } = self.0 { Some(expires_ms) } else { None }
    }

    /// Kullanıcının kararı; `grant` boşsa ret. Başka bir cihazın araya girmediği `id` ile doğrulanır.
    pub fn decide(&mut self, id: &str, grant: Option<Grant>, now: i64) -> bool {
        self.settle(now);
        let Stage::Waiting { claim, token } = &self.0 else { return false };
        if claim.id != id {
            return false;
        }
        let (token, expires_ms) = (token.clone(), now + CODE_TTL_MS);
        self.0 = match grant {
            Some(grant) => Stage::Ready { grant, token, expires_ms },
            None => Stage::Refused { token, expires_ms },
        };
        true
    }

    /// Telefonun sorusu. Onay yalnızca bir kez teslim edilir.
    pub fn poll(&mut self, asked: &str, now: i64) -> Poll {
        self.settle(now);
        let (Stage::Waiting { token, .. } | Stage::Ready { token, .. } | Stage::Refused { token, .. }) = &self.0 else { return Poll::Gone };
        if !same(token, asked) {
            return Poll::Gone;
        }
        match &self.0 {
            Stage::Waiting { .. } => Poll::Waiting,
            Stage::Refused { .. } => Poll::Refused,
            _ => match std::mem::replace(&mut self.0, Stage::Idle) {
                Stage::Ready { grant, .. } => Poll::Approved(grant),
                _ => Poll::Gone,
            },
        }
    }

    pub fn is_idle(&mut self, now: i64) -> bool {
        self.settle(now);
        matches!(self.0, Stage::Idle)
    }

    pub fn cancel(&mut self) {
        self.0 = Stage::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(name: &str) -> Option<Grant> {
        Some(Grant { name: name.into(), level: Level::Chat, days: 7 })
    }

    #[test]
    fn a_phone_gets_its_approval_once_and_only_after_the_user_agrees() {
        let mut p = Pairing::default();
        let code = p.start(0).unwrap();
        assert!(code.len() == 9 && code.as_bytes()[4] == b'-');
        let (token, claim) = p.claim(&format!(" {} ", code.to_lowercase().replace('0', "o")), "Tel\n", "1.2.3.4", true, 10).unwrap();
        assert_eq!((claim.name.as_str(), claim.check.len()), ("Tel", 4));
        assert_eq!(p.claim(&code, "saldırgan", "", true, 11), Err(PairError::Code), "kod tek kullanımlık");
        assert_eq!(p.poll(&token, 12), Poll::Waiting);
        assert!(!p.decide("baska", grant("a"), 13));
        assert!(p.decide(&claim.id, grant("a"), 13));
        assert!(!p.decide(&claim.id, grant("b"), 13));
        assert_eq!(p.poll("tahmin", 14), Poll::Gone);
        assert_eq!(p.poll(&token, 14), Poll::Approved(grant("a").unwrap()));
        assert_eq!(p.poll(&token, 15), Poll::Gone);
    }

    #[test]
    fn guessing_kills_the_code_and_time_ends_every_stage() {
        let mut p = Pairing::default();
        let code = p.start(0).unwrap();
        for _ in 0..MAX_WRONG {
            assert_eq!(p.claim("AAAA-AAAA", "", "", true, 1), Err(PairError::Code));
        }
        assert_eq!(p.claim(&code, "", "", true, 1), Err(PairError::Code), "beş yanlıştan sonra doğru kod da geçmez");

        let code = p.start(0).unwrap();
        assert!(p.code_expires(1).is_some());
        assert_eq!(p.claim(&code, "", "", true, CODE_TTL_MS), Err(PairError::Code));

        let code = p.start(0).unwrap();
        let (token, claim) = p.claim(&code, "", "", true, 1).unwrap();
        assert!(!p.decide(&claim.id, grant("k"), 1 + APPROVAL_TTL_MS));
        assert_eq!(p.poll(&token, 1 + APPROVAL_TTL_MS), Poll::Gone);

        let code = p.start(0).unwrap();
        let (token, claim) = p.claim(&code, "", "", true, 1).unwrap();
        assert!(p.decide(&claim.id, None, 2));
        assert_eq!(p.poll(&token, 3), Poll::Refused);
        let old = p.start(4).unwrap();
        let new = p.start(5).unwrap();
        assert!(old != new && p.claim(&old, "", "", true, 6).is_err() && p.claim(&new, "", "", true, 6).is_ok());
    }
}
