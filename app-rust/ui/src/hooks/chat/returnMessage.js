// Gönderilemeyen mesaj kaybolmaz.
import { api } from "../../api.js";

/** Kuyruktan alınmış ama gönderilemeyecek mesajı sahibinin kuyruğuna geri koyar. */
export function requeue(deps, sid, content) {
  return api(`/api/queue/${encodeURIComponent(sid)}`, { method: "POST", body: JSON.stringify({ content }) })
    .then((r) => {
      if (r?.id && deps.activeSessionRef.current === sid) deps.setQueuedItems((prev) => [...prev, { id: r.id, content }]);
    })
    .catch((e) => deps.toast(`Mesaj sıraya geri konamadı: ${e.message}`, "err"));
}

/** Sunucunun almadığı mesaj: kutu boşsa kutuya, değilse kuyruğa döner. */
export function giveBack(deps, turn) {
  const boxIsFree = turn.fromComposer || Array.isArray(turn.baseMessages);
  if (!boxIsFree || deps.activeSessionRef.current !== turn.sid) {
    requeue(deps, turn.sid, turn.prompt);
    return;
  }
  deps.setInput((draft) => (draft.trim() ? `${turn.text}\n${draft}` : turn.text));
  deps.setAttachedDocs((now) => [...turn.docsSnap, ...now.filter((d) => !turn.docsSnap.includes(d))]);
  if (turn.img) deps.setAttachUrl((now) => now || turn.img);
}
