// ```chart bloğunun okunması ve ölçek hesabı. En kısa yazım: ilk satır `bar: Başlık`, altında CSV.
import { decodePath } from "../files/media.js";
import { describeColumns, parseCsv, readNumber } from "./table.js";

const TYPES = { bar: "bar", column: "bar", hbar: "hbar", "horizontal-bar": "hbar", horizontalbar: "hbar", line: "line", area: "area", pie: "pie", donut: "pie", doughnut: "pie", scatter: "scatter", point: "scatter" };
export const MAX_SERIES = 8;
const MAX_POINTS = 1500;

const fail = (why) => ({ error: why });
const typeOf = (raw) => {
  const words = String(raw || "").toLowerCase().trim().split(/[\s_]+/);
  const stacked = words.some((w) => /^stacked/.test(w));
  const key = words.map((w) => w.replace(/^stacked-?/, "")).filter(Boolean).join("-") || "bar";
  return TYPES[key] ? { type: TYPES[key], stacked } : null;
};
const list = (v) => (Array.isArray(v) ? v.map(String) : String(v || "").split(",").map((s) => s.trim()).filter(Boolean));
const yes = (v) => v === true || /^(true|yes|1|evet)$/i.test(String(v ?? ""));

/** Bloğu okur. Veri dosyadaysa `{ file, … }` döner; `chartFromTable` ile tamamlanır. */
export function parseChart(source) {
  const text = String(source || "").trim();
  if (!text) return fail("Grafik bloğu boş.");
  if (text[0] === "{" || text[0] === "[") return fromJson(text);
  const lines = text.split(/\r?\n/);
  const opts = {};
  const noType = (t) => fail(`"${t}" diye bir grafik türü yok. Kullanılabilenler: bar, hbar, line, area, pie, scatter.`);
  let at = 0;
  for (; at < lines.length; at += 1) {
    const line = lines[at].trim();
    if (!line || /^-{3,}$/.test(line)) continue;
    const kv = /^([A-Za-z-]+(?: [a-z]+)?)\s*:\s*(.*)$/.exec(line);
    const key = kv?.[1].toLowerCase();
    if (kv && typeOf(key) && !["point"].includes(key)) {
      Object.assign(opts, typeOf(key));
      if (kv[2]) opts.title = kv[2];
    } else if (kv && ["type", "title", "file", "data", "x", "y", "stacked", "unit"].includes(key)) {
      if (key === "data" && !kv[2]) continue;
      opts[key === "data" ? "file" : key] = kv[2].replace(/^["'<]|["'>]$/g, "");
    } else if (!kv && typeOf(line) && !line.includes(",")) Object.assign(opts, typeOf(line));
    else if (kv && !opts.type && !/[,;\t|]/.test(line) && /[,;\t|]/.test(lines[at + 1] || "")) return noType(kv[1]);
    else break;
  }
  if (opts.type && !TYPES[opts.type]) {
    const t = typeOf(opts.type);
    if (!t) return noType(opts.type);
    Object.assign(opts, t, { stacked: t.stacked || yes(opts.stacked) });
  }
  const spec = { type: opts.type || "bar", title: opts.title || "", stacked: yes(opts.stacked), unit: opts.unit || "", x: opts.x || "", y: list(opts.y) };
  if (opts.file) return { ...spec, file: decodePath(opts.file) };
  const body = lines.slice(at).map((l) => l.replace(/^\s*\|(.*)\|\s*$/, "$1")).filter((l) => l.trim() && !/^[\s|:-]+$/.test(l)).join("\n");
  if (!body) return fail("Grafikte veri yok. İlk satırın altına CSV yaz ya da `file:` ile bir CSV dosyası göster.");
  return chartFromTable(spec, withHeader(parseCsv(body)));
}

const isYear = (v) => /^(19|20)\d\d$/.test(String(v).trim());

/** Başlık satırı yazılmamışsa (`Kira,42000`) ilk satırı da veri sayar. Yıllar (`Ay,2025,2026`) başlıktır. */
function withHeader(t) {
  const loose = t.columns.slice(1).some((c, i) => !Number.isNaN(readNumber(c, false)) && !(isYear(c) && !t.rows.every((r) => isYear(r[i + 1] ?? ""))));
  if (!loose) return t;
  const names = t.columns.length === 2 ? ["", "Değer"] : t.columns.map((_, i) => (i ? `Seri ${i}` : ""));
  return { ...t, columns: names, rows: [t.columns, ...t.rows] };
}

function fromJson(text) {
  let j;
  try {
    j = JSON.parse(text);
  } catch {
    return fail("Grafiğin JSON yazımı bozuk. Daha kolayı: ilk satıra `bar: Başlık`, altına CSV yaz.");
  }
  if (Array.isArray(j)) j = { data: j };
  const t = typeOf(j.type || j.mark?.type || j.mark || "bar");
  if (!t) return fail(`"${j.type || j.mark}" diye bir grafik türü yok. Kullanılabilenler: bar, hbar, line, area, pie, scatter.`);
  const o = j.options || {};
  const title = j.title?.text || j.title || o.title?.text || o.plugins?.title?.text || "";
  const spec = { ...t, title: String(title), unit: j.unit || "", stacked: t.stacked || yes(j.stacked) || yes(o.scales?.y?.stacked) || yes(o.scales?.x?.stacked), x: j.x || j.encoding?.x?.field || "", y: list(j.y || j.encoding?.y?.field) };
  if (o.indexAxis === "y" && t.type === "bar") spec.type = "hbar";
  if (j.file) return { ...spec, file: decodePath(j.file) };
  const d = j.data ?? j;
  // Chart.js biçimi: { data: { labels, datasets } }
  if (Array.isArray(d.datasets)) {
    const pts = d.datasets.some((s) => s.data?.[0] && typeof s.data[0] === "object" && !Array.isArray(s.data[0]));
    if (pts) return finish({ ...spec, xName: "x", labels: null }, d.datasets.map((s, i) => ({ name: s.label || `Seri ${i + 1}`, points: (s.data || []).map((p) => [Number(p.x), Number(p.y)]) })));
    return finish({ ...spec, xName: "" }, d.datasets.map((s, i) => ({ name: s.label || `Seri ${i + 1}`, values: (s.data || []).map(num) })), (d.labels || d.datasets[0]?.data?.map((_, i) => i + 1) || []).map(String));
  }
  if (Array.isArray(d.labels) && Array.isArray(d.values)) return finish({ ...spec, xName: "" }, [{ name: spec.title || "Değer", values: d.values.map(num) }], d.labels.map(String));
  const rows = Array.isArray(d) ? d : Array.isArray(d.values) ? d.values : null;
  if (!rows?.length) return fail("Grafikte veri yok. İlk satırın altına CSV yaz ya da `file:` ile bir CSV dosyası göster.");
  const table = Array.isArray(rows[0]) ? { columns: rows[0].map(String), rows: rows.slice(1).map((r) => r.map(String)) } : { columns: Object.keys(rows[0]), rows: rows.map((r) => Object.keys(rows[0]).map((k) => String(r[k] ?? ""))) };
  return chartFromTable(spec, table);
}

const num = (v) => (v === null || v === undefined || v === "" ? null : typeof v === "number" ? v : Number.isNaN(Number(v)) ? null : Number(v));

/** Tablodan çizilecek grafik. Yatay eksen ilk metin sütunu, değerler kalan sayı sütunlarıdır; `x` ve `y` ile değişir. */
export function chartFromTable(spec, table) {
  if (!table.rows.length) return fail("Tabloda başlıktan başka satır yok.");
  const info = describeColumns(table, 0.5);
  const find = (name) => info.findIndex((c) => c.name.toLocaleLowerCase("tr-TR") === String(name).trim().toLocaleLowerCase("tr-TR"));
  const has = `Sütunlar: ${table.columns.slice(0, 12).join(", ")}.`;
  for (const name of [spec.x, ...spec.y].filter(Boolean)) if (find(name) < 0) return fail(`"${name}" sütunu yok. ${has}`);
  const numeric = info.map((c, i) => (c.numeric ? i : -1)).filter((i) => i >= 0);
  const scatter = spec.type === "scatter";
  const xi = spec.x ? find(spec.x) : scatter ? numeric[0] ?? -1 : Math.max(0, info.findIndex((c) => !c.numeric));
  const ys = (spec.y.length ? spec.y.map(find) : numeric.filter((i) => i !== xi)).filter((i) => info[i].numeric);
  if (!ys.length || xi < 0) return fail(`Grafiğe çizilecek sayı sütunu bulunamadı. ${has}`);
  const read = (row, i) => {
    const v = readNumber(row[i] ?? "", info[i].comma);
    return Number.isNaN(v) ? null : v;
  };
  if (scatter) return finish({ ...spec, xName: info[xi].name, labels: null }, ys.map((i) => ({ name: info[i].name, points: table.rows.map((r) => [read(r, xi), read(r, i)]) })));
  return finish({ ...spec, xName: info[xi].name }, ys.map((i) => ({ name: info[i].name, values: table.rows.map((r) => read(r, i)) })), table.rows.map((r) => String(r[xi] ?? "").trim()));
}

function finish(spec, series, labels) {
  const notes = [];
  if (spec.type === "scatter") {
    let sets = series.map((s) => ({ name: s.name, points: (s.points || s.values.map((v, i) => [i + 1, v])).filter(([a, b]) => Number.isFinite(a) && Number.isFinite(b)) })).filter((s) => s.points.length);
    if (!sets.length) return fail("Dağılım grafiği için iki sayı sütunu gerekir.");
    if (sets.length > 3) notes.push(`${sets.length} seriden ilk 3'ü gösteriliyor`);
    sets = sets.slice(0, 3);
    return { ...spec, series: sets, labels: null, notes };
  }
  let sets = series.filter((s) => s.values?.some((v) => Number.isFinite(v)));
  if (!sets.length || !labels.length) return fail("Grafikte sayı yok.");
  if (spec.type === "pie") {
    let parts = labels.map((name, i) => ({ name, value: sets[0].values[i] })).filter((p) => p.value > 0).sort((a, b) => b.value - a.value);
    if (!parts.length) return fail("Pasta grafiğinde sıfırdan büyük değer yok.");
    if (parts.length > MAX_SERIES) parts = [...parts.slice(0, MAX_SERIES - 1), { name: "Diğer", value: parts.slice(MAX_SERIES - 1).reduce((a, p) => a + p.value, 0) }];
    return { ...spec, parts, valueName: sets[0].name, labels, series: sets.slice(0, 1), notes };
  }
  if (sets.length > MAX_SERIES) {
    notes.push(`${sets.length} seriden ilk ${MAX_SERIES}'i gösteriliyor`);
    sets = sets.slice(0, MAX_SERIES);
  }
  if (labels.length > MAX_POINTS) {
    notes.push(`${labels.length.toLocaleString("tr-TR")} satır ${MAX_POINTS.toLocaleString("tr-TR")} noktaya seyreltildi`);
    const pick = Array.from({ length: MAX_POINTS }, (_, i) => Math.round((i * (labels.length - 1)) / (MAX_POINTS - 1)));
    sets = sets.map((s) => ({ ...s, values: pick.map((i) => s.values[i]) }));
    labels = pick.map((i) => labels[i]);
  }
  return { ...spec, series: sets, labels, notes };
}

/** Eksende okunur aralıklar: 1, 2, 2,5 ya da 5'in katları. */
export function niceTicks(min, max, count = 5) {
  if (min === max) {
    if (min === 0) max = 1;
    else if (min > 0) min = 0;
    else max = 0;
  }
  const raw = (max - min) / count;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].find((m) => m * mag >= raw * 0.999) * mag;
  const lo = Math.floor(min / step + 1e-9) * step;
  const hi = Math.ceil(max / step - 1e-9) * step;
  return Array.from({ length: Math.round((hi - lo) / step) + 1 }, (_, i) => Number((lo + i * step).toPrecision(12)));
}

/** Değer ekseninin kapladığı aralık. Çubuk ve alan sıfırdan başlar. */
export function valueRange({ type, series, stacked }) {
  let min = Infinity;
  let max = -Infinity;
  const see = (v) => {
    if (Number.isFinite(v)) {
      min = Math.min(min, v);
      max = Math.max(max, v);
    }
  };
  if (stacked) {
    for (let i = 0; i < series[0].values.length; i += 1) {
      see(series.reduce((a, s) => a + Math.max(0, s.values[i] || 0), 0));
      see(series.reduce((a, s) => a + Math.min(0, s.values[i] || 0), 0));
    }
  } else for (const s of series) for (const v of s.values) see(v);
  if (type !== "line") see(0);
  else if (min > 0 && min < max * 0.4) min = 0;
  return [min, max];
}

const full = new Intl.NumberFormat("tr-TR", { maximumFractionDigits: 2 });
const short = new Intl.NumberFormat("tr-TR", { notation: "compact", maximumFractionDigits: 1 });
export const formatValue = (v, unit = "") => (v === null || v === undefined ? "yok" : `${unit === "₺" || unit === "$" || unit === "€" ? unit : ""}${full.format(v)}${unit && !"₺$€".includes(unit) ? (unit === "%" ? "%" : ` ${unit}`) : ""}`);
export const formatTick = (v) => (Math.abs(v) >= 10_000 ? short.format(v) : full.format(v));
