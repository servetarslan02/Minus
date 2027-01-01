import { useRef, useState } from "react";
import { api } from "../api.js";

export function useStudioCore({ tab, setBusy, toast, askConfirm, onRefreshStatus, onEffortChange }) {
  // MODELS
  const [modelsData, setModelsData] = useState(null);
  const [selectedModel, setSelectedModel] = useState(null);
  const selectedModelRef = useRef(null);
  const [modelForm, setModelForm] = useState({});
  const [iniRaw, setIniRaw] = useState("");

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

  // SKILLS
  const modelsReqSeqRef = useRef(0);
  const loadModels = async (announce = false) => {
    const reqId = ++modelsReqSeqRef.current;
    setBusy("models", true);
    try {
      const d = await api("/api/models");
      if (reqId !== modelsReqSeqRef.current) return;
      setModelsData(d);
      setIniRaw(d.ini_raw || "");
      const star = d.ini_sections?.["*"] || {};
      const cur = selectedModelRef.current;
      const curCfg = String(cur?.strata_config?.config_path || "").toLowerCase();
      const matchCurrent = cur
        ? (curCfg && d.models?.find((m) => String(m?.strata_config?.config_path || "").toLowerCase() === curCfg)) ||
          d.models?.find((m) => m.id === cur.id && m.path === cur.path) ||
          d.models?.find((m) => m.id === cur.id)
        : null;
      const isStrataItem = (m) => m?.provider === "strata" || m?.kind === "strata";
      const activeCfgPath = String(d.active_strata_config_path || "").trim().replace(/\\/g, "/").toLowerCase();
      const activeStrataId = String(d.active_strata_model_id || "").trim().toLowerCase();
      const activeYamlId = String(d.active?.model || "").trim().toLowerCase();
      const matchesId = (m, target) => {
        if (!m || !target) return false;
        const mid = String(m.id || "").trim().toLowerCase();
        const mn = String(m.strata_config?.model_name || "").trim().toLowerCase();
        return mid === target || mn === target || mid === `strata-${target}` || (mn && `strata-${mn}` === target);
      };
      const matchActiveConfig =
        (activeCfgPath &&
          d.models?.find(
            (m) => String(m?.strata_config?.config_path || "").trim().replace(/\\/g, "/").toLowerCase() === activeCfgPath
          )) ||
        (activeStrataId && d.models?.find((m) => matchesId(m, activeStrataId))) ||
        (activeYamlId && d.models?.find((m) => matchesId(m, activeYamlId))) ||
        null;
      const first =
        matchCurrent ||
        d.models?.find((m) => m.active_strata) ||
        d.models?.find((m) => m.starting_strata) ||
        matchActiveConfig ||
        d.models?.find((m) => isStrataItem(m) && m.has_strata_config) ||
        d.models?.find((m) => isStrataItem(m)) ||
        d.models?.[0];
      if (first) selectModelForEdit(first, star, d);
      if (announce) toast(`${(d.models || []).length} model tarandı.`);
    } catch (e) {
      if (reqId === modelsReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (reqId === modelsReqSeqRef.current) setBusy("models", false);
    }
  };

  const selectModelForEdit = (m, starOverride, dataOverride) => {
    const d = dataOverride || modelsData;
    const star = starOverride || d?.ini_sections?.["*"] || {};
    const ic = m.ini_config || {};
    const yc = m.yaml_config || {};
    const sc = m.strata_config || {};
    const opts = yc.provider_opts || {};
    const extra = opts.extra_body?.chat_template_kwargs || {};
    const rawEffort = String(
      sc.effort || ic["reasoning-effort"] || extra.reasoning_effort || star["reasoning-effort"] || "high"
    );
    const effortNorm = rawEffort === "none" ? "off" : rawEffort;
    const samp = sc.sampling || {};
    selectedModelRef.current = m;
    setSelectedModel(m);
    setModelForm({
      id: m.in_ini || m.id,
      path: m.path || "",
      mmproj: ic.mmproj || m.suggested_mmproj || "",
      "ctx-size": String(sc.max_context ?? ic["ctx-size"] ?? opts.context_size ?? star["ctx-size"] ?? 131072),
      max_tokens: String(yc.max_tokens ?? ic.max_tokens ?? 12288),
      "n-gpu-layers": String(ic["n-gpu-layers"] ?? star["n-gpu-layers"] ?? "auto"),
      "flash-attn": String(ic["flash-attn"] ?? star["flash-attn"] ?? "on"),
      "cache-type-k": String(ic["cache-type-k"] ?? star["cache-type-k"] ?? "q4_0"),
      "cache-type-v": String(ic["cache-type-v"] ?? star["cache-type-v"] ?? "q4_0"),
      "batch-size": String(ic["batch-size"] ?? star["batch-size"] ?? 512),
      "ubatch-size": String(ic["ubatch-size"] ?? star["ubatch-size"] ?? 512),
      parallel: String(ic.parallel ?? star.parallel ?? 1),
      temp: String(samp.temperature ?? ic.temp ?? yc.temperature ?? star.temp ?? 0.8),
      "top-p": String(samp.top_p ?? ic["top-p"] ?? yc.top_p ?? star["top-p"] ?? 0.95),
      "top-k": String(samp.top_k ?? ic["top-k"] ?? opts.top_k ?? star["top-k"] ?? 64),
      compaction_threshold: String(yc.compaction_threshold ?? ic.compaction_threshold ?? 0.95),
      "reasoning-effort": ["off", "low", "medium", "high", "xhigh", "max"].includes(effortNorm) ? effortNorm : "high",
      strata_config_path: sc.config_path || "",
      strata_kv: String(sc.kv || "int8"),
      strata_kv_grow: sc.kv_grow !== undefined ? Boolean(sc.kv_grow) : false,
      strata_kv_resident: String(sc.kv_resident ?? "0"),
      strata_prompt_cache_spread: sc.prompt_cache_spread !== undefined ? Boolean(sc.prompt_cache_spread) : false,
      strata_vram_elastic: sc.vram_elastic !== undefined ? Boolean(sc.vram_elastic) : false,
      strata_mtp_mode: String(sc.mtp_mode || "auto"),
      strata_drafting: String(sc.drafting || "auto"),
      strata_batch_mtp: sc.batch_mtp !== undefined ? Boolean(sc.batch_mtp) : false,
      strata_parallel: String(sc.parallel ?? "1"),
      strata_reasoning_budget_tokens: String(sc.reasoning_budget_tokens ?? "0"),
      strata_fit_max_tokens: sc.fit_max_tokens !== undefined ? Boolean(sc.fit_max_tokens) : true,
      strata_effort_position: String(sc.effort_position || "start"),
      strata_anthropic_thinking: String(sc.anthropic_thinking || "model"),
      strata_idle_unload_s: String(sc.idle_unload_s ?? "0"),
      strata_lazy_load: sc.lazy_load !== undefined ? Boolean(sc.lazy_load) : false,
      strata_engine_silence_s: String(sc.engine_silence_s ?? "300"),
      strata_api_monitor: sc.api_monitor !== undefined ? Boolean(sc.api_monitor) : false,
      strata_aliases: String(sc.aliases || ""),
      strata_vision_tokens: String(sc.vision_tokens ?? "1024"),
      strata_vision_min_tokens: String(sc.vision_min_tokens ?? "0"),
      strata_min_p: String(samp.min_p ?? "0"),
      strata_repetition_penalty: String(samp.repetition_penalty ?? "1.0"),
      strata_presence_penalty: String(samp.presence_penalty ?? "0"),
      strata_frequency_penalty: String(samp.frequency_penalty ?? "0"),
      strata_penalty_last_n: String(samp.penalty_last_n ?? "64"),
      strata_seed: samp.seed !== undefined && samp.seed !== null ? String(samp.seed) : "",
      strata_expert_cache: String(sc.expert_cache || "auto"),
      strata_vram_reserve: String(sc.vram_reserve_mib ?? "512"),
      strata_prefill: String(sc.prefill ?? "4096"),
      strata_spec: String(sc.spec ?? "3"),
      strata_spec_min_p: String(sc.spec_min_p ?? "0.5"),
      strata_resource_profile: sc.resource_profile === "performance" ? "performance" : "work",
      strata_vision: sc.vision !== undefined ? Boolean(sc.vision) : true,
      strata_ram_keep_gib: String(sc.ram_keep_gib ?? "5"),
    });
  };

  const saveModelConfig = async (activate = false, opts = {}) => {
    if (!modelForm.id) return;
    setBusy("saveModel", true);
    const activeId = modelsData?.active?.model || "";
    const shouldApplyLive = activate || Boolean(activeId && modelForm.id === activeId);
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({
          ...modelForm,
          activate,
          restart_strata: Boolean(opts?.restartStrata),
          load_vram: shouldApplyLive,
        }),
      });
      if (r.load_error) {
        toast(`Kaydedildi fakat yükleme hatası: ${r.load_error}`, "err");
      } else if (r.note) {
        toast(r.note);
      } else {
        toast(
          shouldApplyLive
            ? `'${r.id}' kaydedildi ve canlı uygulandı.`
            : `'${r.id}' parametreleri kaydedildi.`
        );
      }
      if (modelForm["reasoning-effort"]) {
        const rawEff = String(modelForm["reasoning-effort"]).trim().toLowerCase();
        onEffortChange?.(rawEff === "none" ? "off" : rawEff);
      }
      await loadModels();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveModel", false);
    }
  };

  const saveIniRaw = async () => {
    setBusy("saveIni", true);
    try {
      const r = await api("/api/models/ini", {
        method: "POST",
        body: JSON.stringify({ raw: iniRaw, restart_llama: true }),
      });
      toast(
        r.llama_restarted
          ? "modeller.ini kaydedildi ve llama-server yenilendi."
          : "modeller.ini kaydedildi."
      );
      await loadModels();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveIni", false);
    }
  };

  const svcAction = async (type, action, model = "") => {
    const map = {
      llama: "/api/models/server",
      strata: "/api/strata/server",
    };
    if (!map[type]) return;
    setBusy(`svc_${type}`, true);
    try {
      const payload = { action, model };
      if (type === "strata") {
        const cur = selectedModelRef.current || selectedModel;
        const cfgPath = cur?.strata_config?.config_path || modelForm?.strata_config_path || "";
        if (cfgPath) payload.config_path = cfgPath;
      }
      const r = await api(map[type], {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (r.ok === false) toast(r.output || r.error || "İşlem başarısız", "err");
      else toast(r.output || `${type}: ${action} tamamlandı.`);
      onRefreshStatus?.();
      if (tab === "models") await loadModels();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy(`svc_${type}`, false);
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
      if (announce) toast("Yapılandırma dosyaları yenilendi.");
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
      if (announce) toast(`${(d.tools || []).length} araç · ${list.length} MCP tarandı.`);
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
      toast("Geçersiz JSON parametreleri.", "err");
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
      title: "MCP Sunucusunu Sil",
      description: `"${name}" MCP sunucusu yapılandırmadan kaldırılacak.`,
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
      title: `${selectedMcps.length} MCP Sunucusunu Sil`,
      description: "Seçili tüm MCP sunucuları kalıcı olarak kaldırılacak.",
      confirmText: "Tümünü Sil",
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
      toast(`MCP '${name}' ${nextEnabled ? "etkinleştirildi" : "pasifleştirildi"}.`);
      await loadTools();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy(`toggleMcp:${name}`, false);
    }
  };

  return {
    modelsData, selectedModel, modelForm, setModelForm, iniRaw, setIniRaw,
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar,
    toolsData, toolsNs, setToolsNs, toolsQ, setToolsQ, selectedTool, setSelectedTool,
    toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
    loadModels, selectModelForEdit, saveModelConfig, saveIniRaw, svcAction,
    loadConfig, saveConfig, loadTools, runTool, fetchSelectedToolSchema,
    saveMcp, toggleMcpEnabled, confirmAction, deleteMcp, bulkDeleteMcps,
  };
}
