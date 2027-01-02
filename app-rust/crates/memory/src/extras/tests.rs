use super::*;
use crate::{build_skill_catalog, list_skill_catalog_entries, resolve_skill_mentions};
use std::fs;

#[test]
fn library_characters_and_skill_mentions_work() {
    let tmp = std::env::temp_dir().join(format!("minus_ext_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let lib = LibraryStore::new(&tmp);
    lib.add_template("Kod İnceleme", "kod", "Kodu incele").unwrap();
    assert_eq!(lib.list_templates().len(), 1);

    let chars = CharacterStore::new(&tmp);
    with_db_write(&tmp.join("veri").join("characters.db"), |c| {
        c.execute_batch(
            "CREATE TABLE characters (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, system_prompt TEXT NOT NULL, first_message TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '');
                 INSERT INTO characters (name, system_prompt) VALUES ('Eski', 'Kısa konuş.');",
        )
    })
    .unwrap();
    assert_eq!(chars.list().unwrap()[0].face, "", "resimsiz eski dosya okunur");
    let old = chars.list().unwrap()[0].id;
    chars.upsert("Mimar", "Sen kıdemli Rust mimarısın.", "Merhaba!", "rust", "kedi").unwrap();
    assert_eq!(chars.list().unwrap().iter().find(|c| c.name == "Mimar").unwrap().face, "kedi");
    chars.delete(old).unwrap();
    assert_eq!(chars.list().unwrap().len(), 1);

    let sdir = tmp.join("skills");
    fs::create_dir_all(sdir.join("kodlama")).unwrap();
    fs::write(sdir.join("kodlama").join("SKILL.md"), "# Kodlama").unwrap();
    let found = resolve_skill_mentions("Lütfen @kodlama ile bak, user@kodlama.com hariç", &sdir);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "kodlama");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn build_skill_catalog_sorts_extracts_frontmatter_and_caps_budget() {
    let tmp = std::env::temp_dir().join(format!("minus_skillcat_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("zeta")).unwrap();
    fs::write(
        tmp.join("zeta").join("SKILL.md"),
        "---\nname: zeta\ndescription: \"Zeta otomasyon aracı\"\n---\n# İçerik",
    )
    .unwrap();
    fs::create_dir_all(tmp.join("alpha")).unwrap();
    fs::write(
        tmp.join("alpha").join("SKILL.md"),
        "# Alpha rehber başlığı\nDetaylar...",
    )
    .unwrap();
    let cat = build_skill_catalog(&tmp, 1200);
    let pos_a = cat.find("- alpha: Alpha rehber başlığı").expect("alpha missing");
    let pos_z = cat.find("- zeta: Zeta otomasyon aracı").expect("zeta missing");
    assert!(pos_a < pos_z, "catalog must be alphabetically sorted for KV-cache");

    let tight = build_skill_catalog(&tmp, 95);
    assert!(tight.chars().count() <= 95);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn notes_library_and_characters_audit_all_p0_p1_p2_regression() {
    let tmp = std::env::temp_dir().join(format!("minus_nlc_audit_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let notes_dir = tmp.join("notlar");
    fs::create_dir_all(&notes_dir).unwrap();

    // P0-2: Alt klasör ve gizli dosya adı reddi + 2 MB üstü içerik reddi + atomik yazma
    assert!(crate::save_note(&notes_dir, "alt/not.md", "icerik").is_err());
    assert!(crate::save_note(&notes_dir, ".gizli.md", "icerik").is_err());
    let over_2mb = "a".repeat(crate::MAX_NOTE_BYTES + 1);
    assert!(crate::save_note(&notes_dir, "dev.md", &over_2mb).is_err());

    // Atomik yazma + filtrelenmiş/alfabetik list_notes + gizli/non-md izolasyonu
    fs::write(notes_dir.join(".tmp_hidden"), "x").unwrap();
    fs::write(notes_dir.join("resim.png"), "x").unwrap();
    let n_z = crate::save_note(&notes_dir, "zeta", "Zeta notu İstanbul").unwrap();
    let n_a = crate::save_note(&notes_dir, "alpha.md", "Alpha notu").unwrap();
    assert_eq!(n_z, "zeta.md");
    assert_eq!(n_a, "alpha.md");
    let listed = crate::list_notes(&notes_dir);
    assert_eq!(listed.len(), 2, "Yalnızca .md/.txt görünmeli: {listed:?}");
    assert_eq!(listed[0]["name"], "alpha.md", "Alfabetik sıralı olmalı");
    assert_eq!(listed[1]["name"], "zeta.md");

    // P2-2: search_notes tekrarlı tokenlarla skoru şişirmemeli
    let s1 = crate::search_notes(&notes_dir, "istanbul", 5);
    let s2 = crate::search_notes(&notes_dir, "istanbul istanbul istanbul", 5);
    assert_eq!(s1.len(), 1);
    assert_eq!(s1[0]["score"], s2[0]["score"], "Tekrarlı sorgu skoru şişirmemeli");

    // P1-1: delete_note
    assert_eq!(crate::delete_note(&notes_dir, "zeta.md"), Ok(true));
    assert_eq!(crate::delete_note(&notes_dir, "zeta.md"), Ok(false));
    assert!(crate::delete_note(&notes_dir, "../kacis.md").is_err());
    assert_eq!(crate::list_notes(&notes_dir).len(), 1);

    // P0-1: Salt-okunur LibraryStore/CharacterStore::list DB dosyası oluşturmamalı (yazma kilidi yok)
    let lib = LibraryStore::new(&tmp);
    assert!(lib.list_templates().is_empty());
    assert!(!tmp.join("veri").join("library.db").exists(), "GET list DB oluşturmamalı");
    let chars = CharacterStore::new(&tmp);
    assert!(chars.list().unwrap().is_empty());
    assert!(!tmp.join("veri").join("characters.db").exists(), "GET list DB oluşturmamalı");

    // P1-2 & P1-1: LibraryStore doğrulama + uzunluk tavanı + delete_template
    assert!(lib.add_template("Başlık", "kod", "   ").is_err());
    let tid = lib.add_template(&"T".repeat(400), "kod", "Kodu incele").unwrap();
    let tlist = lib.list_templates();
    assert_eq!(tlist.len(), 1);
    assert_eq!(tlist[0]["title"].as_str().unwrap().chars().count(), MAX_TEMPLATE_TITLE_CHARS);
    assert_eq!(lib.delete_template(tid).unwrap(), 1);
    assert_eq!(lib.delete_template(0).unwrap(), 0);
    assert!(lib.list_templates().is_empty());

    // P1-2 & P1-1: CharacterStore doğrulama + uzunluk tavanı + delete
    assert!(chars.upsert("   ", "sys", "", "", "").is_err());
    assert!(chars.upsert("Mimar", &"S".repeat(MAX_CHARACTER_SYSTEM_PROMPT_CHARS + 1), "", "", "").is_err(), "uzun metin sessizce kırpılmaz");
    let cid = chars.upsert("Mimar", &"S".repeat(MAX_CHARACTER_SYSTEM_PROMPT_CHARS), "Selam", "rust", "").unwrap();
    let clist = chars.list().unwrap();
    assert_eq!(clist.len(), 1);
    assert_eq!(clist[0].system_prompt.chars().count(), MAX_CHARACTER_SYSTEM_PROMPT_CHARS);
    assert_eq!(chars.delete(cid).unwrap(), 1);
    assert!(chars.list().unwrap().is_empty());

    // P2-1: UTF-8 BOM + CRLF frontmatter extract_skill_description
    let bom_skill = "\u{feff}---\r\ndescription: \"BOM ve CRLF açıklaması\"\r\n---\r\n# Başlık";
    assert_eq!(crate::extract_skill_description(bom_skill), "BOM ve CRLF açıklaması");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn skills_module13_audit_regression() {
    let tmp = std::env::temp_dir().join(format!("minus_m13_skills_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let sdir = tmp.join("beceriler");
    fs::create_dir_all(&sdir).unwrap();

    // Atomik save_skill + geride .tmp artığı kalmamalı
    crate::save_skill(
        &sdir,
        "kodlama",
        "---\nname: kodlama\ndescription: \"Rust kodlama rehberi\"\n---\n# Kodlama\n",
    )
    .unwrap();
    let dir_entries: Vec<String> = fs::read_dir(sdir.join("kodlama"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(dir_entries, vec!["SKILL.md".to_string()]);

    // P2 #10: Satır içi tekli/çiftli backtick içindeki @kodlama yüklenmemeli, düz @kodlama yüklenmeli
    let only_inline = resolve_skill_mentions("Örnek olarak `@kodlama` veya ``@kodlama`` yazılır", &sdir);
    assert!(only_inline.is_empty(), "Satır içi backtick içindeki @mention yüklenmemeli: {only_inline:?}");
    let real_mention = resolve_skill_mentions("Lütfen `@kodlama` değil @kodlama ile ilerle", &sdir);
    assert_eq!(real_mention.len(), 1);
    assert_eq!(real_mention[0].0, "kodlama");

    // P1 #3: MAX_SKILL_BYTES (512 KB) üstü dosyalar list_skills, katalog ve mention tarafından atlanmalı
    let huge_dir = sdir.join("dev-beceri");
    fs::create_dir_all(&huge_dir).unwrap();
    let huge_body = "a".repeat(crate::MAX_SKILL_BYTES + 128);
    fs::write(huge_dir.join("SKILL.md"), &huge_body).unwrap();

    let listed = crate::list_skills(&sdir);
    assert_eq!(listed.len(), 1, "512 KB üstü beceri list_skills çıktısına girmemeli");
    assert_eq!(listed[0]["name"], "kodlama");

    let entries = list_skill_catalog_entries(&sdir);
    assert_eq!(entries.len(), 1, "512 KB üstü beceri katalogda olmamalı");
    assert_eq!(entries[0].0, "kodlama");
    assert!(resolve_skill_mentions("@dev-beceri ile yap", &sdir).is_empty());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn p13_extras_control_char_sanitization_strict_mentions_and_corrupt_catalog_skip() {
    let tmp = std::env::temp_dir().join(format!("minus_p13_extras_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // Kontrol karakterleri tek satırlı alanlardan temizlenmeli, çok satırlı içerikte \n korunmalı
    let lib = LibraryStore::new(&tmp);
    lib.add_template("Başlık\x00\x07\nYeniSatır", "kat\x1b\tegori", "Satır1\nSatır2\x00\x07")
        .unwrap();
    let tlist = lib.list_templates();
    assert_eq!(tlist.len(), 1);
    assert_eq!(tlist[0]["title"], json!("Başlık YeniSatır"));
    assert_eq!(tlist[0]["category"], json!("kat egori"));
    assert_eq!(tlist[0]["content"], json!("Satır1\nSatır2"));

    let chars = CharacterStore::new(&tmp);
    chars
        .upsert("Mimar\x00\nBot", "Sistem\nSatır2\x07", "Selam\x00", "rust\x1b\ntag", "")
        .unwrap();
    let clist = chars.list().unwrap();
    assert_eq!(clist.len(), 1);
    assert_eq!(clist[0].name, "Mimar Bot");
    assert_eq!(clist[0].system_prompt, "Sistem\nSatır2");
    assert_eq!(clist[0].tags, "rust tag");

    // Geçersiz beceri adları (@con, @-bad) ve bozuk UTF-8 SKILL.md katalogdan atlanmalı
    let sdir = tmp.join("skills");
    fs::create_dir_all(sdir.join("valid-skill")).unwrap();
    fs::write(sdir.join("valid-skill").join("SKILL.md"), "# Geçerli Beceri").unwrap();
    fs::create_dir_all(sdir.join("corrupt-utf8")).unwrap();
    fs::write(sdir.join("corrupt-utf8").join("SKILL.md"), [0xFFu8, 0xFE, 0x00]).unwrap();

    let mentions = resolve_skill_mentions("@con @nul @valid-skill", &sdir);
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].0, "valid-skill");

    let catalog = list_skill_catalog_entries(&sdir);
    assert_eq!(catalog.len(), 1, "Bozuk UTF-8 SKILL.md kataloga sahte kayıt olarak girmemeli: {catalog:?}");
    assert_eq!(catalog[0].0, "valid-skill");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn episodic_to_procedural_roundtrip() {
    let dir = std::env::temp_dir().join(format!(
        "minus_episodic_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let db = dir.join("mem.db");
    let skills_dir = dir.join("beceriler");

    let id = record_episodic_run(
        &db,
        r"C:\Work\Minus",
        "Rust derleme uyarılarını temizle ve release paketle",
        &["search_files".into(), "edit_file".into(), "powershell".into()],
        "success",
        "cargo check --workspace --all-targets ile 0 uyarı doğrulandı.",
    )
    .unwrap();
    assert!(id > 0);

    let recalled = recall_similar_episodic_run(
        &db,
        "c:/work/minus",
        "Rust derleme uyarılarını temizle",
    )
    .expect("benzer epizodik çözüm dönmeli");
    assert!(recalled.contains("[BENZER ÖNCEKİ GÖREV ÇÖZÜMÜ]"));
    assert!(recalled.contains("edit_file"));

    // Birkaç ortak sözcük yetmez, başarısız iş örnek gösterilmez.
    assert!(recall_similar_episodic_run(&db, "c:/work/minus", "Rust ile release notlarını anlatan uzun bir blog yazısı hazırla, görsel ekle").is_none());
    record_episodic_run(&db, r"C:\Work\Minus", "Kaggle defterini çalıştır", &["powershell".into()], "failed", "").unwrap();
    assert!(recall_similar_episodic_run(&db, "c:/work/minus", "Kaggle defterini çalıştır").is_none());

    // Farklı projeden sızıntı olmamalı
    assert!(
        recall_similar_episodic_run(&db, "c:/work/baska", "Rust derleme uyarılarını temizle")
            .is_none()
    );

    let created = episodic_run_to_skill(&db, &skills_dir, id).unwrap();
    assert_eq!(created["ok"], json!(true));
    let sname = created["skill_name"].as_str().unwrap();
    let md = fs::read_to_string(skills_dir.join(sname).join("SKILL.md")).unwrap();
    assert!(md.contains("name: ep-"));
    assert!(md.contains("edit_file"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn templates_and_characters_report_damage_instead_of_looking_empty() {
    let tmp = std::env::temp_dir().join(format!("minus_ext_damage_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("veri")).unwrap();
    for file in ["library.db", "characters.db"] {
        fs::write(tmp.join("veri").join(file), "bu bir veritabanı değil, bozulmuş bir dosya ".repeat(200)).unwrap();
    }
    assert!(LibraryStore::new(&tmp).templates().unwrap_err().contains("library.db okunamadı"));
    assert!(CharacterStore::new(&tmp).list().unwrap_err().contains("characters.db okunamadı"));
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn long_text_is_refused_and_repeated_templates_stay_single() {
    let tmp = std::env::temp_dir().join(format!("minus_ext_long_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let lib = LibraryStore::new(&tmp);
    let long = "ş".repeat(40_000);
    lib.add_template("Uzun", "kod", &long).unwrap();
    assert_eq!(lib.list_templates()[0]["content"].as_str().unwrap().chars().count(), 40_000, "sonu kesilmemeli");
    assert!(lib.add_template("Çok uzun", "kod", &"ş".repeat(MAX_TEMPLATE_CONTENT_CHARS + 1)).is_err());
    let first = lib.add_template("A", "genel", "x").unwrap();
    assert_eq!(lib.add_template("A", "kod", "x").unwrap(), first);
    assert_eq!(lib.list_templates().len(), 2);
    let chars = CharacterStore::new(&tmp);
    for name in ["Zeki", "İpek", "ahmet", "Çağla"] {
        chars.upsert(name, "", "", "", "").unwrap();
    }
    let id = chars.upsert("İpek", "yeni", "", "", "").unwrap();
    let list = chars.list().unwrap();
    assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["ahmet", "Çağla", "İpek", "Zeki"]);
    assert!(list.iter().any(|c| c.id == id && c.system_prompt == "yeni"));
    let _ = fs::remove_dir_all(&tmp);
}
