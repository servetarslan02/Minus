import React, { useEffect, useRef, useState } from "react";
import { GripVertical, RotateCcw } from "lucide-react";
import { clampFloatingPos } from "../../utils/floatingDockLayout.js";

function loadSavedPos(storageKey) {
  try {
    const raw = localStorage.getItem(`minus_float_pos_${storageKey}`);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (parsed && Number.isFinite(parsed.x) && Number.isFinite(parsed.y)) {
      return { x: parsed.x, y: parsed.y };
    }
  } catch {}
  return null;
}

/**
 * Sağ veya sol boş alanlara sürüklenip bırakılabilen, kenarlara mıknatıslanan,
 * konumu hatırlanan simetrik yüzen pencere kabuğu.
 */
export default function FloatingDockShell({
  storageKey,
  widthClass = "w-[232px]",
  zIndexClass = "z-30",
  headerLeft,
  headerRight,
  testId,
  dataSessionId,
  children,
}) {
  const boxRef = useRef(null);
  const dragRef = useRef(null);
  const [pos, setPos] = useState(() => loadSavedPos(storageKey));
  const [dragging, setDragging] = useState(false);

  const clampToParent = (x, y, snapEdge = false) => {
    const el = boxRef.current;
    const parent = el?.offsetParent;
    if (!el || !parent) return { x, y };
    return clampFloatingPos({
      x,
      y,
      parentW: parent.clientWidth || window.innerWidth,
      parentH: parent.clientHeight || window.innerHeight,
      elW: el.offsetWidth || 232,
      elH: el.offsetHeight || 120,
      snapEdge,
    });
  };

  // İlk açılışta ve pencere boyutu değiştiğinde kayıtlı konumu güvenli sınırda tut
  useEffect(() => {
    const syncClamp = () => {
      setPos((prev) => (prev ? clampToParent(prev.x, prev.y, false) : prev));
    };
    const raf = requestAnimationFrame(syncClamp);
    window.addEventListener("resize", syncClamp);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", syncClamp);
    };
  }, []);

  const resetPosition = () => {
    setPos(null);
    try {
      localStorage.removeItem(`minus_float_pos_${storageKey}`);
    } catch {}
  };

  const onDragStart = (e) => {
    if (e.button !== 0) return;
    if (e.target.closest("button")) return;
    const el = boxRef.current;
    const parent = el?.offsetParent;
    if (!el || !parent) return;
    const er = el.getBoundingClientRect();
    const pr = parent.getBoundingClientRect();
    const startLeft = er.left - pr.left;
    const startTop = er.top - pr.top;
    dragRef.current = {
      startClientX: e.clientX,
      startClientY: e.clientY,
      startLeft,
      startTop,
      moved: false,
    };
    setDragging(true);

    const onMove = (ev) => {
      const d = dragRef.current;
      if (!d) return;
      const dx = ev.clientX - d.startClientX;
      const dy = ev.clientY - d.startClientY;
      if (!d.moved && Math.abs(dx) < 3 && Math.abs(dy) < 3) return;
      d.moved = true;
      setPos(clampToParent(d.startLeft + dx, d.startTop + dy, false));
    };

    const onUp = (ev) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      const d = dragRef.current;
      dragRef.current = null;
      setDragging(false);
      if (d?.moved) {
        const finalPos = clampToParent(
          d.startLeft + (ev.clientX - d.startClientX),
          d.startTop + (ev.clientY - d.startClientY),
          true
        );
        setPos(finalPos);
        try {
          localStorage.setItem(`minus_float_pos_${storageKey}`, JSON.stringify(finalPos));
        } catch {}
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  return (
    <div
      ref={boxRef}
      data-testid={testId}
      data-session-id={dataSessionId || undefined}
      style={pos ? { left: `${pos.x}px`, top: `${pos.y}px`, right: "auto", bottom: "auto", transform: "none" } : undefined}
      className={`${pos ? "absolute" : "relative"} pointer-events-auto ${widthClass} max-w-[calc(100vw-24px)] ${zIndexClass} rounded-2xl border border-white/[0.11] bg-[var(--bg-surface)]/42 backdrop-blur-2xl backdrop-saturate-150 shadow-[inset_0_1px_0_rgba(255,255,255,0.14),0_16px_36px_-14px_rgba(0,0,0,0.52)] overflow-hidden transition-shadow ${
        dragging ? "shadow-2xl ring-1 ring-[var(--accent)]/45 select-none" : ""
      }`}
    >
      <div
        onPointerDown={onDragStart}
        onDoubleClick={resetPosition}
        title="Sürükleyerek boş alanlara taşı (çift tıkla sıfırla)"
        className={`h-8 flex items-center justify-between gap-1 px-2 border-b border-white/[0.07] bg-white/[0.03] ${
          dragging ? "cursor-grabbing" : "cursor-grab"
        }`}
      >
        <div className="flex items-center gap-1 min-w-0 flex-1">
          <GripVertical className="w-3 h-3 text-[var(--text-muted)]/45 shrink-0" />
          {headerLeft}
        </div>
        <div className="flex items-center gap-0.5 shrink-0">
          {pos && (
            <button
              type="button"
              onClick={resetPosition}
              className="w-5 h-5 rounded-md hover:bg-white/[0.08] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
              title="Varsayılan konuma sıfırla"
            >
              <RotateCcw className="w-2.5 h-2.5" />
            </button>
          )}
          {headerRight}
        </div>
      </div>
      {children}
    </div>
  );
}
