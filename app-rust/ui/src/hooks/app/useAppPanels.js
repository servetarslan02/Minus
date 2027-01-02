import { useWindowEvents } from './useWindowEvents.js';
import { useAppLayout } from './useAppLayout.js';
import { useUiState } from './useUiState.js';
import { useTodos } from '../session/useTodos.js';
import { useEffect, useRef } from 'react';
import { useTurnMetrics } from './useTurnMetrics.js';

// Pencere olayları, panel yerleşimi, açılır pencereler ve tur ölçümleri.
export function useAppPanels({
  setBrowserOpen, setBrowserRefreshTick, setAttachUrl, toast, inputRef, sessionId, messages, browserOpen,
  viewportW, sbWanted, setSbWanted, setSbPeek, input, activeSessionRef, streamingRef, slotSampleRef,
  turnRef, compacting, setInput,
}) {
  useWindowEvents({ setBrowserOpen, setBrowserRefreshTick, setAttachUrl, toast, inputRef });
  const {
    setPreviewArtifact, layout, onMessagesCut, reviewOpen, previewArtifact, openReviewPanel,
    toggleOverviewOpen, overviewOpen, sbOpen, setSbOpen, fileSummary, onAcceptOrDismissDiff,
    setCompareOpen, compareOpen, setRightPaneWidth, allSessionFileSummary, reviewInitialPath,
    markPathsReverted, setReviewWidth, setReviewOpen, setArtifactWidth,
  } = useAppLayout({ sessionId, messages, browserOpen, setBrowserOpen, viewportW, sbWanted, setSbWanted, setSbPeek });
  const {
    streaming, setCompletedUnreadIds, setStudioTab, setStudioOpen, setSlots, setRunningSessionIds,
    modelPopOpen, setModelPopOpen, modelPopRef, svcPopOpen, setSvcPopOpen, svcPopRef, slashOpen,
    setSlashOpen, slashPopRef, slashBtnRef, setCmdOpen, setAtOpen, slashNavByKeyRef, setRenamingId,
    slashIdx, studioOpen, setStreaming, setRenameDraft, setLatestCheckpoint, askConfirm, renameDraft,
    autoSpeakRef, atOpen, atQuery, setAtFiles, setAtIdx, setAtQuery, listening, setListening,
    inputTextRef, slots, toggleAutoSpeak, atFiles, atIdx, autoSpeak, completedUnreadIds, dragOver,
    renamingId, runningSessionIds, setSlashIdx, setDragOver, latestCheckpoint, studioMounted, studioTab,
    cmdOpen, confirmDialog, resolveConfirm,
  } = useUiState({ input, sessionId });

  const { todos, setTodos, clearAllTodos } = useTodos({ sessionId, activeSessionRef, toast });
  streamingRef.current = streaming;
  activeSessionRef.current = sessionId;

  useEffect(() => {
    if (!sessionId) return;
    setCompletedUnreadIds((prev) => (prev.includes(sessionId) ? prev.filter((x) => x !== sessionId) : prev));
  }, [sessionId]);

  const { setLiveMetrics, resetTurnMetrics, liveMetrics } = useTurnMetrics({ slotSampleRef, turnRef });

  const sendMessageRef = useRef(null);
  const enqueuePromptRef = useRef(null);
  const compactingRef = useRef(false);
  const modelLoadingRef = useRef(false);
  const pendingBusyDrainRef = useRef(false);
  const busyDrainInFlightRef = useRef(false);
  const newChatRef = useRef(null);
  const openSessionRef = useRef(null);
  compactingRef.current = compacting;

  const insertText = (txt) => {
    setInput((prev) => `${txt}${prev}`);
    setTimeout(() => inputRef.current?.focus(), 40);
  };

  const openStudio = (tab = "models") => {
    setStudioTab(tab);
    setStudioOpen(true);
  };
  return {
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
  };
}
