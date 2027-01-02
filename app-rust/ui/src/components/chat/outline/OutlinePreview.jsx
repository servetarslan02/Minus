import { AnimatePresence, motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { CARD_WIDTH_PX } from './ChatOutline.jsx';

// Üzerine gelinen turun önizleme kartı.
export function OutlinePreview({ hoveredTurn, jumpTo, turns, hoveredIdx, setHoveredIdx, cardTop, textOf }) {
  return (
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
  );
}
