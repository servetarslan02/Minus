// Otomatik sessizlik algılama (eller serbest): konuşma bitip 1.6 sn susunca kayıt durur ve gönderilir.
export function cleanupVad({ vadTimerRef, vadAudioCtxRef }) {
  if (vadTimerRef.current) {
    clearInterval(vadTimerRef.current);
    vadTimerRef.current = null;
  }
  if (vadAudioCtxRef.current) {
    vadAudioCtxRef.current.close().catch(() => {});
    vadAudioCtxRef.current = null;
  }
}

// Kullanıcı konuşmaya başlayınca süren seslendirme hemen susturulur.
export function bargeIn() {
  try {
    if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent("minus:tts-barge-in"));
  } catch {}
}

function loudness(analyser, data) {
  analyser.getByteTimeDomainData(data);
  let sumSq = 0;
  for (let i = 0; i < data.length; i++) {
    const d = (data[i] - 128) / 128;
    sumSq += d * d;
  }
  return Math.sqrt(sumSq / data.length);
}

function stopRecorder(refs) {
  cleanupVad(refs);
  try {
    if (refs.mediaRecRef.current.state === "recording") refs.mediaRecRef.current.stop();
  } catch {}
}

export function watchSilence(stream, refs) {
  const { mediaRecRef, vadTimerRef, vadAudioCtxRef } = refs;
  try {
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return;
    const ac = new AC();
    if (ac.state === "suspended") ac.resume?.().catch(() => {});
    vadAudioCtxRef.current = ac;
    const analyser = ac.createAnalyser();
    analyser.fftSize = 512;
    ac.createMediaStreamSource(stream).connect(analyser);
    const data = new Uint8Array(analyser.fftSize);
    const startTs = Date.now();
    let hasSpoken = false;
    let lastSpeechTs = startTs;
    vadTimerRef.current = setInterval(() => {
      if (!mediaRecRef.current || mediaRecRef.current.state !== "recording") {
        cleanupVad(refs);
        return;
      }
      const rms = loudness(analyser, data);
      const now = Date.now();
      if (rms > 0.015) {
        if (!hasSpoken) bargeIn();
        hasSpoken = true;
        lastSpeechTs = now;
      }
      const quietAfterSpeech = hasSpoken && now - lastSpeechTs >= 1600;
      const neverSpoke = !hasSpoken && now - startTs >= 6500;
      if (quietAfterSpeech || neverSpoke || now - startTs >= 45000) stopRecorder(refs);
    }, 100);
  } catch {}
}
