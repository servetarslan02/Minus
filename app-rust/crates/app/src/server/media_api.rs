//! Sohbette gösterilen yerel dosyalar: resim, ses, video, 3B model, PDF, tablo ve ofis belgeleri.
//!
//! `/api/local-media?path=…` dosyayı akıtır (`Range`, `ETag`). Ek seçenekler: `sid` göreli yolu o sohbetin klasöründe arar,
//! `part` bir 3B modelin yanındaki dosyayı (doku, `.bin`, `.mtl`) verir, `info=1` yalnız bilgisini, `download=1` indirilecek
//! hâlini döndürür. `/api/local-image` aynı ucun yalnız resim veren hâlidir.

use super::workspace_api::{is_sensitive_filename, is_under_allowed_workspace_roots};
use super::tools_fs::{is_forbidden_path_form, is_protected_windows_path, sandbox_category_for_file};
use super::*;
use std::io::SeekFrom;
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

const MAX_MEDIA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 100 * 1024 * 1024;
const SESSION_FOLDERS: [&str; 4] = ["medya", "belgeler", "veriler", "kodlar"];

/// Gösterilebilen uzantının MIME türü ve sohbetteki görüntüleyicisi.
pub(super) fn media_type(ext: &str) -> Option<(&'static str, &'static str)> {
    Some(match ext {
        "png" | "apng" => ("image/png", "image"),
        "jpg" | "jpeg" => ("image/jpeg", "image"),
        "webp" => ("image/webp", "image"),
        "avif" => ("image/avif", "image"),
        "gif" => ("image/gif", "image"),
        "svg" => ("image/svg+xml", "image"),
        "bmp" => ("image/bmp", "image"),
        "ico" => ("image/x-icon", "image"),
        "wav" => ("audio/wav", "audio"),
        "mp3" => ("audio/mpeg", "audio"),
        "ogg" | "oga" | "opus" => ("audio/ogg", "audio"),
        "m4a" | "aac" => (if ext == "aac" { "audio/aac" } else { "audio/mp4" }, "audio"),
        "flac" => ("audio/flac", "audio"),
        "weba" => ("audio/webm", "audio"),
        "mp4" | "m4v" | "mov" => ("video/mp4", "video"),
        "webm" => ("video/webm", "video"),
        "mkv" => ("video/x-matroska", "video"),
        "ogv" => ("video/ogg", "video"),
        "glb" => ("model/gltf-binary", "3d"),
        "gltf" => ("model/gltf+json", "3d"),
        "fbx" | "ply" => ("application/octet-stream", "3d"),
        "3mf" => ("model/3mf", "3d"),
        "obj" => ("text/plain; charset=utf-8", "3d"),
        "stl" => ("model/stl", "3d"),
        "pdf" => ("application/pdf", "pdf"),
        "csv" | "tsv" => ("text/csv; charset=utf-8", "table"),
        "xlsx" | "xlsm" => ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "office"),
        "docx" => ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "office"),
        "pptx" => ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "office"),
        "json" => ("application/json", "json"),
        "txt" | "md" | "log" | "ini" | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "js" | "mjs" | "jsx" | "ts" | "tsx" | "py" | "rs" | "c" | "h"
        | "cpp" | "cs" | "java" | "go" | "rb" | "php" | "sql" | "sh" | "ps1" | "bat" => ("text/plain; charset=utf-8", "text"),
        _ => return None,
    })
}

pub(super) fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

/// Kendi programında açılabilen türler (arayüzde `opensOutside`). Açılınca betik ya da makro çalıştırabilenler
/// (html, svg, xlsm, js, bat, ps1, lnk, exe…) bilerek yoktur; listede olmayan her tür geri çevrilir.
fn opens_outside(ext: &str) -> bool {
    match media_type(ext) {
        Some((_, "image")) => ext != "svg",
        Some((_, "office")) => ext != "xlsm",
        Some((_, "audio" | "video" | "3d" | "pdf" | "table")) => true,
        _ => matches!(ext, "txt" | "log" | "md"),
    }
}

/// İstek bu bilgisayardaki uygulamadan mı geliyor? Ağdaki cihaz `Host` başlığını uydurabilir, bu yüzden bağlantının
/// adresine de bakılır; tünel ise yerel bağlantı gibi görünür ama iletim başlığı ekler.
fn from_this_pc(peer: Option<SocketAddr>, headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(crate::v4::auth_mw::extract_host_only).unwrap_or_default();
    peer.is_some_and(|p| p.ip().to_canonical().is_loopback())
        && matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1")
        && !["x-forwarded-for", "x-forwarded-host", "forwarded", "cf-connecting-ip", "x-real-ip"].iter().any(|h| headers.contains_key(*h))
}

/// Dosyayı Windows'ta o türe bağlı programla açar.
pub(super) async fn api_open_file(State(state): State<Arc<AppState>>, peer: Option<axum::Extension<axum::extract::ConnectInfo<SocketAddr>>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    let fail = |(status, why): Refusal| (status, Json(json!({ "ok": false, "error": why }))).into_response();
    if !from_this_pc(peer.map(|p| p.0.0), &headers) {
        return fail(refuse(StatusCode::FORBIDDEN, "Dosya yalnız Minus'un çalıştığı bilgisayardan kendi programında açılır."));
    }
    let raw = body["path"].as_str().unwrap_or_default().to_string();
    let opened = tokio::task::spawn_blocking(move || {
        let file = locate(&state.paths.root, None, &raw)?;
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if name.contains(':') || !opens_outside(&ext_of(&file)) {
            return Err(refuse(StatusCode::FORBIDDEN, "Bu tür kendi programında açılmaz; klasöründe gösterebilirim."));
        }
        let shown = tools_fs::shown(&file);
        launch(&shown).map_err(|e| {
            let why = if e.contains("kod: 31") { "Bu tür için Windows'ta seçili bir program yok.".to_string() } else { format!("Açılamadı: {e}") };
            (StatusCode::INTERNAL_SERVER_ERROR, why)
        })
    })
    .await;
    match opened {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(refusal)) => fail(refusal),
        Err(e) => fail((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
}

#[cfg(not(test))]
fn launch(path: &str) -> Result<(), String> {
    super::agent_tools_exec::open_url_without_shell(path)
}
/// Sınamada program açılmaz; açılacak dosya yazılır.
#[cfg(test)]
pub(super) static LAUNCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());
#[cfg(test)]
fn launch(path: &str) -> Result<(), String> {
    LAUNCHED.lock().unwrap().push(path.to_string());
    Ok(())
}

type Refusal = (StatusCode, String);

fn refuse(status: StatusCode, why: &str) -> Refusal {
    (status, why.to_string())
}

/// Yazılan yolun gösterdiği gerçek dosya. Mutlak yol olduğu gibi, göreli yol önce sohbetin klasöründe, sonra Minus klasöründe aranır.
/// İzinli kökler, korunan klasörler, gizli dosyalar ve sembolik bağlar her durumda denetlenir.
pub(super) fn locate(root: &Path, sid: Option<&str>, raw: &str) -> Result<PathBuf, Refusal> {
    let raw = raw.trim();
    let cleaned = raw.strip_prefix("file:").map_or(raw, |s| s.trim_start_matches('/'));
    if cleaned.is_empty() {
        return Err(refuse(StatusCode::BAD_REQUEST, "Dosya yolu boş."));
    }
    let given = PathBuf::from(cleaned);
    let protected = || refuse(StatusCode::FORBIDDEN, "Korunan bir dosya; burada gösterilmez.");
    if is_forbidden_path_form(&given) {
        return Err(protected());
    }
    let mut candidates = Vec::new();
    if given.is_absolute() {
        candidates.push(given);
    } else {
        if let Some(dir) = sid.and_then(|s| session_sandbox_dir(root, s)) {
            candidates.push(dir.join(&given));
            if given.components().count() == 1 {
                candidates.push(dir.join(sandbox_category_for_file(cleaned)).join(&given));
                candidates.extend(SESSION_FOLDERS.iter().map(|f| dir.join(f).join(&given)));
            }
        }
        candidates.push(root.join(&given));
    }
    // Bağın ucu da ağda olabilir: yol, üstünde bağ olmadığı görülmeden açılmaz.
    let linked = |p: &Path| {
        let above: Vec<&Path> = p.ancestors().take_while(|a| *a != root).collect();
        above.iter().rev().any(|a| std::fs::symlink_metadata(a).is_ok_and(|m| m.file_type().is_symlink()))
    };
    let target = candidates.iter().find(|p| linked(p) || p.is_file()).or(candidates.last()).cloned().unwrap_or_default();
    let on_link = linked(&target);
    if !on_link && is_protected_windows_path(&target) || is_sensitive_filename(&target) {
        return Err(protected());
    }
    if on_link {
        return Err(refuse(StatusCode::FORBIDDEN, "Sembolik bağ üzerinden dosya gösterilmez."));
    }
    let Ok(canon) = std::fs::canonicalize(&target) else {
        return Err(refuse(StatusCode::NOT_FOUND, "Dosya bulunamadı. Taşınmış ya da silinmiş olabilir."));
    };
    if !is_under_allowed_workspace_roots(&canon, root) || is_protected_windows_path(&canon) || is_sensitive_filename(&canon) {
        return Err(refuse(StatusCode::FORBIDDEN, "Dosya Minus klasörünün dışında; sohbet klasörüne kopyalanınca gösterilir."));
    }
    if !canon.is_file() {
        return Err(refuse(StatusCode::NOT_FOUND, "Bu bir klasör, dosya değil."));
    }
    Ok(canon)
}

/// 3B modelin dışarıda tuttuğu parça. Dosyanın yazdığı yer boşsa (başka bilgisayarın mutlak yolu) aynı ad modelin yanında aranır.
fn locate_part(root: &Path, model: &Path, part: &str) -> Result<PathBuf, Refusal> {
    let missing = || refuse(StatusCode::NOT_FOUND, "Modelin ek dosyası bulunamadı.");
    if !matches!(ext_of(model).as_str(), "gltf" | "obj" | "fbx") {
        return Err(refuse(StatusCode::FORBIDDEN, "Bu dosya türünün ek dosyası olmaz."));
    }
    let part = part.trim().replace('\\', "/");
    let name = part.rsplit('/').next().unwrap_or_default();
    let ext = ext_of(Path::new(name));
    if !matches!(ext.as_str(), "bin" | "mtl") && media_type(&ext).is_none_or(|(_, kind)| kind != "image") {
        return Err(refuse(StatusCode::FORBIDDEN, "Modelin ek dosyası olarak bu tür verilmez."));
    }
    let dir = model.parent().ok_or_else(missing)?;
    let beside = ["", "textures", "texture", "dokular"].map(|d| dir.join(d).join(name));
    let written = Path::new(&part).is_relative().then(|| dir.join(&part));
    let found = written.into_iter().chain(beside).find(|p| p.is_file()).ok_or_else(missing)?;
    locate(root, None, &found.to_string_lossy())
}

/// Resmin boyutu, piksel okunmadan dosya başlığından. Kart, resim inmeden doğru yer ayırır.
fn image_size(head: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| head.get(i..i + 2).map(|b| u32::from(b[0]) << 8 | u32::from(b[1]));
    let le16 = |i: usize| head.get(i..i + 2).map(|b| u32::from(b[1]) << 8 | u32::from(b[0]));
    let be32 = |i: usize| Some(be16(i)? << 16 | be16(i + 2)?);
    let le32 = |i: usize| Some(le16(i + 2)? << 16 | le16(i)?);
    let size = if head.starts_with(b"\x89PNG\r\n\x1a\n") && head.get(12..16)? == b"IHDR" {
        (be32(16)?, be32(20)?)
    } else if head.starts_with(b"GIF8") {
        (le16(6)?, le16(8)?)
    } else if head.starts_with(b"BM") {
        (le32(18)?, (le32(22)? as i32).unsigned_abs())
    } else if head.starts_with(b"RIFF") && head.get(8..12)? == b"WEBP" {
        match head.get(12..16)? {
            b"VP8X" => ((le32(24)? & 0xff_ffff) + 1, (le32(27)? & 0xff_ffff) + 1),
            b"VP8L" => {
                let bits = le32(21)?;
                ((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1)
            }
            _ => (le16(26)? & 0x3fff, le16(28)? & 0x3fff),
        }
    } else if head.starts_with(&[0xff, 0xd8]) {
        let (mut at, mut turned) = (2usize, false);
        loop {
            if *head.get(at)? != 0xff {
                return None;
            }
            let marker = *head.get(at + 1)?;
            if marker == 0xff {
                at += 1;
                continue;
            }
            let len = be16(at + 2)? as usize;
            if marker == 0xe1 && head.get(at + 4..at + 10) == Some(b"Exif\0\0") {
                turned = exif_is_sideways(head.get(at + 10..(at + 2 + len).min(head.len()))?);
            }
            if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                let (h, w) = (be16(at + 5)?, be16(at + 7)?);
                break if turned { (h, w) } else { (w, h) };
            }
            at += 2 + len;
        }
    } else {
        return None;
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Telefon fotoğrafı yan kaydedilip "döndür" diye işaretlenir; tarayıcı döndürür, en ile boy yer değiştirir.
fn exif_is_sideways(tiff: &[u8]) -> bool {
    let little = tiff.starts_with(b"II");
    let num = |i: usize, n: usize| -> Option<usize> {
        let b = tiff.get(i..i + n)?;
        let fold = |acc: usize, x: &u8| acc << 8 | usize::from(*x);
        Some(if little { b.iter().rev().fold(0, fold) } else { b.iter().fold(0, fold) })
    };
    let read = || -> Option<usize> {
        let dir = num(4, 4)?;
        let entry = (0..num(dir, 2)?.min(64)).map(|i| dir + 2 + i * 12).find(|&e| num(e, 2) == Some(0x0112))?;
        num(entry + 8, 2)
    };
    read().is_some_and(|o| (5..=8).contains(&o))
}

/// SVG'nin kendi yazdığı boyut, yoksa görünüm kutusu.
fn svg_size(head: &str) -> Option<(u32, u32)> {
    let tag = head.get(head.find("<svg")?..)?;
    let tag = tag.split('>').next()?;
    let attr = |name: &str| {
        let at = tag.find(&format!(" {name}="))? + name.len() + 2;
        let quote = tag.get(at..)?.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        tag.get(at + 1..)?.split(quote).next()
    };
    let px = |v: &str| v.trim().trim_end_matches("px").parse::<f64>().ok().filter(|n| *n >= 1.0);
    let sized = attr("width").and_then(px).zip(attr("height").and_then(px));
    let (w, h) = sized.or_else(|| {
        let n: Vec<f64> = attr("viewBox")?.split([' ', ',']).filter_map(|v| v.parse().ok()).collect();
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| (n[2], n[3]))
    })?;
    Some((w.round().max(1.0) as u32, h.round().max(1.0) as u32))
}

fn read_image_size(path: &Path, ext: &str) -> Option<(u32, u32)> {
    use std::io::Read as _;
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(512 * 1024).read_to_end(&mut head).ok()?;
    if ext == "svg" { svg_size(&String::from_utf8_lossy(&head)) } else { image_size(&head) }
}

/// İstenen bayt aralığı (ikisi de dahil). `None`: aralık yok ya da anlaşılmadı, dosyanın tamamı gider. `Err`: dosyanın dışında.
fn byte_range(spec: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((from, to)) = spec.and_then(|s| s.strip_prefix("bytes=")).filter(|s| !s.contains(',')).and_then(|s| s.split_once('-')) else {
        return Ok(None);
    };
    let (from, to) = (from.trim(), to.trim());
    let (start, end) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b.min(len.saturating_sub(1))),
        (Ok(a), Err(_)) if to.is_empty() => (a, len.saturating_sub(1)),
        (Err(_), Ok(0)) if from.is_empty() => return Err(()),
        (Err(_), Ok(last)) if from.is_empty() => (len.saturating_sub(last), len.saturating_sub(1)),
        _ => return Ok(None),
    };
    if start >= len { Err(()) } else { Ok(Some((start, end))) }
}

const MAX_PREVIEW_BYTES: usize = 4 * 1024 * 1024;
const MAX_PREVIEWS: usize = 24;
static PREVIEWS: Mutex<std::collections::VecDeque<(String, String)>> = Mutex::new(std::collections::VecDeque::new());

/// Modelin yazdığı sayfayı önizleme için bellekte tutar, adresini döner. Arayüzün içine gömülen sayfa (srcdoc) arayüzün
/// betik yasağını da devralır ve çalışmaz; ayrı adresten gelen sayfa aşağıdaki kendi kapalı politikasıyla çalışır.
pub(super) async fn api_preview_create(Json(body): Json<Value>) -> Response {
    let html = body["html"].as_str().unwrap_or_default();
    if html.trim().is_empty() || html.len() > MAX_PREVIEW_BYTES {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "Önizleme boş ya da 4 MB'tan büyük." }))).into_response();
    }
    let id = format!("{:016x}{:x}", std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), html), now_ms());
    let mut all = PREVIEWS.lock().unwrap_or_else(|e| e.into_inner());
    while all.len() >= MAX_PREVIEWS {
        all.pop_front();
    }
    all.push_back((id.clone(), html.to_string()));
    Json(json!({ "ok": true, "id": id })).into_response()
}

pub(super) async fn api_preview_page(Query(q): Query<HashMap<String, String>>) -> Response {
    let id = q.get("id").map(String::as_str).unwrap_or_default();
    let html = PREVIEWS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| k == id).map(|(_, v)| v.clone());
    let Some(html) = html else {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Önizlemenin süresi doldu; yeniden çalıştır." }))).into_response();
    };
    // `sandbox`: sayfanın kökeni yoktur; uygulamanın verisine, çerezine ve uçlarına ulaşamaz. İnternet de kapalıdır.
    let policy = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; media-src data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'";
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store"), (header::CONTENT_SECURITY_POLICY, policy)], html).into_response()
}

pub(super) async fn api_local_image(state: State<Arc<AppState>>, headers: HeaderMap, query: Query<HashMap<String, String>>) -> Response {
    serve(state, headers, query, true).await
}

pub(super) async fn api_local_media(state: State<Arc<AppState>>, headers: HeaderMap, query: Query<HashMap<String, String>>) -> Response {
    serve(state, headers, query, false).await
}

async fn serve(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>, only_images: bool) -> Response {
    let fail = |(status, why): Refusal| (status, Json(json!({ "ok": false, "error": why }))).into_response();
    let flag = |name: &str| q.get(name).is_some_and(|v| v == "1");
    let (raw, sid, part) = (q.get("path").cloned().unwrap_or_default(), q.get("sid").cloned(), q.get("part").cloned());
    let root = state.paths.root.clone();
    let found = tokio::task::spawn_blocking(move || {
        let file = locate(&root, sid.as_deref(), &raw)?;
        part.map_or(Ok(file.clone()), |p| locate_part(&root, &file, &p))
    })
    .await;
    let path = match found {
        Ok(Ok(path)) => path,
        Ok(Err(refusal)) => return fail(refusal),
        Err(e) => return fail((StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    };
    let ext = ext_of(&path);
    let is_part = q.contains_key("part");
    let Some((mime, kind)) = media_type(&ext).or(is_part.then_some(("application/octet-stream", "part"))) else {
        return fail((StatusCode::FORBIDDEN, format!("Bu tür burada gösterilmez: .{ext}")));
    };
    if only_images && kind != "image" {
        return fail(refuse(StatusCode::FORBIDDEN, "Bu uç yalnız resim verir."));
    }
    let meta = match tokio::fs::metadata(&path).await {
        Ok(meta) => meta,
        Err(e) => return fail((StatusCode::NOT_FOUND, format!("Dosya okunamadı: {e}"))),
    };
    let len = meta.len();
    let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("dosya").to_string();

    if flag("info") {
        let (at, e) = (path.clone(), ext.clone());
        let size = if kind == "image" { tokio::task::spawn_blocking(move || read_image_size(&at, &e)).await.ok().flatten() } else { None };
        return Json(json!({
            "ok": true, "name": name, "ext": ext, "kind": kind, "size": len, "changed_ms": changed.as_millis() as u64,
            "path": tools_fs::shown(&path), "width": size.map(|s| s.0), "height": size.map(|s| s.1),
        }))
        .into_response();
    }
    // Metnin içeriği yalnız /api/file'dan okunur; burada yeri ve boyutu sorulur.
    if matches!(kind, "json" | "text") {
        return fail(refuse(StatusCode::FORBIDDEN, "Bu uç metin dosyasının içeriğini vermez."));
    }
    if len > if kind == "image" { MAX_IMAGE_BYTES } else { MAX_MEDIA_BYTES } {
        return fail(refuse(StatusCode::PAYLOAD_TOO_LARGE, if kind == "image" { "Resim 100 MB sınırını aşıyor." } else { "Dosya 2 GB sınırını aşıyor." }));
    }

    let etag = format!("\"{len:x}-{:x}\"", changed.as_nanos());
    let sent = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    let base = Response::builder()
        .header(header::ETAG, &etag)
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        // Dosya doğrudan açılsa da içindeki betik çalışmaz, hiçbir yere bağlanamaz.
        .header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox");
    let build = |r: axum::http::response::Builder, body: Body| r.body(body).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    if sent(header::IF_NONE_MATCH).is_some_and(|v| v.split(',').any(|t| t.trim().trim_start_matches("W/") == etag)) {
        return build(base.status(StatusCode::NOT_MODIFIED), Body::empty());
    }
    // Dosya yarıda değiştiyse eski parçaya yenisi eklenmez, baştan gider.
    let range = sent(header::RANGE).filter(|_| sent(header::IF_RANGE).is_none_or(|v| v == etag));
    let Ok(range) = byte_range(range, len) else {
        return build(base.status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{len}")), Body::empty());
    };
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(e) => return fail((StatusCode::INTERNAL_SERVER_ERROR, format!("Dosya okunamadı: {e}"))),
    };
    let (start, end) = range.unwrap_or((0, len.saturating_sub(1)));
    let count = if len == 0 { 0 } else { end - start + 1 };
    if start > 0 && let Err(e) = file.seek(SeekFrom::Start(start)).await {
        return fail((StatusCode::INTERNAL_SERVER_ERROR, format!("Dosya okunamadı: {e}")));
    }
    let way = if flag("download") { "attachment" } else { "inline" };
    let mut reply = base
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, count)
        .header(header::CONTENT_DISPOSITION, format!("{way}; filename*=UTF-8''{}", percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC)));
    reply = match range {
        Some(_) => reply.status(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}")),
        None => reply.status(StatusCode::OK),
    };
    let stream = futures_util::stream::unfold(Some(file.take(count)), |state| async move {
        let mut file = state?;
        let mut buf = vec![0u8; 256 * 1024];
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<Bytes, std::io::Error>(Bytes::from(buf)), Some(file)))
            }
            Err(e) => Some((Err(e), None)),
        }
    });
    build(reply, Body::from_stream(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_cover_every_form_a_player_sends() {
        for (spec, want) in [
            (None, Ok(None)),
            (Some("bytes=0-"), Ok(Some((0, 99)))),
            (Some("bytes=10-19"), Ok(Some((10, 19)))),
            (Some("bytes=90-500"), Ok(Some((90, 99)))),
            (Some("bytes=-30"), Ok(Some((70, 99)))),
            (Some("bytes=-500"), Ok(Some((0, 99)))),
            (Some("bytes=100-"), Err(())),
            (Some("bytes=20-10"), Ok(None)),
            (Some("bytes=0-1,5-6"), Ok(None)),
            (Some("satır=1-2"), Ok(None)),
        ] {
            assert_eq!(byte_range(spec, 100), want, "{spec:?}");
        }
        assert_eq!(byte_range(Some("bytes=0-"), 0), Err(()));
    }

    #[test]
    fn image_size_comes_from_the_header_and_bad_files_give_none() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 7, 128, 0, 0, 4, 56]);
        assert_eq!(image_size(&png), Some((1920, 1080)));
        assert_eq!(image_size(&png[..20]), None);
        assert_eq!(image_size(b"GIF89a\x40\x01\xf0\x00"), Some((320, 240)));
        let sof = [0xff, 0xc0, 0, 17, 8, 0x03, 0x84, 0x06, 0x40, 3];
        let jpeg = |exif: &[u8]| [&[0xff, 0xd8][..], exif, &sof].concat();
        assert_eq!(image_size(&jpeg(&[])), Some((1600, 900)));
        let mut exif = vec![0xff, 0xe1, 0, 34];
        exif.extend(b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
        assert_eq!(image_size(&jpeg(&exif)), Some((900, 1600)), "yan çekilmiş fotoğraf");
        assert_eq!(image_size(b"\xff\xd8\xff"), None);
        assert_eq!(image_size(b""), None);
        assert_eq!(svg_size("<?xml version=\"1.0\"?><svg xmlns='x' viewBox='0 0 240 120'>"), Some((240, 120)));
        assert_eq!(svg_size("<svg width=\"64px\" height=\"32\">"), Some((64, 32)));
        assert_eq!(svg_size("<svg width=\"100%\" height=\"100%\">"), None);
    }
}
