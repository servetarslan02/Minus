import { engineOf } from "../utils/engines.js";
import { useMemo, useRef, useState } from "react";
import { api } from "../api.js";
import { applyEdits, modelKey, sameValue, savedForm } from "../utils/modelSettings.js";

const NO_DRAFT = Object.freeze({});
const idOf = (v) => String(v || "").trim().toLowerCase();

/** Ayarlar açılınca gösterilecek model: çalışan, başlayan, seçili olan, sonra hazır olan ilk model. */
function firstModel(d) {
  const models = d.models || [];
  const path = (p) => idOf(p).replace(/\\/g, "/");
  const named = (id) => id && models.find((m) => [idOf(m.id), idOf(m.in_ini), idOf(m.strata_config?.model_name)].some((x) => x && (x === id || x === `strata-${id}` || `strata-${x}` === id)));
  return (
    models.find((m) => m.active_strata) ||
    models.find((m) => m.starting_strata) ||
    (d.active_strata_config_path && models.find((m) => path(m.strata_config?.config_path) === path(d.active_strata_config_path))) ||
    named(idOf(d.active_strata_model_id)) ||
    named(idOf(d.active?.model)) ||
    models.find((m) => m.has_strata_config) ||
    models[0] ||
    null
  );
}

export function useStudioCore({ setBusy, toast, askConfirm, onRefreshStatus, onEffortChange }) {
  // MODELLER: diskteki hâl listeden okunur, yazılan değişiklikler her model için ayrı taslakta durur.
  const [modelsData, setModelsData] = useState(null);
  const [selectedKey, setSelectedKey] = useState("");
  const [drafts, setDrafts] = useState({});
  const selectedModel = useMemo(
    () => (modelsData?.models || []).find((m) => modelKey(m) === selectedKey) || null,
    [modelsData, selectedKey]
  );
  const savedModelForm = useMemo(
    () => (selectedModel ? savedForm(selectedModel, modelsData?.ini_sections?.["*"] || {}) : {}),
    [selectedModel, modelsData]
  );
  const modelDraft = drafts[selectedKey] || NO_DRAFT;
  const modelForm = useMemo(() => ({ ...savedModelForm, ...modelDraft }), [savedModelForm, modelDraft]);
  const setDraft = (key, update) =>
    setDrafts((all) => {
      const next = update(all[key] || NO_DRAFT);
      const { [key]: _old, ...rest } = all;
      return Object.keys(next).length ? { ...rest, [key]: next } : rest;
    });
  const editModel = (patch) => setDraft(selectedKey, (draft) => applyEdits(draft, patch, savedModelForm));
  const discardModelEdits = () => setDraft(selectedKey, () => NO_DRAFT);
  const selectModel = (m) => setSelectedKey(modelKey(m));

  // AGENT & CONFIG
  const [yamlRaw, setYamlRaw] = useState("");
  const [kurallar, setKurallar] = useState("");
  const [tarayiciAyar, setTarayiciAyar] = useState("{}");

  // TOOLS & MCP
  const [toolsData, setToolsData] = useState(null);
  const [toolsNs, setToolsNs] = useState("");
  const [toolsQ, setToolsQ] = useState("");
  const [selectedTool, setSelectedTool] = useState(null);
  const [toolArgsJson, setToolArgsJson] = useState("{}");
  const [toolRunOut, setToolRunOut] = useState("");
  const [mcps, setMcps] = useState([]);
  const [selectedMcps, setSelectedMcps] = useState([]);
  const [mcpForm, setMcpForm] = useState({
    name: "",
    command: "npx",
    args: "",
    url: "",
    enable: true,
  });

  const modelsReqSeqRef = useRef(0);
  const loadModels = async (announce = false) => {
    const reqId = ++modelsReqSeqRef.current;
    setBusy("models", true);
    try {
      const d = await api("/api/models");
      if (reqId !== modelsReqSeqRef.current) return;
      setModelsData(d);
      setSelectedKey((key) => (d.models?.some((m) => modelKey(m) === key) ? key : modelKey(firstModel(d))));
      if (announce) toast(`${(d.models || []).length} model bulundu.`);
    } catch (e) {
      if (reqId === modelsReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (reqId === modelsReqSeqRef.current) setBusy("models", false);
    }
  };

  const [restartFor, setRestartFor] = useState("");
  const saveModelConfig = async (activate = false) => {
    if (!modelForm.id) return;
    setBusy("saveModel", true);
    const key = selectedKey;
    const sent = modelDraft;
    const activeId = modelsData?.active?.model || "";
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({
          ...modelForm,
          activate,
          restart_strata: activate,
          load_vram: activate || Boolean(activeId && modelForm.id === activeId),
        }),
      });
      // Özetleme eşiği motorun değil Minus'un ayarıdır, kendi yerine yazılır.
      if ("compaction_threshold" in sent) await api("/api/models/compaction", { method: "POST", body: JSON.stringify({ id: modelForm.id, percent: modelForm.compaction_threshold }) });
      setRestartFor(r.restart_required ? key : (old) => (activate && old === key ? "" : old));
      if (r.load_error) toast(`Kaydedildi, ama model yüklenemedi: ${r.load_error}`, "err");
      else if (!r.restart_required) toast(r.note || (activate ? `${r.id} kaydedildi ve çalışıyor.` : `${r.id} ayarları kaydedildi.`));
      const effort = String(modelForm["reasoning-effort"] || "").trim().toLowerCase();
      if (effort) onEffortChange?.(effort === "none" ? "off" : effort);
      await loadModels();
      // Kayıt sürerken yazılan yeni değişiklik taslakta kalır.
      setDraft(key, (draft) => Object.fromEntries(Object.entries(draft).filter(([k, v]) => !(k in sent) || !sameValue(v, sent[k]))));
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveModel", false);
    }
  };

  const engineAction = async (action, model = selectedModel) => {
    setBusy("engine", true);
    try {
      let r;
      if (engineOf(model) === "llama") {
        // llama.cpp modeli, modeller.ini kaydı etkinleştirilerek açılır; durdurma sunucunun tamamınadır.
        r = action === "stop"
          ? await api("/api/models/server", { method: "POST", body: JSON.stringify({ action }) })
          : await api("/api/models/configure", { method: "POST", timeoutMs: 0, body: JSON.stringify({ id: model.in_ini || model.id, path: model.path, mmproj: model.ini_config?.mmproj || model.suggested_mmproj || "", activate: true }) });
      } else {
        const payload = { action, model: model?.in_ini || model?.id || "" };
        if (model?.strata_config?.config_path) payload.config_path = model.strata_config.config_path;
        r = await api("/api/strata/server", { method: "POST", body: JSON.stringify(payload) });
      }
      if (r.ok !== false) setRestartFor("");
      if (r.ok === false) toast(r.output || r.error || "İşlem yapılamadı.", "err");
      else toast(r.output || { start: "Model başlatıldı.", stop: "Model durduruldu.", restart: "Model yeniden başlatıldı." }[action]);
      onRefreshStatus?.();
      await loadModels();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("engine", false);
    }
  };

  // Diskten son okunan hâl. Kutudaki metin bundan farklıysa kaydedilmemiştir; yalnız "Yenile" düğmesi üstüne yazar.
  const savedConfigRef = useRef({ yaml: "", kurallar: "", ayar: "{}" });
  const loadConfig = async (announce = false) => {
    setBusy("config", true);
    try {
      const d = await api("/api/config");
      const before = savedConfigRef.current;
      const now = { yaml: d.yaml_raw || "", kurallar: d.kurallar || "", ayar: d.tarayici_ayar || "{}" };
      savedConfigRef.current = now;
      const refresh = (key) => (text) => (announce || text === before[key] ? now[key] : text);
      setYamlRaw(refresh("yaml"));
      setKurallar(refresh("kurallar"));
      setTarayiciAyar(refresh("ayar"));
      if (announce) toast("Ayar dosyaları yeniden okundu.");
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("config", false);
    }
  };

  const saveConfig = async (payload, label = "Ayar") => {
    setBusy("saveConfig", true);
    try {
      await api("/api/config", { method: "POST", body: JSON.stringify(payload) });
      toast(`${label} kaydedildi.`);
      for (const [key, sent] of [["yaml", payload.yaml_raw], ["kurallar", payload.kurallar], ["ayar", payload.tarayici_ayar]]) {
        if (sent !== undefined) savedConfigRef.current[key] = sent;
      }
      await loadConfig();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveConfig", false);
    }
  };

  const toolsReqSeqRef = useRef(0);
  const loadTools = async (announce = false) => {
    const reqId = ++toolsReqSeqRef.current;
    setBusy("tools", true);
    try {
      const [d, m] = await Promise.all([
        api(`/api/tools?ns=${encodeURIComponent(toolsNs)}&q=${encodeURIComponent(toolsQ)}`),
        api("/api/mcps").catch(() => ({ mcps: [] })),
      ]);
      if (reqId !== toolsReqSeqRef.current) return;
      setToolsData(d);
      const list = m.mcps || [];
      setMcps(list);
      setSelectedMcps((prev) => prev.filter((name) => list.some((x) => x.name === name)));
      if (announce) toast(`${(d.tools || []).length} araç, ${list.length} MCP sunucusu bulundu.`);
    } catch (e) {
      if (reqId === toolsReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (reqId === toolsReqSeqRef.current) setBusy("tools", false);
    }
  };

  const runTool = async () => {
    const tName = selectedTool?.name || selectedTool?.ad || "";
    const tNs = selectedTool?.ns || selectedTool?.namespace || "";
    if (!tName) return;
    let parsedArgs = {};
    try {
      parsedArgs = toolArgsJson.trim() ? JSON.parse(toolArgsJson) : {};
    } catch {
      toast("Parametreler geçerli JSON değil.", "err");
      return;
    }
    setBusy("runTool", true);
    setToolRunOut("Çalıştırılıyor…");
    try {
      const res = await api("/api/tools/call", {
        method: "POST",
        body: JSON.stringify({ name: tName, ns: tNs, args: parsedArgs }),
      });
      setToolRunOut(JSON.stringify(res, null, 2));
      toast(`'${tNs ? `${tNs}.` : ""}${tName}' çalıştırıldı.`);
    } catch (e) {
      setToolRunOut(`HATA: ${e.message}`);
      toast(e.message, "err");
    } finally {
      setBusy("runTool", false);
    }
  };

  const fetchSelectedToolSchema = async () => {
    const tName = selectedTool?.name || selectedTool?.ad || "";
    const tNs = selectedTool?.ns || selectedTool?.namespace || "";
    if (!tName) return;
    const key = tNs ? `${tNs}.${tName}` : tName;
    setBusy("toolSchema", true);
    try {
      const r = await api(`/api/tools/schema?arac=${encodeURIComponent(key)}`);
      const schema = r.tool || r;
      setToolRunOut(JSON.stringify(schema, null, 2));
      const props = schema?.inputSchema?.properties || schema?.sema?.properties;
      if (props && typeof props === "object") {
        const sample = {};
        Object.keys(props).forEach((k) => {
          sample[k] =
            props[k]?.default ??
            (props[k]?.type === "number" || props[k]?.type === "integer"
              ? 0
              : props[k]?.type === "boolean"
                ? false
                : props[k]?.type === "array"
                  ? []
                  : props[k]?.type === "object"
                    ? {}
                    : "");
        });
        setToolArgsJson(JSON.stringify(sample, null, 2));
      }
      toast(`'${key}' şeması yüklendi.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("toolSchema", false);
    }
  };

  const saveMcp = async () => {
    const name = mcpForm.name.trim();
    if (!name) return toast("MCP adı gerekli.", "err");
    const isHttp = Boolean((mcpForm.url || "").trim());
    const payload = isHttp
      ? { name, command: "", args: "", url: mcpForm.url.trim(), enable: mcpForm.enable ?? true }
      : { name, command: (mcpForm.command || "").trim(), args: (mcpForm.args || "").trim(), url: "", enable: mcpForm.enable ?? true };
    setBusy("saveMcp", true);
    try {
      await api("/api/mcps", {
        method: "POST",
        body: JSON.stringify(payload),
      });
      toast(`MCP '${name}' eklendi.`);
      setMcpForm({ name: "", command: isHttp ? "" : "npx", args: "", url: "", enable: true });
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveMcp", false);
    }
  };

  const confirmAction = async (opts) => {
    if (typeof askConfirm === "function") return askConfirm(opts);
    return false;
  };

  const deleteMcp = async (name) => {
    const ok = await confirmAction({
      title: "MCP sunucusunu sil",
      description: `"${name}" sunucusu Minus'tan kaldırılacak.`,
      confirmText: "Sil",
      tone: "danger",
      icon: "mcp",
    });
    if (!ok) return;
    try {
      await api(`/api/mcps/${encodeURIComponent(name)}`, { method: "DELETE" });
      toast(`MCP '${name}' silindi.`);
      setSelectedMcps((prev) => prev.filter((x) => x !== name));
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const bulkDeleteMcps = async () => {
    if (!selectedMcps.length) return;
    const ok = await confirmAction({
      title: `${selectedMcps.length} MCP sunucusunu sil`,
      description: "Seçili tüm MCP sunucuları kalıcı olarak kaldırılacak.",
      confirmText: "Hepsini sil",
      tone: "danger",
      icon: "mcp",
    });
    if (!ok) return;
    setBusy("bulkMcp", true);
    try {
      const results = await Promise.allSettled(
        selectedMcps.map((name) => api(`/api/mcps/${encodeURIComponent(name)}`, { method: "DELETE" }))
      );
      const okCount = results.filter((r) => r.status === "fulfilled").length;
      const failCount = results.length - okCount;
      if (failCount === 0) {
        toast(`${okCount} MCP silindi.`);
      } else {
        toast(`${okCount} MCP silindi, ${failCount} tanesi silinemedi.`, "err");
      }
      setSelectedMcps([]);
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("bulkMcp", false);
    }
  };

  const toggleMcpEnabled = async (mcp) => {
    const name = String(mcp?.name || "").trim();
    if (!name) return;
    const currentlyEnabled = mcp?.enabled !== false && mcp?.enable !== false;
    const nextEnabled = !currentlyEnabled;
    const argsPayload = Array.isArray(mcp?.args)
      ? mcp.args.map((a) => String(a ?? ""))
      : String(mcp?.args || "");
    setBusy(`toggleMcp:${name}`, true);
    try {
      await api("/api/mcps", {
        method: "POST",
        body: JSON.stringify({
          name,
          command: String(mcp?.command || ""),
          args: argsPayload,
          url: String(mcp?.url || ""),
          enable: nextEnabled,
        }),
      });
      toast(`MCP '${name}' ${nextEnabled ? "açıldı" : "kapatıldı"}.`);
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy(`toggleMcp:${name}`, false);
    }
  };

  return {
    modelsData, selectedModel, modelForm, modelDraft, drafts, editModel, discardModelEdits,
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar, savedConfigRef,
    toolsData, toolsNs, setToolsNs, toolsQ, setToolsQ, selectedTool, setSelectedTool,
    toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
    loadModels, selectModel, restartFor,
    setRestartFor,
    saveModelConfig, engineAction,
    loadConfig, saveConfig, loadTools, runTool, fetchSelectedToolSchema,
    saveMcp, toggleMcpEnabled, confirmAction, deleteMcp, bulkDeleteMcps,
  };
}
