//! Çok protokollü yerel ajan köprüsü (`minus-proxy`).

pub mod anthropic;
pub mod launcher;
pub mod monitor;
pub mod responses;
pub mod sse;

pub use anthropic::{anthropic_to_openai_request, openai_to_anthropic_response};
pub use launcher::{build_agent_launch_profile, AgentLaunchProfile};
pub use monitor::{ApiMonitor, ApiTraceEntry};
pub use responses::{chat_to_responses_output, responses_to_chat_request};
pub use sse::{AnthropicSseState, ResponsesSseState};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn anthropic_roundtrip_translates_system_tools_and_heals_broken_json() {
        let req = json!({
            "model": "qwen4",
            "system": "Sen Jarvis'sin.",
            "max_tokens": 1024,
            "messages": [{ "role": "user", "content": "Merhaba" }],
            "tools": [{ "name": "dosya_oku", "description": "oku", "input_schema": { "type": "object" } }]
        });
        let oai = anthropic_to_openai_request(&req, "fallback");
        assert_eq!(oai["messages"][0]["role"], json!("system"));
        assert_eq!(oai["tools"][0]["function"]["name"], json!("dosya_oku"));

        let fake_oai_resp = json!({
            "choices": [{
                "message": {
                    "reasoning_content": "düşünüyorum",
                    "content": "Tamam",
                    "tool_calls": [{ "id": "c1", "function": { "name": "dosya_oku", "arguments": "{'path': 'a.rs',}" } }]
                }
            }],
            "usage": { "prompt_tokens": 100, "completion_tokens": 20, "prompt_tokens_details": { "cached_tokens": 85 } }
        });
        let (anth, healed) = openai_to_anthropic_response(&fake_oai_resp, "qwen4");
        assert_eq!(healed, 1);
        assert_eq!(anth["stop_reason"], json!("tool_use"));
        assert_eq!(anth["usage"]["cache_read_input_tokens"], json!(85));
    }

    #[test]
    fn responses_api_translates_codex_input_and_output() {
        let req = json!({
            "model": "qwen4",
            "instructions": "Kod yaz",
            "input": [{ "type": "message", "role": "user", "content": "Cargo.toml oku" }],
            "tools": [{ "type": "function", "name": "dosya_oku", "parameters": { "type": "object" } }]
        });
        let chat = responses_to_chat_request(&req, "qwen4");
        assert_eq!(chat["messages"].as_array().unwrap().len(), 2);

        let fake_resp = json!({
            "choices": [{
                "message": {
                    "reasoning_content": "plan",
                    "content": "Okudum.",
                    "tool_calls": [{ "id": "fc1", "function": { "name": "dosya_oku", "arguments": "{\"path\":\"Cargo.toml\",}" } }]
                }
            }],
            "usage": { "prompt_tokens": 50, "completion_tokens": 10 }
        });
        let (out, healed) = chat_to_responses_output(&fake_resp, "qwen4");
        assert_eq!(healed, 1);
        assert_eq!(out["object"], json!("response"));
        assert_eq!(out["output"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn launch_profile_generates_session_scoped_commands() {
        let claude = build_agent_launch_profile("claude", 8765, "qwen4", true).unwrap();
        assert_eq!(claude.env["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8765");
        assert_eq!(claude.env["JARVIS_LEAN_MODE"], "1");

        let codex = build_agent_launch_profile("codex", 8765, "qwen4", false).unwrap();
        assert_eq!(codex.env["OPENAI_BASE_URL"], "http://127.0.0.1:8765/v1");

        let spaced = build_agent_launch_profile("codex", 8765, "Qwen4 35B", false).unwrap();
        assert!(spaced.powershell_command.contains("'Qwen4 35B'"));
    }

    #[test]
    fn anthropic_tool_result_precedes_user_text_and_unwraps_content_array() {
        let req = json!({
            "model": "qwen4",
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "tool_result", "tool_use_id": "call_1", "content": [{ "type": "text", "text": "dosya icerigi" }] },
                    { "type": "text", "text": "şimdi özetle" }
                ]
            }]
        });
        let oai = anthropic_to_openai_request(&req, "qwen4");
        let msgs = oai["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["role"], json!("tool"));
        assert_eq!(msgs[0]["content"], json!("dosya icerigi"));
        assert_eq!(msgs[1]["role"], json!("user"));
        assert_eq!(msgs[1]["content"], json!("şimdi özetle"));
    }
}
