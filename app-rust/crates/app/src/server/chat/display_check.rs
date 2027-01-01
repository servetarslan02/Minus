//! Turun sonunda, yanıtta gösterilmek istenen dosya ve blokların gerçekten görünüp görünmeyeceğine bakar.
//!
//! Yerel modeller en çok var olmayan ya da Minus klasörünün dışında kalan yolu yazar ve kullanıcı kırık kart görür.
//! Sorun varsa modele ne yapacağını söyleyen kısa bir ileti döner; model çağrısı ve ekran kartı gerekmez.

use crate::server::media_api::{ext_of, locate, media_type};
use std::path::Path;

const MAX_ITEMS: usize = 40;
const CHARTS: [&str; 12] = ["bar", "column", "hbar", "line", "area", "pie", "donut", "doughnut", "scatter", "stacked", "point", "horizontal"];

/// Yanıttaki görünmeyecek içerikler için modele gidecek ileti; sorun yoksa `None`.
pub(super) fn feedback(root: &Path, sid: &str, text: &str) -> Option<String> {
    let (prose, blocks) = split_fences(text);
    let mut problems: Vec<String> = Vec::new();
    let mut note = |line: String| {
        if problems.len() < 8 && !problems.contains(&line) {
            problems.push(line);
        }
    };
    let missing = |path: &str| -> Option<String> {
        let path = clean_path(path);
        let shown = !path.contains("://") && !path.starts_with("data:") && media_type(&ext_of(Path::new(&path))).is_some();
        if !shown {
            return None;
        }
        locate(root, Some(sid), &path).err().map(|(_, why)| format!("- {path}: {why}"))
    };
    for path in image_links(&prose).into_iter().take(MAX_ITEMS) {
        if let Some(line) = missing(&path) {
            note(line);
        }
    }
    for (lang, body) in blocks.iter().take(MAX_ITEMS) {
        match lang.as_str() {
            "chart" => {
                if let Some(path) = body.lines().find_map(|l| l.trim().strip_prefix("file:")) {
                    missing(path).into_iter().for_each(&mut note);
                } else if let Some(why) = chart_problem(body) {
                    note(format!("- chart: {why}"));
                }
            }
            "compare" | "gallery" => {
                let paths: Vec<String> = body.lines().filter_map(line_path).collect();
                if paths.len() < 2 {
                    note(format!("- {lang}: en az iki resim yolu gerekir, her satıra bir tane (`Önce: a.png`)."));
                }
                paths.iter().filter_map(|p| missing(p)).for_each(&mut note);
            }
            _ => {}
        }
    }
    (!problems.is_empty()).then(|| {
        format!(
            "[GÖSTERİLEMEDİ] Yanıtındaki şu içerik kullanıcıya görünmüyor:\n{}\nDosya başka yerdeyse sohbet klasörüne kopyala, yoksa oluştur ya da doğru yolunu bul. Sonra yalnız bu içeriği doğru biçimde yeniden yaz; yanıtın kalanını tekrarlama. Gösterilemiyorsa bunu kullanıcıya bir cümleyle söyle.",
            problems.join("\n")
        )
    })
}

/// Düz yazı ile ``` bloklarını ayırır. Satır içi kod da atılır: orada yol gösterilmez, anlatılır.
fn split_fences(text: &str) -> (String, Vec<(String, String)>) {
    let (mut prose, mut blocks) = (String::new(), Vec::new());
    let mut open: Option<(char, usize, String, String)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let mark = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')).unwrap_or(' ');
        let run = trimmed.chars().take_while(|c| *c == mark).count();
        match open.take() {
            Some((m, n, lang, body)) if m == mark && run >= n && trimmed[run..].trim().is_empty() => blocks.push((lang, body)),
            Some((m, n, lang, mut body)) => {
                body.push_str(line);
                body.push('\n');
                open = Some((m, n, lang, body));
            }
            None if mark != ' ' && run >= 3 => {
                let lang = trimmed[run..].split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
                open = Some((mark, run, lang, String::new()));
            }
            None => {
                let parts: Vec<&str> = line.split('`').collect();
                let even = parts.len() % 2 == 1;
                prose.extend(parts.iter().enumerate().filter(|(i, _)| !even || i % 2 == 0).map(|(_, p)| *p));
                prose.push('\n');
            }
        }
    }
    (prose, blocks)
}

/// `![Ad](yol)` yazımlarındaki yollar. Yolda boşluk ve parantez olabilir: adres, uzantıdan sonraki ilk `)` ile biter.
fn image_links(prose: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in prose.lines() {
        let mut rest = line;
        while let Some(at) = rest.find("![") {
            rest = &rest[at + 2..];
            let Some(mid) = rest.find("](") else { break };
            rest = &rest[mid + 2..];
            if let Some(inner) = rest.strip_prefix('<') {
                let Some(end) = inner.find('>') else { break };
                out.push(inner[..end].to_string());
                rest = &inner[end..];
                continue;
            }
            let ends: Vec<usize> = rest.match_indices(')').map(|(i, _)| i).collect();
            let stop = rest.find("![").unwrap_or(rest.len());
            let known = |i: &usize| media_type(&ext_of(Path::new(&clean_path(&rest[..*i])))).is_some();
            let Some(end) = ends.iter().copied().filter(|i| *i < stop).find(known).or(ends.first().copied()) else { break };
            out.push(rest[..end].to_string());
            rest = &rest[end..];
        }
    }
    out
}

/// Başlık (`"…"`), açılı ayraç, `file:///` ve `%20` gibi kodlar temizlenmiş yol.
fn clean_path(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(at) = s.find(" \"").filter(|_| s.ends_with('"')) {
        s = s[..at].trim();
    }
    let s = s.trim_matches(|c| matches!(c, '<' | '>' | '"' | '\''));
    let s = s.strip_prefix("file:").map_or(s, |v| v.trim_start_matches('/'));
    percent_encoding::percent_decode_str(s).decode_utf8().map_or_else(|_| s.to_string(), |v| v.into_owned())
}

/// Karşılaştırma satırındaki yol: `![Ad](yol)`, `Ad: yol`, `yol | Ad`, `Ad | yol` ya da yalnız yol.
fn line_path(line: &str) -> Option<String> {
    let line = line.trim().trim_start_matches(['-', '*']).trim();
    if let Some(path) = image_links(line).into_iter().next() {
        return Some(path);
    }
    let is_image = |s: &str| media_type(&ext_of(Path::new(&clean_path(s)))).is_some_and(|(_, kind)| kind == "image");
    line.split('|').map(str::trim).find(|p| is_image(p)).map(|p| match p.split_once(": ") {
        Some((_, path)) if is_image(path) => path.trim().to_string(),
        _ => p.to_string(),
    })
}

/// Grafik bloğunda modelin en sık yaptığı iki hata: olmayan tür ve eksik veri.
fn chart_problem(body: &str) -> Option<String> {
    if body.trim_start().starts_with(['{', '[']) {
        return serde_json::from_str::<serde_json::Value>(body).is_err().then(|| "JSON bozuk. İlk satıra `bar: Başlık`, altına CSV yaz.".to_string());
    }
    let mut lines = body.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or_default();
    let kind = first.split(':').next().unwrap_or_default().trim().to_ascii_lowercase();
    let has = |l: &str| l.contains([',', ';', '\t', '|']);
    let options = ["type", "title", "file", "data", "x", "y", "unit"];
    if !has(first) && !options.contains(&kind.as_str()) && !CHARTS.iter().any(|t| kind.split([' ', '-', '_']).any(|w| w == *t)) {
        return Some(format!("`{kind}` diye bir tür yok. İlk satır şunlardan biri olmalı: bar, hbar, line, area, pie, scatter."));
    }
    let digits = body.lines().skip(1).any(|l| has(l) && l.chars().any(|c| c.is_ascii_digit()));
    (!digits).then(|| "veri yok. İlk satırın altına başlıklı CSV ya da `file: veri.csv` yaz.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("minus_gosterim_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let chat = root.join("calismalar").join("sohbetler").join("abc-1");
            for f in ["medya/gün batımı.png", "medya/rapor (son).pdf", "veriler/satışlar.csv"] {
                std::fs::create_dir_all(chat.join(f).parent().unwrap()).unwrap();
                std::fs::write(chat.join(f), b"x").unwrap();
            }
            Self(std::fs::canonicalize(&root).unwrap())
        }
        fn ask(&self, text: &str) -> Option<String> {
            feedback(&self.0, "abc-1", text)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn visible_content_is_left_alone() {
        let f = Folder::new("tamam");
        for text in [
            "Bitti.",
            "![Gün batımı](medya/gün batımı.png)",
            "![Gün batımı](<gün batımı.png>) ve ![Rapor](rapor (son).pdf)",
            "![Gün batımı](medya/g%C3%BCn%20bat%C4%B1m%C4%B1.png \"Akşam\")",
            "![Uzak](https://ornek.dev/yok.png)",
            "Resim `![ad](yol.png)` diye yazılır.",
            "```markdown\n![ad](yol.png)\n```",
            "```chart\nbar: Satış\nAy,Adet\nOca,120\n```",
            "```chart\nAy,Adet\nOca,120\n```",
            "```chart\nline: Satış\nfile: veriler/satışlar.csv\n```",
            "```compare\nÖnce: medya/gün batımı.png\nmedya/gün batımı.png | Sonra\n```",
        ] {
            assert_eq!(f.ask(text), None, "{text}");
        }
    }

    #[test]
    fn broken_content_says_what_to_do() {
        let f = Folder::new("bozuk");
        for (text, part) in [
            ("![Model](medya/heykel.glb)", "medya/heykel.glb"),
            ("```chart\nradar: Güç\nAd,Puan\nA,3\n```", "scatter"),
            ("```chart\nbar: Boş\n```", "veri yok"),
            ("```chart\nbar: Satış\nfile: yok.csv\n```", "yok.csv"),
            ("```compare\nmedya/gün batımı.png\n```", "en az iki"),
        ] {
            let said = f.ask(text).unwrap_or_default();
            assert!(said.starts_with("[GÖSTERİLEMEDİ]") && said.contains(part), "{text}\n{said}");
        }
    }

    #[test]
    fn a_file_outside_minus_is_to_be_copied() {
        let f = Folder::new("disarida");
        let out = std::env::temp_dir().join(format!("minus_disarida_{}.png", std::process::id()));
        std::fs::write(&out, b"x").unwrap();
        let said = f.ask(&format!("![Resim]({})", out.display())).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        assert!(said.contains("kopyala"), "{said}");
    }
}
