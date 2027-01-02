import React from 'react';
import { RefreshCw, ChevronDown, ChevronRight, Trash2 } from 'lucide-react';
import { KaggleJobList } from '../kaggle/KaggleJobList.jsx';
import { useKaggleActions } from '../kaggle/useKaggleActions.js';
import { useKaggleJobs } from '../kaggle/useKaggleJobs.js';

export const STATUS_DOT = {
  COMPLETE: "var(--success-text)",
  RUNNING: "var(--accent-text)",
  QUEUED: "var(--warning-text)",
  ERROR: "var(--danger-text)",
  CANCELLED: "var(--danger-text)",
  PENDING: "var(--text-muted)",
};

export const STATUS_LABELS = { COMPLETE: "Hazır", RUNNING: "Çalışıyor", QUEUED: "Sırada", ERROR: "Hata verdi", CANCELLED: "İptal edildi", PENDING: "Bekliyor" };

export const FINISHED_STATUSES = new Set(["COMPLETE", "ERROR", "CANCELLED"]);
// Toplu temizleme yalnız başarısızları kaldırır; hazır ama inmemiş çıktı tek tek ve onayla kaldırılır.
const FAILED_STATUSES = new Set(["ERROR", "CANCELLED"]);

export const KIND_LABELS = {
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
  const {
    jobs, setResumingKind, fetchPending, setJobs, setClearing, open, setOpen, clearing, checking,
    resumingKind, confirmKind, setConfirmKind,
  } = useKaggleJobs();

  if (!jobs.length) return null;

  const readyCount = jobs.filter((j) => j.status === "COMPLETE").length;
  const failedKinds = jobs
    .filter((j) => FAILED_STATUSES.has(j.status))
    .map((j) => j.kind);

  const { handleDismiss, handleResume } = useKaggleActions({ setResumingKind, toast, fetchPending, setJobs, setClearing });

  const summary = readyCount > 0 ? `${readyCount} hazır` : `${jobs.length} iş`;

  return (
    <section className="sb-jobs" aria-label="Kaggle işleri">
      <div className="sb-jobs-head">
        <button
          type="button"
          aria-expanded={open}
          onClick={() => {
            const next = !open;
            setOpen(next);
            if (next) fetchPending(true);
          }}
        >
          {open ? <ChevronDown className="w-3.5 h-3.5 shrink-0" /> : <ChevronRight className="w-3.5 h-3.5 shrink-0" />}
          <span>Kaggle işleri</span>
          <span className={readyCount > 0 ? "sb-jobs-count sb-jobs-ready" : "sb-jobs-count"}>{summary}</span>
        </button>
        {open && failedKinds.length > 0 && (
          <button type="button" className="sb-act" data-danger onClick={() => handleDismiss(failedKinds)} disabled={clearing} title="Başarısız işleri temizle">
            <Trash2 className="w-3.5 h-3.5" />
          </button>
        )}
        {open && (
          <button type="button" className="sb-act" onClick={() => fetchPending(true)} disabled={checking} title="Durumu Kaggle'dan yenile">
            <RefreshCw className={`w-3.5 h-3.5 ${checking ? "animate-spin" : ""}`} />
          </button>
        )}
      </div>

      <KaggleJobList
        {...{
          open, jobs, resumingKind, confirmKind, handleResume, clearing, setConfirmKind, handleDismiss,
        }}
      />
    </section>
  );
}
