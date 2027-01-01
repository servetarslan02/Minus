import React, { useCallback, useEffect, useRef, useState } from "react";
import { api, apiOk } from "../../api.js";
import { Button } from "../ui.jsx";
import { Row, Section, Tag } from "./StudioPrimitives.jsx";
import { SettingRow, ToggleSwitch } from "./SettingControls.jsx";

export default function VoicePage({ toast, tick, autoSpeak, onToggleAutoSpeak }) {
  const [audioStatus, setAudioStatus] = useState(null);
  const [ttsText, setTtsText] = useState("Merhaba, sesim böyle geliyor. Nasıl, beğendin mi?");
  const [streamSentences, setStreamSentences] = useState([]);
  const [busy, setBusy] = useState({});
  const reloadTimerRef = useRef(null);
  const mountedRef = useRef(true);
  const streamAbortRef = useRef(null);
  const playerRef = useRef(null);

  useEffect(() => {
    mountedRef.current = true;
    const hush = () => window.speechSynthesis?.cancel();
    window.addEventListener("minus:tts-barge-in", hush);
    return () => {
      mountedRef.current = false;
      streamAbortRef.current?.abort();
      playerRef.current?.pause();
      window.removeEventListener("minus:tts-barge-in", hush);
      clearTimeout(reloadTimerRef.current);
      hush();
    };
  }, []);

  const load = useCallback(async () => {
    const r = await api("/api/audio/status").catch(() => null);
    if (mountedRef.current && r) setAudioStatus(r);
  }, []);
  useEffect(() => {
    load();
  }, [load, tick]);

  const audioCtrl = async (service, action) => {
    setBusy((b) => ({ ...b, [`${service}_${action}`]: true }));
    try {
      const r = await api("/api/audio/control", {
        method: "POST",
        body: JSON.stringify({ service, action }),
      });
      toast?.(
        r.ok ? `${service === "tts" ? "Seslendirme" : "Konuşma tanıma"} ${action === "start" ? "başlatıldı" : "durduruldu"}.` : r.error || "Hata",
        r.ok ? "ok" : "err"
      );
      clearTimeout(reloadTimerRef.current);
      reloadTimerRef.current = setTimeout(() => {
        load();
      }, 600);
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, [`${service}_${action}`]: false }));
    }
  };

  /** Metni ses sunucusuna okutur, ses bitince döner. `signal` iptal edilirse ses hemen kesilir. */
  const playFromServer = async (text, signal) => {
    const r = await apiOk("/api/audio/tts", { method: "POST", signal, timeoutMs: 120_000, body: JSON.stringify({ input: text, voice: "alloy" }) });
    playerRef.current?.pause();
    const player = new Audio(`data:${r.mime};base64,${r.audio_base64}`);
    playerRef.current = player;
    await new Promise((resolve, reject) => {
      player.onended = player.onpause = resolve;
      player.onerror = () => reject(new Error("Gelen ses çalınamadı."));
      signal?.addEventListener("abort", () => player.pause());
      player.play().catch(reject);
    });
  };

  const testTtsServer = async () => {
    if (!ttsText.trim()) return;
    setBusy((b) => ({ ...b, tts: true }));
    try {
      await playFromServer(ttsText.trim());
    } catch (e) {
      toast?.(e.message, "err");
    } finally {
      setBusy((b) => ({ ...b, tts: false }));
    }
  };

  const speakBrowser = () => {
    if (!("speechSynthesis" in window)) return toast?.("Tarayıcı ses sentezini desteklemiyor.", "err");
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(ttsText);
    u.lang = "tr-TR";
    window.speechSynthesis.speak(u);
  };

  const runSentenceStream = async () => {
    if (!ttsText.trim() || busy.streamTts) return;
    streamAbortRef.current?.abort();
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    streamAbortRef.current = ctrl;
    setBusy((b) => ({ ...b, streamTts: true }));
    try {
      const r = await api("/api/audio/tts/stream-sentences", {
        method: "POST",
        signal: ctrl?.signal,
        body: JSON.stringify({ text: ttsText.trim() }),
      });
      if (!mountedRef.current || ctrl?.signal.aborted) return;
      const list = r.sentences || [];
      setStreamSentences(list);
      toast?.(`${list.length} cümleye ayrıldı.`);
      if (r.tts_server_running) {
        for (const s of list) {
          if (ctrl?.signal.aborted) break;
          await playFromServer(s, ctrl?.signal);
        }
      } else if ("speechSynthesis" in window && list.length > 0) {
        window.speechSynthesis.cancel();
        for (const s of list) {
          const u = new SpeechSynthesisUtterance(s);
          u.lang = "tr-TR";
          window.speechSynthesis.speak(u);
        }
      }
    } catch (e) {
      if (e?.name !== "AbortError" && mountedRef.current) toast?.(e.message, "err");
    } finally {
      if (streamAbortRef.current === ctrl) streamAbortRef.current = null;
      if (mountedRef.current) setBusy((b) => ({ ...b, streamTts: false }));
    }
  };

  const services = [
    { id: "whisper", label: "Konuşma tanıma", desc: "Mikrofona söylediğini yazıya çevirir.", port: audioStatus?.whisper_port || 18082, up: audioStatus?.whisper_running },
    { id: "tts", label: "Seslendirme", desc: "Yanıtları doğal bir sesle okur. Kapalıyken Windows'un sesi kullanılır.", port: audioStatus?.tts_port || 18083, up: audioStatus?.tts_running },
  ];

  return (
    <>
      <div className="st-list">
        <SettingRow id="auto-speak" title="Yanıtları sesli oku" desc="Asistan yazmayı bitirince yanıtı kendiliğinden okur.">
          <ToggleSwitch label="Yanıtları sesli oku" checked={autoSpeak} onChange={onToggleAutoSpeak} />
        </SettingRow>
      </div>
      <Section title="Ses sunucuları" desc="İkisi de bilgisayarında çalışır; sesin dışarı gitmez.">
        <div className="st-list">
          {services.map((svc) => {
            const act = svc.up ? "stop" : "start";
            return (
              <Row
                key={svc.id}
                title={svc.label}
                desc={svc.desc}
                right={
                  <>
                    <Tag tone={svc.up ? "on" : "off"}>{svc.up ? `Çalışıyor, kapı ${svc.port}` : "Kapalı"}</Tag>
                    <Button size="sm" variant="secondary" disabled={!audioStatus || busy[`${svc.id}_${act}`]} onClick={() => audioCtrl(svc.id, act)}>{svc.up ? "Durdur" : "Başlat"}</Button>
                  </>
                }
              />
            );
          })}
        </div>
      </Section>
      <Section title="Sesi dene">
        <textarea className="ui-input w-full min-h-[84px] resize-y" value={ttsText} onChange={(e) => setTtsText(e.target.value)} aria-label="Okunacak metin" />
        <div className="st-acts mt-3">
          <Button size="md" variant="primary" disabled={busy.tts || !audioStatus?.tts_running} title={audioStatus?.tts_running ? undefined : "Önce seslendirmeyi başlat"} onClick={testTtsServer}>{busy.tts ? "Okunuyor…" : "Seslendirmeyle oku"}</Button>
          <Button size="md" variant="secondary" onClick={speakBrowser}>Windows sesiyle oku</Button>
          <Button size="md" variant="secondary" disabled={busy.streamTts} onClick={runSentenceStream} title="Uzun yanıtlarda ilk cümle hazır olur olmaz okumaya başlar">Cümle cümle oku</Button>
        </div>
        {streamSentences.length > 0 && <ol className="mt-4 pl-5 list-decimal text-[var(--text-secondary)] space-y-1">{streamSentences.map((x, i) => <li key={i}>{x}</li>)}</ol>}
      </Section>
    </>
  );
}
