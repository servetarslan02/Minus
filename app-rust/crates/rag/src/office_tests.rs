//! Dosyalar gerçek programlarla üretildi: XlsxWriter, openpyxl, python-pptx, LibreOffice (.xls) ve msoffcrypto (parola).

use super::*;
use std::io::Write;

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)).unwrap()
}

fn zip_of(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Tek sayfalık, yalnızca verilen satırları taşıyan çalışma kitabı.
fn workbook(rows: &str) -> Vec<u8> {
    const TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    zip_of(&[
        ("_rels/.rels", &format!(r#"<Relationships><Relationship Id="r1" Type="{TYPE}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml", r#"<workbook xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="r1"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", &format!(r#"<Relationships><Relationship Id="r1" Type="{TYPE}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#)),
        ("xl/worksheets/sheet1.xml", &format!("<worksheet><sheetData>{rows}</sheetData></worksheet>")),
    ])
}

fn text_cell(at: &str, text: &str) -> String {
    format!(r#"<c r="{at}" t="inlineStr"><is><t>{text}</t></is></c>"#)
}

#[test]
fn every_sheet_is_read_with_results_dates_and_turkish_letters() {
    let text = workbook_text(sample("satis.xlsx"), MAX_SHEET_TEXT).unwrap();
    for line in [
        "# Satışlar",
        "2026 Satış Raporu",
        "- # | Ürün | Şehir | Tarih | Adet | Tutar | KDV",
        "2 | Radyatör | Iğdır | 01.04.2026 | 40 | 18250,50 ₺ | %20",
        " | Toplam |  |  | 352 | 1323250,50 ₺ | #DIV/0!",
        "Çağrı Işık | yok sonra aranacak",
        "Kazan & pompa <2> | 31.12.2026 14:30 | 26:30 | 08:15 | 0,3 | DOĞRU",
        "# Maliyet (gizli sayfa)",
    ] {
        assert!(text.lines().any(|l| l == line), "{line}\n---\n{text}");
    }
    assert!(!text.contains("SUM") && !text.contains("# Boş"), "{text}");
}

#[test]
fn the_old_binary_format_reads_the_same() {
    let text = workbook_text(sample("satis.xls"), MAX_SHEET_TEXT).unwrap();
    for line in ["3 | Boru | Şırnak | 23.04.2026 | 300 | 1250000 | 0,01", "Gülşen Öztürk | 0212 000 00 00", "# Maliyet (gizli sayfa)"] {
        assert!(text.lines().any(|l| l == line), "{line}\n---\n{text}");
    }
}

#[test]
fn a_formula_without_a_stored_result_shows_itself() {
    let text = workbook_text(sample("hesaplanmamis.xlsx"), MAX_SHEET_TEXT).unwrap();
    assert!(text.ends_with("Toplam | =SUM(B2:B3)"), "{text}");
}

#[test]
fn passwords_damage_and_empty_files_say_why() {
    assert!(workbook_text(sample("parolali.xlsx"), 100).unwrap_err().contains("parola"));
    assert!(slides_text(sample("parolali.pptx")).unwrap_err().contains("parola"));
    for name in ["satis.xlsx", "satis.xls", "sunum.pptx"] {
        let whole = sample(name);
        for cut in [whole.len() / 2, whole.len() - 200, 600, 8] {
            let half = whole[..cut].to_vec();
            let read = if name.ends_with("pptx") { slides_text(half) } else { workbook_text(half, MAX_SHEET_TEXT) };
            // Eski biçimde dosyanın sonu boş dolgu olabilir; okunabiliyorsa doğru okunmalı.
            assert!(read.as_ref().is_err() || read.as_ref().is_ok_and(|t| t.contains("Iğdır")), "{name} {cut}: {read:?}");
        }
    }
    assert!(workbook_text(b"PK\x03\x04 cop".to_vec(), 100).is_err() && workbook_text(b"a;b;c".to_vec(), 100).is_err());
    assert!(workbook_text(workbook(""), 100).unwrap_err().contains("metin yok"));
    let dir = std::env::temp_dir().join(format!("minus_office_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["bos.xlsx", "bos.pptx"] {
        std::fs::write(dir.join(name), b"").unwrap();
        assert!(crate::extract_document(&dir.join(name)).unwrap_err().contains("boş"));
    }
    // Uzantısı yanlış dosya, içeriğinden tanınır.
    std::fs::write(dir.join("eski.XLSX"), sample("satis.xls")).unwrap();
    assert!(crate::extract_document(&dir.join("eski.XLSX")).unwrap().contains("Iğdır"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_damaged_sheet_does_not_hide_the_others() {
    let mut package = zip::ZipArchive::new(Cursor::new(sample("satis.xlsx"))).unwrap();
    let mut parts = Vec::new();
    for i in 0..package.len() {
        let mut part = package.by_index(i).unwrap();
        let (name, mut xml) = (part.name().unwrap().into_owned(), String::new());
        std::io::Read::read_to_string(&mut part, &mut xml).unwrap();
        if name.ends_with("sheet1.xml") {
            xml.truncate(xml.len() / 2);
        }
        parts.push((name, xml));
    }
    let broken = zip_of(&parts.iter().map(|(n, x)| (n.as_str(), x.as_str())).collect::<Vec<_>>());
    let text = workbook_text(broken, MAX_SHEET_TEXT).unwrap();
    assert!(text.contains("Kazan & pompa") && text.contains("[Okunamayan sayfalar: Satışlar]"), "{text}");
}

#[test]
fn far_apart_cells_do_not_fill_the_memory() {
    let rows = format!("<row r=\"1\">{}</row><row r=\"1048576\">{}</row>", text_cell("A1", "ilk"), text_cell("XFD1048576", "son"));
    assert_eq!(workbook_text(workbook(&rows), MAX_SHEET_TEXT).unwrap(), "# S\n\nilk\n\nson");
}

#[test]
fn a_long_table_repeats_its_column_names_in_every_piece() {
    let row = |i: usize, a: &str, b: &str| format!("<row r=\"{i}\">{}{}</row>", text_cell(&format!("A{i}"), a), text_cell(&format!("B{i}"), b));
    let rows: String = (1..=400).map(|i| if i == 1 { row(1, "Müşteri", "Şehir") } else { row(i, &format!("Ad{i}"), "İzmir") }).collect();
    let text = workbook_text(workbook(&rows), MAX_SHEET_TEXT).unwrap();
    let pieces = crate::text::split(&text, false);
    assert!(pieces.len() > 4 && pieces.iter().all(|p| p.text.contains("Müşteri | Şehir") && p.heading == "S"), "{pieces:?}");
    for i in 2..=400 {
        assert!(text.lines().any(|l| l == format!("Ad{i} | İzmir")));
    }
}

#[test]
fn a_wide_row_keeps_each_value_with_its_column_name() {
    let column = |i: usize| if i < 26 { char::from(b'A' + i as u8).to_string() } else { format!("A{}", char::from(b'A' + (i - 26) as u8)) };
    let row = |r: usize, text: &dyn Fn(usize) -> String| format!("<row r=\"{r}\">{}</row>", (0..50).map(|i| text_cell(&format!("{}{r}", column(i)), &text(i))).collect::<String>());
    let text = workbook_text(workbook(&(row(1, &|i| format!("Ölçüm sütunu {i}")) + &row(2, &|i| format!("değer{i} {}", "x".repeat(20))))), MAX_SHEET_TEXT).unwrap();
    assert!((0..50).all(|i| text.contains(&format!("Ölçüm sütunu {i}: değer{i} "))), "{text}");
    assert!(text.lines().skip(4).filter(|l| !l.is_empty()).all(|l| l.starts_with("Ölçüm sütunu 0: değer0") && l.len() <= BLOCK + 130), "{text}");
}

#[test]
fn a_huge_workbook_is_cut_and_says_so() {
    let rows: String = (1..=5000).map(|i| format!("<row r=\"{i}\">{}<c r=\"B{i}\"><v>{i}</v></c></row>", text_cell(&format!("A{i}"), "kalem"))).collect();
    let text = workbook_text(workbook(&rows), 10_000).unwrap();
    assert!(text.len() < 10_300 && text.ends_with("kalanı arama sınırını aşıyor.]"), "{}", &text[text.len() - 200..]);
}

#[test]
fn numbers_look_as_they_do_in_excel() {
    let shown = |value: f64, code: &str| show(&Data::Float(value), Some(&Format::of(code))).text;
    assert_eq!(shown(0.185, "0.0%"), "%18,5");
    assert_eq!(shown(33.33333, "#,##0.00"), "33,33");
    assert_eq!(shown(1234.5, r#"[$₺-41F]#,##0.00;[Red]-[$₺-41F]#,##0.00"#), "1234,50 ₺");
    assert_eq!(shown(1234.0, "#,##0\" TL\""), "1234 TL");
    assert_eq!(shown(7.0, "[$-41F]General"), "7");
    assert_eq!((shown(1e20, "General"), shown(-0.5, ""), shown(0.0, ""), shown(123456789012.0, "")), ("1e20".into(), "-0,5".into(), "0".into(), "123456789012".into()));
}

#[test]
fn slides_come_in_show_order_with_tables_charts_and_notes() {
    let text = slides_text(sample("sunum.pptx")).unwrap();
    let headings: Vec<&str> = text.lines().filter(|l| l.starts_with("# ")).collect();
    assert_eq!(headings, ["# Slayt 1: Isıtma Projesi", "# Slayt 2: Maliyet", "# Slayt 3: Kazan seçimi", "# Slayt 4: Yedek plan"]);
    for part in [
        "Şırnak ve Iğdır & çevresi",
        "Kalem | Tutar\nBoru | 55.000 TL\nİşçilik | 90.000 TL",
        "Grafik: Aylık satış\nSatış: Ocak = 120; Şubat = 140,5",
        "- # numaralı hat",
        "Konuşmacı notu: Bütçe toplantısında İbrahim sorabilir: garanti 5 yıl.",
        "(Gizli slayt)\n\nGruptaki kutu",
    ] {
        assert!(text.contains(part), "{part}\n---\n{text}");
    }
}

#[test]
fn slide_numbers_duplicates_and_empty_decks_are_left_out() {
    let deck = |slide: &str| {
        let links = |id: &str, kind: &str, target: &str| format!(r#"<Relationships><Relationship Id="{id}" Type="x/{kind}" Target="{target}"/></Relationships>"#);
        slides_text(zip_of(&[
            ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="1" r:id="a"/><p:sldId id="2" r:id="yok"/></p:sldIdLst></p:presentation>"#),
            ("ppt/_rels/presentation.xml.rels", &links("a", "slide", "/ppt/slides/slide1.xml")),
            ("ppt/slides/slide1.xml", &format!("<p:sld>{slide}</p:sld>")),
            ("ppt/slides/_rels/slide1.xml.rels", &links("s", "diagramData", "../diagrams/data1.xml")),
            ("ppt/diagrams/data1.xml", "<dgm:dataModel><a:p><a:r><a:t>Akış adımı</a:t></a:r></a:p></dgm:dataModel>"),
        ]))
    };
    let shape = |role: &str, text: &str| format!(r#"<p:sp><p:nvPr><p:ph type="{role}"/></p:nvPr><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:sp>"#);
    let text = deck(&format!(
        r#"{}{}<mc:AlternateContent><mc:Choice>{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent><a:p><a:fld type="slidenum"><a:rPr/><a:t>77</a:t></a:fld></a:p><p:graphicFrame><dgm:relIds r:dm="s"/></p:graphicFrame>"#,
        shape("sldNum", "99"), shape("ftr", "altbilgi"), shape("body", "TEK"), shape("body", "TEK")
    ))
    .unwrap();
    assert_eq!(text, "# Slayt 1\n\nTEK\n\nAkış adımı\n\n[Okunamayan slaytlar: 2]");
    let empty = zip_of(&[("ppt/presentation.xml", "<p:presentation/>")]);
    assert!(slides_text(empty).unwrap_err().contains("metin yok"));
    assert!(slides_text(zip_of(&[("word/document.xml", "<w:document/>")])).is_err(), "Word dosyası sunum değildir");
}

#[test]
fn a_deck_that_unpacks_too_big_is_refused() {
    let big = " ".repeat(65 * 1024 * 1024);
    assert!(slides_text(zip_of(&[("ppt/presentation.xml", &big)])).unwrap_err().contains("64 MB"));
}

/// Elle düzenlenmiş gerçek tablolar gibi: üstte bilgi satırları, birleşik iki satırlı başlık, birleşik bölge sütunu, form, boş satırlar.
#[test]
fn untidy_sheets_keep_each_value_under_its_own_name() {
    let text = workbook_text(sample("daginik.xlsx"), MAX_SHEET_TEXT).unwrap();
    let has = |block: &str| assert!(text.contains(block), "{block}\n---\n{text}");
    has("Dönem | 2026 ilk yarı\n\nBölge | Şehir | Ocak Adet | Ocak Tutar | Şubat Adet | Şubat Tutar\nDoğu | Iğdır | 10 | 1000 | 11 | 1100\nDoğu | Ağrı | 17 | 1700 | 18 | 1870");
    has("Batı | Aydın | 45 | 4500 | 46 | 4950");
    has("Müşteri | Ahmet Yılmaz\nAdres | Kadıköy İstanbul\nCihaz | Kombi 24 kW\nArıza | Su kaçırıyor\nÜcret | 1500");
    has("Kod | Ad | Stok\nK0 | Parça 0 | 0\nK1 | Parça 1 | 5");
    has("Hesap | Bakiye\nKasa | 1.250,75");
}

#[test]
fn information_rows_above_a_long_table_are_not_taken_for_its_names() {
    let row = |i: usize, cells: &[&str]| format!("<row r=\"{i}\">{}</row>", cells.iter().zip("ABCDE".chars()).map(|(c, l)| text_cell(&format!("{l}{i}"), c)).collect::<String>());
    let rows: String = [row(1, &["Firma", "Kuzey Isı"]), row(2, &["Kod", "Ad", "Raf", "Not"])].into_iter().chain((3..200).map(|i| row(i, &[&format!("K{i}"), "Vana", "B-4", "tamam", "adsız"]))).collect();
    let text = workbook_text(workbook(&rows), MAX_SHEET_TEXT).unwrap();
    assert!(text.matches("Kod | Ad | Raf | Not").count() > 4 && text.matches("Firma").count() == 1, "{text}");
}

#[test]
fn a_missing_cell_does_not_shift_the_others() {
    let rows = format!("<row r=\"1\">{}{}{}</row><row r=\"2\">{}<c r=\"D2\"><v>7</v></c><c r=\"C2\"><v>5</v></c></row>", text_cell("A1", "Ad"), text_cell("B1", "Alış"), text_cell("C1", "Satış"), text_cell("A2", "Vana"));
    assert_eq!(workbook_text(workbook(&rows), MAX_SHEET_TEXT).unwrap(), "# S\n\nAd | Alış | Satış\nVana |  | 5 | 7");
}

#[test]
fn dates_on_a_chart_axis_are_written_as_dates() {
    let chart = "<c:chart><c:ser><c:cat><c:numRef><c:numCache><c:formatCode>dd.mm.yyyy</c:formatCode><c:pt idx=\"0\"><c:v>46096</c:v></c:pt></c:numCache></c:numRef></c:cat><c:val><c:numRef><c:numCache><c:formatCode>General</c:formatCode><c:pt idx=\"0\"><c:v>46096</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:chart>";
    assert_eq!(chart_text(chart.as_bytes()).unwrap(), "Grafik\nSeri: 15.03.2026 = 46096");
}
