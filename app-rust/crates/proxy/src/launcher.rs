//! `minus start <ajan> [--lean]` oturum-bazlı başlatma profilleri.

use serde::{Deserialize, Serialize};
use serde_json::json;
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

/// `context`: modelin açık olduğu bağlam boyu. Claude Code tanımadığı modelde bağlamı çok büyük varsayar ve sohbeti
/// zamanında sıkıştırmaz.
pub fn build_agent_launch_profile(
    agent: &str,
    minus_port: u16,
    model: &str,
    lean: bool,
    context: Option<u64>,
) -> Result<AgentLaunchProfile, String> {
    if minus_port == 0 {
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
    let base_http = format!("http://127.0.0.1:{minus_port}");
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
            env.insert("ANTHROPIC_AUTH_TOKEN".into(), "minus-local".into());
            // Claude Code yan işleri (başlık, özet, alt ajan) kendi model adlarıyla gönderir; hepsi yerel modele yönlenir.
            for name in [
                "ANTHROPIC_MODEL",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                "ANTHROPIC_DEFAULT_FABLE_MODEL",
                "CLAUDE_CODE_SUBAGENT_MODEL",
            ] {
                env.insert(name.into(), model.into());
            }
            if let Some(context) = context.filter(|c| *c > 0) {
                env.insert("CLAUDE_CODE_MAX_CONTEXT_TOKENS".into(), context.to_string());
            }
            env.insert("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(), "1".into());
            let mut a = Vec::new();
            if lean {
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
            // Codex sağlayıcıyı ortam değişkeninden değil ayarından okur; `-c` yalnızca bu oturumu etkiler.
            let mut args = vec!["--model".into(), model.into()];
            for (name, value) in [("name", "Minus"), ("base_url", base_v1.as_str()), ("wire_api", "responses"), ("env_key", "OPENAI_API_KEY")] {
                args.extend(["-c".into(), format!("model_providers.minus.{name}={value}")]);
            }
            args.extend(["-c".into(), "model_provider=minus".into()]);
            if let Some(context) = context.filter(|c| *c > 0) {
                args.extend(["-c".into(), format!("model_context_window={context}")]);
            }
            env.insert("OPENAI_BASE_URL".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "minus-local".into());
            (
                "codex".into(),
                args,
                if lean {
                    "OpenAI /lean/v1/responses üzerinden düşük bağlam (max 4096 çıktı + eski araç budama) ile bağlanır.".into()
                } else {
                    "OpenAI /v1/responses + /v1/chat/completions üzerinden bağlanır.".into()
                },
            )
        }
        "opencode" => {
            // OpenCode adresi ortam değişkeninden okumaz; sağlayıcı bu oturumluk ayarla tanıtılır.
            let mut about = json!({ "name": model });
            if let Some(context) = context.filter(|c| *c > 0) {
                about["limit"] = json!({ "context": context, "output": (context / 4).min(8192) });
            }
            let settings = json!({ "provider": { "minus": {
                "npm": "@ai-sdk/openai-compatible",
                "name": "Minus",
                "options": { "baseURL": base_v1, "apiKey": "minus-local" },
                "models": { model: about },
            }}});
            env.insert("OPENCODE_CONFIG_CONTENT".into(), settings.to_string());
            (
                "opencode".into(),
                vec!["--model".into(), format!("minus/{model}")],
                if lean {
                    "OpenCode /lean/v1 profiliyle düşük bağlam modunda başlar.".into()
                } else {
                    "OpenCode yerel OpenAI profiliyle başlar.".into()
                },
            )
        }
        "aider" => {
            env.insert("OPENAI_API_BASE".into(), base_v1);
            env.insert("OPENAI_API_KEY".into(), "minus-local".into());
            let mut a = vec!["--model".into(), format!("openai/{model}")];
            if lean {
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
                "Desteklenmeyen ajan: '{other}'. Desteklenenler: claude, codex, opencode, aider"
            ));
        }
    };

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
    use serde_json::Value;

    #[test]
    fn launcher_blocks_smart_quotes_control_chars_and_flag_injection() {
        for agent in ["claude", "codex", "opencode", "aider"] {
            assert!(build_agent_launch_profile(agent, 8765, "--exec=calc", false, None).is_err(), "{agent} --exec");
            assert!(build_agent_launch_profile(agent, 8765, "qwen --exec=calc", false, None).is_err(), "{agent} embedded flag");
            assert!(build_agent_launch_profile(agent, 8765, "qwen\u{2019};calc", false, None).is_err(), "{agent} U+2019");
            assert!(build_agent_launch_profile(agent, 8765, "qwen\u{FF07};calc", false, None).is_err(), "{agent} fullwidth quote");
            assert!(build_agent_launch_profile(agent, 8765, "qwen`ncalc", false, None).is_err(), "{agent} backtick");
            assert!(build_agent_launch_profile(agent, 8765, "qwen\0bad", false, None).is_err(), "{agent} NUL");
            assert!(build_agent_launch_profile(agent, 8765, "", false, None).is_err(), "{agent} empty");
            assert!(build_agent_launch_profile(agent, 8765, "qwen3:32b", false, None).is_ok(), "{agent} valid");
        }
        assert!(build_agent_launch_profile("aider", 8765, "openai/gpt-4o", true, None).is_ok());
    }

    #[test]
    fn launch_profile_generates_session_scoped_commands() {
        let local_root = format!("{}:8765", concat!("http", "://127.0.0.1"));
        let claude_lean = build_agent_launch_profile("claude", 8765, "qwen4", true, None).unwrap();
        assert_eq!(claude_lean.env["ANTHROPIC_BASE_URL"], format!("{local_root}/lean"));
        assert_eq!(claude_lean.env["CLAUDE_CODE_MAX_OUTPUT_TOKENS"], "4096");
        assert!(claude_lean.args.contains(&"--max-turns".to_string()));

        let claude_std = build_agent_launch_profile("claude", 8765, "qwen4", false, None).unwrap();
        assert_eq!(claude_std.env["ANTHROPIC_BASE_URL"], local_root);

        let codex = build_agent_launch_profile("codex", 8765, "qwen4", false, None).unwrap();
        assert_eq!(codex.env["OPENAI_BASE_URL"], format!("{local_root}/v1"));

        let codex_lean = build_agent_launch_profile("codex", 8765, "qwen4", true, None).unwrap();
        assert_eq!(codex_lean.env["OPENAI_BASE_URL"], format!("{local_root}/lean/v1"));

        let aider_lean = build_agent_launch_profile("aider", 8765, "qwen4", true, None).unwrap();
        assert_eq!(aider_lean.env["OPENAI_API_BASE"], format!("{local_root}/lean/v1"));
        assert!(aider_lean.args.contains(&"--map-tokens".to_string()));

        let spaced = build_agent_launch_profile("codex", 8765, "Qwen4 35B", false, None).unwrap();
        assert!(spaced.powershell_command.contains("'Qwen4 35B'"));
    }

    #[test]
    fn opencode_gets_minus_as_its_provider() {
        let profile = build_agent_launch_profile("opencode", 8765, "Qwen4 35B", false, Some(32768)).unwrap();
        let settings: Value = serde_json::from_str(&profile.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        let minus = &settings["provider"]["minus"];
        assert_eq!(minus["options"]["baseURL"], "http://127.0.0.1:8765/v1");
        assert_eq!(minus["models"]["Qwen4 35B"]["limit"]["context"], 32768);
        assert_eq!(profile.args, ["--model", "minus/Qwen4 35B"]);
        assert!(build_agent_launch_profile("cursor", 8765, "qwen4", false, None).is_err(), "denenmemiş program listelenmez");
    }

    #[test]
    fn claude_and_codex_learn_the_real_context_and_provider() {
        let claude = build_agent_launch_profile("claude", 8765, "qwen4", false, Some(65536)).unwrap();
        assert_eq!(claude.env["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "qwen4", "yan işler de yerel modele gitmeli");
        assert_eq!(claude.env["CLAUDE_CODE_MAX_CONTEXT_TOKENS"], "65536");
        let codex = build_agent_launch_profile("codex", 8765, "qwen4", true, Some(65536)).unwrap();
        for setting in ["model_provider=minus", "model_providers.minus.base_url=http://127.0.0.1:8765/lean/v1", "model_providers.minus.wire_api=responses", "model_context_window=65536"] {
            assert!(codex.args.iter().any(|a| a == setting), "{setting}: {:?}", codex.args);
        }
        assert!(codex.powershell_command.contains("'model_provider=minus'"));
    }
}
