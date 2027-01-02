// Kaydı yazıya çevirir ve söyleneni sohbete gönderir.
import { api } from "../../api.js";
import { blobToWavBase64 } from "./wav.js";

function deliver(deps, txt, spokenIn) {
  const { inputTextRef, activeSessionRef, streamingRef, sendMessageRef, sendMessage, enqueuePrompt, setInput, toast } = deps;
  const prevText = String(inputTextRef.current || "").trim();
  const finalText = prevText ? `${prevText} ${txt}` : txt;
  if ((activeSessionRef?.current ?? null) !== spokenIn) {
    // Konuşma başka sohbette başladı; açık olan sohbete kendiliğinden gönderilmez.
    setInput?.(finalText);
    toast("Sohbet değişti; konuşman metin kutusuna yazıldı.", "info");
    return;
  }
  toast(`Gönderiliyor: "${txt.slice(0, 60)}"`);
  if (streamingRef.current) enqueuePrompt(finalText);
  else if (sendMessageRef?.current) sendMessageRef.current(finalText, undefined, { fromComposer: true });
  else sendMessage(finalText, undefined, { fromComposer: true });
}

function showResult(deps, r, spokenIn) {
  if (!r?.ok) {
    deps.toast(r?.error || "Ses çevrilemedi.", "err");
    return;
  }
  const txt = String(r.text || "").trim();
  if (txt) deliver(deps, txt, spokenIn);
  else deps.toast("Konuşma algılanmadı.", "info");
}

/** `stale` kayıt iptal edildiyse ya da yenisi başladıysa doğrudur. */
export async function transcribe(blob, { deps, refs, spokenIn, stale }) {
  const { sttAbortRef } = refs;
  deps.toast("Konuşman yazıya çevriliyor.", "info");
  let ctrl = null;
  try {
    const enc = await blobToWavBase64(blob);
    if (stale() || refs.discardOnStopRef.current) return;
    ctrl = new AbortController();
    try { sttAbortRef.current?.abort(); } catch {}
    sttAbortRef.current = ctrl;
    const r = await api("/api/audio/stt", {
      method: "POST",
      timeoutMs: 0,
      signal: ctrl.signal,
      body: JSON.stringify({ audio_base64: enc.base64, mime: enc.mime, language: "tr" }),
    });
    if (stale()) return;
    showResult(deps, r, spokenIn);
  } catch (e) {
    if (e?.name === "AbortError" || stale()) return;
    deps.toast(`Konuşma yazıya çevrilemedi: ${e.message}`, "err");
  } finally {
    if (ctrl && sttAbortRef.current === ctrl) sttAbortRef.current = null;
  }
}
