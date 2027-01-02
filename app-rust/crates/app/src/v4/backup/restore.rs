//! Yedeği açar, önizler ve geri yükler.

use super::*;

/// Yedekteki dosyaları hazırlık klasöründe açıp denetler ve `work`e verir; klasör iş bitince silinir. `backup` boşsa en
/// yeni tam yedek, `parts` yoksa bütün bölümler alınır. Canlı dosyalara dokunmaz.
pub(super) fn with_opened(paths: &AppPaths, backup: &str, parts: Option<&[String]>, work: impl FnOnce(&Path, Vec<Opened>) -> Result<Value, String>) -> Result<Value, String> {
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

pub(super) fn open_files(paths: &AppPaths, files: Vec<(String, PathBuf, Option<u64>)>, staging: &Path) -> Result<Vec<Opened>, String> {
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

pub(super) fn put_back(paths: &AppPaths, set: &Path, ready: Vec<Opened>) -> Result<Value, String> {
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
pub(super) fn final_content(opened: &Path, target: &Path) -> Result<(Vec<u8>, usize), String> {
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

pub(super) fn put_file(opened: &Path, target: &Path) -> Result<usize, String> {
    let (content, missing) = final_content(opened, target)?;
    fs::create_dir_all(target.parent().unwrap_or(target)).map_err(|e| e.to_string())?;
    write_atomic(target, &content).map_err(|e| e.to_string())?;
    Ok(missing)
}
