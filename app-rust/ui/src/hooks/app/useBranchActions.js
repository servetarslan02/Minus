import { api } from '../../api.js';
import { sessionUrl } from '../../utils/app/sessionUrl.js';
import { copyFolds } from '../../utils/chat/folds.js';

// Sohbeti mesajdan dallandırma ve yarım kalan işi sürdürme.
export function useBranchActions({
  activeSessionRef, sessionId, streaming, messages, loadSessions, openSession, inputRef, toast,
  streamingRef, setLatestCheckpoint, sendMessageRef,
}) {
  const forkFromMessage = async (msgIdx) => {
    const sid = activeSessionRef?.current || sessionId;
    if (!sid || streaming) return;
    const targetMsg = Array.isArray(messages) ? messages[msgIdx] : null;
    const upToPos = Number.isInteger(targetMsg?.dbPosition) ? targetMsg.dbPosition : null;
    const payload = { up_to_index: msgIdx };
    if (upToPos !== null) payload.up_to_position = upToPos;
    try {
      const res = await api(sessionUrl(sid, "/fork"), {
        method: "POST",
        body: JSON.stringify(payload),
      });
      if (res?.ok && res.id) {
        copyFolds(sid, res.id);
        await loadSessions();
        await openSession(res.id);
        setTimeout(() => inputRef.current?.focus(), 40);
      } else {
        toast(res?.error || "Dallandırma başarısız.", "err");
      }
    } catch (e) {
      toast(`Sohbet dalı açılamadı: ${e.message}`, "err");
    }
  };

  const resumeRun = () => {
    if (!sessionId || streamingRef.current) return;
    setLatestCheckpoint(null);
    sendMessageRef.current?.("Kaldığın yerden devam et.");
  };
  return { forkFromMessage, resumeRun };
}
