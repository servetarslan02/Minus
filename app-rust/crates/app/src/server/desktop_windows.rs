//! `desktop_native.rs` içindeki araçların Windows çağrıları.
use super::*;
use crate::server::agent_mcp_bridge::{FileHome, open_explorer_window_windows, parse_key_combo_vks, resolve_safe_mcp_output_path, win_native::{self, WinInfo}, MCP_IMAGE_SEQ};
use std::time::Instant;
use windows::core::{w, BOOL, HSTRING};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, ShellExecuteW, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Modele en son gösterilen alan ve (resim gösterildiyse) o andaki ekran.
struct Seen {
    area: Area,
    frame: Option<Frame>,
    at: Instant,
    /// Hedefi değişmiş bir tık bir kez durdurulur; sürekli oynayan bir ekranda iş kilitlenmez.
    refused: bool,
}

/// Her sohbetin son gördüğü; biri yakın görüntü alınca ötekinin koordinatları kaymaz. Bir ekran ~8 MB tutar, en yeni birkaçı kalır.
static SEEN: Mutex<Vec<(String, Seen)>> = Mutex::new(Vec::new());
const CHATS_KEPT: usize = 4;
/// `TURN` elindeyken işi yapan sohbet ve model.
static WHO: Mutex<Option<Caller>> = Mutex::new(None);
/// Fare ve klavye tektir; iki sohbet aynı anda kullanamaz.
static TURN: Mutex<()> = Mutex::new(());

fn who() -> Caller {
    WHO.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn seen<T>(read: impl FnOnce(&mut Seen) -> T) -> Option<T> {
    let chat = who().chat;
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|(c, _)| *c == chat).map(|(_, s)| read(s))
}

fn set_seen(new: Seen) {
    let chat = who().chat;
    let mut all = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(c, _)| *c != chat);
    all.push((chat, new));
    let extra = all.len().saturating_sub(CHATS_KEPT);
    all.drain(..extra);
}

const FIRST_CHANGE: Duration = Duration::from_millis(1000);
const QUIET: Duration = Duration::from_millis(70);
const SETTLE_MAX: Duration = Duration::from_millis(800);

/// Bir adımın yaptığı iş.
struct Done {
    text: String,
    /// Farenin dokunduğu yer; değişiklik yalnız burada kaldıysa asıl sonuç biraz daha beklenir.
    point: Option<(i32, i32)>,
    /// Ekranı değiştirir: sonucu durulmuş görüntüyle verilir.
    acts: bool,
    /// İşlemden önceki ekran. Yoksa değişiklik beklenmez, yalnızca son görüntü verilir.
    before: Option<Frame>,
}

impl Done {
    fn told(text: String) -> Self {
        Self { text, point: None, acts: false, before: None }
    }
}

enum Fail {
    /// Modele yazılacak hata.
    Say(String),
    /// Hedef görüntüden sonra değişmiş: işlem yapılmadı, yeni görüntü verilir.
    Moved,
    /// Bu aracı yerel taraf yapamaz.
    Unknown,
}

impl From<String> for Fail {
    fn from(text: String) -> Self {
        Self::Say(text)
    }
}

type Step = Result<Done, Fail>;

pub(in crate::server) fn run(home: &FileHome, caller: &Caller, tool: &str, args: &Value, has_terminator: bool) -> Option<String> {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    *WHO.lock().unwrap_or_else(|e| e.into_inner()) = Some(caller.clone());
    crate::window::show_pc_use(&caller.chat);
    // Ölçekli ekranda (%125, %150) bütün koordinatlar gerçek piksel olsun.
    let old_dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let out = answer(home, tool, args, has_terminator);
    if !old_dpi.0.is_null() {
        unsafe { SetThreadDpiAwarenessContext(old_dpi) };
    }
    out
}

/// Komut bir pencere açtıysa o da bilgisayar kullanımıdır: öne gelen yeni pencere Minus'u kapatınca canlı panel görünür.
pub(in crate::server) fn watch_opened(sid: &str) -> impl FnOnce() + use<> {
    let known: Vec<isize> = win_native::list_visible_windows().iter().map(|w| w.hwnd.0 as isize).collect();
    let sid = sid.to_string();
    move || {
        std::thread::spawn(move || {
            for _ in 0..12 {
                let front = win_native::foreground();
                let opened = win_native::list_visible_windows().into_iter().any(|w| w.hwnd == front && !is_ours(&w) && !w.title.is_empty());
                if opened && !known.contains(&(front.0 as isize)) {
                    crate::window::show_pc_use(&sid);
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
    }
}

fn answer(home: &FileHome, tool: &str, args: &Value, has_terminator: bool) -> Option<String> {
    if tool == "capture_screenshot" {
        return Some(capture(home, args).unwrap_or_else(|e| format!("Hata: {e}")));
    }
    if tool == "execute_sequence" {
        return Some(sequence(home, args));
    }
    let started = Instant::now();
    let since = seen(|s| s.at.elapsed());
    match perform(tool, args, true) {
        Ok(done) if !done.acts => Some(done.text),
        Ok(done) => Some(finish(home, done, started, since)),
        Err(Fail::Unknown) => (!has_terminator).then(|| format!("Hata: '{tool}' masaüstü aracı yok. Kullanılabilenler: capture_screenshot, get_window_tree, get_applications_and_windows_list, open_application, activate_element, click_element, type_into_element, set_value, press_key_global, scroll_element, mouse_drag, wait_for_element, wait_for_change, set_coordinate_scale, execute_sequence.")),
        Err(Fail::Moved) => Some(match show_result(home, None) {
            Ok(picture) => format!("Tıklanmadı: bu yer, sana gösterilen görüntüden sonra değişmiş. Yeni görüntüye göre karar ver.\n\n{picture}"),
            Err(e) => format!("Hata: hedef değişmiş, tıklanmadı; yeni görüntü alınamadı: {e}"),
        }),
        Err(Fail::Say(e)) => Some(format!("Hata: {e}")),
    }
}

fn cancelled(args: &Value) -> bool {
    args.get("_task_id").and_then(Value::as_str).is_some_and(|id| crate::v4::system::global_tool_tasks().is_cancelled(id))
}

fn perform(tool: &str, args: &Value, check_target: bool) -> Step {
    match tool {
        "click_element" | "invoke_element" | "double_click" | "right_click" => click(tool, args, check_target),
        "type_into_element" | "set_value" => type_text(tool, args, check_target),
        "press_key" | "press_key_global" => press_key(args),
        "scroll_element" => scroll(args),
        "mouse_drag" => drag(args, check_target),
        "activate_element" => activate(args),
        "open_application" => open_app(args),
        "get_applications_and_windows_list" => Ok(Done::told(list_windows())),
        "get_window_tree" => tree(args).map(Done::told).map_err(Fail::Say),
        "wait_for_element" | "validate_element" => wait_for_element(tool, args),
        "set_coordinate_scale" => {
            let scale = text_arg(args, &["scale"]).and_then(Scale::parse).ok_or_else(|| "scale 'pixel' ya da '0-1000' olmalı.".to_string())?;
            Ok(Done::told(who().set_scale(scale)?))
        }
        "wait_for_change" | "delay" => wait_for_change(tool, args),
        _ => Err(Fail::Unknown),
    }
}

// ---- Görüntü ----

fn rect_area(r: RECT) -> Area {
    Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

/// Bütün ekranlar; ilk sıradaki ana ekrandır.
fn monitors() -> Vec<Area> {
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

fn monitor_of(hwnd: HWND) -> Option<Area> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then(|| rect_area(info.rcMonitor))
}

fn front_monitor() -> Result<Area, String> {
    let front = win_native::foreground();
    let of_front = if front.is_invalid() { None } else { monitor_of(front) };
    of_front.or_else(|| monitors().first().copied()).ok_or_else(|| "Ekran bulunamadı.".to_string())
}

/// `area` ekranın tamamı değilse içinde bulunduğu ekran.
fn monitor_around(area: Area) -> Result<Area, String> {
    let middle = (area.x + area.w / 2, area.y + area.h / 2);
    monitors().into_iter().find(|m| m.holds(middle)).map_or_else(front_monitor, Ok)
}

fn grab(area: Area) -> Result<Frame, String> {
    let (bgra, x, y, w, h) = win_native::grab_screen(Some((area.x, area.y, area.w, area.h)))?;
    Ok(Frame { area: Area { x, y, w, h }, bgra })
}

/// Koordinatların okunacağı alan: bu sohbete en son gösterilen, yoksa öndeki ekran.
fn view() -> Result<View, String> {
    seen(|s| s.area).map_or_else(front_monitor, Ok).map(view_of)
}

fn view_of(area: Area) -> View {
    let whole = monitors().contains(&area);
    View { area, max: who().scale().corner(picture_size(area.w, area.h, !whole)) }
}

/// Modelin yazdığı koordinat ekranda neresi? Ölçek dışı ama resmin pikselleri içindeyse nasıl düzeleceğini söyler.
fn place(x: f64, y: f64) -> Result<(i32, i32), String> {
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

fn scale_text(view: View) -> String {
    format!("Koordinatlar bu resme göre: sol üst (0, 0), sağ alt ({}, {}).", view.max.0, view.max.1)
}

fn save_picture(home: &FileHome, frame: &Frame, whole: bool) -> Result<(std::path::PathBuf, u32, u32), String> {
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

fn write_png(path: &std::path::Path, img: &image::RgbImage) -> Result<(), String> {
    use image::{codecs::png::{CompressionType, FilterType, PngEncoder}, ImageEncoder};
    let file = std::io::BufWriter::new(fs::File::create(path).map_err(|e| format!("Görüntü dosyası açılamadı: {e}"))?);
    PngEncoder::new_with_quality(file, CompressionType::Fast, FilterType::Adaptive)
        .write_image(img, img.width(), img.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("Görüntü yazılamadı: {e}"))
}

/// Görüntüyü modele gösterilecek bağlantıyla döner ve koordinatların artık ona göre okunacağını kaydeder.
fn show(home: &FileHome, frame: Frame, whole: bool) -> Result<String, String> {
    let (path, _, _) = save_picture(home, &frame, whole)?;
    let scale = scale_text(view_of(frame.area));
    set_seen(Seen { area: frame.area, frame: Some(frame), at: Instant::now(), refused: false });
    Ok(format!("{scale}\n![{SCREEN_IMAGE_LABEL}]({})", path.display()))
}

fn show_monitor(home: &FileHome, frame: Option<Frame>) -> Result<String, String> {
    let frame = match frame {
        Some(f) => f,
        None => grab(monitor_around(view()?.area)?)?,
    };
    show(home, frame, true)
}

fn capture(home: &FileHome, args: &Value) -> Result<String, String> {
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
fn our_visible_parts(touched: Option<(i32, i32)>) -> Vec<Area> {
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
fn settle(mut before: Frame, acted: Instant, point: Option<(i32, i32)>, first: Duration, most: Duration) -> Result<(Frame, Option<(Area, Duration)>), String> {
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

fn change_text(change: Option<(Area, Duration)>, screen: View, waited: Duration) -> String {
    match change {
        Some((a, after)) => {
            let ((l, t), (r, b)) = (screen.to_grid(a.x, a.y), screen.to_grid(a.x + a.w - 1, a.y + a.h - 1));
            format!("Ekran {} ms sonra değişti, değişen yer ({l}, {t})-({r}, {b}).", after.as_millis())
        }
        None => format!("Ekranda {:.1} sn içinde hiçbir şey değişmedi: işlem boşa gitmiş ya da program yavaş olabilir. Aynısını hemen yineleme; önce wait_for_change ile bekle.", waited.as_secs_f32()),
    }
}

fn finish(home: &FileHome, done: Done, started: Instant, since: Option<Duration>) -> String {
    let result = (|| -> Result<String, String> {
        let Some(before) = done.before else { return Ok(format!("\n\n{}", show_result(home, Some(grab(front_monitor()?)?))?)) };
        let screen = before.area;
        let (now, change) = settle(before, started, done.point, FIRST_CHANGE, SETTLE_MAX)?;
        let text = match new_front_title() {
            Some(title) if change.is_none() => format!("Pencerenin adı değişti: \"{title}\"."),
            _ => change_text(change, view_of(screen), started.elapsed()),
        };
        // İşlem başka ekranda pencere açtıysa onu göster.
        let now = if change.is_none() && front_monitor()? != screen { None } else { Some(now) };
        Ok(format!("{text}\n\n{}", show_result(home, now)?))
    })();
    let ago = since.filter(|d| d.as_secs() >= 3).map(|d| format!(" (önceki görüntüden {} sn sonra)", d.as_secs())).unwrap_or_default();
    match result {
        Ok(rest) => format!("{}{ago}. {rest}", done.text),
        Err(e) => format!("{}{ago}. Yeni görüntü alınamadı: {e}", done.text),
    }
}

/// Adımları tek turda sırayla yapar; ilk hatada durur ve hangi adımda kaldığını söyler.
fn sequence(home: &FileHome, args: &Value) -> String {
    let steps = ["steps", "items", "actions"].iter().find_map(|k| args.get(*k)?.as_array()).cloned().unwrap_or_default();
    if steps.is_empty() {
        return "Hata: execute_sequence için steps: [{tool, args}] gerekli.".to_string();
    }
    let mut lines = Vec::new();
    let mut failed = None;
    for (i, step) in steps.iter().take(30).enumerate() {
        if cancelled(args) {
            failed = Some(format!("{}. adımdan önce durduruldu.", i + 1));
            break;
        }
        let tool = text_arg(step, &["tool", "tool_name", "name"]).unwrap_or("");
        let step_args = step.get("args").or_else(|| step.get("arguments")).unwrap_or(step);
        let started = Instant::now();
        // İlk adımdan sonra ekranı biz değiştirdik; hedefin görüntüdekinden farklı olması beklenir.
        match perform(tool, step_args, i == 0) {
            Ok(done) => {
                lines.push(format!("{}. {}", i + 1, done.text));
                if done.acts
                    && i + 1 < steps.len()
                    && let Some(before) = done.before
                {
                    let _ = settle(before, started, done.point, Duration::from_millis(400), Duration::from_millis(250));
                }
            }
            Err(e) => {
                failed = Some(match e {
                    Fail::Say(e) => format!("{}. adım ({tool}) yapılamadı: {e}", i + 1),
                    Fail::Moved => format!("{}. adım ({tool}) yapılmadı: hedef, görüntüden sonra değişmiş.", i + 1),
                    Fail::Unknown => format!("{}. adım: '{tool}' sırada kullanılamaz.", i + 1),
                });
                break;
            }
        }
    }
    std::thread::sleep(Duration::from_millis(150));
    let picture = show_result(home, None).unwrap_or_else(|e| format!("Ekranın son hâli alınamadı: {e}"));
    let done = lines.join("\n");
    match failed {
        Some(e) => format!("Hata: {e}\nYapılan adımlar:\n{done}\n\n{picture}"),
        None => format!("{} adım yapıldı:\n{done}\n\n{picture}", lines.len()),
    }
}

// ---- Pencere ----

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4) };
    cloaked != 0
}

/// Kişinin gördüğü pencereler, önden arkaya.
fn windows_shown() -> Vec<WinInfo> {
    let mut all = win_native::list_visible_windows();
    all.retain(|w| (!w.title.is_empty() || w.class_name == "Shell_TrayWnd") && w.class_name != "Progman" && !is_cloaked(w.hwnd));
    all
}

fn is_ours(win: &WinInfo) -> bool {
    win.pid == std::process::id()
}

/// Görülen pencere başlıkları. Belge değişince ya da kaydedilince program başlığını değiştirir ("Adsız" -> "hesap.txt");
/// model eski adı söylese de aynı pencere bulunur.
static TITLES: Mutex<Vec<(String, isize)>> = Mutex::new(Vec::new());
const TITLES_KEPT: usize = 60;

fn remember_titles(shown: &[WinInfo]) {
    let mut all = TITLES.lock().unwrap_or_else(|e| e.into_inner());
    for w in shown.iter().filter(|w| !w.title.is_empty()) {
        let seen = (minus_core::fold_tr_lower(&w.title), w.hwnd.0 as isize);
        all.retain(|old| *old != seen);
        all.push(seen);
    }
    let extra = all.len().saturating_sub(TITLES_KEPT);
    all.drain(..extra);
}

/// Öndeki pencerenin adı son görüldüğünden beri değiştiyse yenisi. Kaydetme gibi işler ekranda yalnız bunu değiştirir.
fn new_front_title() -> Option<String> {
    let front = win_native::foreground();
    let old = TITLES.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|(_, h)| *h == front.0 as isize)?.0.clone();
    windows_shown().into_iter().find(|w| w.hwnd == front).map(|w| w.title).filter(|now| minus_core::fold_tr_lower(now) != old && !now.is_empty())
}

/// Bu adı daha önce taşımış ve hâlâ açık olan pencere.
fn renamed_window(asked: &str) -> Option<WinInfo> {
    let old = TITLES.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|(t, _)| t == asked).map(|(_, h)| *h)?;
    windows_shown().into_iter().find(|w| w.hwnd.0 as isize == old)
}

/// `title`, `process` ya da `Window|...` seçicisiyle anılan pencere. Hiçbiri verilmemişse `None`.
fn find_window(args: &Value) -> Result<Option<WinInfo>, String> {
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

fn list_windows() -> String {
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
fn focus(win: &WinInfo) -> Result<(), String> {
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

fn activate(args: &Value) -> Step {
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
fn aim(args: &Value, keyboard: bool) -> Result<(), String> {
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

fn integrity(process: windows::Win32::Foundation::HANDLE) -> Option<u32> {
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
fn refuse_if_higher(pid: u32) -> Result<(), String> {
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

fn target_window(args: &Value) -> Result<WinInfo, String> {
    if let Some(win) = find_window(args)? {
        return Ok(win);
    }
    let front = win_native::foreground();
    let all = windows_shown();
    let usable = |w: &&WinInfo| !is_ours(w) && w.class_name != "Shell_TrayWnd" && !unsafe { IsIconic(w.hwnd) }.as_bool();
    all.iter().filter(usable).find(|w| w.hwnd == front).or_else(|| all.iter().find(usable)).cloned().ok_or_else(|| "Açık pencere yok.".to_string())
}

/// Koordinatlar bu pencerenin ekranına göre verilir; model artık onları kullanır.
fn look_at(win: &WinInfo) -> Result<View, String> {
    let screen = monitor_of(win.hwnd).map_or_else(front_monitor, Ok)?;
    // Ağaç, resimden sonraki hâli anlatır: eski resimle karşılaştırılmaz.
    set_seen(Seen { area: screen, frame: None, at: Instant::now(), refused: false });
    Ok(view_of(screen))
}

fn tree(args: &Value) -> Result<String, String> {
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
fn show_result(home: &FileHome, frame: Option<Frame>) -> Result<String, String> {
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
fn front_text() -> String {
    let front = win_native::foreground();
    windows_shown().into_iter().find(|w| w.hwnd == front && !w.title.is_empty()).map(|w| format!("Öndeki pencere: \"{}\".\n", w.title)).unwrap_or_default()
}

fn find_element(args: &Value, want: &Selector) -> Result<(WinInfo, Element, View), String> {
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

fn wanted(args: &Value) -> Option<Selector> {
    let raw = text_arg(args, &["selector", "element"])?;
    let sel = parse_selector(raw);
    let window = sel.role.as_deref().is_some_and(|r| matches!(minus_core::fold_tr_lower(r).as_str(), "window" | "pane"));
    (!window).then_some(sel)
}

/// İstenen bekleme süresi, ms. Modeller süreyi türlü adlarla ve çoğu kez saniye olarak yazar; tanınmayan ad boşuna beklemektir.
fn wait_ms(args: &Value) -> Option<f64> {
    let exact = ["timeout_ms", "delay_ms", "duration_ms", "time_ms", "ms"].iter().find_map(|k| number(args.get(*k)));
    exact.or_else(|| ["time", "seconds", "duration", "timeout", "delay"].iter().find_map(|k| number(args.get(*k))).map(|n| if n <= 30.0 { n * 1000.0 } else { n }))
}

fn wait_for_element(tool: &str, args: &Value) -> Step {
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

fn wait_for_change(tool: &str, args: &Value) -> Step {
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

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == inputs.len() { Ok(()) } else { Err(format!("Windows girdinin {sent}/{} parçasını kabul etti; ekran kilitli ya da yönetici onayı açık olabilir.", inputs.len())) }
}

fn move_to(p: (i32, i32)) -> Result<(), String> {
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

fn root_window_at(p: (i32, i32)) -> Option<WinInfo> {
    let hwnd = unsafe { GetAncestor(WindowFromPoint(POINT { x: p.0, y: p.1 }), GA_ROOT) };
    win_native::list_visible_windows().into_iter().find(|w| w.hwnd == hwnd)
}

/// Gidilen nokta, hedefin adı ve alınan görüntü.
type Approach = ((i32, i32), String, Option<Frame>);

/// Hedef noktayı bulur, fareyi oraya götürür, model oraya bakalı beri yer değişmişse durur.
fn approach(args: &Value, check_target: bool) -> Result<Approach, Fail> {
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
static LAST_CLICK: Mutex<Option<((i32, i32), Instant)>> = Mutex::new(None);

fn just_clicked(p: (i32, i32)) -> bool {
    LAST_CLICK.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|(at, when)| (at.0 - p.0).abs() <= 4 && (at.1 - p.1).abs() <= 4 && when.elapsed() < Duration::from_secs(2))
}

fn click_here(button: &str, times: u32) -> Result<(), String> {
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

fn front_is_files(front: HWND) -> bool {
    windows_shown().into_iter().find(|w| w.hwnd == front).and_then(|w| win_native::process_name(w.pid)).is_some_and(|p| p.eq_ignore_ascii_case("explorer.exe"))
}

fn click(tool: &str, args: &Value, check_target: bool) -> Step {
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
    *LAST_CLICK.lock().unwrap_or_else(|e| e.into_inner()) = (button == "left" && times == 1).then(|| (point, Instant::now()));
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

fn scroll(args: &Value) -> Step {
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

fn drag(args: &Value, check_target: bool) -> Step {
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

fn key(vk: u16, unicode: u16, up: bool) -> INPUT {
    let mut flags = if unicode != 0 { KEYEVENTF_UNICODE } else { KEYBD_EVENT_FLAGS(0) };
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: unicode, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// Bundan uzun yazı panodan yapıştırılır.
const TYPED_AT_MOST: usize = 12;

/// Kısa yazıyı harf harf yazar. Program bir harfi okumadan yenisi gelirse eskisi kaybolur ("deneme" yerine "eeeeee");
/// yeni Not Defteri'nde hatasız en kısa ara ölçülerek bulundu.
fn send_char(c: char) -> Result<(), String> {
    const PAUSE: Duration = Duration::from_millis(16);
    match c {
        '\n' => win_native::send_vks(&[0x0D])?,
        '\t' => win_native::send_vks(&[0x09])?,
        c => send(&c.encode_utf16(&mut [0; 2]).iter().flat_map(|u| [key(0, *u, false), key(0, *u, true)]).collect::<Vec<_>>())?,
    }
    std::thread::sleep(PAUSE);
    Ok(())
}

fn type_text(tool: &str, args: &Value, check_target: bool) -> Step {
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

fn press_key(args: &Value) -> Step {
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
    *LAST_CLICK.lock().unwrap_or_else(|e| e.into_inner()) = None;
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

fn take_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let raw = item.GetDisplayName(kind).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        text
    }
}

/// Başlat menüsündeki bütün programlar (klasik ve Mağaza): görünen ad ve açma kimliği.
fn installed_apps() -> Vec<(String, String)> {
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

fn find_app(names: &[String]) -> Result<(String, String), String> {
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

fn open_app(args: &Value) -> Step {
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

#[cfg(test)]
#[path = "desktop_windows_tests.rs"]
mod tests;
