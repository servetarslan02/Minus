import { useCallback, useEffect } from 'react';
import { ESTIMATED_CARD_HEIGHT_PX } from './ChatOutline.jsx';

// Önizleme kartının yeri ve tura atlama.
export function useOutlineCard({ navRef, dotRefs, scrollRef, setCardTop, setHoveredIdx, setActiveIdx, hoveredIdx }) {
  const updateCardPosition = useCallback((turnIndex) => {
    const navEl = navRef.current;
    const dotEl = dotRefs.current.get(turnIndex);
    if (!navEl || !dotEl) return;

    const navRect = navEl.getBoundingClientRect();
    const dotRect = dotEl.getBoundingClientRect();
    const dotCenterY = dotRect.top - navRect.top + dotRect.height / 2;

    const scroller = scrollRef?.current;
    const containerRect = scroller ? scroller.getBoundingClientRect() : null;
    const idealTop = dotCenterY - 46;

    if (containerRect) {
      const minTop = containerRect.top - navRect.top + 12;
      const maxTop = containerRect.bottom - navRect.top - ESTIMATED_CARD_HEIGHT_PX - 12;
      setCardTop(Math.max(minTop, Math.min(maxTop, idealTop)));
    } else {
      setCardTop(idealTop);
    }
  }, [scrollRef]);

  const handleDotEnter = (turnIndex) => {
    setHoveredIdx(turnIndex);
    updateCardPosition(turnIndex);
  };

  const jumpTo = (turn, turnIndex) => {
    const scroller = scrollRef?.current;
    if (!scroller || !turn) return;
    const msgEl = scroller.querySelector(`[data-chat-turn="${turn.msgIdx}"]`);
    if (!msgEl) return;
    msgEl.scrollIntoView({ behavior: "smooth", block: "start" });
    setActiveIdx(turnIndex);
  };

  useEffect(() => {
    if (hoveredIdx == null) return;
    const clear = () => setHoveredIdx(null);
    const onKey = (e) => {
      if (e.key === "Escape") clear();
    };
    const onPointerDown = (e) => {
      if (navRef.current && !navRef.current.contains(e.target)) clear();
    };
    window.addEventListener("blur", clear);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("blur", clear);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [hoveredIdx]);
  return { handleDotEnter, jumpTo };
}
