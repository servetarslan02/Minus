import { readStored, removeStored } from "../../utils/app/storage.js";
import { useEffect, useEffectEvent, useRef } from "react";
import { api } from "../../api.js";
import { mergeSessionContextsFromServer } from "../../utils/engine/contextMath.js";
import { useLivePoll } from "../poll/useLivePoll.js";
import { useChatScroll } from "../chat/useChatScroll.js";
import { useGlobalShortcuts } from "./useGlobalShortcuts.js";

export function useAppTelemetry({
  sbSearch, setStatus, setSessions, setModelsData,
  setSlots, setLiveMetrics, setSessionCtxById,
  setRunningSessionIds, setCompletedUnreadIds, toast,
  activeSessionRef, streamingRef, slotSampleRef, didMountSearchRef,
  scrollRef, chatContentRef, modelPopOpen, setModelPopOpen, modelPopRef,
  svcPopOpen, setSvcPopOpen, svcPopRef,
  slashOpen, setSlashOpen, slashPopRef, slashBtnRef,
  setStudioOpen, setCmdOpen,
  newChat, openSession, messages,
  setAtOpen,
  slashNavByKeyRef,
  inputRef, setPreviewArtifact, setRenamingId,
  slashIdx, streaming, turnRef,
}) {
  const sbSearchRef = useRef(sbSearch);
  sbSearchRef.current = sbSearch;
  const statusInFlightRef = useRef(false);
  const statusAbortRef = useRef(null);
  const failedStartRef = useRef(0);
  const slotsInFlightRef = useRef(false);
  const slotsAbortRef = useRef(null);

  const refreshStatus = async () => {
    if (statusInFlightRef.current) return;
    statusInFlightRef.current = true;
    statusAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    statusAbortRef.current = ctrl;
    try {
      const st = await api("/api/status", ctrl ? { signal: ctrl.signal } : {});
      setStatus(st);
      const failed = st?.services?.failed_start;
      if (failed && failedStartRef.current !== failed.started_at_ms) {
        failedStartRef.current = failed.started_at_ms;
        toast?.(`${failed.engine} motoru modeli yüklerken kapandı. Ayrıntı: ${failed.log}`, "err");
      }
    } catch {
      /* yoksay */
    } finally {
      if (statusAbortRef.current === ctrl) statusAbortRef.current = null;
      statusInFlightRef.current = false;
    }
  };

  const loadSessions = async (q) => {
    const query = q !== undefined ? q : sbSearchRef.current;
    try {
      const d = await api(`/api/sessions?limit=500&q=${encodeURIComponent(query ?? "")}`);
      const list = d.sessions || [];
      setSessions(list);
      setSessionCtxById((prev) =>
        mergeSessionContextsFromServer(prev, list, activeSessionRef.current, streamingRef.current)
      );
      return list;
    } catch {
      return null;
    }
  };

  const loadModels = async () => {
    try {
      const d = await api("/api/models");
      setModelsData(d);
    } catch {
      /* yoksay */
    }
  };

  // Bir kez kurulan dinleyici ve zamanlayıcılar her çalıştığında güncel işlevleri kullanır.
  const refreshStatusNow = useEffectEvent(refreshStatus);
  const loadSessionsNow = useEffectEvent(loadSessions);
  const loadModelsNow = useEffectEvent(loadModels);
  const openSessionNow = useEffectEvent(openSession);
  const newChatNow = useEffectEvent(newChat);
  const notify = useEffectEvent(toast);

  const wakeSlotsPollRef = useRef(null);
  const bgRunningRef = useRef(0);
  const activeStreamsCountRef = useRef(0);
  const prevActiveSidsRef = useRef([]);
  const lastRecallSeqRef = useRef(null);
  const reattachInFlightRef = useRef(false);

  useLivePoll({ setSlots, setLiveMetrics, setSessionCtxById, setRunningSessionIds, setCompletedUnreadIds, activeSessionRef, streamingRef, slotSampleRef, streaming, turnRef, slotsInFlightRef, slotsAbortRef, loadSessionsNow, openSessionNow, notify, wakeSlotsPollRef, bgRunningRef, activeStreamsCountRef, prevActiveSidsRef, lastRecallSeqRef, reattachInFlightRef });

  useEffect(() => {
    let mounted = true;
    let retryTimer = null;
    refreshStatusNow();
    loadModelsNow();
    const restoreLastSession = (attempt = 0) => {
      loadSessionsNow("").then((list) => {
        if (!mounted || activeSessionRef.current) return;
        if (!Array.isArray(list)) {
          if (attempt < 2) {
            retryTimer = setTimeout(() => restoreLastSession(attempt + 1), 600);
          }
          return;
        }
        try {
          const lastSid = readStored("minus-last-session", null);
          if (lastSid && list.some((s) => s && s.id === lastSid)) {
            openSessionNow(lastSid);
          } else if (lastSid) {
            removeStored("minus-last-session");
          }
        } catch {
          /* yoksay */
        }
      });
    };
    restoreLastSession(0);
    const iv = setInterval(() => {
      if (!document.hidden) refreshStatusNow();
    }, 1500);
    const onVis = () => {
      if (!document.hidden) refreshStatusNow();
    };
    document.addEventListener("visibilitychange", onVis);
    return () => {
      mounted = false;
      if (retryTimer) clearTimeout(retryTimer);
      clearInterval(iv);
      document.removeEventListener("visibilitychange", onVis);
      statusAbortRef.current?.abort();
      statusAbortRef.current = null;
      statusInFlightRef.current = false;
    };
  }, [activeSessionRef]);

  useEffect(() => {
    if (!didMountSearchRef.current) {
      didMountSearchRef.current = true;
      return;
    }
    const t = setTimeout(() => loadSessionsNow(sbSearch), 180);
    return () => clearTimeout(t);
  }, [sbSearch, didMountSearchRef]);

  const { atBottomRef, showScrollDown, setShowScrollDown, scrollToBottom } = useChatScroll({ scrollRef, chatContentRef, messages, streaming });
  useGlobalShortcuts({ modelPopOpen, setModelPopOpen, modelPopRef, svcPopOpen, setSvcPopOpen, svcPopRef, slashOpen, setSlashOpen, slashPopRef, slashBtnRef, setStudioOpen, setCmdOpen, setAtOpen, slashNavByKeyRef, inputRef, setPreviewArtifact, setRenamingId, slashIdx, newChatNow });

  return { refreshStatus, loadSessions, loadModels, scrollToBottom, atBottomRef, showScrollDown, setShowScrollDown };
}
