import React, { useEffect, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, ExternalLink, FolderOpen, Search, Table2 } from "lucide-react";
import { api, getAuthHeaders } from "../api.js";

const DANGEROUS_TABLE_KEYS = new Set(["__proto__", "constructor", "prototype"]);

function detectCsvDelimiter(s) {
  let inQuotes = false;
  const counts = { ",": 0, ";": 0, "\t": 0 };
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (ch === '"') {
      if (inQuotes && s[i + 1] === '"') i++;
      else inQuotes = !inQuotes;
    } else if (!inQuotes) {
      if (ch === "\n") break;
      if (ch === "," || ch === ";" || ch === "\t") counts[ch] += 1;
    }
  }
  if (counts["\t"] > counts[","] && counts["\t"] >= counts[";"]) return "\t";
  if (counts[";"] > counts[","]) return ";";
  return ",";
}

function parseCsvText(text) {
  const rows = [];
  let row = [];
  let cell = "";
  let inQuotes = false;
  const s = String(text || "").replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const delim = detectCsvDelimiter(s);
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
    } else if (ch === delim) {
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
  const seenCols = new Map();
  const columns = rows[0].map((c, idx) => {
    const rawCol = c.trim() || `Sütun ${idx + 1}`;
    const base = DANGEROUS_TABLE_KEYS.has(rawCol) ? `_${rawCol}` : rawCol;
    const count = (seenCols.get(base) || 0) + 1;
    seenCols.set(base, count);
    return count === 1 ? base : `${base} (${count})`;
  });
  const records = rows.slice(1).map((r) => {
    const obj = Object.create(null);
    columns.forEach((col, idx) => {
      obj[col] = r[idx] !== undefined ? r[idx] : "";
    });
    return obj;
  });
  return { columns, records };
}

function parseJsonToTable(text) {
  const cleanText = String(text || "").replace(/^\uFEFF/, "");
  const data = JSON.parse(cleanText);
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
      records: arr.map((v, i) => {
        const obj = Object.create(null);
        obj["#"] = i + 1;
        obj["Değer"] = String(v ?? "");
        return obj;
      }),
    };
  }
  const colSet = new Set();
  for (const item of arr.slice(0, 200)) {
    if (item && typeof item === "object") {
      Object.keys(item).forEach((k) => {
        if (!DANGEROUS_TABLE_KEYS.has(k)) colSet.add(k);
      });
    }
  }
  const columns = Array.from(colSet);
  const records = arr.map((item) => {
    const obj = Object.create(null);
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
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    setLoading(true);
    const isLocalApi = mediaUrl.startsWith("/api/") ||
      (typeof window !== "undefined" && mediaUrl.startsWith(`${window.location.origin}/api/`));
    const MAX_TABLE_BYTES = 5 * 1024 * 1024;
    (async () => {
      try {
        const r = await fetch(mediaUrl, {
          ...(isLocalApi ? { headers: getAuthHeaders() } : { credentials: "omit" }),
          signal: ctrl?.signal,
        });
        if (!r.ok) {
          const detail = isLocalApi ? await r.json().catch(() => null) : null;
          throw new Error(detail?.error || `HTTP ${r.status}`);
        }
        const len = Number(r.headers.get("content-length") || 0);
        if (len > MAX_TABLE_BYTES) {
          throw new Error("Dosya önizleme sınırını (5 MB) aşıyor.");
        }
        let t = "";
        if (r.body && typeof r.body.getReader === "function") {
          const reader = r.body.getReader();
          const decoder = new TextDecoder("utf-8");
          let received = 0;
          while (true) {
            const { done, value } = await reader.read();
            if (done) break;
            received += value ? value.byteLength : 0;
            if (received > MAX_TABLE_BYTES) {
              try { await reader.cancel(); } catch {}
              throw new Error("Dosya önizleme sınırını (5 MB) aşıyor.");
            }
            t += decoder.decode(value, { stream: true });
          }
          t += decoder.decode();
        } else {
          t = await r.text();
          if (t.length > MAX_TABLE_BYTES) {
            throw new Error("Dosya önizleme sınırını (5 MB) aşıyor.");
          }
        }
        // /api/file metni JSON zarfında döner; ham dosya URL'leri olduğu gibi okunur.
        if (isLocalApi) t = String(JSON.parse(t).content ?? "");
        if (!cancelled) {
          setText(t);
          setErr("");
          setLoading(false);
        }
      } catch (e) {
        if (!cancelled && e?.name !== "AbortError") {
          setErr(`Veri okunamadı: ${e.message}`);
          setLoading(false);
        }
      }
    })();
    return () => {
      cancelled = true;
      ctrl?.abort();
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
    const q = query.trim().toLocaleLowerCase("tr-TR");
    let list = parsed.records;
    if (q) {
      list = list.filter((r) =>
        parsed.columns.some((c) => String(r[c] ?? "").toLocaleLowerCase("tr-TR").includes(q))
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
    api("/api/reveal-file", {
      method: "POST",
      body: JSON.stringify({ path: rawPath }),
    }).catch(() => {});
  };

  return (
    <div
      className={
        fullHeight
          ? "w-full h-full flex flex-col bg-[var(--bg-sidebar)]/95 backdrop-blur-2xl text-[var(--text-primary)] overflow-hidden"
          : "my-3 w-full max-w-[780px] rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)]/95 backdrop-blur-xl overflow-hidden shadow-md"
      }
      data-testid="data-table-card"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/55 text-[11px] font-mono">
        <div className="flex items-center gap-2 min-w-0">
          <Table2 className="w-3.5 h-3.5 text-[var(--success-text)] shrink-0" />
          <span className="uppercase font-semibold text-[var(--success-text)]">.{ext}</span>
          <span className="truncate text-[var(--text-primary)] max-w-[180px]">{fileName}</span>
          <span className="text-[10px] text-[var(--text-muted)] tabular">
            {filtered.length} / {parsed.records.length} satır · {parsed.columns.length} sütun
          </span>
        </div>
        <div className="flex items-center gap-1.5">
          <div className="relative">
            <Search className="w-3 h-3 text-[var(--text-muted)] absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Tabloda ara…"
              className="h-7 pl-6 pr-2 w-36 rounded-lg border border-[var(--border)] bg-[var(--bg-canvas)] text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent-border)]"
            />
          </div>
          {rawPath && (
            <button
              type="button"
              onClick={handleReveal}
              className="w-7 h-7 rounded-lg border border-[var(--border)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
              title="Klasörde göster"
            >
              <FolderOpen className="w-3.5 h-3.5" />
            </button>
          )}
          {onOpenInBrowser && !fullHeight && (
            <button
              type="button"
              onClick={onOpenInBrowser}
              className="h-7 px-2 rounded-lg border border-[var(--border)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer transition"
            >
              <ExternalLink className="w-3 h-3" /> Tarayıcı
            </button>
          )}
        </div>
      </div>

      {loading ? (
        <div className="p-6 text-center text-xs font-mono text-[var(--accent-text)]">Tablo yükleniyor…</div>
      ) : err || parsed.parseErr ? (
        <div className="p-4 text-xs font-mono text-[var(--warning-text)]">{err || parsed.parseErr}</div>
      ) : (
        <div className={fullHeight ? "flex-1 overflow-auto" : "max-h-[340px] overflow-auto"}>
          <table className="w-full text-left border-collapse text-xs font-mono">
            <thead className="sticky top-0 bg-[var(--bg-surface)]/95 backdrop-blur-md border-b border-[var(--border)] z-10">
              <tr>
                {parsed.columns.map((col) => (
                  <th
                    key={col}
                    onClick={() => toggleSort(col)}
                    className="px-3 py-2 text-[11px] font-semibold text-[var(--text-primary)] cursor-pointer select-none hover:bg-[var(--bg-hover)] whitespace-nowrap transition"
                  >
                    <span className="inline-flex items-center gap-1">
                      {col}
                      {sortCol === col &&
                        (sortDir === "asc" ? (
                          <ArrowUp className="w-3 h-3 text-[var(--success-text)]" />
                        ) : (
                          <ArrowDown className="w-3 h-3 text-[var(--success-text)]" />
                        ))}
                    </span>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="divide-y divide-[var(--border-subtle)]">
              {filtered.slice(0, 200).map((r, ri) => (
                <tr key={ri} className="hover:bg-[var(--bg-hover)]/70">
                  {parsed.columns.map((col) => (
                    <td key={col} className="px-3 py-1.5 text-[var(--text-secondary)] whitespace-nowrap max-w-[260px] truncate">
                      {r[col]}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
          {filtered.length > 200 && (
            <div className="px-3 py-1.5 text-[10px] font-mono text-[var(--text-muted)] border-t border-[var(--border-subtle)]">
              İlk 200 satır gösteriliyor (arama ile filtreleyebilirsiniz).
            </div>
          )}
        </div>
      )}
    </div>
  );
}
