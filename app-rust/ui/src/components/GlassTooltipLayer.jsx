import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

const VIEWPORT_MARGIN = 10;
const OFFSET_Y = 9;
const INITIAL_DELAY_MS = 260;
const WARM_WINDOW_MS = 450;

function splitShortcut(raw) {
  const text = String(raw || "").trim();
  if (!text) return { label: "", shortcut: "" };
  const m = text.match(/^(.*?)\s*\((Esc|Enter|Tab|Space|(?:Ctrl|Alt|Shift|Cmd|Meta)\+[^()]{1,18}|[F]\d{1,2})\)$/i);
  if (!m) return { label: text, shortcut: "" };
  const label = m[1].trim();
  if (!label) return { label: text, shortcut: "" };
  return { label, shortcut: m[2].trim() };
}

function getEligibleTarget(node) {
  if (!(node instanceof Element)) return null;
  const el = node.closest("[data-tip], [title], [data-minus-tip]");
  if (!el) return null;
  const tag = el.tagName;
  if (tag === "IFRAME" || tag === "HTML" || tag === "BODY" || tag === "TITLE" || tag === "SVG" || tag === "OBJECT" || tag === "EMBED") {
    return null;
  }
  const tip =
    el.getAttribute("data-tip") ||
    el.getAttribute("data-minus-tip") ||
    el.getAttribute("title") ||
    "";
  if (!tip.trim()) return null;
  return el;
}

function stashNativeTitle(el) {
  if (!el || !(el instanceof Element)) return;
  if (el.hasAttribute("title")) {
    const val = el.getAttribute("title") || "";
    if (val.trim()) {
      el.setAttribute("data-minus-tip", val);
    }
    el.removeAttribute("title");
  }
}

function restoreNativeTitle(el) {
  if (!el || !(el instanceof Element)) return;
  if (el.hasAttribute("data-minus-tip")) {
    const val = el.getAttribute("data-minus-tip") || "";
    if (val && !el.hasAttribute("title")) {
      el.setAttribute("title", val);
    }
    el.removeAttribute("data-minus-tip");
  }
}

function computePosition(targetRect, tipRect) {
  const vw = window.innerWidth;
  const vh = window.innerHeight;

  const anchorX = targetRect.left + targetRect.width / 2;
  let placement = "top";
  let top = targetRect.top - tipRect.height - OFFSET_Y;

  if (top < VIEWPORT_MARGIN) {
    const belowTop = targetRect.bottom + OFFSET_Y;
    if (belowTop + tipRect.height <= vh - VIEWPORT_MARGIN || targetRect.top < vh - targetRect.bottom) {
      placement = "bottom";
      top = Math.min(belowTop, vh - tipRect.height - VIEWPORT_MARGIN);
    } else {
      top = VIEWPORT_MARGIN;
    }
  }

  let left = anchorX - tipRect.width / 2;
  left = Math.max(VIEWPORT_MARGIN, Math.min(left, vw - tipRect.width - VIEWPORT_MARGIN));

  const rawArrowX = anchorX - left;
  const arrowX = Math.max(12, Math.min(tipRect.width - 12, rawArrowX));

  return { left, top, placement, arrowX };
}

export default function GlassTooltipLayer() {
  const [tip, setTip] = useState(null);
  const [pos, setPos] = useState({ left: -9999, top: -9999, placement: "top", arrowX: 0, ready: false });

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

  if (!tip) return null;

  const { label, shortcut } = splitShortcut(tip.text);

  return createPortal(
    <div
      ref={tipRef}
      role="tooltip"
      data-placement={pos.placement}
      data-ready={pos.ready ? "true" : "false"}
      className="glass-tooltip"
      style={{
        left: `${Math.round(pos.left)}px`,
        top: `${Math.round(pos.top)}px`,
        ["--tip-arrow-x"]: `${Math.round(pos.arrowX)}px`,
      }}
    >
      <span className="glass-tooltip-text">{label}</span>
      {shortcut ? <kbd className="glass-tooltip-kbd">{shortcut}</kbd> : null}
    </div>,
    document.body
  );
}
