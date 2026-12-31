import React from "react";
import { AnimatePresence, motion } from "framer-motion";
import { ArrowDownCircle, CheckCircle2, ExternalLink, RefreshCw, X } from "lucide-react";
import { Button } from "./ui.jsx";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

function fmtMb(bytes) {
  const n = Number(bytes || 0);
  if (!Number.isFinite(n) || n <= 0) return "";
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(2)} GB`;
  return `${Math.max(1, Math.round(n / 1024 ** 2))} MB`;
}

function fmtSpeed(bps) {
  const n = Number(bps || 0);
  if (!Number.isFinite(n) || n <= 0) return "";
  return `${(n / 1024 ** 2).toFixed(1)} MB/sn`;
}

function fmtEta(seconds) {
  const s = Math.round(Number(seconds || 0));
  if (!Number.isFinite(s) || s <= 0) return "";
  if (s < 60) return `~${s} sn`;
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return rem > 0 ? `~${m} dk ${rem} sn` : `~${m} dk`;
}

function cleanNoteLine(line) {
  return String(line || "")
    .replace(/<[^>]*>/g, "")
    .replace(/^[-#*>\s]+/, "")
    .trim();
}

function isSafeHttpsUrl(raw) {
  try {
    const u = new URL(String(raw || "").trim());
    return u.protocol === "https:";
  } catch {
    return false;
  }
}

export default function StrataUpdateToast({
  updateInfo,
  visible,
  busy,
  progress,
  onUpdate,
  onDismiss,
  rightOffset = 0,
}) {
  const show = Boolean(visible && updateInfo?.has_update);
  const updates = Array.isArray(updateInfo?.updates) ? updateInfo.updates : [];
  const rawNotes = Array.isArray(updateInfo?.release_notes) ? updateInfo.release_notes : [];
  const notes = rawNotes.map(cleanNoteLine).filter(Boolean);
  const totalBytes = updates.reduce((acc, u) => acc + Number(u.download_bytes || 0), 0);
  const hasSizes = updates.some((u) => Number(u.download_bytes || 0) > 0);
  const pDone = Number(progress?.done_bytes || 0);
  const pTotal = Number(progress?.total_bytes || 0);
  const pPct = pTotal > 0 ? Math.min(100, Math.max(0, Math.round(progress?.percent ?? (pDone * 100) / pTotal))) : 0;
  const pSpeed = fmtSpeed(progress?.bytes_per_second);
  const pEta = fmtEta(
    progress?.eta_seconds ??
      (progress?.bytes_per_second > 0 && pTotal > pDone ? (pTotal - pDone) / progress.bytes_per_second : 0)
  );
  const overallDone = Number(progress?.overall_done_bytes || 0);
  const activeComp = String(progress?.component || "");
  const completedComps = new Set(Array.isArray(progress?.completed_components) ? progress.completed_components : []);

  return (
    <AnimatePresence>
      {show && (
        <motion.div
          role="status"
          aria-live="polite"
          initial={{ opacity: 0, y: -12, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: -8, scale: 0.96 }}
          transition={SPRING_SNAPPY}
          style={{ right: rightOffset + 20 }}
          className="fixed top-14 z-[85] w-[364px] max-w-[calc(100vw-2rem)] rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-elevated)]/95 backdrop-blur-xl shadow-[0_18px_48px_-14px_rgba(0,0,0,0.48),inset_0_1px_0_rgba(255,255,255,0.06)] overflow-hidden"
        >
          {/* Header */}
          <div className="px-4 py-3 flex items-center justify-between gap-2 border-b border-[var(--border-subtle)]">
            <div className="flex items-center gap-2 min-w-0">
              <span className="w-6 h-6 rounded-lg bg-[var(--accent-soft)] text-[var(--accent-text)] flex items-center justify-center shrink-0">
                <ArrowDownCircle className="w-3.5 h-3.5" />
              </span>
              <span className="text-[12.5px] font-semibold tracking-tight text-[var(--text-primary)] truncate">
                Strata Güncellemesi
              </span>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              {updateInfo.release_tag && (
                <span className="px-2 py-0.5 rounded-md bg-[var(--accent-soft)] text-[var(--accent-text)] font-mono text-[10.5px] font-medium leading-tight">
                  {updateInfo.release_tag}
                </span>
              )}
              <button
                type="button"
                onClick={onDismiss}
                disabled={busy}
                aria-label="Kapat"
                title={busy ? "Güncelleme sürerken kapatılamaz" : "Kapat"}
                className="w-6 h-6 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer disabled:opacity-35 disabled:cursor-not-allowed transition"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {/* Body */}
          <div className="px-4 py-3 space-y-2.5 text-[11.5px]">
            {/* Unified component list */}
            <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/65 overflow-hidden divide-y divide-[var(--border-subtle)]/70">
              {updates.map((u, idx) => {
                const isDone = busy && completedComps.has(u.component);
                const isActive = busy && activeComp && activeComp === u.component && !isDone;
                return (
                  <div
                    key={`${u.component}-${idx}`}
                    className={`px-3 py-2 flex items-center justify-between gap-2.5 transition ${
                      isActive ? "bg-[var(--accent-soft)]/45" : ""
                    }`}
                  >
                    <div className="flex items-center gap-1.5 min-w-0">
                      {isDone && <CheckCircle2 className="w-3 h-3 text-[var(--success-text)] shrink-0" />}
                      {isActive && <RefreshCw className="w-3 h-3 text-[var(--accent-text)] animate-spin shrink-0" />}
                      <span className="font-medium text-[var(--text-primary)] truncate">{u.title}</span>
                    </div>
                    <div className="flex items-center gap-2 shrink-0 font-mono text-[10.5px] tabular-nums whitespace-nowrap">
                      <span className="flex items-center gap-1">
                        <span className="text-[var(--text-muted)]">{u.installed || "yok"}</span>
                        <span className="text-[var(--text-muted)]/60">→</span>
                        <span className="text-[var(--accent-text)] font-semibold">{u.offered || "yeni"}</span>
                      </span>
                      {hasSizes && (
                        <span className="w-[46px] text-right text-[var(--text-muted)]">
                          {u.download_bytes > 0 ? fmtMb(u.download_bytes) : "—"}
                        </span>
                      )}
                    </div>
                  </div>
                );
              })}
              {totalBytes > 0 && !busy && (
                <div className="px-3 py-1.5 bg-[var(--bg-surface)]/45 flex items-center justify-between text-[10.5px]">
                  <span className="text-[var(--text-muted)]">Toplam indirme</span>
                  <span className="font-mono tabular-nums font-medium text-[var(--text-secondary)]">
                    {fmtMb(totalBytes)}
                  </span>
                </div>
              )}
            </div>

            {/* Active download progress */}
            {busy && (
              <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/80 px-3 py-2.5 space-y-2">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="text-[var(--text-primary)] font-medium truncate">
                    {progress?.message || "Güncelleme hazırlanıyor…"}
                  </span>
                  {pTotal > 0 && (
                    <span className="font-mono tabular-nums text-[10.5px] text-[var(--accent-text)] shrink-0 font-semibold">
                      %{pPct}
                    </span>
                  )}
                </div>
                <div className="w-full h-1.5 rounded-full bg-[var(--bg-hover)] overflow-hidden">
                  <div
                    className={`h-full rounded-full bg-[var(--accent)] transition-all duration-200 ${pTotal > 0 ? "" : "w-1/3 animate-pulse"}`}
                    style={pTotal > 0 ? { width: `${pPct}%` } : undefined}
                  />
                </div>
                {pTotal > 0 && (
                  <div className="flex items-center justify-between gap-2 font-mono tabular-nums text-[10px] text-[var(--text-muted)]">
                    <span>{fmtMb(pDone) || "0 MB"} / {fmtMb(pTotal)}</span>
                    <span className="truncate">{[pSpeed, pEta].filter(Boolean).join(" · ")}</span>
                  </div>
                )}
                {updates.length > 1 && totalBytes > 0 && overallDone > 0 && (
                  <div className="flex items-center justify-between gap-2 pt-1.5 border-t border-[var(--border-subtle)]/70 font-mono tabular-nums text-[10px] text-[var(--text-muted)]">
                    <span>Genel toplam</span>
                    <span>{fmtMb(Math.min(overallDone, totalBytes)) || "0 MB"} / {fmtMb(totalBytes)}</span>
                  </div>
                )}
              </div>
            )}

            {/* Release notes */}
            {notes.length > 0 && !busy && (
              <div className="rounded-xl border border-[var(--border-subtle)]/70 bg-[var(--bg-canvas)]/45 px-3 py-2 space-y-1.5">
                <ul className="space-y-0.5 text-[11px] text-[var(--text-secondary)] leading-snug list-disc pl-3.5">
                  {notes.slice(0, 3).map((line, i) => (
                    <li key={i} className="[@media(max-height:640px)]:truncate">{line}</li>
                  ))}
                </ul>
                {isSafeHttpsUrl(updateInfo.release_url) && (
                  <a
                    href={updateInfo.release_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="inline-flex items-center gap-1 text-[10.5px] font-medium text-[var(--accent-text)] hover:underline"
                  >
                    Tüm notlar <ExternalLink className="w-2.5 h-2.5" />
                  </a>
                )}
              </div>
            )}

            {/* Symmetrical footer */}
            {busy ? (
              <Button size="xs" variant="primary" className="w-full justify-center !rounded-xl !py-1.5" disabled>
                <RefreshCw className="w-3 h-3 animate-spin" />
                {pTotal > 0 ? `%${pPct} · ${fmtMb(pDone) || "0 MB"}` : "Güncelleniyor…"}
              </Button>
            ) : (
              <div className="grid grid-cols-2 gap-2 pt-0.5">
                <Button size="xs" variant="ghost" className="w-full justify-center !rounded-xl !py-1.5 border border-[var(--border-subtle)]" onClick={onDismiss}>
                  Sonra
                </Button>
                <Button size="xs" variant="primary" className="w-full justify-center !rounded-xl !py-1.5" onClick={onUpdate}>
                  <CheckCircle2 className="w-3 h-3" />
                  Güncelle
                </Button>
              </div>
            )}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
