import React, { useEffect, useMemo, useState } from "react";
import { CheckCircle2, FileCode2, FolderOpen, Loader2, Undo2, X } from "lucide-react";
import { api, getAuthHeaders } from "../api.js";

/** Basit LCS tabanlı satır satır diff (önce -> sonra) */
function computeLineDiff(beforeText, afterText) {
  const a = beforeText ? beforeText.replace(/\r\n/g, "\n").split("\n") : [];
  const b = afterText ? afterText.replace(/\r\n/g, "\n").split("\n") : [];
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
  initialMode = "diff",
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
  const [mode, setMode] = useState(initialMode);
  const [undoing, setUndoing] = useState(false);

  useEffect(() => {
    setMode(initialMode || "diff");
  }, [initialMode, file?.path]);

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
      className="w-[48vw] min-w-[440px] max-w-[820px] h-screen border-l border-white/[0.08] bg-gradient-to-b from-[#0d1324] to-[#080c17] backdrop-blur-2xl flex flex-col shrink-0 z-30 shadow-[-12px_0_40px_rgba(0,0,0,0.45)]"
    >
      {/* Üst Başlık */}
      <div className="h-12.5 px-3.5 border-b border-white/[0.07] bg-white/[0.02] flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <div className="w-7 h-7 rounded-lg bg-sky-500/15 border border-sky-400/25 flex items-center justify-center text-sky-300 shrink-0">
            <FileCode2 className="w-3.5 h-3.5" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="text-[12.5px] font-mono font-semibold text-slate-100 truncate" title={file.path}>
                {file.name}
              </span>
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-white/[0.04] border border-white/[0.06] text-[10.5px] font-mono shrink-0">
                <span className="text-emerald-400">+{stats.add}</span>
                <span className="text-rose-400">-{stats.del}</span>
              </span>
            </div>
            <div className="text-[10px] font-mono text-slate-400/80 truncate" title={file.path}>
              {file.path}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {/* Segmented pill toggle: Farklar | Tam Dosya */}
          <div className="inline-flex items-center p-0.5 rounded-lg bg-white/[0.04] border border-white/[0.07] text-[10.5px] font-mono">
            <button
              type="button"
              onClick={() => setMode("diff")}
              className={`px-2 py-0.5 rounded-md cursor-pointer transition ${
                mode === "diff" ? "bg-sky-500/25 text-sky-200 font-semibold" : "text-slate-400 hover:text-slate-200"
              }`}
            >
              Farklar
            </button>
            <button
              type="button"
              onClick={() => setMode("full")}
              className={`px-2 py-0.5 rounded-md cursor-pointer transition ${
                mode === "full" ? "bg-sky-500/25 text-sky-200 font-semibold" : "text-slate-400 hover:text-slate-200"
              }`}
            >
              Tam Dosya
            </button>
          </div>

          <button
            type="button"
            onClick={handleReveal}
            className="w-7 h-7 rounded-lg border border-white/[0.07] bg-white/[0.03] hover:bg-white/[0.08] text-slate-300 hover:text-white inline-flex items-center justify-center cursor-pointer transition"
            title="Klasörde göster"
          >
            <FolderOpen className="w-3.5 h-3.5" />
          </button>

          <button
            type="button"
            disabled={undoing || isReverted}
            onClick={handleUndoFile}
            data-testid="diff-drawer-undo-btn"
            className={`h-7 px-2.5 rounded-lg border text-[10.5px] font-semibold inline-flex items-center gap-1 cursor-pointer transition ${
              isReverted
                ? "border-emerald-400/30 bg-emerald-500/[0.14] text-emerald-300"
                : "border-amber-400/30 bg-amber-500/[0.14] hover:bg-amber-500/[0.24] text-amber-200"
            }`}
          >
            {isReverted ? <CheckCircle2 className="w-3 h-3" /> : <Undo2 className="w-3 h-3" />}
            <span>{isReverted ? "Geri Alındı" : "Geri Al"}</span>
          </button>

          <button
            type="button"
            onClick={onClose}
            className="w-7 h-7 rounded-lg hover:bg-white/[0.08] text-slate-400 hover:text-white inline-flex items-center justify-center cursor-pointer transition"
            title="Kapat"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Çoklu dosya sekmeleri */}
      {allFiles.length > 1 && (
        <div className="px-3 py-1.5 border-b border-white/[0.06] bg-white/[0.015] flex items-center gap-1.5 overflow-x-auto shrink-0 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {allFiles.map((f) => (
            <button
              key={f.path}
              type="button"
              onClick={() => onSelectFile(f)}
              className={`px-2.5 py-1 rounded-lg text-[11px] font-mono inline-flex items-center gap-1.5 cursor-pointer shrink-0 transition ${
                f.path === file.path
                  ? "bg-sky-500/20 border border-sky-400/35 text-sky-100"
                  : "border border-transparent text-slate-400 hover:text-slate-200 hover:bg-white/[0.05]"
              }`}
            >
              <span>{f.name}</span>
              {f.added > 0 && <span className="text-emerald-400">+{f.added}</span>}
              {f.removed > 0 && <span className="text-rose-400">-{f.removed}</span>}
            </button>
          ))}
        </div>
      )}

      {/* Kod / Diff Gövdesi */}
      <div className="flex-1 overflow-auto font-mono text-[12px] leading-[1.65]" data-testid="diff-drawer-body" data-mode={mode}>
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
              <div key={idx} className="flex hover:bg-white/[0.025] px-2">
                <span className="w-11 pr-3 mr-3 text-right select-none text-slate-500/80 border-r border-white/[0.06] shrink-0">
                  {idx + 1}
                </span>
                <span className="whitespace-pre text-slate-200">{ln || " "}</span>
              </div>
            ))}
          </div>
        ) : (
          <div className="py-2">
            {diffRows.map((r, idx) => {
              const rowCls =
                r.type === "add"
                  ? "bg-emerald-500/[0.12] text-emerald-100 border-l-2 border-emerald-400"
                  : r.type === "del"
                  ? "bg-rose-500/[0.12] text-rose-100 border-l-2 border-rose-400"
                  : "text-slate-300/80 border-l-2 border-transparent hover:bg-white/[0.02]";
              const sign = r.type === "add" ? "+" : r.type === "del" ? "-" : " ";
              const signCls =
                r.type === "add"
                  ? "text-emerald-400 font-bold"
                  : r.type === "del"
                  ? "text-rose-400 font-bold"
                  : "text-slate-600";
              return (
                <div key={idx} className={`flex px-2 ${rowCls}`}>
                  <span className="w-8 pr-2 text-right select-none text-slate-500/75 text-[11px] shrink-0">
                    {r.oldLine ?? ""}
                  </span>
                  <span className="w-8 pr-2 mr-2 text-right select-none text-slate-500/75 text-[11px] border-r border-white/[0.06] shrink-0">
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
