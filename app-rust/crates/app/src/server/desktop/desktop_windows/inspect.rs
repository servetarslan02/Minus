//! Pencere içeriğini okur, öge arar ve bekler.

use super::*;

/// Koordinatlar bu pencerenin ekranına göre verilir; model artık onları kullanır.
pub(super) fn look_at(win: &WinInfo) -> Result<View, String> {
    let screen = monitor_of(win.hwnd).map_or_else(front_monitor, Ok)?;
    // Ağaç, resimden sonraki hâli anlatır: eski resimle karşılaştırılmaz.
    set_seen(Seen { area: screen, frame: None, at: Instant::now(), refused: false });
    Ok(view_of(screen))
}

pub(super) fn tree(args: &Value) -> Result<String, String> {
    const MAX_LINES: usize = 200;
    let win = target_window(args)?;
    if unsafe { IsIconic(win.hwnd) }.as_bool() {
        return Err(format!("\"{}\" simge durumunda; önce activate_element ile aç.", win.title));
    }
    let all = win_native::read_elements(&win)?;
    let screen = look_at(&win)?;
    let filter = text_arg(args, &["filter", "name"]).map(minus_core::fold_tr_lower);
    let fits: Vec<&Element> = all.iter().filter(|e| filter.as_ref().is_none_or(|f| e.matches(f))).collect();
    let mut out = format!("Pencere: \"{}\" | {} | koordinatlar ekrana göre (0, 0)-({}, {})\n", win.title, win_native::process_name(win.pid).unwrap_or_default(), screen.max.0, screen.max.1);
    let (lines, left) = element_lines(&fits, screen, MAX_LINES, false);
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    if left > 0 {
        out.push_str(&format!("({left} öğe daha var; filter: \"ad\" ile daralt)\n"));
    }
    if fits.is_empty() {
        out.push_str(if all.is_empty() { "(Adı okunabilen öğe yok; capture_screenshot ile bakıp koordinatla tıkla)\n" } else { "(filter hiçbir öğeye uymadı; filtresiz iste)\n" });
    }
    Ok(truncate_utf8_chars(&out, 14000))
}

/// İşlemden sonra modele gösterilen: ekranın resmi, resim göremeyen modele öndeki pencerenin yazılı hâli.
pub(super) fn show_result(home: &FileHome, frame: Option<Frame>) -> Result<String, String> {
    const MAX_LINES: usize = 70;
    let front = front_text();
    if !crate::server::chat::tool_runner::sees_no_images(&who().model) {
        return Ok(format!("{front}{}", show_monitor(home, frame)?));
    }
    let win = target_window(&json!({}))?;
    let all = win_native::read_elements(&win)?;
    let screen = look_at(&win)?;
    let (lines, left) = element_lines(&all.iter().collect::<Vec<_>>(), screen, MAX_LINES, true);
    let more = if left > 0 { format!("\n({left} öğe daha var; get_window_tree ile filter: \"ad\" vererek bak)") } else { String::new() };
    let list = if lines.is_empty() { "(Bu pencerede adı okunabilen öğe yok; kısayol tuşlarıyla ilerle)".to_string() } else { truncate_utf8_chars(&lines.join("\n"), 6000) };
    Ok(format!("{front}Koordinatlar ekrana göre (0, 0)-({}, {}).\n{list}{more}", screen.max.0, screen.max.1))
}

/// Öne gelen pencerenin adı; araya giren onay penceresi böyle fark edilir.
pub(super) fn front_text() -> String {
    let front = win_native::foreground();
    windows_shown().into_iter().find(|w| w.hwnd == front && !w.title.is_empty()).map(|w| format!("Öndeki pencere: \"{}\".\n", w.title)).unwrap_or_default()
}

pub(super) fn find_element(args: &Value, want: &Selector) -> Result<(WinInfo, Element, View), String> {
    let win = target_window(args)?;
    let all = win_native::read_elements(&win)?;
    let screen = view_of(monitor_of(win.hwnd).map_or_else(front_monitor, Ok)?);
    match pick_element(&all, want, screen) {
        Ok(e) => Ok((win, e.clone(), screen)),
        Err(e) => {
            // Adayların koordinatları bu ekrana göredir.
            look_at(&win)?;
            Err(e)
        }
    }
}

pub(super) fn wanted(args: &Value) -> Option<Selector> {
    let raw = text_arg(args, &["selector", "element"])?;
    let sel = parse_selector(raw);
    let window = sel.role.as_deref().is_some_and(|r| matches!(minus_core::fold_tr_lower(r).as_str(), "window" | "pane"));
    (!window).then_some(sel)
}

/// İstenen bekleme süresi, ms. Modeller süreyi türlü adlarla ve çoğu kez saniye olarak yazar; tanınmayan ad boşuna beklemektir.
pub(super) fn wait_ms(args: &Value) -> Option<f64> {
    let exact = ["timeout_ms", "delay_ms", "duration_ms", "time_ms", "ms"].iter().find_map(|k| number(args.get(*k)));
    exact.or_else(|| ["time", "seconds", "duration", "timeout", "delay"].iter().find_map(|k| number(args.get(*k))).map(|n| if n <= 30.0 { n * 1000.0 } else { n }))
}

pub(super) fn wait_for_element(tool: &str, args: &Value) -> Step {
    let want = wanted(args).or_else(|| text_arg(args, &["text", "name"]).map(parse_selector)).ok_or_else(|| "selector ya da text gerekli.".to_string())?;
    let limit = if tool == "validate_element" { 0.0 } else { wait_ms(args).unwrap_or(5000.0).clamp(0.0, 30_000.0) };
    let started = Instant::now();
    loop {
        match find_element(args, &want) {
            Ok((win, e, _)) => {
                let screen = look_at(&win)?;
                return Ok(Done::told(format!("Bulundu ({} ms): {}", started.elapsed().as_millis(), e.line(screen))));
            }
            Err(e) if started.elapsed().as_millis() as f64 >= limit || cancelled(args) => return Err(Fail::Say(e)),
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
}

pub(super) fn wait_for_change(tool: &str, args: &Value) -> Step {
    let asked = wait_ms(args);
    let limit = Duration::from_millis(asked.unwrap_or(if tool == "delay" { 1000.0 } else { 5000.0 }).clamp(0.0, 30_000.0) as u64);
    let started = Instant::now();
    // Model son gördüğü resimden beri değişmiş bir ekranı boşuna beklemez.
    let last = seen(|s| s.frame.take()).flatten();
    let before = match last {
        Some(f) => f,
        None => grab(monitor_around(view()?.area)?)?,
    };
    let ours = our_visible_parts(None);
    let (mut before, mut moved) = (before, false);
    while started.elapsed() < limit && !cancelled(args) {
        if tool != "delay" {
            let now = grab(before.area)?;
            ours.iter().for_each(|a| before.take_from(&now, *a));
            if changed_area(&before, &now).is_some_and(|a| !a.is_caret()) {
                moved = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(40).min(limit.saturating_sub(started.elapsed())));
    }
    let whole = monitors().contains(&before.area);
    let still = if moved || tool == "delay" { "" } else { ", ekran değişmedi" };
    // Hiç değişmediyse durulması da beklenmez.
    Ok(Done { text: format!("{:.1} sn beklendi{still}", started.elapsed().as_secs_f32()), point: None, acts: true, before: (whole && moved).then_some(before) })
}

// ---- Fare ----
