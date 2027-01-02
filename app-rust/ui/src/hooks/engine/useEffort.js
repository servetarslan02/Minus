import { writeStored, readStored } from "../../utils/app/storage.js";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../../api.js";
// Düşünme düzeyi: seçim saklanır ve etkin modele yazılır.
export function useEffort({ modelsData, status, toast }) {
  const [effort, setEffortState] = useState(() => {
    return readStored("minus_effort", "high");
  });
  const effortSyncedFromModelsRef = useRef(false);
  useEffect(() => {
    writeStored("minus_effort", effort);
  }, [effort]);
  const setEffort = useCallback((next, syncBackend = true) => {
    const raw = String(next || "high").trim().toLowerCase();
    const norm = raw === "none" ? "off" : raw;
    if (!["off", "low", "medium", "high", "xhigh"].includes(norm)) return;
    effortSyncedFromModelsRef.current = true;
    setEffortState(norm);
    if (!syncBackend) return;
    const activeId = modelsData?.active?.model || status?.active?.model || "";
    if (!activeId) return;
    api("/api/models/configure", {
      method: "POST",
      body: JSON.stringify({
        id: activeId,
        "reasoning-effort": norm,
        activate: false,
        restart_strata: false,
        load_vram: false,
      }),
    }).catch((e) => toast(`Düşünme düzeyi modele kaydedilemedi: ${e.message}`, "err"));
  }, [modelsData, status, toast]);
  useEffect(() => {
    if (effortSyncedFromModelsRef.current || !modelsData?.models?.length) return;
    const activeId = modelsData?.active?.model || "";
    const m =
      modelsData.models.find((x) => x.active_strata) ||
      modelsData.models.find((x) => x.id === activeId || x.in_ini === activeId) ||
      modelsData.models.find((x) => x.has_strata_config) ||
      modelsData.models[0];
    if (!m) return;
    const raw = String(
      m.strata_config?.effort ||
      m.yaml_config?.provider_opts?.extra_body?.chat_template_kwargs?.reasoning_effort ||
      m.ini_config?.["reasoning-effort"] ||
      ""
    ).trim().toLowerCase();
    const norm = raw === "none" ? "off" : raw;
    if (["off", "low", "medium", "high", "xhigh"].includes(norm)) {
      effortSyncedFromModelsRef.current = true;
      setEffortState(norm);
    }
  }, [modelsData]);

  return { effort, setEffort };
}
