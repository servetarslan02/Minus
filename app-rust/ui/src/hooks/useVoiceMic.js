import { useEffect, useEffectEvent, useRef } from "react";
import { api } from "../api.js";

export function useVoiceMic({
  listening, setListening,
  streamingRef, inputTextRef, sendMessageRef, activeSessionRef, setInput,
  sendMessage, enqueuePrompt, toast,
}) {
  const mediaRecRef = useRef(null);
  const vadTimerRef = useRef(null);
  const vadAudioCtxRef = useRef(null);
  const mountedRef = useRef(true);
  const startGenRef = useRef(0);
  const discardOnStopRef = useRef(false);
  const sttAbortRef = useRef(null);
  const blobToWavBase64 = async (blob) => {
    try {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) throw new Error("No AudioContext");
      const ac = new AC();
      let audioBuf;
      try {
        const ab = await blob.arrayBuffer();
        audioBuf = await ac.decodeAudioData(ab);
      } finally {
        await ac.close().catch(() => {});
      }
      const targetRate = 16000;
      const numCh = Math.max(1, audioBuf.numberOfChannels);
      const outLen = Math.max(1, Math.round(audioBuf.duration * targetRate));
      let mixed;
      let outRate = targetRate;
      const OAC = window.OfflineAudioContext || window.webkitOfflineAudioContext;
      if (OAC && audioBuf.sampleRate !== targetRate) {
        const oac = new OAC(1, outLen, targetRate);
        const srcNode = oac.createBufferSource();
        srcNode.buffer = audioBuf;
        srcNode.connect(oac.destination);
        srcNode.start(0);
        const rendered = await oac.startRendering();
        mixed = rendered.getChannelData(0);
      } else {
        outRate = audioBuf.sampleRate || targetRate;
        mixed = new Float32Array(audioBuf.length);
        for (let i = 0; i < audioBuf.length; i++) {
          let sum = 0;
          for (let c = 0; c < numCh; c++) sum += audioBuf.getChannelData(c)[i];
          mixed[i] = sum / numCh;
        }
      }
      const actualLen = mixed.length;
      let peak = 0;
      for (let i = 0; i < actualLen; i++) {
        const av = Math.abs(mixed[i]);
        if (av > peak) peak = av;
      }
      // Kısık PC mikrofonlarını güvenli şekilde yükselt
      const gain = peak >= 0.004 && peak < 0.35 ? 0.75 / peak : 1.0;
      const buf = new ArrayBuffer(44 + actualLen * 2);
      const view = new DataView(buf);
      const ws = (off, s) => { for (let i = 0; i < s.length; i++) view.setUint8(off + i, s.charCodeAt(i)); };
      ws(0, "RIFF");
      view.setUint32(4, 36 + actualLen * 2, true);
      ws(8, "WAVE");
      ws(12, "fmt ");
      view.setUint32(16, 16, true);
      view.setUint16(20, 1, true);
      view.setUint16(22, 1, true);
      view.setUint32(24, outRate, true);
      view.setUint32(28, outRate * 2, true);
      view.setUint16(32, 2, true);
      view.setUint16(34, 16, true);
      ws(36, "data");
      view.setUint32(40, actualLen * 2, true);
      let off = 44;
      for (let i = 0; i < actualLen; i++) {
        const s = Math.max(-1, Math.min(1, mixed[i] * gain));
        view.setInt16(off, s < 0 ? s * 0x8000 : s * 0x7fff, true);
        off += 2;
      }
      const bytes = new Uint8Array(buf);
      let bin = "";
      for (let i = 0; i < bytes.length; i += 0x4000) {
        bin += String.fromCharCode(...bytes.subarray(i, i + 0x4000));
      }
      return { base64: btoa(bin), mime: "audio/wav" };
    } catch {
      const dataUrl = await new Promise((resolve, reject) => {
        const fr = new FileReader();
        fr.onload = () => resolve(String(fr.result || ""));
        fr.onerror = reject;
        fr.readAsDataURL(blob);
      });
      return { base64: dataUrl, mime: blob.type || "audio/webm" };
    }
  };

  const cleanupVad = () => {
    if (vadTimerRef.current) {
      clearInterval(vadTimerRef.current);
      vadTimerRef.current = null;
    }
    if (vadAudioCtxRef.current) {
      vadAudioCtxRef.current.close().catch(() => {});
      vadAudioCtxRef.current = null;
    }
  };

  const toggleMic = async () => {
    if (listening) {
      cleanupVad();
      try {
        if (mediaRecRef.current && mediaRecRef.current.state !== "inactive") {
          mediaRecRef.current.stop();
        }
      } catch {}
      setListening(false);
      return;
    }

    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
      toast("Mikrofon kaydı bu ortamda desteklenmiyor.", "err");
      return;
    }

    // Barge-in (Araya Girme): kullanıcı konuşmaya başladığında devam eden TTS'i anında sustur
    try {
      if (typeof window !== "undefined") {
        window.speechSynthesis?.cancel();
        window.dispatchEvent(new CustomEvent("minus:tts-barge-in"));
      }
    } catch {}

    const myGen = ++startGenRef.current;
    const spokenIn = activeSessionRef?.current ?? null;
    discardOnStopRef.current = false;
    if (sttAbortRef.current) {
      try { sttAbortRef.current.abort(); } catch {}
      sttAbortRef.current = null;
    }
    let stream = null;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
        },
      });
      if (!mountedRef.current || startGenRef.current !== myGen) {
        stream?.getTracks?.().forEach((tr) => tr.stop());
        return;
      }
      const chunks = [];
      const mr = new MediaRecorder(stream);
      mediaRecRef.current = mr;
      mr.ondataavailable = (e) => {
        if (e.data && e.data.size > 0) chunks.push(e.data);
      };
      mr.onstop = async () => {
        cleanupVad();
        stream?.getTracks?.().forEach((tr) => tr.stop());
        if (!mountedRef.current || discardOnStopRef.current || startGenRef.current !== myGen) {
          discardOnStopRef.current = false;
          return;
        }
        setListening(false);
        if (chunks.length === 0) return;
        const blob = new Blob(chunks, { type: mr.mimeType || "audio/webm" });
        toast("Ses yazıya çevriliyor…", "info");
        let ctrl = null;
        try {
          const enc = await blobToWavBase64(blob);
          if (!mountedRef.current || discardOnStopRef.current || startGenRef.current !== myGen) {
            return;
          }
          ctrl = new AbortController();
          if (sttAbortRef.current) {
            try { sttAbortRef.current.abort(); } catch {}
          }
          sttAbortRef.current = ctrl;
          const r = await api("/api/audio/stt", {
            method: "POST",
            timeoutMs: 0,
            signal: ctrl.signal,
            body: JSON.stringify({
              audio_base64: enc.base64,
              mime: enc.mime,
              language: "tr",
            }),
          });
          if (!mountedRef.current || startGenRef.current !== myGen) {
            return;
          }
          if (r?.ok) {
            const txt = String(r.text || "").trim();
            if (txt) {
              const prevText = String(inputTextRef.current || "").trim();
              const finalText = prevText ? `${prevText} ${txt}` : txt;
              if ((activeSessionRef?.current ?? null) !== spokenIn) {
                // Konuşma başka sohbette başladı; açık olan sohbete kendiliğinden gönderilmez.
                setInput?.(finalText);
                toast("Sohbet değişti; konuşman metin kutusuna yazıldı.", "info");
                return;
              }
              toast(`Gönderiliyor (${r.engine || "stt"}): "${txt.slice(0, 60)}"`);
              if (streamingRef.current) {
                enqueuePrompt(finalText);
              } else if (sendMessageRef?.current) {
                sendMessageRef.current(finalText, undefined, { fromComposer: true });
              } else {
                sendMessage(finalText, undefined, { fromComposer: true });
              }
            } else {
              toast("Konuşma algılanmadı.", "info");
            }
          } else {
            toast(r?.error || "Ses çevrilemedi.", "err");
          }
        } catch (e) {
          if (e?.name === "AbortError" || !mountedRef.current || startGenRef.current !== myGen) {
            return;
          }
          toast(`STT hatası: ${e.message}`, "err");
        } finally {
          if (ctrl && sttAbortRef.current === ctrl) {
            sttAbortRef.current = null;
          }
        }
      };

      // Otomatik sessizlik algılama (hands-free): konuşma bitip 1.6 sn susunca durdur & gönder
      try {
        const AC = window.AudioContext || window.webkitAudioContext;
        if (AC) {
          const ac = new AC();
          if (ac.state === "suspended") {
            ac.resume?.().catch(() => {});
          }
          vadAudioCtxRef.current = ac;
          const src = ac.createMediaStreamSource(stream);
          const analyser = ac.createAnalyser();
          analyser.fftSize = 512;
          src.connect(analyser);
          const data = new Uint8Array(analyser.fftSize);
          const startTs = Date.now();
          let hasSpoken = false;
          let lastSpeechTs = startTs;
          vadTimerRef.current = setInterval(() => {
            if (!mediaRecRef.current || mediaRecRef.current.state !== "recording") {
              cleanupVad();
              return;
            }
            analyser.getByteTimeDomainData(data);
            let sumSq = 0;
            for (let i = 0; i < data.length; i++) {
              const d = (data[i] - 128) / 128;
              sumSq += d * d;
            }
            const rms = Math.sqrt(sumSq / data.length);
            const now = Date.now();
            if (rms > 0.015) {
              if (!hasSpoken) {
                try {
                  window.speechSynthesis?.cancel();
                  window.dispatchEvent(new CustomEvent("minus:tts-barge-in"));
                } catch {}
              }
              hasSpoken = true;
              lastSpeechTs = now;
            }
            const shouldStop =
              (hasSpoken && now - lastSpeechTs >= 1600) ||
              (!hasSpoken && now - startTs >= 6500) ||
              now - startTs >= 45000;
            if (shouldStop) {
              cleanupVad();
              try {
                if (mediaRecRef.current.state === "recording") {
                  mediaRecRef.current.stop();
                }
              } catch {}
            }
          }, 100);
        }
      } catch {}

      mr.start();
      setListening(true);
      toast("Dinleniyor… konuşmayı bitirdiğinde otomatik gönderilecek.");
    } catch (e) {
      if (stream) {
        stream.getTracks().forEach((tr) => tr.stop());
      }
      cleanupVad();
      setListening(false);
      toast(`Mikrofon açılamadı: ${e.message}`, "err");
    }
  };

  const releaseMic = useEffectEvent(() => {
    startGenRef.current += 1;
    discardOnStopRef.current = true;
    sttAbortRef.current?.abort();
    sttAbortRef.current = null;
    cleanupVad();
    const recorder = mediaRecRef.current;
    if (!recorder) return;
    if (recorder.state !== "inactive") recorder.stop();
    recorder.stream?.getTracks().forEach((track) => track.stop());
  });

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      releaseMic();
    };
  }, []);

  return { toggleMic };
}
