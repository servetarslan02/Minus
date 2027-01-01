//! Turun sonunda, yanıtta gösterilmek istenen dosya ve blokların gerçekten görünüp görünmeyeceğine bakar.
//!
//! Yerel modeller en çok var olmayan ya da Minus klasörünün dışında kalan yolu yazar ve kullanıcı kırık kart görür.
//! Sorun varsa modele ne yapacağını söyleyen kısa bir ileti döner; model çağrısı ve ekran kartı gerekmez.

use crate::server::media_api::{ext_of, locate, media_type};
use crate::server::{AppState, with_db_write};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

const MAX_ITEMS: usize = 40;
const CHARTS: [&str; 12] = ["bar", "column", "hbar", "line", "area", "pie", "donut", "doughnut", "scatter", "stacked", "point", "horizontal"];

/// `Draft::settle` sonucu.
pub(super) struct Settled {
    /// Ekrandaki metin değiştiyse arayüze gidecek olay.
    pub(super) event: Option<Value>,
    /// Arada araç çalışmadıysa satır geçmişten çıkar; son yanıtın başına gelecek metin budur.
    pub(super) head: Option<String>,
}

/// Yanıtta gösterilmek istenen tek şey: `![Ad](yol)` ya da chart, compare, gallery bloğu.
#[derive(Clone, Debug)]
struct Shown {
    /// `image`, `chart`, `compare` ya da `gallery`.
    kind: String,
    name: String,
    /// Metindeki yeri.
    at: Range<usize>,
    problems: Vec<String>,
}

/// Görünmeyen içerik yüzünden modele geri gönderilen yanıt.
pub(super) struct Draft {
    text: String,
    /// Modele giden ileti.
    pub(super) message: String,
    shown: Vec<Shown>,
}

/// Yanıtta görünmeyecek içerik varsa yanıtı ve modele gidecek iletiyi verir; sorun yoksa `None`.
pub(super) fn check(root: &Path, sid: &str, text: &str) -> Option<Draft> {
    let shown = find_shown(root, sid, text);
    let mut problems: Vec<&str> = Vec::new();
    for line in shown.iter().flat_map(|s| &s.problems) {
        if problems.len() < 8 && !problems.contains(&line.as_str()) {
            problems.push(line);
        }
    }
    let message = (!problems.is_empty()).then(|| {
        format!(
            "[GÖSTERİLEMEDİ] Yanıtındaki şu içerik kullanıcıya görünmüyor:\n{}\nDosya başka yerdeyse sohbet klasörüne kopyala, yoksa oluştur ya da doğru yolunu bul. Sonra yalnız bu içeriği doğru biçimde yeniden yaz; yanıtın kalanını tekrarlama. Gösterilemiyorsa bunu kullanıcıya bir cümleyle söyle.",
            problems.join("\n")
        )
    })?;
    Some(Draft { text: text.to_string(), message, shown })
}

impl Draft {
    /// Model düzeltmeyi yazdıktan sonra ilk yanıttan kalması gereken metin. `later` ondan sonra yazdıklarıdır.
    /// Yerine çalışanı gelen bozuk içerik çıkarılır, yerine bir şey gelmeyen kalır. Model yanıtı baştan yazdıysa ilk
    /// yanıtın tamamı gereksizdir ve boş metin döner.
    fn mended(&self, root: &Path, sid: &str, later: &str) -> String {
        let works = |s: &&Shown| s.problems.is_empty();
        let already: Vec<&str> = self.shown.iter().filter(works).map(|s| s.name.as_str()).collect();
        let later_shown = find_shown(root, sid, later);
        let mut broken: Vec<&Shown> = self.shown.iter().filter(|s| !works(s)).collect();
        let mut fixed: Vec<&Shown> = later_shown.iter().filter(works).filter(|s| !already.contains(&s.name.as_str())).collect();
        let mut cut: Vec<Range<usize>> = Vec::new();
        // Önce aynı adı taşıyan, sonra aynı türden olan, en son sıradaki.
        let matches: [fn(&Shown, &Shown) -> bool; 3] = [|a, b| a.name == b.name, |a, b| a.kind == b.kind, |_, _| true];
        for same in matches {
            fixed.retain(|new| match broken.iter().position(|old| same(old, new)) {
                Some(i) => {
                    cut.push(broken.remove(i).at.clone());
                    false
                }
                None => true,
            });
        }

        let prose = |text: &str, shown: &[Shown]| without(text, shown.iter().map(|s| s.at.clone()).collect());
        let again = prose(later, &later_shown);
        let again: HashSet<&str> = again.lines().map(str::trim).collect();
        let (mut total, mut repeated) = (0, 0);
        for line in prose(&self.text, &self.shown).lines().map(str::trim).filter(|l| l.chars().count() >= 8) {
            total += line.len();
            repeated += if again.contains(line) { line.len() } else { 0 };
        }
        if total > 0 && repeated * 10 >= total * 8 {
            return String::new();
        }
        if cut.is_empty() { self.text.clone() } else { without(&self.text, cut) }
    }

    /// Geri gönderilen yanıtı, `history` içindeki satırını ve diskteki kaydını son hâline getirir. `last` modelin ondan
    /// sonraki son sözüdür; düzeltme yarım kaldıysa (`finished` yanlış) ilk yanıta dokunulmaz.
    pub(super) async fn settle(self, state: &AppState, sid: &str, history: &mut Vec<Value>, row: usize, last: &str, finished: bool) -> Settled {
        let said = history[row + 1..].iter().filter(|m| m["role"] == "assistant").filter_map(|m| m["content"].as_str());
        let later = said.chain([last]).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n\n");
        let fixed = finished && !later.is_empty();
        let alone = row + 1 == history.len();
        let (root, db, sid, before) = (state.paths.root.clone(), state.paths.session_db.clone(), sid.to_string(), self.text.clone());
        let text = tokio::task::spawn_blocking(move || {
            let text = if fixed { self.mended(&root, &sid, &later) } else { self.text.clone() };
            self.settle_row(&db, &sid, if alone { "" } else { &text });
            text
        })
        .await
        .unwrap_or_else(|_| before.clone());
        if alone || text.is_empty() {
            history.remove(row);
        } else {
            history[row]["content"] = json!(text);
        }
        let event = (text != before).then(|| json!({ "type": "answer_mended", "from": before, "to": text }));
        Settled { event, head: alone.then_some(text) }
    }

    /// Yanıt geri gönderilirken kaydedilen satırı son hâline getirir; boş metin satırı siler.
    fn settle_row(&self, session_db: &Path, sid: &str, text: &str) {
        let settled = with_db_write(session_db, |conn| {
            let row = "id = (SELECT id FROM session_items WHERE session_id = ?1 AND json_extract(message_json, '$.role') = 'assistant'
                       AND json_extract(message_json, '$.tool_calls') IS NULL AND json_extract(message_json, '$.content') = ?2 ORDER BY position DESC LIMIT 1)";
            if text.is_empty() {
                conn.execute(&format!("DELETE FROM session_items WHERE {row}"), params![sid, self.text])
            } else {
                conn.execute(&format!("UPDATE session_items SET message_json = json_set(message_json, '$.content', ?3) WHERE {row}"), params![sid, self.text, text])
            }
        });
        if let Err(e) = settled {
            eprintln!("[minus] düzeltilen yanıt kaydedilemedi (sid={sid}): {e}");
        }
    }
}

/// Verilen yerleri metinden çıkarır; geriye yalnız madde imi ya da boşluk kalan satır da gider.
fn without(text: &str, mut cut: Vec<Range<usize>>) -> String {
    cut.sort_by_key(|r| r.start);
    let (mut out, mut lines_cut, mut from) = (String::new(), HashSet::new(), 0);
    for r in cut {
        out.push_str(&text[from..r.start]);
        lines_cut.insert(out.matches('\n').count());
        from = r.end;
    }
    out.push_str(&text[from..]);
    let mut kept: Vec<&str> = Vec::new();
    for (i, line) in out.lines().enumerate() {
        let gone = lines_cut.contains(&i) && !line.chars().any(char::is_alphanumeric);
        let second_blank = line.trim().is_empty() && kept.last().is_none_or(|l| l.trim().is_empty());
        if !gone && !(second_blank && !lines_cut.is_empty()) {
            kept.push(line);
        }
    }
    kept.join("\n").trim().to_string()
}

/// Metinde gösterilmek istenen her şey, yazıldığı sırayla.
fn find_shown(root: &Path, sid: &str, text: &str) -> Vec<Shown> {
    let (prose, blocks) = split_fences(text);
    let missing = |path: &str| -> Option<String> {
        let path = clean_path(path);
        let shown = !path.contains("://") && !path.starts_with("data:") && media_type(&ext_of(Path::new(&path))).is_some();
        if !shown {
            return None;
        }
        locate(root, Some(sid), &path).err().map(|(_, why)| format!("- {path}: {why}"))
    };
    let name = |path: &str| {
        let path = clean_path(path);
        minus_core::fold_tr_lower(path.rsplit(['/', '\\']).next().unwrap_or(&path))
    };
    let mut out: Vec<Shown> = image_links(&prose)
        .into_iter()
        .take(MAX_ITEMS)
        .map(|(path, at)| Shown { kind: "image".into(), name: name(&path), at, problems: missing(&path).into_iter().collect() })
        .collect();
    for (lang, body, at) in blocks.into_iter().take(MAX_ITEMS) {
        let (title, problems) = match lang.as_str() {
            "chart" => match body.lines().find_map(|l| l.trim().strip_prefix("file:")) {
                Some(path) => (name(path), missing(path).into_iter().collect()),
                None => (body.trim().to_string(), chart_problem(&body).map(|why| format!("- chart: {why}")).into_iter().collect()),
            },
            "compare" | "gallery" => {
                let paths: Vec<String> = body.lines().filter_map(line_path).collect();
                let few = (paths.len() < 2).then(|| format!("- {lang}: en az iki resim yolu gerekir, her satıra bir tane (`Önce: a.png`)."));
                (body.trim().to_string(), few.into_iter().chain(paths.iter().filter_map(|p| missing(p))).collect())
            }
            _ => continue,
        };
        out.push(Shown { kind: lang, name: title, at, problems });
    }
    out.sort_by_key(|s| s.at.start);
    out
}

/// Kod bloğunun dili, içi ve metindeki yeri.
type Block = (String, String, Range<usize>);

/// Düz yazı ile ``` bloklarını ayırır. Satır içi kod da atılır: orada yol gösterilmez, anlatılır. Atılan yerler boşlukla
/// dolar, böylece düz yazıdaki yerler asıl metindekilerle aynı kalır.
fn split_fences(text: &str) -> (String, Vec<Block>) {
    let (mut prose, mut blocks) = (String::with_capacity(text.len()), Vec::new());
    let blank = |out: &mut String, len: usize| out.extend(std::iter::repeat_n(' ', len));
    let mut open: Option<(char, usize, String, String, usize)> = None;
    let mut at = 0;
    for whole in text.split_inclusive('\n') {
        let line = whole.trim_end_matches(['\n', '\r']);
        let trimmed = line.trim_start();
        let mark = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')).unwrap_or(' ');
        let run = trimmed.chars().take_while(|c| *c == mark).count();
        match open.take() {
            Some((m, n, lang, body, start)) if m == mark && run >= n && trimmed[run..].trim().is_empty() => {
                blocks.push((lang, body, start..at + line.len()));
                blank(&mut prose, line.len());
            }
            Some((m, n, lang, mut body, start)) => {
                body.push_str(line);
                body.push('\n');
                open = Some((m, n, lang, body, start));
                blank(&mut prose, line.len());
            }
            None if mark != ' ' && run >= 3 => {
                let lang = trimmed[run..].split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
                open = Some((mark, run, lang, String::new(), at + line.len() - trimmed.len()));
                blank(&mut prose, line.len());
            }
            None => {
                let parts: Vec<&str> = line.split('`').collect();
                let even = parts.len() % 2 == 1;
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        prose.push(' ');
                    }
                    if !even || i % 2 == 0 {
                        prose.push_str(part);
                    } else {
                        blank(&mut prose, part.len());
                    }
                }
            }
        }
        prose.push_str(&whole[line.len()..]);
        at += whole.len();
    }
    (prose, blocks)
}

/// `![Ad](yol)` yazımlarındaki yollar ve yazımın yeri. Yolda boşluk ve parantez olabilir: adres, uzantıdan sonraki ilk
/// `)` ile biter.
fn image_links(prose: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    let mut base = 0;
    for line in prose.split_inclusive('\n') {
        let here = |rest: &str| base + line.len() - rest.len();
        let mut rest = line;
        while let Some(at) = rest.find("![") {
            let start = here(&rest[at..]);
            rest = &rest[at + 2..];
            let Some(mid) = rest.find("](") else { break };
            rest = &rest[mid + 2..];
            if let Some(inner) = rest.strip_prefix('<') {
                let Some(end) = inner.find('>') else { break };
                let path = inner[..end].to_string();
                rest = &inner[end + 1..];
                rest = rest.find(')').map_or(rest, |close| &rest[close + 1..]);
                out.push((path, start..here(rest)));
                continue;
            }
            let ends: Vec<usize> = rest.match_indices(')').map(|(i, _)| i).collect();
            let stop = rest.find("![").unwrap_or(rest.len());
            let known = |i: &usize| media_type(&ext_of(Path::new(&clean_path(&rest[..*i])))).is_some();
            let Some(end) = ends.iter().copied().filter(|i| *i < stop).find(known).or(ends.first().copied()) else { break };
            let path = rest[..end].to_string();
            rest = &rest[end + 1..];
            out.push((path, start..here(rest)));
        }
        base += line.len();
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
    if let Some((path, _)) = image_links(line).into_iter().next() {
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
            check(&self.0, "abc-1", text).map(|d| d.message)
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
    fn only_what_was_fixed_leaves_the_first_answer() {
        let f = Folder::new("onarim");
        let good = "![Gün](gün batımı.png)";
        for (first, later, left) in [
            // Yerine gelen çalışıyorsa bozuk olan gider; satırda başka söz varsa o kalır.
            ("Bak:\n\n![Gün](yok.png)\n\nAkşam çekildi.", good, "Bak:\n\nAkşam çekildi."),
            ("- ![Gün](yok.png)\n- İkinci madde", good, "- İkinci madde"),
            ("Yazımı `![a](yok.png)` gibidir ![a](yok.png) ve güzeldir.", good, "Yazımı `![a](yok.png)` gibidir  ve güzeldir."),
            ("Özet böyle.\n```chart\nbar: Boş\n```\nSon söz.", "```chart\nbar: Dolu\nAy,Adet\nOca,3\n```", "Özet böyle.\nSon söz."),
            // Yerine bir şey gelmediyse hiçbir şey silinmez.
            ("Bak: ![Gün](yok.png)", "Bu dosyayı bulamadım.", "Bak: ![Gün](yok.png)"),
            ("Bak: ![Gün](yok.png)", "Yeniden: ![Gün](yok.png)", "Bak: ![Gün](yok.png)"),
            // İki bozuktan yalnız biri düzeldi: adı tutan gider.
            ("İlki ![A](bir.png) ikincisi ![B](eski/gün batımı.png)", good, "İlki ![A](bir.png) ikincisi"),
            // Zaten çalışan resmi yinelemek, bozuk olanı düzeltmek değildir.
            ("![Gün](medya/gün batımı.png) ve ![B](yok.png)", good, "![Gün](medya/gün batımı.png) ve ![B](yok.png)"),
            // Yanıtı baştan yazdıysa ilki gereksizdir.
            ("Gün batımı fotoğrafı burada.\n![Gün](yok.png)\nAkşam sekizde çekildi.", "Gün batımı fotoğrafı burada.\n![Gün](gün batımı.png)\nAkşam sekizde çekildi.", ""),
        ] {
            let draft = check(&f.0, "abc-1", first).expect(first);
            assert_eq!(draft.mended(&f.0, "abc-1", later), left, "{first}\n-> {later}");
        }
    }

    #[test]
    fn places_match_the_text_in_any_shape() {
        let f = Folder::new("yerler");
        for text in ["", "```", "![", "![a](", "![a](<b", "ğ`ü`![ş](yok.png)ı\r\n~~~chart\r\nbar: ğ\r\n~~~\r\n![İ](<yok (1).png>) son", "  ```chart\n  bar: a\n  ```"] {
            for s in find_shown(&f.0, "abc-1", text) {
                let raw = &text[s.at.clone()];
                assert!(raw.starts_with("![") && raw.ends_with(')') || raw.starts_with(['`', '~']) && raw.ends_with(['`', '~']), "{raw:?}");
            }
        }
        assert_eq!(find_shown(&f.0, "abc-1", "ğ`ü`![ş](yok.png)ı\r\n~~~chart\r\nbar: ğ\r\n~~~\r\n![İ](<yok (1).png>) son").len(), 3);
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
