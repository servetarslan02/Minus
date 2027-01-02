//! Hücre biçimi: sayı, tarih ve tablo görünümü.

use super::*;

/// Hücrenin sayı biçiminden metne yansıyan bölüm.
#[derive(Default)]
pub(super) struct Format {
    pub(super) percent: bool,
    pub(super) decimals: Option<usize>,
    pub(super) currency: String,
    pub(super) bold: bool,
}

impl Format {
    pub(super) fn of(code: &str) -> Self {
        let code = code.split(';').next().unwrap_or("");
        // `[$₺-41F]`: para birimi ve dil. `[$-41F]` yalnızca dildir.
        let bracketed = code.split_once("[$").and_then(|(_, rest)| rest.split(['-', ']']).next());
        let currency = match bracketed {
            Some(symbol) => symbol.to_string(),
            None => ["₺", "TL", "€", "$", "£"].iter().find(|s| code.contains(**s)).map_or(String::new(), |s| s.to_string()),
        };
        let mut plain = String::new();
        let mut inside = None;
        for c in code.chars() {
            match (inside, c) {
                (None, '"') => inside = Some('"'),
                (None, '[') => inside = Some(']'),
                (Some(end), c) if c == end => inside = None,
                (Some(_), _) => {}
                (None, c) => plain.push(c),
            }
        }
        let decimals = plain.split_once('.').map(|(_, rest)| rest.chars().take_while(|c| *c == '0').count()).filter(|n| (1..=10).contains(n));
        Self { percent: plain.contains('%'), decimals, currency, bold: false }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Text,
    /// Sütun adı da olabilecek yıl ya da tarih.
    Period,
    Number,
}

#[derive(Clone)]
pub(super) struct Shown {
    pub(super) text: String,
    pub(super) kind: Kind,
    pub(super) bold: bool,
}

impl Shown {
    pub(super) fn text(text: &str) -> Self {
        Self { text: one_line(text), kind: Kind::Text, bold: false }
    }
}

pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn show(value: &Data, format: Option<&Format>) -> Shown {
    let number = |value: f64| {
        let plain = Format::default();
        let format = format.unwrap_or(&plain);
        let year = value.fract() == 0.0 && (1900.0..=2100.0).contains(&value) && !format.percent && format.currency.is_empty();
        let scaled = if format.percent { value * 100.0 } else { value };
        let mut text = decimal(scaled, format.decimals);
        if format.percent {
            text.insert(0, '%');
        }
        if !format.currency.is_empty() {
            text = format!("{text} {}", format.currency);
        }
        (text, if year { Kind::Period } else { Kind::Number })
    };
    let (text, kind) = match value {
        Data::Empty => (String::new(), Kind::Text),
        Data::String(text) => {
            // Başka programdan aktarılan tabloda sayılar yazı olarak durabilir.
            let digits = text.chars().filter(char::is_ascii_digit).count();
            let numeric = digits > 0 && text.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || ".,+-%₺$€()/".contains(c));
            (one_line(text), if !numeric { Kind::Text } else if digits == 4 && text.trim().len() == 4 { Kind::Period } else { Kind::Number })
        }
        Data::Int(n) => number(*n as f64),
        Data::Float(n) => number(*n),
        Data::Bool(yes) => (if *yes { "DOĞRU" } else { "YANLIŞ" }.into(), Kind::Number),
        Data::DateTime(at) => (date(at), Kind::Period),
        Data::DateTimeIso(text) | Data::DurationIso(text) => (text.clone(), Kind::Period),
        Data::Error(e) => (e.to_string(), Kind::Number),
    };
    Shown { text, kind, bold: format.is_some_and(|f| f.bold) }
}

/// Excel'in sakladığı on beş anlamlı basamak ve Türkçe ondalık virgülü: 0.1+0.2 → `0,3`.
pub(super) fn decimal(value: f64, decimals: Option<usize>) -> String {
    if value != 0.0 && !(1e-6..1e15).contains(&value.abs()) {
        return format!("{value:e}").replace('.', ",");
    }
    let whole = (value.abs().max(1.0).log10().floor() as usize) + 1;
    let text = format!("{value:.*}", decimals.unwrap_or(15usize.saturating_sub(whole)));
    let text = if decimals.is_none() && text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    text.replace('.', ",")
}

pub(super) fn date(at: &ExcelDateTime) -> String {
    let value = at.as_f64();
    if at.is_duration() {
        let seconds = (value.abs() * 86_400.0).round() as u64;
        let tail = if seconds.is_multiple_of(60) { String::new() } else { format!(":{:02}", seconds % 60) };
        return format!("{}{}:{:02}{tail}", if value < 0.0 { "-" } else { "" }, seconds / 3600, seconds / 60 % 60);
    }
    let (year, month, day, hour, minute, second, _) = at.to_ymd_hms_milli();
    let clock = match second {
        0 => format!("{hour:02}:{minute:02}"),
        _ => format!("{hour:02}:{minute:02}:{second:02}"),
    };
    match (value < 1.0, clock.as_str()) {
        (true, _) => clock,
        (false, "00:00") => format!("{day:02}.{month:02}.{year}"),
        (false, _) => format!("{day:02}.{month:02}.{year} {clock}"),
    }
}

/// Bir satırın dolu hücreleri ve o satırda başlayan yatay birleşik hücreler (ilk sütun, son sütun, metin).
#[derive(Clone, Default)]
pub(super) struct Row {
    pub(super) cells: Vec<(u32, Shown)>,
    pub(super) spans: Vec<(u32, u32, String)>,
}

impl Row {
    pub(super) fn get(&self, col: u32) -> Option<&Shown> {
        self.cells.iter().find(|(c, _)| *c == col).map(|(_, shown)| shown)
    }

    pub(super) fn plain(&self) -> String {
        self.cells.iter().map(|(_, c)| c.text.as_str()).collect::<Vec<_>>().join(" | ")
    }

    pub(super) fn could_be_names(&self) -> bool {
        self.cells.len() > 1 && self.cells.iter().any(|(_, c)| c.kind == Kind::Text) && self.cells.iter().all(|(_, c)| c.kind != Kind::Number && c.text.len() <= 120)
    }
}

/// Tablonun başındaki satırlardan sütun adlarını taşıyanın sırası. Üstteki "Firma | Kuzey Isı" gibi bilgi satırları ad sayılmaz.
pub(super) fn names_row(rows: &[Row]) -> Option<usize> {
    let widest = rows.iter().map(|r| r.cells.len()).max()?;
    let wide_enough = |row: &Row| row.cells.len() * 5 >= widest * 4;
    let candidates: Vec<usize> = (0..rows.len()).filter(|i| rows[*i].could_be_names() && wide_enough(&rows[*i])).collect();
    // En güçlü belirti: adı yazı olan bir sütunun altında yalnızca sayı ya da tarih vardır.
    let above_numbers = |i: usize| {
        rows[i].cells.iter().filter(|(_, c)| c.kind == Kind::Text).any(|(col, _)| {
            let below: Vec<Kind> = rows[i + 1..].iter().filter_map(|r| r.get(*col)).map(|c| c.kind).collect();
            below.len() >= if widest == 2 { 2 } else { 1 } && !below.contains(&Kind::Text)
        })
    };
    let bold = |i: usize| rows[i].cells.iter().all(|(_, c)| c.bold) && rows.get(i + 1).is_some_and(|r| r.cells.iter().any(|(_, c)| !c.bold));
    let strong = candidates.iter().find(|i| above_numbers(**i) || bold(**i));
    // İki sütunlu, yalnızca yazıdan oluşan kısa bir tablo büyük olasılıkla "ad | değer" biçimindeki bir formdur.
    strong.or_else(|| candidates.first().filter(|_| widest > 2 || rows.len() == LOOK)).copied()
}

/// Hücreleri satır satır metne çevirir.
#[derive(Clone)]
pub(super) struct Table {
    pub(super) out: String,
    pub(super) limit: usize,
    pub(super) started: Instant,
    pub(super) row: Vec<(u32, Shown)>,
    /// İşlenen satır; okuyucu hücreleri satır sırasıyla verir.
    pub(super) at: u32,
    pub(super) last: Option<u32>,
    pub(super) header: Vec<(u32, String)>,
    /// Yeni tablonun, sütun adları aranırken bekletilen ilk satırları.
    pub(super) waiting: Option<Vec<Row>>,
    /// Birleşik hücreler, ilk satırlarına göre sıralı; sıradaki ve metni aşağı satırlara taşınanlar.
    pub(super) merged: Vec<Dimensions>,
    pub(super) next_merged: usize,
    pub(super) hanging: Vec<(Dimensions, Shown)>,
    pub(super) block: usize,
    pub(super) full: bool,
}

impl Table {
    pub(super) fn new(limit: usize, started: Instant) -> Self {
        Self {
            out: String::new(),
            limit,
            started,
            row: Vec::new(),
            at: 0,
            last: None,
            header: Vec::new(),
            waiting: Some(Vec::new()),
            merged: Vec::new(),
            next_merged: 0,
            hanging: Vec::new(),
            block: 0,
            full: false,
        }
    }

    pub(super) fn merge(&mut self, mut merged: Vec<Dimensions>) {
        merged.sort_by_key(|d| d.start);
        self.merged = merged;
    }

    /// Sınır dolduysa `false`.
    pub(super) fn cell(&mut self, (row, col): (u32, u32), shown: Shown) -> bool {
        if row != self.at {
            self.end_row();
            self.at = row;
        }
        if !shown.text.is_empty() && !self.full {
            self.row.push((col, shown));
        }
        !self.full
    }

    pub(super) fn end_row(&mut self) {
        let cells = std::mem::take(&mut self.row);
        if cells.is_empty() || self.full {
            return;
        }
        if self.out.len() >= self.limit || (self.at.is_multiple_of(1024) && self.started.elapsed() > PATIENCE) {
            self.full = true;
            return;
        }
        if self.last.is_some_and(|last| self.at > last + 1) {
            self.begin();
            self.waiting = Some(Vec::new());
        }
        self.last = Some(self.at);
        let row = self.unmerge(cells);
        match &mut self.waiting {
            Some(waiting) => {
                waiting.push(row);
                if waiting.len() == LOOK {
                    self.begin();
                }
            }
            None => self.write(&row),
        }
    }

    /// Dosyada birleşik hücrenin yalnızca sol üstü doludur. Aşağı doğru birleşik metin her satırına yazılır; sayı yinelenmez, toplamı bozar.
    pub(super) fn unmerge(&mut self, cells: Vec<(u32, Shown)>) -> Row {
        let mut row = Row { cells, spans: Vec::new() };
        let at = self.at;
        self.hanging.retain(|(area, _)| area.end.0 >= at);
        for (area, shown) in &self.hanging {
            if row.get(area.start.1).is_none() {
                row.cells.push((area.start.1, shown.clone()));
            }
        }
        row.cells.sort_by_key(|(col, _)| *col);
        while let Some(area) = self.merged.get(self.next_merged).filter(|area| area.start.0 <= at).copied() {
            self.next_merged += 1;
            let Some(shown) = row.get(area.start.1).filter(|_| area.start.0 == at).cloned() else { continue };
            if area.end.1 > area.start.1 {
                row.spans.push((area.start.1, area.end.1, shown.text.clone()));
            }
            if area.end.0 > at && shown.kind != Kind::Number {
                self.hanging.push((area, shown));
            }
        }
        row
    }

    /// Bekletilen satırlardan sütun adlarını bulur ve hepsini yazar.
    pub(super) fn begin(&mut self) {
        let Some(rows) = self.waiting.take().filter(|rows| !rows.is_empty()) else { return };
        let known = |rows: &[Row]| !self.header.is_empty() && rows.iter().all(|r| r.cells.iter().all(|(col, _)| self.header.iter().any(|(c, _)| c == col)));
        // Boş satırla ayrılmış tek satır, önceki tablonun devamıdır.
        let found = names_row(&rows).filter(|_| rows.len() > 1 || !known(&rows));
        let Some(found) = found else {
            if !known(&rows) {
                self.header.clear();
                self.block = 0;
            }
            rows.iter().for_each(|row| self.write(row));
            return;
        };
        // Bir üst satırdaki yatay birleşik hücre, altındaki sütunların grubudur: "Ocak" altında "Adet" ve "Tutar".
        let groups = found.checked_sub(1).map(|i| &rows[i].spans).filter(|spans| !spans.is_empty() && rows[found - 1].cells.len() > 1);
        self.header.clear();
        self.block = 0;
        for row in &rows[..found - usize::from(groups.is_some())] {
            self.line(&row.plain(), false);
        }
        let named = |(col, shown): &(u32, Shown)| {
            let group = groups.and_then(|spans| spans.iter().find(|(from, to, _)| (from..=to).contains(&col))).map(|(.., text)| text);
            (*col, group.filter(|g| **g != shown.text).map_or(shown.text.clone(), |g| format!("{g} {}", shown.text)))
        };
        self.header = rows[found].cells.iter().map(named).collect();
        self.block = 0;
        let names = self.names();
        if names.len() <= WIDE { self.line("", true) } else { self.line(&names, false) };
        rows[found + 1..].iter().for_each(|row| self.write(row));
    }

    pub(super) fn write(&mut self, row: &Row) {
        if let [(_, only)] = row.cells.as_slice() {
            return self.line(&only.text, false);
        }
        if self.header.is_empty() {
            return self.line(&row.plain(), false);
        }
        // Değerler adlarıyla aynı sıradadır; adsız sütunlar sona yazılır ki öteki değerler kaymasın.
        let named = self.header.iter().map(|(col, _)| row.get(*col).map_or("", |c| c.text.as_str()));
        let unnamed = row.cells.iter().filter(|(col, _)| self.header.iter().all(|(c, _)| c != col)).map(|(_, c)| c.text.as_str());
        let line = named.chain(unnamed).collect::<Vec<_>>().join(" | ");
        let line = line.trim_end_matches([' ', '|']);
        if self.names().len() <= WIDE && self.names().len() + line.len() < BLOCK {
            return self.line(line, true);
        }
        // Geniş satır: her değer kendi sütun adıyla; bölünürse her bölüm satırın ilk değeriyle başlar.
        let name = |col: u32| self.header.iter().find(|(c, _)| *c == col).map(|(_, name)| name);
        let pairs: Vec<String> = row.cells.iter().map(|(col, c)| name(*col).map_or(c.text.clone(), |name| format!("{name}: {}", c.text))).collect();
        let mut lines = vec![pairs[0].clone()];
        for pair in &pairs[1..] {
            match lines.last_mut() {
                Some(line) if line.len() + pair.len() + 2 <= BLOCK => line.extend(["; ", pair]),
                _ => lines.push(if pairs[0].len() <= 120 { format!("{}; {pair}", pairs[0]) } else { pair.clone() }),
            }
        }
        for line in lines {
            self.line(&line, false);
        }
    }

    pub(super) fn names(&self) -> String {
        self.header.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(" | ")
    }

    /// Satırı yazar; blok dolunca yeni blok, gerekiyorsa sütun adlarıyla başlar.
    pub(super) fn line(&mut self, line: &str, with_names: bool) {
        if self.block + line.len() + 1 > BLOCK {
            self.block = 0;
        }
        let names = if self.block == 0 && with_names { safe_line(&self.names()) } else { String::new() };
        let before = self.out.len();
        if !self.out.is_empty() {
            self.out.push_str(if self.block == 0 { "\n\n" } else { "\n" });
        }
        self.out.push_str(&names);
        if !names.is_empty() && !line.is_empty() {
            self.out.push('\n');
        }
        self.out.push_str(&safe_line(line));
        self.block += self.out.len() - before;
    }

    pub(super) fn finish(mut self) -> String {
        self.end_row();
        self.begin();
        if self.full {
            self.out.push_str(&format!("\n\n[Bu sayfanın ilk {} satırı okundu; kalanı arama sınırını aşıyor.]", self.last.map_or(0, |r| r + 1)));
        }
        self.out
    }
}

/// `#` ile başlayan satır başlık, ``` ile başlayan satır kod bloğu sanılmasın.
pub(super) fn safe_line(line: &str) -> String {
    if ["#", "```", "~~~"].iter().any(|mark| line.starts_with(mark)) { format!("- {line}") } else { line.to_string() }
}
