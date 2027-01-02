import { AnimatePresence, motion } from 'framer-motion';
import { EASE_OUT_EXPO } from '../../common/MotionPrimitives.jsx';
import { Download, X } from 'lucide-react';
import { STATUS_DOT, KIND_LABELS, STATUS_LABELS } from '../sidebar/KaggleJobsWidget.jsx';

// Kaggle işlerinin açılan listesi.
export function KaggleJobList({ open, jobs, resumingKind, confirmKind, handleResume, clearing, setConfirmKind, handleDismiss }) {
  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.ul
          key="kaggle-jobs-list"
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
          className="sb-jobs-list"
        >
          {jobs.map((j) => {
            const busy = resumingKind === j.kind;
            const confirming = confirmKind === j.kind;
            return (
              <li key={j.kind} className="sb-job" title={j.kimlik}>
                <span className="sb-job-dot" style={{ background: STATUS_DOT[j.status] || STATUS_DOT.PENDING }} aria-hidden="true" />
                <span className="sb-job-text">
                  <span>{KIND_LABELS[j.kind] || j.kind}</span>
                  <small>{busy ? "İndiriliyor" : STATUS_LABELS[j.status] || j.status}</small>
                </span>
                {j.status !== "ERROR" && j.status !== "CANCELLED" && (
                  <button type="button" className="sb-act" onClick={() => handleResume(j.kind)} disabled={busy || clearing} title={j.status === "COMPLETE" ? "İndir" : "Hazırsa indir"}>
                    <Download className={`w-3.5 h-3.5 ${busy ? "animate-bounce" : ""}`} />
                  </button>
                )}
                <button
                  type="button"
                  data-danger
                  className={confirming ? "sb-job-confirm" : "sb-act"}
                  onClick={() => {
                    if (confirming) {
                      setConfirmKind(null);
                      handleDismiss(j.kind);
                    } else {
                      setConfirmKind(j.kind);
                    }
                  }}
                  onBlur={() => {
                    if (confirming) setConfirmKind(null);
                  }}
                  disabled={busy || clearing}
                  title={confirming ? "Kaldırmak için tekrar tıkla" : "Listeden kaldır"}
                >
                  {confirming ? "Kaldır" : <X className="w-3.5 h-3.5" />}
                </button>
              </li>
            );
          })}
        </motion.ul>
      )}
    </AnimatePresence>
  );
}
