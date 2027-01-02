use super::*;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("minus_beceri_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("beceriler")).unwrap();
        Self(dir)
    }

    fn skills(&self) -> PathBuf {
        self.0.join("beceriler")
    }

    fn put(&self, name: &str, text: &str) {
        fs::create_dir_all(self.skills().join(name)).unwrap();
        fs::write(self.skills().join(name).join("SKILL.md"), text).unwrap();
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.skills().join(name).join("SKILL.md")).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn found(dir: &Path, query: &str) -> Vec<String> {
    search_skills(dir, query, 25).0.iter().filter_map(|s| s["name"].as_str().map(str::to_string)).collect()
}

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/beceriler")
}

#[test]
fn descriptions_follow_yaml_and_survive_common_mistakes() {
    let of = |yaml: &str| extract_skill_description(&format!("---\nname: x\n{yaml}\n---\n# Gövde\n"));
    assert_eq!(of("description: >\n  PDF okur,\n  form doldurur."), "PDF okur, form doldurur.");
    assert_eq!(of("description: |-\n  Bir\n  iki"), "Bir iki");
    assert_eq!(of("description:\n  Alt satırda\n  başlayan"), "Alt satırda başlayan");
    assert_eq!(of(r#"description: "Tırnak \"içinde\" \u011f""#), "Tırnak \"içinde\" ğ");
    assert_eq!(of("description: 'it''s'"), "it's");
    assert_eq!(of("description: Sayfa açar # not"), "Sayfa açar");
    assert_eq!(of("description: Web: sayfa açar"), "Web: sayfa açar", "geçersiz YAML'da değer satırdan alınır");
    assert_eq!(of("metadata:\n  description: iç alan"), "");
    assert_eq!(extract_skill_description("---\ndescription: kapanmamış\n# Gövde"), "");
    assert_eq!(extract_skill_description("--- çizgi ---\ndescription: x\n---\n"), "");
}

#[test]
fn names_become_safe_folder_names() {
    for (raw, slug) in [
        ("İleri Güvenlik!", "ileri-guvenlik"), ("IŞIK ÜSTÜ", "isik-ustu"), ("Çalışma_Örneği 2026!", "calisma_ornegi-2026"),
        ("  a -- b  ", "a-b"), ("../../x", "x"), ("???", ""),
    ] {
        assert_eq!(skill_slug(raw), slug);
    }
    assert!(skill_slug(&"uzun ad ".repeat(30)).len() <= 64);
    for bad in ["con", "NUL", "com1", "a/b", "..", ".gizli", "-a", "a b", "ü"] {
        assert!(!is_valid_skill_name(bad), "{bad}");
    }
}

#[test]
fn updating_a_skill_keeps_its_description_fields_version_line_and_old_text() {
    let d = Dir::new("guncelle");
    d.put("Notlar", "x");
    d.put("rapor", "---\nname: rapor\ndescription: Aylık rapor yazar\nlicense: MIT\nallowed-tools: [powershell, read_file]\nmetadata:\n  author: servet\n  version: 1.10.9\n---\n# Eski gövde\n");
    let w = create_skill(&d.skills(), "Rapor", "", "# Yeni gövde").unwrap();
    assert!(w.updated);
    assert_eq!(w.version, "1.10.10");
    let text = d.text("rapor");
    assert_eq!(text, w.content);
    assert_eq!(extract_skill_description(&text), "Aylık rapor yazar");
    for kept in ["license: MIT", "allowed-tools: [powershell, read_file]", "author: \"servet\"", "version: \"1.10.10\"", "# Yeni gövde"] {
        assert!(text.contains(kept), "{kept}\n{text}");
    }
    assert!(!text.contains("Eski gövde"));
    let old = versions_in(&skill_history_dir(&d.skills(), "rapor"));
    assert_eq!(old.len(), 1);
    assert!(fs::read_to_string(&old[0].1).unwrap().contains("Eski gövde"));

    // Kendi başlığıyla gelen metne eksik sürüm yazılır: bildirilen sürüm dosyadakiyle aynıdır.
    let w = create_skill(&d.skills(), "rapor", "", "---\nname: baska-ad\ndescription: Yeni tanım\n---\n# Üçüncü").unwrap();
    assert_eq!(w.version, "1.10.11");
    assert_eq!(version_of(split_frontmatter(&d.text("rapor")).unwrap().0).as_deref(), Some("1.10.11"));
    assert!(d.text("rapor").starts_with("---\nname: rapor\n"), "ad klasörle aynı olmalı");

    // `---` ile başlayan ama başlık olmayan gövde bütünüyle korunur, açıklama kaybolmaz.
    let w = create_skill(&d.skills(), "cizgili", "Çizgiyle başlar", "---\n# Başlık\nmetin").unwrap();
    assert_eq!(extract_skill_description(&w.content), "Çizgiyle başlar");
    assert!(w.content.contains("# Başlık\nmetin"));
}

#[test]
fn a_deleted_skill_can_be_recovered_and_history_is_bounded() {
    let d = Dir::new("sil");
    d.put("ornek", "# Örnek");
    fs::create_dir_all(d.skills().join("ornek/scripts")).unwrap();
    fs::write(d.skills().join("ornek/scripts/a.py"), "print(1)").unwrap();
    assert_eq!(delete_skill(&d.skills(), "ornek"), Ok(true));
    assert_eq!(delete_skill(&d.skills(), "ornek"), Ok(false));
    assert!(list_skills(&d.skills()).is_empty());
    let kept = versions_in(&skill_history_dir(&d.skills(), "ornek"));
    assert_eq!(fs::read_to_string(kept[0].1.join("scripts/a.py")).unwrap(), "print(1)");

    for i in 0..MAX_VERSIONS + 5 {
        save_skill(&d.skills(), "sik", &format!("# {i}")).unwrap();
    }
    assert_eq!(versions_in(&skill_history_dir(&d.skills(), "sik")).len(), MAX_VERSIONS);
    save_skill(&d.skills(), "sik", &format!("# {}", MAX_VERSIONS + 4)).unwrap();
    assert_eq!(versions_in(&skill_history_dir(&d.skills(), "sik")).len(), MAX_VERSIONS, "aynı metin sürüm açmaz");

    // Süresi dolmuş silinmiş beceri atılır, yaşayan becerinin geçmişi kalır.
    let expired = skill_history_dir(&d.skills(), "eski");
    fs::create_dir_all(expired.join("1000")).unwrap();
    save_skill(&d.skills(), "sik", "# son").unwrap();
    assert!(!expired.exists());
    assert!(skill_history_dir(&d.skills(), "ornek").exists());
}

#[test]
fn simultaneous_updates_lose_no_version() {
    let d = Dir::new("es");
    d.put("ortak", "---\nname: ortak\ndescription: ortak\nmetadata:\n  version: \"1.0\"\n---\n# ilk\n");
    std::thread::scope(|s| {
        for i in 0..8 {
            let dir = d.skills();
            s.spawn(move || create_skill(&dir, "ortak", "", &format!("# {i}")).unwrap());
        }
    });
    assert!(d.text("ortak").contains("version: \"1.8\""), "{}", d.text("ortak"));
    assert_eq!(versions_in(&skill_history_dir(&d.skills(), "ortak")).len(), 8);
}

#[test]
fn search_ranks_words_in_any_order_and_ignores_turkish_letters_and_endings() {
    let d = Dir::new("ara");
    d.put("guvenlik-kontrolu", "---\ndescription: Defender, güvenlik duvarı, açık portlar\n---\n# Gövde");
    d.put("docker-yonetimi", "---\ndescription: Docker konteynerleri ve log inceleme\n---\n# Gövde\ngüvenlik");
    d.put("github-is", "---\ndescription: Repo yönetimi\n---\n# Gövde");
    assert_eq!(found(&d.skills(), "GÜVENLİĞİ kontrol")[0], "guvenlik-kontrolu");
    assert_eq!(found(&d.skills(), "log docker"), ["docker-yonetimi"]);
    assert_eq!(found(&d.skills(), "konteynerlerim")[0], "docker-yonetimi");
    assert_eq!(found(&d.skills(), "hub"), ["github-is"], "sözcük ortası da bulunur");
    assert!(found(&d.skills(), "kuantum").is_empty());
    let (rows, total) = search_skills(&d.skills(), "  ", 2);
    assert_eq!((rows.len(), total), (2, 3));
}

#[test]
fn shipped_skills_are_suggested_for_everyday_sentences() {
    for (text, name) in [
        ("bilgisayarımda virüs var mı, güvenlik durumunu kontrol et", "guvenlik-kontrolu"),
        ("bilgisayarım çok yavaşladı, neden bu kadar yavaş bir bakar mısın", "sistem-durumu"),
        ("rust projemde borrow checker hatası var, cargo derlenmiyor", "rust-gelistirme"),
        ("indirilenler klasörümü türüne göre düzenle", "dosya-duzenleme"),
        ("oyun için savaş müziği üret", "uretim"),
        ("sözleşmedeki firma adını değiştir, değişiklikleri izle modunda göster", "belge-uretimi"),
        ("bütçe tablosuna grafik ve toplam formülü ekle", "belge-uretimi"),
        ("menü açılırken yumuşak bir geçiş animasyonu olsun", "arayuz-tasarimi"),
        ("goblin karakterime koşma animasyonu ekle", "animasyon"),
        ("yerel sunucuyu başlat ve sitenin çalıştığını dene", "web-testi"),
        ("şu web sayfasını aç, formu doldur ve gönder", "tarayici-otomasyon"),
    ] {
        assert_eq!(suggest_skill(&shipped(), text).as_deref(), Some(name), "{text}");
    }
    for text in ["bugün hava nasıl olacak istanbul için söyler misin", "kedim sürekli miyavlıyor sebebi ne olabilir", "merhaba nasılsın, bugün biraz sohbet edelim mi"] {
        assert_eq!(suggest_skill(&shipped(), text), None, "{text}");
    }
}

#[test]
fn mentions_accept_turkish_suffixes_and_reject_addresses() {
    let d = Dir::new("cagri");
    d.put("kodlama", "# Kodlama");
    d.put("Benim_Aracim", "# Araç");
    let of = |text: &str| resolve_skill_mentions(text, &d.skills()).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    for text in ["@kodlama'yı kullan", "@kodlama’yla yap", "@Kodlama: başla", "(@kodlama)", "**@kodlama**", "bak,@kodlama.", "@kodlama\u{2026}"] {
        assert_eq!(of(text), ["kodlama"], "{text}");
    }
    assert_eq!(of("@benim_aracim ve @kodlama, @kodlama"), ["Benim_Aracim", "kodlama"]);
    for text in ["ali@kodlama", "@kodlama.com", "@kodlama/core", "https://x.y/@kodlama", "`@kodlama`", "~~~\n@kodlama\n~~~", "@kodlamaci", "@"] {
        assert!(of(text).is_empty(), "{text}");
    }
}

#[test]
fn a_skill_over_the_budget_is_cut_not_dropped() {
    let d = Dir::new("butce");
    d.put("buyuk", &format!("# Büyük\n{}", "satır metni\n".repeat(4000)));
    d.put("kucuk", "# Küçük");
    let got = resolve_skill_mentions("@buyuk ve @kucuk", &d.skills());
    assert_eq!(got.len(), 2);
    assert!(got[0].1.chars().count() < MENTION_BUDGET_CHARS + 400);
    assert!(got[0].1.contains("CUT: lines 1-") && got[0].1.contains("buyuk/SKILL.md"), "{}", &got[0].1[got[0].1.len() - 300..]);
    assert!(got[1].1.contains("read_skill(name=\"kucuk\")"));
}

#[test]
fn reading_lists_every_helper_file_and_tells_where_to_continue() {
    let d = Dir::new("oku");
    d.put("uretim", "# Üretim\n`python \"${CLAUDE_SKILL_DIR}/uret.py\"`");
    let at = d.skills().join("uretim");
    fs::create_dir_all(at.join("sablonlar/ic")).unwrap();
    fs::create_dir_all(at.join("__pycache__")).unwrap();
    for file in ["uret.py", "test_uret.py", "sablonlar/a.py", "sablonlar/ic/b.txt", "__pycache__/c.pyc"] {
        fs::write(at.join(file), "x\n".repeat(50)).unwrap();
    }
    let text = read_skill(&d.skills(), "Üretim", "", 16_000).unwrap();
    assert!(text.contains("[SUB-FILES: sablonlar/a.py, sablonlar/ic/b.txt, uret.py —"), "{text}");
    assert!(text.contains(&format!("{}/uret.py", at.to_string_lossy().replace('\\', "/"))));
    let cut = read_skill(&d.skills(), "uretim", "uret.py", 21).unwrap();
    assert!(cut.contains("lines 1-10 of 50") && cut.contains("start_line=11"), "{cut}");
    assert!(read_skill(&d.skills(), "uretim", "../../gizli", 100).is_err());
    assert!(read_skill(&d.skills(), "uretim", "yok.py", 100).unwrap_err().contains("sablonlar/a.py"));
    assert!(read_skill(&d.skills(), "uretimm", "", 100).unwrap_err().contains("uretim"));
}

#[test]
fn the_catalog_shortens_descriptions_before_dropping_skills() {
    let d = Dir::new("katalog");
    for i in 0..20 {
        d.put(&format!("beceri-{i:02}"), &format!("---\ndescription: {}\n---\n", "uzun açıklama ".repeat(20)));
    }
    d.put("gizli", "---\ndescription: elle çağrılır\ndisable-model-invocation: true\n---\n");
    let full = build_skill_catalog(&d.skills(), 20_000);
    assert!(full.contains(&"uzun açıklama ".repeat(20).trim_end().to_string()) && !full.contains("gizli"));
    let short = build_skill_catalog(&d.skills(), 2_000);
    assert!(short.chars().count() <= 2_000 && short.contains("beceri-19") && !short.contains("search_skills"), "{short}");
    let tight = build_skill_catalog(&d.skills(), 400);
    assert!(tight.chars().count() <= 400 && tight.contains("beceri daha; search_skills ile ara"), "{tight}");
    assert_eq!(resolve_skill_mentions("@gizli", &d.skills()).len(), 1);
}

#[test]
fn edits_on_disk_are_seen_and_unusable_folders_are_named() {
    let d = Dir::new("tara");
    d.put("bir", "---\ndescription: ilk\n---\n");
    assert_eq!(list_skills(&d.skills())[0]["description"], "ilk");
    d.put("bir", "---\ndescription: ikinci\n---\n");
    d.put("iki", "# İki");
    fs::create_dir_all(d.skills().join("bos")).unwrap();
    d.put("bozuk", "");
    fs::write(d.skills().join("bozuk/SKILL.md"), [0xff, 0xfe, 0x00]).unwrap();
    d.put("türkçe ad", "# x");
    assert_eq!(list_skills(&d.skills()).iter().map(|s| s["description"].as_str().unwrap()).collect::<Vec<_>>(), ["ikinci", ""]);
    let skipped = skipped_skills(&d.skills());
    assert_eq!(skipped.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["bos", "bozuk", "türkçe ad"]);
    fs::remove_dir_all(d.skills().join("iki")).unwrap();
    assert!(resolve_skill_mentions("@iki", &d.skills()).is_empty());
    assert_eq!(list_skills(&d.skills()).len(), 1);
}

#[test]
fn shipped_skill_files_are_valid_and_name_only_real_tools() {
    let skills = list_skills(&shipped());
    assert!(skills.len() >= 30);
    assert!(skipped_skills(&shipped()).is_empty());
    for skill in &skills {
        let (name, text) = (skill["name"].as_str().unwrap(), skill["content"].as_str().unwrap());
        let (yaml, body) = split_frontmatter(text).unwrap();
        let meta: Map<String, Value> = serde_saphyr::from_str(yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(meta["name"], name);
        let length = meta["description"].as_str().unwrap().chars().count();
        assert!((20..=MAX_DESCRIPTION_CHARS).contains(&length), "{name}");
        for gone in ["arac_yardim", "mcp_cagir", "add_memory", "search_tool(", "add_tool", "KOD GONDERILMEDI", "DERLEME HATASI", "unity_ac.ps1"] {
            assert!(!body.contains(gone), "{name}: {gone}");
        }
        for (at, _) in body.match_indices("python ") {
            assert!(!body[at..].starts_with("python ${"), "{name}: yol tırnaksız, boşluklu klasörde çalışmaz");
        }
        for part in body.split("${CLAUDE_SKILL_DIR}/").skip(1) {
            let file = part.split(['"', '`', ' ']).next().unwrap();
            assert!(shipped().join(name).join(file).is_file(), "{name}: {file}");
        }
        for part in body.split("file=\"").skip(1) {
            let file = part.split('"').next().unwrap();
            assert!(read_skill(&shipped(), name, file, 16_000).is_ok_and(|t| !t.contains("[CUT:")), "{name}: {file} tek seferde okunmalı");
        }
    }
    assert!(!build_skill_catalog(&shipped(), 6000).contains('…'), "açıklamaların tamamı kataloğa sığmalı");
}
