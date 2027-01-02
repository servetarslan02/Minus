import { AnimatePresence, motion } from "framer-motion";
import { X } from "lucide-react";
import { SPRING_SNAPPY } from "../../common/MotionPrimitives.jsx";

// Mesaja eklenecek görsel ve belgeler.
export default function ComposerAttachments({ attachUrl, attachedDocs, setAttachUrl, setAttachedDocs }) {
  return (
    <AnimatePresence>
      {attachUrl && (
        <motion.div
          key="attach-preview"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={SPRING_SNAPPY}
          className="px-4 pt-3.5 overflow-hidden"
        >
          <div className="glass-btn inline-flex items-center gap-2.5 p-1.5 pr-2.5 rounded-xl">
            <img
              src={attachUrl}
              alt="ek"
              className="h-11 w-11 object-cover rounded-lg border border-[var(--border)]"
            />
            <div className="text-left">
              <div className="text-[11.5px] font-medium text-[var(--text-primary)]">
                Ekli görsel
              </div>
              <div className="text-[11px] text-[var(--text-muted)]">
                Mesajla birlikte gönderilecek
              </div>
            </div>
            <button
              type="button"
              onClick={() => setAttachUrl("")}
              className="ml-1 w-6 h-6 rounded-lg hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
              title="Görseli kaldır"
              aria-label="Görseli kaldır"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </motion.div>
      )}
      {attachedDocs.length > 0 && (
        <motion.div
          key="attach-docs"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={SPRING_SNAPPY}
          className="px-4 pt-3 flex flex-wrap gap-1.5 overflow-hidden"
        >
          {attachedDocs.map((doc) => {
            const docKey = doc.key || doc.path || doc.filename;
            const docLabel = doc.label || doc.filename;
            return (
            <div
              key={docKey}
              className="glass-btn-accent inline-flex items-center gap-2 px-2.5 py-1 rounded-xl text-xs"
            >
              <span className="font-mono font-medium text-[var(--accent-text)] truncate max-w-[220px]" title={docLabel}>
                📎 {docLabel}
              </span>
              <span className="text-[11px] text-[var(--text-muted)] font-mono">
                {Number(doc.chars || 0).toLocaleString("tr-TR")} karakter
              </span>
              <button
                type="button"
                onClick={() =>
                  setAttachedDocs((prev) =>
                    prev.filter((d) => (d.key || d.path || d.filename) !== docKey)
                  )
                }
                className="p-0.5 rounded hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                title="Dosyayı kaldır"
                aria-label={`${docLabel}: kaldır`}
              >
                <X className="w-3 h-3" />
              </button>
            </div>
            );
          })}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
