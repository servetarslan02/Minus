//! Birden çok bileşenin kullandığı metin işlemleri; kural yalnız burada değişir.

/// Arama için sadeleştirir: küçük harf, Türkçe harfler İngilizce karşılığına, birleşen işaretler atılır.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'ı' | 'î' => out.push('i'),
            'ş' => out.push('s'),
            'ğ' => out.push('g'),
            'ç' => out.push('c'),
            'ö' => out.push('o'),
            'ü' | 'û' => out.push('u'),
            'â' => out.push('a'),
            c => out.push(c),
        }
    }
    out
}

/// İki metin arasındaki harf ekleme, silme ve değiştirme sayısı.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ac) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, bc) in b.iter().enumerate() {
            let replaced = diagonal + usize::from(ac != *bc);
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}
