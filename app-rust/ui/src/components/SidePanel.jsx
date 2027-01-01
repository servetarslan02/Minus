import React, { useCallback, useEffect, useRef, useState } from "react";
import { Check, Maximize2, Minimize2, MoreHorizontal, X } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import { clampReviewPanelWidth } from "../utils/floatingDockLayout.js";

/** Panel ve araç çubuğundaki bütün simge düğmeleri. */
export const PanelButton = React.forwardRef(function PanelButton({ icon: Icon, label, active = false, danger = false, className = "", iconClassName = "", ...rest }, ref) {
  return (
    <button ref={ref} type="button" aria-label={label} title={label} data-active={active || undefined} data-danger={danger || undefined} className={`panel-btn ${className}`} {...rest}>
      <Icon className={`w-4 h-4 ${iconClassName}`} aria-hidden="true" />
    </button>
  );
});

/** Menünün çizileceği öğe. Ekranı kaplayan bir kart en üst katmandadır; menüsü de onun içinde açılmalıdır. */
export const MenuHome = React.createContext(null);

/** Düğmeye bağlı menü. `items`: `{ id, label, icon?, hint?, checked?, danger?, disabled?, onSelect }`; `null` ayraçtır. */
export function PanelMenu({ label = "Seçenekler", icon = MoreHorizontal, active = false, side = "bottom", align = "end", testId, items }) {
  const home = React.useContext(MenuHome);
  return (
    <DropdownMenu.Root modal={false}>
      <DropdownMenu.Trigger asChild>
        <PanelButton icon={icon} label={label} active={active} data-testid={testId} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal container={home?.current || undefined}>
        <DropdownMenu.Content side={side} align={align} sideOffset={4} collisionPadding={8} className="panel-menu">
          {items.map((it, i) => {
            if (!it) return <DropdownMenu.Separator key={`ayraç${i}`} className="panel-menu-line" />;
            const Item = it.checked === undefined ? DropdownMenu.Item : DropdownMenu.CheckboxItem;
            return (
              <Item key={it.id} className="panel-menu-item" disabled={it.disabled} data-danger={it.danger || undefined} checked={it.checked} onSelect={it.onSelect}>
                {it.icon && <it.icon className="w-3.5 h-3.5 shrink-0 opacity-75" aria-hidden="true" />}
                <span className="flex-1">{it.label}</span>
                {it.hint !== undefined && <span className="text-[12px] tabular-nums text-[var(--text-muted)]">{it.hint}</span>}
                {it.checked && <Check className="w-3.5 h-3.5 text-[var(--accent-text)]" aria-hidden="true" />}
              </Item>
            );
          })}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

const savedWidth = (key) => {
  try {
    return Number(localStorage.getItem(key)) || 540;
  } catch {
    return 540;
  }
};

/**
 * Sağda açılan panelin ortak çerçevesi: başlık, sürüklenen kenar, genişletme, kapatma. `width` pencereye sığan
 * genişliktir; istenen genişlik `onWidthWanted` ile bildirilir ve `storageKey` altında saklanır.
 */
export default function SidePanel({ title, meta, width, onWidthWanted, storageKey, onClose, closeLabel = "Paneli kapat", actions, toolbar, testId, children }) {
  const [wanted, setWanted] = useState(() => clampReviewPanelWidth(savedWidth(storageKey), window.innerWidth));
  const [wide, setWide] = useState(false);
  const [dragging, setDragging] = useState(false);
  const stop = useRef(null);
  useEffect(() => {
    onWidthWanted(wide ? Math.round(window.innerWidth * 0.72) : wanted);
  }, [wanted, wide, onWidthWanted]);
  useEffect(() => () => stop.current?.(), []);

  const save = useCallback((w) => {
    try {
      localStorage.setItem(storageKey, String(w));
    } catch {}
  }, [storageKey]);

  const startDrag = (e) => {
    if (e.button !== 0 || wide) return;
    e.preventDefault();
    const from = { x: e.clientX, width };
    let last = width;
    const move = (ev) => {
      if (ev.buttons === 0) return stop.current?.();
      last = clampReviewPanelWidth(from.width + from.x - ev.clientX, window.innerWidth);
      setWanted(last);
      return undefined;
    };
    stop.current = () => {
      window.removeEventListener("pointermove", move);
      for (const type of ["pointerup", "pointercancel", "blur"]) window.removeEventListener(type, stop.current);
      stop.current = null;
      save(last);
      setDragging(false);
    };
    window.addEventListener("pointermove", move);
    for (const type of ["pointerup", "pointercancel", "blur"]) window.addEventListener(type, stop.current);
    setDragging(true);
  };
  const nudge = (e) => {
    const step = e.key === "ArrowLeft" ? 32 : e.key === "ArrowRight" ? -32 : 0;
    if (!step || wide) return;
    e.preventDefault();
    const next = clampReviewPanelWidth(width + step, window.innerWidth);
    setWanted(next);
    save(next);
  };

  return (
    <section data-testid={testId} aria-label={title} style={{ width: `${width}px` }} className="side-panel">
      {!wide && (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Panel genişliği"
          tabIndex={0}
          onPointerDown={startDrag}
          onKeyDown={nudge}
          data-dragging={dragging || undefined}
          className="side-panel-grip"
        />
      )}
      <header className="side-panel-head">
        <h2>{title}</h2>
        {meta && <div className="side-panel-meta">{meta}</div>}
        <div className="ml-auto flex items-center gap-0.5 shrink-0">
          {actions}
          <PanelButton icon={wide ? Minimize2 : Maximize2} label={wide ? "Paneli daralt" : "Paneli genişlet"} iconClassName="!w-3.5 !h-3.5" onClick={() => setWide((v) => !v)} />
          <PanelButton icon={X} label={closeLabel} data-testid={testId && `${testId}-close`} onClick={onClose} />
        </div>
      </header>
      <div className="side-panel-card">
        {toolbar && <div className="side-panel-tools">{toolbar}</div>}
        {children}
      </div>
    </section>
  );
}
