//! Yedek alır, paketler ve eskileri siler.

use minus_core::Locked as _;
use super::*;

pub(super) fn pack(mut content: impl io::Read, archive: &Path, flush: bool) -> io::Result<u64> {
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
pub(super) fn unpack(archive: &Path, expected: Option<u64>, mut out: impl Write) -> io::Result<u64> {
    let bytes = io::copy(&mut zstd::stream::Decoder::new(File::open(archive)?)?, &mut out)?;
    match expected {
        Some(expected) if expected != bytes => Err(io::Error::other(format!("{expected} bayt olmalıydı, {bytes} bayt çıktı"))),
        _ => Ok(bytes),
    }
}

pub(super) enum Saved {
    Done(Entry, u64),
    Skipped(String),
}

pub(super) fn save_one(staging: &Path, name: &str, path: &Path) -> Result<Saved, String> {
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

pub(super) fn read_manifest(set: &Path) -> Option<Manifest> {
    serde_json::from_slice(&fs::read(set.join(MANIFEST)).ok()?).ok()
}

/// Yedek klasörleri: zamanı, yolu ve listesi. Eski sürümün yedeklerinde liste yoktur.
pub(super) type Set = (i64, PathBuf, Option<Manifest>);

pub(super) fn sets_in(dir: &Path) -> Vec<Set> {
    let mut sets: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let at = e.file_name().to_str()?.strip_prefix(PREFIX)?.parse().ok()?;
        let path = e.path();
        path.is_dir().then(|| (at, path.clone(), read_manifest(&path)))
    }).collect();
    sets.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    sets
}

/// Geri yüklenebilecek bütün yedekler; burada artık olmayanlar ikinci diskten gelir.
pub(super) fn sets(paths: &AppPaths) -> Vec<Set> {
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
pub(super) fn drop_old_sets(sets: &[Set], keep: &Path) -> usize {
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

pub(super) fn back_up(paths: &AppPaths, keep: &Path) -> Result<Value, String> {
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

pub(super) fn fill(paths: &AppPaths, staging: &Path, stamp: i64) -> Result<(Manifest, u64), String> {
    let sources = sources(paths);
    let (next, results) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(sources.len()) {
            scope.spawn(|| {
                while let Some((name, path)) = sources.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let saved = save_one(staging, name, path);
                    results.locked().push((name, saved));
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
    if fresh {
        return finish_second_copy(paths);
    }
    if !(paths.session_db.exists() || paths.memory_db.exists()) {
        return None;
    }
    Some(back_up_everything(paths).unwrap_or_else(minus_core::fail))
}

/// Yalnız aksarsa bir şey döndürür.
fn finish_second_copy(paths: &AppPaths) -> Option<Value> {
    let mirror = mirror::dir(paths)?;
    let _turn = Turn::take(paths).ok()?;
    let error = mirror::catch_up(&backups_dir(paths), &mirror).err()?;
    Some(json!({ "second_copy_error": format!("Yedek ikinci diske kopyalanamadı: {error}") }))
}

/// Listesi olmayan eski yedekteki dosyalar: kökte `ad.zst`, `beceriler` ve `notlar` altında sıkıştırılmamış.
pub(super) fn old_layout(set: &Path) -> Vec<(String, PathBuf, Option<u64>)> {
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
