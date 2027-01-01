//! Tam yedek: veritabanları, ayarlar, notlar ve beceriler tek klasörde, sıkıştırılmış ve doğrulanmış durur; geri yüklenir.

use axum::{extract::State, http::StatusCode, response::{IntoResponse, Response}, Json};
use minus_agent::AppState;
use minus_core::{now_ms, write_atomic, AppPaths};
use minus_memory::{outdated, overwrite_db, snapshot_db};
use minus_tools::audit_and_maintenance::{is_secret_name, mask_secrets};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::{atomic::{AtomicUsize, Ordering}, Arc, Mutex},
};

#[path = "backup_compare.rs"]
mod compare;
#[path = "backup_mirror.rs"]
mod mirror;

const PREFIX: &str = "tam-yedek-";
const OPENED: &str = ".geri-";
const MANIFEST: &str = "manifest.json";
const MASK: &str = "[REDACTED]";
const AUTO_EVERY_MS: i64 = 20 * 3_600_000;
const WORKERS: usize = 4;
const CHATS: &str = "sohbet/web-session.db";
const MEMORY: &str = "memory/minus-memory.db";
/// `auth.json` yalnızca parola özeti ve erişim anahtarı taşır; `tool-onbellek.db` bir saatte eskiyen önbellektir.
const NEVER: &[&str] = &["auth.json", "tool-onbellek.db"];
const KINDS: &[&str] = &["db", "ini", "json", "md", "toml", "txt", "yaml", "yml"];

static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[derive(Serialize, Deserialize)]
struct Entry {
    /// `data` klasörüne göre yolu, `/` ile.
    path: String,
    /// Açılmış boyut.
    bytes: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Manifest {
    created_ms: i64,
    complete: bool,
    files: Vec<Entry>,
    skipped: Vec<String>,
    errors: Vec<String>,
}

/// Denetlenmiş yedek dosyası ve yerine konacağı canlı dosya.
struct Opened {
    name: String,
    opened: PathBuf,
    target: PathBuf,
}

/// Bir veri klasöründe aynı anda tek yedekleme ya da geri yükleme çalışır.
struct Turn(PathBuf);

impl Turn {
    fn take(paths: &AppPaths) -> Result<Self, String> {
        let free = BUSY.lock().unwrap_or_else(|e| e.into_inner()).insert(paths.data_dir.clone());
        if free { Ok(Self(paths.data_dir.clone())) } else { Err("Başka bir yedekleme ya da geri yükleme sürüyor; bitince yeniden deneyin.".into()) }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        BUSY.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

fn backups_dir(paths: &AppPaths) -> PathBuf {
    paths.data_dir.join("yedekler")
}

fn live_path(paths: &AppPaths, name: &str) -> Option<PathBuf> {
    match name {
        CHATS => Some(paths.session_db.clone()),
        MEMORY => Some(paths.memory_db.clone()),
        _ => match name.split_once('/') {
            Some(("beceriler", file)) => inside(&paths.skills_dir, file),
            Some(("notlar", file)) => inside(&paths.notes_dir, file),
            _ => inside(&paths.data_dir, name),
        },
    }
}

/// Listeden okunan ad klasörün dışını gösteremez.
fn inside(dir: &Path, name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty() && !name.contains([':', '\\']) && Path::new(name).components().all(|c| matches!(c, Component::Normal(_)));
    plain.then(|| name.split('/').fold(dir.to_path_buf(), |path, part| path.join(part)))
}

fn sources(paths: &AppPaths) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = [(CHATS, &paths.session_db), (MEMORY, &paths.memory_db)]
        .into_iter()
        .filter(|(_, path)| path.is_file())
        .map(|(name, path)| (name.to_string(), path.clone()))
        .collect();
    let data = &paths.data_dir;
    let mut folders = vec![
        (String::new(), data.clone(), false),
        ("veri/".into(), data.join("veri"), false),
        ("sohbet/".into(), data.join("sohbet"), false),
        ("memory/".into(), data.join("memory"), false),
        ("veri/session-todos/".into(), data.join("veri").join("session-todos"), true),
        ("beceriler/".into(), paths.skills_dir.clone(), true),
        ("notlar/".into(), paths.notes_dir.clone(), true),
    ];
    while let Some((folder, dir, deep)) = folders.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(file) = entry.file_name().into_string() else { continue };
            let (Ok(kind), name) = (entry.file_type(), format!("{folder}{file}")) else { continue };
            if kind.is_dir() && deep && file != "__pycache__" {
                folders.push((format!("{name}/"), entry.path(), true));
            }
            let extension = Path::new(&file).extension().unwrap_or_default().to_string_lossy().to_lowercase();
            // `rag-…` yeniden kurulan belge dizininin artıklarıdır.
            let wanted = deep || (KINDS.contains(&extension.as_str()) && !NEVER.contains(&file.as_str()) && !file.contains(".example.") && !file.starts_with("rag-"));
            if kind.is_file() && wanted && entry.path() != paths.session_db && entry.path() != paths.memory_db {
                found.push((name, entry.path()));
            }
        }
    }
    found.sort();
    found
}

fn is_db(name: &str) -> bool {
    name.ends_with(".db")
}

/// Ayar dosyasındaki anahtarları maskeler; değişen değer sayısını döner.
fn hide_secrets(value: &mut Value, secret: bool) -> usize {
    match value {
        Value::Object(map) => map.iter_mut().map(|(name, v)| {
            if matches!(name.as_str(), "args" | "url" | "command") && !secret {
                return mask_texts(v);
            }
            hide_secrets(v, secret || is_secret_name(name) || matches!(name.as_str(), "env" | "headers"))
        }).sum(),
        Value::Array(items) => items.iter_mut().map(|v| hide_secrets(v, secret)).sum(),
        Value::String(text) if secret && !text.is_empty() => {
            *text = MASK.into();
            1
        }
        _ => 0,
    }
}

fn mask_texts(value: &mut Value) -> usize {
    match value {
        Value::Array(items) => items.iter_mut().map(mask_texts).sum(),
        Value::String(text) => {
            let clean = mask_secrets(text);
            let changed = usize::from(clean != *text);
            *text = clean;
            changed
        }
        _ => 0,
    }
}

/// Yedekte maskeli duran değerleri bugünkü dosyadan alır; orada da yoksa boş bırakır ve sayar.
fn bring_secrets_back(saved: &mut Value, current: Option<&Value>) -> usize {
    match saved {
        Value::Object(map) => map.iter_mut().map(|(name, v)| bring_secrets_back(v, current.and_then(|c| c.get(name)))).sum(),
        Value::Array(items) => {
            let current = current.and_then(Value::as_array).filter(|c| c.len() == items.len());
            items.iter_mut().enumerate().map(|(i, v)| bring_secrets_back(v, current.map(|c| &c[i]))).sum()
        }
        Value::String(text) if text.contains(MASK) => match current.and_then(Value::as_str) {
            Some(now) => {
                *text = now.into();
                0
            }
            None => {
                *text = text.replace(MASK, "");
                1
            }
        },
        _ => 0,
    }
}

fn pack(mut content: impl io::Read, archive: &Path, flush: bool) -> io::Result<u64> {
    let mut encoder = zstd::stream::Encoder::new(File::create(archive)?, 3)?;
    encoder.include_checksum(true)?;
    let bytes = io::copy(&mut content, &mut encoder)?;
    let file = encoder.finish()?;
    if flush {
        file.sync_all()?;
    }
    Ok(bytes)
}

/// Arşivi baştan sona açar; sıkıştırma toplamı ya da boyut tutmazsa hata verir.
fn unpack(archive: &Path, expected: Option<u64>, mut out: impl Write) -> io::Result<u64> {
    let bytes = io::copy(&mut zstd::stream::Decoder::new(File::open(archive)?)?, &mut out)?;
    match expected {
        Some(expected) if expected != bytes => Err(io::Error::other(format!("{expected} bayt olmalıydı, {bytes} bayt çıktı"))),
        _ => Ok(bytes),
    }
}

enum Saved {
    Done(Entry, u64),
    Skipped(String),
}

fn save_one(staging: &Path, name: &str, path: &Path) -> Result<Saved, String> {
    let archive = inside(staging, &format!("{name}.zst")).ok_or("geçersiz dosya adı")?;
    fs::create_dir_all(archive.parent().unwrap_or(staging)).map_err(|e| e.to_string())?;
    let text = |e: io::Error| e.to_string();
    let bytes = if is_db(name) {
        if fs::metadata(path).map_err(text)?.len() == 0 {
            return Ok(Saved::Skipped("boş veritabanı".into()));
        }
        let copy = archive.with_extension("kopya");
        let packed = snapshot_db(path, &copy).and_then(|_| File::open(&copy).and_then(|f| pack(f, &archive, true)).map_err(text));
        let _ = fs::remove_file(&copy);
        packed?
    } else {
        let content = match fs::read(path) {
            // Listelendikten sonra silinmiş.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Saved::Skipped("artık yok".into())),
            read => read.map_err(text)?,
        };
        let setting = name.ends_with(".json") && !name.starts_with("beceriler/") && !name.starts_with("notlar/");
        let content = if setting {
            // Anahtar taşıyabilir; okunamayan dosya olduğu gibi kopyalanmaz.
            let Ok(mut value) = serde_json::from_slice::<Value>(&content) else {
                return Ok(Saved::Skipped("geçerli JSON değil".into()));
            };
            if hide_secrets(&mut value, false) > 0 { serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())? } else { content }
        } else {
            content
        };
        pack(content.as_slice(), &archive, false).map_err(text)?
    };
    unpack(&archive, Some(bytes), io::sink()).map_err(|e| format!("yazılan arşiv okunamadı: {e}"))?;
    Ok(Saved::Done(Entry { path: name.into(), bytes }, fs::metadata(&archive).map_err(text)?.len()))
}

fn read_manifest(set: &Path) -> Option<Manifest> {
    serde_json::from_slice(&fs::read(set.join(MANIFEST)).ok()?).ok()
}

/// Yedek klasörleri: zamanı, yolu ve listesi. Eski sürümün yedeklerinde liste yoktur.
type Set = (i64, PathBuf, Option<Manifest>);

fn sets_in(dir: &Path) -> Vec<Set> {
    let mut sets: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let at = e.file_name().to_str()?.strip_prefix(PREFIX)?.parse().ok()?;
        let path = e.path();
        path.is_dir().then(|| (at, path.clone(), read_manifest(&path)))
    }).collect();
    sets.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    sets
}

/// Geri yüklenebilecek bütün yedekler; burada artık olmayanlar ikinci diskten gelir.
fn sets(paths: &AppPaths) -> Vec<Set> {
    let mut all = sets_in(&backups_dir(paths));
    for set in mirror::dir(paths).map(|dir| sets_in(&dir)).unwrap_or_default() {
        if !all.iter().any(|(at, ..)| *at == set.0) {
            all.push(set);
        }
    }
    all.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    all
}

/// Yeni ve tam bir yedek varken eskileri azaltır. Eksik yedeklerin yalnızca sonuncusu kalır.
fn drop_old_sets(sets: &[Set], keep: &Path) -> usize {
    let (whole, partial): (Vec<&Set>, Vec<&Set>) = sets.iter().partition(|(.., manifest)| manifest.as_ref().is_none_or(|m| m.complete));
    let old = outdated(whole.into_iter().map(|(at, path, _)| (*at, path)).collect());
    let old = old.into_iter().chain(partial.into_iter().skip(1).map(|(_, path, _)| path));
    old.filter(|path| *path != keep && fs::remove_dir_all(path).is_ok()).count()
}

/// Yedeği hazırlık klasöründe kurar, her arşivi geri okur, sonra adını verir; yarıda kesilen yedek listede görünmez.
pub fn back_up_everything(paths: &AppPaths) -> Result<Value, String> {
    let _turn = Turn::take(paths)?;
    back_up(paths, Path::new(""))
}

fn back_up(paths: &AppPaths, keep: &Path) -> Result<Value, String> {
    let dir = backups_dir(paths);
    fs::create_dir_all(&dir).map_err(|e| format!("Yedek klasörü açılamadı: {e}"))?;
    for left in fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".hazirlanan-")) {
        let _ = fs::remove_dir_all(left.path());
    }
    let mut stamp = now_ms();
    while dir.join(format!("{PREFIX}{stamp}")).exists() {
        stamp += 1;
    }
    let staging = dir.join(format!(".hazirlanan-{stamp}"));
    fs::create_dir_all(&staging).map_err(|e| format!("Yedek klasörü açılamadı: {e}"))?;
    let made = fill(paths, &staging, stamp).and_then(|(manifest, packed)| {
        let done = dir.join(format!("{PREFIX}{stamp}"));
        fs::rename(&staging, &done).map_err(|e| format!("Yedek klasörü adlandırılamadı: {e}"))?;
        Ok((manifest, packed, done))
    });
    let (manifest, packed, done) = made.inspect_err(|_| {
        let _ = fs::remove_dir_all(&staging);
    })?;
    let removed = if manifest.complete { drop_old_sets(&sets_in(&dir), keep) } else { 0 };
    let mut report = json!({
        "ok": manifest.complete,
        "backup_dir": done.to_string_lossy(),
        "files_copied": manifest.files.len(),
        "compressed_zstd": true,
        "total_bytes": packed,
        "old_backups_removed": removed,
        "skipped": manifest.skipped,
        "errors": manifest.errors,
    });
    if manifest.complete {
        match mirror::dir(paths).map(|mirror| mirror::copy(&done, &mirror, &manifest)) {
            Some(Ok(copy)) => report["second_copy"] = copy.to_string_lossy().into(),
            Some(Err(e)) => report["second_copy_error"] = format!("Yedek alındı ama ikinci diske kopyalanamadı: {e}").into(),
            None => {}
        }
    } else {
        report["error"] = format!("Yedek eksik kaldı, eski yedekler korunuyor. Alınamayanlar: {}", manifest.errors.join("; ")).into();
    }
    Ok(report)
}

fn fill(paths: &AppPaths, staging: &Path, stamp: i64) -> Result<(Manifest, u64), String> {
    let sources = sources(paths);
    let (next, results) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(sources.len()) {
            scope.spawn(|| {
                while let Some((name, path)) = sources.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let saved = save_one(staging, name, path);
                    results.lock().unwrap_or_else(|e| e.into_inner()).push((name, saved));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|(name, _)| *name);
    let (mut manifest, mut packed) = (Manifest { created_ms: stamp, ..Default::default() }, 0);
    for (name, saved) in results {
        match saved {
            Ok(Saved::Done(entry, size)) => {
                manifest.files.push(entry);
                packed += size;
            }
            Ok(Saved::Skipped(why)) => manifest.skipped.push(format!("{name}: {why}")),
            Err(e) => manifest.errors.push(format!("{name}: {e}")),
        }
    }
    manifest.complete = manifest.errors.is_empty();
    let list = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    write_atomic(&staging.join(MANIFEST), &list).map_err(|e| format!("Yedek listesi yazılamadı: {e}"))?;
    Ok((manifest, packed))
}

/// Son tam yedek bir günden eskiyse yenisini alır. Henüz yedeklenecek bir şey yoksa `None`.
pub fn back_up_daily(paths: &AppPaths) -> Option<Value> {
    let fresh = sets_in(&backups_dir(paths)).iter().any(|(at, _, manifest)| now_ms() - at < AUTO_EVERY_MS && manifest.as_ref().is_some_and(|m| m.complete));
    if fresh || !(paths.session_db.exists() || paths.memory_db.exists()) {
        return None;
    }
    Some(back_up_everything(paths).unwrap_or_else(|e| json!({ "ok": false, "error": e })))
}

/// Listesi olmayan eski yedekteki dosyalar: kökte `ad.zst`, `beceriler` ve `notlar` altında sıkıştırılmamış.
fn old_layout(set: &Path) -> Vec<(String, PathBuf, Option<u64>)> {
    let mut found = Vec::new();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(set.join(&folder)).into_iter().flatten().flatten() {
            let (Ok(file), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else { continue };
            if kind.is_dir() {
                folders.push(format!("{folder}{file}/"));
            } else if !folder.is_empty() {
                found.push((format!("{folder}{file}"), entry.path(), None));
            } else if let Some(name) = file.strip_suffix(".zst") {
                let name = match name {
                    "web-session.db" => CHATS.into(),
                    "minus-memory.db" => MEMORY.into(),
                    "tool-onbellek.db" => continue,
                    "rag.db" | "arac-index.db" | "mcp_servers.db" | "todos.json" => format!("veri/{name}"),
                    _ => name.to_string(),
                };
                found.push((name, entry.path(), None));
            }
        }
    }
    found
}

/// Yedekteki dosyaları hazırlık klasöründe açıp denetler ve `work`e verir; klasör iş bitince silinir. `backup` boşsa en
/// yeni tam yedek, `parts` yoksa bütün bölümler alınır. Canlı dosyalara dokunmaz.
fn with_opened(paths: &AppPaths, backup: &str, parts: Option<&[String]>, work: impl FnOnce(&Path, Vec<Opened>) -> Result<Value, String>) -> Result<Value, String> {
    let _turn = Turn::take(paths)?;
    let set = sets(paths).into_iter().find(|(_, path, manifest)| {
        if backup.is_empty() { manifest.as_ref().is_none_or(|m| m.complete) } else { path.file_name().is_some_and(|n| n == backup) }
    });
    let (_, set, manifest) = set.ok_or("Yedek bulunamadı.")?;
    let mut files = match manifest {
        Some(list) => list.files.into_iter().map(|f| {
            let archive = inside(&set, &format!("{}.zst", f.path)).ok_or_else(|| format!("Yedek listesinde geçersiz yol: {}", f.path))?;
            Ok((f.path, archive, Some(f.bytes)))
        }).collect::<Result<Vec<_>, String>>()?,
        None => old_layout(&set),
    };
    if let Some(parts) = parts {
        if let Some(unknown) = parts.iter().find(|part| !compare::PARTS.iter().any(|(id, _)| id == part)) {
            return Err(format!("Bilinmeyen bölüm: {unknown}"));
        }
        files.retain(|(name, ..)| parts.iter().any(|part| part == compare::part_of(name)));
    }
    if files.is_empty() {
        return Err(if parts.is_some() { "Seçilen bölümler bu yedekte yok." } else { "Yedekte dosya yok." }.into());
    }
    // Program bu sırada kapandıysa geride kalan açılmış dosyalar.
    for left in fs::read_dir(backups_dir(paths)).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(OPENED)) {
        let _ = fs::remove_dir_all(left.path());
    }
    let staging = backups_dir(paths).join(format!("{OPENED}{}", now_ms()));
    let done = open_files(paths, files, &staging).and_then(|ready| work(&set, ready));
    let _ = fs::remove_dir_all(&staging);
    done
}

fn open_files(paths: &AppPaths, files: Vec<(String, PathBuf, Option<u64>)>, staging: &Path) -> Result<Vec<Opened>, String> {
    let mut ready = Vec::new();
    for (name, archive, bytes) in files {
        let unreadable = |e: String| format!("Yedek bozuk, hiçbir şey değiştirilmedi. {name}: {e}");
        let target = live_path(paths, &name).filter(|_| !NEVER.iter().any(|n| name.ends_with(n))).ok_or_else(|| unreadable("geçersiz yol".into()))?;
        let opened = inside(staging, &name).ok_or_else(|| unreadable("geçersiz yol".into()))?;
        fs::create_dir_all(opened.parent().unwrap_or(staging)).map_err(|e| e.to_string())?;
        if archive.extension().is_some_and(|e| e == "zst") {
            File::create(&opened).and_then(|out| unpack(&archive, bytes, out)).map_err(|e| unreadable(e.to_string()))?;
        } else {
            fs::copy(&archive, &opened).map_err(|e| unreadable(e.to_string()))?;
        }
        if is_db(&name) {
            minus_memory::check_db(&opened).map_err(unreadable)?;
        }
        ready.push(Opened { name, opened, target });
    }
    Ok(ready)
}

/// Geri yüklenirse neyin değişeceği. Yedeği geri yüklemedeki gibi açıp denetler, hiçbir şeyi değiştirmez.
pub fn preview(paths: &AppPaths, backup: &str) -> Result<Value, String> {
    with_opened(paths, backup, None, |set, ready| {
        let mut report = compare::compare(&ready)?;
        report["ok"] = true.into();
        report["backup"] = set.file_name().unwrap_or_default().to_string_lossy().into();
        Ok(report)
    })
}

/// Seçilen yedeği yerine koyar. Önce yedeğin tamamı açılıp denetlenir, sonra bugünkü durum yedeklenir; yedekte olmayan
/// dosyalar silinmez.
pub fn restore(paths: &AppPaths, backup: &str, parts: Option<&[String]>) -> Result<Value, String> {
    with_opened(paths, backup, parts, |set, ready| put_back(paths, set, ready))
}

fn put_back(paths: &AppPaths, set: &Path, ready: Vec<Opened>) -> Result<Value, String> {
    // Yanlış yedek seçildiyse dönülebilsin. Bozuk veritabanı yüzünden eksik kalması geri yüklemeyi durdurmaz.
    let before = back_up(paths, set)?;
    let (mut restored, mut missing, mut errors) = (Vec::new(), 0, Vec::new());
    for Opened { name, opened, target } in ready {
        let put = if is_db(&name) { overwrite_db(&target, &opened) } else { put_file(&opened, &target).map(|n| missing += n) };
        match put {
            Ok(()) => restored.push(name),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    let mut report = json!({
        "ok": errors.is_empty(),
        "backup": set.file_name().unwrap_or_default().to_string_lossy(),
        "restored": restored,
        "previous_state": before["backup_dir"],
        "secrets_to_reenter": missing,
        "restart_recommended": true,
        "errors": errors,
    });
    if !errors.is_empty() {
        report["error"] = format!("Bazı dosyalar geri yüklenemedi: {}", errors.join("; ")).into();
    }
    Ok(report)
}

/// Yazılacak içerik ve yeniden girilmesi gereken anahtar sayısı.
fn final_content(opened: &Path, target: &Path) -> Result<(Vec<u8>, usize), String> {
    let content = fs::read(opened).map_err(|e| e.to_string())?;
    if target.extension().is_some_and(|e| e == "json")
        && let Ok(mut saved) = serde_json::from_slice::<Value>(&content)
        && String::from_utf8_lossy(&content).contains(MASK)
    {
        let current = fs::read(target).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
        let missing = bring_secrets_back(&mut saved, current.as_ref());
        return Ok((serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?, missing));
    }
    Ok((content, 0))
}

fn put_file(opened: &Path, target: &Path) -> Result<usize, String> {
    let (content, missing) = final_content(opened, target)?;
    fs::create_dir_all(target.parent().unwrap_or(target)).map_err(|e| e.to_string())?;
    write_atomic(target, &content).map_err(|e| e.to_string())?;
    Ok(missing)
}

async fn blocking(work: impl FnOnce() -> Result<Value, String> + Send + 'static) -> Json<Value> {
    let done = tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| Err(e.to_string()));
    Json(done.unwrap_or_else(|e| json!({ "ok": false, "error": e })))
}

pub async fn api_maintenance_backup_all(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    blocking(move || back_up_everything(&paths)).await
}

pub async fn api_maintenance_backups(State(state): State<Arc<AppState>>) -> Json<Value> {
    let paths = state.paths.clone();
    blocking(move || {
        let here = backups_dir(&paths);
        let list: Vec<Value> = sets(&paths).into_iter().map(|(at, path, manifest)| json!({
            "name": path.file_name().unwrap_or_default().to_string_lossy(),
            "created_ms": at,
            "second_disk": !path.starts_with(&here),
            "complete": manifest.as_ref().map(|m| m.complete),
            "files": manifest.as_ref().map(|m| m.files.len()),
            "bytes": manifest.as_ref().map(|m| m.files.iter().map(|f| f.bytes).sum::<u64>()),
            "errors": manifest.map(|m| m.errors).unwrap_or_default(),
        })).collect();
        Ok(json!({ "ok": true, "backups": list }))
    })
    .await
}

pub async fn api_maintenance_restore_preview(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let backup = body["backup"].as_str().unwrap_or("").to_string();
    blocking(move || preview(&state.paths, &backup)).await
}

pub async fn api_maintenance_restore(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let busy = state.active_streams.lock().unwrap_or_else(|e| e.into_inner()).values().any(|job| !job.inner.lock().unwrap_or_else(|e| e.into_inner()).done);
    if busy {
        let error = "Bir sohbet yanıt yazıyor; bitince ya da durdurunca yeniden deneyin.";
        return (StatusCode::CONFLICT, Json(json!({ "ok": false, "error": error }))).into_response();
    }
    let backup = body["backup"].as_str().unwrap_or("").to_string();
    // Anlaşılmayan seçim "hepsi" sayılmaz.
    let parts = match body.get("parts").filter(|p| !p.is_null()).map(|p| serde_json::from_value::<Vec<String>>(p.clone())) {
        Some(Err(_)) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "Bölüm seçimi okunamadı." }))).into_response();
        }
        chosen => chosen.and_then(Result::ok),
    };
    blocking(move || {
        let _metrics = state.metrics_lock.lock().unwrap_or_else(|e| e.into_inner());
        restore(&state.paths, &backup, parts.as_deref())
    })
    .await
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use minus_memory::{open_sqlite_ro, with_db_write};

    pub(super) fn app(name: &str) -> AppPaths {
        let root = std::env::temp_dir().join(format!("minus_tamyedek_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut paths = AppPaths::from_env();
        paths.data_dir = root.join("data");
        paths.session_db = paths.data_dir.join("sohbet").join("web-session.db");
        paths.memory_db = paths.data_dir.join("memory").join("minus-memory.db");
        paths.skills_dir = paths.data_dir.join("beceriler");
        paths.notes_dir = paths.data_dir.join("notlar");
        paths.root = root;
        for (file, content) in [
            ("kurallar.md", "Kısa yaz."),
            ("auth.json", r#"{"api_keys":["x"]}"#),
            ("mcps.json", r#"{"mcps":{"a":{"command":"npx","args":["--token=GIZLI1"],"env":{"GITHUB":"GIZLI2"},"enable":false}}}"#),
            ("cloud-providers.json", r#"[{"name":"b","apiKey":"GIZLI3","max_tokens":5}]"#),
            ("veri/web-todos.json", r#"[{"title":"Şişli"}]"#),
            ("veri/session-todos/s1.json", "[]"),
            ("beceriler/çizim/SKILL.md", "# Çizim"),
            ("notlar/İş.md", "not"),
        ] {
            put(&paths.data_dir.join(file), content);
        }
        for db in [&paths.session_db, &paths.memory_db, &paths.data_dir.join("veri").join("scheduled_tasks.db")] {
            add_row(db);
        }
        paths
    }

    fn put(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn add_row(db: &Path) {
        with_db_write(db, |c| c.execute_batch("CREATE TABLE IF NOT EXISTS t (x); INSERT INTO t VALUES (1);")).unwrap();
    }

    fn rows(db: &Path) -> i64 {
        open_sqlite_ro(db).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
    }

    fn names(report: &Value) -> Vec<String> {
        read_manifest(Path::new(report["backup_dir"].as_str().unwrap())).unwrap().files.into_iter().map(|f| f.path).collect()
    }

    #[test]
    fn everything_comes_back_after_a_restore() {
        let paths = app("donus");
        let report = back_up_everything(&paths).unwrap();
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(names(&report), [
            "beceriler/çizim/SKILL.md", "cloud-providers.json", "kurallar.md", "mcps.json", "memory/minus-memory.db", "notlar/İş.md",
            "sohbet/web-session.db", "veri/scheduled_tasks.db", "veri/session-todos/s1.json", "veri/web-todos.json",
        ]);

        let data = &paths.data_dir;
        add_row(&paths.session_db);
        fs::write(&paths.memory_db, b"cop".repeat(4000)).unwrap();
        fs::remove_file(data.join("veri").join("scheduled_tasks.db")).unwrap();
        fs::remove_dir_all(data.join("beceriler")).unwrap();
        put(&data.join("kurallar.md"), "yanlış");
        put(&data.join("notlar").join("yeni.md"), "sonradan");
        put(&data.join("cloud-providers.json"), r#"[{"name":"c","apiKey":"GIZLI4","max_tokens":9}]"#);
        fs::remove_file(data.join("mcps.json")).unwrap();

        let name = Path::new(report["backup_dir"].as_str().unwrap()).file_name().unwrap().to_str().unwrap();
        let back = restore(&paths, name, None).unwrap();
        assert_eq!(back["ok"], true, "{back}");
        assert_eq!([rows(&paths.session_db), rows(&paths.memory_db), rows(&data.join("veri").join("scheduled_tasks.db"))], [1, 1, 1]);
        assert_eq!(fs::read_to_string(data.join("kurallar.md")).unwrap(), "Kısa yaz.");
        assert_eq!(fs::read_to_string(data.join("beceriler").join("çizim").join("SKILL.md")).unwrap(), "# Çizim");
        assert!(data.join("notlar").join("yeni.md").exists(), "yedekte olmayan dosya silinmez");
        let cloud = fs::read_to_string(data.join("cloud-providers.json")).unwrap();
        assert!(cloud.contains("GIZLI4") && cloud.contains("\"b\""), "anahtar bugünkü dosyadan gelir: {cloud}");
        assert_eq!(back["secrets_to_reenter"], 2, "silinen mcps.json içindeki iki değer yeniden girilmeli");
        assert!(!fs::read_to_string(data.join("mcps.json")).unwrap().contains("REDACTED"));
        // Geri yüklemeden önceki durum da yedektedir.
        let undo = back["previous_state"].as_str().unwrap();
        let chats = paths.root.join("onceki.db");
        unpack(&Path::new(undo).join("sohbet").join("web-session.db.zst"), None, File::create(&chats).unwrap()).unwrap();
        assert_eq!(rows(&chats), 2);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn secrets_never_reach_the_backup() {
        let paths = app("sir");
        let set = PathBuf::from(back_up_everything(&paths).unwrap()["backup_dir"].as_str().unwrap());
        for file in ["mcps.json", "cloud-providers.json"] {
            let mut text = Vec::new();
            unpack(&set.join(format!("{file}.zst")), None, &mut text).unwrap();
            let text = String::from_utf8(text).unwrap();
            assert!(!text.contains("GIZLI") && text.contains(MASK), "{text}");
        }
        assert!(!set.join("auth.json.zst").exists());
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_broken_database_is_reported_and_old_backups_stay() {
        let paths = app("eksik");
        for day in 0..12 {
            let old = backups_dir(&paths).join(format!("{PREFIX}{}", now_ms() - day * 86_400_000));
            fs::create_dir_all(old).unwrap();
        }
        fs::write(&paths.memory_db, b"cop".repeat(4000)).unwrap();
        let report = back_up_everything(&paths).unwrap();
        assert_eq!((&report["ok"], &report["old_backups_removed"]), (&json!(false), &json!(0)), "{report}");
        assert!(report["error"].as_str().unwrap().contains("minus-memory.db"));
        assert_eq!(rows(&paths.session_db), 1);
        assert!(names(&report).contains(&CHATS.to_string()), "sağlam olanlar yine alınır");
        assert_eq!(sets(&paths).len(), 13);

        fs::remove_file(&paths.memory_db).unwrap();
        let report = back_up_everything(&paths).unwrap();
        assert_eq!(report["ok"], true, "{report}");
        assert!(report["old_backups_removed"].as_u64().unwrap() > 0);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn a_damaged_backup_changes_nothing() {
        let paths = app("bozuk");
        let report = back_up_everything(&paths).unwrap();
        let archive = Path::new(report["backup_dir"].as_str().unwrap()).join("notlar").join("İş.md.zst");
        let mut bytes = fs::read(&archive).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        fs::write(&archive, bytes).unwrap();
        put(&paths.kurallar(), "bugünkü");
        add_row(&paths.session_db);
        let error = restore(&paths, "", None).unwrap_err();
        assert!(error.contains("hiçbir şey değiştirilmedi") && error.contains("İş.md"), "{error}");
        assert_eq!((rows(&paths.session_db), fs::read_to_string(paths.kurallar()).unwrap().as_str()), (2, "bugünkü"));
        for name in ["../kacis", "tam-yedek-1/../../x", "C:/x"] {
            assert!(restore(&paths, name, None).is_err());
        }
        for name in ["../a", "a/../../b", "C:/a", "/a", "a\\..\\b", ""] {
            assert!(inside(&paths.data_dir, name).is_none(), "{name}");
        }
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn backups_of_the_previous_version_can_be_restored() {
        let paths = app("eski");
        let set = backups_dir(&paths).join(format!("{PREFIX}1700000000000"));
        fs::create_dir_all(set.join("notlar")).unwrap();
        let copy = paths.root.join("k.db");
        snapshot_db(&paths.session_db, &copy).unwrap();
        pack(File::open(&copy).unwrap(), &set.join("web-session.db.zst"), false).unwrap();
        pack("eski kural".as_bytes(), &set.join("kurallar.md.zst"), false).unwrap();
        fs::write(set.join("notlar").join("eski.md"), "eski not").unwrap();
        add_row(&paths.session_db);
        let back = restore(&paths, "tam-yedek-1700000000000", None).unwrap();
        assert_eq!(back["ok"], true, "{back}");
        assert_eq!(rows(&paths.session_db), 1);
        assert_eq!(fs::read_to_string(paths.kurallar()).unwrap(), "eski kural");
        assert_eq!(fs::read_to_string(paths.data_dir.join("notlar").join("eski.md")).unwrap(), "eski not");
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn the_daily_backup_is_taken_once_and_clears_what_was_left_half_done() {
        let paths = app("gunluk");
        let half = backups_dir(&paths).join(".hazirlanan-1");
        fs::create_dir_all(&half).unwrap();
        assert_eq!(back_up_daily(&paths).unwrap()["ok"], true);
        assert!(!half.exists());
        let _running = Turn::take(&paths).unwrap();
        assert!(back_up_everything(&paths).unwrap_err().contains("sürüyor"));
        assert!(back_up_daily(&paths).is_none());
        let _ = fs::remove_dir_all(&paths.root);
    }

    trait Rules {
        fn kurallar(&self) -> PathBuf;
    }
    impl Rules for AppPaths {
        fn kurallar(&self) -> PathBuf {
            self.data_dir.join("kurallar.md")
        }
    }
}
