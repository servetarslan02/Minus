// Yanıt bitince sıradaki iş: bekleyen yönlendirme ya da kuyruktaki mesaj.
import { api } from "../../api.js";
import { requeue } from "./returnMessage.js";

const isSame = (deps, turn) => deps.activeSessionRef.current === turn.sid && deps.streamGenRef.current === turn.myGen;

export const hasPendingSteer = (deps, sid) => Boolean(deps.pendingSteerRef.current && deps.pendingSteerRef.current.sid === sid);

/** Süren yanıt yeni mesaj için durdurulduysa o mesajı gönderir; gönderdiyse `true`. */
export function dispatchSteer(deps, turn) {
  if (!hasPendingSteer(deps, turn.sid)) return false;
  const next = deps.pendingSteerRef.current;
  deps.pendingSteerRef.current = null;
  deps.abortRef.current = null;
  deps.toast("Süren yanıt durduruldu, mesajın gönderiliyor.");
  const send = () => {
    if (deps.streamingRef) deps.streamingRef.current = false;
    if (isSame(deps, turn)) deps.sendMessageRef?.current?.(next.content, undefined, { steer: true, fromComposer: next.fromComposer });
    else deps.setStreaming(false);
  };
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => setTimeout(send, 50));
  else setTimeout(send, 50);
  return true;
}

export function sendNextQueued(deps, turn) {
  api(`/api/queue/${encodeURIComponent(turn.sid)}/pop`, { method: "POST" })
    .then((qRes) => {
      const nextContent = qRes?.item?.content;
      if (!isSame(deps, turn)) {
        if (nextContent) requeue(deps, turn.sid, nextContent);
        return;
      }
      if (!nextContent) {
        deps.setQueuedItems([]);
        return;
      }
      deps.setQueuedItems((prev) => prev.filter((it) => it.id !== qRes.item.id));
      deps.toast("Sıradaki mesaj gönderiliyor.");
      setTimeout(() => {
        if (deps.activeSessionRef.current === turn.sid && !deps.streamingRef?.current) {
          deps.sendMessageRef?.current?.(nextContent);
        } else {
          requeue(deps, turn.sid, nextContent);
        }
      }, 250);
    })
    .catch(() => {});
}
