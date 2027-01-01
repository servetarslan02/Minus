import React, { useEffect, useRef, useState } from "react";
import { ChevronRight, Download, RefreshCw, Trash2, X } from "lucide-react";
import { api } from "../../api.js";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { Button, Mark } from "../ui.jsx";

const STATUS = {
  COMPLETE: ["on", "Hazır"],
  RUNNING: ["info", "Çalışıyor"],
  QUEUED: ["wait", "Sırada"],
  ERROR: ["bad", "Hata verdi"],
  CANCELLED: ["bad", "İptal edildi"],
  PENDING: ["off", "Bekliyor"],
};

const FINISHED_STATUSES = new Set(["COMPLETE", "ERROR", "CANCELLED"]);

const KIND_LABELS = {
  gorsel: "Görsel",
  muzik: "Müzik",
  model3d: "3B model",
  iskelet: "İskelet",
  hareket: "Hareket",
  video: "Video",
  ses: "Ses efekti",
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

  const toggle = () => {
    setOpen(!open);
    if (!open) fetchPending(true);
  };
  return (
    <section aria-label="Kaggle işleri" className="sb-jobs">
      <div className="sb-jobs-head">
        <button type="button" aria-expanded={open} onClick={toggle}>
          <ChevronRight className={`w-3.5 h-3.5 shrink-0 transition-transform ${open ? "rotate-90" : ""}`} aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate">Kaggle işleri</span>
          <small>{readyCount > 0 ? `${readyCount} hazır` : `${jobs.length} iş`}</small>
        </button>
        <PanelMenu
          label="Kaggle işleri: seçenekler"
          side="top"
          items={[
            { id: "check", label: checking ? "Bakılıyor" : "Durumlarına bak", icon: RefreshCw, disabled: checking, onSelect: () => fetchPending(true) },
            { id: "clear", label: "Bitenleri listeden kaldır", icon: Trash2, disabled: clearing || !finishedKinds.length, onSelect: () => handleDismiss(finishedKinds) },
          ]}
        />
      </div>
      {open && (
        <ul>
          {jobs.map((j) => {
            const [mark, label] = STATUS[j.status] || STATUS.PENDING;
            const name = KIND_LABELS[j.kind] || j.kind;
            const busy = resumingKind === j.kind;
            return (
              <li key={j.kind} title={j.kimlik}>
                <Mark state={mark} busy={j.status === "RUNNING" || busy} />
                <span className="pop-text">
                  {name}
                  <small>{busy ? "İndiriliyor" : label}</small>
                </span>
                {j.status !== "ERROR" && j.status !== "CANCELLED" && <PanelButton icon={Download} label={j.status === "COMPLETE" ? `${name}: indir` : `${name}: hazırsa indir`} iconClassName="!w-3.5 !h-3.5" disabled={busy || clearing} onClick={() => handleResume(j.kind)} />}
                {confirmKind === j.kind ? (
                  <Button size="xs" variant="danger" autoFocus onBlur={() => setConfirmKind(null)} disabled={clearing} onClick={() => { setConfirmKind(null); handleDismiss(j.kind); }}>Kaldır</Button>
                ) : (
                  <PanelButton icon={X} label={`${name}: listeden kaldır`} iconClassName="!w-3.5 !h-3.5" disabled={busy || clearing} onClick={() => setConfirmKind(j.kind)} />
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
