import { TAB_GROUPS, ALL_TABS } from "./studio/studioTabsConfig.js";
import { useStudioCore } from "../hooks/useStudioCore.js";
import { useStudioKnowledge } from "../hooks/useStudioKnowledge.js";
import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { X, RefreshCw, Columns2 } from "lucide-react";
import { MinusLogo, StatusDot, Button } from "./ui.jsx";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";
import V4HubPanel from "./v4/V4HubPanel.jsx";
import ModelsTab from "./studio/ModelsTab.jsx";
import AgentTab from "./studio/AgentTab.jsx";
import ToolsTab from "./studio/ToolsTab.jsx";
import SkillsTab from "./studio/SkillsTab.jsx";
import MemoryTab from "./studio/MemoryTab.jsx";
import NotesTab from "./studio/NotesTab.jsx";
import SystemTab from "./studio/SystemTab.jsx";


export default function StudioModal({ open, initialTab, onClose, toast, askConfirm, onRefreshStatus, onOpenCompare, onEffortChange, status, strataUpdate }) {
  const [tab, setTab] = useState(initialTab || "models");
  const [hoveredTab, setHoveredTab] = useState(null);
  const [busyMap, setBusyMap] = useState({});
  const [v4RefreshKey, setV4RefreshKey] = useState(0);

  const setBusy = (key, val) => setBusyMap((prev) => ({ ...prev, [key]: val }));
  const isBusy = (key) => Boolean(busyMap[key]);

  const core = useStudioCore({ tab, setBusy, toast, askConfirm, onRefreshStatus, onEffortChange });
  const kn = useStudioKnowledge({ setBusy, toast, confirmAction: core.confirmAction });
  const {
    modelsData, selectedModel, modelForm, setModelForm, iniRaw, setIniRaw,
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar,
    toolsData, toolsNs, setToolsNs, toolsQ, setToolsQ, selectedTool, setSelectedTool,
    toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
    loadModels, selectModelForEdit, saveModelConfig, saveIniRaw, svcAction,
    loadConfig, saveConfig, loadTools, runTool, fetchSelectedToolSchema,
    saveMcp, toggleMcpEnabled, deleteMcp, bulkDeleteMcps,
  } = core;
  const {
    skills, selectedSkill, setSelectedSkill, skillContent, setSkillContent,
    selectedSkills, setSelectedSkills, creatingSkill, setCreatingSkill,
    newSkillForm, setNewSkillForm,
    memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat, memArchived, setMemArchived,
    selectedMems, setSelectedMems, newMem, setNewMem,
    notes, noteName, setNoteName, noteContent, setNoteContent,
    todosData, newTodoText, setNewTodoText,
    psCmd, setPsCmd, psOut,
    logs, logName, logQ, setLogQ, logContent,
    loadSkills, createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
    loadMemory, addMemory, delMemory, archiveMemory, bulkDeleteMems, backupMemory, pruneMemory,
    savedNote, newNote, loadNotes, openNote, noteVersions, openNoteVersion, saveNote, deleteNote, loadTodos, addTodo, toggleTodo,
    loadLogs, openLog, runPs, runQuickAction,
  } = kn;
  const loadedTabsRef = useRef(new Set());
  const lastToolsFilterRef = useRef("|");
  const lastMemFilterRef = useRef("||");

  useEffect(() => {
    if (open && initialTab) setTab(initialTab);
  }, [open, initialTab]);

  const loadTab = useEffectEvent((name) => {
    if (name === "models") loadModels();
    else if (name === "agent") loadConfig();
    else if (name === "tools") loadTools();
    else if (name === "skills") loadSkills();
    else if (name === "memory") loadMemory();
    else if (name === "notes") {
      loadNotes();
      loadTodos();
    } else if (name === "system") {
      loadLogs();
    }
  });
  const refreshStatusNow = useEffectEvent(() => onRefreshStatus?.());

  // GPU/CPU dostu tembel sekme yükleme: yalnızca açılan aktif sekmenin verisini çeker (9 eşzamanlı API fırtınası yok)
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

  // Arama/filtre değişince kısa debounce ile yenile (ilk açılışta çift istek atma, ilk filtreyi kaçırma)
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
    if (!open || tab !== "models") return;
    refreshStatusNow();
  }, [open, tab]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e) => {
      if (e.key === "Escape") onClose?.();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const tabCounts = {
    models: (modelsData?.models || []).length || undefined,
    tools: (toolsData?.tools || []).length || undefined,
    skills: skills.length || undefined,
    memory: memData?.stats?.memory_items ?? (memList.length || undefined),
    notes: notes.length || undefined,
    system: logs.length || undefined,
  };

  const activeTabMeta = ALL_TABS.find((t) => t.id === tab);
  const llamaUp = status?.services?.llama?.running;
  const strataUp = status?.services?.strata?.running;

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
            aria-label="Minus Stüdyo Ayarları"
            initial={{ opacity: 0, scale: 0.965, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.975, y: 6 }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            className="glass-modal w-full max-w-[1220px] h-[91vh] max-h-[860px] rounded-[14px] text-[var(--text-primary)] flex overflow-hidden"
          >
        {/* LEFT NAV SIDEBAR — Saf Antigravity Obsidian */}
        <aside className="w-[228px] shrink-0 bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)] flex flex-col select-none">
          <div className="h-[52px] px-4 flex items-center gap-2.5 border-b border-[var(--border-subtle)] shrink-0">
            <MinusLogo size={24} className="rounded-[7px] shrink-0" />
            <div className="min-w-0">
              <div className="text-[13.5px] font-semibold leading-snug truncate text-[var(--text-primary)]">
                Ayarlar
              </div>
              <div className="text-[11px] text-[var(--text-muted)] leading-tight truncate">
                Minus Stüdyo
              </div>
            </div>
          </div>

          <nav
            className="flex-1 overflow-y-auto px-2 py-3 space-y-4"
            onMouseLeave={() => setHoveredTab(null)}
          >
            {TAB_GROUPS.map((group) => (
              <div key={group.title} className="space-y-0.5">
                <div className="px-2.5 pb-1 text-[10.5px] font-medium text-[var(--text-muted)]">
                  {group.title}
                </div>
                {group.items.map((t) => {
                  const Icon = t.icon;
                  const active = tab === t.id;
                  const isHovered = hoveredTab === t.id;
                  const showPill = hoveredTab ? isHovered : active;
                  const cnt = tabCounts[t.id];
                  return (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => setTab(t.id)}
                      onMouseEnter={() => setHoveredTab(t.id)}
                      className={`relative w-full flex items-center gap-2.5 px-2.5 py-[7px] rounded-[9px] text-[13px] font-medium transition-colors cursor-pointer ${
                        active || isHovered
                          ? "text-[var(--text-primary)]"
                          : "text-[var(--text-secondary)]"
                      }`}
                    >
                      {showPill && (
                        <motion.span
                          layoutId="studio-nav-pill"
                          transition={{ type: "spring", stiffness: 520, damping: 36, mass: 0.65 }}
                          className={`absolute inset-0 rounded-[9px] border pointer-events-none ${
                            active && !isHovered
                              ? "bg-[var(--bg-elevated)] border-[var(--border)] shadow-[0_2px_8px_rgba(0,0,0,0.14),inset_0_1px_0_rgba(255,255,255,0.08)]"
                              : "bg-[var(--bg-elevated)]/85 border-[var(--border-subtle)] shadow-[0_2px_10px_rgba(0,0,0,0.16),inset_0_1px_0_rgba(255,255,255,0.07)]"
                          }`}
                        />
                      )}
                      <Icon
                        className={`relative z-10 w-4 h-4 shrink-0 transition-colors ${
                          active || isHovered ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]"
                        }`}
                      />
                      <span className="relative z-10 flex-1 text-left truncate">{t.label}</span>
                      {cnt !== undefined && (
                        <span
                          className={`relative z-10 text-[10.5px] font-mono tabular px-1.5 py-0.5 rounded-full transition-colors ${
                            active
                              ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                              : "bg-[var(--bg-hover)] text-[var(--text-muted)]"
                          }`}
                        >
                          {cnt}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            ))}
          </nav>

          {/* Live Service Status Footer */}
          <div className="px-4 py-3 border-t border-[var(--border-subtle)] space-y-1.5 text-[11.5px] shrink-0">
            {[
              { label: "llama-server", up: llamaUp },
              { label: "Strata", up: strataUp },
            ].map((svc) => (
              <div key={svc.label} className="flex items-center justify-between text-[var(--text-secondary)]">
                <span className="flex items-center gap-2">
                  <StatusDot state={svc.up ? "on" : "off"} className="w-1.5 h-1.5" />
                  {svc.label}
                </span>
                <span
                  className={`font-mono text-[10.5px] ${
                    svc.up ? "text-[#3fb950]" : "text-[var(--text-muted)]"
                  }`}
                >
                  {svc.up ? "Açık" : "Kapalı"}
                </span>
              </div>
            ))}
          </div>
        </aside>

        {/* MAIN CONTENT */}
        <div className="flex-1 min-w-0 flex flex-col bg-[var(--bg-canvas)]">
          <header className="h-[52px] px-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0 bg-[var(--bg-sidebar)]">
            <div className="min-w-0">
              <h2 className="text-[14px] font-semibold truncate leading-tight text-[var(--text-primary)]">
                {activeTabMeta?.label}
              </h2>
              <p className="text-[11px] text-[var(--text-muted)] truncate mt-0.5 leading-tight">
                {activeTabMeta?.desc}
              </p>
            </div>
                <div className="flex items-center gap-2 shrink-0">
                  {tab === "models" && onOpenCompare && (
                    <Button
                      size="sm"
                      variant="secondary"
                      className="!h-8 !rounded-xl"
                      onClick={onOpenCompare}
                      data-testid="open-compare-btn"
                      title="İki modeli yan yana karşılaştır (Arena)"
                    >
                      <Columns2 className="w-3.5 h-3.5" />
                      Karşılaştır
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="secondary"
                    className="!h-8 !rounded-xl"
                    onClick={() => {
                      if (tab === "models") loadModels(true);
                      else if (tab === "v4hub") {
                        setV4RefreshKey((k) => k + 1);
                        toast("v4 Hub verileri yenilendi.");
                      } else if (tab === "agent") loadConfig(true);
                      else if (tab === "tools") loadTools(true);
                      else if (tab === "skills") loadSkills(true);
                      else if (tab === "memory") loadMemory(true);
                      else if (tab === "notes") {
                        loadNotes(true);
                        loadTodos();
                      } else if (tab === "system") {
                        loadLogs(true);
                      }
                      onRefreshStatus?.();
                    }}
                  >
                    <RefreshCw
                      className={`w-3.5 h-3.5 ${
                        isBusy(tab) || isBusy("logs") ? "animate-spin" : ""
                      }`}
                    />
                    Tara / Yenile
                  </Button>
                  <button
                    type="button"
                    onClick={onClose}
                    className="glass-btn w-8 h-8 rounded-xl flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
                    title="Kapat (Esc)"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>
              </header>

              <div className="@container flex-1 min-h-0 flex flex-col overflow-y-auto p-4">
                  {tab === "models" && (
                    <ModelsTab
                      status={status}
                      modelsData={modelsData}
                      selectedModel={selectedModel}
                      modelForm={modelForm}
                      setModelForm={setModelForm}
                      selectModelForEdit={selectModelForEdit}
                      iniRaw={iniRaw}
                      setIniRaw={setIniRaw}
                      saveModelConfig={saveModelConfig}
                      saveIniRaw={saveIniRaw}
                      svcAction={svcAction}
                      isBusy={isBusy}
                      toast={toast}
                      onRefreshStatus={onRefreshStatus}
                      onReloadModels={loadModels}
                      strataUpdate={strataUpdate}
                    />
                  )}

                  {tab === "v4hub" && (
                    <div className="flex-1 min-h-0 flex flex-col">
                      <V4HubPanel toast={toast} refreshKey={v4RefreshKey} />
                    </div>
                  )}

                  {tab === "agent" && (
                    <AgentTab
                      kurallar={kurallar}
                      setKurallar={setKurallar}
                      yamlRaw={yamlRaw}
                      setYamlRaw={setYamlRaw}
                      tarayiciAyar={tarayiciAyar}
                      setTarayiciAyar={setTarayiciAyar}
                      saveConfig={saveConfig}
                      isBusy={isBusy}
                    />
                  )}

                  {tab === "tools" && (
                    <ToolsTab
                      toolsData={toolsData}
                      toolsNs={toolsNs}
                      setToolsNs={setToolsNs}
                      toolsQ={toolsQ}
                      setToolsQ={setToolsQ}
                      selectedTool={selectedTool}
                      setSelectedTool={setSelectedTool}
                      toolArgsJson={toolArgsJson}
                      setToolArgsJson={setToolArgsJson}
                      toolRunOut={toolRunOut}
                      setToolRunOut={setToolRunOut}
                      runTool={runTool}
                      fetchSelectedToolSchema={fetchSelectedToolSchema}
                      mcps={mcps}
                      selectedMcps={selectedMcps}
                      setSelectedMcps={setSelectedMcps}
                      mcpForm={mcpForm}
                      setMcpForm={setMcpForm}
                      saveMcp={saveMcp}
                      toggleMcpEnabled={toggleMcpEnabled}
                      deleteMcp={deleteMcp}
                      bulkDeleteMcps={bulkDeleteMcps}
                      isBusy={isBusy}
                      toast={toast}
                    />
                  )}

                  {tab === "skills" && (
                    <SkillsTab
                      skills={skills}
                      selectedSkill={selectedSkill}
                      setSelectedSkill={setSelectedSkill}
                      skillContent={skillContent}
                      setSkillContent={setSkillContent}
                      selectedSkills={selectedSkills}
                      setSelectedSkills={setSelectedSkills}
                      creatingSkill={creatingSkill}
                      setCreatingSkill={setCreatingSkill}
                      newSkillForm={newSkillForm}
                      setNewSkillForm={setNewSkillForm}
                      createSkill={createSkill}
                      confirmAction={core.confirmAction}
                      saveSkill={saveSkill}
                      deleteSkill={deleteSkill}
                      bulkDeleteSkills={bulkDeleteSkills}
                      isBusy={isBusy}
                    />
                  )}

                  {tab === "memory" && (
                    <MemoryTab
                      memData={memData}
                      memList={memList}
                      memCategories={memCategories}
                      memQ={memQ}
                      setMemQ={setMemQ}
                      memCat={memCat}
                      setMemCat={setMemCat}
                      memArchived={memArchived}
                      setMemArchived={setMemArchived}
                      selectedMems={selectedMems}
                      setSelectedMems={setSelectedMems}
                      newMem={newMem}
                      setNewMem={setNewMem}
                      addMemory={addMemory}
                      delMemory={delMemory}
                      archiveMemory={archiveMemory}
                      bulkDeleteMems={bulkDeleteMems}
                      backupMemory={backupMemory}
                      pruneMemory={pruneMemory}
                      onReloadMemory={loadMemory}
                      toast={toast}
                      isBusy={isBusy}
                    />
                  )}

                  {tab === "notes" && (
                    <NotesTab
                      notes={notes}
                      noteName={noteName}
                      setNoteName={setNoteName}
                      noteContent={noteContent}
                      setNoteContent={setNoteContent}
                      openNote={openNote}
                      noteVersions={noteVersions}
                      openNoteVersion={openNoteVersion}
                      saveNote={saveNote}
                      savedNote={savedNote}
                      newNote={newNote}
                      deleteNote={deleteNote}
                      todosData={todosData}
                      newTodoText={newTodoText}
                      setNewTodoText={setNewTodoText}
                      addTodo={addTodo}
                      toggleTodo={toggleTodo}
                      isBusy={isBusy}
                    />
                  )}

                  {tab === "system" && (
                    <SystemTab
                      psCmd={psCmd}
                      setPsCmd={setPsCmd}
                      psOut={psOut}
                      runPs={runPs}
                      runQuickAction={runQuickAction}
                      logs={logs}
                      logName={logName}
                      logQ={logQ}
                      setLogQ={setLogQ}
                      logContent={logContent}
                      openLog={openLog}
                      isBusy={isBusy}
                    />
                  )}
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
