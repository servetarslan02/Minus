//! Sunucuyu ayrı bir iş parçacığında açar ve kullanılan adresi bildirir.

use super::*;
use minus_core::{
    find_available_port, pid_listening_on, self_kill_guard, InstanceError, InstanceInfo, InstanceLock,
};
use std::{net::SocketAddr, sync::mpsc::Sender};
use tokio::net::TcpListener;

pub enum StartError {
    /// Aynı klasörü kullanan başka bir Minus açık.
    AlreadyRunning(Option<InstanceInfo>),
    Failed(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning(Some(info)) => {
                write!(f, "Minus zaten çalışıyor (PID {}, {}/).", info.pid, minus_core::local_url(info.port))
            }
            Self::AlreadyRunning(None) => f.write_str("Minus zaten açılıyor."),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

/// Sunucu istek almaya hazır olunca adresini döndürür. `headless`: pencere açılmayacak.
pub fn start_backend(headless: bool) -> Result<String, StartError> {
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("minus-server".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .max_blocking_threads(24)
                .enable_all()
                .build();
            let outcome = match runtime {
                Ok(rt) => rt.block_on(serve(headless, &ready)),
                Err(e) => Err(StartError::Failed(format!("Tokio başlatılamadı: {e}"))),
            };
            if let Err(e) = outcome {
                // Açılış bittiyse bekleyen kalmamıştır; o zaman hata yalnızca günlüğe yazılır.
                if let Err(unsent) = ready.send(Err(e)) {
                    eprintln!("[minus] sunucu durdu: {}", unsent.0.err().map(|e| e.to_string()).unwrap_or_default());
                    if headless {
                        std::process::exit(1);
                    }
                }
            }
        })
        .map_err(|e| StartError::Failed(format!("Sunucu iş parçacığı açılamadı: {e}")))?;
    started
        .recv()
        .unwrap_or_else(|_| Err(StartError::Failed("Sunucu açılırken beklenmedik biçimde durdu.".into())))
}

async fn serve(headless: bool, ready: &Sender<Result<String, StartError>>) -> Result<(), StartError> {
    let paths = AppPaths::from_env();
    // Kilit her şeyden önce alınır: ikinci kopya aynı veritabanlarına ve portlara dokunmadan çıkar.
    let lock = InstanceLock::acquire(&paths.logs_dir).map_err(|e| match e {
        InstanceError::Running(info) => StartError::AlreadyRunning(info),
        InstanceError::Io(e) => {
            StartError::Failed(format!("{} klasörüne yazılamıyor: {e}", paths.logs_dir.display()))
        }
    })?;
    let http = Client::builder()
        .pool_max_idle_per_host(8)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| StartError::Failed(format!("HTTP istemcisi oluşturulamadı: {e}")))?;

    crate::v4::backup::adopt_legacy_data(&paths);
    crate::v4::backup::heal_broken_dbs(&paths);
    crate::v4::auth_mw::load_auth_config(&paths);
    let bind_lan = crate::v4::auth_mw::global_auth_config().read().is_ok_and(|g| g.bind_lan);
    let listener = bind(paths.web_port, bind_lan).await?;
    let addr = listener.local_addr().map_err(|e| StartError::Failed(format!("Dinlenen port okunamadı: {e}")))?;
    let port = addr.port();
    record_actual_server_bind(port, addr.ip().is_unspecified());
    self_kill_guard().protect_ports([port]);
    lock.publish(&InstanceInfo { pid: std::process::id(), port, headless })
        .map_err(|e| StartError::Failed(format!("Çalışan kopya bilgisi yazılamadı: {e}")))?;

    let supervisor = ProcessSupervisor::new();
    lifecycle::own(lock, supervisor.clone());
    let state = Arc::new(AppState {
        paths,
        http,
        metrics_lock: Mutex::new(()),
        supervisor,
        active_streams: Mutex::new(HashMap::new()),
        live_metrics: Mutex::new(LiveMetrics::default()),
    });
    sessions::forget_unused_sessions(&state.paths.session_db);
    background::spawn_all(&state);
    let app = build_api_router(state).into_make_service_with_connect_info::<SocketAddr>();

    let _ = ready.send(Ok(format!("{}/", minus_core::local_url(port))));
    let served = axum::serve(listener, app).with_graceful_shutdown(lifecycle::wait_for_shutdown()).await;
    shutdown_all_processes();
    served.map_err(|e| StartError::Failed(format!("Sunucu hatası: {e}")))
}

/// Tercih edilen port doluysa yakınındaki boş porta, o da olmazsa Windows'un verdiği porta bağlanır.
async fn bind(preferred: u16, lan: bool) -> Result<TcpListener, StartError> {
    let host = if lan { "0.0.0.0" } else { "127.0.0.1" };
    let chosen = find_available_port(preferred, 50).unwrap_or(0);
    let listener = match TcpListener::bind((host, chosen)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind((host, 0))
            .await
            .map_err(|e| StartError::Failed(format!("Yerel port açılamadı: {e}")))?,
    };
    if chosen == preferred {
        return Ok(listener);
    }
    eprintln!(
        "[minus] {preferred} portu dolu (kullanan PID: {:?}); {:?} kullanılıyor.",
        pid_listening_on(preferred),
        listener.local_addr().map(|a| a.port()).ok()
    );
    Ok(listener)
}
