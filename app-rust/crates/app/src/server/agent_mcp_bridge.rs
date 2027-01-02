use super::*;

/// Terminator MCP araçlarının sıkı şema alanlarını otomatik doldurur / tip uyuşmazlıklarını düzeltir.
fn normalize_terminator_args(tool: &str, args: &Value) -> Value {
    let mut map = args.as_object().cloned().unwrap_or_default();

    let ensure_bool = |m: &mut serde_json::Map<String, Value>, key: &str, default_val: bool| {
        let v = match m.get(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
            _ => default_val,
        };
        m.insert(key.to_string(), Value::Bool(v));
    };

    let ensure_empty_str = |m: &mut serde_json::Map<String, Value>, key: &str| {
        if !matches!(m.get(key), Some(Value::String(_))) {
            m.insert(key.to_string(), Value::String(String::new()));
        }
    };

    // Yaygın takma ad ve süreç adı düzeltmeleri
    if let Some(Value::String(proc_s)) = map.get("process").cloned() {
        let trimmed = proc_s.trim();
        let cleaned = trimmed
            .strip_suffix(".exe")
            .or_else(|| trimmed.strip_suffix(".EXE"))
            .unwrap_or(trimmed);
        if cleaned != proc_s {
            map.insert("process".to_string(), Value::String(cleaned.to_string()));
        }
    }
    if tool == "click_element" && map.contains_key("x") && map.contains_key("y") {
        // Koordinat modunda boş veya gereksiz process/selector alanlarını temizle
        if matches!(map.get("process"), Some(Value::String(s)) if s.trim().is_empty()) {
            map.remove("process");
        }
        if matches!(map.get("selector"), Some(Value::String(s)) if s.trim().is_empty()) {
            map.remove("selector");
        }
    }
    if tool == "press_key_global" && !map.contains_key("process") {
        map.insert("process".to_string(), Value::String("explorer".to_string()));
    }
    if tool == "type_into_element" && !map.contains_key("text_to_type")
        && let Some(t) = map.get("text").or_else(|| map.get("value")).cloned() {
            map.insert("text_to_type".to_string(), t);
        }
    if tool == "open_application" && !map.contains_key("app_name")
        && let Some(a) = map.get("name").or_else(|| map.get("app")).cloned() {
            map.insert("app_name".to_string(), a);
        }

    // verify_element_exists + verify_element_not_exists zorunlu olan tüm araçlar
    if matches!(
        tool,
        "capture_screenshot"
            | "click_element"
            | "invoke_element"
            | "scroll_element"
            | "set_value"
            | "select_option"
            | "press_key"
            | "press_key_global"
            | "set_selected"
            | "mouse_drag"
            | "activate_element"
            | "highlight_element"
            | "validate_element"
            | "wait_for_element"
            | "open_application"
            | "navigate_browser"
            | "execute_browser_script"
    ) {
        ensure_empty_str(&mut map, "verify_element_exists");
        ensure_empty_str(&mut map, "verify_element_not_exists");
    }

    // include_tree_after_action zorunlu olan tüm araçlar
    if matches!(
        tool,
        "capture_screenshot"
            | "get_window_tree"
            | "validate_element"
            | "highlight_element"
            | "activate_element"
            | "wait_for_element"
            | "open_application"
            | "navigate_browser"
    ) {
        ensure_bool(&mut map, "include_tree_after_action", false);
    }

    // highlight_before_action zorunlu olan tüm araçlar
    if matches!(
        tool,
        "click_element"
            | "invoke_element"
            | "scroll_element"
            | "set_value"
            | "select_option"
            | "press_key"
            | "set_selected"
            | "mouse_drag"
            | "type_into_element"
    ) {
        ensure_bool(&mut map, "highlight_before_action", false);
    }

    // ui_diff_before_after zorunlu olan tüm araçlar
    if matches!(
        tool,
        "click_element"
            | "invoke_element"
            | "scroll_element"
            | "set_value"
            | "select_option"
            | "press_key"
            | "press_key_global"
            | "set_selected"
            | "mouse_drag"
            | "type_into_element"
            | "execute_browser_script"
    ) {
        ensure_bool(&mut map, "ui_diff_before_after", false);
    }

    if tool == "type_into_element" {
        ensure_bool(&mut map, "clear_before_typing", false);
    }
    if tool == "execute_browser_script" && !map.contains_key("env") {
        map.insert("env".to_string(), json!({}));
    }
    if let Some(Value::String(s)) = map.get("entire_monitor").cloned() {
        map.insert("entire_monitor".to_string(), Value::Bool(s.eq_ignore_ascii_case("true")));
    }

    Value::Object(map)
}

fn is_sensitive_mcp_output_path(path: &std::path::Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let s = os.to_string_lossy().to_ascii_lowercase();
            if matches!(
                s.as_str(),
                ".git" | "ajan-ayar" | ".env" | "minus-auth.json" | "web-session.db"
            ) {
                return true;
            }
        }
    }
    false
}

fn nearest_existing_canonical(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut cur = path;
    loop {
        if cur.exists() {
            return std::fs::canonicalize(cur).ok();
        }
        cur = cur.parent()?;
    }
}

fn is_under_allowed_roots(path: &std::path::Path, root: &std::path::Path) -> bool {
    let allowed_roots: Vec<std::path::PathBuf> = [Some(root.to_path_buf()), Some(std::env::temp_dir())]
        .into_iter()
        .flatten()
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .collect();
    let Some(canon_anc) = nearest_existing_canonical(path) else {
        return false;
    };
    allowed_roots.iter().any(|r| canon_anc.starts_with(r))
}

/// Bir sohbetin ürettiği dosyaların yeri: `calismalar/sohbetler/<sohbet>`. Sohbet dışından gelen çağrınınki geçicidir.
#[derive(Clone, Debug)]
pub(super) struct FileHome {
    root: PathBuf,
    folder: PathBuf,
}

impl FileHome {
    pub(super) fn new(root: &std::path::Path, chat: Option<&str>) -> Self {
        let folder = chat.and_then(|id| session_sandbox_dir(root, id)).unwrap_or_else(|| std::env::temp_dir().join("minus"));
        Self { root: root.to_path_buf(), folder }
    }

    pub(super) fn media(&self) -> PathBuf {
        self.folder.join("medya")
    }

    /// Modelin göreli yazdığı yol sohbetin klasöründen, `calismalar/…` diye başlıyorsa Minus'un klasöründen sayılır.
    fn place(&self, relative: &str) -> Option<PathBuf> {
        let from_root = std::path::Path::new(relative).components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("calismalar"));
        let placed = minus_core::safe_resolve_under(if from_root { &self.root } else { &self.folder }, relative)?;
        Some(into_chat_folder(&self.root, &self.folder, &placed).unwrap_or(placed))
    }
}

/// `calismalar` içinde yalnızca sohbetlerin klasörleri durur: oraya yazılmak istenen dosya sohbetin kendi klasörüne konur.
pub(super) fn into_chat_folder(root: &std::path::Path, folder: &std::path::Path, target: &std::path::Path) -> Option<PathBuf> {
    let strip = |base: &std::path::Path| {
        let mut rest = target.components();
        base.components().all(|b| rest.next().is_some_and(|t| t.as_os_str().eq_ignore_ascii_case(b.as_os_str()))).then(|| rest.as_path().to_path_buf())
    };
    let work = root.join("calismalar");
    let tail = strip(&work).filter(|t| t.components().next().is_some() && strip(&work.join("sohbetler")).is_none())?;
    Some(folder.join(tail))
}

pub(super) fn resolve_safe_mcp_output_path(
    home: &FileHome,
    explicit_path: Option<&str>,
    default_file_name: String,
) -> Result<std::path::PathBuf, String> {
    let root = home.root.as_path();
    let out_path = if let Some(p) = explicit_path.map(str::trim).filter(|s| !s.is_empty()) {
        let candidate = std::path::PathBuf::from(p);
        if candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!("Güvenlik engeli: '..' içeren kayıt yoluna izin verilmez: {p}"));
        }
        let resolved = if candidate.is_absolute() {
            if !is_under_allowed_roots(&candidate, root) {
                return Err(format!(
                    "Güvenlik engeli: kayıt yolu yalnızca çalışma alanı veya geçici klasör içinde olabilir: {p}"
                ));
            }
            into_chat_folder(root, &home.folder, &candidate).unwrap_or(candidate)
        } else {
            let r = home.place(p)
                .ok_or_else(|| format!("Güvenlik engeli: geçersiz göreli kayıt yolu: {p}"))?;
            if !is_under_allowed_roots(&r, root) {
                return Err(format!("Güvenlik engeli: sembolik bağ çalışma alanı dışına çıkıyor: {p}"));
            }
            r
        };
        if is_protected_windows_path(&resolved) || is_sensitive_mcp_output_path(&resolved) {
            return Err("Güvenlik engeli: korumalı sistem veya sır dosyasına yazılamaz.".to_string());
        }
        if let Ok(meta) = std::fs::symlink_metadata(&resolved)
            && meta.file_type().is_symlink()
        {
            return Err("Güvenlik engeli: sembolik bağ (symlink) üzerine yazılamaz.".to_string());
        }
        resolved
    } else {
        home.media().join(default_file_name)
    };
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Kayıt klasörü oluşturulamadı: {e}"))?;
    }
    Ok(out_path)
}

/// Köprülerin modele verdiği metnin üst sınırı (karakter).
const BRIDGE_TEXT_MAX: usize = 14000;

/// Uzun metni kısaltır ama sondaki resim bağlantılarını düşürmez; modele giden resim bu bağlantıdan bulunur.
fn cut_keeping_images(text: &str) -> String {
    if text.chars().count() <= BRIDGE_TEXT_MAX {
        return text.to_string();
    }
    let cut = truncate_utf8_chars(text, BRIDGE_TEXT_MAX);
    let lost = text.lines().filter(|l| l.starts_with("![") && !cut.contains(l)).collect::<Vec<_>>().join("\n");
    if lost.is_empty() { cut } else { format!("{cut}\n{lost}") }
}

const MAX_MCP_IMAGE_B64_BYTES: usize = 28 * 1024 * 1024;
pub(super) static MCP_IMAGE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn save_mcp_image_bytes(
    home: &FileHome,
    bytes: &[u8],
    mime: &str,
    explicit_path: Option<&str>,
    file_prefix: &str,
) -> Result<std::path::PathBuf, String> {
    let ext = if mime.contains("jpeg") || mime.contains("jpg") {
        "jpg"
    } else if mime.contains("webp") {
        "webp"
    } else {
        "png"
    };
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = MCP_IMAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out_path = resolve_safe_mcp_output_path(home, explicit_path, format!("{file_prefix}_{ts}_{seq}.{ext}"))?;
    std::fs::write(&out_path, bytes).map_err(|e| format!("Dosya yazılamadı: {e}"))?;
    Ok(out_path)
}

/// MCP yanıtını modele verilecek metne çevirir: görseller dosyaya yazılıp bağlantısı verilir, gömülü belgeler metin olur.
pub(super) fn mcp_content_text(home: &FileHome, val: &Value, explicit_save: Option<&str>, file_prefix: &str, img_label: &str) -> String {
    let text = |item: &Value, field: &str| item.pointer(field).and_then(Value::as_str).map(String::from);
    let image = |b64: &str, mime: &str| -> Result<String, String> {
        if b64.len() > MAX_MCP_IMAGE_B64_BYTES {
            return Err(format!("{img_label} boyutu üst sınırı aşıyor (en fazla 20 MiB)."));
        }
        let bytes = crate::v4::extras::decode_base64_simple(b64).map_err(|e| format!("{img_label} base64 çözülemedi: {e}"))?;
        let saved = save_mcp_image_bytes(home, &bytes, mime, explicit_save, file_prefix).map_err(|e| format!("{img_label} kaydedilemedi: {e}"))?;
        Ok(format!("{img_label} kaydedildi: {0}\n\n![{img_label}]({0})", saved.display()))
    };
    let parts: Vec<String> = val["content"].as_array().into_iter().flatten().filter_map(|item| match item["type"].as_str() {
        Some("image") => Some(image(item["data"].as_str().unwrap_or_default(), item["mimeType"].as_str().unwrap_or("image/png")).unwrap_or_else(|e| format!("Hata: {e}"))),
        Some("resource") if item["resource"]["blob"].is_string() && item["resource"]["mimeType"].as_str().is_some_and(|m| m.starts_with("image/")) => {
            let file = &item["resource"];
            Some(image(file["blob"].as_str().unwrap_or_default(), file["mimeType"].as_str().unwrap_or_default()).unwrap_or_else(|e| format!("Hata: {e}")))
        }
        Some("resource") => text(item, "/resource/text").or_else(|| Some(format!("[gömülü dosya: {}]", text(item, "/resource/uri")?))),
        Some("resource_link") => Some(format!("{}: {}", text(item, "/name").unwrap_or_default(), text(item, "/uri")?)),
        kind => text(item, "/text").or_else(|| Some(format!("[{} içerik döndü]", kind?))),
    }).collect();
    if !parts.is_empty() {
        return parts.join("\n");
    }
    let value = val.get("structuredContent").or_else(|| val.get("content").is_none().then_some(val));
    value.and_then(|v| serde_json::to_string_pretty(v).ok()).unwrap_or_default()
}

fn is_error_result(val: &Value) -> bool {
    val["isError"] == json!(true)
}

#[cfg(windows)]
pub(super) mod win_native {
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
}

fn validate_explorer_target_dir(target_dir: Option<&str>) -> Result<String, String> {
    let Some(raw) = target_dir.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok("shell:MyComputerFolder".to_string());
    };
    if raw.starts_with('-') || raw.starts_with('/') {
        return Err("Güvenlik engeli: explorer hedefi bayrak ile başlayamaz.".to_string());
    }
    if raw.starts_with(r"\\") {
        return Err("Güvenlik engeli: UNC ağ yolları engellendi.".to_string());
    }
    let low = raw.to_ascii_lowercase();
    if low.contains("://")
        || (low.contains(':') && !low.as_bytes().get(1).is_some_and(|&b| b == b':'))
    {
        return Err("Güvenlik engeli: URI şemaları explorer hedefi olarak kabul edilmez.".to_string());
    }
    let p = std::path::Path::new(raw);
    let canon = std::fs::canonicalize(p)
        .map_err(|e| format!("Hedef dizin doğrulanamadı ({raw}): {e}"))?;
    if !canon.is_dir() {
        return Err("Hedef yol bir dizin olmalıdır.".to_string());
    }
    if is_protected_windows_path(&canon) {
        return Err("Güvenlik engeli: korumalı Windows sistem dizini açılamaz.".to_string());
    }
    let s = canon.to_string_lossy().to_string();
    Ok(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
}

#[cfg(windows)]
fn explorer_windows() -> Vec<win_native::WinInfo> {
    let mut all = win_native::list_visible_windows();
    all.retain(|w| matches!(w.class_name.as_str(), "CabinetWClass" | "ExploreWClass"));
    all
}

#[cfg(windows)]
pub(super) fn open_explorer_window_windows(target_dir: Option<&str>) -> Result<String, String> {
    let target = validate_explorer_target_dir(target_dir)?;
    #[cfg(windows)]
    let already_open: Vec<_> = explorer_windows().into_iter().map(|w| w.hwnd).collect();
    std::process::Command::new("explorer.exe")
        .arg(&target)
        .spawn()
        .map_err(|e| format!("Dosya Gezgini açılamadı: {e}"))?;
    #[cfg(windows)]
    {
        for _ in 0..16 {
            if let Some(w) = explorer_windows().into_iter().find(|w| !already_open.contains(&w.hwnd)) {
                win_native::force_focus(w.hwnd);
                return Ok(format!(
                    "Yeni Dosya Gezgini penceresi açıldı ve öne getirildi: {} (PID={})",
                    w.title, w.pid
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    Ok(format!("Dosya Gezgini başlatıldı ({target}), pencere yükleniyor."))
}

fn parse_vk_token(tok: &str) -> Option<u8> {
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

pub(super) fn parse_key_combo_vks(raw: &str) -> Option<Vec<u8>> {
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

/// Masaüstü ve tarayıcı tektir: aynı köprünün çağrıları sırayla yürür.
struct Bridge {
    ns: &'static str,
    turn: Mutex<()>,
}

impl Bridge {
    const fn new(ns: &'static str) -> Self {
        Self { ns, turn: Mutex::new(()) }
    }

    fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn call(&self, target: &McpTarget, tool: &str, args: Value) -> Result<Value, String> {
        mcp_client::call_tool_blocking(self.ns, target, tool, args).map_err(|e| e.to_string())
    }
}

/// Modele gösterilecek ekran ve sayfa görüntülerinin bağlantı adı; `tool_runner.rs` bunları resim olarak ekler.
pub(super) const SCREEN_IMAGE_LABEL: &str = "Ekran Görüntüsü";
pub(super) const BROWSER_IMAGE_LABEL: &str = "Tarayıcı Ekran Görüntüsü";
pub(super) const SCULTA_IMAGE_LABEL: &str = "Sculta 3B Görsel";

static TERMINATOR: Bridge = Bridge::new("minus:terminator");
static SCULTA: Bridge = Bridge::new("minus:sculta");
static PLAYWRIGHT: Bridge = Bridge::new("minus:playwright");

/// Masaüstü araçlarını Windows üzerinden kendimiz yaparız; yalnızca bizde olmayan bir araç kuruluysa Terminator'a gider.
pub(super) fn call_terminator_mcp_persistent(root: &std::path::Path, who: &Caller, tool: &str, args: &Value) -> String {
    let exe_path = root.join("tools").join("terminator").join("terminator-mcp-agent.exe");
    let home = FileHome::new(root, Some(&who.chat));
    if let Some(text) = desktop_native::run(&home, who, tool, args, exe_path.is_file()) {
        return text;
    }
    if !exe_path.is_file() {
        return format!("Hata: '{tool}' yalnızca Windows'ta çalışır.");
    }
    let mut norm_args = normalize_terminator_args(tool, args);
    if let Some(map) = norm_args.as_object_mut() {
        map.remove("_task_id");
    }
    let _turn = TERMINATOR.turn();
    let result = TERMINATOR.call(&McpTarget::stdio(&exe_path.to_string_lossy(), &[]), tool, norm_args);
    let explicit_save = desktop_native::text_arg(args, &["output_path", "save_path", "path"]);
    match result {
        Ok(val) => {
            let text = cut_keeping_images(&mcp_content_text(&home, &val, explicit_save, "ekran", SCREEN_IMAGE_LABEL));
            if is_error_result(&val) { format!("Hata: Terminator aracı ({tool}): {text}") } else { text }
        }
        Err(error) => format!("Hata: Terminator aracı ({tool}): {error}"),
    }
}

pub(super) fn call_sculta_mcp_persistent(
    root: &std::path::Path,
    chat: Option<&str>,
    tool: &str,
    args: &Value,
) -> String {
    let cli = ["araclar", "npm", "node_modules", "sculta-3d", "bin", "sculta-mcp.mjs"].iter().fold(root.to_path_buf(), |p, part| p.join(part));
    if !cli.is_file() {
        return format!("Hata: sculta-3d kurulu değil ({}).", cli.display());
    }
    // Önizleme PNG'si zaten istenen yere yazılır; gösterilen görsel de o dosyadır, ikinci kopya açılmaz.
    let named = ["out", "path", "paths"].into_iter().filter_map(|k| args.get(k)).flat_map(|v| v.as_array().map_or_else(|| vec![v], |a| a.iter().collect()));
    let explicit_save = named.filter_map(Value::as_str).find(|p| p.to_ascii_lowercase().ends_with(".png") && is_under_allowed_roots(std::path::Path::new(p), root));
    let _turn = SCULTA.turn();
    match SCULTA.call(&McpTarget::stdio(&find_node_exe(), &[&cli.to_string_lossy()]), tool, args.clone()) {
        Ok(val) => {
            let text = cut_keeping_images(&mcp_content_text(&FileHome::new(root, chat), &val, explicit_save, "sculta", SCULTA_IMAGE_LABEL));
            if is_error_result(&val) { format!("Hata: Sculta aracı ({tool}): {text}") } else { text }
        }
        Err(e) => format!("Hata: Sculta aracı ({tool}): {e}"),
    }
}

/// Kod zaten bir işlev mi? `(a + b)` ve `functionName()` işlev değildir, `el => el.value` öyledir.
fn is_js_function(code: &str) -> bool {
    let code = code.strip_prefix("async").filter(|r| r.starts_with([' ', '('])).map_or(code, str::trim_start);
    if code.strip_prefix("function").is_some_and(|r| r.starts_with([' ', '(', '*'])) {
        return true;
    }
    let after_params = if code.starts_with('(') {
        let mut depth = 0;
        let close = code.char_indices().find(|(_, c)| {
            depth += match c { '(' => 1, ')' => -1, _ => 0 };
            depth == 0
        });
        close.map(|(i, _)| &code[i + 1..])
    } else {
        Some(code.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '$')).filter(|r| r.len() < code.len())
    };
    after_params.is_some_and(|r| r.trim_start().starts_with("=>"))
}

/// Playwright bir işlev ister; model çoğu zaman yalnız ifadeyi ya da birkaç satır yazar. Son satırı ifade olan kodun değeri döner.
fn as_js_function(code: &str) -> String {
    let c = code.trim();
    if is_js_function(c) {
        return c.to_string();
    }
    let body = c.trim_end_matches(';').trim_end();
    let statement = |s: &str| ["const ", "let ", "var ", "if ", "if(", "for ", "for(", "while", "return", "throw ", "try", "}", "function ", "class "].iter().any(|k| s.starts_with(k));
    if !body.contains(';') && !body.contains('\n') {
        return if statement(body) { format!("() => {{ {body} }}") } else { format!("() => ({body})") };
    }
    let has_return = body.split(|ch: char| !ch.is_alphanumeric() && ch != '_').any(|w| w == "return");
    match body.rfind(['\n', ';']).map(|i| body.split_at(i + 1)) {
        Some((head, last)) if !has_return && !last.trim().is_empty() && !statement(last.trim()) && !last.trim().starts_with(['.', ')', ']', '?', ':', '&', '|', '+']) => {
            format!("() => {{ {head} return ({}); }}", last.trim())
        }
        _ => format!("() => {{ {c} }}"),
    }
}

/// Modelin kısa/eski tarayıcı araç adlarını ve parametrelerini kurulu Playwright MCP (additionalProperties: false) şemasına çevirir.
pub(super) fn normalize_playwright_tool_call(tool: &str, args: &Value) -> (String, Value) {
    let mut map = args.as_object().cloned().unwrap_or_default();
    let trim_tool = tool.trim();

    let promote_target = |m: &mut serde_json::Map<String, Value>| {
        if !m.contains_key("target") {
            if let Some(v) = m.remove("ref").or_else(|| m.remove("selector")) {
                m.insert("target".to_string(), v);
            }
        } else {
            m.remove("ref");
            m.remove("selector");
        }
    };

    match trim_tool {
        "navigate" | "browser_navigate" => ("browser_navigate".to_string(), Value::Object(map)),
        "snapshot" | "browser_snapshot" => {
            promote_target(&mut map);
            ("browser_snapshot".to_string(), Value::Object(map))
        }
        "screenshot" | "browser_screenshot" | "browser_take_screenshot" => {
            promote_target(&mut map);
            if !map.contains_key("filename")
                && let Some(p) = map.remove("path") {
                    map.insert("filename".to_string(), p);
                }
            if !map.contains_key("scale") {
                map.insert("scale".to_string(), json!("css"));
            }
            map.remove("badges");
            ("browser_take_screenshot".to_string(), Value::Object(map))
        }
        "browser_console" | "browser_console_messages" => {
            if !map.contains_key("level") {
                map.insert("level".to_string(), json!("info"));
            }
            ("browser_console_messages".to_string(), Value::Object(map))
        }
        "browser_network" | "browser_network_requests" => {
            if !map.contains_key("static") {
                map.insert("static".to_string(), json!(false));
            }
            ("browser_network_requests".to_string(), Value::Object(map))
        }
        "browser_back" => ("browser_navigate_back".to_string(), json!({})),
        "browser_forward" => (
            "browser_evaluate".to_string(),
            json!({ "function": "() => { history.forward(); return location.href; }" }),
        ),
        "browser_reload" => (
            "browser_evaluate".to_string(),
            json!({ "function": "() => { location.reload(); return location.href; }" }),
        ),
        "browser_home" => {
            let url = map
                .get("url")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("about:blank");
            ("browser_navigate".to_string(), json!({ "url": url }))
        }
        "scroll" | "browser_scroll" => {
            let dy = map
                .get("deltaY")
                .or_else(|| map.get("delta_y"))
                .or_else(|| map.get("y"))
                .and_then(|v| v.as_f64())
                .unwrap_or(600.0);
            let dx = map
                .get("deltaX")
                .or_else(|| map.get("delta_x"))
                .or_else(|| map.get("x"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            (
                "browser_mouse_wheel".to_string(),
                json!({ "deltaX": dx, "deltaY": dy }),
            )
        }
        "eval" | "browser_eval" | "browser_evaluate" => {
            promote_target(&mut map);
            if !map.contains_key("function")
                && let Some(code_val) = map
                    .remove("code")
                    .or_else(|| map.remove("expression"))
                    .or_else(|| map.remove("script"))
                    && let Some(code) = code_val.as_str() {
                        map.insert("function".to_string(), json!(as_js_function(code)));
                    }
            ("browser_evaluate".to_string(), Value::Object(map))
        }
        "browser_select" | "browser_select_option" => {
            promote_target(&mut map);
            if !map.contains_key("values")
                && let Some(v) = map.remove("value").or_else(|| map.remove("label")) {
                    if let Some(s) = v.as_str() {
                        map.insert("values".to_string(), json!([s]));
                    } else if v.is_array() {
                        map.insert("values".to_string(), v);
                    }
                }
            ("browser_select_option".to_string(), Value::Object(map))
        }
        "browser_fill_form" => {
            if let Some(arr) = map.get_mut("fields").and_then(|v| v.as_array_mut()) {
                for item in arr.iter_mut() {
                    if let Some(obj) = item.as_object_mut() {
                        promote_target(obj);
                        // Alan türü listede yoksa ("number", "date") metin kutusu gibi doldurulur.
                        let known = ["textbox", "checkbox", "radio", "combobox", "slider"];
                        if !obj.get("type").and_then(Value::as_str).is_some_and(|t| known.contains(&t)) {
                            obj.insert("type".to_string(), json!("textbox"));
                        }
                    }
                }
            }
            ("browser_fill_form".to_string(), Value::Object(map))
        }
        "browser_drag" => {
            if !map.contains_key("startTarget")
                && let Some(v) = map.remove("startRef") {
                    map.insert("startTarget".to_string(), v);
                }
            if !map.contains_key("endTarget")
                && let Some(v) = map.remove("endRef") {
                    map.insert("endTarget".to_string(), v);
                }
            ("browser_drag".to_string(), Value::Object(map))
        }
        "browser_new_tab" => {
            let mut out = serde_json::Map::new();
            out.insert("action".to_string(), json!("new"));
            if let Some(url) = map.get("url").cloned() {
                out.insert("url".to_string(), url);
            }
            ("browser_tabs".to_string(), Value::Object(out))
        }
        "browser_switch_tab" => {
            let mut out = serde_json::Map::new();
            out.insert("action".to_string(), json!("select"));
            if let Some(idx) = map.get("index").or_else(|| map.get("id")).cloned() {
                out.insert("index".to_string(), idx);
            }
            ("browser_tabs".to_string(), Value::Object(out))
        }
        "browser_close_tab" => {
            let mut out = serde_json::Map::new();
            out.insert("action".to_string(), json!("close"));
            if let Some(idx) = map.get("index").or_else(|| map.get("id")).cloned() {
                out.insert("index".to_string(), idx);
            }
            ("browser_tabs".to_string(), Value::Object(out))
        }
        "browser_tabs" => {
            if !map.contains_key("action") {
                map.insert("action".to_string(), json!("list"));
            }
            ("browser_tabs".to_string(), Value::Object(map))
        }
        "click" | "browser_click" => {
            promote_target(&mut map);
            let has_target = map
                .get("target")
                .and_then(|v| v.as_str())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let xy = map
                .get("x")
                .and_then(|v| v.as_f64())
                .zip(map.get("y").and_then(|v| v.as_f64()));
            if !has_target
                && let Some((x, y)) = xy {
                    return (
                        "browser_mouse_click_xy".to_string(),
                        json!({ "x": x, "y": y }),
                    );
                }
            map.remove("x");
            map.remove("y");
            if let Some(txt) = map.remove("text")
                && !map.contains_key("element") {
                    map.insert("element".to_string(), txt);
                }
            ("browser_click".to_string(), Value::Object(map))
        }
        "browser_mouse_click_xy" => {
            map.remove("element");
            ("browser_mouse_click_xy".to_string(), Value::Object(map))
        }
        "type" | "browser_type" => {
            promote_target(&mut map);
            ("browser_type".to_string(), Value::Object(map))
        }
        "browser_hover" => {
            promote_target(&mut map);
            ("browser_hover".to_string(), Value::Object(map))
        }
        "browser_wait_for" => {
            if let Some(ms) = map.remove("timeout_ms").and_then(|v| v.as_f64())
                && !map.contains_key("time")
                    && !map.contains_key("text")
                    && !map.contains_key("textGone")
                {
                    let secs = (ms / 1000.0).clamp(0.1, 30.0);
                    map.insert("time".to_string(), json!(secs));
                }
            map.remove("selector");
            ("browser_wait_for".to_string(), Value::Object(map))
        }
        _ => (trim_tool.to_string(), Value::Object(map)),
    }
}

/// Playwright MCP'nin `--output-dir` ile diske yazdığı `- [Snapshot](...yml)` bağlantılarını
/// doğrudan metin olarak açar; böylece model tek çağrıda gerçek `[ref=eN]` ağacını görür.
pub(super) fn expand_playwright_snapshot_links(text: &str, out_dir: &std::path::Path) -> String {
    if !text.contains("[Snapshot](") {
        return text.to_string();
    }
    let canon_out = fs::canonicalize(out_dir).ok();
    // Playwright sayfada değişenleri de yazdıysa bütün ağaç ikinci kez verilmez.
    let only_changes = text.contains("\n### Snapshot changes since ");
    const MAX_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024;
    let mut out = String::with_capacity(text.len() + 1024);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("- [Snapshot](")
            .or_else(|| trimmed.strip_prefix("[Snapshot]("))
            && let Some(raw_path) = rest.strip_suffix(')')
            && let Some(ref canon_dir) = canon_out
        {
            // Playwright yolu kendi çalışma klasörüne göre yazar (`..\\..\\veri\\tarayici\\page-1.yml`). Yalnızca
            // dosya adı alınır ve hep out_dir içinden okunur; symlink ve .yml dışı dosya reddedilir.
            let raw_clean = raw_path.trim().rsplit(['/', '\\']).next().unwrap_or_default();
            let is_plain_name = !raw_clean.is_empty() && !raw_clean.contains("..") && !raw_clean.contains(':');
            let p = std::path::Path::new(raw_clean);
            let ext_ok = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_ascii_lowercase().as_str(), "yml" | "yaml"))
                .unwrap_or(false);
            if only_changes && is_plain_name && ext_ok {
                continue;
            }
            if is_plain_name
                && ext_ok
                && let Some(fname) = p.file_name()
            {
                let in_out = out_dir.join(fname);
                if let Ok(meta) = fs::symlink_metadata(&in_out)
                    && !meta.file_type().is_symlink()
                    && meta.is_file()
                    && let Ok(canon_file) = fs::canonicalize(&in_out)
                    && canon_file.starts_with(canon_dir)
                    && let Ok(f) = fs::File::open(&canon_file)
                {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    if f.take(MAX_SNAPSHOT_BYTES).read_to_end(&mut buf).is_ok() {
                        let content = String::from_utf8_lossy(&buf);
                        let (shown, note) = snapshot_outline::fit_snapshot(&content, 10_000);
                        out.push_str(shown.trim_end());
                        out.push('\n');
                        if let Some(note) = note {
                            out.push_str(&note);
                            out.push('\n');
                        }
                        continue;
                    }
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn prune_old_playwright_snapshots(out_dir: &std::path::Path) {
    let Ok(entries) = fs::read_dir(out_dir) else {
        return;
    };
    let mut ymls: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("yml") {
                let m = e.metadata().ok()?.modified().ok()?;
                Some((m, p))
            } else {
                None
            }
        })
        .collect();
    if ymls.len() <= 25 {
        return;
    }
    ymls.sort_by_key(|(m, _)| *m);
    let drop_n = ymls.len().saturating_sub(25);
    for (_, p) in ymls.into_iter().take(drop_n) {
        let _ = fs::remove_file(p);
    }
}

fn ensure_cdp_browser_ready(supervisor: &Arc<ProcessSupervisor>, data_dir: &std::path::Path) {
    if !port_open(9222) {
        let profile_dir = data_dir.join("veri").join("cdp-profile");
        let _ = minus_browser::launch_cdp_browser(supervisor, &profile_dir, 9222);
        for _ in 0..25 {
            if port_open(9222) {
                break;
            }
            std::thread::sleep(Duration::from_millis(160));
        }
    }
}

fn playwright_target(
    root: &std::path::Path,
    data_dir: &std::path::Path,
) -> Result<McpTarget, String> {
    let cli_js = root
        .join("araclar")
        .join("npm")
        .join("node_modules")
        .join("@playwright")
        .join("mcp")
        .join("cli.js");
    if !cli_js.is_file() {
        return Err(format!(
            "Hata: Playwright MCP kurulu değil ({}).",
            cli_js.display()
        ));
    }
    let out_dir = data_dir.join("veri").join("tarayici");
    let _ = fs::create_dir_all(&out_dir);
    let cli_s = cli_js.to_string_lossy().to_string();
    let out_s = out_dir.to_string_lossy().to_string();
    let cfg_path = data_dir.join("tarayici-ayar.json");
    let cfg_s = cfg_path.to_string_lossy().to_string();
    let mut pw_args: Vec<&str> = vec![
        cli_s.as_str(),
        "--cdp-endpoint",
        "http://127.0.0.1:9222",
        "--output-dir",
        out_s.as_str(),
        "--codegen",
        "none",
        "--block-service-workers",
        "--caps",
        "vision",
        "--console-level",
        "warning",
    ];
    if cfg_path.is_file() {
        pw_args.push("--config");
        pw_args.push(cfg_s.as_str());
    }
    Ok(McpTarget::stdio(&find_node_exe(), &pw_args))
}

/// Açık MCP oturumunu düşürür; tarayıcı ayarı ancak yeni oturumda geçerli olur.
pub(super) fn reset_playwright() -> usize {
    mcp_client::pool_reset(Some(PLAYWRIGHT.ns))
}

/// Son sayfa görüntüsünün boyu. Model resimdeki yeri 0-1000 ölçeğinde söyler, Playwright sayfa pikseli ister.
static PAGE_SHOT: Mutex<Option<std::collections::HashMap<String, (u32, u32)>>> = Mutex::new(None);

fn page_shots<T>(use_it: impl FnOnce(&mut std::collections::HashMap<String, (u32, u32)>) -> T) -> T {
    use_it(PAGE_SHOT.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

fn page_points(tool: &str, args: &mut Value, shot: Option<(u32, u32)>, scale: Scale) -> Result<(), String> {
    let fields: &[(&str, bool)] = match tool {
        "browser_mouse_click_xy" | "browser_mouse_move_xy" => &[("x", true), ("y", false)],
        "browser_mouse_drag_xy" => &[("startX", true), ("startY", false), ("endX", true), ("endY", false)],
        _ => return Ok(()),
    };
    let (w, h) = shot.ok_or("Hata: koordinatla tıklamadan önce browser_take_screenshot({}) ile sayfanın görünen kısmına bak; koordinat o resme göredir.")?;
    let corner = scale.corner((w, h));
    for (key, across) in fields {
        let v = desktop_native::number(args.get(*key)).ok_or_else(|| format!("Hata: {tool} için {key} gerekli."))?;
        let (side, max) = if *across { (w as f64, corner.0) } else { (h as f64, corner.1) };
        if !(0.0..=max).contains(&v) {
            return Err(format!("Hata: {key}={v} ölçeğin dışında; son sayfa görüntüsünün sol üstü (0, 0), sağ altı ({}, {}).", corner.0, corner.1));
        }
        args[*key] = json!((v * side / max).min(side - 1.0).round());
    }
    Ok(())
}

pub(super) fn call_playwright_mcp_persistent(
    supervisor: &Arc<ProcessSupervisor>,
    root: &std::path::Path,
    data_dir: &std::path::Path,
    who: &Caller,
    tool: &str,
    args: &Value,
) -> String {
    let _turn = PLAYWRIGHT.turn();
    let (norm_tool, mut norm_args) = normalize_playwright_tool_call(tool, args);
    let shot = page_shots(|all| all.get(&who.chat).copied());
    if let Err(e) = page_points(&norm_tool, &mut norm_args, shot, who.scale()) {
        return e;
    }
    let out_dir = data_dir.join("veri").join("tarayici");

    // Tek oturumlu headless CDP (:9222) garanti et — ayrı masaüstü Chrome penceresi açma!
    ensure_cdp_browser_ready(supervisor, data_dir);
    crate::v4::extras::record_live_browser_action(&norm_tool, &norm_args);

    let explicit_save = norm_args
        .get("filename")
        .or_else(|| norm_args.get("path"))
        .and_then(|v| v.as_str());

    let target = match playwright_target(root, data_dir) {
        Ok(target) => target,
        Err(msg) => return msg,
    };
    let run = || PLAYWRIGHT.call(&target, &norm_tool, norm_args.clone()).and_then(|val| {
        let text = mcp_content_text(&FileHome::new(root, Some(&who.chat)), &val, explicit_save, "tarayici", BROWSER_IMAGE_LABEL);
        if is_error_result(&val) { Err(text) } else { Ok(text) }
    });
    let mut result = run();
    // Yalnızca tarayıcı önceden kapanmışsa yinelenir; yarıda kopan işlem yapılmış olabilir.
    let unreachable = ["Target closed", "Target page, context or browser has been closed", "ECONNREFUSED"];
    if result.as_ref().is_err_and(|e| unreachable.iter().any(|sign| e.contains(sign))) {
        reset_playwright();
        ensure_cdp_browser_ready(supervisor, data_dir);
        result = run();
    }
    // Açık sekme gezinmeyi kesebiliyor; adres yeni sekmede açılır.
    if norm_tool == "browser_navigate" && result.as_ref().is_err_and(|e| e.contains("ERR_ABORTED")) {
        let open = json!({ "action": "new", "url": norm_args["url"] });
        if let Ok(val) = PLAYWRIGHT.call(&target, "browser_tabs", open)
            && !is_error_result(&val)
        {
            result = Ok(mcp_content_text(&FileHome::new(root, Some(&who.chat)), &val, None, "tarayici", BROWSER_IMAGE_LABEL));
        }
    }
    if norm_tool == "browser_close" {
        reset_playwright();
    }
    let error = result.is_err();
    if let Ok(text) = &result
        && norm_tool == "browser_take_screenshot"
    {
        // Bütün sayfanın ya da tek öğenin resmindeki yer, görünen sayfadaki yer değildir.
        let of_view = !desktop_native::flag(&norm_args, "fullPage") && norm_args.get("target").is_none();
        let saved = text.rsplit_once("](").and_then(|(_, rest)| Some(&rest[..rest.rfind(')')?]));
        let size = saved.filter(|_| of_view).and_then(|p| image::image_dimensions(p).ok());
        page_shots(|all| match size {
            Some(size) => drop(all.insert(who.chat.clone(), size)),
            None => drop(all.remove(&who.chat)),
        });
    } else if matches!(norm_tool.as_str(), "browser_resize" | "browser_tabs" | "browser_close") {
        // Tarayıcı sohbetler arasında ortaktır: pencere ya da sekme değişince hiçbir eski görüntü geçerli değildir.
        page_shots(|all| all.clear());
    }
    let text = expand_playwright_snapshot_links(&result.unwrap_or_else(|e| e), &out_dir);
    prune_old_playwright_snapshots(&out_dir);
    let mut text = cut_keeping_images(&text);
    if text.trim().is_empty() {
        text = "Yapıldı; araç başka bilgi vermedi. Sayfanın yeni hâli için browser_snapshot({}).".to_string();
    }
    if error {
        return format!("Playwright aracı hatası ({norm_tool}): {text}");
    }
    match page_shots(|all| all.get(&who.chat).copied()).filter(|_| norm_tool == "browser_take_screenshot") {
        Some(size) => {
            let (w, h) = who.scale().corner(size);
            format!("{text}\nKoordinatlar bu resme göre: sol üst (0, 0), sağ alt ({w}, {h}).")
        }
        None => text,
    }
}

#[derive(Clone, Debug)]
pub(super) struct ToolExecResult {
    pub(super) stdout: String,
    pub(super) stderr: String,
    pub(super) exit_code: Option<i32>,
    pub(super) is_error: bool,
    pub(super) duration_ms: u64,
    pub(super) combined: String,
    pub(super) cached: bool,
    /// Aracın dosyalara yaptıkları (`file_changes.rs`); yalnız arayüze gider, modele verilmez.
    pub(super) file_changes: Vec<Value>,
}

impl ToolExecResult {
    pub(super) fn error_only(msg: String, duration_ms: u64) -> Self {
        Self {
            stdout: String::new(),
            stderr: msg.clone(),
            exit_code: Some(1),
            is_error: true,
            duration_ms,
            combined: msg,
            cached: false,
            file_changes: Vec::new(),
        }
    }

    /// Sonucu metninden tahmin etmeden başarılı sayar (`Result` döndüren çağrılar için).
    pub(super) fn success(txt: String, duration_ms: u64) -> Self {
        Self {
            stdout: txt.clone(),
            stderr: String::new(),
            exit_code: Some(0),
            is_error: false,
            duration_ms,
            combined: txt,
            cached: false,
            file_changes: Vec::new(),
        }
    }

    pub(super) fn from_cached_text(txt: String, duration_ms: u64) -> Self {
        let mut r = Self::from_text(txt, duration_ms);
        r.cached = true;
        r
    }

    pub(super) fn from_text(txt: String, duration_ms: u64) -> Self {
        let trimmed = txt.trim_start();
        let is_err = trimmed.starts_with("Hata:")
            || trimmed.starts_with("Error:")
            || trimmed.starts_with("ERROR:")
            || trimmed.starts_with("Okuma hatası")
            || trimmed.starts_with("Yazma hatası")
            || trimmed.starts_with("Güvenlik engeli")
            || trimmed.starts_with("Bağlantı hatası")
            || trimmed.starts_with("Sayfa okuma hatası")
            || trimmed.starts_with("Unity MCP hatası")
            || trimmed.starts_with("Playwright aracı hatası")
            || trimmed.starts_with("Playwright MCP başlatma hatası")
            || trimmed.starts_with("Terminator hatası")
            || trimmed.starts_with("Terminator MCP hatası")
            || trimmed.starts_with("Sculta hatası")
            || trimmed.starts_with("AST hatası")
            || trimmed.starts_with("Beceri hatası")
            || trimmed.starts_with("Beceri yazma hatası")
            || trimmed.starts_with("Dizin okuma hatası")
            || trimmed.starts_with("Düzenleme hatası")
            || trimmed.starts_with("Tarayıcı açma hatası")
            || trimmed.starts_with("RAG hatası")
            || trimmed.starts_with("Araç hatası")
            || trimmed.starts_with("Çalıştırma hatası");
        Self {
            stdout: if is_err { String::new() } else { txt.clone() },
            stderr: if is_err { txt.clone() } else { String::new() },
            exit_code: Some(if is_err { 1 } else { 0 }),
            is_error: is_err,
            duration_ms,
            combined: txt,
            cached: false,
            file_changes: Vec::new(),
        }
    }
}

#[cfg(test)]
mod desktop_bridge_tests {
    use super::*;

    #[test]
    fn parses_key_combos_both_plus_and_brace_syntax() {
        assert_eq!(parse_key_combo_vks("Win+E"), Some(vec![0x5B, b'E']));
        assert_eq!(parse_key_combo_vks("{Win}e"), Some(vec![0x5B, b'E']));
        assert_eq!(parse_key_combo_vks("Alt+D"), Some(vec![0x12, b'D']));
        assert_eq!(parse_key_combo_vks("Ctrl+Shift+N"), Some(vec![0x11, 0x10, b'N']));
        assert_eq!(parse_key_combo_vks("Enter"), Some(vec![0x0D]));
        assert_eq!(parse_key_combo_vks("Escape"), Some(vec![0x1B]));
        assert_eq!(parse_key_combo_vks(""), None);
        assert_eq!(parse_key_combo_vks("Ctrl++"), Some(vec![0x11, 0xBB]));
        assert_eq!(parse_key_combo_vks("Ctrl+-"), Some(vec![0x11, 0xBD]));
        assert_eq!(parse_key_combo_vks("+"), Some(vec![0xBB]));
        assert_eq!(parse_key_combo_vks("F13"), Some(vec![0x7C]));
        assert_eq!(parse_key_combo_vks("Ctrl+ArrowLeft"), Some(vec![0x11, 0x25]));
        assert_eq!(parse_key_combo_vks("merhaba"), None);
    }

    #[test]
    fn page_coordinates_follow_the_last_page_picture() {
        let mut args = json!({ "x": 500, "y": "1000" });
        page_points("browser_mouse_click_xy", &mut args, Some((1280, 720)), Scale::Thousand).unwrap();
        let mut pixel = json!({ "x": 1200, "y": 700 });
        page_points("browser_mouse_click_xy", &mut pixel, Some((1280, 720)), Scale::Pixel).unwrap();
        assert_eq!(pixel, json!({ "x": 1200.0, "y": 700.0 }));
        assert_eq!(args, json!({ "x": 640.0, "y": 719.0 }));
        assert!(page_points("browser_mouse_click_xy", &mut json!({ "x": 5, "y": 5 }), None, Scale::Thousand).unwrap_err().contains("browser_take_screenshot"));
        assert!(page_points("browser_mouse_click_xy", &mut json!({ "x": 1100, "y": 5 }), Some((1280, 720)), Scale::Thousand).unwrap_err().contains("(1000, 1000)"));
        let mut other = json!({ "deltaY": 5000 });
        page_points("browser_mouse_wheel", &mut other, None, Scale::Thousand).unwrap();
        assert_eq!(other["deltaY"], 5000);
    }

    /// Gerçek Chrome ve Playwright MCP ister: `MINUS_CANLI_TARAYICI`, içinde `araclar/npm` olan Minus klasörüdür.
    #[test]
    #[ignore = "gerçek tarayıcı ister"]
    fn live_browser_reads_clicks_types_and_shows_pictures() {
        use std::io::{Read, Write};
        let root = std::path::PathBuf::from(std::env::var("MINUS_CANLI_TARAYICI").expect("MINUS_CANLI_TARAYICI"));
        let data = std::env::temp_dir().join(format!("minus_canli_{}", std::process::id()));
        let page = "<!doctype html><meta charset=utf-8><title>Deneme</title><style>body{margin:0;height:3000px}#b{position:absolute;left:600px;top:300px;width:120px;height:60px}</style>\
            <input id=ad aria-label=Ad><select id=s aria-label=Renk><option>Mavi<option>Yeşil</select><input type=checkbox id=c aria-label=Onay><button id=b onclick=\"window.n=(window.n||0)+1;document.title='Tık '+window.n\">Gönder</button>\
            <button id=d onclick=\"document.title='soru '+confirm('Emin misin?')\">Sor</button><a href='/iki'>İkinci</a><p id=p></p><script>setTimeout(()=>p.textContent='GEÇ GELEN',800);console.warn('uyarı metni')</script>";
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || for stream in server.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.read(&mut [0u8; 4096]);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        });
        let supervisor = Arc::new(ProcessSupervisor::new());
        let who = Caller { chat: "a".into(), model: "m".into(), data_dir: data.clone() };
        let mut wrong = Vec::new();
        let mut call = |tool: &str, args: Value, want: &str| {
            let t = std::time::Instant::now();
            let out = call_playwright_mcp_persistent(&supervisor, &root, &data, &who, tool, &args);
            eprintln!("== {tool} {args} [{} ms]\n{}", t.elapsed().as_millis(), truncate_utf8_chars(&out, 900));
            if !out.contains(want) {
                wrong.push(format!("{tool} {args}: '{want}' yok"));
            }
            out
        };
        call("browser_navigate", json!({ "url": url }), "[ref=");
        let tree = call("browser_snapshot", json!({}), "[ref=");
        let id = |name: &str| tree.lines().find(|l| l.contains(name)).and_then(|l| l.split("[ref=").nth(1)).and_then(|l| l.split(']').next()).unwrap_or("yok").to_string();
        call("browser_type", json!({ "ref": id("Ad"), "text": "Şığ çö", "element": "Ad" }), "Yapıldı");
        call("browser_evaluate", json!({ "code": "document.querySelector('#ad').value" }), "Şığ çö");
        call("browser_evaluate", json!({ "code": "const a = 20;\na + 22" }), "42");
        call("browser_evaluate", json!({ "function": "el => el.id", "target": id("Gönder"), "element": "Gönder" }), "\"b\"");
        call("browser_click", json!({ "target": id("Gönder"), "element": "Gönder" }), "Tık 1");
        call("browser_select_option", json!({ "target": id("Renk"), "values": ["Yeşil"] }), "");
        call("browser_evaluate", json!({ "code": "document.querySelector('#s').value" }), "Yeşil");
        call("browser_fill_form", json!({ "fields": [{ "target": id("Ad"), "name": "Ad", "type": "textbox", "value": "Yeni" }, { "target": id("Onay"), "name": "Onay", "type": "checkbox", "value": "true" }] }), "");
        call("browser_evaluate", json!({ "code": "[ad.value, c.checked].join()" }), "Yeni,true");
        call("browser_mouse_click_xy", json!({ "x": 500, "y": 400 }), "browser_take_screenshot");
        let shot = call("browser_take_screenshot", json!({}), BROWSER_IMAGE_LABEL);
        let path = shot.split_once("](").map(|(_, r)| r.lines().next().unwrap().trim_end_matches(')').to_string()).unwrap_or_default();
        let (w, h) = image::image_dimensions(&path).unwrap_or((1, 1));
        call("browser_mouse_click_xy", json!({ "x": 660000 / w, "y": 330000 / h }), "");
        call("browser_evaluate", json!({ "code": "document.title" }), "Tık 2");
        call("browser_scroll", json!({ "deltaY": 700 }), "");
        call("browser_wait_for", json!({ "text": "GEÇ GELEN" }), "");
        call("browser_evaluate", json!({ "code": "window.scrollY > 300" }), "true");
        call("browser_console", json!({ "level": "warning" }), "uyarı metni");
        call("browser_network", json!({}), "");
        call("browser_take_screenshot", json!({ "fullPage": true }), BROWSER_IMAGE_LABEL);
        call("browser_mouse_click_xy", json!({ "x": 5, "y": 5 }), "browser_take_screenshot");
        call("browser_press_key", json!({ "key": "Home" }), "");
        call("browser_find", json!({ "text": "Sor" }), "Sor");
        call("browser_hover", json!({ "target": id("Gönder") }), "");
        call("browser_click", json!({ "target": id("Sor") }), "");
        call("browser_handle_dialog", json!({ "accept": true }), "soru true");
        call("browser_new_tab", json!({ "url": url }), "");
        call("browser_tabs", json!({}), "1");
        call("browser_switch_tab", json!({ "index": 0 }), "");
        call("browser_close_tab", json!({ "index": 1 }), "");
        call("browser_resize", json!({ "width": 1000, "height": 700 }), "");
        call("browser_reload", json!({}), "");
        call("browser_navigate", json!({ "url": format!("{url}iki") }), "iki");
        call("browser_back", json!({}), "");
        call("browser_forward", json!({}), "");
        call("browser_evaluate", json!({ "code": "location.pathname" }), "/iki");
        call("browser_click", json!({ "target": "e9999" }), "Playwright aracı hatası");
        call("browser_close", json!({}), "");
        reset_playwright();
        let _ = std::fs::remove_dir_all(&data);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn normalizes_playwright_aliases_and_required_fields() {
        let (t, a) = normalize_playwright_tool_call("browser_screenshot", &json!({"path": "a.png", "badges": true}));
        assert_eq!(t, "browser_take_screenshot");
        assert_eq!(a["filename"], "a.png");
        assert_eq!(a["scale"], "css");
        assert!(a.get("badges").is_none());

        let (t, a) = normalize_playwright_tool_call("browser_console", &json!({}));
        assert_eq!(t, "browser_console_messages");
        assert_eq!(a["level"], "info");

        let (t, a) = normalize_playwright_tool_call("browser_network", &json!({}));
        assert_eq!(t, "browser_network_requests");
        assert_eq!(a["static"], false);

        let fields = json!({ "fields": [{ "target": "e1", "type": "number", "value": "3" }, { "target": "e2", "type": "checkbox", "value": "true" }] });
        let (_, a) = normalize_playwright_tool_call("browser_fill_form", &fields);
        assert_eq!((&a["fields"][0]["type"], &a["fields"][1]["type"]), (&json!("textbox"), &json!("checkbox")));
        let (t, _) = normalize_playwright_tool_call("browser_back", &json!({}));
        assert_eq!(t, "browser_navigate_back");

        let (t, a) = normalize_playwright_tool_call("browser_eval", &json!({"code": "document.title"}));
        assert_eq!(t, "browser_evaluate");
        assert_eq!(a["function"], "() => (document.title)");
        for (code, want) in [
            ("(1 + 2)", "() => ((1 + 2))"),
            ("functionName()", "() => (functionName())"),
            ("el => el.value", "el => el.value"),
            ("(a, b) => a", "(a, b) => a"),
            ("async () => { await x(); }", "async () => { await x(); }"),
            ("document.title;", "() => (document.title)"),
            ("const a = 1; a + 1", "() => { const a = 1; return (a + 1); }"),
            ("const a = f();\nreturn a;", "() => { const a = f();\nreturn a; }"),
            ("window.scrollTo(0, 5); document.title", "() => { window.scrollTo(0, 5); return (document.title); }"),
        ] {
            assert_eq!(normalize_playwright_tool_call("browser_evaluate", &json!({ "code": code })).1["function"], want, "{code}");
        }

        let (t, a) = normalize_playwright_tool_call("browser_scroll", &json!({"deltaY": 500}));
        assert_eq!(t, "browser_mouse_wheel");
        assert_eq!(a, json!({"deltaX": 0.0, "deltaY": 500.0}));

        let (t, a) = normalize_playwright_tool_call("browser_select", &json!({"ref": "e4", "value": "TR"}));
        assert_eq!(t, "browser_select_option");
        assert_eq!(a["target"], "e4");
        assert!(a.get("ref").is_none());
        assert_eq!(a["values"], json!(["TR"]));

        let (t, a) = normalize_playwright_tool_call(
            "browser_fill_form",
            &json!({"fields": [{"ref": "e2", "name": "Ad", "type": "textbox", "value": "Ali"}]}),
        );
        assert_eq!(t, "browser_fill_form");
        assert_eq!(a["fields"][0]["target"], "e2");
        assert!(a["fields"][0].get("ref").is_none());

        let (t, a) = normalize_playwright_tool_call("browser_tabs", &json!({}));
        assert_eq!(t, "browser_tabs");
        assert_eq!(a["action"], "list");

        let (t, a) = normalize_playwright_tool_call("browser_switch_tab", &json!({"id": 2}));
        assert_eq!(t, "browser_tabs");
        assert_eq!(a, json!({"action": "select", "index": 2}));

        let (t, a) = normalize_playwright_tool_call("browser_click", &json!({"ref": "e12"}));
        assert_eq!(t, "browser_click");
        assert_eq!(a["target"], "e12");
        assert!(a.get("ref").is_none());

        let (t, a) = normalize_playwright_tool_call("browser_click", &json!({"x": 240, "y": 180}));
        assert_eq!(t, "browser_mouse_click_xy");
        assert_eq!(a, json!({"x": 240.0, "y": 180.0}));

        let (t, a) = normalize_playwright_tool_call("browser_wait_for", &json!({"timeout_ms": 2500}));
        assert_eq!(t, "browser_wait_for");
        assert_eq!(a["time"], 2.5);
        assert!(a.get("timeout_ms").is_none());

        // Snapshot .yml satır içi açıcı testi
        let tmp_dir = std::env::temp_dir().join(format!("minus_snap_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp_dir);
        let yml = tmp_dir.join("page-test.yml");
        let _ = fs::write(&yml, "- button \"Gonder\" [ref=e7]\n");
        let raw = "### Snapshot r1\n- [Snapshot](page-test.yml)".to_string();
        let exp = expand_playwright_snapshot_links(&raw, &tmp_dir);
        let _ = fs::remove_dir_all(&tmp_dir);
        assert!(exp.contains("[ref=e7]"), "expanded: {exp}");

        let err_res = ToolExecResult::from_text("Playwright aracı hatası (browser_click): timeout".into(), 10);
        assert!(err_res.is_error);
    }

    #[cfg(windows)]
    #[test]
    fn native_gdi_wic_png_roundtrip_is_pixel_exact() {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::GENERIC_READ;
        use windows::Win32::Graphics::Imaging::*;
        use windows::Win32::System::Com::*;

        // Hem çift (128x96) hem tek genişlikli (127x95) görüntülerle stride/çizgilenme ve kanal sırası testi
        for (w, h) in [(128u32, 96u32), (127u32, 95u32)] {
            let mut bgra = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    let b = ((x * 3 + y * 5) & 0xFF) as u8;
                    let g = ((x * 7 + y * 2) & 0xFF) as u8;
                    let r = ((x * 11 + y * 13) & 0xFF) as u8;
                    bgra.extend_from_slice(&[b, g, r, 255]);
                }
            }

            let tmp_png = std::env::temp_dir().join(format!(
                "minus_wic_roundtrip_{}x{}_{}.png",
                w,
                h,
                std::process::id()
            ));
            win_native::encode_bgra_to_png_wic(&tmp_png, w, h, &bgra)
                .expect("WIC PNG encode başarısız");
            assert_eq!(image::image_dimensions(&tmp_png).unwrap(), (w, h));

            // WIC decoder ile geri okuyup piksel piksel doğrula
            let wide: Vec<u16> = tmp_png
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let decoded = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let factory: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                        .expect("WIC factory");
                let decoder = factory
                    .CreateDecoderFromFilename(
                        PCWSTR(wide.as_ptr()),
                        None,
                        GENERIC_READ,
                        WICDecodeMetadataCacheOnLoad,
                    )
                    .expect("WIC decoder");
                let frame = decoder.GetFrame(0).expect("WIC frame 0");
                let converter = factory.CreateFormatConverter().expect("WIC converter");
                converter
                    .Initialize(
                        &frame,
                        &GUID_WICPixelFormat32bppBGRA,
                        WICBitmapDitherTypeNone,
                        None,
                        0.0,
                        WICBitmapPaletteTypeCustom,
                    )
                    .expect("WIC converter init");
                let mut out = vec![0u8; (w * h * 4) as usize];
                converter
                    .CopyPixels(std::ptr::null(), w * 4, &mut out)
                    .expect("WIC CopyPixels");
                out
            };

            let _ = std::fs::remove_file(&tmp_png);
            assert_eq!(
                decoded, bgra,
                "WIC PNG round-trip piksel uyuşmazlığı ({w}x{h})"
            );
        }

        let (all, _, _, sw, sh) = win_native::grab_screen(None).expect("ekran okunamadı");
        assert_eq!(all.len(), (sw * sh * 4) as usize);
        let (part, x, y, w, h) = win_native::grab_screen(Some((3, 5, 160, 120))).unwrap();
        assert_eq!((x, y, w, h, part.len()), (3, 5, 160, 120, 160 * 120 * 4));
    }

    #[test]
    fn mcp_output_path_blocks_escape_and_sensitive_dirs() {
        let root = std::env::temp_dir().join(format!("minus_mcp_root_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&root);
        let home = FileHome::new(&root, Some("s1"));
        let chat = root.join("calismalar").join("sohbetler").join("s1");
        let placed = |p: Option<&str>| resolve_safe_mcp_output_path(&home, p, "def.png".into()).unwrap();
        // Her resim sohbetin klasöründe kalır; `calismalar` köküne yazılmak istenen de oraya gider.
        assert_eq!(placed(None), chat.join("medya").join("def.png"));
        assert_eq!(placed(Some("ekran.png")), chat.join("ekran.png"));
        assert_eq!(placed(Some("calismalar/medya/a.png")), chat.join("medya").join("a.png"));
        assert_eq!(placed(Some(&root.join("calismalar").join("b.png").to_string_lossy())), chat.join("b.png"));
        assert_eq!(placed(Some("calismalar/sohbetler/s1/c.png")), chat.join("c.png"));

        // Geçerli göreli yol çalışma alanı altında kabul edilmeli
        let ok_rel = resolve_safe_mcp_output_path(&home, Some("calismalar/out.png"), "def.png".into());
        assert!(ok_rel.is_ok(), "expected relative path inside root to succeed: {ok_rel:?}");

        // '..' içeren yol engellenmeli
        let bad_trav = resolve_safe_mcp_output_path(&home, Some("../escape.png"), "def.png".into());
        assert!(bad_trav.is_err());

        // Çalışma alanı / temp dışındaki mutlak yol engellenmeli
        let bad_abs = resolve_safe_mcp_output_path(&home, Some(r"C:\Windows\Temp\evil.png"), "def.png".into());
        assert!(bad_abs.is_err());

        // Hassas klasör/dosya engellenmeli
        let bad_secret = resolve_safe_mcp_output_path(&home, Some("ajan-ayar/token.txt"), "def.png".into());
        assert!(bad_secret.is_err());
        let bad_git = resolve_safe_mcp_output_path(&home, Some(".git/config"), "def.png".into());
        assert!(bad_git.is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn capture_region_clamping_handles_overflow_and_buffer_cap() {
        // i32::MAX taşma girişimi paniklemeden kırpılmalı
        let res = win_native::compute_clamped_capture_region(0, 0, 1920, 1080, Some((100, 100, i32::MAX, i32::MAX)));
        let (vx, vy, w, h, bytes) = res.expect("saturating clamp should succeed");
        assert_eq!((vx, vy, w, h), (100, 100, 1820, 980));
        assert_eq!(bytes, 1820 * 980 * 4);

        // Negatif veya sıfır boyut reddedilmeli
        assert!(win_native::compute_clamped_capture_region(0, 0, 1920, 1080, Some((0, 0, -50, 100))).is_err());

        // 128 MiB sınırı aşan sahte dev sanal ekran reddedilmeli
        assert!(win_native::compute_clamped_capture_region(0, 0, 20000, 20000, None).is_err());
    }

    #[test]
    fn expand_playwright_snapshot_links_blocks_arbitrary_local_file_read() {
        let base = std::env::temp_dir().join(format!("minus_pw_snap_p0_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let out_dir = base.join("snaps");
        let outside = base.join("outside");
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let secret_file = outside.join("secret.yml");
        std::fs::write(&secret_file, "TOP_SECRET_VALUE: do_not_leak").unwrap();
        let valid_snap = out_dir.join("page.yml");
        std::fs::write(&valid_snap, "- button \"OK\" [ref=e1]").unwrap();

        let abs_input = format!("- [Snapshot]({})", secret_file.display());
        let abs_out = expand_playwright_snapshot_links(&abs_input, &out_dir);
        assert!(!abs_out.contains("TOP_SECRET_VALUE"), "Mutlak dış dosya okunmamalı: {abs_out}");

        let trav_input = "- [Snapshot](../outside/secret.yml)";
        let trav_out = expand_playwright_snapshot_links(trav_input, &out_dir);
        assert!(!trav_out.contains("TOP_SECRET_VALUE"), "Traversal dış dosya okunmamalı: {trav_out}");

        let ok_out = expand_playwright_snapshot_links("- [Snapshot](page.yml)", &out_dir);
        assert!(ok_out.contains("[ref=e1]"), "Geçerli snap dosyası genişletilmeli: {ok_out}");

        // Playwright'ın gerçekte yazdığı biçim: çalışma klasörüne göre ya da tam yol, dosya out_dir içinde
        for link in ["../../veri/snaps/page.yml", "..\\..\\veri\\snaps\\page.yml", "C:\\veri\\snaps\\page.yml"] {
            let out = expand_playwright_snapshot_links(&format!("### Snapshot r1\n- [Snapshot]({link})"), &out_dir);
            assert!(out.contains("[ref=e1]") && !out.contains("page.yml"), "{link}: {out}");
        }
        let changed = expand_playwright_snapshot_links("### Snapshot r2\n- [Snapshot](../snaps/page.yml)\n### Snapshot changes since r1\n- None", &out_dir);
        assert!(!changed.contains("[ref=e1]") && !changed.contains("page.yml") && changed.contains("- None"), "{changed}");

        // NTFS ADS, yanlış uzantı ve dizin reddi
        std::fs::write(out_dir.join("secret.txt"), "PLAIN_SECRET").unwrap();
        let _ = std::fs::create_dir_all(out_dir.join("dir.yml"));
        assert!(!expand_playwright_snapshot_links("- [Snapshot](page.yml:ads)", &out_dir).contains("[ref=e1]"));
        assert!(!expand_playwright_snapshot_links("- [Snapshot](secret.txt)", &out_dir).contains("PLAIN_SECRET"));
        assert!(expand_playwright_snapshot_links("- [Snapshot](dir.yml)", &out_dir).contains("[Snapshot](dir.yml)"));

        // 256 KiB üstü büyük snapshot dosyası sınırlanmalı (bellek/bağlam şişmesi önlemi)
        let big = format!("- button \"START\" [ref=e0]\n{}", "X".repeat(300 * 1024));
        std::fs::write(out_dir.join("big.yml"), big).unwrap();
        let big_out = expand_playwright_snapshot_links("- [Snapshot](big.yml)", &out_dir);
        assert!(big_out.contains("START"));
        assert!(big_out.len() < 20_000, "Büyük snapshot kesilmeli, len={}", big_out.len());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn validate_explorer_target_dir_blocks_flags_unc_uris_and_protected_paths() {
        use super::validate_explorer_target_dir;
        assert_eq!(validate_explorer_target_dir(None).unwrap(), "shell:MyComputerFolder");
        assert!(validate_explorer_target_dir(Some("/select,C:\\Windows")).is_err());
        assert!(validate_explorer_target_dir(Some("-flag")).is_err());
        assert!(validate_explorer_target_dir(Some(r"\\evil-server\share")).is_err());
        assert!(validate_explorer_target_dir(Some("ms-msdt:id")).is_err());
        assert!(validate_explorer_target_dir(Some("http://127.0.0.1:8765")).is_err());
        assert!(validate_explorer_target_dir(Some(r"C:\Windows\System32")).is_err());
    }
}

