import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { fmtCtx } from "../../api.js";
import { computeContextRingState } from "../../utils/contextMath.js";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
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
  const [hovered, setHovered] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [compactFeedback, setCompactFeedback] = useState(null);
  const wrapRef = useRef(null);
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  useEffect(() => {
    setCompactFeedback(null);
  }, [sessionId]);

  useEffect(() => {
    if (!pinned) return;
    const onDocClick = (e) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target)) setPinned(false);
    };
    const onKey = (e) => {
      if (e.key === "Escape") setPinned(false);
    };
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [pinned]);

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
        {showCard && (
          <motion.div
            key="ctx-popover"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 4 }}
            transition={SPRING_SNAPPY}
            className="ctx-pop"
          >
           <div className="glass-panel ctx-card">
            <div className="ctx-head">
              <h3>Context</h3>
              <strong style={isDanger || isWarn ? { color: statusColor } : undefined}>%{pct}</strong>
              <p>{fmtCtx(totalUsed)} / {fmtCtx(activeLimit)} token</p>
            </div>
            <div className="ctx-bar" aria-hidden="true">
              {activeCats.map((c) => <span key={c.id} style={{ width: `${Math.max(1.5, (c.tokens / activeLimit) * 100)}%`, background: c.color }} />)}
            </div>
            <dl className="ctx-rows">
              {[...categories, { id: "free", label: "Boş", tokens: remaining, color: "var(--border-strong)" }].map((c) => (
                <div key={c.id} data-empty={c.tokens <= 0 || undefined}>
                  <dt><i style={{ background: c.color }} aria-hidden="true" />{c.label}</dt>
                  <dd>{c.tokens > 0 ? fmtCtx(c.tokens) : "0"}</dd>
                  <dd>%{Math.max(0, (c.tokens / activeLimit) * 100).toLocaleString("tr-TR", { maximumFractionDigits: 1 })}</dd>
                </div>
              ))}
            </dl>

            {compactFeedback && (
              <div
                role="status"
                className={`rounded-[10px] px-3 py-2 text-[12.5px] leading-snug ${compactFeedback.tone === "ok" ? "bg-[var(--success-soft)] text-[var(--success-text)]" : compactFeedback.tone === "err" ? "bg-[var(--danger-soft)] text-[var(--danger-text)]" : "bg-[var(--bg-hover)] text-[var(--text-secondary)]"}`}
              >
                {compactFeedback.text}
              </div>
            )}

            {onCompact && (
              <button
                type="button"
                disabled={streaming || compacting || !canCompact}
                onClick={async () => {
                  setPinned(true);
                  const clickedSid = sessionId;
                  const beforeTok = totalUsed;
                  setCompactFeedback(null);
                  const res = await onCompact();
                  if (sessionIdRef.current !== clickedSid) return;
                  if (res?.ok && res.compacted) {
                    const afterTok = Number(res.new_context_len || 0);
                    setCompactFeedback({
                      tone: "ok",
                      text: `${res.removed_items} mesaj özetlendi, ${fmtCtx(beforeTok)} yerine ${fmtCtx(afterTok)} token.`,
                    });
                  } else if (res?.ok) {
                    setCompactFeedback({
                      tone: "info",
                      text: res.reason || "Sıkıştıracak kadar eski mesaj yok.",
                    });
                  } else if (res) {
                    setCompactFeedback({
                      tone: "err",
                      text: res.error || "Oturum sıkıştırılamadı.",
                    });
                  }
                }}
                data-primary={pct >= 75 || undefined}
                className="ctx-compact"
                title="Eski mesajlar modele özet olarak gider, sohbetten silinmez"
              >
                {compacting ? "Sıkıştırılıyor" : "Oturumu sıkıştır"}
              </button>
            )}
           </div>
          </motion.div>
        )}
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
