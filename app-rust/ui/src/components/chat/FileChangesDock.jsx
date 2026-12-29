import React, { useMemo, useState } from "react";
import { Check, CheckCircle2, ChevronDown, ChevronUp, FileCode2, Undo2, X } from "lucide-react";
import { api } from "../../api.js";
import FloatingDockShell from "./FloatingDockShell.jsx";
import { extractSessionFileChanges } from "../../utils/floatingDockLayout.js";

export { extractSessionFileChanges };

export default function FileChangesDock({
  sessionId,
  messages,
  streaming,
  hidden = false,
  diffFile,
  onOpenDiff,
  revertedPaths,
  onMarkReverted,
  acceptedCount = 0,
  onAcceptOrDismiss,
  toast,
}) {
  const [undoingAll, setUndoingAll] = useState(false);
  const [collapsed, setCollapsed] = useState(false);

  // Yalnızca onay sonrası (acceptedCount'tan sonraki) canlı dosya değişimlerini çıkar
  const { files, signature, totalMutations } = useMemo(
    () => extractSessionFileChanges(messages, acceptedCount),
    [messages, acceptedCount]
  );

  if (hidden || files.length === 0) return null;

  const activeFiles = files.filter((f) => !revertedPaths.has(f.path));
  const allReverted = activeFiles.length === 0;

  const handleUndoAll = async () => {
    if (undoingAll || allReverted) return;
    setUndoingAll(true);
    try {
      const res = await api("/api/undo/revert-files", {
        method: "POST",
        body: JSON.stringify({ paths: activeFiles.map((f) => f.path) }),
      });
      if (res?.ok) {
        onMarkReverted(res.reverted || []);
        toast(`Geri alındı: ${(res.reverted || []).length} dosya eski haline döndürüldü.`);
      } else {
        toast((res?.errors && res.errors[0]) || res?.error || "Geri alınacak kayıt bulunamadı.", "err");
      }
    } catch (e) {
      toast(`Geri alma hatası: ${e.message}`, "err");
    } finally {
      setUndoingAll(false);
    }
  };

  return (
    <FloatingDockShell
      storageKey="file_changes"
      widthClass="w-[232px]"
      zIndexClass="z-30"
      testId="file-changes-dock"
      dataSessionId={sessionId || ""}
      headerLeft={
        <div className="flex items-center gap-1 min-w-0">
          <FileCode2 className="w-3 h-3 text-[var(--info-text)]/90 shrink-0" />
          <span className="text-[11px] font-medium tracking-[-0.01em] text-[var(--text-primary)]/90 truncate">
            Değişim Günlüğü
          </span>
          <span className="text-[9.5px] font-mono tabular px-1.5 py-0.5 rounded-full bg-[var(--bg-hover)] text-[var(--text-secondary)] shrink-0">
            {files.length}
          </span>
          {streaming && (
            <span
              className="w-1.5 h-1.5 rounded-full bg-[var(--accent)] animate-pulse shrink-0"
              title="Canlı izleniyor"
            />
          )}
        </div>
      }
      headerRight={
        <>
          <button
            type="button"
            onClick={() => setCollapsed((c) => !c)}
            className="w-5 h-5 rounded-md hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
            title={collapsed ? "Genişlet" : "Daralt"}
          >
            {collapsed ? <ChevronDown className="w-3 h-3" /> : <ChevronUp className="w-3 h-3" />}
          </button>
          <button
            type="button"
            onClick={() => onAcceptOrDismiss(totalMutations, signature)}
            data-testid="turn-dismiss-btn"
            title="Kapat (yalnızca yeni değişiklikleri göster)"
            className="w-5 h-5 rounded-md hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
          >
            <X className="w-3 h-3" />
          </button>
        </>
      }
    >
      {!collapsed && (
        <>
          <div className="px-1.5 py-1.5 space-y-0.5 max-h-44 overflow-y-auto">
            {files.map((f) => {
              const isReverted = revertedPaths.has(f.path);
              const isSelected = diffFile?.path === f.path;
              return (
                <div
                  key={f.path}
                  data-testid="changed-file-pill"
                  className={`flex items-center justify-between gap-1 rounded-lg text-[10.5px] font-normal overflow-hidden transition-colors ${
                    isSelected
                      ? "bg-[var(--info-soft)]/80 text-[var(--info-text)]"
                      : isReverted
                      ? "bg-[var(--success-soft)]/50 text-[var(--success-text)]/80 line-through"
                      : "hover:bg-[var(--bg-hover)] text-[var(--text-primary)]/85"
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => onOpenDiff(f, files, "full")}
                    data-testid="changed-file-name-btn"
                    title={`${f.path} — dosyanın tamamını sağ panelde aç`}
                    className="flex-1 min-w-0 inline-flex items-center gap-1.5 px-1.5 py-1 cursor-pointer transition text-left"
                  >
                    <FileCode2 className="w-3 h-3 text-[var(--info-text)]/75 shrink-0" />
                    <span className="font-mono font-normal truncate">{f.name}</span>
                  </button>
                  {(f.added > 0 || f.removed > 0) && (
                    <button
                      type="button"
                      onClick={() => onOpenDiff(f, files, "diff")}
                      data-testid="changed-file-diff-btn"
                      title="Satır farklarını aç"
                      className="inline-flex items-center gap-0.5 px-1.5 py-1 hover:bg-white/[0.08] rounded-md text-[9.5px] font-mono font-normal tabular shrink-0 cursor-pointer transition"
                    >
                      {f.added > 0 && <span className="text-[var(--success-text)]/90">+{f.added}</span>}
                      {f.removed > 0 && <span className="text-[var(--danger-text)]/90">-{f.removed}</span>}
                    </button>
                  )}
                </div>
              );
            })}
          </div>

          <div className="px-2 py-1.5 border-t border-white/[0.07] bg-white/[0.02] flex items-center justify-end gap-1.5">
            <button
              type="button"
              onClick={() => {
                onAcceptOrDismiss(totalMutations, signature);
                toast("Değişiklikler onaylandı — bundan sonra yalnızca yeni değişimler görünecek.");
              }}
              data-testid="turn-accept-btn"
              title="Değişiklikleri onayla ve listeden kaldır"
              className="h-6 px-2 rounded-lg border border-[var(--success-border)]/70 bg-[var(--success-soft)]/70 hover:brightness-110 text-[var(--success-text)] text-[10px] font-medium inline-flex items-center gap-1 cursor-pointer transition"
            >
              <Check className="w-2.5 h-2.5" />
              <span>Onayla</span>
            </button>

            <button
              type="button"
              disabled={undoingAll || allReverted || streaming}
              onClick={handleUndoAll}
              data-testid="turn-undo-btn"
              title="Değişiklikleri eski haline geri al"
              className={`h-6 px-2 rounded-lg border text-[10px] font-medium inline-flex items-center gap-1 cursor-pointer transition disabled:opacity-50 ${
                allReverted
                  ? "border-[var(--success-border)]/70 bg-[var(--success-soft)]/70 text-[var(--success-text)]"
                  : "border-[var(--warning-border)]/70 bg-[var(--warning-soft)]/70 hover:brightness-110 text-[var(--warning-text)]"
              }`}
            >
              {allReverted ? <CheckCircle2 className="w-2.5 h-2.5" /> : <Undo2 className="w-2.5 h-2.5" />}
              <span>{allReverted ? "Geri Alındı" : undoingAll ? "…" : "Geri Al"}</span>
            </button>
          </div>
        </>
      )}
    </FloatingDockShell>
  );
}
