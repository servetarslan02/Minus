import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertOctagon, Send, X } from "lucide-react";
import { EASE_OUT_EXPO } from "../common/MotionPrimitives.jsx";

// Kaynak adları tarayıcıdan gelir; ekranda ne olduğu yazar.
const SOURCES = { ErrorBoundary: "Ekran", "window.error": "Arayüz", unhandledrejection: "Arayüz", browser: "Tarayıcı" };
const TITLE = "Sayfada hata oluştu";

export default function LiveErrorBanner({ onSendErrorToAgent }) {
  const [liveErr, setLiveErr] = useState(null);
  const dismissedIdsRef = useRef(new Set());

  useEffect(() => {
    const onLiveErr = (ev) => {
      const d = ev?.detail;
      if (!d || !d.message) return;
      const key = d.id || `${d.source || "browser"}:${String(d.message).slice(0, 80)}`;
      if (dismissedIdsRef.current.has(key)) return;
      setLiveErr({
        id: key,
        source: d.source || "Tarayıcı",
        title: d.title || TITLE,
        message: String(d.message),
      });
    };
    window.addEventListener("minus:live-error", onLiveErr);
    return () => window.removeEventListener("minus:live-error", onLiveErr);
  }, []);

  const dismiss = () => {
    if (!liveErr) return;
    dismissedIdsRef.current.add(liveErr.id);
    setLiveErr(null);
  };

  const sendToAgent = () => {
    if (!liveErr) return;
    const report = [
      "[CANLI HATA RAPORU]",
      `Kaynak: ${liveErr.source}`,
      `Özet: ${liveErr.title}`,
      "```",
      liveErr.message,
      "```",
      "Bu hatayı inceleyip kök nedenini bul ve düzelt.",
    ].join("\n");
    onSendErrorToAgent(report);
    dismiss();
  };

  return (
    <AnimatePresence>
      {liveErr && (
        <motion.div
          key={liveErr.id}
          initial={{ height: 0, opacity: 0, y: -6 }}
          animate={{ height: "auto", opacity: 1, y: 0 }}
          exit={{ height: 0, opacity: 0, y: -6 }}
          transition={{ duration: 0.2, ease: EASE_OUT_EXPO }}
          className="overflow-hidden px-4 pt-2.5 shrink-0 z-20"
          role="alert"
          data-testid="live-error-banner"
        >
      <div className="max-w-[760px] mx-auto px-3.5 py-2 rounded-2xl border border-[var(--danger-border)] bg-[var(--bg-elevated)]/95 backdrop-blur-xl text-[var(--text-primary)] flex items-center justify-between gap-3 shadow-md">
        <div className="flex items-center gap-2.5 min-w-0">
          <div className="w-7 h-7 rounded-xl bg-[var(--danger-soft)] border border-[var(--danger-border)] flex items-center justify-center text-[var(--danger-text)] shrink-0">
            <AlertOctagon className="w-3.5 h-3.5" />
          </div>
          <div className="min-w-0 text-[11.5px] leading-snug">
            <span className="font-semibold text-[var(--danger-text)]">{SOURCES[liveErr.source] || liveErr.source}</span>
            <span className="mx-1.5 text-[var(--text-muted)]">·</span>
            <span className="text-[var(--text-secondary)] font-mono break-words line-clamp-2">{liveErr.title === TITLE ? liveErr.message : liveErr.title}</span>
          </div>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={sendToAgent}
            data-testid="send-error-to-agent-btn"
            className="h-8 px-3 rounded-xl bg-[var(--danger-soft)] hover:brightness-110 border border-[var(--danger-border)] text-[11px] font-semibold text-[var(--danger-text)] inline-flex items-center gap-1.5 cursor-pointer transition"
          >
            <Send className="w-3 h-3" />
            <span>Minus'a düzelttir</span>
          </button>
          <button
            type="button"
            onClick={dismiss}
            className="w-8 h-8 rounded-xl hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition"
            title="Kapat"
            aria-label="Kapat"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
