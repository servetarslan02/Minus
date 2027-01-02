import { useState, useRef } from 'react';
import { api } from '../../api.js';

// Ayar dosyaları.
export function useStudioConfig({ setBusy, toast, onRefreshStatus }) {
  const [yamlRaw, setYamlRaw] = useState("");
  const [kurallar, setKurallar] = useState("");
  const [tarayiciAyar, setTarayiciAyar] = useState("{}");

  // TOOLS & MCP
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
  return {
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar, savedConfigRef,
    loadConfig, saveConfig,
  };
}
