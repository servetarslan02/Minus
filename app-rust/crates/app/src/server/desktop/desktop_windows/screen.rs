//! Ekran görüntüsü alır, ölçekler ve değişimi izler.

use super::*;

pub(super) fn rect_area(r: RECT) -> Area {
    Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

/// Bütün ekranlar; ilk sıradaki ana ekrandır.
pub(super) fn monitors() -> Vec<Area> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                (*(out.0 as *mut Vec<(bool, Area)>)).push((info.dwFlags & MONITORINFOF_PRIMARY == 0, rect_area(info.rcMonitor)));
            }
        }
        BOOL(1)
    }
    let mut all: Vec<(bool, Area)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut all as *mut _ as isize));
    }
    all.sort_by_key(|(second, a)| (*second, a.x, a.y));
    all.into_iter().map(|(_, a)| a).collect()
}

pub(super) fn monitor_of(hwnd: HWND) -> Option<Area> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then(|| rect_area(info.rcMonitor))
}

pub(super) fn front_monitor() -> Result<Area, String> {
    let front = win_native::foreground();
    let of_front = if front.is_invalid() { None } else { monitor_of(front) };
    of_front.or_else(|| monitors().first().copied()).ok_or_else(|| "Ekran bulunamadı.".to_string())
}

/// `area` ekranın tamamı değilse içinde bulunduğu ekran.
pub(super) fn monitor_around(area: Area) -> Result<Area, String> {
    let middle = (area.x + area.w / 2, area.y + area.h / 2);
    monitors().into_iter().find(|m| m.holds(middle)).map_or_else(front_monitor, Ok)
}

pub(super) fn grab(area: Area) -> Result<Frame, String> {
    let (bgra, x, y, w, h) = win_native::grab_screen(Some((area.x, area.y, area.w, area.h)))?;
    Ok(Frame { area: Area { x, y, w, h }, bgra })
}

/// Koordinatların okunacağı alan: bu sohbete en son gösterilen, yoksa öndeki ekran.
pub(super) fn view() -> Result<View, String> {
    seen(|s| s.area).map_or_else(front_monitor, Ok).map(view_of)
}

pub(super) fn view_of(area: Area) -> View {
    let whole = monitors().contains(&area);
    View { area, max: who().scale().corner(picture_size(area.w, area.h, !whole)) }
}

/// Modelin yazdığı koordinat ekranda neresi? Ölçek dışı ama resmin pikselleri içindeyse nasıl düzeleceğini söyler.
pub(super) fn place(x: f64, y: f64) -> Result<(i32, i32), String> {
    let (now, caller) = (view()?, who());
    if now.fits(x, y) {
        caller.in_scale();
        return now.to_screen(x, y);
    }
    let whole = monitors().contains(&now.area);
    let pixel = View { area: now.area, max: Scale::Pixel.corner(picture_size(now.area.w, now.area.h, !whole)) };
    if caller.scale() == Scale::Thousand && pixel.fits(x, y) {
        // 1000'i az aşan değer kenardan taşmadır, piksel yazıldığını göstermez.
        if x.max(y) > 1050.0 && caller.is_really_pixel() {
            return pixel.to_screen(x, y);
        }
        let (w, h) = pixel.max;
        return Err(format!("({x}, {y}) 0-1000 ölçeğinin dışında; koordinat piksel değildir, son görüntünün sağ altı (1000, 1000). Son resim {w}x{h} pikseldi: x'i {w}'e, y'yi {h}'ye bölüp 1000'le çarp."));
    }
    now.to_screen(x, y)
}

pub(super) fn scale_text(view: View) -> String {
    format!("Koordinatlar bu resme göre: sol üst (0, 0), sağ alt ({}, {}).", view.max.0, view.max.1)
}

pub(super) fn save_picture(home: &FileHome, frame: &Frame, whole: bool) -> Result<(std::path::PathBuf, u32, u32), String> {
    let (w, h) = (frame.area.w as u32, frame.area.h as u32);
    let rgb: Vec<u8> = frame.bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    let full = image::RgbImage::from_raw(w, h, rgb).ok_or("Görüntü boyu tutarsız.")?;
    let (pw, ph) = picture_size(frame.area.w, frame.area.h, !whole);
    let small = if (pw, ph) == (w, h) {
        full
    } else if pw < w && ph < h {
        image::imageops::thumbnail(&full, pw, ph)
    } else {
        image::imageops::resize(&full, pw, ph, image::imageops::FilterType::Triangle)
    };
    let seq = MCP_IMAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = resolve_safe_mcp_output_path(home, None, format!("ekran_{}_{seq}.png", minus_core::now_ms()))?;
    write_png(&path, &small)?;
    Ok((path, pw, ph))
}

pub(super) fn write_png(path: &std::path::Path, img: &image::RgbImage) -> Result<(), String> {
    use image::{codecs::png::{CompressionType, FilterType, PngEncoder}, ImageEncoder};
    let file = std::io::BufWriter::new(fs::File::create(path).map_err(|e| format!("Görüntü dosyası açılamadı: {e}"))?);
    PngEncoder::new_with_quality(file, CompressionType::Fast, FilterType::Adaptive)
        .write_image(img, img.width(), img.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("Görüntü yazılamadı: {e}"))
}

/// Görüntüyü modele gösterilecek bağlantıyla döner ve koordinatların artık ona göre okunacağını kaydeder.
pub(super) fn show(home: &FileHome, frame: Frame, whole: bool) -> Result<String, String> {
    let (path, _, _) = save_picture(home, &frame, whole)?;
    let scale = scale_text(view_of(frame.area));
    set_seen(Seen { area: frame.area, frame: Some(frame), at: Instant::now(), refused: false });
    Ok(format!("{scale}\n![{SCREEN_IMAGE_LABEL}]({})", path.display()))
}

pub(super) fn show_monitor(home: &FileHome, frame: Option<Frame>) -> Result<String, String> {
    let frame = match frame {
        Some(f) => f,
        None => grab(monitor_around(view()?.area)?)?,
    };
    show(home, frame, true)
}

pub(super) fn capture(home: &FileHome, args: &Value) -> Result<String, String> {
    let all = monitors();
    let src = args.get("region").filter(|v| v.is_object()).unwrap_or(args);
    let size = number(src.get("width").or_else(|| src.get("w"))).zip(number(src.get("height").or_else(|| src.get("h"))));
    let (area, whole, what) = if let Some(((x, y), (w, h))) = point_arg(src, "x", "y").zip(size).filter(|(_, (w, h))| *w > 0.0 && *h > 0.0) {
        let (left, top) = place(x, y)?;
        let now = view()?;
        let (right, bottom) = now.to_screen((x + w).min(now.max.0), (y + h).min(now.max.1))?;
        (Area { x: left, y: top, w: (right - left).max(16), h: (bottom - top).max(16) }, false, "Yakın görüntü; sonraki koordinatlar bu resme göredir".to_string())
    } else if let Some(n) = number(args.get("monitor")) {
        let area = *all.get((n as usize).wrapping_sub(1)).ok_or_else(|| format!("{n}. ekran yok; {} ekran var.", all.len()))?;
        (area, true, format!("{n}. ekran"))
    } else if let Some(win) = find_window(args)? {
        focus(&win)?;
        std::thread::sleep(Duration::from_millis(150));
        (monitor_of(win.hwnd).map_or_else(front_monitor, Ok)?, true, format!("\"{}\" öne getirildi, bulunduğu ekran", win.title))
    } else {
        (front_monitor()?, true, "Ekran".to_string())
    };
    let blind = whole && crate::server::chat::tool_runner::sees_no_images(&who().model);
    let frame = grab(area)?;
    let mut saved = String::new();
    if let Some(path) = text_arg(args, &["output_path", "save_path", "path"]) {
        // Kişi dosyayı istediyse tam boy kaydedilir; modele yine küçük resim gider.
        let path = resolve_safe_mcp_output_path(home, Some(path), "ekran.png".into())?;
        win_native::encode_bgra_to_png_wic(&path, frame.area.w as u32, frame.area.h as u32, &frame.bgra)?;
        saved = format!(" Tam boy kopya: {}.", path.display());
    }
    let size = format!("{}x{}", frame.area.w, frame.area.h);
    let more = if whole && all.len() > 1 { format!(" {} ekran var, ötekiler için monitor: 1-{}.", all.len(), all.len()) } else { String::new() };
    let picture = show(home, frame, whole)?;
    // Resim kişiye görünür; onu göremeyen model ekranın yazılı hâlini de alır.
    let list = if blind { format!("\n\n{}", show_result(home, None).unwrap_or_default()) } else { String::new() };
    Ok(format!("{what} ({size} piksel).{more}{saved}\n\n{picture}{list}"))
}

/// Minus'un kendi penceresinin görünen parçaları (öndeyse hiçbiri). Sohbet yazı akıtırken sürekli değişir; bu, yapılan
/// işlemin sonucu sayılmaz. İşlemin yapıldığı pencere (`touched`) Minus'unki olsa da hedeftir, dışarıda bırakılmaz.
pub(super) fn our_visible_parts(touched: Option<(i32, i32)>) -> Vec<Area> {
    let target = touched.and_then(root_window_at).map(|w| w.hwnd);
    let front = win_native::foreground();
    let mut covers: Vec<Area> = Vec::new();
    let mut out = Vec::new();
    for w in win_native::list_visible_windows() {
        let mut r = RECT::default();
        if unsafe { IsIconic(w.hwnd) }.as_bool() || is_cloaked(w.hwnd) || unsafe { GetWindowRect(w.hwnd, &mut r) }.is_err() {
            continue;
        }
        let area = rect_area(r);
        if is_ours(&w) && w.hwnd != front && Some(w.hwnd) != target {
            let parts = covers.iter().fold(vec![area], |parts, c| parts.into_iter().flat_map(|p| p.minus(*c)).collect());
            out.extend(parts);
        }
        // Tıklamayı geçiren saydam katmanlar (oyun çubuğu, ekran kaydı) altındakini kapatmaz.
        if unsafe { GetWindowLongW(w.hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 == 0 {
            covers.push(area);
        }
    }
    out
}

/// İşlemden sonra ekranın önce değişmesini, sonra durulmasını bekler. Hiç değişmezse ikinci değer `None` olur.
pub(super) fn settle(mut before: Frame, acted: Instant, point: Option<(i32, i32)>, first: Duration, most: Duration) -> Result<(Frame, Option<(Area, Duration)>), String> {
    let ours = our_visible_parts(point);
    let mut last: Option<Frame> = None;
    let mut last_move = Instant::now();
    let mut began: Option<Duration> = None;
    loop {
        let now = grab(before.area)?;
        for area in &ours {
            before.take_from(&now, *area);
            if let Some(last) = &mut last {
                last.take_from(&now, *area);
            }
        }
        if last.as_ref().is_none_or(|l| l.bgra != now.bgra) {
            last_move = Instant::now();
        }
        let change = changed_area(&before, &now).filter(|a| !a.is_caret());
        if change.is_some() && began.is_none() {
            began = Some(acted.elapsed());
        }
        match (change, began) {
            (Some(area), Some(at)) => {
                // Yalnız düğmenin kendisi oynadıysa asıl sonuç (açılan pencere, yeni sayfa) henüz gelmemiş olabilir.
                let only_target = point.is_some_and(|p| area.holds(p)) && area.pixels() * 50 < before.area.pixels();
                let wait = if only_target { Duration::from_millis(350) } else { Duration::ZERO };
                if (last_move.elapsed() >= QUIET && acted.elapsed() >= wait) || acted.elapsed() >= at + most {
                    return Ok((now, Some((area, at))));
                }
            }
            _ if acted.elapsed() >= first => return Ok((now, None)),
            _ => {}
        }
        last = Some(now);
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub(super) fn change_text(change: Option<(Area, Duration)>, screen: View, waited: Duration) -> String {
    match change {
        Some((a, after)) => {
            let ((l, t), (r, b)) = (screen.to_grid(a.x, a.y), screen.to_grid(a.x + a.w - 1, a.y + a.h - 1));
            format!("Ekran {} ms sonra değişti, değişen yer ({l}, {t})-({r}, {b}).", after.as_millis())
        }
        None => format!("Ekranda {:.1} sn içinde hiçbir şey değişmedi: işlem boşa gitmiş ya da program yavaş olabilir. Aynısını hemen yineleme; önce wait_for_change ile bekle.", waited.as_secs_f32()),
    }
}
