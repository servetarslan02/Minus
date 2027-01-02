import React, { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, FolderOpen, Minus, Plus, X } from "lucide-react";
import { Dialog } from "radix-ui";
import { PanelButton } from "../drawers/SidePanel.jsx";
import { onThisPc, revealFile } from "./files.js";
import { ActButton, CopyButton } from "./MediaCard.jsx";
import { copyImage } from "../../utils/files/clipboard.js";
import { keepInside, zoomAt } from "../../utils/files/media.js";

const START = { scale: 1, x: 0, y: 0 };

/** Resmi tam pencerede açar. Aynı sohbetteki öteki resimlere ok tuşlarıyla geçilir; tekerlek, + ve − yakınlaştırır. */
export default function Lightbox({ from, onClose }) {
  const [shots] = useState(() => {
    const all = [...document.querySelectorAll("[data-shot]")];
    return { list: all.map((el) => ({ src: el.dataset.shot, name: el.dataset.shotName || "", path: el.dataset.shotPath || "" })), at: Math.max(0, all.indexOf(from)) };
  });
  const [at, setAt] = useState(shots.at);
  const [view, setView] = useState(START);
  const [size, setSize] = useState(null);
  const stage = useRef(null);
  const drag = useRef(new Map());
  const shot = shots.list[at];
  const count = shots.list.length;

  const fit = () => {
    const box = stage.current?.getBoundingClientRect() || { width: 1, height: 1 };
    if (!size) return { box: { w: box.width, h: box.height }, size: { w: 0, h: 0 }, real: 1 };
    const k = Math.min(1, box.width / size.w, box.height / size.h);
    return { box: { w: box.width, h: box.height }, size: { w: size.w * k, h: size.h * k }, real: 1 / k };
  };
  const zoom = (factor, e) => {
    const r = stage.current.getBoundingClientRect();
    const px = e ? e.clientX - r.left - r.width / 2 : 0;
    const py = e ? e.clientY - r.top - r.height / 2 : 0;
    const f = fit();
    setView((v) => keepInside(zoomAt(v, factor, px, py, 1, Math.max(8, f.real * 4)), f.box, f.size));
  };
  const go = (step) => {
    setAt((i) => (i + step + count) % count);
    setView(START);
    setSize(null);
  };

  // React tekerleği pasif dinler; sayfanın kaymaması için doğrudan bağlanır.
  const onWheel = useEffectEvent((e) => {
    e.preventDefault();
    zoom(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0016)), e);
  });
  useLayoutEffect(() => {
    const el = stage.current;
    const on = (e) => onWheel(e);
    el?.addEventListener("wheel", on, { passive: false });
    return () => el?.removeEventListener("wheel", on);
  }, []);
  useEffect(() => {
    const next = shots.list[(at + 1) % count];
    if (count > 1 && next && !/^https?:/i.test(next.src)) new Image().src = next.src;
  }, [at, count, shots]);

  const onKey = (e) => {
    const act = { ArrowLeft: () => count > 1 && go(-1), ArrowRight: () => count > 1 && go(1), "+": () => zoom(1.5), "=": () => zoom(1.5), "-": () => zoom(1 / 1.5), 0: () => setView(START) }[e.key];
    if (!act) return;
    e.preventDefault();
    act();
  };
  const down = (e) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    drag.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
  };
  const move = (e) => {
    const p = drag.current.get(e.pointerId);
    if (!p) return;
    const others = [...drag.current.entries()].filter(([id]) => id !== e.pointerId).map(([, v]) => v);
    const next = { x: e.clientX, y: e.clientY };
    if (others.length) {
      const o = others[0];
      const before = Math.hypot(p.x - o.x, p.y - o.y) || 1;
      zoom(Math.hypot(next.x - o.x, next.y - o.y) / before, { clientX: (next.x + o.x) / 2, clientY: (next.y + o.y) / 2 });
    } else {
      const f = fit();
      setView((v) => keepInside({ ...v, x: v.x + next.x - p.x, y: v.y + next.y - p.y }, f.box, f.size));
    }
    drag.current.set(e.pointerId, next);
  };
  const up = (e) => drag.current.delete(e.pointerId);

  const f = size ? fit() : null;
  return (
    <Dialog.Root open onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Content className="lightbox" aria-describedby={undefined} onKeyDown={onKey} data-testid="lightbox">
          <header className="lightbox-head">
            <Dialog.Title className="media-name">{shot.name}</Dialog.Title>
            <span className="media-meta">
              {count > 1 && <span>{at + 1} / {count}</span>}
              {size && <span>{size.w} × {size.h}</span>}
              {f && <span>%{Math.round((view.scale / f.real) * 100)}</span>}
            </span>
            <span className="media-actions">
              <PanelButton icon={Minus} label="Uzaklaştır (−)" disabled={view.scale <= 1} onClick={() => zoom(1 / 1.5)} />
              <PanelButton icon={Plus} label="Yakınlaştır (+)" onClick={() => zoom(1.5)} />
              {!/^https?:/i.test(shot.src) && <CopyButton key={at} label="Resmi kopyala" copy={() => copyImage(shot.src)} />}
              {shot.path && onThisPc() && <ActButton icon={FolderOpen} small={false} label="Klasörde göster" done="Açıldı" fail="Klasör açılamadı" run={() => revealFile(shot.path)} />}
              <Dialog.Close asChild>
                <PanelButton icon={X} label="Kapat (Esc)" />
              </Dialog.Close>
            </span>
          </header>
          <div
            ref={stage}
            className="lightbox-stage"
            data-zoomed={view.scale > 1 || undefined}
            onPointerDown={down}
            onPointerMove={move}
            onPointerUp={up}
            onPointerCancel={up}
            onDoubleClick={(e) => (view.scale > 1 ? setView(START) : zoom(Math.max(2, fit().real), e))}
            onClick={(e) => e.target === e.currentTarget && view.scale === 1 && onClose()}
          >
            <img
              key={shot.src}
              src={shot.src}
              alt={shot.name}
              draggable={false}
              referrerPolicy="no-referrer"
              onLoad={(e) => setSize({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
              style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.scale})` }}
            />
          </div>
          {count > 1 && (
            <>
              <button type="button" className="lightbox-step" data-side="left" aria-label="Önceki resim" onClick={() => go(-1)}><ChevronLeft className="w-5 h-5" /></button>
              <button type="button" className="lightbox-step" data-side="right" aria-label="Sonraki resim" onClick={() => go(1)}><ChevronRight className="w-5 h-5" /></button>
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
