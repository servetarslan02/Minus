//! Değişen dosyanın metnini okur: kod mu, kaç satır anlamlı biçimde değişti, çok şeyi birden silen satır var mı.

use std::path::Path;

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

/// Kod sayılan dosya. Bilinen yazı, veri, ayar ve medya türleri dışındaki her uzantı koddur; yeni bir dil listede
/// olmadığı için atlanmaz.
pub(super) fn is_code(path: &Path) -> bool {
    const NOT_CODE: [&str; 75] = [
        "", "txt", "md", "markdown", "rst", "adoc", "tex", "bib", "log", "rtf", "org", "srt", "vtt", "sub", "ics", "vcf", "eml", "po", "pot", "diff", "patch", // yazı
        "json", "jsonl", "json5", "geojson", "csv", "tsv", "xml", "yaml", "yml", "toml", "ini", "cfg", "conf", "env", "properties", "lock", "plist", "reg", "parquet", "db", "sqlite", "dat", "bin", "xsd", // veri ve ayar
        "svg", "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "mp3", "wav", "mp4", "webm", "pdf", "docx", "xlsx", "pptx", "odt", "epub", "zip", "ttf", "woff", "glb", "gltf", "fbx", "obj", "stl", "mtl", "gitignore", "gitattributes",
        "editorconfig",
    ];
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    matches!(name.as_str(), "dockerfile" | "makefile" | "justfile" | "jenkinsfile") || !(NOT_CODE.contains(&extension(path).as_str()) || name.starts_with('.'))
}

pub(super) fn is_page(path: &Path) -> bool {
    matches!(extension(path).as_str(), "html" | "htm")
}

/// Çalışması yalnızca tarayıcıda görülen dosya; sınama aracı onu kapsamaz.
pub(super) fn needs_browser(path: &Path) -> bool {
    is_page(path) || matches!(extension(path).as_str(), "css" | "scss" | "sass" | "less")
}

/// Tarayıcıda denenmiş sayılabilecek dosya.
pub(super) fn shows_in_browser(path: &Path) -> bool {
    needs_browser(path) || matches!(extension(path).as_str(), "js" | "mjs" | "ts" | "jsx" | "tsx" | "vue" | "svelte" | "astro" | "php")
}

#[derive(Clone, Copy, PartialEq)]
enum Comments {
    Hash,
    Slash,
    Dash,
    Batch,
    Css,
    Web,
    None,
}

fn comments_of(path: &Path) -> Comments {
    match extension(path).as_str() {
        "py" | "pyw" | "rb" | "sh" | "bash" | "ps1" | "psm1" | "pl" | "r" | "jl" | "ex" | "exs" | "nim" | "tcl" | "gd" | "" => Comments::Hash,
        "sql" | "lua" | "hs" | "ada" | "elm" => Comments::Dash,
        "bat" | "cmd" => Comments::Batch,
        "css" => Comments::Css,
        "html" | "htm" | "vue" | "svelte" | "astro" => Comments::Web,
        "ipynb" => Comments::None,
        _ => Comments::Slash,
    }
}

/// Satırların anlamı: açıklama, boşluk ve girinti atılır; tek başına sayılar ve düz metin değerleri aynı sayılır. Böylece
/// sürüm numarası, girinti ya da açıklama değişikliği kod değişikliği sayılmaz. SQL taşıyan metin olduğu gibi kalır.
pub(super) fn meaning(path: &Path, text: &str) -> String {
    let style = comments_of(path);
    let python = matches!(extension(path).as_str(), "py" | "pyw");
    let mut until: Option<&'static str> = None;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut kept = String::new();
        let mut rest = line.trim();
        if style == Comments::Batch && (rest.to_lowercase().starts_with("rem ") || rest.starts_with("::")) {
            continue;
        }
        while !rest.is_empty() {
            if let Some(end) = until {
                let Some(at) = rest.find(end) else { break };
                (rest, until) = (&rest[at + end.len()..], None);
                continue;
            }
            let open = match style {
                Comments::Slash | Comments::Css if rest.starts_with("/*") => Some("*/"),
                Comments::Web if rest.starts_with("<!--") => Some("-->"),
                Comments::Web if rest.starts_with("/*") => Some("*/"),
                Comments::Hash if rest.starts_with("<#") => Some("#>"),
                Comments::Dash if rest.starts_with("--[[") => Some("]]"),
                Comments::Dash if rest.starts_with("/*") => Some("*/"),
                // Değere atanmayan üç tırnak açıklamadır.
                Comments::Hash if python && kept.trim().is_empty() && rest.starts_with("\"\"\"") => Some("\"\"\""),
                Comments::Hash if python && kept.trim().is_empty() && rest.starts_with("'''") => Some("'''"),
                _ => None,
            };
            if let Some(end) = open {
                rest = &rest[end.len().max(2).min(rest.len())..];
                until = Some(end);
                continue;
            }
            let line_comment = match style {
                Comments::Hash => rest.starts_with('#'),
                Comments::Slash | Comments::Web => rest.starts_with("//"),
                Comments::Dash => rest.starts_with("--"),
                _ => false,
            };
            if line_comment {
                break;
            }
            let c = rest.chars().next().unwrap_or(' ');
            if matches!(c, '"' | '\'' | '`') && style != Comments::None {
                let body = &rest[1..];
                // Kapanmayan tırnak (kesme işareti gibi) olduğu gibi geçer.
                if let Some(end) = body.char_indices().find(|(k, x)| *x == c && !body[..*k].ends_with('\\')).map(|(k, _)| k) {
                    let low = body[..end].to_lowercase();
                    if ["select ", "insert ", "update ", "delete ", "drop ", "alter "].iter().any(|k| low.contains(k)) {
                        kept.push_str(&low);
                    } else {
                        kept.push('"');
                    }
                    rest = &body[end + 1..];
                    continue;
                }
            }
            let number = c.is_ascii_digit() && !kept.ends_with(|p: char| p.is_alphanumeric() || p == '_');
            if number {
                let len = rest.find(|x: char| !(x.is_ascii_alphanumeric() || x == '.' || x == '_')).unwrap_or(rest.len());
                kept.push('0');
                rest = &rest[len..];
                continue;
            }
            if !c.is_whitespace() || !kept.ends_with(' ') {
                kept.push(if c.is_whitespace() { ' ' } else { c });
            }
            rest = &rest[c.len_utf8()..];
        }
        if !kept.trim().is_empty() {
            out.push_str(kept.trim());
            out.push('\n');
        }
    }
    out
}

/// Eklenen satırlardan çok şeyi birden sileni.
pub(super) fn wide_delete_line(before: &str, now: &str) -> Option<String> {
    let old: std::collections::HashSet<&str> = before.lines().map(str::trim).collect();
    now.lines().map(str::trim).filter(|l| !old.contains(l) && !l.starts_with(['#', '/'])).find(|l| deletes_widely(l)).map(String::from)
}

/// Kod satırı bir klasörü ya da tabloyu bütünüyle siliyor mu? Geçici klasörler sayılmaz.
pub(super) fn deletes_widely(line: &str) -> bool {
    let low = line.to_lowercase();
    let code = ["shutil.rmtree", "rimraf", "remove_dir_all", "directory.delete(", "deltree", "os.removeall", "fileutils.rm_r", "deleterecursively", "send2trash"].iter().any(|k| low.contains(k))
        || (["rmsync(", "fs.rm(", ".rm(", "rmdirsync("].iter().any(|k| low.contains(k)) && low.contains("recursive"));
    let disposable = ["temp", "tmp", "cache", "node_modules", "dist", "build"].iter().any(|k| low.contains(k));
    (code && !disposable) || super::command_read::wipes_table(line) || !super::command_read::bulk_deletes(line).is_empty()
}

/// Kod satırı dosya siliyor ya da yazıyor mu (kullanıcının dosyası üstünde denenmemeli)?
pub(super) fn changes_files(code: &str) -> bool {
    let low = code.to_lowercase().replace(' ', "");
    ["os.remove", "os.unlink", ".unlink(", "os.rename", "os.replace", "shutil.move", "shutil.copy", "shutil.rmtree", "write_text", "write_bytes", ",'w", ",\"w", ",'a'", ",\"a\"", "mode='w", "writefile", "appendfile", "unlinksync", "rmsync", "renamesync", "os.makedirs", "os.mkdir"]
        .iter()
        .any(|k| low.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_kinds_are_code_and_documents_are_not() {
        for yes in ["a.py", "goc.sql", "a.ipynb", "E.swift", "S.svelte", "s.css", "a.ex", "Dockerfile", "a.dart", "x.yeni"] {
            assert!(is_code(Path::new(yes)), "{yes}");
        }
        for no in ["a.md", "b.json", "LICENSE", "c.csv", ".gitignore", "d.yaml", "e.svg", "altyazi.srt"] {
            assert!(!is_code(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn only_meaningful_lines_are_kept() {
        let m = |name: &str, a: &str| meaning(Path::new(name), a);
        assert_eq!(m("a.py", "x = 1  # not\n\n\"\"\"uzun\naçıklama\"\"\"\n  y = 'a # b'\n"), "x = 0\ny = \"\n");
        assert_eq!(m("a.js", "/* a\n b */ f(1); // x\nconst u = 'http://a';\n"), "f(0);\nconst u = \";\n");
        assert_eq!(m("a.css", "#kutu { color: red }"), "#kutu { color: red }\n");
        assert_eq!(m("a.py", "s = '1.2.3'"), m("a.py", "    s = '1.2.4'"));
        assert_ne!(m("a.py", "return a - b"), m("a.py", "return a + b"));
        assert_ne!(m("a.py", "q('SELECT a FROM t')"), m("a.py", "q('SELECT b FROM t')"));
        assert_eq!(m("a.py", "print('it')  # it's"), "print(\")\n");
    }

    #[test]
    fn a_line_that_wipes_a_folder_is_seen() {
        for yes in ["Remove-Item -Recurse C:\\", "shutil.rmtree(hedef)", "fs.rmSync(dir, { recursive: true })", "cur.execute('DELETE FROM musteri')", "rm -rf \"$HEDEF\""] {
            assert!(deletes_widely(yes), "{yes}");
        }
        for no in ["shutil.rmtree(tmp_dir)", "Remove-Item a.txt", "rm -rf node_modules", "cur.execute('DELETE FROM m WHERE id=?')", "liste.remove(x)"] {
            assert!(!deletes_widely(no), "{no}");
        }
    }
}
