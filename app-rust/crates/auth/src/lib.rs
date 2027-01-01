//! Uzaktan erişimin ayarı, erişim anahtarları ve Cloudflare tüneli. Varsayılan olarak her şey kapalıdır.

mod pairing;
mod throttle;
mod tunnel;

pub use pairing::{Claim, Grant, PairError, Pairing, Poll, CODE_TTL_MS};
pub use throttle::{Bucket, Throttle};
pub use tunnel::{start_cloudflare_tunnel, stop_cloudflare_tunnel, tunnel_status};

use minus_core::{now_ms, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::Path,
};

/// Anahtar sayısının sınırı.
pub const MAX_KEYS: usize = 32;
const KEY_PREFIX: &str = "jvs_";
const HASH_PREFIX: &str = "sha256:";
/// Listede anahtarı tanımaya yeten, anahtarı ele vermeyen özet başı.
const KEY_ID_LEN: usize = 12;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Yeni bir cihazın anahtarı bu kadar gün geçer; süre seçilirken en çok `MAX_KEY_DAYS` istenebilir.
pub const DEFAULT_KEY_DAYS: i64 = 30;
pub const MAX_KEY_DAYS: i64 = 90;

/// Cihazın yapabilecekleri, azdan çoğa. Hiçbiri bilgisayarda onaysız komut çalıştıramaz ya da dosya değiştiremez.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Level {
    /// Sohbetleri görür.
    #[default]
    #[serde(rename = "oku")]
    Read,
    /// Mesaj da yazar; model yalnızca zararsız araçları kullanır.
    #[serde(rename = "sohbet")]
    Chat,
    /// Tehlikeli araçlar da istenebilir; her biri bilgisayarda tek tek onaylanır.
    #[serde(rename = "onayli")]
    Approve,
}

impl Level {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "oku" => Some(Self::Read),
            "sohbet" => Some(Self::Chat),
            "onayli" => Some(Self::Approve),
            _ => None,
        }
    }
}

/// Tanınmayan düzey (bozuk ya da daha yeni sürümün dosyası) en düşüğüne iner.
impl<'de> Deserialize<'de> for Level {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Value::deserialize(d)?.as_str().and_then(Self::parse).unwrap_or_default())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyInfo {
    pub name: String,
    pub created_ms: i64,
    pub level: Level,
    /// Bu andan sonra geçmez. 0: süresiz; yalnızca bu alan yokken üretilmiş eski anahtarlarda.
    pub expires_ms: i64,
    /// Anahtar şifresiz bir bağlantıda görüldü: ağdaki biri kopyalamış olabilir.
    pub exposed: bool,
    pub last_seen_ms: i64,
}

impl KeyInfo {
    pub fn expired(&self, now: i64) -> bool {
        self.expires_ms != 0 && now >= self.expires_ms
    }
}

/// Dışarıdan gelen isteğin neden geri çevrildiği.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    Off,
    Missing,
    Wrong,
    Expired,
}

impl KeyError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Off => "Uzaktan erişim kapalı. Bilgisayardaki Minus'tan açın.",
            Self::Missing => "Bu cihaz eşleştirilmemiş. Bilgisayardaki Minus'tan eşleştirme kodu alın.",
            Self::Wrong => "Bu cihazın anahtarı geçersiz ya da iptal edilmiş. Yeniden eşleştirin.",
            Self::Expired => "Bu cihazın süresi doldu. Yeniden eşleştirin.",
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteAuthConfig {
    pub enabled: bool,
    pub bind_lan: bool,
    /// Artık yetki vermez: izin cihaz başınadır. Önceki sürüme dönülürse orada araçları kapalı tuttuğu için saklanır.
    pub disable_tools_remote: bool,
    /// Şifresiz bağlantıda (ev ağında düz http) da mesaj yazılabilsin.
    pub allow_plain_http: bool,
    /// Anahtarların özetleri; kendileri yalnızca üretildikleri anda görünür.
    pub api_keys: HashSet<String>,
    /// Özete göre ad ve üretim zamanı. Eski anahtarlarda yoktur.
    pub key_info: BTreeMap<String, KeyInfo>,
}

impl std::fmt::Debug for RemoteAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteAuthConfig")
            .field("enabled", &self.enabled)
            .field("bind_lan", &self.bind_lan)
            .field("disable_tools_remote", &self.disable_tools_remote)
            .field("api_keys", &format!("<{} redacted key(s)>", self.api_keys.len()))
            .finish()
    }
}

impl Default for RemoteAuthConfig {
    fn default() -> Self {
        Self { enabled: false, bind_lan: false, disable_tools_remote: true, allow_plain_http: false, api_keys: HashSet::new(), key_info: BTreeMap::new() }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

pub fn sha256_hex(input: &[u8]) -> String {
    hex(&Sha256::digest(input))
}

/// Anahtarın diske yazılan hâli.
pub fn hash_api_key(raw: &str) -> String {
    format!("{HASH_PREFIX}{}", sha256_hex(raw.trim().as_bytes()))
}

/// Süresi, ilk farkın nerede olduğunu ele vermeyen karşılaştırma.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && std::hint::black_box(a.iter().zip(b).fold(0, |diff, (x, y)| diff | (x ^ y))) == 0
}

/// İşletim sisteminin rastgele kaynağından 256 bit, onaltılık.
pub fn generate_ephemeral_secret() -> Result<String, &'static str> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "İşletim sisteminin rastgele sayı kaynağı okunamadı.")?;
    Ok(hex(&bytes))
}

impl RemoteAuthConfig {
    /// Anahtarın kayıtlı özeti. Özetin kendisi anahtar yerine geçmez.
    pub fn find_key(&self, candidate: &str) -> Option<&str> {
        let candidate = candidate.trim();
        if candidate.is_empty() || candidate.starts_with(HASH_PREFIX) {
            return None;
        }
        let hash = hash_api_key(candidate);
        self.api_keys.iter().filter(|stored| constant_time_eq(stored.as_bytes(), hash.as_bytes())).last().map(String::as_str)
    }

    /// Uzaktan gelen isteğin anahtarı geçerliyse özetini döner. Uzaktan erişim kapalıyken hiçbir anahtar geçmez.
    pub fn authorize(&self, api_key_hdr: Option<&str>, auth_hdr: Option<&str>) -> Result<&str, KeyError> {
        if !self.enabled {
            return Err(KeyError::Off);
        }
        let bearer = auth_hdr.and_then(|h| h.trim().split_once(' ')).filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map(|(_, token)| token);
        let Some(hash) = [api_key_hdr, bearer].into_iter().flatten().find_map(|key| self.find_key(key)) else {
            return Err(if api_key_hdr.or(auth_hdr).is_some() { KeyError::Wrong } else { KeyError::Missing });
        };
        if self.is_live(hash, now_ms()) { Ok(hash) } else { Err(KeyError::Expired) }
    }

    /// Cihaz hâlâ girebilir mi? Süren işler bunu yeniden sorar.
    pub fn is_live(&self, hash: &str, now: i64) -> bool {
        self.enabled && self.api_keys.contains(hash) && !self.key_info.get(hash).is_some_and(|info| info.expired(now))
    }

    /// Cihazın bu bağlantıdaki düzeyi. Şifresiz taşınmış anahtar, sahibi özellikle izin vermedikçe yalnızca okur.
    pub fn level_of(&self, hash: &str, plain_http: bool) -> Level {
        let info = self.key_info.get(hash).cloned().unwrap_or_default();
        if (plain_http || info.exposed) && !self.allow_plain_http { Level::Read } else { info.level }
    }

    pub fn generate_api_key(&mut self) -> Result<String, &'static str> {
        self.generate_named_key("")
    }

    pub fn generate_named_key(&mut self, name: &str) -> Result<String, &'static str> {
        self.issue_key(name, Level::Read, DEFAULT_KEY_DAYS)
    }

    pub fn issue_key(&mut self, name: &str, level: Level, days: i64) -> Result<String, &'static str> {
        // Süresi dolanlar yer tutmaz; dolduklarını söyleyebilmek için ancak yer gerekince silinirler.
        if self.api_keys.len() >= MAX_KEYS {
            let now = now_ms();
            self.key_info.retain(|hash, info| !info.expired(now) || !self.api_keys.remove(hash));
        }
        if self.api_keys.len() >= MAX_KEYS {
            return Err("En fazla 32 API anahtarı oluşturulabilir. Kullanmadıklarınızı iptal edin.");
        }
        let key = format!("{KEY_PREFIX}{}", generate_ephemeral_secret()?);
        let hash = hash_api_key(&key);
        let now = now_ms();
        let info = KeyInfo { name: clean_name(name), created_ms: now, level, expires_ms: now + days.clamp(1, MAX_KEY_DAYS) * DAY_MS, ..Default::default() };
        self.key_info.insert(hash.clone(), info);
        self.api_keys.insert(hash);
        Ok(key)
    }

    /// Listedeki kimlikten özete.
    pub fn hash_of_id(&self, id: &str) -> Option<&str> {
        let id = id.trim();
        self.api_keys.iter().find(|hash| key_id(hash) == id).map(String::as_str)
    }

    /// Anahtarı kendisiyle ya da listedeki kimliğiyle iptal eder.
    pub fn revoke_api_key(&mut self, key_or_id: &str) -> bool {
        let wanted = key_or_id.trim();
        let found = self.find_key(wanted).map(str::to_string).or_else(|| self.hash_of_id(wanted).map(str::to_string));
        found.is_some_and(|hash| {
            self.key_info.remove(&hash);
            self.api_keys.remove(&hash)
        })
    }

    /// Anahtarların adı, üretim zamanı ve iptal için kimliği; en yenisi önce.
    pub fn list_keys(&self) -> Vec<Value> {
        let now = now_ms();
        let mut keys: Vec<_> = self.api_keys.iter().map(|hash| (self.key_info.get(hash).cloned().unwrap_or_default(), key_id(hash))).collect();
        keys.sort_by(|(a, x), (b, y)| b.created_ms.cmp(&a.created_ms).then(x.cmp(y)));
        keys.into_iter().map(|(info, id)| json!({
            "id": id, "name": info.name, "created_ms": info.created_ms, "level": info.level, "expires_ms": info.expires_ms,
            "expired": info.expired(now), "exposed": info.exposed, "last_seen_ms": info.last_seen_ms,
        })).collect()
    }

    /// Dosyadaki ayar. Dosya yoksa varsayılan; okunamıyorsa uzaktan gelen hiçbir istek kabul edilmez.
    pub fn load(path: &Path) -> Self {
        let parsed = match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(e) => Err(e.to_string()),
            Ok(raw) => parse(&raw),
        };
        parsed.unwrap_or_else(|e| {
            eprintln!("[minus] uzaktan erişim ayarı okunamadı, dışarıdan gelen istekler reddedilecek ({}): {e}", path.display());
            Self { enabled: true, ..Self::default() }
        })
    }

    /// Ayarı yazar. Diskteki dosya bozuksa içindeki anahtarlar kaybolmasın diye önce kenara alınır.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let failed = |e: io::Error| format!("Uzaktan erişim ayarı kaydedilemedi: {e}");
        match fs::read_to_string(path) {
            Ok(raw) if parse(&raw).is_ok() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => fs::rename(path, path.with_file_name(format!("auth.json.bozuk-{}", now_ms()))).map_err(failed)?,
        }
        let content = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(path, &content).map_err(failed)
    }
}

fn parse(raw: &str) -> Result<RemoteAuthConfig, String> {
    let mut config: RemoteAuthConfig = serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    // İlk sürümler anahtarı düz metin saklardı.
    config.api_keys = config.api_keys.iter().filter(|k| !k.trim().is_empty()).map(|k| if k.starts_with(HASH_PREFIX) { k.clone() } else { hash_api_key(k) }).collect();
    Ok(config)
}

/// Cihazın adını karşı taraf yazar: görünmez ve yazı yönünü çeviren karakterler, ekranda başka bir şey gibi dursun diye kullanılabilir.
pub fn clean_name(name: &str) -> String {
    name.trim().chars().filter(|c| !c.is_control() && !is_deceptive(*c)).take(60).collect()
}

/// Görünmeyen ya da çevresindeki yazının sırasını değiştiren karakter.
pub fn is_deceptive(c: char) -> bool {
    matches!(c, '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// Listede ve ekranda görünen kısa kimlik.
pub fn key_id(hash: &str) -> &str {
    let digest = hash.strip_prefix(HASH_PREFIX).unwrap_or(hash);
    digest.get(..KEY_ID_LEN).unwrap_or(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> RemoteAuthConfig {
        RemoteAuthConfig { enabled: true, ..Default::default() }
    }

    #[test]
    fn a_key_works_only_while_remote_access_is_on() {
        let mut config = RemoteAuthConfig::default();
        let key = config.generate_api_key().unwrap();
        assert!(config.authorize(Some(&key), None).is_err(), "kapalıyken geçerli anahtar da geçmez");
        config.enabled = true;
        for (api_key, auth) in [(Some(key.clone()), None), (None, Some(format!("Bearer {key}"))), (None, Some(format!("bearer  {key} "))), (Some("yanlış".into()), Some(format!("Bearer {key}")))] {
            assert!(config.authorize(api_key.as_deref(), auth.as_deref()).is_ok(), "{api_key:?} {auth:?}");
        }
        let hash = hash_api_key(&key);
        for (api_key, auth) in [(None, None), (Some(""), None), (Some(hash.as_str()), None), (None, Some("ŞifreÇokBaytlıUTF8")), (None, Some("Basic abc"))] {
            assert!(config.authorize(api_key, auth).is_err(), "{api_key:?} {auth:?}");
        }
        assert!(key.starts_with("jvs_") && key.len() == 68);
        assert!(config.api_keys.contains(&hash) && !config.api_keys.contains(&key), "yalnızca özet saklanır");
        let shown = format!("{config:?}");
        assert!(!shown.contains(&key) && !shown.contains(&hash[7..]), "{shown}");
    }

    #[test]
    fn keys_are_listed_by_name_and_revoked_one_by_one() {
        let mut config = open();
        let phone = config.generate_named_key(" Telefon\n").unwrap();
        let tablet = config.generate_named_key("Tablet").unwrap();
        let listed = config.list_keys();
        assert_eq!(listed.len(), 2);
        let phone_row = listed.iter().find(|k| k["name"] == "Telefon").unwrap();
        assert!(!phone.contains(phone_row["id"].as_str().unwrap()));
        assert!(config.revoke_api_key(phone_row["id"].as_str().unwrap()));
        assert!(!config.revoke_api_key("yok") && !config.revoke_api_key(""));
        assert!(config.authorize(Some(&phone), None).is_err());
        assert!(config.authorize(Some(&tablet), None).is_ok());
        assert!(config.revoke_api_key(&tablet));
        assert!(config.key_info.is_empty());
        for _ in 0..MAX_KEYS {
            config.generate_api_key().unwrap();
        }
        assert!(config.generate_api_key().unwrap_err().contains("32"));
    }

    #[test]
    fn settings_survive_a_save_and_a_broken_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("minus_auth_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auth.json");
        assert_eq!(RemoteAuthConfig::load(&path), RemoteAuthConfig::default());

        let mut config = open();
        let key = config.generate_named_key("Şişli").unwrap();
        config.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains(&key));
        assert_eq!(RemoteAuthConfig::load(&path), config);

        // Önceki sürümün dosyası: düz metin anahtar, artık kullanılmayan alanlar, Not Defteri'nin BOM'u.
        fs::write(&path, "\u{feff}{\"enabled\":true,\"allowed_hosts\":[\"localhost\"],\"active_tunnel_host\":\"a.trycloudflare.com\",\"api_keys\":[\"jvs_eski\"]}").unwrap();
        let old = RemoteAuthConfig::load(&path);
        assert!(old.disable_tools_remote && old.authorize(Some("jvs_eski"), None).is_ok());
        assert!(old.api_keys.iter().all(|k| k.starts_with("sha256:")));
        assert_eq!(old.level_of(&hash_api_key("jvs_eski"), false), Level::Read, "eski anahtar en düşük izinle kalır");

        // Önceki sürümün adlı anahtarı ve tanınmayan bir düzey.
        let (named, odd) = (hash_api_key("jvs_adli"), hash_api_key("jvs_garip"));
        fs::write(&path, json!({ "enabled": true, "disable_tools_remote": false, "api_keys": [named, odd], "key_info": { named.clone(): { "name": "Telefon", "created_ms": 5 }, odd.clone(): { "name": "x", "level": "yonetici" } } }).to_string()).unwrap();
        let previous = RemoteAuthConfig::load(&path);
        assert!(previous.authorize(Some("jvs_adli"), None).is_ok());
        assert_eq!(previous.key_info[&named].name, "Telefon");
        assert!([&named, &odd].iter().all(|h| previous.level_of(h, false) == Level::Read));

        fs::write(&path, "{ bozuk").unwrap();
        let locked = RemoteAuthConfig::load(&path);
        assert!(locked.enabled && locked.disable_tools_remote && locked.api_keys.is_empty(), "okunamayan ayar dışarıya kapıyı açmaz");
        locked.save(&path).unwrap();
        let kept = fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("auth.json.bozuk-")).unwrap();
        assert_eq!(fs::read_to_string(kept.path()).unwrap(), "{ bozuk");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_device_has_its_own_level_and_end_date() {
        let mut config = open();
        let key = config.issue_key("a\u{202e}b\u{200b}c", Level::Approve, 9999).unwrap();
        let hash = hash_api_key(&key);
        let info = config.key_info[&hash].clone();
        assert_eq!((info.name.as_str(), info.expires_ms - info.created_ms), ("abc", MAX_KEY_DAYS * DAY_MS));
        assert_eq!(config.level_of(&hash, false), Level::Approve);
        assert_eq!(config.level_of(&hash, true), Level::Read, "düz http");
        config.key_info.get_mut(&hash).unwrap().exposed = true;
        assert_eq!(config.level_of(&hash, false), Level::Read, "bir kez açıkta giden anahtar şifreli yoldan da yazamaz");
        config.allow_plain_http = true;
        assert_eq!(config.level_of(&hash, true), Level::Approve);

        config.key_info.get_mut(&hash).unwrap().expires_ms = now_ms() - 1;
        assert_eq!(config.authorize(Some(&key), None), Err(KeyError::Expired));
        assert!(!config.is_live(&hash, now_ms()));
        for _ in 1..MAX_KEYS {
            config.generate_api_key().unwrap();
        }
        assert!(config.generate_api_key().is_ok(), "süresi dolan yerini bırakır");
        assert_eq!(config.authorize(Some(&key), None), Err(KeyError::Wrong));
        assert!(Level::Read < Level::Chat && Level::Chat < Level::Approve);
    }

    #[test]
    fn digests_and_comparison_are_right() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(constant_time_eq(b"ayni", b"ayni") && constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"ayni", b"aynI") && !constant_time_eq(b"a", b"ab"));
        assert_ne!(generate_ephemeral_secret(), generate_ephemeral_secret());
    }
}
