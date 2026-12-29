import { api } from "../api.js";

export function useModelControl({ setModelPopOpen, setSvcPopOpen, setModelSwitching, loadModels, refreshStatus, toast }) {
  const quickSvc = async (type, action) => {
    const map = {
      agent: "/api/agent/control",
      llama: "/api/models/server",
      strata: "/api/strata/server",
    };
    if (!map[type]) return;
    toast(`${type}: ${action}…`);
    try {
      const r = await api(map[type], {
        method: "POST",
        body: JSON.stringify({ action }),
      });
      if (r.ok === false) toast(r.output || r.error || "Başarısız", "err");
      else toast(r.output || `${type} (${action}) tamamlandı.`);
      refreshStatus();
      loadModels();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const activateModel = async (m) => {
    setModelPopOpen(false);
    setModelSwitching?.(true);
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        body: JSON.stringify({
          id: m.in_ini || m.id,
          path: m.path,
          mmproj: m.ini_config?.mmproj || m.suggested_mmproj || "",
          strata_config_path: m.strata_config?.config_path || "",
          activate: true,
          restart_agent: true,
        }),
      });
      if (r?.load_error) {
        toast(`Model yükleme hatası: ${r.load_error}`, "err");
      } else if (r?.note) {
        toast(r.note);
      } else {
        toast(`Aktif model: ${m.in_ini || m.id}`);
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
