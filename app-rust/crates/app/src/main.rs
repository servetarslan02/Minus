#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model_scan;
mod server;
mod sys_stats;
mod v4;
mod window;

use minus_core::{port_open, read_active_model_from_yaml, AppPaths};
use minus_eval::run_core_eval_suite;
use minus_mcp_server::run_mcp_stdio_loop_full;
use minus_proxy::build_agent_launch_profile;
use minus_rag::RagStore;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

static SERVE_STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console_if_needed() {
    use std::ffi::c_void;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const FILE_TYPE_UNKNOWN: u32 = 0;
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
        fn GetStdHandle(n_std_handle: u32) -> *mut c_void;
        fn GetFileType(h_file: *mut c_void) -> u32;
    }
    unsafe {
        let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
        if h_out.is_null() || GetFileType(h_out) == FILE_TYPE_UNKNOWN {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_parent_console_if_needed() {}

#[cfg(windows)]
fn install_serve_ctrl_handler() {
    unsafe extern "system" fn ctrl_handler(_ctrl_type: u32) -> i32 {
        SERVE_STOP_REQUESTED.store(true, Ordering::SeqCst);
        1
    }
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler_routine: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_handler), 1);
    }
}

#[cfg(not(windows))]
fn install_serve_ctrl_handler() {}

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

fn print_cli_help() {
    println!(
        "Minus CLI kullanimi:\n\
         \n\
           Minus.exe                          Masaustu penceresini ve arka ucu baslatir\n\
           Minus.exe serve                    Arayuzsuz (headless) backend sunucusunu baslatir\n\
           Minus.exe bench | eval             Otomatik kalite kapisi benchmark paketini calistirir\n\
           Minus.exe mcp-stdio                Standart girdi/cikti tabanli MCP sunucusunu baslatir\n\
           Minus.exe start [ajan] [--lean]    Dis CLI ajanini (claude, codex, aider, ...) yerel proxy ile baslatir\n\
           Minus.exe --help | -h              Bu yardim metnini gosterir"
    );
}

fn is_known_cli_subcommand(arg: &str) -> bool {
    matches!(
        arg,
        "--help" | "-h" | "help" | "bench" | "eval" | "serve" | "mcp-stdio" | "start"
    )
}

fn main() -> wry::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "--help" | "-h" | "help" => {
                attach_parent_console_if_needed();
                print_cli_help();
                std::process::exit(0);
            }
            "bench" | "eval" => {
                attach_parent_console_if_needed();
                let rep = run_core_eval_suite();
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
                std::process::exit(if rep.passed { 0 } else { 1 });
            }
            "serve" => {
                attach_parent_console_if_needed();
                install_serve_ctrl_handler();
                let url = match server::try_start_backend_thread() {
                    Ok(u) => u,
                    Err(e) => {
                        eprintln!("[minus serve] Başlatma hatası: {e}");
                        std::process::exit(1);
                    }
                };
                println!("{url}");
                while !SERVE_STOP_REQUESTED.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                server::shutdown_all_processes();
                std::process::exit(0);
            }
            "mcp-stdio" => {
                let paths = AppPaths::from_env();
                let rag = RagStore::new(&paths.data_dir);
                run_mcp_stdio_loop_full(
                    &paths.data_dir,
                    &paths.memory_db,
                    &paths.notes_dir,
                    &paths.skills_dir,
                    &rag,
                );
                std::process::exit(0);
            }
            "start" => {
                attach_parent_console_if_needed();
                let (agent, lean, extra_args) = parse_start_cli_args(&args);
                let paths = AppPaths::from_env();
                if !port_open(paths.web_port) {
                    eprintln!(
                        "[minus start] Uyarı: yerel Minus sunucusu 127.0.0.1:{} üzerinde dinlemiyor olabilir.",
                        paths.web_port
                    );
                }
                let (active_model, _, _) = read_active_model_from_yaml(&paths.qwen_yaml);
                match build_agent_launch_profile(&agent, paths.web_port, &active_model, lean) {
                    Ok(prof) => {
                        println!("[minus start] {} -> {}", prof.agent, prof.notes);
                        println!("[minus start] Komut: {}", prof.powershell_command);
                        let mut cmd = Command::new(&prof.binary);
                        cmd.args(&prof.args);
                        cmd.args(&extra_args);
                        for (k, v) in &prof.env {
                            cmd.env(k, v);
                        }
                        match cmd.status() {
                            Ok(st) => std::process::exit(st.code().unwrap_or(0)),
                            Err(e) => {
                                eprintln!("[minus start] '{}' çalıştırılamadı: {e}", prof.binary);
                                std::process::exit(1);
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("[minus start] Hata: {e}");
                        std::process::exit(2);
                    }
                }
            }
            other => {
                if !is_known_cli_subcommand(other) {
                    attach_parent_console_if_needed();
                    eprintln!("[minus] Bilinmeyen komut: {other}");
                    print_cli_help();
                    std::process::exit(2);
                }
            }
        }
    }

    // Rust 2024: env::set_var arka plan thread'i başlamadan önce tek thread'te çağrılmalı.
    window::apply_webview2_memory_flags();
    let url = match server::try_start_backend_thread() {
        Ok(u) => u,
        Err(e) => {
            eprintln!("[minus] Başlatma hatası: {e}");
            std::process::exit(1);
        }
    };
    window::run_window(url)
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

    #[test]
    fn known_cli_subcommands_reject_unknown_args() {
        assert!(super::is_known_cli_subcommand("serve"));
        assert!(super::is_known_cli_subcommand("--help"));
        assert!(super::is_known_cli_subcommand("mcp-stdio"));
        assert!(!super::is_known_cli_subcommand("bilinmeyen-komut"));
        assert!(!super::is_known_cli_subcommand("--unknown-flag"));
    }
}
