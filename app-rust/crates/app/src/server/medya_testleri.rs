//! Sohbette gösterilen dosyaların sunucu ucu: akış, aralık, önbellek, model parçaları, sohbet klasörü.

use super::*;
use std::net::SocketAddr;
use reqwest::{header as h, RequestBuilder, StatusCode as Code};

struct Site {
    root: PathBuf,
    base: String,
    server: tokio::task::JoinHandle<()>,
}

impl Site {
    async fn start(name: &str) -> Self {
        let (state, root) = make_test_state(name);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, build_api_router(state).into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() });
        Self { root, base, server }
    }
    fn write(&self, rel: &str, data: impl AsRef<[u8]>) -> String {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path.to_string_lossy().into_owned()
    }
    fn get(&self, query: &[(&str, &str)]) -> RequestBuilder {
        Client::new().get(format!("{}/api/local-media", self.base)).query(query)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.server.abort();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn a_player_gets_exactly_the_bytes_it_asks_for() {
    let site = Site::start("medya_aralik").await;
    let data: Vec<u8> = (0..6_000_000u32).map(|i| (i % 251) as u8).collect();
    let film = site.write("medya/tanıtım filmi.mp4", &data);
    let ask = |range: &'static str| site.get(&[("path", &film)]).header(h::RANGE, range).send();
    // 4 MB'tan uzun istek eskiden yarıda kesiliyordu.
    for (range, from, to) in [("bytes=0-", 0, 5_999_999), ("bytes=100-4999999", 100, 4_999_999), ("bytes=-1000", 5_999_000, 5_999_999)] {
        let r = ask(range).await.unwrap();
        assert_eq!(r.status(), Code::PARTIAL_CONTENT, "{range}");
        assert_eq!(r.headers()[h::CONTENT_RANGE], format!("bytes {from}-{to}/6000000"));
        assert!(r.bytes().await.unwrap() == data[from..=to], "{range}");
    }
    assert_eq!(ask("bytes=6000000-").await.unwrap().status(), Code::RANGE_NOT_SATISFIABLE);

    let whole = site.get(&[("path", &film), ("download", "1")]).send().await.unwrap();
    assert!(whole.headers()[h::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment; filename*=UTF-8''tan%C4%B1t%C4%B1m%20filmi"));
    let tag = whole.headers()[h::ETAG].clone();
    let again = site.get(&[("path", &film)]).header(h::IF_NONE_MATCH, tag.clone()).send().await.unwrap();
    assert_eq!(again.status(), Code::NOT_MODIFIED);
    // Dosya değişince eski parçaya yenisi eklenmez.
    site.write("medya/tanıtım filmi.mp4", b"yeni");
    let changed = site.get(&[("path", &film)]).header(h::RANGE, "bytes=2-").header(h::IF_RANGE, tag).send().await.unwrap();
    assert_eq!((changed.status(), changed.text().await.unwrap().as_str()), (Code::OK, "yeni"));
}

#[tokio::test]
async fn a_model_finds_its_textures_but_nothing_else() {
    let site = Site::start("medya_parca").await;
    let model = site.write("medya/lamba/lamba.gltf", "{}");
    site.write("medya/lamba/lamba.bin", "veri");
    site.write("medya/lamba/dokular/ahşap kaplama.png", "resim");
    site.write("medya/gizli.txt", "x");
    site.write("medya/lamba/anahtar.pem", "x");
    let part = |p: &'static str| site.get(&[("path", &model), ("part", p)]).send();
    for (name, body) in [("lamba.bin", "veri"), ("dokular/ahşap kaplama.png", "resim"), ("C:\\Users\\cizer\\ahşap kaplama.png", "resim")] {
        let r = part(name).await.unwrap();
        assert_eq!((r.status(), r.text().await.unwrap().as_str()), (Code::OK, body), "{name}");
    }
    for name in ["../gizli.txt", "anahtar.pem", "yok.bin", "../../../../Windows/win.ini"] {
        assert!(part(name).await.unwrap().status().is_client_error(), "{name}");
    }
    let loose = site.write("medya/lamba/tek.stl", "x");
    assert_eq!(site.get(&[("path", &loose), ("part", "lamba.bin")]).send().await.unwrap().status(), Code::FORBIDDEN);
    assert_eq!(site.get(&[("path", "medya/lamba/lamba.bin")]).send().await.unwrap().status(), Code::FORBIDDEN, "ham .bin tek başına verilmez");
}

#[tokio::test]
async fn a_short_name_is_found_in_the_chats_own_folder() {
    let site = Site::start("medya_sohbet").await;
    let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &[0, 0, 3, 32, 0, 0, 1, 194]].concat();
    site.write("calismalar/sohbetler/abc-1/medya/grafik.png", &png);
    let info = |path: &'static str, sid: &'static str| {
        let ask = site.get(&[("path", path), ("sid", sid), ("info", "1")]);
        async move { ask.send().await.unwrap().json::<Value>().await.unwrap() }
    };
    for path in ["grafik.png", "medya/grafik.png", "medya\\grafik.png"] {
        let got = info(path, "abc-1").await;
        assert_eq!((&got["width"], &got["height"], &got["kind"]), (&json!(800), &json!(450), &json!("image")), "{path}: {got}");
    }
    // Metin dosyasının yeri sohbet klasöründe bulunur, içeriği bu uçtan verilmez.
    site.write("calismalar/sohbetler/abc-1/veriler/ayar.json", "{}");
    let found = info("ayar.json", "abc-1").await;
    assert_eq!(found["kind"], "json");
    let text = Client::new().get(format!("{}/api/file", site.base)).query(&[("path", found["path"].as_str().unwrap())]).send().await.unwrap();
    assert_eq!(text.json::<Value>().await.unwrap()["content"], "{}");
    assert_eq!(site.get(&[("path", "ayar.json"), ("sid", "abc-1")]).send().await.unwrap().status(), Code::FORBIDDEN);
    site.write("calismalar/sohbetler/abc-1/auth.json", "{}");
    assert_eq!(info("auth.json", "abc-1").await["ok"], false);
    assert!(info("grafik.png", "baska").await["error"].as_str().unwrap().contains("bulunamadı"));
    assert_eq!(info("../../../config.json", "abc-1").await["ok"], false);
}

#[tokio::test]
async fn a_written_page_runs_in_its_own_closed_box() {
    let site = Site::start("medya_onizleme").await;
    let url = format!("{}/api/preview", site.base);
    let made = Client::new().post(&url).json(&json!({ "html": "<script>document.body.textContent='çalıştı'</script>" })).send().await.unwrap().json::<Value>().await.unwrap();
    let page = Client::new().get(&url).query(&[("id", made["id"].as_str().unwrap())]).send().await.unwrap();
    let policy = page.headers()[h::CONTENT_SECURITY_POLICY].to_str().unwrap().to_string();
    // Betik çalışır ama kökeni, interneti ve uygulamanın uçları yoktur.
    assert!(policy.starts_with("sandbox allow-scripts;") && policy.contains("script-src 'unsafe-inline'"));
    assert!(policy.contains("default-src 'none'") && policy.contains("connect-src 'none'") && !policy.contains("allow-same-origin"));
    assert!(page.text().await.unwrap().contains("çalıştı"));
    assert_eq!(Client::new().get(&url).query(&[("id", "yok")]).send().await.unwrap().status(), Code::NOT_FOUND);
    assert_eq!(Client::new().post(&url).json(&json!({ "html": " " })).send().await.unwrap().status(), Code::BAD_REQUEST);
}

#[tokio::test]
async fn only_harmless_files_open_outside_and_only_from_this_pc() {
    let site = Site::start("medya_disarida").await;
    let ask = |path: String| Client::new().post(format!("{}/api/open-file", site.base)).json(&json!({ "path": path }));
    for name in ["teklif şablonu.docx", "bütçe.xlsx", "rapor.pdf", "ses.mp3", "parça.stl", "not.txt"] {
        let path = site.write(&format!("medya/{name}"), "x");
        assert_eq!(ask(path).send().await.unwrap().status(), Code::OK, "{name}");
        assert!(super::media_api::LAUNCHED.lock().unwrap().iter().any(|p| p.ends_with(name)), "{name}");
    }
    let before = super::media_api::LAUNCHED.lock().unwrap().len();
    for name in ["kur.exe", "kur.bat", "kur.cmd", "kur.ps1", "kur.js", "kur.vbs", "kur.hta", "kısayol.lnk", "kısayol.url", "makro.xlsm", "makro.docm", "sayfa.html", "çizim.svg", "rapor.pdf.exe", "kur.msi", "kur.scr", "kur.py", "uzantısız"] {
        let path = site.write(&format!("medya/{name}"), "x");
        assert_eq!(ask(path).send().await.unwrap().status(), Code::FORBIDDEN, "{name}");
    }
    let film = site.write("medya/film.mp4", "x");
    for (head, value) in [("host", "minus.example.com"), ("host", "192.168.1.20:8765"), ("x-forwarded-for", "203.0.113.5"), ("cf-connecting-ip", "203.0.113.5")] {
        assert_eq!(ask(film.clone()).header(head, value).send().await.unwrap().status(), Code::FORBIDDEN, "{head}: {value}");
    }
    assert!(ask(format!("{film}:gizli.pdf")).send().await.unwrap().status().is_client_error(), "gizli akış");
    assert!(ask("medya/yok.pdf".into()).send().await.unwrap().status().is_client_error());
    assert_eq!(super::media_api::LAUNCHED.lock().unwrap().len(), before);
}

const NETWORK: &str = "203.0.113.9";

/// Ağ yolu hangi yazılışla gelirse gelsin açılmadan geri çevrilir. Testin adı `WINEDEBUG=+file` iziyle birlikte
/// koşulduğunda izde sunucunun adresi hiç geçmemelidir (`KURULUM.md`, medya raporu).
#[tokio::test]
async fn a_network_path_is_refused_without_being_opened() {
    let site = Site::start("ag_yolu").await;
    let paths = [
        format!(r"\\{NETWORK}\p\a.png"),
        format!("//{NETWORK}/p/a.png"),
        format!(r"\/{NETWORK}\p/a.png"),
        format!(r"\\?\UNC\{NETWORK}\p\a.png"),
        format!("//?/unc/{NETWORK}/p/a.png"),
        format!(r"\??\UNC\{NETWORK}\p\a.png"),
        format!(r"\\.\UNC\{NETWORK}\p\a.png"),
        format!(r"\\?\GLOBALROOT\Device\Mup\{NETWORK}\p\a.png"),
        format!(r"\\{NETWORK}@80\DavWWWRoot\a.png"),
        format!(r"file:\\{NETWORK}\p\a.png"),
        format!(r"file:///\\{NETWORK}\p\a.png"),
    ];
    for path in &paths {
        for sid in [None, Some("s1")] {
            let (code, _) = media_api::locate(&site.root, sid, path).expect_err(path);
            assert_eq!(code, StatusCode::FORBIDDEN, "{path}");
        }
        let text = Client::new().get(format!("{}/api/file", site.base)).query(&[("path", path)]).send().await.unwrap();
        assert!(!text.status().is_success(), "{path}");
        let mut images = Vec::new();
        chat::tool_runner::collect_markdown_image_paths(&format!("![a]({path})"), std::slice::from_ref(&site.root), &mut images);
        assert!(images.is_empty());
    }
    // `file://sunucu/…` ağ yoluna çevrilmez, olmayan göreli dosya sayılır.
    for path in [format!("file://{NETWORK}/p/a.png"), format!("file:////{NETWORK}/p/a.png")] {
        assert_eq!(media_api::locate(&site.root, None, &path).unwrap_err().0, Code::NOT_FOUND, "{path}");
    }
    let here = site.write("calismalar/a.png", b"x").replace('/', r"\");
    for path in [here.clone(), format!(r"\\?\{here}"), here.replace('\\', "/"), format!("file:///{}", here.replace('\\', "/"))] {
        assert!(media_api::locate(&site.root, None, &path).is_ok(), "{path}");
    }
}
