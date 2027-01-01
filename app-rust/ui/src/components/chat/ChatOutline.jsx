import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";
import { extractPlainText } from "../../utils/chatHelpers.js";

const MAX_VISIBLE_DOTS = 18;
const MIN_GUTTER_PX = 56;
const CARD_WIDTH_PX = 292;
const ESTIMATED_CARD_HEIGHT_PX = 148;

function cleanText(raw, maxLen = 220) {
  const cleaned = String(raw || "")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/^>\s?/gm, "")
    .replace(/^[-*+]\s+/gm, "")
    .replace(/^\d+\.\s+/gm, "")
    .replace(/\*\*|__|~~|\*/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (!cleaned) return "";
  return cleaned.length > maxLen ? `${cleaned.slice(0, maxLen - 1).trimEnd()}…` : cleaned;
}

/** Üzerine gelinen sorunun yanıtından kısa parça ve bitiş saati. */
function preview(messages, at) {
  const answer = messages.slice(at + 1).find((m, i, rest) => m.role === "assistant" && !rest.slice(0, i).some((x) => x.role === "user"));
  return { answer: answer ? cleanText(extractPlainText(answer), 240) : "", time: String(answer?.meta?.saat || "").slice(0, 5) };
}

function computeWindow(total, activeIndex, maxVisible) {
  if (total <= maxVisible) {
    return { start: 0, end: total, overflowTop: 0, overflowBottom: 0 };
  }
  const safeActive = Math.max(0, Math.min(total - 1, activeIndex));
  let start = safeActive - Math.floor(maxVisible / 2);
  if (start < 0) start = 0;
  let end = start + maxVisible;
  if (end > total) {
    end = total;
    start = end - maxVisible;
  }
  return {
    start,
    end,
    overflowTop: start,
    overflowBottom: total - end,
  };
}

/**
 * Sol kenar kullanıcı-tur nokta şeridi:
 * - Yalnızca kullanıcı turlarını ince noktalar halinde gösterir.
 * - Bir noktanın üzerine gelindiğinde o tura ait tek kartlık önizleme açılır
 *   (kalın kullanıcı mesajı, soluk asistan yanıt özeti, alt satırda X/Y ve HH:MM).
 * - Ekran daraldığında veya sohbet sütununun sol boşluğu yetersiz olduğunda
 *   tamamen gizlenir; alan açıldığında otomatik olarak tekrar görünür.
 */
export default function ChatOutline({ messages = [], scrollRef, hidden = false }) {
  const navRef = useRef(null);
  const dotRefs = useRef(new Map());
  const [activeIdx, setActiveIdx] = useState(0);
  const [hoveredIdx, setHoveredIdx] = useState(null);
  const [cardTop, setCardTop] = useState(0);
  const [fits, setFits] = useState(true);

  // Yanıt yazılırken soru sayısı değişmez; liste yalnız yeni soruda yeniden kurulur.
  const asked = messages.reduce((list, m, i) => (m?.role === "user" ? `${list}${i},` : list), "");
  const turns = useMemo(() => asked.split(",").filter(Boolean).map((i) => ({ key: `u-${i}`, msgIdx: Number(i) })), [asked]);

  // Sol boşluğu ölç — sohbet yazılarıyla üst üste gelme ihtimali varsa tamamen gizle
  useEffect(() => {
    const scroller = scrollRef?.current;
    if (!scroller) return;

    const measureGutter = () => {
      const contentEl = scroller.firstElementChild;
      if (!contentEl) {
        setFits(false);
        return;
      }
      const scrollerRect = scroller.getBoundingClientRect();
      const contentRect = contentEl.getBoundingClientRect();
      const gutter = contentRect.left - scrollerRect.left;
      const enough = scrollerRect.width >= 560 && gutter >= MIN_GUTTER_PX;
      setFits(enough);
      if (!enough) setHoveredIdx(null);
    };

    measureGutter();

    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measureGutter) : null;
    ro?.observe(scroller);
    const contentEl = scroller.firstElementChild;
    if (contentEl) {
      ro?.observe(contentEl);
      contentEl.addEventListener("transitionend", measureGutter);
    }
    window.addEventListener("resize", measureGutter);

    return () => {
      ro?.disconnect();
      if (contentEl) contentEl.removeEventListener("transitionend", measureGutter);
      window.removeEventListener("resize", measureGutter);
    };
  }, [scrollRef, turns.length, hidden]);

  // Aktif (görünür) kullanıcı turunu takip et
  useEffect(() => {
    const scroller = scrollRef?.current;
    if (!scroller || turns.length < 2) return;

    let raf = 0;
    const updateActive = () => {
      raf = 0;
      const scrollerRect = scroller.getBoundingClientRect();
      const anchorY = scrollerRect.top + 120;
      const nodes = scroller.querySelectorAll("[data-chat-turn]");
      let bestMsgIdx = -1;

      for (const el of nodes) {
        const rect = el.getBoundingClientRect();
        if (rect.top <= anchorY) {
          bestMsgIdx = Number(el.getAttribute("data-chat-turn"));
        } else {
          break;
        }
      }

      // En alta kaydırıldıysa son turu aktif yap
      if (scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 48) {
        setActiveIdx(turns.length - 1);
        return;
      }

      if (bestMsgIdx < 0 && nodes.length > 0) {
        bestMsgIdx = Number(nodes[0].getAttribute("data-chat-turn"));
      }

      if (bestMsgIdx >= 0) {
        let found = -1;
        for (let i = turns.length - 1; i >= 0; i -= 1) {
          if (turns[i].msgIdx <= bestMsgIdx) {
            found = i;
            break;
          }
        }
        setActiveIdx(found >= 0 ? found : 0);
      }
    };

    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(updateActive);
    };

    updateActive();
    scroller.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", onScroll);
      if (raf) cancelAnimationFrame(raf);
    };
  }, [turns, scrollRef]);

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

  if (hidden || !fits || turns.length < 2) return null;

  const { start, end, overflowTop, overflowBottom } = computeWindow(
    turns.length,
    hoveredIdx != null ? hoveredIdx : activeIdx,
    MAX_VISIBLE_DOTS
  );
  const visibleTurns = turns.slice(start, end);
  const textOf = (i) => cleanText(messages[i]?.content, 180) || "Mesaj";
  const hoveredTurn = turns[hoveredIdx] && preview(messages, turns[hoveredIdx].msgIdx);
  const topCaps = overflowTop > 1 ? 2 : overflowTop === 1 ? 1 : 0;
  const bottomCaps = overflowBottom > 1 ? 2 : overflowBottom === 1 ? 1 : 0;

  return (
    <nav
      ref={navRef}
      data-testid="chat-outline-dots"
      aria-label="Sohbetteki sorular"
      onMouseLeave={() => setHoveredIdx(null)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setHoveredIdx(null);
      }}
      className="flex items-center absolute left-3 top-1/2 -translate-y-1/2 z-20 select-none"
    >
      {/* Sol İnce Nokta Şeridi */}
      <div className="flex flex-col items-center gap-[5px] py-1.5 px-1">
        {topCaps > 0 && (
          <div className="flex flex-col items-center gap-[3px] mb-[2px]" aria-hidden="true">
            {Array.from({ length: topCaps }).map((_, idx) => (
              <span
                key={`cap-t-${idx}`}
                className="w-[3px] h-[10px] rounded-full bg-[var(--text-muted)]/45"
              />
            ))}
          </div>
        )}

        {visibleTurns.map((turn, offset) => {
          const turnIndex = start + offset;
          const isActive = turnIndex === activeIdx;
          const isHovered = turnIndex === hoveredIdx;
          return (
            <button
              key={turn.key}
              ref={(el) => {
                if (el) dotRefs.current.set(turnIndex, el);
                else dotRefs.current.delete(turnIndex);
              }}
              type="button"
              onMouseEnter={() => handleDotEnter(turnIndex)}
              onFocus={() => handleDotEnter(turnIndex)}
              onClick={() => jumpTo(turn, turnIndex)}
              aria-label={`${turnIndex + 1}/${turns.length}: ${textOf(turn.msgIdx)}`}
              className="w-4 h-[11px] flex items-center justify-center cursor-pointer"
            >
              <span
                className={`rounded-full transition-[width,height,background-color] duration-150 ${
                  isHovered
                    ? "w-[9px] h-[9px] bg-[var(--text-secondary)] shadow-[0_0_8px_rgba(255,255,255,0.16)]"
                    : isActive
                      ? "w-[6.5px] h-[6.5px] bg-[var(--text-primary)] shadow-[0_0_8px_var(--accent-glow)]"
                      : "w-[5px] h-[5px] bg-[var(--text-muted)]/45"
                }`}
              />
            </button>
          );
        })}

        {bottomCaps > 0 && (
          <div className="flex flex-col items-center gap-[3px] mt-[2px]" aria-hidden="true">
            {Array.from({ length: bottomCaps }).map((_, idx) => (
              <span
                key={`cap-b-${idx}`}
                className="w-[3px] h-[10px] rounded-full bg-[var(--text-muted)]/45"
              />
            ))}
          </div>
        )}
      </div>

      {/* Hover Önizleme Kartı (tek turluk yüzen kart) */}
      <AnimatePresence>
        {hoveredTurn && (
          <motion.button
            key="chat-outline-popover"
            type="button"
            data-testid="chat-outline-popover"
            onClick={() => {
              jumpTo(turns[hoveredIdx], hoveredIdx);
              setHoveredIdx(null);
            }}
            initial={{ opacity: 0, x: -6, scale: 0.97 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: -4, scale: 0.98 }}
            transition={SPRING_SNAPPY}
            style={{ top: cardTop, width: CARD_WIDTH_PX }}
            className="absolute left-[26px] text-left rounded-[14px] border border-[var(--border)] bg-[var(--bg-elevated)] px-4 py-3.5 shadow-[0_14px_38px_rgba(0,0,0,0.45)] cursor-pointer"
          >
            <div className="text-[13.5px] font-semibold leading-[1.35] text-[var(--text-primary)] line-clamp-2 break-words">
              {textOf(turns[hoveredIdx].msgIdx)}
            </div>
            {hoveredTurn.answer && (
              <div className="mt-1.5 text-[12.5px] font-normal leading-[1.45] text-[var(--text-secondary)] line-clamp-3 break-words">
                {hoveredTurn.answer}
              </div>
            )}
            <div className="mt-2.5 flex items-center justify-between text-[12px] tabular-nums text-[var(--text-muted)]">
              <span>
                {hoveredIdx + 1}/{turns.length}
              </span>
              {hoveredTurn.time && <span>{hoveredTurn.time}</span>}
            </div>
          </motion.button>
        )}
      </AnimatePresence>
    </nav>
  );
}
