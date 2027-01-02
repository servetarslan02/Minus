import React, { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { ChevronRight, Menu as MenuIcon, RefreshCw, X } from "lucide-react";
import { useServerSwitches } from "../../hooks/engine/useServerSwitches.js";
import { useStudioCore } from "../../hooks/studio/useStudioCore.js";
import { useStudioKnowledge } from "../../hooks/studio/useStudioKnowledge.js";
import { findSettings, placeOf } from "../../utils/app/settingPlaces.js";
import { SPRING_SNAPPY } from "../common/MotionPrimitives.jsx";
import { MinusLogo, StatusDot } from "../common/ui.jsx";
import AppearancePage from "./system/AppearancePage.jsx";
import BackupsPage from "./system/BackupsPage.jsx";
import CharactersPage from "./agent/CharactersPage.jsx";
import CloudPage from "./system/CloudPage.jsx";
import ConsolePage from "./system/ConsolePage.jsx";
import DocumentsPage from "./documents/DocumentsPage.jsx";
import FilesPage from "./documents/FilesPage.jsx";
import GatewayPage from "./system/GatewayPage.jsx";
import LogsPage from "./system/LogsPage.jsx";
import MaintenancePage from "./system/MaintenancePage.jsx";
import McpPage from "./agent/McpPage.jsx";
import MemoryPage from "./memory/MemoryPage.jsx";
import ModelSettingsPage from "./models/ModelSettingsPage.jsx";
import ModelsPage from "./models/ModelsPage.jsx";
import NotesPage from "./documents/NotesPage.jsx";
import RemotePage from "./system/RemotePage.jsx";
import RulesPage from "./agent/RulesPage.jsx";
import SchedulePage from "./agent/SchedulePage.jsx";
import SkillsPage from "./agent/SkillsPage.jsx";
import { ActionSlot, IconButton, Nothing, SearchInput } from "./common/StudioPrimitives.jsx";
import TemplatesPage from "./agent/TemplatesPage.jsx";
import TodosPage from "./agent/TodosPage.jsx";
import ToolsPage from "./agent/ToolsPage.jsx";
import VoicePage from "./system/VoicePage.jsx";
import WebPage from "./system/WebPage.jsx";
import { ALL_TABS, TAB_GROUPS } from "./studioTabsConfig.js";

const PAGES = {
  models: ModelsPage, "model-settings": ModelSettingsPage, cloud: CloudPage,
  characters: CharactersPage, rules: RulesPage, skills: SkillsPage, memory: MemoryPage, templates: TemplatesPage, voice: VoicePage,
  notes: NotesPage, todos: TodosPage, documents: DocumentsPage, schedule: SchedulePage,
  tools: ToolsPage, mcp: McpPage, web: WebPage, gateway: GatewayPage, remote: RemotePage,
  appearance: AppearancePage, maintenance: MaintenancePage, backups: BackupsPage, files: FilesPage, console: ConsolePage, logs: LogsPage,
};

/** Aramadan gelinen satırı görünür yapıp kısa süre parlatır; satır veri gelince çizilir, o yüzden beklenir. */
function showSetting(id) {
  let tries = 0;
  const timer = setInterval(() => {
    const row = document.querySelector(`[data-testid="studio-modal"] [data-setting="${id}"]`);
    if (row) {
      row.scrollIntoView({ block: "center" });
      row.classList.add("setting-found");
      setTimeout(() => row.classList.remove("setting-found"), 1800);
    }
    if (row || ++tries > 30) clearInterval(timer);
  }, 100);
  return () => clearInterval(timer);
}

function Menu({ tab, go, status, open: shown }) {
  const [query, setQuery] = useState("");
  const navRef = useRef(null);
  const here = TAB_GROUPS.find((g) => g.items.some((x) => x.id === tab)).title;
  // Tek başlık açık durur; sayfa değişince onun başlığı açılır.
  const [group, setGroup] = useState(here);
  useEffect(() => setGroup(here), [here, tab, shown]);
  const hits = useMemo(() => findSettings(query, 14), [query]);
  useEffect(() => {
    if (query && navRef.current) navRef.current.scrollTop = 0;
  }, [query]);
  const searching = Boolean(query.trim());
  // Başka yerden açılan sayfanın adı da menüde görünsün.
  useEffect(() => {
    navRef.current?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  }, [tab, searching, shown]);
  const open = (place) => {
    setQuery("");
    go(place);
  };
  const running = [status?.services?.strata?.running && "Strata", status?.services?.llama?.running && "llama"].filter(Boolean);
  return (
    <aside id="settings-menu" data-open={shown || undefined} className="st-menu">
      <div className="h-[60px] px-[18px] shrink-0 flex items-center gap-2.5">
        <MinusLogo size={22} />
        <strong className="text-[15px] font-[620] tracking-[-0.01em]">Ayarlar</strong>
      </div>
      <div className="px-3 pb-2"><SearchInput className="st-nav-search" value={query} onChange={setQuery} placeholder="Ayar ara" onKeyDown={(e) => e.key === "Enter" && hits[0] && open(hits[0].place)} /></div>
      <nav ref={navRef} className="st-nav" aria-label="Ayarlar menüsü">
        {searching ? (
          <div>
            {hits.map((x) => <button key={`${x.place} ${x.label}`} type="button" className="st-found" onClick={() => open(x.place)}><span>{x.label}<small>{x.where}</small></span></button>)}
            {!hits.length && <Nothing>Bu adla bir ayar yok.</Nothing>}
          </div>
        ) : (
          TAB_GROUPS.map(({ title, icon: Icon, items }) => (
            <div key={title} className="st-group">
              <button type="button" className="st-group-btn" aria-expanded={group === title} data-here={here === title || undefined} onClick={() => setGroup(group === title ? "" : title)}>
                <Icon aria-hidden="true" />
                <span>{title}</span>
                <ChevronRight aria-hidden="true" />
              </button>
              {group === title && (
                <div className="st-group-items">
                  {items.map(({ id, label }) => <button key={id} type="button" aria-current={tab === id ? "page" : undefined} onClick={() => open(id)}><span>{label}</span></button>)}
                </div>
              )}
            </div>
          ))
        )}
      </nav>
      <div className="h-11 px-[18px] shrink-0 flex items-center gap-2.5 text-[12.5px] text-[var(--text-muted)]">
        <StatusDot state={running.length ? "on" : "off"} className="w-[7px] h-[7px]" />
        <span>{running.length ? `${running.join(" ve ")} açık` : "Motor kapalı"}</span>
      </div>
    </aside>
  );
}

export default function StudioModal({ open, initialTab, onClose, toast, askConfirm, onRefreshStatus, onPollStatus, onOpenCompare, onEffortChange, status, strataUpdate, theme, onThemeChange, autoSpeak, onToggleAutoSpeak, onInsertText }) {
  const [menuOpen, setMenuOpen] = useState(false); // yalnız dar pencerede
  const [place, setPlace] = useState(() => ({ ...placeOf(initialTab), visit: 0 }));
  const { tab, visit } = place;
  // Her geçiş yeni bir ziyarettir: aynı sayfanın başka bölümüne gidilince de sayfa oradan açılır.
  const go = (target, extra) => setPlace((old) => ({ ...placeOf(target), extra, visit: old.visit + 1 }));
  const [busyMap, setBusyMap] = useState({});
  const [tick, setTick] = useState(0);
  const [slot, setSlot] = useState(null);
  const setBusy = (key, val) => setBusyMap((prev) => ({ ...prev, [key]: val }));
  const isBusy = (key) => Boolean(busyMap[key]);

  const core = useStudioCore({ setBusy, toast, askConfirm, onRefreshStatus, onEffortChange });
  const kn = useStudioKnowledge({ setBusy, toast, confirmAction: core.confirmAction });
  const switches = useServerSwitches({ open, toast });
  const { toolsNs, toolsQ } = core;
  const { memQ, memCat, memArchived } = kn;
  const loadedTabsRef = useRef(new Set());
  const lastToolsFilterRef = useRef("|");
  const lastMemFilterRef = useRef("||");

  useEffect(() => {
    if (open && initialTab) setPlace((old) => ({ ...placeOf(initialTab), visit: old.visit + 1 }));
  }, [open, initialTab]);

  useEffect(() => {
    if (open && place.item) return showSetting(place.item);
  }, [open, place]);

  const LOADERS = {
    models: core.loadModels, "model-settings": core.loadModels,
    rules: core.loadConfig, web: core.loadConfig,
    tools: core.loadTools, mcp: core.loadTools,
    skills: kn.loadSkills, memory: kn.loadMemory, notes: kn.loadNotes, todos: kn.loadTodos, logs: kn.loadLogs,
  };
  const loadTab = useEffectEvent((name, announce) => LOADERS[name]?.(announce));
  const refreshStatusNow = useEffectEvent(() => onRefreshStatus?.());

  // Yalnız açılan sayfanın verisi okunur.
  useEffect(() => {
    if (!open) {
      // Kapanınca yazılanlar durur, listeler bir sonraki açılışta tazelenir.
      loadedTabsRef.current.clear();
      return;
    }
    if (loadedTabsRef.current.has(tab)) return;
    loadedTabsRef.current.add(tab);
    loadTab(tab);
  }, [open, tab]);

  // Süzgeç değişince kısa bir beklemeyle yenilenir; ilk açılışta ikinci kez istenmez.
  useEffect(() => {
    if (!open || tab !== "tools") return;
    const key = `${toolsNs}|${toolsQ}`;
    if (lastToolsFilterRef.current === key) return;
    lastToolsFilterRef.current = key;
    const t = setTimeout(() => loadTab("tools"), 150);
    return () => clearTimeout(t);
  }, [open, tab, toolsNs, toolsQ]);

  useEffect(() => {
    if (!open || tab !== "memory") return;
    const key = `${memCat}|${memQ}|${memArchived ? "arsiv" : ""}`;
    if (lastMemFilterRef.current === key) return;
    lastMemFilterRef.current = key;
    const t = setTimeout(() => loadTab("memory"), 300);
    return () => clearTimeout(t);
  }, [open, tab, memQ, memCat, memArchived]);

  useEffect(() => {
    if (open && tab === "models") refreshStatusNow();
  }, [open, tab]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (menuOpen) setMenuOpen(false);
      else onClose?.();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose, menuOpen]);

  useEffect(() => {
    if (!open) setMenuOpen(false);
  }, [open]);

  const refresh = async () => {
    setBusy("refresh", true);
    setTick((n) => n + 1);
    onRefreshStatus?.();
    await loadTab(tab, true);
    setBusy("refresh", false);
  };

  const meta = ALL_TABS.find((t) => t.id === tab);
  const Page = PAGES[tab];
  const pageProps = {
    ...core, ...kn, place, go, tick, toast, isBusy, switches, status, strataUpdate, theme, onThemeChange, autoSpeak, onToggleAutoSpeak,
    onInsertText, onClose, onOpenCompare, onPollStatus, onRefreshStatus,
    onActivated: onRefreshStatus, onReloadModels: core.loadModels, onReloadMemory: kn.loadMemory, onReload: core.loadTools,
  };

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          key="studio-modal-backdrop"
          data-testid="studio-modal"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16 }}
          onClick={onClose}
          className="fixed inset-0 z-[80] bg-black/65 backdrop-blur-sm flex items-center justify-center p-2.5 sm:p-4"
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="Ayarlar"
            initial={{ opacity: 0, scale: 0.965, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.975, y: 6 }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            className="st glass-modal relative w-full max-w-[1220px] h-[91vh] max-h-[860px] rounded-[14px] text-[var(--text-primary)] flex overflow-hidden"
          >
            <Menu tab={tab} go={(x) => { setMenuOpen(false); go(x); }} status={status} open={menuOpen} />
            {menuOpen && <div className="st-veil" onClick={() => setMenuOpen(false)} />}
            <div className="flex-1 min-w-0 flex flex-col bg-[var(--bg-canvas)] @container">
              <header className="st-head">
                <button type="button" className="st-menu-btn" aria-label="Ayarlar menüsü" aria-expanded={menuOpen} aria-controls="settings-menu" onClick={() => setMenuOpen(true)}><MenuIcon aria-hidden="true" /></button>
                <div className="st-title">
                  <h2>{meta.label}</h2>
                  <p>{meta.desc}</p>
                </div>
                <div ref={setSlot} className="st-acts st-slot" />
                <div className="st-acts">
                  <IconButton icon={RefreshCw} label="Yenile" busy={isBusy("refresh")} onClick={refresh} />
                  <IconButton icon={X} label="Kapat (Esc)" onClick={onClose} />
                </div>
              </header>
              <ActionSlot.Provider value={slot}>
                <div key={`${tab} ${visit}`} className="st-body">
                  <div className={`st-page ${meta.wide ? "is-wide" : ""}`}><Page {...pageProps} /></div>
                </div>
              </ActionSlot.Provider>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
