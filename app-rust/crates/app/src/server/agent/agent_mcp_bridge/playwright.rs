//! Tarayıcı köprüsünü hazırlar ve çağırır.

use super::*;

pub(super) fn ensure_cdp_browser_ready(supervisor: &Arc<ProcessSupervisor>, data_dir: &std::path::Path) {
    let ours = supervisor.is_registered("cdp-browser") && supervisor.exit_status("cdp-browser").is_none() && port_open(minus_browser::cdp_port());
    // Panelin kapısı açıksa model onu sürer. Kapalıyken 9222'deki program başkasınındır; kullanıcının tarayıcısı
    // yönetilmesin diye kendi tarayıcımız boş bir portta açılır.
    if ours || (crate::window::pane_cdp_enabled() && port_open(9222)) {
        return;
    }
    let Some(port) = minus_core::find_available_port(9222, 50) else { return };
    minus_browser::set_cdp_port(port);
    let profile_dir = data_dir.join("veri").join("cdp-profile");
    let _ = minus_browser::launch_cdp_browser(supervisor, &profile_dir, port);
}

pub(super) fn playwright_target(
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
    let endpoint = minus_core::local_url(minus_browser::cdp_port());
    let mut pw_args: Vec<&str> = vec![
        cli_s.as_str(),
        "--cdp-endpoint",
        endpoint.as_str(),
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
pub(in super::super) fn reset_playwright() -> usize {
    mcp_client::pool_reset(Some(PLAYWRIGHT.ns))
}

/// Son sayfa görüntüsünün boyu. Model resimdeki yeri 0-1000 ölçeğinde söyler, Playwright sayfa pikseli ister.
pub(super) static PAGE_SHOT: Mutex<Option<std::collections::HashMap<String, (u32, u32)>>> = Mutex::new(None);

pub(super) fn page_shots<T>(use_it: impl FnOnce(&mut std::collections::HashMap<String, (u32, u32)>) -> T) -> T {
    use_it(PAGE_SHOT.locked().get_or_insert_with(Default::default))
}

pub(super) fn page_points(tool: &str, args: &mut Value, shot: Option<(u32, u32)>, scale: Scale) -> Result<(), String> {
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

pub(in super::super) fn call_playwright_mcp_persistent(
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
