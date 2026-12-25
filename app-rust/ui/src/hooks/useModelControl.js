import { api } from "../api.js";

export function useModelControl({ setModelPopOpen, setSvcPopOpen, loadModels, refreshStatus, toast }) {
  const quickSvc = async (type, action) => {
    const map = {
      agent: "/api/agent/control",
      llama: "/api/models/server",
    };
    if (!map[type]) return;
    toast(`${type}: ${action}…`);
    try {
      const r = await api(map[type], {
        method: "POST",
        body: JSON.stringify({ action }),
      });
      if (r.ok === false) toast(r.output || r.error || "Başarısız", "err");
      else toast(`${type} (${action}) tamamlandı.`);
      refreshStatus();
      loadModels();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const activateModel = async (m) => {
    setModelPopOpen(false);
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        body: JSON.stringify({
          id: m.in_ini || m.id,
          path: m.path,
          mmproj: m.ini_config?.mmproj || m.suggested_mmproj || "",
          activate: true,
          restart_agent: true,
        }),
      });
      if (r?.load_error) {
        toast(`Model yükleme hatası: ${r.load_error}`, "err");
      } else {
        toast(`Aktif model: ${m.in_ini || m.id}`);
      }
      refreshStatus();
      loadModels();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  return { quickSvc, activateModel };
}
