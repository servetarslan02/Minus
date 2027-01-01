// Excel ve PowerPoint dosyalarının okunması. İkisi de içinde XML olan zip'tir; formül çalıştırılmaz, dosyadaki son sonuç gösterilir.
import { toTable } from "./table.js";

const MAX_SHEET_ROWS = 100_000;
const MAX_UNPACKED = 300 * 1024 * 1024;

async function unpack(data) {
  const { default: JSZip } = await import("jszip");
  const zip = await JSZip.loadAsync(data);
  let room = MAX_UNPACKED;
  return {
    names: Object.keys(zip.files),
    async xml(name) {
      const f = zip.file(name);
      if (!f) return null;
      room -= f._data?.uncompressedSize || 0;
      if (room < 0) throw new Error("Dosya açılınca çok büyüyor; burada gösterilmez.");
      const doc = new DOMParser().parseFromString(await f.async("string"), "application/xml");
      if (doc.getElementsByTagName("parsererror").length) throw new Error("Dosya bozuk ya da yarım yazılmış.");
      return doc;
    },
  };
}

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
  const zip = await unpack(data);
  const book = await zip.xml("xl/workbook.xml");
  if (!book) throw new Error("Bu bir Excel dosyası değil.");
  const rels = new Map(all((await zip.xml("xl/_rels/workbook.xml.rels")) || book, "Relationship").map((r) => [r.getAttribute("Id"), r.getAttribute("Target")]));
  const words = await zip.xml("xl/sharedStrings.xml");
  // Okunuş (rPh) metni hücrenin parçası değildir.
  const shared = words ? all(words, "si").map((si) => all(si, "t").filter((t) => t.parentNode.localName !== "rPh").map((t) => t.textContent).join("")) : [];
  const styles = await zip.xml("xl/styles.xml");
  const formats = new Map(styles ? all(styles, "numFmt").map((f) => [Number(f.getAttribute("numFmtId")), f.getAttribute("formatCode") || ""]) : []);
  const looks = styles && all(styles, "cellXfs")[0] ? all(all(styles, "cellXfs")[0], "xf").map((xf) => {
    const id = Number(xf.getAttribute("numFmtId"));
    const code = (formats.get(id) || "").replace(/"[^"]*"|\[[^\]]*\]|\\./g, "");
    return { date: DATE_IDS.has(id) || /[dmyhs]/i.test(code), percent: id === 9 || id === 10 || code.includes("%") };
  }) : [];
  const base1904 = all(book, "workbookPr")[0]?.getAttribute("date1904") === "1";
  const sheets = [];
  for (const s of all(book, "sheet")) {
    if (s.getAttribute("state") === "hidden" || s.getAttribute("state") === "veryHidden") continue;
    const id = s.getAttributeNS("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "id") || s.getAttribute("r:id");
    const target = rels.get(id);
    if (!target || !/worksheets/.test(target)) continue;
    const doc = await zip.xml(target.startsWith("/") ? target.slice(1) : `xl/${target}`);
    if (!doc) continue;
    const rows = [];
    let cut = false;
    for (const row of all(doc, "row")) {
      if (rows.length > MAX_SHEET_ROWS) {
        cut = true;
        break;
      }
      const out = [];
      for (const c of row.children) {
        const at = c.getAttribute("r") ? columnOf(c.getAttribute("r")) : out.length;
        const raw = all(c, "v")[0]?.textContent ?? "";
        const type = c.getAttribute("t");
        const look = looks[Number(c.getAttribute("s"))] || {};
        const value = type === "s" ? shared[Number(raw)] ?? "" : type === "inlineStr" ? text(c) : type === "b" ? (raw === "1" ? "DOĞRU" : "YANLIŞ") : type === "str" || type === "e" ? raw
          : raw === "" ? (all(c, "f").length ? "(hesaplanmamış)" : "") : look.date ? excelDate(Number(raw), base1904) : numberText(raw, look.percent);
        if (at < 16384) out[at] = value;
      }
      const line = Array.from(out, (v) => v ?? "");
      if (line.some((v) => v !== "")) rows.push(line);
    }
    sheets.push({ name: s.getAttribute("name") || `Sayfa ${sheets.length + 1}`, table: toTable(rows), cut });
  }
  if (!sheets.length) throw new Error("Dosyada gösterilecek sayfa yok.");
  return { sheets };
}

export async function readSlides(data) {
  const zip = await unpack(data);
  const show = await zip.xml("ppt/presentation.xml");
  if (!show) throw new Error("Bu bir PowerPoint dosyası değil.");
  const rels = new Map(all(await zip.xml("ppt/_rels/presentation.xml.rels"), "Relationship").map((r) => [r.getAttribute("Id"), r.getAttribute("Target")]));
  const slides = [];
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
    slides.push({ title, lines });
  }
  if (!slides.length) throw new Error("Sunumda slayt yok.");
  return slides;
}
