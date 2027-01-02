import React, { useContext, useEffect, useId, useMemo, useRef, useState } from "react";
import { ChartColumn, FileDown, ImageDown, Table2 } from "lucide-react";
import { PanelButton } from "../drawers/SidePanel.jsx";
import { DataGrid } from "../markdown/DataTableCard.jsx";
import { ChatSession, fetchLocal } from "./files.js";
import MediaCard, { ActButton, CopyButton, MediaState } from "./MediaCard.jsx";
import { saveAs, svgToPng } from "../../utils/files/clipboard.js";
import { chartFromTable, formatTick, formatValue, niceTicks, parseChart, valueRange } from "../../utils/chat/chart.js";
import { localMediaUrl } from "../../utils/files/media.js";
import { parseCsv, toCsv } from "../../utils/chat/table.js";

const color = (i) => `var(--viz-${i + 1})`;
const TOP = 12;
const CHAR = 6.7; // 12 piksel yazının ortalama harf genişliği

/** Üst köşeleri yuvarlak çubuk; taban düz kalır. */
function bar(x, y, w, h, r, side) {
  const k = Math.min(r, w / 2, h / 2);
  if (w <= 0 || h <= 0) return "";
  if (side === "up") return `M${x},${y + h}V${y + k}Q${x},${y} ${x + k},${y}H${x + w - k}Q${x + w},${y} ${x + w},${y + k}V${y + h}Z`;
  if (side === "down") return `M${x},${y}V${y + h - k}Q${x},${y + h} ${x + k},${y + h}H${x + w - k}Q${x + w},${y + h} ${x + w},${y + h - k}V${y}Z`;
  if (side === "right") return `M${x},${y}H${x + w - k}Q${x + w},${y} ${x + w},${y + k}V${y + h - k}Q${x + w},${y + h} ${x + w - k},${y + h}H${x}Z`;
  return `M${x + w},${y}H${x + k}Q${x},${y} ${x},${y + k}V${y + h - k}Q${x},${y + h} ${x + k},${y + h}H${x + w}Z`;
}

const clip = (s, n) => (s.length > n ? `${s.slice(0, Math.max(1, n - 1))}…` : s);

function Cartesian({ chart, width, height, active, setActive }) {
  const { type, labels, series, stacked, unit } = chart;
  const flat = type === "hbar";
  const scatter = type === "scatter";
  const grow = useId();
  const yRange = scatter ? series.flatMap((s) => s.points.map((p) => p[1])) : null;
  const [lo, hi] = scatter ? [Math.min(...yRange), Math.max(...yRange)] : valueRange(chart);
  const ticks = niceTicks(lo, hi, flat ? Math.max(2, Math.floor(width / 110)) : 5);
  const tickText = ticks.map((t) => formatTick(t) + (unit === "%" ? "%" : ""));
  const nameWidth = flat ? Math.min(width * 0.32, Math.max(...labels.map((l) => l.length)) * CHAR + 12) : Math.max(...tickText.map((t) => t.length)) * CHAR + 12;
  const left = Math.ceil(nameWidth);
  const right = 12;
  const bottom = 26;
  const w = Math.max(40, width - left - right);
  const h = height - TOP - bottom;
  const min = ticks[0];
  const span = ticks[ticks.length - 1] - min;
  const len = flat ? w : h;
  const at = (v) => ((v - min) / span) * len;
  const y = (v) => TOP + h - at(v);

  if (scatter) {
    const xs = series.flatMap((s) => s.points.map((p) => p[0]));
    const xt = niceTicks(Math.min(...xs), Math.max(...xs), Math.max(2, Math.floor(w / 90)));
    const px = (v) => left + ((v - xt[0]) / (xt[xt.length - 1] - xt[0])) * w;
    const near = (e) => {
      const r = e.currentTarget.getBoundingClientRect();
      const mx = ((e.clientX - r.left) / r.width) * width;
      const my = ((e.clientY - r.top) / r.height) * height;
      let best = null;
      series.forEach((s, si) => s.points.forEach((p, pi) => {
        const d = Math.hypot(px(p[0]) - mx, y(p[1]) - my);
        if (d < 30 && (!best || d < best.d)) best = { d, si, pi };
      }));
      setActive(best && { si: best.si, pi: best.pi, x: px(series[best.si].points[best.pi][0]), y: y(series[best.si].points[best.pi][1]) });
    };
    return (
      <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} onPointerMove={near} onPointerLeave={() => setActive(null)} aria-hidden="true">
        {ticks.map((t, i) => <g key={t}><line x1={left} x2={left + w} y1={y(t)} y2={y(t)} className="viz-grid" data-zero={t === 0 || undefined} /><text x={left - 8} y={y(t) + 4} textAnchor="end">{tickText[i]}</text></g>)}
        {xt.map((t) => <text key={t} x={px(t)} y={height - 8} textAnchor="middle">{formatTick(t)}</text>)}
        {series.map((s, si) => s.points.map((p, pi) => <circle key={`${si}-${pi}`} cx={px(p[0])} cy={y(p[1])} r={active?.si === si && active?.pi === pi ? 6 : 4} fill={color(si)} className="viz-dot" />))}
      </svg>
    );
  }

  const n = labels.length;
  const slot = (flat ? h : w) / (type === "line" || type === "area" ? Math.max(1, n - 1) : n);
  const lines = type === "line" || type === "area";
  const mid = (i) => (lines ? (n === 1 ? w / 2 : i * slot) : (i + 0.5) * slot);
  // Ad sığmıyorsa aradan ad atlanır; çubuklar hep çizilir.
  const longest = Math.max(...labels.slice(0, 400).map((l) => Math.min(l.length, 16)));
  const every = flat ? Math.max(1, Math.ceil(16 / slot)) : Math.max(1, Math.ceil((longest * CHAR + 10) / slot));
  const groups = stacked ? 1 : series.length;
  const thick = Math.max(1, Math.min(flat ? 22 : 34, (slot * 0.74 - (groups - 1) * 2) / groups));
  const pick = (e) => {
    const r = e.currentTarget.getBoundingClientRect();
    const p = flat ? ((e.clientY - r.top) / r.height) * height - TOP : ((e.clientX - r.left) / r.width) * width - left;
    const i = Math.min(n - 1, Math.max(0, lines ? Math.round(p / slot) : Math.floor(p / slot)));
    setActive({ i, x: flat ? left + w * 0.5 : left + mid(i), y: flat ? TOP + mid(i) : TOP + 8 });
  };
  const base = at(0 < min ? min : 0);
  const marks = [];
  if (!lines) {
    for (let i = 0; i < n; i += 1) {
      let up = 0;
      let down = 0;
      series.forEach((s, si) => {
        const v = s.values[i];
        if (!Number.isFinite(v) || v === 0) return;
        const from = stacked ? (v > 0 ? up : down) : 0;
        const a = stacked ? at(from) : base;
        const b = stacked ? at(from + v) : at(v);
        if (v > 0) up += v;
        else down += v;
        const last = !stacked || !series.slice(si + 1).some((o) => (o.values[i] || 0) * v > 0);
        const gap = stacked && !last ? 1.5 : 0;
        const size = Math.max(1, Math.abs(b - a) - gap);
        const off = mid(i) - (groups * thick + (groups - 1) * 2) / 2 + (stacked ? 0 : si * (thick + 2));
        const r = last ? 4 : 0;
        marks.push(
          <path
            key={`${i}-${si}`}
            d={flat ? bar(left + Math.min(a, b), TOP + off, size, thick, r, v > 0 ? "right" : "left") : bar(left + off, TOP + h - Math.max(a, b) + (v > 0 ? Math.abs(b - a) - size : 0), thick, size, r, v > 0 ? "up" : "down")}
            fill={color(si)}
            className="viz-bar"
            data-dim={(active && active.i !== i) || undefined}
          />
        );
      });
    }
  }
  const sums = stacked && lines ? labels.map(() => 0) : null;
  const paths = lines
    ? series.map((s, si) => {
        const low = labels.map((_, i) => (sums ? sums[i] : Math.max(min, 0)));
        const top = s.values.map((v, i) => (Number.isFinite(v) ? (sums ? (sums[i] += v) : v) : null));
        let d = "";
        let area = "";
        let start = -1;
        top.forEach((v, i) => {
          if (v === null) return;
          const open = i === 0 || top[i - 1] === null;
          if (open) start = i;
          const p = `${(left + mid(i)).toFixed(1)},${y(v).toFixed(1)}`;
          d += `${open ? "M" : "L"}${p}`;
          area += `${open ? "M" : "L"}${p}`;
          if (i === n - 1 || top[i + 1] === null) {
            for (let k = i; k >= start; k -= 1) area += `L${(left + mid(k)).toFixed(1)},${y(low[k]).toFixed(1)}`;
            area += "Z";
          }
        });
        return { si, d, area, top };
      })
    : [];
  return (
    <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} onPointerMove={pick} onPointerLeave={() => setActive(null)} aria-hidden="true">
      {ticks.map((t, i) =>
        flat ? (
          <g key={t}><line x1={left + at(t)} x2={left + at(t)} y1={TOP} y2={TOP + h} className="viz-grid" data-zero={t === 0 || undefined} /><text x={left + at(t)} y={height - 8} textAnchor="middle">{tickText[i]}</text></g>
        ) : (
          <g key={t}><line x1={left} x2={left + w} y1={y(t)} y2={y(t)} className="viz-grid" data-zero={t === 0 || undefined} /><text x={left - 8} y={y(t) + 4} textAnchor="end">{tickText[i]}</text></g>
        )
      )}
      {labels.map((l, i) => {
        if (i % every) return null;
        if (flat) return <text key={i} x={left - 8} y={TOP + mid(i) + 4} textAnchor="end">{clip(l, Math.floor((left - 10) / CHAR))}</text>;
        const edge = lines && i === 0 ? "start" : lines && i === n - 1 ? "end" : "middle";
        return <text key={i} x={left + mid(i)} y={height - 8} textAnchor={n === 1 ? "middle" : edge}>{clip(l, 16)}</text>;
      })}
      {marks}
      {type === "area" && paths.map((p) => (
        <g key={p.si}>
          <linearGradient id={`${grow}${p.si}`} x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor={color(p.si)} stopOpacity={stacked ? 0.55 : 0.32} /><stop offset="1" stopColor={color(p.si)} stopOpacity={stacked ? 0.35 : 0.03} /></linearGradient>
          <path d={p.area} fill={`url(#${grow}${p.si})`} />
        </g>
      ))}
      {active && lines && <line x1={left + mid(active.i)} x2={left + mid(active.i)} y1={TOP} y2={TOP + h} className="viz-cross" />}
      {paths.map((p) => <path key={p.si} d={p.d} fill="none" stroke={color(p.si)} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />)}
      {paths.map((p) => (n === 1 || active) && p.top[active?.i ?? 0] !== null && <circle key={p.si} cx={left + mid(active?.i ?? 0)} cy={y(p.top[active?.i ?? 0])} r="4.5" fill={color(p.si)} className="viz-dot" />)}
    </svg>
  );
}

function Pie({ chart, active, setActive }) {
  const total = chart.parts.reduce((a, p) => a + p.value, 0);
  const size = 220;
  const r = 100;
  const hole = 62;
  const starts = chart.parts.map((_, i) => (chart.parts.slice(0, i).reduce((s, p) => s + p.value, 0) / total) * Math.PI * 2);
  const at = (rad, a) => `${(size / 2 + rad * Math.sin(a)).toFixed(2)},${(size / 2 - rad * Math.cos(a)).toFixed(2)}`;
  const shown = active ? chart.parts[active.i] : null;
  return (
    <div className="viz-pie">
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} onPointerLeave={() => setActive(null)} aria-hidden="true">
        {chart.parts.map((p, i) => {
          const a0 = starts[i];
          const sweep = (p.value / total) * Math.PI * 2;
          const a1 = a0 + Math.min(sweep, Math.PI * 2 - 1e-4);
          const big = sweep > Math.PI ? 1 : 0;
          return <path key={p.name + i} d={`M${at(r, a0)}A${r},${r} 0 ${big} 1 ${at(r, a1)}L${at(hole, a1)}A${hole},${hole} 0 ${big} 0 ${at(hole, a0)}Z`} fill={color(i)} className="viz-slice" data-dim={(active && active.i !== i) || undefined} onPointerEnter={() => setActive({ i })} />;
        })}
        <text x={size / 2} y={size / 2 - 2} textAnchor="middle" className="viz-total">{shown ? `%${((shown.value / total) * 100).toLocaleString("tr-TR", { maximumFractionDigits: 1 })}` : formatTick(total)}</text>
        <text x={size / 2} y={size / 2 + 17} textAnchor="middle">{clip(shown ? shown.name : "toplam", 16)}</text>
      </svg>
      <ul>
        {chart.parts.map((p, i) => (
          <li key={p.name + i} data-dim={(active && active.i !== i) || undefined} onPointerEnter={() => setActive({ i })} onPointerLeave={() => setActive(null)}>
            <span className="viz-key" style={{ background: color(i) }} />
            <span className="viz-key-name">{p.name}</span>
            <span className="viz-key-value">{formatValue(p.value, chart.unit)}</span>
            <span className="viz-key-share">%{((p.value / total) * 100).toLocaleString("tr-TR", { maximumFractionDigits: 1 })}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Tip({ chart, active, width }) {
  if (!active || chart.type === "pie") return null;
  const scatter = chart.type === "scatter";
  const rows = scatter
    ? [[chart.xName || "x", chart.series[active.si].points[active.pi][0]], [chart.series[active.si].name, chart.series[active.si].points[active.pi][1]]]
    : chart.series.map((s, i) => [s.name, s.values[active.i], i]);
  return (
    <div className="viz-tip" style={active.x > width / 2 ? { right: width - active.x + 12, top: active.y } : { left: active.x + 12, top: active.y }}>
      {!scatter && <p>{chart.labels[active.i]}</p>}
      {rows.map(([name, v, i]) => (
        <div key={name}>
          <span className="viz-key" data-line style={{ background: color(i ?? active.si) }} />
          <strong>{formatValue(v, chart.unit)}</strong>
          <span>{name}</span>
        </div>
      ))}
    </div>
  );
}

const asTable = (c) =>
  c.type === "scatter"
    ? { columns: ["seri", c.xName || "x", "y"], rows: c.series.flatMap((s) => s.points.map((p) => [s.name, ...p.map((v) => String(v).replace(".", ","))])) }
    : { columns: [c.xName || "ad", ...c.series.map((s) => s.name)], rows: c.labels.map((l, i) => [l, ...c.series.map((s) => (s.values[i] === null ? "" : String(s.values[i]).replace(".", ",")))]) };

const summary = (c) => (c.type === "pie" ? c.parts.map((p) => `${p.name} ${formatValue(p.value, c.unit)}`).join(", ") : `${c.series.map((s) => s.name).join(", ")}; ${c.labels ? `${c.labels.length} değer` : "dağılım"}`);

export function Chart({ chart }) {
  const box = useRef(null);
  const [width, setWidth] = useState(0);
  const [active, setActive] = useState(null);
  const count = chart.labels?.length || 0;
  const height = chart.type === "hbar" ? Math.min(900, Math.max(150, count * Math.max(26, (chart.stacked ? 1 : chart.series.length) * 16 + 10) + 40)) : 280;
  useEffect(() => {
    const ro = new ResizeObserver(([e]) => setWidth(Math.floor(e.contentRect.width)));
    ro.observe(box.current);
    return () => ro.disconnect();
  }, []);
  const step = (e) => {
    const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    const n = chart.type === "pie" ? chart.parts.length : count;
    if (!d || !n || chart.type === "scatter") return;
    e.preventDefault();
    const i = ((active?.i ?? (d > 0 ? -1 : n)) + d + n) % n;
    setActive({ i, x: width / 2, y: 20 });
  };
  return (
    <div className="viz" tabIndex={0} role="img" aria-label={`${chart.title || "Grafik"}. ${summary(chart)}`} onKeyDown={step} onBlur={() => setActive(null)}>
      {chart.type !== "pie" && chart.series.length > 1 && (
        <ul className="viz-legend">
          {chart.series.map((s, i) => <li key={s.name + i}><span className="viz-key" data-line={chart.type === "line" || undefined} style={{ background: color(i) }} />{s.name}</li>)}
        </ul>
      )}
      <div ref={box} className="viz-plot" style={{ minHeight: chart.type === "pie" ? undefined : height }}>
        {width > 0 && (chart.type === "pie" ? <Pie chart={chart} active={active} setActive={setActive} /> : <Cartesian chart={chart} width={width} height={height} active={active} setActive={setActive} />)}
        <Tip chart={chart} active={active} width={width} />
      </div>
    </div>
  );
}

/** Çizimi tek başına açılabilen SVG'ye çevirir: renkler ve yazı stili içine yazılır. */
function exportSvg(svg) {
  const copy = svg.cloneNode(true);
  const from = [svg, ...svg.querySelectorAll("*")];
  [copy, ...copy.querySelectorAll("*")].forEach((el, i) => {
    const cs = getComputedStyle(from[i]);
    for (const p of ["fill", "stroke", "stop-color", "stroke-width", "font-size", "font-weight", "opacity"]) {
      const v = cs.getPropertyValue(p);
      if (v) el.style.setProperty(p, v);
    }
    el.style.fontFamily = "'Segoe UI', system-ui, sans-serif";
  });
  copy.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  return new XMLSerializer().serializeToString(copy);
}

/** ```chart bloğu. */
export default function ChartBlock({ code }) {
  const sid = useContext(ChatSession);
  const spec = useMemo(() => parseChart(code), [code]);
  const [data, setData] = useState({ text: null, error: "" });
  const [asRows, setAsRows] = useState(false);
  const card = useRef(null);
  useEffect(() => {
    if (!spec.file) return undefined;
    const stop = new AbortController();
    setData({ text: null, error: "" });
    fetchLocal(localMediaUrl(spec.file, "table", { sid }), { signal: stop.signal })
      .then((r) => r.text())
      .then((text) => setData({ text, error: "" }))
      .catch((e) => e.name !== "AbortError" && setData({ text: null, error: `${spec.file}: ${e.message}` }));
    return () => stop.abort();
  }, [spec.file, sid]);
  const chart = useMemo(() => (spec.error || !spec.file ? spec : data.error ? { error: data.error } : data.text === null ? null : chartFromTable(spec, parseCsv(data.text))), [spec, data]);
  const table = useMemo(() => (chart && !chart.error ? asTable(chart) : null), [chart]);
  const title = spec.title || "Grafik";
  const file = title.replace(/[\\/:*?"<>|]+/g, " ").trim().slice(0, 80) || "grafik";
  const png = async () => {
    const svg = card.current.querySelector(".viz-plot svg");
    const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg-code").trim();
    return svgToPng(exportSvg(svg), { width: Number(svg.getAttribute("width")), height: Number(svg.getAttribute("height")), background: bg });
  };
  return (
    <div ref={card} className="media-block">
      <MediaCard
        icon={ChartColumn}
        name={title}
        testId="chart-card"
        actions={
          table && (
            <>
              <PanelButton icon={asRows ? ChartColumn : Table2} label={asRows ? "Grafiği göster" : "Tabloyu göster"} onClick={() => setAsRows((v) => !v)} />
              {asRows ? (
                <ActButton icon={FileDown} small={false} label="CSV olarak indir" done="İndirildi" fail="İndirilemedi" run={() => saveAs(new Blob([toCsv(table)], { type: "text/csv;charset=utf-8" }), `${file}.csv`)} />
              ) : (
                <ActButton icon={ImageDown} small={false} label="Resim olarak indir" done="İndirildi" fail="İndirilemedi" run={async () => saveAs(await png(), `${file}.png`)} />
              )}
            </>
          )
        }
      >
        {!chart ? (
          <MediaState busy title="Veri okunuyor" style={{ height: 300 }} />
        ) : chart.error ? (
          <ChartError why={chart.error} code={code} />
        ) : asRows ? (
          <DataGrid table={table} toolbar={false} height={300} />
        ) : (
          <Chart chart={chart} />
        )}
        {chart?.notes?.length > 0 && !asRows && <p className="media-note">{chart.notes.join(" · ")}</p>}
      </MediaCard>
    </div>
  );
}

const ChartError = ({ why, code }) => (
  <>
    <p className="media-problem" role="alert">{why}</p>
    <pre className="media-source">{code}</pre>
    <span className="media-source-copy"><CopyButton text={code} /></span>
  </>
);
