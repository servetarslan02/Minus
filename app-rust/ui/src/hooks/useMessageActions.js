import { api } from "../api.js";

export function useMessageActions({
  sessionId, messages, setMessages, setInput, setEditingIdx, setEditDraft,
  editDraft, streaming, streamingRef, inputRef, sendMessageRef, toast,
  askConfirm, loadSessions, sessions, setSessionCtxById,
}) {
  const truncateFromIndex = async (targetIdx, opts = {}) => {
    if (!sessionId) return { ok: true, context_len: 0 };
    const msg = messages[targetIdx];
    const includeUser = opts.includeUser !== false;
    const payload = { include_user: includeUser };
    if (msg && Number.isFinite(Number(msg.dbPosition)) && msg.dbPosition !== null && msg.dbPosition !== undefined) {
      payload.position = Number(msg.dbPosition);
    } else if (msg?.role === "user") {
      payload.user_turn_index = messages.slice(0, targetIdx).filter((x) => x.role === "user").length;
    } else {
      let prevUserIdx = -1;
      for (let i = targetIdx - 1; i >= 0; i--) {
        if (messages[i].role === "user") {
          prevUserIdx = i;
          break;
        }
      }
      if (prevUserIdx < 0) return { ok: false, error: "İlgili kullanıcı mesajı bulunamadı" };
      const prevUser = messages[prevUserIdx];
      if (prevUser && Number.isFinite(Number(prevUser.dbPosition)) && prevUser.dbPosition !== null && prevUser.dbPosition !== undefined) {
        payload.position = Number(prevUser.dbPosition);
      } else {
        payload.user_turn_index = messages.slice(0, prevUserIdx).filter((x) => x.role === "user").length;
      }
    }
    const r = await api(`/api/sessions/${encodeURIComponent(sessionId)}/truncate`, {
      method: "POST",
      body: JSON.stringify(payload),
    });
    if (r?.ok) {
      setSessionCtxById((prev) => ({ ...prev, [sessionId]: Number(r.context_len || 0) }));
    }
    return r;
  };

  const startEditMessage = (idx) => {
    if (streaming) return;
    setEditingIdx(idx);
    setEditDraft(String(messages[idx]?.content || ""));
  };

  const cancelEditMessage = () => {
    setEditingIdx(null);
    setEditDraft("");
  };

  const rewindMessage = async (idx) => {
    if (streaming) return;
    const msg = messages[idx];
    if (!msg) return;
    const hasFollowing = idx < messages.length - 1;
    if (hasFollowing) {
      const ok = await askConfirm({
        title: "Mesajı Geri Al",
        description: "Bu mesaj ve sonrasındaki yanıtlar sohbetten kaldırılıp metin kutusuna taşınacak.",
        confirmText: "Geri Al",
        cancelText: "Vazgeç",
        tone: "warn",
        icon: "rewind",
      });
      if (!ok) return;
    }
    try {
      const r = await truncateFromIndex(idx, { includeUser: true });
      if (!r?.ok) throw new Error(r?.error || "Geri alınamadı");
      setMessages(messages.slice(0, idx));
      setEditingIdx(null);
      setEditDraft("");
      setInput(String(msg.content || ""));
      inputRef.current?.focus();
      toast("Mesaj geri alındı ve kutuya taşındı.");
      loadSessions();
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const saveEditAndResend = async (idx) => {
    if (streaming) return;
    const nextText = editDraft.trim();
    if (!nextText) return;
    try {
      const r = await truncateFromIndex(idx, { includeUser: true });
      if (!r?.ok) throw new Error(r?.error || "Mesaj güncellenemedi");
      const kept = messages.slice(0, idx);
      setEditingIdx(null);
      setEditDraft("");
      await sendMessageRef.current(nextText, kept);
    } catch (e) {
      toast(e.message, "err");
    }
  };

  const regenerateFromAssistant = async (idx) => {
    if (streaming) return;
    let prevUserIdx = -1;
    for (let i = idx - 1; i >= 0; i--) {
      if (messages[i].role === "user") {
        prevUserIdx = i;
        break;
      }
    }
    if (prevUserIdx < 0) {
      toast("Bu yanıt sıkıştırma öncesi bir tura ait olduğu için yeniden üretilemiyor.", "err");
      return;
    }
    const promptText = String(messages[prevUserIdx].content || "");
    if (!promptText) return;
    try {
      const r = await truncateFromIndex(prevUserIdx, { includeUser: true });
      if (!r?.ok) throw new Error(r?.error || "Yanıt geri alınamadı");
      const kept = messages.slice(0, prevUserIdx);
      setEditingIdx(null);
      setEditDraft("");
      await sendMessageRef.current(promptText, kept);
    } catch (e) {
      toast(e.message, "err");
    }
  };

  return { truncateFromIndex, startEditMessage, cancelEditMessage, rewindMessage, saveEditAndResend, regenerateFromAssistant };
}
