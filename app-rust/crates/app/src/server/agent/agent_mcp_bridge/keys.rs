//! Tuş birleşimini Windows tuş kodlarına çevirir.


pub(super) fn parse_vk_token(tok: &str) -> Option<u8> {
    let t = tok.trim().trim_matches(|c| c == '{' || c == '}').to_ascii_lowercase();
    if t.len() == 1 {
        let ch = t.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase() as u8);
        }
        if ch.is_ascii_digit() {
            return Some(ch as u8);
        }
    }
    match t.as_str() {
        "win" | "lwin" | "super" | "meta" | "windows" => Some(0x5B),
        "rwin" => Some(0x5C),
        "ctrl" | "control" | "lctrl" => Some(0x11),
        "alt" | "menu" | "lalt" => Some(0x12),
        "shift" | "lshift" => Some(0x10),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        "space" | "spacebar" => Some(0x20),
        "backspace" | "back" | "bs" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        "insert" | "ins" => Some(0x2D),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pgup" | "pageup" => Some(0x21),
        "pgdn" | "pagedown" => Some(0x22),
        "left" => Some(0x25),
        "up" => Some(0x26),
        "right" => Some(0x27),
        "down" => Some(0x28),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        "f13" | "f14" | "f15" | "f16" | "f17" | "f18" | "f19" | "f20" | "f21" | "f22" | "f23" | "f24" => Some(0x6F + t[1..].parse::<u8>().ok()?),
        "printscreen" | "prtsc" | "prtscn" => Some(0x2C),
        "apps" | "contextmenu" => Some(0x5D),
        "capslock" => Some(0x14),
        "plus" => Some(0xBB),
        "minus" | "-" => Some(0xBD),
        "comma" | "," => Some(0xBC),
        "period" | "." => Some(0xBE),
        "arrowleft" => Some(0x25),
        "arrowup" => Some(0x26),
        "arrowright" => Some(0x27),
        "arrowdown" => Some(0x28),
        _ => None,
    }
}

pub(in super::super) fn parse_key_combo_vks(raw: &str) -> Option<Vec<u8>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Sondaki artı tuşun kendisidir: "Ctrl++", "Ctrl+Plus"
    let plus = s.strip_suffix('+').filter(|rest| rest.is_empty() || rest.ends_with('+')).map(|rest| format!("{rest}plus"));
    let s = plus.as_deref().unwrap_or(s);
    // {Win}e veya {Ctrl}{Shift}n biçimini + ayrımına çevir
    let mut normalized = String::new();
    let mut in_brace = false;
    for ch in s.chars() {
        match ch {
            '{' => {
                if !normalized.is_empty() && !normalized.ends_with('+') {
                    normalized.push('+');
                }
                in_brace = true;
            }
            '}' => {
                in_brace = false;
                normalized.push('+');
            }
            _ => {
                normalized.push(ch);
            }
        }
    }
    let _ = in_brace;
    let mut vks = Vec::new();
    for part in normalized.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        vks.push(parse_vk_token(part)?);
    }
    if vks.is_empty() { None } else { Some(vks) }
}
