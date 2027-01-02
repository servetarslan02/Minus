import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { useEffect, useState } from "react";
import { api, apiOk } from "../../api.js";
import { requestOpenSession } from "./useOpenSessionEvent.js";

const post = (url, body) => apiOk(url, { method: "POST", body: JSON.stringify(body || {}) });

/**
 * Açık sohbetin karakteri ve onu değiştirme. Boş sohbette karakter yerinde değişir; yazışma başladıysa seçilen karakter
 * yeni sohbette açılır, çünkü talimatı modele ilk mesajla gider.
 */
export function useSessionCharacter({ sessionId, empty, newChat, toast }) {
  const [loaded, setLoaded] = useState(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!sessionId) return undefined;
    const request = new AbortController();
    api(sessionUrl(sessionId, "/character"), { signal: request.signal })
      .then((r) => setLoaded({ sessionId, character: r.character || null }))
      .catch(() => {});
    return () => request.abort();
  }, [sessionId]);
  const character = sessionId && loaded?.sessionId === sessionId ? loaded.character : null;

  /** `card`: kayıtlı karakter, henüz kaydedilmemiş hazır karakter ya da karaktersiz sohbet için `null`. */
  const pick = async (card) => {
    if (busy) return;
    setBusy(true);
    try {
      const id = card ? card.id ?? (await post("/api/characters", card)).id : null;
      if (sessionId && empty) {
        const r = await post(sessionUrl(sessionId, "/character"), { character_id: id });
        setLoaded({ sessionId, character: r.character || null });
      } else if (card) requestOpenSession((await post(`/api/characters/${id}/chat`)).id);
      else if (sessionId) newChat();
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy(false);
    }
  };
  return { character, busy, pick };
}
