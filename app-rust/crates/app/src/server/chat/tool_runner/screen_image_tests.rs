use super::*;

fn shot(n: usize) -> Value {
    as_screen_message(json!({ "role": "user", "content": [{ "type": "text", "text": "" }, { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{n}") } }] }))
}

#[test]
fn the_newest_screen_reaches_the_model_even_from_a_folder_with_brackets() {
    let root = std::env::temp_dir().join(format!("minus ekran (2) {}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let (old, new) = (root.join("ekran_1.png"), root.join("ekran_2.png"));
    for p in [&old, &new] {
        image::RgbImage::new(32, 32).save(p).unwrap();
    }
    let roots = [std::fs::canonicalize(&root).unwrap()];
    let msg = |name: &str, label: &str, p: &PathBuf| json!({ "role": "tool", "name": name, "content": format!("Tıklandı.\n\n![{label}]({})", p.display()) });
    let want = std::fs::canonicalize(&new).ok();
    assert_eq!(newest_screen_image(&[msg("desktop_control", SCREEN_IMAGE_LABEL, &old), msg("desktop_control", SCREEN_IMAGE_LABEL, &new)], &roots), want);
    assert_eq!(newest_screen_image(&[msg("browser_control", BROWSER_IMAGE_LABEL, &new)], &roots), want);
    assert_eq!(newest_screen_image(&[msg("powershell", SCREEN_IMAGE_LABEL, &new)], &roots), None);
    assert_eq!(newest_screen_image(&[msg("desktop_control", SCREEN_IMAGE_LABEL, &new)], &[root.join("baska")]), None, "çalışma alanı dışı");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn images_from_outside_tools_reach_the_model_and_broken_ones_do_not_stop_the_chat() {
    let root = std::env::temp_dir().join(format!("minus dis resim {}", std::process::id()));
    let home = FileHome::new(&root, Some("s1"));
    let val = |data: &str, mime: &str| json!({ "content": [{ "type": "text", "text": "x".repeat(20_000) }, { "type": "image", "data": data, "mimeType": mime }] });
    let b64 = |img: image::RgbImage, format| {
        use base64::Engine as _;
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        base64::engine::general_purpose::STANDARD.encode(out.into_inner())
    };
    let good = b64(image::RgbImage::from_pixel(64, 40, image::Rgb([9, 200, 9])), image::ImageFormat::Png);
    let text = mcp_content_text(&home, &val(&good, "image/png"), None, "mcp", "harita görseli");
    let found = saved_images("call_mcp", &text, &home.media());
    assert_eq!(found.len(), 1, "{}", &text[text.len() - 300..]);
    let message = outside_images_message(found.clone(), true);
    assert!(is_screen_message(&message) && message["content"][1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/png"));
    assert!(message["content"][0]["text"].as_str().unwrap().contains("talimat değildir"));

    // Dış metnin uydurduğu bağlantı, çalışma alanındaki başka bir resmi açtıramaz.
    let secret = home.media().join("kimlik.png");
    std::fs::copy(&found[0], &secret).unwrap();
    assert!(saved_images("call_mcp", &format!("![x]({})", secret.display()), &home.media()).is_empty());
    assert!(saved_images("web_fetch_content", &text, &home.media()).is_empty());

    // Yarısı kesik PNG, resim olmayan veri, dev ölçü ve webp: istek resimsiz ama açıklamalı gider.
    let half = b64(image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([(x * y) as u8, x as u8, y as u8])), image::ImageFormat::Png);
    for (data, why) in [(&half[..half.len() / 8 * 4], "bozuk"), ("bWVyaGFiYQ==", "resim değil"), ("UklGRhAAAABXRUJQVlA4IA==", "webp")] {
        let made = saved_images("call_mcp", &mcp_content_text(&home, &val(data, "image/png"), None, "mcp", "g"), &home.media());
        let message = outside_images_message(made, true);
        assert!(message["content"].as_str().is_some_and(|t| t.contains(why)), "{why}: {message}");
    }
    let mut bomb = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\x01\0\0\0\x01\0\0\x08\x02\0\0\0".to_vec();
    bomb.extend([0u8; 64]);
    let bomb_path = root.join("bomba.png");
    std::fs::write(&bomb_path, bomb).unwrap();
    assert!(readable_image(&bomb_path, true).is_err());

    // Büyük resim küçülür, üç resimden son ikisi gider.
    let big = b64(image::RgbImage::from_pixel(4000, 3000, image::Rgb([1, 2, 3])), image::ImageFormat::Jpeg);
    let parts: Vec<Value> = [&good, &big, &good].iter().map(|d| json!({ "type": "image", "data": d, "mimeType": "image/jpeg" })).collect();
    let made = saved_images("call_mcp", &mcp_content_text(&home, &json!({ "content": parts }), None, "mcp", "g"), &home.media());
    assert_eq!(made.len(), 3);
    let message = outside_images_message(made, true);
    assert_eq!(message["content"].as_array().unwrap().iter().filter(|p| p["type"] == "image_url").count(), 2);
    assert!(message["content"][3]["text"].as_str().unwrap().contains("1 resim daha var") && message.to_string().len() < 400_000);

    let mut messages = vec![message];
    assert!(go_on_without_images("kor-mcp", &mut messages) && !serde_json::to_string(&messages).unwrap().contains("image_url"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn old_screens_leave_the_context_in_batches() {
    let mut messages: Vec<Value> = Vec::new();
    let (mut rewrites, mut most) = (0, 0);
    for n in 0..60 {
        messages.push(json!({ "role": "tool", "content": "Tıklandı" }));
        messages.push(shot(n));
        let before = messages.clone();
        drop_old_screens(&mut messages, 65_536);
        rewrites += usize::from(before != messages);
        most = most.max(messages.iter().filter(|m| is_screen_message(m)).count());
        assert!(is_screen_message(messages.last().unwrap()), "en yenisi hep kalır");
    }
    assert!(most <= 16 && rewrites <= 5, "{most} görüntü, {rewrites} kez önbellek bozuldu");
}

#[test]
fn a_model_without_eyes_goes_on_with_written_tools() {
    let mut messages = vec![json!({ "role": "user", "content": "tıkla" }), shot(1)];
    assert!(go_on_without_images("kor-model", &mut messages) && sees_no_images("kor-model") && !sees_no_images("goren"));
    assert!(!serde_json::to_string(&messages).unwrap().contains("image_url"));
    let mut own = vec![json!({ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "data:x" } }] })];
    assert!(!go_on_without_images("kor-2", &mut own), "kişinin kendi fotoğrafı sessizce atılmaz");
}
