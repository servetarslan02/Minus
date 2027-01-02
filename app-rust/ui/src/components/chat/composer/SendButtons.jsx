import { Square } from 'lucide-react';
import { motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { ArrowRight } from 'lucide-react';

// Mesajı gönderme.
export function SendButton({ input, attachUrl, attachedDocs, recordSentPrompt, sendMessage }) {
  return (
    <motion.button
      key="send-btn"
      type="button"
      initial={{ opacity: 0, scale: 0.8 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.8 }}
      whileHover={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 1.05 }}
      whileTap={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 0.92 }}
      transition={SPRING_SNAPPY}
      onClick={() => {
        recordSentPrompt(input);
        sendMessage();
      }}
      disabled={!input.trim() && !attachUrl && attachedDocs.length === 0}
      style={
        input.trim() || attachUrl || attachedDocs.length > 0
          ? {
              background: "var(--accent)",
              color: "var(--accent-fg)",
            }
          : {
              background: "var(--bg-hover)",
              color: "var(--text-muted)",
            }
      }
      className="w-8 h-8 rounded-full flex items-center justify-center hover:brightness-110 disabled:cursor-not-allowed cursor-pointer shrink-0 transition"
      title="Gönder (Enter)"
      aria-label="Gönder"
    >
      <ArrowRight className="w-4 h-4 stroke-[2.2]" />
    </motion.button>
  );
}

export // Model meşgulken kuyruğa ekleme.
function QueueButtons({
  input, attachUrl, attachedDocs, recordSentPrompt, sendMessage, enqueuePrompt, compacting, modelLoading,
}) {
  return (
    <motion.button
      key="queue-send-btn"
      type="button"
      initial={{ opacity: 0, scale: 0.8 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.8 }}
      whileHover={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 1.05 }}
      whileTap={!input.trim() && !attachUrl && attachedDocs.length === 0 ? undefined : { scale: 0.92 }}
      transition={SPRING_SNAPPY}
      disabled={!input.trim() && !attachUrl && attachedDocs.length === 0}
      onClick={() => {
        recordSentPrompt(input);
        const trimmed = input.trim();
        if (trimmed.startsWith("/")) {
          sendMessage();
        } else {
          enqueuePrompt(input);
        }
      }}
      style={
        input.trim() || attachUrl || attachedDocs.length > 0
          ? {
              background: "var(--accent)",
              color: "var(--accent-fg)",
              boxShadow: "0 2px 10px var(--accent-soft)",
            }
          : {
              background: "var(--bg-hover)",
              color: "var(--text-muted)",
            }
      }
      className="w-8 h-8 rounded-full flex items-center justify-center hover:brightness-110 disabled:cursor-not-allowed cursor-pointer shrink-0 transition"
      title={
        compacting
          ? "Sıkıştırma bitince gönder (kuyruğa ekle)"
          : modelLoading
            ? "Model yüklenince gönder (kuyruğa ekle)"
            : "Yanıt bitince gönder (Enter)"
      }
      aria-label="Kuyruğa ekle"
    >
      <ArrowRight className="w-4 h-4 stroke-[2.2]" />
    </motion.button>
  );
}

export // Süren yanıtı durdurma.
function StopButton({ stopStream }) {
  return (
    <motion.button
      key="stop-btn"
      type="button"
      initial={{ opacity: 0, scale: 0.8 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.8 }}
      whileHover={{ scale: 1.05 }}
      whileTap={{ scale: 0.92 }}
      transition={SPRING_SNAPPY}
      onClick={stopStream}
      className="w-8 h-8 rounded-full bg-[var(--danger-soft)] border border-[var(--danger-border)] text-[var(--danger-text)] hover:brightness-110 flex items-center justify-center cursor-pointer shrink-0 transition"
      title="Durdur"
      aria-label="Durdur"
    >
      <Square className="w-3 h-3 fill-current" />
    </motion.button>
  );
}
