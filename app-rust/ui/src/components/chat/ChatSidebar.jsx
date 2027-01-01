import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "framer-motion";
import { Archive, ArchiveRestore, Check, ListFilter, PanelLeft, Pencil, Plus, Search, Settings, Star, Trash2, X } from "lucide-react";
import { api } from "../../api.js";
import { MinusLogo, Mark } from "../ui.jsx";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import { SIDEBAR_PX } from "../../utils/floatingDockLayout.js";
import { activityMs, groupSessions, shortAge } from "../../utils/sessionGroups.js";
import KaggleJobsWidget from "./KaggleJobsWidget.jsx";

/** Açılışta gösterilen, çalışmayan görüşme sayısı; düğme her basışta bu kadarını ekler. */
const FIRST = 14;
const STEP = 50;
const STARS = 5;
const EMPTY = { archived: "Arşivlenmiş görüşme yok", starred: "Henüz yıldızlı görüşme yok", all: "Henüz görüşme yok" };
const fullTime = (s) => new Date(activityMs(s)).toLocaleString("tr-TR", { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });

function RenameField({ value, onChange, onSave, onCancel }) {
  const done = useRef(false);
  const finish = (fn) => {
    if (done.current) return;
    done.current = true;
    fn();
  };
  return (
    <input
      autoFocus
      aria-label="Görüşmenin yeni adı"
      value={value}
      onFocus={(e) => e.target.select()}
      onChange={(e) => onChange(e.target.value)}
      onKeyDown={(e) => {
        if (e.key !== "Enter" && e.key !== "Escape") return;
        e.preventDefault();
        finish(e.key === "Enter" ? onSave : onCancel);
      }}
      onBlur={() => finish(onSave)}
      className="w-full min-w-0 h-6 bg-[var(--bg-field)] border border-[var(--accent)] rounded-md px-2 text-[13px] font-normal text-[var(--text-primary)] outline-none"
    />
  );
}

export default function ChatSidebar({ ctx }) {
  const { activeEngineLabel, modelReady, archivedCount = 0, archivedIds = [], cancelRenameSession, commitRenameSession, completedUnreadIds = [], deleteSession, newChat, openSession, openStudio, renameDraft, renamingId, runningSessionIds = [], sbFilter, sbOpen, sbPeek, sbSearch, sessionId, sessions = [], setRenameDraft, setSbFilter, setSbOpen, setSbSearch, starredCount = 0, startRenameSession, streaming, toast, toggleArchiveSession, toggleStarSession, visibleSessions } = ctx;
  const confirmDelReqRef = useRef(0);
  const popoverRef = useRef(null);
  const cancelRef = useRef(null);
  const [delPop, setDelPop] = useState(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [count, setCount] = useState(FIRST);
  const searching = searchOpen || Boolean(sbSearch);
  const closeSearch = () => {
    setSbSearch("");
    setSearchOpen(false);
  };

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

  const isRunning = (s) => Boolean(s.running) || runningSessionIds.includes(s.id) || (sessionId === s.id && Boolean(streaming));
  const isUnread = (s) => !isRunning(s) && sessionId !== s.id && completedUnreadIds.includes(s.id);
  const busy = visibleSessions.filter((s) => isRunning(s) || isUnread(s));
  const idle = visibleSessions.filter((s) => !busy.includes(s));
  // Çok yıldız son görüşmeleri aşağı itmesin: ana listede birkaçı durur, hepsi "Yıldızlı" süzgecindedir.
  const capStars = sbFilter === "all" && !sbSearch;
  const starred = capStars ? idle.filter((s) => s.starred) : [];
  const rest = capStars ? idle.filter((s) => !s.starred) : idle;
  const moreStars = starred.length - STARS;
  const groups = [...(busy.length ? [["Çalışıyor", busy]] : []), ...groupSessions([...starred.slice(0, STARS), ...rest.slice(0, count)])];

  const row = (s) => {
    const active = sessionId === s.id;
    const archived = archivedIds.includes(s.id);
    const title = s.title || "Yeni görüşme";
    return (
      <li key={s.id} id={`oturum-${s.id}`} className="sb-row" data-active={active || undefined} data-deleting={delPop?.id === s.id || undefined} data-session-running={isRunning(s) ? "true" : "false"}>
        {renamingId === s.id ? (
          <RenameField value={renameDraft} onChange={setRenameDraft} onSave={() => commitRenameSession(s)} onCancel={cancelRenameSession} />
        ) : (
          <>
            <button type="button" className="sb-open" aria-current={active ? "page" : undefined} title={title} onClick={() => openSession(s.id)}>
              <span className="truncate">{title}</span>
            </button>
            <div className="sb-side">
              <PanelMenu
                label={`${title}: seçenekler`}
                items={[
                  { id: "star", label: s.starred ? "Yıldızı kaldır" : "Yıldızla", icon: Star, onSelect: () => toggleStarSession(s) },
                  { id: "rename", label: "Yeniden adlandır", icon: Pencil, onSelect: () => setTimeout(() => startRenameSession(s), 0) },
                  { id: "archive", label: archived ? "Arşivden çıkar" : "Arşivle", icon: archived ? ArchiveRestore : Archive, onSelect: () => toggleArchiveSession?.(s) },
                  null,
                  { id: "delete", label: "Sil", icon: Trash2, danger: true, onSelect: () => setTimeout(() => openDelPopover(s, document.getElementById(`oturum-${s.id}`)), 0) },
                ]}
              />
              <span className="sb-state">
                {isRunning(s) ? (
                  <Mark state="on" busy label="Çalışıyor" />
                ) : isUnread(s) ? (
                  <Mark state="info" label="Yanıt hazır" />
                ) : (
                  <span className="sb-age" title={activityMs(s) ? `Son çalışma: ${fullTime(s)}` : undefined}>{shortAge(s)}</span>
                )}
              </span>
            </div>
          </>
        )}
      </li>
    );
  };

  const shown = sbOpen || sbPeek;
  const filters = [
    { id: "all", label: "Tümü", count: Math.max(0, sessions.length - archivedCount) },
    { id: "starred", label: "Yıldızlı", count: starredCount },
    { id: "archived", label: "Arşiv", count: archivedCount },
  ];
  return (
    <>
      {sbPeek && <button type="button" aria-label="Kenar çubuğunu kapat" tabIndex={-1} className="fixed inset-0 z-30 bg-black/45" onClick={() => setSbOpen(false)} />}
      <motion.aside
        initial={false}
        animate={{ width: shown ? SIDEBAR_PX : 0, opacity: shown ? 1 : 0 }}
        transition={SPRING_SNAPPY}
        aria-label="Görüşmeler"
        inert={!shown}
        className={`shrink-0 glass-sidebar flex flex-col overflow-hidden select-none ${sbPeek ? "fixed inset-y-0 left-0 z-40 !bg-[var(--bg-sidebar)] shadow-2xl" : "z-20"}`}
      >
        <div className="h-[46px] pl-3 pr-2.5 flex items-center justify-between shrink-0">
          <span className="inline-flex items-center gap-2 text-[14px] font-semibold text-[var(--text-primary)]">
            <MinusLogo size={22} />
            Minus
          </span>
          <PanelButton icon={PanelLeft} label="Kenar çubuğunu gizle" onClick={() => setSbOpen(false)} />
        </div>

        <div className="px-2.5 pb-2 shrink-0">
          <button type="button" onClick={newChat} className="sb-new">
            <Plus className="w-4 h-4 opacity-85 shrink-0" aria-hidden="true" />
            Yeni görüşme
          </button>
        </div>

        <div className="px-2.5 h-8 flex items-center gap-1 shrink-0">
          {searching ? (
            <div className="sb-search">
              <Search className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <input
                autoFocus
                aria-label="Görüşmelerde ara"
                placeholder="Görüşmelerde ara"
                value={sbSearch}
                onChange={(e) => setSbSearch(e.target.value)}
                onBlur={() => !sbSearch && setSearchOpen(false)}
                onKeyDown={(e) => {
                  if (e.key !== "Escape") return;
                  e.preventDefault();
                  closeSearch();
                }}
              />
              <PanelButton icon={X} label="Aramayı kapat" iconClassName="!w-3 !h-3" onClick={closeSearch} />
            </div>
          ) : (
            <>
              <h2 className="flex-1 min-w-0 pl-2.5 text-[12.5px] font-medium text-[var(--text-secondary)] truncate">
                {sbFilter === "starred" ? "Yıldızlı görüşmeler" : sbFilter === "archived" ? "Arşiv" : "Görüşmeler"}
              </h2>
              <PanelButton icon={Search} label="Görüşmelerde ara" data-testid="sidebar-search-btn" iconClassName="!w-3.5 !h-3.5" onClick={() => setSearchOpen(true)} />
            </>
          )}
          <PanelMenu label="Görüşmeleri süz" icon={ListFilter} active={sbFilter !== "all"} items={filters.map((f) => ({ id: f.id, label: f.label, hint: f.count, checked: sbFilter === f.id, onSelect: () => setSbFilter(f.id) }))} />
        </div>

        <div onScroll={delPop ? closeDelPop : undefined} className="flex-1 overflow-y-auto px-2 pb-2">
          {groups.map(([name, items]) => (
            <section key={name} aria-label={name}>
              {(groups.length > 1 || name !== "Bugün") && !(sbFilter === "starred" && name === "Yıldızlı") && <h3 className="sb-head">{name}</h3>}
              <ul className="space-y-px">{items.map(row)}</ul>
              {name === "Yıldızlı" && moreStars > 0 && <button type="button" className="sb-more" onClick={() => setSbFilter("starred")}>{moreStars} yıldızlı daha</button>}
            </section>
          ))}
          {!groups.length && <p className="px-2.5 py-3 text-[12.5px] text-[var(--text-muted)]">{sbSearch ? "Eşleşen görüşme yok" : EMPTY[sbFilter] || EMPTY.all}</p>}
          {rest.length > count && <button type="button" className="sb-more" onClick={() => setCount((n) => n + STEP)}>{Math.min(STEP, rest.length - count)} görüşme daha</button>}
          {count > FIRST && rest.length > FIRST && <button type="button" className="sb-more" onClick={() => setCount(FIRST)}>Daha az göster</button>}
        </div>

        <KaggleJobsWidget toast={toast} />

        <div className="px-2 pb-2 pt-1 shrink-0">
          <button type="button" data-testid="sidebar-settings-btn" onClick={() => openStudio("models")} className="sb-settings" title="Ayarlar (Ctrl+K)">
            <span className="inline-flex items-center gap-2.5">
              <Settings className="w-4 h-4 text-[var(--text-secondary)] shrink-0" aria-hidden="true" />
              Ayarlar
            </span>
            <span className="inline-flex items-center gap-1.5 min-w-0 text-[12px] font-normal text-[var(--text-muted)]">
              <Mark state={modelReady ? "on" : "wait"} />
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
                className="rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-popover)] shadow-[var(--shadow-popover)] p-3 text-[12px]"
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
                    ? "Klasöre bakılıyor"
                    : delPop.fileCount > 0
                      ? `${delPop.fileCount} dosya, ${kb} KB`
                      : delPop.exists
                        ? "Klasör boş"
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
                    ref={cancelRef}
                    className="h-7 rounded-xl text-[12px] font-medium bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
                  >
                    Vazgeç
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
