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
    let base_http = format!("http://127.0.0.1:{jarvis_port}");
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
                a.extend(["--max-turns".into(), "25".into()]);
            }
            ("claude".into(), a, "Anthropic /v1/messages üzerinden yerel Jarvis'e bağlanır.".into())
        }
        "codex" => {
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            if lean {
                env.insert("JARVIS_PROXY_LEAN".into(), "1".into());
            }
            ("codex".into(), vec!["--model".into(), model.into()], "OpenAI /v1/responses + /v1/chat/completions üzerinden bağlanır.".into())
        }
        "opencode" => {
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            ("opencode".into(), vec!["--model".into(), model.into()], "OpenCode yerel OpenAI profiliyle başlar.".into())
        }
        "gemini" | "hermes" | "cursor" => {
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            (agent.to_ascii_lowercase(), Vec::new(), format!("{agent} için yerel OpenAI uç noktası hazırlandı."))
        }
        "aider" => {
            env.insert("OPENAI_API_BASE".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "jarvis-local".into());
            ("aider".into(), vec!["--model".into(), format!("openai/{model}")], "Aider doğrudan yerel /v1 ucuna bağlanır.".into())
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

    let mut ps_parts: Vec<String> = env
        .iter()
        .map(|(k, v)| format!("$env:{k}='{}'", v.replace('\'', "''")))
        .collect();
    let arg_str = if args.is_empty() {
        String::new()
    } else {
        let quoted: Vec<String> = args
            .iter()
            .map(|a| {
                if a.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':')) {
                    a.clone()
                } else {
                    format!("'{}'", a.replace('\'', "''"))
                }
            })
            .collect();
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
