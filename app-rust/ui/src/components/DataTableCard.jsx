import React, { useEffect, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, ExternalLink, FolderOpen, Search, Table2 } from "lucide-react";
import { getAuthHeaders } from "../api.js";

function parseCsvText(text) {
  const rows = [];
  let row = [];
  let cell = "";
  let inQuotes = false;
  const s = String(text || "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (inQuotes) {
      if (ch === '"' && s[i + 1] === '"') {
        cell += '"';
        i++;
      } else if (ch === '"') {
        inQuotes = false;
      } else {
        cell += ch;
      }
    } else if (ch === '"') {
      inQuotes = true;
    } else if (ch === ",") {
      row.push(cell);
      cell = "";
    } else if (ch === "\n") {
      row.push(cell);
      if (row.some((c) => c.trim() !== "")) rows.push(row);
      row = [];
      cell = "";
    } else {
      cell += ch;
    }
  }
  if (cell.length > 0 || row.length > 0) {
    row.push(cell);
    if (row.some((c) => c.trim() !== "")) rows.push(row);
  }
  if (rows.length === 0) return { columns: [], records: [] };
  const columns = rows[0].map((c, idx) => c.trim() || `Sütun ${idx + 1}`);
  const records = rows.slice(1).map((r) => {
    const obj = {};
    columns.forEach((col, idx) => {
      obj[col] = r[idx] !== undefined ? r[idx] : "";
    });
    return obj;
  });
  return { columns, records };
}

function parseJsonToTable(text) {
  const data = JSON.parse(text);
  let arr = Array.isArray(data) ? data : null;
  if (!arr && data && typeof data === "object") {
    const firstArrKey = Object.keys(data).find((k) => Array.isArray(data[k]) && data[k].length > 0);
    if (firstArrKey) {
      arr = data[firstArrKey];
    } else {
      arr = Object.entries(data).map(([k, v]) => ({
        Anahtar: k,
        Değer: typeof v === "object" && v !== null ? JSON.stringify(v) : String(v ?? ""),
      }));
    }
  }
  if (!arr || arr.length === 0) return { columns: [], records: [] };
  if (typeof arr[0] !== "object" || arr[0] === null) {
    return {
      columns: ["#", "Değer"],
      records: arr.map((v, i) => ({ "#": i + 1, Değer: String(v ?? "") })),
    };
  }
  const colSet = new Set();
  for (const item of arr.slice(0, 200)) {
    if (item && typeof item === "object") {
      Object.keys(item).forEach((k) => colSet.add(k));
    }
  }
  const columns = Array.from(colSet);
  const records = arr.map((item) => {
    const obj = {};
    for (const c of columns) {
      const v = item?.[c];
      obj[c] = typeof v === "object" && v !== null ? JSON.stringify(v) : String(v ?? "");
    }
    return obj;
  });
  return { columns, records };
}

export default function DataTableCard({
  mediaUrl = "",
  rawPath = "",
  rawText = "",
  fileName = "veri",
  ext = "csv",
  fullHeight = false,
  onOpenInBrowser,
}) {
  const [text, setText] = useState(rawText || "");
  const [loading, setLoading] = useState(Boolean(mediaUrl && !rawText));
  const [err, setErr] = useState("");
  const [query, setQuery] = useState("");
  const [sortCol, setSortCol] = useState("");
  const [sortDir, setSortDir] = useState("asc");

  useEffect(() => {
    if (rawText) {
      setText(rawText);
      setLoading(false);
      return;
    }
    if (!mediaUrl) return;
    let cancelled = false;
    setLoading(true);
    fetch(mediaUrl, { headers: getAuthHeaders() })
      .then((r) => {
        if (!r.ok) throw new Error(`HTTP ${r.status}`);
        return r.text();
      })
      .then((t) => {
        if (!cancelled) {
          setText(t);
          setErr("");
          setLoading(false);
        }
      })
      .catch((e) => {
        if (!cancelled) {
          setErr(`Veri okunamadı: ${e.message}`);
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [mediaUrl, rawText]);

  const parsed = useMemo(() => {
    if (!text) return { columns: [], records: [], parseErr: "" };
    try {
      const res = ext === "json" ? parseJsonToTable(text) : parseCsvText(text);
      return { ...res, parseErr: "" };
    } catch (e) {
      return { columns: [], records: [], parseErr: e.message };
    }
  }, [text, ext]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    let list = parsed.records;
    if (q) {
      list = list.filter((r) =>
        parsed.columns.some((c) => String(r[c] ?? "").toLowerCase().includes(q))
      );
    }
    if (sortCol) {
      list = [...list].sort((a, b) => {
        const va = String(a[sortCol] ?? "");
        const vb = String(b[sortCol] ?? "");
        const na = Number(va);
        const nb = Number(vb);
        const cmp =
          va !== "" && vb !== "" && Number.isFinite(na) && Number.isFinite(nb)
            ? na - nb
            : va.localeCompare(vb, "tr");
        return sortDir === "asc" ? cmp : -cmp;
      });
    }
    return list;
  }, [parsed, query, sortCol, sortDir]);

  const toggleSort = (col) => {
    if (sortCol === col) {
      setSortDir((d) => (d === "asc" ? "desc" : "asc"));
    } else {
      setSortCol(col);
      setSortDir("asc");
    }
  };

  const handleReveal = () => {
    if (!rawPath) return;
    fetch("/api/reveal-file", {
      method: "POST",
      headers: { "Content-Type": "application/json", ...getAuthHeaders() },
      body: JSON.stringify({ path: rawPath }),
    }).catch(() => {});
  };

  return (
    <div
      className={
        fullHeight
          ? "w-full h-full flex flex-col bg-gradient-to-b from-[#0d1324] to-[#080c17] text-slate-100 overflow-hidden"
          : "my-3 w-full max-w-[780px] rounded-2xl border border-white/[0.08] bg-gradient-to-b from-[#0e1528]/95 to-[#090d1a]/95 overflow-hidden shadow-[0_12px_36px_-12px_rgba(0,0,0,0.55)]"
      }
      data-testid="data-table-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 border-b border-white/10 bg-white/[0.03] text-[11px] font-mono">
        <div className="flex items-center gap-2 min-w-0">
          <Table2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
          <span className="uppercase font-semibold text-emerald-300">.{ext}</span>
          <span className="truncate text-[var(--text-secondary)] max-w-[180px]">{fileName}</span>
          <span className="text-[10px] text-[var(--text-muted)]">
            {filtered.length} / {parsed.records.length} satır · {parsed.columns.length} sütun
          </span>
        </div>
        <div className="flex items-center gap-1.5">
          <div className="relative">
            <Search className="w-3 h-3 text-slate-400 absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Tabloda ara…"
              className="h-6 pl-6 pr-2 w-36 rounded-lg border border-white/10 bg-white/5 text-[11px] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-emerald-500/50"
            />
          </div>
          {rawPath && (
            <button
              type="button"
              onClick={handleReveal}
              className="p-1 rounded-lg border border-white/10 bg-white/5 text-slate-300 hover:text-white cursor-pointer"
              title="Klasörde göster"
            >
              <FolderOpen className="w-3 h-3" />
            </button>
          )}
          {onOpenInBrowser && !fullHeight && (
            <button
              type="button"
              onClick={onOpenInBrowser}
              className="px-2 py-0.5 rounded-lg border border-white/10 bg-white/5 text-slate-300 hover:text-white inline-flex items-center gap-1 cursor-pointer"
            >
              <ExternalLink className="w-3 h-3" /> Tarayıcı
            </button>
          )}
        </div>
      </div>

      {loading ? (
        <div className="p-6 text-center text-xs font-mono text-emerald-300">Tablo yükleniyor…</div>
      ) : err || parsed.parseErr ? (
        <div className="p-4 text-xs font-mono text-amber-300">{err || parsed.parseErr}</div>
      ) : (
        <div className={fullHeight ? "flex-1 overflow-auto" : "max-h-[340px] overflow-auto"}>
          <table className="w-full text-left border-collapse text-xs font-mono">
            <thead className="sticky top-0 bg-[#11182c] border-b border-white/10 z-10">
              <tr>
                {parsed.columns.map((col) => (
                  <th
                    key={col}
                    onClick={() => toggleSort(col)}
                    className="px-3 py-2 text-[11px] font-semibold text-slate-200 cursor-pointer select-none hover:bg-white/5 whitespace-nowrap"
                  >
                    <span className="inline-flex items-center gap-1">
                      {col}
                      {sortCol === col &&
                        (sortDir === "asc" ? (
                          <ArrowUp className="w-3 h-3 text-emerald-400" />
                        ) : (
                          <ArrowDown className="w-3 h-3 text-emerald-400" />
                        ))}
                    </span>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="divide-y divide-white/5">
              {filtered.slice(0, 200).map((r, ri) => (
                <tr key={ri} className="hover:bg-white/[0.04]">
                  {parsed.columns.map((col) => (
                    <td key={col} className="px-3 py-1.5 text-slate-300 whitespace-nowrap max-w-[260px] truncate">
                      {r[col]}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          {filtered.length > 200 && (
            <div className="px-3 py-1.5 text-[10px] font-mono text-slate-400 border-t border-white/10">
              İlk 200 satır gösteriliyor (arama ile filtreleyebilirsiniz).
            </div>
          )}
        </div>
      )}
    </div>
  );
}
