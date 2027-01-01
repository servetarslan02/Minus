//! `desktop_native.rs` içindeki araçların Windows çağrıları.
use super::*;
use crate::server::agent_mcp_bridge::{open_explorer_window_windows, parse_key_combo_vks, resolve_safe_mcp_output_path, win_native::{self, WinInfo}, MCP_IMAGE_SEQ};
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

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
/// Fare ve klavye tektir; iki sohbet aynı anda kullanamaz.
static TURN: Mutex<()> = Mutex::new(());

const FIRST_CHANGE: Duration = Duration::from_millis(1000);
const QUIET: Duration = Duration::from_millis(70);
const SETTLE_MAX: Duration = Duration::from_millis(800);

/// Bir adımın yaptığı iş.
struct Done {
    text: String,
    /// Tıklanan yer; değişiklik yalnız burada kaldıysa asıl sonuç biraz daha beklenir.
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

pub(in crate::server) fn run(root: &std::path::Path, tool: &str, args: &Value, has_terminator: bool) -> Option<String> {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    // Ölçekli ekranda (%125, %150) bütün koordinatlar gerçek piksel olsun.
    let old_dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let out = answer(root, tool, args, has_terminator);
    if !old_dpi.0.is_null() {
        unsafe { SetThreadDpiAwarenessContext(old_dpi) };
    }
    out
}

fn answer(root: &std::path::Path, tool: &str, args: &Value, has_terminator: bool) -> Option<String> {
    if tool == "capture_screenshot" {
        return Some(capture(root, args).unwrap_or_else(|e| format!("Hata: {e}")));
    }
    if tool == "execute_sequence" {
        return Some(sequence(root, args));
    }
    let started = Instant::now();
    let since = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.at.elapsed());
    match perform(tool, args, true) {
        Ok(done) if !done.acts => Some(done.text),
        Ok(done) => Some(finish(root, done, started, since)),
        Err(Fail::Unknown) => (!has_terminator).then(|| format!("Hata: '{tool}' masaüstü aracı yok. Kullanılabilenler: capture_screenshot, get_window_tree, get_applications_and_windows_list, open_application, activate_element, click_element, type_into_element, set_value, press_key_global, scroll_element, mouse_drag, wait_for_element, wait_for_change, execute_sequence.")),
        Err(Fail::Moved) => Some(match show_monitor(root, None) {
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

fn view() -> Result<Area, String> {
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.area);
    seen.map_or_else(front_monitor, Ok)
}

fn save_picture(root: &std::path::Path, frame: &Frame, whole: bool) -> Result<(std::path::PathBuf, u32, u32), String> {
    let (w, h) = (frame.area.w as u32, frame.area.h as u32);
    let rgb: Vec<u8> = frame.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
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
    let path = resolve_safe_mcp_output_path(root, None, format!("ekran_{}_{seq}.png", minus_core::now_ms()))?;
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
fn show(root: &std::path::Path, frame: Frame, whole: bool) -> Result<String, String> {
    let (path, _, _) = save_picture(root, &frame, whole)?;
    *SEEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Seen { area: frame.area, frame: Some(frame), at: Instant::now(), refused: false });
    Ok(format!("![{SCREEN_IMAGE_LABEL}]({})", path.display()))
}

fn show_monitor(root: &std::path::Path, frame: Option<Frame>) -> Result<String, String> {
    let frame = match frame {
        Some(f) => f,
        None => grab(monitor_around(view()?)?)?,
    };
    show(root, frame, true)
}

fn capture(root: &std::path::Path, args: &Value) -> Result<String, String> {
    let all = monitors();
    let src = args.get("region").filter(|v| v.is_object()).unwrap_or(args);
    let size = number(src.get("width").or_else(|| src.get("w"))).zip(number(src.get("height").or_else(|| src.get("h"))));
    let (area, whole, what) = if let Some(((x, y), (w, h))) = point_arg(src, "x", "y").zip(size).filter(|(_, (w, h))| *w > 0.0 && *h > 0.0) {
        let now = view()?;
        let (left, top) = now.to_screen(x, y)?;
        let (right, bottom) = now.to_screen((x + w).min(1000.0), (y + h).min(1000.0))?;
        (Area { x: left, y: top, w: (right - left).max(16), h: (bottom - top).max(16) }, false, "Yakın görüntü; sonraki koordinatlar bu resme göredir (0-1000)".to_string())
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
    let frame = grab(area)?;
    let mut saved = String::new();
    if let Some(path) = text_arg(args, &["output_path", "save_path", "path"]) {
        // Kişi dosyayı istediyse tam boy kaydedilir; modele yine küçük resim gider.
        let path = resolve_safe_mcp_output_path(root, Some(path), "ekran.png".into())?;
        win_native::encode_bgra_to_png_wic(&path, frame.area.w as u32, frame.area.h as u32, &frame.bgra)?;
        saved = format!(" Tam boy kopya: {}.", path.display());
    }
    let size = format!("{}x{}", frame.area.w, frame.area.h);
    let more = if whole && all.len() > 1 { format!(" {} ekran var, ötekiler için monitor: 1-{}.", all.len(), all.len()) } else { String::new() };
    Ok(format!("{what} ({size} piksel).{more}{saved}\n\n{}", show(root, frame, whole)?))
}

/// Minus'un kendi penceresinin görünen parçaları (öndeyse hiçbiri). Sohbet yazı akıtırken sürekli değişir; bu, yapılan
/// işlemin sonucu sayılmaz.
fn our_visible_parts() -> Vec<Area> {
    let front = win_native::foreground();
    let mut covers: Vec<Area> = Vec::new();
    let mut out = Vec::new();
    for w in win_native::list_visible_windows() {
        let mut r = RECT::default();
        if unsafe { IsIconic(w.hwnd) }.as_bool() || is_cloaked(w.hwnd) || unsafe { GetWindowRect(w.hwnd, &mut r) }.is_err() {
            continue;
        }
        let area = rect_area(r);
        if is_ours(&w) && w.hwnd != front {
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
fn settle(mut before: Frame, acted: Instant, point: Option<(i32, i32)>, first: Duration) -> Result<(Frame, Option<(Area, Duration)>), String> {
    let ours = our_visible_parts();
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
                if (last_move.elapsed() >= QUIET && acted.elapsed() >= wait) || acted.elapsed() >= at + SETTLE_MAX {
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

fn change_text(change: Option<(Area, Duration)>, screen: Area, waited: Duration) -> String {
    match change {
        Some((a, after)) => {
            let ((l, t), (r, b)) = (screen.to_grid(a.x, a.y), screen.to_grid(a.x + a.w - 1, a.y + a.h - 1));
            format!("Ekran {} ms sonra değişti, değişen yer ({l}, {t})-({r}, {b}).", after.as_millis())
        }
        None => format!("Ekranda {:.1} sn içinde hiçbir şey değişmedi: işlem boşa gitmiş ya da program yavaş olabilir. Aynısını hemen yineleme; önce wait_for_change ile bekle.", waited.as_secs_f32()),
    }
}

fn finish(root: &std::path::Path, done: Done, started: Instant, since: Option<Duration>) -> String {
    let result = (|| -> Result<String, String> {
        let Some(before) = done.before else { return Ok(format!("\n\n{}", show_monitor(root, Some(grab(front_monitor()?)?))?)) };
        let screen = before.area;
        let (now, change) = settle(before, started, done.point, FIRST_CHANGE)?;
        let text = change_text(change, screen, started.elapsed());
        // İşlem başka ekranda pencere açtıysa onu göster.
        let now = if change.is_none() && front_monitor()? != screen { None } else { Some(now) };
        Ok(format!("{text}\n\n{}", show_monitor(root, now)?))
    })();
    let ago = since.filter(|d| d.as_secs() >= 3).map(|d| format!(" (önceki görüntüden {} sn sonra)", d.as_secs())).unwrap_or_default();
    match result {
        Ok(rest) => format!("{}{ago}. {rest}", done.text),
        Err(e) => format!("{}{ago}. Yeni görüntü alınamadı: {e}", done.text),
    }
}

/// Adımları tek turda sırayla yapar; ilk hatada durur ve hangi adımda kaldığını söyler.
fn sequence(root: &std::path::Path, args: &Value) -> String {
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
                    let _ = settle(before, started, done.point, Duration::from_millis(400));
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
    let picture = show_monitor(root, None).unwrap_or_else(|e| format!("Görüntü alınamadı: {e}"));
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

#[cfg(not(test))]
fn is_ours(win: &WinInfo) -> bool {
    win.pid == std::process::id()
}

/// Testte bütün pencereler bu süreçtendir; Minus'un yerini "Sohbet" tutar.
#[cfg(test)]
fn is_ours(win: &WinInfo) -> bool {
    win.title == "Sohbet"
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
    all.sort_by_key(|w| rank(w).unwrap_or(u8::MAX));
    let asked = title.as_deref().or(process.as_deref()).unwrap_or_default().to_string();
    match all.into_iter().next().filter(|w| rank(w).is_some()) {
        Some(w) => Ok(Some(w)),
        None => Err(format!("'{asked}' penceresi bulunamadı. Açık pencereler:\n{}", list_windows())),
    }
}

fn list_windows() -> String {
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

const OURS: &str = "orası Minus'un kendi penceresi; sohbeti ve ayarları yalnızca kişi kullanır. Başka bir pencere hedefliyorsan title ile belirtip activate_element ile öne getir, yoksa bu adımı kişiden iste.";

fn window_info(hwnd: HWND) -> Option<WinInfo> {
    win_native::list_visible_windows().into_iter().find(|w| w.hwnd == hwnd)
}

fn refuse_ours(win: Option<&WinInfo>) -> Result<(), String> {
    if win.is_some_and(is_ours) { Err(OURS.to_string()) } else { Ok(()) }
}

/// `leaf` öğesinden en üst pencereye kadar sınıf adları ve o yer komut çalıştırıyorsa adı.
fn command_place_at(leaf: HWND) -> Option<&'static str> {
    unsafe extern "system" fn combo(h: HWND, found: LPARAM) -> BOOL {
        unsafe {
            if class_of(h) == "ComboBox" {
                *(found.0 as *mut bool) = true;
            }
        }
        BOOL(1)
    }
    let root = unsafe { GetAncestor(leaf, GA_ROOT) };
    let mut inside = Vec::new();
    let mut at = leaf;
    for _ in 0..32 {
        inside.push(class_of(at));
        if at == root || at.is_invalid() {
            break;
        }
        at = unsafe { GetAncestor(at, GA_PARENT) };
    }
    let mut pid = 0;
    let mut has_combo = false;
    unsafe {
        GetWindowThreadProcessId(root, Some(&mut pid));
        let _ = EnumChildWindows(Some(root), Some(combo), LPARAM(&mut has_combo as *mut bool as isize));
    }
    command_place(&win_native::process_name(pid).unwrap_or_default(), &class_of(root), &inside, has_combo)
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn place_error(place: &str) -> String {
    format!("burası {place}; yazılan şey denetimden geçmeden komut olarak çalışırdı. Komut için powershell aracını, program ya da klasör açmak için open_application kullan.")
}

/// Klavyenin şu an gideceği yer: Minus'un kendisi, yönetici programı ya da (`keys` zararsız değilse) komut çalıştıran bir yer olamaz.
fn check_keyboard(harmless: bool) -> Result<(), String> {
    let front = win_native::foreground();
    refuse_ours(window_info(front).as_ref())?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    refuse_if_higher(pid)?;
    if harmless {
        return Ok(());
    }
    let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let focus = unsafe { GetGUIThreadInfo(0, &mut gui) }.ok().map(|_| gui.hwndFocus).filter(|h| !h.is_invalid());
    command_place_at(focus.unwrap_or(front)).map_or(Ok(()), |place| Err(place_error(place)))
}

/// Fare düğmesinin bırakılacağı yer. Sağ tık ve sürükleme, komut yerine yazı yapıştırabilir; Çalıştır kutusunda sol tık da çalıştırır.
fn check_mouse(point: (i32, i32), may_paste: bool) -> Result<(), String> {
    let win = root_window_at(point);
    refuse_ours(win.as_ref())?;
    if let Some(w) = &win {
        refuse_if_higher(w.pid)?;
    }
    let leaf = unsafe { WindowFromPoint(POINT { x: point.0, y: point.1 }) };
    match command_place_at(leaf) {
        Some(place) if may_paste || place == "Çalıştır kutusu" => Err(place_error(place)),
        _ => Ok(()),
    }
}

/// Çağrı bir pencere adı veriyorsa onu öne getirir; vermiyorsa öndeki pencere kalır. Minus'un kendi penceresi hedef olamaz.
fn aim(args: &Value) -> Result<(), String> {
    if let Some(win) = find_window(args)? {
        refuse_ours(Some(&win))?;
        focus(&win)?;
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
fn look_at(win: &WinInfo) -> Result<Area, String> {
    let screen = monitor_of(win.hwnd).map_or_else(front_monitor, Ok)?;
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    // Ağaç, resimden sonraki hâli anlatır: eski resimle karşılaştırılmaz.
    *seen = Some(Seen { area: screen, frame: None, at: Instant::now(), refused: false });
    Ok(screen)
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
    let fits: Vec<&Element> = all.iter().filter(|e| filter.as_ref().is_none_or(|f| minus_core::fold_tr_lower(&e.name).contains(f.as_str()))).collect();
    let mut out = format!("Pencere: \"{}\" | {}\n", win.title, win_native::process_name(win.pid).unwrap_or_default());
    for e in fits.iter().take(MAX_LINES) {
        out.push_str(&e.line(screen));
        out.push('\n');
    }
    if fits.len() > MAX_LINES {
        out.push_str(&format!("({} öğe daha var; filter: \"ad\" ile daralt)\n", fits.len() - MAX_LINES));
    }
    if fits.is_empty() {
        out.push_str("(Adı okunabilen öğe yok; capture_screenshot ile bakıp koordinatla tıkla)\n");
    }
    Ok(truncate_utf8_chars(&out, 14000))
}

fn find_element(args: &Value, want: &Selector) -> Result<(WinInfo, Element, Area), String> {
    let win = target_window(args)?;
    let all = win_native::read_elements(&win)?;
    let screen = monitor_of(win.hwnd).map_or_else(front_monitor, Ok)?;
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

fn wait_for_element(tool: &str, args: &Value) -> Step {
    let want = wanted(args).or_else(|| text_arg(args, &["text", "name"]).map(parse_selector)).ok_or_else(|| "selector ya da text gerekli.".to_string())?;
    let limit = if tool == "validate_element" { 0.0 } else { number(args.get("timeout_ms").or_else(|| args.get("timeout"))).unwrap_or(5000.0).clamp(0.0, 30_000.0) };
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
    let asked = number(args.get("timeout_ms").or_else(|| args.get("delay_ms")).or_else(|| args.get("ms")));
    let limit = Duration::from_millis(asked.unwrap_or(if tool == "delay" { 1000.0 } else { 5000.0 }).clamp(0.0, 30_000.0) as u64);
    let started = Instant::now();
    // Model son gördüğü resimden beri değişmiş bir ekranı boşuna beklemez.
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|s| s.frame.take());
    let before = match seen {
        Some(f) => f,
        None => grab(monitor_around(view()?)?)?,
    };
    let ours = our_visible_parts();
    let mut before = before;
    while started.elapsed() < limit && !cancelled(args) {
        if tool != "delay" {
            let now = grab(before.area)?;
            ours.iter().for_each(|a| before.take_from(&now, *a));
            if changed_area(&before, &now).is_some_and(|a| !a.is_caret()) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(40).min(limit.saturating_sub(started.elapsed())));
    }
    let whole = monitors().contains(&before.area);
    Ok(Done { text: format!("{:.1} sn beklendi", started.elapsed().as_secs_f32()), point: None, acts: true, before: whole.then_some(before) })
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

/// Hedef noktayı bulur, fareyi oraya götürür, model oraya bakalı beri yer değişmişse durur.
fn approach(args: &Value, check_target: bool) -> Result<((i32, i32), String, Option<Frame>), Fail> {
    let (point, label) = if let Some((x, y)) = point_arg(args, "x", "y") {
        let point = view()?.to_screen(x, y)?;
        (point, format!("({x}, {y})"))
    } else {
        let want = wanted(args).or_else(|| text_arg(args, &["name"]).map(parse_selector)).ok_or_else(|| "x ve y (0-1000) ya da selector gerekli.".to_string())?;
        let (win, el, screen) = find_element(args, &want)?;
        refuse_ours(Some(&win))?;
        focus(&win)?;
        // Öne gelirken yerleşim değişmiş olabilir.
        let el = find_element(args, &want).map(|(_, e, _)| e).unwrap_or(el);
        (el.center(), el.line(screen))
    };
    let by_eye = point_arg(args, "x", "y").is_some();
    if by_eye {
        aim(args)?;
    }
    check_mouse(point, false)?;
    let win = root_window_at(point);
    move_to(point)?;
    let before = grab(monitor_around(Area { x: point.0, y: point.1, w: 1, h: 1 })?).ok();
    if by_eye
        && check_target
        && let Some(now) = &before
        && let Some(seen) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        && !seen.refused
        && let Some(old) = &seen.frame
        && target_moved(old, now, point)
    {
        seen.refused = true;
        return Err(Fail::Moved);
    }
    let title = win.map(|w| if w.title.is_empty() { w.class_name } else { w.title }).unwrap_or_default();
    Ok((point, format!("{label}, \"{title}\" penceresi"), before))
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
    check_mouse(point, button == "right" || button == "middle")?;
    click_here(button, times)?;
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
        aim(args)?;
        let win = target_window(args)?;
        let mut r = RECT::default();
        unsafe { GetWindowRect(win.hwnd, &mut r) }.map_err(|e| e.to_string())?;
        let point = (r.left.midpoint(r.right), r.top.midpoint(r.bottom));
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
    Ok(Done { text: format!("Kaydırıldı: {way}, {amount} adım"), point: None, acts: true, before })
}

fn drag(args: &Value, check_target: bool) -> Step {
    let from = point_arg(args, "start_x", "start_y").or_else(|| point_arg(args, "x", "y"));
    let to = point_arg(args, "end_x", "end_y").or_else(|| point_arg(args, "x2", "y2")).or_else(|| point_arg(args, "to_x", "to_y"));
    let (from, to) = from.zip(to).ok_or_else(|| "start_x, start_y, end_x, end_y (0-1000) gerekli.".to_string())?;
    let end = view()?.to_screen(to.0, to.1)?;
    check_mouse(end, true)?;
    let mut start_args = args.clone();
    start_args["x"] = json!(from.0);
    start_args["y"] = json!(from.1);
    let (start, label, before) = approach(&start_args, check_target)?;
    check_mouse(end, true)?;
    send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
    let moved = (|| {
        for i in 1..=15 {
            std::thread::sleep(Duration::from_millis(12));
            let at = |a: i32, b: i32| a + (b - a) * i / 15;
            unsafe { SetCursorPos(at(start.0, end.0), at(start.1, end.1)) }.map_err(|e| format!("sürükleme yarıda kaldı: {e}"))?;
            send(&[mouse(MOUSEEVENTF_MOVE, 0)])?;
        }
        std::thread::sleep(Duration::from_millis(40));
        // Sürüklerken başka pencere öne çıktıysa oraya bırakılmaz: Esc sürüklemeyi iptal eder.
        check_mouse(end, true).inspect_err(|_| drop(win_native::send_vks(&[0x1B])))
    })();
    // Hata olsa da düğme basılı kalmaz.
    send(&[mouse(MOUSEEVENTF_LEFTUP, 0)])?;
    moved?;
    Ok(Done { text: format!("Sürüklendi: {label} -> ({}, {})", to.0, to.1), point: None, acts: true, before })
}

// ---- Klavye ----

fn key(vk: u16, unicode: u16, up: bool) -> INPUT {
    let mut flags = if unicode != 0 { KEYEVENTF_UNICODE } else { KEYBD_EVENT_FLAGS(0) };
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: unicode, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn type_text(tool: &str, args: &Value, check_target: bool) -> Step {
    let raw = ["text", "text_to_type", "value"].iter().find_map(|k| args.get(*k)?.as_str()).ok_or_else(|| "text gerekli.".to_string())?;
    let mut point = None;
    let mut before = None;
    let mut place = String::new();
    if point_arg(args, "x", "y").is_some() || wanted(args).is_some() {
        let (p, label, frame) = approach(args, check_target)?;
        click_here("left", 1)?;
        std::thread::sleep(Duration::from_millis(40));
        (point, before, place) = (Some(p), frame, format!(" {label}"));
    } else {
        aim(args)?;
    }
    check_keyboard(false)?;
    let front = win_native::foreground();
    let before = before.map_or_else(|| grab(front_monitor()?), Ok).ok();
    if tool == "set_value" || flag(args, "clear_before_typing") || flag(args, "clear") {
        // Ctrl+A çok satırlı eski yazı kutularında çalışmaz, eski metin kalırdı: Ctrl+End, Ctrl+Shift+Home, Delete.
        win_native::send_vks(&[0x11, 0x23])?;
        win_native::send_vks(&[0x11, 0x10, 0x24])?;
        win_native::send_vks(&[0x2E])?;
        std::thread::sleep(Duration::from_millis(20));
    }
    let chars: Vec<char> = raw.replace("\r\n", "\n").chars().collect();
    for (i, part) in chars.chunks(40).enumerate() {
        if win_native::foreground() != front || cancelled(args) {
            return Err(Fail::Say(format!("yazı yarıda kaldı: {} harften sonra öne başka pencere geçti ya da iş durduruldu.", i * 40)));
        }
        // Odak, aynı pencerede adres çubuğuna da geçebilir; Enter oraya gitmesin.
        check_keyboard(false).map_err(|e| format!("yazı {} harften sonra durdu: {e}", i * 40))?;
        let mut inputs = Vec::with_capacity(part.len() * 2);
        for c in part {
            match c {
                '\n' => inputs.extend([key(0x0D, 0, false), key(0x0D, 0, true)]),
                '\t' => inputs.extend([key(0x09, 0, false), key(0x09, 0, true)]),
                c => inputs.extend(c.encode_utf16(&mut [0; 2]).iter().flat_map(|u| [key(0, *u, false), key(0, *u, true)])),
            }
        }
        send(&inputs)?;
        std::thread::sleep(Duration::from_millis(6));
    }
    let enter = flag(args, "submit") || flag(args, "press_enter");
    if enter {
        std::thread::sleep(Duration::from_millis(30));
        check_keyboard(false).map_err(|e| format!("yazı yazıldı ama Enter basılmadı: {e}"))?;
        win_native::send_vks(&[0x0D])?;
    }
    let text = format!("{} harf yazıldı{place}{}", chars.len(), if enter { ", Enter basıldı" } else { "" });
    Ok(Done { text, point, acts: true, before })
}

fn press_key(args: &Value) -> Step {
    let keys = text_arg(args, &["key", "keys", "shortcut"]).ok_or_else(|| "key gerekli (ör. Enter, Ctrl+S).".to_string())?;
    let vks = parse_key_combo_vks(keys).ok_or_else(|| format!("'{keys}' tuşu tanınmadı. Örnekler: Enter, Tab, Ctrl+S, Alt+F4, Ctrl+Shift+N, F5. Yazı yazmak için type_into_element kullan."))?;
    if opens_launcher(&vks) {
        return Err(Fail::Say(format!("{keys} Çalıştır, Başlat ya da arama kutusu açar; oraya yazılan şey denetimsiz komut olur. Program ya da klasör için open_application, komut için powershell aracını kullan.")));
    }
    // Pencere yerleşimi ve masaüstü kısayolları sisteme gider; hedef verilmediyse öndeki pencere sorulmaz.
    let system_wide = vks.contains(&0x5B) && find_window(args)?.is_none();
    if wanted(args).is_some() {
        approach(args, false)?;
        click_here("left", 1)?;
        std::thread::sleep(Duration::from_millis(40));
    } else {
        aim(args)?;
    }
    let harmless = harmless_keys(&vks) || vks.contains(&0x5B);
    let before = grab(front_monitor()?).ok();
    let times = number(args.get("repeat").or_else(|| args.get("count"))).unwrap_or(1.0).clamp(1.0, 50.0) as u32;
    for i in 0..times {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(25));
        }
        // Her basıştan önce: bir önceki tuş (Alt+Tab, Alt+F4) başka pencereyi öne getirmiş olabilir.
        if !system_wide {
            check_keyboard(harmless)?;
        }
        win_native::send_vks(&vks)?;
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
