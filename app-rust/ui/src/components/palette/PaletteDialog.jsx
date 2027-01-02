import { motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../common/MotionPrimitives.jsx';
import { PaletteList } from './PaletteList.jsx';
import { PaletteSearch } from './PaletteSearch.jsx';

// Komut paletinin penceresi.
export function PaletteDialog({ onClose, inputRef, query, setQuery, actions, navByKeyRef, setSelIdx, execute, selIdx, listRef }) {
  return (
    <motion.div
      key="cmdp-backdrop"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.14 }}
      onClick={onClose}
      className="fixed inset-0 z-[95] bg-black/55 backdrop-blur-[2px] flex items-start justify-center pt-[12vh] px-4"
    >
      <motion.div
        key="cmdp-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="Komut Paleti"
        initial={{ opacity: 0, scale: 0.96, y: -10 }}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.97, y: -6 }}
        transition={SPRING_SNAPPY}
        onClick={(e) => e.stopPropagation()}
        className="glass-modal w-full max-w-[600px] rounded-2xl overflow-hidden"
      >
        <PaletteSearch
          {...{ inputRef, query, setQuery, onClose, actions, navByKeyRef, setSelIdx, execute, selIdx }}
        />

        <PaletteList listRef={listRef} actions={actions} selIdx={selIdx} setSelIdx={setSelIdx} execute={execute} />

        <div className="px-4 py-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/50 backdrop-blur-md flex items-center justify-between text-[11px] font-mono text-[var(--text-muted)]">
          <span>↑↓ gezin · Enter çalıştır · Esc kapat</span>
          <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
            Ctrl+P
          </span>
        </div>
      </motion.div>
    </motion.div>
  );
}
