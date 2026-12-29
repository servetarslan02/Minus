import { TAB_GROUPS, ALL_TABS } from "./studio/studioTabsConfig.js";
import { useStudioCore } from "../hooks/useStudioCore.js";
import { useStudioKnowledge } from "../hooks/useStudioKnowledge.js";
import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { EASE_OUT_EXPO, SPRING_SNAPPY } from "./MotionPrimitives.jsx";
import { X, RefreshCw, Columns2 } from "lucide-react";
import { MinusLogo, StatusDot, Button } from "./ui.jsx";
import V4HubPanel from "./v4/V4HubPanel.jsx";
import ModelsTab from "./studio/ModelsTab.jsx";
import AgentTab from "./studio/AgentTab.jsx";
import ToolsTab from "./studio/ToolsTab.jsx";
import SkillsTab from "./studio/SkillsTab.jsx";
import MemoryTab from "./studio/MemoryTab.jsx";
import NotesTab from "./studio/NotesTab.jsx";
import SystemTab from "./studio/SystemTab.jsx";


export default function StudioModal({ open, initialTab, onClose, toast, askConfirm, onRefreshStatus, onOpenCompare, onEffortChange, status }) {
  const [tab, setTab] = useState(initialTab || "models");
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
    memData, memList, memCategories, memQ, setMemQ, memCat, setMemCat,
    selectedMems, setSelectedMems, newMem, setNewMem,
    notes, noteName, setNoteName, noteContent, setNoteContent,
    todosData, newTodoText, setNewTodoText,
    psCmd, setPsCmd, psOut, setPsOut,
    logs, logName, logQ, setLogQ, logContent,
    hooks, hookName, hookContent,
    loadSkills, createSkill, saveSkill, deleteSkill, bulkDeleteSkills,
    loadMemory, addMemory, delMemory, bulkDeleteMems, backupMemory, pruneMemory,
    loadNotes, openNote, saveNote, deleteNote, loadTodos, addTodo, toggleTodo,
    loadLogs, openLog, loadHooks, openHook, runPs, runQuickAction,
  } = kn;
  const prefetchedRef = useRef(false);
  const lastToolsFilterRef = useRef("|");
  const lastMemFilterRef = useRef("|");

  useEffect(() => {
    if (open && initialTab) setTab(initialTab);
  }, [open, initialTab]);

  // Stüdyo ilk açıldığında tüm hafif sekmeleri paralel ön-yükle (anlık geçiş & sayaçlar)
  useEffect(() => {
    if (!open) return;
    if (!prefetchedRef.current) {
      prefetchedRef.current = true;
      Promise.allSettled([
        loadModels(),
        loadConfig(),
        loadTools(),
        loadSkills(),
        loadMemory(),
        loadNotes(),
        loadTodos(),
        loadLogs(),
        loadHooks(),
      ]);
    }
  }, [open]);

  // Arama/filtre değişince kısa debounce ile yenile (ilk açılışta çift istek atma, ilk filtreyi kaçırma)
  useEffect(() => {
    if (!open || tab !== "tools") return;
    const key = `${toolsNs}|${toolsQ}`;
    if (lastToolsFilterRef.current === key) return;
    lastToolsFilterRef.current = key;
    const t = setTimeout(() => loadTools(), 150);
    return () => clearTimeout(t);
  }, [open, tab, toolsNs, toolsQ]);

  useEffect(() => {
    if (!open || tab !== "memory") return;
    const key = `${memCat}|${memQ}`;
    if (lastMemFilterRef.current === key) return;
    lastMemFilterRef.current = key;
    const t = setTimeout(() => loadMemory(), 150);
    return () => clearTimeout(t);
  }, [open, tab, memQ, memCat]);

  useEffect(() => {
    if (!open || tab !== "models") return;
    onRefreshStatus?.();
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
  const agentUp = status?.services?.agent_api?.running;
  const llamaUp = status?.services?.llama_server?.running;
  const strataUp = status?.services?.strata?.running;

  return (
    <AnimatePresence>
      {open ? (
        <motion.div
          key="studio-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.18, ease: EASE_OUT_EXPO }}
          onClick={onClose}
          className="fixed inset-0 z-[80] bg-black/65 backdrop-blur-[2px] flex items-center justify-center p-2.5 sm:p-4"
        >
          <motion.div
            key="studio-card"
            initial={{ opacity: 0, scale: 0.96, y: 12 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 8 }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            className="glass-modal studio-glass-scope w-full max-w-[1240px] h-[92vh] max-h-[880px] rounded-2xl text-[var(--text-primary)] flex overflow-hidden"
          >
            {/* LEFT NAV SIDEBAR */}
            <aside className="w-[232px] shrink-0 glass-sidebar border-r border-[var(--border)] flex flex-col">
              <div className="h-[56px] px-4 flex items-center gap-3 border-b border-[var(--border-subtle)] shrink-0">
                <MinusLogo size={28} className="rounded-[9px] shrink-0" />
                <div className="min-w-0">
                  <div className="glass-heading text-[14.5px] font-bold leading-snug truncate">
                    Minus Stüdyo
                  </div>
                  <div className="text-[11px] font-medium text-[var(--text-muted)] leading-tight truncate">
                    Kontrol & Yönetim
                  </div>
                </div>
              </div>

              <nav className="flex-1 overflow-y-auto px-2 py-3 space-y-4">
                {TAB_GROUPS.map((group) => (
                  <div key={group.title} className="space-y-0.5">
                    <div className="px-2 pb-1 text-[10px] font-semibold uppercase tracking-[0.06em] text-[var(--text-muted)]">
                      {group.title}
                    </div>
                    {group.items.map((t) => {
                      const Icon = t.icon;
                      const active = tab === t.id;
                      const cnt = tabCounts[t.id];
                      return (
                        <button
                          key={t.id}
                          type="button"
                          onClick={() => setTab(t.id)}
                          className={`relative w-full flex items-center gap-2.5 px-2 py-2 rounded-xl text-[12.5px] font-medium transition cursor-pointer ${
                            active
                              ? "text-[var(--text-primary)]"
                              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
                          }`}
                        >
                          {active && (
                            <motion.span
                              layoutId="studio-tab-active"
                              transition={SPRING_SNAPPY}
                              className="glass-btn-accent absolute inset-0 rounded-xl"
                            />
                          )}
                          <Icon
                            className={`relative w-4 h-4 shrink-0 ${
                              active ? "text-[var(--accent-text)]" : "text-[var(--text-muted)]"
                            }`}
                          />
                          <span className="relative flex-1 text-left truncate">{t.label}</span>
                          {cnt !== undefined && (
                            <span className="relative text-[10px] font-mono tabular px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] text-[var(--text-muted)] border border-[var(--border-subtle)]">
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
              <div className="px-4 py-3 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/30 space-y-1.5 text-[11.5px] shrink-0">
                {[
                  { label: "Ajan", up: agentUp },
                  { label: "Model", up: llamaUp },
                  { label: "Strata", up: strataUp },
                ].map((svc) => (
                  <div key={svc.label} className="flex items-center justify-between text-[var(--text-secondary)]">
                    <span className="flex items-center gap-2">
                      <StatusDot state={svc.up ? "on" : "off"} className="w-1.5 h-1.5" />
                      {svc.label}
                    </span>
                    <span
                      className={`font-mono text-[10.5px] ${
                        svc.up ? "text-[var(--success-text)]" : "text-[var(--text-muted)]"
                      }`}
                    >
                      {svc.up ? "Açık" : "Kapalı"}
                    </span>
                  </div>
                ))}
              </div>
            </aside>

            {/* MAIN CONTENT */}
            <div className="flex-1 min-w-0 flex flex-col bg-transparent">
              <header className="h-[56px] px-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0 z-10 glass-header">
                <div className="min-w-0">
                  <h2 className="glass-heading text-[15px] font-bold truncate leading-tight">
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
                        loadHooks(true);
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

              <div className="flex-1 min-h-0 flex flex-col overflow-y-auto p-4">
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
                    />
                  )}

                  {tab === "v4hub" && (
                    <div className="flex-1 min-h-0 flex flex-col">
                      <V4HubPanel toast={toast} status={status} refreshKey={v4RefreshKey} />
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
                      selectedMems={selectedMems}
                      setSelectedMems={setSelectedMems}
                      newMem={newMem}
                      setNewMem={setNewMem}
                      addMemory={addMemory}
                      delMemory={delMemory}
                      bulkDeleteMems={bulkDeleteMems}
                      backupMemory={backupMemory}
                      pruneMemory={pruneMemory}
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
                      saveNote={saveNote}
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
                      hooks={hooks}
                      hookName={hookName}
                      hookContent={hookContent}
                      openHook={openHook}
                      isBusy={isBusy}
                    />
                  )}
              </div>
            </div>
          </motion.div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );
}
