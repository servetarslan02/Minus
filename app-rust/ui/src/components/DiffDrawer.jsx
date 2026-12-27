import React, { useEffect, useMemo, useState } from "react";
import { CheckCircle2, FileCode2, FolderOpen, Loader2, Undo2, X } from "lucide-react";
import { Highlight } from "prism-react-renderer";
import { api, getAuthHeaders } from "../api.js";
import { detectPrismLang, getVsCodeChrome } from "../utils/codeTheme.js";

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
  theme = "dark",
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
    // Bu oturumda sıfırdan oluşturulan dosya: tüm güncel satırlar eklenen (+) olarak tutarlı görünür
    if (file?.createdInSession && data.after) {
      return data.after.replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n").map((text, i) => ({
        type: "add",
        oldLine: null,
        newLine: i + 1,
        text,
      }));
    }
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
      type: "add",
      oldLine: null,
      newLine: i + 1,
      text,
    }));
  }, [data, file?.toolDiff]);

  const stats = useMemo(() => {
    let add = 0;
    let del = 0;
    let firstChanged = null;
    let lastChanged = null;
    for (const r of diffRows) {
      if (r.type === "add") {
        add++;
        const ln = r.newLine ?? r.oldLine;
        if (ln != null) {
          if (firstChanged === null) firstChanged = ln;
          lastChanged = ln;
        }
      } else if (r.type === "del") {
        del++;
        const ln = r.oldLine ?? r.newLine;
        if (ln != null) {
          if (firstChanged === null) firstChanged = ln;
          lastChanged = ln;
        }
      }
    }
    const rangeLabel =
      firstChanged !== null
        ? firstChanged === lastChanged
          ? `Satır ${firstChanged}`
          : `Satır ${firstChanged}–${lastChanged}`
        : "";
    return { add, del, rangeLabel };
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
      className="w-[48vw] min-w-[440px] max-w-[820px] h-screen border-l border-[var(--border)] bg-[var(--bg-sidebar)]/92 backdrop-blur-2xl flex flex-col shrink-0 z-30 shadow-[-12px_0_40px_rgba(0,0,0,0.35)]"
    >
      {/* Üst Başlık */}
      <div className="h-[52px] px-4 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/40 flex items-center justify-between gap-2.5 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <div className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
            <FileCode2 className="w-4 h-4" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="text-[12.5px] font-mono font-semibold text-[var(--text-primary)] truncate" title={file.path}>
                {file.name}
              </span>
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[10.5px] font-mono shrink-0 tabular">
                <span className="text-[var(--success-text)]">+{stats.add}</span>
                <span className="text-[var(--danger-text)]">-{stats.del}</span>
              </span>
              {stats.rangeLabel && (
                <span className="px-1.5 py-0.5 rounded-md bg-[var(--accent-soft)] border border-[var(--accent-border)] text-[10px] font-mono text-[var(--accent-text)] shrink-0">
                  {stats.rangeLabel}
                </span>
              )}
              <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0 tabular">
                · {(mode === "full" ? (data?.after || "").replace(/\r\n/g, "\n").replace(/\n$/, "").split("\n").length : diffRows.length)} satır
              </span>
            </div>
            <div className="text-[10px] font-mono text-[var(--text-muted)] truncate" title={file.path}>
              {file.path}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {/* Segmented pill toggle: Farklar | Tam Dosya */}
          <div className="inline-flex items-center p-0.5 rounded-xl bg-[var(--bg-surface)] border border-[var(--border)] text-[10.5px] font-mono">
            <button
              type="button"
              onClick={() => setMode("diff")}
              className={`h-7 px-2.5 rounded-lg cursor-pointer transition ${
                mode === "diff"
                  ? "bg-[var(--accent-soft)] text-[var(--accent-text)] font-semibold"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
            >
              Farklar
            </button>
            <button
              type="button"
              onClick={() => setMode("full")}
              className={`h-7 px-2.5 rounded-lg cursor-pointer transition ${
                mode === "full"
                  ? "bg-[var(--accent-soft)] text-[var(--accent-text)] font-semibold"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
            >
              Tam Dosya
            </button>
          </div>

          <button
            type="button"
            onClick={handleReveal}
            className="w-8 h-8 rounded-xl border border-[var(--border)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
            title="Klasörde göster"
          >
            <FolderOpen className="w-3.5 h-3.5" />
          </button>

          <button
            type="button"
            disabled={undoing || isReverted}
            onClick={handleUndoFile}
            data-testid="diff-drawer-undo-btn"
            className={`h-8 px-2.5 rounded-xl border text-[11px] font-semibold inline-flex items-center gap-1.5 cursor-pointer transition ${
              isReverted
                ? "border-[var(--success-border)] bg-[var(--success-soft)] text-[var(--success-text)]"
                : "border-[var(--warning-border)] bg-[var(--warning-soft)] hover:brightness-110 text-[var(--warning-text)]"
            }`}
          >
            {isReverted ? <CheckCircle2 className="w-3.5 h-3.5" /> : <Undo2 className="w-3.5 h-3.5" />}
            <span>{isReverted ? "Geri Alındı" : "Geri Al"}</span>
          </button>

          <button
            type="button"
            onClick={onClose}
            className="w-8 h-8 rounded-xl hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
            title="Kapat"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Çoklu dosya sekmeleri */}
      {allFiles.length > 1 && (
        <div className="px-4 py-1.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)]/25 flex items-center gap-1.5 overflow-x-auto shrink-0 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {allFiles.map((f) => (
            <button
              key={f.path}
              type="button"
              onClick={() => onSelectFile(f)}
              className={`h-7 px-2.5 rounded-lg text-[11px] font-mono inline-flex items-center gap-1.5 cursor-pointer shrink-0 transition ${
                f.path === file.path
                  ? "bg-[var(--accent-soft)] border border-[var(--accent-border)] text-[var(--accent-text)] font-semibold"
                  : "border border-transparent text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
              }`}
            >
              <span>{f.name}</span>
              {f.added > 0 && <span className="text-[var(--success-text)]">+{f.added}</span>}
              {f.removed > 0 && <span className="text-[var(--danger-text)]">-{f.removed}</span>}
            </button>
          ))}
        </div>
      )}

      {/* Kod / Diff Gövdesi — VS Code Dark+ / Light+ */}
      {(() => {
        const vs = getVsCodeChrome(theme);
        const prismLang = detectPrismLang(file.path || file.name);
        const fullCode = (data?.after || "").replace(/\r\n/g, "\n").replace(/\n$/, "");
        const diffCode = diffRows.map((r) => r.text || "").join("\n");
        const numCls = vs.isLight
          ? "w-9 pr-2 text-right select-none text-[#237893] text-[11px] shrink-0 tabular"
          : "w-9 pr-2 text-right select-none text-[#858585] text-[11px] shrink-0 tabular";
        const numBorderCls = vs.isLight ? "border-r border-[#e5e5e5]" : "border-r border-[#2d2d2d]";
        return (
          <div className={`flex-1 overflow-auto font-mono text-[12px] leading-[1.65] ${vs.bodyBgCls}`} data-testid="diff-drawer-body" data-mode={mode}>
            {loading ? (
              <div className="h-full flex items-center justify-center gap-2 text-xs text-sky-400">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Dosya farkı hazırlanıyor…</span>
              </div>
            ) : err ? (
              <div className="p-4 text-xs text-rose-400">{err}</div>
            ) : mode === "full" ? (
              <Highlight theme={vs.prismTheme} code={fullCode} language={prismLang}>
                {({ tokens, getTokenProps }) => (
                  <div className="py-2">
                    {tokens.map((lineTokens, idx) => (
                      <div key={idx} className={`flex px-2 ${vs.rowHoverCls}`}>
                        <span className={vs.gutterCls}>{idx + 1}</span>
                        <span className="whitespace-pre">
                          {lineTokens.map((tok, ti) => (
                            <span key={ti} {...getTokenProps({ token: tok })} />
                          ))}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </Highlight>
            ) : (
              <Highlight theme={vs.prismTheme} code={diffCode} language={prismLang}>
                {({ tokens, getTokenProps }) => (
                  <div className="py-2">
                    {diffRows.map((r, idx) => {
                      const lineTokens = tokens[idx] || [];
                      const rowCls =
                        r.type === "add"
                          ? (vs.isLight ? "bg-emerald-500/[0.12] border-l-2 border-emerald-500" : "bg-emerald-500/[0.13] border-l-2 border-emerald-400")
                          : r.type === "del"
                          ? (vs.isLight ? "bg-rose-500/[0.12] border-l-2 border-rose-500" : "bg-rose-500/[0.13] border-l-2 border-rose-400")
                          : `border-l-2 border-transparent ${vs.rowHoverCls}`;
                      const sign = r.type === "add" ? "+" : r.type === "del" ? "-" : " ";
                      const signCls =
                        r.type === "add"
                          ? "text-emerald-400 font-bold"
                          : r.type === "del"
                          ? "text-rose-400 font-bold"
                          : vs.mutedCls;
                      return (
                        <div key={idx} className={`flex px-2 ${rowCls}`}>
                          <span className={numCls}>{r.oldLine ?? ""}</span>
                          <span className={`${numCls} mr-2 ${numBorderCls}`}>{r.newLine ?? ""}</span>
                          <span className={`w-4 select-none shrink-0 ${signCls}`}>{sign}</span>
                          <span className="whitespace-pre">
                            {lineTokens.length > 0
                              ? lineTokens.map((tok, ti) => <span key={ti} {...getTokenProps({ token: tok })} />)
                              : (r.text || " ")}
                          </span>
                        </div>
                      );
                    })}
                  </div>
                )}
              </Highlight>
            )}
          </div>
        );
      })()}
    </aside>
  );
}
