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
        let local_root = format!("{}:8765", concat!("http", "://127.0.0.1"));
        let claude_lean = build_agent_launch_profile("claude", 8765, "qwen4", true).unwrap();
        assert_eq!(claude_lean.env["ANTHROPIC_BASE_URL"], format!("{local_root}/lean"));
        assert_eq!(claude_lean.env["JARVIS_LEAN_MODE"], "1");
        assert_eq!(claude_lean.env["CLAUDE_CODE_MAX_OUTPUT_TOKENS"], "4096");
        assert!(claude_lean.args.contains(&"--max-turns".to_string()));

        let claude_std = build_agent_launch_profile("claude", 8765, "qwen4", false).unwrap();
        assert_eq!(claude_std.env["ANTHROPIC_BASE_URL"], local_root);

        let codex = build_agent_launch_profile("codex", 8765, "qwen4", false).unwrap();
        assert_eq!(codex.env["OPENAI_BASE_URL"], format!("{local_root}/v1"));

        let codex_lean = build_agent_launch_profile("codex", 8765, "qwen4", true).unwrap();
        assert_eq!(codex_lean.env["OPENAI_BASE_URL"], format!("{local_root}/lean/v1"));

        let aider_lean = build_agent_launch_profile("aider", 8765, "qwen4", true).unwrap();
        assert_eq!(aider_lean.env["OPENAI_API_BASE"], format!("{local_root}/lean/v1"));
        assert!(aider_lean.args.contains(&"--map-tokens".to_string()));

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

    #[test]
    fn module16_proxy_regressions_images_max_tokens_and_grouped_function_calls() {
        // P0-2: Anthropic image + stop_sequences + finish_reason == "length" -> "max_tokens"
        let anth_req = json!({
            "model": "qwen4",
            "top_p": 0.9,
            "stop_sequences": ["STOP"],
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": "Bu nedir?" },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }
                ]
            }]
        });
        let oai = anthropic_to_openai_request(&anth_req, "qwen4");
        assert_eq!(oai["top_p"], json!(0.9));
        assert_eq!(oai["stop"], json!(["STOP"]));
        let parts = oai["messages"][0]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1]["type"], json!("image_url"));

        let len_resp = json!({
            "choices": [{ "finish_reason": "length", "message": { "content": "kesildi" } }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
        });
        let (anth_out, _) = openai_to_anthropic_response(&len_resp, "qwen4");
        assert_eq!(anth_out["stop_reason"], json!("max_tokens"));

        // P0-2: Responses ardışık function_call tek assistant mesajında birleşmeli + dizi output çözülmeli
        let resp_req = json!({
            "model": "qwen4",
            "temperature": 0.2,
            "input": [
                { "type": "function_call", "call_id": "c1", "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" },
                { "type": "function_call", "call_id": "c2", "name": "read_file", "arguments": "{\"path\":\"b.rs\"}" },
                { "type": "function_call_output", "call_id": "c1", "output": [{ "type": "input_text", "text": "icerik A" }] }
            ]
        });
        let chat = responses_to_chat_request(&resp_req, "qwen4");
        let cmsgs = chat["messages"].as_array().unwrap();
        assert_eq!(cmsgs.len(), 2, "ardışık function_call tek assistant mesajında birleşmeli");
        assert_eq!(cmsgs[0]["tool_calls"].as_array().unwrap().len(), 2);
        assert_eq!(cmsgs[1]["content"], json!("icerik A"));
        assert_eq!(chat["temperature"], json!(0.2));

        // P1-3: launcher satır sonu enjeksiyonu temizlenmeli
        let prof = build_agent_launch_profile("codex", 8765, "qwen4\nRemove-Item C:\\", false).unwrap();
        assert!(!prof.powershell_command.contains('\n'));
    }
}
