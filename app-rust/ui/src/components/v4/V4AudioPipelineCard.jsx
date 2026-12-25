import React from "react";
import { Mic, Play, RefreshCw, Square, Volume2 } from "lucide-react";
import { Badge, Button, FieldLabel, Panel, StatusDot } from "../ui.jsx";

export default function V4AudioPipelineCard({
  audioStatus, audioCtrl, loadAll, ttsText, setTtsText,
  speakBrowser, testTtsServer, runSentenceStream, streamSentences, busy,
}) {
  return (
      <Panel className="p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Mic className="w-4 h-4 text-[var(--accent-text)]" />
            <h3 className="text-xs font-semibold">Yerel Ses Hattı (Whisper STT & Audio.cpp TTS)</h3>
          </div>
          <Button size="xs" variant="ghost" onClick={loadAll}>
            <RefreshCw className="w-3 h-3" />
          </Button>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          {[
            { id: "whisper", label: "Whisper STT", port: audioStatus.whisper_port || 18082, up: audioStatus.whisper_running },
            { id: "tts", label: "Audio.cpp TTS", port: audioStatus.tts_port || 18083, up: audioStatus.tts_running },
          ].map((svc) => (
            <div
              key={svc.id}
              className="flex items-center justify-between gap-2 p-2.5 rounded-xl bg-[var(--bg-code)] border border-[var(--border-subtle)]"
            >
              <div className="flex items-center gap-2">
                <StatusDot state={svc.up ? "on" : "off"} />
                <div>
                  <div className="text-[11.5px] font-semibold">{svc.label}</div>
                  <div className="text-[10px] font-mono text-[var(--text-muted)]">
                    :{svc.port} · {svc.up ? "Çalışıyor" : "Kapalı"}
                  </div>
                </div>
              </div>
              <div className="flex items-center gap-1.5">
                {svc.up ? (
                  <Button
                    size="xs"
                    variant="danger"
                    disabled={busy[`${svc.id}_stop`]}
                    onClick={() => audioCtrl(svc.id, "stop")}
                  >
                    <Square className="w-2.5 h-2.5 fill-current" />
                    Durdur
                  </Button>
                ) : (
                  <Button
                    size="xs"
                    variant="primary"
                    disabled={busy[`${svc.id}_start`]}
                    onClick={() => audioCtrl(svc.id, "start")}
                  >
                    <Play className="w-2.5 h-2.5 fill-current" />
                    Başlat
                  </Button>
                )}
              </div>
            </div>
          ))}
        </div>

        <div className="flex flex-wrap gap-2">
          <input
            value={ttsText}
            onChange={(e) => setTtsText(e.target.value)}
            placeholder="Sesli okuma veya TTS sunucu testi için metin…"
            className="flex-1 min-w-[200px] ui-input text-xs"
          />
          <Button size="sm" variant="secondary" disabled={busy.tts} onClick={testTtsServer}>
            <Volume2 className="w-3.5 h-3.5" />
            TTS Sunucu Test
          </Button>
          <Button size="sm" variant="accentSoft" onClick={speakBrowser}>
            <Volume2 className="w-3.5 h-3.5" />
            Tarayıcıda Oku
          </Button>
          <Button size="sm" variant="secondary" disabled={busy.streamTts} onClick={runSentenceStream}>
            <Volume2 className="w-3.5 h-3.5" />
            Cümle Akışı
          </Button>
        </div>
        {streamSentences.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-1">
            {streamSentences.map((s, i) => (
              <Badge key={i} tone="info">
                #{i + 1}: {s}
              </Badge>
            ))}
          </div>
        )}
      </Panel>
  );
}
