//! `jarvis start <ajan> [--lean]` oturum-bazlı başlatma profilleri.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentLaunchProfile {
    pub agent: String,
    pub binary: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub powershell_command: String,
    pub notes: String,
}

pub fn build_agent_launch_profile(
    agent: &str,
    jarvis_port: u16,
    model: &str,
    lean: bool,
) -> Result<AgentLaunchProfile, String> {
    if jarvis_port == 0 {
        return Err("Geçersiz proxy portu: 0".into());
    }
    let model = model.trim();
    if model.is_empty() {
        return Err("Model adı boş olamaz.".into());
    }
    if model.len() > 160 {
        return Err("Model adı çok uzun (en fazla 160 karakter).".into());
    }
    if model.starts_with('-') || model.contains(" -") {
        return Err("Güvenlik engeli: model adı CLI bayrağı ('-' / ' -') içeremez.".into());
    }
    if model.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{FF07}' | '\u{FF02}' | '`')
            || !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/' | '@' | ' '))
    }) {
        return Err("Güvenlik engeli: model adı geçersiz karakter içeriyor.".into());
    }
    let base_http = format!("http://127.0.0.1:{jarvis_port}");
    let base_http = if lean {
        format!("{base_http}/lean")
    } else {
        base_http
    };
    let base_v1 = format!("{base_http}/v1");
    let mut env = BTreeMap::new();
    let (binary, args, notes) = match agent.to_ascii_lowercase().as_str() {
        "claude" | "claude-code" => {
            env.insert("ANTHROPIC_BASE_URL".into(), base_http);
            env.insert("ANTHROPIC_AUTH_TOKEN".into(), "jarvis-local".into());
            env.insert("ANTHROPIC_MODEL".into(), model.into());
            env.insert("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(), "1".into());
            let mut a = Vec::new();
            if lean {
                env.insert("JARVIS_PROXY_LEAN".into(), "1".into());
                env.insert("CLAUDE_CODE_MAX_OUTPUT_TOKENS".into(), "4096".into());
                a.extend(["--max-turns".into(), "25".into()]);
            }
            (
                "claude".into(),
                a,
                if lean {
                    "Anthropic /lean/v1/messages üzerinden düşük bağlam (max 4096 çıktı + eski araç budama) ile bağlanır.".into()
                } else {
                    "Anthropic /v1/messages üzerinden yerel Minus proxy'ye bağlanır.".into()
                },
            )
        }
        "codex" => {
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            if lean {
                env.insert("JARVIS_PROXY_LEAN".into(), "1".into());
            }
            (
                "codex".into(),
                vec!["--model".into(), model.into()],
                if lean {
                    "OpenAI /lean/v1/responses üzerinden düşük bağlam (max 4096 çıktı + eski araç budama) ile bağlanır.".into()
                } else {
                    "OpenAI /v1/responses + /v1/chat/completions üzerinden bağlanır.".into()
                },
            )
        }
        "opencode" => {
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            if lean {
                env.insert("JARVIS_PROXY_LEAN".into(), "1".into());
            }
            (
                "opencode".into(),
                vec!["--model".into(), model.into()],
                if lean {
                    "OpenCode /lean/v1 profiliyle düşük bağlam modunda başlar.".into()
                } else {
                    "OpenCode yerel OpenAI profiliyle başlar.".into()
                },
            )
        }
        "gemini" | "hermes" | "cursor" => {
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            if lean {
                env.insert("JARVIS_PROXY_LEAN".into(), "1".into());
            }
            (agent.to_ascii_lowercase(), Vec::new(), format!("{agent} için yerel OpenAI uç noktası hazırlandı."))
        }
        "aider" => {
            env.insert("OPENAI_API_BASE".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            let mut a = vec!["--model".into(), format!("openai/{model}")];
            if lean {
                env.insert("JARVIS_PROXY_LEAN".into(), "1".into());
                a.extend([
                    "--map-tokens".into(),
                    "512".into(),
                    "--max-chat-history-tokens".into(),
                    "4096".into(),
                ]);
            }
            (
                "aider".into(),
                a,
                if lean {
                    "Aider /lean/v1 üzerinden düşük harita/geçmiş bütçesiyle bağlanır.".into()
                } else {
                    "Aider doğrudan yerel /v1 ucuna bağlanır.".into()
                },
            )
        }
        other => {
            return Err(format!(
                "Desteklenmeyen ajan: '{other}'. Desteklenenler: claude, codex, opencode, cursor, gemini, aider, hermes"
            ));
        }
    };

    if lean {
        env.insert("JARVIS_LEAN_MODE".into(), "1".into());
    }

    let ps_quote = |s: &str| -> Result<String, String> {
        if s.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{FF07}' | '\u{FF02}' | '`')
        }) {
            return Err("PowerShell komut değerinde kontrol karakteri, backtick veya akıllı tırnak engellendi.".into());
        }
        Ok(format!("'{}'", s.replace('\'', "''")))
    };
    let mut ps_parts: Vec<String> = Vec::with_capacity(env.len() + 1);
    for (k, v) in &env {
        ps_parts.push(format!("$env:{k}={}", ps_quote(v)?));
    }
    let arg_str = if args.is_empty() {
        String::new()
    } else {
        let mut quoted: Vec<String> = Vec::with_capacity(args.len());
        for a in &args {
            if a.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@')) {
                quoted.push(a.clone());
            } else {
                quoted.push(ps_quote(a)?);
            }
        }
        format!(" {}", quoted.join(" "))
    };
    ps_parts.push(format!("{binary}{arg_str}"));

    Ok(AgentLaunchProfile {
        agent: agent.to_ascii_lowercase(),
        binary,
        args,
        env,
        powershell_command: ps_parts.join("; "),
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_blocks_smart_quotes_control_chars_and_flag_injection() {
        for agent in ["claude", "codex", "opencode", "aider", "gemini", "hermes", "cursor"] {
            assert!(build_agent_launch_profile(agent, 8765, "--exec=calc", false).is_err(), "{agent} --exec");
            assert!(build_agent_launch_profile(agent, 8765, "qwen --exec=calc", false).is_err(), "{agent} embedded flag");
            assert!(build_agent_launch_profile(agent, 8765, "qwen\u{2019};calc", false).is_err(), "{agent} U+2019");
            assert!(build_agent_launch_profile(agent, 8765, "qwen\u{FF07};calc", false).is_err(), "{agent} fullwidth quote");
            assert!(build_agent_launch_profile(agent, 8765, "qwen`ncalc", false).is_err(), "{agent} backtick");
            assert!(build_agent_launch_profile(agent, 8765, "qwen\0bad", false).is_err(), "{agent} NUL");
            assert!(build_agent_launch_profile(agent, 8765, "", false).is_err(), "{agent} empty");
            assert!(build_agent_launch_profile(agent, 8765, "qwen3:32b", false).is_ok(), "{agent} valid");
        }
        assert!(build_agent_launch_profile("aider", 8765, "openai/gpt-4o", true).is_ok());
    }
}
