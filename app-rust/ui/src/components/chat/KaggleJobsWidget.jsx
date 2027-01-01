import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Cpu, RefreshCw, Download, ChevronDown, ChevronUp, X, Trash2 } from "lucide-react";
import { api } from "../../api.js";
import { EASE_OUT_EXPO } from "../MotionPrimitives.jsx";

const STATUS_STYLE = {
  COMPLETE: "bg-[var(--success-soft)] text-[var(--success-text)] border-[var(--success-border)]",
  RUNNING: "bg-[var(--accent-soft)] text-[var(--accent-text)] border-[var(--accent-border)]",
  QUEUED: "bg-[var(--warning-soft)] text-[var(--warning-text)] border-[var(--warning-border)]",
  ERROR: "bg-[var(--danger-soft)] text-[var(--danger-text)] border-[var(--danger-border)]",
  CANCELLED: "bg-[var(--danger-soft)] text-[var(--danger-text)] border-[var(--danger-border)]",
  PENDING: "bg-[var(--bg-hover)] text-[var(--text-muted)] border-[var(--border)]",
};

const STATUS_LABELS = { COMPLETE: "Hazır", RUNNING: "Çalışıyor", QUEUED: "Sırada", ERROR: "Hata verdi", CANCELLED: "İptal edildi", PENDING: "Bekliyor" };

const FINISHED_STATUSES = new Set(["COMPLETE", "ERROR", "CANCELLED"]);

const KIND_LABELS = {
  gorsel: "Görsel",
  muzik: "Müzik",
  model3d: "3B Model",
  iskelet: "İskelet",
  hareket: "Hareket",
  video: "Video",
  ses: "Ses Efekti",
  seslendirme: "Seslendirme",
};

export default function KaggleJobsWidget({ toast }) {
  const [jobs, setJobs] = useState([]);
  const [open, setOpen] = useState(false);
  const [checking, setChecking] = useState(false);
  const [resumingKind, setResumingKind] = useState(null);
  const [clearing, setClearing] = useState(false);
  const [confirmKind, setConfirmKind] = useState(null);
  const fetchAbortRef = useRef(null);
  const mountedRef = useRef(true);

  const fetchPending = async (live = false) => {
    if (live) setChecking(true);
    fetchAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    fetchAbortRef.current = ctrl;
    try {
      const d = await api(
        `/api/kaggle/pending${live ? "?live=1" : ""}`,
        ctrl ? { signal: ctrl.signal } : {}
      );
      if (mountedRef.current && d?.ok && Array.isArray(d.jobs)) {
        setJobs(d.jobs);
      }
    } catch {
      /* sessiz */
    } finally {
      if (fetchAbortRef.current === ctrl) fetchAbortRef.current = null;
      if (live && mountedRef.current) setChecking(false);
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    fetchPending(false);
    const id = setInterval(() => {
      if (typeof document !== "undefined" && document.hidden) return;
      fetchPending(false);
    }, 20000);
    return () => {
      mountedRef.current = false;
      clearInterval(id);
      fetchAbortRef.current?.abort();
    };
  }, []);

  if (!jobs.length) return null;

  const readyCount = jobs.filter((j) => j.status === "COMPLETE").length;
  const finishedKinds = jobs
    .filter((j) => FINISHED_STATUSES.has(j.status))
    .map((j) => j.kind);

  const handleResume = async (kind) => {
    setResumingKind(kind);
    try {
      const res = await api("/api/kaggle/resume", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({ kind }),
      });
      if (res?.ok) {
        toast?.(`Kaggle ${KIND_LABELS[kind] || kind} çıktısı indirildi.`);
        await fetchPending(false);
      } else {
        toast?.(res?.error || "İş henüz hazır değil.", "err");
        if (res?.status) {
          setJobs((prev) =>
            prev.map((j) => (j.kind === kind ? { ...j, status: res.status } : j))
          );
        }
      }
    } catch (e) {
      toast?.(`İndirme hatası: ${e.message}`, "err");
    } finally {
      setResumingKind(null);
    }
  };

  const handleDismiss = async (kinds) => {
    const list = Array.isArray(kinds) ? kinds : [kinds];
    if (!list.length) return;
    setClearing(true);
    try {
      const res = await api("/api/kaggle/dismiss", {
        method: "POST",
        body: JSON.stringify({ kinds: list }),
      });
      if (res?.ok) {
        setJobs((prev) => prev.filter((j) => !list.includes(j.kind)));
        toast?.(
          list.length > 1
            ? `${list.length} biten Kaggle işi temizlendi.`
            : `${KIND_LABELS[list[0]] || list[0]} listeden kaldırıldı.`
        );
      }
    } catch (e) {
      toast?.(`Temizleme hatası: ${e.message}`, "err");
    } finally {
      setClearing(false);
    }
  };

  return (
    <div className="border-t border-[var(--border)] px-2.5 py-2 shrink-0">
      <div className="rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] overflow-hidden">
        <div className="flex items-center justify-between gap-1.5 px-2 py-1.5">
          <button
            type="button"
            onClick={() => {
              const next = !open;
              setOpen(next);
              if (next) fetchPending(true);
            }}
            className="flex items-center gap-1.5 min-w-0 flex-1 text-left px-1.5 py-1 rounded-lg hover:bg-[var(--bg-hover)] transition-colors cursor-pointer"
          >
            <Cpu className={`w-3.5 h-3.5 shrink-0 ${readyCount > 0 ? "text-[var(--success-text)]" : "text-[var(--accent-text)]"}`} />
            <span className="text-[11.5px] font-medium text-[var(--text-primary)] truncate">
              {readyCount > 0 ? "Kaggle işleri" : `Kaggle işleri · ${jobs.length}`}
            </span>
            {readyCount > 0 && (
              <span className="shrink-0 whitespace-nowrap leading-none text-[11px] font-medium px-1.5 py-1 rounded-full bg-[var(--success-soft)] text-[var(--success-text)]">
                {jobs.length > readyCount ? `${readyCount}/${jobs.length} hazır` : `${readyCount} hazır`}
              </span>
            )}
          </button>
          <div className="flex items-center gap-0.5 shrink-0">
            {finishedKinds.length > 0 && (
              <button
                type="button"
                onClick={() => handleDismiss(finishedKinds)}
                disabled={clearing}
                className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
                title="Biten işleri temizle"
              >
                <Trash2 className="w-3 h-3" />
              </button>
            )}
            <button
              type="button"
              onClick={() => fetchPending(true)}
              disabled={checking}
              className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
              title="Canlı Kaggle durumunu kontrol et"
            >
              <RefreshCw className={`w-3 h-3 ${checking ? "animate-spin text-[var(--accent-text)]" : ""}`} />
            </button>
            <button
              type="button"
              onClick={() => {
                const next = !open;
                setOpen(next);
                if (next) fetchPending(true);
              }}
              className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
              title={open ? "Gizle" : "Detayları göster"}
            >
              {open ? <ChevronUp className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
            </button>
          </div>
        </div>

        <AnimatePresence initial={false}>
          {open && (
            <motion.div
              key="kaggle-jobs-list"
              initial={{ height: 0, opacity: 0 }}
              animate={{ height: "auto", opacity: 1 }}
              exit={{ height: 0, opacity: 0 }}
              transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
              className="overflow-hidden"
            >
              <div className="px-2 pb-2 pt-1.5 space-y-1 max-h-48 overflow-y-auto border-t border-[var(--border-subtle)]">
            {jobs.map((j) => {
              const stClass = STATUS_STYLE[j.status] || STATUS_STYLE.PENDING;
              const busy = resumingKind === j.kind;
              return (
                <div
                  key={j.kind}
                  className="flex items-center justify-between gap-1 px-2 py-1 rounded-lg bg-[var(--bg-surface)]/70 border border-[var(--border-subtle)] hover:border-[var(--border)] hover:bg-[var(--bg-elevated)]/80 transition-colors text-[11px]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="font-medium text-[var(--text-primary)] truncate">
                      {KIND_LABELS[j.kind] || j.kind}
                    </div>
                    <div className="text-[11px] text-[var(--text-muted)] truncate">
                      {j.kimlik}
                    </div>
                  </div>
                  <span className={`text-[11px] font-mono px-1.5 py-0.5 rounded border shrink-0 ${stClass}`}>
                    {busy ? "İndiriliyor" : STATUS_LABELS[j.status] || j.status}
                  </span>
                  {j.status !== "ERROR" && j.status !== "CANCELLED" && <button
                    type="button"
                    onClick={() => handleResume(j.kind)}
                    disabled={busy || clearing}
                    className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--accent-text)] hover:bg-[var(--bg-hover)] transition cursor-pointer shrink-0"
                    title={j.status === "COMPLETE" ? "İndir" : "Hazırsa indir"}
                  >
                    <Download className={`w-3 h-3 ${busy ? "animate-bounce" : ""}`} />
                  </button>}
                  <button
                    type="button"
                    onClick={() => {
                      if (confirmKind === j.kind) {
                        setConfirmKind(null);
                        handleDismiss(j.kind);
                      } else {
                        setConfirmKind(j.kind);
                      }
                    }}
                    onBlur={() => {
                      if (confirmKind === j.kind) setConfirmKind(null);
                    }}
                    disabled={busy || clearing}
                    className={`p-1 rounded-md transition cursor-pointer shrink-0 ${
                      confirmKind === j.kind
                        ? "bg-[var(--danger-soft)] text-[var(--danger-text)] px-1.5 text-[11px] font-semibold"
                        : "text-[var(--text-muted)] hover:text-[var(--danger-text)] hover:bg-[var(--bg-hover)]"
                    }`}
                    title={confirmKind === j.kind ? "Kaldırmak için tekrar tıkla" : "Listeden kaldır"}
                  >
                    {confirmKind === j.kind ? "Kaldır" : <X className="w-3 h-3" />}
                  </button>
                </div>
              );
            })}
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}
