import { createSpeechQueue } from "./speechQueue.js";
import { trackTurn } from "./turnMeta.js";
import { applyToMessage } from "./applyToMessage.js";

// Seslendirme kuyruğuna ilişkin olaylar.
function speakEvent(speech, ev) {
  const t = ev.type || "";
  if (t === "agent_choice" || t === "message_chunk") speech.chunk(ev.content);
  else if (t === "tts_sentence") speech.serverSentence(ev.sentence);
  else if (t === "done") speech.flush();
  else if (t === "stream_stopped") speech.stop(ev.reason === "user_cancelled");
}

export function createApplyEventBatch({
  sid, isReattach, startTs, turnMeta, turnRef, autoSpeakRef, setMessages,
  setSessionCtxById, setBrowserOpen, setBrowserRefreshTick, setTodos,
  activeSessionRef, streamGenRef, expectedGen,
}) {
  let disposed = false;
  const speech = createSpeechQueue({ isReattach, autoSpeakRef });

  const isStale = () => {
    if (disposed) return true;
    if (activeSessionRef && activeSessionRef.current !== sid) return true;
    if (streamGenRef && expectedGen !== undefined && streamGenRef.current !== expectedGen) return true;
    return false;
  };

  const dispose = () => {
    disposed = true;
    speech.dispose();
  };

  // Yan etkiler ve ölçüm güncellemeleri setMessages güncelleyicisinin dışında çalışır.
  const runSideEffects = (events) => {
    let nextCtxLen = 0;
    let sawBrowserEvent = false;
    let latestTodos = null;
    for (const ev of events) {
      speakEvent(speech, ev);
      nextCtxLen = trackTurn(ev, { turnMeta, turnRef, isReattach, startTs }) || nextCtxLen;
      if (ev.type === "browser_event") sawBrowserEvent = true;
      if (ev.type === "todos_updated" && Array.isArray(ev.todos) && (!ev.session_id || !sid || ev.session_id === sid)) {
        latestTodos = ev.todos;
      }
    }
    if (sawBrowserEvent) {
      setBrowserOpen(true);
      setBrowserRefreshTick((n) => n + 1);
    }
    if (latestTodos !== null && setTodos) setTodos(latestTodos);
    return nextCtxLen;
  };

  const applyEventBatch = (eventsToApply) => {
    if (!eventsToApply.length || isStale()) return;
    const nextCtxLen = runSideEffects(eventsToApply);
    const snapshot = { ...turnMeta };

    setMessages((prev) => {
      if (!prev.length || isStale()) return prev;
      const copy = [...prev];
      copy[copy.length - 1] = applyToMessage(copy[copy.length - 1], eventsToApply, snapshot);
      return copy;
    });

    if (nextCtxLen > 0) {
      setSessionCtxById((sPrev) => ({ ...sPrev, [sid]: nextCtxLen }));
    }
  };

  applyEventBatch.dispose = dispose;
  applyEventBatch.cleanup = dispose;
  return applyEventBatch;
}
