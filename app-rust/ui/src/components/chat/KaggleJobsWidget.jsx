import React, { useEffect, useState } from "react";
import { Cpu, RefreshCw, Download, ChevronDown, ChevronUp } from "lucide-react";
import { api } from "../../api.js";

const STATUS_STYLE = {
  COMPLETE: "bg-[var(--success-soft)] text-[var(--success-text)] border-[var(--success-border)]",
  RUNNING: "bg-[var(--accent-soft)] text-[var(--accent-text)] border-[var(--accent-border)]",
  QUEUED: "bg-[var(--warning-soft)] text-[var(--warning-text)] border-[var(--warning-border)]",
  ERROR: "bg-[var(--danger-soft)] text-[var(--danger-text)] border-[var(--danger-border)]",
  PENDING: "bg-[var(--bg-hover)] text-[var(--text-muted)] border-[var(--border)]",
};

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

  const fetchPending = async (live = false) => {
    if (live) setChecking(true);
    try {
      const d = await api(`/api/kaggle/pending${live ? "?live=1" : ""}`);
      if (d?.ok && Array.isArray(d.jobs)) {
        setJobs(d.jobs);
      }
    } catch {
      /* sessiz */
    } finally {
      if (live) setChecking(false);
    }
  };

  useEffect(() => {
    fetchPending(false);
    const id = setInterval(() => fetchPending(false), 45000);
    return () => clearInterval(id);
  }, []);

  if (!jobs.length) return null;

  const readyCount = jobs.filter((j) => j.status === "COMPLETE").length;

  const handleResume = async (kind) => {
    setResumingKind(kind);
    try {
      const res = await api("/api/kaggle/resume", {
        method: "POST",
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

  return (
    <div className="border-t border-[var(--border)] px-2.5 py-2 shrink-0">
      <div className="rounded-xl bg-[var(--bg-canvas)]/60 border border-[var(--border-subtle)] overflow-hidden">
        <div className="flex items-center justify-between gap-1.5 px-2.5 py-1.5">
          <button
            type="button"
            onClick={() => {
              const next = !open;
              setOpen(next);
              if (next) fetchPending(true);
            }}
            className="flex items-center gap-1.5 min-w-0 flex-1 text-left cursor-pointer"
          >
            <Cpu className={`w-3.5 h-3.5 shrink-0 ${readyCount > 0 ? "text-[var(--success-text)]" : "text-[var(--accent-text)]"}`} />
            <span className="text-[11.5px] font-medium text-[var(--text-primary)] truncate">
              Kaggle GPU · {jobs.length} iş
            </span>
            {readyCount > 0 && (
              <span className="text-[9.5px] font-semibold px-1.5 py-0.5 rounded-full bg-[var(--success-soft)] text-[var(--success-text)]">
                {readyCount} hazır
              </span>
            )}
          </button>
          <div className="flex items-center gap-0.5 shrink-0">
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

        {open && (
          <div className="px-2 pb-2 pt-1 space-y-1 border-t border-[var(--border-subtle)]">
            {jobs.map((j) => {
              const stClass = STATUS_STYLE[j.status] || STATUS_STYLE.PENDING;
              const busy = resumingKind === j.kind;
              return (
                <div
                  key={j.kind}
                  className="flex items-center justify-between gap-1.5 px-2 py-1 rounded-lg bg-[var(--bg-surface)]/70 border border-[var(--border-subtle)] text-[11px]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="font-medium text-[var(--text-primary)] truncate">
                      {KIND_LABELS[j.kind] || j.kind}
                    </div>
                    <div className="text-[9.5px] text-[var(--text-muted)] truncate">
                      {j.kimlik}
                    </div>
                  </div>
                  <span className={`text-[9px] font-mono px-1.5 py-0.5 rounded border shrink-0 ${stClass}`}>
                    {j.status}
                  </span>
                  <button
                    type="button"
                    onClick={() => handleResume(j.kind)}
                    disabled={busy}
                    className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--accent-text)] hover:bg-[var(--bg-hover)] transition cursor-pointer shrink-0"
                    title="Durumu kontrol et ve hazırsa indir"
                  >
                    <Download className={`w-3 h-3 ${busy ? "animate-bounce" : ""}`} />
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
