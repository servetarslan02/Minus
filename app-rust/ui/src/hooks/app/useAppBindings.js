import { useChatIO } from './useChatIO.js';
import { useComposerHints } from './useComposerHints.js';
import { useBranchActions } from './useBranchActions.js';
import { useAppContext } from './useAppContext.js';

// Mesajlaşma eylemleri ve alt bileşenlerin bağlam nesnesi.
export function useAppBindings({
  sessionId, activeSessionRef, compacting, setCompacting, setTheme, setSessionCtxById, newChat,
  openSession, openStudio, loadSessions, exportChatMarkdown, toast, effort, messages, setEffort,
  streaming, status, input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
  setStreaming, setSessionId, setSessions, setMessages, setQueuedItems, setLatestCheckpoint,
  setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen, setTodos, abortRef, streamingRef,
  atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef, compactingRef, modelLoadingRef,
  enqueuePromptRef, resetTurnMetrics, atOpen, atQuery, setAtFiles, setAtIdx, setAtQuery,
  pendingBusyDrainRef, listening, setListening, inputTextRef, archivedIds, sessions, sbFilter, slots,
  sessionCtxById, browserOpen, reviewOpen, previewArtifact, modelSwitching, strataUpdate, queuedItems,
  busyDrainInFlightRef, modelsData, activateModel, cancelEditMessage, cancelRenameSession,
  commitRenameSession, deleteSession, loadModels, openReviewPanel, pickCharacter, quickSvc,
  regenerateFromAssistant, rewindMessage, saveEditAndResend, scrollToBottom, startEditMessage,
  startRenameSession, toggleArchiveSession, toggleAutoSpeak, toggleOverviewOpen, toggleStarSession,
  atFiles, atIdx, autoSpeak, character, characterBusy, completedUnreadIds, dragOver, editDraft,
  editingIdx, fileRef, liveMetrics, modelPopOpen, modelPopRef, overviewOpen, renameDraft, renamingId,
  runningSessionIds, sbOpen, sbPeek, sbSearch, setCmdOpen, setEditDraft, setModelPopOpen,
  setPreviewArtifact, setRenameDraft, setSbFilter, setSbOpen, setSbSearch, setSlashIdx, setSvcPopOpen,
  showScrollDown, slashIdx, slashNavByKeyRef, slashOpen, slashPopRef, svcPopOpen, svcPopRef, theme,
}) {
  const {
    strataUp, llamaUp, activeModel, attachAnyFile, attachImageFile, cancelQueuedPrompt, enqueuePrompt,
    pickWorkspaceFile, runBuiltinSlashCommand, runCompactSession, sendMessage, steerMessage, stopStream,
    toggleMic, activeCtx, activeSession, modelReady, archivedCount, currentSessionCtx, modelLoading,
    modelUp, starredCount, visibleSessions, rightDrawerOpen, cloudActive,
  } = useChatIO({
    sessionId, activeSessionRef, compacting, setCompacting, setTheme, setSessionCtxById, newChat,
    openSession, openStudio, loadSessions, exportChatMarkdown, toast, effort, messages, setEffort,
    streaming, status, input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
    setStreaming, setSessionId, setSessions, setMessages, setQueuedItems, setLatestCheckpoint,
    setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen, setTodos, abortRef, streamingRef,
    atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef, compactingRef, modelLoadingRef,
    enqueuePromptRef, resetTurnMetrics, atOpen, atQuery, setAtFiles, setAtIdx, setAtQuery,
    pendingBusyDrainRef, listening, setListening, inputTextRef, archivedIds, sessions, sbFilter, slots,
    sessionCtxById, browserOpen, reviewOpen, previewArtifact, modelSwitching, strataUpdate, queuedItems,
    busyDrainInFlightRef,
  });
  const { activeEngineLabel, activeMissing, filteredCommands, greeting } = useComposerHints({ status, strataUp, llamaUp, modelsData, activeModel, input });

  const { forkFromMessage, resumeRun } = useBranchActions({
    activeSessionRef, sessionId, streaming, messages, loadSessions, openSession, inputRef, toast,
    streamingRef, setLatestCheckpoint, sendMessageRef,
  });

  const ctx = useAppContext({
    activateModel, attachAnyFile, attachImageFile, cancelEditMessage, cancelQueuedPrompt,
    cancelRenameSession, commitRenameSession, deleteSession, enqueuePrompt, exportChatMarkdown,
    forkFromMessage, loadModels, newChat, openReviewPanel, openSession, openStudio, pickCharacter,
    pickWorkspaceFile, quickSvc, regenerateFromAssistant, rewindMessage, runBuiltinSlashCommand,
    runCompactSession, saveEditAndResend, scrollToBottom, sendMessage, setEffort, startEditMessage,
    startRenameSession, steerMessage, stopStream, toast, toggleArchiveSession, toggleAutoSpeak, toggleMic,
    toggleOverviewOpen, toggleStarSession,
  }, {
    activeCtx, activeEngineLabel, activeMissing, activeModel, activeSession, modelReady, archivedCount,
    archivedIds, atFiles, atIdx, atOpen, attachedDocs, attachUrl, autoSpeak, browserOpen, character,
    characterBusy, compacting, completedUnreadIds, currentSessionCtx, dragOver, editDraft, editingIdx,
    effort, fileRef, filteredCommands, greeting, input, inputRef, listening, liveMetrics, llamaUp, messages,
    modelLoading, modelPopOpen, modelPopRef, modelsData, modelUp, overviewOpen, previewArtifact, queuedItems,
    renameDraft, renamingId, reviewOpen, runningSessionIds, sbFilter, sbOpen, sbPeek, sbSearch, sessionId,
    sessions, setAtIdx, setAtOpen, setAtQuery, setAttachedDocs, setAttachUrl, setBrowserOpen, setCmdOpen,
    setEditDraft, setInput, setModelPopOpen, setPreviewArtifact, setRenameDraft, setSbFilter, setSbOpen,
    setSbSearch, setSlashIdx, setSlashOpen, setSvcPopOpen, setTheme, showScrollDown, slashIdx,
    slashNavByKeyRef, slashOpen, slashPopRef, slots, starredCount, status, strataUp,
    strataUpdating: strataUpdate.active, showStrataUpdate: strataUpdate.show, streaming, svcPopOpen,
    svcPopRef, theme, visibleSessions,
  });
  return { ctx, attachAnyFile, rightDrawerOpen, strataUp, cloudActive, resumeRun, activeModel };
}
