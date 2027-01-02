import { AnimatePresence, motion } from 'framer-motion';
import { Upload } from 'lucide-react';

// Sürüklenen dosya için bırakma alanı.
export function DropOverlay({ dragOver }) {
  return (
    <AnimatePresence>
      {dragOver && (
        <motion.div
          key="drop-overlay"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.14 }}
          className="absolute inset-3 z-50 rounded-2xl border-2 border-dashed border-[var(--accent)] bg-[var(--bg-canvas)]/90 backdrop-blur-sm flex flex-col items-center justify-center gap-2 pointer-events-none"
        >
          <div className="w-12 h-12 rounded-2xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
            <Upload className="w-5 h-5" />
          </div>
          <div className="text-[14px] font-semibold text-[var(--text-primary)]">
            Görsel veya belgeyi sohbete eklemek için bırakın
          </div>
          <div className="text-[12px] text-[var(--text-muted)]">
            PNG, JPG, WebP, PDF, DOCX, TXT, MD ve kod dosyaları desteklenir
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
