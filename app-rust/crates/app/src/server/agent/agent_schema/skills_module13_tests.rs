use super::*;

#[test]
fn suggest_matching_skill_deduplicates_and_avoids_substring_false_positives() {
    let tmp = std::env::temp_dir().join(format!("minus_m13_suggest_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("rust-gelistirme")).unwrap();
    fs::write(
        tmp.join("rust-gelistirme").join("SKILL.md"),
        "---\nname: rust-gelistirme\ndescription: \"Rust cargo derleme, clippy ve test rehberi\"\n---\n# Rust\n",
    )
    .unwrap();
    fs::create_dir_all(tmp.join("varlik-bulma")).unwrap();
    fs::write(
        tmp.join("varlik-bulma").join("SKILL.md"),
        "---\nname: varlik-bulma\ndescription: \"Oyun var ve ara medya paketi\"\n---\n# Varlik\n",
    )
    .unwrap();

    // Tek kelimenin tekrarı hits>=2 eşiğini geçmemeli
    assert_eq!(
        suggest_matching_skill(&tmp, "rust rust rust rust lütfen kontrol et"),
        None
    );

    // Kısa 3 harfli tokenlar alakasız kelimeler içinde alt-dize olarak eşleşmemeli
    assert_eq!(
        suggest_matching_skill(&tmp, "karakterler kararli sekilde calisiyor mu"),
        None
    );

    // İki farklı gerçek eşleşme doğru beceriyi önermeli
    assert_eq!(
        suggest_matching_skill(&tmp, "Rust cargo derleme hatasini nasil cozerim"),
        Some("rust-gelistirme".to_string())
    );

    let _ = fs::remove_dir_all(&tmp);
}
