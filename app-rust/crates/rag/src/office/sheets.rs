//! Excel dosyalarının sayfalarını okur.

use super::*;

pub(super) const PATIENCE: Duration = Duration::from_secs(120);

/// Bir dosyadan aranabilir yapılan metnin sınırı; büyük çalışma kitabında sayfalar arasında paylaşılır.
pub(super) const MAX_SHEET_TEXT: usize = 4 * 1024 * 1024;

/// Excel'in belleğe bütün alınan parçaları (ortak metinler, biçimler) açıldığında bundan büyük olamaz.
pub(super) const MAX_STRINGS_BYTES: u64 = 256 * 1024 * 1024;

/// Tablo bu boyda bloklara bölünür ve her bloğun başında sütun adları yinelenir. Taşınan satırlarla birlikte tek parçaya sığar.
pub(super) const BLOCK: usize = 1030;

/// Sütun adları aranırken bir tablonun başından bakılan satır sayısı.
pub(super) const LOOK: usize = 12;

/// Sütun adları ya da satır bundan uzunsa değerler adlarıyla yan yana yazılır.
pub(super) const WIDE: usize = 350;

pub(super) type File = Cursor<Vec<u8>>;

/// Çalışma kitabının metni: her sayfa bir başlık, her satır ` | ` ile ayrılmış hücreler. Formüllerin sonucu okunur.
pub fn extract_sheet_text(path: &Path) -> Result<String, String> {
    let bytes = read_document(path, "Excel")?;
    guarded(path, "Excel", move || workbook_text(bytes, MAX_SHEET_TEXT))
}

pub(super) fn workbook_text(bytes: Vec<u8>, limit: usize) -> Result<String, String> {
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

pub(super) fn all_sheets<R: Reader<File>>(mut book: R, limit: usize, read: impl Fn(&mut R, &str, &mut Table) -> Result<(), String>) -> Result<String, String> {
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

pub(super) fn read_xlsx(book: &mut Xlsx<File>, sheet: &str, table: &mut Table) -> Result<(), String> {
    fn pass(book: &mut Xlsx<File>, sheet: &str, formulas: &HashMap<(u32, u32), String>, table: &mut Table, empty: &mut BTreeSet<(u32, u32)>) -> Result<(), String> {
        let mut cells = book.worksheet_cells_reader(sheet).map_err(|e| e.to_string())?;
        let of = |s: &calamine::Style| Format { bold: s.font.as_ref().is_some_and(|f| f.is_bold()), ..Format::of(s.number_format.as_ref().map_or("", |f| f.format_code.as_str())) };
        let formats: Vec<Format> = cells.styles().iter().map(of).collect();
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
    table.merge(book.merge_cells_by_sheet_name(sheet).unwrap_or_default());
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

pub(super) fn read_xlsb(book: &mut Xlsb<File>, sheet: &str, table: &mut Table) -> Result<(), String> {
    table.merge(book.merge_cells_by_sheet_name(sheet).unwrap_or_default());
    let mut cells = book.worksheet_cells_reader(sheet).map_err(|e| e.to_string())?;
    while let Some(cell) = cells.next_cell().map_err(|e| e.to_string())? {
        let value = Data::from(cell.get_value().clone());
        if value != Data::Empty && !table.cell(cell.get_position(), show(&value, None)) {
            break;
        }
    }
    Ok(())
}

pub(super) fn read_xls(book: &mut Xls<File>, sheet: &str, table: &mut Table) -> Result<(), String> {
    table.merge(book.merge_cells_by_sheet_name(sheet).unwrap_or_default());
    let range = book.worksheet_range(sheet).map_err(|e| e.to_string())?;
    let (top, left) = range.start().unwrap_or_default();
    for (row, col, value) in range.used_cells() {
        if !table.cell((top + row as u32, left + col as u32), show(value, None)) {
            break;
        }
    }
    Ok(())
}
