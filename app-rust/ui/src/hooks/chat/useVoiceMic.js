import { useEffect, useEffectEvent, useRef } from "react";
import { bargeIn, cleanupVad } from "../voice/silence.js";
import { startRecording } from "../voice/record.js";

// Kaydın bileşenle birlikte yaşayan başvuruları.
function useMicRefs() {
  const mediaRecRef = useRef(null);
  const vadTimerRef = useRef(null);
  const vadAudioCtxRef = useRef(null);
  const mountedRef = useRef(true);
  const startGenRef = useRef(0);
  const discardOnStopRef = useRef(false);
  const sttAbortRef = useRef(null);
  return { mediaRecRef, vadTimerRef, vadAudioCtxRef, mountedRef, startGenRef, discardOnStopRef, sttAbortRef };
}

export function useVoiceMic(deps) {
  const { listening, setListening, activeSessionRef, toast } = deps;
  const refs = useMicRefs();

  const toggleMic = async () => {
    if (listening) {
      cleanupVad(refs);
      try {
        const recorder = refs.mediaRecRef.current;
        if (recorder && recorder.state !== "inactive") recorder.stop();
      } catch {}
      setListening(false);
      return;
    }
    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
      toast("Mikrofon kaydı bu ortamda desteklenmiyor.", "err");
      return;
    }
    bargeIn();
    await startRecording(deps, refs, activeSessionRef?.current ?? null);
  };

  const releaseMic = useEffectEvent(() => {
    refs.startGenRef.current += 1;
    refs.discardOnStopRef.current = true;
    refs.sttAbortRef.current?.abort();
    refs.sttAbortRef.current = null;
    cleanupVad(refs);
    const recorder = refs.mediaRecRef.current;
    if (!recorder) return;
    if (recorder.state !== "inactive") recorder.stop();
    recorder.stream?.getTracks().forEach((track) => track.stop());
  });

  useEffect(() => {
    refs.mountedRef.current = true;
    return () => {
      refs.mountedRef.current = false;
      releaseMic();
    };
  }, []);

  return { toggleMic };
}
