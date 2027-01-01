//! Satır farkı: düzenleme sonucunda modele ve ekrana giden kısa fark ile denetimin baktığı işaretli satırlar.

const CONTEXT: usize = 1;
/// Bundan büyük karşılaştırmada satır satır eşleme yapılmaz; ortadaki bölüm olduğu gibi eski/yeni yazılır.
const MAX_CELLS: usize = 4_000_000;

enum Op<'a> {
    Keep(&'a str),
    Remove(&'a str),
    Add(&'a str),
}

/// `old` ile `new` farkını `@@` başlıklı parçalar olarak yazar. `start`, metnin eski ve yeni dosyadaki ilk satırıdır.
pub fn hunks(old: &str, new: &str, start: (usize, usize)) -> Vec<String> {
    let ops = compare(&old.lines().collect::<Vec<_>>(), &new.lines().collect::<Vec<_>>());
    let changed: Vec<usize> = ops.iter().enumerate().filter(|(_, op)| !matches!(op, Op::Keep(_))).map(|(i, _)| i).collect();
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for i in changed {
        let (from, to) = (i.saturating_sub(CONTEXT), (i + CONTEXT + 1).min(ops.len()));
        match groups.last_mut() {
            Some(last) if from <= last.1 => last.1 = to,
            _ => groups.push((from, to)),
        }
    }
    let (mut old_no, mut new_no, mut at) = (start.0, start.1, 0);
    let mut out = Vec::with_capacity(groups.len());
    for (from, to) in groups {
        let step = |ops: &[Op<'_>]| {
            let adds = ops.iter().filter(|o| matches!(o, Op::Add(_))).count();
            let removes = ops.iter().filter(|o| matches!(o, Op::Remove(_))).count();
            (ops.len() - adds, ops.len() - removes)
        };
        let skipped = step(&ops[at..from]);
        (old_no, new_no) = (old_no + skipped.0, new_no + skipped.1);
        let size = step(&ops[from..to]);
        let mut text = format!("@@ -{old_no},{} +{new_no},{} @@ Satır {new_no}", size.0, size.1);
        for op in &ops[from..to] {
            let (sign, line) = match op {
                Op::Keep(l) => (' ', l),
                Op::Remove(l) => ('-', l),
                Op::Add(l) => ('+', l),
            };
            text.push_str(&format!("\n{sign} {line}"));
        }
        out.push(text);
        (old_no, new_no, at) = (old_no + size.0, new_no + size.1, to);
    }
    out
}

/// Bütün satırlar, başlarında ` `, `-` ya da `+` işaretiyle.
pub fn marked<'a>(old: &'a str, new: &'a str) -> Vec<(char, &'a str)> {
    let ops = compare(&old.lines().collect::<Vec<_>>(), &new.lines().collect::<Vec<_>>());
    ops.into_iter()
        .map(|op| match op {
            Op::Keep(l) => (' ', l),
            Op::Remove(l) => ('-', l),
            Op::Add(l) => ('+', l),
        })
        .collect()
}

fn compare<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Op<'a>> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let mut ops: Vec<Op<'a>> = old[..head].iter().map(|l| Op::Keep(l)).collect();
    if a.len() * b.len() > MAX_CELLS {
        ops.extend(a.iter().map(|l| Op::Remove(l)));
        ops.extend(b.iter().map(|l| Op::Add(l)));
    } else {
        // En uzun ortak satır dizisi, sondan başa.
        let width = b.len() + 1;
        let mut best = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                best[i * width + j] = if a[i] == b[j] { best[(i + 1) * width + j + 1] + 1 } else { best[(i + 1) * width + j].max(best[i * width + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                ops.push(Op::Keep(a[i]));
                (i, j) = (i + 1, j + 1);
            } else if i < a.len() && (j == b.len() || best[(i + 1) * width + j] >= best[i * width + j + 1]) {
                ops.push(Op::Remove(a[i]));
                i += 1;
            } else {
                ops.push(Op::Add(b[j]));
                j += 1;
            }
        }
    }
    ops.extend(old[old.len() - tail..].iter().map(|l| Op::Keep(l)));
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_lines_are_shown() {
        let old: String = (1..=40).map(|i| format!("satır {i}\n")).collect();
        let new = old.replace("satır 7\n", "satır yedi\n").replace("satır 30\n", "");
        assert_eq!(
            hunks(&old, &new, (100, 100)),
            [
                "@@ -105,3 +105,3 @@ Satır 105\n  satır 6\n- satır 7\n+ satır yedi\n  satır 8",
                "@@ -128,3 +128,2 @@ Satır 128\n  satır 29\n- satır 30\n  satır 31",
            ]
        );
    }

    #[test]
    fn edges_and_big_blocks() {
        assert_eq!(hunks("a", "b", (5, 7)), ["@@ -5,1 +7,1 @@ Satır 7\n- a\n+ b"]);
        assert_eq!(hunks("a", "a\nb", (1, 1)), ["@@ -1,1 +1,2 @@ Satır 1\n  a\n+ b"]);
        assert_eq!(hunks("a\n", "", (1, 1)), ["@@ -1,1 +1,0 @@ Satır 1\n- a"]);
        assert!(hunks("aynı", "aynı", (1, 1)).is_empty());
        let (old, new): (String, String) = ((0..1500).map(|i| format!("e{i}\n")).collect(), (0..1500).map(|i| format!("y{i}\n")).collect());
        assert_eq!(hunks(&old, &new, (1, 1))[0].lines().count(), 3001);
    }
}
