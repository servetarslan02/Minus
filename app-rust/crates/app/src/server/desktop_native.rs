//! Masaüstünü doğrudan Windows üzerinden kullanır: görüntü, öğe ağacı, fare, klavye, program açma.
//!
//! Modelin gördüğü ve yazdığı bütün koordinatlar 0-1000 ölçeğindedir (modele göre değişebilir, `screen_scale.rs`) ve o
//! sohbette en son gösterilen alana göredir (`View`). Böylece resmin küçültülmesi, ekran çözünürlüğü, ölçekleme ve ikinci ekran hesaba girmez. Ekranı değiştiren
//! her araç, ekran durulunca çekilmiş yeni görüntüyle döner; model bakmak için ayrıca tur harcamaz.
use super::*;

/// Ekranda bir dikdörtgen, gerçek piksel olarak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Modele gösterilen alan ve koordinatların sağ alt köşede ulaştığı değer (0-1000 ya da resmin piksel boyu).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub area: Area,
    pub max: (f64, f64),
}

impl View {
    pub(super) fn to_screen(self, gx: f64, gy: f64) -> Result<(i32, i32), String> {
        if !self.fits(gx, gy) {
            let (w, h) = self.max;
            return Err(format!("({gx}, {gy}) ölçeğin dışında. Son görüntünün sol üstü (0, 0), sağ altı ({w}, {h})."));
        }
        let at = |g: f64, max: f64, from: i32, len: i32| from + ((g * len as f64 / max) as i32).clamp(0, (len - 1).max(0));
        Ok((at(gx, self.max.0, self.area.x, self.area.w), at(gy, self.max.1, self.area.y, self.area.h)))
    }

    pub(super) fn fits(self, gx: f64, gy: f64) -> bool {
        (0.0..=self.max.0).contains(&gx) && (0.0..=self.max.1).contains(&gy)
    }

    pub(super) fn to_grid(self, px: i32, py: i32) -> (i32, i32) {
        let at = |p: i32, max: f64, from: i32, len: i32| (((p - from) as f64 + 0.5) * max / len.max(1) as f64).round().clamp(0.0, max) as i32;
        (at(px, self.max.0, self.area.x, self.area.w), at(py, self.max.1, self.area.y, self.area.h))
    }
}

impl Area {
    pub(super) fn holds(self, (px, py): (i32, i32)) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }

    fn pixels(self) -> i64 {
        self.w as i64 * self.h as i64
    }
}

/// Modele giden resmin boyu. Görsel modeller resmi 32 piksellik karelerle okur; boy tam kata yuvarlanır, en çok ~920 kare olur.
pub(super) fn picture_size(w: i32, h: i32, may_enlarge: bool) -> (u32, u32) {
    const MAX_PIXELS: f64 = 1280.0 * 736.0;
    let (w, h) = (w.max(1) as f64, h.max(1) as f64);
    let scale = (MAX_PIXELS / (w * h)).sqrt().min(if may_enlarge { 2.0 } else { 1.0 });
    let side = |len: f64| (((len * scale) / 32.0).round() as u32).max(1) * 32;
    (side(w), side(h))
}

pub(super) struct Frame {
    pub area: Area,
    pub bgra: Vec<u8>,
}

impl Frame {
    /// `area` içindeki pikselleri `from` görüntüsünden alır: karşılaştırmada orası değişmemiş sayılır.
    pub(super) fn take_from(&mut self, from: &Frame, area: Area) {
        if self.area != from.area {
            return;
        }
        let (me, stride) = (self.area, self.area.w as usize * 4);
        let (l, r) = ((area.x - me.x).clamp(0, me.w) as usize * 4, (area.x + area.w - me.x).clamp(0, me.w) as usize * 4);
        for y in (area.y - me.y).clamp(0, me.h)..(area.y + area.h - me.y).clamp(0, me.h) {
            let row = y as usize * stride;
            self.bgra[row + l..row + r].copy_from_slice(&from.bgra[row + l..row + r]);
        }
    }
}

/// İki görüntünün ayrıştığı en küçük dikdörtgen (ekran pikseli olarak); aynıysa `None`.
pub(super) fn changed_area(a: &Frame, b: &Frame) -> Option<Area> {
    let stride = a.area.w.max(1) as usize * 4;
    if a.area != b.area || a.bgra.len() != b.bgra.len() {
        return Some(b.area);
    }
    let (mut top, mut bottom, mut left, mut right) = (usize::MAX, 0, usize::MAX, 0);
    for (y, (ra, rb)) in a.bgra.chunks_exact(stride).zip(b.bgra.chunks_exact(stride)).enumerate() {
        if ra == rb {
            continue;
        }
        top = top.min(y);
        bottom = y;
        left = left.min(ra.iter().zip(rb).position(|(p, q)| p != q).unwrap_or(0) / 4);
        right = right.max(ra.iter().zip(rb).rposition(|(p, q)| p != q).unwrap_or(0) / 4);
    }
    (top != usize::MAX).then(|| Area {
        x: a.area.x + left as i32,
        y: a.area.y + top as i32,
        w: (right - left + 1) as i32,
        h: (bottom - top + 1) as i32,
    })
}

impl Area {
    /// `cover` bu alanın önündeyken görünür kalan parçalar.
    pub(super) fn minus(self, cover: Area) -> Vec<Area> {
        let (l, t) = (self.x.max(cover.x), self.y.max(cover.y));
        let (r, b) = ((self.x + self.w).min(cover.x + cover.w), (self.y + self.h).min(cover.y + cover.h));
        if l >= r || t >= b {
            return vec![self];
        }
        let parts = [
            Area { h: t - self.y, ..self },
            Area { y: b, h: self.y + self.h - b, ..self },
            Area { x: self.x, y: t, w: l - self.x, h: b - t },
            Area { x: r, y: t, w: self.x + self.w - r, h: b - t },
        ];
        parts.into_iter().filter(|a| a.w > 0 && a.h > 0).collect()
    }

    /// Yanıp sönen yazı imleci: birkaç piksel enli bu değişiklik işlemin sonucu değildir.
    pub(super) fn is_caret(self) -> bool {
        self.w <= 3 && self.h <= 60
    }
}

/// Modelin gördüğü resimde `point` çevresi ile şimdiki ekran artık başka şey mi gösteriyor?
pub(super) fn target_moved(seen: &Frame, now: &Frame, point: (i32, i32)) -> bool {
    const HALF: i32 = 24;
    if seen.area != now.area || !seen.area.holds(point) {
        return false;
    }
    let (w, h) = (seen.area.w, seen.area.h);
    let (cx, cy) = (point.0 - seen.area.x, point.1 - seen.area.y);
    let (mut all, mut differ) = (0u32, 0u32);
    for y in (cy - HALF).max(0)..(cy + HALF).min(h) {
        for x in (cx - HALF).max(0)..(cx + HALF).min(w) {
            let i = (y as usize * w as usize + x as usize) * 4;
            all += 1;
            // Üzerine gelince hafifçe renk değiştiren düğme aynı düğmedir.
            differ += u32::from((0..3).any(|c| seen.bgra[i + c].abs_diff(now.bgra[i + c]) > 48));
        }
    }
    differ * 100 > all * 40
}

/// `Button|Kaydet`, `role:Button|name:Kaydet`, `id:btnSave`, `#btnSave` ya da yalnız `Kaydet`.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Selector {
    pub role: Option<String>,
    pub name: Option<String>,
    pub id: Option<String>,
}

pub(super) fn parse_selector(raw: &str) -> Selector {
    let mut out = Selector::default();
    let last = raw.rsplit(">>").next().unwrap_or(raw).trim();
    let parts: Vec<&str> = last.split('|').map(str::trim).filter(|p| !p.is_empty()).collect();
    for (i, part) in parts.iter().enumerate() {
        let low = part.to_ascii_lowercase();
        let value = |skip: usize| Some(part[skip..].trim().to_string()).filter(|s| !s.is_empty());
        if low.starts_with("role:") {
            out.role = value(5);
        } else if low.starts_with("name:") || low.starts_with("text:") {
            out.name = value(5);
        } else if low.starts_with("nativeid:") {
            out.id = value(9);
        } else if low.starts_with("id:") {
            out.id = value(3);
        } else if let Some(id) = part.strip_prefix('#') {
            out.id = Some(id.to_string());
        } else if i == 0 && parts.len() > 1 {
            out.role = Some(part.to_string());
        } else {
            out.name = Some(part.to_string());
        }
    }
    out
}

#[derive(Clone, Debug)]
pub(super) struct Element {
    pub role: &'static str,
    pub name: String,
    pub id: String,
    pub area: Area,
    /// Alanın içindeki yazı.
    pub value: String,
    /// "seçili", "açık", "devre dışı" ya da boş.
    pub state: &'static str,
}

impl Element {
    pub(super) fn center(&self) -> (i32, i32) {
        (self.area.x + self.area.w / 2, self.area.y + self.area.h / 2)
    }

    pub(super) fn line(&self, view: View) -> String {
        let (x, y) = view.to_grid(self.center().0, self.center().1);
        let id = if self.id.is_empty() { String::new() } else { format!(" | id={}", self.id) };
        let value = if self.value.is_empty() || self.value == self.name { String::new() } else { format!(" = {}", json!(shorten_value(&self.value))) };
        let state = if self.state.is_empty() { String::new() } else { format!(" | {}", self.state) };
        format!("[{}] \"{}\"{value}{state}{id} | center=({x}, {y})", self.role, shorten(&self.name))
    }

    /// `filter` adda, türde, kimlikte ve alanın içindeki yazıda aranır.
    pub(super) fn matches(&self, folded: &str) -> bool {
        let fold = minus_core::fold_tr_lower;
        fold(self.role) == folded || [&self.name, &self.id, &self.value].iter().any(|t| fold(t).contains(folded))
    }

    /// Uzun listede yer kalmazsa önce yazılar, sonra liste satırları düşer; düğme ve yazı alanı kalır.
    fn weight(&self) -> u8 {
        match self.role {
            "Text" => 2,
            "ListItem" | "TreeItem" | "DataItem" => 1,
            _ => 0,
        }
    }

    /// Pencere çerçevesinin ve kaydırma çubuğunun düğmeleri; işlemden sonraki kısa listede yer tutmaz.
    fn is_frame(&self) -> bool {
        self.role == "Button" && matches!(self.id.as_str(), "Minimize" | "Maximize" | "Restore" | "UpButton" | "DownButton" | "UpPageButton" | "DownPageButton")
    }
}

fn shorten(text: &str) -> String {
    let flat = text.trim();
    if flat.chars().count() <= 160 { flat.to_string() } else { flat.chars().take(160).chain(['…']).collect() }
}

/// Alanın içindeki yazı olduğu gibi: sondaki boş satır görünmezse model kendi bastığı Enter'ı göremez ve yazıyı bozar.
/// Uzun yazının başı ve sonu kalır; ekleme sona yapılır.
fn shorten_value(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let count = text.chars().count();
    if count <= 240 {
        return text;
    }
    let start: String = text.chars().take(120).collect();
    let end: String = text.chars().skip(count - 110).collect();
    format!("{start} … {end}")
}

/// Düğmenin, sekmenin ya da satırın üstündeki yazı o öğenin adıyla aynıdır; ikinci kez sayılmaz.
pub(super) fn drop_inner_labels(all: &mut Vec<Element>) {
    let owners: Vec<(Area, String)> = all.iter().filter(|e| e.role != "Text").map(|e| (e.area, e.name.clone())).collect();
    all.retain(|e| e.role != "Text" || !owners.iter().any(|(area, name)| area.holds(e.center()) && name.contains(e.name.trim())));
}

/// Modele yazılacak öğe satırları ve sığmayanların sayısı; sıra ekrandaki gibi kalır.
pub(super) fn element_lines(all: &[&Element], view: View, most: usize, brief: bool) -> (Vec<String>, usize) {
    let mut kept: Vec<(usize, &Element)> = all.iter().copied().enumerate().filter(|(_, e)| !brief || !e.is_frame()).collect();
    let total = kept.len();
    kept.sort_by_key(|(i, e)| (e.weight(), *i));
    kept.truncate(most);
    kept.sort_by_key(|(i, _)| *i);
    (kept.iter().map(|(_, e)| e.line(view)).collect(), total - kept.len())
}

/// Seçiciye en iyi uyan tek öğe. Birden çok eşit aday varsa tahmin etmez, adayları sayar.
pub(super) fn pick_element<'a>(all: &'a [Element], want: &Selector, view: View) -> Result<&'a Element, String> {
    let fold = minus_core::fold_tr_lower;
    let (role, name, id) = (want.role.as_deref().map(fold), want.name.as_deref().map(fold), want.id.as_deref());
    let rank = |e: &Element| -> Option<u8> {
        if role.as_ref().is_some_and(|r| fold(e.role) != *r) || id.is_some_and(|i| e.id != i) {
            return None;
        }
        let Some(name) = &name else { return Some(0) };
        let shown = fold(&e.name);
        let close = if shown == *name || fold(&e.id) == *name { 0 } else if shown.starts_with(name.as_str()) { 1 } else if shown.contains(name.as_str()) { 2 } else { return None };
        // Aynı adı taşıyan düz yazı değil, kullanılabilen öğe istenmiştir.
        Some(close * 2 + u8::from(e.role == "Text" && role.is_none()))
    };
    let best = all.iter().filter_map(rank).min().ok_or("Seçiciye uyan öğe bulunamadı.")?;
    let found: Vec<&Element> = all.iter().filter(|e| rank(e) == Some(best)).collect();
    if let [one] = found[..] {
        return Ok(one);
    }
    let lines: Vec<String> = found.iter().take(8).map(|e| e.line(view)).collect();
    Err(format!("Seçiciye {} öğe uyuyor; istediğinin center değerini x, y olarak ver:\n{}", found.len(), lines.join("\n")))
}

pub(super) fn number(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// `{x, y}` ya da `{coordinate: [x, y]}`; yerel modeller ikisini de yazar.
pub(super) fn point_arg(args: &Value, x: &str, y: &str) -> Option<(f64, f64)> {
    if let Some(both) = number(args.get(x)).zip(number(args.get(y))) {
        return Some(both);
    }
    let list = (x == "x").then(|| args.get("coordinate").or_else(|| args.get("coordinates")))??.as_array()?;
    number(list.first()).zip(number(list.get(1)))
}

pub(super) fn flag(args: &Value, key: &str) -> bool {
    args.get(key).is_some_and(|v| v == &json!(true) || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")))
}

pub(super) fn text_arg<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().filter_map(|k| args.get(*k)?.as_str()).map(str::trim).find(|s| !s.is_empty())
}

/// Komut satırları `powershell` aracının denetiminden geçmeden yazıyla kullanılamasın diye buradan açılmaz.
pub(super) fn is_shell_app(name: &str) -> bool {
    let low = minus_core::fold_tr_lower(name);
    let low = low.trim_end_matches(".exe");
    matches!(low, "cmd" | "wt" | "pwsh" | "bash" | "wsl") || ["powershell", "terminal", "komut istemi", "command prompt"].iter().any(|s| low.contains(s))
}

/// Çok kullanılan yerleşik programların Türkçe ve İngilizce adları.
pub(super) fn app_names(name: &str) -> Vec<String> {
    const SAME: &[&[&str]] = &[
        &["hesap makinesi", "calculator", "calc"],
        &["not defteri", "notepad"],
        &["ayarlar", "settings"],
        &["paint", "mspaint"],
        &["görev yöneticisi", "task manager", "taskmgr"],
        &["ekran alıntısı aracı", "snipping tool", "snippingtool"],
    ];
    let low = minus_core::fold_tr_lower(name.trim()).trim_end_matches(".exe").to_string();
    let same = SAME.iter().find(|set| set.iter().any(|n| minus_core::fold_tr_lower(n) == low));
    let mut out = vec![low];
    for n in same.into_iter().flat_map(|set| set.iter()).map(|n| minus_core::fold_tr_lower(n)) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

#[cfg(not(windows))]
pub(super) fn run(_home: &agent_mcp_bridge::FileHome, _who: &Caller, _tool: &str, _args: &Value, _has_terminator: bool) -> Option<String> {
    None
}

#[cfg(windows)]
pub(super) use windows_side::{run, watch_opened};

#[cfg(windows)]
#[path = "desktop_windows.rs"]
mod windows_side;

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(area: Area) -> View {
        View { area, max: (1000.0, 1000.0) }
    }

    #[test]
    fn a_field_shows_its_last_empty_line_and_both_ends_of_a_long_text() {
        assert_eq!(shorten_value("bir\r\niki\r"), "bir\niki\n");
        let long = format!("baş{}son", "x".repeat(500));
        let shown = shorten_value(&long);
        assert!(shown.starts_with("baş") && shown.ends_with("son") && shown.chars().count() < 240, "{shown}");
    }

    const SECOND: Area = Area { x: -1920, y: 120, w: 1920, h: 1080 };

    #[test]
    fn grid_points_land_where_the_model_saw_them_on_any_monitor() {
        assert_eq!(grid(SECOND).to_screen(0.0, 0.0), Ok((-1920, 120)));
        assert_eq!(grid(SECOND).to_screen(500.0, 500.0), Ok((-960, 660)));
        assert_eq!(grid(SECOND).to_screen(1000.0, 1000.0), Ok((-1, 1199)), "sağ alt köşe ekranın içinde kalır");
        for area in [SECOND, Area { x: 0, y: 0, w: 3840, h: 2160 }, Area { x: 300, y: 40, w: 211, h: 97 }] {
            for (px, py) in [(area.x, area.y), (area.x + 7, area.y + 90), (area.x + area.w - 1, area.y + area.h - 1)] {
                let (gx, gy) = grid(area).to_grid(px, py);
                let (bx, by) = grid(area).to_screen(gx as f64, gy as f64).unwrap();
                assert!((bx - px).abs() <= area.w / 1000 + 1 && (by - py).abs() <= area.h / 1000 + 1, "{area:?} {px},{py} -> {bx},{by}");
            }
        }
        assert!(grid(SECOND).to_screen(1400.0, 300.0).unwrap_err().contains("(1000, 1000)"), "piksel yazan modele ölçek söylenir");
        // FlashCUA'nın Qwen4 ayarındaki gibi resmin pikselini yazan model.
        let pixel = View { area: SECOND, max: (1280.0, 736.0) };
        assert_eq!(pixel.to_screen(640.0, 368.0), Ok((-960, 660)));
        assert_eq!(pixel.to_grid(-960, 660), (640, 368));
        assert!(pixel.to_screen(640.0, 900.0).is_err());
    }

    #[test]
    fn pictures_stay_small_and_regions_are_enlarged() {
        assert_eq!(picture_size(1920, 1080, false), (1280, 736));
        assert_eq!(picture_size(1280, 736, false), (1280, 736));
        for (w, h) in [(3840, 2160), (2560, 1600), (1080, 1920), (5120, 1440)] {
            let (pw, ph) = picture_size(w, h, false);
            assert!((pw / 32) * (ph / 32) <= 960, "{w}x{h} -> {pw}x{ph}");
        }
        assert_eq!(picture_size(320, 160, true), (640, 320));
        assert_eq!(picture_size(3, 2, true), (32, 32));
    }

    fn frame(paint: &[(Area, u8)]) -> Frame {
        let area = Area { x: 100, y: 50, w: 200, h: 120 };
        let mut bgra = vec![255; (area.w * area.h * 4) as usize];
        for (a, v) in paint {
            for y in a.y..a.y + a.h {
                for x in a.x..a.x + a.w {
                    let i = (((y - area.y) * area.w + x - area.x) * 4) as usize;
                    bgra[i..i + 3].fill(*v);
                }
            }
        }
        Frame { area, bgra }
    }

    #[test]
    fn a_change_is_located_and_a_moved_target_is_noticed() {
        let spot = Area { x: 150, y: 80, w: 20, h: 10 };
        let (blank, one) = (frame(&[]), frame(&[(spot, 0)]));
        assert_eq!(changed_area(&blank, &blank), None);
        assert_eq!(changed_area(&blank, &one), Some(spot));
        let caret = Area { x: 160, y: 80, w: 2, h: 16 };
        assert!(changed_area(&blank, &frame(&[(caret, 0)])).unwrap().is_caret() && !spot.is_caret());
        let button = Area { x: 180, y: 90, w: 60, h: 60 };
        let (shown, hover, gone) = (frame(&[(button, 100)]), frame(&[(button, 125)]), frame(&[]));
        assert!(!target_moved(&shown, &hover, (210, 120)), "üzerine gelme rengi");
        assert!(target_moved(&shown, &gone, (210, 120)));
        assert!(!target_moved(&shown, &gone, (110, 60)), "uzaktaki değişiklik");
    }

    #[test]
    fn our_own_window_is_left_out_except_where_it_is_covered() {
        let ours = Area { x: 120, y: 60, w: 100, h: 80 };
        let front = Area { x: 200, y: 100, w: 60, h: 60 };
        let pieces = ours.minus(front);
        assert_eq!(pieces.iter().map(|a| a.pixels()).sum::<i64>(), 100 * 80 - 20 * 40);
        assert!(pieces.iter().all(|a| !a.holds((205, 110))));
        assert_eq!(ours.minus(Area { x: 0, y: 0, w: 50, h: 50 }), [ours]);
        assert!(ours.minus(Area { x: 0, y: 0, w: 900, h: 900 }).is_empty());
        let now = frame(&[(Area { x: 130, y: 70, w: 10, h: 10 }, 0), (Area { x: 205, y: 110, w: 5, h: 5 }, 0)]);
        let mut before = frame(&[]);
        pieces.iter().for_each(|a| before.take_from(&now, *a));
        assert_eq!(changed_area(&before, &now), Some(Area { x: 205, y: 110, w: 5, h: 5 }), "yalnız öndeki pencerenin değişikliği");
        before.take_from(&now, Area { x: -50, y: -50, w: 5000, h: 5000 });
        assert_eq!(changed_area(&before, &now), None);
    }

    #[test]
    fn selectors_are_read_in_every_written_form() {
        let sel = |role: Option<&str>, name: Option<&str>, id: Option<&str>| Selector { role: role.map(Into::into), name: name.map(Into::into), id: id.map(Into::into) };
        assert_eq!(parse_selector("Button|Kaydet"), sel(Some("Button"), Some("Kaydet"), None));
        assert_eq!(parse_selector("role:Button|name:Kaydet"), sel(Some("Button"), Some("Kaydet"), None));
        assert_eq!(parse_selector("Window|Not >> Button|Aç"), sel(Some("Button"), Some("Aç"), None));
        assert_eq!(parse_selector("#save"), sel(None, None, Some("save")));
        assert_eq!(parse_selector("Dosya adı"), sel(None, Some("Dosya adı"), None));
    }

    #[test]
    fn an_ambiguous_element_is_reported_not_guessed() {
        let view = grid(Area { x: 0, y: 0, w: 1000, h: 1000 });
        let el = |role, name: &str, x| Element { role, name: name.into(), id: String::new(), area: Area { x, y: 10, w: 20, h: 20 }, value: String::new(), state: "" };
        let all = [el("Button", "Kaydet", 0), el("Button", "Farklı Kaydet", 100), el("Edit", "Ad", 200), el("Button", "Sil", 300), el("Button", "Sil", 400)];
        assert_eq!(pick_element(&all, &parse_selector("KAYDET"), view).unwrap().area.x, 0);
        assert_eq!(pick_element(&all, &parse_selector("farklı"), view).unwrap().area.x, 100);
        let err = pick_element(&all, &parse_selector("Button|Sil"), view).unwrap_err();
        assert!(err.contains("(311, 21)") && err.contains("(411, 21)"), "{err}");
        assert!(pick_element(&all, &parse_selector("Yok"), view).is_err());
    }

    #[test]
    fn the_list_tells_what_is_written_and_keeps_the_controls_when_it_is_cut() {
        let view = grid(Area { x: 0, y: 0, w: 1000, h: 1000 });
        let el = |role, name: &str, id: &str, value: &str, x| Element { role, name: name.into(), id: id.into(), area: Area { x, y: 10, w: 20, h: 20 }, value: value.into(), state: "" };
        let mut all = vec![
            el("Text", "Ekran 22.500", "CalculatorResults", "", 0),
            el("ListItem", "a.txt", "", "", 100),
            el("Button", "Kaydet", "1", "", 200),
            el("Text", "Kaydet", "", "", 200),
            el("Edit", "Dosya adı:", "1001", "hesap\n.txt", 300),
            el("Button", "Ekranı kapla", "Maximize", "", 400),
        ];
        drop_inner_labels(&mut all);
        assert_eq!(all.len(), 5, "düğmenin üstündeki yazı ikinci kez sayılmaz");
        assert!(all[3].line(view).starts_with(r#"[Edit] "Dosya adı:" = "hesap\n.txt" | id=1001"#), "{}", all[3].line(view));
        assert_eq!(pick_element(&all, &parse_selector("Edit|1001"), view).unwrap().role, "Edit");
        let found = |f: &str| all.iter().filter(|e| e.matches(&minus_core::fold_tr_lower(f))).count();
        assert_eq!((found("text"), found("22.500"), found("hesap"), found("Button")), (1, 1, 1, 2));
        let refs: Vec<&Element> = all.iter().collect();
        let (lines, left) = element_lines(&refs, view, 2, true);
        assert!(lines[0].contains("Kaydet") && lines[1].contains("Dosya adı") && left == 2, "{lines:?}");
    }

    #[test]
    fn points_flags_and_app_names_are_lenient() {
        assert_eq!(point_arg(&json!({"x": "512", "y": 30.5}), "x", "y"), Some((512.0, 30.5)));
        assert_eq!(point_arg(&json!({"coordinate": [5, 6]}), "x", "y"), Some((5.0, 6.0)));
        assert_eq!(point_arg(&json!({"x": 1}), "x", "y"), None);
        assert!(flag(&json!({"submit": "True"}), "submit") && !flag(&json!({"submit": 0}), "submit"));
        assert!(app_names("Hesap Makinesi").contains(&"calc".to_string()));
        assert!(is_shell_app("Windows PowerShell") && is_shell_app("CMD.exe") && !is_shell_app("Not Defteri"));
    }
}
