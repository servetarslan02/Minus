import { useRef, useEffect, useLayoutEffect } from 'react';
import { restoreNativeTitle, stashNativeTitle, WARM_WINDOW_MS, INITIAL_DELAY_MS, getEligibleTarget, computePosition } from './GlassTooltipLayer.jsx';

// İpucunun hangi öğede, ne zaman ve nerede görüneceği.
export function useTooltipTracking({ setTip, setPos, tip }) {
  const tipRef = useRef(null);
  const activeElRef = useRef(null);
  const showTimerRef = useRef(null);
  const lastHideAtRef = useRef(0);

  const clearShowTimer = () => {
    if (showTimerRef.current) {
      window.clearTimeout(showTimerRef.current);
      showTimerRef.current = null;
    }
  };

  const hideNow = () => {
    clearShowTimer();
    const prev = activeElRef.current;
    if (prev) {
      restoreNativeTitle(prev);
      activeElRef.current = null;
    }
    setTip((curr) => {
      if (curr) {
        lastHideAtRef.current = Date.now();
        return null;
      }
      return curr;
    });
    setPos((curr) => (curr.ready ? { ...curr, ready: false } : curr));
  };

  const scheduleShow = (el, immediate = false) => {
    const text = (
      el.getAttribute("data-tip") ||
      el.getAttribute("data-minus-tip") ||
      el.getAttribute("title") ||
      ""
    ).trim();
    if (!text) return;

    stashNativeTitle(el);

    if (activeElRef.current && activeElRef.current !== el) {
      restoreNativeTitle(activeElRef.current);
    }
    activeElRef.current = el;
    clearShowTimer();

    const isWarm = immediate || Date.now() - lastHideAtRef.current < WARM_WINDOW_MS;
    const delay = isWarm ? 0 : INITIAL_DELAY_MS;

    const show = () => {
      if (activeElRef.current !== el || !el.isConnected) {
        hideNow();
        return;
      }
      const rect = el.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0) {
        hideNow();
        return;
      }
      const latestText = (
        el.getAttribute("data-tip") ||
        el.getAttribute("data-minus-tip") ||
        ""
      ).trim();
      if (!latestText) {
        hideNow();
        return;
      }
      setTip({ text: latestText, rect, el });
    };

    if (delay === 0) {
      show();
    } else {
      showTimerRef.current = window.setTimeout(show, delay);
    }
  };

  useEffect(() => {
    const onPointerOver = (e) => {
      if (e.pointerType === "touch") return;
      const el = getEligibleTarget(e.target);
      if (!el) {
        hideNow();
        return;
      }
      if (el === activeElRef.current) return;
      scheduleShow(el, false);
    };

    const onPointerOut = (e) => {
      const active = activeElRef.current;
      if (!active) return;
      const related = e.relatedTarget;
      if (related instanceof Node && active.contains(related)) return;
      if (e.target === active || (e.target instanceof Node && active.contains(e.target))) {
        hideNow();
      }
    };

    const onFocusIn = (e) => {
      const el = getEligibleTarget(e.target);
      if (!el) return;
      if (el.matches?.(":focus-visible")) {
        scheduleShow(el, true);
      }
    };

    const onFocusOut = () => {
      hideNow();
    };

    const onPointerDown = () => hideNow();
    const onScroll = () => hideNow();
    const onResize = () => hideNow();
    const onBlur = () => hideNow();
    const onKeyDown = (e) => {
      if (e.key === "Escape") hideNow();
    };

    document.addEventListener("pointerover", onPointerOver, true);
    document.addEventListener("pointerout", onPointerOut, true);
    document.addEventListener("focusin", onFocusIn, true);
    document.addEventListener("focusout", onFocusOut, true);
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    window.addEventListener("blur", onBlur);
    document.addEventListener("keydown", onKeyDown, true);

    return () => {
      clearShowTimer();
      if (activeElRef.current) {
        restoreNativeTitle(activeElRef.current);
        activeElRef.current = null;
      }
      document.removeEventListener("pointerover", onPointerOver, true);
      document.removeEventListener("pointerout", onPointerOut, true);
      document.removeEventListener("focusin", onFocusIn, true);
      document.removeEventListener("focusout", onFocusOut, true);
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("blur", onBlur);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, []);

  useLayoutEffect(() => {
    if (!tip || !tipRef.current) return;
    if (!tip.el || !tip.el.isConnected) {
      hideNow();
      return;
    }
    const targetRect = tip.el.getBoundingClientRect();
    const tipRect = tipRef.current.getBoundingClientRect();
    const next = computePosition(targetRect, tipRect);
    setPos({ ...next, ready: true });
  }, [tip]);
  return { tipRef };
}
