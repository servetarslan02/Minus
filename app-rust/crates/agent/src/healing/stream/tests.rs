use super::*;
use crate::repair_relaxed_json;

#[test]
fn span_isolation_ignores_code_blocks_and_inline_code() {
    let md = "Örnek:\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"rm\"}}</tool_call>\n```\nVe `<tool_call>{\"name\":\"read_file\"}</tool_call>` sadece metindir.";
    assert!(extract_healed_tool_calls(md).is_empty());
}

#[test]
fn heals_relaxed_json_comments_single_quotes_trailing_commas_and_unclosed() {
    let cases = [
        "{\"a\": 1,}",
        "{'name': 'read_file', 'arguments': {'path': 'a.rs',},}",
        "```json\n// yorum\n{\"name\": \"note_read\", /* blok */ \"arguments\": {\"ad\": \"x.md\",}}\n```",
        "{\"name\": \"web_search\", \"arguments\": {\"query\": \"rust\"",
    ];
    for c in cases {
        assert!(repair_relaxed_json(c).is_some(), "onarılamadı: {c}");
    }
}

#[test]
fn extracts_xml_function_and_gemma_and_unclosed_tool_call() {
    let xml = "<tool_call><function=read_file><parameter=path>Cargo.toml</parameter><parameter=limit>50</parameter></function></tool_call>";
    let c1 = extract_healed_tool_calls(xml);
    assert_eq!(c1.len(), 1);
    assert_eq!(c1[0].name, "read_file");
    assert_eq!(c1[0].arguments["limit"], json!(50));

    let unclosed = "Bakıyorum <tool_call>{\"name\":\"note_read\",\"arguments\":{\"ad\":\"plan.md\"}}";
    let c2 = extract_healed_tool_calls(unclosed);
    assert_eq!(c2.len(), 1);
    assert_eq!(c2[0].name, "note_read");

    let gemma = "Şimdi arıyorum call:web_search{'query': 'unsloth',}";
    let c3 = extract_healed_tool_calls(gemma);
    assert_eq!(c3.len(), 1);
    assert_eq!(c3[0].name, "web_search");
    assert_eq!(c3[0].arguments["query"], json!("unsloth"));
}

#[test]
fn thinking_stream_splitter_handles_chunk_boundaries_and_stray_close() {
    let mut sp = ThinkingStreamSplitter::new(None);
    let (r1, c1) = sp.push("Ön <thi");
    let (r2, c2) = sp.push("nk>gizli plan</th");
    let (r3, c3) = sp.push("ink>Sonuç</think> tamam");
    let (r4, c4) = sp.flush();
    assert_eq!(format!("{r1}{r2}{r3}{r4}"), "gizli plan");
    assert_eq!(format!("{c1}{c2}{c3}{c4}"), "Ön Sonuç tamam");
}

#[test]
fn repetition_guard_stops_tool_and_text_loops() {
    let mut g = RepetitionGuard::new(2);
    let a = json!({"path": "a.rs"});
    assert!(g.check_tool_call("read_file", &a).is_ok());
    assert!(g.check_tool_call("read_file", &a).is_ok());
    assert!(g.check_tool_call("read_file", &a).is_err());

    let loop_txt = "Bu cümle gereksiz yere kendini tekrar ediyor.\n".repeat(6);
    assert!(g.check_text_loop(&loop_txt).is_err());
}

#[test]
fn pressing_the_same_button_again_is_allowed_but_not_forever() {
    let mut g = RepetitionGuard::new(3);
    let next = json!({ "tool": "click_element", "args": { "x": 900, "y": 950 } });
    for page in 0..30 {
        assert!(g.check_tool_call("desktop_control", &next).is_ok(), "sayfa {page}");
        assert!(g.check_tool_call("desktop_control", &json!({ "tool": "click_element", "args": { "x": page, "y": 1 } })).is_ok());
    }
    let stuck = (0..40).find(|_| g.check_tool_call("desktop_control", &next).is_err());
    assert!(stuck.is_some_and(|n| (5..=12).contains(&n)), "{stuck:?}");
}

#[test]
fn edit_test_cycle_is_not_blocked_but_blind_repeats_are() {
    let mut g = RepetitionGuard::new(3);
    let test = json!({"command": "cargo test"});
    for i in 0..20 {
        assert!(g.check_tool_call("edit_file", &json!({"path": "a.rs", "old_text": i})).is_ok());
        assert!(g.check_tool_call("powershell", &test).is_ok(), "tur {i}");
    }
    for _ in 0..2 {
        assert!(g.check_tool_call("powershell", &test).is_ok());
    }
    assert!(g.check_tool_call("powershell", &test).is_err());
    g.reset_calls();
    assert!(g.check_tool_call("powershell", &test).is_ok());
}

#[test]
fn heal_tool_arguments_utf8_error_does_not_panic_and_trailing_backslash_heals() {
    // 200. byte çok-baytlı Türkçe 'ş' karakterinin ortasına denk gelecek uzun bozuk girdi
    let bad = format!("{{{}}}", "ş".repeat(150));
    let err = crate::heal_tool_arguments(&bad).unwrap_err();
    assert!(err.starts_with("JSON onarılamadı: "));

    // Ortasından kesilen yol, başka bir yoldur: gevşek okuyucu tamamlar ama araç çağrısı sayılmaz.
    let truncated = r#"{"path": "C:\\Users\\"#;
    assert_eq!(repair_relaxed_json(truncated).unwrap()["path"], json!("C:\\Users\\"));
    assert!(crate::heal_tool_arguments(truncated).unwrap_err().contains("yarıda kesildi"));
}

#[test]
fn extract_healed_tool_calls_handles_multiple_unclosed_bare_functions_and_thought_cap() {
    let bare = "<function=note_read><parameter=name>a.md</parameter><function=read_file><parameter=path>b.rs</parameter>";
    let calls = extract_healed_tool_calls(bare);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].name, "note_read");
    assert_eq!(calls[0].arguments["name"], json!("a.md"));
    assert_eq!(calls[1].name, "read_file");
    assert_eq!(calls[1].arguments["path"], json!("b.rs"));

    let mut sp = ThinkingStreamSplitter::new(Some(5));
    let (r1, c1) = sp.push("<think>şğüöç12345</think>Yanıt");
    let (r2, c2) = sp.flush();
    assert_eq!(format!("{r1}{r2}"), "şğüöç");
    assert_eq!(format!("{c1}{c2}"), "Yanıt");
}

#[test]
fn module11_healing_regressions_unclosed_followed_by_closed_and_non_object_args() {
    // P1-2 regresyon: ilk <tool_call> kapanmadan ikincisi gelirse ikisi de çıkarılmalı
    let mixed = "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"b.rs\"}}</tool_call>";
    let calls = extract_healed_tool_calls(mixed);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].arguments["path"], json!("a.rs"));
    assert_eq!(calls[1].arguments["path"], json!("b.rs"));

    // P0-3 regresyon: nesne-dışı arguments (array/null) daima {} nesnesine normalize edilmeli
    let non_obj = "<tool_call>{\"name\":\"list_directory\",\"arguments\":[1,2,3]}</tool_call>";
    let c = extract_healed_tool_calls(non_obj);
    assert_eq!(c.len(), 1);
    assert!(c[0].arguments.is_object());

    // P1-1 regresyon: büyük harfli ```JSON çiti ve ':' sonrası kırpılma onarılmalı
    assert!(repair_relaxed_json("```JSON\n{\"a\": 1,}\n```").is_some());
    let trunc_colon = repair_relaxed_json("{\"path\":").expect("':' sonrası null tamamlanmalı");
    assert_eq!(trunc_colon["path"], Value::Null);
}

#[test]
fn thinking_stream_splitter_handles_thought_case_insensitive_and_code_fences() {
    let mut sp = ThinkingStreamSplitter::new(None);
    let (r1, c1) = sp.push("Örnek:\n```xml\n<think>kod içi</think>\n```\n<THO");
    let (r2, c2) = sp.push("UGHT>gerçek düşünce</Thought>Yanıt");
    let (r3, c3) = sp.flush();
    assert_eq!(format!("{r1}{r2}{r3}"), "gerçek düşünce");
    assert_eq!(format!("{c1}{c2}{c3}"), "Örnek:\n```xml\n<think>kod içi</think>\n```\nYanıt");
}

#[test]
fn repetition_guard_resets_readonly_after_write_bounds_map_and_buffers_split_lines() {
    let mut g = RepetitionGuard::new(2);
    let r_args = json!({"path": "main.rs"});
    assert!(g.check_tool_call("read_file", &r_args).is_ok());
    assert!(g.check_tool_call("read_file", &r_args).is_ok());
    // Yazma/düzenleme aracı salt-okunur doğrulama sayaçlarını sıfırlamalı
    assert!(g.check_tool_call("edit_file", &json!({"path": "main.rs"})).is_ok());
    assert!(g.check_tool_call("read_file", &r_args).is_ok());
    assert!(g.check_tool_call("read_file", &r_args).is_ok());

    // 256 üst sınırı: 300 farklı çağrı belleği şişirmemeli
    for i in 0..300 {
        let _ = g.check_tool_call("read_file", &json!({"path": format!("f_{i}.rs")}));
    }
    assert!(g.tool_counts.len() <= MAX_TOOL_COUNTS_ENTRIES);

    // Parça sınırlarında bölünmüş tekrar eden satırlar yakalanmalı
    let repeated = "Bu uzun satır parça sınırında bölünse bile yakalanmalıdır.";
    for _ in 0..4 {
        assert!(g.check_text_loop(&repeated[..15]).is_ok());
        assert!(g.check_text_loop(&format!("{}\n", &repeated[15..])).is_ok());
    }
    assert!(g.check_text_loop(&repeated[..15]).is_ok());
    assert!(g.check_text_loop(&format!("{}\n", &repeated[15..])).is_err());
}

#[test]
fn find_think_spans_ignores_close_in_code_and_escapes_single_quote_controls() {
    let text = "<think>Plan `</think>` <tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call> devam</think>";
    let calls = extract_healed_tool_calls(text);
    assert!(calls.is_empty(), "kod içindeki </think> bloğu erken kapatmamalı");

    let relaxed = "{'msg': 'satır1\nsatır2\x07zil'}";
    let repaired = repair_relaxed_json(relaxed).expect("tek tırnak + kontrol karakteri onarılmalı");
    assert_eq!(repaired["msg"], json!("satır1\nsatır2\x07zil"));
}

#[test]
fn text_tool_calls_are_cut_from_text_and_held_from_stream() {
    let text = "Okuyorum. <tool_call>\n<function=note_write>\n<parameter=name>\na.md\n</parameter>\n<parameter=content>\n42\n</parameter>\n</function>\n</tool_call> Bitti.";
    let (calls, clean) = split_text_tool_calls(text);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].arguments, json!({"name": "a.md", "content": "42"}));
    assert_eq!(clean, "Okuyorum.  Bitti.");

    // Her olası parça sınırında yalnızca çağrı öncesi metin görünür.
    for n in 1..text.len() {
        if !text.is_char_boundary(n) { continue; }
        let mut hold = ToolTagHold::default();
        let shown = hold.push(&text[..n]) + &hold.push(&text[n..]);
        assert_eq!(shown, "Okuyorum. ", "sınır {n}");
        assert_eq!(shown.len() + hold.held_len(), text.len());
    }
    let mut plain = ToolTagHold::default();
    assert_eq!(plain.push("a < b, <div>") + &plain.push(" ve <t"), "a < b, <div> ve ");
    assert_eq!(plain.push("able>"), "<table>");

    // Kod bloğundaki örnek çağrı sayılmaz ve metinden silinmez.
    let doc = "```xml\n<tool_call>{\"name\":\"x\"}</tool_call>\n```";
    assert_eq!(split_text_tool_calls(doc).1, doc);
}

#[test]
fn a_call_cut_in_the_middle_is_never_run() {
    for raw in [r#"{"path":"a.rs","content":"yarım"#, r#"{"path":"a.rs","#, r#"{"path":"a.rs","content":"#, "{'path':'a.r"] {
        assert!(crate::heal_tool_arguments(raw).is_err(), "{raw}");
    }
    assert!(crate::heal_tool_arguments(r#"{"path":"a.rs""#).is_ok(), "yalnızca parantezi eksik olan onarılır");
    for raw in [
        "<tool_call>{\"name\":\"write_file\",\"arguments\":{\"path\":\"a\",\"content\":\"yar",
        "<tool_call>\n<function=write_file>\n<parameter=path>\na\n</parameter>\n<parameter=content>\nyar",
        "<function=write_file><parameter=path>a</parameter><parameter=cont",
        "call:write_file{\"path\":\"a\",\"content\":\"yar",
    ] {
        let calls = extract_healed_tool_calls(raw);
        assert_eq!((calls.len(), calls[0].name.as_str()), (1, "write_file"), "{raw}");
        assert!(calls[0].error.is_some(), "{raw}: {calls:?}");
    }
    // Bütün alanları gelmiş ama kapanmamış çağrı, yanıt uzunlukta kesilmediyse geçerlidir.
    let open = extract_healed_tool_calls("<function=read_file><parameter=path>a</parameter>");
    assert!(open[0].error.is_none() && open[0].open);
}

#[test]
fn content_keeps_its_indentation_and_may_describe_calls() {
    let text = "<tool_call>\n<function=edit_file>\n<parameter=path>\n a.rs \n</parameter>\n<parameter=old_text>\n    let a = 1;\n\n</parameter>\n<parameter=new_text>\n    // </parameter> ve <tool_call> anlatımı\n    let a = 2;\n</parameter>\n</function>\n</tool_call>";
    let (calls, clean) = split_text_tool_calls(text);
    assert_eq!((calls.len(), clean.as_str()), (1, ""));
    assert_eq!(calls[0].arguments, json!({ "path": "a.rs", "old_text": "    let a = 1;\n", "new_text": "    // </parameter> ve <tool_call> anlatımı\n    let a = 2;" }));

    // JSON içeriğindeki örnek çağrı gerçeğinin yerine geçmez.
    let inner = "<function=powershell><parameter=command>dir</parameter></function></tool_call> son";
    let text = format!("<tool_call>{}</tool_call> tamam", json!({ "name": "write_file", "arguments": { "path": "b.md", "content": inner } }));
    let (calls, clean) = split_text_tool_calls(&text);
    assert_eq!((calls.len(), calls[0].name.as_str(), clean.as_str()), (1, "write_file", " tamam"));
    assert_eq!(calls[0].arguments["content"], inner);
}

#[test]
fn quoted_indented_and_described_calls_are_not_run() {
    let call = "<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"dir\"}}</tool_call>";
    for text in [
        format!("Belgede şöyle yazıyor:\n> {call}"),
        format!("Örnek:\n\n    {call}\n"),
        format!("<!-- {call} -->"),
        format!("<thinking>belki {call}</thinking> Vazgeçtim."),
        "Biçim <function=ad> şeklindedir.".to_string(),
        "Çağrı call:delete_file{\"path\":\"a\"} diye yazılır.".to_string(),
    ] {
        let (calls, clean) = split_text_tool_calls(&text);
        assert!(calls.is_empty(), "{text}: {calls:?}");
        assert_eq!(clean, text);
    }
    // Çağrının içindeki açık kalmış kod çiti sonraki çağrıyı gizlemez.
    let first = "<tool_call>{\"name\":\"note_write\",\"arguments\":{\"content\":\"```\"}}</tool_call>";
    assert_eq!(extract_healed_tool_calls(&format!("{first}\n{call}")).len(), 2);
    // Tek etikette iki çağrı.
    let pair = "<tool_call>\n{\"name\":\"a\",\"arguments\":{}}\n{\"name\":\"b\",\"arguments\":{}}\n</tool_call>";
    assert_eq!(extract_healed_tool_calls(pair).iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn explaining_the_think_tag_does_not_hide_the_answer() {
    let text = "Model `<think>` etiketiyle düşünür.\nSonra yanıtlar.";
    for n in (1..text.len()).filter(|n| text.is_char_boundary(*n)) {
        let mut split = ThinkingStreamSplitter::new(None);
        let parts = [split.push(&text[..n]), split.push(&text[n..]), split.flush()];
        let joined = |pick: fn(&(String, String)) -> &str| parts.iter().map(pick).collect::<String>();
        assert_eq!((joined(|p| &p.0), joined(|p| &p.1)), (String::new(), text.to_string()), "sınır {n}");
    }
}
