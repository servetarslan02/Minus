//! Excel (`calamine`) ve PowerPoint (`zip` + `quick-xml`) dosyalarının metni.

use crate::extractors::{attribute, guarded, push_reference, read_document, Package};
use calamine::{Data, ExcelDateTime, Reader, SheetType, SheetVisible, Xls, Xlsb, Xlsx};
use quick_xml::events::Event;
use std::{
    collections::{BTreeSet, HashMap},
    io::Cursor,
    path::Path,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(120);
/// Bir dosyadan aranabilir yapılan metnin sınırı; büyük çalışma kitabında sayfalar arasında paylaşılır.
const MAX_SHEET_TEXT: usize = 4 * 1024 * 1024;
/// Excel'in belleğe bütün alınan parçaları (ortak metinler, biçimler) açıldığında bundan büyük olamaz.
const MAX_STRINGS_BYTES: u64 = 256 * 1024 * 1024;
/// Tablo bu boyda bloklara bölünür ve her bloğun başında sütun adları yinelenir. Taşınan satırlarla birlikte tek parçaya sığar.
const BLOCK: usize = 1030;
/// Sütun adları ya da satır bundan uzunsa değerler adlarıyla yan yana yazılır.
const WIDE: usize = 350;

type File = Cursor<Vec<u8>>;

/// Çalışma kitabının metni: her sayfa bir başlık, her satır ` | ` ile ayrılmış hücreler. Formüllerin sonucu okunur.
pub fn extract_sheet_text(path: &Path) -> Result<String, String> {
    let bytes = read_document(path, "Excel")?;
    guarded(path, "Excel", move || workbook_text(bytes, MAX_SHEET_TEXT))
}

fn workbook_text(bytes: Vec<u8>, limit: usize) -> Result<String, String> {
    fn open<R: Reader<File, Error: std::fmt::Display>>(bytes: Vec<u8>) -> Result<R, String> {
        R::new(Cursor::new(bytes)).map_err(|e| {
            let why = e.to_string();
            if why.contains("password") { "parola ile korunuyor; parolasız bir kopyasını ekleyin".into() } else { format!("dosya bozuk ya da Excel dosyası değil ({why})") }
        })
    }
    // Uzantı yanlış olabilir; biçimi dosyanın içeriği söyler.
    if bytes.starts_with(b"PK") {
        let mut package = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|e| format!("dosya bozuk ({e})"))?;
        for index in 0..package.len() {
            let part = package.by_index_raw(index).map_err(|e| format!("dosya bozuk ({e})"))?;
            let streamed = part.name().is_ok_and(|name| name.contains("worksheets/"));
            if !streamed && part.size() > MAX_STRINGS_BYTES {
                return Err("açılmış boyutu 256 MB sınırını aşıyor".into());
            }
        }
        if package.index_for_name("xl/workbook.bin").is_some() {
            return all_sheets(open::<Xlsb<File>>(bytes)?, limit, read_xlsb);
        }
        return all_sheets(open::<Xlsx<File>>(bytes)?, limit, read_xlsx);
    }
    if bytes.starts_with(b"\xD0\xCF\x11\xE0") {
        // Yeni biçimdeki parolalı dosya da bu kabın içindedir.
        return match Xlsx::new(Cursor::new(bytes.as_slice())) {
            Err(calamine::XlsxError::Password) => Err("parola ile korunuyor; parolasız bir kopyasını ekleyin".into()),
            _ => all_sheets(open::<Xls<File>>(bytes)?, limit, read_xls),
        };
    }
    Err("Excel dosyası değil".into())
}

fn all_sheets<R: Reader<File>>(mut book: R, limit: usize, read: impl Fn(&mut R, &str, &mut Table) -> Result<(), String>) -> Result<String, String> {
    let started = Instant::now();
    let sheets: Vec<_> = book.sheets_metadata().iter().filter(|s| matches!(s.typ, SheetType::WorkSheet)).cloned().collect();
    let mut out = String::new();
    let mut unread = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        // Küçük sayfaların kullanmadığı pay sonrakilere kalır; ilk sayfa büyük diye ötekiler aramadan düşmez.
        let share = limit.saturating_sub(out.len()) / (sheets.len() - index);
        let mut table = Table::new(share, started);
        if read(&mut book, &sheet.name, &mut table).is_err() {
            unread.push(sheet.name.as_str());
            continue;
        }
        let text = table.finish();
        if !text.is_empty() {
            let hidden = if matches!(sheet.visible, SheetVisible::Visible) { "" } else { " (gizli sayfa)" };
            out.push_str(&format!("# {}{hidden}\n\n{text}\n\n", one_line(&sheet.name)));
        }
    }
    let out = out.trim_end();
    match (out.is_empty(), unread.is_empty()) {
        (true, true) => Err("içinde metin yok".into()),
        (true, false) => Err("sayfaları bozuk".into()),
        (false, true) => Ok(out.to_string()),
        (false, false) => Ok(format!("{out}\n\n[Okunamayan sayfalar: {}]", unread.join(", "))),
    }
}

fn read_xlsx(book: &mut Xlsx<File>, sheet: &str, table: &mut Table) -> Result<(), String> {
    fn pass(book: &mut Xlsx<File>, sheet: &str, formulas: &HashMap<(u32, u32), String>, table: &mut Table, empty: &mut BTreeSet<(u32, u32)>) -> Result<(), String> {
        let mut cells = book.worksheet_cells_reader(sheet).map_err(|e| e.to_string())?;
        let formats: Vec<Format> = cells.styles().iter().map(|s| Format::of(s.number_format.as_ref().map_or("", |f| f.format_code.as_str()))).collect();
        while let Some((cell, style)) = cells.next_cell_with_style_id().map_err(|e| e.to_string())? {
            let at = cell.get_position();
            let shown = match Data::from(cell.get_value().clone()) {
                Data::Empty => match formulas.get(&at) {
                    Some(formula) => Shown::text(&format!("={formula}")),
                    None => {
                        if empty.len() < 20_000 {
                            empty.insert(at);
                        }
                        continue;
                    }
                },
                value => show(&value, formats.get(style)),
            };
            if !table.cell(at, shown) {
                break;
            }
        }
        Ok(())
    }
    let mut empty = BTreeSet::new();
    let fresh = table.clone();
    pass(book, sheet, &HashMap::new(), table, &mut empty)?;
    if empty.is_empty() {
        return Ok(());
    }
    // Excel dışındaki programlar formülün sonucunu yazmayabilir; o hücrede formülün kendisi gösterilir.
    let mut formulas = HashMap::new();
    let mut cells = book.worksheet_cells_reader(sheet).map_err(|e| e.to_string())?;
    while let Some(cell) = cells.next_formula().map_err(|e| e.to_string())? {
        if empty.contains(&cell.get_position()) && !cell.get_value().is_empty() {
            formulas.insert(cell.get_position(), cell.get_value().clone());
        }
    }
    drop(cells);
    if !formulas.is_empty() {
        *table = fresh;
        pass(book, sheet, &formulas, table, &mut BTreeSet::new())?;
    }
    Ok(())
}

fn read_xlsb(book: &mut Xlsb<File>, sheet: &str, table: &mut Table) -> Result<(), String> {
    let mut cells = book.worksheet_cells_reader(sheet).map_err(|e| e.to_string())?;
    while let Some(cell) = cells.next_cell().map_err(|e| e.to_string())? {
        let value = Data::from(cell.get_value().clone());
        if value != Data::Empty && !table.cell(cell.get_position(), show(&value, None)) {
            break;
        }
    }
    Ok(())
}

fn read_xls(book: &mut Xls<File>, sheet: &str, table: &mut Table) -> Result<(), String> {
    let range = book.worksheet_range(sheet).map_err(|e| e.to_string())?;
    let (top, left) = range.start().unwrap_or_default();
    for (row, col, value) in range.used_cells() {
        if !table.cell((top + row as u32, left + col as u32), show(value, None)) {
            break;
        }
    }
    Ok(())
}

/// Hücrenin sayı biçiminden metne yansıyan bölüm.
#[derive(Default)]
struct Format {
    percent: bool,
    decimals: Option<usize>,
    currency: String,
}

impl Format {
    fn of(code: &str) -> Self {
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
        Self { percent: plain.contains('%'), decimals, currency }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    /// Sütun adı da olabilecek yıl ya da tarih.
    Period,
    Number,
}

#[derive(Clone)]
struct Shown {
    text: String,
    kind: Kind,
}

impl Shown {
    fn text(text: &str) -> Self {
        Self { text: one_line(text), kind: Kind::Text }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn show(value: &Data, format: Option<&Format>) -> Shown {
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
        Shown { text, kind: if year { Kind::Period } else { Kind::Number } }
    };
    match value {
        Data::Empty => Shown::text(""),
        Data::String(text) => Shown::text(text),
        Data::Int(n) => number(*n as f64),
        Data::Float(n) => number(*n),
        Data::Bool(yes) => Shown { text: if *yes { "DOĞRU" } else { "YANLIŞ" }.into(), kind: Kind::Number },
        Data::DateTime(at) => Shown { text: date(at), kind: Kind::Period },
        Data::DateTimeIso(text) | Data::DurationIso(text) => Shown { text: text.clone(), kind: Kind::Period },
        Data::Error(e) => Shown { text: e.to_string(), kind: Kind::Number },
    }
}

/// Excel'in sakladığı on beş anlamlı basamak ve Türkçe ondalık virgülü: 0.1+0.2 → `0,3`.
fn decimal(value: f64, decimals: Option<usize>) -> String {
    if value != 0.0 && !(1e-6..1e15).contains(&value.abs()) {
        return format!("{value:e}").replace('.', ",");
    }
    let whole = (value.abs().max(1.0).log10().floor() as usize) + 1;
    let text = format!("{value:.*}", decimals.unwrap_or(15usize.saturating_sub(whole)));
    let text = if decimals.is_none() && text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    text.replace('.', ",")
}

fn date(at: &ExcelDateTime) -> String {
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

/// Hücreleri satır satır metne çevirir.
#[derive(Clone)]
struct Table {
    out: String,
    limit: usize,
    started: Instant,
    row: Vec<(u32, Shown)>,
    /// İşlenen satır; okuyucu hücreleri satır sırasıyla verir.
    at: u32,
    last: Option<u32>,
    header: Vec<(u32, String)>,
    /// Yeni bir tablo başladı, sütun adları henüz görülmedi.
    seeking: bool,
    block: usize,
    full: bool,
}

impl Table {
    fn new(limit: usize, started: Instant) -> Self {
        Self { out: String::new(), limit, started, row: Vec::new(), at: 0, last: None, header: Vec::new(), seeking: true, block: 0, full: false }
    }

    /// Sınır dolduysa `false`.
    fn cell(&mut self, (row, col): (u32, u32), shown: Shown) -> bool {
        if row != self.at {
            self.end_row();
            self.at = row;
        }
        if !shown.text.is_empty() && !self.full {
            self.row.push((col, shown));
        }
        !self.full
    }

    fn end_row(&mut self) {
        let row = std::mem::take(&mut self.row);
        if row.is_empty() || self.full {
            return;
        }
        if self.out.len() >= self.limit || (self.at.is_multiple_of(1024) && self.started.elapsed() > PATIENCE) {
            self.full = true;
            return;
        }
        if self.last.is_some_and(|last| self.at > last + 1) {
            self.seeking = true;
            self.block = 0;
        }
        self.last = Some(self.at);
        if row.len() == 1 {
            return self.line(&row[0].1.text, false);
        }
        if std::mem::take(&mut self.seeking) && row.iter().any(|(_, c)| c.kind == Kind::Text) && row.iter().all(|(_, c)| c.kind != Kind::Number && c.text.len() <= 120) {
            self.header = row.into_iter().map(|(col, c)| (col, c.text)).collect();
            self.block = 0;
            let names = self.names();
            return if names.len() <= WIDE { self.line("", true) } else { self.line(&names, false) };
        }
        let names: HashMap<u32, &str> = self.header.iter().map(|(col, name)| (*col, name.as_str())).collect();
        if names.is_empty() {
            let line = row.iter().map(|(_, c)| c.text.as_str()).collect::<Vec<_>>().join(" | ");
            return self.line(&line, false);
        }
        let values: HashMap<u32, &str> = row.iter().map(|(col, c)| (*col, c.text.as_str())).collect();
        let columns: BTreeSet<u32> = names.keys().chain(values.keys()).copied().collect();
        let line = columns.iter().map(|col| values.get(col).copied().unwrap_or("")).collect::<Vec<_>>().join(" | ");
        let line = line.trim_end_matches([' ', '|']);
        if self.names().len() <= WIDE && self.names().len() + line.len() < BLOCK {
            return self.line(line, true);
        }
        // Geniş satır: her değer kendi sütun adıyla; bölünürse her bölüm satırın ilk değeriyle başlar.
        let pairs: Vec<String> = row.iter().map(|(col, c)| names.get(col).map_or(c.text.clone(), |name| format!("{name}: {}", c.text))).collect();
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

    fn names(&self) -> String {
        self.header.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(" | ")
    }

    /// Satırı yazar; blok dolunca yeni blok, gerekiyorsa sütun adlarıyla başlar.
    fn line(&mut self, line: &str, with_names: bool) {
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

    fn finish(mut self) -> String {
        self.end_row();
        if self.full {
            self.out.push_str(&format!("\n\n[Bu sayfanın ilk {} satırı okundu; kalanı arama sınırını aşıyor.]", self.last.map_or(0, |r| r + 1)));
        }
        self.out
    }
}

/// `#` ile başlayan satır başlık, ``` ile başlayan satır kod bloğu sanılmasın.
fn safe_line(line: &str) -> String {
    if ["#", "```", "~~~"].iter().any(|mark| line.starts_with(mark)) { format!("- {line}") } else { line.to_string() }
}

/// Sunumun metni: slaytlar gösterim sırasıyla; başlık, metin, tablo, grafik, SmartArt, konuşmacı notu ve yorumlar.
pub fn extract_slides_text(path: &Path) -> Result<String, String> {
    let bytes = read_document(path, "PowerPoint")?;
    guarded(path, "PowerPoint", move || slides_text(bytes))
}

fn slides_text(bytes: Vec<u8>) -> Result<String, String> {
    const MAIN: &str = "ppt/presentation.xml";
    let mut package = Package::open(bytes)?;
    let started = Instant::now();
    let parts = package.relations(MAIN)?;
    let order = slide_order(&package.read(MAIN)?)?;
    let mut out = String::new();
    let mut unread = Vec::new();
    for (index, id) in order.iter().enumerate() {
        let number = index + 1;
        if started.elapsed() > PATIENCE {
            return Err("okuma çok uzun sürdü".into());
        }
        let slide = parts.get(id).ok_or_else(|| "slayt dosyada yok".to_string()).and_then(|(_, part)| slide_text(&mut package, part));
        match slide {
            Ok((title, body)) if !title.is_empty() || !body.is_empty() => {
                let heading = if title.is_empty() { format!("# Slayt {number}") } else { format!("# Slayt {number}: {title}") };
                out.push_str(&format!("{heading}\n\n{body}\n\n"));
            }
            Ok(_) => {}
            Err(e) if e.contains("64 MB") => return Err(e),
            Err(_) => unread.push(number.to_string()),
        }
    }
    let out = out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string();
    match (out.is_empty(), unread.is_empty()) {
        (true, true) => Err("içinde metin yok; slaytlar resim olabilir".into()),
        (true, false) => Err("slaytları bozuk".into()),
        (false, true) => Ok(out),
        (false, false) => Ok(format!("{out}\n\n[Okunamayan slaytlar: {}]", unread.join(", "))),
    }
}

/// Slaytların gösterim sırası. Dosya adındaki sayı, slaytın eklendiği sırayı söyler.
fn slide_order(xml: &[u8]) -> Result<Vec<String>, String> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut order = Vec::new();
    loop {
        match reader.read_event().map_err(|e| format!("XML bozuk: {e}"))? {
            Event::Start(t) | Event::Empty(t) if t.local_name().as_ref() == "sldId" => order.extend(attribute(&t, "r:id")),
            Event::Eof => return Ok(order),
            _ => {}
        }
    }
}

fn slide_text(package: &mut Package, part: &str) -> Result<(String, String), String> {
    let drawing = Drawing::read(&package.read(part)?)?;
    let links = package.relations(part)?;
    let mut title = String::new();
    let mut body: Vec<String> = Vec::new();
    for shape in drawing.shapes {
        match shape.role.as_str() {
            "title" | "ctrTitle" if title.is_empty() => title = one_line(&shape.text),
            "sldNum" | "dt" | "ftr" | "hdr" => {}
            _ => body.push(shape.text),
        }
    }
    if drawing.hidden {
        body.insert(0, "(Gizli slayt)".into());
    }
    // Grafik ve SmartArt slaytta yalnızca bir bağlantıdır, içeriği ayrı dosyadadır.
    for id in &drawing.linked {
        let Some((kind, target)) = links.get(id) else { continue };
        let read = package.read(target);
        let text = match kind.as_str() {
            "chart" => read.and_then(|xml| chart_text(&xml)),
            "diagramData" => read.and_then(|xml| Drawing::read(&xml)).map(|d| d.all_text()),
            _ => continue,
        };
        body.extend(text.ok().filter(|t| !t.is_empty()));
    }
    let mut extra: Vec<_> = links.values().filter(|(kind, _)| kind == "notesSlide" || kind == "comments").collect();
    extra.sort_by_key(|(kind, target)| (kind != "notesSlide", target));
    for (kind, target) in extra {
        let Ok(drawing) = package.read(target).and_then(|xml| Drawing::read(&xml)) else { continue };
        let (label, text) = match kind.as_str() {
            "notesSlide" => ("Konuşmacı notu", drawing.shapes.into_iter().filter(|s| s.role == "body").map(|s| s.text).collect::<Vec<_>>().join("\n")),
            _ => ("Yorum", drawing.all_text()),
        };
        if !text.trim().is_empty() {
            body.push(format!("{label}: {}", text.trim()));
        }
    }
    Ok((title, body.join("\n\n")))
}

struct Shape {
    /// Yer tutucunun türü (`title`, `body`, `sldNum` …); yoksa boş.
    role: String,
    text: String,
}

/// Slayt, not, yorum ve SmartArt dosyalarının ortak çizim dilindeki metni.
#[derive(Default)]
struct Drawing {
    shapes: Vec<Shape>,
    linked: Vec<String>,
    hidden: bool,
}

impl Drawing {
    fn read(xml: &[u8]) -> Result<Self, String> {
        let mut reader = quick_xml::Reader::from_reader(xml);
        let mut drawing = Self::default();
        let (mut role, mut lines, mut line, mut cells): (String, Vec<String>, String, Vec<String>) = Default::default();
        let (mut in_text, mut in_table, mut skipping) = (false, false, 0usize);
        loop {
            let event = reader.read_event().map_err(|e| format!("XML bozuk: {e}"))?;
            // Eski sürümler için olan `Fallback` kopyası ve slayt numarası alanı atlanır.
            if skipping > 0 {
                match &event {
                    Event::Start(_) => skipping += 1,
                    Event::End(_) => skipping -= 1,
                    Event::Eof => break,
                    _ => {}
                }
                continue;
            }
            match &event {
                Event::Start(t) | Event::Empty(t) => {
                    let open = matches!(event, Event::Start(_));
                    match t.name().as_ref() {
                        "mc:Fallback" if open => skipping = 1,
                        "a:fld" if open && attribute(t, "type").is_some_and(|kind| kind == "slidenum") => skipping = 1,
                        "p:sld" => drawing.hidden = attribute(t, "show").is_some_and(|show| show == "0" || show == "false"),
                        "p:ph" => role = attribute(t, "type").unwrap_or_else(|| "body".into()),
                        "a:t" | "p:text" => in_text = open,
                        "a:br" => line.push(if in_table { ' ' } else { '\n' }),
                        "a:tbl" => in_table = true,
                        "a:tr" => cells.clear(),
                        "c:chart" | "dgm:relIds" => drawing.linked.extend(attribute(t, "r:id").or_else(|| attribute(t, "r:dm"))),
                        "p:cNvPr" => {
                            if let Some(about) = attribute(t, "descr").map(|d| one_line(&d)).filter(|d| !d.is_empty()) {
                                lines.push(format!("Görsel: {about}"));
                            }
                        }
                        _ => {}
                    }
                }
                Event::Text(t) if in_text => line.push_str(t),
                Event::CData(t) if in_text => line.push_str(t),
                Event::GeneralRef(r) if in_text => push_reference(r, &mut line),
                Event::End(t) => match t.name().as_ref() {
                    "a:t" => in_text = false,
                    "a:p" if in_table => line.push(' '),
                    "a:p" | "p:text" => {
                        in_text = false;
                        let text = std::mem::take(&mut line);
                        lines.extend(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(safe_line));
                    }
                    "a:tc" => cells.push(one_line(&std::mem::take(&mut line))),
                    "a:tr" if cells.iter().any(|c| !c.is_empty()) => lines.push(safe_line(&cells.join(" | "))),
                    "a:tbl" => in_table = false,
                    "p:sp" | "p:graphicFrame" | "p:pic" | "p:cxnSp" => drawing.close(&mut role, &mut lines),
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
        }
        drawing.close(&mut role, &mut lines);
        Ok(drawing)
    }

    fn close(&mut self, role: &mut String, lines: &mut Vec<String>) {
        let (role, lines) = (std::mem::take(role), std::mem::take(lines));
        if !lines.is_empty() {
            self.shapes.push(Shape { role, text: lines.join("\n") });
        }
    }

    fn all_text(self) -> String {
        self.shapes.into_iter().map(|s| s.text).collect::<Vec<_>>().join("\n")
    }
}

/// Grafiğin başlığı ve serileri: `Satış: Ocak = 120; Şubat = 140`.
fn chart_text(xml: &[u8]) -> Result<String, String> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut path: Vec<String> = Vec::new();
    let (mut title, mut out): (String, Vec<String>) = Default::default();
    let (mut name, mut names, mut values): (String, Vec<String>, Vec<String>) = Default::default();
    let mut text = String::new();
    loop {
        match reader.read_event().map_err(|e| format!("XML bozuk: {e}"))? {
            Event::Start(t) => {
                path.push(t.local_name().as_ref().to_string());
                text.clear();
            }
            Event::Text(t) => text.push_str(&t),
            Event::GeneralRef(r) => push_reference(&r, &mut text),
            Event::End(_) => {
                let inside = |tag: &str| path.iter().any(|p| p == tag);
                match path.last().map(String::as_str) {
                    Some("t") if inside("title") && !inside("valAx") && !inside("catAx") => title.push_str(&text),
                    Some("v") if inside("ser") => {
                        let value = one_line(&text);
                        if inside("cat") || inside("xVal") {
                            names.push(value);
                        } else if inside("val") || inside("yVal") {
                            values.push(value.parse().map_or(value, |n| decimal(n, None)));
                        } else if inside("tx") {
                            name = value;
                        }
                    }
                    Some("ser") => {
                        let points: Vec<String> = values.iter().enumerate().map(|(i, v)| names.get(i).map_or(v.clone(), |n| format!("{n} = {v}"))).collect();
                        let label = if name.is_empty() { "Seri" } else { &name };
                        if !points.is_empty() {
                            out.push(format!("{label}: {}", points.join("; ")));
                        }
                        name.clear();
                        names.clear();
                        values.clear();
                    }
                    _ => {}
                }
                path.pop();
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let title = one_line(&title);
    if !title.is_empty() || !out.is_empty() {
        out.insert(0, format!("Grafik: {title}").trim_end_matches([' ', ':']).to_string());
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
#[path = "office_tests.rs"]
mod tests;
