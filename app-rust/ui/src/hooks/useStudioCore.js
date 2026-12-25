import { useState } from "react";
import { api } from "../api.js";

export function useStudioCore({ tab, setBusy, toast, askConfirm, onRefreshStatus }) {
  // MODELS
  const [modelsData, setModelsData] = useState(null);
  const [selectedModel, setSelectedModel] = useState(null);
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
  const loadModels = async (announce = false) => {
    setBusy("models", true);
    try {
      const d = await api("/api/models");
      setModelsData(d);
      setIniRaw(d.ini_raw || "");
      const star = d.ini_sections?.["*"] || {};
      const matchCurrent = selectedModel
        ? d.models?.find((m) => m.id === selectedModel.id && m.path === selectedModel.path)
        : null;
      const first =
        matchCurrent ||
        d.models?.find((m) => m.in_ini && m.in_ini === d.active?.model) ||
        d.models?.find((m) => m.is_complete && m.kind === "llm") ||
        d.models?.[0];
      if (first) selectModelForEdit(first, star, d);
      if (announce) toast(`${(d.models || []).length} model tarandı.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("models", false);
    }
  };

  const selectModelForEdit = (m, starOverride, dataOverride) => {
    const d = dataOverride || modelsData;
    const star = starOverride || d?.ini_sections?.["*"] || {};
    const ic = m.ini_config || {};
    const yc = m.yaml_config || {};
    const opts = yc.provider_opts || {};
    const extra = opts.extra_body?.chat_template_kwargs || {};
    const rawEffort = String(
      ic["reasoning-effort"] || extra.reasoning_effort || star["reasoning-effort"] || "high"
    );
    const effortNorm = rawEffort === "none" ? "off" : rawEffort === "medium" ? "high" : rawEffort;
    setSelectedModel(m);
    setModelForm({
      id: m.in_ini || m.id,
      path: m.path || "",
      mmproj: ic.mmproj || m.suggested_mmproj || "",
      "ctx-size": String(ic["ctx-size"] || opts.context_size || star["ctx-size"] || 131072),
      max_tokens: String(yc.max_tokens || 12288),
      "n-gpu-layers": String(ic["n-gpu-layers"] || star["n-gpu-layers"] || "auto"),
      "flash-attn": String(ic["flash-attn"] || star["flash-attn"] || "on"),
      "cache-type-k": String(ic["cache-type-k"] || star["cache-type-k"] || "q4_0"),
      "cache-type-v": String(ic["cache-type-v"] || star["cache-type-v"] || "q4_0"),
      "batch-size": String(ic["batch-size"] || star["batch-size"] || 512),
      "ubatch-size": String(ic["ubatch-size"] || star["ubatch-size"] || 512),
      parallel: String(ic.parallel || star.parallel || 1),
      temp: String(ic.temp ?? yc.temperature ?? star.temp ?? 0.8),
      "top-p": String(ic["top-p"] ?? yc.top_p ?? star["top-p"] ?? 0.95),
      "top-k": String(ic["top-k"] ?? opts.top_k ?? star["top-k"] ?? 64),
      compaction_threshold: String(yc.compaction_threshold ?? 0.92),
      "reasoning-effort": ["xhigh", "high", "low", "off"].includes(effortNorm) ? effortNorm : "high",
    });
  };

  const saveModelConfig = async (activate = false) => {
    if (!modelForm.id) return;
    setBusy("saveModel", true);
    const activeId = modelsData?.active?.model || "";
    const shouldApplyLive = activate || Boolean(activeId && modelForm.id === activeId);
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        body: JSON.stringify({
          ...modelForm,
          activate,
          load_vram: shouldApplyLive,
          restart_agent: shouldApplyLive,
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
    const map = { agent: "/api/agent/control", llama: "/api/models/server" };
    if (!map[type]) return;
    setBusy(`svc_${type}`, true);
    try {
      const r = await api(map[type], {
        method: "POST",
        body: JSON.stringify({ action, model }),
      });
      if (r.ok === false) toast(r.output || r.error || "İşlem başarısız", "err");
      else toast(`${type}: ${action} tamamlandı.`);
      onRefreshStatus?.();
      if (tab === "models") loadModels();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy(`svc_${type}`, false);
    }
  };

  const loadConfig = async (announce = false) => {
    setBusy("config", true);
    try {
      const d = await api("/api/config");
      setYamlRaw(d.yaml_raw || "");
      setKurallar(d.kurallar || "");
      setTarayiciAyar(d.tarayici_ayar || "{}");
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
      const r = await api("/api/config", { method: "POST", body: JSON.stringify(payload) });
      toast(`${label} kaydedildi${r.agent_restarted ? " · ajan yenilendi" : ""}.`);
      await loadConfig();
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveConfig", false);
    }
  };

  const loadTools = async (announce = false) => {
    setBusy("tools", true);
    try {
      const [d, m] = await Promise.all([
        api(`/api/tools?ns=${encodeURIComponent(toolsNs)}&q=${encodeURIComponent(toolsQ)}`),
        api("/api/mcps").catch(() => ({ mcps: [] })),
      ]);
      setToolsData(d);
      const list = m.mcps || [];
      setMcps(list);
      setSelectedMcps((prev) => prev.filter((name) => list.some((x) => x.name === name)));
      if (announce) toast(`${(d.tools || []).length} araç · ${list.length} MCP tarandı.`);
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("tools", false);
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
      ? { name, command: "", args: "", url: mcpForm.url.trim(), enable: mcpForm.enable ?? true, restart_agent: true }
      : { name, command: (mcpForm.command || "").trim(), args: (mcpForm.args || "").trim(), url: "", enable: mcpForm.enable ?? true, restart_agent: true };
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
    return true;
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

  return {
    modelsData, selectedModel, modelForm, setModelForm, iniRaw, setIniRaw,
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar,
    toolsData, toolsNs, setToolsNs, toolsQ, setToolsQ, selectedTool, setSelectedTool,
    toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
    loadModels, selectModelForEdit, saveModelConfig, saveIniRaw, svcAction,
    loadConfig, saveConfig, loadTools, runTool, fetchSelectedToolSchema,
    saveMcp, confirmAction, deleteMcp, bulkDeleteMcps,
  };
}
