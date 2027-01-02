import { motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { CornerDownRight, Pencil, X } from 'lucide-react';

// Sırada bekleyen mesajlar.
export function QueueStrip({ queuedItems, compacting, modelLoading, steerMessage, cancelQueuedPrompt, setInput, inputRef }) {
  return (
    <motion.div
      key="queue-strip"
      initial={{ opacity: 0, y: 4 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: 4 }}
      transition={SPRING_SNAPPY}
      className="mb-2 w-full rounded-2xl glass-panel px-2.5 py-2 flex flex-col gap-1.5"
    >
      <div className="flex items-center justify-between gap-2 px-1">
        <span className="text-[11px] font-mono uppercase tracking-wider text-[var(--text-muted)]">
          Mesaj Kuyruğu ({queuedItems.length})
        </span>
        <span className="text-[11px] text-[var(--text-muted)]/80">
          {compacting
            ? "Sıkıştırma bitince sırayla gönderilir"
            : modelLoading
              ? "Model yüklenince sırayla gönderilir"
              : "Yanıt bitince sırayla gönderilir"}
        </span>
      </div>
      <div className="flex flex-col gap-1.5 w-full">
        {queuedItems.map((it) => (
          <div
            key={it.id}
            className="glass-btn w-full flex items-center justify-between gap-2.5 pl-3 pr-1.5 py-1.5 rounded-xl text-[12px] min-w-0"
          >
            <span
              className="flex-1 min-w-0 truncate text-[var(--text-primary)]"
              title={it.content}
            >
              {it.content}
            </span>
            <div className="flex items-center gap-1 shrink-0">
              {!compacting && !modelLoading && (
                <button
                  type="button"
                  onClick={() => steerMessage?.(it.content, it.id)}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-medium bg-[var(--accent-soft)] text-[var(--accent-text)] hover:brightness-110 cursor-pointer shrink-0 transition"
                  title="Süren yanıtı durdurur ve bu mesajı hemen gönderir"
                >
                  <CornerDownRight className="w-3 h-3" />
                  <span>Hemen gönder</span>
                </button>
              )}
              <button
                type="button"
                onClick={() => {
                  cancelQueuedPrompt(it.id);
                  setInput((draft) => (draft.trim() ? `${draft.trimEnd()}\n${it.content}` : it.content));
                  setTimeout(() => inputRef.current?.focus(), 20);
                }}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 p-1 rounded-lg hover:bg-[var(--bg-hover)] transition"
                title="Düzenle"
                aria-label="Düzenle"
              >
                <Pencil className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => cancelQueuedPrompt(it.id)}
                className="text-[var(--text-muted)] hover:text-[var(--danger-text)] cursor-pointer shrink-0 p-1 rounded-lg hover:bg-[var(--bg-hover)] transition"
                title="Kuyruktan çıkar"
                aria-label="Kuyruktan çıkar"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        ))}
      </div>
    </motion.div>
  );
}
