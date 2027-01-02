use super::*;

#[test]
fn display_path_is_relative_even_through_a_link() {
    let root = std::env::temp_dir().join(format!("minus-display-{}", std::process::id()));
    let (real, link) = (root.join("real"), root.join("link"));
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("b.txt"), "x").unwrap();
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
    assert!(made.status.success());
    let found = link.join("b.txt").canonicalize().unwrap();
    assert_eq!(display_path(&found, &link), "b.txt");
    assert_eq!(display_path(&found, &real), "b.txt");
    assert!(display_path(&found, Path::new("")).ends_with(r"real\b.txt"));
    std::fs::remove_dir(&link).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

fn hit(q: &str, re: Option<bool>, text: &str) -> bool {
    search_text(&LineMatcher::compile(q, re).unwrap(), text, 0, 10).1 > 0
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("minus_search_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("src")).unwrap();
    d
}

#[test]
fn matcher_handles_alternation_escapes_literals_and_turkish_i() {
    assert!(hit("engellenmeli|confine", None, "fn resolve_and_confine_fs_path() {}"));
    assert!(!hit("engellenmeli|confine", None, "fn unrelated() {}"));
    assert!(hit(r"fn\s+p[0-2]_\d+", None, "pub fn p1_04_register_child()"));
    assert!(!hit(r"fn\s+p[0-2]_\d+", None, "pub fn p9_99_other()"));
    assert!(hit(r"kill\(pid", None, "libc::kill(pid, 0)"));
    assert!(hit("spawn(", None, "x.spawn(y)"));
    assert!(hit("foo(|", None, "foo(|"));
    assert!(!hit("a|b", Some(false), "only a here"));
    assert!(LineMatcher::compile("(", Some(true)).is_err());
    for (q, t) in [("istanbul", "İSTANBUL"), ("ISPARTA", "ısparta"), ("KIRMIZI", "kirmizi"), ("[a-i]lk|sınır", "SINIR")] {
        assert!(hit(q, None, t), "{q} ~ {t}");
    }
    assert!(hit("test_ok$", None, "test_ok\r\n"));
}

#[test]
fn dir_search_respects_gitignore_then_falls_back_and_blocks_paths() {
    let d = tmp("dir");
    std::fs::create_dir_all(d.join(".git")).unwrap();
    std::fs::write(d.join(".gitignore"), "gizli.txt\n").unwrap();
    std::fs::write(d.join("src/a.rs"), "bir\nHEDEF iki\nuc\n").unwrap();
    std::fs::write(d.join("gizli.txt"), "HEDEF\nYALNIZ_IGNORE\n").unwrap();
    std::fs::write(d.join("sir.json"), "HEDEF\n").unwrap();
    let mut u16le = vec![0xFF, 0xFE];
    "HEDEF utf16\r\n".encode_utf16().for_each(|u| u16le.extend(u.to_le_bytes()));
    std::fs::write(d.join("src/log.txt"), u16le).unwrap();
    let blocked: PathFilter = Arc::new(|p: &Path| p.ends_with("sir.json"));
    let run = |q: &str, files_only: bool, context: usize| {
        let m = LineMatcher::compile(q, None).unwrap();
        search_dir(&SearchRequest {
            root: &d, workspace: &d, matcher: &m, ext: None, glob: None, context, max_results: 50, files_only,
            blocked: blocked.clone(),
        })
    };
    let r = run("hedef", false, 1);
    assert_eq!((r.matches, r.files), (2, 2), "{}", r.text);
    assert!(r.text.contains("src\\a.rs\n1- bir\n2: HEDEF iki\n3- uc\n"), "{}", r.text);
    assert!(!r.text.contains("sir.json") && !r.text.contains("gizli"));
    let ig = run("YALNIZ_IGNORE", true, 0);
    assert!(ig.used_ignored && ig.text.trim() == "gizli.txt", "{}", ig.text);
    let f = find_files(&d, &d, "*.rs", 10, blocked.clone()).unwrap();
    assert!(f.starts_with("src\\a.rs\t"), "{f}");
    assert!(find_files(&d, &d, "src/**/*.txt", 10, blocked.clone()).unwrap().contains("log.txt"));
    assert!(find_files(&d, &d, "sir", 10, blocked).unwrap().contains("bulunamadı"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn pasted_code_is_found_even_when_it_looks_like_a_regex() {
    for code in ["a || b", "arr[0]+1", "f(x)?", "if (a|b) {", "Vec<(u8, u8)>*", "^ağaç$"] {
        assert!(hit(code, None, &format!("  {code}  ")), "{code}");
        assert!(!hit(code, None, "ilgisiz satır"), "{code} her satırla eşleşmemeli");
    }
    assert!(hit("foo|bar", None, "bar") && hit(r"v\d+", None, "v12"));
}

#[test]
fn old_turkish_encoding_and_large_files_are_searched() {
    let d = tmp("kodlama");
    std::fs::write(d.join("eski.txt"), [&encoding_rs::WINDOWS_1254.encode("ilk\r\nşeker ve ığdır\r\n").0[..], b"son"].concat()).unwrap();
    let mut log = "dolgu satırı\n".repeat(900_000);
    log.push_str("BÜYÜK_DOSYA_SONU\n");
    std::fs::write(d.join("buyuk.log"), log).unwrap();
    let run = |q: &str, max_results: usize| {
        let m = LineMatcher::compile(q, None).unwrap();
        search_dir(&SearchRequest {
            root: &d, workspace: &d, matcher: &m, ext: None, glob: None, context: 0, max_results, files_only: false,
            blocked: Arc::new(|_: &Path| false),
        })
    };
    let old = run("Şeker ve IĞDIR", 50);
    assert!(old.text.contains("eski.txt\n2: şeker ve ığdır"), "{}", old.text);
    assert!(run("büyük_dosya_sonu", 50).text.contains("buyuk.log\n900001:"));
    assert!(run("dolgu", 3).text.contains("[Sınır: ilk 3 eşleşme"), "kesilen sonuç söylenir");
    assert!(!run("şeker", 3).text.contains("Sınır"));
    let _ = std::fs::remove_dir_all(&d);
}
