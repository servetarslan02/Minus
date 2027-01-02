//! Masaüstü işlemini seçip yürütür.

use super::*;

pub(super) const FIRST_CHANGE: Duration = Duration::from_millis(1000);

pub(super) const QUIET: Duration = Duration::from_millis(70);

pub(super) const SETTLE_MAX: Duration = Duration::from_millis(800);

/// Bir adımın yaptığı iş.
pub(super) struct Done {
    pub(super) text: String,
    /// Farenin dokunduğu yer; değişiklik yalnız burada kaldıysa asıl sonuç biraz daha beklenir.
    pub(super) point: Option<(i32, i32)>,
    /// Ekranı değiştirir: sonucu durulmuş görüntüyle verilir.
    pub(super) acts: bool,
    /// İşlemden önceki ekran. Yoksa değişiklik beklenmez, yalnızca son görüntü verilir.
    pub(super) before: Option<Frame>,
}

impl Done {
    pub(super) fn told(text: String) -> Self {
        Self { text, point: None, acts: false, before: None }
    }
}

pub(super) enum Fail {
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

pub(super) type Step = Result<Done, Fail>;

pub(in crate::server) fn run(home: &FileHome, caller: &Caller, tool: &str, args: &Value) -> Option<String> {
    let _turn = TURN.locked();
    *WHO.locked() = Some(caller.clone());
    crate::window::show_pc_use(&caller.chat);
    // Ölçekli ekranda (%125, %150) bütün koordinatlar gerçek piksel olsun.
    let old_dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let out = answer(home, tool, args);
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

pub(super) fn answer(home: &FileHome, tool: &str, args: &Value) -> Option<String> {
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
        Err(Fail::Unknown) => Some(format!("Hata: '{tool}' masaüstü aracı yok. Kullanılabilenler: capture_screenshot, get_window_tree, get_applications_and_windows_list, open_application, activate_element, click_element, type_into_element, set_value, press_key_global, scroll_element, mouse_drag, wait_for_element, wait_for_change, set_coordinate_scale, execute_sequence.")),
        Err(Fail::Moved) => Some(match show_result(home, None) {
            Ok(picture) => format!("Tıklanmadı: bu yer, sana gösterilen görüntüden sonra değişmiş. Yeni görüntüye göre karar ver.\n\n{picture}"),
            Err(e) => format!("Hata: hedef değişmiş, tıklanmadı; yeni görüntü alınamadı: {e}"),
        }),
        Err(Fail::Say(e)) => Some(format!("Hata: {e}")),
    }
}

pub(super) fn cancelled(args: &Value) -> bool {
    args.get("_task_id").and_then(Value::as_str).is_some_and(|id| crate::v4::system::global_tool_tasks().is_cancelled(id))
}

pub(super) fn perform(tool: &str, args: &Value, check_target: bool) -> Step {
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

pub(super) fn finish(home: &FileHome, done: Done, started: Instant, since: Option<Duration>) -> String {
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
pub(super) fn sequence(home: &FileHome, args: &Value) -> String {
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
