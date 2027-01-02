//! Modelin dokunduğu projenin kendi kuralları (`AGENTS.md`, `CLAUDE.md`) ve o projeye kaydedilmiş hafıza.
//!
//! Her sohbete baştan yazılmaz: kullanıcı bir yolu andığında ya da model bir araçla projeye girdiğinde bir kez verilir.
//! Sıkıştırma metni sildiyse projeye sonraki girişte yeniden gelir.

use super::*;
use std::path::Component;

const MAX_FILE_CHARS: usize = 4000;
const MAX_TOTAL_CHARS: usize = 8000;
const FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// Başkasının yazdığı paketlerin ve derleme çıktılarının kuralları kullanıcının projesini bağlamaz.
fn is_foreign(dir: &Path) -> bool {
    dir.components().any(|c| match c {
        Component::Normal(name) => {
            let name = name.to_string_lossy().to_lowercase();
            matches!(name.as_str(), "node_modules" | ".cargo" | ".rustup" | "site-packages" | "target" | "vendor" | "appdata" | "program files" | "windows")
        }
        _ => false,
    })
}

/// Yolun projesi: `.git` taşıyan en yakın klasör, yoksa kural dosyası taşıyan en yakın klasör. Kullanıcı klasörünün
/// kendisi ve sürücü kökü proje sayılmaz.
fn project_root(start: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let inside = |d: &&Path| d.parent().is_some() && home.is_none_or(|h| *d != h && !h.starts_with(d));
    let dirs: Vec<&Path> = start.ancestors().take_while(inside).collect();
    let found = dirs.iter().find(|d| d.join(".git").exists()).or_else(|| dirs.iter().find(|d| FILES.iter().any(|f| d.join(f).is_file())));
    found.map(|d| d.to_path_buf())
}

/// Araç çağrısının dokunduğu tam yollar.
fn paths_in_call(args: &Value) -> Vec<PathBuf> {
    let single = ["path", "cwd", "directory"].iter().filter_map(|key| args[*key].as_str());
    let listed = args["paths"].as_array().into_iter().flatten().filter_map(Value::as_str);
    single.chain(listed).map(|p| PathBuf::from(p.trim())).filter(|p| p.is_absolute()).collect()
}

/// Mesajda geçen, diskte gerçekten bulunan Windows yolları. Yolda boşluk olabilir; sondan sözcük atılarak aranır.
fn paths_in_text(text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for line in text.lines() {
        for (i, _) in line.match_indices(":\\").chain(line.match_indices(":/")) {
            let Some(drive) = line[..i].chars().next_back().filter(char::is_ascii_alphabetic) else { continue };
            if line[..i - 1].chars().next_back().is_some_and(|c| c.is_alphanumeric()) {
                continue;
            }
            let rest = &line[i..];
            let mut rest = rest.split(['"', '\'', '`', '<', '>', '|', '*', '?']).next().unwrap_or("");
            for _ in 0..12 {
                let path = PathBuf::from(format!("{drive}{}", rest.trim_end_matches([' ', ',', '.', ';', ')', ']'])));
                if path.parent().is_some() && path.exists() {
                    found.push(path);
                    break;
                }
                let Some(cut) = rest.rfind(' ') else { break };
                rest = &rest[..cut];
            }
        }
    }
    found.truncate(5);
    found
}

/// Yolların projelerine ait, sohbette henüz bulunmayan kurallar ve hafıza kayıtları.
fn rules_for(paths: &[PathBuf], chats: &Path, memory_db: &Path, known: &dyn Fn(&str) -> bool) -> String {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let mut projects: Vec<(PathBuf, PathBuf)> = Vec::new();
    for path in paths {
        let dir = if path.is_dir() { path.clone() } else { path.parent().unwrap_or(path).to_path_buf() };
        let dir: PathBuf = dir.components().collect();
        if dir.starts_with(chats) || is_foreign(&dir) {
            continue;
        }
        if let Some(root) = project_root(&dir, home.as_deref())
            && !projects.iter().any(|(seen, _)| *seen == dir)
        {
            projects.push((dir, root));
        }
    }
    let mut parts: Vec<String> = Vec::new();
    let mut left = MAX_TOTAL_CHARS;
    for (dir, root) in projects {
        // Dıştan içe: iç klasörün kuralı sonra gelir ve geneli daraltır.
        let mut chain: Vec<&Path> = dir.ancestors().take_while(|d| d.starts_with(&root)).collect();
        chain.reverse();
        let mut seen: Vec<String> = Vec::new();
        for file in chain.iter().flat_map(|d| FILES.iter().map(|f| d.join(f))) {
            let Some(text) = minus_agent::context::read_instruction_file(&file, MAX_FILE_CHARS.min(left)) else { continue };
            // `CLAUDE.md` çoğu projede `AGENTS.md`'nin kopyası ya da ona yönlendirmedir.
            if seen.contains(&text) || text.trim() == "@AGENTS.md" {
                continue;
            }
            seen.push(text.clone());
            let heading = format!("[PROJECT RULES: {}]", file.display());
            if left < 200 || known(&heading) || parts.iter().any(|p| p.starts_with(&heading)) {
                continue;
            }
            left = left.saturating_sub(text.chars().count());
            parts.push(format!("{heading} Follow these for work in this project, unless the user says otherwise.\n{text}"));
        }
        let heading = format!("[PROJECT MEMORY: {}]", root.display());
        if !known(&heading) && !parts.iter().any(|p| p.starts_with(&heading)) {
            let memory = minus_memory::build_project_memory(memory_db, &root.to_string_lossy());
            if !memory.is_empty() {
                parts.push(format!("{heading}\n{memory}"));
            }
        }
    }
    parts.join("\n\n")
}

fn chats_folder(state: &AppState) -> PathBuf {
    state.paths.root.join("calismalar").components().collect()
}

/// Kullanıcının mesajında andığı projelerin kuralları.
pub(super) fn for_message(state: &AppState, content: &str, known: &dyn Fn(&str) -> bool) -> String {
    let paths = paths_in_text(content);
    if paths.is_empty() { String::new() } else { rules_for(&paths, &chats_folder(state), &state.paths.memory_db, known) }
}

/// Bu turdaki araç çağrılarının girdiği projelerin kuralları.
pub(super) fn for_calls(state: &AppState, calls: &[(String, String, Value)], known: &dyn Fn(&str) -> bool) -> String {
    let paths: Vec<PathBuf> = calls.iter().flat_map(|(_, _, args)| paths_in_call(args)).collect();
    if paths.is_empty() { String::new() } else { rules_for(&paths, &chats_folder(state), &state.paths.memory_db, known) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> PathBuf {
        // Geçici klasör AppData altındadır ve başkasının paketi sayılır; deneme projesi derleme klasöründe de duramaz.
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("deneme projesi {name} {}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join(".git")).unwrap();
        fs::create_dir_all(base.join("src").join("ic")).unwrap();
        fs::create_dir_all(base.join("node_modules").join("paket")).unwrap();
        fs::write(base.join("AGENTS.md"), "Adlar krm_ ile baslar.").unwrap();
        fs::write(base.join("CLAUDE.md"), "@AGENTS.md").unwrap();
        fs::write(base.join("src").join("AGENTS.md"), "Testler burada yazilmaz.").unwrap();
        fs::write(base.join("node_modules").join("paket").join("AGENTS.md"), "Paket kurali.").unwrap();
        fs::write(base.join("src").join("ic").join("a.py"), "x = 1").unwrap();
        base
    }

    #[test]
    fn a_project_gives_its_rules_outermost_first_and_only_once() {
        let base = project("kural");
        let db = base.join("hafiza.db");
        minus_memory::add_memory_scoped(&db, "Bu projede sürüm elle artırılır", "karar", "", 0.9, &base.to_string_lossy()).unwrap();
        minus_memory::add_memory_scoped(&db, "Genel bir tercih kaydı", "tercih", "", 0.9, "").unwrap();
        let file = base.join("src").join("ic").join("a.py");
        let chats = base.join("sohbetler");
        let text = rules_for(&[file.clone(), base.clone()], &chats, &db, &|_| false);
        let (outer, inner) = (text.find("krm_").unwrap(), text.find("Testler burada").unwrap());
        assert!(outer < inner && text.matches("krm_").count() == 1 && !text.contains("@AGENTS.md"), "{text}");
        assert!(text.contains("sürüm elle") && !text.contains("Genel bir tercih"), "{text}");
        let said = text.clone();
        assert_eq!(rules_for(&[file], &chats, &db, &|line| said.contains(line)), "", "sohbette duran kural yinelenmez");
        assert_eq!(rules_for(&[base.join("node_modules").join("paket")], &chats, &db, &|_| false), "", "paketin kuralı verilmez");
        assert_eq!(rules_for(&[base.join("src")], &base, &db, &|_| false), "", "sohbet klasörü proje değildir");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_path_with_spaces_is_found_inside_a_sentence() {
        let base = project("yol");
        let shown = base.join("src").display().to_string();
        for text in [format!("{shown} klasörüne bak"), format!("şuna bak: \"{shown}\" tamam mı"), format!("bak ({shown}).")] {
            assert_eq!(paths_in_text(&text), [base.join("src")], "{text}");
        }
        assert!(paths_in_text("https://ornek.com/a ve http://localhost:3000/x, Z:\\yok\\boyle").is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_folder_without_rules_or_git_adds_nothing() {
        let home = Path::new("C:\\Users\\biri");
        assert_eq!(project_root(Path::new("C:\\Users\\biri"), Some(home)), None);
        assert_eq!(project_root(Path::new("C:\\"), Some(home)), None);
    }
}
