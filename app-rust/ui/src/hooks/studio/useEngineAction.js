import { engineOf } from '../../utils/engine/engines.js';
import { api } from '../../api.js';

// Motoru başlatma, durdurma, yeniden başlatma.
export function useEngineAction({ selectedModel, setBusy, setRestartFor, toast, onRefreshStatus, loadModels }) {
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
  return { engineAction };
}
