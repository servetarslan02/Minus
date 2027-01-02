import { useEffect } from "react";
import { startPoller } from "./startPoller.js";

// Tek merkezi canlı yoklama: okuma/yazma ölçümü, arka plan işleri ve yeniden bağlanma.
export function useLivePoll(props) {
  const {
    setSlots, setLiveMetrics, setSessionCtxById, setRunningSessionIds, setCompletedUnreadIds, activeSessionRef,
    streamingRef, slotSampleRef, streaming, turnRef, wakeSlotsPollRef,
  } = props;

  useEffect(() => startPoller(props), [
    activeSessionRef, streamingRef, turnRef, slotSampleRef, setSlots, setLiveMetrics, setSessionCtxById,
    setRunningSessionIds, setCompletedUnreadIds,
  ]);

  useEffect(() => {
    if (streaming) wakeSlotsPollRef.current?.();
  }, [streaming]);
}
