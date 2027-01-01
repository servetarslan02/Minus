import React, { useCallback, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  X, ArrowLeft, ArrowRight, RotateCw, Home, Plus, Code2, FileText, Loader2,
  Star, Copy, Check, BookOpen, Search, Maximize2, Minimize2, ZoomIn, ZoomOut, Globe, MoreHorizontal,
  Bug, Database, ChevronDown,
} from "lucide-react";
import { api, apiOk } from "../api.js";
import { foldTr } from "../utils/chatHelpers.js";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

const ENGINES = [
  { id: "ddg", label: "DDG", title: "DuckDuckGo" },
  { id: "google", label: "Google", title: "Google" },
  { id: "github", label: "GitHub", title: "GitHub" },
  { id: "youtube", label: "YT", title: "YouTube" },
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

function getFaviconUrl(url) {
  try {
    const u = new URL(url);
    if (u.protocol !== "http:" && u.protocol !== "https:") return "";
    if (isPrivateOrLocalHost(u.hostname)) return "";
    return `https://www.google.com/s2/favicons?domain=${encodeURIComponent(u.hostname)}&sz=32`;
  } catch {
    return "";
  }
}

export default function AgentBrowserDrawer({
  open,
  obstructed = false,
  width = 580,
  onResize,
  refreshTick = 0,
  hasArtifact = false,
  onSwitchToArtifact,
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
      const d = await apiOk("/api/browser/native/rag-save", {
        method: "POST",
        body: JSON.stringify({ url: currentUrl, title: activeTab?.title || "" }),
      });
      setRagSavedMsg(`RAG +${d.chunks_added || 0}`);
      schedule(() => setRagSavedMsg(""), 2400);
    } catch {
      setRagSavedMsg("Hata");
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

  return (
    <AnimatePresence>
      {open && (
        <motion.aside
          key="agent-browser-drawer"
          data-browser-drawer="1"
          initial={{ opacity: 0, x: 24 }}
          animate={{ opacity: 1, x: 0 }}
          exit={{ opacity: 0, x: 24 }}
          transition={SPRING_SNAPPY}
          onAnimationComplete={() => syncLayout(false)}
          style={{ width: `${width}px` }}
          className="relative h-screen shrink-0 flex flex-col bg-[var(--bg-sidebar)] pr-2 pb-2 z-20 select-none"
        >
      {/* Geniş, pointer-capture destekli yeniden boyutlandırma tutamacı */}
      <div
        onPointerDown={startResize}
        onPointerMove={onResizeMove}
        onPointerUp={endResize}
        onPointerCancel={endResize}
        title="Genişliği sürükleyerek ayarla"
        className={`absolute -left-1.5 top-0 bottom-0 w-3 cursor-col-resize z-40 flex items-center justify-center group`}
      >
        <span
          className={`w-[3px] h-12 rounded-full transition-colors ${
            resizing ? "bg-[#3b76f6]" : "bg-transparent group-hover:bg-[var(--border-strong)]"
          }`}
        />
      </div>

      {/* Sekme Çubuğu — ChatTopBar ile birebir 46px yatay hiza */}
      <div className="h-[46px] px-1.5 flex items-center gap-1.5 shrink-0">
        <div className="flex items-center gap-1 flex-1 min-w-0 overflow-x-auto no-scrollbar">
          {(tabs.length > 0 ? tabs : [{ id: 1, title: "Yeni Sekme", active: true }]).map((t, idx) => {
            const fav = getFaviconUrl(t.url);
            return (
              <div
                key={t.id}
                ref={t.active ? activeTabRef : null}
                onClick={() => sendAction({ action: "switch_tab", id: t.id })}
                className={`group h-7 min-w-[92px] max-w-[172px] px-2.5 rounded-[8px] flex items-center gap-1.5 text-[12px] cursor-pointer shrink-0 transition border ${
                  t.active
                    ? "bg-[var(--bg-elevated)] text-[var(--text-primary)] border-[var(--border)] font-medium"
                    : "bg-transparent text-[var(--text-secondary)] border-transparent hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
                }`}
                title={t.url || t.title}
              >
                {t.loading ? (
                  <Loader2 className="w-3 h-3 shrink-0 animate-spin text-[#3b76f6]" />
                ) : fav ? (
                  <img src={fav} alt="" className="w-3.5 h-3.5 rounded-sm shrink-0" onError={(e) => { e.currentTarget.style.display = "none"; }} />
                ) : (
                  <Globe className="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                )}
                <span className="truncate flex-1">{t.title || `Sekme ${idx + 1}`}</span>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    if (t?.url && !t.url.includes("/browser-home")) {
                      closedTabsRef.current.push(t.url);
                    }
                    sendAction({ action: "close_tab", id: t.id });
                  }}
                  className="w-4 h-4 rounded inline-flex items-center justify-center opacity-60 hover:opacity-100 hover:bg-[var(--bg-hover)] cursor-pointer shrink-0"
                  title="Sekmeyi kapat (Ctrl+W)"
                >
                  <X className="w-2.5 h-2.5" />
                </button>
              </div>
            );
          })}
        </div>

        {agentAction?.tool && (
          <span
            className="h-6 px-2 rounded-md bg-[var(--accent-soft)] text-[10.5px] font-medium text-[var(--accent-text)] inline-flex items-center gap-1 shrink-0 animate-pulse"
            title={`Ajan şu anda çalışıyor: ${agentAction.tool}`}
          >
            <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)]" />
            <span>{agentAction.tool.replace("browser_", "")}</span>
          </span>
        )}
        <button type="button" onClick={() => sendAction({ action: "new_tab" })} aria-label="Yeni sekme" className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 transition" title="Yeni sekme (Ctrl+T)">
          <Plus className="w-3.5 h-3.5" />
        </button>
        <button type="button" onClick={toggleExpand} aria-label={expanded ? "Normal boyut" : "Genişlet"} className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 transition" title={expanded ? "Normal boyut" : "Genişlet"}>
          {expanded ? <Minimize2 className="w-3.5 h-3.5" /> : <Maximize2 className="w-3.5 h-3.5" />}
        </button>
        <button type="button" onClick={onClose} aria-label="Tarayıcı panelini kapat" className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 transition" title="Tarayıcı panelini kapat">
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      {/* Yuvarlatılmış Obsidian Tarayıcı Penceresi (Sohbet penceresiyle birebir) */}
      <div className="flex-1 min-h-0 flex flex-col rounded-[14px] border border-[var(--border-subtle)] bg-[var(--bg-canvas)] overflow-hidden">
      {/* Adres & Araç Çubuğu */}
      <form onSubmit={handleNavigate} className="relative h-11 px-2.5 border-b border-[var(--border-subtle)] flex items-center gap-1.5 shrink-0 bg-[var(--bg-surface)]/55">
        <div className="flex items-center gap-0.5 shrink-0">
          <button type="button" onClick={() => sendAction({ action: "back" })} aria-label="Geri" className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition" title="Geri"><ArrowLeft className="w-3.5 h-3.5" /></button>
          <button type="button" onClick={() => sendAction({ action: "forward" })} aria-label="İleri" className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition" title="İleri"><ArrowRight className="w-3.5 h-3.5" /></button>
          <button type="button" onClick={() => sendAction({ action: "reload" })} aria-label="Yenile" className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition" title="Yenile"><RotateCw className="w-3.5 h-3.5" /></button>
          <button type="button" onClick={() => sendAction({ action: "home" })} aria-label="Başlangıç Sayfası" className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition" title="Minus Başlangıç Sayfası"><Home className="w-3.5 h-3.5" /></button>
        </div>

        <div className="flex-1 min-w-0 h-8 px-1.5 rounded-[10px] bg-[var(--bg-canvas)] border border-[var(--border)] focus-within:border-[var(--border-strong)] flex items-center gap-1.5 transition">
          <button
            type="button"
            data-testid="browser-engine-btn"
            onClick={() => setEnginePickerOpen((v) => !v)}
            className={`h-6 px-2 rounded-md border text-[11px] font-medium inline-flex items-center gap-1 cursor-pointer shrink-0 transition ${
              enginePickerOpen
                ? "bg-[var(--bg-active)] border-[var(--border-strong)] text-[var(--text-primary)]"
                : "bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
            title={`Arama motoru seç: ${activeEng.title}`}
          >
            <span>{activeEng.title}</span>
            <ChevronDown className="w-3 h-3 opacity-70" />
          </button>
          <input
            ref={urlInputRef}
            data-browser-url="1"
            type="text"
            value={urlInput}
            onChange={(e) => setUrlInput(e.target.value)}
            onFocus={(e) => { setUrlFocused(true); e.target.select(); }}
            onBlur={() => schedule(() => setUrlFocused(false), 160)}
            placeholder={`${activeEng.title}'da ara veya URL yaz…`}
            className="flex-1 min-w-0 h-full bg-transparent text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
          />
          <div className="flex items-center gap-0.5 shrink-0">
            <button type="button" onClick={toggleBookmark} className={`w-6 h-6 rounded-md inline-flex items-center justify-center cursor-pointer transition hover:bg-[var(--bg-hover)] ${isBookmarked ? "text-[var(--warning)]" : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"}`} title={isBookmarked ? "Yer iminden çıkar" : "Yer imine ekle"}>
              <Star className={`w-3 h-3 ${isBookmarked ? "fill-current" : ""}`} />
            </button>
            <button
              type="button"
              onClick={() => { navigator.clipboard?.writeText(currentUrl)?.then(() => { setCopiedUrl(true); schedule(() => setCopiedUrl(false), 1200); })?.catch?.(() => {}); }}
              className="w-6 h-6 rounded-md inline-flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer transition"
              title="URL'yi kopyala"
            >
              {copiedUrl ? <Check className="w-3 h-3 text-[var(--success-text)]" /> : <Copy className="w-3 h-3" />}
            </button>
          </div>
        </div>

        <div className="relative flex items-center gap-1 shrink-0">
          {onSendPageToChat && (
            <button
              type="button"
              disabled={extracting}
              onClick={handleExtractToChat}
              className="h-7 px-2 rounded-lg hover:bg-[var(--bg-hover)] border border-[var(--border-subtle)] inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 disabled:opacity-50 transition"
              title="Açık web sayfasını sohbete ekle"
            >
              {extracting ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <FileText className="w-3.5 h-3.5" />}
              <span className="hidden 2xl:inline">Sohbete Aktar</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => setMoreOpen((v) => !v)}
            className={`h-7 w-7 rounded-lg inline-flex items-center justify-center cursor-pointer transition ${moreOpen ? "bg-[var(--bg-active)] text-[var(--text-primary)]" : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"}`}
            title="Sayfa araçları (Bul, Okuma Modu, Yakınlaştır)"
          >
            <MoreHorizontal className="w-4 h-4" />
          </button>

          {hasArtifact && (
            <button type="button" onClick={onSwitchToArtifact} className="h-7 w-7 rounded-lg hover:bg-[var(--bg-hover)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 transition" title="Kod Önizleme">
              <Code2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </form>

      {/* Satır içi Arama Motoru Seçim Şeridi (Tek tıkla istenen motoru seç, WebView2 kapatmaz) */}
      {enginePickerOpen && (
        <div
          data-testid="browser-engine-picker"
          className="h-9 px-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] flex items-center gap-1.5 shrink-0"
        >
          <span className="text-[11px] text-[var(--text-muted)] mr-1 shrink-0">Arama motoru:</span>
          {ENGINES.map((eng) => {
            const active = eng.id === engine;
            return (
              <button
                key={eng.id}
                type="button"
                onClick={() => selectEngine(eng.id)}
                className={`h-6 px-2.5 rounded-md text-[11.5px] font-medium transition cursor-pointer border ${
                  active
                    ? "bg-[#3b76f6] border-[#3b76f6] text-white"
                    : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border)]"
                }`}
              >
                {eng.title}
              </button>
            );
          })}
        </div>
      )}

      {/* Satır içi Sayfa Araçları Şeridi (Win32 WebView2 tarafından asla kapatılmaz) */}
      {moreOpen && (
        <div className="h-9 px-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)] flex items-center justify-between gap-1.5 shrink-0 overflow-x-auto no-scrollbar">
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => { setMoreOpen(false); setFindOpen(true); schedule(() => findInputRef.current?.focus(), 40); }}
              className="h-6.5 px-2 rounded-lg glass-btn inline-flex items-center gap-1 text-[11px] text-[var(--text-primary)] cursor-pointer whitespace-nowrap shrink-0"
              title="Sayfada bul (Ctrl+F)"
            >
              <Search className="w-3 h-3 text-[var(--accent-text)] shrink-0" />
              <span>Bul</span>
            </button>
            <button
              type="button"
              onClick={() => { setMoreOpen(false); sendAction({ action: "reader_mode" }); }}
              className="h-6.5 px-2 rounded-lg glass-btn inline-flex items-center gap-1 text-[11px] text-[var(--text-primary)] cursor-pointer whitespace-nowrap shrink-0"
              title="Okuma Modu"
            >
              <BookOpen className="w-3 h-3 text-[var(--accent-text)] shrink-0" />
              <span>Okuma</span>
            </button>
            {onSendPageToChat && (
              <button
                type="button"
                onClick={handleSendErrorsToChat}
                className="h-6.5 px-2 rounded-lg glass-btn inline-flex items-center gap-1 text-[11px] text-[var(--text-primary)] cursor-pointer whitespace-nowrap shrink-0"
                title="Konsol ve 4xx/5xx ağ hatalarını sohbete gönder"
              >
                <Bug className="w-3 h-3 text-[var(--warning-text)] shrink-0" />
                <span>Hatalar</span>
              </button>
            )}
            <button
              type="button"
              disabled={savingRag}
              onClick={handleSaveToRag}
              className="h-6.5 px-2 rounded-lg glass-btn inline-flex items-center gap-1 text-[11px] text-[var(--text-primary)] cursor-pointer whitespace-nowrap shrink-0 disabled:opacity-50"
              title="Açık sayfayı kalıcı RAG bilgi tabanına kaydet"
            >
              {savingRag ? <Loader2 className="w-3 h-3 animate-spin shrink-0" /> : <Database className="w-3 h-3 text-[var(--success-text)] shrink-0" />}
              <span>{ragSavedMsg || "RAG"}</span>
            </button>
          </div>
          <div className="flex items-center gap-1 text-[11px] text-[var(--text-secondary)] shrink-0">
            <button type="button" onClick={() => adjustZoom(-10)} className="w-6 h-6 rounded-md glass-btn inline-flex items-center justify-center cursor-pointer" title="Uzaklaştır"><ZoomOut className="w-3 h-3" /></button>
            <span className="w-10 text-center font-mono tabular text-[10.5px]">{zoomPct}%</span>
            <button type="button" onClick={() => adjustZoom(10)} className="w-6 h-6 rounded-md glass-btn inline-flex items-center justify-center cursor-pointer" title="Yakınlaştır"><ZoomIn className="w-3 h-3" /></button>
          </div>
        </div>
      )}

      {/* Satır içi Adres Önerileri (WebView2 tarafından kapatılmaz) */}
      {suggestions.length > 0 && (
        <div className="px-2 py-1 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)] space-y-0.5 shrink-0">
          {suggestions.map((s) => (
            <button
              key={s.url}
              type="button"
              onMouseDown={(e) => { e.preventDefault(); handleNavigate(null, s.url); }}
              className="w-full text-left px-2 py-1 rounded-lg hover:bg-[var(--bg-hover)] flex items-center gap-2 text-[11px] cursor-pointer"
            >
              {s.bm ? <Star className="w-3 h-3 text-[var(--warning)] fill-current shrink-0" /> : <Globe className="w-3 h-3 text-[var(--text-muted)] shrink-0" />}
              <span className="truncate font-medium text-[var(--text-primary)]">{s.title}</span>
              <span className="truncate text-[10px] text-[var(--text-muted)] ml-auto max-w-[45%]">{s.url}</span>
            </button>
          ))}
        </div>
      )}

      {findOpen && (
        <form
          onSubmit={(e) => { e.preventDefault(); sendAction({ action: "find", query: findQuery }); }}
          className="h-8 px-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-canvas)] flex items-center gap-1.5 shrink-0"
        >
          <Search className="w-3 h-3 text-[var(--text-muted)]" />
          <input
            ref={findInputRef}
            type="text"
            value={findQuery}
            onChange={(e) => setFindQuery(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); setFindOpen(false); } }}
            placeholder="Sayfada ara..."
            className="flex-1 bg-transparent text-[11.5px] text-[var(--text-primary)] focus:outline-none"
          />
          <button type="submit" className="px-2 py-0.5 rounded bg-[var(--accent-soft)] text-[10.5px] text-[var(--accent-text)] cursor-pointer">Bul</button>
          <button type="button" onClick={() => setFindOpen(false)} className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"><X className="w-3 h-3" /></button>
        </form>
      )}
      {browserErr && (
        <div className="px-3 py-1.5 bg-[var(--danger-soft)] border-b border-[var(--danger-border)] text-[var(--danger-text)] text-[11px] flex items-center justify-between gap-2 shrink-0">
          <span className="truncate">{browserErr}</span>
          <button
            type="button"
            onClick={() => setBrowserErr("")}
            className="text-[var(--danger-text)] opacity-80 hover:opacity-100 shrink-0 cursor-pointer"
            aria-label="Hatayı kapat"
          >
            ×
          </button>
        </div>
      )}

      <div ref={hostRef} className="flex-1 min-h-0 w-full bg-[var(--bg-canvas)] relative flex items-center justify-center">
        <div className="pointer-events-none select-none flex flex-col items-center gap-2 text-center px-6 opacity-60">
          <div className="w-10 h-10 rounded-2xl bg-[var(--bg-surface)] border border-[var(--border)] flex items-center justify-center text-[var(--text-muted)]">
            <Globe className="w-4 h-4" />
          </div>
          <div className="text-xs font-medium text-[var(--text-secondary)]">Canlı Ajan Tarayıcısı</div>
          <div className="text-[11px] text-[var(--text-muted)] max-w-[260px]">
            Yukarıdaki adres çubuğundan bir sayfa açabilir veya ajanın web gezintisini burada izleyebilirsiniz.
          </div>
        </div>
      </div>
      </div>
        </motion.aside>
      )}
    </AnimatePresence>
  );
}
