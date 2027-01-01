import React from "react";
import { Button, Mark } from "../ui.jsx";
import { Module, Row, Switch } from "../settings/kit.jsx";

export default function V4AudioPipelineCard({ audioStatus, audioCtrl, ttsText, setTtsText, speakBrowser, testTtsServer, runSentenceStream, streamSentences, busy, autoSpeak, onToggleAutoSpeak, onRefresh }) {
  const services = [
    { id: "whisper", title: "Konuşmanı yazıya çevir", name: "Whisper", port: audioStatus.whisper_port || 18082, up: audioStatus.whisper_running },
    { id: "tts", title: "Yanıtı seslendir", name: "Audio.cpp", port: audioStatus.tts_port || 18083, up: audioStatus.tts_running },
  ];
  return (
    <>
      <Module id="voice" sub={services.map((x) => `${x.name} ${x.up ? "açık" : "kapalı"}`).join(", ")} actions={<Button variant="ghost" onClick={onRefresh}>Yenile</Button>}>
        <div data-setting="voice-services">
          {services.map((svc) => (
            <Row key={svc.id} title={svc.title} desc={`${svc.name}, port ${svc.port}. ${svc.up ? "Çalışıyor." : "Kapalı."}`}>
              <Mark state={svc.up ? "on" : "off"} />
              <Button variant={svc.up ? "danger" : "secondary"} disabled={busy[`${svc.id}_${svc.up ? "stop" : "start"}`]} onClick={() => audioCtrl(svc.id, svc.up ? "stop" : "start")}>{svc.up ? "Durdur" : "Başlat"}</Button>
            </Row>
          ))}
        </div>
        <Row id="auto-speak" title="Yanıtları sesli oku" desc="Her yanıt bitince kendiliğinden okunur.">
          <Switch label="Yanıtları sesli oku" checked={autoSpeak} onChange={onToggleAutoSpeak} />
        </Row>
      </Module>
      <Module id="voice-try" sub="Yazdığını sesli okutur">
        <div data-setting="voice-test" className="flex flex-col gap-3 pt-3">
          <input value={ttsText} aria-label="Okunacak metin" onChange={(e) => setTtsText(e.target.value)} className="ui-input !h-[34px]" />
          <div className="set-actions">
            <Button onClick={speakBrowser}>Windows sesiyle oku</Button>
            <Button disabled={busy.tts || !audioStatus.tts_running} title={audioStatus.tts_running ? undefined : "Önce Audio.cpp motorunu başlat"} onClick={testTtsServer}>Audio.cpp motorunu dene</Button>
            <Button disabled={busy.streamTts} onClick={runSentenceStream}>Cümle cümle oku</Button>
          </div>
          {streamSentences.length > 0 && (
            <ol className="list-decimal pl-5 text-[12.5px] leading-5 text-[var(--text-secondary)]">
              {streamSentences.map((s, i) => <li key={i}>{s}</li>)}
            </ol>
          )}
        </div>
      </Module>
    </>
  );
}
