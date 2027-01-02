//! Motoru başlatır, durdurur ve kaybolursa yeniden açar.

use minus_core::Locked as _;
use super::*;

pub(super) static STRATA_LIFECYCLE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Çöken yerel motoru aynı profille temiz baştan başlatır. Strata çöken motoru kendisi de açar, ama ikinci
/// çöküşten sonra taslak ayarlarını kaldırır: yanıt yavaşlar, bu ayarı şart koşan modeller hiç açılmaz.
/// Kullanıcının durdurduğu motor kayıtlı olmadığı için yeniden açılmaz.
pub fn restart_lost_engine(state: &AppState) -> bool {
    let result = if state.supervisor.is_registered("strata-server") {
        let profile = active_strata_profile();
        stop_strata_server(state);
        start_strata_server(state, profile.as_deref().and_then(Path::to_str))
    } else if state.supervisor.is_registered("llama-server") {
        stop_llama_server(state);
        start_llama_server(state)
    } else {
        // Strata uygulamasının açtığı motoru Minus yönetmez; onu Strata toparlar.
        return port_open(state.paths.strata_port);
    };
    result["ok"] == true
}

/// Portu dinleyen şey Strata mı. Başka bir program oradaysa model istekleri ona gitmemeli.
fn is_strata(port: u16) -> bool {
    use std::io::{Read, Write};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let wait = std::time::Duration::from_secs(2);
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, wait) else { return false };
    let _ = stream.set_read_timeout(Some(wait));
    let mut reply = Vec::new();
    if stream.write_all(b"GET /health HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").is_ok() {
        let _ = stream.take(4096).read_to_end(&mut reply);
    }
    let reply = String::from_utf8_lossy(&reply).replace(' ', "");
    reply.contains(r#""service":"strata""#)
}

/// Zorla kapatılan Minus'un motoru kapıyı birkaç saniye daha tutar ama yanıt vermez; "zaten çalışıyor" sayılırsa
/// yeni motor hiç açılmaz. Yanıt vermeyen kapının kapanması beklenir; kapanırsa `true`.
pub(super) fn left_over_closes(port: u16) -> bool {
    use std::io::{Read, Write};
    let answers = || {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let wait = std::time::Duration::from_secs(2);
        let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, wait) else { return false };
        let _ = stream.set_read_timeout(Some(wait));
        let mut first = [0u8; 1];
        stream.write_all(b"GET /health HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").is_ok() && matches!(stream.read(&mut first), Ok(1))
    };
    for _ in 0..30 {
        if !port_open(port) {
            return true;
        }
        if answers() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    false
}

/// Strata headless sunucusunu (`python.exe -s -m serve.server --engine strata`) doğrudan Minus alt süreci olarak başlatır.
pub fn start_strata_server(state: &AppState, config_path_opt: Option<&str>) -> Value {
    let _lifecycle_guard = STRATA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .locked();
    if crate::strata_update::holds_engine() {
        return json!({
            "ok": false,
            "running": false,
            "error": "Strata güncelleme veya geri alma işlemi devam ediyor; bitmeden başlatılamaz."
        });
    }

    let strata_port = state.paths.strata_port;
    if port_open(strata_port) && !left_over_closes(strata_port) {
        if !is_strata(strata_port) {
            let owner = minus_core::pid_listening_on(strata_port).map_or_else(String::new, |pid| format!(" (PID {pid})"));
            return start_failed(format!(
                "{strata_port} portunu başka bir program kullanıyor{owner}. O programı kapatın ya da MINUS_STRATA_PORT ile başka bir port verin."
            ));
        }
        return json!({
            "ok": true,
            "already_running": true,
            "running": true,
            "managed_by_minus": is_strata_managed_by_minus(state),
            "port": strata_port
        });
    }

    let Some((python_exe, control_dir)) = find_strata_runtime() else {
        return json!({
            "ok": false,
            "running": false,
            "error": "Strata çalışma zamanı bulunamadı (%LOCALAPPDATA%\\Programs\\Strata\\control\\python\\python.exe)."
        });
    };

    let cfg_path = match pick_profile(config_path_opt) {
        Ok(path) => path,
        Err(e) => return start_failed(e),
    };

    // VRAM çakışmasını önlemek için önce llama-server'ı durdur
    let _ = stop_llama_server(state);
    let _ = fs::create_dir_all(&state.paths.logs_dir);
    if let Err(e) = align_strata_profile(&cfg_path) {
        eprintln!("[minus-strata] profil motora uydurulamadı: {e}");
    }
    remember_engine_profile(&cfg_path);

    let ready_file = state.paths.logs_dir.join("strata-ready.json");
    let _ = fs::remove_file(&ready_file);
    let mut cmd = server_command(state, &python_exe, &control_dir, &cfg_path, &ready_file);

    set_active_strata_config(Some(cfg_path.clone()));
    match cmd.spawn() {
        Ok(child) => {
            state.supervisor.register_child("strata-server", child, true);
            crate::io_guard::ensure_io_guard_for_state(state);
            await_first_answer(state, strata_port, &cfg_path)
        }
        Err(e) => {
            set_active_strata_config(None);
            start_failed(format!("Strata başlatılamadı: {e}"))
        }
    }
}

fn start_failed(error: impl Into<String>) -> Value {
    json!({ "ok": false, "running": false, "error": error.into() })
}

/// İstenen profil; verilmediyse varsayılan modelinki. İkisi de izin verilen köklerde olmalı.
fn pick_profile(config_path_opt: Option<&str>) -> Result<PathBuf, String> {
    let allowed_roots = allowed_strata_profile_roots();
    let requested = config_path_opt.map(|s| s.trim()).filter(|s| !s.is_empty());
    let target = match requested {
        Some(raw_cfg) => Some(validate_strata_profile_path_in_dirs(Path::new(raw_cfg), &allowed_roots)?),
        None => find_strata_config_for_model("")
            .and_then(|v| v.get("config_path").and_then(|x| x.as_str()).map(PathBuf::from))
            .and_then(|p| validate_strata_profile_path_in_dirs(&p, &allowed_roots).ok()),
    };
    target.ok_or_else(|| "Strata model yapılandırması bulunamadı (~\\.strata\\data\\native-instances\\*.json).".to_string())
}

/// Sunucu komutu: günlük dosyası, bağımsız değişkenler, profilin ortam değişkenleri ve öncelik.
fn server_command(state: &AppState, python_exe: &Path, control_dir: &Path, cfg_path: &Path, ready_file: &Path) -> Command {
    let strata_port = state.paths.strata_port;
    let (out_log, err_log) = match crate::runtime::rotate_and_create_log(&state.paths.logs_dir.join("strata-server.log")) {
        Ok(f) => {
            let err = f.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null());
            (Stdio::from(f), err)
        }
        Err(_) => (Stdio::null(), Stdio::null()),
    };

    let mut cmd = Command::new(python_exe);
    configure_isolated_python_cmd(&mut cmd, control_dir);
    cmd.args([
        "-m",
        "serve.server",
        "--engine",
        "strata",
        "--config",
        &cfg_path.to_string_lossy(),
        "--host",
        "127.0.0.1",
        "--port",
        &strata_port.to_string(),
        "--ready-file",
        &ready_file.to_string_lossy(),
        "--shutdown-timeout",
        "30.0",
    ])
    .stdout(out_log)
    .stderr(err_log);

    // Config içinde özel env (ör. STRATA_RAM_KEEP_GIB) ve ui_resource_profile varsa aktar
    let mut resource_profile = String::from("work");
    if let Ok(raw) = fs::read_to_string(cfg_path)
        && let Ok(v) = serde_json::from_str::<Value>(strip_utf8_bom(&raw)) {
            if let Some(rp) = v.get("ui_resource_profile").and_then(|x| x.as_str())
                && rp.eq_ignore_ascii_case("performance") {
                    resource_profile = "performance".to_string();
                }
            if let Some(env_map) = v.get("env").and_then(|e| e.as_object()) {
                for (ek, ev) in env_map {
                    let val = ev
                        .as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| ev.to_string());
                    if is_allowed_strata_env_key(ek) && !val.is_empty() {
                        cmd.env(ek, val);
                    }
                }
            }
        }

    #[cfg(windows)]
    cmd.creation_flags(strata_creation_flags_for_profile(&resource_profile));
    cmd
}

/// İlk 4 saniyede hızlı çökme ya da hızlı açılış denetimi (35B ağırlık yüklemesi 25-60 sn sürer).
fn await_first_answer(state: &AppState, strata_port: u16, cfg_path: &Path) -> Value {
    for _ in 0..8 {
        if port_open(strata_port) {
            return json!({
                "ok": true,
                "started": true,
                "running": true,
                "managed_by_minus": true,
                "port": strata_port,
                "config_path": cfg_path.to_string_lossy(),
                "output": "Strata headless motoru hazır."
            });
        }
        if !is_strata_managed_by_minus(state) {
            // Kaydı kalırsa sonraki mesaj, seçilen profil silindiği için başka bir modeli açardı.
            let _ = state.supervisor.stop_child("strata-server");
            set_active_strata_config(None);
            return json!({
                "ok": false,
                "running": false,
                "managed_by_minus": false,
                "error": "Strata motoru başlarken kapandı; logs\\strata-server.log dosyasını kontrol edin."
            });
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    json!({
        "ok": true,
        "started": true,
        "starting": true,
        "running": port_open(strata_port),
        "managed_by_minus": true,
        "port": strata_port,
        "config_path": cfg_path.to_string_lossy(),
        "output": "Strata headless motoru başlatıldı (ağırlıklar VRAM/RAM'e yükleniyor, 20-60 sn sürebilir)."
    })
}

/// Minus tarafından başlatılan Strata headless sürecini temizce durdurur.
pub fn stop_strata_server(state: &AppState) -> Value {
    let _lifecycle_guard = STRATA_LIFECYCLE_LOCK
        .get_or_init(|| Mutex::new(()))
        .locked();
    let was_managed = is_strata_managed_by_minus(state);
    let _ = state.supervisor.stop_child("strata-server");
    for _ in 0..10 {
        if !port_open(state.paths.strata_port) {
            set_active_strata_config(None);
            let _ = fs::remove_file(state.paths.logs_dir.join("strata-ready.json"));
            return json!({
                "ok": true,
                "running": false,
                "managed_by_minus": false,
                "output": "Strata motoru durduruldu."
            });
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let still_open = port_open(state.paths.strata_port);
    if still_open && !was_managed {
        return json!({
            "ok": false,
            "running": true,
            "managed_by_minus": false,
            "error": "Strata dışarıdan (Strata uygulaması ile) başlatılmış. Önce Strata uygulamasını kapatıp Minus içinden başlatın."
        });
    }
    json!({
        "ok": !still_open,
        "running": still_open,
        "managed_by_minus": is_strata_managed_by_minus(state)
    })
}
