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
import { MinusLogo, StatusDot } from "../ui.jsx";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import { SIDEBAR_PX } from "../../utils/floatingDockLayout.js";
import { activityMs, groupSessions, shortAge } from "../../utils/sessionGroups.js";
import { PanelButton } from "../SidePanel.jsx";
import KaggleJobsWidget from "./KaggleJobsWidget.jsx";

/** Açılışta gösterilen, çalışmayan görüşme sayısı; düğme her basışta STEP kadarını ekler. */
const FIRST = 14;
const STEP = 50;
const STARS = 5;
const FILTERS = [
  { id: "all", label: "Tümü" },
  { id: "starred", label: "Yıldızlı" },
  { id: "archived", label: "Arşiv" },
];
const fullTime = (s) => new Date(activityMs(s)).toLocaleString("tr-TR", { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });

/** Dört noktalı çalışıyor işareti */
function WorkingDotsIcon() {
  return (
    <span className="inline-grid grid-cols-2 gap-[2.5px] shrink-0" title="Çalışıyor">
      <span className="w-[4px] h-[4px] rounded-full bg-[var(--text-secondary)] animate-pulse" />
      <span className="w-[4px] h-[4px] rounded-full bg-[var(--text-muted)] animate-pulse [animation-delay:150ms]" />
      <span className="w-[4px] h-[4px] rounded-full bg-[var(--text-muted)] animate-pulse [animation-delay:300ms]" />
      <span className="w-[4px] h-[4px] rounded-full bg-[var(--text-secondary)] animate-pulse [animation-delay:450ms]" />
    </span>
  );
}

export default function ChatSidebar({ ctx }) {
  const renameEscRef = useRef(false);
  const confirmDelReqRef = useRef(0);
  const popoverRef = useRef(null);
  const cancelRef = useRef(null);
  const [delPop, setDelPop] = useState(null);
  const [count, setCount] = useState(FIRST);
  const [filterPopOpen, setFilterPopOpen] = useState(false);
  const filterPopRef = useRef(null);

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
    toast,
    toggleArchiveSession,
    toggleStarSession,
    visibleSessions,
  } = ctx;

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
    cancelRef.current?.focus();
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
  // Çok yıldız son görüşmeleri aşağı itmesin: ana listede birkaçı durur, hepsi "Yıldızlı" süzgecindedir.
  const capStars = sbFilter === "all" && !sbSearch;
  const starred = capStars ? idleSessions.filter((s) => s.starred) : [];
  const rest = capStars ? idleSessions.filter((s) => !s.starred) : idleSessions;
  const moreStars = starred.length - STARS;
  const idleGroups = groupSessions([...starred.slice(0, STARS), ...rest.slice(0, count)]);

  const renderSessionRow = (s) => {
    const active = sessionId === s.id;
    const isRunning = isSessRunning(s);
    const isCompletedUnread = isSessUnread(s);
    const isRenaming = renamingId === s.id;
    const title = s.title || "Yeni görüşme";
    const age = shortAge(s);

    return (
      <div
        key={s.id}
        data-session-running={isRunning ? "true" : "false"}
        aria-current={active ? "page" : undefined}
        role={isRenaming ? undefined : "button"}
        tabIndex={isRenaming ? undefined : 0}
        title={isRenaming ? undefined : title}
        onKeyDown={(e) => {
          if (isRenaming || e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
          e.preventDefault();
          openSession(s.id);
        }}
        onClick={() => {
          if (!isRenaming) openSession(s.id);
        }}
        data-deleting={delPop?.id === s.id || undefined}
        className="sb-row group"
      >
        {isRenaming ? (
          <div
            className="flex items-center gap-1 flex-1 min-w-0"
            onClick={(e) => e.stopPropagation()}
          >
            <input
              autoFocus
              aria-label="Görüşmenin yeni adı"
              onFocus={(e) => e.target.select()}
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
            <span className="truncate flex-1 min-w-0 flex items-center gap-2">
              {Boolean(s.starred) && (
                <Star className="w-3 h-3 fill-current text-[var(--warning)] shrink-0" />
              )}
              <span className="truncate">{title}</span>
            </span>

            {isRunning ? (
              <span className="shrink-0 group-hover:hidden group-focus-within:hidden">
                <WorkingDotsIcon />
              </span>
            ) : isCompletedUnread ? (
              <span
                className="w-2 h-2 rounded-full bg-[var(--live)] shrink-0 group-hover:hidden group-focus-within:hidden"
                title="Yanıt hazır"
              />
            ) : age ? (
              <span
                className="text-[12px] tabular text-[var(--text-muted)] shrink-0 group-hover:hidden group-focus-within:hidden"
                title={`Son çalışma: ${fullTime(s)}`}
              >
                {age}
              </span>
            ) : null}

            <div
              className={`${
                delPop?.id === s.id ? "flex" : "hidden group-hover:flex group-focus-within:flex"
              } items-center gap-0.5 shrink-0`}
            >
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  toggleStarSession(s);
                }}
                className={`sb-act ${s.starred ? "!text-[var(--warning)]" : ""}`}
                aria-label={s.starred ? "Yıldızı kaldır" : "Yıldızla"}
                title={s.starred ? "Yıldızı kaldır" : "Yıldızla"}
              >
                <Star className={`w-3.5 h-3.5 ${s.starred ? "fill-current" : ""}`} />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  startRenameSession(s);
                }}
                className="sb-act"
                aria-label="Yeniden adlandır"
                title="Yeniden adlandır"
              >
                <Pencil className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  toggleArchiveSession?.(s);
                }}
                className="sb-act"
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
                className="sb-act"
                data-danger
                aria-label="Sohbeti sil"
                title="Sohbeti sil"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          </>
        )}
      </div>
    );
  };

  const filterCounts = { all: Math.max(0, sessions.length - archivedCount), starred: starredCount, archived: archivedCount };
  const shown = sbOpen || sbPeek;
  return (
    <>
      {sbPeek && <button type="button" aria-label="Kenar çubuğunu kapat" tabIndex={-1} className="fixed inset-0 z-30 bg-black/45" onClick={() => setSbOpen(false)} />}
      <motion.aside
        initial={false}
        animate={{
          width: shown ? SIDEBAR_PX : 0,
          opacity: shown ? 1 : 0,
        }}
        transition={SPRING_SNAPPY}
        aria-label="Görüşmeler"
        inert={!shown}
        className={`shrink-0 glass-sidebar flex flex-col overflow-hidden select-none ${
          sbPeek ? "fixed inset-y-0 left-0 z-40 !bg-[var(--bg-sidebar)] shadow-2xl" : "z-20"
        }`}
      >
        <div className="sb-head">
          <button type="button" onClick={() => openStudio("models")} title="Minus ayarları" className="sb-logo">
            <MinusLogo size={22} />
            <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)]" aria-hidden="true" />
          </button>
          <PanelButton icon={PanelLeft} label="Kenar çubuğunu gizle" className="ml-auto" onClick={() => setSbOpen(false)} />
        </div>

        <div className="sb-top">
          <button type="button" onClick={newChat} className="sb-new">
            <Plus className="w-4 h-4 shrink-0" aria-hidden="true" />
            <span>Yeni görüşme</span>
          </button>
          <div className="sb-find">
            <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
            <input
              data-testid="sidebar-search-input"
              aria-label="Görüşmelerde ara"
              value={sbSearch}
              onChange={(e) => setSbSearch(e.target.value)}
              onKeyDown={(e) => e.key === "Escape" && setSbSearch("")}
              placeholder="Görüşmelerde ara"
            />
            {sbSearch && <PanelButton icon={X} label="Aramayı temizle" className="!w-6 !h-6" iconClassName="!w-3.5 !h-3.5" onClick={() => setSbSearch("")} />}
            <div ref={filterPopRef} className="relative">
              <PanelButton
                icon={SlidersHorizontal}
                label="Görüşmeleri süz"
                data-testid="sidebar-filter-btn"
                aria-expanded={filterPopOpen}
                active={sbFilter !== "all" || filterPopOpen}
                className="!w-7 !h-7"
                iconClassName="!w-3.5 !h-3.5"
                onClick={() => setFilterPopOpen((v) => !v)}
              />
              <AnimatePresence>
                {filterPopOpen && (
                  <motion.div
                    data-testid="sidebar-filter-popover"
                    initial={{ opacity: 0, y: -4 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -3 }}
                    transition={{ duration: 0.12 }}
                    className="panel-menu absolute right-0 top-9 w-[184px]"
                  >
                    {FILTERS.map((opt) => (
                      <button
                        key={opt.id}
                        type="button"
                        aria-pressed={sbFilter === opt.id}
                        onClick={() => {
                          setSbFilter(opt.id);
                          setFilterPopOpen(false);
                        }}
                        className="panel-menu-item w-full text-left hover:bg-[var(--bg-hover)]"
                      >
                        <span className="w-3.5 shrink-0">{sbFilter === opt.id && <Check className="w-3.5 h-3.5 text-[var(--accent-text)]" aria-hidden="true" />}</span>
                        <span className="flex-1">{opt.label}</span>
                        <span className="text-[12px] tabular text-[var(--text-muted)]">{filterCounts[opt.id]}</span>
                      </button>
                    ))}
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
          </div>
        </div>

        <div onScroll={delPop ? closeDelPop : undefined} className="sb-list">
          {sbFilter !== "all" && (
            <div className="sb-filtered">
              <span>{sbFilter === "starred" ? "Yalnız yıldızlılar" : "Yalnız arşiv"}</span>
              <button type="button" onClick={() => setSbFilter("all")}>Tümünü göster</button>
            </div>
          )}

          {runningSessions.length > 0 && (
            <section aria-label="Çalışıyor">
              <h3>Çalışıyor</h3>
              {runningSessions.map((s) => renderSessionRow(s))}
            </section>
          )}

          {idleGroups.map(([name, items]) => (
            <section key={name} aria-label={name}>
              <h3>{name}</h3>
              {items.map((s) => renderSessionRow(s))}
              {name === "Yıldızlı" && moreStars > 0 && (
                <button type="button" onClick={() => setSbFilter("starred")} className="sb-more">{moreStars} yıldızlı daha</button>
              )}
            </section>
          ))}
          {(rest.length > count || count > FIRST) && (
            <button type="button" onClick={() => setCount((n) => (rest.length > n ? n + STEP : FIRST))} className="sb-more">
              {rest.length > count ? `${Math.min(STEP, rest.length - count)} görüşme daha` : "Daha az göster"}
            </button>
          )}
          {visibleSessions.length === 0 && (
            <p className="sb-empty">
              {sbSearch ? "Eşleşen görüşme yok." : sbFilter === "archived" ? "Arşivde görüşme yok." : sbFilter === "starred" ? "Yıldızlı görüşme yok." : "Henüz görüşme yok."}
            </p>
          )}
        </div>

        <KaggleJobsWidget toast={toast} />

        <div className="sb-foot">
          <button type="button" data-testid="sidebar-settings-btn" onClick={() => openStudio("models")} title="Ayarlar (Ctrl+K)">
            <Settings className="w-4 h-4 shrink-0 text-[var(--text-secondary)]" aria-hidden="true" />
            <span>Ayarlar</span>
            <span className="sb-engine">
              <StatusDot state={modelReady ? "on" : "warn"} className="w-1.5 h-1.5 shrink-0" />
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
                className="rounded-2xl border border-[var(--border)] bg-[var(--bg-elevated)] shadow-[var(--shadow-popover)] p-3.5 text-[12px]"
              >
                <div className="text-[12px] font-semibold text-[var(--text-primary)] truncate">
                  {delPop.title}
                </div>
                <div className="text-[11px] text-[var(--text-muted)] mt-0.5">
                  Bu görüşme silinsin mi?
                </div>

                {(() => {
                  const kb =
                    delPop.totalBytes > 0
                      ? Math.max(1, Math.round(delPop.totalBytes / 1024))
                      : 0;
                  const sub = delPop.checking
                    ? "Klasöre bakılıyor"
                    : delPop.fileCount > 0
                      ? `${delPop.fileCount} dosya, ${kb} KB`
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
                        <span className="block text-[11px] font-medium text-[var(--text-primary)] leading-tight">
                          Dosyaları da sil
                        </span>
                        <span className="block text-[11px] text-[var(--text-muted)] leading-tight mt-0.5 truncate">
                          {sub}
                        </span>
                      </span>
                    </button>
                  );
                })()}

                <div className="mt-2.5 grid grid-cols-2 gap-1.5">
                  <button
                    ref={cancelRef}
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      closeDelPop();
                    }}
                    className="h-7 rounded-xl text-[11.5px] font-medium bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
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
                    className="h-7 rounded-xl text-[11.5px] font-semibold bg-[var(--danger)] text-white hover:brightness-110 transition cursor-pointer"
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
