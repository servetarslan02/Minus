import React, { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import { ArrowLeft, FolderPlus, Plus, RefreshCw, Search, Zap } from "lucide-react";
import { Dialog } from "radix-ui";
import { api } from "../api.js";
import { useStudioCore } from "../hooks/useStudioCore.js";
import { useStudioKnowledge } from "../hooks/useStudioKnowledge.js";
import { updateView } from "../utils/strataUpdate.js";
import { FIELD, fieldsOf, modelKey, traitsOf } from "../utils/modelSettings.js";
import { Button, Mark } from "./ui.jsx";
import ModelBrandIcon from "./ModelBrandIcon.jsx";
import { PanelButton } from "./SidePanel.jsx";
import { Choices, Empty, Module, ModuleLink, ModuleState, Row, SectionPage, Sheet, Tile } from "./settings/kit.jsx";
import { MODULE, MODULES, SECTION, SECTIONS, findSettings, placeOf } from "./settings/sections.js";
import ModelsPage, { engineState, modelTitle } from "./settings/ModelsPage.jsx";
import ModelSettings, { EngineSettings } from "./settings/ModelSettings.jsx";
import AddModel from "./settings/AddModel.jsx";
import AgentTab, { RulesCard } from "./studio/AgentTab.jsx";
import CloudProvidersCard, { useCloudProviders } from "./studio/CloudProvidersCard.jsx";
import MemoryTab from "./studio/MemoryTab.jsx";
import NotesTab from "./studio/NotesTab.jsx";
import SkillsTab, { SkillsCard } from "./studio/SkillsTab.jsx";
import SystemTab from "./studio/SystemTab.jsx";
import ToolsTab from "./studio/ToolsTab.jsx";
import { SelfReviewCard, WebSearchCard, useServerSwitches } from "./settings/ServerSwitches.jsx";
import V4AutomationTab from "./v4/V4AutomationTab.jsx";
import V4CreativeTab from "./v4/V4CreativeTab.jsx";
import V4ProxyTab from "./v4/V4ProxyTab.jsx";
import V4RagTab from "./v4/V4RagTab.jsx";

const sizeText = (n) => (n >= 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`);

function SaveBar({ model, draft, state, busy, onSave, onDiscard }) {
  const join = FIELD.strata_mtp_mode.join(traitsOf(model));
  const names = [...new Set(Object.keys(draft).map((k) => (join?.keys.includes(k) ? FIELD.strata_mtp_mode : FIELD[k])?.label || k))];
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
        <Button disabled={busy} title="Model yeniden başlayınca geçerli olur" onClick={() => onSave(false)}>Kaydet</Button>
        <Button variant="primary" disabled={busy} onClick={() => onSave(true)}>{busy ? "Kaydediliyor" : live ? "Kaydet ve yeniden başlat" : state.up ? "Kaydet ve bu modele geç" : "Kaydet ve başlat"}</Button>
      </div>
    </div>
  );
}

function Results({ query, found, at, onOpen }) {
  return (
    <SectionPage title="Arama" desc={found.length ? `"${query}" için ${found.length} sonuç` : undefined}>
      {found.length === 0 && <Empty title={`"${query}" bulunamadı`} desc="Ayarın adını ya da bildiğin İngilizce karşılığını dene, örneğin bağlam ya da context." />}
      <div role="listbox" aria-label="Bulunan ayarlar" id="set-results" className="set-results">
        {found.map((x, i) => {
          const look = x.module ? MODULE[x.module] : SECTION[x.section];
          return (
            <button key={`${x.section}/${x.module}/${x.id}`} id={`set-result-${i}`} type="button" role="option" aria-selected={i === at} className="set-result" data-at={i === at || undefined} onClick={() => onOpen(x)}>
              <Tile icon={look.icon} tone={look.tone} size={32} />
              <span>{x.label}<small>{x.where}</small></span>
            </button>
          );
        })}
      </div>
    </SectionPage>
  );
}

export default function StudioModal({ open, initialTab, onClose, toast, askConfirm, onRefreshStatus, onPollStatus, onOpenCompare, onEffortChange, status, strataUpdate, theme, onThemeChange, autoSpeak, onToggleAutoSpeak }) {
  const [section, setSection] = useState(() => placeOf(initialTab).section);
  const [sheet, setSheet] = useState("");
  const [addPath, setAddPath] = useState("");
  const [opened, setOpened] = useState(() => new Set(MODULES.filter((m) => m.open).map((m) => m.id)));
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const [busyMap, setBusyMap] = useState({});
  const [services, setServices] = useState({});
  const [target, setTarget] = useState(null);
  const searchRef = useRef(null);
  const scrollRef = useRef(null);

  const setBusy = (key, val) => setBusyMap((prev) => ({ ...prev, [key]: val }));
  const isBusy = (key) => Boolean(busyMap[key]);
  const core = useStudioCore({ setBusy, toast, askConfirm, onRefreshStatus, onEffortChange });
  const kn = useStudioKnowledge({ setBusy, toast, confirmAction: core.confirmAction });
  const cloud = useCloudProviders({ open, toast, onActivated: () => onRefreshStatus?.() });
  const { modelsData, selectedModel, modelDraft, drafts, loadModels, toolsNs, toolsQ } = core;
  const { memQ, memCat, memArchived } = kn;
  const loadedRef = useRef(new Set());

  const openModule = (id) => setOpened((prev) => (prev.has(id) ? prev : new Set(prev).add(id)));
  const modules = useMemo(
    () => ({
      isOpen: (id) => opened.has(id),
      toggle: (id) =>
        setOpened((prev) => {
          const next = new Set(prev);
          if (!next.delete(id)) next.add(id);
          return next;
        }),
      openSheet: setSheet,
    }),
    [opened],
  );
  const go = useEffectEvent(({ section: to, module }) => {
    setSection(to);
    setQuery("");
    setSheet(module ? MODULE[module].sheet || "" : "");
    if (module) openModule(module);
    scrollRef.current?.scrollTo?.(0, 0);
  });
  useEffect(() => {
    if (open && initialTab) go(placeOf(initialTab));
    if (!open) setSheet("");
  }, [open, initialTab]);

  const loadNow = (data, announce = false) => {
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
  };
  const load = useEffectEvent(loadNow);

  const switches = useServerSwitches({ open, toast });
  const loadServices = async () => {
    const [audio, remote] = await Promise.all(["/api/audio/status", "/api/remote/config"].map((u) => api(u).catch(() => null)));
    setServices({ look: Boolean(audio?.whisper_running || audio?.tts_running), links: Boolean((remote?.config || remote)?.bind_lan) });
  };

  // Yalnız açılan bölümün verisi okunur. Kapanınca yazılanlar durur, listeler sonraki açılışta tazelenir.
  useEffect(() => {
    if (!open) {
      loadedRef.current.clear();
      return;
    }
    if (!loadedRef.current.size) loadServices();
    for (const name of ["models", ...SECTION[section].data]) {
      if (loadedRef.current.has(name)) continue;
      loadedRef.current.add(name);
      load(name);
    }
  }, [open, section]);

  // Süzgeç değişince liste kısa bir beklemeyle yenilenir; ilk açılışta ikinci istek gitmez.
  const filters = { tools: `${toolsNs}|${toolsQ}`, memory: `${memCat}|${memQ}|${memArchived}` };
  const lastFilter = useRef({ tools: "|", memory: "||false" });
  const changedFilter = open && Object.keys(filters).find((k) => lastFilter.current[k] !== filters[k]);
  const filterKey = changedFilter ? `${changedFilter}=${filters[changedFilter]}` : "";
  useEffect(() => {
    if (!filterKey) return undefined;
    const [name] = filterKey.split("=", 1);
    const t = setTimeout(() => {
      lastFilter.current[name] = filterKey.slice(name.length + 1);
      load(name);
    }, name === "tools" ? 150 : 300);
    return () => clearTimeout(t);
  }, [filterKey]);

  const found = useMemo(() => findSettings(query, 24, selectedModel ? new Set(fieldsOf(selectedModel).map((f) => f.key)) : undefined), [query, selectedModel]);
  const openResult = (x) => {
    if (!x) return;
    setSection(x.section);
    setQuery("");
    setSheet(x.module ? MODULE[x.module].sheet || "" : "");
    if (x.module) openModule(x.module);
    if (x.id || x.module) setTarget({ id: x.id, module: x.module });
    else scrollRef.current?.scrollTo?.(0, 0);
  };
  // Aranan satır çizilince ekrana getirilir ve kısa süre parlar.
  useEffect(() => {
    if (!target) return undefined;
    let tries = 0;
    const t = setInterval(() => {
      const el = document.querySelector(target.id ? `.set-page [data-setting="${target.id}"], .set-sheet [data-setting="${target.id}"]` : `[data-module="${target.module}"]`);
      if (!el && ++tries < 25) return;
      clearInterval(t);
      if (!el) return;
      const row = el.closest(".set-row") || el.closest(".set-mod") || el;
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
  const openAdd = (path) => {
    setAddPath(path);
    setSheet("add");
  };

  const savedConfig = core.savedConfigRef.current;
  const noteDirty = (kn.noteName !== kn.savedNote.name || kn.noteContent !== kn.savedNote.content) && Boolean(kn.noteName || kn.noteContent);
  const filesDirty = core.yamlRaw !== savedConfig.yaml || core.tarayiciAyar !== savedConfig.ayar;
  const unsaved = {
    models: Object.keys(drafts).length > 0,
    assistant: core.kurallar !== savedConfig.kurallar || Boolean(kn.selectedSkill && !kn.creatingSkill && kn.skillContent !== (kn.selectedSkill.content || "")),
    memory: noteDirty,
    system: filesDirty,
  };
  const engine = engineState(status, modelsData);
  const running = (modelsData?.models || []).find(engine.isLive);
  const hints = {
    models: engine.up ? `${running ? modelTitle(running) : engine.name || "Model"} çalışıyor` : engine.starting ? "Model yükleniyor" : modelsData ? "Çalışan model yok" : SECTION.models.hint,
    look: `${theme === "light" ? "Açık" : "Koyu"} tema${services.look ? ", ses açık" : ""}`,
    links: services.links ? "Yerel ağa açık" : SECTION.links.hint,
  };
  const update = updateView(strataUpdate || {}, { modelUp: engine.up });
  const updateShown = Boolean(strataUpdate) && (strataUpdate.wanted || strataUpdate.active || strataUpdate.waiting);
  const dirtyTag = <span className="set-tag" data-tone="warn">Kaydedilmedi</span>;
  const hasDraft = Object.keys(modelDraft).length > 0;
  const shared = { isBusy, toast };
  const saveBar = hasDraft && selectedModel && <SaveBar key={modelKey(selectedModel)} model={selectedModel} draft={modelDraft} state={engine} busy={isBusy("saveModel")} onSave={core.saveModelConfig} onDiscard={core.discardModelEdits} />;
  // Kaydedilen ayar çalışan modele ancak yeniden başlayınca geçer.
  const waiting = core.restartFor && (modelsData?.models || []).find((m) => modelKey(m) === core.restartFor);
  const restartBar = !saveBar && waiting && engine.isLive(waiting) && (
    <div className="set-save" role="region" aria-label="Yeniden başlatma bekliyor">
      <Mark state="wait" />
      <div className="set-save-text">
        <span>Kaydedildi, model yeniden başlayınca geçerli</span>
        <small>Başlatmak süren yanıtı keser.</small>
      </div>
      <div className="set-actions">
        <Button variant="ghost" onClick={() => core.setRestartFor("")}>Sonra</Button>
        <Button variant="primary" disabled={isBusy("engine")} onClick={() => core.engineAction("restart", waiting)}>{isBusy("engine") ? "Yeniden başlıyor" : "Şimdi yeniden başlat"}</Button>
      </div>
    </div>
  );
  const data = SECTION[section].data;
  const loading = data.some((d) => isBusy(d));

  const pages = {
    models: () => <ModelsPage {...shared} {...core} status={status} onPollStatus={onPollStatus} strataUpdate={strataUpdate} onOpenCompare={onOpenCompare} openSheet={setSheet} openAdd={openAdd} cloud={cloud} />,
    assistant: () => (
      <SectionPage
        title="Asistan"
        desc="Nasıl konuşacağı, neleri bileceği"
        actions={
          <Button
            size="md"
            variant="primary"
            onClick={() => {
              if (!unsaved.assistant) {
                kn.setCreatingSkill(true);
                kn.setSelectedSkill(null);
              }
              setSheet("skills");
            }}
          >
            <Plus className="w-3.5 h-3.5" /> Yeni beceri
          </Button>
        }
        left={
          <>
            <RulesCard kurallar={core.kurallar} savedConfig={savedConfig} />
            <SelfReviewCard switches={switches} />
            <V4CreativeTab part="characters" toast={toast} />
          </>
        }
        right={<SkillsCard {...kn} loading={isBusy("skills")} openSheet={setSheet} />}
      />
    ),
    memory: () => (
      <SectionPage
        title="Hafıza"
        desc="Asistanın sohbetler arasında hatırladıkları ve okuyabildikleri"
        left={<MemoryTab {...shared} {...kn} onReloadMemory={kn.loadMemory} />}
        right={
          <>
            <ModuleLink id="notes" sub={kn.notes.length ? `${kn.notes.length} not` : "Henüz not yok"} badge={noteDirty && dirtyTag} />
            <NotesTab {...shared} {...kn} part="todos" />
            <V4RagTab toast={toast} />
          </>
        }
      />
    ),
    links: () => (
      <SectionPage
        title="Bağlantılar"
        desc="Minus'a bağlanan araçlar, programlar ve cihazlar"
        left={
          <>
            <ToolsTab page="mcp" isBusy={isBusy} {...core} onReload={core.loadTools} toast={toast} />
            <ModuleLink id="tools" sub={core.toolsData?.tools?.length ? `${core.toolsData.tools.length} araç, burada deneyebilirsin` : "MCP sunucularından gelen araçlar"} />
            <WebSearchCard switches={switches} />
          </>
        }
        right={<V4ProxyTab toast={toast} onStatusChange={loadServices} />}
      />
    ),
    automation: () => (
      <SectionPage title="Otomasyon" desc="Kendiliğinden çalışan işler">
        <V4AutomationTab toast={toast} />
      </SectionPage>
    ),
    look: () => (
      <SectionPage
        title="Ses ve görünüm"
        left={
          <Module id="colors" sub={theme === "light" ? "Açık tema" : "Koyu tema"}>
            <Row id="theme" title="Tema" desc="Anında uygulanır.">
              <Choices label="Tema" value={theme} onChange={onThemeChange} options={[{ value: "dark", label: "Koyu" }, { value: "light", label: "Açık" }]} />
            </Row>
          </Module>
        }
        right={<V4CreativeTab part="voice" toast={toast} onStatusChange={loadServices} autoSpeak={autoSpeak} onToggleAutoSpeak={onToggleAutoSpeak} />}
      />
    ),
    system: () => (
      <SectionPage
        title="Sistem"
        desc="Yedek, bakım ve sorun giderme"
        left={<SystemTab page="maintenance" {...shared} {...kn} />}
        right={
          <>
            <ModuleLink id="logs" sub={kn.logs.length ? `${kn.logs.length} dosya, ${sizeText(kn.logs.reduce((n, l) => n + Number(l.size || 0), 0))}` : "Bir sorun olduğunda önce buraya bak"} />
            <ModuleLink id="console" sub="PowerShell komutu çalıştır" />
            <ModuleLink id="files-raw" sub="qwen4.yaml ve tarayici-ayar.json" badge={filesDirty && dirtyTag} />
            <V4AutomationTab part="git" toast={toast} />
          </>
        }
      />
    ),
  };
  const tile = (id) => <Tile icon={MODULE[id].icon} tone={MODULE[id].tone} size={42} />;
  /** Pencereler. `wide` iki sütunlu düzenleyiciler içindir. */
  const sheets = {
    model: () => ({
      title: selectedModel ? modelTitle(selectedModel) : "Model ayarları",
      icon: <span className="set-run-icon" data-small><ModelBrandIcon name={selectedModel ? modelTitle(selectedModel) : ""} size={26} /></span>,
      sub: selectedModel && <><Mark state={engine.isLive(selectedModel) ? (engine.up ? "on" : "wait") : "off"} /> {engine.isLive(selectedModel) ? engine.doing : "Kapalı"}</>,
      footer: saveBar || restartBar,
      body: <ModelSettings {...shared} {...core} status={status} onRefreshStatus={onRefreshStatus} onReloadModels={loadModels} openAdd={openAdd} />,
    }),
    engine: () => ({
      title: "Strata",
      icon: <Tile icon={Zap} tone="green" size={42} />,
      sub: <><Mark state={engine.up ? "on" : engine.starting ? "wait" : "off"} /> {engine.up ? `Çalışıyor, port ${engine.port}` : engine.doing}</>,
      body: <EngineSettings {...shared} {...core} status={status} strataUpdate={strataUpdate} />,
    }),
    cloud: () => ({ title: "Bulut modelleri", icon: tile("cloud"), body: <CloudProvidersCard cloud={cloud} /> }),
    add: () => ({
      title: "Model ekle",
      icon: <Tile icon={FolderPlus} tone="green" size={42} />,
      sub: "Dosyaların yerinde kalır",
      body: (
        <AddModel
          key={addPath}
          startPath={addPath}
          port={engine.port}
          toast={toast}
          onAdded={async () => {
            setSheet("");
            await loadModels();
            onRefreshStatus?.();
          }}
        />
      ),
    }),
    rules: () => ({ wide: true, title: "Kurallar", icon: tile("rules"), body: <AgentTab page="rules" {...shared} {...core} savedConfig={savedConfig} /> }),
    skills: () => ({ wide: true, title: "Beceriler", icon: tile("skills"), sub: `${kn.skills.length} beceri`, body: <SkillsTab {...shared} {...kn} confirmAction={core.confirmAction} /> }),
    notes: () => ({ wide: true, title: "Notlar", icon: tile("notes"), sub: `${kn.notes.length} not`, body: <NotesTab {...shared} {...kn} part="notes" /> }),
    tools: () => ({ wide: true, title: "Araçlar", icon: tile("tools"), body: <ToolsTab page="tools" isBusy={isBusy} {...core} onReload={core.loadTools} toast={toast} /> }),
    logs: () => ({ wide: true, title: "Kayıt dosyaları", icon: tile("logs"), body: <SystemTab page="logs" {...shared} {...kn} /> }),
    console: () => ({ wide: true, title: "Konsol", icon: tile("console"), body: <SystemTab page="console" {...shared} {...kn} /> }),
    "files-raw": () => ({ wide: true, title: "Ayar dosyaları", icon: tile("files-raw"), body: <AgentTab page="files" {...shared} {...core} savedConfig={savedConfig} /> }),
  };
  const shownSheet = sheet && sheets[sheet]?.();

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
            if (e.key.toLowerCase() === "s" && section === "models") {
              e.preventDefault();
              if (hasDraft && !isBusy("saveModel")) core.saveModelConfig(false);
              return;
            }
            if (e.key.toLowerCase() !== "f") return;
            e.preventDefault();
            setSheet("");
            setTimeout(() => {
              searchRef.current?.focus();
              searchRef.current?.select();
            }, 0);
          }}
        >
          <Dialog.Title className="sr-only">Ayarlar</Dialog.Title>
          <ModuleState.Provider value={modules}>
            <nav className="set-nav" aria-label="Ayar bölümleri">
              <button type="button" className="set-back" onClick={onClose}>
                <ArrowLeft className="w-4 h-4" aria-hidden="true" /> Ayarlar <kbd>Esc</kbd>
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
                  placeholder="Ayar ara"
                  onChange={(e) => {
                    setQuery(e.target.value);
                    setAt(0);
                  }}
                  onKeyDown={onSearchKey}
                />
                {!query && <kbd>Ctrl F</kbd>}
              </label>
              <div className="set-nav-list">
                {SECTIONS.map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    className="set-nav-item"
                    data-page={s.id}
                    title={s.label}
                    aria-current={section === s.id && !query ? "page" : undefined}
                    onClick={() => {
                      setSection(s.id);
                      setQuery("");
                      scrollRef.current?.scrollTo?.(0, 0);
                    }}
                  >
                    <Tile icon={s.icon} tone={s.tone} size={32} />
                    <span className="set-nav-text">
                      <span>{s.label}</span>
                      <small>{hints[s.id] || s.hint}</small>
                    </span>
                    {unsaved[s.id] && <Mark state="wait" label="Kaydedilmedi" />}
                  </button>
                ))}
              </div>
              {updateShown && (
                <button type="button" className="set-nav-upd" data-state={update.id} onClick={() => { setSection("models"); setQuery(""); setSheet("engine"); openModule("engine-version"); }}>
                  <Mark state={update.mark} busy={update.id === "running"} />
                  <span>{update.title}</span>
                </button>
              )}
            </nav>

            <main className="set-main">
              <div ref={scrollRef} className="set-scroll">
                {query.trim() ? <Results query={query.trim()} found={found} at={at} onOpen={openResult} /> : <React.Fragment key={section}>{pages[section]()}</React.Fragment>}
              </div>
              {data.length > 0 && !query && (
                <div className="set-refresh">
                  <PanelButton
                    icon={RefreshCw}
                    label="Sayfayı yenile"
                    iconClassName={`!w-3.5 !h-3.5 ${loading ? "animate-spin" : ""}`}
                    onClick={() => {
                      data.forEach((d, i) => loadNow(d, i === 0));
                      onRefreshStatus?.();
                    }}
                  />
                </div>
              )}
              {section === "models" && !query && !shownSheet && (saveBar || restartBar)}
            </main>

            {shownSheet && (
              <Sheet key={sheet} name={sheet} title={shownSheet.title} sub={shownSheet.sub} icon={shownSheet.icon} wide={shownSheet.wide} footer={shownSheet.footer} onClose={() => setSheet("")}>
                {shownSheet.body}
              </Sheet>
            )}
          </ModuleState.Provider>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
