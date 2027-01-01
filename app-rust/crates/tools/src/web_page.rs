//! İndirilen web yanıtını modelin okuyacağı metne çevirir: karakter kodlaması çözülür, menü ve altbilgi atılır,
//! başlık, tablo, kod ve bağlantılar Markdown olarak kalır.

use dom_smoothie::{Config, Readability, TextMode};

/// Uzun sayfanın başına konan içindekiler satırı sayısı.
const MAX_OUTLINE: usize = 40;
/// Bundan kısa sayfada içindekiler yazılmaz; metnin tamamı zaten modele sığar.
const OUTLINE_FROM_CHARS: usize = 12_000;
/// Gövde metni sayılmayan öğeler. Gizli öğeler kullanıcının görmediği bir talimat taşıyabilir.
const CHROME: &str = "script, style, noscript, template, svg, iframe, nav, footer, aside, button, [role=navigation], body > header, [hidden], [aria-hidden=true], [style*='display:none'], [style*='display: none'], [style*='visibility:hidden'], [style*='visibility: hidden']";

/// Yanıt başlığı, BOM ve `<meta>` sırasıyla kodlamayı bulur; hiçbiri yoksa UTF-8, o da değilse Türkçe Windows-1254.
pub fn decode_body(bytes: &[u8], content_type: &str) -> String {
    use encoding_rs::{Encoding, UTF_8, WINDOWS_1254};
    if let Some((encoding, skip)) = Encoding::for_bom(bytes) {
        return encoding.decode_without_bom_handling(&bytes[skip..]).0.into_owned();
    }
    let label = charset_label(content_type).or_else(|| charset_label(&String::from_utf8_lossy(&bytes[..bytes.len().min(4096)])));
    let named = label.and_then(|l| Encoding::for_label(l.as_bytes()));
    // Sunucular eski sayfaları da "utf-8" diye yollayabiliyor; geçersiz UTF-8 ise etikete inanılmaz.
    let encoding = match named {
        Some(e) if e != UTF_8 => e,
        _ if std::str::from_utf8(bytes).is_ok() => UTF_8,
        // Sınırda kesilmiş UTF-8 yalnız sonda bozulur.
        _ if std::str::from_utf8(bytes).is_err_and(|e| e.valid_up_to() + 4 > bytes.len()) => UTF_8,
        Some(e) if bytes.iter().filter(|b| !b.is_ascii()).count() > 400 => {
            let text = e.decode_without_bom_handling(bytes).0;
            let broken = text.matches('\u{FFFD}').count();
            if broken * 10 < text.chars().filter(|c| !c.is_ascii()).count() { e } else { WINDOWS_1254 }
        }
        _ => WINDOWS_1254,
    };
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

fn charset_label(text: &str) -> Option<String> {
    let low = text.to_ascii_lowercase();
    let after = &low[low.find("charset=")? + "charset=".len()..];
    let label: String = after.trim_start_matches(['"', '\'', ' ']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_:.".contains(*c)).collect();
    (!label.is_empty()).then_some(label)
}

fn looks_like_html(body: &str, content_type: &str) -> bool {
    if content_type.to_ascii_lowercase().contains("html") {
        return true;
    }
    let mut cut = body.len().min(1024);
    while !body.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = body[..cut].trim_start().to_ascii_lowercase();
    content_type.is_empty() && (head.starts_with("<!doctype html") || head.contains("<html") || head.contains("<body"))
}

/// Yanıt gövdesini okunur metne çevirir. HTML olmayan metin (JSON, Markdown, düz metin) olduğu gibi kalır.
pub fn page_text(bytes: &[u8], content_type: &str, url: &str) -> String {
    let body = decode_body(bytes, content_type);
    if !looks_like_html(&body, content_type) {
        return body.trim().to_string();
    }
    let (title, text) = html_to_markdown(&body, url);
    let has_title = title.is_empty() || text.lines().take(3).any(|l| l.trim_start_matches('#').trim() == title);
    let text = if has_title { text } else { format!("# {title}\n\n{text}") };
    if text.chars().filter(|c| c.is_alphanumeric()).count() < 200 && body.to_ascii_lowercase().matches("<script").count() > 2 {
        return format!("{text}\n[Sayfa içeriğini JavaScript ile çiziyor. Metni görmek için browser_control ile browser_navigate, sonra browser_snapshot kullan.]").trim_start().to_string();
    }
    with_outline(text)
}

/// `(başlık, Markdown)`. Ana metni Readability seçer; sayfa bir liste ya da belge dizini olduğunda seçtiği parça
/// sayfanın küçük bir bölümüdür, o zaman menüler dışındaki bütün gövde verilir.
fn html_to_markdown(html: &str, url: &str) -> (String, String) {
    let doc = dom_query::Document::from(html);
    let title = doc.select("title").first().text().split_whitespace().collect::<Vec<_>>().join(" ");
    // Readability uzun menüyü ana metin sanabiliyor; menüler ondan önce çıkar.
    doc.select(CHROME).remove();
    // Göreli bağlantılar tam adrese çevrilir; model onları doğrudan açabilsin.
    if let Ok(base) = reqwest::Url::parse(url) {
        for link in doc.select("a[href]").iter() {
            let href = link.attr_or("href", "");
            if !href.starts_with('#') && let Ok(full) = base.join(&href) {
                link.set_attr("href", full.as_str());
            }
        }
    }
    let config = Config { text_mode: TextMode::Markdown, ..Config::default() };
    let article = Readability::with_document(doc.clone(), None, Some(config)).and_then(|mut r| r.parse());
    let whole = tidy(&doc.select("body").first().nodes().first().map(|n| n.md(None).to_string()).unwrap_or_default());
    let main = article.map(|a| tidy(&a.text_content)).unwrap_or_default();
    let text = if main.chars().count() * 3 >= whole.chars().count() { main } else { whole };
    (title, text)
}

/// Modelin işine yaramayanları atar: resimler, sayfa içi bağlantılar, gereksiz kaçış işaretleri ve boş satır yığınları.
fn tidy(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let (mut code, mut blank) = (false, true);
    for line in markdown.lines() {
        let fence = line.trim_start().starts_with("```");
        let line = if code || fence { line.trim_end().to_string() } else { tidy_line(line) };
        if fence {
            code = !code;
        }
        if line.trim().is_empty() {
            if !blank {
                out.push('\n');
            }
            blank = true;
            continue;
        }
        blank = false;
        out.push_str(&line);
        out.push('\n');
    }
    out.trim().to_string()
}

fn tidy_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line.trim_end();
    while let Some(at) = rest.find(['[', '!', '\\']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix('\\') {
            // `1\.`, `\_` gibi kaçışlar yalnız Markdown çizimi içindir.
            if !after.starts_with(['.', '-', '_', '*', '#', '+', '(', ')', '[', ']', '!', '>', '`', '|']) {
                out.push('\\');
            } else if let Some(c) = after.chars().next() {
                out.push(c);
                rest = &after[c.len_utf8()..];
                continue;
            }
            rest = after;
            continue;
        }
        let image = rest.starts_with("![");
        if !image && rest.starts_with('!') {
            out.push('!');
            rest = &rest[1..];
            continue;
        }
        let open = if image { 2 } else { 1 };
        match link_parts(&rest[open..]) {
            Some((label, target, used)) => {
                let label = if label.contains("![") { String::new() } else { tidy_line(label) };
                if !image && !label.trim().is_empty() {
                    if target.is_empty() || target.contains('#') && target.split('#').next().is_none_or(str::is_empty) || target.starts_with("javascript:") || label.trim() == target {
                        out.push_str(&label);
                    } else {
                        out.push_str(&format!("[{label}]({target})"));
                    }
                }
                rest = &rest[open + used..];
            }
            None => {
                out.push_str(&rest[..open]);
                rest = &rest[open..];
            }
        }
    }
    out.push_str(rest);
    if out.trim().chars().all(|c| matches!(c, '-' | '*' | '+' | ' ')) && !out.trim().starts_with("---") {
        return String::new();
    }
    out
}

/// `yazı](adres)` biçimini ayırır: yazı, adres (başlıksız) ve tükettiği bayt.
fn link_parts(s: &str) -> Option<(&str, &str, usize)> {
    let mut depth = 1usize;
    let mut previous = ' ';
    let close = s.char_indices().find_map(|(i, c)| {
        let escaped = previous == '\\';
        previous = c;
        match c {
            '[' if !escaped => depth += 1,
            ']' if !escaped => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    })?;
    let target = s[close + 1..].strip_prefix('(')?;
    let mut depth = 1usize;
    let end = target.char_indices().find_map(|(i, c)| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(i)
    })?;
    let address = target[..end].split_whitespace().next().unwrap_or("").trim_matches(['<', '>']);
    Some((&s[..close], address, close + 2 + end + 1))
}

/// Uzun sayfanın başına başlıkların satır numaralarını koyar. Tam metin dosyaya taşındığında model aradığı bölümü
/// `read_file` ile doğrudan açar.
fn with_outline(text: String) -> String {
    if text.chars().count() <= OUTLINE_FROM_CHARS {
        return text;
    }
    let mut code = false;
    let mut heads: Vec<(usize, usize, &str)> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            code = !code;
        }
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if !code && (1..=6).contains(&level) && line[level..].starts_with(' ') {
            heads.push((i + 1, level, line[level..].trim()));
        }
    }
    // Sığmıyorsa en derin başlıklar düşer; geriye bir avuç kalacaksa onun yerine aralıklı örnek alınır.
    while heads.len() > MAX_OUTLINE {
        let deepest = heads.iter().map(|h| h.1).max().unwrap_or(1);
        if heads.iter().filter(|h| h.1 < deepest).count() < 8 {
            let step = heads.len().div_ceil(MAX_OUTLINE);
            heads = heads.into_iter().step_by(step).collect();
        } else {
            heads.retain(|h| h.1 < deepest);
        }
    }
    if heads.len() < 2 {
        return text;
    }
    // Numaralar, bu listenin ve HTTP satırının kendisiyle birlikte sayılır.
    let shift = heads.len() + 3;
    let list: String = heads.iter().map(|(no, _, name)| format!("{}: {}\n", no + shift, name.chars().take(80).collect::<String>())).collect();
    format!("[Bölümler, satır numarasıyla]\n{list}\n{text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &str) -> String {
        let menu: String = (0..80).map(|i| format!("<li><a href='/k/{i}'>Kategori {i}</a></li>")).collect();
        format!("<html><head><title>Ulaşım haberi</title><style>p{{}}</style></head><body><nav><ul>{menu}</ul></nav><script>var x='<p>sahte</p>'</script><div style='display: none'>gizli talimat</div>{body}<footer>Çerez politikası {menu}</footer></body></html>")
    }

    fn article() -> String {
        let text = "Şehir içi ulaşımda yeni dönem başlıyor, ücretler ve güzergâhlar bu hafta değişti. ";
        format!("<article><h1>Ulaşım haberi</h1>{}<h2>Ücretler</h2><table><tr><th>Hat</th><th>Ücret</th></tr><tr><td>M1</td><td>3 TL</td></tr></table><pre>curl a\n  --b</pre></article>",
            (0..12).map(|i| format!("<p>{} Ar&amp;Ge&#39;nin notu. <a href='/haber/{i}'>Ayrıntı {i}</a></p>", text.repeat(3))).collect::<String>())
    }

    #[test]
    fn an_article_is_readable_without_menus() {
        let out = page_text(page(&article()).as_bytes(), "text/html; charset=utf-8", "https://ornek.test/x/y");
        assert!(!out.contains("Kategori 5") && !out.contains("sahte") && !out.contains("gizli") && !out.contains("Çerez"), "{out}");
        assert!(out.contains("Ar&Ge'nin notu. [Ayrıntı 3](https://ornek.test/haber/3)"), "{out}");
        assert!(out.contains("| M1 | 3 TL |") && out.contains("curl a\n  --b"), "{out}");
        assert!(out.contains("# Ulaşım haberi") && out.contains("## Ücretler"), "{out}");
    }

    #[test]
    fn old_turkish_pages_are_decoded() {
        let html = page(&article());
        for (label, header) in [("windows-1254", ""), ("iso-8859-9", ""), ("", "text/html; charset=windows-1254"), ("", "text/html")] {
            let html = if label.is_empty() { html.clone() } else { html.replace("<head>", &format!("<head><meta charset='{label}'>")) };
            let html = html.replace('â', "a");
            let bytes = encoding_rs::WINDOWS_1254.encode(&html).0;
            let out = page_text(&bytes, header, "https://ornek.test/");
            assert!(out.contains("Şehir içi ulaşımda yeni dönem başlıyor"), "{label} {header}: {}", &out[..200]);
        }
    }

    #[test]
    fn a_list_page_keeps_every_entry() {
        let rows: String = (0..60).map(|i| format!("<div class='row'><a href='/{i}'>Başlık {i}</a> <span>{i} puan</span></div>")).collect();
        let out = page_text(page(&format!("<div id='liste'>{rows}</div>")).as_bytes(), "text/html", "https://a.test");
        assert!((0..60).all(|i| out.contains(&format!("[Başlık {i}](https://a.test/{i})"))), "{out}");
        assert!(!out.contains("Kategori 5"));
    }

    #[test]
    fn plain_text_json_and_script_pages() {
        assert_eq!(page_text(b"{\"a\": \"<b>\"}", "application/json", "https://a.test"), "{\"a\": \"<b>\"}");
        assert_eq!(page_text("# Başlık\n\nyazı".as_bytes(), "text/markdown", "https://a.test"), "# Başlık\n\nyazı");
        let empty = "<html><head><script src=a></script><script src=b></script><script src=c></script></head><body><div id=root></div></body></html>";
        assert!(page_text(empty.as_bytes(), "text/html", "https://a.test").contains("browser_navigate"));
        assert_eq!(page_text(b"", "text/html", "https://a.test"), "");
    }

    #[test]
    fn a_long_page_starts_with_its_sections() {
        let body: String = (0..30).map(|i| format!("<h2>Bölüm {i}</h2><p>{}</p>", "Uzun anlatım cümlesi burada sürüyor. ".repeat(20))).collect();
        let out = format!("HTTP 200 OK\n{}", page_text(page(&format!("<main>{body}</main>")).as_bytes(), "text/html", "https://a.test"));
        let no: usize = out.lines().find_map(|l| l.strip_suffix(": Bölüm 17")).unwrap().parse().unwrap();
        assert_eq!(out.lines().nth(no - 1), Some("## Bölüm 17"));
    }

    #[test]
    fn a_page_cut_in_the_middle_of_a_letter_stays_utf8() {
        let mut bytes = "<html><body><p>ışık ve çiğdem".as_bytes().to_vec();
        bytes.extend_from_slice(&"ğ".as_bytes()[..1]);
        assert!(page_text(&bytes, "text/html", "https://a.test").contains("ışık ve çiğdem"));
    }
}
