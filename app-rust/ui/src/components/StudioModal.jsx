import React, { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { ArrowLeft, RefreshCw, Search } from "lucide-react";
import { Dialog } from "radix-ui";
import { api } from "../api.js";
import { useStudioCore } from "../hooks/useStudioCore.js";
import { useStudioKnowledge } from "../hooks/useStudioKnowledge.js";
import { FIELD, modelKey } from "../utils/modelSettings.js";
import { Button } from "./ui.jsx";
import { PanelButton } from "./SidePanel.jsx";
import { Choices, Empty, Group, Page, Row } from "./settings/kit.jsx";
import { Mark } from "./ui.jsx";
import { PAGE, SECTIONS, findSettings, pageOf } from "./settings/sections.js";
import ModelsPage, { engineState, modelTitle } from "./settings/ModelsPage.jsx";
import ModelSettings from "./settings/ModelSettings.jsx";
import AgentTab from "./studio/AgentTab.jsx";
import CloudProvidersCard from "./studio/CloudProvidersCard.jsx";
import MemoryTab from "./studio/MemoryTab.jsx";
import NotesTab from "./studio/NotesTab.jsx";
import SkillsTab from "./studio/SkillsTab.jsx";
import SystemTab from "./studio/SystemTab.jsx";
import ToolsTab from "./studio/ToolsTab.jsx";
import V4AutomationTab from "./v4/V4AutomationTab.jsx";
import V4CreativeTab from "./v4/V4CreativeTab.jsx";
import V4ProxyTab from "./v4/V4ProxyTab.jsx";
import V4RagTab from "./v4/V4RagTab.jsx";

const MODEL_PAGES = ["answers", "engine", "sampling", "server"];
/** Kaydet çubuğu modelin sayfalarında durur; başka sayfada menüdeki sarı çizgi hatırlatır. */
const SAVE_PAGES = ["models", ...MODEL_PAGES];

function SaveBar({ model, draft, state, busy, onSave, onDiscard }) {
  const names = Object.keys(draft).map((k) => FIELD[k]?.label || k);
  const live = state.up && state.isLive(model);
  return (
    <div className="set-save" role="region" aria-label="Kaydedilmemiş model ayarları">
      <Mark state="wait" />
      <div className="set-save-text">
        <span>{names.length === 1 ? "1 ayar kaydedilmedi" : `${names.length} ayar kaydedilmedi`}</span>
        <small title={names.join(", ")}>{modelTitle(model)}: {names.join(", ")}</small>
      </div>
      <div className="set-actions">
        <Button variant="ghost" disabled={busy} onClick={onDiscard}>Vazgeç</Button>
        <Button disabled={busy} title="Model yeniden başlayınca geçerli olur" onClick={() => onSave(false)}>Yalnız kaydet</Button>
        <Button variant="primary" disabled={busy} onClick={() => onSave(true)}>{busy ? "Kaydediliyor" : live ? "Kaydet ve yeniden başlat" : state.up ? "Kaydet ve bu modele geç" : "Kaydet ve başlat"}</Button>
      </div>
    </div>
  );
}

function Results({ query, found, at, onOpen }) {
  return (
    <Page title="Arama" desc={found.length ? `"${query}" için ${found.length} ayar` : undefined}>
      {found.length === 0 && <Empty title={`"${query}" bulunamadı`} desc="Ayarın adını ya da bildiğin İngilizce karşılığını dene, örneğin bağlam ya da context." />}
      <div role="listbox" aria-label="Bulunan ayarlar" id="set-results">
        {found.map((x, i) => (
          <button key={`${x.page}/${x.id}`} id={`set-result-${i}`} type="button" role="option" aria-selected={i === at} className="set-result" data-at={i === at || undefined} onClick={() => onOpen(x)}>
            {x.label}
            <span>{x.id ? PAGE[x.page].label : "Sayfa"}</span>
          </button>
        ))}
      </div>
    </Page>
  );
}

export default function StudioModal({ open, initialTab, onClose, toast, askConfirm, onRefreshStatus, onPollStatus, onOpenCompare, onEffortChange, status, strataUpdate, theme, onThemeChange, autoSpeak, onToggleAutoSpeak }) {
  const [page, setPage] = useState(() => pageOf(initialTab));
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const [busyMap, setBusyMap] = useState({});
  const [notesPart, setNotesPart] = useState("notes");
  const [memoryPart, setMemoryPart] = useState("");
  const [services, setServices] = useState({});
  const [target, setTarget] = useState(null);
  const searchRef = useRef(null);
  const scrollRef = useRef(null);

  const setBusy = (key, val) => setBusyMap((prev) => ({ ...prev, [key]: val }));
  const isBusy = (key) => Boolean(busyMap[key]);
  const core = useStudioCore({ setBusy, toast, askConfirm, onRefreshStatus, onEffortChange });
  const kn = useStudioKnowledge({ setBusy, toast, confirmAction: core.confirmAction });
  const { modelsData, selectedModel, modelDraft, drafts, loadModels, toolsNs, toolsQ } = core;
  const { memQ, memCat, memArchived } = kn;
  const loadedRef = useRef(new Set());

  useEffect(() => {
    if (!open || !initialTab) return;
    setPage(pageOf(initialTab));
    setQuery("");
  }, [open, initialTab]);

  const load = useEffectEvent((data, announce = false) => {
    if (data === "models") loadModels(announce);
    else if (data === "config") core.loadConfig(announce);
    else if (data === "tools") core.loadTools(announce);
    else if (data === "skills") kn.loadSkills(announce);
    else if (data === "memory") kn.loadMemory(announce);
    else if (data === "logs") kn.loadLogs(announce);
    else if (data === "notes") {
      kn.loadNotes(announce);
      kn.loadTodos();
    }
  });
  const loadServices = async () => {
    const [audio, rag, remote] = await Promise.all(["/api/audio/status", "/api/rag/stats", "/api/remote/config"].map((u) => api(u).catch(() => null)));
    setServices({ voice: Boolean(audio?.whisper_running || audio?.tts_running), documents: Boolean(rag?.embed_server_running), apps: Boolean(remote?.enabled ?? remote?.config?.enabled) });
  };

  // Yalnız açılan sayfanın verisi okunur. Kapanınca yazılanlar durur, listeler sonraki açılışta tazelenir.
  const data = PAGE[page].data;
  useEffect(() => {
    if (!open) {
      loadedRef.current.clear();
      return;
    }
    if (!loadedRef.current.size) loadServices();
    for (const name of ["models", data]) {
      if (!name || loadedRef.current.has(name)) continue;
      loadedRef.current.add(name);
      load(name);
    }
  }, [open, data]);

  // Süzgeç değişince liste kısa bir beklemeyle yenilenir; ilk açılışta ikinci istek gitmez.
  const filters = { tools: `${toolsNs}|${toolsQ}`, memory: `${memCat}|${memQ}|${memArchived}` };
  const lastFilter = useRef({ tools: "|", memory: "||false" });
  const filter = filters[data];
  useEffect(() => {
    if (!open || filter === undefined || lastFilter.current[data] === filter) return undefined;
    const t = setTimeout(() => {
      lastFilter.current[data] = filter;
      load(data);
    }, data === "tools" ? 150 : 300);
    return () => clearTimeout(t);
  }, [open, data, filter]);

  const openPage = (id) => {
    setPage(id);
    setQuery("");
    scrollRef.current?.scrollTo?.(0, 0);
  };
  const found = useMemo(() => findSettings(query), [query]);
  const openResult = (x) => {
    if (!x) return;
    openPage(x.page);
    if (x.page === "notes") setNotesPart(x.id === "todos" ? "todos" : "notes");
    if (x.page === "memory") setMemoryPart(x.id === "memory-runs" ? "episodic" : ["memory-graph", "memory-auto"].includes(x.id) ? "graph" : "items");
    if (x.id) setTarget({ id: x.id });
  };
  // Aranan satır, sayfası çizilince ekrana getirilir ve kısa süre parlar.
  useEffect(() => {
    if (!target) return undefined;
    let tries = 0;
    const t = setInterval(() => {
      const el = scrollRef.current?.querySelector(`[data-setting="${target.id}"]`);
      if (!el && ++tries < 25) return;
      clearInterval(t);
      if (!el) return;
      const row = el.closest(".set-row, .set-group") || el;
      row.scrollIntoView({ block: "center" });
      row.setAttribute("data-found", "");
      setTimeout(() => row.removeAttribute("data-found"), 1800);
    }, 60);
    return () => clearInterval(t);
  }, [target]);

  const onSearchKey = (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!found.length) return;
      const next = (at + (e.key === "ArrowDown" ? 1 : found.length - 1)) % found.length;
      setAt(next);
      document.getElementById(`set-result-${next}`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter") {
      e.preventDefault();
      openResult(found[at]);
    }
  };

  const savedConfig = core.savedConfigRef.current;
  const noteDirty = (kn.noteName !== kn.savedNote.name || kn.noteContent !== kn.savedNote.content) && Boolean(kn.noteName || kn.noteContent);
  const unsaved = {
    rules: core.kurallar !== savedConfig.kurallar,
    files: core.yamlRaw !== savedConfig.yaml || core.tarayiciAyar !== savedConfig.ayar,
    notes: noteDirty,
    skills: Boolean(kn.selectedSkill && !kn.creatingSkill && kn.skillContent !== (kn.selectedSkill.content || "")),
    ...Object.fromEntries(MODEL_PAGES.map((p) => [p, Object.keys(modelDraft).some((k) => FIELD[k]?.page === p)])),
  };
  const engine = engineState(status, modelsData);
  const live = { ...services, models: engine.up };
  const markOf = (id) => (unsaved[id] ? ["wait", "Kaydedilmedi"] : live[id] ? ["on", "Çalışıyor"] : null);
  const hasDraft = Object.keys(modelDraft).length > 0;
  const shared = { isBusy, toast };

  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && onClose?.()}>
      <Dialog.Portal>
        <Dialog.Content
          data-testid="studio-modal"
          aria-describedby={undefined}
          className="set-window"
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            searchRef.current?.focus();
          }}
          onInteractOutside={(e) => e.preventDefault()}
          onEscapeKeyDown={(e) => {
            if (!query) return;
            e.preventDefault();
            setQuery("");
          }}
          onKeyDown={(e) => {
            if (!(e.ctrlKey || e.metaKey)) return;
            if (e.key.toLowerCase() === "s" && SAVE_PAGES.includes(page)) {
              e.preventDefault();
              if (hasDraft && !isBusy("saveModel")) core.saveModelConfig(false);
              return;
            }
            if (e.key.toLowerCase() !== "f") return;
            e.preventDefault();
            searchRef.current?.focus();
            searchRef.current?.select();
          }}
        >
          <Dialog.Title className="sr-only">Ayarlar</Dialog.Title>
          <nav className="set-nav" aria-label="Ayar bölümleri">
            <button type="button" className="set-back" onClick={onClose}>
              <ArrowLeft className="w-4 h-4" aria-hidden="true" /> Sohbete dön <kbd>Esc</kbd>
            </button>
            <label className="set-search">
              <Search className="w-4 h-4 shrink-0" aria-hidden="true" />
              <input
                ref={searchRef}
                value={query}
                role="combobox"
                aria-label="Ayarlarda ara"
                aria-expanded={Boolean(query)}
                aria-controls="set-results"
                aria-activedescendant={query && found.length ? `set-result-${at}` : undefined}
                placeholder="Ayarlarda ara"
                onChange={(e) => {
                  setQuery(e.target.value);
                  setAt(0);
                }}
                onKeyDown={onSearchKey}
              />
            </label>
            <div className="set-nav-list">
              {SECTIONS.map((section) => (
                <div key={section.title} className="set-nav-group" role="group" aria-label={section.title}>
                  <div className="set-nav-title">{section.title}</div>
                  {section.pages.map((p) => {
                    const mark = markOf(p.id);
                    return (
                      <button key={p.id} type="button" className="set-nav-item" data-page={p.id} data-sub={p.sub || undefined} aria-current={page === p.id && !query ? "page" : undefined} onClick={() => openPage(p.id)}>
                        {!p.sub && <p.icon className="w-4 h-4" aria-hidden="true" />}
                        <span className="flex-1 truncate">{p.label}</span>
                        {mark && <Mark state={mark[0]} label={mark[1]} />}
                      </button>
                    );
                  })}
                </div>
              ))}
            </div>
          </nav>

          <main className="set-main">
            <div ref={scrollRef} className="set-scroll">
              {query.trim() ? (
                <Results query={query.trim()} found={found} at={at} onOpen={openResult} />
              ) : page === "models" ? (
                <ModelsPage {...shared} {...core} status={status} onPollStatus={onPollStatus} onRefreshStatus={onRefreshStatus} onReloadModels={loadModels} strataUpdate={strataUpdate} onOpenCompare={onOpenCompare} openPage={openPage} />
              ) : MODEL_PAGES.includes(page) ? (
                <ModelSettings key={page} page={page} {...shared} {...core} status={status} onRefreshStatus={onRefreshStatus} onReloadModels={loadModels} openPage={openPage} />
              ) : page === "cloud" ? (
                <CloudProvidersCard toast={toast} onActivated={() => onRefreshStatus?.()} />
              ) : page === "rules" || page === "files" ? (
                <AgentTab key={page} page={page} {...shared} {...core} savedConfig={savedConfig} />
              ) : page === "memory" ? (
                <MemoryTab {...shared} {...kn} part={memoryPart} onReloadMemory={kn.loadMemory} />
              ) : page === "skills" ? (
                <SkillsTab {...shared} {...kn} confirmAction={core.confirmAction} />
              ) : page === "notes" ? (
                <NotesTab {...shared} {...kn} part={notesPart} setPart={setNotesPart} />
              ) : page === "characters" || page === "voice" ? (
                <V4CreativeTab key={page} part={page} toast={toast} onStatusChange={loadServices} autoSpeak={autoSpeak} onToggleAutoSpeak={onToggleAutoSpeak} />
              ) : page === "tools" || page === "mcp" ? (
                <ToolsTab key={page} page={page} isBusy={isBusy} {...core} onReload={core.loadTools} toast={toast} />
              ) : page === "documents" ? (
                <V4RagTab toast={toast} onStatusChange={loadServices} />
              ) : page === "apps" ? (
                <V4ProxyTab toast={toast} onStatusChange={loadServices} />
              ) : page === "schedule" ? (
                <V4AutomationTab toast={toast} />
              ) : page === "appearance" ? (
                <Page title="Görünüm">
                  <Group title="Renkler" note="Anında uygulanır">
                    <Row id="theme" title="Tema">
                      <Choices label="Tema" value={theme} onChange={onThemeChange} options={[{ value: "dark", label: "Koyu" }, { value: "light", label: "Açık" }]} />
                    </Row>
                  </Group>
                </Page>
              ) : (
                <SystemTab key={page} page={page} {...shared} {...kn} />
              )}
            </div>
            {data && !query && (
              <div className="set-refresh">
                <PanelButton icon={RefreshCw} label="Listeyi yenile" iconClassName={`!w-3.5 !h-3.5 ${isBusy(data === "config" ? "config" : data) ? "animate-spin" : ""}`} onClick={() => { load(data, true); onRefreshStatus?.(); }} />
              </div>
            )}
            {hasDraft && selectedModel && !query && SAVE_PAGES.includes(page) && (
              <SaveBar key={modelKey(selectedModel)} model={selectedModel} draft={modelDraft} state={engine} busy={isBusy("saveModel")} onSave={core.saveModelConfig} onDiscard={core.discardModelEdits} />
            )}
          </main>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
