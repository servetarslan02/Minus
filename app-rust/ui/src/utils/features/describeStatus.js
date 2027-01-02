// Durum yanıtından ekranın okuduğu bayraklar.
export function describeStatus({
  sessions, sessionId, status, slots, sessionCtxById, browserOpen, reviewOpen, previewArtifact,
  modelSwitching, strataUpdate, modelLoadingRef,
}) {
  const activeSession = sessions.find((s) => s.id === sessionId) || null;
  const activeModel = status?.active?.model || "Model yükleniyor…";
  const activeCtx = status?.active?.cloud_provider
    ? (Number(status?.active?.context_size || 0) || 128000)
    : (Number(slots?.n_ctx || 0) || status?.active?.context_size || 262144);
  const currentSessionCtx = sessionId ? sessionCtxById[sessionId] || 0 : 0;
  const rightDrawerOpen = Boolean(browserOpen || reviewOpen || previewArtifact);
  const llamaUp = Boolean(status?.services?.llama?.running);
  const strataUp = Boolean(status?.services?.strata?.running);
  const modelUp = llamaUp || strataUp;
  const cloudActive = Boolean(status?.active?.cloud_provider);
  const modelReady = modelUp || cloudActive;
  const strataStarting = Boolean(status?.services?.strata?.starting);
  const strataNotReady = Boolean(status?.services?.strata?.running && status?.services?.strata?.ready === false);
  const modelLoading = Boolean(
    modelSwitching ||
    (!cloudActive && (
      status?.services?.model_loading ||
      strataUpdate.active ||
      strataStarting ||
      strataNotReady ||
      (!status && !modelUp)
    ))
  );
  modelLoadingRef.current = modelLoading;
  return {
    modelLoading, strataUp, llamaUp, activeModel, activeCtx, activeSession, modelReady,
    currentSessionCtx, modelUp, rightDrawerOpen, cloudActive,
  };
}
