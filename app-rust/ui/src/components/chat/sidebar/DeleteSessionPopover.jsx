import React from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "framer-motion";
import { Check } from "lucide-react";

// Sohbet silme onayı; kenar çubuğunun dışına, belgenin üstüne çizilir.
export default function DeleteSessionPopover({ delPop, setDelPop, popoverRef, cancelRef, closeDelPop, deleteSession }) {
  return (
    typeof document !== "undefined" &&
        createPortal(
          <AnimatePresence>
            {delPop && (
              <motion.div
                ref={popoverRef}
                role="dialog"
                aria-label="Sohbeti silme onayı"
                initial={{ opacity: 0, scale: 0.94, x: -6 }}
                animate={{ opacity: 1, scale: 1, x: 0 }}
                exit={{ opacity: 0, scale: 0.94, x: -4 }}
                transition={{ duration: 0.14, ease: [0.22, 1, 0.36, 1] }}
                style={{
                  position: "fixed",
                  left: delPop.left,
                  top: delPop.top,
                  width: 240,
                  zIndex: 1200,
                }}
                onClick={(e) => e.stopPropagation()}
                className="rounded-2xl border border-[var(--border)] bg-[var(--bg-elevated)] shadow-[var(--shadow-popover)] p-3.5 text-[12px]"
              >
                <div className="text-[12px] font-semibold text-[var(--text-primary)] truncate">
                  {delPop.title}
                </div>
                <div className="text-[11px] text-[var(--text-muted)] mt-0.5">
                  Bu görüşme silinsin mi?
                </div>

                {(() => {
                  const kb =
                    delPop.totalBytes > 0
                      ? Math.max(1, Math.round(delPop.totalBytes / 1024))
                      : 0;
                  const sub = delPop.checking
                    ? "Klasöre bakılıyor"
                    : delPop.fileCount > 0
                      ? `${delPop.fileCount} dosya, ${kb} KB`
                      : delPop.exists
                        ? "Klasör boş (0 dosya)"
                        : "Klasörde dosya yok";
                  return (
                    <button
                      type="button"
                      role="checkbox"
                      aria-checked={Boolean(delPop.deleteFiles)}
                      data-testid="delete-files-checkbox"
                      onClick={(e) => {
                        e.stopPropagation();
                        setDelPop((prev) =>
                          prev ? { ...prev, deleteFiles: !prev.deleteFiles } : prev
                        );
                      }}
                      className={`mt-2.5 w-full flex items-start gap-2 px-2 py-1.5 rounded-xl border text-left transition cursor-pointer select-none active:scale-[0.98] ${
                        delPop.deleteFiles
                          ? "border-[var(--danger-border)] bg-[var(--danger-soft)]/55"
                          : "border-[var(--border-subtle)] bg-[var(--bg-canvas)]/55 hover:bg-[var(--bg-hover)]"
                      }`}
                    >
                      <span
                        className={`mt-0.5 w-4 h-4 rounded-[5px] border flex items-center justify-center shrink-0 transition ${
                          delPop.deleteFiles
                            ? "bg-[var(--danger)] border-[var(--danger)] text-white"
                            : "border-[var(--border)] bg-[var(--bg-surface)]/80"
                        }`}
                      >
                        {delPop.deleteFiles && <Check className="w-3 h-3 stroke-[3]" />}
                      </span>
                      <span className="min-w-0">
                        <span className="block text-[11px] font-medium text-[var(--text-primary)] leading-tight">
                          Dosyaları da sil
                        </span>
                        <span className="block text-[11px] text-[var(--text-muted)] leading-tight mt-0.5 truncate">
                          {sub}
                        </span>
                      </span>
                    </button>
                  );
                })()}

                <div className="mt-2.5 grid grid-cols-2 gap-1.5">
                  <button
                    ref={cancelRef}
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      closeDelPop();
                    }}
                    className="h-7 rounded-xl text-[11.5px] font-medium bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition cursor-pointer"
                  >
                    İptal
                  </button>
                  <button
                    type="button"
                    data-testid="delete-confirm-btn"
                    onClick={(e) => {
                      e.stopPropagation();
                      const targetId = delPop.id;
                      const withFiles = Boolean(delPop.deleteFiles);
                      closeDelPop();
                      deleteSession(targetId, withFiles);
                    }}
                    className="h-7 rounded-xl text-[11.5px] font-semibold bg-[var(--danger)] text-white hover:brightness-110 transition cursor-pointer"
                  >
                    {delPop.deleteFiles ? "Hepsini Sil" : "Sil"}
                  </button>
                </div>
              </motion.div>
            )}
          </AnimatePresence>,
          document.body
        )
  );
}
