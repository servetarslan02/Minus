// Mesajın gideceği sohbet: yoksa açar, varsa listede en üste taşır.
import { api } from "../../api.js";
import { writeStored } from "../../utils/app/storage.js";

/** Sohbet kimliği; açılamadıysa ya da kullanıcı bu sırada başka yere geçtiyse `null`. */
export async function ensureSession(deps, { isReattach, reattachSid, myGen }) {
  const { activeSessionRef, streamingRef, streamGenRef, sessionId, setSessions } = deps;
  const currentSid = activeSessionRef ? activeSessionRef.current : sessionId;
  const sid = isReattach ? reattachSid || currentSid : currentSid;
  if (!sid) return openSession();
  if (setSessions) {
    const nowTs = Date.now();
    setSessions((prev) => prev.map((s) => (s.id === sid ? { ...s, updated_at_ms: nowTs } : s)));
  }
  return sid;

  async function openSession() {
    const release = () => {
      if (streamGenRef.current === myGen && streamingRef) streamingRef.current = false;
    };
    try {
      const s = await api("/api/sessions", { method: "POST" });
      if (streamGenRef.current !== myGen || (activeSessionRef && activeSessionRef.current !== currentSid)) {
        release();
        return null;
      }
      activeSessionRef.current = s.id;
      deps.setSessionId(s.id);
      writeStored("minus-last-session", s.id);
      deps.setSessionCtxById((prev) => ({ ...prev, [s.id]: 0 }));
      deps.loadSessions();
      setTimeout(() => deps.loadSessions(), 450);
      return s.id;
    } catch (e) {
      release();
      deps.toast(`Sohbet açılamadı: ${e.message}`, "err");
      return null;
    }
  }
}
