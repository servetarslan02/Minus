import React from 'react';
import { AnimatePresence } from 'framer-motion';
import { computeContextRingState } from "../../../utils/engine/contextMath.js";
import { ContextCard } from '../context/ContextCard.jsx';
import { useContextCard } from '../context/useContextCard.js';
export default function ContextRing({
  sessionId,
  streaming,
  slots,
  sessionCtx,
  maxCtx,
  cloudActive = false,
  messages = [],
  cachedTokens = 0,
  onCompact,
  compacting = false,
  canCompact = false,
}) {
  const {
    hovered, pinned, wrapRef, setHovered, setPinned, compactFeedback, setCompactFeedback, sessionIdRef,
  } = useContextCard({ sessionId });

  const state = computeContextRingState({
    streaming,
    slots,
    sessionCtx,
    maxCtx,
    cloudActive,
    messages,
    cachedTokens,
  });
  if (state.activeLimit <= 0) return null;

  const {
    isStrataExact = false,
    strataCached = 0,
    strataReading = 0,
    strataAnswer = 0,
    activeLimit,

    tokSystem,
    tokUser,
    tokAssistant,
    tokThink,
    tokTool,
    totalUsed,
    pct,
    remaining,
    isDanger,
    isWarn,
    compacted = false,
  } = state;
  const statusColor = isDanger ? "var(--danger-text)" : isWarn ? "var(--warning-text)" : "var(--text-secondary)";

  const categories = isStrataExact
    ? [
        { id: "cached", label: "Cache", tokens: strataCached, color: "var(--ctx-1)" },
        { id: "reading", label: "Yeni okunan", tokens: strataReading, color: "var(--ctx-2)" },
        { id: "answer", label: "Yanıt", tokens: strataAnswer, color: "var(--ctx-3)" },
      ]
    : [
        { id: "sys", label: compacted ? "Sistem ve özet" : "Sistem ve araçlar", tokens: tokSystem, color: "var(--ctx-4)" },
        { id: "user", label: "Mesajların", tokens: tokUser, color: "var(--ctx-2)" },
        { id: "asst", label: "Yanıtlar", tokens: tokAssistant, color: "var(--ctx-1)" },
        { id: "think", label: "Düşünme", tokens: tokThink, color: "var(--ctx-3)" },
        { id: "tool", label: "Araç çıktıları", tokens: tokTool, color: "var(--ctx-5)" },
      ];
  const activeCats = categories.filter((c) => c.tokens > 0);
  const showCard = hovered || pinned;

  return (
    <div
      ref={wrapRef}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className="@2xl:relative shrink-0 select-none"
    >
      <button type="button" onClick={() => setPinned((p) => !p)} aria-expanded={showCard} className="composer-pill" aria-label={`Context %${pct} dolu`}>
        <span className="ctx-bar hidden @lg:flex w-11" aria-hidden="true">
          <span style={{ width: `${Math.max(3, Math.min(100, pct))}%`, background: isDanger ? "var(--danger)" : isWarn ? "var(--warning)" : "var(--live)" }} />
        </span>
        <span className="tabular" style={{ color: statusColor }}>%{pct}</span>
      </button>

      <AnimatePresence>
        <ContextCard
          {...{
            showCard, isDanger, isWarn, statusColor, pct, totalUsed, activeLimit, activeCats, categories,
            remaining, compactFeedback, onCompact, streaming, compacting, canCompact, setPinned,
            sessionId, setCompactFeedback, sessionIdRef,
          }}
        />
      </AnimatePresence>
    </div>
  );
}

export const EFFORT_OPTIONS = [
  {
    id: "off",
    label: "Off",
    short: "Off",
    level: 0,
    fillPct: 0,
    color: "var(--text-muted)",
    glow: "none",
    barBg: "var(--border-strong)",
    isMax: false,
  },
  {
    id: "auto",
    label: "Auto",
    short: "Auto",
    level: 2,
    fillPct: 50,
    color: "var(--accent-text)",
    glow: "0 0 12px -2px rgba(59, 130, 246, 0.38)",
    barBg: "linear-gradient(90deg, #3b82f6, #60a5fa)",
    isMax: false,
  },
  {
    id: "low",
    label: "Low",
    short: "Low",
    level: 1,
    fillPct: 25,
    color: "var(--info-text)",
    glow: "0 0 12px -2px rgba(86, 180, 233, 0.36)",
    barBg: "linear-gradient(90deg, #56b4e9, #7cc4fa)",
    isMax: false,
  },
  {
    id: "medium",
    label: "Medium",
    short: "Medium",
    level: 2,
    fillPct: 50,
    color: "var(--success-text)",
    glow: "0 0 13px -2px rgba(52, 211, 153, 0.38)",
    barBg: "linear-gradient(90deg, #34d399, #56b4e9)",
    isMax: false,
  },
  {
    id: "high",
    label: "High",
    short: "High",
    level: 3,
    fillPct: 75,
    color: "var(--warning-text)",
    glow: "0 0 14px -2px rgba(240, 180, 76, 0.40)",
    barBg: "linear-gradient(90deg, #f0b44c, #ee8c58, #e86068)",
    isMax: false,
  },
  {
    id: "xhigh",
    label: "X-High",
    short: "X-High",
    level: 4,
    fillPct: 100,
    color: "var(--ctx-4)",
    glow: "0 0 18px -2px rgba(155, 138, 251, 0.48)",
    barBg: "linear-gradient(90deg, #9b8afb, #e879a9, #f0b44c, #56b4e9)",
    isMax: true,
  },
];
