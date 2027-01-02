import { useAppTelemetry } from './useAppTelemetry.js';
import { useStrataUpdate } from './useStrataUpdate.js';
import { useSessionActions } from '../session/useSessionActions.js';
import { useOpenSessionEvent } from '../session/useOpenSessionEvent.js';
import { useSessionCharacter } from '../session/useSessionCharacter.js';

// Durum izleme, güncelleme ve sohbet eylemlerinin bağlanması.
export function useSessionWiring({
  sbSearch, setStatus, setSessions, setModelsData, setSlots, setLiveMetrics, setSessionCtxById,
  setRunningSessionIds, setCompletedUnreadIds, toast, activeSessionRef, streamingRef, slotSampleRef,
  didMountSearchRef, scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef, svcPopOpen,
  setSvcPopOpen, svcPopRef, slashOpen, setSlashOpen, slashPopRef, slashBtnRef, setStudioOpen, setCmdOpen,
  newChatRef, openSessionRef, messages, setAtOpen, slashNavByKeyRef, inputRef, setPreviewArtifact,
  setRenamingId, slashIdx, streaming, turnRef, layout, studioOpen, sessionId, setSessionId, sessions,
  setMessages, setInput, setAttachUrl, setAttachedDocs, onMessagesCut, setStreaming, setEditingIdx,
  setEditDraft, setRenameDraft, setModelSwitching, setLatestCheckpoint, setQueuedItems, abortRef,
  resetTurnMetrics, sendMessageRef, askConfirm, editDraft, renameDraft,
}) {
  const {
    refreshStatus, loadSessions, loadModels, scrollToBottom,
    atBottomRef, showScrollDown,
  } = useAppTelemetry({
    sbSearch, setStatus, setSessions, setModelsData,
    setSlots, setLiveMetrics, setSessionCtxById,
    setRunningSessionIds, setCompletedUnreadIds, toast,
    activeSessionRef, streamingRef, slotSampleRef, didMountSearchRef,
    scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef,
    svcPopOpen, setSvcPopOpen, svcPopRef,
    slashOpen, setSlashOpen, slashPopRef, slashBtnRef,
    setStudioOpen, setCmdOpen,
    newChat: () => newChatRef.current?.(),
    openSession: (id) => openSessionRef.current?.(id),
    messages,
    setAtOpen,
    slashNavByKeyRef,
    inputRef, setPreviewArtifact, setRenamingId,
    slashIdx, streaming, turnRef,
  });

  const strataUpdate = useStrataUpdate({
    toast,
    streaming,
    cardVisible: layout.chatVisible && !studioOpen,
    onChanged: () => {
      refreshStatus();
      loadModels();
    },
  });

  const {
    newChat, openSession, deleteSession, toggleStarSession,
    startRenameSession, cancelRenameSession, commitRenameSession, exportChatMarkdown,
    startEditMessage, cancelEditMessage, rewindMessage,
    saveEditAndResend, regenerateFromAssistant, quickSvc, activateModel,
  } = useSessionActions({
    sessionId, setSessionId, sessions, setSessions,
    messages, setMessages, setInput, setAttachUrl, setAttachedDocs, onMessagesCut,
    streaming, setStreaming, setEditingIdx, setEditDraft,
    setRenamingId, setRenameDraft, setModelSwitching,
    setSessionCtxById, setLatestCheckpoint, setQueuedItems, setAtOpen,
    abortRef, streamingRef, activeSessionRef, atBottomRef, inputRef,
    resetTurnMetrics, loadSessions, loadModels, refreshStatus,
    sendMessageRef, toast, askConfirm, editDraft, renameDraft,
  });
  newChatRef.current = newChat;
  useOpenSessionEvent((id) => {
    setStudioOpen(false);
    openSession(id);
    loadSessions();
  });
  openSessionRef.current = openSession;
  const { character, busy: characterBusy, pick: pickCharacter } = useSessionCharacter({ sessionId, empty: messages.length === 0, newChat, toast });
  return {
    newChat, openSession, loadSessions, exportChatMarkdown, atBottomRef, strataUpdate, activateModel,
    cancelEditMessage, cancelRenameSession, commitRenameSession, deleteSession, loadModels,
    pickCharacter, quickSvc, regenerateFromAssistant, rewindMessage, saveEditAndResend, scrollToBottom,
    startEditMessage, startRenameSession, toggleStarSession, character, characterBusy, showScrollDown,
    refreshStatus,
  };
}
