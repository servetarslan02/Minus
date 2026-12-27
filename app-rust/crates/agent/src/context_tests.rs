use crate::context::*;
use serde_json::json;

    #[test]
    fn prefix_stable_prompt_keeps_system_identical_across_turns() {
        let p1 = PrefixStablePrompt::build("Kurallar", "AGENTS", "Çekirdek", "Araçlar", "Dinamik-1", "RAG-1");
        let p2 = PrefixStablePrompt::build("Kurallar", "AGENTS", "Çekirdek", "Araçlar", "Dinamik-2", "RAG-2");
        assert_eq!(p1.system_prefix, p2.system_prefix);
        let w1 = p1.wrap_user_message("Soru 1");
        let w2 = p2.wrap_user_message("Soru 2");
        assert_ne!(w1, w2);
        assert!(w1.starts_with("Soru 1"), "Kullanıcı mesajı en başta olmalı");
        assert!(w1.contains("<sistem_arka_plan_baglami>"));
        assert!(w1.contains("Dinamik-1"));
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
