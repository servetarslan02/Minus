//! Sunum dosyalarındaki yazı, çizim ve grafikleri okur.

use super::*;

/// Sunumun metni: slaytlar gösterim sırasıyla; başlık, metin, tablo, grafik, SmartArt, konuşmacı notu ve yorumlar.
pub fn extract_slides_text(path: &Path) -> Result<String, String> {
    let bytes = read_document(path, "PowerPoint")?;
    guarded(path, "PowerPoint", move || slides_text(bytes))
}

pub(super) fn slides_text(bytes: Vec<u8>) -> Result<String, String> {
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
pub(super) fn slide_order(xml: &[u8]) -> Result<Vec<String>, String> {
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

pub(super) fn slide_text(package: &mut Package, part: &str) -> Result<(String, String), String> {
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

pub(super) struct Shape {
    /// Yer tutucunun türü (`title`, `body`, `sldNum` …); yoksa boş.
    pub(super) role: String,
    pub(super) text: String,
}

/// Slayt, not, yorum ve SmartArt dosyalarının ortak çizim dilindeki metni.
#[derive(Default)]
pub(super) struct Drawing {
    pub(super) shapes: Vec<Shape>,
    pub(super) linked: Vec<String>,
    pub(super) hidden: bool,
}

impl Drawing {
    pub(super) fn read(xml: &[u8]) -> Result<Self, String> {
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

    pub(super) fn close(&mut self, role: &mut String, lines: &mut Vec<String>) {
        let (role, lines) = (std::mem::take(role), std::mem::take(lines));
        if !lines.is_empty() {
            self.shapes.push(Shape { role, text: lines.join("\n") });
        }
    }

    pub(super) fn all_text(self) -> String {
        self.shapes.into_iter().map(|s| s.text).collect::<Vec<_>>().join("\n")
    }
}

/// Grafiğin başlığı ve serileri: `Satış: Ocak = 120; Şubat = 140`.
pub(super) fn chart_text(xml: &[u8]) -> Result<String, String> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut path: Vec<String> = Vec::new();
    let (mut title, mut out): (String, Vec<String>) = Default::default();
    let (mut name, mut names, mut values): (String, Vec<String>, Vec<String>) = Default::default();
    let mut text = String::new();
    let mut dated = false;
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
                    Some("formatCode") if inside("cat") || inside("xVal") => dated = text.contains(['y', 'd']),
                    Some("v") if inside("ser") => {
                        let value = one_line(&text);
                        let in_names = dated && (inside("cat") || inside("xVal"));
                        let value = match value.parse().ok().filter(|_| in_names) {
                            Some(day) => date(&ExcelDateTime::new(day, calamine::ExcelDateTimeType::DateTime, false)),
                            None => value,
                        };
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
                        dated = false;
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
