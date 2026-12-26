use crate::context::*;
use serde_json::json;

    #[test]
    fn prefix_stable_prompt_keeps_system_identical_across_turns() {
        let p1 = PrefixStablePrompt::build("Kurallar", "AGENTS", "Çekirdek", "Araçlar", "Dinamik-1", "RAG-1");
        let p2 = PrefixStablePrompt::build("Kurallar", "AGENTS", "Çekirdek", "Araçlar", "Dinamik-2", "RAG-2");
        assert_eq!(p1.system_prefix, p2.system_prefix);
        assert_ne!(p1.wrap_user_message("Soru 1"), p2.wrap_user_message("Soru 2"));
    }

    #[test]
    fn micro_compaction_trims_only_old_tool_outputs() {
        let big = "x".repeat(5000);
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "tool", "content": big}),
            json!({"role": "assistant", "content": "ok"}),
            json!({"role": "tool", "content": "y".repeat(5000)}),
        ];
        let n = micro_compact_tool_results(&mut msgs, 2, 400);
        assert_eq!(n, 1);
        assert!(msgs[1]["content"].as_str().unwrap().len() < 500);
        assert_eq!(msgs[3]["content"].as_str().unwrap().len(), 5000);
    }

    #[test]
    fn generation_run_store_queue_and_checkpoint_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("jarvis_runs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = GenerationRunStore::new(&tmp);
        let id = store.enqueue_prompt("s1", "İlk görev").unwrap();
        assert_eq!(store.list_queued("s1").len(), 1);
        store.mark_prompt_status(id, "done").unwrap();
        assert!(store.list_queued("s1").is_empty());

        store
            .save_checkpoint("r1", "s1", 3, "running", &json!({"step": "test"}))
            .unwrap();
        let cp = store.load_latest_checkpoint("s1").unwrap();
        assert_eq!(cp["round"], json!(3));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn offload_large_tool_output_passthrough_and_file_spill() {
        let (small, path_none) = offload_large_tool_output("dosya_oku", "c1", "kisa cikti", 100, 50);
        assert_eq!(small, "kisa cikti");
        assert!(path_none.is_none());

        let big = (0..120)
            .map(|i| format!("satir-{i}: veri blogu icerigi"))
            .collect::<Vec<_>>()
            .join("\n");
        let (compact, maybe_path) =
            offload_large_tool_output("powershell", "call/42", &big, 500, 300);
        let p = maybe_path.expect("big output should offload to file");
        assert!(p.exists());
        assert_eq!(fs::read_to_string(&p).unwrap(), big);
        assert!(compact.contains("TAM ÇIKTI DOSYAYA KAYDEDİLDİ"));
        assert!(compact.chars().count() < big.chars().count());
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn clear_old_tool_results_leaves_tombstones_and_strips_old_thinking() {
        let big = format!(
            "{}\n[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\temp\\out.txt (2000 karakter, 50 satır). Detay gerekirse dosya_oku ile okuyabilirsin.]",
            "x".repeat(1600)
        );
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "assistant", "content": "plan", "reasoning_content": "eski düşünme"}),
            json!({"role": "tool", "name": "powershell", "content": big}),
            json!({"role": "assistant", "content": "yeni", "reasoning_content": "güncel düşünme"}),
            json!({"role": "tool", "name": "dosya_oku", "content": "y".repeat(2000)}),
        ];
        let n = clear_old_tool_results(&mut msgs, 2, 1000);
        assert_eq!(n, 2);
        assert!(msgs[1].get("reasoning_content").is_none());
        let tomb = msgs[2]["content"].as_str().unwrap();
        assert!(tomb.starts_with("[Temizlendi: powershell çıktısı"));
        assert!(tomb.contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\temp\\out.txt"));
        assert!(msgs[3].get("reasoning_content").is_some());
        assert_eq!(msgs[4]["content"].as_str().unwrap().len(), 2000);
    }

    #[test]
    fn estimate_messages_tokens_counts_multimodal_array_and_tool_calls() {
        let msgs = vec![
            json!({"role": "user", "content": "abcd"}),
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "abcdefgh"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
                ]
            }),
            json!({
                "role": "assistant",
                "content": "",
                "tool_calls": [{"id": "c1", "function": {"name": "dosya_oku", "arguments": "{}"}}]
            }),
        ];
        let total = estimate_messages_tokens(&msgs);
        // 1 (string) + 2 (text) + 256 (image) + tool_calls > 260
        assert!(total > 260, "multimodal + tool_calls tokenları sayılmalı, bulunan: {total}");
    }

    #[test]
    fn dynamic_offload_limits_tightens_as_context_fills() {
        assert_eq!(dynamic_offload_limits(25), (4500, 2200));
        assert_eq!(dynamic_offload_limits(65), (2400, 1200));
        assert_eq!(dynamic_offload_limits(85), (1200, 600));
    }

    #[test]
    fn hard_clamp_context_handles_few_huge_messages_and_many_messages() {
        let huge = "a".repeat(20_000);
        let mut few_msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "tool", "name": "dosya_oku", "content": huge}),
            json!({"role": "user", "content": "devam et"}),
        ];
        let changed = hard_clamp_context(&mut few_msgs, 1500);
        assert!(changed > 0);
        assert!(estimate_messages_tokens(&few_msgs) <= 1500);
        assert_eq!(few_msgs[0]["role"], "system");

        let mut many_msgs = vec![json!({"role": "system", "content": "sys"})];
        for i in 0..12 {
            many_msgs.push(json!({"role": "user", "content": format!("mesaj {i}: {}", "b".repeat(800))}));
        }
        let changed_many = hard_clamp_context(&mut many_msgs, 700);
        assert!(changed_many > 0);
        assert!(estimate_messages_tokens(&many_msgs) <= 700);
        assert_eq!(many_msgs[0]["role"], "system");
    }

    #[test]
    fn is_context_overflow_error_detects_strata_and_llama_errors() {
        assert!(is_context_overflow_error(400, "request (140000 tokens) exceeds the available context size (131072 tokens)"));
        assert!(is_context_overflow_error(400, "{\"error\":{\"code\":\"context_length_exceeded\"}}"));
        assert!(is_context_overflow_error(413, "prompt is too long for model"));
        assert!(!is_context_overflow_error(503, "model loading"));
        assert!(!is_context_overflow_error(400, "invalid json payload"));
    }

    #[test]
    fn hard_clamp_context_never_leaves_orphaned_tool_message_after_drop() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "assistant", "content": "x".repeat(900), "tool_calls": [{"id": "c1", "function": {"name": "dosya_oku", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "name": "dosya_oku", "content": "y".repeat(900)}),
            json!({"role": "user", "content": "z".repeat(900)}),
            json!({"role": "assistant", "content": "devam"}),
            json!({"role": "user", "content": "son soru"}),
        ];
        let _ = hard_clamp_context(&mut msgs, 250);
        // İlk iki mesajdan sonra (system + acil bariyer notu) sıradaki mesaj asla yetim `tool` olmamalı.
        let first_kept_role = msgs
            .iter()
            .skip(1)
            .find(|m| !m["content"].as_str().unwrap_or("").starts_with("[ACİL BAĞLAM BARİYERİ"))
            .and_then(|m| m["role"].as_str())
            .unwrap_or("");
        assert_ne!(first_kept_role, "tool", "yetim tool mesajı kalmamalı: {msgs:?}");
    }

    #[test]
    fn bpe_aware_estimate_tokens_distinguishes_ascii_code_and_turkish() {
        let ascii_prose = "The quick brown fox jumps over the lazy dog and writes clean text here today";
        let json_code = r#"{"role":"tool","tool_call_id":"call_42","args":{"path":"C:\\src\\main.rs","lines":[1,2,3]}}"#;
        let turkish = "Türkçe bağlam sıkıştırma algoritması ölçümlerini doğru şekilde hesaplayıp kaydeder";

        let ascii_per_char = crate::estimate_tokens(ascii_prose) as f64 / ascii_prose.chars().count() as f64;
        let code_per_char = crate::estimate_tokens(json_code) as f64 / json_code.chars().count() as f64;
        let tr_per_char = crate::estimate_tokens(turkish) as f64 / turkish.chars().count() as f64;

        assert!(
            code_per_char > ascii_per_char,
            "Kod/JSON karakter başına daha fazla token tüketmeli: code={code_per_char:.3}, ascii={ascii_per_char:.3}"
        );
        assert!(
            tr_per_char > ascii_per_char,
            "Türkçe/non-ASCII metin karakter başına daha fazla token tüketmeli: tr={tr_per_char:.3}, ascii={ascii_per_char:.3}"
        );
    }

    #[test]
    fn estimate_messages_tokens_counts_reasoning_and_framing_overhead() {
        let base_msg = vec![json!({"role": "assistant", "content": "Kısa yanıt"})];
        let with_reasoning = vec![json!({
            "role": "assistant",
            "content": "Kısa yanıt",
            "reasoning_content": "Adım adım problem analizi ve çözüm stratejisi oluşturuyorum ".repeat(10)
        })];
        let base_tok = estimate_messages_tokens(&base_msg);
        let reason_tok = estimate_messages_tokens(&with_reasoning);
        assert!(base_tok >= 4, "Mesaj çerçeveleme maliyeti (+4) dahil edilmeli: {base_tok}");
        assert!(
            reason_tok > base_tok + 100,
            "reasoning_content token tahminine eklenmeli: base={base_tok}, with_reason={reason_tok}"
        );
    }

    #[test]
    fn hard_clamp_context_prevents_consecutive_user_roles_and_preserves_offload_pointer() {
        let pointer = "[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\temp\\big_log.txt (9000 karakter, 200 satır).]";
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "ilk soru ".repeat(200)}),
            json!({"role": "assistant", "content": "ilk yanıt ".repeat(200)}),
            json!({"role": "tool", "name": "powershell", "content": format!("{}\n{pointer}", "log ".repeat(600))}),
            json!({"role": "user", "content": "ikinci soru ".repeat(150)}),
            json!({"role": "assistant", "content": "ikinci yanıt"}),
            json!({"role": "user", "content": "son soru"}),
        ];
        let changed = hard_clamp_context(&mut msgs, 450);
        assert!(changed > 0);
        assert!(estimate_messages_tokens(&msgs) <= 450);

        // Jinja chat şablon güvenliği: ardışık iki `user` mesajı olmamalı
        for w in msgs.windows(2) {
            let r0 = w[0]["role"].as_str().unwrap_or("");
            let r1 = w[1]["role"].as_str().unwrap_or("");
            assert!(
                !(r0 == "user" && r1 == "user"),
                "Ardışık iki user mesajı oluşmamalı: {msgs:?}"
            );
        }

        // Tek devasa tool mesajı budandığında offload işaretçisi korunmalı
        let mut single_tool = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "tool", "name": "dosya_oku", "content": format!("{}\n{pointer}", "z".repeat(12_000))}),
            json!({"role": "user", "content": "özetle"}),
        ];
        let _ = hard_clamp_context(&mut single_tool, 600);
        let tool_content = single_tool[1]["content"].as_str().unwrap_or("");
        assert!(
            tool_content.contains("TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\temp\\big_log.txt"),
            "Kademe 3 budamasında offload dosya işaretçisi korunmalı: {tool_content}"
        );
    }

    #[test]
    fn full_three_tier_compaction_cascade_reduces_bloated_context() {
        let mut msgs = vec![json!({"role": "system", "content": "Sabit sistem yönergesi"})];
        for i in 0..8 {
            msgs.push(json!({"role": "user", "content": format!("Görev adımı {i}: detaylı inceleme yap")}));
            msgs.push(json!({
                "role": "assistant",
                "content": format!("Adım {i} için araç çalıştırıyorum."),
                "reasoning_content": format!("Uzun düşünme zinciri {i}: {}", "analiz ".repeat(80)),
                "tool_calls": [{"id": format!("c{i}"), "function": {"name": "dosya_oku", "arguments": "{\"path\":\"src/lib.rs\"}"}}]
            }));
            msgs.push(json!({
                "role": "tool",
                "tool_call_id": format!("c{i}"),
                "name": "dosya_oku",
                "content": format!("satirlar {i}:\n{}", "kod_satiri_icerigi_ornek\n".repeat(120))
            }));
        }
        msgs.push(json!({"role": "user", "content": "Şimdi sonucu özetle"}));

        let initial_tok = estimate_messages_tokens(&msgs);
        let cleared = clear_old_tool_results(&mut msgs, 4, 400);
        assert!(cleared > 0);
        let after_t1 = estimate_messages_tokens(&msgs);
        assert!(after_t1 < initial_tok, "Kademe 1 bağlamı azaltmalı");

        let _ = micro_compact_tool_results(&mut msgs, 2, 200);
        let after_t1b = estimate_messages_tokens(&msgs);
        assert!(after_t1b <= after_t1);

        let clamped = hard_clamp_context(&mut msgs, 800);
        assert!(clamped > 0);
        let final_tok = estimate_messages_tokens(&msgs);
        assert!(final_tok <= 800, "Kademe 3 hedef tavanı sağlamalı: {final_tok}");
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs.last().unwrap()["content"], "Şimdi sonucu özetle");
    }
