//! Pencereli programın Windows'la ilişkisi: konsol, günlük dosyası, uyarı kutusu, açık pencereyi öne getirme.

use std::{
    fs::File,
    io,
    os::windows::{fs::OpenOptionsExt, io::IntoRawHandle},
    path::Path,
};
use windows::{
    core::{BOOL, HSTRING},
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM},
        Storage::FileSystem::{GetFileType, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_UNKNOWN},
        System::Console::{
            AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_HANDLE,
            STD_OUTPUT_HANDLE,
        },
        System::SystemInformation::GetLocalTime,
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, MessageBoxW, SetForegroundWindow,
            ShowWindow, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MESSAGEBOX_STYLE, SW_RESTORE,
            SW_SHOW,
        },
    },
};

pub const WINDOW_TITLE: &str = "Minus";

fn is_connected(which: STD_HANDLE) -> bool {
    // SAFETY: iki çağrı da yalnızca sürecin kendi tutamacını sorgular.
    unsafe { GetStdHandle(which).is_ok_and(|h| !h.is_invalid() && GetFileType(h) != FILE_TYPE_UNKNOWN) }
}

/// Pencereli derlemenin konsolu yoktur; komut satırından çağrılınca yazdıkları o konsolda görünsün.
pub fn attach_parent_console() {
    if !is_connected(STD_OUTPUT_HANDLE) {
        // SAFETY: bellek paylaşılmaz; üst süreçte konsol yoksa yalnızca hata döner.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

/// Pencereyle açılınca hata çıktısı hiçbir yere gitmez; `logs/minus.log` dosyasına yönlendirir.
pub fn log_to_file(dir: &Path) -> io::Result<()> {
    if is_connected(STD_ERROR_HANDLE) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let log = open_log(&dir.join("minus.log"))?;
    // SAFETY: tutamaç süreç kapanana dek açık kalır; sahipliği bilerek Windows'a bırakılır.
    unsafe { SetStdHandle(STD_ERROR_HANDLE, HANDLE(log.into_raw_handle()))? };
    eprintln!("\n[minus] {} açıldı (PID {}).", local_time(), std::process::id());
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        eprint!("[minus] {} ", local_time());
        default_hook(info);
    }));
    Ok(())
}

fn local_time() -> String {
    // SAFETY: parametresizdir, değeri döndürür.
    let t = unsafe { GetLocalTime() };
    format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Silme paylaşımı verilmez: dosya çalışan kopyanın altından çekilemez. Dolan günlüğü bakım yerinde boşaltır.
fn open_log(path: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .append(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .open(path)
}

fn message(text: &str, icon: MESSAGEBOX_STYLE) {
    // SAFETY: metinler çağrı boyunca yaşar.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(WINDOW_TITLE), MB_OK | MB_SETFOREGROUND | icon);
    }
}

pub fn show_error(text: &str) {
    message(text, MB_ICONERROR);
}

pub fn show_info(text: &str) {
    message(text, MB_ICONINFORMATION);
}

/// Açık olan Minus'un ana penceresini geri getirip öne alır.
pub fn focus_window_of(pid: u32) -> bool {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search`, aşağıdaki EnumWindows çağrısı boyunca yaşayan `Search` değeridir.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let (mut pid, mut title) = (0, [0u16; 32]);
        // SAFETY: iki çağrı da yalnızca verilen yerel tamponlara yazar.
        let len = unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            GetWindowTextW(hwnd, &mut title)
        };
        if pid == search.pid && String::from_utf16_lossy(&title[..len as usize]) == WINDOW_TITLE {
            search.found = Some(hwnd);
        }
        search.found.is_none().into()
    }
    let mut search = Search { pid, found: None };
    // SAFETY: EnumWindows eşzamanlıdır; `search` çağrı bitene dek geçerlidir. Bulununca durması hata sayılmaz.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&raw mut search as isize));
        search.found.is_some_and(|hwnd| {
            let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(hwnd).as_bool()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn full_log_is_emptied_in_place_under_a_running_copy() {
        let dir = std::env::temp_dir().join(format!("minus-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("minus.log");
        let mut first = open_log(&path).unwrap();
        first.write_all(b"dolu dosya").unwrap();
        writeln!(open_log(&path).unwrap(), "ikinci").unwrap();
        assert!(std::fs::rename(&path, dir.join("baska")).is_err());
        assert_eq!(minus_tools::audit_and_maintenance::rotate_large_logs(&dir, 4), ["minus.log"]);
        first.write_all(b"yeni").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"yeni");
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
