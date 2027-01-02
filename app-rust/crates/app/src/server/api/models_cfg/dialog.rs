//! Windows dosya ve klasör seçme penceresi.

use super::*;

pub(in super::super) async fn api_dialog_pick(Json(body): Json<Value>) -> Json<Value> {
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("folder")
        .trim()
        .to_ascii_lowercase();
    let title = body
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(if mode == "file" {
            "Dosya Seç"
        } else {
            "Model Klasörü Seç"
        })
        .to_string();
    let filter = body
        .get("filter")
        .and_then(|v| v.as_str())
        .unwrap_or("Model dosyaları (*.gguf;*.strata;*.safetensors;*.bin)|*.gguf;*.strata;*.safetensors;*.bin|Tüm dosyalar (*.*)|*.*")
        .to_string();
    let initial = body
        .get("initial_dir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let res = tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            match pick_path_native_win32(&mode, &title, &filter, &initial) {
                Ok(Some(chosen)) => json!({ "ok": true, "cancelled": false, "path": chosen }),
                Ok(None) => json!({ "ok": true, "cancelled": true, "path": "" }),
                Err(e) => minus_core::fail(format!("Dosya/klasör seçici açılamadı: {e}")),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (mode, title, filter, initial);
            minus_core::fail("Yerel dosya seçici yalnızca Windows'ta desteklenir.")
        }
    })
    .await
    .unwrap_or_else(|e| minus_core::fail(e.to_string()));
    Json(res)
}

#[cfg(windows)]
pub(super) fn parse_dialog_filter_specs(filter: &str) -> Vec<(Vec<u16>, Vec<u16>)> {
    use std::os::windows::ffi::OsStrExt;
    let parts: Vec<&str> = filter.split('|').collect();
    let mut specs = Vec::new();
    for pair in parts.as_chunks::<2>().0 {
        let name = pair[0].trim();
        let spec = pair[1].trim();
        if name.is_empty() || spec.is_empty() {
            continue;
        }
        let name_w: Vec<u16> = std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let spec_w: Vec<u16> = std::ffi::OsStr::new(spec)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        specs.push((name_w, spec_w));
    }
    specs
}

#[cfg(windows)]
pub(super) fn pick_path_native_win32(
    mode: &str,
    title: &str,
    filter: &str,
    initial: &str,
) -> Result<Option<String>, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, 
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };

    unsafe {
        let hr_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr_init.is_ok();
        let _guard = scopeguard_uninit(should_uninit, CoUninitialize);

        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)
            .map_err(|e| format!("IFileOpenDialog oluşturulamadı: {e}"))?;

        let mut opts = dialog
            .GetOptions()
            .map_err(|e| format!("Dialog seçenekleri okunamadı: {e}"))?;
        opts |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
        if mode != "file" {
            opts |= FOS_PICKFOLDERS;
        }
        dialog
            .SetOptions(opts)
            .map_err(|e| format!("Dialog seçenekleri ayarlanamadı: {e}"))?;

        let title_w: Vec<u16> = std::ffi::OsStr::new(title)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));

        let filter_bufs = if mode == "file" {
            parse_dialog_filter_specs(filter)
        } else {
            Vec::new()
        };
        if !filter_bufs.is_empty() {
            let specs: Vec<COMDLG_FILTERSPEC> = filter_bufs
                .iter()
                .map(|(n, s)| COMDLG_FILTERSPEC {
                    pszName: PCWSTR(n.as_ptr()),
                    pszSpec: PCWSTR(s.as_ptr()),
                })
                .collect();
            let _ = dialog.SetFileTypes(&specs);
            let _ = dialog.SetFileTypeIndex(1);
        }

        set_initial_folder(&dialog, initial);

        if let Err(e) = dialog.Show(None) {
            if e.code() == windows::core::HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(format!("Dialog gösterilemedi: {e}"));
        }

        let item = dialog
            .GetResult()
            .map_err(|e| format!("Seçilen yol alınamadı: {e}"))?;
        let raw: PWSTR = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("Yol metne çevrilemedi: {e}"))?;
        let path_str = raw
            .to_string()
            .map_err(|e| format!("UTF-16 yol çözülemedi: {e}"));
        CoTaskMemFree(Some(raw.0 as *const _));
        let path_str = path_str?;
        if path_str.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(path_str))
        }
    }
}

/// Pencere verilen klasörde (dosyaysa üst klasöründe) açılır.
unsafe fn set_initial_folder(dialog: &windows::Win32::UI::Shell::IFileOpenDialog, initial: &str) {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
    if !initial.is_empty() {
        let p = Path::new(initial);
        let dir_opt = if p.is_dir() {
            Some(p)
        } else {
            p.parent().filter(|parent| parent.is_dir())
        };
        if let Some(dir) = dir_opt {
            let dir_w: Vec<u16> = dir
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if let Ok(folder_item) =
                unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(dir_w.as_ptr()), None) }
            {
                let _ = unsafe { dialog.SetFolder(&folder_item) };
            }
        }
    }
}

#[cfg(windows)]
pub(super) struct ComUninitGuard(bool);

#[cfg(windows)]
impl Drop for ComUninitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn scopeguard_uninit(active: bool, _uninit: unsafe fn()) -> ComUninitGuard {
    ComUninitGuard(active)
}
