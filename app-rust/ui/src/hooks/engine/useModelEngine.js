import { useEffect, useEffectEvent, useMemo } from "react";
import { canStart, engineState } from "../../utils/engine/engineState.js";
import { engineOf } from "../../utils/engine/engines.js";
import { modelKey } from "../../utils/engine/modelSettings.js";
import { modelTitle } from "../../utils/engine/pickModels.js";

/** Modeller ve Model ayarları sayfalarının ortak bilgisi: modeller, motorun durumu, seçili modelin hazır olup olmadığı. */
export function useModelEngine({ status, modelsData, selectedModel, onPollStatus, live = true }) {
  const poll = useEffectEvent(() => onPollStatus?.());
  useEffect(() => {
    poll();
    const timer = setInterval(() => !document.hidden && poll(), live ? 1000 : 3000);
    return () => clearInterval(timer);
  }, [live]);

  // Sabit sıralama: model başlatıldığında veya kaydedildiğinde satırlar yer değiştirmez.
  const models = useMemo(() => {
    const score = (m) => (m.has_strata_config || (engineOf(m) === "llama" && !m.missing_on_disk) ? 2 : 0) + (m.is_complete ? 1 : 0);
    return (modelsData?.models || [])
      .filter((m) => m.kind !== "embedding")
      .sort((a, b) => score(b) - score(a) || modelTitle(a).localeCompare(modelTitle(b), "tr") || modelKey(a).localeCompare(modelKey(b)));
  }, [modelsData]);

  const engine = engineState(status, modelsData);
  const runningModel = models.find((m) => engine.isLive(m)) || null;
  const profile = selectedModel?.strata_config || null;
  const llama = Boolean(selectedModel) && engineOf(selectedModel) === "llama";
  const hasProfile = Boolean(selectedModel?.has_strata_config && profile);
  return {
    models, engine, runningModel, profile, llama, hasProfile,
    ready: llama || hasProfile,
    startable: Boolean(selectedModel) && canStart(selectedModel, status),
    isRunning: (m) => engine.up && engine.isLive(m),
    isStarting: (m) => engine.starting && engine.isLive(m),
  };
}
