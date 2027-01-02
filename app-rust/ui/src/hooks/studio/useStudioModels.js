import { useState, useMemo, useRef } from 'react';
import { modelKey, savedForm, applyEdits, sameValue } from '../../utils/engine/modelSettings.js';
import { api } from '../../api.js';
import { NO_DRAFT, firstModel } from './useStudioCore.js';
import { useEngineAction } from './useEngineAction.js';

// Model listesi, model ayarları ve motor.
export function useStudioModels({ setBusy, toast, onEffortChange, onRefreshStatus }) {
  const [modelsData, setModelsData] = useState(null);
  const [selectedKey, setSelectedKey] = useState("");
  const [drafts, setDrafts] = useState({});
  const selectedModel = useMemo(
    () => (modelsData?.models || []).find((m) => modelKey(m) === selectedKey) || null,
    [modelsData, selectedKey]
  );
  const savedModelForm = useMemo(
    () => (selectedModel ? savedForm(selectedModel, modelsData?.ini_sections?.["*"] || {}) : {}),
    [selectedModel, modelsData]
  );
  const modelDraft = drafts[selectedKey] || NO_DRAFT;
  const modelForm = useMemo(() => ({ ...savedModelForm, ...modelDraft }), [savedModelForm, modelDraft]);
  const setDraft = (key, update) =>
    setDrafts((all) => {
      const next = update(all[key] || NO_DRAFT);
      const { [key]: _old, ...rest } = all;
      return Object.keys(next).length ? { ...rest, [key]: next } : rest;
    });
  const editModel = (patch) => setDraft(selectedKey, (draft) => applyEdits(draft, patch, savedModelForm));
  const discardModelEdits = () => setDraft(selectedKey, () => NO_DRAFT);
  const selectModel = (m) => setSelectedKey(modelKey(m));

  // AGENT & CONFIG
  const modelsReqSeqRef = useRef(0);
  const loadModels = async (announce = false) => {
    const reqId = ++modelsReqSeqRef.current;
    setBusy("models", true);
    try {
      const d = await api("/api/models");
      if (reqId !== modelsReqSeqRef.current) return;
      setModelsData(d);
      setSelectedKey((key) => (d.models?.some((m) => modelKey(m) === key) ? key : modelKey(firstModel(d))));
      if (announce) toast(`${(d.models || []).length} model bulundu.`);
    } catch (e) {
      if (reqId === modelsReqSeqRef.current) toast(e.message, "err");
    } finally {
      if (reqId === modelsReqSeqRef.current) setBusy("models", false);
    }
  };

  const [restartFor, setRestartFor] = useState("");
  const saveModelConfig = async (activate = false) => {
    if (!modelForm.id) return;
    setBusy("saveModel", true);
    const key = selectedKey;
    const sent = modelDraft;
    const activeId = modelsData?.active?.model || "";
    try {
      const r = await api("/api/models/configure", {
        method: "POST",
        timeoutMs: 0,
        body: JSON.stringify({
          ...modelForm,
          activate,
          restart_strata: activate,
          load_vram: activate || Boolean(activeId && modelForm.id === activeId),
        }),
      });
      // Özetleme eşiği motorun değil Minus'un ayarıdır, kendi yerine yazılır.
      if ("compaction_threshold" in sent) await api("/api/models/compaction", { method: "POST", body: JSON.stringify({ id: modelForm.id, percent: modelForm.compaction_threshold }) });
      setRestartFor(r.restart_required ? key : (old) => (activate && old === key ? "" : old));
      if (r.load_error) toast(`Kaydedildi, ama model yüklenemedi: ${r.load_error}`, "err");
      else if (!r.restart_required) toast(r.note || (activate ? `${r.id} kaydedildi ve çalışıyor.` : `${r.id} ayarları kaydedildi.`));
      const effort = String(modelForm["reasoning-effort"] || "").trim().toLowerCase();
      if (effort) onEffortChange?.(effort === "none" ? "off" : effort);
      await loadModels();
      // Kayıt sürerken yazılan yeni değişiklik taslakta kalır.
      setDraft(key, (draft) => Object.fromEntries(Object.entries(draft).filter(([k, v]) => !(k in sent) || !sameValue(v, sent[k]))));
      onRefreshStatus?.();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      setBusy("saveModel", false);
    }
  };

  const { engineAction } = useEngineAction({ selectedModel, setBusy, setRestartFor, toast, onRefreshStatus, loadModels });
  return {
    modelsData, selectedModel, modelForm, modelDraft, drafts, editModel, discardModelEdits, loadModels,
    selectModel, restartFor, setRestartFor, saveModelConfig, engineAction,
  };
}
