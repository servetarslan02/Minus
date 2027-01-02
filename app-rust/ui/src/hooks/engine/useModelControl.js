import { modelTitle } from "../../utils/engine/pickModels.js";
import { api } from "../../api.js";

export function useModelControl({ setModelSwitching, loadModels, refreshStatus, toast }) {
  const quickSvc = async (type, action) => {
    const map = {
      llama: "/api/models/server",
      strata: "/api/strata/server",
    };
    if (!map[type]) return;
    const name = { llama: "llama.cpp", strata: "Strata" }[type];
    toast(`${name} ${action === "stop" ? "durduruluyor" : "başlatılıyor"}.`, "info");
    try {
      const r = await api(map[type], {
        method: "POST",
        body: JSON.stringify({ action }),
      });
      if (r.ok === false) toast(r.output || r.error || "Başarısız", "err");
      else toast(r.output || `${name} ${action === "stop" ? "durdu" : "başladı"}.`);
      refreshStatus();
      loadModels();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const activateModel = async (m) => {
    setModelSwitching?.(true);
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({
          id: m.in_ini || m.id,
          path: m.path,
          mmproj: m.ini_config?.mmproj || m.suggested_mmproj || "",
          strata_config_path: m.strata_config?.config_path || "",
          activate: true,
        }),
      });
      if (r?.load_error) {
        toast(`Model yüklenemedi: ${r.load_error}`, "err");
      } else if (r?.note) {
        toast(r.note);
      } else {
        toast(`${modelTitle(m)} kullanılıyor.`);
      }
      await refreshStatus();
      loadModels();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setModelSwitching?.(false);
    }
  };

  return { quickSvc, activateModel };
}
