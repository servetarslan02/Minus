import { useState, useRef, useEffect } from 'react';
import { api } from '../../../api.js';
import { FINISHED_STATUSES } from '../sidebar/KaggleJobsWidget.jsx';

// Bekleyen işler ve düzenli durum sorgusu.
export function useKaggleJobs() {
  const [jobs, setJobs] = useState([]);
  const [open, setOpen] = useState(false);
  const [checking, setChecking] = useState(false);
  const [resumingKind, setResumingKind] = useState(null);
  const [clearing, setClearing] = useState(false);
  const [confirmKind, setConfirmKind] = useState(null);
  const fetchAbortRef = useRef(null);
  const mountedRef = useRef(true);
  const unfinishedRef = useRef(false);
  unfinishedRef.current = jobs.some((j) => !FINISHED_STATUSES.has(j.status));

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
    let tick = 0;
    const id = setInterval(() => {
      if (typeof document !== "undefined" && document.hidden) return;
      // Süren iş varsa dakikada bir Kaggle'a sorulur; kutu kapalıyken de durum güncel kalır.
      tick += 1;
      fetchPending(unfinishedRef.current && tick % 3 === 0);
    }, 20000);
    return () => {
      mountedRef.current = false;
      clearInterval(id);
      fetchAbortRef.current?.abort();
    };
  }, []);
  return {
    jobs, setResumingKind, fetchPending, setJobs, setClearing, open, setOpen, clearing, checking,
    resumingKind, confirmKind, setConfirmKind,
  };
}
