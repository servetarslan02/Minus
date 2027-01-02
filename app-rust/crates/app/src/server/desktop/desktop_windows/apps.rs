//! Kurulu uygulamaları bulur ve açar.

use super::*;

pub(super) fn take_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let raw = item.GetDisplayName(kind).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        text
    }
}

/// Başlat menüsündeki bütün programlar (klasik ve Mağaza): görünen ad ve açma kimliği.
pub(super) fn installed_apps() -> Vec<(String, String)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None) else { return Vec::new() };
        let Ok(list) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return Vec::new() };
        let mut out = Vec::new();
        loop {
            let mut item = [None];
            let mut got = 0;
            if list.Next(&mut item, Some(&mut got)).is_err() || got == 0 {
                return out;
            }
            if let Some(item) = &item[0]
                && let Some(pair) = take_name(item, SIGDN_NORMALDISPLAY).zip(take_name(item, SIGDN_PARENTRELATIVEPARSING))
            {
                out.push(pair);
            }
        }
    }
}

pub(super) fn find_app(names: &[String]) -> Result<(String, String), String> {
    let fold = minus_core::fold_tr_lower;
    let apps: Vec<(String, (String, String))> = installed_apps().into_iter().map(|a| (fold(&a.0), a)).collect();
    for rank in 0..3 {
        let fits = |shown: &str| names.iter().any(|n| match rank { 0 => shown == n, 1 => shown.starts_with(n.as_str()), _ => shown.contains(n.as_str()) });
        let mut found: Vec<&(String, String)> = apps.iter().filter(|(shown, _)| fits(shown)).map(|(_, a)| a).collect();
        found.dedup_by(|a, b| a.0 == b.0);
        match found[..] {
            [] => {}
            [one] => return Ok((one.0.clone(), format!("shell:AppsFolder\\{}", one.1))),
            _ if rank == 0 => return Ok((found[0].0.clone(), format!("shell:AppsFolder\\{}", found[0].1))),
            _ => return Err(format!("birden çok program uyuyor, tam adını ver: {}", found.iter().take(8).map(|a| a.0.as_str()).collect::<Vec<_>>().join(", "))),
        }
    }
    // Başlat menüsünde olmayan yerleşik programlar (calc, notepad, mspaint).
    let windows = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    for name in names.iter().filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
        for dir in [windows.join("System32"), windows.clone()] {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Ok((name.clone(), exe.display().to_string()));
            }
        }
    }
    Err(format!("'{}' adında bir program bulunamadı.", names[0]))
}

pub(super) fn open_app(args: &Value) -> Step {
    let name = text_arg(args, &["app_name", "name", "app"]).ok_or_else(|| "app_name gerekli.".to_string())?;
    let before = grab(front_monitor()?).ok();
    let low = minus_core::fold_tr_lower(name);
    if matches!(low.trim_end_matches(".exe"), "explorer" | "dosya gezgini" | "file explorer") {
        let text = open_explorer_window_windows(text_arg(args, &["path", "target"]))?;
        return Ok(Done { text, point: None, acts: true, before });
    }
    if is_shell_app(name) {
        return Err(Fail::Say("komut satırı buradan açılmaz; komutlar için powershell aracını kullan.".into()));
    }
    let (shown, target) = find_app(&app_names(name))?;
    let old: Vec<HWND> = windows_shown().iter().map(|w| w.hwnd).collect();
    let front = win_native::foreground();
    let code = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(&target), None, None, SW_SHOWNORMAL) };
    if code.0 as isize <= 32 {
        return Err(Fail::Say(format!("{shown} açılamadı (Windows kodu {}).", code.0 as isize)));
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(8) && !cancelled(args) {
        std::thread::sleep(Duration::from_millis(60));
        let now = windows_shown();
        // Tek kopya çalışan programlar yeni pencere açmaz, eskisini öne getirir.
        let fresh = now.iter().find(|w| !old.contains(&w.hwnd));
        let raised = || now.iter().find(|w| w.hwnd == win_native::foreground() && w.hwnd != front);
        if let Some(win) = fresh.or_else(raised) {
            let focused = focus(win).is_ok();
            return Ok(Done { text: format!("{shown} açıldı: \"{}\" penceresi{}", win.title, if focused { " önde" } else { ", ama öne gelmedi" }), point: None, acts: true, before });
        }
    }
    Ok(Done { text: format!("{shown} başlatıldı ama 8 sn içinde penceresi görünmedi"), point: None, acts: true, before })
}
