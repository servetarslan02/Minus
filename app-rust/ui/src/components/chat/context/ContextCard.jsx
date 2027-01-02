import { motion } from 'framer-motion';
import { SPRING_SNAPPY } from '../../common/MotionPrimitives.jsx';
import { fmtCtx } from '../../../api.js';

// Bağlam doluluğu kartı.
export function ContextCard({
  showCard, isDanger, isWarn, statusColor, pct, totalUsed, activeLimit, activeCats, categories,
  remaining, compactFeedback, onCompact, streaming, compacting, canCompact, setPinned, sessionId,
  setCompactFeedback, sessionIdRef,
}) {
  return (
    <>
      {showCard && (
        <motion.div
          key="ctx-popover"
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: 4 }}
          transition={SPRING_SNAPPY}
          className="ctx-pop"
        >
         <div className="glass-panel ctx-card">
          <div className="ctx-head">
            <h3>Context</h3>
            <strong style={isDanger || isWarn ? { color: statusColor } : undefined}>%{pct}</strong>
            <p>{fmtCtx(totalUsed)} / {fmtCtx(activeLimit)} token</p>
          </div>
          <div className="ctx-bar" aria-hidden="true">
            {activeCats.map((c) => <span key={c.id} style={{ width: `${Math.max(1.5, (c.tokens / activeLimit) * 100)}%`, background: c.color }} />)}
          </div>
          <dl className="ctx-rows">
            {[...categories, { id: "free", label: "Boş", tokens: remaining, color: "var(--border-strong)" }].map((c) => (
              <div key={c.id} data-empty={c.tokens <= 0 || undefined}>
                <dt><i style={{ background: c.color }} aria-hidden="true" />{c.label}</dt>
                <dd>{c.tokens > 0 ? fmtCtx(c.tokens) : "0"}</dd>
                <dd>%{Math.max(0, (c.tokens / activeLimit) * 100).toLocaleString("tr-TR", { maximumFractionDigits: 1 })}</dd>
              </div>
            ))}
          </dl>

          {compactFeedback && (
            <div
              role="status"
              className={`rounded-[10px] px-3 py-2 text-[12.5px] leading-snug ${compactFeedback.tone === "ok" ? "bg-[var(--success-soft)] text-[var(--success-text)]" : compactFeedback.tone === "err" ? "bg-[var(--danger-soft)] text-[var(--danger-text)]" : "bg-[var(--bg-hover)] text-[var(--text-secondary)]"}`}
            >
              {compactFeedback.text}
            </div>
          )}

          {onCompact && (
            <button
              type="button"
              disabled={streaming || compacting || !canCompact}
              onClick={async () => {
                setPinned(true);
                const clickedSid = sessionId;
                const beforeTok = totalUsed;
                setCompactFeedback(null);
                const res = await onCompact();
                if (sessionIdRef.current !== clickedSid) return;
                if (res?.ok && res.compacted) {
                  const afterTok = Number(res.new_context_len || 0);
                  setCompactFeedback({
                    tone: "ok",
                    text: `${res.removed_items} mesaj özetlendi, ${fmtCtx(beforeTok)} yerine ${fmtCtx(afterTok)} token.`,
                  });
                } else if (res?.ok) {
                  setCompactFeedback({
                    tone: "info",
                    text: res.reason || "Sıkıştıracak kadar eski mesaj yok.",
                  });
                } else if (res) {
                  setCompactFeedback({
                    tone: "err",
                    text: res.error || "Oturum sıkıştırılamadı.",
                  });
                }
              }}
              data-primary={pct >= 75 || undefined}
              className="ctx-compact"
              title="Eski mesajlar modele özet olarak gider, sohbetten silinmez"
            >
              {compacting ? "Sıkıştırılıyor" : "Oturumu sıkıştır"}
            </button>
          )}
         </div>
        </motion.div>
      )}
    </>
  );
}
