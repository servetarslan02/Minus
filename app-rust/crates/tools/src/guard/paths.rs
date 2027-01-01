//! Komutlardaki yolları tek biçime indirir ve silinince geri gelmeyecek yerleri tanır.

use super::shell::{lower, UNKNOWN};

/// Kök ya da bilinmeyen çalışma klasörüne göre çözülmüş yol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    root: Root,
    /// Küçük harfli klasör adları; `..` çözülmüş.
    parts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Root {
    Drive(char),
    /// `hklm`, `hkcu` ...
    Registry(String),
    /// Bilinmeyen çalışma klasörünün kaç üstü.
    Relative(usize),
    Unknown,
}

pub fn environment(name: &str) -> Option<String> {
    let name = lower(name.trim());
    let real = std::env::var(&name).ok().filter(|v| !v.trim().is_empty());
    let user = || home();
    real.or_else(|| {
        Some(match name.as_str() {
            "systemdrive" | "homedrive" => "C:".into(),
            "systemroot" | "windir" => r"C:\Windows".into(),
            "comspec" => r"C:\Windows\System32\cmd.exe".into(),
            "programdata" | "allusersprofile" => r"C:\ProgramData".into(),
            "programfiles" | "programw6432" => r"C:\Program Files".into(),
            "programfiles(x86)" => r"C:\Program Files (x86)".into(),
            "public" => r"C:\Users\Public".into(),
            "userprofile" | "home" => user(),
            "homepath" => user().get(2..)?.to_string(),
            "appdata" => format!(r"{}\AppData\Roaming", user()),
            "localappdata" => format!(r"{}\AppData\Local", user()),
            "temp" | "tmp" => format!(r"{}\AppData\Local\Temp", user()),
            "onedrive" | "onedriveconsumer" | "onedrivecommercial" => format!(r"{}\OneDrive", user()),
            _ => return None,
        })
    })
}

pub fn home() -> String {
    std::env::var("USERPROFILE").ok().filter(|v| v.len() > 3).unwrap_or_else(|| r"C:\Users\Kullanici".into())
}

/// Silinmesi her derinlikte zararlı klasörler.
const SYSTEM: &[&str] = &[
    "windows", "program files", "program files (x86)", "programdata", "appdata", "system32", "syswow64", "system volume information", "recovery", "boot", "efi",
];
/// Kullanıcı klasörünün kendisi silinmeyecek bölümleri.
const PERSONAL: &[&str] = &["desktop", "documents", "downloads", "pictures", "music", "videos", "appdata", "favorites", "contacts", "saved games", "onedrive", "3d objects", "belgeler", "masaüstü", "resimler", "indirilenler"];
const KEYS: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".kube"];

/// `*` ve `?` joker, `~1` kısa ad.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    if let Some((stem, _)) = pattern.split_once('~').filter(|(stem, n)| stem.len() >= 2 && n.starts_with(|c: char| c.is_ascii_digit())) {
        let short: String = name.chars().filter(|c| !matches!(c, ' ' | '.')).collect();
        return short.starts_with(stem);
    }
    fn walk(p: &[u8], t: &[u8]) -> bool {
        // Son joker'e geri dönerek doğrusal bellekle eşleştirir.
        let (mut i, mut j, mut star) = (0, 0, None);
        while j < t.len() {
            if i < p.len() && (p[i] == b'?' || p[i] == t[j]) {
                i += 1;
                j += 1;
            } else if i < p.len() && p[i] == b'*' {
                star = Some((i, j));
                i += 1;
            } else if let Some((s, from)) = star {
                i = s + 1;
                j = from + 1;
                star = Some((s, from + 1));
            } else {
                return false;
            }
        }
        p[i..].iter().all(|c| *c == b'*')
    }
    walk(pattern.as_bytes(), name.as_bytes())
}

fn any(part: &str, names: &[&str]) -> bool {
    names.iter().any(|n| name_matches(part, n))
}

impl Place {
    pub fn parse(raw: &str, cwd: Option<&Place>) -> Self {
        let mut text = lower(raw.trim().trim_matches(['"', '\''])).replace('/', "\\");
        // cmd değişkenleri PowerShell'den de geçebilir.
        while let Some((before, rest)) = text.split_once('%')
            && let Some((name, after)) = rest.split_once('%')
            && let Some(value) = environment(name)
        {
            text = format!("{before}{}{after}", lower(&value).replace('/', "\\"));
        }
        for prefix in [r"microsoft.powershell.core\", "filesystem::", "registry::", r"file:\\\", r"\\?\", r"\\.\", r"\??\"] {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest.to_string();
            }
        }
        // `\\localhost\C$\x` yerel sürücüdür.
        if let Some(share) = text.strip_prefix(r"\\") {
            let mut bits = share.splitn(3, '\\');
            let (host, drive, rest) = (bits.next().unwrap_or(""), bits.next().unwrap_or(""), bits.next().unwrap_or(""));
            let own = std::env::var("COMPUTERNAME").is_ok_and(|n| n.eq_ignore_ascii_case(host));
            if (matches!(host, "localhost" | "127.0.0.1" | "." | "::1") || own) && drive.len() == 2 && drive.ends_with('$') {
                text = format!("{}:\\{rest}", &drive[..1]);
            }
        }
        if let Some(rest) = text.strip_prefix(r"\mnt\").filter(|r| r.len() == 1 || r.as_bytes().get(1) == Some(&b'\\')) {
            text = format!("{}:{}", &rest[..1], &rest[1..]);
        }
        // Git Bash sürücüleri: `/c/Users`.
        if text.len() > 3 && text.as_bytes()[0] == b'\\' && text.as_bytes()[1].is_ascii_alphabetic() && text.as_bytes()[2] == b'\\' {
            text = format!("{}:{}", &text[1..2], &text[2..]);
        }
        if text == "~" || text.starts_with("~\\") {
            text = format!("{}{}", lower(&home()), &text[1..]);
        }
        let (mut root, rest) = match text.split_once(':') {
            Some((drive, rest)) if drive.len() == 1 && drive.chars().all(|c| c.is_ascii_alphabetic()) => (Root::Drive(drive.chars().next().unwrap_or('c')), rest.to_string()),
            Some((hive, rest)) if hive.starts_with("hk") => (Root::Registry(hive.into()), rest.to_string()),
            _ if text.starts_with("hkey_") || ["hklm", "hkcu", "hkcr", "hku", "hkcc"].iter().any(|h| text.split('\\').next() == Some(h)) => {
                let (hive, rest) = text.split_once('\\').unwrap_or((&text, ""));
                let short = match hive {
                    "hkey_local_machine" => "hklm",
                    "hkey_current_user" => "hkcu",
                    "hkey_classes_root" => "hkcr",
                    "hkey_users" => "hku",
                    other => other,
                };
                (Root::Registry(short.into()), rest.to_string())
            }
            _ if text.starts_with(UNKNOWN) => (Root::Unknown, text.clone()),
            _ if text.starts_with('\\') => (Root::Drive('c'), text.clone()),
            _ => (Root::Relative(0), text.clone()),
        };
        let mut parts = match (&root, cwd) {
            (Root::Relative(_), Some(cwd)) => {
                root = cwd.root.clone();
                cwd.parts.clone()
            }
            _ => Vec::new(),
        };
        for part in rest.split('\\') {
            match part.trim().trim_end_matches('.').trim_end() {
                "" if part.trim() == ".." => {
                    if parts.pop().is_none() && let Root::Relative(ups) = &mut root {
                        *ups += 1;
                    }
                }
                "" => {}
                name => parts.push(name.to_string()),
            }
        }
        Self { root, parts }
    }

    pub fn is_unknown(&self) -> bool {
        self.root == Root::Unknown
    }

    pub fn name(&self) -> Option<&str> {
        self.parts.last().map(String::as_str)
    }

    pub fn folder(&self) -> Option<&str> {
        self.parts.len().checked_sub(2).map(|i| self.parts[i].as_str())
    }

    /// Sürücünün kökü, sistem ya da bütün bir kullanıcı klasörü.
    pub fn is_broad(&self) -> bool {
        self.precious(true).is_some_and(|what| what != "kişisel klasör" && what != "Minus'un kendi klasörü")
    }

    /// Windows'un kendi dosyaları.
    pub fn is_system(&self) -> bool {
        matches!(self.root, Root::Drive(_)) && self.parts.first().is_some_and(|p| any(p, &["windows", "boot", "efi", "recovery"]) && !p.starts_with('*'))
    }

    /// Silinirse ya da taşınırsa sistemi veya kişisel dosyaları götürecek yer. `whole`: alt klasörleriyle.
    pub fn precious(&self, whole: bool) -> Option<&'static str> {
        let mut parts = self.parts.as_slice();
        // `C:\x\*` klasörün içini boşaltır.
        let mut contents = false;
        while let Some((last, rest)) = parts.split_last().filter(|(last, _)| last.chars().all(|c| matches!(c, '*' | '.' | '?')) && !last.is_empty()) {
            (parts, contents) = (rest, last.contains('*') || contents);
        }
        match &self.root {
            Root::Registry(hive) => {
                let shallow = hive == "hkcu" && parts.len() <= 2;
                return (hive != "hkcu" || shallow).then_some("kayıt defterinin sistem bölümü");
            }
            Root::Relative(ups) => return (*ups > 0 && parts.is_empty() && whole).then_some("çalışma klasörünün üstü"),
            Root::Unknown => return None,
            Root::Drive(_) => {}
        }
        let Some(first) = parts.first() else { return Some("sürücünün kökü") };
        if any(first, SYSTEM) {
            return Some("sistem klasörü");
        }
        if whole && self.holds_minus(parts) {
            return Some("Minus'un kendi klasörü");
        }
        if !any(first, &["users", "documents and settings"]) {
            return None;
        }
        match parts {
            [_] | [_, _] => Some("kullanıcı klasörü"),
            [_, _, name] if any(name, PERSONAL) || name.starts_with("onedrive") => Some("kişisel klasör"),
            [_, _, name, ..] if any(name, KEYS) => Some("anahtar klasörü"),
            [_, _, app, kind] if name_matches(app, "appdata") && any(kind, &["local", "roaming", "locallow"]) => Some("uygulama verileri"),
            [_, _, cloud, name] if cloud.starts_with("onedrive") && any(name, PERSONAL) => Some("kişisel klasör"),
            _ => None,
        }
    }

    fn holds_minus(&self, parts: &[String]) -> bool {
        let Some(own) = std::env::current_exe().ok().and_then(|exe| Some(Place::parse(&exe.parent()?.to_string_lossy(), None))) else { return false };
        own.root == self.root && own.parts.starts_with(parts)
    }
}
