// CSV, JSON ve Excel'den gelen satırlar: ayrıştırma, sayı tanıma, arama ve sıralama. Satırlar dizi olarak durur.

export const MAX_ROWS = 1_000_000;

export function detectDelimiter(head) {
  const counts = { "\t": 0, ";": 0, ",": 0, "|": 0 };
  let quoted = false;
  for (const ch of head) {
    if (ch === '"') quoted = !quoted;
    else if (!quoted && ch === "\n") break;
    else if (!quoted && ch in counts) counts[ch] += 1;
  }
  return Object.entries(counts).reduce((best, e) => (e[1] > best[1] ? e : best), [",", 0])[0];
}

/** Parça parça beslenen CSV okuyucusu. Dosya inerken satırlar `rows` içine eklenir. */
export function csvReader() {
  const rows = [];
  let rest = "";
  let delim = null;
  let full = false;

  const eat = (last) => {
    const s = rest;
    let at = 0; // işlenmiş son satırın bitişi
    let i = 0;
    let row = [];
    const push = () => {
      if (row.length > 1 || row[0].trim()) rows.push(row);
      if (rows.length > MAX_ROWS) full = true;
      row = [];
    };
    while (i <= s.length && !full) {
      let cell;
      if (s[i] === '"') {
        let end = i + 1;
        for (;;) {
          end = s.indexOf('"', end);
          if (end < 0 || (s[end + 1] === '"')) {
            if (end < 0) break;
            end += 2;
          } else break;
        }
        if (end < 0 || (!last && end + 1 >= s.length)) {
          if (!last) break;
          if (end < 0) end = s.length;
        }
        cell = s.slice(i + 1, end).replaceAll('""', '"');
        i = end + 1;
        // Kapanan tırnaktan sonra kalan harfler hücreye aittir.
        const tail = i;
        while (i < s.length && s[i] !== delim && s[i] !== "\n") i += 1;
        if (i > tail) cell += s.slice(tail, i).replace(/\r$/, "");
      } else {
        const from = i;
        while (i < s.length && s[i] !== delim && s[i] !== "\n") i += 1;
        cell = s.slice(from, i);
        if (cell.endsWith("\r")) cell = cell.slice(0, -1);
      }
      if (i >= s.length) {
        if (!last) break;
        if (row.length || cell) {
          row.push(cell);
          push();
        }
        at = s.length;
        break;
      }
      row.push(cell);
      if (s[i] === "\n") {
        push();
        at = i + 1;
      }
      i += 1;
    }
    rest = s.slice(at);
  };

  return {
    rows,
    get full() {
      return full;
    },
    push(chunk) {
      if (full) return;
      rest += chunk;
      if (delim === null) {
        if (!rest.includes("\n") && rest.length < 65536) return;
        rest = rest.replace(/^\uFEFF/, "");
        delim = detectDelimiter(rest);
      }
      eat(false);
    },
    end() {
      if (delim === null) {
        rest = rest.replace(/^\uFEFF/, "");
        delim = detectDelimiter(rest);
      }
      if (!full) eat(true);
      return rows;
    },
  };
}

export function parseCsv(text) {
  const r = csvReader();
  r.push(String(text || ""));
  return toTable(r.end());
}

/** İlk satırı başlık sayar; boş ve tekrar eden başlıkları adlandırır. */
export function toTable(rows) {
  const width = rows.slice(0, 200).reduce((m, r) => Math.max(m, r.length), 0);
  const seen = new Map();
  const columns = Array.from({ length: width }, (_, i) => {
    const base = String(rows[0]?.[i] ?? "").trim() || `Sütun ${i + 1}`;
    const n = (seen.get(base) || 0) + 1;
    seen.set(base, n);
    return n === 1 ? base : `${base} (${n})`;
  });
  return { columns, rows: rows.slice(1) };
}

const cellText = (v) => (v === null || v === undefined ? "" : typeof v === "object" ? JSON.stringify(v) : String(v));

/** Nesne listesi tabloya döner; tablo olmayan JSON için `null`. */
export function jsonTable(data) {
  let list = Array.isArray(data) ? data : null;
  if (!list && data && typeof data === "object") {
    const lists = Object.values(data).filter((v) => Array.isArray(v) && v.length && typeof v[0] === "object" && v[0]);
    if (lists.length === 1) list = lists[0];
  }
  if (!list?.length || !list.every((v) => v && typeof v === "object" && !Array.isArray(v))) return null;
  const keys = new Set();
  for (const item of list.slice(0, 500)) for (const k of Object.keys(item)) keys.add(k);
  if (!keys.size || keys.size > 200) return null;
  const columns = [...keys];
  return { columns, rows: list.slice(0, MAX_ROWS).map((item) => columns.map((k) => (Object.hasOwn(item, k) ? cellText(item[k]) : ""))) };
}

const NUMERIC = /^[-+−]?[₺$€£]?\s?\d[\d.,\s\u00a0']*\s?(?:%|[₺$€£]|TL|KB|MB|GB)?$/i;

/** "1.234,50" ve "1,234.50" ikisini de okur. `comma`: sütunda ondalık ayırıcı virgül. Sayı değilse `NaN`. */
export function readNumber(text, comma) {
  const s = String(text).trim();
  if (!NUMERIC.test(s)) return NaN;
  let d = s.replace(/[^\d.,+\-−]/g, "").replace("−", "-");
  d = comma ? d.replaceAll(".", "").replace(",", ".") : d.replaceAll(",", "");
  return d && d !== "-" ? Number(d) : NaN;
}

/** Sütundaki sayılar virgüllü mü yazılmış? */
export function usesComma(values) {
  let comma = 0;
  let dot = 0;
  for (const v of values) {
    const s = String(v).trim();
    if (!NUMERIC.test(s)) continue;
    const c = s.lastIndexOf(",");
    const p = s.lastIndexOf(".");
    if (c >= 0 && p >= 0) c > p ? (comma += 3) : (dot += 3);
    else if (c >= 0) /,\d{3}$/.test(s) ? (dot += (s.match(/,/g).length > 1 ? 3 : 0.5)) : (comma += 2);
    else if (p >= 0) /^\D?\d{1,3}(?:\.\d{3})+$/.test(s) ? (comma += s.match(/\./g).length > 1 ? 3 : 0.5) : (dot += 2);
  }
  return comma > dot;
}

/** Her sütun için: sayı mı, virgüllü mü, ekranda kaç harf genişliğinde. */
export function describeColumns({ columns, rows }, share = 0.9) {
  const sample = rows.length <= 400 ? rows : [...rows.slice(0, 200), ...rows.slice(-200)];
  return columns.map((name, i) => {
    const values = sample.map((r) => r[i] ?? "").filter((v) => v !== "");
    const comma = usesComma(values);
    const numeric = values.length > 0 && values.filter((v) => !Number.isNaN(readNumber(v, comma))).length >= values.length * share && !values.every((v) => /^0\d/.test(v));
    const chars = values.reduce((m, v) => Math.max(m, Math.min(44, String(v).length)), Math.min(30, name.length + 3));
    return { name, numeric, comma, chars: Math.max(5, chars) };
  });
}

const fold = (s) => String(s).toLocaleLowerCase("tr-TR");
const folded = new WeakMap(); // satır dizisi -> küçük harfli satırlar; ikinci harften sonra arama anında biter

/** Aramaya uyan satırların sıra numaraları. Boşlukla ayrılan sözcüklerin hepsi satırda geçmeli. */
export function filterRows(rows, query) {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (!words.length) return Array.from(rows, (_, i) => i);
  let lines = folded.get(rows);
  if (lines?.length !== rows.length) folded.set(rows, (lines = rows.map((r) => fold(r.join("\u0001")))));
  const out = [];
  for (let i = 0; i < lines.length; i += 1) if (words.every((w) => lines[i].includes(w))) out.push(i);
  return out;
}

/** Sıra numaralarını sütuna göre dizer. Boş hücreler her yönde sonda kalır, eşitler yerini korur. */
export function sortRows(rows, order, col, info, dir) {
  const sign = dir === "desc" ? -1 : 1;
  const key = new Float64Array(rows.length);
  if (info.numeric) for (const i of order) key[i] = rows[i][col] ? readNumber(rows[i][col], info.comma) : NaN;
  else {
    // Aynı metinler bir kez karşılaştırılır.
    const names = [...new Set(order.map((i) => rows[i][col] ?? ""))].sort(new Intl.Collator("tr", { numeric: true }).compare);
    const rank = new Map(names.map((n, r) => [n, n === "" ? NaN : r]));
    for (const i of order) key[i] = rank.get(rows[i][col] ?? "");
  }
  return order.slice().sort((a, b) => {
    const x = key[a];
    const y = key[b];
    if (Number.isNaN(x) || Number.isNaN(y)) return Number.isNaN(x) - Number.isNaN(y) || a - b;
    return (x - y) * sign || a - b;
  });
}

export function toCsv({ columns, rows }, order) {
  const q = (v) => (/[";\n\r]/.test(v) ? `"${String(v).replaceAll('"', '""')}"` : String(v ?? ""));
  const lines = [columns, ...(order ? order.map((i) => rows[i]) : rows)].map((r) => columns.map((_, i) => q(r[i] ?? "")).join(";"));
  return `\uFEFF${lines.join("\r\n")}`;
}
