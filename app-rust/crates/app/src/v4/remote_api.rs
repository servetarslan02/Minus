//! Uzaktan erişimin uçları: eşleştirme, cihazlar, bilgisayardaki onaylar ve acil kesme. Telefona açık olanlar `pair/claim`,
//! `pair/poll` ve `me`; kalanı yalnızca bu bilgisayardan çalışır (bkz. `auth_mw::REMOTE_ROUTES`).

use super::{
    auth_mw::{self, audit, blocked_for, change, describe, global_auth_config, note_wrong, too_many, Caller, Device, Visitor},
    remote_gate,
};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use minus_agent::AppState;
use minus_auth::{key_id, Grant, Level, Pairing, Poll, DEFAULT_KEY_DAYS, MAX_KEY_DAYS};
use minus_core::now_ms;
use minus_memory::remote_marks;
use serde_json::{json, Value};
use std::{
    net::{IpAddr, UdpSocket},
    sync::{Arc, LazyLock, Mutex, MutexGuard},
    time::Duration,
};

/// Arayüz "Telefon bağla" düğmesini ancak bu sayıyı görünce gösterir. Eşleştirmenin kuralları değişirse artar.
pub const SECURE_PAIRING: u32 = 1;

static PAIRING: LazyLock<Mutex<(Pairing, bool)>> = LazyLock::new(Default::default);

fn pairing() -> MutexGuard<'static, (Pairing, bool)> {
    PAIRING.lock().unwrap_or_else(|e| e.into_inner())
}

fn fail(status: StatusCode, code: &str, error: impl Into<String>) -> Response {
    (status, Json(json!({ "ok": false, "code": code, "error": error.into() }))).into_response()
}

fn level_in(body: &Value, or: Level) -> Result<Level, Response> {
    match &body["level"] {
        Value::Null => Ok(or),
        v => v.as_str().and_then(Level::parse).ok_or_else(|| fail(StatusCode::BAD_REQUEST, "level", "Düzey oku, sohbet ya da onayli olmalı.")),
    }
}

/// Bu bilgisayarın `target` yönünde kullandığı adres; paket göndermez.
fn own_address(target: &str) -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect(target).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// Telefonun açabileceği adresler, güvenlisi önce. Tailscale'in HTTPS adını Minus bilemez; kullanıcıdan istenir.
fn addresses() -> Value {
    let port = crate::server::actual_web_port().unwrap_or(0);
    let tunnel = minus_auth::tunnel_status()["url"].as_str().map(|url| json!({ "url": url, "kind": "tunnel", "encrypted": true }));
    let on_network = crate::server::actual_bind_lan();
    let tailnet = own_address("100.100.100.100:53").filter(|ip| auth_mw::is_tailnet(*ip));
    let plain = |ip: IpAddr, kind: &str, encrypted: bool| json!({ "url": format!("http://{ip}:{port}"), "kind": kind, "encrypted": encrypted });
    let mut urls = Vec::new();
    urls.extend(tailnet.filter(|_| on_network).map(|ip| plain(ip, "tailscale", true)));
    urls.extend(tunnel);
    urls.extend(own_address("192.0.2.1:53").filter(|ip| on_network && Some(*ip) != tailnet).map(|ip| plain(ip, "lan", false)));
    json!({ "urls": urls, "tailscale_detected": tailnet.is_some() })
}

/// Kod üretir. Uzaktan erişim kapalıysa açar; kimse eşleşmezse süre bitince yeniden kapatır.
pub async fn api_pair_start(State(state): State<Arc<AppState>>) -> Response {
    let was_open = global_auth_config().read().unwrap_or_else(|e| e.into_inner()).enabled;
    if !was_open
        && let Err((status, e)) = change(&state, |config| {
            config.enabled = true;
            Ok(())
        })
        .await
    {
        return fail(status, "save", e);
    }
    let code = {
        let mut pairing = pairing();
        pairing.1 |= !was_open;
        pairing.0.start(now_ms())
    };
    let Ok(code) = code else { return fail(StatusCode::INTERNAL_SERVER_ERROR, "random", "Güvenli kod üretilemedi.") };
    audit(&state, "kod üretildi", None, "");
    tokio::spawn(close_if_unused(state.clone()));
    Json(json!({
        "ok": true,
        "code": code,
        // Adresin `#` sonrası sunucuya gitmez, günlüklere düşmez; sayfa okuduktan sonra adres çubuğundan siler.
        "fragment": format!("#eslestir={code}"),
        "expires_ms": now_ms() + minus_auth::CODE_TTL_MS,
        "addresses": addresses(),
    }))
    .into_response()
}

async fn close_if_unused(state: Arc<AppState>) {
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let mut pairing = pairing();
        let now = now_ms();
        if !pairing.1 {
            return;
        }
        if pairing.0.is_idle(now) {
            pairing.1 = false;
            break;
        }
    }
    let closed = change(&state, |config| {
        config.enabled &= !config.api_keys.is_empty();
        Ok(())
    });
    if let Err((_, e)) = closed.await {
        eprintln!("[minus] uzaktan erişim kapatılamadı: {e}");
    }
}

pub async fn api_pair_cancel() -> Json<Value> {
    pairing().0.cancel();
    Json(json!({ "ok": true }))
}

/// Telefonun yazdığı kod: `{code, name}`.
pub async fn api_pair_claim(State(state): State<Arc<AppState>>, visitor: Option<Extension<Visitor>>, Json(body): Json<Value>) -> Response {
    let visitor = visitor.map_or(Visitor { from: IpAddr::from([127, 0, 0, 1]), encrypted: true }, |v| v.0);
    if let Some(seconds) = blocked_for("kod", visitor.from) {
        return too_many(seconds);
    }
    let text = |key: &str| body[key].as_str().unwrap_or("");
    let claimed = pairing().0.claim(text("code"), text("name"), &visitor.from.to_string(), visitor.encrypted, now_ms());
    match claimed {
        Ok((token, claim)) => {
            audit(&state, "eşleştirme istedi", None, &format!("{} ({})", claim.name, claim.from));
            Json(json!({ "ok": true, "token": token, "check": claim.check, "expires_ms": claim.expires_ms, "encrypted": claim.encrypted })).into_response()
        }
        Err(_) => {
            note_wrong(&state, "kod", visitor.from);
            fail(StatusCode::FORBIDDEN, "code", "Kod yanlış ya da süresi doldu. Bilgisayardan yeni kod alın.")
        }
    }
}

/// Telefonun sorusu: `{token}`. Onaydan sonra anahtar bir kez, yanıtın gövdesinde gider.
pub async fn api_pair_poll(State(state): State<Arc<AppState>>, visitor: Option<Extension<Visitor>>, Json(body): Json<Value>) -> Response {
    let said = pairing().0.poll(body["token"].as_str().unwrap_or(""), now_ms());
    let grant = match said {
        Poll::Waiting => return Json(json!({ "ok": true, "state": "waiting" })).into_response(),
        Poll::Refused => return Json(json!({ "ok": true, "state": "refused" })).into_response(),
        Poll::Gone => return fail(StatusCode::GONE, "gone", "Eşleştirme bitti ya da süresi doldu. Bilgisayardan yeni kod alın."),
        Poll::Approved(grant) => grant,
    };
    let encrypted = visitor.is_none_or(|v| v.encrypted);
    let issued = change(&state, move |config| {
        // Onayla teslim arasında erişim kapatıldıysa anahtar verilmez.
        if !config.enabled {
            return Err("Uzaktan erişim kapatıldı.".to_string());
        }
        let key = config.issue_key(&grant.name, grant.level, grant.days)?;
        let hash = minus_auth::hash_api_key(&key);
        if let Some(info) = config.key_info.get_mut(&hash) {
            info.exposed = !encrypted;
        }
        let level = config.level_of(&hash, !encrypted);
        let expires_ms = config.key_info.get(&hash).map_or(0, |info| info.expires_ms);
        Ok((key, Device { hash, name: grant.name.clone(), level }, expires_ms))
    })
    .await;
    match issued {
        Ok(((key, device, expires_ms), _)) => {
            pairing().1 = false;
            audit(&state, "eşleştirildi", Some(&device), &json!(device.level).to_string());
            Json(json!({ "ok": true, "state": "approved", "key": key, "device": device.describe(), "level": device.level, "expires_ms": expires_ms })).into_response()
        }
        Err((status, e)) => fail(status, "save", e),
    }
}

/// Bilgisayarın ekranında bekleyenler: eşleştirme ve araç onayları.
pub async fn api_pending() -> Json<Value> {
    let (claim, code_expires_ms) = {
        let (mut pairing, now) = (pairing(), now_ms());
        (pairing.0.waiting(now), pairing.0.code_expires(now))
    };
    let claim = claim.map(|c| json!({ "id": c.id, "name": c.name, "from": c.from, "check": c.check, "encrypted": c.encrypted, "expires_ms": c.expires_ms }));
    Json(json!({ "ok": true, "pairing": claim, "code_expires_ms": code_expires_ms, "approvals": remote_gate::waiting() }))
}

/// Bilgisayardaki karar: `{id, allow, name?, level?, days?}`.
pub async fn api_pair_decide(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let level = match level_in(&body, Level::Read) {
        Ok(level) => level,
        Err(response) => return response,
    };
    let mut pairing = pairing();
    let now = now_ms();
    let Some(claim) = pairing.0.waiting(now) else { return fail(StatusCode::GONE, "gone", "Onay bekleyen cihaz yok.") };
    let allow = body["allow"].as_bool() == Some(true);
    let days = body["days"].as_i64().unwrap_or(DEFAULT_KEY_DAYS).clamp(1, MAX_KEY_DAYS);
    let name = minus_auth::clean_name(body["name"].as_str().unwrap_or(""));
    let grant = allow.then(|| Grant { name: if name.is_empty() { claim.name.clone() } else { name }, level, days });
    if !pairing.0.decide(body["id"].as_str().unwrap_or(""), grant, now) {
        return fail(StatusCode::GONE, "gone", "Bu istek artık geçerli değil.");
    }
    drop(pairing);
    audit(&state, if allow { "eşleştirme onaylandı" } else { "eşleştirme reddedildi" }, None, &format!("{} ({})", claim.name, claim.from));
    Json(json!({ "ok": true })).into_response()
}

/// Cihazı değiştirir ya da iptal eder: `{name?, level?, days?, revoke?}`.
pub async fn api_device(State(state): State<Arc<AppState>>, AxumPath(id): AxumPath<String>, Json(body): Json<Value>) -> Response {
    if let Err(response) = level_in(&body, Level::Read) {
        return response;
    }
    let revoke = body["revoke"].as_bool() == Some(true);
    let edited = change(&state, |config| {
        let hash = config.hash_of_id(&id).map(str::to_string).ok_or("Cihaz bulunamadı.")?;
        if revoke {
            config.revoke_api_key(&id);
            return Ok(());
        }
        let info = config.key_info.entry(hash).or_default();
        if let Some(name) = body["name"].as_str() {
            info.name = minus_auth::clean_name(name);
        }
        if let Some(level) = body["level"].as_str().and_then(Level::parse) {
            info.level = level;
        }
        if let Some(days) = body["days"].as_i64() {
            info.expires_ms = now_ms() + days.clamp(1, MAX_KEY_DAYS) * 24 * 60 * 60 * 1000;
        }
        Ok(())
    })
    .await;
    match edited {
        Ok(((), config)) => {
            audit(&state, if revoke { "cihaz iptal edildi" } else { "cihaz değiştirildi" }, None, &id);
            if revoke {
                stop_jobs_of_device(&state, &id);
            }
            Json(describe(&config)).into_response()
        }
        Err((status, e)) => fail(status, "device", e),
    }
}

fn stop_jobs_of_device(state: &AppState, id: &str) {
    let marked = remote_marks::marks(&state.paths.session_db).unwrap_or_default();
    crate::server::bg_jobs::stop_bg_jobs_of(|sid| marked.iter().any(|(s, device)| s == sid && device == id));
}

/// Bilgisayardaki yanıt: `{allow}`. `allow` açıkça `true` değilse ret sayılır.
pub async fn api_approval(AxumPath(id): AxumPath<String>, Json(body): Json<Value>) -> Response {
    if remote_gate::answer(&id, body["allow"].as_bool() == Some(true)) {
        Json(json!({ "ok": true })).into_response()
    } else {
        fail(StatusCode::GONE, "gone", "Bu istek artık beklemiyor.")
    }
}

/// Acil düğme: erişimi kapatır, süren her şeyi durdurur, cihazları siler. `{keep_devices: true}` cihazları saklar.
pub async fn api_cut(State(state): State<Arc<AppState>>, body: Option<Json<Value>>) -> Response {
    let keep = body.is_some_and(|b| b["keep_devices"].as_bool() == Some(true));
    *pairing() = Default::default();
    let saved = auth_mw::shut(&state, keep).await;
    audit(&state, "hepsi kesildi", None, if keep { "cihazlar saklandı" } else { "cihazlar silindi" });
    Json(json!({ "ok": true, "persisted": saved.is_ok(), "error": saved.err() })).into_response()
}

/// Telefonun kendi durumu.
pub async fn api_me(device: Option<Extension<Device>>, caller: Option<Extension<Caller>>) -> Json<Value> {
    let Some(Extension(device)) = device else {
        return Json(json!({ "ok": true, "local": caller.is_some_and(|c| c.0 == Caller::Local) }));
    };
    let info = global_auth_config().read().unwrap_or_else(|e| e.into_inner()).key_info.get(&device.hash).cloned().unwrap_or_default();
    Json(json!({ "ok": true, "local": false, "device": device.describe(), "level": device.level, "granted_level": info.level, "expires_ms": info.expires_ms }))
}

/// Telefon kendi eşleşmesini siler.
pub async fn api_forget_me(State(state): State<Arc<AppState>>, device: Option<Extension<Device>>) -> Response {
    let Some(Extension(device)) = device else { return fail(StatusCode::BAD_REQUEST, "local", "Bu istek eşleştirilmiş cihazdan gelmeli.") };
    audit(&state, "cihaz kendini sildi", Some(&device), "");
    let (id, st) = (key_id(&device.hash).to_string(), state.clone());
    // Bu isteğin bağlantısı da silinen anahtara bağlı; iş onunla birlikte yarıda kalmasın.
    let done = tokio::spawn(async move {
        let gone = change(&st, |config| Ok(config.revoke_api_key(&id))).await;
        stop_jobs_of_device(&st, &id);
        gone.map(|_| ())
    });
    match done.await {
        Ok(Err((status, e))) => fail(status, "save", e),
        _ => Json(json!({ "ok": true })).into_response(),
    }
}

/// Telefondan yazılmış sohbetler.
pub async fn api_remote_sessions(State(state): State<Arc<AppState>>) -> Response {
    let db = state.paths.session_db.clone();
    match tokio::task::spawn_blocking(move || remote_marks::marks(&db)).await.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(all) => Json(json!({ "ok": true, "sessions": all.into_iter().map(|(sid, device)| json!({ "id": sid, "device_id": device })).collect::<Vec<_>>() })).into_response(),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, "db", e),
    }
}

/// Kullanıcı sohbetin tamamına güvendiğini söyler; araçlar o sohbette yeniden onaysız çalışır.
pub async fn api_trust_session(State(state): State<Arc<AppState>>, AxumPath(sid): AxumPath<String>) -> Response {
    let (db, id) = (state.paths.session_db.clone(), sid.clone());
    match tokio::task::spawn_blocking(move || remote_marks::unmark(&db, &id)).await.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(changed) => {
            audit(&state, "sohbete güvenildi", None, &sid);
            Json(json!({ "ok": true, "changed": changed })).into_response()
        }
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, "db", e),
    }
}

/// Uzaktan erişim günlüğünün son satırları, yenisi önce.
pub async fn api_remote_log(State(state): State<Arc<AppState>>) -> Json<Value> {
    let raw = tokio::fs::read(auth_mw::log_path(&state.paths)).await.unwrap_or_default();
    let text = String::from_utf8_lossy(&raw);
    let rows: Vec<Value> = text.lines().rev().take(200).filter_map(|line| serde_json::from_str(line).ok()).collect();
    Json(json!({ "ok": true, "events": rows }))
}
