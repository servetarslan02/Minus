import { useEffect, useCallback } from 'react';
import { writeStored } from '../../utils/app/storage.js';
import { useBrowserViewport } from './useBrowserViewport.js';
import { useDrawerResize } from './useDrawerResize.js';
import { api } from '../../api.js';

// Geçmiş, görünüm eşitleme, genişlik ve sayfa eylemleri.
export function useBrowserActions({
  activeTabRef, activeTabId, tabs, setHistoryList, setUrlInput, setTabs, setAgentAction, setBrowserErr,
  hostRef, open, obstructed, schedule, refreshTick, draggingRef, setResizing, onResize, setExpanded,
  urlInput, setUrlFocused, engine,
}) {
  useEffect(() => {
    if (activeTabRef.current) {
      activeTabRef.current.scrollIntoView({ behavior: "smooth", inline: "nearest", block: "nearest" });
    }
  }, [activeTabId, tabs.length]);

  const recordHistory = useCallback((u, title) => {
    if (!u || u.includes("/browser-home")) return;
    setHistoryList((prev) => {
      const next = [{ url: u, title: title || u }, ...prev.filter((x) => x.url !== u)].slice(0, 30);
      writeStored("minus-browser-history", JSON.stringify(next));
      return next;
    });
  }, []);

  const { syncLayout, syncLayoutNow, pullState } = useBrowserViewport({
    setUrlInput, setTabs, recordHistory, setAgentAction, setBrowserErr, hostRef, open, obstructed,
    schedule, refreshTick,
  });

  const { startResize, onResizeMove, endResize } = useDrawerResize({ draggingRef, setResizing, syncLayout, onResize, setExpanded, schedule, syncLayoutNow });

  const sendAction = useCallback(async (payload) => {
    try {
      const d = await api("/api/browser/native/action", {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (d?.ok === false) {
        setBrowserErr(d?.error || "Tarayıcı işlemi başarısız oldu.");
        return;
      }
      if (d.url && document.activeElement?.dataset?.browserUrl !== "1") {
        setUrlInput(d.url.includes("/browser-home") ? "" : d.url);
      }
      if (Array.isArray(d.tabs) && d.tabs.length > 0) setTabs(d.tabs);
      setBrowserErr("");
      schedule(() => pullState(), 140);
      schedule(() => pullState(), 450);
    } catch (e) {
      setBrowserErr(`Tarayıcı işlemi başarısız: ${e?.message || "bağlantı hatası"}`);
    }
  }, [pullState, schedule]);

  const handleNavigate = (e, overrideUrl) => {
    if (e) e.preventDefault();
    const raw = (overrideUrl !== undefined ? overrideUrl : urlInput).trim();
    if (!raw) return;
    setUrlFocused(false);
    sendAction({ action: "navigate", url: raw, engine });
  };
  return { sendAction, startResize, onResizeMove, endResize, handleNavigate };
}
