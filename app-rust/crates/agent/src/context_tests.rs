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

    #[test]
    fn destructive_compaction_summary_preserves_initial_goal_tools_and_where_left_off() {
        let mut msgs = vec![
            json!({"role": "user", "content": "serve de ki minus klasörünü dosya dosya tara ve 15-app.md raporunu yaz"}),
        ];
        for i in 0..45 {
            msgs.push(json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": format!("call_{i}"),
                    "type": "function",
                    "function": {
                        "name": if i % 2 == 0 { "read_file" } else { "write_file" },
                        "arguments": format!(r#"{{"path":"C:\\Users\\serve\\Minus\\rapor_{i}.md"}}"#)
                    }
                }]
            }));
            msgs.push(json!({
                "role": "tool",
                "tool_call_id": format!("call_{i}"),
                "name": if i % 2 == 0 { "read_file" } else { "write_file" },
                "content": format!("ok_{i}: {}", "veri ".repeat(400))
            }));
        }
        msgs.push(json!({
            "role": "assistant",
            "content": "Şu an 15-app.md raporu tamamlandı, sırada 16-mimari.md denetimi kaldı."
        }));

        let summary = crate::build_compaction_summary(&msgs, 3500);
        assert!(summary.contains("minus klasörünü"), "ilk kullanıcı hedefi kayboldu:\n{summary}");
        assert!(summary.contains("15-app.md"), "ilk hedef dosya adı kayboldu:\n{summary}");
        assert!(summary.contains("read_file(") || summary.contains("write_file("), "content:null tool_calls kayboldu:\n{summary}");
        assert!(summary.contains("16-mimari.md"), "kalınan yer kayboldu:\n{summary}");

        let transcript = crate::build_compaction_transcript(&msgs, 24_000);
        assert!(transcript.contains("[İLK KULLANICI İSTEĞİ #1]"), "transkript ilk isteği başa sabitlemeli");
        assert!(transcript.contains("16-mimari.md"), "transkript son durumu korumalı");
        assert!(transcript.contains("read_file("), "transkript tool_calls çağrılarını içermeli");
    }

    #[test]
    fn destructive_multi_round_recompaction_never_loses_first_turn_goal() {
        let round1_msgs = vec![
            json!({"role": "user", "content": "İlk hedef: ALPHA_PROJE_99 çekirdek mimarisini denetle"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c1", "function": {"name": "read_file", "arguments": r#"{"path":"crates/core/src/lib.rs"}"#}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "name": "read_file", "content": "core okundu"}),
            json!({"role": "assistant", "content": "Faz 1 bitti: core crate temiz."}),
        ];
        let s1 = crate::build_compaction_summary(&round1_msgs, 2400);
        assert!(s1.contains("ALPHA_PROJE_99"));

        let mut round2_msgs = vec![
            json!({"role": "assistant", "content": format!("[Bağlam Sıkıştırma Özeti]\n\n{s1}")}),
        ];
        for i in 0..25 {
            round2_msgs.push(json!({"role": "user", "content": format!("Faz 2 adım {i}: {}", "x".repeat(300))}));
            round2_msgs.push(json!({"role": "assistant", "content": format!("Faz 2 yanıt {i}")}));
        }
        round2_msgs.push(json!({"role": "assistant", "content": "Şimdi BETA_FAZ_77 modülünde kaldık."}));

        let s2 = crate::build_compaction_summary(&round2_msgs, 3200);
        assert!(s2.contains("ALPHA_PROJE_99"), "2. sıkıştırmada 1. tur hedefi kayboldu:\n{s2}");
        assert!(s2.contains("BETA_FAZ_77"), "2. sıkıştırmada son kalınan yer kayboldu:\n{s2}");
    }

    #[test]
    fn destructive_hard_clamp_context_preserves_structured_summary_of_dropped_messages() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "KÖK_HEDEF_XYZ: tüm modülleri test et ve raporla"}),
        ];
        for i in 0..16 {
            msgs.push(json!({"role": "assistant", "content": format!("Adım {i} tamamlandı: {}", "k".repeat(700))}));
            msgs.push(json!({"role": "user", "content": format!("Devam et {i}")}));
        }
        msgs.push(json!({"role": "user", "content": "Şimdi ne kaldı?"}));

        let changed = hard_clamp_context(&mut msgs, 900);
        assert!(changed > 0);
        assert!(estimate_messages_tokens(&msgs) <= 900, "token tavanı aşıldı: {}", estimate_messages_tokens(&msgs));
        let joined = msgs.iter().filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("ACİL BAĞLAM BARİYERİ"), "acil bariyer notu eksik");
        assert!(joined.contains("KÖK_HEDEF_XYZ"), "acil bariyer ilk kullanıcı hedefini kaybetti:\n{joined}");
    }

    #[test]
    fn destructive_anchored_iterative_merge_and_error_offload_preservation() {
        let msgs = vec![
            json!({"role": "assistant", "content": "[Bağlam Sıkıştırma Özeti]\n\n### 1. Ana Hedef\nİLK_ÇAPA_HEDEF_55"}),
            json!({"role": "user", "content": "Şimdi release derle ve kopyala"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c_err", "function": {"name": "powershell", "arguments": r#"{"command":"copy Minus.exe"}"#}}]}),
            json!({"role": "tool", "tool_call_id": "c_err", "name": "powershell", "content": "Hata: EBUSY resource busy or locked\n[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\Users\\serve\\Minus\\tmp\\out_123.txt]"}),
            json!({"role": "assistant", "content": "Minus açık olduğu için EBUSY aldık, kapatılması bekleniyor."}),
        ];

        let transcript = crate::build_compaction_transcript(&msgs, 24_000);
        assert!(transcript.contains("<mevcut_ozet>"), "önceki özet varsa Anchored Iterative Merge (<mevcut_ozet>) kullanılmalı");
        assert!(transcript.contains("<yeni_turlar>"), "<yeni_turlar> bloğu eksik");
        assert!(transcript.contains("İLK_ÇAPA_HEDEF_55"), "çapa hedef kayboldu");

        let summary = crate::build_compaction_summary(&msgs, 3500);
        assert!(summary.contains("Hatalar ve Başarısız Denemeler"), "hata bölümü eksik:\n{summary}");
        assert!(summary.contains("EBUSY"), "başarısız deneme (EBUSY) kayboldu:\n{summary}");
        assert!(summary.contains("out_123.txt"), "diske aktarılan dosya yolu kayboldu:\n{summary}");
    }

    #[test]
    fn hard_clamp_context_trims_multimodal_array_and_respects_tight_budget() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": format!("MULTIMODAL_GOAL: {}", "m".repeat(6000))},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
                ]
            }),
            json!({"role": "assistant", "content": "a".repeat(5000)}),
            json!({"role": "user", "content": "b".repeat(5000)}),
            json!({"role": "assistant", "content": "c".repeat(5000)}),
        ];
        let changed = hard_clamp_context(&mut msgs, 800);
        assert!(changed > 0);
        assert!(
            estimate_messages_tokens(&msgs) <= 800,
            "multimodal + bariyer sonrası token tavanı aşılmamalı: {}",
            estimate_messages_tokens(&msgs)
        );
    }

    #[test]
    fn dynamic_transcript_budget_and_custom_compaction_threshold() {
        assert_eq!(crate::recommended_compaction_transcript_chars(0), 24_000);
        assert_eq!(crate::recommended_compaction_transcript_chars(16_384), 24_000);
        assert_eq!(crate::recommended_compaction_transcript_chars(262_144), 120_000);
        assert!(!crate::needs_compaction_at(84, 100, 85));
        assert!(crate::needs_compaction_at(85, 100, 85));
        assert!(crate::is_compaction_summary_text("[OTOMATIK COMPACTION OZETI]\nx"));
        assert!(crate::is_compaction_summary_text("[ACİL BAĞLAM BARİYERİ — 3 eski mesaj]"));
    }
