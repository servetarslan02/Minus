import React, { useEffect, useEffectEvent, useRef, useState } from "react";
import { ChevronDown, ChevronUp, FileText, Minus, MoveHorizontal, Plus } from "lucide-react";
import { PanelButton } from "../drawers/SidePanel.jsx";
import { keepPlace, placeOf, useFile, useNear } from "./files.js";
import MediaCard, { BigButton, FileMenu, MediaError, MediaState, useBig } from "./MediaCard.jsx";
import { getAuthHeaders } from "../../api.js";
import { basenameOf } from "../../utils/files/media.js";

let engine = null;
/** pdf.js yalnız ilk PDF görününce iner. Öteki derleme Chromium 140 ister; güncellenmemiş WebView2'de açılmaz. */
function loadPdf() {
  engine ??= import("pdfjs-dist/legacy/build/pdf.min.mjs").then((lib) => {
    lib.GlobalWorkerOptions.workerSrc = new URL("pdfjs-dist/legacy/build/pdf.worker.min.mjs", import.meta.url).href;
    return lib;
  }).catch((e) => {
    engine = null;
    throw e;
  });
  return engine;
}

const why = (e) =>
  e?.name === "PasswordException" ? "Bu PDF parola istiyor; burada açılamıyor."
    : e?.name === "InvalidPDFException" ? "PDF bozuk ya da yarım yazılmış."
      : `PDF açılamadı: ${String(e?.message || e).slice(0, 160)}`;

/** Tek sayfa. Yalnız ekrana yaklaşınca çizilir, uzaklaşınca belleği geri verir. */
function Page({ lib, doc, no, width, ratio, root, onSeen }) {
  const box = useRef(null);
  const canvas = useRef(null);
  const text = useRef(null);
  const [near, setNear] = useState(false);
  const [own, setOwn] = useState(ratio);
  const [failed, setFailed] = useState(false);
  const seen = useEffectEvent(onSeen);
  useEffect(() => {
    const draw = new IntersectionObserver(([e]) => setNear(e.isIntersecting), { root: root.current, rootMargin: "800px 0px" });
    const mid = new IntersectionObserver(([e]) => e.isIntersecting && seen(no), { root: root.current, rootMargin: "-45% 0px -50% 0px" });
    draw.observe(box.current);
    mid.observe(box.current);
    return () => {
      draw.disconnect();
      mid.disconnect();
    };
  }, [no, root]);
  useEffect(() => {
    if (!near || !width) return undefined;
    let task;
    let layer;
    let alive = true;
    const view = canvas.current;
    const words = text.current;
    (async () => {
      const page = await doc.getPage(no);
      if (!alive) return;
      const base = page.getViewport({ scale: 1 });
      setOwn(base.height / base.width);
      const viewport = page.getViewport({ scale: width / base.width });
      const sharp = Math.min(window.devicePixelRatio || 1, 2);
      view.width = Math.floor(viewport.width * sharp);
      view.height = Math.floor(viewport.height * sharp);
      task = page.render({ canvas: view, viewport, transform: sharp === 1 ? undefined : [sharp, 0, 0, sharp, 0, 0] });
      await task.promise;
      if (!alive) return;
      try {
        words.replaceChildren();
        words.style.setProperty("--total-scale-factor", String(viewport.scale));
        layer = new lib.TextLayer({ textContentSource: page.streamTextContent(), container: words, viewport });
        await layer.render();
      } catch {} // sayfa çizildi; yalnız metin seçimi eksik kalır
    })().catch((e) => alive && e?.name !== "RenderingCancelledException" && e?.name !== "AbortException" && setFailed(true));
    return () => {
      alive = false;
      task?.cancel();
      layer?.cancel();
      view.width = 0;
      view.height = 0;
      words.replaceChildren();
    };
  }, [near, width, doc, no, lib]);
  return (
    <div ref={box} className="pdf-page" data-page={no} style={{ width, height: Math.round(width * own) }}>
      <canvas ref={canvas} aria-label={`${no}. sayfa`} />
      <div ref={text} className="pdf-text" />
      {failed && <p className="pdf-page-error">{no}. sayfa çizilemedi.</p>}
    </div>
  );
}

export default function PdfView({ path, alt = "", full = false }) {
  const file = useFile(path, "pdf");
  const { ref, near } = useNear("500px");
  const [wanted, setWanted] = useState(false);
  const [pdf, setPdf] = useState(null);
  const [error, setError] = useState("");
  const [page, setPage] = useState(1);
  const [typed, setTyped] = useState(null);
  const [zoom, setZoom] = useState(1);
  const [room, setRoom] = useState(0);
  const scroll = useRef(null);
  const view = useBig();
  const tall = full || view.big;
  const name = alt || basenameOf(path);
  const count = pdf?.doc.numPages || 0;

  useEffect(() => {
    if (near) setWanted(true);
  }, [near]);
  useEffect(() => {
    if (!wanted || !file.src) return undefined;
    let task;
    let alive = true;
    setError("");
    setPdf(null);
    (async () => {
      const lib = await loadPdf();
      if (!alive) return;
      task = lib.getDocument({ url: file.src, httpHeaders: getAuthHeaders(), wasmUrl: __PDF_WASM__, enableXfa: false, isEvalSupported: false });
      const doc = await task.promise;
      const first = (await doc.getPage(1)).getViewport({ scale: 1 });
      if (alive) setPdf({ lib, doc, ratio: first.height / first.width });
    })().catch((e) => alive && setError(why(e)));
    return () => {
      alive = false;
      task?.destroy();
    };
  }, [wanted, file.src]);
  useEffect(() => {
    const el = scroll.current;
    if (!el) return undefined;
    const ro = new ResizeObserver(([e]) => setRoom(Math.floor(e.contentRect.width)));
    ro.observe(el);
    return () => ro.disconnect();
  }, [pdf]);

  // Kapatılıp açılan belge kaldığı sayfadan sürer.
  const resume = useEffectEvent(() => placeOf(path) > 1 && go(placeOf(path)));
  const ready = room > 0 && pdf;
  useEffect(() => {
    if (ready) resume();
  }, [ready]);
  const seen = (n) => {
    setPage(n);
    keepPlace(path, n);
  };

  const go = (n) => {
    const to = Math.min(count, Math.max(1, Math.round(n) || 1));
    const el = scroll.current?.querySelector(`[data-page="${to}"]`);
    if (el) scroll.current.scrollTop = el.offsetTop - 12;
    seen(to);
  };
  const scale = (next) => {
    const el = scroll.current;
    const z = Math.min(4, Math.max(0.5, next));
    const keep = el.scrollTop / Math.max(1, el.scrollHeight);
    setZoom(z);
    requestAnimationFrame(() => {
      el.scrollTop = keep * el.scrollHeight;
    });
  };
  const onKeyDown = (e) => {
    if (e.target.tagName === "INPUT") return;
    const run = { ArrowLeft: () => go(page - 1), ArrowRight: () => go(page + 1), Home: () => go(1), End: () => go(count), "+": () => scale(zoom * 1.25), "-": () => scale(zoom / 1.25) }[e.key];
    if (!run || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    run();
  };
  const width = Math.round(Math.min(room - 24, 980) * zoom);
  const problem = file.error || (file.info?.size === 0 ? "Dosya boş." : error);
  const height = tall ? undefined : 560;

  return (
    <div ref={ref} className="media-block" data-full={full || undefined}>
      <MediaCard
        icon={FileText}
        name={name}
        full={full}
        view={view}
        testId="inline-pdf-card"
        actions={
          <>
            {count > 0 && (
              <span className="media-pages">
                <PanelButton icon={ChevronUp} label="Önceki sayfa" disabled={page <= 1} onClick={() => go(page - 1)} />
                <input
                  aria-label="Sayfa"
                  inputMode="numeric"
                  value={typed ?? page}
                  style={{ width: `${String(count).length + 2}ch` }}
                  onChange={(e) => setTyped(e.target.value.replace(/\D/g, ""))}
                  onFocus={(e) => e.target.select()}
                  onBlur={() => setTyped(null)}
                  onKeyDown={(e) => {
                    if (e.key !== "Enter") return;
                    go(Number(typed ?? page));
                    setTyped(null);
                  }}
                />
                <span>/ {count}</span>
                <PanelButton icon={ChevronDown} label="Sonraki sayfa" disabled={page >= count} onClick={() => go(page + 1)} />
                <span className="media-sep media-wide" />
                <PanelButton icon={Minus} label="Uzaklaştır" className="media-wide" disabled={zoom <= 0.5} onClick={() => scale(zoom / 1.25)} />
                <PanelButton icon={MoveHorizontal} label="Genişliğe sığdır" className="media-wide" disabled={zoom === 1} onClick={() => scale(1)} />
                <PanelButton icon={Plus} label="Yakınlaştır" className="media-wide" disabled={zoom >= 4} onClick={() => scale(zoom * 1.25)} />
              </span>
            )}
            {!full && !problem && <BigButton view={view} />}
            <FileMenu path={path} kind="pdf" file={file} name={basenameOf(path)} full={full} />
          </>
        }
      >
        {problem ? (
          <MediaError file={file} error={problem} retry={file.error ? file.retry : undefined} style={{ height: 180 }} />
        ) : pdf ? (
          <div ref={scroll} className="pdf-scroll" style={{ height }} tabIndex={0} role="document" aria-label={`${name}, ${count} sayfa`} onKeyDown={onKeyDown}>
            {room > 0 && Array.from({ length: count }, (_, i) => <Page key={i} lib={pdf.lib} doc={pdf.doc} no={i + 1} width={width} ratio={pdf.ratio} root={scroll} onSeen={seen} />)}
          </div>
        ) : (
          <MediaState busy title="PDF açılıyor" style={{ height }} />
        )}
      </MediaCard>
    </div>
  );
}
