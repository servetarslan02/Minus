import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { useRef } from "react";
import { api } from "../../api.js";

function parseValidDbPosition(val) {
  if (typeof val === "number") {
    return Number.isInteger(val) && val >= 0 ? val : null;
  }
  if (typeof val === "string") {
    const trimmed = val.trim();
    if (/^\d+$/.test(trimmed)) {
      const n = Number(trimmed);
      return Number.isSafeInteger(n) && n >= 0 ? n : null;
    }
  }
  return null;
}

/** Mesajın gerçekten gönderilen parçaları; bu oturumda yazılmamış eski mesajda yalnız metin vardır. */
function sentParts(msg) {
  const { text, docs = [], image = "" } = msg?.sent || { text: String(msg?.content || "") };
  return { text, attachments: { docs, image } };
}

export function useMessageActions({
  sessionId, activeSessionRef, messages, setMessages, setInput, setEditingIdx, setEditDraft,
  editDraft, streaming, streamingRef, inputRef, sendMessageRef, toast,
  askConfirm, loadSessions, setSessionCtxById, setAttachUrl, setAttachedDocs, onMessagesCut,
}) {
  const actionInFlightRef = useRef(false);

  const truncateFromIndex = async (targetIdx, opts = {}) => {
    const reqSid = activeSessionRef ? activeSessionRef.current : sessionId;
    if (!reqSid) return { ok: true, context_len: 0 };
    const msg = messages[targetIdx];
    const includeUser = opts.includeUser !== false;
    const payload = { include_user: includeUser };
    const msgPos = parseValidDbPosition(msg?.dbPosition);
    if (msgPos !== null) {
      payload.position = msgPos;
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
      const prevPos = parseValidDbPosition(prevUser?.dbPosition);
      if (prevPos !== null) {
        payload.position = prevPos;
      } else {
        payload.user_turn_index = messages.slice(0, prevUserIdx).filter((x) => x.role === "user").length;
      }
    }
    const r = await api(sessionUrl(reqSid, "/truncate"), {
      method: "POST",
      body: JSON.stringify(payload),
    });
    if (r?.ok) {
      setSessionCtxById((prev) => ({ ...prev, [reqSid]: Number(r.context_len || 0) }));
      onMessagesCut?.(reqSid, messages.slice(0, targetIdx));
    }
    return r;
  };

  const startEditMessage = (idx) => {
    if (streaming || streamingRef?.current || actionInFlightRef.current) return;
    setEditingIdx(idx);
    setEditDraft(sentParts(messages[idx]).text);
  };

  const cancelEditMessage = () => {
    setEditingIdx(null);
    setEditDraft("");
  };

  const rewindMessage = async (idx) => {
    if (streaming || streamingRef?.current || actionInFlightRef.current) return;
    const msg = messages[idx];
    if (!msg) return;
    const reqSid = activeSessionRef ? activeSessionRef.current : sessionId;
    actionInFlightRef.current = true;
    try {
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
        const curSid = activeSessionRef ? activeSessionRef.current : sessionId;
        if (streamingRef?.current || curSid !== reqSid) return;
      }
      const r = await truncateFromIndex(idx, { includeUser: true });
      const curSid = activeSessionRef ? activeSessionRef.current : sessionId;
      if (streamingRef?.current || curSid !== reqSid) return;
      if (!r?.ok) throw new Error(r?.error || "Geri alınamadı");
      setMessages(messages.slice(0, idx));
      setEditingIdx(null);
      setEditDraft("");
      const { text, attachments } = sentParts(msg);
      setInput(text);
      if (msg.sent) {
        setAttachedDocs(attachments.docs);
        setAttachUrl(attachments.image);
      }
      inputRef.current?.focus();
      toast("Mesaj geri alındı ve kutuya taşındı.");
      loadSessions();
    } catch (e) {
      toast(e.message, "err");
    } finally {
      actionInFlightRef.current = false;
    }
  };

  const saveEditAndResend = async (idx) => {
    if (streaming || streamingRef?.current || actionInFlightRef.current) return;
    const nextText = editDraft.trim();
    if (!nextText) return;
    const reqSid = activeSessionRef ? activeSessionRef.current : sessionId;
    actionInFlightRef.current = true;
    try {
      const r = await truncateFromIndex(idx, { includeUser: true });
      const curSid = activeSessionRef ? activeSessionRef.current : sessionId;
      if (streamingRef?.current || curSid !== reqSid) return;
      if (!r?.ok) throw new Error(r?.error || "Mesaj güncellenemedi");
      const kept = messages.slice(0, idx);
      setEditingIdx(null);
      setEditDraft("");
      await sendMessageRef.current(nextText, kept, { attachments: sentParts(messages[idx]).attachments });
    } catch (e) {
      toast(e.message, "err");
    } finally {
      actionInFlightRef.current = false;
    }
  };

  const regenerateFromAssistant = async (idx) => {
    if (streaming || streamingRef?.current || actionInFlightRef.current) return;
    let prevUserIdx = -1;
    for (let i = idx - 1; i >= 0; i--) {
      if (messages[i].role === "user") {
        prevUserIdx = i;
        break;
      }
    }
    if (prevUserIdx < 0) {
      toast("Bu yanıt özetlenen bölümde kaldığı için yeniden üretilemez.", "err");
      return;
    }
    const { text: promptText, attachments } = sentParts(messages[prevUserIdx]);
    if (!promptText && !attachments.image && !attachments.docs.length) return;
    const reqSid = activeSessionRef ? activeSessionRef.current : sessionId;
    actionInFlightRef.current = true;
    try {
      const r = await truncateFromIndex(prevUserIdx, { includeUser: true });
      const curSid = activeSessionRef ? activeSessionRef.current : sessionId;
      if (streamingRef?.current || curSid !== reqSid) return;
      if (!r?.ok) throw new Error(r?.error || "Yanıt geri alınamadı");
      const kept = messages.slice(0, prevUserIdx);
      setEditingIdx(null);
      setEditDraft("");
      await sendMessageRef.current(promptText, kept, { attachments });
    } catch (e) {
      toast(e.message, "err");
    } finally {
      actionInFlightRef.current = false;
    }
  };

  return { truncateFromIndex, startEditMessage, cancelEditMessage, rewindMessage, saveEditAndResend, regenerateFromAssistant };
}
