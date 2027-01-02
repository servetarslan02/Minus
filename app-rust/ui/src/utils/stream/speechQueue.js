// Yanıt akarken biriken metni cümle cümle seslendirir.
import { endAnswer, hush, speak } from "../chat/speak.js";

export function createSpeechQueue({ isReattach, autoSpeakRef }) {
  let ttsBuf = "";
  let serverTtsSeen = false;
  const bargeInCtrl = typeof AbortController !== "undefined" ? new AbortController() : null;
  if (typeof window !== "undefined") {
    window.addEventListener("minus:tts-barge-in", () => (ttsBuf = ""), bargeInCtrl ? { signal: bargeInCtrl.signal } : undefined);
  }

  // Yeniden bağlanırken daha önce okunmuş yanıt baştan seslendirilmez.
  const speakSentence = (raw) => {
    if (!isReattach) speak(raw);
  };
  const flush = () => {
    if (autoSpeakRef?.current && !serverTtsSeen && ttsBuf.trim()) speakSentence(ttsBuf);
    ttsBuf = "";
  };

  return {
    flush,
    chunk(content) {
      if (!autoSpeakRef?.current || serverTtsSeen || !content) return;
      ttsBuf += content;
      const m = ttsBuf.match(/^([\s\S]*?[.!?…\n])(?:\s|$)([\s\S]*)$/);
      if (m && m[1].trim().length >= 8) {
        speakSentence(m[1]);
        ttsBuf = m[2] || "";
      }
    },
    serverSentence(sentence) {
      serverTtsSeen = true;
      ttsBuf = "";
      if (autoSpeakRef?.current && sentence) speakSentence(sentence);
    },
    stop(cancelled) {
      flush();
      if (cancelled) hush();
      else endAnswer();
    },
    dispose() {
      ttsBuf = "";
      bargeInCtrl?.abort();
    },
  };
}
