import React, { useEffect, useMemo, useState } from "react";
import { CheckCircle2, Code2, FileDiff, FolderOpen, Loader2, Undo2, X } from "lucide-react";
import { api, getAuthHeaders } from "../api.js";

/** Basit LCS tabanlı satır satır diff (önce -> sonra) */
function computeLineDiff(beforeText, afterText) {
  const a = beforeText ? beforeText.replace(/\r\n/g, "\n").split("\n") : [];
  const b = afterText ? afterText.replace(/\r\n/g, "\n").split("\n") : [];
  // Çok büyük dosyalarda O(N*M) belleği aşmamak için koruma
  if (a.length * b.length > 250000) {
    return [
      ...a.map((text, i) => ({ type: "del", oldLine: i + 1, newLine: null, text })),
      ...b.map((text, i) => ({ type: "add", oldLine: null, newLine: i + 1, text })),
    ];
  }
  const n = a.length;
  const m = b.length;
  const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      if (a[i] === b[j]) dp[i][j] = dp[i + 1][j + 1] + 1;
      else dp[i][j] = dp[i + 1][j] >= dp[i][j + 1] ? dp[i + 1][j] : dp[i][j + 1];
    }
  }
  const rows = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      rows.push({ type: "ctx", oldLine: i + 1, newLine: j + 1, text: a[i] });
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      rows.push({ type: "del", oldLine: i + 1, newLine: null, text: a[i] });
      i++;
    } else {
      rows.push({ type: "add", oldLine: null, newLine: j + 1, text: b[j] });
      j++;
    }
  }
  while (i < n) {
    rows.push({ type: "del", oldLine: i + 1, newLine: null, text: a[i] });
    i++;
  }
  while (j < m) {
    rows.push({ type: "add", oldLine: null, newLine: j + 1, text: b[j] });
    j++;
  }
  return rows;
}

export default function DiffDrawer({
  file,
  allFiles = [],
  onSelectFile,
  onClose,
  revertedPaths,
  onMarkReverted,
  toast,
}) {
  const [loading, setLoading] = useState(true);
  const [data, setData] = useState(null);
  const [err, setErr] = useState("");
  const [mode, setMode] = useState("diff"); // "diff" | "full"
  const [undoing, setUndoing] = useState(false);

  const loadDiff = async (targetPath) => {
    if (!targetPath) return;
    setLoading(true);
    setErr("");
    try {
      const res = await api(`/api/file-history/diff?path=${encodeURIComponent(targetPath)}`);
      if (res?.ok) {
        setData(res);
      } else {
        setErr(res?.error || "Dosya farkı yüklenemedi.");
      }
    } catch (e) {
      setErr(e.message || "Bağlantı hatası.");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (file?.path) loadDiff(file.path);
  }, [file?.path]);

  const diffRows = useMemo(() => {
    if (!data) return [];
    if (data.has_snapshot) {
      return computeLineDiff(data.before, data.after);
    }
    if (file?.toolDiff) {
      return file.toolDiff.split("\n").map((ln, idx) => {
        if (ln.startsWith("+") && !ln.startsWith("+++")) return { type: "add", oldLine: null, newLine: idx + 1, text: ln.slice(1).replace(/^ /, "") };
        if (ln.startsWith("-") && !ln.startsWith("---")) return { type: "del", oldLine: idx + 1, newLine: null, text: ln.slice(1).replace(/^ /, "") };
        return { type: "ctx", oldLine: idx + 1, newLine: idx + 1, text: ln };
      });
    }
    return (data.after || "").replace(/\r\n/g, "\n").split("\n").map((text, i) => ({
      type: "ctx",
      oldLine: i + 1,
      newLine: i + 1,
      text,
    }));
  }, [data, file?.toolDiff]);

  const stats = useMemo(() => {
    let add = 0;
    let del = 0;
    for (const r of diffRows) {
      if (r.type === "add") add++;
      else if (r.type === "del") del++;
    }
    return { add, del };
  }, [diffRows]);

  if (!file) return null;

  const isReverted = revertedPaths?.has(file.path);

  const handleUndoFile = async () => {
    if (undoing || isReverted) return;
    setUndoing(true);
    try {
      const res = await api("/api/undo/revert-files", {
        method: "POST",
        body: JSON.stringify({ paths: [file.path] }),
      });
      if (res?.ok) {
        onMarkReverted([file.path]);
        toast(`Geri alındı: ${file.name} eski haline döndürüldü.`);
        await loadDiff(file.path);
      } else {
        toast((res?.errors && res.errors[0]) || res?.error || "Geri alınacak kayıt bulunamadı.", "err");
      }
    } catch (e) {
      toast(`Geri alma hatası: ${e.message}`, "err");
    } finally {
      setUndoing(false);
    }
  };

  const handleReveal = () => {
    fetch("/api/reveal-file", {
      method: "POST",
      headers: { "Content-Type": "application/json", ...getAuthHeaders() },
      body: JSON.stringify({ path: file.path }),
    }).catch(() => {});
  };

  return (
    <aside
      data-testid="diff-drawer"
      className="w-[48vw] min-w-[420px] max-w-[780px] h-screen border-l border-[var(--border-strong)] bg-[#0b1020]/95 backdrop-blur-xl flex flex-col shrink-0 z-30 shadow-2xl"
    >
      {/* Üst Başlık */}
      <div className="h-12.5 px-3.5 border-b border-white/10 bg-white/[0.03] flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <FileDiff className="w-4 h-4 text-sky-400 shrink-0" />
          <div className="min-w-0">
            <div className="text-xs font-mono font-semibold text-slate-100 truncate" title={file.path}>
              {file.name}
            </div>
            <div className="text-[10px] font-mono text-slate-400 truncate" title={file.path}>
              {file.path}
            </div>
          </div>
          <span className="inline-flex items-center gap-1.5 text-[11px] font-mono ml-1 shrink-0">
            <span className="text-emerald-400">+{stats.add}</span>
            <span className="text-rose-400">-{stats.del}</span>
          </span>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => setMode((m) => (m === "diff" ? "full" : "diff"))}
            className="px-2 py-1 rounded-lg border border-white/10 bg-white/5 hover:bg-white/10 text-[10.5px] font-mono text-slate-200 inline-flex items-center gap-1 cursor-pointer"
          >
            <Code2 className="w-3 h-3" />
            <span>{mode === "diff" ? "Tam Dosya" : "Farklar"}</span>
          </button>
          <button
            type="button"
            onClick={handleReveal}
            className="p-1.5 rounded-lg border border-white/10 bg-white/5 hover:bg-white/10 text-slate-300 hover:text-white cursor-pointer"
            title="Klasörde göster"
          >
            <FolderOpen className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            disabled={undoing || isReverted}
            onClick={handleUndoFile}
            data-testid="diff-drawer-undo-btn"
            className={`px-2.5 py-1 rounded-lg border text-[10.5px] font-semibold inline-flex items-center gap-1 cursor-pointer transition ${
              isReverted
                ? "border-emerald-500/35 bg-emerald-500/15 text-emerald-300"
                : "border-amber-500/35 bg-amber-500/15 hover:bg-amber-500/25 text-amber-200"
            }`}
          >
            {isReverted ? <CheckCircle2 className="w-3 h-3" /> : <Undo2 className="w-3 h-3" />}
            <span>{isReverted ? "Geri Alındı" : "Geri Al"}</span>
          </button>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg hover:bg-white/10 text-slate-400 hover:text-white cursor-pointer"
            title="Kapat"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Çoklu dosya sekmeleri */}
      {allFiles.length > 1 && (
        <div className="px-3 py-1.5 border-b border-white/10 bg-white/[0.02] flex items-center gap-1.5 overflow-x-auto shrink-0">
          {allFiles.map((f) => (
            <button
              key={f.path}
              type="button"
              onClick={() => onSelectFile(f)}
              className={`px-2.5 py-1 rounded-lg text-[11px] font-mono inline-flex items-center gap-1.5 cursor-pointer shrink-0 transition ${
                f.path === file.path
                  ? "bg-sky-500/20 border border-sky-400/40 text-sky-200"
                  : "border border-transparent text-slate-400 hover:text-slate-200 hover:bg-white/5"
              }`}
            >
              <span>{f.name}</span>
              <span className="text-emerald-400">+{f.added}</span>
              <span className="text-rose-400">-{f.removed}</span>
            </button>
          ))}
        </div>
      )}

      {/* Kod / Diff Gövdesi */}
      <div className="flex-1 overflow-auto font-mono text-[12px] leading-relaxed" data-testid="diff-drawer-body">
        {loading ? (
          <div className="h-full flex items-center justify-center gap-2 text-xs text-sky-300">
            <Loader2 className="w-4 h-4 animate-spin" />
            <span>Dosya farkı hazırlanıyor…</span>
          </div>
        ) : err ? (
          <div className="p-4 text-xs text-rose-300">{err}</div>
        ) : mode === "full" ? (
          <div className="py-2">
            {(data?.after || "").replace(/\r\n/g, "\n").split("\n").map((ln, idx) => (
              <div key={idx} className="flex hover:bg-white/[0.03] px-2">
                <span className="w-11 pr-3 text-right select-none text-slate-500 shrink-0">{idx + 1}</span>
                <span className="whitespace-pre text-slate-200">{ln || " "}</span>
              </div>
            ))}
          </div>
        ) : (
          <div className="py-2">
            {diffRows.map((r, idx) => {
              const rowCls =
                r.type === "add"
                  ? "bg-emerald-500/18 text-emerald-200 border-l-2 border-emerald-400"
                  : r.type === "del"
                  ? "bg-rose-500/18 text-rose-200 border-l-2 border-rose-400"
                  : "text-slate-300/85 border-l-2 border-transparent hover:bg-white/[0.02]";
              const sign = r.type === "add" ? "+" : r.type === "del" ? "-" : " ";
              const signCls =
                r.type === "add"
                  ? "text-emerald-400 font-bold"
                  : r.type === "del"
                  ? "text-rose-400 font-bold"
                  : "text-slate-600";
              return (
                <div key={idx} className={`flex px-2 ${rowCls}`}>
                  <span className="w-9 pr-2 text-right select-none text-slate-500 text-[11px] shrink-0">
                    {r.oldLine ?? ""}
                  </span>
                  <span className="w-9 pr-2 text-right select-none text-slate-500 text-[11px] shrink-0">
                    {r.newLine ?? ""}
                  </span>
                  <span className={`w-4 select-none shrink-0 ${signCls}`}>{sign}</span>
                  <span className="whitespace-pre">{r.text || " "}</span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </aside>
  );
}
