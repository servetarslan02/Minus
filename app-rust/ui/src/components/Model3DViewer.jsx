import React, { useContext, useEffect, useEffectEvent, useRef, useState } from "react";
import { Box, Camera, Grid3X3, Maximize2, Minimize2, Pause, Play, RefreshCw, RotateCcw, Triangle } from "lucide-react";
import { PanelButton, PanelMenu } from "./SidePanel.jsx";
import { ChatSession, fetchLocal, useFile, useFlash, useNear } from "./media/files.js";
import MediaCard, { FileMenu, MediaError, MediaState } from "./media/MediaCard.jsx";
import { basenameOf, detectMediaKind, formatBytes, localMediaUrl } from "../utils/media.js";

const MAX_BYTES = 300 * 1024 * 1024;
const REST_MS = 8000; // ekrandan çıkan model bu kadar sonra ekran kartından silinir, yerinde son karesi kalır

const sizeText = (s, unit) => {
  const big = Math.max(s.x, s.y, s.z);
  const digits = big >= 100 ? 0 : big >= 1 ? 2 : 4;
  return `${[s.x, s.z, s.y].map((v) => v.toLocaleString("tr-TR", { maximumFractionDigits: digits })).join(" × ")}${unit ? ` ${unit}` : ""}`;
};

export default function Model3DViewer({ path, alt = "", full = false }) {
  const sid = useContext(ChatSession);
  const file = useFile(path, "3d");
  const { ref, near, seen } = useNear("400px");
  const host = useRef(null);
  const viewer = useRef(null);
  const [awake, setAwake] = useState(false);
  const [still, setStill] = useState("");
  const [state, setState] = useState("busy"); // busy | ok | bad
  const [error, setError] = useState("");
  const [facts, setFacts] = useState(null);
  const [clip, setClip] = useState(0);
  const [play, setPlay] = useState(true);
  const [spin, setSpin] = useState(false);
  const [wire, setWire] = useState(false);
  const [grid, setGrid] = useState(true);
  const [big, setBig] = useState(false);
  const [turn, setTurn] = useState(0);
  const [snapped, flash] = useFlash(1800);
  const name = alt || basenameOf(path);
  const { ext } = detectMediaKind(path);
  const { src, info } = file;
  const dark = typeof document === "undefined" || document.documentElement.dataset.theme !== "light";

  useEffect(() => {
    if (near || full) {
      setAwake(true);
      return undefined;
    }
    const t = setTimeout(() => setAwake(false), REST_MS);
    return () => clearTimeout(t);
  }, [near, full]);

  const settings = useEffectEvent((v, clips) => {
    v.wire(wire);
    v.grid(grid);
    v.rotate(spin);
    if (clips) {
      if (clip) v.clip(Math.min(clip, clips - 1));
      v.play(play);
    }
  });
  useEffect(() => {
    if (!awake || !src) return undefined;
    const stop = new AbortController();
    const missing = new Set();
    let own = null;
    setState("busy");
    setError("");
    (async () => {
      if (info.size > MAX_BYTES) throw new Error("Model 300 MB'tan büyük; burada açılmaz.");
      const [scene, data] = await Promise.all([import("./media/scene3d.js"), fetchLocal(src, { signal: stop.signal }).then((r) => (ext === "gltf" ? r.text() : r.arrayBuffer()))]);
      const model = await scene.readModel(data, ext, (part) => localMediaUrl(path, "3d", { sid, part }), (url) => missing.add(new URL(url, window.location.origin).searchParams.get("part") || url));
      if (stop.signal.aborted) return scene.dispose(model.root);
      try {
        own = scene.createViewer(host.current, { dark, onLost: () => { setError("Ekran kartı 3B görünümü kapattı; bellek dolmuş olabilir."); setState("bad"); } });
      } catch {
        scene.dispose(model.root);
        throw new Error("3B görünüm açılamadı: WebGL kapalı ya da ekran kartı meşgul.");
      }
      viewer.current = own;
      const r = host.current.getBoundingClientRect();
      own.resize(r.width, r.height);
      const m = own.show(model);
      settings(own, model.clips.length);
      setFacts({ size: m.size, unit: model.unit, triangles: m.triangles, points: m.points, clips: model.clips.map((c, i) => c.name || `Animasyon ${i + 1}`), missing: [...missing] });
      setState("ok");
      return undefined;
    })().catch((e) => {
      if (stop.signal.aborted) return;
      setError(/JSON|Unexpected|Unsupported|magic|format|offset|length|bounds/i.test(e?.message || "") ? "Model dosyası bozuk ya da yarım yazılmış." : String(e?.message || "Model açılamadı.").slice(0, 160));
      setState("bad");
    });
    return () => {
      stop.abort();
      if (own) {
        try {
          setStill(own.picture());
        } catch {}
        own.close();
      }
      viewer.current = null;
    };
  }, [awake, src, info, ext, path, sid, dark, turn]);

  useEffect(() => viewer.current?.visible(seen || full || big), [seen, full, big, state]);
  useEffect(() => viewer.current?.rotate(spin), [spin]);
  useEffect(() => viewer.current?.wire(wire), [wire]);
  useEffect(() => viewer.current?.grid(grid), [grid]);
  useEffect(() => viewer.current?.play(play), [play]);
  useEffect(() => {
    const el = host.current;
    if (!el) return undefined;
    const ro = new ResizeObserver(([e]) => viewer.current?.resize(e.contentRect.width, e.contentRect.height));
    ro.observe(el);
    return () => ro.disconnect();
  }, [file.error]);

  const snap = () => {
    const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg-code").trim() || "#101216";
    window.dispatchEvent(new CustomEvent("minus:attach-image", { detail: { dataUrl: viewer.current.picture(bg), name: `${name}_aci.png` } }));
    flash();
  };
  const onKeyDown = (e) => {
    if (e.key === "Escape" && big) {
      e.stopPropagation();
      setBig(false);
      return;
    }
    if (e.target !== host.current || !viewer.current) return;
    const v = viewer.current;
    const run = { ArrowLeft: () => v.turn(-0.15, 0), ArrowRight: () => v.turn(0.15, 0), ArrowUp: () => v.turn(0, 0.12), ArrowDown: () => v.turn(0, -0.12), "+": () => v.zoom(0.85), "-": () => v.zoom(1.18), 0: () => v.reset() }[e.key];
    if (!run) return;
    e.preventDefault();
    run();
  };

  const ok = state === "ok";
  const problem = file.error || (info?.size === 0 ? "Dosya boş." : state === "bad" ? error : "");
  const clips = facts?.clips || [];
  return (
    <div ref={ref} className="media-block" data-full={full || undefined}>
      <MediaCard
        icon={Box}
        name={name}
        full={full}
        testId="model-3d-viewer"
        className={big ? "media-expanded" : ""}
        onKeyDown={onKeyDown}
        meta={facts && ok ? <span className="media-wide">{facts.points && !facts.triangles ? `${facts.points.toLocaleString("tr-TR")} nokta` : `${facts.triangles.toLocaleString("tr-TR")} üçgen`}</span> : info && <span>{formatBytes(info.size)}</span>}
        actions={
          <>
            {!problem && clips.length > 0 && <PanelButton icon={play ? Pause : Play} label={play ? "Animasyonu duraklat" : "Animasyonu oynat"} disabled={!ok} onClick={() => setPlay((v) => !v)} />}
            {!problem && clips.length > 1 && (
              <PanelMenu
                label="Animasyon seç"
                icon={ClipIcon}
                items={clips.map((c, i) => ({ id: `klip${i}`, label: c, checked: i === clip, onSelect: () => { setClip(i); viewer.current?.clip(i); setPlay(true); } }))}
              />
            )}
            {!problem && (
              <>
                <PanelButton icon={RefreshCw} label={spin ? "Döndürmeyi durdur" : "Kendiliğinden döndür"} active={spin} disabled={!ok} onClick={() => setSpin((v) => !v)} />
                <PanelButton icon={RotateCcw} label="Başlangıç açısı" disabled={!ok} onClick={() => viewer.current?.reset()} />
                <PanelButton icon={Camera} label={snapped ? "Sohbete eklendi" : "Bu açıyı sohbete ekle"} active={Boolean(snapped)} disabled={!ok} data-testid="model-3d-snap-btn" onClick={snap} />
                {!full && <PanelButton icon={big ? Minimize2 : Maximize2} label={big ? "Küçült (Esc)" : "Büyüt"} onClick={() => setBig((v) => !v)} />}
              </>
            )}
            <FileMenu
              path={path}
              kind="3d"
              file={file}
              name={basenameOf(path)}
              full={full}
              extra={[
                { id: "tel", label: "Tel kafes", icon: Triangle, checked: wire, disabled: !ok, onSelect: () => setWire((v) => !v) },
                { id: "izgara", label: "Zemin ızgarası", icon: Grid3X3, checked: grid, disabled: !ok, onSelect: () => setGrid((v) => !v) },
                null,
              ]}
            />
          </>
        }
      >
        {problem ? (
          <MediaError error={problem} retry={() => { file.retry(); setTurn((t) => t + 1); }} style={{ height: 200 }} />
        ) : (
          <div className="model-stage">
            {still && !ok && <img src={still} alt="" aria-hidden="true" className="model-still" />}
            <div ref={host} className="model-host" tabIndex={0} role="application" aria-label={`${name}: 3B model. Ok tuşları döndürür, artı ve eksi yakınlaştırır.`} onDoubleClick={() => viewer.current?.reset()} />
            {!ok && !still && <MediaState busy title="Model açılıyor" />}
            {ok && <p className="model-size">{sizeText(facts.size, facts.unit)}</p>}
            {ok && facts.missing.length > 0 && <p className="model-missing" title={facts.missing.join("\n")}>{facts.missing.length} doku dosyası bulunamadı</p>}
          </div>
        )}
      </MediaCard>
    </div>
  );
}

const ClipIcon = () => <span className="text-[12px] font-medium">Klip</span>;
