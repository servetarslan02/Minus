//! Komut çözümlemede değer ve çağrı türleri.

use super::*;

/// Değeri çalışmadan bilinemeyen parça.
pub const UNKNOWN: char = '\u{1}';

/// Bilinmeyen parça metin işlemiyle üretildi (`-join`, `[char]`, `+`).
pub const BUILT: char = '\u{2}';

/// Değer bir betik bloğudur; ardından bloğun metni gelir.
pub(super) const BLOCK: char = '\u{3}';

pub(super) const MAX_DEPTH: usize = 24;

pub(super) const MAX_STEPS: usize = 20_000;

pub(super) const MAX_VALUES: usize = 16;

/// Bir ifadenin olası değerleri.
pub type Value = Vec<String>;

/// Çalıştırılacak tek komut ya da yöntem çağrısı (`.delete`, `[io.file]::delete`).
#[derive(Clone, Debug, Default)]
pub struct Call {
    /// Küçük harfli, takma adı çözülmüş, klasörü ve uzantısı atılmış ad.
    pub name: String,
    pub args: Vec<String>,
    /// Borudan gelen değerler ya da yöntemin çağrıldığı nesne.
    pub input: Value,
    pub cwd: Option<Place>,
}

impl Call {
    /// Bayrak olmayan değerler.
    pub fn values(&self) -> impl Iterator<Item = &String> {
        self.args.iter().filter(|a| !is_flag(a))
    }

    /// PowerShell'in kısaltma kuralıyla bayrak: `-rec`, `-Recurse`. `min` kabul edilen en kısa uzunluktur.
    pub fn has_param(&self, name: &str, min: usize) -> bool {
        self.args.iter().any(|a| param_name(a).is_some_and(|p| p.len() >= min && name.starts_with(&p)))
    }

    pub fn has_switch(&self, names: &[&str]) -> bool {
        self.args.iter().any(|a| names.iter().any(|n| a.eq_ignore_ascii_case(n)))
    }

    pub fn text(&self) -> String {
        std::iter::once(self.name.as_str()).chain(self.args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
    }
}

pub fn is_flag(arg: &str) -> bool {
    arg.starts_with('-') && arg.len() > 1 || (arg.len() <= 12 && arg.strip_prefix('/').is_some_and(|f| f.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '?') && !f.contains(['/', '\\'])))
}

/// `-Path` → `path`, `-enc:x` → `enc`.
pub(super) fn param_name(arg: &str) -> Option<String> {
    let name: String = arg.strip_prefix('-')?.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// Küçük harf; `İ` da `i` olur.
pub fn lower(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).filter(|c| *c != '\u{307}').collect()
}

pub(super) const ALIASES: &[(&str, &[&str])] = &[
    ("remove-item", &["ri", "rm", "rmdir", "del", "erase", "rd"]),
    ("move-item", &["mi", "mv", "move"]),
    ("rename-item", &["rni", "ren", "rename"]),
    ("copy-item", &["cpi", "cp", "copy"]),
    ("clear-content", &["clc"]),
    ("set-content", &["sc"]),
    ("get-childitem", &["gci", "ls", "dir"]),
    ("get-item", &["gi"]),
    ("get-content", &["gc", "cat", "type"]),
    ("resolve-path", &["rvpa"]),
    ("convert-path", &["cvpa"]),
    ("get-command", &["gcm"]),
    ("get-alias", &["gal"]),
    ("set-alias", &["sal", "nal", "new-alias"]),
    ("set-variable", &["sv", "set", "nv", "new-variable"]),
    ("get-variable", &["gv"]),
    ("set-location", &["cd", "chdir", "sl", "push-location", "pushd"]),
    ("foreach-object", &["%", "foreach"]),
    ("where-object", &["?", "where"]),
    ("write-output", &["echo", "write"]),
    ("invoke-expression", &["iex"]),
    ("invoke-command", &["icm"]),
    ("start-process", &["saps", "start"]),
    ("stop-process", &["spps", "kill"]),
    ("get-process", &["gps", "ps"]),
    ("invoke-item", &["ii"]),
    ("invoke-cimmethod", &["icim", "iwmi", "invoke-wmimethod"]),
    ("get-ciminstance", &["gcim", "gwmi", "get-wmiobject"]),
    ("remove-ciminstance", &["rcim", "rwmi", "remove-wmiobject"]),
    ("remove-itemproperty", &["rp"]),
    ("select-string", &["sls"]),
    ("powershell", &["pwsh"]),
    ("python", &["python3", "py", "pythonw"]),
];

/// Yazdıkları metni çalıştırmayan, yalnızca gösteren komutlar.
pub const PRINTERS: &[&str] = &["write-output", "write-host", "write-verbose", "write-warning", "write-error", "write-information", "git", "get-help", "help", "man"];

/// Boruda gelen nesneleri olduğu gibi geçirenler.
pub(super) const PASS_THROUGH: &[&str] = &["where-object", "select-object", "select", "sort-object", "sort", "tee-object", "tee"];
