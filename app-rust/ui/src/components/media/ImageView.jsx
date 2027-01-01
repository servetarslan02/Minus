import React, { useRef, useState } from "react";
import { Globe, ImageOff, Maximize2 } from "lucide-react";
import { PanelButton } from "../SidePanel.jsx";
import { fetchLocal, useFile } from "./files.js";
import Lightbox from "./Lightbox.jsx";
import { CopyButton, FileMenu, MediaError } from "./MediaCard.jsx";
import { copyImage } from "../../utils/clipboard.js";
import { basenameOf } from "../../utils/media.js";

const MAX_HEIGHT = 440;

const copyFrom = (src) => async () => {
  const r = src.startsWith("data:") ? await fetch(src) : await fetchLocal(src);
  await copyImage(await r.blob());
};

/** Resmin kendisi. Ölçüsü baştan bilindiği için yüklenirken yer ayrılır, tıklayınca büyür. */
export function Picture({ src, name, path = "", width, height, caption = "", tile = false, menu, onError, note }) {
  const ref = useRef(null);
  const [zoom, setZoom] = useState(false);
  const [size, setSize] = useState(null);
  const [ready, setReady] = useState(false);
  const w = width || size?.w;
  const h = height || size?.h;
  const box = tile ? undefined : w && h ? { width: Math.round(Math.min(w, (MAX_HEIGHT * w) / h)), aspectRatio: `${w} / ${h}` } : { maxHeight: MAX_HEIGHT, minHeight: 48 };
  return (
    <figure className="media-figure" data-tile={tile || undefined}>
      <div className="media-picture" style={box} data-ready={ready || undefined}>
        <button ref={ref} type="button" className="media-zoom" aria-label={`${name}: büyüt`} onClick={() => setZoom(true)} data-shot={src} data-shot-name={name} data-shot-path={path}>
          <img
            src={src}
            alt={name}
            decoding="async"
            loading="lazy"
            draggable={false}
            referrerPolicy="no-referrer"
            onLoad={(e) => {
              setReady(true);
              setSize({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight });
            }}
            onError={onError}
          />
        </button>
        <span className="media-over">
          {note}
          {!/^https?:/i.test(src) && <CopyButton label="Resmi kopyala" copy={copyFrom(src)} />}
          <PanelButton icon={Maximize2} label="Büyüt" iconClassName="!w-3.5 !h-3.5" onClick={() => setZoom(true)} />
          {menu}
        </span>
      </div>
      {caption && <figcaption title={caption}>{caption}</figcaption>}
      {zoom && <Lightbox from={ref.current} onClose={() => setZoom(false)} />}
    </figure>
  );
}

export function BrokenImage({ name, error, retry, tile }) {
  return (
    <div className="media-missing" data-tile={tile || undefined} role="img" aria-label={`${name}: ${error}`}>
      <ImageOff className="w-4 h-4 shrink-0" aria-hidden="true" />
      <span className="min-w-0">
        <span className="media-missing-name">{name}</span>
        <span className="media-missing-why">{error}</span>
      </span>
      {retry && !tile && <button type="button" className="ui-btn glass-btn ml-auto" data-size="xs" onClick={retry}>Yeniden dene</button>}
    </div>
  );
}

export default function ImageView({ path, alt = "", tile = false, full = false }) {
  const file = useFile(path, "image");
  const [bad, setBad] = useState(false);
  const own = basenameOf(path);
  const name = alt || own;
  const retry = () => {
    setBad(false);
    file.retry();
  };
  if (file.error) return <BrokenImage name={name} error={file.error} retry={retry} tile={tile} />;
  if (bad) return <BrokenImage name={name} error={file.info?.size === 0 ? "Dosya boş." : "Resim bozuk ya da yarım yazılmış."} retry={retry} tile={tile} />;
  if (!file.info) return <div className="media-wait" data-tile={tile || undefined} aria-busy="true" />;
  return (
    <Picture
      src={file.src}
      name={name}
      path={file.info.path}
      width={file.info.width}
      height={file.info.height}
      caption={alt && alt !== own ? alt : ""}
      tile={tile}
      onError={() => setBad(true)}
      menu={<FileMenu path={path} kind="image" file={file} name={own} full={full} />}
    />
  );
}

/** Birkaç resim yan yana. Kutular eşit boydadır; tıklayınca resmin tamamı açılır. */
export function Gallery({ items }) {
  const [all, setAll] = useState(false);
  const shown = all || items.length <= 9 ? items : items.slice(0, 9);
  return (
    <div className="media-gallery" data-count={Math.min(items.length, 5)} role="group" aria-label={`${items.length} resim`}>
      {shown.map((it, i) => (
        <ImageView key={`${it.path}-${i}`} path={it.path} alt={it.alt} tile />
      ))}
      {shown.length < items.length && (
        <button type="button" className="ui-btn glass-btn media-gallery-more" data-size="xs" onClick={() => setAll(true)}>
          {items.length - shown.length} resim daha
        </button>
      )}
    </div>
  );
}

/** İki resmi üst üste koyar; çizgi sürüklenince ya da ok tuşlarıyla biri ötekinin yerini alır. */
export function CompareView({ items }) {
  const [at, setAt] = useState(50);
  const a = useFile(items[0].path, "image");
  const b = useFile(items[1].path, "image");
  const [bad, setBad] = useState("");
  const error = a.error || b.error || bad;
  if (error) {
    const which = a.error || bad === items[0].path ? items[0] : items[1];
    return <section className="media-card"><MediaError error={`${basenameOf(which.path)}: ${a.error || b.error || "resim bozuk."}`} retry={() => { setBad(""); a.retry(); b.retry(); }} style={{ height: 160 }} /></section>;
  }
  const ratio = a.info?.width ? `${a.info.width} / ${a.info.height}` : "16 / 9";
  const width = a.info?.width ? `min(100%, ${Math.round(Math.min(a.info.width, (MAX_HEIGHT * a.info.width) / a.info.height))}px)` : "100%";
  return (
    <div className="media-compare" style={{ aspectRatio: ratio, width }} data-testid="image-compare">
      {b.src && <img src={b.src} alt={items[1].alt || "Sonra"} draggable={false} onError={() => setBad(items[1].path)} />}
      {a.src && <img src={a.src} alt={items[0].alt || "Önce"} draggable={false} style={{ clipPath: `inset(0 ${100 - at}% 0 0)` }} onError={() => setBad(items[0].path)} />}
      <span className="media-compare-tag" style={{ left: 10 }}>{items[0].alt || "Önce"}</span>
      <span className="media-compare-tag" style={{ right: 10 }}>{items[1].alt || "Sonra"}</span>
      <span className="media-compare-line" style={{ left: `${at}%` }} aria-hidden="true" />
      <input type="range" min="0" max="100" step="0.5" value={at} onChange={(e) => setAt(Number(e.target.value))} aria-label="Önce ve sonra arasındaki çizgi" />
    </div>
  );
}

const allowed = new Set(); // bu açılışta gösterilmesine izin verilen adresler

/** İnternetteki resim kendiliğinden yüklenmez: adres, sohbetteki bilgiyi dışarı taşıyabilir. */
export function RemoteImage({ src, alt = "" }) {
  const [show, setShow] = useState(() => allowed.has(src));
  const [bad, setBad] = useState(false);
  let host = "";
  try {
    host = new URL(src).host;
  } catch {}
  if (bad) return <BrokenImage name={alt || host} error={`${host} adresinden yüklenemedi.`} retry={() => setBad(false)} />;
  if (show) return <Picture src={src} name={alt || basenameOf(src.split(/[?#]/)[0]) || host} caption={alt} onError={() => setBad(true)} />;
  return (
    <div className="media-missing">
      <Globe className="w-4 h-4 shrink-0" aria-hidden="true" />
      <span className="min-w-0">
        <span className="media-missing-name">{alt || "İnternetten resim"}</span>
        <span className="media-missing-why" title={src}>{host}</span>
      </span>
      <button
        type="button"
        className="ui-btn glass-btn ml-auto"
        data-size="xs"
        onClick={() => {
          allowed.add(src);
          setShow(true);
        }}
      >
        Resmi yükle
      </button>
    </div>
  );
}
