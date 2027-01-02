import React, { Fragment, createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, ChevronRight, Copy, Download, ExternalLink, FolderOpen, Maximize2, Minimize2, MoreHorizontal, PanelRight, RotateCw, TriangleAlert } from "lucide-react";
import { MenuHome, PanelButton, PanelMenu } from "../drawers/SidePanel.jsx";
import { ChatSession, ChatTurn, downloadFile, onThisPc, openInPanel, openOutside, revealFile, useFlash } from "./files.js";
import { copyText } from "../../utils/files/clipboard.js";
import { foldId, isClosed, setClosed } from "../../utils/chat/folds.js";
import { opensOutside } from "../../utils/files/media.js";

const FoldSwitch = createContext(null); // içinde bulunulan gösterimi kapatıp açan işlev
const Tell = createContext(null); // bir işlem başaramayınca nedenini kart başlığında gösterir

/** Başaramayan işlemi kartın başlığında söyler. Kartın dışında çağrılırsa bir şey yapmaz. */
export const useTell = () => useContext(Tell) || (() => {});

/** Başlığı kendine özgü kart için: `children(note)`, gösterilecek uyarıyı alır. */
export function Noted({ children }) {
  const [note, flash] = useFlash(4200);
  return <Tell.Provider value={flash}>{children(note)}</Tell.Provider>;
}

function scrollerOf(el) {
  for (let p = el?.parentElement; p; p = p.parentElement) {
    if (p.scrollHeight > p.clientHeight && /auto|scroll/.test(getComputedStyle(p).overflowY)) return p;
  }
  return null;
}

/**
 * Komut satırları gibi tek satıra kapanan gösterim. Kapanınca içerik sökülür: ses ve video durur, 3B model ekran kartından,
 * PDF bellekten çıkar. `what` gösterileni ayırt eder; sohbet yeniden açılınca kapalı olan kapalı gelir. Dosyaya dokunulmaz.
 */
export function Fold({ what, row, children }) {
  const chat = useContext(ChatSession);
  const turn = useContext(ChatTurn);
  const id = what && chat ? foldId(chat, turn, what) : "";
  const fresh = (no) => ({ id, no, open: !id || !isClosed(id), used: false });
  const [s, setS] = useState(() => fresh(0));
  // Yazılırken anahtar henüz yoktur, bitince gelir: aynı gösterimdir. Dolu anahtar değiştiyse (başka sohbet açıldı)
  // React eski öğeyi yeniden kullanmıştır; ne kapalı durumu ne de içindeki ayarlar yeni içeriğe geçmemeli.
  if (s.id !== id) setS(s.id ? fresh(s.no + 1) : s.used ? { ...s, id } : { ...fresh(s.no), id });
  const { open } = s;
  const box = useRef(null);
  const from = useRef(null);
  const flip = useCallback(() => {
    from.current = box.current.getBoundingClientRect().top;
    setS((v) => ({ ...v, open: !v.open, used: true }));
  }, []);
  useEffect(() => {
    if (s.used && s.id) setClosed(s.id, !s.open);
  }, [s]);
  useLayoutEffect(() => {
    if (from.current === null) return undefined;
    const top = from.current;
    from.current = null;
    const scroller = scrollerOf(box.current);
    // Basılan satır yerinde kalır; tarayıcının kendi kaydırma düzeltmesi bir kare sonra gelebilir.
    const hold = () => {
      const d = (box.current?.getBoundingClientRect().top ?? top) - top;
      if (scroller && Math.abs(d) > 1) scroller.scrollTop += d;
    };
    // Açılan içerik okunacaktır: en alttaki sohbet "sona yapış" durumundan çıkar, yoksa başlık yukarı kaçar.
    if (open) scroller?.dispatchEvent(new WheelEvent("wheel", { deltaY: -1 }));
    hold();
    box.current.querySelector("[data-fold]")?.focus({ preventScroll: true });
    const frame = requestAnimationFrame(hold);
    return () => cancelAnimationFrame(frame);
  }, [open]);
  return (
    <div ref={box} className="media-fold-box" data-closed={!open || undefined}>
      <FoldSwitch.Provider value={flip}><Fragment key={s.no}>{open ? children : row}</Fragment></FoldSwitch.Provider>
    </div>
  );
}

/** Kapalı gösterim: komut satırıyla aynı görünür. */
export function FoldRow({ icon: Icon, verb, name = "", meta = "" }) {
  const flip = useContext(FoldSwitch);
  return (
    <button type="button" data-fold data-testid="media-row" className="activity-row" aria-expanded={false} title={name || undefined} onClick={flip}>
      <Icon className="w-3.5 h-3.5 shrink-0 activity-icon" aria-hidden="true" />
      <span className="activity-verb">{verb}</span>
      {name && <span className="activity-target">{name}</span>}
      <span className="activity-meta">
        {meta && <span>{meta}</span>}
        <ChevronRight className="w-3.5 h-3.5 shrink-0 activity-chevron" aria-hidden="true" />
      </span>
    </button>
  );
}

/** Kartın adı. Kapanabilen gösterimde ada basınca kart tek satıra iner. */
export function CardName({ icon: Icon, name, title = name, meta, fixed = false }) {
  const flip = useContext(FoldSwitch);
  const parts = (
    <>
      {Icon && <Icon className="media-icon w-4 h-4" aria-hidden="true" />}
      <span className="media-name" title={title}>{name}</span>
      {meta && <span className="media-meta">{meta}</span>}
    </>
  );
  if (!flip || fixed) return <span className="media-title">{parts}</span>;
  return (
    <button type="button" data-fold className="media-title" aria-expanded onClick={flip}>
      {parts}
      <ChevronRight className="w-3.5 h-3.5 shrink-0 activity-chevron rotate-90" aria-hidden="true" />
    </button>
  );
}

/**
 * Kartı pencereyi kaplayacak kadar büyütür. İçerik yeniden kurulmaz: aynı öğe tarayıcının en üst katmanına çıkar,
 * sohbetteki yeri boş durur ki kaydırma kaymasın.
 */
export function useBig() {
  const ref = useRef(null);
  const [big, setBig] = useState(false);
  const flip = useCallback(() => {
    const card = ref.current;
    const next = !card.classList.contains("media-expanded");
    card.parentElement.style.minHeight = next ? `${card.parentElement.offsetHeight}px` : "";
    setBig(next);
  }, []);
  useLayoutEffect(() => {
    if (!big) return undefined;
    const card = ref.current;
    card.setAttribute("popover", "manual");
    card.showPopover?.();
    const onKey = (e) => {
      if (e.key !== "Escape" || document.querySelector(".panel-menu") || (e.target.tagName === "INPUT" && e.target.value && e.target.type !== "range")) return;
      e.preventDefault();
      e.stopPropagation();
      flip();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      card.hidePopover?.();
      card.removeAttribute("popover");
    };
  }, [big, flip]);
  return { ref, big, flip };
}

export const BigButton = ({ view }) => <PanelButton icon={view.big ? Minimize2 : Maximize2} label={view.big ? "Küçült (Esc)" : "Büyüt"} onClick={view.flip} />;

/** Sohbette gösterilen her içeriğin ortak çerçevesi: ad, kısa bilgi, sağda işlemler, altında içerik. `bare` çerçevesiz kart. */
export default function MediaCard({ icon, name, title, meta, actions, children, view, full = false, bare = false, testId, className = "", ...rest }) {
  const [note, flash] = useFlash(4200);
  const own = useRef(null);
  const ref = view?.ref || own;
  return (
    <Tell.Provider value={flash}>
      <MenuHome.Provider value={view?.big ? ref : null}>
        <section ref={ref} className={`media-card ${view?.big ? "media-expanded" : ""} ${className}`} data-full={full || undefined} data-bare={(bare && !view?.big) || undefined} data-testid={testId} aria-label={name} {...rest}>
          <header className="media-head">
            <CardName icon={icon} name={name} title={title} meta={note ? null : meta} fixed={full || view?.big || !children} />
            {note && <span className="media-warn" role="alert">{note}</span>}
            <span className="media-actions">{actions}</span>
          </header>
          {children}
        </section>
      </MenuHome.Provider>
    </Tell.Provider>
  );
}

/** Kartın içini kaplayan durum: yükleniyor, boş ya da hata. Yüksekliği içerikle aynı tutulur ki sohbet zıplamasın. */
export function MediaState({ busy = false, title, detail, action, style }) {
  return (
    <div className="media-state" data-busy={busy || undefined} style={style} role={busy ? "status" : undefined}>
      {busy && <span className="mark" data-state="on" data-busy aria-hidden="true" />}
      <p>{title}</p>
      {detail && <p className="media-state-detail">{detail}</p>}
      {action}
    </div>
  );
}

/** `file` verilirse ve dosya yerindeyse kendi programında açma önerilir: burada açılamayan dosya orada açılabilir. */
export function MediaError({ error, retry, style, file }) {
  const tell = useTell();
  const path = file?.info?.size > 0 && onThisPc() && opensOutside(file.info.path) ? file.info.path : "";
  return (
    <MediaState
      style={style}
      title={error}
      action={
        <span className="flex gap-2">
          {retry && <button type="button" className="ui-btn glass-btn" data-size="xs" onClick={retry}><RotateCw className="w-3.5 h-3.5" aria-hidden="true" />Yeniden dene</button>}
          {path && <button type="button" className="ui-btn glass-btn" data-size="xs" onClick={() => openOutside(path).catch((e) => tell(e.message))}><ExternalLink className="w-3.5 h-3.5" aria-hidden="true" />Kendi programında aç</button>}
        </span>
      }
    />
  );
}

/** Sonucunu gösteren düğme: başarınca onay işareti, başaramayınca uyarı işareti ve kart başlığında neden. */
export function ActButton({ icon, label, done = "Tamam", fail = "Yapılamadı", run, small = true, ...rest }) {
  const tell = useTell();
  const [state, flash] = useFlash();
  const act = async () => {
    try {
      if ((await run()) === false) throw new Error("");
      flash("ok");
    } catch (e) {
      flash("no");
      tell([fail, e?.message].filter(Boolean).join(": ").slice(0, 160));
    }
  };
  const size = small ? "!w-3.5 !h-3.5" : "";
  return (
    <PanelButton
      icon={state === "ok" ? Check : state === "no" ? TriangleAlert : icon}
      label={state === "ok" ? done : state === "no" ? fail : label}
      iconClassName={`${size} ${state === "ok" ? "text-[var(--live-text)]" : state === "no" ? "text-[var(--danger-text)]" : ""}`}
      onClick={act}
      {...rest}
    />
  );
}

export const CopyButton = ({ text, label = "Kopyala", copy }) => <ActButton icon={Copy} label={label} done="Kopyalandı" fail="Kopyalanamadı" run={copy || (() => copyText(text))} />;

export const OutsideButton = ({ path }) => onThisPc() && opensOutside(path) && <ActButton icon={ExternalLink} label="Kendi programında aç" done="Açıldı" fail="Açılamadı" run={() => openOutside(path)} />;

/** Yerel dosyayla yapılabilecekler. `extra` görüntüleyicinin kendi satırlarıdır. */
export function FileMenu({ path, kind, file, name, full = false, outside = true, extra = [] }) {
  const sid = useContext(ChatSession);
  const tell = useTell();
  const real = file?.info?.path || path;
  const here = onThisPc();
  const go = (run) => () => Promise.resolve().then(run).catch((e) => tell(e.message));
  const items = [
    ...extra,
    outside && here && opensOutside(real) && { id: "outside", label: "Kendi programında aç", icon: ExternalLink, onSelect: go(() => openOutside(real)) },
    !full && { id: "panel", label: "Yan panelde aç", icon: PanelRight, onSelect: go(() => openInPanel(real)) },
    here && { id: "reveal", label: "Klasörde göster", icon: FolderOpen, onSelect: go(() => revealFile(real)) },
    !["unknown", "json", "text"].includes(kind) && { id: "save", label: "İndir", icon: Download, onSelect: go(() => downloadFile(real, kind, sid, name)) },
    { id: "path", label: "Yolu kopyala", icon: Copy, onSelect: go(async () => { if (!(await copyText(real.replaceAll("/", "\\")))) throw new Error("Yol kopyalanamadı."); }) },
  ].filter((x) => x !== false);
  return <PanelMenu label="Dosya işlemleri" icon={MoreHorizontal} items={items} />;
}
