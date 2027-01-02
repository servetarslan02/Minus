// Tek merkezi /api/slots yoklayıcısı (akışta 250ms, arka plan işi/sohbeti varken 500ms, boştayken 5sn).
import { api } from "../../api.js";
import { sameSlots } from "./sameSlots.js";
import { trackStreams } from "./trackStreams.js";
import { trackContext } from "./trackContext.js";
import { applyStrataMetrics } from "./strataMetrics.js";
import { applyEstimatedMetrics } from "./estimateMetrics.js";

function applySlots(deps, d) {
  deps.setSlots((prev) => (sameSlots(prev, d) ? prev : d));
  if (d.strata_last?.id !== undefined && d.strata_last?.id !== null) deps.turnRef.current.lastStrataId = d.strata_last.id;
  trackStreams(deps, d);
  trackContext(deps, d);
  if (!deps.streamingRef.current) return;
  const t = deps.turnRef.current;
  if (d.strata_turn?.source === "strata-metrics") applyStrataMetrics(t, d, deps.setLiveMetrics);
  else applyEstimatedMetrics(t, d, deps.slotSampleRef, deps.setLiveMetrics);
}

/** Yoklamayı başlatır; durduran işlevi döndürür. */
export function startPoller(deps) {
  const { streamingRef, bgRunningRef, activeStreamsCountRef, slotsInFlightRef, slotsAbortRef, wakeSlotsPollRef } = deps;
  let alive = true;
  let timer = null;
  const schedule = () => {
    if (!alive) return;
    if (timer) clearTimeout(timer);
    const delay = streamingRef.current ? 250 : (bgRunningRef.current > 0 || activeStreamsCountRef.current > 0) ? 500 : 5000;
    timer = setTimeout(poll, delay);
  };
  const poll = async () => {
    if (!alive) return;
    if ((document.hidden && !streamingRef.current) || slotsInFlightRef.current) {
      schedule();
      return;
    }
    slotsInFlightRef.current = true;
    slotsAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    slotsAbortRef.current = ctrl;
    try {
      const d = await api("/api/slots", ctrl ? { signal: ctrl.signal } : {});
      if (alive) applySlots(deps, d);
    } catch {
      /* yoksay */
    } finally {
      if (slotsAbortRef.current === ctrl) slotsAbortRef.current = null;
      slotsInFlightRef.current = false;
      schedule();
    }
  };
  wakeSlotsPollRef.current = () => {
    if (timer) clearTimeout(timer);
    poll();
  };
  poll();
  return () => {
    alive = false;
    wakeSlotsPollRef.current = null;
    if (timer) clearTimeout(timer);
    slotsAbortRef.current?.abort();
    slotsAbortRef.current = null;
    slotsInFlightRef.current = false;
  };
}
