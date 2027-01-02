// Kayıtlı sohbeti açar; süren yanıtı varsa ona yeniden bağlanır.
import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { writeStored } from "../../utils/app/storage.js";
import { messagesFromHistory } from "../../utils/chat/storedMessages.js";

/** Ekranı açılacak sohbete hazırlar; aynı sohbet yenileniyorsa `true`. */
function prepareView(deps, id) {
  const refreshing = deps.activeSessionRef.current === id && deps.messages.length > 0;
  deps.activeSessionRef.current = id;
  deps.setSessionId(id);
  writeStored("minus-last-session", id);
  // Açık sohbet yenileniyorsa (arka plan işi bitti, özetleme) ekran boşalmaz, kutuda hazırlanan yazı ve ekler durur.
  if (refreshing) return true;
  deps.setMessages([]);
  deps.setLatestCheckpoint(null);
  deps.setEditingIdx(null);
  deps.setEditDraft("");
  deps.setAttachUrl("");
  deps.setAttachedDocs([]);
  deps.setAtOpen(false);
  return false;
}

function loadQueue(deps, id, isCurrent, options) {
  api(`/api/queue/${encodeURIComponent(id)}`, options)
    .then((q) => {
      if (isCurrent()) deps.setQueuedItems(Array.isArray(q?.items) ? q.items : []);
    })
    .catch(() => {
      if (isCurrent()) deps.setQueuedItems([]);
    });
}

function reattach(deps, id, d, messages) {
  const uText = String(d.stream_user_text || "").trim();
  const wanted = uText || "[Görsel]";
  const at = messages.findLastIndex((msg) => msg.role === "user" && msg.content.trim() === wanted);
  const base = at >= 0 ? messages.slice(0, at + 1) : [...messages, { role: "user", content: wanted }];
  deps.sendMessageRef.current(undefined, base, { sid: id, startTs: Number(d.stream_start_ts || Date.now()), userText: uText });
}

function showHistory(deps, id, d, refreshing) {
  const { messages, lastCtx } = messagesFromHistory(d);
  deps.setMessages(messages);
  deps.setLatestCheckpoint(d.latest_checkpoint || null);
  deps.setSessionCtxById((prev) => ({
    ...prev,
    [id]: lastCtx > 0 || messages.length === 0 ? lastCtx : (prev[id] || 0),
  }));
  if (!refreshing) deps.atBottomRef.current = true;
  if (d.active_stream) reattach(deps, id, d, messages);
}

export const openSession = async (deps, id) => {
  const { openSeqRef, sessionAbortRef, streamingRef, abortRef, activeSessionRef, setStreaming } = deps;
  const seq = ++openSeqRef.current;
  sessionAbortRef.current?.abort();
  const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
  sessionAbortRef.current = ctrl;
  if (streamingRef.current && activeSessionRef.current !== id) {
    abortRef.current?.abort();
    abortRef.current = null;
    streamingRef.current = false;
    setStreaming(false);
  }
  deps.resetTurnMetrics();
  const refreshing = prepareView(deps, id);
  const options = ctrl ? { signal: ctrl.signal } : {};
  const isCurrent = () => openSeqRef.current === seq && activeSessionRef.current === id;
  loadQueue(deps, id, isCurrent, options);
  try {
    const d = await api(sessionUrl(id, "?limit=100000"), options);
    if (isCurrent()) showHistory(deps, id, d, refreshing);
  } catch (e) {
    if (e?.name === "AbortError") return;
    deps.toast(e.message, "err");
  } finally {
    if (sessionAbortRef.current === ctrl) sessionAbortRef.current = null;
  }
};
