// Excel ve PowerPoint dosyalarının okunması. İkisi de içinde XML olan zip'tir; formül çalıştırılmaz, dosyadaki son sonuç gösterilir.
import { toTable } from "../chat/table.js";
import { openZip } from "./unzip.js";

const MAX_ROWS = 100_000;
const MAX_COLUMNS = 500;
const MAX_CELLS = 6_000_000; // bütün sayfalarda, boş hücreler de sayılır
const MAX_CHARS = 80_000_000;
const MAX_LINES = 20_000; // sunumda

const all = (node, tag) => [...node.getElementsByTagNameNS("*", tag)];
const text = (node, tag = "t") => all(node, tag).map((t) => t.textContent).join("");

/** "BC12" -> 54 */
export function columnOf(ref) {
  let n = 0;
  for (const c of ref) {
    const k = c.charCodeAt(0) - 64;
    if (k < 1 || k > 26) break;
    n = n * 26 + k;
  }
  return n - 1;
}

const DATE_IDS = new Set([14, 15, 16, 17, 18, 19, 20, 21, 22, 45, 46, 47]);
const pad = (n) => String(n).padStart(2, "0");

/** Excel günü (1900 tabanlı) okunur tarihe. */
export function excelDate(serial, base1904 = false) {
  const d = new Date(Math.round((serial + (base1904 ? 1462 : 0) - 25569) * 86400) * 1000);
  if (Number.isNaN(d.getTime())) return String(serial);
  const day = `${pad(d.getUTCDate())}.${pad(d.getUTCMonth() + 1)}.${d.getUTCFullYear()}`;
  const time = `${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}`;
  return serial < 1 ? time : time === "00:00" ? day : `${day} ${time}`;
}

const numberText = (v, percent) => {
  const n = Number(v);
  if (!Number.isFinite(n)) return v;
  return percent ? `${(n * 100).toLocaleString("tr-TR", { maximumFractionDigits: 2 })}%` : n.toLocaleString("tr-TR", { maximumFractionDigits: 10, useGrouping: false });
};

export async function readWorkbook(data) {
  const zip = await openZip(data);
  const book = await zip.xml("xl/workbook.xml");
  if (!book) throw new Error("Bu bir Excel dosyası değil.");
  const rels = new Map(all((await zip.xml("xl/_rels/workbook.xml.rels")) || book, "Relationship").map((r) => [r.getAttribute("Id"), r.getAttribute("Target")]));
  let chars = MAX_CHARS;
  const keep = (t) => {
    chars -= t.length;
    return t;
  };
  // Okunuş (rPh) metni hücrenin parçası değildir.
  const shared = [];
  await zip.pieces("xl/sharedStrings.xml", { root: "sst", item: "si" }, (doc) => {
    for (const si of all(doc, "si")) shared.push(keep(all(si, "t").filter((t) => t.parentNode.localName !== "rPh").map((t) => t.textContent).join("")));
    return chars > 0;
  });
  const styles = await zip.xml("xl/styles.xml");
  const formats = new Map(styles ? all(styles, "numFmt").map((f) => [Number(f.getAttribute("numFmtId")), f.getAttribute("formatCode") || ""]) : []);
  const looks = styles && all(styles, "cellXfs")[0] ? all(all(styles, "cellXfs")[0], "xf").map((xf) => {
    const id = Number(xf.getAttribute("numFmtId"));
    const code = (formats.get(id) || "").replace(/"[^"]*"|\[[^\]]*\]|\\./g, "");
    return { date: DATE_IDS.has(id) || /[dmyhs]/i.test(code), percent: id === 9 || id === 10 || code.includes("%") };
  }) : [];
  const base1904 = all(book, "workbookPr")[0]?.getAttribute("date1904") === "1";
  const sheets = [];
  let cells = MAX_CELLS;
  for (const s of all(book, "sheet")) {
    if (s.getAttribute("state") === "hidden" || s.getAttribute("state") === "veryHidden") continue;
    const id = s.getAttributeNS("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "id") || s.getAttribute("r:id");
    const target = rels.get(id);
    if (!target || !/worksheets/.test(target)) continue;
    const rows = [];
    let width = 0;
    let more = ""; // gösterilmeyen bölümün açıklaması
    const readRow = (row) => {
      const line = [];
      let at = -1;
      for (const c of row.children) {
        at = c.getAttribute("r") ? columnOf(c.getAttribute("r")) : at + 1;
        const raw = all(c, "v")[0]?.textContent ?? "";
        const type = c.getAttribute("t");
        const look = looks[Number(c.getAttribute("s"))] || {};
        const value = type === "s" ? shared[Number(raw)] ?? "" : type === "inlineStr" ? keep(text(c)) : type === "b" ? (raw === "1" ? "DOĞRU" : "YANLIŞ") : type === "str" || type === "e" ? keep(raw)
          : raw === "" ? (all(c, "f").length ? "(hesaplanmamış)" : "") : look.date ? excelDate(Number(raw), base1904) : numberText(raw, look.percent);
        if (value === "") continue;
        if (at >= MAX_COLUMNS) more ||= `Sayfanın ilk ${MAX_COLUMNS} sütunu gösteriliyor.`;
        else if (at >= 0) {
          while (line.length < at) line.push("");
          line[at] = value;
        }
      }
      return line;
    };
    const found = await zip.pieces(target.startsWith("/") ? target.slice(1) : `xl/${target}`, { root: "worksheet", list: "sheetData", item: "row" }, (doc) => {
      for (const row of all(doc, "row")) {
        if (rows.length > MAX_ROWS || cells <= 0 || chars <= 0) {
          more = `Sayfa çok büyük; ilk ${Math.max(0, rows.length - 1).toLocaleString("tr-TR")} satırı gösteriliyor.`;
          return false;
        }
        const line = readRow(row);
        if (!line.length) continue;
        width = Math.max(width, line.length);
        cells -= line.length;
        rows.push(line);
      }
      return true;
    });
    if (found) sheets.push({ name: s.getAttribute("name") || `Sayfa ${sheets.length + 1}`, table: toTable(rows, width), more });
  }
  if (!sheets.length) throw new Error("Dosyada gösterilecek sayfa yok.");
  return { sheets };
}

export async function readSlides(data) {
  const zip = await openZip(data);
  const show = await zip.xml("ppt/presentation.xml");
  if (!show) throw new Error("Bu bir PowerPoint dosyası değil.");
  const rels = new Map(all(await zip.xml("ppt/_rels/presentation.xml.rels"), "Relationship").map((r) => [r.getAttribute("Id"), r.getAttribute("Target")]));
  const slides = [];
  let room = MAX_LINES;
  for (const s of all(show, "sldId")) {
    const target = rels.get(s.getAttributeNS("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "id") || s.getAttribute("r:id"));
    const doc = target && (await zip.xml(target.startsWith("/") ? target.slice(1) : `ppt/${target}`));
    if (!doc) continue;
    let title = "";
    const lines = [];
    for (const shape of all(doc, "sp")) {
      const kind = all(shape, "ph")[0]?.getAttribute("type") || "";
      const paras = all(shape, "p").map((p) => text(p).trim()).filter(Boolean);
      if (/title/i.test(kind) && !title) title = paras.join(" ");
      else if (!/^(sldNum|dt|ftr)$/.test(kind)) lines.push(...paras);
    }
    for (const row of all(doc, "tr")) lines.push(all(row, "tc").map((c) => text(c)).join(" · "));
    slides.push({ title, lines: lines.slice(0, room) });
    room -= Math.min(room, lines.length);
    if (!room) {
      slides.push({ title: "Sunum çok uzun", lines: ["Kalan slaytlar burada gösterilmiyor."] });
      break;
    }
  }
  if (!slides.length) throw new Error("Sunumda slayt yok.");
  return slides;
}
