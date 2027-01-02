//! Yedeğin ikinci diskteki kopyası: bilgisayarın asıl diski bozulursa veriler oradan geri yüklenir.

use super::{drop_old_sets, now_ms, sets_in, File, Manifest};
use minus_core::AppPaths;
use std::{fs, io, path::{Path, PathBuf}};

/// Veri klasörünün bulunmadığı ilk fiziksel diskteki klasör; tek diskli bilgisayarda `None`. Testler gerçek diske yazmaz.
pub(super) fn dir(paths: &AppPaths) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let home = drive_letter(&paths.data_dir)?;
    let home_disk = disks::number(home)?;
    let other = ('C'..='Z').find(|&letter| letter != home && disks::is_fixed(letter) && disks::number(letter).is_some_and(|n| n != home_disk))?;
    Some(PathBuf::from(format!("{other}:\\Minus-yedek")).join(folder_name(&paths.data_dir)))
}

fn drive_letter(path: &Path) -> Option<char> {
    let text = path.to_string_lossy();
    let mut chars = text.strip_prefix(r"\\?\").unwrap_or(&text).chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':')).then(|| letter.to_ascii_uppercase())
}

/// Aynı bilgisayardaki iki Minus kurulumunun yedekleri karışmaz: `C:\Minus\data` → `C-Minus-data`.
fn folder_name(data: &Path) -> String {
    let text = data.to_string_lossy();
    let parts = text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.');
    parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-")
}

/// Tamamlanmış yedeği `mirror`a kopyalar; yarıda kalan kopya yedek sayılmaz. Oradaki eskiler aynı kurala göre azaltılır.
pub(super) fn copy(set: &Path, mirror: &Path, manifest: &Manifest) -> Result<PathBuf, String> {
    let name = set.file_name().ok_or("geçersiz yedek adı")?;
    let text = |e: io::Error| e.to_string();
    fs::create_dir_all(mirror).map_err(text)?;
    for left in fs::read_dir(mirror).map_err(text)?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".hazirlanan-")) {
        let _ = fs::remove_dir_all(left.path());
    }
    let (staging, done) = (mirror.join(format!(".hazirlanan-{}", now_ms())), mirror.join(name));
    let copied = copy_folder(set, &staging).and_then(|_| check(&staging, manifest)).and_then(|_| fs::rename(&staging, &done));
    if let Err(e) = copied {
        let _ = fs::remove_dir_all(&staging);
        return Err(text(e));
    }
    drop_old_sets(&sets_in(mirror), &done);
    Ok(done)
}

/// Kopyalanırken program kapanmışsa yerel yedek durur ama ikinci diske hiç gitmez; en yeni tam yedek eksikse tamamlanır.
pub(super) fn catch_up(local: &Path, mirror: &Path) -> Result<(), String> {
    let newest = sets_in(local).into_iter().find_map(|(_, path, manifest)| Some((path, manifest.filter(|m| m.complete)?)));
    let Some((set, manifest)) = newest else { return Ok(()) };
    if set.file_name().is_none_or(|name| mirror.join(name).exists()) {
        return Ok(());
    }
    copy(&set, mirror, &manifest).map(|_| ())
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let (entry, target) = entry.map(|e| (e.path(), to.join(e.file_name())))?;
        if entry.is_dir() {
            copy_folder(&entry, &target)?;
        } else {
            fs::copy(&entry, &target)?;
            File::options().write(true).open(&target)?.sync_all()?;
        }
    }
    Ok(())
}

fn check(copy: &Path, manifest: &Manifest) -> io::Result<()> {
    for file in &manifest.files {
        super::unpack(&copy.join(format!("{}.zst", file.path)), Some(file.bytes), io::sink())?;
    }
    Ok(())
}

#[cfg(windows)]
mod disks {
    use windows::{
        core::{HSTRING, PCWSTR},
        Win32::{
            Foundation::CloseHandle,
            Storage::FileSystem::{CreateFileW, GetDriveTypeW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
            System::IO::DeviceIoControl,
        },
    };

    const DRIVE_FIXED: u32 = 3;
    const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;

    pub fn is_fixed(letter: char) -> bool {
        let root = HSTRING::from(format!("{letter}:\\"));
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_FIXED }
    }

    /// Sürücünün bulunduğu fiziksel diskin numarası; aynı diskin iki bölümü aynı numarayı verir.
    pub fn number(letter: char) -> Option<u32> {
        let device = HSTRING::from(format!(r"\\.\{letter}:"));
        // STORAGE_DEVICE_NUMBER: aygıt türü, disk numarası, bölüm numarası.
        let mut found = [0u32; 3];
        let mut size = 0u32;
        unsafe {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
            let handle = CreateFileW(PCWSTR(device.as_ptr()), 0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
            let asked = DeviceIoControl(handle, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, 0, Some(found.as_mut_ptr().cast()), 12, Some(&mut size), None);
            let _ = CloseHandle(handle);
            asked.ok()?;
        }
        (size >= 8).then_some(found[1])
    }
}

#[cfg(not(windows))]
mod disks {
    pub fn is_fixed(_: char) -> bool {
        false
    }

    pub fn number(_: char) -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{super::{back_up_everything, read_manifest, tests::app}, *};

    #[test]
    fn two_installs_never_share_a_folder() {
        assert_eq!(folder_name(Path::new(r"C:\Users\a\Minus\data")), "C-Users-a-Minus-data");
        assert_eq!(drive_letter(Path::new(r"\\?\d:\x")), Some('D'));
        assert_eq!(drive_letter(Path::new(r"\\sunucu\paylasim")), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_system_disk_has_a_number() {
        let home = drive_letter(&std::env::temp_dir()).unwrap();
        assert!(disks::is_fixed(home));
        assert!(disks::number(home).is_some());
    }

    #[test]
    fn the_second_copy_is_whole_and_a_damaged_one_is_not_kept() {
        let paths = app("ikinci");
        let set = PathBuf::from(back_up_everything(&paths).unwrap()["backup_dir"].as_str().unwrap());
        let manifest = read_manifest(&set).unwrap();
        let mirror = paths.root.join("ikinci-disk");
        let done = copy(&set, &mirror, &manifest).unwrap();
        assert_eq!(done.file_name(), set.file_name());
        assert!(read_manifest(&done).unwrap().complete);

        fs::remove_dir_all(&done).unwrap();
        fs::write(set.join(format!("{}.zst", manifest.files[0].path)), "bozuk").unwrap();
        assert!(copy(&set, &mirror, &manifest).is_err());
        assert_eq!(fs::read_dir(&mirror).unwrap().count(), 0, "bozuk kopya kalmamalı");

        // Kopyalama yarıda kapanmış: yalnız hazırlık klasörü var; sonraki açılış yedeği tamamlar.
        fs::remove_dir_all(&set).unwrap();
        let whole = PathBuf::from(back_up_everything(&paths).unwrap()["backup_dir"].as_str().unwrap());
        fs::create_dir_all(mirror.join(".hazirlanan-1")).unwrap();
        catch_up(whole.parent().unwrap(), &mirror).unwrap();
        assert!(read_manifest(&mirror.join(whole.file_name().unwrap())).unwrap().complete);
        assert!(!mirror.join(".hazirlanan-1").exists());
        let _ = fs::remove_dir_all(&paths.root);
    }
}
