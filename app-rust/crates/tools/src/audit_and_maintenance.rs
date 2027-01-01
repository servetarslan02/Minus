//! Araç çağrılarının denetim kaydı ve büyüyen günlüklerin arşivlenmesi.

use minus_core::now_ms;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    sync::Mutex,
};

pub const LOG_ROTATE_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Her günlükten saklanan arşiv sayısı.
const ARCHIVES_KEPT: usize = 3;
/// Denetim kayıtlarının dosyası her ay değişir; hepsi birlikte sayılır.
const AUDIT_ARCHIVES_KEPT: usize = 12;
const AUDIT_PREFIX: &str = "denetim-";
const MASK: &str = "[REDACTED]";
static AUDIT_LOCK: Mutex<()> = Mutex::new(());

const TOKEN_PREFIXES: &[&str] = &[
    "sk-", "sk_", "pk_", "rk_", "AIza", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "hf_", "xoxa-", "xoxb-",
    "xoxp-", "xoxs-", "xapp-", "AKIA", "ASIA", "ya29.", "mns_", "jvs_", "eyJ", "npm_", "tvly-", "gsk_", "KGAT_",
];
const SECRET_WORDS: &[&str] = &["password", "passwd", "secret", "token", "apikey", "authorization", "cookie", "privatekey", "accesskey", "credential", "parola", "sifre"];

/// Adı sır taşıdığını söyleyen alan: `x-api-key`, `refreshToken`, `CF_API_TOKEN` gibi. `max_tokens` gibi sayaçlar değildir.
pub fn is_secret_name(name: &str) -> bool {
    let plain: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    !plain.ends_with("tokens") && SECRET_WORDS.iter().any(|w| plain.contains(w))
}

/// Metindeki tanınan anahtarları, `parola=…` ve `Bearer …` değerlerini, adresteki kullanıcı bilgisini maskeler.
pub fn mask_secrets(text: &str) -> String {
    let token_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '/' | '=' | '~' | '%');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Bir önceki sözcük: sırrın adı ya da `Bearer` olabilir.
    let mut name = String::new();
    while let Some(first) = rest.chars().next() {
        if rest.starts_with("-----BEGIN ") && rest.chars().take(64).collect::<String>().contains("PRIVATE KEY") {
            let end = rest.find("-----END ").and_then(|i| rest[i + 9..].find("-----").map(|j| i + 9 + j + 5)).unwrap_or(rest.len());
            out.push_str(MASK);
            rest = &rest[end..];
            continue;
        }
        if !token_char(first) {
            if let Some(after) = rest.strip_prefix("://")
                && let Some(at) = after.find(['@', '/', ' ', '"', '\n']).filter(|i| after[*i..].starts_with('@'))
                && after[..at].contains(':')
            {
                out.push_str("://");
                out.push_str(MASK);
                rest = &after[at..];
                continue;
            }
            if matches!(first, ',' | ';' | '&' | '}' | '\n') {
                name.clear();
            }
            out.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let end = rest.find(|c| !token_char(c)).unwrap_or(rest.len());
        let word = &rest[..end];
        rest = &rest[end..];
        // `ad=değer` tek sözcük gelir, `"ad": "değer"` iki sözcük.
        let (label, value) = word.split_once('=').filter(|(_, v)| !v.is_empty() && !v.starts_with('=')).map_or((None, word), |(l, v)| (Some(l), v));
        let named = label.map_or_else(|| name.ends_with(':') || name.ends_with('='), |_| true);
        let owner = label.unwrap_or_else(|| name.trim_end_matches([':', '=']));
        let scheme = ["bearer", "basic"].iter().any(|s| value.eq_ignore_ascii_case(s));
        let after_scheme = label.is_none() && ["bearer", "basic"].iter().any(|s| name.eq_ignore_ascii_case(s));
        let known = TOKEN_PREFIXES.iter().any(|p| value.strip_prefix(p).is_some_and(|tail| tail.len() >= 8));
        if !scheme && (known || (after_scheme && value.len() >= 8) || (named && is_secret_name(owner))) {
            if let Some(label) = label {
                out.push_str(label);
                out.push('=');
            }
            out.push_str(MASK);
            name.clear();
            continue;
        }
        out.push_str(word);
        name = word.to_string();
        let tail = rest.trim_start_matches(['"', '\'', ' ']);
        if let Some(mark) = tail.chars().next().filter(|c| matches!(c, ':' | '=')) {
            name.push(mark);
        }
    }
    out
}

fn redacted(value: &Value) -> Value {
    match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), if is_secret_name(k) && !v.is_number() && !v.is_boolean() && !v.is_null() { MASK.into() } else { redacted(v) })).collect(),
        Value::Array(items) => items.iter().map(redacted).collect(),
        Value::String(s) => mask_secrets(s).into(),
        other => other.clone(),
    }
}

fn is_year_month(s: &str) -> bool {
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    s.len() == 7 && s.split_once('-').is_some_and(|(y, m)| y.len() == 4 && digits(y) && digits(m) && (1..=12).contains(&m.parse().unwrap_or(0)))
}

/// Dosyayı sonuna yazmak için açar. Sembolik bağ izlenmez; kayıt başka yere yazdırılamaz.
fn open_append(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    if is_link(path) {
        return Err("Güvenlik engeli: denetim log dosyası sembolik bağ olamaz".into());
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        if file.metadata().map_err(|e| e.to_string())?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("Güvenlik engeli: denetim log dosyası reparse point olamaz".into());
        }
    }
    Ok(file)
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Her araç çağrısını sırları maskelenmiş olarak aylık `denetim-YYYY-MM.jsonl` dosyasına ekler.
pub fn append_audit_log(logs_dir: &Path, year_month: &str, entry: &Value) -> Result<(), String> {
    if !is_year_month(year_month) {
        return Err("Geçersiz denetim dönemi adı (YYYY-MM beklenir)".into());
    }
    let line = format!("{}\n", redacted(entry));
    let _guard = AUDIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if is_link(logs_dir) {
        return Err("Güvenlik engeli: log dizini sembolik bağ olamaz".into());
    }
    fs::create_dir_all(logs_dir).map_err(|e| e.to_string())?;
    open_append(&logs_dir.join(format!("{AUDIT_PREFIX}{year_month}.jsonl")))?.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Dosyayı başka kimse açık tutmuyorsa `true`. Açık dosyanın adı değişirse yazan, arşivlenen dosyaya yazmayı sürdürür.
fn is_free(path: &Path) -> bool {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    options.open(path).is_ok()
}

/// Programın kendi günlüğü hep açıktır ve sonuna yazılır; içeriği alınıp dosya yerinde boşaltılır.
fn take_open_log(path: &Path, staged: &Path) -> io::Result<()> {
    let mut log = OpenOptions::new().read(true).write(true).open(path)?;
    let mut copy = File::create(staged)?;
    io::copy(&mut log, &mut copy)?;
    copy.sync_all()?;
    // Diske yazılırken eklenen satırlar.
    io::copy(&mut log, &mut copy)?;
    log.set_len(0)
}

fn compress(source: &Path, archive: &Path) -> io::Result<()> {
    let tmp = archive.with_extension("zst.tmp");
    let size = fs::metadata(source)?.len();
    let written = || -> io::Result<()> {
        let mut encoder = zstd::stream::Encoder::new(File::create(&tmp)?, 3)?;
        encoder.include_checksum(true)?;
        io::copy(&mut File::open(source)?, &mut encoder)?;
        encoder.finish()?.sync_all()?;
        // Aslı silineceği için arşiv baştan sona okunarak denetlenir.
        let read = io::copy(&mut zstd::stream::Decoder::new(File::open(&tmp)?)?.by_ref(), &mut io::sink())?;
        if read != size {
            return Err(io::Error::other("arşiv eksik yazıldı"));
        }
        fs::rename(&tmp, archive)
    };
    written().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// `minus.log`, `minus.log.1`, `minus.log.rotating.17…` → `minus.log`; günlük olmayan dosya için `None`.
fn log_name(file: &str) -> Option<(&str, bool)> {
    let low = file.to_ascii_lowercase();
    let end = [".log", ".jsonl"].iter().find_map(|ext| low.find(ext).map(|i| i + ext.len()))?;
    let tail = &low[end..];
    let waiting = tail == ".1" || [".rotating.", ".1.tmp.", ".1.bak."].iter().any(|mark| tail.starts_with(mark));
    (tail.is_empty() || waiting).then_some((&file[..end], waiting))
}

/// `max_bytes` sınırını aşan günlükleri `logs/arsiv` altına sıkıştırır, arşivlenenlerin adını döner. Yarıda kalmış eski
/// çevirmeleri de toplar. Çalışan motorun açık tuttuğu günlüğe dokunulmaz.
pub fn rotate_large_logs(logs_dir: &Path, max_bytes: u64) -> Vec<String> {
    let _guard = AUDIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let archives = logs_dir.join("arsiv");
    let mut rotated: Vec<String> = Vec::new();
    let mut files: Vec<_> = fs::read_dir(logs_dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    for (index, path) in files.iter().enumerate() {
        let Some(file) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Some((name, waiting)) = log_name(file) else { continue };
        let Some(meta) = fs::symlink_metadata(path).ok().filter(|m| m.is_file()) else { continue };
        if !waiting && meta.len() <= max_bytes {
            continue;
        }
        let stamp = format!("{}{index:03}", now_ms());
        let staged = logs_dir.join(format!("{name}.rotating.{stamp}"));
        let moved = match is_free(path) {
            free if waiting => free,
            true => fs::rename(path, &staged).is_ok(),
            false if name.eq_ignore_ascii_case("minus.log") => take_open_log(path, &staged).inspect_err(|e| eprintln!("[minus] {name} arşivlenemedi: {e}")).is_ok(),
            false => false,
        };
        if !moved {
            continue;
        }
        let source = if waiting { path } else { &staged };
        let done = fs::create_dir_all(&archives).and_then(|()| compress(source, &archives.join(format!("{name}-{stamp}.zst")))).and_then(|()| fs::remove_file(source));
        match done {
            Ok(()) if !rotated.iter().any(|n| n == name) => rotated.push(name.to_string()),
            Ok(()) => {}
            // Ayrılan dosya durur; sonraki bakım yeniden dener.
            Err(e) => eprintln!("[minus] {name} arşivlenemedi: {e}"),
        }
    }
    drop_old_archives(&archives);
    rotated
}

fn drop_old_archives(archives: &Path) {
    let mut groups: HashMap<String, Vec<String>> = HashMap::new();
    for name in fs::read_dir(archives).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()) {
        let Some(log) = name.strip_suffix(".zst").and_then(|n| n.rsplit_once('-')).map(|(log, _)| log) else { continue };
        groups.entry(if log.starts_with(AUDIT_PREFIX) { AUDIT_PREFIX.into() } else { log.to_lowercase() }).or_default().push(name);
    }
    for (group, mut names) in groups {
        let stamp = |n: &String| n.trim_end_matches(".zst").rsplit_once('-').map_or(String::new(), |(_, at)| at.chars().take(13).collect());
        names.sort_by_key(|n| std::cmp::Reverse((stamp(n), n.clone())));
        for old in names.iter().skip(if group == AUDIT_PREFIX { AUDIT_ARCHIVES_KEPT } else { ARCHIVES_KEPT }) {
            let _ = fs::remove_file(archives.join(old));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("minus_gunluk_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn archived(dir: &Path, name: &str) -> Vec<Vec<u8>> {
        let mut files: Vec<_> = fs::read_dir(dir.join("arsiv")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(name)).collect();
        files.sort();
        files.iter().map(|p| zstd::decode_all(File::open(p).unwrap()).unwrap()).collect()
    }

    #[test]
    fn secrets_are_masked_and_ordinary_words_stay() {
        for secret in [
            "sk-1234567890abcdef", "github_pat_11ABCDEFG0123456789", "gho_abcdefghij1234567890", "hf_abcdefghij1234567890",
            "xoxb-1234567890-abcdef", "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc",
        ] {
            let text = mask_secrets(&format!("hata: {secret} reddedildi"));
            assert_eq!(text, "hata: [REDACTED] reddedildi");
        }
        for (raw, clean) in [
            ("authorization: bearer abcdef123456", "authorization: bearer [REDACTED]"),
            ("GET /x?access_token=abc123&sayfa=2", "GET /x?access_token=[REDACTED]&sayfa=2"),
            (r#"{"refresh_token":"abc","ad":"x"}"#, r#"{"refresh_token":"[REDACTED]","ad":"x"}"#),
            ("postgres://ali:parolam@sunucu/db", "postgres://[REDACTED]@sunucu/db"),
            ("-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY----- bitti", "[REDACTED] bitti"),
            ("disk-usage risk-analizi max_tokens=4096 token sayısı: 12", "disk-usage risk-analizi max_tokens=4096 token sayısı: 12"),
            ("-----BEGIN şşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşş bitti", "-----BEGIN şşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşşş bitti"),
            ("İğdır şubesinde çalıştı, https://ornek.com/a:b", "İğdır şubesinde çalıştı, https://ornek.com/a:b"),
        ] {
            assert_eq!(mask_secrets(raw), clean);
        }
    }

    #[test]
    fn audit_entries_hide_every_secret_field() {
        let dir = dir("denetim");
        let entry = json!({
            "arac": "x", "hata": false, "max_tokens": 42, "x-api-key": "GIZLI1", "accessToken": "GIZLI2", "client_secret": "GIZLI3",
            "headers": { "Set-Cookie": ["GIZLI4"] }, "mesaj": "401: refresh_token=GIZLI5",
        });
        append_audit_log(&dir, "2026-12", &entry).unwrap();
        let line = fs::read_to_string(dir.join("denetim-2026-12.jsonl")).unwrap();
        assert!(!line.contains("GIZLI"), "{line}");
        assert!(line.contains("\"max_tokens\":42") && line.contains("\"arac\":\"x\""));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn archives_are_counted_for_each_log() {
        let dir = dir("sayim");
        for round in 0..5 {
            fs::write(dir.join("zeplin.log"), format!("zeplin {round} ").repeat(20)).unwrap();
            if round == 0 {
                fs::write(dir.join("denetim-2026-12.jsonl"), "denetim ".repeat(20)).unwrap();
            }
            assert!(rotate_large_logs(&dir, 64).contains(&"zeplin.log".to_string()));
        }
        let kept = archived(&dir, "zeplin");
        assert_eq!(kept.len(), 3);
        assert!(kept[2].starts_with(b"zeplin 4"));
        assert_eq!(archived(&dir, "denetim").len(), 1, "başka günlüğün arşivi denetim kaydını düşürmemeli");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_log_that_is_still_open_loses_nothing() {
        let dir = dir("acik");
        let open = |name: &str| OpenOptions::new().create(true).append(true).open(dir.join(name)).unwrap();
        let (mut own, mut child) = (open("minus.log"), open("whisper-server.log"));
        for log in [&mut own, &mut child] {
            log.write_all(&b"eski satir\n".repeat(20)).unwrap();
        }
        assert_eq!(rotate_large_logs(&dir, 64), ["minus.log"]);
        for log in [&mut own, &mut child] {
            log.write_all(b"yeni satir\n").unwrap();
        }
        assert_eq!(archived(&dir, "minus"), [b"eski satir\n".repeat(20)]);
        assert_eq!(fs::read(dir.join("minus.log")).unwrap(), b"yeni satir\n", "program aynı dosyaya yazmayı sürdürür");
        assert_eq!(fs::read(dir.join("whisper-server.log")).unwrap().len(), 21 * 11, "motorun açık günlüğüne dokunulmaz");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn leftovers_of_interrupted_rotations_are_collected() {
        let dir = dir("artik");
        let names = ["minus.log.1", "minus.log.rotating.1700000000000", "denetim-2026-11.jsonl.1.tmp.12.0", "minus.log", "llama-server.log.prev"];
        for name in names {
            fs::write(dir.join(name), name).unwrap();
        }
        rotate_large_logs(&dir, 1024);
        let left: Vec<_> = names.iter().filter(|n| dir.join(n).exists()).collect();
        assert_eq!(left, [&"minus.log", &"llama-server.log.prev"]);
        assert_eq!((archived(&dir, "minus").len(), archived(&dir, "denetim").len()), (2, 1));
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod extra_migration_tests {
    use crate::{audit_and_maintenance, screen_capture, todos, tool_cache};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(tag: &str) -> std::path::PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("minus_tools_{tag}_{ns}"));
        let _ = std::fs::create_dir_all(&p);
        p
    }

    #[test]
    fn tool_cache_exact_and_semantic_and_invalidate() {
        let dir = temp_test_dir("cache");
        let db = dir.join("tool-onbellek.db");
        tool_cache::put_cached(
            &db,
            "k1",
            "web_search",
            "web",
            "rust cargo offline build",
            "ok-result",
        )
        .unwrap();
        assert_eq!(
            tool_cache::get_cached(&db, "k1", "web_search", 60.0),
            Some("ok-result".to_string())
        );
        assert_eq!(
            tool_cache::get_semantic_cached(&db, "web_search", "rust cargo build", 60.0),
            Some("ok-result".to_string())
        );
        let removed = tool_cache::invalidate_ns(&db, "web").unwrap();
        assert_eq!(removed, 1);
        assert_eq!(tool_cache::get_cached(&db, "k1", "web_search", 60.0), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn todos_roundtrip_and_update() {
        let dir = temp_test_dir("todos");
        let f = dir.join("todos.json");
        let added = todos::add_todo(&f, "Test rust gecisi").unwrap();
        assert_eq!(added["id"], serde_json::json!("todo_1"));
        assert!(todos::update_todo_status(&f, "todo_1", "bitti").unwrap());
        let list = todos::load_todos(&f);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["durum"], serde_json::json!("bitti"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screen_capture_enforces_full_size_policy() {
        let out = screen_capture::enforce_screen_args(
            "ekran.Snapshot",
            &serde_json::json!({ "use_annotation": true }),
        );
        assert_eq!(out["use_annotation"], serde_json::json!(false));
        assert_eq!(out["max_width"], serde_json::json!(2560));
        assert_eq!(out["max_height"], serde_json::json!(1600));
        assert_eq!(out["user_control_lock"], serde_json::json!(false));
    }

    #[test]
    fn audit_and_maintenance_helpers() {
        let dir = temp_test_dir("maint");
        audit_and_maintenance::append_audit_log(
            &dir,
            "2026-12",
            &serde_json::json!({ "arac": "find_tool", "hata": false }),
        )
        .unwrap();
        assert!(dir.join("denetim-2026-12.jsonl").exists());

        let big_log = dir.join("test.log");
        std::fs::write(&big_log, vec![b'a'; 128]).unwrap();
        let rotated = audit_and_maintenance::rotate_large_logs(&dir, 64);
        assert_eq!(rotated, vec!["test.log".to_string()]);
        assert_eq!(std::fs::read_dir(dir.join("arsiv")).unwrap().count(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_cache_readonly_shell_and_stats_prune_clear() {
        assert!(tool_cache::is_readonly_shell_command("git status"));
        assert!(tool_cache::is_readonly_shell_command("Get-ChildItem src"));
        assert!(tool_cache::is_readonly_shell_command("git log -n 5"));
        assert!(!tool_cache::is_readonly_shell_command("git status > a.txt"));
        assert!(!tool_cache::is_readonly_shell_command("Remove-Item foo.txt"));
        assert!(!tool_cache::is_readonly_shell_command("git commit -m x"));
        assert!(!tool_cache::is_readonly_shell_command("dir | Out-File x.txt"));
        assert!(!tool_cache::is_readonly_shell_command(""));

        let dir = temp_test_dir("cache_stats");
        let db = dir.join("tool-onbellek.db");
        tool_cache::put_cached(&db, "k1", "read_file", "agent_fs", "foo.rs", "icerik").unwrap();
        assert_eq!(
            tool_cache::get_cached(&db, "k1", "read_file", 60.0),
            Some("icerik".to_string())
        );
        assert_eq!(tool_cache::get_cached(&db, "missing", "read_file", 60.0), None);
        let st = tool_cache::stats(&db);
        assert_eq!(st["entries"], serde_json::json!(1));
        assert_eq!(st["hits"], serde_json::json!(1));
        assert_eq!(st["misses"], serde_json::json!(1));
        assert_eq!(st["writes"], serde_json::json!(1));
        assert_eq!(st["hit_rate_pct"], serde_json::json!(50.0));
        assert_eq!(tool_cache::prune_expired(&db, -1.0).unwrap(), 0);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(1));

        tool_cache::put_cached(&db, "k2", "web_search", "agent_web", "rust", "sonuc").unwrap();
        assert_eq!(tool_cache::clear_all(&db).unwrap(), 2);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_13_append_audit_log_validates_yyyy_mm_redacts_secrets_and_handles_concurrency() {
        let dir = temp_test_dir("p1_13_audit");
        assert!(audit_and_maintenance::append_audit_log(&dir, "2026-13", &serde_json::json!({})).is_err());
        assert!(audit_and_maintenance::append_audit_log(&dir, "2026_12", &serde_json::json!({})).is_err());
        assert!(audit_and_maintenance::append_audit_log(&dir, "../2026-12", &serde_json::json!({})).is_err());

        audit_and_maintenance::append_audit_log(
            &dir,
            "2026-12",
            &serde_json::json!({
                "api_key": "REAL_KEY",
                "nested": { "password": "PW!", "note": "Bearer eyJhbGciOiJIUzI1NiJ9.secret sk-1234567890abcdef" }
            }),
        )
        .unwrap();
        let raw = std::fs::read_to_string(dir.join("denetim-2026-12.jsonl")).unwrap();
        assert!(!raw.contains("REAL_KEY"));
        assert!(!raw.contains("PW!"));
        assert!(!raw.contains("sk-1234567890abcdef"));
        assert!(!raw.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(raw.contains("[REDACTED]"));

        // Çok iş parçacıklı ekleme testi
        let mut hs = Vec::new();
        for i in 0..8 {
            let d = dir.clone();
            hs.push(std::thread::spawn(move || {
                for j in 0..10 {
                    audit_and_maintenance::append_audit_log(
                        &d,
                        "2026-11",
                        &serde_json::json!({ "t": i, "j": j }),
                    )
                    .unwrap();
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        let lines = std::fs::read_to_string(dir.join("denetim-2026-11.jsonl"))
            .unwrap()
            .lines()
            .count();
        assert_eq!(lines, 80);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_14_rotate_large_logs_case_insensitive_and_preserves_backup_atomically() {
        let dir = temp_test_dir("p1_14_rotate");
        let upper_log = dir.join("SERVER.LOG");
        std::fs::write(&upper_log, vec![b'B'; 128]).unwrap();
        let prev_bak = dir.join("SERVER.LOG.1");
        std::fs::write(&prev_bak, b"OLD").unwrap();
        let rotated = audit_and_maintenance::rotate_large_logs(&dir, 64);
        assert_eq!(rotated, vec!["SERVER.LOG".to_string()]);
        let mut kept: Vec<usize> = std::fs::read_dir(dir.join("arsiv"))
            .unwrap()
            .flatten()
            .map(|e| zstd::decode_all(std::fs::File::open(e.path()).unwrap()).unwrap().len())
            .collect();
        kept.sort();
        assert_eq!(kept, [3, 128], "önceki yedek de yeni içerik de arşivde durmalı");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.contains(".tmp.") || n.contains(".bak.")
            })
            .collect();
        assert!(leftovers.is_empty(), "Geçici rotasyon dosyaları temizlenmeli");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_15_corrupt_todos_json_is_backed_up_and_never_silently_overwritten() {
        let dir = temp_test_dir("p1_15_todos");
        let f = dir.join("todos.json");
        std::fs::write(&f, "{ bozuk json").unwrap();
        assert!(todos::add_todo(&f, "yeni").is_err());
        assert!(todos::create_todos_batch(&f, &[("yeni".to_string(), "bekliyor".to_string())], false).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "{ bozuk json");
        let has_backup = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt."));
        assert!(has_backup, "Bozuk todos.json için .corrupt.* yedeği oluşturulmalı");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_16_17_18_cache_store_blocks_git_output_redacts_secrets_and_ignores_negative_prune() {
        assert!(!tool_cache::is_readonly_shell_command("git diff --output=evil.txt"));
        assert!(!tool_cache::is_readonly_shell_command("git log -c core.pager=calc"));
        assert!(!tool_cache::is_readonly_shell_command("git diff --ext-diff"));
        assert!(!tool_cache::is_readonly_shell_command("rg foo .aws/credentials"));
        assert!(!tool_cache::is_readonly_shell_command("cat server.pem"));
        assert!(!tool_cache::is_readonly_shell_command("type auth.json"));

        let dir = temp_test_dir("p1_16_cache");
        let db = dir.join("tool-onbellek.db");
        tool_cache::put_cached(
            &db,
            "pem_key",
            "read_file",
            "ns",
            "q",
            "-----BEGIN PRIVATE KEY-----\nSECRET\n-----END PRIVATE KEY-----",
        )
        .unwrap();
        assert_eq!(tool_cache::get_cached(&db, "pem_key", "read_file", 60.0), None);

        tool_cache::put_cached(
            &db,
            "tok_key",
            "web_search",
            "ns",
            "q2",
            "token sk-1234567890abcdef ok",
        )
        .unwrap();
        // Anahtar karartılmış sonuç modele yanlış içerik gösterirdi; böyle sonuç hiç saklanmaz.
        assert_eq!(tool_cache::get_cached(&db, "tok_key", "web_search", 60.0), None);

        tool_cache::put_cached(&db, "plain", "web_search", "ns", "q3", "hava güneşli").unwrap();
        assert_eq!(tool_cache::prune_expired(&db, -10.0).unwrap(), 0);
        assert_eq!(tool_cache::stats(&db)["entries"], serde_json::json!(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_19_20_web_search_http_status_zero_limit_and_clamp() {
        let html = r#"<a class="result__a" href="https://example.com">Ornek</a><a class="result__snippet">ozet</a>"#;
        assert!(crate::web_search::parse_ddg_html(html, 0).is_empty());
        assert!(crate::web_search::parse_curl_http_response("body\n__MINUS_HTTP_STATUS__:429").is_err());
        assert!(crate::web_search::parse_curl_http_response("body\n__MINUS_HTTP_STATUS__:403").is_err());
        assert!(crate::web_search::parse_curl_http_response("body\n__MINUS_HTTP_STATUS__:500").is_err());
        let (body, code) =
            crate::web_search::parse_curl_http_response("ok body\n__MINUS_HTTP_STATUS__:200").unwrap();
        assert_eq!(body, "ok body");
        assert_eq!(code, 200);
        assert_eq!(crate::builtin_dispatch::clamp_web_search_max_results(0), 1);
        assert_eq!(crate::builtin_dispatch::clamp_web_search_max_results(99999), 20);
        assert_eq!(crate::builtin_dispatch::clamp_web_search_max_results(7), 7);
    }
}