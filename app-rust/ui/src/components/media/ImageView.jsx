import React, { useEffect, useRef, useState } from "react";
import { Columns2, Copy, FolderOpen, Globe, Image, ImageOff, Images, Maximize2, MoreHorizontal } from "lucide-react";
import { PanelButton, PanelMenu } from "../drawers/SidePanel.jsx";
import { onThisPc, revealFile, useFile } from "./files.js";
import Lightbox from "./Lightbox.jsx";
import MediaCard, { BigButton, CopyButton, FileMenu, MediaError, useBig, useTell } from "./MediaCard.jsx";
import { copyImage, copyText } from "../../utils/files/clipboard.js";
import { basenameOf } from "../../utils/files/media.js";

const MAX_HEIGHT = 440;
const MAX_PIXELS = 300_000_000; // açılınca piksel başına 4 bayt tutar

/** Resmin kendisi. Ölçüsü baştan bilindiği için yüklenirken yer ayrılır, tıklayınca büyür. `card`: adı ve düğmeleri üstünde duran kapanabilir kart; değilse düğmeler üzerine gelince çıkar. */
export function Picture({ src, name, path = "", width, height, caption = "", tile = false, card = false, full = false, menu, onError }) {
  const ref = useRef(null);
  const [zoom, setZoom] = useState(false);
  const [size, setSize] = useState(null);
  const [ready, setReady] = useState(false);
  const w = width || size?.w;
  const h = height || size?.h;
  const box = tile ? undefined : w && h ? { width: Math.round(Math.min(w, (MAX_HEIGHT * w) / h)), aspectRatio: `${w} / ${h}` } : { maxHeight: MAX_HEIGHT, minHeight: 48 };
  const acts = (
    <>
      {!/^https?:/i.test(src) && <CopyButton label="Resmi kopyala" copy={() => copyImage(src)} />}
      <PanelButton icon={Maximize2} label="Büyüt" iconClassName="!w-3.5 !h-3.5" onClick={() => setZoom(true)} />
      {menu}
    </>
  );
  const body = (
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
        {!card && <span className="media-over">{acts}</span>}
      </div>
  );
  const big = zoom && <Lightbox from={ref.current} onClose={() => setZoom(false)} />;
  if (card) {
    return (
      <div className="media-block" data-full={full || undefined} style={full || !w ? undefined : { width: `min(100%, ${Math.max(320, box.width || 0)}px)` }}>
        <MediaCard bare icon={Image} name={name} title={path || name} full={full} testId="image-card" meta={w && h ? <span className="media-wide">{w} × {h}</span> : ""} actions={acts}>{body}</MediaCard>
        {big}
      </div>
    );
  }
  return (
    <figure className="media-figure" data-tile={tile || undefined}>
      {body}
      {caption && <figcaption title={caption}>{caption}</figcaption>}
      {big}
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
  useEffect(() => setBad(false), [file.src]); // dosya yenilendiyse yeniden denenir
  const own = basenameOf(path);
  const name = alt || own;
  const retry = () => {
    setBad(false);
    file.retry();
  };
  if (file.error) return <BrokenImage name={name} error={file.error} retry={retry} tile={tile} />;
  const pixels = (file.info?.width || 0) * (file.info?.height || 0);
  if (pixels > MAX_PIXELS) return <BrokenImage name={name} error={`Resim burada açılamayacak kadar büyük (${file.info.width} × ${file.info.height}).`} tile={tile} />;
  if (bad) return <BrokenImage name={name} error={file.info?.size === 0 ? "Dosya boş." : "Resim bozuk ya da yarım yazılmış."} retry={retry} tile={tile} />;
  if (!file.info) return <div className="media-wait" data-tile={tile || undefined} aria-busy="true" />;
  return (
    <Picture
      src={file.src}
      name={name}
      path={file.info.path}
      width={file.info.width}
      height={file.info.height}
      caption={tile && alt && alt !== own ? alt : ""}
      tile={tile}
      card={!tile}
      full={full}
      onError={() => setBad(true)}
      menu={<FileMenu path={path} kind="image" file={file} name={own} full={full} />}
    />
  );
}

const winPath = (p) => p.replaceAll("/", "\\");

/** Birkaç resmin ortak işlemleri. */
function GroupMenu({ items, names }) {
  const tell = useTell();
  return (
    <PanelMenu
      label="Dosya işlemleri"
      icon={MoreHorizontal}
      items={[
        ...(onThisPc() ? items.slice(0, 6).map((it, i) => ({ id: `yer${i}`, label: `${names?.[i] || it.alt || basenameOf(it.path)}: klasörde göster`, icon: FolderOpen, onSelect: () => revealFile(it.real || it.path).catch((e) => tell(e.message)) })) : []),
        { id: "yollar", label: "Yolları kopyala", icon: Copy, onSelect: async () => (await copyText(items.map((it) => winPath(it.real || it.path)).join("\n"))) || tell("Yollar kopyalanamadı.") },
      ]}
    />
  );
}

/** Birkaç resim yan yana. Kutular eşit boydadır; tıklayınca resmin tamamı açılır. */
export function Gallery({ items }) {
  const [all, setAll] = useState(false);
  const shown = all || items.length <= 9 ? items : items.slice(0, 9);
  return (
    <div className="media-block">
      <MediaCard bare icon={Images} name="Galeri" meta={<span>{items.length} resim</span>} testId="gallery-card" actions={<GroupMenu items={items} />}>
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
      </MediaCard>
    </div>
  );
}

/** İki resmi üst üste koyar; çizgi sürüklenince ya da ok tuşlarıyla biri ötekinin yerini alır. */
export function CompareView({ items }) {
  const [at, setAt] = useState(50);
  const a = useFile(items[0].path, "image");
  const b = useFile(items[1].path, "image");
  const [bad, setBad] = useState("");
  const view = useBig();
  const names = [items[0].alt || "Önce", items[1].alt || "Sonra"];
  const error = a.error || b.error || bad;
  const which = a.error || bad === items[0].path ? items[0] : items[1];
  const ratio = a.info?.width ? a.info.width / a.info.height : 16 / 9;
  const width = a.info?.width && !view.big ? Math.round(Math.min(a.info.width, MAX_HEIGHT * ratio)) : 0;
  return (
    <div className="media-block" style={width ? { width: `min(100%, ${Math.max(320, width)}px)` } : undefined}>
      <MediaCard
        bare
        icon={Columns2}
        name="Karşılaştırma"
        view={view}
        testId="compare-card"
        meta={<span className="media-wide">{names.join(" / ")}</span>}
        actions={<>{!error && <BigButton view={view} />}<GroupMenu names={names} items={[{ ...items[0], real: a.info?.path }, { ...items[1], real: b.info?.path }]} /></>}
      >
        {error ? (
          <MediaError error={`${basenameOf(which.path)}: ${a.error || b.error || "resim bozuk."}`} retry={() => { setBad(""); a.retry(); b.retry(); }} style={{ height: 160 }} />
        ) : (
          <div className="media-compare" style={{ aspectRatio: ratio, width: view.big ? `min(100%, calc((100vh - 86px) * ${ratio}))` : width ? `min(100%, ${width}px)` : "100%" }} data-testid="image-compare">
            {b.src && <img src={b.src} alt={names[1]} draggable={false} onError={() => setBad(items[1].path)} />}
            {a.src && <img src={a.src} alt={names[0]} draggable={false} style={{ clipPath: `inset(0 ${100 - at}% 0 0)` }} onError={() => setBad(items[0].path)} />}
            <span className="media-compare-tag" style={{ left: 10 }}>{names[0]}</span>
            <span className="media-compare-tag" style={{ right: 10 }}>{names[1]}</span>
            <span className="media-compare-line" style={{ left: `${at}%` }} aria-hidden="true" />
            <input type="range" min="0" max="100" step="0.5" value={at} onChange={(e) => setAt(Number(e.target.value))} aria-label="Önce ve sonra arasındaki çizgi" />
          </div>
        )}
      </MediaCard>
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
  if (show) return <Picture card src={src} name={alt || basenameOf(src.split(/[?#]/)[0]) || host} onError={() => setBad(true)} />;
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
