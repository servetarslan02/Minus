import { useEffect } from 'react';

// Genişletme, yakınlaştırma ve klavye kısayolları.
export function useBrowserShortcuts({
  onResize, expanded, savedWidthRef, width, setExpanded, zoomPct, setZoomPct, sendAction, open,
  obstructed, closedTabsRef, activeTabId, activeTab, urlInputRef, setFindOpen, schedule, findInputRef,
}) {
  const toggleExpand = () => {
    if (!onResize) return;
    if (!expanded) {
      savedWidthRef.current = width;
      onResize(Math.min(1100, Math.round(window.innerWidth * 0.68)));
      setExpanded(true);
    } else {
      onResize(savedWidthRef.current || 580);
      setExpanded(false);
    }
  };

  const adjustZoom = (delta) => {
    const next = Math.max(60, Math.min(180, zoomPct + delta));
    setZoomPct(next);
    sendAction({ action: "zoom", percent: next });
  };

  useEffect(() => {
    if (!open || obstructed) return;
    const onKey = (e) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      const k = String(e.key || "").toLowerCase();
      if (k === "t" && e.shiftKey) {
        e.preventDefault();
        const prevUrl = closedTabsRef.current.pop();
        if (prevUrl) sendAction({ action: "new_tab", url: prevUrl });
      } else if (k === "t") { e.preventDefault(); sendAction({ action: "new_tab" }); }
      else if (k === "w" && activeTabId) {
        e.preventDefault();
        if (activeTab?.url && !activeTab.url.includes("/browser-home")) closedTabsRef.current.push(activeTab.url);
        sendAction({ action: "close_tab", id: activeTabId });
      }
      else if (k === "l") { e.preventDefault(); urlInputRef.current?.focus(); urlInputRef.current?.select(); }
      else if (k === "f") {
        e.preventDefault();
        setFindOpen(true);
        schedule(() => findInputRef.current?.focus(), 40);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, obstructed, activeTabId, activeTab, sendAction, schedule]);
  return { toggleExpand, adjustZoom };
}
