//! Fare hareketi, tıklama, kaydırma ve sürükleme.

use super::*;

pub(super) fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

pub(super) fn send(inputs: &[INPUT]) -> Result<(), String> {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == inputs.len() { Ok(()) } else { Err(format!("Windows girdinin {sent}/{} parçasını kabul etti; ekran kilitli ya da yönetici onayı açık olabilir.", inputs.len())) }
}

pub(super) fn move_to(p: (i32, i32)) -> Result<(), String> {
    unsafe { SetCursorPos(p.0, p.1) }.map_err(|e| format!("fare oynatılamadı: {e}"))?;
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.map_err(|e| format!("farenin yeri okunamadı: {e}"))?;
    if (at.x - p.0).abs() > 1 || (at.y - p.1).abs() > 1 {
        return Err("fare istenen yere gitmedi; kişi o anda fareyi kullanıyor olabilir.".to_string());
    }
    // Program farenin geldiğini görsün, üzerine gelme rengi otursun.
    send(&[mouse(MOUSEEVENTF_MOVE, 0)])?;
    std::thread::sleep(Duration::from_millis(25));
    Ok(())
}

pub(super) fn root_window_at(p: (i32, i32)) -> Option<WinInfo> {
    let hwnd = unsafe { GetAncestor(WindowFromPoint(POINT { x: p.0, y: p.1 }), GA_ROOT) };
    win_native::list_visible_windows().into_iter().find(|w| w.hwnd == hwnd)
}

/// Gidilen nokta, hedefin adı ve alınan görüntü.
pub(super) type Approach = ((i32, i32), String, Option<Frame>);

/// Hedef noktayı bulur, fareyi oraya götürür, model oraya bakalı beri yer değişmişse durur.
pub(super) fn approach(args: &Value, check_target: bool) -> Result<Approach, Fail> {
    let (point, label) = if let Some((x, y)) = point_arg(args, "x", "y") {
        let point = place(x, y)?;
        (point, format!("({x}, {y})"))
    } else {
        let mut bare = args.clone();
        let want = match wanted(args).or_else(|| text_arg(args, &["name"]).map(parse_selector)) {
            Some(want) => want,
            None => {
                // Model düğmenin adını pencere adı yerine yazabiliyor; yalnız pencere adı tıklanacak yeri zaten söylemez.
                let name = text_arg(args, &["title"]).ok_or_else(|| "x ve y (0-1000) ya da selector gerekli.".to_string())?;
                bare.as_object_mut().map(|map| map.remove("title"));
                parse_selector(name)
            }
        };
        let args = &bare;
        let (win, el, screen) = find_element(args, &want)?;
        focus(&win)?;
        // Öne gelirken yerleşim değişmiş olabilir.
        let el = find_element(args, &want).map(|(_, e, _)| e).unwrap_or(el);
        (el.center(), el.line(screen))
    };
    let by_eye = point_arg(args, "x", "y").is_some();
    if by_eye {
        aim(args, false)?;
    }
    crate::window::step_aside(point);
    let win = root_window_at(point);
    if let Some(w) = &win {
        refuse_if_higher(w.pid)?;
    }
    move_to(point)?;
    let before = grab(monitor_around(Area { x: point.0, y: point.1, w: 1, h: 1 })?).ok();
    if by_eye && check_target && let Some(now) = &before {
        let moved = seen(|s| {
            let moved = !s.refused && s.frame.as_ref().is_some_and(|old| target_moved(old, now, point));
            s.refused |= moved;
            moved
        });
        if moved == Some(true) {
            return Err(Fail::Moved);
        }
    }
    let title = win.map(|w| if w.title.is_empty() { w.class_name } else { w.title }).unwrap_or_default();
    Ok((point, format!("{label}, \"{title}\" penceresi"), before))
}

/// Modelin son tıkladığı yer; hemen ardından aynı yere yazmak ikinci bir tık istemez.
pub(super) static LAST_CLICK: Mutex<Option<((i32, i32), Instant)>> = Mutex::new(None);

pub(super) fn just_clicked(p: (i32, i32)) -> bool {
    LAST_CLICK.locked().is_some_and(|(at, when)| (at.0 - p.0).abs() <= 4 && (at.1 - p.1).abs() <= 4 && when.elapsed() < Duration::from_secs(2))
}

pub(super) fn click_here(button: &str, times: u32) -> Result<(), String> {
    let (down, up) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    for _ in 0..times {
        send(&[mouse(down, 0)])?;
        std::thread::sleep(Duration::from_millis(12));
        send(&[mouse(up, 0)])?;
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(())
}

pub(super) fn front_is_files(front: HWND) -> bool {
    windows_shown().into_iter().find(|w| w.hwnd == front).and_then(|w| win_native::process_name(w.pid)).is_some_and(|p| p.eq_ignore_ascii_case("explorer.exe"))
}

pub(super) fn click(tool: &str, args: &Value, check_target: bool) -> Step {
    let button = match text_arg(args, &["button", "click_type"]).map(str::to_ascii_lowercase).as_deref() {
        Some("right") => "right",
        Some("middle") => "middle",
        Some("double") => "double",
        _ if tool == "right_click" => "right",
        _ => "left",
    };
    let double = button == "double" || tool == "double_click" || flag(args, "double");
    let times = if double { 2 } else { number(args.get("clicks").or_else(|| args.get("click_count"))).unwrap_or(1.0).clamp(1.0, 3.0) as u32 };
    let (point, label, before) = approach(args, check_target)?;
    let front = (win_native::foreground(), front_text());
    click_here(button, times)?;
    if times == 2 && front_is_files(front.0) {
        // Dosya ya da klasör açılıyor; program geç gelir ve sonuç eski pencereyi gösterirdi.
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until && win_native::foreground() == front.0 && front_text() == front.1 {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    *LAST_CLICK.locked() = (button == "left" && times == 1).then(|| (point, Instant::now()));
    crate::window::mark_click(point);
    let what = match (button, times) {
        ("right", _) => "Sağ tıklandı",
        ("middle", _) => "Orta tuşla tıklandı",
        (_, 2) => "Çift tıklandı",
        (_, 3) => "Üç kez tıklandı",
        _ => "Tıklandı",
    };
    Ok(Done { text: format!("{what}: {label}"), point: Some(point), acts: true, before })
}

pub(super) fn scroll(args: &Value) -> Step {
    let way = text_arg(args, &["direction"]).map(str::to_ascii_lowercase).unwrap_or_else(|| "down".into());
    let amount = number(args.get("amount").or_else(|| args.get("clicks"))).unwrap_or(5.0).clamp(1.0, 50.0) as i32;
    let point = if point_arg(args, "x", "y").is_some() || wanted(args).is_some() {
        approach(args, false)?.0
    } else {
        aim(args, false)?;
        let win = target_window(args)?;
        let mut r = RECT::default();
        unsafe { GetWindowRect(win.hwnd, &mut r) }.map_err(|e| e.to_string())?;
        let point = (r.left.midpoint(r.right), r.top.midpoint(r.bottom));
        crate::window::step_aside(point);
        move_to(point)?;
        point
    };
    let before = grab(monitor_around(Area { x: point.0, y: point.1, w: 1, h: 1 })?).ok();
    let (flags, step) = match way.as_str() {
        "up" => (MOUSEEVENTF_WHEEL, 120),
        "left" => (MOUSEEVENTF_HWHEEL, -120),
        "right" => (MOUSEEVENTF_HWHEEL, 120),
        "down" => (MOUSEEVENTF_WHEEL, -120),
        other => return Err(Fail::Say(format!("direction '{other}' yok; up, down, left ya da right olmalı."))),
    };
    for _ in 0..amount {
        send(&[mouse(flags, step)])?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(Done { text: format!("Kaydırıldı: {way}, {amount} adım"), point: Some(point), acts: true, before })
}

pub(super) fn drag(args: &Value, check_target: bool) -> Step {
    let from = point_arg(args, "start_x", "start_y").or_else(|| point_arg(args, "x", "y"));
    let to = point_arg(args, "end_x", "end_y").or_else(|| point_arg(args, "x2", "y2")).or_else(|| point_arg(args, "to_x", "to_y"));
    let (from, to) = from.zip(to).ok_or_else(|| "start_x, start_y, end_x, end_y (0-1000) gerekli.".to_string())?;
    let end = place(to.0, to.1)?;
    let mut start_args = args.clone();
    start_args["x"] = json!(from.0);
    start_args["y"] = json!(from.1);
    let (start, label, before) = approach(&start_args, check_target)?;
    crate::window::step_aside(end);
    crate::window::mark_click(start);
    send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
    let moved = (|| {
        for i in 1..=15 {
            std::thread::sleep(Duration::from_millis(12));
            let at = |a: i32, b: i32| a + (b - a) * i / 15;
            unsafe { SetCursorPos(at(start.0, end.0), at(start.1, end.1)) }.map_err(|e| format!("sürükleme yarıda kaldı: {e}"))?;
            send(&[mouse(MOUSEEVENTF_MOVE, 0)])?;
        }
        std::thread::sleep(Duration::from_millis(40));
        Ok::<(), String>(())
    })();
    // Hata olsa da düğme basılı kalmaz.
    send(&[mouse(MOUSEEVENTF_LEFTUP, 0)])?;
    moved?;
    crate::window::mark_click(end);
    Ok(Done { text: format!("Sürüklendi: {label} -> ({}, {})", to.0, to.1), point: Some(end), acts: true, before })
}

// ---- Klavye ----
