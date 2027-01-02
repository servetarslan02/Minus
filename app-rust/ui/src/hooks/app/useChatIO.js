import { useChatCommands } from '../chat/useChatCommands.js';
import { useChatStream } from '../chat/useChatStream.js';
import { useAttachments } from '../chat/useAttachments.js';
import { useVoiceMic } from '../chat/useVoiceMic.js';
import { useMemo } from 'react';
import { sortSessions } from '../../utils/app/sessionGroups.js';
import { describeStatus } from '../../utils/features/describeStatus.js';
import { useBusyQueueDrain } from '../chat/useBusyQueueDrain.js';

// Mesaj gönderme, ekler, ses, kuyruk ve kenar çubuğu listesi.
export function useChatIO({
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
}) {
  const { runCompactSession, runBuiltinSlashCommand } = useChatCommands({
    sessionId, activeSessionRef, compacting, setCompacting,
    setTheme, setSessionCtxById,
    newChat, openSession, openStudio, loadSessions, exportChatMarkdown,
    toast,
    effort, messages, setEffort, streaming,
  });

  const { sendMessage, stopStream, steerMessage } = useChatStream({
    status,
    input, setInput, attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
    streaming, setStreaming, sessionId, setSessionId, setSessions,
    messages, setMessages, setSessionCtxById, setQueuedItems, setLatestCheckpoint,
    setBrowserOpen, setBrowserRefreshTick, setSlashOpen, setAtOpen,
    setTodos,
    effort,
    abortRef, streamingRef, activeSessionRef, atBottomRef, autoSpeakRef, turnRef, inputRef, sendMessageRef,
    compactingRef, modelLoadingRef, enqueuePromptRef,
    resetTurnMetrics, loadSessions, toast, runBuiltinSlashCommand,
  });
  sendMessageRef.current = sendMessage;

  const {
    attachImageFile, attachAnyFile, pickWorkspaceFile,
    enqueuePrompt, cancelQueuedPrompt,
  } = useAttachments({

    sessionId, activeSessionRef, setSessionId, setSessionCtxById, loadSessions, setQueuedItems,
    attachUrl, setAttachUrl, attachedDocs, setAttachedDocs,
    atOpen, atQuery, setAtFiles, setAtOpen, setAtIdx, setAtQuery,
    setInput, inputRef, compactingRef, modelLoadingRef,
    onEnqueuedDuringBusy: () => {
      pendingBusyDrainRef.current = true;
    },
    toast,
  });
  enqueuePromptRef.current = enqueuePrompt;

  const { toggleMic } = useVoiceMic({
    listening, setListening,
    streamingRef, inputTextRef, sendMessageRef, activeSessionRef, setInput,
    sendMessage, enqueuePrompt, toast,
  });
  const { archivedCount, starredCount, visibleSessions } = useMemo(() => {
    const archived = new Set(archivedIds);
    const open = sessions.filter((s) => !archived.has(s.id));
    const starred = open.filter((s) => s.starred);
    const list = sbFilter === "archived" ? sessions.filter((s) => archived.has(s.id)) : sbFilter === "starred" ? starred : open;
    return { archivedCount: sessions.length - open.length, starredCount: starred.length, visibleSessions: sortSessions(list) };
  }, [sessions, sbFilter, archivedIds]);

  const {
    modelLoading, strataUp, llamaUp, activeModel, activeCtx, activeSession, modelReady,
    currentSessionCtx, modelUp, rightDrawerOpen, cloudActive,
  } = describeStatus({
    sessions, sessionId, status, slots, sessionCtxById, browserOpen, reviewOpen, previewArtifact,
    modelSwitching, strataUpdate, modelLoadingRef,
  });

  useBusyQueueDrain({
    compacting, modelLoading, streaming, sessionId, queuedItems, setQueuedItems, setInput, toast,
    pendingBusyDrainRef, busyDrainInFlightRef, activeSessionRef, streamingRef, compactingRef, modelLoadingRef, sendMessageRef,
  });
  return {
    strataUp, llamaUp, activeModel, attachAnyFile, attachImageFile, cancelQueuedPrompt, enqueuePrompt,
    pickWorkspaceFile, runBuiltinSlashCommand, runCompactSession, sendMessage, steerMessage, stopStream,
    toggleMic, activeCtx, activeSession, modelReady, archivedCount, currentSessionCtx, modelLoading,
    modelUp, starredCount, visibleSessions, rightDrawerOpen, cloudActive,
  };
}
