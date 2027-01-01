#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod memory;
mod model_scan;
mod server;
mod sys_stats;
mod v4;
mod window;

use minus_core::{AppPaths, InstanceError, InstanceInfo, InstanceLock, ModelConfig};
use minus_eval::run_core_eval_suite;
use minus_mcp_server::run_mcp_stdio_loop_full;
use minus_proxy::build_agent_launch_profile;
use minus_rag::RagStore;
use std::process::{Command, ExitCode};

fn parse_start_cli_args(args: &[String]) -> (String, bool, Vec<String>) {
    let mut agent: Option<String> = None;
    let mut lean = false;
    let mut passthrough = Vec::new();
    let mut after_double_dash = false;
    for arg in args.iter().skip(2) {
        if after_double_dash {
            passthrough.push(arg.clone());
            continue;
        }
        if arg == "--" {
            after_double_dash = true;
            continue;
        }
        if arg == "--lean" {
            lean = true;
            continue;
        }
        if agent.is_none() && !arg.starts_with('-') {
            agent = Some(arg.clone());
        } else {
            passthrough.push(arg.clone());
        }
    }
    (agent.unwrap_or_else(|| "claude".to_string()), lean, passthrough)
}

const CLI_HELP: &str = "\
Minus kullanımı:

  Minus.exe                        Pencereyi ve sunucuyu açar
  Minus.exe serve                  Pencere açmadan yalnızca sunucuyu çalıştırır
  Minus.exe bench | eval           Hızlı kalite denetimini çalıştırır
  Minus.exe mcp-stdio              Minus'u başka uygulamalara MCP sunucusu olarak açar
  Minus.exe start [ajan] [--lean]  Dış ajanı (claude, codex, aider...) yerel modele bağlı başlatır
  Minus.exe --help | -h            Bu yardımı gösterir";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(command) = args.get(1) else {
        return open_app();
    };
    if command == "mcp-stdio" {
        return serve_mcp_stdio();
    }
    desktop::attach_parent_console();
    match command.as_str() {
        "--help" | "-h" | "help" => {
            println!("{CLI_HELP}");
            ExitCode::SUCCESS
        }
        "bench" | "eval" => {
            let report = run_core_eval_suite();
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            if report.passed { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        "serve" => serve(),
        "start" => start_agent(&args),
        other => {
            eprintln!("[minus] Bilinmeyen komut: {other}");
            eprintln!("{CLI_HELP}");
            ExitCode::from(2)
        }
    }
}

fn open_app() -> ExitCode {
    if let Err(e) = desktop::log_to_file(&AppPaths::from_env().logs_dir) {
        desktop::show_error(&format!("Günlük dosyası açılamadı: {e}"));
    }
    // Ortam değişkeni yalnızca başka iş parçacığı yokken güvenle değiştirilebilir.
    window::apply_webview2_memory_flags();
    let opened = match server::start_backend(false) {
        Ok(url) => window::run_window(url).map_err(|e| format!("Pencere açılamadı: {e}")),
        Err(server::StartError::AlreadyRunning(running)) => {
            show_running_copy(running);
            return ExitCode::SUCCESS;
        }
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = opened {
        eprintln!("[minus] {e}");
        desktop::show_error(&e);
        server::shutdown_all_processes();
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn show_running_copy(running: Option<InstanceInfo>) {
    match running {
        Some(copy) if copy.headless => desktop::show_info(&format!(
            "Minus şu anda penceresiz çalışıyor.\nTarayıcıdan http://127.0.0.1:{}/ adresini açabilirsin.",
            copy.port
        )),
        Some(copy) => {
            desktop::focus_window_of(copy.pid);
        }
        // Öteki kopya hâlâ açılıyor; penceresi birazdan görünecek.
        None => {}
    }
}

fn serve() -> ExitCode {
    let stopped = server::start_backend(true).map_err(|e| e.to_string()).and_then(|url| {
        println!("{url}");
        wait_for_console_stop().map_err(|e| format!("Kapanış sinyali dinlenemiyor: {e}"))
    });
    server::shutdown_all_processes();
    match stopped {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[minus serve] {e}");
            ExitCode::FAILURE
        }
    }
}

/// Ctrl+C, Ctrl+Break, konsolun kapatılması veya bilgisayarın kapanması.
fn wait_for_console_stop() -> std::io::Result<()> {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let (mut c, mut brk, mut close, mut shutdown) = (ctrl_c()?, ctrl_break()?, ctrl_close()?, ctrl_shutdown()?);
        tokio::select! {
            _ = c.recv() => {}
            _ = brk.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
        Ok(())
    })
}

fn serve_mcp_stdio() -> ExitCode {
    let paths = AppPaths::from_env();
    let rag = RagStore::new(&paths.data_dir);
    run_mcp_stdio_loop_full(&paths.data_dir, &paths.memory_db, &paths.notes_dir, &paths.skills_dir, &rag);
    ExitCode::SUCCESS
}

/// Dış CLI ajanını yerel modele bağlı olarak bu konsolda çalıştırır.
fn start_agent(args: &[String]) -> ExitCode {
    let (agent, lean, extra_args) = parse_start_cli_args(args);
    let paths = AppPaths::from_env();
    let config = ModelConfig::load(&paths.qwen_yaml);
    let model = config.active_model();
    let (port, context) = match InstanceLock::acquire(&paths.logs_dir) {
        Err(InstanceError::Running(Some(running))) => (running.port, running_context(running.port)),
        _ => {
            eprintln!("[minus start] Uyarı: Minus açık değil; ajan yerel modele bağlanamayacak.");
            (paths.web_port, None)
        }
    };
    let profile = match build_agent_launch_profile(&agent, port, model, lean, context.or_else(|| config.context_size(model))) {
        Ok(profile) => profile,
        Err(e) => {
            eprintln!("[minus start] Hata: {e}");
            return ExitCode::from(2);
        }
    };
    println!("[minus start] {} -> {}", profile.agent, profile.notes);
    println!("[minus start] Komut: {}", profile.powershell_command);
    match Command::new(&profile.binary).args(&profile.args).args(&extra_args).envs(&profile.env).status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("[minus start] '{}' çalıştırılamadı: {e}", profile.binary);
            ExitCode::FAILURE
        }
    }
}

/// Çalışan motorun gerçek bağlamı; ayar dosyasındakinden küçük olabilir.
fn running_context(port: u16) -> Option<u64> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().no_proxy().timeout(std::time::Duration::from_secs(5)).build().ok()?;
        let models: serde_json::Value = client.get(format!("http://127.0.0.1:{port}/v1/models")).send().await.ok()?.json().await.ok()?;
        models.pointer("/data/0/context_length")?.as_u64().filter(|c| *c > 0)
    })
}

#[cfg(test)]
mod cli_tests {
    use super::parse_start_cli_args;

    #[test]
    fn start_cli_parses_lean_first_and_passthrough_args() {
        let args = vec![
            "Minus.exe".into(),
            "start".into(),
            "--lean".into(),
        ];
        let (agent, lean, extra) = parse_start_cli_args(&args);
        assert_eq!(agent, "claude");
        assert!(lean);
        assert!(extra.is_empty());

        let args2 = vec![
            "Minus.exe".into(),
            "start".into(),
            "codex".into(),
            "--lean".into(),
            "--".into(),
            "-p".into(),
            "selam".into(),
        ];
        let (agent2, lean2, extra2) = parse_start_cli_args(&args2);
        assert_eq!(agent2, "codex");
        assert!(lean2);
        assert_eq!(extra2, vec!["-p".to_string(), "selam".to_string()]);
    }
}
