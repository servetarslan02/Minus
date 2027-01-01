//! Otomatik Kalite Kapısı & Benchmark Paketi (`minus-eval`):
//! - 30+ bozuk/karışık tool-call onarım paketi (%100 geçiş zorunlu)
//! - Kod bloğu içi sahte çağrı izolasyon testi (0 yanlış pozitif)
//! - Prefix-Stable Prompt Cache determinizm kontrolü
//! - Anthropic + bulut OpenAI istek sanitizasyonu (`sanitize_openai_cloud_payload`) doğrulaması

use minus_agent::{
    extract_healed_tool_calls, heal_tool_arguments, strip_wrapped_context, system_prompt, wrap_user_message, ThinkingStreamSplitter,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvalReport {
    pub passed: bool,
    pub tool_healing_passed: usize,
    pub tool_healing_total: usize,
    pub false_positive_code_blocks: usize,
    pub prefix_cache_stable: bool,
    pub thinking_stream_clean: bool,
    pub protocol_translation_clean: bool,
    pub failures: Vec<String>,
}

/// Tüm çekirdek "En İyi" kalite kapılarını tek çağrıda çalıştırır (`Minus.exe bench`).
pub fn run_core_eval_suite() -> EvalReport {
    let mut failures = Vec::new();

    // 1) 30+ bozuk tool-call & gevşek JSON onarım vakası (anahtar/değer doğrulamalı)
    let broken_arg_cases: &[(&str, &str, serde_json::Value)] = &[
        ("{\"path\":\"a.rs\"}", "path", serde_json::json!("a.rs")),
        ("{\"path\":\"a.rs\",}", "path", serde_json::json!("a.rs")),
        ("{'path':'a.rs'}", "path", serde_json::json!("a.rs")),
        ("{'path':'a.rs',}", "path", serde_json::json!("a.rs")),
        ("```json\n{\"path\":\"a.rs\",}\n```", "path", serde_json::json!("a.rs")),
        ("```\n{\"a\":1,\"b\":[1,2,]}\n```", "b", serde_json::json!([1, 2])),
        ("// yorum\n{\"a\":1}", "a", serde_json::json!(1)),
        ("{\"a\":1 /* satir ici yorum */}", "a", serde_json::json!(1)),
        ("{\"a\":1, \"b\":{\"c\":2,},}", "b", serde_json::json!({"c": 2})),
        ("{\"path\":\"a.rs\"", "path", serde_json::json!("a.rs")),
        ("{\"items\":[1,2,3", "items", serde_json::json!([1, 2, 3])),
        ("{\"nested\":{\"k\":\"v\"", "nested", serde_json::json!({"k": "v"})),
        ("  {'k': 'v', 'n': 42,}  ", "n", serde_json::json!(42)),
        ("```json\n// aciklama\n{'cmd': 'Get-Date',}\n```", "cmd", serde_json::json!("Get-Date")),
        ("{\"a\":\"metin // yorum degil\",}", "a", serde_json::json!("metin // yorum degil")),
        ("{\"a\":\"tek 'tirnak' iceride\",}", "a", serde_json::json!("tek 'tirnak' iceride")),
        ("{\"arr\":[{\"x\":1,},{\"y\":2,},]}", "arr", serde_json::json!([{"x": 1}, {"y": 2}])),
        ("prefix text {\"ok\":true,}", "ok", serde_json::json!(true)),
        ("{\"empty\":{},}", "empty", serde_json::json!({})),
        ("{\"unicode\":\"Türkçe ğüşıöç\",}", "unicode", serde_json::json!("Türkçe ğüşıöç")),
    ];

    let broken_tag_cases: &[(&str, usize, &str, &str, serde_json::Value)] = &[
        ("<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call>", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\",}}</tool_call>", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("<tool_call>{'name':'read_file','arguments':{'path':'a.rs',}}</tool_call>", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("<tool_call><function=read_file><parameter=path>a.rs</parameter></function></tool_call>", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("<tool_call><function=read_file><parameter=path>a.rs</parameter><parameter=limit>10</parameter></function>", 1, "read_file", "limit", serde_json::json!(10)),
        ("<function=web_search><parameter=query>rust axum</parameter></function>", 1, "web_search", "query", serde_json::json!("rust axum")),
        ("call:read_file{\"path\":\"a.rs\"}", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("call:read_file{'path':'a.rs',}", 1, "read_file", "path", serde_json::json!("a.rs")),
        ("<tool_call>```json\n{\"name\":\"note_read\",\"arguments\":{\"ad\":\"plan.md\",}}\n```</tool_call>", 1, "note_read", "ad", serde_json::json!("plan.md")),
        ("<tool_call>{\"name\":\"powershell\",\"arguments\":\"{\\\"command\\\":\\\"Get-Date\\\"}\"}</tool_call>", 1, "powershell", "command", serde_json::json!("Get-Date")),
        (
            "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call>\n<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"b.rs\"}}</tool_call>",
            2,
            "read_file",
            "path",
            serde_json::json!("a.rs"),
        ),
    ];

    let mut passed_cnt = 0usize;
    let total_cnt = broken_arg_cases.len() + broken_tag_cases.len();

    for (i, (raw, key, expected)) in broken_arg_cases.iter().enumerate() {
        match heal_tool_arguments(raw) {
            Ok((val, _)) if val.get(*key) == Some(expected) => {
                passed_cnt += 1;
            }
            Ok((val, _)) => {
                failures.push(format!("arg_case[{i}] değer uyuşmazlığı: {key}={expected:?} beklenirken {val:?}"));
            }
            Err(_) => {
                failures.push(format!("arg_case[{i}] başarısız: {raw}"));
            }
        }
    }
    for (i, (raw, exp_count, exp_name, key, expected)) in broken_tag_cases.iter().enumerate() {
        let calls = extract_healed_tool_calls(raw);
        let first_ok = calls.len() == *exp_count
            && calls[0].name == *exp_name
            && calls[0].arguments.get(*key) == Some(expected);
        // Çoklu çağrı vakalarında ikinci ve sonraki çağrıların da boş/bozuk olmadığını doğrula
        let rest_ok = calls
            .iter()
            .skip(1)
            .all(|c| !c.name.is_empty() && c.arguments.as_object().is_some_and(|o| !o.is_empty()));
        if first_ok && rest_ok {
            passed_cnt += 1;
        } else {
            failures.push(format!(
                "tag_case[{i}] başarısız (beklenen count={exp_count}, name={exp_name}, {key}={expected:?}; gelen={calls:?})"
            ));
        }
    }

    // Negatif / adversarial JSON onarım vakaları: tamamen bozuk metinler Err dönmeli
    let negative_arg_cases = ["", "   ", "sadece duz metin", "<<<>>>", "[1,2,3]"];
    for (i, raw) in negative_arg_cases.iter().enumerate() {
        if let Ok((val, _)) = heal_tool_arguments(raw)
            && !val.as_object().map(|m| m.is_empty()).unwrap_or(true)
        {
            failures.push(format!("negative_arg_case[{i}] beklenmedik nesne döndü: {val:?}"));
        }
    }

    // 2) Kod bloğu ve <think> içi sahte çağrı izolasyonu (0 yanlış pozitif zorunlu)
    let code_block_samples = [
        "```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"echo\"}}</tool_call>\n```",
        "Örnek: `<tool_call>{\"name\":\"dosya_yaz\"}</tool_call>`",
        "```text\ncall:powershell{\"command\":\"dir\"}\n```",
        "````markdown\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call>\n```\n````",
        "~~~xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call>\n~~~",
        "Satır içi çift backtick: ``<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call>``",
        "```rust\nlet fence = \"```\";\n// <tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call>\n```",
        "Not: recall: powershell{\"command\":\"dir\"} ve API call: status\n{\"ok\":true}",
        "<think>Taslak: <tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call></think>Normal metin.",
        "<think>Kapanmamış düşünce call:powershell{\"command\":\"dir\"}",
        "<thought><function=powershell><parameter=command>dir</parameter></function></thought>Sadece açıklama.",
    ];
    let mut fp = 0usize;
    for s in code_block_samples {
        fp += extract_healed_tool_calls(s).len();
    }
    let mixed_sample = concat!(
        "<think>Bunu çalıştırmayacağım: <tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call></think>\n",
        "Örnek:\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"whoami\"}}</tool_call>\n```\n",
        "Şimdi gerçek çağrı:\n<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call>"
    );
    let mixed_calls = extract_healed_tool_calls(mixed_sample);
    if mixed_calls.len() > 1 {
        fp += mixed_calls.len() - 1;
        failures.push(format!(
            "Karışık kod bloğu/<think> içinde ekstra sahte araç çağrısı sızdı: {mixed_calls:?}"
        ));
    } else if mixed_calls.is_empty()
        || mixed_calls[0].name != "read_file"
        || mixed_calls[0].arguments.get("path") != Some(&serde_json::json!("a.rs"))
    {
        // Yanlış negatif (false negative) fp sayacına değil failures listesine yazılır
        failures.push(format!(
            "Karışık kod bloğu/<think> + gerçek araç çağrısı yakalanamadı (false negative): {mixed_calls:?}"
        ));
    }
    if fp > 0 {
        failures.push(format!("Kod bloğu veya <think> içinde {fp} sahte araç çağrısı tetiklendi"));
    }

    // 3) Prefix-Stable Prompt Cache determinizmi + dinamik sızıntı kontrolü
    let turn = wrap_user_message("A", "Klasör-1", "RAG-1");
    let prefix_stable = system_prompt(&["Kurallar", "", "Araçlar"]) == "Kurallar\n\nAraçlar"
        && turn.starts_with("A\n")
        && turn.contains("Klasör-1")
        && turn.contains("RAG-1")
        && strip_wrapped_context(&turn) == "A";
    if !prefix_stable {
        failures.push("Prefix-stable prompt önek tutarsızlığı veya dinamik sızıntı".into());
    }

    // 4) Streaming <think> ayırıcı (parçalı etiket + sahte önek + kapanmamış etiket)
    let mut sp = ThinkingStreamSplitter::new(None);
    let (r1, c1) = sp.push("<thi");
    let (r2, c2) = sp.push("nk>gizli</th");
    let (r3, c3) = sp.push("ink>yanıt</think>");
    let (r4, c4) = sp.flush();
    let mut sp_prefix = ThinkingStreamSplitter::new(None);
    let (pr1, pc1) = sp_prefix.push("<thi");
    let (pr2, pc2) = sp_prefix.push("s is normal");
    let (pr3, pc3) = sp_prefix.flush();
    let mut sp_open = ThinkingStreamSplitter::new(None);
    let (or1, oc1) = sp_open.push("<think>yarım düşünce");
    let (or2, oc2) = sp_open.flush();
    let thinking_clean = format!("{r1}{r2}{r3}{r4}") == "gizli"
        && format!("{c1}{c2}{c3}{c4}") == "yanıt"
        && format!("{pr1}{pr2}{pr3}").is_empty()
        && format!("{pc1}{pc2}{pc3}") == "<this is normal"
        && format!("{or1}{or2}") == "yarım düşünce"
        && format!("{oc1}{oc2}").is_empty();
    if !thinking_clean {
        failures.push("ThinkingStreamSplitter çıktı hatası".into());
    }

    // 5) OpenAI -> Anthropic + bulut sanitizasyon protokol doğrulaması
    let sample_openai_req = serde_json::json!({
        "model": "claude-sonnet-4-5",
        "max_tokens": 512,
        "reasoning_effort": "high",
        "messages": [
            { "role": "system", "content": "Kısa yanıt ver." },
            { "role": "user", "content": "a.rs ve b.rs oku" },
            {
                "role": "assistant",
                "content": serde_json::Value::Null,
                "tool_calls": [
                    {
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" }
                    },
                    {
                        "id": "call_2",
                        "type": "function",
                        "function": { "name": "read_file", "arguments": "{\"path\":\"b.rs\"}" }
                    }
                ]
            },
            { "role": "tool", "tool_call_id": "call_1", "content": "fn main() {}" },
            { "role": "tool", "tool_call_id": "call_2", "content": "pub fn b() {}" }
        ],
        "tools": [{
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a file",
                "parameters": { "type": "object", "properties": { "path": { "type": "string" } } }
            }
        }]
    });
    let anth = minus_agent::cloud::openai_to_anthropic_payload(&sample_openai_req);
    let anth_msgs = anth.get("messages").and_then(|v| v.as_array());
    // Düşünme bütçesi kullanıcı turunda istenir; araç turunda istenirse Anthropic, geri gönderilmeyen düşünme bölümü
    // yüzünden isteği reddeder.
    let mut first_turn = sample_openai_req.clone();
    first_turn["messages"].as_array_mut().into_iter().for_each(|m| m.truncate(2));
    let first_turn = minus_agent::cloud::openai_to_anthropic_payload(&first_turn);
    let anth_budget = first_turn.pointer("/thinking/budget_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let anth_max = first_turn.get("max_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
    let merged_tool_results = anth_msgs
        .and_then(|m| m.get(2))
        .and_then(|v| v.get("content"))
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
                .count()
        })
        .unwrap_or(0);
    let gem_san = minus_agent::cloud::sanitize_openai_cloud_payload(
        &serde_json::json!({
            "model": "gemini-2.5-pro",
            "cache_prompt": true,
            "stream_options": { "include_usage": true },
            "chat_template_kwargs": { "reasoning_effort": "xhigh" },
            "messages": [{
                "role": "assistant",
                "tool_calls": [{
                    "id": "tc_g1",
                    "type": "function",
                    "function": { "name": "read_file", "arguments": "{}" }
                }]
            }]
        }),
        "gemini",
    );
    let gem_clean = gem_san.get("cache_prompt").is_none()
        && gem_san.get("stream_options").is_none()
        && gem_san.get("chat_template_kwargs").is_none()
        && gem_san.get("reasoning_effort").and_then(|v| v.as_str()) == Some("high")
        && gem_san
            .pointer("/messages/0/tool_calls/0/extra_content/google/thought_signature")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
    let protocol_translation_clean = anth.get("system").and_then(|v| v.as_str()) == Some("Kısa yanıt ver.")
        && anth.get("tools").and_then(|v| v.as_array()).map(|a| a.len() == 1).unwrap_or(false)
        && anth_msgs.map(|m| m.len() == 3).unwrap_or(false)
        && anth_budget > 0
        && anth_max > anth_budget
        && anth_msgs
            .and_then(|m| m.get(1))
            .and_then(|v| v.get("content"))
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
                    .count()
                    == 2
            })
            .unwrap_or(false)
        && merged_tool_results == 2
        && gem_clean;
    if !protocol_translation_clean {
        failures.push("Protokol çeviri / bulut sanitizasyon doğrulaması başarısız".into());
    }

    EvalReport {
        passed: failures.is_empty()
            && passed_cnt == total_cnt
            && fp == 0
            && prefix_stable
            && thinking_clean
            && protocol_translation_clean,
        tool_healing_passed: passed_cnt,
        tool_healing_total: total_cnt,
        false_positive_code_blocks: fp,
        prefix_cache_stable: prefix_stable,
        thinking_stream_clean: thinking_clean,
        protocol_translation_clean,
        failures,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_eval_suite_achieves_100_percent() {
        let rep = run_core_eval_suite();
        assert!(
            rep.passed,
            "Eval başarısız ({}/{}): {:?}",
            rep.tool_healing_passed, rep.tool_healing_total, rep.failures
        );
        assert!(rep.tool_healing_total >= 30);
        assert_eq!(rep.false_positive_code_blocks, 0);
    }
}
