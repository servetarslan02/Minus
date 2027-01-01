import React, { useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { AudioLines, Clapperboard, Maximize2, Minimize2, Pause, PictureInPicture2, Play, Volume2, VolumeX } from "lucide-react";
import { PanelButton, PanelMenu } from "../SidePanel.jsx";
import { fetchLocal, keepPlace, placeOf, useFile, useNear } from "./files.js";
import MediaCard, { ActButton, CardName, FileMenu, MediaError, MediaState, Noted } from "./MediaCard.jsx";
import { basenameOf, formatBytes, formatTime, wavePeaks } from "../../utils/media.js";

const SPEEDS = [0.75, 1, 1.25, 1.5, 2];
let playing = null; // aynı anda tek kayıt çalar

const savedVolume = () => {
  try {
    const v = Number(localStorage.getItem("minus_media_volume"));
    return v > 0 && v <= 1 ? v : 1;
  } catch {
    return 1;
  }
};

/** `<audio>` ve `<video>` için ortak denetim: durum, çalma, ilerletme, ses, hız. */
function usePlayer(ref, key) {
  const [s, setS] = useState({ on: false, time: placeOf(key) || 0, length: 0, loaded: 0, waiting: false, volume: 1, muted: false, speed: 1, error: "", w: 0, h: 0 });
  const patch = (p) => setS((prev) => ({ ...prev, ...p }));
  const frame = useRef(0);
  const tick = () => {
    const el = ref.current;
    if (!el) return;
    patch({ time: el.currentTime });
    frame.current = el.paused ? 0 : requestAnimationFrame(tick);
  };
  const stop = useEffectEvent((el) => {
    cancelAnimationFrame(frame.current);
    if (!el) return;
    if (el.currentTime > 1 && !el.ended) keepPlace(key, el.currentTime);
    el.pause(); // kapatılan kayıt arkada çalmayı sürdürmez
    if (playing === el) playing = null;
  });
  useLayoutEffect(() => {
    const at = ref;
    return () => stop(at.current);
  }, [ref]);
  const length = (el) => (Number.isFinite(el.duration) ? el.duration : 0);
  const events = {
    onLoadedMetadata: (e) => {
      e.target.volume = savedVolume();
      // Video kaldığı yeri adresindeki `#t=` ile alır.
      if (e.target.tagName === "AUDIO" && placeOf(key)) e.target.currentTime = placeOf(key);
      patch({ length: length(e.target), w: e.target.videoWidth || 0, h: e.target.videoHeight || 0, volume: e.target.volume, error: "" });
    },
    onDurationChange: (e) => patch({ length: length(e.target) }),
    onPlay: (e) => {
      if (playing && playing !== e.target) playing.pause();
      playing = e.target;
      patch({ on: true });
      cancelAnimationFrame(frame.current);
      frame.current = requestAnimationFrame(tick);
    },
    onPause: () => patch({ on: false }),
    onEnded: () => {
      keepPlace(key, 0);
      patch({ on: false });
    },
    onSeeked: (e) => patch({ time: e.target.currentTime }),
    onWaiting: () => patch({ waiting: true }),
    onPlaying: () => patch({ waiting: false }),
    onCanPlay: () => patch({ waiting: false }),
    onProgress: (e) => e.target.buffered.length && patch({ loaded: e.target.buffered.end(e.target.buffered.length - 1) }),
    onVolumeChange: (e) => {
      patch({ volume: e.target.volume, muted: e.target.muted });
      try {
        if (!e.target.muted && e.target.volume > 0) localStorage.setItem("minus_media_volume", String(e.target.volume));
      } catch {}
    },
    onRateChange: (e) => patch({ speed: e.target.playbackRate }),
    onError: (e) => patch({ on: false, error: e.target.error?.code === 2 ? "Dosya okunurken bağlantı kesildi." : "Bu kayıt burada açılamıyor: dosya bozuk ya da kodlaması desteklenmiyor." }),
  };
  const act = {
    toggle: () => {
      const el = ref.current;
      if (!el) return;
      if (el.paused) el.play().catch((e) => e.name !== "AbortError" && patch({ error: "Kayıt başlatılamadı: dosya bozuk ya da kodlaması desteklenmiyor." }));
      else el.pause();
    },
    seek: (t) => {
      const el = ref.current;
      if (!el || !s.length) return;
      el.currentTime = Math.min(s.length, Math.max(0, t));
      patch({ time: el.currentTime });
    },
    volume: (v) => {
      const el = ref.current;
      if (!el) return;
      el.muted = v === 0;
      if (v > 0) el.volume = Math.min(1, v);
    },
    mute: () => {
      ref.current.muted = !ref.current.muted;
    },
    speed: (v) => {
      ref.current.playbackRate = v;
    },
  };
  const onKeyDown = (e) => {
    if (e.target.closest("[role=menu]") || (e.target.tagName === "INPUT" && e.key.startsWith("Arrow"))) return;
    const run = { " ": e.target.tagName === "BUTTON" ? null : act.toggle, k: act.toggle, ArrowLeft: () => act.seek(s.time - 5), ArrowRight: () => act.seek(s.time + 5), j: () => act.seek(s.time - 10), l: () => act.seek(s.time + 10), m: act.mute, Home: () => act.seek(0) }[e.key];
    if (!run || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    run();
  };
  return { s, events, act, onKeyDown };
}

const speedItems = (s, act) => SPEEDS.map((v) => ({ id: `hız${v}`, label: v === 1 ? "Olağan hız" : `${String(v).replace(".", ",")}× hız`, checked: s.speed === v, onSelect: () => act.speed(v) }));

function Seek({ s, act, children, className = "" }) {
  const bar = useRef(null);
  const at = (e) => {
    const r = bar.current.getBoundingClientRect();
    act.seek(((e.clientX - r.left) / r.width) * s.length);
  };
  return (
    <div
      ref={bar}
      role="slider"
      tabIndex={0}
      aria-label="Kayıttaki yer"
      aria-valuemin={0}
      aria-valuemax={Math.round(s.length)}
      aria-valuenow={Math.round(s.time)}
      aria-valuetext={`${formatTime(s.time)} / ${formatTime(s.length)}`}
      className={`media-seek ${className}`}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture?.(e.pointerId);
        at(e);
      }}
      onPointerMove={(e) => e.buttons === 1 && at(e)}
    >
      {children}
    </div>
  );
}

function Volume({ s, act }) {
  const level = s.muted ? 0 : s.volume;
  return (
    <span className="media-volume">
      <PanelButton icon={level ? Volume2 : VolumeX} label={level ? "Sesi kapat (M)" : "Sesi aç (M)"} onClick={act.mute} />
      <input type="range" min="0" max="1" step="0.05" value={level} onChange={(e) => act.volume(Number(e.target.value))} aria-label="Ses düzeyi" />
    </span>
  );
}

const BARS = 120;
const MAX_WAVE_BYTES = 60 * 1024 * 1024;
const MAX_WAVE_SECONDS = 20 * 60;
const waves = new Map();

/** Dalga biçimi. Uzun ya da çok büyük kayıtta çözmek belleği doldurur; orada düz çubuk kalır. */
function useWave(src, info, seconds, near) {
  const [peaks, setPeaks] = useState(() => waves.get(src) || null);
  const wanted = near && src && seconds > 0 && seconds <= MAX_WAVE_SECONDS && info.size <= MAX_WAVE_BYTES;
  useEffect(() => {
    if (!wanted || waves.has(src)) return undefined;
    const stop = new AbortController();
    (async () => {
      const data = await (await fetchLocal(src, { signal: stop.signal })).arrayBuffer();
      // Düşük örnekleme yeter; bellek sekizde bire iner.
      const sound = await new OfflineAudioContext(1, 1, 8000).decodeAudioData(data);
      const p = wavePeaks(Array.from({ length: sound.numberOfChannels }, (_, i) => sound.getChannelData(i)), BARS);
      if (waves.size > 60) waves.clear();
      waves.set(src, p);
      if (!stop.signal.aborted) setPeaks(p);
    })().catch(() => {});
    return () => stop.abort();
  }, [wanted, src]);
  return peaks;
}

export function AudioView({ path, alt = "", full = false }) {
  const file = useFile(path, "audio");
  const el = useRef(null);
  const { ref, near } = useNear("300px");
  const { s, events, act, onKeyDown } = usePlayer(el, path);
  const peaks = useWave(file.src, file.info, s.length, near);
  const name = alt || basenameOf(path);
  const done = s.length ? s.time / s.length : 0;
  const error = file.error || s.error;
  return (
    <div ref={ref} className="media-block">
      <Noted>{(note) => <section className="media-card media-audio" data-full={full || undefined} aria-label={name} data-testid="inline-audio-card" onKeyDown={onKeyDown}>
        <button type="button" className="media-play" aria-label={s.on ? "Duraklat" : "Çal"} title={s.on ? "Duraklat" : "Çal"} onClick={act.toggle} disabled={!!error || !file.info}>
          {s.on ? <Pause className="w-4 h-4" fill="currentColor" /> : <Play className="w-4 h-4 translate-x-px" fill="currentColor" />}
        </button>
        <div className="media-audio-body">
          <div className="media-audio-line">
            <CardName icon={AudioLines} name={name} title={path} fixed={full} />
            {note && <span className="media-warn" role="alert">{note}</span>}
            <span className="media-meta">{error || note ? "" : s.length ? `${formatTime(s.time)} / ${formatTime(s.length)}` : ""}</span>
          </div>
          {error ? (
            <p className="media-audio-error" role="alert">{file.info?.size === 0 ? "Dosya boş." : error}</p>
          ) : (
            <Seek s={s} act={act} className="media-wave">
              <svg viewBox={`0 0 ${BARS * 4} 32`} preserveAspectRatio="none" aria-hidden="true" data-ready={peaks ? true : undefined}>
                {Array.from({ length: BARS }, (_, i) => {
                  const h = peaks ? Math.max(2, peaks[i] * 30) : 2;
                  return <rect key={i} x={i * 4 + 0.75} y={16 - h / 2} width="2.5" height={h} rx="1.2" data-past={(i + 0.5) / BARS <= done || undefined} />;
                })}
              </svg>
            </Seek>
          )}
        </div>
        <span className="media-actions">
          <Volume s={s} act={act} />
          <FileMenu path={path} kind="audio" file={file} name={basenameOf(path)} full={full} extra={[...speedItems(s, act), null]} />
        </span>
        {file.src && <audio ref={el} src={file.src} preload="metadata" {...events} />}
      </section>}</Noted>
    </div>
  );
}

export function VideoView({ path, alt = "", full = false }) {
  const file = useFile(path, "video");
  const el = useRef(null);
  const frame = useRef(null);
  const { ref, near } = useNear("600px");
  const { s, events, act, onKeyDown } = usePlayer(el, path);
  const [big, setBig] = useState(false);
  const [idle, setIdle] = useState(false);
  const rest = useRef(0);
  const name = alt || basenameOf(path);
  const error = file.error || s.error;
  useEffect(() => {
    const on = () => setBig(document.fullscreenElement === frame.current && frame.current !== null);
    document.addEventListener("fullscreenchange", on);
    return () => {
      document.removeEventListener("fullscreenchange", on);
      clearTimeout(rest.current);
    };
  }, []);
  const wake = () => {
    setIdle(false);
    clearTimeout(rest.current);
    rest.current = setTimeout(() => setIdle(true), 2200);
  };
  const toggleBig = async () => void (await (big ? document.exitFullscreen() : frame.current.requestFullscreen()));
  // Uzaklaşan video belleği bırakır, dönünce kaldığı yerden sürer. Baştaki kare siyah olabilir; önizleme onda bir saniyeden alınır.
  const shown = near || s.on || full;
  const src = useMemo(() => (shown && file.src ? `${file.src}#t=${Math.max(0.1, s.time).toFixed(1)}` : ""), [shown, file.src]);
  const tall = s.h > s.w;
  const box = full ? undefined : { aspectRatio: s.w ? `${s.w} / ${s.h}` : "16 / 9", ...(tall ? { maxHeight: 460 } : {}) };
  return (
    <div ref={ref} className="media-block">
      <MediaCard
        icon={Clapperboard}
        name={name}
        full={full}
        className="media-video"
        testId="inline-video-card"
        style={tall && !full ? { width: `min(100%, ${Math.max(300, Math.round((460 * s.w) / s.h))}px)` } : undefined}
        meta={file.info && <><span>{s.length ? formatTime(s.length) : ""}</span><span className="media-wide">{formatBytes(file.info.size)}</span></>}
        actions={<FileMenu path={path} kind="video" file={file} name={basenameOf(path)} full={full} />}
      >
        {error ? (
          <MediaError file={file} error={file.info?.size === 0 ? "Dosya boş." : error} retry={file.error ? file.retry : undefined} style={{ height: 180 }} />
        ) : (
          <div ref={frame} className="media-screen" style={box} data-idle={(idle && s.on) || undefined} onPointerMove={wake} onPointerLeave={() => setIdle(true)} onKeyDown={onKeyDown}>
            {src ? <video ref={el} src={src} preload="metadata" playsInline onClick={act.toggle} onDoubleClick={() => toggleBig().catch(() => {})} {...events} /> : <MediaState busy title="Video hazırlanıyor" />}
            {!s.on && s.length > 0 && (
              <button type="button" className="media-play media-play-big" aria-label="Çal" onClick={act.toggle}>
                <Play className="w-6 h-6 translate-x-px" fill="currentColor" />
              </button>
            )}
            {s.waiting && s.on && <span className="media-spin" role="status" aria-label="Yükleniyor" />}
            <div className="media-controls">
              <Seek s={s} act={act} className="media-track">
                <span style={{ width: `${s.length ? (s.loaded / s.length) * 100 : 0}%` }} className="media-track-loaded" />
                <span style={{ width: `${s.length ? (s.time / s.length) * 100 : 0}%` }} className="media-track-past" />
              </Seek>
              <div className="media-controls-row">
                <PanelButton icon={s.on ? Pause : Play} label={s.on ? "Duraklat (K)" : "Çal (K)"} onClick={act.toggle} />
                <Volume s={s} act={act} />
                <span className="media-time">{formatTime(s.time)} / {formatTime(s.length)}</span>
                <span className="ml-auto flex">
                  <PanelMenu label="Hız" icon={speedIcon(s.speed)} items={speedItems(s, act)} />
                  {globalThis.document?.pictureInPictureEnabled && <ActButton icon={PictureInPicture2} small={false} label="Küçük pencerede izle" fail="Küçük pencere açılamadı" run={() => el.current.requestPictureInPicture()} />}
                  <ActButton icon={big ? Minimize2 : Maximize2} small={false} label={big ? "Tam ekrandan çık" : "Tam ekran"} done={big ? "Tam ekrandan çık" : "Tam ekran"} fail="Tam ekran açılamadı" run={toggleBig} />
                </span>
              </div>
            </div>
          </div>
        )}
      </MediaCard>
    </div>
  );
}

const icons = new Map();
function speedIcon(speed) {
  if (!icons.has(speed)) icons.set(speed, () => <span className="text-[12px] font-medium tabular">{String(speed).replace(".", ",")}×</span>);
  return icons.get(speed);
}
