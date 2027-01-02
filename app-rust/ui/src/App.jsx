import { hush } from "./utils/chat/speak.js";
import { registerConfirmHandler } from "./utils/app/confirmDialog.js";
import { resolveAcceptedMutationCount } from "./utils/app/floatingDockLayout.js";
import { clampMarks, collectFileChanges, pathKey } from "./utils/files/fileChanges.js";
import { AppView } from './components/app/AppView.jsx';
import { useSessionWiring } from './hooks/app/useSessionWiring.js';
import { useShellState } from './hooks/app/useShellState.js';
import { useAppPanels } from './hooks/app/useAppPanels.js';
import { useAppBindings } from './hooks/app/useAppBindings.js';

export default function App() {
  const {
    setBrowserOpen, setBrowserRefreshTick, setAttachUrl, toast, inputRef, sessionId, messages,
    browserOpen, viewportW, sbWanted, setSbWanted, setSbPeek, input, activeSessionRef, streamingRef,
    slotSampleRef, turnRef, compacting, setInput, sbSearch, setStatus, setSessions, setModelsData,
    setSessionCtxById, didMountSearchRef, scrollRef, chatContentRef, setSessionId, sessions, setMessages,
    setAttachedDocs, setEditingIdx, setEditDraft, setModelSwitching, setQueuedItems, abortRef, editDraft,
    setCompacting, setTheme, effort, setEffort, status, attachUrl, attachedDocs, archivedIds, sbFilter,
    sessionCtxById, modelSwitching, queuedItems, modelsData, toggleArchiveSession, editingIdx, fileRef,
    sbPeek, setSbFilter, setSbSearch, theme, browserRefreshTick, toasts, dismissToast,
  } = useShellState();
  const {
    setSlots, setLiveMetrics, setRunningSessionIds, setCompletedUnreadIds, modelPopOpen, setModelPopOpen,
    modelPopRef, svcPopOpen, setSvcPopOpen, svcPopRef, slashOpen, setSlashOpen, slashPopRef, slashBtnRef,
    setStudioOpen, setCmdOpen, newChatRef, openSessionRef, setAtOpen, slashNavByKeyRef,
    setPreviewArtifact, setRenamingId, slashIdx, streaming, layout, studioOpen, onMessagesCut,
    setStreaming, setRenameDraft, setLatestCheckpoint, resetTurnMetrics, sendMessageRef, askConfirm,
    renameDraft, openStudio, setTodos, autoSpeakRef, compactingRef, modelLoadingRef, enqueuePromptRef,
    atOpen, atQuery, setAtFiles, setAtIdx, setAtQuery, pendingBusyDrainRef, listening, setListening,
    inputTextRef, slots, reviewOpen, previewArtifact, busyDrainInFlightRef, openReviewPanel,
    toggleAutoSpeak, toggleOverviewOpen, atFiles, atIdx, autoSpeak, completedUnreadIds, dragOver,
    liveMetrics, overviewOpen, renamingId, runningSessionIds, sbOpen, setSbOpen, setSlashIdx,
    setDragOver, todos, fileSummary, latestCheckpoint, clearAllTodos, onAcceptOrDismissDiff,
    studioMounted, studioTab, setCompareOpen, insertText, cmdOpen, confirmDialog, compareOpen,
    setRightPaneWidth, allSessionFileSummary, reviewInitialPath, markPathsReverted, setReviewWidth,
    setReviewOpen, setArtifactWidth, resolveConfirm,
  } = useAppPanels({
    setBrowserOpen, setBrowserRefreshTick, setAttachUrl, toast, inputRef, sessionId, messages,
    browserOpen, viewportW, sbWanted, setSbWanted, setSbPeek, input, activeSessionRef, streamingRef,
    slotSampleRef, turnRef, compacting, setInput,
  });

  const {
    newChat, openSession, loadSessions, exportChatMarkdown, atBottomRef, strataUpdate, activateModel,
    cancelEditMessage, cancelRenameSession, commitRenameSession, deleteSession, loadModels,
    pickCharacter, quickSvc, regenerateFromAssistant, rewindMessage, saveEditAndResend, scrollToBottom,
    startEditMessage, startRenameSession, toggleStarSession, character, characterBusy, showScrollDown,
    refreshStatus,
  } = useSessionWiring({
    sbSearch, setStatus, setSessions, setModelsData, setSlots, setLiveMetrics, setSessionCtxById,
    setRunningSessionIds, setCompletedUnreadIds, toast, activeSessionRef, streamingRef, slotSampleRef,
    didMountSearchRef, scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef, svcPopOpen,
    setSvcPopOpen, svcPopRef, slashOpen, setSlashOpen, slashPopRef, slashBtnRef, setStudioOpen,
    setCmdOpen, newChatRef, openSessionRef, messages, setAtOpen, slashNavByKeyRef, inputRef,
    setPreviewArtifact, setRenamingId, slashIdx, streaming, turnRef, layout, studioOpen, sessionId,
    setSessionId, sessions, setMessages, setInput, setAttachUrl, setAttachedDocs, onMessagesCut,
    setStreaming, setEditingIdx, setEditDraft, setRenameDraft, setModelSwitching, setLatestCheckpoint,
    setQueuedItems, abortRef, resetTurnMetrics, sendMessageRef, askConfirm, editDraft, renameDraft,
  });

  const { ctx, attachAnyFile, rightDrawerOpen, strataUp, cloudActive, resumeRun, activeModel } = useAppBindings({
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
  });
  return (
    <AppView
      {...{
        modelPopOpen, svcPopOpen, setModelPopOpen, setSvcPopOpen, ctx, layout, attachAnyFile, setDragOver,
        setInput, toast, inputRef, messages, viewportW, sbOpen, overviewOpen, rightDrawerOpen, strataUpdate,
        strataUp, cloudActive, quickSvc, scrollRef, chatContentRef, character, theme, sessionId, todos,
        streaming, fileSummary, latestCheckpoint, resumeRun, openReviewPanel, clearAllTodos,
        onAcceptOrDismissDiff, studioMounted, studioOpen, studioTab, setStudioOpen, askConfirm,
        refreshStatus, loadModels, setCompareOpen, setEffort, status, setTheme, autoSpeak, toggleAutoSpeak,
        insertText, cmdOpen, setCmdOpen, sessions, modelsData, newChat, openSession, openStudio,
        activateModel, browserOpen, previewArtifact, confirmDialog, compareOpen, setRightPaneWidth,
        browserRefreshTick, setAttachedDocs, setBrowserOpen, activeModel, reviewOpen, allSessionFileSummary,
        reviewInitialPath, markPathsReverted, setReviewWidth, setReviewOpen, setArtifactWidth,
        setPreviewArtifact, toasts, dismissToast, resolveConfirm,
      }}
    />
  );
}
