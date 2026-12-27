import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { ArrowDownCircle, CheckCircle2, ExternalLink, RefreshCw, RotateCcw, X } from "lucide-react";
import { Badge, Button } from "./ui.jsx";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

function fmtMb(bytes) {
  const n = Number(bytes || 0);
  if (!n) return "";
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(2)} GB`;
  return `${Math.max(1, Math.round(n / 1024 ** 2))} MB`;
}

export default function StrataUpdateToast({
  updateInfo,
  visible,
  busy,
  onUpdate,
  onRollback,
  onDismiss,
}) {
  const show = Boolean(visible && updateInfo?.has_update);
  const updates = Array.isArray(updateInfo?.updates) ? updateInfo.updates : [];
  const notes = Array.isArray(updateInfo?.release_notes) ? updateInfo.release_notes : [];

  return (
    <AnimatePresence>
      {show && (
        <motion.div
          role="status"
          aria-live="polite"
          initial={{ opacity: 0, y: 16, scale: 0.95 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: 10, scale: 0.95 }}
          transition={SPRING_SNAPPY}
          className="fixed bottom-16 right-5 z-[85] w-[328px] max-w-[calc(100vw-2rem)] rounded-[20px] border border-[var(--border-strong)] bg-[var(--bg-elevated)]/92 backdrop-blur-xl shadow-[0_20px_50px_-14px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)] overflow-hidden"
        >
          <div className="px-3.5 py-2.5 flex items-center justify-between gap-2 border-b border-[var(--border-subtle)]">
            <div className="flex items-center gap-2 min-w-0">
              <span className="w-6 h-6 rounded-full bg-[var(--accent-soft)] text-[var(--accent-text)] flex items-center justify-center shrink-0">
                <ArrowDownCircle className="w-3.5 h-3.5" />
              </span>
              <span className="text-[12.5px] font-semibold text-[var(--text-primary)] truncate">
                Strata Güncellemesi
              </span>
              {updateInfo.release_tag && <Badge tone="accent">{updateInfo.release_tag}</Badge>}
            </div>
            <button
              type="button"
              onClick={onDismiss}
              aria-label="Kapat"
              className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>

          <div className="px-3.5 py-2.5 space-y-2 text-[11.5px]">
            <div className="space-y-1">
              {updates.map((u, idx) => (
                <div
                  key={`${u.component}-${idx}`}
                  className="flex items-center justify-between gap-2 rounded-xl bg-[var(--bg-canvas)]/70 px-2.5 py-1.5"
                >
                  <span className="font-medium text-[var(--text-primary)] truncate">{u.title}</span>
                  <div className="flex items-center gap-1 shrink-0 font-mono text-[10.5px]">
                    <span className="text-[var(--text-muted)]">{u.installed || "yok"}</span>
                    <span className="text-[var(--text-muted)]">→</span>
                    <span className="text-[var(--accent-text)] font-semibold">{u.offered || "yeni"}</span>
                    {u.download_bytes > 0 && (
                      <span className="text-[var(--text-muted)]">({fmtMb(u.download_bytes)})</span>
                    )}
                  </div>
                </div>
              ))}
            </div>

            {notes.length > 0 && (
              <div className="rounded-xl bg-[var(--bg-canvas)]/55 px-2.5 py-2 space-y-1">
                <ul className="space-y-0.5 text-[11px] text-[var(--text-secondary)] leading-snug list-disc pl-3.5">
                  {notes.slice(0, 3).map((line, i) => (
                    <li key={i}>{line}</li>
                  ))}
                </ul>
                {updateInfo.release_url && (
                  <a
                    href={updateInfo.release_url}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-[10.5px] font-medium text-[var(--accent-text)] hover:underline pt-0.5"
                  >
                    Tüm notlar <ExternalLink className="w-2.5 h-2.5" />
                  </a>
                )}
              </div>
            )}

            <div className="flex items-center justify-between gap-2 pt-0.5">
              <button
                type="button"
                disabled={busy}
                onClick={onRollback}
                className="inline-flex items-center gap-1 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer disabled:opacity-50 transition"
              >
                <RotateCcw className="w-3 h-3" />
                Rollback
              </button>
              <div className="flex items-center gap-1.5">
                <Button size="xs" variant="ghost" className="!rounded-full" onClick={onDismiss} disabled={busy}>
                  Sonra
                </Button>
                <Button size="xs" variant="primary" className="!rounded-full !px-3" onClick={onUpdate} disabled={busy}>
                  {busy ? (
                    <>
                      <RefreshCw className="w-3 h-3 animate-spin" />
                      Güncelleniyor…
                    </>
                  ) : (
                    <>
                      <CheckCircle2 className="w-3 h-3" />
                      Güncelle
                    </>
                  )}
                </Button>
              </div>
            </div>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
