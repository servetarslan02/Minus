import React, { useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Braces, FileDown, Search, Table2, X } from "lucide-react";
import { PanelButton } from "../drawers/SidePanel.jsx";
import JsonTree from "../media/JsonTree.jsx";
import { fetchLocal, useFile, useText } from "../media/files.js";
import MediaCard, { ActButton, BigButton, CopyButton, FileMenu, MediaError, MediaState, useBig } from "../media/MediaCard.jsx";
import { saveAs } from "../../utils/files/clipboard.js";
import { basenameOf } from "../../utils/files/media.js";
import { csvReader, describeColumns, filterRows, jsonTable, MAX_ROWS, parseCsv, sortRows, toCsv, toTable } from "../../utils/chat/table.js";

const ROW = 30;
const MAX_TABLE_BYTES = 200 * 1024 * 1024;

/** Yerel CSV'yi inerken okur: ilk satırlar dosya bitmeden görünür. */
function useCsv(src, size) {
  const [s, setS] = useState({ table: null, done: false, error: "", full: false });
  useEffect(() => {
    if (!src) return undefined;
    if (size > MAX_TABLE_BYTES) {
      setS({ table: null, done: true, full: false, error: "Dosya 200 MB sınırını aşıyor; burada açılmaz." });
      return undefined;
    }
    const stop = new AbortController();
    (async () => {
      const r = await fetchLocal(src, { signal: stop.signal });
      const reader = r.body.getReader();
      let decoder = new TextDecoder("utf-8", { fatal: true });
      const csv = csvReader();
      let shown = 0;
      for (;;) {
        const { done, value } = await reader.read();
        if (done || csv.full) break;
        let text;
        try {
          text = decoder.decode(value, { stream: true });
        } catch {
          // Eski Excel dosyaları Windows-1254 ile yazılır.
          decoder = new TextDecoder("windows-1254");
          text = decoder.decode(value, { stream: true });
        }
        csv.push(text);
        if (!shown && csv.rows.length > 100) {
          shown = csv.rows.length;
          setS({ table: toTable(csv.rows.slice()), done: false, error: "", full: false });
        }
      }
      if (csv.full) reader.cancel().catch(() => {});
      if (!stop.signal.aborted) setS({ table: toTable(csv.end()), done: true, error: "", full: csv.full });
    })().catch((e) => e.name !== "AbortError" && setS({ table: null, done: true, full: false, error: e.message }));
    return () => stop.abort();
  }, [src, size]);
  return s;
}

/** Arama, sıralama ve yalnız görünen satırları çizen tablo. */
export function DataGrid({ table, full = false, toolbar = true, busy = false, note = "", height = 360, name = "tablo" }) {
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState(null); // { col, dir }
  const [top, setTop] = useState(0);
  const [view, setView] = useState(height);
  const box = useRef(null);
  const asked = useDeferredValue(query);
  const info = useMemo(() => describeColumns(table), [table]);
  const order = useMemo(() => {
    const kept = filterRows(table.rows, asked);
    return sort ? sortRows(table.rows, kept, sort.col, info[sort.col], sort.dir) : kept;
  }, [table, asked, sort, info]);
  useLayoutEffect(() => {
    if (box.current) box.current.scrollTop = 0;
    setTop(0);
  }, [asked, sort]);
  useEffect(() => {
    if (!full) return undefined;
    const ro = new ResizeObserver(([e]) => setView(Math.max(200, e.contentRect.height)));
    ro.observe(box.current);
    return () => ro.disconnect();
  }, [full]);

  const first = Math.max(0, Math.floor(top / ROW) - 8);
  const last = Math.min(order.length, Math.ceil((top + view) / ROW) + 8);
  const digits = Math.max(2, String(table.rows.length).length) + 2;
  const width = info.reduce((a, c) => a + c.chars, digits) + info.length * 3;
  const cycle = (col) => setSort((s) => (s?.col !== col ? { col, dir: info[col].numeric ? "desc" : "asc" } : s.dir === (info[col].numeric ? "desc" : "asc") ? { col, dir: info[col].numeric ? "asc" : "desc" } : null));
  const rows = table.rows.length.toLocaleString("tr-TR");

  return (
    <>
      {toolbar && (
        <div className="table-tools">
          <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Tabloda ara" aria-label="Tabloda ara" onKeyDown={(e) => e.key === "Escape" && query && (e.stopPropagation(), setQuery(""))} />
          {query && <PanelButton icon={X} label="Aramayı temizle" iconClassName="!w-3.5 !h-3.5" onClick={() => setQuery("")} />}
          <span className="media-meta" role="status">{asked ? `${order.length.toLocaleString("tr-TR")} / ${rows} satır` : `${rows} satır`}{busy ? ", okunuyor" : ""}</span>
          <ActButton icon={FileDown} label="Görünen satırları CSV olarak indir" done="İndirildi" fail="İndirilemedi" run={() => saveAs(new Blob([toCsv(table, order)], { type: "text/csv;charset=utf-8" }), `${name}.csv`)} />
        </div>
      )}
      <div ref={box} className="table-scroll" style={full ? undefined : { maxHeight: height }} tabIndex={0} role="region" aria-label="Tablo" onScroll={(e) => setTop(e.currentTarget.scrollTop)}>
        <table style={{ minWidth: `${width}ch` }} aria-rowcount={order.length + 1}>
          <colgroup>
            <col style={{ width: `${digits + 1}ch` }} />
            {info.map((c, i) => <col key={i} style={{ width: `${c.chars + 3}ch` }} />)}
          </colgroup>
          <thead>
            <tr>
              <th aria-label="Satır" />
              {info.map((c, i) => (
                <th key={i} data-num={c.numeric || undefined} aria-sort={sort?.col === i ? (sort.dir === "asc" ? "ascending" : "descending") : undefined}>
                  <button type="button" onClick={() => cycle(i)} title={`${c.name}: sırala`}>
                    <span>{c.name}</span>
                    {sort?.col === i && (sort.dir === "asc" ? <ArrowUp className="w-3 h-3" aria-hidden="true" /> : <ArrowDown className="w-3 h-3" aria-hidden="true" />)}
                  </button>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {first > 0 && <tr aria-hidden="true" style={{ height: first * ROW }}><td colSpan={info.length + 1} /></tr>}
            {order.slice(first, last).map((r, k) => (
              <tr key={r} aria-rowindex={first + k + 2}>
                <td>{r + 1}</td>
                {info.map((c, i) => {
                  const v = table.rows[r][i] ?? "";
                  return <td key={i} data-num={c.numeric || undefined} title={v.length > c.chars ? v : undefined}>{v}</td>;
                })}
              </tr>
            ))}
            {last < order.length && <tr aria-hidden="true" style={{ height: (order.length - last) * ROW }}><td colSpan={info.length + 1} /></tr>}
          </tbody>
        </table>
        {!order.length && <p className="table-empty">{asked ? "Aramaya uyan satır yok." : "Tabloda satır yok."}</p>}
      </div>
      {note && <p className="media-note">{note}</p>}
    </>
  );
}

/** ```csv bloğu: metni baştan eldedir. */
export function CsvBlock({ text, onShowCode }) {
  const table = useMemo(() => parseCsv(text), [text]);
  const view = useBig();
  return (
    <MediaCard icon={Table2} name="Tablo" view={view} testId="data-table-card" actions={<><PanelButton icon={Braces} label="Ham metni göster" iconClassName="!w-3.5 !h-3.5" onClick={onShowCode} /><CopyButton text={text} /><BigButton view={view} /></>}>
      <DataGrid table={table} full={view.big} toolbar={table.rows.length > 8 || view.big} />
    </MediaCard>
  );
}

function CsvFile({ path, name, full }) {
  const file = useFile(path, "table");
  const csv = useCsv(file.src, file.info?.size);
  const view = useBig();
  const error = file.error || csv.error || (file.info?.size === 0 ? "Dosya boş." : "");
  return (
    <MediaCard icon={Table2} name={name} full={full} view={view} testId="data-table-card" actions={<>{!full && !error && <BigButton view={view} />}<FileMenu path={path} kind="table" file={file} name={basenameOf(path)} full={full} /></>}>
      {error ? (
        <MediaError file={file} error={error} retry={file.error ? file.retry : undefined} style={{ height: 160 }} />
      ) : csv.table ? (
        <DataGrid table={csv.table} name={basenameOf(path).replace(/\.\w+$/, "")} full={full || view.big} busy={!csv.done} note={csv.full ? `İlk ${MAX_ROWS.toLocaleString("tr-TR")} satır gösteriliyor.` : ""} />
      ) : (
        <MediaState busy title="Tablo okunuyor" style={{ height: full ? undefined : 240 }} />
      )}
    </MediaCard>
  );
}

const MAX_JSON_BYTES = 16 * 1024 * 1024;

function JsonFile({ path, name, full }) {
  const file = useFile(path, "json");
  const s = useText(file, MAX_JSON_BYTES);
  const data = useMemo(() => {
    if (s.text === null) return null;
    if (s.cut) return { error: "JSON 16 MB'tan büyük; burada açılmaz." };
    try {
      const value = JSON.parse(s.text);
      return { value, table: jsonTable(value) };
    } catch (e) {
      return { bad: `JSON bozuk: ${e.message}` };
    }
  }, [s.text, s.cut]);
  const error = s.error || data?.error;
  const view = useBig();
  const tall = full || view.big;
  return (
    <MediaCard
      icon={data?.table ? Table2 : Braces}
      name={name}
      full={full}
      view={view}
      testId="data-table-card"
      actions={<>{s.text && <CopyButton text={s.text} />}{!full && !error && <BigButton view={view} />}<FileMenu path={path} kind="json" file={file} name={basenameOf(path)} full={full} /></>}
    >
      {error ? (
        <MediaError error={error} retry={file.retry} style={{ height: 160 }} />
      ) : !data ? (
        <MediaState busy title="Dosya okunuyor" style={{ height: 160 }} />
      ) : data.bad ? (
        <>
          <p className="media-problem" role="alert">{data.bad}</p>
          <pre className="media-source">{s.text.slice(0, 20_000) || "Dosya boş."}</pre>
        </>
      ) : data.table ? (
        <DataGrid table={data.table} name={basenameOf(path).replace(/\.\w+$/, "")} full={tall} />
      ) : (
        <JsonTree value={data.value} full={tall} />
      )}
    </MediaCard>
  );
}

export default function DataTableCard({ path, kind, alt = "", full = false }) {
  const name = alt || basenameOf(path);
  return (
    <div className="media-block" data-full={full || undefined}>
      {kind === "json" ? <JsonFile path={path} name={name} full={full} /> : <CsvFile path={path} name={name} full={full} />}
    </div>
  );
}
