import React, { useState } from 'react';
import { createPortal } from "react-dom";
import { useTooltipTracking } from './useTooltipTracking.js';

const VIEWPORT_MARGIN = 10;
const OFFSET_Y = 9;
export const INITIAL_DELAY_MS = 260;
export const WARM_WINDOW_MS = 450;

function splitShortcut(raw) {
  const text = String(raw || "").trim();
  if (!text) return { label: "", shortcut: "" };
  const m = text.match(/^(.*?)\s*\((Esc|Enter|Tab|Space|(?:Ctrl|Alt|Shift|Cmd|Meta)\+[^()]{1,18}|[F]\d{1,2})\)$/i);
  if (!m) return { label: text, shortcut: "" };
  const label = m[1].trim();
  if (!label) return { label: text, shortcut: "" };
  return { label, shortcut: m[2].trim() };
}

export function getEligibleTarget(node) {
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

export function stashNativeTitle(el) {
  if (!el || !(el instanceof Element)) return;
  if (el.hasAttribute("title")) {
    const val = el.getAttribute("title") || "";
    if (val.trim()) {
      el.setAttribute("data-minus-tip", val);
    }
    el.removeAttribute("title");
  }
}

export function restoreNativeTitle(el) {
  if (!el || !(el instanceof Element)) return;
  if (el.hasAttribute("data-minus-tip")) {
    const val = el.getAttribute("data-minus-tip") || "";
    if (val && !el.hasAttribute("title")) {
      el.setAttribute("title", val);
    }
    el.removeAttribute("data-minus-tip");
  }
}

export function computePosition(targetRect, tipRect) {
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

  const { tipRef } = useTooltipTracking({ setTip, setPos, tip });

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
