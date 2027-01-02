import { useRef, useCallback } from 'react';
import { api } from '../../api.js';

// Sekme durumunu motordan çeker; üst üste istek atmaz.
export function useBrowserTabsState({ setUrlInput, setTabs, recordHistory, setAgentAction, setBrowserErr }) {
  const pullInFlightRef = useRef(false);
  const pullAbortRef = useRef(null);
  const layoutTimerRef = useRef(null);

  const pullState = useCallback(async () => {
    if (document.hidden || pullInFlightRef.current) return;
    pullInFlightRef.current = true;
    pullAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    pullAbortRef.current = ctrl;
    try {
      const d = await api("/api/browser/native/state", ctrl ? { signal: ctrl.signal } : {});
      if (d.url && document.activeElement?.dataset?.browserUrl !== "1") {
        setUrlInput(d.url.includes("/browser-home") ? "" : d.url);
      }
      if (Array.isArray(d.tabs)) {
        setTabs(d.tabs);
        const act = d.tabs.find((x) => x.active);
        if (act?.url && !act.url.includes("/browser-home")) recordHistory(act.url, act.title);
      }
      setAgentAction(d.last_agent_action || null);
      setBrowserErr("");
    } catch (e) {
      if (e?.name !== "AbortError" && !ctrl?.signal?.aborted) {
        setBrowserErr(`Tarayıcı durumu alınamadı: ${e?.message || "bağlantı hatası"}`);
      }
    }
    finally {
      if (pullAbortRef.current === ctrl) pullAbortRef.current = null;
      pullInFlightRef.current = false;
    }
  }, [recordHistory]);
  return { pullState, layoutTimerRef, pullAbortRef, pullInFlightRef };
}
