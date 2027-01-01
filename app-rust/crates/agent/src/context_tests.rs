use crate::context::*;
use serde_json::json;

    #[test]
    fn prefix_stable_prompt_keeps_system_identical_across_turns() {
        let system = || system_prompt(&["Kurallar", "", " AGENTS ", "Araçlar"]);
        assert_eq!(system(), "Kurallar\n\nAGENTS\n\nAraçlar");
        let wrapped = wrap_user_message("Soru 1", "Session folder: `C:\\x`", "Hafıza-1");
        assert!(wrapped.starts_with("Soru 1"), "Kullanıcı mesajı en başta olmalı");
        assert!(wrapped.contains("<session_info>\nSession folder: `C:\\x`\n</session_info>"));
        assert!(wrapped.contains("<sistem_arka_plan_baglami>") && wrapped.contains("Hafıza-1"));
        assert_eq!(strip_wrapped_context(&wrapped), "Soru 1");
        assert_eq!(wrap_user_message("Soru 2", "", " "), "Soru 2");
        assert_eq!(extract_goal_and_constraints(&wrapped).goal_summary, "Soru 1");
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
        let tmp = std::env::temp_dir().join(format!("minus_runs_{}", std::process::id()));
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
        let (small, path_none) = offload_large_tool_output("read_file", "c1", "kisa cikti", 100, 50);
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
    fn old_written_text_leaves_the_path_and_what_it_was() {
        let call = |name: &str, args: Value| json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": "1", "type": "function", "function": { "name": name, "arguments": args.to_string() } }] });
        let args = |m: &Value| serde_json::from_str::<Value>(m["tool_calls"][0]["function"]["arguments"].as_str().unwrap()).unwrap();
        let long = format!("\n# Başlık \"tırnaklı\"\n{}", "satır ğüş\n".repeat(200));
        let mut write = call("write_file", json!({ "path": "C:\\iş\\a.md", "content": long }));
        assert!(clear_old_message(&mut write, 600));
        let left = args(&write);
        assert_eq!(left["path"], "C:\\iş\\a.md");
        let text = left["content"].as_str().unwrap();
        assert!(is_cleared_text(text) && text.contains("202 satır") && text.contains("# Başlık \"tırnaklı\"") && text.chars().count() < 250, "{text}");
        let once = write.clone();
        assert!(!clear_old_message(&mut write, 600) && write == once, "ikinci kez değişmez");
        let mut edit = call("edit_file", json!({ "path": "a", "old_text": "kısa", "new_text": long, "replace_all": true }));
        assert!(clear_old_message(&mut edit, 600));
        assert_eq!((&args(&edit)["old_text"], &args(&edit)["replace_all"]), (&json!("kısa"), &json!(true)));
        for mut same in [call("write_file", json!({ "path": "a", "content": "kısa" })), call("read_file", json!({ "path": "k\\\\".repeat(400) })), json!({ "role": "assistant", "tool_calls": [{ "function": { "name": "write_file", "arguments": "{bozuk" } }] })] {
            let before = same.clone();
            assert!(!clear_old_message(&mut same, 600) && same == before);
        }
    }

    #[test]
    fn old_commands_and_notes_keep_what_the_model_needs_and_cannot_be_sent_again() {
        let long = |w: &str| format!("{w} ").repeat(300);
        let script = format!("cd C:\\iş\n{}\nnpm run son", long("echo x;"));
        let cases = [
            ("powershell", json!({ "command": script, "cwd": "C:\\iş" }), "/command", ["komut, 3 satır", "başı: cd C:\\iş", "npm run son]"]),
            ("run_background_job", json!({ "command": script }), "/command", ["komut, ", "cd C:", "npm run son]"]),
            ("call_expert_tool", json!({ "tool": "note_write", "args": { "name": "alınacak", "content": long("süt") } }), "/args/content", ["uzun metin, 1 satır", "başı: süt", "süt]"]),
            ("call_expert_tool", json!({ "server": "unity", "tool": "run", "args": { "steps": [{ "script": long("adım"), "object_id": "k7" }] } }), "/args/steps/0/script", ["komut", "adım", "]"]),
            ("memory_add", json!({ "content": long("bilgi"), "category": "user" }), "/content", ["uzun metin", "bilgi", "]"]),
        ];
        for (name, args, field, wanted) in cases {
            let mut msg = json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": "1", "type": "function", "function": { "name": name, "arguments": args.to_string() } }] });
            assert!(copied_mark_error(&args).is_none());
            assert!(clear_old_message(&mut msg, 600), "{name}");
            let mut left: Value = serde_json::from_str(msg["tool_calls"][0]["function"]["arguments"].as_str().unwrap()).unwrap();
            let text = left.pointer(field).unwrap().as_str().unwrap().to_string();
            assert!(wanted.iter().all(|w| text.contains(w)) && !text.contains('\n') && text.chars().count() < 450, "{text}");
            assert!(copied_mark_error(&left).is_some(), "{name}: yer tutucu araca ulaşmamalı");
            *left.pointer_mut(field).unwrap() = args.pointer(field).unwrap().clone();
            assert_eq!(left, args, "{name}: öteki alanlar aynen kalır");
        }
        // Parametreleri metin olarak yazılmış iç çağrı: ad kalır.
        let inner = json!({ "name": "liste", "content": long("süt") }).to_string();
        let mut msg = json!({ "role": "assistant", "tool_calls": [{ "function": { "name": "call_expert_tool", "arguments": json!({ "tool": "note_write", "args": inner }).to_string() } }] });
        assert!(clear_old_message(&mut msg, 600) && msg.to_string().contains("liste") && msg.to_string().len() < 700);
        for fine in ["[Temizlendi:", "let s = \"[Temizlendi: 5 krk\"", "süt"] {
            assert!(copied_mark_error(&json!({ "query": fine })).is_none(), "{fine}");
        }
        assert!(copied_mark_error(&json!({ "command": "  \"[Temizlendi: komut, 2 satır, 900 krk, başı: a" })).is_some());
    }

    #[test]
    fn clear_old_tool_results_leaves_tombstones_and_strips_old_thinking() {
        let big = format!(
            "{}\n[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\temp\\out.txt (2000 karakter, 50 satır). Detay gerekirse read_file ile okuyabilirsin.]",
            "x".repeat(1600)
        );
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "assistant", "content": "plan", "reasoning_content": "eski düşünme"}),
            json!({"role": "tool", "name": "powershell", "content": big}),
            json!({"role": "assistant", "content": "yeni", "reasoning_content": "güncel düşünme"}),
            json!({"role": "tool", "name": "read_file", "content": "y".repeat(2000)}),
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
                "tool_calls": [{"id": "c1", "function": {"name": "read_file", "arguments": "{}"}}]
            }),
        ];
        let total = estimate_messages_tokens(&msgs);
        // 1 (string) + 2 (text) + 256 (image) + tool_calls > 260
        assert!(total > 260, "multimodal + tool_calls tokenları sayılmalı, bulunan: {total}");
    }

    #[test]
    fn hard_clamp_context_handles_few_huge_messages_and_many_messages() {
        let huge = "a".repeat(20_000);
        let mut few_msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "tool", "name": "read_file", "content": huge}),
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
            json!({"role": "assistant", "content": "x".repeat(900), "tool_calls": [{"id": "c1", "function": {"name": "read_file", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "name": "read_file", "content": "y".repeat(900)}),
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
    fn local_summary_keeps_errors_and_offloaded_paths() {
        let msgs = vec![
            json!({"role": "assistant", "content": "[Bağlam Sıkıştırma Özeti]\n\n### 1. Ana Hedef\nİLK_ÇAPA_HEDEF_55"}),
            json!({"role": "user", "content": "Şimdi release derle ve kopyala"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c_err", "function": {"name": "powershell", "arguments": r#"{"command":"copy Minus.exe"}"#}}]}),
            json!({"role": "tool", "tool_call_id": "c_err", "name": "powershell", "content": "Hata: EBUSY resource busy or locked\n[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: C:\\Users\\serve\\Minus\\tmp\\out_123.txt]"}),
            json!({"role": "assistant", "content": "Minus açık olduğu için EBUSY aldık, kapatılması bekleniyor."}),
        ];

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
        assert!(estimate_messages_tokens(&msgs) <= 800);
        // Ardışık user/user rol hatası oluşmamalı (multimodal user dahil)
        for w in msgs.windows(2) {
            let r0 = w[0].get("role").and_then(|v| v.as_str()).unwrap_or("");
            let r1 = w[1].get("role").and_then(|v| v.as_str()).unwrap_or("");
            assert!(!(r0 == "user" && r1 == "user"), "multimodal compaction sonrası ardışık user/user oluştu");
        }
    }

    #[test]
    fn hard_clamp_context_never_leaves_orphan_tool_when_len_is_four() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [
                    {"id": "tc1", "type": "function", "function": {"name": "read_file", "arguments": "{}"}},
                    {"id": "tc2", "type": "function", "function": {"name": "read_file", "arguments": "{}"}}
                ]
            }),
            json!({"role": "tool", "tool_call_id": "tc1", "content": "x".repeat(4000)}),
            json!({"role": "tool", "tool_call_id": "tc2", "content": "y".repeat(4000)}),
        ];
        let _ = hard_clamp_context(&mut msgs, 200);
        // Yetim tool mesajı (önünde assistant tool_calls olmadan) asla kalamaz
        for (i, m) in msgs.iter().enumerate() {
            if m.get("role").and_then(|v| v.as_str()) == Some("tool") {
                assert!(i > 0, "index 0'da tool olamaz");
                let prev_role = msgs[i - 1].get("role").and_then(|v| v.as_str()).unwrap_or("");
                assert!(
                    prev_role == "tool" || (prev_role == "assistant" && msgs[i - 1].get("tool_calls").is_some()),
                    "yetim tool mesajı kaldı: {:?}",
                    msgs
                );
            }
        }
    }

    #[test]
    fn healing_rejects_non_object_args_and_handles_commonmark_fences_and_raw_newlines() {
        assert!(crate::heal_tool_arguments("123").is_err());
        assert!(crate::heal_tool_arguments("[1,2,3]").is_err());
        assert!(crate::heal_tool_arguments("\"plain\"").is_err());
        let (v, healed) = crate::heal_tool_arguments("{\"content\": \"satir1\nsatir2\tsekme\"}").unwrap();
        assert!(healed);
        assert_eq!(v["content"].as_str(), Some("satir1\nsatir2\tsekme"));

        // 4-backtick, tilde fence, çift backtick inline, gömülü ``` ve recall: yanlış pozitif vermemeli
        assert!(crate::extract_healed_tool_calls(
            "````md\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"dir\"}}</tool_call>\n```\n````"
        ).is_empty());
        assert!(crate::extract_healed_tool_calls(
            "~~~xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"dir\"}}</tool_call>\n~~~"
        ).is_empty());
        assert!(crate::extract_healed_tool_calls(
            "``<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"dir\"}}</tool_call>``"
        ).is_empty());
        assert!(crate::extract_healed_tool_calls(
            "recall: powershell{\"command\":\"dir\"}"
        ).is_empty());
    }

    #[test]
    fn compaction_summary_headers_are_recognised() {
        assert!(crate::is_compaction_summary_text(&format!("{}\nx", crate::SUMMARY_HEADER)));
        assert!(crate::is_compaction_summary_text("[OTOMATIK COMPACTION OZETI]\nx"));
        assert!(crate::is_compaction_summary_text("[ACİL BAĞLAM BARİYERİ — 3 eski mesaj]"));
    }

    #[test]
    fn hard_clamp_context_drops_all_trailing_tools_on_multi_tool_pair_without_orphan() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "x".repeat(900)}),
            json!({"role": "assistant", "content": "y".repeat(900), "tool_calls": [
                {"id": "c1", "function": {"name": "read_file", "arguments": "{}"}},
                {"id": "c2", "function": {"name": "search_files", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c1", "name": "read_file", "content": "t1 ".repeat(400)}),
            json!({"role": "tool", "tool_call_id": "c2", "name": "search_files", "content": "t2 ".repeat(400)}),
        ];
        let _ = hard_clamp_context(&mut msgs, 220);
        for (i, m) in msgs.iter().enumerate() {
            if m["role"] == "tool" {
                let prev_has_tc = i > 0
                    && msgs[i - 1]["role"] == "assistant"
                    && msgs[i - 1].get("tool_calls").is_some();
                let prev_is_tool = i > 0 && msgs[i - 1]["role"] == "tool";
                assert!(
                    prev_has_tc || prev_is_tool,
                    "yetim tool mesajı index {i}'de kaldı: {msgs:?}"
                );
            }
        }
    }

    #[test]
    fn hard_clamp_context_merges_notice_into_multimodal_user_without_consecutive_users() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": format!("ESKI_HEDEF: {}", "u".repeat(1200))}),
            json!({"role": "assistant", "content": "a".repeat(1200)}),
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "ekran görüntüsünü incele"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
                ]
            }),
            json!({"role": "assistant", "content": "inceliyorum"}),
        ];
        let _ = hard_clamp_context(&mut msgs, 450);
        for w in msgs.windows(2) {
            assert!(
                !(w[0]["role"] == "user" && w[1]["role"] == "user"),
                "ardışık user/user oluşmamalı: {msgs:?}"
            );
        }
    }

    #[test]
    fn hard_clamp_context_handles_systemless_messages_and_trim_head_tail_tiny_limit() {
        let mut msgs = vec![
            json!({"role": "user", "content": "a".repeat(5000)}),
            json!({"role": "assistant", "content": "b".repeat(5000)}),
            json!({"role": "user", "content": "son soru"}),
        ];
        let changed = hard_clamp_context(&mut msgs, 500);
        assert!(changed > 0);
        assert!(estimate_messages_tokens(&msgs) <= 500);

        let tiny = crate::trim_head_tail("abcdefghijklmnopqrstuvwxyz", 10);
        assert_eq!(tiny.chars().count(), 10);
        assert_eq!(tiny, "abcdefghij");
        assert_eq!(crate::trim_head_tail("abc", 0), "");
    }

    #[test]
    fn redact_compaction_secrets_masks_api_keys_and_bearer_tokens() {
        let key_oa = concat!("sk-", "proj-1234567890abcdef123456");
        let key_gm = concat!("AIza", "SyD1234567890abcdef1234567890");
        let jwt_1 = concat!("eyJhbGciOi", "JIUzI1NiIsInR5cCI6IkpXVCJ9.abc.def");
        let raw = format!(
            "Türkçe İİİİİİ öçşğü OpenAI key {key_oa} ve Gemini {key_gm} ve header Bearer {jwt_1} ile C:\\Users\\serve\\Minus\\rapor.md okundu."
        );
        let clean = crate::redact_compaction_secrets(&raw);
        assert!(!clean.contains(concat!("sk-", "proj-1234567890")));
        assert!(!clean.contains(concat!("AIza", "SyD1234567890")));
        assert!(!clean.contains(concat!("eyJhbGciOi", "JIUzI1Ni")));
        assert!(clean.contains("[REDACTED_SECRET]"));
        assert!(clean.contains("Bearer [REDACTED_TOKEN]"));
        assert!(clean.contains("C:\\Users\\serve\\Minus\\rapor.md"));
    }

    #[test]
    fn ordinary_names_and_words_are_not_secrets() {
        for text in ["src/task-scheduler-service.rs", "docs/risk-assessment-2026.md", "Basic configuration of the app", "bearer authentication-required here", "disk-cleanup-utility.exe ğ"] {
            assert_eq!(crate::redact_compaction_secrets(text), text);
        }
        let key = ["sk", "-proj-abcdefghij1234567890"].concat();
        for text in [format!("key={key}"), format!("\"{key}\""), format!("ğ {key}"), "Authorization: Basic dXNlcjpwYXNzd29yZA==".to_string()] {
            assert!(crate::redact_compaction_secrets(&text).contains("[REDACTED_"), "{text}");
        }
    }

    #[test]
    fn offload_large_tool_output_redacts_secrets_on_disk_and_records_metrics() {
        let key_oa2 = concat!("sk-", "proj-9876543210abcdef98765432");
        let jwt_2 = concat!("eyJhbGciOi", "JIUzI1NiIsInR5cCI6IkpXVCJ9.xyz.123");
        let secret_payload = format!(
            "ENV_DUMP: {key_oa2}\nAuthorization: Bearer {jwt_2}\n{}",
            "log satiri ".repeat(120)
        );
        let (preview, path_opt) = offload_large_tool_output("powershell", "sec_test", &secret_payload, 200, 150);
        let p = path_opt.expect("offload file should be written");
        let on_disk = fs::read_to_string(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert!(!on_disk.contains(concat!("sk-", "proj-9876543210")), "API anahtarı diske açık yazılmamalı");
        assert!(!on_disk.contains(concat!("eyJhbGciOi", "JIUzI1Ni")), "Bearer token diske açık yazılmamalı");
        assert!(on_disk.contains("[REDACTED_SECRET]"));
        assert!(on_disk.contains("Bearer [REDACTED_TOKEN]"));
        assert!(!preview.contains(concat!("sk-", "proj-9876543210")));

        record_compaction_metric("test_reason", "test_source", 1500);
        record_compaction_metric("test_reason", "test_source", 500);
        let after = compaction_metrics_snapshot();
        assert_eq!((&after["test_reason"], &after["test_source"]), (&json!(2), &json!(2)));
        assert!(after["total"].as_u64() >= Some(2) && after["tokens_saved"].as_u64() >= Some(2000));
    }

    #[test]
    fn prepend_notice_handles_null_content_user_without_consecutive_users() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": null}),
        ];
        prepend_notice_to_or_insert_user(&mut msgs, 1, "ACİL NOT");
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1]["role"], "user");
        assert_eq!(msgs[1]["content"], "ACİL NOT");
    }

    #[test]
    fn estimate_messages_tokens_respects_image_detail_and_metadata_fields() {
        let low_img = vec![json!({
            "role": "user",
            "content": [{"type": "image_url", "image_url": {"url": "data:image/png;base64,AA", "detail": "low"}}]
        })];
        let high_img = vec![json!({
            "role": "user",
            "content": [{"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}}]
        })];
        let t_low = estimate_messages_tokens(&low_img);
        let t_high = estimate_messages_tokens(&high_img);
        assert!((260..400).contains(&t_low), "low detail 256 olmalı: {t_low}");
        assert!(t_high >= 1024, "unspecified/high detail 1024 olmalı: {t_high}");

        let with_meta = vec![json!({
            "role": "tool",
            "name": "very_long_tool_name_for_accounting",
            "tool_call_id": "call_1234567890_abcdef",
            "content": [{"type": "input_audio", "input_audio": {"data": "AAAA"}}]
        })];
        let without_meta = vec![json!({"role": "tool", "content": ""})];
        assert!(estimate_messages_tokens(&with_meta) > estimate_messages_tokens(&without_meta) + 250);
    }

    #[test]
    fn destructive_hard_clamp_preserves_barrier_atomic_groups_and_reports_under_target() {
        let mut msgs = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "tool", "tool_call_id": "orphan_0", "content": "yetim ".repeat(300)}),
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": "c1", "function": {"name": "read_file", "arguments": "{}"}},
                {"id": "c2", "function": {"name": "read_file", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "t1 ".repeat(300)}),
            json!({"role": "tool", "tool_call_id": "c2", "content": "t2 ".repeat(300)}),
            json!({"role": "user", "content": "orta ".repeat(300)}),
            json!({"role": "assistant", "content": "yanıt ".repeat(300)}),
            json!({"role": "user", "content": "son mesaj"}),
        ];
        let (changes, under_target) = hard_clamp_context_checked(&mut msgs, 450);
        assert!(changes > 0);
        assert!(under_target, "hedef altına inmeliydi: {}", estimate_messages_tokens(&msgs));
        assert!(msgs.iter().any(|m| m["content"].as_str().unwrap_or("").starts_with("[ACİL BAĞLAM BARİYERİ")));
        // Yetim tool mesajı olmamalı
        for (i, m) in msgs.iter().enumerate() {
            if m["role"] == "tool" {
                assert!(i > 0);
                let prev = &msgs[i - 1];
                assert!(prev["role"] == "tool" || (prev["role"] == "assistant" && prev.get("tool_calls").is_some()));
            }
        }

        // İmkansız bütçe (1 token) -> under_target false dönmeli, bariyer notu korunmalı
        let mut tight = vec![
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "a".repeat(2000)}),
            json!({"role": "assistant", "content": "b".repeat(2000)}),
            json!({"role": "user", "content": "c".repeat(2000)}),
        ];
        let (_c2, under2) = hard_clamp_context_checked(&mut tight, 1);
        assert!(!under2);
    }

    #[test]
    fn p2_paket05_to_08_regressions_and_destructive_boundaries() {
        // P05-7: case-insensitive </sistem_arka_plan_baglami> escape in dynamic_turn_context
        let wrapped = wrap_user_message("hello", "", "rag </SiStEm_ArKa_PlAn_BaGlAmI> <SiStEm_ArKa_PlAn_BaGlAmI>");
        assert!(wrapped.contains("[/sistem_arka_plan_baglami]"));
        assert!(wrapped.contains("[sistem_arka_plan_baglami]"));
        assert_eq!(wrapped.to_ascii_lowercase().matches("</sistem_arka_plan_baglami>").count(), 1);

        // P05-8: load_instruction_files CRLF normalization + 256 KiB cap
        let tmp = std::env::temp_dir().join(format!("minus_p05_instr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let big = format!("line1\r\nline2\r{}", "x".repeat(300 * 1024));
        std::fs::write(tmp.join("AGENTS.md"), &big).unwrap();
        let loaded = load_instruction_files(&tmp, Some(&tmp));
        assert!(!loaded.contains('\r'));
        assert!(loaded.contains("line1\nline2\n"));
        assert!(loaded.len() < 10_000);
        let _ = std::fs::remove_dir_all(&tmp);

        // P05-9 & P05-10: offload PID/read_file + micro_compact preserves [Temizlendi: and [TAM ÇIKTI
        let raw = format!("HEAD {}\nTAIL", "A".repeat(3000));
        let (offloaded, path_opt) = offload_large_tool_output("run_cmd", "c1", &raw, 1000, 300);
        let p = path_opt.expect("offload file created");
        assert!(p.file_name().unwrap().to_string_lossy().contains(&format!("_{}_", std::process::id())));
        assert!(offloaded.contains("read_file"));
        let _ = std::fs::remove_file(&p);

        let mut msgs = vec![
            json!({"role": "tool", "content": format!("[Temizlendi: test] {}", "z".repeat(1200))}),
            json!({"role": "tool", "content": offloaded.clone()}),
            json!({"role": "user", "content": "recent"}),
        ];
        let compacted = micro_compact_tool_results(&mut msgs, 1, 200);
        assert_eq!(compacted, 1, "[Temizlendi: mesajı atlanmalıydı");
        assert!(msgs[1]["content"].as_str().unwrap().contains("[TAM ÇIKTI DOSYAYA KAYDEDİLDİ:"));

        // P05-11: expanded context overflow patterns
        assert!(is_context_overflow_error(400, "exceeds context window"));
        assert!(is_context_overflow_error(413, "Input is too long for model"));
        assert!(is_context_overflow_error(413, "Request too large"));
        assert!(is_context_overflow_error(400, "token limit reached"));
        assert!(!is_context_overflow_error(404, "context window"));

        // P05-12 & P05-14: multiline inline backticks & ~~~ fence repair
        let md = "text `multi\nline <tool_call>{\"name\":\"x\"}</tool_call>` real <tool_call>{\"name\":\"ok\"}</tool_call>";
        let parsed = crate::extract_healed_tool_calls(md);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "ok");
        let repaired = crate::repair_relaxed_json("~~~json\n{\"a\": 1,}\n~~~").expect("tilde fence");
        assert_eq!(repaired["a"], json!(1));

        // P05-15: unrepairable string arguments preserved as _raw
        let raw_tc = "<tool_call>{\"name\":\"demo\",\"arguments\":\"not-json{{{\"}</tool_call>";
        let healed = crate::healing::extract_healed_tool_calls(raw_tc);
        assert_eq!(healed.len(), 1);
        assert_eq!(healed[0].arguments["_raw"], json!("not-json{{{"));

        // P06-9: expanded secret redaction (glpat, hf_, ASIA, ya29, Basic, PEM private key)
        let sec = "glpat-abcdefghijklmnop hf_1234567890abcdef ASIA1234567890ABCDEF ya29.a0AfH6SMBx12345678 Basic dXNlcjpwYXNzMTIzNDU2 -----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----";
        let red = crate::redact_compaction_secrets(sec);
        assert!(!red.contains("glpat-"));
        assert!(!red.contains("hf_1234"));
        assert!(!red.contains("ASIA1234"));
        assert!(!red.contains("ya29."));
        assert!(!red.contains("dXNlcjpwYXNz"));
        assert!(red.contains("[REDACTED_PRIVATE_KEY]"));

        // P07-9: sanitize_openai_cloud_payload preserves stream_options when streaming on OpenAI
        let p_stream = json!({"model": "gpt-4o", "stream": true, "stream_options": {"include_usage": true}});
        let s_openai = crate::cloud::sanitize_openai_cloud_payload(&p_stream, "openai");
        assert_eq!(s_openai["stream_options"]["include_usage"], json!(true));
        let s_gemini = crate::cloud::sanitize_openai_cloud_payload(&p_stream, "gemini");
        assert!(s_gemini.get("stream_options").is_none());

        // P08-8: read_strata_log_tail handles >256 KiB log file safely without OOM
        let log_dir = std::env::temp_dir().join(format!("minus_p08_log_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&log_dir);
        std::fs::create_dir_all(&log_dir).unwrap();
        let mut big_log = "OLD_LINE\n".repeat(40_000);
        big_log.push_str("FINAL_SENTINEL_1\nFINAL_SENTINEL_2\n");
        std::fs::write(log_dir.join("strata-server.log"), &big_log).unwrap();
        let tail = crate::strata_mgr::read_strata_log_tail(&log_dir, 2);
        assert_eq!(tail, vec!["FINAL_SENTINEL_1", "FINAL_SENTINEL_2"]);
        let _ = std::fs::remove_dir_all(&log_dir);
    }

    #[test]
    fn own_user_text_drops_every_injected_section() {
        let first = wrap_user_message("Raporu yaz", "Session folder: `C:\\x`", "- eski kayıt");
        let second = wrap_user_message("Bir de tablo ekle", "", "- başka kayıt");
        assert_eq!(own_user_text(&format!("{first}\n\n{second}")), "Raporu yaz\n\nBir de tablo ekle");
        assert_eq!(own_user_text("sade metin"), "sade metin");
    }

    #[test]
    fn goal_persistence_extracts_and_merges_constraints() {
        let prompt = "Minus içinde yeni auth katmanı kur. Eski API uçlarına dokunma! Kullanıcı verilerini asla silme. Sadece crates/app içinde çalış.";
        let mut goal = extract_goal_and_constraints(prompt);
        assert!(goal.goal_summary.contains("Minus içinde yeni auth katmanı kur"));
        assert!(goal.constraints.iter().any(|c| c.contains("dokunma")));
        assert!(goal.constraints.iter().any(|c| c.contains("silme")));
        assert!(goal.constraints.iter().any(|c| c.contains("Sadece")));

        // Sonraki turda gelen yeni kısıt ana hedefi ezmeden eklenmeli
        let added = merge_goal_constraints(&mut goal, "Performans testi için canlı veritabanını kapatma.");
        assert!(added);
        assert!(goal.goal_summary.contains("Minus içinde yeni auth katmanı kur"));
        assert!(goal.constraints.iter().any(|c| c.contains("kapatma")));
    }

    #[test]
    fn checkpoint_resume_builds_prompt_and_marks_resumed() {
        let dir = std::env::temp_dir().join(format!("minus_ckpt_resume_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = GenerationRunStore::new(&dir);

        let st = json!({
            "goal_summary": "API katmanını güncelle",
            "completed_rounds": 3,
            "last_tool": "edit_file",
            "mutated_paths": ["src/main.rs", "src/lib.rs"]
        });
        store
            .save_checkpoint("run_1", "sess_r1", 3, "interrupted", &st)
            .unwrap();

        let ckpt = store.load_latest_checkpoint("sess_r1").expect("checkpoint");
        assert_eq!(ckpt["status"], json!("interrupted"));
        let prompt = GenerationRunStore::build_resume_prompt_from_checkpoint(&ckpt)
            .expect("resume prompt");
        assert!(prompt.contains("[KESİNTİDEN DEVAM — KALINAN DURUM]"));
        assert!(prompt.contains("API katmanını güncelle"));
        assert!(prompt.contains("edit_file"));
        assert!(prompt.contains("src/main.rs"));

        let updated = store.mark_checkpoint_resumed("run_1").unwrap();
        assert_eq!(updated, 1);
        let after = store.load_latest_checkpoint("sess_r1").expect("checkpoint after");
        assert_eq!(after["status"], json!("resumed"));
        assert!(GenerationRunStore::build_resume_prompt_from_checkpoint(&after).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
