//! Hazır köprüler: masaüstü ve Sculta.

use super::*;

/// Masaüstü ve tarayıcı tektir: aynı köprünün çağrıları sırayla yürür.
pub(super) struct Bridge {
    pub(super) ns: &'static str,
    pub(super) turn: Mutex<()>,
    used: Mutex<Option<std::time::Instant>>,
}

impl Bridge {
    pub(super) const fn new(ns: &'static str) -> Self {
        Self { ns, turn: Mutex::new(()), used: Mutex::new(None) }
    }

    pub(super) fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        let turn = self.turn.locked();
        *self.used.locked() = Some(std::time::Instant::now());
        turn
    }

    pub(super) fn call(&self, target: &McpTarget, tool: &str, args: Value) -> Result<Value, String> {
        mcp_client::call_tool_blocking(self.ns, target, tool, args).map_err(|e| e.to_string())
    }
}

/// Modele gösterilecek ekran ve sayfa görüntülerinin bağlantı adı; `tool_runner.rs` bunları resim olarak ekler.
pub(in super::super) const SCREEN_IMAGE_LABEL: &str = "Ekran Görüntüsü";

pub(in super::super) const BROWSER_IMAGE_LABEL: &str = "Tarayıcı Ekran Görüntüsü";

pub(in super::super) const SCULTA_IMAGE_LABEL: &str = "Sculta 3B Görsel";

pub(super) static SCULTA: Bridge = Bridge::new("minus:sculta");

pub(super) static PLAYWRIGHT: Bridge = Bridge::new("minus:playwright");

/// Masaüstü araçları Windows üzerinden doğrudan yapılır.
pub(in super::super) fn call_desktop_tool(root: &std::path::Path, who: &Caller, tool: &str, args: &Value) -> String {
    let home = FileHome::new(root, Some(&who.chat));
    desktop_native::run(&home, who, tool, args).unwrap_or_else(|| format!("Hata: '{tool}' yalnızca Windows'ta çalışır."))
}

pub(in super::super) fn call_sculta_mcp_persistent(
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

/// Bu kadar süre kullanılmayan tarayıcı otomasyonu (Node ve görünmez Chrome, yaklaşık 500 MB) kapatılır. Sonraki
/// çağrı onu yeniden açar; çerezler profil klasöründe kaldığı için oturumlar açık kalır.
const BROWSER_IDLE: Duration = Duration::from_secs(600);

/// Boşta kalan tarayıcı otomasyonunu kapatır; süren bir çağrı varsa dokunmaz.
pub(in super::super) fn close_idle_browser(supervisor: &ProcessSupervisor) -> bool {
    let Ok(_turn) = PLAYWRIGHT.turn.try_lock() else { return false };
    let mut used = PLAYWRIGHT.used.locked();
    if !used.is_some_and(|at| at.elapsed() >= BROWSER_IDLE) {
        return false;
    }
    *used = None;
    mcp_client::pool_reset(Some(PLAYWRIGHT.ns));
    supervisor.stop_child("cdp-browser");
    page_shots(|all| all.clear());
    true
}
