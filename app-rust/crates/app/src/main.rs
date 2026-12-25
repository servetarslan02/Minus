#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model_scan;
mod server;
mod sys_stats;
mod v4;
mod window;

use minus_core::{read_active_model_from_yaml, AppPaths};
use minus_eval::run_core_eval_suite;
use minus_mcp_server::run_mcp_stdio_loop;
use minus_proxy::build_agent_launch_profile;
use minus_rag::RagStore;
use std::process::Command;

fn main() -> wry::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        match args[1].as_str() {
            "bench" | "eval" => {
                let rep = run_core_eval_suite();
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
                std::process::exit(if rep.passed { 0 } else { 1 });
            }
            "serve" => {
                let url = server::start_backend_thread();
                println!("{url}");
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
            "mcp-stdio" => {
                let paths = AppPaths::from_env();
                let rag = RagStore::new(&paths.data_dir);
                run_mcp_stdio_loop(&paths.memory_db, &paths.notes_dir, &rag);
                std::process::exit(0);
            }
            "start" => {
                let agent = args.get(2).map(String::as_str).unwrap_or("claude");
                let lean = args.iter().any(|a| a == "--lean");
                let paths = AppPaths::from_env();
                let (active_model, _, _) = read_active_model_from_yaml(&paths.qwen_yaml);
                match build_agent_launch_profile(agent, paths.web_port, &active_model, lean) {
                    Ok(prof) => {
                        println!("[minus start] {} -> {}", prof.agent, prof.notes);
                        println!("[minus start] Komut: {}", prof.powershell_command);
                        let mut cmd = Command::new(&prof.binary);
                        cmd.args(&prof.args);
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
            _ => {}
        }
    }

    // Rust 2024: env::set_var arka plan thread'i başlamadan önce tek thread'te çağrılmalı.
    window::apply_webview2_memory_flags();
    let url = server::start_backend_thread();
    window::run_window(url)
}
