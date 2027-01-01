//! Tarayıcı sayfa görüntüsünü (Playwright'ın YAML ağacı) bağlama sığdırır. Uzun sayfanın sonu kesilmez; yinelenen
//! satırlar sayıya iner, böylece sayfanın altındaki form ve düğmeler de modele ulaşır.

struct Node<'a> {
    depth: usize,
    text: std::borrow::Cow<'a, str>,
    /// Alt ağacın bittiği satır.
    end: usize,
}

/// `budget` karakteri aşmayan görüntü. İkinci değer, bir şey atıldıysa modele söylenecek nottur.
pub(super) fn fit_snapshot(yaml: &str, budget: usize) -> (String, Option<String>) {
    let total = yaml.chars().count();
    if total <= budget {
        return (yaml.to_string(), None);
    }
    let nodes = parse(yaml);
    let refs = |text: &str| text.matches("[ref=").count();
    let all = refs(yaml);
    let mut best = String::new();
    // Önce yazılar kısalır, sonra aynı türden kardeşlerin sayısı, en son derinlik.
    let steps = [(200, usize::MAX), (100, 30), (80, 15), (80, 8), (60, 4), (40, 2)];
    for (chars, same) in steps {
        best = render(&nodes, chars, same, usize::MAX);
        if best.chars().count() <= budget {
            return (best.clone(), note(all, refs(&best)));
        }
    }
    for depth in (1..12).rev() {
        best = render(&nodes, 40, 2, depth);
        if best.chars().count() <= budget {
            return (best.clone(), note(all, refs(&best)));
        }
    }
    let cut: String = best.chars().take(budget).collect();
    let kept = refs(&cut);
    (cut, note(all, kept))
}

fn note(all: usize, kept: usize) -> Option<String> {
    Some(format!("[Uzun sayfanın özeti: {kept}/{all} öğe, uzun yazılar kısaltıldı, bağlantı adresleri yok. Burada görmediğin öğe ve yazı için browser_find kullan.]"))
}

fn parse(yaml: &str) -> Vec<Node<'_>> {
    let mut nodes: Vec<Node<'_>> = Vec::new();
    for line in yaml.lines() {
        let text = line.trim_start();
        // Bağlantı adresi tıklamak için gerekmez; tıklama `ref` ile yapılır.
        if text.is_empty() || text.starts_with("- /url:") {
            continue;
        }
        let text = if text.contains(" [cursor=pointer]") { text.replace(" [cursor=pointer]", "").into() } else { text.into() };
        nodes.push(Node { depth: (line.len() - line.trim_start().len()) / 2, text, end: 0 });
    }
    let mut open: Vec<usize> = Vec::new();
    for i in 0..nodes.len() {
        while let Some(&last) = open.last().filter(|&&l| nodes[l].depth >= nodes[i].depth) {
            nodes[last].end = i;
            open.pop();
        }
        open.push(i);
    }
    let len = nodes.len();
    for i in open {
        nodes[i].end = len;
    }
    nodes
}

fn role(text: &str) -> &str {
    let text = text.trim_start_matches(['-', ' ', '\'', '"']);
    text.split([' ', ':']).next().unwrap_or("")
}

/// Başlıklar sayfanın haritasıdır, yazma alanları da işin kendisi; bunlar daha geç düşer.
fn limit(kind: &str, same: usize) -> usize {
    match kind {
        "textbox" | "combobox" | "searchbox" | "form" | "dialog" | "alert" => same.saturating_mul(8),
        "heading" => same.saturating_mul(3),
        _ => same,
    }
}

fn render(nodes: &[Node<'_>], chars: usize, same: usize, max_depth: usize) -> String {
    let mut out = String::new();
    siblings(nodes, 0, nodes.len(), chars, same, max_depth, &mut out);
    out
}

/// `from..to` arasındaki kardeşleri yazar; aynı rolden `same` tanesi kalır, ötekiler sona sayı olarak konur.
fn siblings(nodes: &[Node<'_>], from: usize, to: usize, chars: usize, same: usize, max_depth: usize, out: &mut String) {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    let mut i = from;
    while i < to {
        let node = &nodes[i];
        let kind = role(&node.text);
        let count = match seen.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => {
                *n += 1;
                *n
            }
            None => {
                seen.push((kind, 1));
                1
            }
        };
        if count <= limit(kind, same) {
            line(node, chars, out);
            if node.depth < max_depth {
                siblings(nodes, i + 1, node.end, chars, same, max_depth, out);
            }
        }
        i = node.end.max(i + 1);
    }
    let left: Vec<String> = seen.iter().filter(|(k, n)| *n > limit(k, same)).map(|(k, n)| format!("{} {k}", n - limit(k, same))).collect();
    if !left.is_empty() {
        out.push_str(&format!("{}- … {} daha\n", "  ".repeat(nodes[from].depth), left.join(", ")));
    }
}

fn line(node: &Node<'_>, chars: usize, out: &mut String) {
    out.push_str(&"  ".repeat(node.depth));
    if node.text.chars().count() <= chars {
        out.push_str(&node.text);
        out.push('\n');
        return;
    }
    // `ref` kimliği satırın ortasında olabilir; kısaltırken korunur.
    let short: String = node.text.chars().take(chars).collect();
    out.push_str(&short);
    out.push('…');
    if let Some(at) = node.text.find("[ref=").filter(|at| *at + 5 > short.len() || !short[*at..].contains(']')) {
        let id = node.text[at..].split(']').next().unwrap_or("");
        let cut = out.trim_end_matches('…').rfind("[ref=").filter(|c| !out[*c..].contains(']'));
        if let Some(cut) = cut {
            out.truncate(cut);
        }
        out.push_str(&format!(" {id}]"));
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_page() -> String {
        let mut y = String::from("- generic [ref=e1]:\n  - navigation \"Menü\" [ref=e2]:\n    - list [ref=e3]:\n");
        for i in 0..90 {
            y.push_str(&format!("      - listitem [ref=l{i}]:\n        - link \"Kategori {i}\" [ref=k{i}] [cursor=pointer]:\n          - /url: /kategori/{i}\n"));
        }
        y.push_str("  - main [ref=m]:\n");
        for i in 0..80 {
            y.push_str(&format!("    - heading \"Ürün {i}\" [level=3] [ref=h{i}]\n    - paragraph [ref=p{i}]: {}\n    - button \"Ekle {i}\" [ref=b{i}] [cursor=pointer]\n", "Çok uzun bir ürün açıklaması. ".repeat(12)));
        }
        y.push_str("  - form \"İletişim\" [ref=f1]:\n    - textbox \"E-posta\" [ref=f2]\n    - button \"Gönder\" [ref=f3] [cursor=pointer]\n");
        y
    }

    #[test]
    fn the_end_of_a_long_page_is_not_lost() {
        let page = long_page();
        for budget in [10_000, 6_000, 3_000] {
            let (out, note) = fit_snapshot(&page, budget);
            assert!(out.chars().count() <= budget, "{budget}: {}", out.chars().count());
            for needed in ["textbox \"E-posta\" [ref=f2]", "button \"Gönder\" [ref=f3]", "navigation \"Menü\"", "button \"Ekle 0\" [ref=b0]"] {
                assert!(out.contains(needed), "{budget}: {needed}\n{out}");
            }
            assert!(out.contains(" link") || out.contains("listitem daha"), "atılanlar sayılır:\n{out}");
            assert!(note.unwrap().contains("browser_find"));
        }
    }

    #[test]
    fn a_short_page_is_untouched() {
        let page = "- link \"a\" [ref=e1] [cursor=pointer]:\n  - /url: /a";
        assert_eq!(fit_snapshot(page, 10_000), (page.to_string(), None));
    }

    #[test]
    fn shortened_lines_keep_their_ref() {
        let page = format!("- link \"{}\" [ref=e7]\n- paragraph [ref=e8]: {}", "uzun ad ".repeat(60), "yazı ".repeat(200));
        let (out, _) = fit_snapshot(&page, 400);
        assert!(out.contains("[ref=e7]") && out.contains("[ref=e8]"), "{out}");
    }

    #[test]
    fn a_flat_or_broken_tree_still_fits() {
        let flat: String = (0..5_000).map(|i| format!("- kind{i} \"x\" [ref=e{i}]\n")).collect();
        assert!(fit_snapshot(&flat, 2_000).0.chars().count() <= 2_000);
        let deep: String = (0..300).map(|i| format!("{}- generic [ref=e{i}]:\n", "  ".repeat(i))).collect();
        assert!(fit_snapshot(&deep, 2_000).0.chars().count() <= 2_000);
        assert!(fit_snapshot(&"X".repeat(50_000), 2_000).0.chars().count() <= 2_000);
    }
}
