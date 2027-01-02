//! Araç çıktısının modele giden kısmını bağlam bütçesine göre sığdırır.
//! Kaynağı zaten diskte olan okumalar satır sınırında sayfalanır; diğer büyük çıktılar dosyaya taşınır.

use minus_core::tool_names as tool;
use crate::context::offload_large_tool_output_with;
use std::path::PathBuf;

/// Bir turdaki tüm araç çıktılarının, kalan bağlamın en fazla dörtte birini kullanmasına izin verilir.
const ROUND_SHARE_PCT: u64 = 25;
const CHARS_PER_TOKEN: u64 = 3;
const FALLBACK_CTX_TOKENS: u64 = 32_768;
const MIN_CALL_CHARS: usize = 4_000;
/// Dar bağlamda dosyayı onlarca küçük sayfaya bölmemek için bir turdaki okumaların toplam tabanı.
const MIN_READ_ROUND_CHARS: usize = 10_000;
const MAX_READ_CHARS: usize = 32_000;
const MAX_OTHER_CHARS: usize = 16_000;

fn is_source_read(tool: &str) -> bool {
    matches!(tool, tool::READ_FILE | tool::READ_SKILL | "note_read")
}

/// Tek araç çağrısının bağlama yazabileceği azami karakter.
pub fn call_char_budget(tool: &str, ctx_size: u64, ctx_usage_pct: u64, calls_in_round: usize) -> usize {
    let ctx = if ctx_size > 0 { ctx_size } else { FALLBACK_CTX_TOKENS };
    let free = ctx * 100u64.saturating_sub(ctx_usage_pct.min(100)) / 100;
    let round = (free * ROUND_SHARE_PCT / 100 * CHARS_PER_TOKEN) as usize;
    let calls = calls_in_round.max(1);
    let (floor, cap) = if is_source_read(tool) {
        (MIN_CALL_CHARS.max(MIN_READ_ROUND_CHARS / calls), MAX_READ_CHARS)
    } else {
        (MIN_CALL_CHARS, MAX_OTHER_CHARS)
    };
    (round / calls).clamp(floor, cap)
}

/// `(modele giden metin, varsa tam çıktının dosya yolu)` döner.
pub fn fit_tool_output(tool: &str, call_id: &str, raw: &str, budget: usize) -> (String, Option<PathBuf>) {
    if raw.chars().count() <= budget {
        return (raw.to_string(), None);
    }
    if is_source_read(tool) {
        return (paginate(raw, budget), None);
    }
    // Derleme/test çıktısında sonuç ve hatalar sonda olur; arama/liste çıktısında baş daha değerlidir.
    let tail_heavy = matches!(tool, tool::POWERSHELL | "shell" | tool::VIEW_BACKGROUND_JOB);
    offload_large_tool_output_with(tool, call_id, raw, budget, |safe| head_tail_lines(safe, budget, tail_heavy))
}

fn byte_at_char(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map(|(i, _)| i).unwrap_or(s.len())
}

fn head_tail_lines(s: &str, budget: usize, tail_heavy: bool) -> String {
    let total = s.chars().count();
    if total <= budget {
        return s.to_string();
    }
    let head_chars = if tail_heavy { budget / 4 } else { budget * 3 / 4 };
    let head_cut = byte_at_char(s, head_chars);
    let tail_cut = byte_at_char(s, total - (budget - head_chars));
    // Çok uzun tek satırlarda satır sınırı aramak içeriği yutmasın diye yalnızca yakın sınırlar kabul edilir.
    let head = match s[..head_cut].rfind('\n') {
        Some(i) if i * 2 >= head_cut => &s[..i],
        _ => &s[..head_cut],
    };
    let tail = match s[tail_cut..].find('\n') {
        Some(i) if i * 2 <= s.len() - tail_cut => &s[tail_cut + i + 1..],
        _ => &s[tail_cut..],
    };
    let skipped = s.lines().count().saturating_sub(head.lines().count() + tail.lines().count());
    format!("{head}\n...[{skipped} satır atlandı]...\n{tail}")
}

/// `[Satır a..b / Toplam N]` başlığını okur.
fn parse_header(raw: &str) -> Option<(usize, usize)> {
    let rest = raw.strip_prefix("[Satır ").or_else(|| raw.strip_prefix("[PDF Satır "))?;
    let (range, rest) = rest.split_once(" / Toplam ")?;
    let start = range.split("..").next()?.trim().parse().ok()?;
    let total = rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    Some((start, total))
}

fn paginate(raw: &str, budget: usize) -> String {
    let (start, total, body) = match parse_header(raw) {
        Some((s, t)) => (s, t, raw.split_once('\n').map(|(_, b)| b).unwrap_or("")),
        None => {
            // Araç kendi üst sınırında kestiyse gerçek toplam satır sayısı kuyruktaki nottadır.
            let noted = raw
                .rfind("Toplam ")
                .filter(|_| raw.contains("[KESİLDİ"))
                .and_then(|i| raw[i + "Toplam ".len()..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
            (1, noted.unwrap_or_else(|| raw.lines().count()), raw)
        }
    };
    let cut = byte_at_char(body, budget);
    let (page, cut_line) = match body[..cut].rfind('\n') {
        Some(i) => (&body[..i], ""),
        // Satırın kalanı sonraki sayfada da gelmeyecek; model bunu bilmeli.
        None => (&body[..cut], "\n[KESİLDİ: çok uzun satır; kalanı için search_files kullan.]"),
    };
    let last = start + page.lines().count().max(1) - 1;
    if last >= total {
        return format!("[Satır {start}..{last} / Toplam {total}]\n{page}\n[KESİLDİ: çok uzun satır; içinde aramak için search_files kullan.]");
    }
    format!(
        "[Satır {start}..{last} / Toplam {total}]\n{page}{cut_line}\n[DEVAMI VAR: kalan için start_line={} ver. Belirli bir yer arıyorsan önce search_files kullan.]",
        last + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_long_line_is_announced_even_when_more_lines_follow() {
        let raw = format!("{}\nikinci\nüçüncü", "x".repeat(20_000));
        let (out, _) = fit_tool_output("read_file", "c", &raw, 4_000);
        assert!(out.contains("KESİLDİ: çok uzun satır") && out.contains("start_line=2"), "{}", &out[out.len() - 200..]);
        let normal = "kısa satır\n".repeat(2_000);
        assert!(!fit_tool_output("read_file", "c", &normal, 4_000).0.contains("KESİLDİ"));
    }

    #[test]
    fn budget_scales_with_free_context_and_parallel_calls() {
        assert_eq!(call_char_budget("read_file", 160_000, 10, 1), MAX_READ_CHARS);
        assert_eq!(call_char_budget("powershell", 160_000, 10, 1), MAX_OTHER_CHARS);
        let four = call_char_budget("read_file", 160_000, 10, 8);
        assert!(four < MAX_READ_CHARS && four > MIN_CALL_CHARS, "{four}");
        assert_eq!(call_char_budget("read_file", 160_000, 99, 4), MIN_CALL_CHARS);
        assert_eq!(call_char_budget("read_file", 32_768, 80, 1), MIN_READ_ROUND_CHARS);
        assert_eq!(call_char_budget("powershell", 32_768, 80, 1), 4_914);
    }

    #[test]
    fn reads_are_paged_on_line_boundaries_without_gaps() {
        let all: Vec<String> = (1..=500).map(|i| format!("{i}: satır içeriği {i}")).collect();
        let mut next = 1usize;
        let mut seen = Vec::new();
        for _ in 0..50 {
            let raw = format!("[Satır {next}..500 / Toplam 500]\n{}\n", all[next - 1..].join("\n"));
            let (out, path) = fit_tool_output("read_file", "c", &raw, 4_000);
            assert!(path.is_none());
            seen.extend(out.lines().filter(|l| l.contains("satır içeriği")).map(String::from));
            match out.rsplit_once("start_line=") {
                Some((_, r)) => next = r.split(' ').next().unwrap().parse().unwrap(),
                None => break,
            }
        }
        assert_eq!(seen, all);
    }

    #[test]
    fn unnumbered_full_read_reports_real_total() {
        let raw = format!("{}\n\n[KESİLDİ: ... Toplam 9000 satır / 1 karakter]", "x\n".repeat(5000));
        let (out, _) = fit_tool_output("read_file", "c", &raw, 4_000);
        assert!(out.starts_with("[Satır 1..2000 / Toplam 9000]"), "{}", &out[..60]);
    }

    #[test]
    fn shell_output_keeps_the_end_and_spills_full_text() {
        let raw = (0..2000).map(|i| format!("Compiling crate_{i}")).collect::<Vec<_>>().join("\n") + "\nerror: SON_HATA";
        let (out, path) = fit_tool_output("powershell", "fit_test", &raw, 4_000);
        let p = path.expect("tam çıktı dosyaya yazılmalı");
        assert!(out.contains("SON_HATA") && out.contains("satır atlandı") && out.contains("TAM ÇIKTI DOSYAYA KAYDEDİLDİ"));
        assert!(std::fs::read_to_string(&p).unwrap().contains("crate_1000"));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn a_long_pdf_continues_from_the_right_line() {
        let raw = format!("[PDF Satır 101..900 / Toplam 900]\n{}", (101..=900).map(|i| format!("{i}: pdf satırı\n")).collect::<String>());
        let (out, _) = fit_tool_output("read_file", "c", &raw, 2_000);
        let last = out.lines().rfind(|l| l.ends_with("pdf satırı")).unwrap().split(':').next().unwrap().parse::<usize>().unwrap();
        assert!(out.contains(&format!("start_line={} ver", last + 1)), "{}", &out[out.len() - 150..]);
    }
}
