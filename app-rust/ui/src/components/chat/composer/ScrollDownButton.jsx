import { AnimatePresence, motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { ArrowDown } from 'lucide-react';

// En alta inme düğmesi.
export function ScrollDownButton({ showScrollDown, messages, scrollToBottom }) {
  return (
    <AnimatePresence>
      {showScrollDown && messages.length > 0 && (
        <motion.button
          key="scroll-to-bottom"
          type="button"
          onClick={() => scrollToBottom("smooth")}
          initial={{ opacity: 0, y: 8, scale: 0.9 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: 8, scale: 0.9 }}
          transition={SPRING_SNAPPY}
          whileHover={{ y: -1, scale: 1.04 }}
          whileTap={{ scale: 0.94 }}
          title="En alta in"
          aria-label="En alta in"
          data-testid="scroll-to-bottom-btn"
          className="to-bottom absolute -top-11 left-1/2 -translate-x-1/2 w-8 h-8 rounded-full bg-[var(--bg-elevated)] border border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-active)] shadow-[0_6px_18px_rgba(0,0,0,0.45)] flex items-center justify-center z-30 cursor-pointer transition-colors"
        >
          <ArrowDown className="w-4 h-4" />
        </motion.button>
      )}
    </AnimatePresence>
  );
}
