//! Pencereleri bulur, listeler ve öne getirir.

use super::*;

pub(super) fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4) };
    cloaked != 0
}

/// Kişinin gördüğü pencereler, önden arkaya.
pub(super) fn windows_shown() -> Vec<WinInfo> {
    let mut all = win_native::list_visible_windows();
    all.retain(|w| (!w.title.is_empty() || w.class_name == "Shell_TrayWnd") && w.class_name != "Progman" && !is_cloaked(w.hwnd));
    all
}

pub(super) fn is_ours(win: &WinInfo) -> bool {
    win.pid == std::process::id()
}

/// Görülen pencere başlıkları. Belge değişince ya da kaydedilince program başlığını değiştirir ("Adsız" -> "hesap.txt");
/// model eski adı söylese de aynı pencere bulunur.
pub(super) static TITLES: Mutex<Vec<(String, isize)>> = Mutex::new(Vec::new());

pub(super) const TITLES_KEPT: usize = 60;

pub(super) fn remember_titles(shown: &[WinInfo]) {
    let mut all = TITLES.locked();
    for w in shown.iter().filter(|w| !w.title.is_empty()) {
        let seen = (minus_core::fold_tr_lower(&w.title), w.hwnd.0 as isize);
        all.retain(|old| *old != seen);
        all.push(seen);
    }
    let extra = all.len().saturating_sub(TITLES_KEPT);
    all.drain(..extra);
}

/// Öndeki pencerenin adı son görüldüğünden beri değiştiyse yenisi. Kaydetme gibi işler ekranda yalnız bunu değiştirir.
pub(super) fn new_front_title() -> Option<String> {
    let front = win_native::foreground();
    let old = TITLES.locked().iter().rev().find(|(_, h)| *h == front.0 as isize)?.0.clone();
    windows_shown().into_iter().find(|w| w.hwnd == front).map(|w| w.title).filter(|now| minus_core::fold_tr_lower(now) != old && !now.is_empty())
}

/// Bu adı daha önce taşımış ve hâlâ açık olan pencere.
pub(super) fn renamed_window(asked: &str) -> Option<WinInfo> {
    let old = TITLES.locked().iter().rev().find(|(t, _)| t == asked).map(|(_, h)| *h)?;
    windows_shown().into_iter().find(|w| w.hwnd.0 as isize == old)
}

/// `title`, `process` ya da `Window|...` seçicisiyle anılan pencere. Hiçbiri verilmemişse `None`.
pub(super) fn find_window(args: &Value) -> Result<Option<WinInfo>, String> {
    let fold = minus_core::fold_tr_lower;
    let from_selector = text_arg(args, &["selector"]).and_then(|s| {
        let first = parse_selector(s.split(">>").next().unwrap_or(s));
        first.role.as_deref().is_some_and(|r| matches!(fold(r).as_str(), "window" | "pane")).then_some(first.name)?
    });
    let title = text_arg(args, &["title", "window_title"]).map(str::to_string).or(from_selector).map(|t| fold(&t));
    let process = text_arg(args, &["process"]).map(|p| fold(p).trim_end_matches(".exe").to_string());
    if title.is_none() && process.is_none() {
        return Ok(None);
    }
    let folder = |w: &WinInfo| matches!(w.class_name.as_str(), "CabinetWClass" | "ExploreWClass");
    let rank = |w: &WinInfo| -> Option<u8> {
        let shown = fold(&w.title);
        let by_process = match process.as_deref() {
            None => 0,
            // Görev çubuğu da explorer.exe'dir; kastedilen klasör penceresidir.
            Some("explorer") => folder(w).then_some(0)?,
            // Mağaza uygulamalarının penceresi başka bir sürecindir, adı başlıkta geçer.
            Some(p) if win_native::process_name(w.pid).is_some_and(|n| fold(&n).trim_end_matches(".exe") == p) => 0,
            Some(p) => shown.contains(p).then_some(3)?,
        };
        let by_title = match title.as_deref() {
            None => 0,
            Some(t) if shown == t => 0,
            Some(t) if !shown.is_empty() && shown.starts_with(t) => 1,
            Some(t) if !shown.is_empty() && shown.contains(t) => 2,
            Some("dosya gezgini" | "file explorer" | "explorer") if folder(w) => 2,
            Some("görev çubuğu" | "gorev cubugu" | "taskbar") if w.class_name == "Shell_TrayWnd" => 0,
            _ => return None,
        };
        Some(by_process + by_title)
    };
    let mut all = windows_shown();
    remember_titles(&all);
    all.sort_by_key(|w| rank(w).unwrap_or(u8::MAX));
    let asked = title.as_deref().or(process.as_deref()).unwrap_or_default().to_string();
    match all.into_iter().next().filter(|w| rank(w).is_some()) {
        Some(w) => Ok(Some(w)),
        None if let Some(w) = title.as_deref().and_then(renamed_window) => Ok(Some(w)),
        None => Err(format!("'{asked}' penceresi bulunamadı. Açık pencereler:\n{}", list_windows())),
    }
}

pub(super) fn list_windows() -> String {
    remember_titles(&windows_shown());
    let front = win_native::foreground();
    let all = monitors();
    let lines: Vec<String> = windows_shown()
        .iter()
        .map(|w| {
            let process = win_native::process_name(w.pid).unwrap_or_else(|| format!("PID {}", w.pid));
            let mut notes = Vec::new();
            if w.hwnd == front {
                notes.push("önde".to_string());
            }
            if unsafe { IsIconic(w.hwnd) }.as_bool() {
                notes.push("simge durumunda".to_string());
            } else if all.len() > 1
                && let Some(n) = monitor_of(w.hwnd).and_then(|m| all.iter().position(|a| *a == m))
            {
                notes.push(format!("{}. ekran", n + 1));
            }
            let title = if w.title.is_empty() { "Görev Çubuğu" } else { &w.title };
            let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) };
            format!("- \"{title}\" | {process}{notes}")
        })
        .collect();
    if lines.is_empty() { "Açık pencere yok.".to_string() } else { lines.join("\n") }
}

/// Pencereyi öne getirir ve gerçekten öne geldiğini doğrular.
pub(super) fn focus(win: &WinInfo) -> Result<(), String> {
    let in_front = || {
        let front = win_native::foreground();
        front == win.hwnd || unsafe { GetAncestor(front, GA_ROOTOWNER) } == win.hwnd
    };
    for turn in 0..4 {
        if in_front() && !unsafe { IsIconic(win.hwnd) }.as_bool() {
            return Ok(());
        }
        if turn < 3 {
            win_native::force_focus(win.hwnd);
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(15));
                if in_front() {
                    break;
                }
            }
        }
    }
    Err(format!("\"{}\" penceresi öne getirilemedi; önünde başka bir pencere ya da yönetici onayı olabilir.", win.title))
}

pub(super) fn activate(args: &Value) -> Step {
    let named = text_arg(args, &["title", "window_title", "process"]).is_some() || text_arg(args, &["selector"]).is_some_and(|s| s.contains('|') || s.contains(':'));
    let hint = (!named).then(|| text_arg(args, &["name", "selector"])).flatten();
    let win = match hint {
        Some(h) => find_window(&json!({ "title": h }))?,
        None => find_window(args)?,
    };
    let win = win.ok_or_else(|| "activate_element için title ya da process gerekli.".to_string())?;
    let already = win_native::foreground() == win.hwnd;
    focus(&win)?;
    if !already {
        std::thread::sleep(Duration::from_millis(200));
    }
    let text = format!("\"{}\" penceresi {}", win.title, if already { "zaten önde" } else { "öne getirildi" });
    Ok(Done { text, point: None, acts: true, before: None })
}

/// Çağrı bir pencere adı veriyorsa onu öne getirir; vermiyorsa öndeki pencere kalır ama Minus'un kendisi olamaz.
pub(super) fn aim(args: &Value, keyboard: bool) -> Result<(), String> {
    if let Some(win) = find_window(args)? {
        return focus(&win);
    }
    if keyboard {
        let front = win_native::foreground();
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        if pid == std::process::id() {
            return Err("öndeki pencere Minus'un kendisi, tuşlar sohbete giderdi. Hedef pencereyi title ile belirt.".to_string());
        }
        refuse_if_higher(pid)?;
    }
    Ok(())
}

pub(super) fn integrity(process: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    unsafe {
        let mut token = Default::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut buf = [0u64; 16];
        let mut len = 0;
        let read = GetTokenInformation(token, TokenIntegrityLevel, Some(buf.as_mut_ptr() as *mut _), std::mem::size_of_val(&buf) as u32, &mut len);
        let _ = CloseHandle(token);
        read.ok()?;
        let sid = (*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
        let count = *GetSidSubAuthorityCount(sid);
        (count > 0).then(|| *GetSidSubAuthority(sid, count as u32 - 1))
    }
}

/// Windows, yönetici olarak çalışan programa giden tık ve tuşu sessizce yutar; yapılmış gibi görünmesin.
pub(super) fn refuse_if_higher(pid: u32) -> Result<(), String> {
    let theirs = unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Ok(()) };
        let level = integrity(process);
        let _ = CloseHandle(process);
        level
    };
    let ours = integrity(unsafe { GetCurrentProcess() });
    if theirs.zip(ours).is_some_and(|(t, o)| t > o) {
        return Err("bu program yönetici olarak çalışıyor; Windows, Minus'un ona tıklamasına ve yazmasına izin vermez. Kişiden kendisinin yapmasını iste.".to_string());
    }
    Ok(())
}

// ---- Öğe ağacı ----

pub(super) fn target_window(args: &Value) -> Result<WinInfo, String> {
    if let Some(win) = find_window(args)? {
        return Ok(win);
    }
    let front = win_native::foreground();
    let all = windows_shown();
    let usable = |w: &&WinInfo| !is_ours(w) && w.class_name != "Shell_TrayWnd" && !unsafe { IsIconic(w.hwnd) }.as_bool();
    all.iter().filter(usable).find(|w| w.hwnd == front).or_else(|| all.iter().find(usable)).cloned().ok_or_else(|| "Açık pencere yok.".to_string())
}
