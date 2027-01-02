// Süren yanıtı durdurma ve araya yeni mesaj sokma.
import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";

export function stopStream(deps, { keepStreamingVisual = false } = {}) {
  const sid = deps.activeSessionRef.current || deps.sessionId;
  const stopPromise = sid
    ? api(sessionUrl(sid, "/stop"), { method: "POST" })
        .catch((e) => deps.toast(`Model durdurulamadı, arkada yazmayı sürdürüyor olabilir: ${e.message}`, "err"))
    : Promise.resolve();
  deps.abortRef.current?.abort();
  if (!keepStreamingVisual) {
    if (deps.streamingRef) deps.streamingRef.current = false;
    deps.setStreaming(false);
  }
  return stopPromise;
}

/** Mesajı kuyruktan çıkarır; çıkarılamazsa geri gösterir ve `false` döner. Sıradan çıkmadan gönderilirse iki kez gider. */
async function takeFromQueue(deps, sid, queuedItemId, content) {
  deps.setQueuedItems((prev) => prev.filter((it) => it.id !== queuedItemId));
  if (!sid) return true;
  try {
    await api(`/api/queue/${encodeURIComponent(sid)}/${encodeURIComponent(queuedItemId)}`, { method: "DELETE" });
    return true;
  } catch (e) {
    deps.toast(`Mesaj sıradan alınamadı, sırası gelince gidecek: ${e.message}`, "err");
    if (deps.activeSessionRef.current === sid) {
      deps.setQueuedItems((prev) => (prev.some((it) => it.id === queuedItemId) ? prev : [{ id: queuedItemId, content }, ...prev]));
    }
    return false;
  }
}

export async function steerMessage(deps, text, queuedItemId = null) {
  const clean = String(text ?? "").trim();
  if (!clean) return;
  const sid = deps.activeSessionRef.current || deps.sessionId;
  const fromComposer = queuedItemId === null || queuedItemId === undefined;
  if (fromComposer) deps.setInput("");
  else if (!(await takeFromQueue(deps, sid, queuedItemId, clean))) return;
  const { streamingRef, sendMessageRef, pendingSteerRef } = deps;
  if (!deps.streaming && !streamingRef?.current) {
    sendMessageRef?.current?.(clean, undefined, fromComposer ? { fromComposer } : null);
    return;
  }
  if (!deps.abortRef.current) {
    if (streamingRef) streamingRef.current = false;
    sendMessageRef?.current?.(clean, undefined, { steer: true, fromComposer });
    return;
  }
  if (sid) {
    const alreadyPending = pendingSteerRef.current && pendingSteerRef.current.sid === sid;
    pendingSteerRef.current = { sid, content: clean, fromComposer };
    if (alreadyPending) return;
  }
  await stopStream(deps, { keepStreamingVisual: true });
}
