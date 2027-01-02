import { useStudioMcps } from './useStudioMcps.js';
import { useStudioTools } from './useStudioTools.js';
import { useStudioConfig } from './useStudioConfig.js';
import { useStudioModels } from './useStudioModels.js';

export const NO_DRAFT = Object.freeze({});
const idOf = (v) => String(v || "").trim().toLowerCase();

/** Ayarlar açılınca gösterilecek model: çalışan, başlayan, seçili olan, sonra hazır olan ilk model. */
export function firstModel(d) {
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
  const {
    modelsData, selectedModel, modelForm, modelDraft, drafts, editModel, discardModelEdits, loadModels,
    selectModel, restartFor, setRestartFor, saveModelConfig, engineAction,
  } = useStudioModels({ setBusy, toast, onEffortChange, onRefreshStatus });

  // Diskten son okunan hâl. Kutudaki metin bundan farklıysa kaydedilmemiştir; yalnız "Yenile" düğmesi üstüne yazar.
  const {
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar, savedConfigRef,
    loadConfig, saveConfig,
  } = useStudioConfig({ setBusy, toast, onRefreshStatus });

  const {
    loadTools, mcps, setMcps, selectedMcps, setSelectedMcps, toolsData, toolsNs, setToolsNs, toolsQ,
    setToolsQ, selectedTool, setSelectedTool, toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    runTool,
  } = useStudioTools({ setBusy, toast });

  const {
    mcpForm, setMcpForm, saveMcp, toggleMcpEnabled,
    confirmAction, deleteMcp, bulkDeleteMcps,
  } = useStudioMcps({ toast, setBusy, loadTools, onRefreshStatus, askConfirm, mcps, setMcps, selectedMcps, setSelectedMcps });

  return {
    modelsData, selectedModel, modelForm, modelDraft, drafts, editModel, discardModelEdits,
    yamlRaw, setYamlRaw, kurallar, setKurallar, tarayiciAyar, setTarayiciAyar, savedConfigRef,
    toolsData, toolsNs, setToolsNs, toolsQ, setToolsQ, selectedTool, setSelectedTool,
    toolArgsJson, setToolArgsJson, toolRunOut, setToolRunOut,
    mcps, selectedMcps, setSelectedMcps, mcpForm, setMcpForm,
    loadModels, selectModel, restartFor,
    setRestartFor,
    saveModelConfig, engineAction,
    loadConfig, saveConfig, loadTools, runTool,
    saveMcp, toggleMcpEnabled, confirmAction, deleteMcp, bulkDeleteMcps,
  };
}
