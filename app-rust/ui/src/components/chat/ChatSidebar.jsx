import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "framer-motion";
import {
  Archive,
  ArchiveRestore,
  Check,
  ChevronDown,
  PanelLeft,
  Pencil,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../../api.js";
import { MinusLogo, Mark } from "../ui.jsx";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import { SIDEBAR_PX } from "../../utils/floatingDockLayout.js";
import KaggleJobsWidget from "./KaggleJobsWidget.jsx";

function fmtShortRelTime(s) {
  let ms = 0;
  if (Number(s?.updated_at_ms) > 0) {
    ms = Number(s.updated_at_ms);
  } else if (s?.updated_at) {
    const p = Date.parse(s.updated_at);
    if (!Number.isNaN(p)) ms = p;
  } else if (s?.created_at) {
    const p = Date.parse(s.created_at);
    if (!Number.isNaN(p)) ms = p;
  }
  if (!ms) return { short: "", full: "" };
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  let short = "";
  if (diffSec < 60) short = "şimdi";
  else if (diffSec < 3600) short = `${Math.floor(diffSec / 60)}dk`;
  else if (diffSec < 86400) short = `${Math.floor(diffSec / 3600)}sa`;
  else if (diffSec < 86400 * 30) short = `${Math.floor(diffSec / 86400)}g`;
  else short = `${Math.floor(diffSec / (86400 * 30))}ay`;
  const full = new Date(ms).toLocaleString("tr-TR", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
  return { short, full };
}

/** Antigravity 4-noktalı aktif çalışma göstergesi */
function WorkingDotsIcon() {
  return (
    <span className="inline-grid grid-cols-2 gap-[2.5px] shrink-0" title="Çalışıyor">
      <span className="w-[4px] h-[4px] rounded-full bg-[#b4b9c4] animate-pulse" />
      <span className="w-[4px] h-[4px] rounded-full bg-[#7c828f] animate-pulse [animation-delay:150ms]" />
      <span className="w-[4px] h-[4px] rounded-full bg-[#7c828f] animate-pulse [animation-delay:300ms]" />
      <span className="w-[4px] h-[4px] rounded-full bg-[#b4b9c4] animate-pulse [animation-delay:450ms]" />
    </span>
  );
}

export default function ChatSidebar({ ctx }) {
  const renameEscRef = useRef(false);
  const confirmDelReqRef = useRef(0);
  const popoverRef = useRef(null);
  const [delPop, setDelPop] = useState(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [showAllSessions, setShowAllSessions] = useState(false);
  const [filterPopOpen, setFilterPopOpen] = useState(false);
  const [hoveredFilter, setHoveredFilter] = useState(null);
  const filterPopRef = useRef(null);
  const searchBoxRef = useRef(null);
  const searchInputRef = useRef(null);

  useEffect(() => {
    if (!filterPopOpen) return;
    const onDown = (e) => {
      if (filterPopRef.current && !filterPopRef.current.contains(e.target)) {
        setFilterPopOpen(false);
      }
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [filterPopOpen]);

  const {
    activeEngineLabel,
    modelReady,
    archivedCount = 0,
    archivedIds = [],
    cancelRenameSession,
    commitRenameSession,
    completedUnreadIds = [],
    deleteSession,
    newChat,
    openSession,
    openStudio,
    renameDraft,
    renamingId,
    runningSessionIds = [],
    sbFilter,
    sbOpen,
    sbPeek,
    sbSearch,
    sessionId,
    sessions = [],
    setRenameDraft,
    setSbFilter,
    setSbOpen,
    setSbSearch,
    starredCount = 0,
    startRenameSession,
    streaming,
    theme,
    toast,
    toggleArchiveSession,
    toggleStarSession,
    visibleSessions,
  } = ctx;

  const isSearchActive = searchOpen || Boolean(sbSearch);

  useEffect(() => {
    if (!searchOpen) return;
    const raf = requestAnimationFrame(() => {
      searchInputRef.current?.focus();
    });
    return () => cancelAnimationFrame(raf);
  }, [searchOpen]);

  useEffect(() => {
    if (!searchOpen) return;
    const onDown = (e) => {
      if (searchBoxRef.current && !searchBoxRef.current.contains(e.target) && !sbSearch) {
        setSearchOpen(false);
      }
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [searchOpen, sbSearch]);

  const isLight = theme === "light";

  useEffect(() => {
    renameEscRef.current = false;
  }, [renamingId]);

  const closeDelPop = () => {
    confirmDelReqRef.current += 1;
    setDelPop(null);
  };

  const delPopOpen = Boolean(delPop);
  useEffect(() => {
    if (!delPopOpen) return;
    const onKey = (e) => {
      if (e.key === "Escape") closeDelPop();
    };
    const onPointerDown = (e) => {
      if (popoverRef.current && !popoverRef.current.contains(e.target)) {
        closeDelPop();
      }
    };
    const onResize = () => closeDelPop();
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("resize", onResize);
    };
  }, [delPopOpen]);

  const openDelPopover = async (s, anchorEl) => {
    if (delPop?.id === s.id) {
      closeDelPop();
      return;
    }
    const r = anchorEl?.getBoundingClientRect?.();
    const popW = 240;
    const popH = 152;
    const left = r
      ? Math.min(Math.max(12, r.right + 12), Math.max(12, window.innerWidth - popW - 12))
      : 276;
    const top = r
      ? Math.min(Math.max(12, r.top - 12), Math.max(12, window.innerHeight - popH - 12))
      : 120;
    const reqId = ++confirmDelReqRef.current;
    setDelPop({
      id: s.id,
      title: s.title || "Yeni görüşme",
      left,
      top,
      fileCount: 0,
      totalBytes: 0,
      exists: false,
      checking: true,
      deleteFiles: false,
    });
    try {
      const sb = await api(`/api/sessions/${encodeURIComponent(s.id)}/sandbox`);
      if (confirmDelReqRef.current !== reqId) return;
      const fileCount = Number(sb?.file_count || 0);
      const totalBytes = Number(sb?.total_bytes || 0);
      const exists = Boolean(sb?.exists);
      setDelPop((prev) =>
        prev && prev.id === s.id
          ? { ...prev, fileCount, totalBytes, exists, checking: false }
          : prev
      );
    } catch {
      if (confirmDelReqRef.current !== reqId) return;
      setDelPop((prev) =>
        prev && prev.id === s.id ? { ...prev, checking: false } : prev
      );
    }
  };

  const isSessRunning = (s) =>
    Boolean(s.running) ||
    runningSessionIds.includes(s.id) ||
    (sessionId === s.id && Boolean(streaming));
  const isSessUnread = (s) =>
    !isSessRunning(s) && sessionId !== s.id && completedUnreadIds.includes(s.id);

  const runningSessions = visibleSessions.filter((s) => isSessRunning(s) || isSessUnread(s));
  const runningIds = new Set(runningSessions.map((s) => s.id));
  const idleSessions = visibleSessions.filter((s) => !runningIds.has(s.id));
  const visibleIdleSessions = showAllSessions ? idleSessions : idleSessions.slice(0, 14);

  const renderSessionRow = (s, isRunningSection = false) => {
    const active = sessionId === s.id;
    const isRunning = isSessRunning(s);
    const isCompletedUnread = isSessUnread(s);
    const isRenaming = renamingId === s.id;
    const rel = fmtShortRelTime(s);

    return (
      <div
        key={s.id}
        data-session-running={isRunning ? "true" : "false"}
        onClick={() => {
          if (!isRenaming) openSession(s.id);
        }}
        className={`group relative flex items-center justify-between gap-2 px-3 py-[7px] rounded-[10px] cursor-pointer text-[13.5px] transition border ${
          delPop?.id === s.id
            ? "bg-[var(--danger-soft)]/35 border-[var(--danger-border)] text-[var(--text-primary)]"
            : active || isRunningSection
              ? isLight
                ? "bg-black/[0.06] border-black/[0.09] text-[#18181b] font-medium"
                : "bg-[#1a1c22] border-white/[0.09] text-[#f0f2f6] font-medium"
              : isLight
                ? "border-transparent text-[#3f424a] hover:bg-black/[0.045] hover:text-[#18181b]"
                : "border-transparent text-[#c8cdd6] hover:bg-white/[0.045] hover:text-[#f0f2f6]"
        }`}
      >
        {isRenaming ? (
          <div
            className="flex items-center gap-1 flex-1 min-w-0"
            onClick={(e) => e.stopPropagation()}
          >
            <input
              autoFocus
              value={renameDraft}
              onChange={(e) => setRenameDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  renameEscRef.current = true;
                  commitRenameSession(s);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  renameEscRef.current = true;
                  cancelRenameSession();
                }
              }}
              onBlur={() => {
                if (renameEscRef.current) {
                  renameEscRef.current = false;
                  return;
                }
                commitRenameSession(s);
              }}
              className="w-full min-w-0 bg-[var(--bg-canvas)] border border-[var(--accent-border)] rounded-md px-2 py-0.5 text-[12.5px] text-[var(--text-primary)] outline-none"
            />
          </div>
        ) : (
          <>
            <button type="button" aria-current={active ? "page" : undefined} className="truncate flex-1 min-w-0 flex items-center gap-1.5 text-left cursor-pointer after:absolute after:inset-0 after:rounded-[10px] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-[var(--accent)]">
              {Boolean(s.starred) && (
                <Star className="w-3 h-3 fill-[#f0b44c] text-[#f0b44c] shrink-0" />
              )}
              <span className="truncate">{s.title || "Yeni görüşme"}</span>
            </button>

            {isRunning ? (
              <span className="shrink-0 group-hover:hidden group-focus-within:hidden">
                <WorkingDotsIcon />
              </span>
            ) : isCompletedUnread ? (
              <span
                className="w-2 h-2 rounded-full bg-[#3fb950] shrink-0 group-hover:hidden group-focus-within:hidden"
                title="Yanıt hazır"
              />
            ) : rel.short ? (
              <span
                className="text-[12px] font-mono tabular text-[var(--text-muted)] shrink-0 group-hover:hidden group-focus-within:hidden"
                title={`Son çalışma: ${rel.full}`}
              >
                {rel.short}
              </span>
            ) : null}

            <div
              className={`${
                delPop?.id === s.id ? "flex" : "hidden group-hover:flex group-focus-within:flex"
              } relative z-10 items-center gap-0.5 shrink-0`}
            >
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  toggleStarSession(s);
                }}
                className={`p-1 rounded-md transition cursor-pointer ${
                  s.starred
                    ? `text-[#f0b44c] ${isLight ? "hover:bg-black/[0.07]" : "hover:bg-white/[0.09]"}`
                    : `text-[var(--text-muted)] ${isLight ? "hover:bg-black/[0.07]" : "hover:bg-white/[0.09]"} hover:text-[var(--text-primary)]`
                }`}
                aria-label={s.starred ? "Yıldızı kaldır" : "Yıldızla"}
              >
                <Star className={`w-3.5 h-3.5 ${s.starred ? "fill-current" : ""}`} />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  startRenameSession(s);
                }}
                className={`p-1 rounded-md text-[var(--text-muted)] ${isLight ? "hover:bg-black/[0.07]" : "hover:bg-white/[0.09]"} hover:text-[var(--text-primary)] transition cursor-pointer`}
                aria-label="Yeniden adlandır"
              >
                <Pencil className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  toggleArchiveSession?.(s);
                }}
                className={`p-1 rounded-md text-[var(--text-muted)] ${isLight ? "hover:bg-black/[0.07]" : "hover:bg-white/[0.09]"} hover:text-[var(--text-primary)] transition cursor-pointer`}
                aria-label={archivedIds.includes(s.id) ? "Arşivden çıkar" : "Arşivle"}
                title={archivedIds.includes(s.id) ? "Arşivden çıkar" : "Arşivle"}
              >
                {archivedIds.includes(s.id) ? (
                  <ArchiveRestore className="w-3.5 h-3.5" />
                ) : (
                  <Archive className="w-3.5 h-3.5" />
                )}
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  openDelPopover(s, e.currentTarget);
                }}
                className={`p-1 rounded-md transition cursor-pointer ${
                  delPop?.id === s.id
                    ? "bg-[var(--danger-soft)] text-[var(--danger-text)]"
                    : "text-[var(--text-muted)] hover:bg-[var(--danger-soft)] hover:text-[var(--danger-text)]"
                }`}
                aria-label="Sohbeti sil"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          </>
        )}
      </div>
    );
  };

  const shown = sbOpen || sbPeek;
  return (
    <>
      {sbPeek && <div className="fixed inset-0 z-30 bg-black/45" onClick={() => setSbOpen(false)} />}
      <motion.aside
        initial={false}
        animate={{
          width: shown ? SIDEBAR_PX : 0,
          opacity: shown ? 1 : 0,
        }}
        transition={SPRING_SNAPPY}
        style={{
          pointerEvents: shown ? "auto" : "none",
        }}
        className={`shrink-0 glass-sidebar flex flex-col overflow-hidden select-none ${
          sbPeek ? "fixed inset-y-0 left-0 z-40 !bg-[var(--bg-sidebar)] shadow-2xl" : "z-20"
        }`}
      >
        {/* 1. Üst İkon Şeridi (Logo v | PanelLeft) */}
        <div className="h-[46px] px-3 flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => openStudio("models")}
            title="Minus · Modeller & Stüdyo"
            className="inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-[var(--bg-hover)] transition cursor-pointer"
          >
            <MinusLogo size={22} className="rounded-[7px]" />
            <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)]" />
          </button>

          <button
            type="button"
            onClick={() => setSbOpen(false)}
            className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
            title="Kenar çubuğunu gizle"
          >
            <PanelLeft className="w-4 h-4" />
          </button>
        </div>

        {/* 2. + Yeni Görüşme Butonu */}
        <div className="px-2.5 pb-2.5 shrink-0">
          <button
            type="button"
            onClick={newChat}
            className={`w-full h-[38px] px-3 rounded-[10px] border flex items-center gap-2.5 text-[13.5px] font-medium transition cursor-pointer ${
              isLight
                ? "bg-white hover:bg-black/[0.03] border-black/[0.12] text-[#18181b]"
                : "bg-[#15171c] hover:bg-[#1c1f26] border-white/[0.11] text-[#f0f2f6]"
            }`}
          >
            <Plus className="w-4 h-4 opacity-85 shrink-0" />
            <span>Yeni Görüşme</span>
          </button>
        </div>

        {/* 3. Görüşmeler (Üstte): Çalışıyor + Boşta */}
        <div
          onScroll={delPop ? closeDelPop : undefined}
          className="flex-1 overflow-y-auto px-2 pb-2 space-y-4"
        >
          {/* Çalışıyor */}
          {runningSessions.length > 0 && (
            <div className="space-y-1">
              <div className="px-2.5 pb-0.5 flex items-center justify-between">
                <span className="text-[12px] font-medium text-[var(--text-muted)]">
                  Çalışıyor
                </span>
                <button
                  type="button"
                  onClick={() => setSbFilter(sbFilter === "starred" ? "all" : "starred")}
                  title={sbFilter === "starred" ? "Tümünü göster" : "Yalnızca yıldızlıları göster"}
                  className={`w-6 h-6 rounded-md inline-flex items-center justify-center transition cursor-pointer ${
                    sbFilter === "starred"
                      ? "bg-[var(--bg-active)] text-[#f0b44c]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                  }`}
                >
                  <SlidersHorizontal className="w-3.5 h-3.5" />
                </button>
              </div>
              <div className="space-y-1">
                {runningSessions.map((s) => renderSessionRow(s, true))}
              </div>
            </div>
          )}

          {/* Boşta / Yıldızlı / Arşiv */}
          <div className="space-y-0.5">
            <div className="px-2.5 pb-1 flex items-center gap-1">
              {/* Sabit yükseklikli sol alan: etiket yerinde solar, arama butonu sağdan sola kutuya dönüşür (sıfır kayma) */}
              <div className="relative flex-1 min-w-0 h-6 flex items-center">
                <span
                  className={`text-[12px] font-medium text-[var(--text-muted)] inline-flex items-center gap-1.5 transition-opacity duration-150 ${
                    isSearchActive ? "opacity-0 pointer-events-none select-none" : "opacity-100"
                  }`}
                >
                  <span>
                    {sbFilter === "starred"
                      ? "Yıldızlı"
                      : sbFilter === "archived"
                        ? "Arşiv"
                        : "Boşta"}
                  </span>
                  {sbFilter !== "all" && (
                    <button
                      type="button"
                      onClick={() => setSbFilter("all")}
                      className="text-[12px] text-[var(--accent-text)] hover:underline cursor-pointer"
                    >
                      Tümü
                    </button>
                  )}
                </span>

                <motion.div
                  ref={searchBoxRef}
                  initial={false}
                  animate={{ width: isSearchActive ? "100%" : 24 }}
                  transition={{ type: "spring", stiffness: 460, damping: 34, mass: 0.7 }}
                  className={`absolute right-0 top-0 bottom-0 h-6 rounded-md flex items-center overflow-hidden transition-colors duration-150 ${
                    isSearchActive
                      ? "bg-[var(--bg-surface)] border border-[var(--border)] focus-within:border-[var(--border-strong)]"
                      : "border border-transparent hover:bg-[var(--bg-hover)]"
                  }`}
                >
                  <button
                    type="button"
                    data-testid="sidebar-search-btn"
                    onClick={() => {
                      if (isSearchActive) {
                        searchInputRef.current?.focus();
                      } else {
                        setSearchOpen(true);
                      }
                    }}
                    title="Görüşmelerde ara"
                    className={`w-6 h-6 shrink-0 inline-flex items-center justify-center transition-colors cursor-pointer ${
                      isSearchActive
                        ? "text-[var(--text-muted)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Search className="w-3.5 h-3.5" />
                  </button>

                  {isSearchActive && (
                    <motion.div
                      initial={{ opacity: 0 }}
                      animate={{ opacity: 1 }}
                      transition={{ duration: 0.14 }}
                      className="flex items-center flex-1 min-w-0 pr-1 gap-1"
                    >
                      <input
                        ref={searchInputRef}
                        value={sbSearch}
                        onChange={(e) => setSbSearch(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            setSbSearch("");
                            setSearchOpen(false);
                          }
                        }}
                        placeholder="Görüşmelerde ara…"
                        className="w-full min-w-0 bg-transparent text-[12px] leading-none text-[var(--text-primary)] outline-none placeholder:text-[var(--text-muted)]"
                      />
                      <button
                        type="button"
                        onClick={() => {
                          setSbSearch("");
                          setSearchOpen(false);
                        }}
                        title="Aramayı kapat"
                        className="w-4 h-4 shrink-0 rounded inline-flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    </motion.div>
                  )}
                </motion.div>
              </div>

              <div className="flex items-center shrink-0">

                <div ref={filterPopRef} className="relative">
                  <button
                    type="button"
                    data-testid="sidebar-filter-btn"
                    onClick={() => setFilterPopOpen((v) => !v)}
                    title="Görüşme filtresi (Tümü / Yıldızlı / Arşiv)"
                    className={`w-6 h-6 rounded-md inline-flex items-center justify-center transition cursor-pointer ${
                      sbFilter !== "all" || filterPopOpen
                        ? "bg-[var(--bg-active)] text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                    }`}
                  >
                    <SlidersHorizontal className="w-3.5 h-3.5" />
                  </button>
                  <AnimatePresence>
                    {filterPopOpen && (
                      <motion.div
                        data-testid="sidebar-filter-popover"
                        initial={{ opacity: 0, scale: 0.95, y: -4 }}
                        animate={{ opacity: 1, scale: 1, y: 0 }}
                        exit={{ opacity: 0, scale: 0.96, y: -3 }}
                        transition={{ type: "spring", stiffness: 520, damping: 34, mass: 0.6 }}
                        onMouseLeave={() => setHoveredFilter(null)}
                        className={`absolute right-0 top-7 w-[178px] rounded-[13px] border p-1.5 space-y-0.5 backdrop-blur-xl z-50 origin-top-right ${
                          isLight
                            ? "border-black/[0.09] bg-white/95 shadow-[0_14px_36px_rgba(15,23,42,0.14),inset_0_1px_0_rgba(255,255,255,0.9)]"
                            : "border-white/[0.1] bg-[#17191f]/95 shadow-[0_16px_40px_rgba(0,0,0,0.62),inset_0_1px_0_rgba(255,255,255,0.07)]"
                        }`}
                      >
                        {[
                          { id: "all", label: "Tümü", count: Math.max(0, sessions.length - archivedCount) },
                          { id: "starred", label: "Yıldızlı", count: starredCount },
                          { id: "archived", label: "Arşiv", count: archivedCount },
                        ].map((opt) => {
                          const isActive = sbFilter === opt.id;
                          const isHovered = hoveredFilter === opt.id;
                          return (
                            <button
                              key={opt.id}
                              type="button"
                              onMouseEnter={() => setHoveredFilter(opt.id)}
                              onClick={() => {
                                setSbFilter(opt.id);
                                setHoveredFilter(null);
                                setFilterPopOpen(false);
                              }}
                              className={`relative w-full px-2.5 py-1.5 rounded-[9px] text-left text-[12.5px] flex items-center justify-between transition-colors duration-150 cursor-pointer active:scale-[0.985] ${
                                isActive
                                  ? "text-[var(--text-primary)] font-medium"
                                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                              }`}
                            >
                              {(isHovered || (isActive && !hoveredFilter)) && (
                                <motion.span
                                  layoutId="sidebar-filter-pill"
                                  transition={{ type: "spring", stiffness: 520, damping: 36, mass: 0.65 }}
                                  className={`absolute inset-0 rounded-[9px] border pointer-events-none ${
                                    isLight
                                      ? isActive && !isHovered
                                        ? "bg-gradient-to-b from-black/[0.06] to-black/[0.03] border-black/[0.08] shadow-[inset_0_1px_0_rgba(255,255,255,0.8)]"
                                        : "bg-gradient-to-b from-black/[0.05] to-black/[0.02] border-black/[0.07] shadow-[0_2px_8px_rgba(15,23,42,0.06),inset_0_1px_0_rgba(255,255,255,0.85)]"
                                      : isActive && !isHovered
                                        ? "bg-gradient-to-b from-white/[0.11] to-white/[0.05] border-white/[0.1] shadow-[inset_0_1px_0_rgba(255,255,255,0.12)]"
                                        : "bg-gradient-to-b from-white/[0.09] to-white/[0.04] border-white/[0.09] shadow-[0_3px_10px_rgba(0,0,0,0.32),inset_0_1px_0_rgba(255,255,255,0.1)]"
                                  }`}
                                />
                              )}
                              <span className="relative z-10 inline-flex items-center gap-1.5">
                                <span
                                  className={`w-1.5 h-1.5 rounded-full transition-all duration-150 ${
                                    isActive
                                      ? "bg-[var(--accent)] scale-100 opacity-100"
                                      : "bg-[var(--text-muted)] scale-75 opacity-0"
                                  }`}
                                />
                                <span>{opt.label}</span>
                              </span>
                              <span
                                className={`relative z-10 text-[12px] font-mono tabular px-1.5 py-0.5 rounded-md transition-colors ${
                                  isActive
                                    ? isLight
                                      ? "bg-black/[0.07] text-[var(--text-primary)]"
                                      : "bg-white/[0.09] text-[var(--text-primary)]"
                                    : "text-[var(--text-muted)]"
                                }`}
                              >
                                {opt.count}
                              </span>
                            </button>
                          );
                        })}
                      </motion.div>
                    )}
                  </AnimatePresence>
                </div>
              </div>
            </div>

            {visibleIdleSessions.length === 0 ? (
              <div className="px-2.5 py-4 text-[12px] text-[var(--text-muted)]">
                {sbFilter === "archived"
                  ? "Arşivlenmiş görüşme yok"
                  : sbFilter === "starred"
                    ? "Henüz yıldızlı görüşme yok"
                    : sbSearch
                      ? "Eşleşen görüşme yok"
                      : "Henüz görüşme yok"}
              </div>
            ) : (
              <>
                <div className="space-y-0.5">
                  {visibleIdleSessions.map((s) => renderSessionRow(s, false))}
                </div>
                {idleSessions.length > 14 && (
                  <div className="pt-2 pb-1 px-1">
                    <button
                      type="button"
                      onClick={() => setShowAllSessions((v) => !v)}
                      className={`w-full px-3 py-1.5 rounded-[10px] border border-transparent text-center text-[12px] font-medium text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-all duration-150 cursor-pointer ${
                        isLight
                          ? "bg-black/[0.025] hover:bg-black/[0.055] hover:border-black/[0.07]"
                          : "bg-white/[0.025] hover:bg-white/[0.06] hover:border-white/[0.08]"
                      }`}
                    >
                      {showAllSessions ? "Daha az göster" : `Daha fazla göster (${idleSessions.length - 14})`}
                    </button>
                  </div>
                )}
              </>
            )}
          </div>
        </div>

        <KaggleJobsWidget toast={toast} />

        {/* 4. Alt Ayarlar Satırı (Yuvarlatılmış, derinlikli premium hover efekti) */}
        <div className="px-2 pb-2 pt-1 shrink-0">
          <button
            type="button"
            data-testid="sidebar-settings-btn"
            onClick={() => openStudio("models")}
            className={`group w-full px-2.5 py-2 rounded-[11px] border border-transparent flex items-center justify-between gap-2 transition-all duration-200 cursor-pointer text-left active:scale-[0.985] ${
              isLight
                ? "hover:bg-gradient-to-b hover:from-black/[0.045] hover:to-black/[0.02] hover:border-black/[0.08] hover:shadow-[0_3px_10px_rgba(15,23,42,0.06),inset_0_1px_0_rgba(255,255,255,0.85)]"
                : "hover:bg-gradient-to-b hover:from-white/[0.08] hover:to-white/[0.03] hover:border-white/[0.09] hover:shadow-[0_4px_14px_rgba(0,0,0,0.34),inset_0_1px_0_rgba(255,255,255,0.09)]"
            }`}
            title="Ayarlar & Stüdyo (Ctrl+K)"
          >
            <span className="inline-flex items-center gap-2.5 text-[13.5px] font-medium text-[var(--text-primary)]">
              <Settings className="w-4 h-4 text-[var(--text-secondary)] group-hover:text-[var(--text-primary)] group-hover:rotate-45 transition-all duration-300 ease-out shrink-0" />
              <span>Ayarlar</span>
            </span>
            <span
              className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[12px] text-[var(--text-muted)] group-hover:text-[var(--text-secondary)] transition-colors truncate ${
                isLight ? "bg-black/[0.035] group-hover:bg-black/[0.055]" : "bg-white/[0.04] group-hover:bg-white/[0.07]"
              }`}
            >
              <Mark
                state={modelReady ? "on" : "wait"}
              />
              <span className="truncate">{activeEngineLabel || (modelReady ? "Hazır" : "Bekliyor")}</span>
            </span>
          </button>
        </div>
      </motion.aside>

      {typeof document !== "undefined" &&
        createPortal(
          <AnimatePresence>
            {delPop && (
              <motion.div
                ref={popoverRef}
                role="dialog"
                aria-label="Sohbeti silme onayı"
                initial={{ opacity: 0, scale: 0.94, x: -6 }}
                animate={{ opacity: 1, scale: 1, x: 0 }}
                exit={{ opacity: 0, scale: 0.94, x: -4 }}
                transition={{ duration: 0.14, ease: [0.22, 1, 0.36, 1] }}
                style={{
                  position: "fixed",
                  left: delPop.left,
                  top: delPop.top,
                  width: 240,
                  zIndex: 1200,
                }}
                onClick={(e) => e.stopPropagation()}
                className="rounded-2xl border border-[var(--border)] bg-[var(--bg-elevated)] shadow-[0_14px_38px_rgba(0,0,0,0.55)] p-3 text-[12px]"
              >
                <div className="text-[12px] font-semibold text-[var(--text-primary)] truncate">
                  {delPop.title}
                </div>
                <div className="text-[12px] text-[var(--text-muted)] mt-0.5">
                  Bu görüşme silinsin mi?
                </div>

                {(() => {
                  const kb =
                    delPop.totalBytes > 0
                      ? Math.max(1, Math.round(delPop.totalBytes / 1024))
                      : 0;
                  const sub = delPop.checking
                    ? "Klasör kontrol ediliyor…"
                    : delPop.fileCount > 0
                      ? `${delPop.fileCount} dosya · ${kb} KB`
                      : delPop.exists
                        ? "Klasör boş (0 dosya)"
                        : "Klasörde dosya yok";
                  return (
                    <button
                      type="button"
                      role="checkbox"
                      aria-checked={Boolean(delPop.deleteFiles)}
                      data-testid="delete-files-checkbox"
                      onClick={(e) => {
                        e.stopPropagation();
                        setDelPop((prev) =>
                          prev ? { ...prev, deleteFiles: !prev.deleteFiles } : prev
                        );
                      }}
                      className={`mt-2.5 w-full flex items-start gap-2 px-2 py-1.5 rounded-xl border text-left transition cursor-pointer select-none active:scale-[0.98] ${
                        delPop.deleteFiles
                          ? "border-[var(--danger-border)] bg-[var(--danger-soft)]/55"
                          : "border-[var(--border-subtle)] bg-[var(--bg-canvas)]/55 hover:bg-[var(--bg-hover)]"
                      }`}
                    >
                      <span
                        className={`mt-0.5 w-4 h-4 rounded-[5px] border flex items-center justify-center shrink-0 transition ${
                          delPop.deleteFiles
                            ? "bg-[var(--danger)] border-[var(--danger)] text-white"
                            : "border-[var(--border)] bg-[var(--bg-surface)]/80"
                        }`}
                      >
                        {delPop.deleteFiles && <Check className="w-3 h-3 stroke-[3]" />}
                      </span>
                      <span className="min-w-0">
                        <span className="block text-[12px] font-medium text-[var(--text-primary)] leading-tight">
                          Dosyaları da sil
                        </span>
                        <span className="block text-[12px] text-[var(--text-muted)] leading-tight mt-0.5 truncate">
                          {sub}
                        </span>
                      </span>
                    </button>
                  );
                })()}

                <div className="mt-2.5 grid grid-cols-2 gap-1.5">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      closeDelPop();
                    }}
                    className="h-7 rounded-xl text-[12px] font-medium bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
                  >
                    İptal
                  </button>
                  <button
                    type="button"
                    data-testid="delete-confirm-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      const targetId = delPop.id;
                      const withFiles = Boolean(delPop.deleteFiles);
                      closeDelPop();
                      deleteSession(targetId, withFiles);
                    }}
                    className="h-7 rounded-xl text-[12px] font-semibold bg-[var(--danger)] text-white hover:brightness-110 transition cursor-pointer"
                  >
                    {delPop.deleteFiles ? "Hepsini Sil" : "Sil"}
                  </button>
                </div>
              </motion.div>
            )}
          </AnimatePresence>,
          document.body
        )}
    </>
  );
}
