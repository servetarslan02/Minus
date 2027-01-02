// Boş sohbete geçiş: süren yanıtı durdurur, ekranı temizler.
import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { removeStored } from "../../utils/app/storage.js";

export const newChat = (deps) => {
  const {
    openSeqRef, sessionAbortRef, streamingRef, abortRef, activeSessionRef, toast, setStreaming,
    resetTurnMetrics, setSessionId, setMessages, setEditingIdx, setEditDraft, setAttachUrl,
    setAttachedDocs, setQueuedItems, setLatestCheckpoint, setAtOpen, atBottomRef, inputRef,
  } = deps;
  openSeqRef.current += 1;
  sessionAbortRef.current?.abort();
  sessionAbortRef.current = null;
  if (streamingRef.current) {
    abortRef.current?.abort();
    if (activeSessionRef.current) {
      api(sessionUrl(activeSessionRef.current, "/stop"), {
        method: "POST",
      }).catch((e) => toast(`Önceki sohbetteki yanıt durdurulamadı: ${e.message}`, "err"));
    }
    abortRef.current = null;
    streamingRef.current = false;
    setStreaming(false);
  }
  resetTurnMetrics();
  activeSessionRef.current = null;
  setSessionId(null);
  removeStored("minus-last-session");
  setMessages([]);
  setEditingIdx(null);
  setEditDraft("");
  setAttachUrl("");
  setAttachedDocs([]);
  setQueuedItems([]);
  setLatestCheckpoint(null);
  setAtOpen(false);
  atBottomRef.current = true;
  setTimeout(() => inputRef.current?.focus(), 40);
};
