import { AnimatePresence, motion } from 'framer-motion';
import { EASE_OUT_EXPO } from '../../common/MotionPrimitives.jsx';
import { AlertTriangle } from 'lucide-react';

// Seçili model diskte yoksa görünen uyarı.
export function MissingModelBanner({ activeMissing, activeModel, openStudio }) {
  return (
    <AnimatePresence initial={false}>
      {activeMissing && (
        <motion.div
          key="active-missing-banner"
          initial={{ height: 0, opacity: 0, y: -6 }}
          animate={{ height: "auto", opacity: 1, y: 0 }}
          exit={{ height: 0, opacity: 0, y: -6 }}
          transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
          className="overflow-hidden px-4 pt-3 shrink-0"
        >
          <div
            style={{
              background: "var(--warning-soft)",
              borderColor: "var(--warning-border)",
              color: "var(--warning-text)",
            }}
            className="max-w-[740px] mx-auto px-3.5 py-2.5 rounded-xl border text-xs flex items-center justify-between gap-3"
          >
            <div className="flex items-center gap-2 min-w-0">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span className="truncate">
                <strong>{activeModel}</strong> modelinin dosyası diskte bulunamadı.
              </span>
            </div>
            <button
              type="button"
              onClick={() => openStudio("models")}
              className="px-3 py-1 rounded-full text-[11px] font-semibold border border-[var(--warning-border)] bg-[var(--bg-elevated)]/75 hover:bg-[var(--bg-elevated)] text-[var(--warning-text)] shadow-xs transition-all shrink-0 cursor-pointer"
            >
              Model seç
            </button>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
