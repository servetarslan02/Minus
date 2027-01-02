// Arka planda biten yanıtlar ve açık sohbete yeniden bağlanma.
const DONE = "Arka plandaki sohbet yanıtı hazır.";

function announceFinished(deps, finished) {
  deps.setCompletedUnreadIds?.((prev) => [...prev, ...finished.filter((id) => !prev.includes(id))]);
  deps.notify(DONE);
  if (typeof window !== "undefined" && "Notification" in window && Notification.permission === "granted" && document.hidden) {
    try { new Notification("Minus", { body: DONE }); } catch {}
  }
}

function trackRunning(deps, activeSids, sidNow) {
  const prevSids = deps.prevActiveSidsRef.current;
  if (prevSids.join(",") === activeSids.join(",")) return;
  deps.setRunningSessionIds?.(activeSids);
  const finished = prevSids.filter((id) => !activeSids.includes(id) && id !== sidNow);
  if (finished.length > 0) announceFinished(deps, finished);
  // Durdurulan sohbet kapanırken okunan liste onu hâlâ çalışıyor gösterir; bitince yenilenir.
  if (prevSids.some((id) => !activeSids.includes(id))) deps.loadSessionsNow();
  deps.prevActiveSidsRef.current = activeSids;
}

export function trackStreams(deps, d) {
  const sidNow = deps.activeSessionRef?.current;
  deps.bgRunningRef.current = Number(d.bg_jobs_running || 0);
  const recallSeq = Number(d.bg_recall_seq || 0);
  const prevRecallSeq = deps.lastRecallSeqRef.current;
  deps.lastRecallSeqRef.current = recallSeq;
  const activeSids = Array.isArray(d.active_stream_sessions) ? d.active_stream_sessions : [];
  deps.activeStreamsCountRef.current = activeSids.length;
  trackRunning(deps, activeSids, sidNow);
  const { streamingRef, reattachInFlightRef } = deps;
  const recalled = prevRecallSeq !== null && recallSeq > prevRecallSeq;
  if (streamingRef.current || reattachInFlightRef.current || !sidNow || !(activeSids.includes(sidNow) || recalled)) return;
  reattachInFlightRef.current = true;
  Promise.resolve(deps.openSessionNow(sidNow)).finally(() => {
    setTimeout(() => {
      reattachInFlightRef.current = false;
    }, 600);
  });
}
