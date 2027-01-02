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
