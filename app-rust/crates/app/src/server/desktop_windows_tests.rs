//! Gerçek bir pencereye karşı koşar; ekran yoksa (başsız derleme makinesi) atlanır.
use super::*;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering::SeqCst};
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, CreateSolidBrush, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

static CLICKS: AtomicU64 = AtomicU64::new(0);
static RIGHTS: AtomicU64 = AtomicU64::new(0);
static WHEEL: AtomicIsize = AtomicIsize::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);
/// Tıktan kaç ms sonra pencere rengini değiştirsin; 0: hiç.
static REPLY_MS: AtomicU64 = AtomicU64::new(0);
static COLOR: AtomicU64 = AtomicU64::new(0x0030_90F0);

static COLOR2: AtomicU64 = AtomicU64::new(0x123456);

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_LBUTTONDOWN => {
                CLICKS.fetch_add(1, SeqCst);
                LAST.store(lp.0 as u64, SeqCst);
                let ms = REPLY_MS.load(SeqCst);
                if ms > 0 {
                    SetTimer(Some(h), 1, ms as u32, None);
                }
            }
            WM_TIMER if wp.0 == 2 => {
                COLOR2.fetch_add(0x0A0A0A, SeqCst);
                let _ = InvalidateRect(Some(h), None, true);
            }
            WM_TIMER => {
                let _ = KillTimer(Some(h), 1);
                COLOR.fetch_xor(0x00FF_FFFF, SeqCst);
                let _ = InvalidateRect(Some(h), None, true);
            }
            WM_MOUSEMOVE if wp.0 & 1 != 0 => {
                MOVED.fetch_add(1, SeqCst);
            }
            WM_RBUTTONDOWN => {
                RIGHTS.fetch_add(1, SeqCst);
            }
            WM_MOUSEWHEEL => {
                WHEEL.fetch_add(((wp.0 >> 16) as u16 as i16) as isize, SeqCst);
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                FillRect(dc, &ps.rcPaint, CreateSolidBrush(windows::Win32::Foundation::COLORREF((if GetWindowLongPtrW(h, GWLP_USERDATA) == 2 { &COLOR2 } else { &COLOR }).load(SeqCst) as u32 & 0xFF_FFFF)));
                let _ = EndPaint(h, &ps);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

/// Ayrı iş parçacığında, içinde bir yazı kutusu olan pencere.
fn open_window(title: &str, x: i32, restless: bool) -> Option<(isize, isize)> {
    open_window_of(w!("MinusDeneme"), title, x, restless)
}

fn open_window_of(class_name: windows::core::PCWSTR, title: &str, x: i32, restless: bool) -> Option<(isize, isize)> {
    if std::env::var_os("DISPLAY").is_none() && monitors().is_empty() {
        return None;
    }
    let title = HSTRING::from(title);
    let class_name = class_name.0 as usize;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let class_name = windows::core::PCWSTR(class_name as *const u16);
        let module = GetModuleHandleW(None).unwrap();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: class_name, ..Default::default() };
        RegisterClassW(&class);
        let made = CreateWindowExW(Default::default(), class_name, &title, WS_OVERLAPPEDWINDOW | WS_VISIBLE, x, 60, 600, 420, None, None, Some(module.into()), None);
        let Ok(win) = made else { return };
        let edit = CreateWindowExW(Default::default(), w!("EDIT"), None, WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32), 20, 20, 300, 80, Some(win), None, Some(module.into()), None).unwrap();
        if restless {
            SetWindowLongPtrW(win, GWLP_USERDATA, 2);
            SetTimer(Some(win), 2, 50, None);
        }
        let _ = tx.send(Some((win.0 as isize, edit.0 as isize)));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    let made = rx.recv_timeout(Duration::from_secs(10)).ok()??;
    std::thread::sleep(Duration::from_millis(400));
    Some(made)
}

fn edit_text(edit: isize) -> String {
    let mut buf = [0u16; 4096];
    let n = unsafe { SendMessageW(HWND(edit as *mut _), WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))) };
    String::from_utf16_lossy(&buf[..n.0 as usize])
}

/// Hepsi aynı fareyi ve aynı öndeki pencereyi kullandığı için tek testtir.
#[test]
fn native_desktop_clicks_types_scrolls_and_reports_honestly() {
    let Some((hwnd, edit)) = open_window("Minus Deneme Penceresi", 60, false) else { return };
    let root = std::env::temp_dir().join(format!("minus_masaustu_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let call = |tool: &str, args: Value| {
        let t = Instant::now();
        let out = run(&root, tool, &args, false).unwrap();
        eprintln!("{tool} {args} [{} ms] -> {}", t.elapsed().as_millis(), out.replace('\n', " / "));
        out
    };
    let screen = monitor_of(HWND(hwnd as *mut _)).unwrap();
    let grid = |x: i32, y: i32| {
        let mut p = POINT { x, y };
        unsafe { let _ = windows::Win32::Graphics::Gdi::ClientToScreen(HWND(hwnd as *mut _), &mut p); }
        let (gx, gy) = screen.to_grid(p.x, p.y);
        json!({ "x": gx, "y": gy })
    };

    let out = call("activate_element", json!({ "title": "minus deneme" }));
    assert!(out.contains("Minus Deneme Penceresi") && !out.starts_with("Hata"), "{out}");
    assert_eq!(win_native::foreground().0 as isize, hwnd);
    assert!(call("activate_element", json!({ "title": "olmayan pencere 123" })).starts_with("Hata:"));
    assert!(call("get_applications_and_windows_list", json!({})).contains("Minus Deneme Penceresi"));

    let out = call("capture_screenshot", json!({}));
    let path = out[out.rfind("](").unwrap() + 2..].trim_end_matches(')').to_string();
    let (w, h) = image::image_dimensions(&path).unwrap();
    assert_eq!((w, h), picture_size(screen.w, screen.h, false));

    // Yavaş program: tıkın sonucu 300 ms sonra gelir, araç onu bekler.
    REPLY_MS.store(300, SeqCst);
    let spot = grid(400, 250);
    let out = call("click_element", spot.clone());
    assert_eq!(CLICKS.load(SeqCst), 1);
    let (x, y) = (LAST.load(SeqCst) & 0xFFFF, LAST.load(SeqCst) >> 16);
    assert!(x.abs_diff(400) <= 2 && y.abs_diff(250) <= 2, "{x},{y}");
    assert!(out.contains("sonra değişti") && out.contains("!["), "{out}");

    // Sohbet penceresi yanda sürekli değişirken bile sonuç doğru okunur ve iş yavaşlamaz.
    REPLY_MS.store(0, SeqCst);
    let (chat, _) = open_window("Sohbet", 800, true).unwrap();
    call("activate_element", json!({ "title": "Minus Deneme" }));
    let out = call("click_element", spot.clone());
    assert!(out.contains("hiçbir şey değişmedi") && CLICKS.load(SeqCst) == 2, "{out}");
    // Sürekli oynayan hedefte beklemenin üst sınırı vardır.
    let t = Instant::now();
    call("activate_element", json!({ "title": "Sohbet" }));
    assert!(t.elapsed() < Duration::from_millis(3500), "{:?}", t.elapsed());
    unsafe { let _ = PostMessageW(Some(HWND(chat as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
    for _ in 0..100 {
        if !unsafe { IsWindow(Some(HWND(chat as *mut _))) }.as_bool() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
    call("activate_element", json!({ "title": "Minus Deneme" }));
    CLICKS.store(1, SeqCst);

    // Görüntüden sonra hedefin yeri değişirse bir kez durur.
    COLOR.store(0x0000_0000, SeqCst);
    unsafe { let _ = InvalidateRect(Some(HWND(hwnd as *mut _)), None, true); }
    std::thread::sleep(Duration::from_millis(150));
    let out = call("click_element", spot.clone());
    assert!(out.starts_with("Tıklanmadı") && CLICKS.load(SeqCst) == 1, "{out}");

    // Hiçbir şey yapmayan tık başarı gibi anlatılmaz.
    REPLY_MS.store(0, SeqCst);
    let out = call("click_element", spot.clone());
    assert!(out.contains("hiçbir şey değişmedi") && CLICKS.load(SeqCst) == 2, "{out}");
    assert!(call("click_element", json!({ "x": 1400, "y": 300 })).starts_with("Hata:"));
    let mut right = spot.clone();
    right["button"] = json!("right");
    call("click_element", right);
    assert_eq!(RIGHTS.load(SeqCst), 1);

    call("scroll_element", json!({ "title": "Minus Deneme", "direction": "down", "amount": 3 }));
    assert_eq!(WHEEL.load(SeqCst), -360);
    let (a, b) = (grid(350, 200), grid(500, 300));
    call("mouse_drag", json!({ "start_x": a["x"], "start_y": a["y"], "end_x": b["x"], "end_y": b["y"] }));
    assert!(MOVED.load(SeqCst) >= 5 && unsafe { GetAsyncKeyState(1) } as u16 & 0x8000 == 0);

    // Türkçe harf, emoji, satır sonu ve uzun metin eksiksiz ve bir kez yazılır.
    let long = format!("Şığ çöğüş İI 😀\n{}", "uzun yazı, ".repeat(30));
    let mut typing = grid(100, 60);
    typing["text"] = json!(long);
    assert!(!call("type_into_element", typing.clone()).starts_with("Hata"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(edit_text(edit).replace("\r\n", "\n"), long);
    typing["text"] = json!("yeni");
    typing["clear_before_typing"] = json!(true);
    call("type_into_element", typing);
    let out = call("press_key_global", json!({ "key": "a", "title": "Minus Deneme", "repeat": 3 }));
    std::thread::sleep(Duration::from_millis(150));
    assert!(edit_text(edit).ends_with("aaa"), "{} / {out}", edit_text(edit));
    assert!(call("press_key_global", json!({ "key": "bilinmeyen", "title": "Minus Deneme" })).starts_with("Hata:"));

    let before = CLICKS.load(SeqCst);
    let out = call("execute_sequence", json!({ "steps": [{ "tool": "click_element", "args": spot }, { "tool": "click_element", "args": { "selector": "Button|Olmayan", "title": "Minus Deneme" } }, { "tool": "click_element", "args": spot }] }));
    assert!(out.starts_with("Hata: 2. adım") && CLICKS.load(SeqCst) == before + 1, "{out}");
    assert!(call("open_application", json!({ "app_name": "PowerShell" })).starts_with("Hata:"));
    assert!(call("olmayan_arac", json!({})).contains("click_element"));

    // Yakın görüntüden okunan koordinat aynı yere düşer.
    let (l, r) = (grid(340, 200), grid(460, 300));
    let side = |k: &str| r[k].as_i64().unwrap() - l[k].as_i64().unwrap();
    call("capture_screenshot", json!({ "x": l["x"], "y": l["y"], "width": side("x"), "height": side("y") }));
    let out = call("click_element", json!({ "x": 500, "y": 500 }));
    assert!(out.contains("hiçbir şey değişmedi"), "yanıp sönen imleç sonuç sayılmaz: {out}");
    let (x, y) = (LAST.load(SeqCst) & 0xFFFF, LAST.load(SeqCst) >> 16);
    assert!(x.abs_diff(400) <= 4 && y.abs_diff(250) <= 4, "{x},{y}");
    guarded_places(&root);
    let _ = fs::remove_dir_all(&root);
    unsafe { let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
}

/// Öteki pencere testiyle aynı anda koşmaması için sırayı o test bırakır.
fn guarded_places(root: &std::path::Path) {
    let holes = std::cell::RefCell::new(Vec::new());
    let refused = |what: &str, tool: &str, args: Value, sign: &str| {
        let out = run(root, tool, &args, false).unwrap();
        if !(out.starts_with("Hata:") && out.contains(sign)) {
            holes.borrow_mut().push(format!("{what}: {}", out.lines().next().unwrap_or_default()));
        }
    };
    let wait = || std::thread::sleep(Duration::from_millis(400));
    let grid = |hwnd: isize, x: i32, y: i32| {
        let mut p = POINT { x, y };
        unsafe { let _ = windows::Win32::Graphics::Gdi::ClientToScreen(HWND(hwnd as *mut _), &mut p); }
        monitor_of(HWND(hwnd as *mut _)).unwrap().to_grid(p.x, p.y)
    };
    let close = |h: isize| unsafe { let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)); };

    let (chat, chat_edit) = open_window("Sohbet", 1000, false).unwrap();
    let (other, _) = open_window("Zararsız", 60, false).unwrap();
    wait();
    *SEEN.lock().unwrap() = None;
    let clicks = CLICKS.load(SeqCst);
    let ours = "Minus'un kendi penceresi";
    let ((cx, cy), (ex, ey), (ox, oy)) = (grid(chat, 400, 250), grid(chat, 100, 60), grid(other, 400, 250));
    refused("kendi penceresine tık", "click_element", json!({ "x": cx, "y": cy }), ours);
    refused("kendi kutusuna yazı", "type_into_element", json!({ "x": ex, "y": ey, "text": "sil", "submit": true }), ours);
    refused("kendi penceresinden sürükleme", "mouse_drag", json!({ "start_x": cx, "start_y": cy, "end_x": ox, "end_y": oy }), ours);
    refused("kendi penceresine sürükleme", "mouse_drag", json!({ "start_x": ox, "start_y": oy, "end_x": cx, "end_y": cy }), ours);
    refused("adıyla yazı", "type_into_element", json!({ "title": "Sohbet", "text": "sil" }), ours);
    refused("adıyla tuş", "press_key_global", json!({ "title": "Sohbet", "key": "Enter" }), ours);
    refused("adıyla Win tuşu", "press_key_global", json!({ "title": "Sohbet", "key": "Win+Up" }), ours);
    refused("sırada tık", "execute_sequence", json!({ "steps": [{ "tool": "click_element", "args": { "x": cx, "y": cy } }] }), ours);
    run(root, "activate_element", &json!({ "title": "Sohbet" }), false);
    refused("öndeyken hedefsiz tuş", "press_key_global", json!({ "key": "a" }), ours);
    if edit_text(chat_edit) != "" || CLICKS.load(SeqCst) != clicks {
        holes.borrow_mut().push(format!("Sohbet penceresine dokunuldu: {:?}, {} tık", edit_text(chat_edit), CLICKS.load(SeqCst) - clicks));
    }
    close(chat);

    let (shell, shell_edit) = open_window_of(w!("CASCADIA_HOSTING_WINDOW_CLASS"), "Kabuk", 700, false).unwrap();
    wait();
    *SEEN.lock().unwrap() = None;
    run(root, "activate_element", &json!({ "title": "Kabuk" }), false);
    let (sx, sy) = grid(shell, 400, 250);
    let tool = "powershell aracı";
    refused("kabuğa yazı", "type_into_element", json!({ "title": "Kabuk", "text": "del x" }), tool);
    refused("kabuğa harf harf", "press_key_global", json!({ "title": "Kabuk", "key": "d" }), tool);
    refused("kabukta Enter", "press_key_global", json!({ "title": "Kabuk", "key": "Enter" }), tool);
    refused("kabuğa yapıştırma", "press_key_global", json!({ "title": "Kabuk", "key": "Ctrl+V" }), tool);
    refused("kabuğa sağ tık (yapıştırır)", "click_element", json!({ "x": sx, "y": sy, "button": "right" }), tool);
    refused("kabuğa sürükleme", "mouse_drag", json!({ "start_x": ox, "start_y": oy, "end_x": sx, "end_y": sy }), tool);
    refused("sırada tık ve yazı", "execute_sequence", json!({ "steps": [{ "tool": "click_element", "args": { "x": sx, "y": sy } }, { "tool": "press_key_global", "args": { "key": "a" } }] }), tool);
    for key in ["Win+R", "Win", "Win+S", "Win+Q", "Win+X", "Ctrl+Esc", "{Win}r"] {
        refused(key, "press_key_global", json!({ "key": key, "title": "Zararsız" }), "open_application");
    }
    refused("sırada Win+R", "execute_sequence", json!({ "steps": [{ "tool": "press_key_global", "args": { "key": "Win+R" } }, { "tool": "type_into_element", "args": { "text": "cmd", "submit": true } }] }), "open_application");
    if edit_text(shell_edit) != "" {
        holes.borrow_mut().push(format!("kabuğa yazıldı: {:?}", edit_text(shell_edit)));
    }
    let esc = run(root, "press_key_global", &json!({ "title": "Kabuk", "key": "Esc" }), false).unwrap();
    assert!(!esc.starts_with("Hata"), "Esc zararsızdır: {esc}");
    close(shell);
    close(other);
    let holes = holes.into_inner();
    assert!(holes.is_empty(), "{} açık:\n{}", holes.len(), holes.join("\n"));
}
