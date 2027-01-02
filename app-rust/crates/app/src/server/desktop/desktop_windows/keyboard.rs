//! Tuş ve metin yazma.

use super::*;

pub(super) fn key(vk: u16, unicode: u16, up: bool) -> INPUT {
    let mut flags = if unicode != 0 { KEYEVENTF_UNICODE } else { KEYBD_EVENT_FLAGS(0) };
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: unicode, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// Bundan uzun yazı panodan yapıştırılır.
pub(super) const TYPED_AT_MOST: usize = 12;

/// Kısa yazıyı harf harf yazar. Program bir harfi okumadan yenisi gelirse eskisi kaybolur ("deneme" yerine "eeeeee");
/// yeni Not Defteri'nde hatasız en kısa ara ölçülerek bulundu.
pub(super) fn send_char(c: char) -> Result<(), String> {
    const PAUSE: Duration = Duration::from_millis(16);
    match c {
        '\n' => win_native::send_vks(&[0x0D])?,
        '\t' => win_native::send_vks(&[0x09])?,
        c => send(&c.encode_utf16(&mut [0; 2]).iter().flat_map(|u| [key(0, *u, false), key(0, *u, true)]).collect::<Vec<_>>())?,
    }
    std::thread::sleep(PAUSE);
    Ok(())
}

pub(super) fn type_text(tool: &str, args: &Value, check_target: bool) -> Step {
    let raw = ["text", "text_to_type", "value"].iter().find_map(|k| args.get(*k)?.as_str()).ok_or_else(|| "text gerekli.".to_string())?;
    let mut point = None;
    let mut before = None;
    let mut place = String::new();
    if point_arg(args, "x", "y").is_some() || wanted(args).is_some() {
        let (p, label, frame) = approach(args, check_target)?;
        // Alan zaten açıksa ikinci tık seçili yazıyı bırakır, hızlı gelirse çift tık sayılır; yazı eskisine eklenirdi.
        if !just_clicked(p) && !win_native::focused_field().is_some_and(|field| field.holds(p)) {
            click_here("left", 1)?;
            std::thread::sleep(Duration::from_millis(40));
        }
        crate::window::mark_click(p);
        (point, before, place) = (Some(p), frame, format!(" {label}"));
    } else {
        aim(args, true)?;
    }
    let front = win_native::foreground();
    if win_native::list_visible_windows().iter().any(|w| w.hwnd == front && matches!(w.class_name.as_str(), "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS")) {
        return Err(Fail::Say("öndeki pencere komut satırı; komutları denetimden geçen powershell aracıyla çalıştır.".into()));
    }
    let before = before.map_or_else(|| grab(front_monitor()?), Ok).ok();
    if tool == "set_value" || flag(args, "clear_before_typing") || flag(args, "clear") {
        // Ctrl+A çok satırlı eski yazı kutularında çalışmaz, eski metin kalırdı: Ctrl+End, Ctrl+Shift+Home, Delete.
        win_native::send_vks(&[0x11, 0x23])?;
        win_native::send_vks(&[0x11, 0x10, 0x24])?;
        win_native::send_vks(&[0x2E])?;
        std::thread::sleep(Duration::from_millis(20));
    }
    let whole = raw.replace("\r\n", "\n");
    // Sondaki satır sonu Enter demektir; yapıştırılan satır sonu tek satırlık alanda kaybolurdu.
    let body = whole.trim_end_matches('\n');
    let length = whole.chars().count();
    let pasted = body.chars().count() > TYPED_AT_MOST
        && crate::server::desktop_clipboard::paste_text(body, || win_native::send_vks(&[0x11, 0x56])).map_err(|e| eprintln!("[minus] yapıştırılamadı, harf harf yazılıyor: {e}")).is_ok();
    let typed = if pasted { &whole[body.len()..] } else { &whole };
    if pasted && !typed.is_empty() {
        std::thread::sleep(Duration::from_millis(60));
    }
    for (i, c) in typed.chars().enumerate() {
        if win_native::foreground() != front || cancelled(args) {
            return Err(Fail::Say(format!("yazı yarıda kaldı: {} harften sonra öne başka pencere geçti ya da iş durduruldu.", length - typed.chars().count() + i)));
        }
        send_char(c)?;
    }
    let enter = flag(args, "submit") || flag(args, "press_enter");
    if enter {
        std::thread::sleep(Duration::from_millis(30));
        win_native::send_vks(&[0x0D])?;
    }
    let text = format!("{length} harf yazıldı{place}{}", if enter { ", Enter basıldı" } else { "" });
    Ok(Done { text, point, acts: true, before })
}

pub(super) fn press_key(args: &Value) -> Step {
    let keys = text_arg(args, &["key", "keys", "shortcut"]).ok_or_else(|| "key gerekli (ör. Enter, Ctrl+S).".to_string())?;
    // "+" gibi işaretler klavyeye göre Shift ya da AltGr ister; tek başına yazılan işaret harf olarak gönderilir.
    let sign = Some(keys).filter(|k| k.chars().count() == 1).and_then(|k| k.chars().next()).filter(|c| !c.is_alphanumeric() && !c.is_whitespace());
    let vks = if sign.is_some() { Some(vec![0]) } else { parse_key_combo_vks(keys) }.ok_or_else(|| format!("'{keys}' tuşu tanınmadı. Örnekler: Enter, Tab, Ctrl+S, Alt+F4, Ctrl+Shift+N, F5. Yazı yazmak için type_into_element kullan."))?;
    if wanted(args).is_some() {
        approach(args, false)?;
        click_here("left", 1)?;
    } else if vks[0] == 0x5B && text_arg(args, &["title", "process"]).is_none() {
        // Win kısayolları sisteme gider, hangi pencerenin önde olduğu önemsizdir.
    } else {
        aim(args, true)?;
    }
    // Tuş odağı değiştirmiş olabilir; sonraki yazı yeniden tıklar.
    *LAST_CLICK.locked() = None;
    let before = grab(front_monitor()?).ok();
    let times = number(args.get("repeat").or_else(|| args.get("count"))).unwrap_or(1.0).clamp(1.0, 50.0) as u32;
    for i in 0..times {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(25));
        }
        match sign {
            Some(c) => send_char(c)?,
            None => win_native::send_vks(&vks)?,
        }
    }
    let text = if times > 1 { format!("{keys} {times} kez basıldı") } else { format!("{keys} basıldı") };
    Ok(Done { text, point: None, acts: true, before })
}

// ---- Program açma ----
