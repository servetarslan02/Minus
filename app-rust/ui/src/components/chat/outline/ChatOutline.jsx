import React, { useMemo, useRef, useState } from 'react';
import { extractPlainText } from "../../../utils/chat/chatHelpers.js";
import { OutlinePreview } from './OutlinePreview.jsx';
import { OutlineDots } from './OutlineDots.jsx';
import { useOutlineCard } from './useOutlineCard.js';
import { useOutlineScroll } from './useOutlineScroll.js';

const MAX_VISIBLE_DOTS = 18;
export const MIN_GUTTER_PX = 56;
export const CARD_WIDTH_PX = 292;
export const ESTIMATED_CARD_HEIGHT_PX = 148;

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
  useOutlineScroll({ scrollRef, setFits, setHoveredIdx, turns, hidden, setActiveIdx });

  const { handleDotEnter, jumpTo } = useOutlineCard({ navRef, dotRefs, scrollRef, setCardTop, setHoveredIdx, setActiveIdx, hoveredIdx });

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
      <OutlineDots
        {...{
          topCaps, visibleTurns, start, activeIdx, hoveredIdx, dotRefs, handleDotEnter, jumpTo, turns,
          textOf, bottomCaps,
        }}
      />

      {/* Hover Önizleme Kartı (tek turluk yüzen kart) */}
      <OutlinePreview
        hoveredTurn={hoveredTurn}
        jumpTo={jumpTo}
        turns={turns}
        hoveredIdx={hoveredIdx}
        setHoveredIdx={setHoveredIdx}
        cardTop={cardTop}
        textOf={textOf}
      />
    </nav>
  );
}
