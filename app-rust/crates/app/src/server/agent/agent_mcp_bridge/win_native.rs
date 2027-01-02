use crate::server::desktop_native::{Area, Element};
use std::collections::HashSet;
use std::os::windows::ffi::OsStrExt;
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
    GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
    DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId, UIA_DataItemControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId, UIA_RadioButtonControlTypeId,
    UIA_SliderControlTypeId, UIA_SplitButtonControlTypeId, UIA_TabItemControlTypeId,
    UIA_TreeItemControlTypeId, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
    UIA_IsOffscreenPropertyId, UIA_NamePropertyId, UIA_CONTROLTYPE_ID, IUIAutomationElement, IUIAutomationTextPattern,
    UIA_IsEnabledPropertyId, UIA_IsPasswordPropertyId, UIA_PROPERTY_ID, UIA_SelectionItemIsSelectedPropertyId, UIA_TextControlTypeId,
    UIA_TextPatternId, UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MapVirtualKeyW, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumChildWindows, EnumWindows, GetClassNameW, GetForegroundWindow,
    GetSystemMetrics, GetWindowTextW, IsIconic, GetWindowThreadProcessId, IsWindowVisible,
    SetForegroundWindow, ShowWindowAsync, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE,
};

#[derive(Clone, Debug)]
pub(in crate::server) struct WinInfo {
    pub hwnd: HWND,
    pub title: String,
    pub class_name: String,
    pub pid: u32,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || crate::window::is_overlay(hwnd) {
        return BOOL(1);
    }
    let mut tbuf = [0u16; 512];
    let tlen = unsafe { GetWindowTextW(hwnd, &mut tbuf) };
    let title = if tlen > 0 {
        String::from_utf16_lossy(&tbuf[..tlen as usize])
    } else {
        String::new()
    };
    let mut cbuf = [0u16; 128];
    let clen = unsafe { GetClassNameW(hwnd, &mut cbuf) };
    let class_name = if clen > 0 {
        String::from_utf16_lossy(&cbuf[..clen as usize])
    } else {
        String::new()
    };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let list = unsafe { &mut *(lparam.0 as *mut Vec<WinInfo>) };
    list.push(WinInfo { hwnd, title, class_name, pid });
    BOOL(1)
}

pub(in crate::server) fn list_visible_windows() -> Vec<WinInfo> {
    let mut list: Vec<WinInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut list as *mut Vec<WinInfo> as isize));
    }
    list
}

pub(in crate::server) fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub(in crate::server) fn process_name(pid: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        read.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    path.rsplit('\\').next().map(str::to_string)
}

pub(in crate::server) fn force_focus(hwnd: HWND) {
    unsafe {
        let fg = GetForegroundWindow();
        let mut fg_pid = 0u32;
        let fg_tid = if !fg.is_invalid() {
            GetWindowThreadProcessId(fg, Some(&mut fg_pid))
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        // Büyütülmüş pencere büyük kalır; yalnız simge durumundaki açılır.
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

fn control_type_label(ct: UIA_CONTROLTYPE_ID) -> Option<&'static str> {
    if ct == UIA_ButtonControlTypeId { Some("Button") }
    else if ct == UIA_EditControlTypeId { Some("Edit") }
    else if ct == UIA_ListItemControlTypeId { Some("ListItem") }
    else if ct == UIA_TreeItemControlTypeId { Some("TreeItem") }
    else if ct == UIA_TabItemControlTypeId { Some("TabItem") }
    else if ct == UIA_MenuItemControlTypeId { Some("MenuItem") }
    else if ct == UIA_SplitButtonControlTypeId { Some("SplitButton") }
    else if ct == UIA_ComboBoxControlTypeId { Some("ComboBox") }
    else if ct == UIA_CheckBoxControlTypeId { Some("CheckBox") }
    else if ct == UIA_RadioButtonControlTypeId { Some("RadioButton") }
    else if ct == UIA_SliderControlTypeId { Some("Slider") }
    else if ct == UIA_HyperlinkControlTypeId { Some("Hyperlink") }
    else if ct == UIA_DataItemControlTypeId { Some("DataItem") }
    else if ct == UIA_DocumentControlTypeId { Some("Document") }
    else if ct == UIA_TextControlTypeId { Some("Text") }
    else { None }
}

unsafe extern "system" fn enum_uwp_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut cbuf = [0u16; 128];
    let clen = unsafe { GetClassNameW(hwnd, &mut cbuf) };
    if clen > 0 {
        let cname = String::from_utf16_lossy(&cbuf[..clen as usize]);
        if cname == "Windows.UI.Core.CoreWindow"
            || cname == "Microsoft.UI.Content.DesktopChildSiteBridge"
            || cname == "Windows.UI.Composition.DesktopWindowContentBridge"
        {
            let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
            list.push(hwnd);
        }
    }
    BOOL(1)
}

fn collect_hosted_child_hwnds(parent: HWND) -> Vec<HWND> {
    let mut children: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(enum_uwp_child_proc),
            LPARAM(&mut children as *mut Vec<HWND> as isize),
        );
    }
    children
}

/// Alanın içindeki yazı ve öğenin durumu (seçili, işaretli, devre dışı). Parola alanının içi okunmaz.
fn value_and_state(el: &IUIAutomationElement, role: &str, cached: bool) -> (String, &'static str) {
    let read = |id: UIA_PROPERTY_ID| unsafe { if cached { el.GetCachedPropertyValue(id) } else { el.GetCurrentPropertyValue(id) } }.ok();
    let yes = |id| read(id).and_then(|v| bool::try_from(&v).ok());
    let mut value = String::new();
    if matches!(role, "Edit" | "Document" | "ComboBox" | "Slider") && yes(UIA_IsPasswordPropertyId) != Some(true) {
        value = read(UIA_ValueValuePropertyId).map(|v| v.to_string()).unwrap_or_default();
        if value.is_empty() && role != "Slider" {
            value = unsafe { el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).and_then(|t| t.DocumentRange()?.GetText(MAX_VALUE as i32)) }.map(|b| b.to_string()).unwrap_or_default();
        }
    }
    // Daha uzun belgenin okunan yeri sonu değildir; yalnız başı gösterilir.
    if value.chars().count() >= MAX_VALUE {
        value = value.chars().take(200).chain(['…']).collect();
    }
    let state = if yes(UIA_IsEnabledPropertyId) == Some(false) {
        "devre dışı"
    } else if matches!(role, "CheckBox" | "Button") && read(UIA_ToggleToggleStatePropertyId).and_then(|v| i32::try_from(&v).ok()) == Some(1) {
        "açık"
    } else if matches!(role, "TabItem" | "ListItem" | "TreeItem" | "RadioButton" | "DataItem") && yes(UIA_SelectionItemIsSelectedPropertyId) == Some(true) {
        "seçili"
    } else {
        ""
    };
    (value, state)
}

/// Bir alandan okunan en uzun yazı, harf; yazının sonu da gösterildiği için belgenin tamamı okunur.
const MAX_VALUE: usize = 20_000;

/// Klavyenin yazacağı tek satırlık alan; imleç başka bir yerdeyse `None`.
pub(in crate::server) fn focused_field() -> Option<Area> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let el = automation.GetFocusedElement().ok()?;
        if el.CurrentControlType().ok()? != UIA_EditControlTypeId {
            return None;
        }
        let r = el.CurrentBoundingRectangle().ok()?;
        Some(Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top })
    }
}

/// Pencerenin ekranda görünen, adı ya da kimliği olan kullanılabilir öğeleri. Özellikler tek çağrıda topluca okunur;
/// öğe başına ayrı çağrı, karşı programı her seferinde bekletir.
pub(in crate::server) fn read_elements(win: &WinInfo) -> Result<Vec<Element>, String> {
    const MAX_ELEMENTS: usize = 2000;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("öğe okuyucu başlatılamadı: {e}"))?;
        let cond = automation.CreateTrueCondition().map_err(|e| format!("öğe koşulu oluşturulamadı: {e}"))?;
        let cache = automation.CreateCacheRequest().and_then(|c| {
            for id in [UIA_ControlTypePropertyId, UIA_NamePropertyId, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UIA_ValueValuePropertyId, UIA_IsPasswordPropertyId, UIA_IsEnabledPropertyId, UIA_ToggleToggleStatePropertyId, UIA_SelectionItemIsSelectedPropertyId] {
                c.AddProperty(id)?;
            }
            Ok(c)
        }).ok();

        // UWP / WinUI 3 pencereleri (ApplicationFrameWindow) içeriği CoreWindow / DesktopChildSiteBridge altındadır
        let mut targets = vec![win.hwnd];
        for ch in collect_hosted_child_hwnds(win.hwnd) {
            if !targets.contains(&ch) {
                targets.push(ch);
            }
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut read_any = false;
        let mut last_err = String::new();
        for target in targets {
            let found = automation.ElementFromHandle(target).and_then(|root| {
                let cached = cache.as_ref().and_then(|c| root.FindAllBuildCache(TreeScope_Descendants, &cond, c).ok());
                Ok(match cached {
                    Some(all) => (all, true),
                    None => (root.FindAll(TreeScope_Descendants, &cond)?, false),
                })
            });
            let (all, cached) = match found {
                Ok(f) => f,
                Err(e) => {
                    last_err = format!("pencerenin öğeleri okunamadı: {e}");
                    continue;
                }
            };
            read_any = true;
            for i in 0..all.Length().unwrap_or(0) {
                if out.len() >= MAX_ELEMENTS {
                    break;
                }
                let Ok(el) = all.GetElement(i) else { continue };
                let hidden = if cached { el.CachedIsOffscreen() } else { el.CurrentIsOffscreen() };
                if hidden.is_ok_and(|b| b.as_bool()) {
                    continue;
                }
                let Ok(kind) = (if cached { el.CachedControlType() } else { el.CurrentControlType() }) else { continue };
                let Some(role) = control_type_label(kind) else { continue };
                let name = (if cached { el.CachedName() } else { el.CurrentName() }).map(|b| b.to_string()).unwrap_or_default();
                let id = (if cached { el.CachedAutomationId() } else { el.CurrentAutomationId() }).map(|b| b.to_string()).unwrap_or_default();
                let Ok(r) = (if cached { el.CachedBoundingRectangle() } else { el.CurrentBoundingRectangle() }) else { continue };
                let area = Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top };
                if name.trim().is_empty() && (id.is_empty() || role == "Text") || area.w <= 1 || area.h <= 1 {
                    continue;
                }
                if seen.insert((role, name.clone(), id.clone(), area.x, area.y)) {
                    let (value, state) = value_and_state(&el, role, cached);
                    out.push(Element { role, name, id, area, value, state });
                }
            }
        }
        crate::server::desktop_native::drop_inner_labels(&mut out);
        if read_any { Ok(out) } else { Err(last_err) }
    }
}

fn is_extended_vk(vk: u8) -> bool {
    matches!(vk, 0x5B | 0x5C | 0x21..=0x28 | 0x2D | 0x2E)
}

/// Tuşları sırayla basar, ters sırayla bırakır. Windows bir bölümünü almazsa basılı kalan tuş bırakılır ve hata döner.
pub(in crate::server) fn send_vks(vks: &[u8]) -> Result<(), String> {
    let event = |vk: u8, up: bool| {
        let mut flags = if is_extended_vk(vk) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        }
    };
    let ups: Vec<INPUT> = vks.iter().rev().map(|&vk| event(vk, true)).collect();
    let all: Vec<INPUT> = vks.iter().map(|&vk| event(vk, false)).chain(ups.iter().copied()).collect();
    let size = std::mem::size_of::<INPUT>() as i32;
    let sent = unsafe { SendInput(&all, size) } as usize;
    if sent == all.len() {
        return Ok(());
    }
    if sent > 0 {
        unsafe { SendInput(&ups, size) };
    }
    Err("Windows tuşu kabul etmedi; ekran kilitli ya da yönetici onayı açık olabilir.".to_string())
}

/// BGRA 32-bit piksel tamponunu WIC ile kesin format/stride doğrulamasıyla PNG dosyasına yazar.
pub(in crate::server) fn encode_bgra_to_png_wic(
    path: &std::path::Path,
    w: u32,
    h: u32,
    bgra: &[u8],
) -> Result<(), String> {
    let expected_len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4));
    if w == 0 || h == 0 || expected_len.is_none_or(|n| bgra.len() < n) {
        return Err("Geçersiz ekran görüntüsü boyutu veya piksel tamponu.".to_string());
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC fabrikası başlatılamadı: {e}"))?;
        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC akışı oluşturulamadı: {e}"))?;
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| format!("PNG dosyası açılamadı: {e}"))?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| format!("PNG kodlayıcı oluşturulamadı: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("PNG kodlayıcı başlatılamadı: {e}"))?;
        let mut frame = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| format!("PNG karesi oluşturulamadı: {e}"))?;
        let frame = frame.ok_or_else(|| "PNG karesi boş döndü.".to_string())?;
        frame
            .Initialize(None)
            .map_err(|e| format!("PNG karesi başlatılamadı: {e}"))?;
        frame
            .SetSize(w, h)
            .map_err(|e| format!("PNG boyutu ayarlanamadı: {e}"))?;

        // GUID_WICPixelFormat32bppBGRA iste ve WIC'in döndürdüğü kesin formatı doğrula!
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("PNG piksel formatı ayarlanamadı: {e}"))?;

        if fmt == GUID_WICPixelFormat32bppBGRA {
            frame
                .WritePixels(h, w * 4, bgra)
                .map_err(|e| format!("PNG BGRA pikselleri yazılamadı: {e}"))?;
        } else if fmt == GUID_WICPixelFormat24bppBGR {
            let px_count = (w as usize) * (h as usize);
            let mut bgr = Vec::with_capacity(px_count * 3);
            for chunk in bgra.as_chunks::<4>().0.iter().take(px_count) {
                bgr.push(chunk[0]);
                bgr.push(chunk[1]);
                bgr.push(chunk[2]);
            }
            frame
                .WritePixels(h, w * 3, &bgr)
                .map_err(|e| format!("PNG BGR pikselleri yazılamadı: {e}"))?;
        } else {
            return Err(format!("WIC beklenmeyen piksel formatı döndürdü: {fmt:?}"));
        }
        frame
            .Commit()
            .map_err(|e| format!("PNG karesi kaydedilemedi: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("PNG dosyası tamamlanamadı: {e}"))?;
    }
    Ok(())
}

const MAX_CAPTURE_BUFFER_BYTES: usize = 128 * 1024 * 1024;

pub(in crate::server) fn compute_clamped_capture_region(
    svx: i32,
    svy: i32,
    svw: i32,
    svh: i32,
    region: Option<(i32, i32, i32, i32)>,
) -> Result<(i32, i32, i32, i32, usize), String> {
    if svw <= 0 || svh <= 0 {
        return Err("Geçersiz sanal ekran boyutu.".to_string());
    }
    let max_x = svx.saturating_add(svw);
    let max_y = svy.saturating_add(svh);
    let (vx, vy, w, h) = if let Some((rx, ry, rw, rh)) = region {
        if rw <= 0 || rh <= 0 {
            return Err(format!("Geçersiz kırpma bölgesi: ({rx}, {ry}, {rw}, {rh})"));
        }
        let x0 = rx.clamp(svx, max_x);
        let y0 = ry.clamp(svy, max_y);
        let x1 = rx.saturating_add(rw).clamp(svx, max_x);
        let y1 = ry.saturating_add(rh).clamp(svy, max_y);
        let cw = x1.saturating_sub(x0);
        let ch = y1.saturating_sub(y0);
        if cw <= 0 || ch <= 0 {
            return Err(format!("Geçersiz kırpma bölgesi: ({rx}, {ry}, {rw}, {rh})"));
        }
        (x0, y0, cw, ch)
    } else {
        (svx, svy, svw, svh)
    };
    let buf_bytes = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Ekran yakalama bellek boyutu taşması.".to_string())?;
    if buf_bytes == 0 || buf_bytes > MAX_CAPTURE_BUFFER_BYTES {
        return Err(format!("Ekran yakalama alanı güvenli bellek sınırını aşıyor ({w}x{h})."));
    }
    Ok((vx, vy, w, h, buf_bytes))
}

/// Ekranın bir bölümü (BGRA) ile gerçekten okunan dikdörtgen: `(piksel, x, y, w, h)`.
pub(in crate::server) fn grab_screen(region: Option<(i32, i32, i32, i32)>) -> Result<(Vec<u8>, i32, i32, i32, i32), String> {
    unsafe {
        let svx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let svy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let svw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let svh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let (vx, vy, w, h, buf_bytes) =
            compute_clamped_capture_region(svx, svy, svw, svh, region)?;
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return Err("Ekran DC alınamadı.".to_string());
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        if hdc_mem.is_invalid() {
            let _ = ReleaseDC(None, hdc_screen);
            return Err("Uyumlu bellek DC oluşturulamadı.".to_string());
        }
        let hbm = CreateCompatibleBitmap(hdc_screen, w, h);
        if hbm.is_invalid() {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            return Err("Ekran bitmap oluşturulamadı.".to_string());
        }
        let old = SelectObject(hdc_mem, HGDIOBJ(hbm.0));
        let blt_res = BitBlt(hdc_mem, 0, 0, w, h, Some(hdc_screen), vx, vy, SRCCOPY | CAPTUREBLT);
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // üstten alta (top-down)
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        let mut bgra = vec![0u8; buf_bytes];
        let lines = if blt_res.is_ok() {
            GetDIBits(
                hdc_mem,
                hbm,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        let _ = SelectObject(hdc_mem, old);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);

        if blt_res.is_err() || lines == 0 {
            return Err("Ekran okunamadı; kilitli ya da yönetici onayı açık olabilir.".to_string());
        }
        // GDI 32bpp alpha baytını 255 (tam opak) yap
        for px in bgra.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Ok((bgra, vx, vy, w, h))
    }
}
