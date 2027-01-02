// Mikrofonu açar ve kaydı başlatır; kayıt bitince yazıya çevirmeye verir.
import { cleanupVad, watchSilence } from "./silence.js";
import { transcribe } from "./transcribe.js";

function onStop(recorder, stream, chunks, { deps, refs, spokenIn, stale }) {
  return async () => {
    cleanupVad(refs);
    stream?.getTracks?.().forEach((tr) => tr.stop());
    if (stale() || refs.discardOnStopRef.current) {
      refs.discardOnStopRef.current = false;
      return;
    }
    deps.setListening(false);
    if (chunks.length === 0) return;
    const blob = new Blob(chunks, { type: recorder.mimeType || "audio/webm" });
    await transcribe(blob, { deps, refs, spokenIn, stale });
  };
}

export async function startRecording(deps, refs, spokenIn) {
  const myGen = ++refs.startGenRef.current;
  const stale = () => !refs.mountedRef.current || refs.startGenRef.current !== myGen;
  refs.discardOnStopRef.current = false;
  try { refs.sttAbortRef.current?.abort(); } catch {}
  refs.sttAbortRef.current = null;
  let stream = null;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
    if (stale()) {
      stream?.getTracks?.().forEach((tr) => tr.stop());
      return;
    }
    const chunks = [];
    const recorder = new MediaRecorder(stream);
    refs.mediaRecRef.current = recorder;
    recorder.ondataavailable = (e) => {
      if (e.data && e.data.size > 0) chunks.push(e.data);
    };
    recorder.onstop = onStop(recorder, stream, chunks, { deps, refs, spokenIn, stale });
    watchSilence(stream, refs);
    recorder.start();
    deps.setListening(true);
    deps.toast("Dinleniyor. Konuşman bitince gönderilecek.");
  } catch (e) {
    stream?.getTracks().forEach((tr) => tr.stop());
    cleanupVad(refs);
    deps.setListening(false);
    deps.toast(`Mikrofon açılamadı: ${e.message}`, "err");
  }
}
