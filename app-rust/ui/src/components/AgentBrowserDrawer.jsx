import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowLeft, ArrowRight, BookOpen, Bug, Check, Copy, Database, Globe, Home, Loader2, Maximize2, MessageSquarePlus, Minimize2, MoreHorizontal, Plus,
  RotateCw, Search, Star, X, ZoomIn, ZoomOut,
} from "lucide-react";
import { copyText } from "../utils/clipboard.js";
import { api, apiOk } from "../api.js";
import { foldTr } from "../utils/chatHelpers.js";
import { PanelButton } from "./SidePanel.jsx";

const ENGINES = [
  { id: "ddg", title: "DuckDuckGo" },
  { id: "google", title: "Google" },
  { id: "github", title: "GitHub" },
  { id: "youtube", title: "YouTube" },
];

function isPrivateOrLocalHost(host) {
  const h = String(host || "").toLowerCase().replace(/^\[|\]$/g, "");
  if (!h || !h.includes(".")) return true;
  if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h.endsWith(".internal") || h.endsWith(".lan")) {
    return true;
  }
  if (h === "::1" || h.startsWith("fe80:") || h.startsWith("fc") || h.startsWith("fd")) return true;
  const ipv4 = h.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ipv4) {
    const [, a, b] = ipv4.map(Number);
    if (a === 10 || a === 127 || a === 0) return true;
    if (a === 192 && b === 168) return true;
    if (a === 169 && b === 254) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
  }
  return false;
}

/** Sitenin kendi simgesi; gezilen adresler simge için üçüncü bir hizmete gönderilmez. */
function getFaviconUrl(url) {
  try {
    const u = new URL(url);
    return /^https?:$/.test(u.protocol) && !isPrivateOrLocalHost(u.hostname) ? `${u.origin}/favicon.ico` : "";
  } catch {
    return "";
  }
}

function TabIcon({ tab }) {
  const src = getFaviconUrl(tab.url);
  const [failed, setFailed] = useState("");
  if (tab.loading) return <Loader2 className="w-3.5 h-3.5 shrink-0 animate-spin text-[var(--live)]" />;
  if (src && failed !== src) return <img src={src} alt="" referrerPolicy="no-referrer" className="w-3.5 h-3.5 rounded-sm shrink-0" onError={() => setFailed(src)} />;
  return <Globe className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />;
}

export default function AgentBrowserDrawer({
  open,
  obstructed = false,
  width = 580,
  onResize,
  refreshTick = 0,
  onSendPageToChat,
  onClose,
}) {
  const [urlInput, setUrlInput] = useState(() =>
    typeof window !== "undefined" ? `${window.location.origin}/browser-home` : "/browser-home"
  );
  const [tabs, setTabs] = useState([]);
  const [extracting, setExtracting] = useState(false);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [findOpen, setFindOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const [enginePickerOpen, setEnginePickerOpen] = useState(false);
  const [resizing, setResizing] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const [zoomPct, setZoomPct] = useState(100);
  const [expanded, setExpanded] = useState(false);
  const [urlFocused, setUrlFocused] = useState(false);
  const [agentAction, setAgentAction] = useState(null);
  const [savingRag, setSavingRag] = useState(false);
  const [ragSavedMsg, setRagSavedMsg] = useState("");
  const [browserErr, setBrowserErr] = useState("");
  const closedTabsRef = useRef([]);
  const [engine, setEngine] = useState(() => {
    try { return localStorage.getItem("minus-search-engine") || "ddg"; } catch { return "ddg"; }
  });
  const [bookmarks, setBookmarks] = useState(() => {
    try {
      const parsed = JSON.parse(localStorage.getItem("minus-browser-bookmarks") || "[]");
      return Array.isArray(parsed) ? parsed : [];
    } catch { return []; }
  });
  const [historyList, setHistoryList] = useState(() => {
    try {
      const parsed = JSON.parse(localStorage.getItem("minus-browser-history") || "[]");
      return Array.isArray(parsed) ? parsed : [];
    } catch { return []; }
  });

  const hostRef = useRef(null);
  const activeTabRef = useRef(null);
  const urlInputRef = useRef(null);
  const findInputRef = useRef(null);
  const savedWidthRef = useRef(width);
  const draggingRef = useRef(false);
  const timersRef = useRef(new Set());
  const schedule = useCallback((fn, ms) => {
    const id = setTimeout(() => {
      timersRef.current.delete(id);
      fn();
    }, ms);
    timersRef.current.add(id);
    return id;
  }, []);
  useEffect(() => () => {
    timersRef.current.forEach((id) => clearTimeout(id));
    timersRef.current.clear();
  }, []);

  const activeTab = tabs.find((t) => t.active) || null;
  const activeTabId = activeTab?.id;
  const currentUrl = activeTab?.url || urlInput;
  const isBookmarked = bookmarks.some((b) => b.url === currentUrl);

  useEffect(() => {
    if (activeTabRef.current) {
      activeTabRef.current.scrollIntoView({ behavior: "smooth", inline: "nearest", block: "nearest" });
    }
  }, [activeTabId, tabs.length]);

  const recordHistory = useCallback((u, title) => {
    if (!u || u.includes("/browser-home")) return;
    setHistoryList((prev) => {
      const next = [{ url: u, title: title || u }, ...prev.filter((x) => x.url !== u)].slice(0, 30);
      try { localStorage.setItem("minus-browser-history", JSON.stringify(next)); } catch {}
      return next;
    });
  }, []);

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

  const startResize = (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    draggingRef.current = true;
    setResizing(true);
    try { e.currentTarget.setPointerCapture?.(e.pointerId); } catch {}
    // Sürükleme sırasında Win32 WebView2 fare olaylarını çalmasın diye geçici gizle
    syncLayout(true);
  };

  const onResizeMove = (e) => {
    if (!draggingRef.current) return;
    if (e.buttons === 0) {
      endResize(e);
      return;
    }
    const minW = 360;
    const maxW = Math.max(minW, Math.round(window.innerWidth * 0.78));
    const next = Math.max(minW, Math.min(maxW, Math.round(window.innerWidth - e.clientX)));
    onResize?.(next);
    setExpanded(next >= Math.round(window.innerWidth * 0.62));
  };

  const endResize = (e) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    setResizing(false);
    try { e?.currentTarget?.releasePointerCapture?.(e.pointerId); } catch {}
    schedule(() => syncLayoutNow(false), 30);
  };

  useEffect(() => {
    const onGlobalUp = () => {
      if (draggingRef.current) {
        draggingRef.current = false;
        setResizing(false);
        schedule(() => syncLayoutNow(false), 30);
      }
    };
    window.addEventListener("pointerup", onGlobalUp);
    window.addEventListener("pointercancel", onGlobalUp);
    window.addEventListener("blur", onGlobalUp);
    return () => {
      window.removeEventListener("pointerup", onGlobalUp);
      window.removeEventListener("pointercancel", onGlobalUp);
      window.removeEventListener("blur", onGlobalUp);
    };
  }, [syncLayoutNow, schedule]);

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

  const handleExtractToChat = async () => {
    if (extracting || !onSendPageToChat) return;
    setExtracting(true);
    try {
      const d = await apiOk("/api/browser/native/extract", { method: "POST" });
      const preferred = d.selection ? `[Seçili Metin]\n${d.selection}` : d.text;
      setBrowserErr("");
      onSendPageToChat({ ...d, text: preferred });
    } catch (e) {
      setBrowserErr(`Sayfa içeriği alınamadı: ${e?.message || "bağlantı hatası"}`);
    } finally { setExtracting(false); }
  };

  const handleSendErrorsToChat = async () => {
    if (extracting || !onSendPageToChat) return;
    setExtracting(true);
    setMoreOpen(false);
    try {
      const d = await apiOk("/api/browser/native/extract", { method: "POST" });
      const cErrs = Array.isArray(d.console_errors) ? d.console_errors : [];
      const nErrs = Array.isArray(d.net_errors) ? d.net_errors : [];
      const lines = [];
      if (cErrs.length > 0) {
        lines.push("Konsol Hataları:");
        for (const e of cErrs) lines.push(`- [${e.level || "error"}] ${e.text || ""}`);
      }
      if (nErrs.length > 0) {
        lines.push("Ağ Hataları (HTTP >= 400 / Bağlantı):");
        for (const e of nErrs) lines.push(`- [${e.status ?? 0}] ${e.url || ""} ${e.error || ""}`.trim());
      }
      const report = lines.length > 0
        ? lines.join("\n")
        : "Bu sayfada şu ana kadar konsol veya ağ hatası yakalanmadı.";
      setBrowserErr("");
      onSendPageToChat({ url: d.url || currentUrl, title: `${d.title || "Sayfa"} — Hata Raporu`, text: report });
    } catch (e) {
      setBrowserErr(`Sayfa hata raporu alınamadı: ${e?.message || "bağlantı hatası"}`);
    } finally { setExtracting(false); }
  };

  const handleSaveToRag = async () => {
    if (savingRag) return;
    setSavingRag(true);
    setRagSavedMsg("");
    try {
      await apiOk("/api/browser/native/rag-save", {
        method: "POST",
        body: JSON.stringify({ url: currentUrl, title: activeTab?.title || "" }),
      });
      setRagSavedMsg("Kaydedildi");
      schedule(() => setRagSavedMsg(""), 2400);
    } catch {
      setRagSavedMsg("Kaydedilemedi");
      schedule(() => setRagSavedMsg(""), 2400);
    } finally {
      setSavingRag(false);
    }
  };

  const toggleBookmark = () => {
    if (!currentUrl || currentUrl.includes("/browser-home")) return;
    const next = isBookmarked
      ? bookmarks.filter((b) => b.url !== currentUrl)
      : [{ url: currentUrl, title: activeTab?.title || currentUrl }, ...bookmarks].slice(0, 20);
    setBookmarks(next);
    try { localStorage.setItem("minus-browser-bookmarks", JSON.stringify(next)); } catch {}
  };

  const selectEngine = (id) => {
    setEngine(id);
    setEnginePickerOpen(false);
    try { localStorage.setItem("minus-search-engine", id); } catch {}
  };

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

  const qLow = foldTr(urlInput.trim());
  const suggestions = urlFocused
    ? [...bookmarks.map((b) => ({ ...b, bm: true })), ...historyList.filter((h) => !bookmarks.some((b) => b.url === h.url))]
        .filter((s) => !qLow || foldTr(s.url).includes(qLow) || foldTr(s.title).includes(qLow))
        .slice(0, 6)
    : [];
  const activeEng = ENGINES.find((e) => e.id === engine) || ENGINES[0];

  const openTool = (next) => () => {
    setMoreOpen(false);
    next();
  };
  const shownTabs = tabs.length > 0 ? tabs : [{ id: 1, title: "Yeni sekme", active: true }];
  const closeTab = (t) => {
    if (t.url && !t.url.includes("/browser-home")) closedTabsRef.current.push(t.url);
    sendAction({ action: "close_tab", id: t.id });
  };
  if (!open) return null;

  // Sayfa, WebView2'nin kendi penceresinde çizilir ve HTML'in üstünde kalır. Bu yüzden araçlar ve öneriler açılır
  // menü değil, sayfayı aşağı iten satırlardır.
  return (
    <aside data-browser-drawer="1" aria-label="Tarayıcı" style={{ width: `${width}px` }} className="side-panel select-none">
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label="Panel genişliği"
        onPointerDown={startResize}
        onPointerMove={onResizeMove}
        onPointerUp={endResize}
        onPointerCancel={endResize}
        data-dragging={resizing || undefined}
        className="side-panel-grip"
      />
      <header className="side-panel-head !gap-1 !pl-0">
        <div role="tablist" aria-label="Tarayıcı sekmeleri" className="browser-tabs">
          {shownTabs.map((t, i) => {
            const name = t.title || `Sekme ${i + 1}`;
            return (
              <div key={t.id} ref={t.active ? activeTabRef : null} className="browser-tab" data-active={t.active || undefined} title={t.url || name} onAuxClick={(e) => e.button === 1 && closeTab(t)}>
                <button type="button" role="tab" aria-selected={Boolean(t.active)} onClick={() => sendAction({ action: "switch_tab", id: t.id })}>
                  <TabIcon tab={t} />
                  <span className="truncate">{name}</span>
                </button>
                <PanelButton icon={X} label="Sekmeyi kapat (Ctrl+W)" className="browser-tab-close" iconClassName="!w-3 !h-3" onClick={() => closeTab(t)} />
              </div>
            );
          })}
        </div>
        <PanelButton icon={Plus} label="Yeni sekme (Ctrl+T)" onClick={() => sendAction({ action: "new_tab" })} />
        <span className="ml-auto flex items-center gap-0.5">
          <PanelButton icon={expanded ? Minimize2 : Maximize2} label={expanded ? "Paneli daralt" : "Paneli genişlet"} iconClassName="!w-3.5 !h-3.5" onClick={toggleExpand} />
          <PanelButton icon={X} label="Tarayıcıyı kapat" onClick={onClose} />
        </span>
      </header>

      <div className="side-panel-card">
        <form onSubmit={handleNavigate} className="side-panel-tools !gap-1">
          <PanelButton icon={ArrowLeft} label="Geri" onClick={() => sendAction({ action: "back" })} />
          <PanelButton icon={ArrowRight} label="İleri" onClick={() => sendAction({ action: "forward" })} />
          <PanelButton icon={RotateCw} label="Yenile" iconClassName="!w-3.5 !h-3.5" onClick={() => sendAction({ action: "reload" })} />
          <div className="browser-address">
            <input
              ref={urlInputRef}
              data-browser-url="1"
              type="text"
              aria-label="Adres ya da arama"
              spellCheck={false}
              value={urlInput}
              onChange={(e) => setUrlInput(e.target.value)}
              onFocus={(e) => { setUrlFocused(true); e.target.select(); }}
              onBlur={() => schedule(() => setUrlFocused(false), 160)}
              onKeyDown={(e) => e.key === "Escape" && e.currentTarget.blur()}
              placeholder={`${activeEng.title} ile ara ya da adres yaz`}
            />
            <PanelButton icon={Star} label={isBookmarked ? "Yer iminden çıkar" : "Yer imine ekle"} aria-pressed={isBookmarked} className="!w-6 !h-6" iconClassName={`!w-3.5 !h-3.5 ${isBookmarked ? "fill-current text-[var(--warning)]" : ""}`} onClick={toggleBookmark} />
            <PanelButton
              icon={copiedUrl ? Check : Copy}
              label={copiedUrl ? "Adres kopyalandı" : "Adresi kopyala"}
              className="!w-6 !h-6"
              iconClassName="!w-3.5 !h-3.5"
              onClick={async () => { if (await copyText(currentUrl)) { setCopiedUrl(true); schedule(() => setCopiedUrl(false), 1200); } }}
            />
          </div>
          {onSendPageToChat && <PanelButton icon={extracting ? Loader2 : MessageSquarePlus} label="Sayfayı sohbete ekle" iconClassName={extracting ? "animate-spin" : ""} disabled={extracting} onClick={handleExtractToChat} />}
          <PanelButton icon={MoreHorizontal} label="Sayfa araçları" active={moreOpen} aria-expanded={moreOpen} onClick={() => setMoreOpen((v) => !v)} />
        </form>

        {moreOpen && (
          <div className="browser-strip">
            <button type="button" onClick={openTool(() => sendAction({ action: "home" }))}><Home aria-hidden="true" /> Başlangıç</button>
            <button type="button" onClick={openTool(() => { setFindOpen(true); schedule(() => findInputRef.current?.focus(), 40); })}><Search aria-hidden="true" /> Sayfada bul</button>
            <button type="button" onClick={openTool(() => sendAction({ action: "reader_mode" }))}><BookOpen aria-hidden="true" /> Okuma görünümü</button>
            {onSendPageToChat && <button type="button" title="Konsol ve ağ hatalarını sohbete ekler" onClick={handleSendErrorsToChat}><Bug aria-hidden="true" /> Sayfa hatalarını sohbete ekle</button>}
            <button type="button" disabled={savingRag} title="Sayfayı belge aramasına ekler" onClick={handleSaveToRag}>{savingRag ? <Loader2 className="animate-spin" aria-hidden="true" /> : <Database aria-hidden="true" />} {ragSavedMsg || "Belgelere kaydet"}</button>
            <span className="browser-zoom">
              <PanelButton icon={ZoomOut} label="Uzaklaştır" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => adjustZoom(-10)} />
              <span className="w-10 text-center tabular">%{zoomPct}</span>
              <PanelButton icon={ZoomIn} label="Yakınlaştır" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => adjustZoom(10)} />
            </span>
            <button type="button" data-testid="browser-engine-btn" aria-expanded={enginePickerOpen} onClick={() => setEnginePickerOpen((v) => !v)}><Globe aria-hidden="true" /> Arama motoru: {activeEng.title}</button>
            {enginePickerOpen && (
              <span data-testid="browser-engine-picker" role="radiogroup" aria-label="Arama motoru" className="contents">
                {ENGINES.map((eng) => <button key={eng.id} type="button" role="radio" aria-checked={eng.id === engine} onClick={() => selectEngine(eng.id)}>{eng.title}</button>)}
              </span>
            )}
          </div>
        )}

        {suggestions.length > 0 && (
          <ul className="browser-suggestions">
            {suggestions.map((s) => (
              <li key={s.url}>
                <button type="button" tabIndex={-1} onMouseDown={(e) => { e.preventDefault(); handleNavigate(null, s.url); }}>
                  {s.bm ? <Star className="w-3.5 h-3.5 shrink-0 fill-current text-[var(--warning)]" aria-hidden="true" /> : <Globe className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />}
                  <span className="truncate text-[var(--text-primary)]">{s.title}</span>
                  <span className="truncate ml-auto max-w-[45%] text-[12px] text-[var(--text-muted)]">{s.url.replace(/^https?:\/\/(www\.)?/, "")}</span>
                </button>
              </li>
            ))}
          </ul>
        )}

        {findOpen && (
          <form onSubmit={(e) => { e.preventDefault(); sendAction({ action: "find", query: findQuery }); }} className="panel-search">
            <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
            <input ref={findInputRef} type="text" aria-label="Sayfada bul" value={findQuery} onChange={(e) => setFindQuery(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); setFindOpen(false); } }} placeholder="Sayfada bul, sonraki için Enter" />
            <PanelButton icon={X} label="Aramayı kapat" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setFindOpen(false)} />
          </form>
        )}
        {agentAction?.tool && (
          <div className="browser-agent" role="status"><span className="overview-bar" data-state="live" aria-hidden="true" /> Minus bu sayfada çalışıyor</div>
        )}
        {browserErr && (
          <div role="alert" className="browser-error">
            <span className="flex-1 min-w-0 break-words">{browserErr}</span>
            <PanelButton icon={X} label="Hatayı kapat" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setBrowserErr("")} />
          </div>
        )}

        <div ref={hostRef} className="panel-empty flex-1 min-h-0">
          <p className="max-w-[280px]">Sayfa burada açılır. Adres yazabilir ya da Minus'tan bir siteye bakmasını isteyebilirsin.</p>
        </div>
      </div>
    </aside>
  );
}
