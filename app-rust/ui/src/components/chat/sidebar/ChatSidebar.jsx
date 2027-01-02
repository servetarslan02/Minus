import React, { useEffect, useRef, useState } from "react";
import { motion } from 'framer-motion';
import { ChevronDown, PanelLeft, Settings } from 'lucide-react';
import { MinusLogo, StatusDot } from "../../common/ui.jsx";
import { SPRING_SNAPPY } from "../../common/MotionPrimitives.jsx";
import { SIDEBAR_PX } from "../../../utils/app/floatingDockLayout.js";
import { groupSessions } from "../../../utils/app/sessionGroups.js";
import { PanelButton } from "../../drawers/SidePanel.jsx";
import SessionRow from "./SessionRow.jsx";
import DeleteSessionPopover from "./DeleteSessionPopover.jsx";
import { useDeletePopover } from "./useDeletePopover.js";
import KaggleJobsWidget from "./KaggleJobsWidget.jsx";
import { SidebarList } from './SidebarList.jsx';
import { SidebarTop } from './SidebarTop.jsx';

/** Açılışta gösterilen, çalışmayan görüşme sayısı; düğme her basışta STEP kadarını ekler. */
export const FIRST = 14;
export const STEP = 50;
const STARS = 5;
export const FILTERS = [
  { id: "all", label: "Tümü" },
  { id: "starred", label: "Yıldızlı" },
  { id: "archived", label: "Arşiv" },
];

export default function ChatSidebar({ ctx }) {
  const renameEscRef = useRef(false);
  const { delPop, setDelPop, popoverRef, cancelRef, closeDelPop, openDelPopover } = useDeletePopover();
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

  const renderSessionRow = (s) => (
    <SessionRow
      key={s.id}
      {...{ s, sessionId, renamingId, renameDraft, setRenameDraft, renameEscRef, commitRenameSession, cancelRenameSession, openSession, isSessRunning, isSessUnread, archivedIds, toggleStarSession, startRenameSession, toggleArchiveSession, delPop, openDelPopover }}
    />
  );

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

        <SidebarTop
          {...{
            newChat, sbSearch, setSbSearch, filterPopRef, filterPopOpen, sbFilter, setFilterPopOpen,
            setSbFilter, filterCounts,
          }}
        />

        <SidebarList
          {...{
            delPop, closeDelPop, sbFilter, setSbFilter, runningSessions, renderSessionRow, idleGroups,
            moreStars, rest, count, setCount, visibleSessions, sbSearch,
          }}
        />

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

      <DeleteSessionPopover {...{ delPop, setDelPop, popoverRef, cancelRef, closeDelPop, deleteSession }} />
    </>
  );
}
