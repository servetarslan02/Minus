import { useCallback, useEffect } from 'react';
import { api } from '../../api.js';
import { useBrowserTabsState } from './useBrowserTabsState.js';

// Sekme durumunu çekme ve yerel tarayıcı görünümünü panele oturtma.
export function useBrowserViewport({
  setUrlInput, setTabs, recordHistory, setAgentAction, setBrowserErr, hostRef, open, obstructed,
  schedule, refreshTick,
}) {
  const { pullState, layoutTimerRef, pullAbortRef, pullInFlightRef } = useBrowserTabsState({ setUrlInput, setTabs, recordHistory, setAgentAction, setBrowserErr });

  const syncLayoutNow = useCallback(async (forceHide = false) => {
    const el = hostRef.current;
    if (forceHide || !open || obstructed || !el || document.hidden) {
      try {
        await api("/api/browser/native/layout", {
          method: "POST",
          body: JSON.stringify({ visible: false, x: 0, y: 0, width: 0, height: 0 }),
        });
      } catch {}
      return;
    }
    const rect = el.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const x = Math.round(rect.left * dpr);
    const y = Math.round(rect.top * dpr);
    const w = Math.round(rect.width * dpr);
    const h = Math.round(rect.height * dpr);
    if (w < 40 || h < 40) return;
    try {
      const d = await api("/api/browser/native/layout", {
        method: "POST",
        body: JSON.stringify({ visible: true, x, y, width: w, height: h }),
      });
      if (d.url && document.activeElement?.dataset?.browserUrl !== "1") {
        setUrlInput(d.url.includes("/browser-home") ? "" : d.url);
      }
      setBrowserErr("");
      schedule(() => pullState(), 120);
    } catch (e) {
      setBrowserErr(`Tarayıcı yerleşimi güncellenemedi: ${e?.message || "bağlantı hatası"}`);
    }
  }, [open, obstructed, pullState, schedule]);

  const syncLayout = useCallback((forceHide = false) => {
    if (forceHide) {
      clearTimeout(layoutTimerRef.current);
      layoutTimerRef.current = null;
      syncLayoutNow(true);
      return;
    }
    if (layoutTimerRef.current) return;
    layoutTimerRef.current = setTimeout(() => {
      layoutTimerRef.current = null;
      if (typeof requestAnimationFrame === "function") {
        requestAnimationFrame(() => syncLayoutNow(false));
      } else {
        syncLayoutNow(false);
      }
    }, 60);
  }, [syncLayoutNow]);

  useEffect(() => {
    if (!open) { syncLayout(true); return; }
    syncLayoutNow(false);
    const el = hostRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => syncLayout(false));
    ro.observe(el);
    const onResizeWin = () => syncLayout(false);
    const onVis = () => syncLayout(document.hidden);
    window.addEventListener("resize", onResizeWin);
    document.addEventListener("visibilitychange", onVis);
    return () => {
      clearTimeout(layoutTimerRef.current);
      layoutTimerRef.current = null;
      ro.disconnect();
      window.removeEventListener("resize", onResizeWin);
      document.removeEventListener("visibilitychange", onVis);
      syncLayout(true);
    };
  }, [open, obstructed, syncLayout, syncLayoutNow]);

  useEffect(() => {
    if (!open || obstructed) {
      pullAbortRef.current?.abort();
      pullAbortRef.current = null;
      pullInFlightRef.current = false;
      return;
    }
    pullState();
    const id = setInterval(pullState, 2500);
    return () => {
      clearInterval(id);
      pullAbortRef.current?.abort();
      pullAbortRef.current = null;
      pullInFlightRef.current = false;
    };
  }, [open, obstructed, refreshTick, pullState]);
  return { syncLayout, syncLayoutNow, pullState };
}
