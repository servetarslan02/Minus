import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { CheckCircle2, Circle, Loader2, ChevronDown, ChevronUp, X } from "lucide-react";
import { SPRING_SNAPPY } from "../MotionPrimitives.jsx";

export default function TodoDock({ todos = [], streaming = false }) {
  const [visible, setVisible] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const prevSigRef = useRef("");
  const autoCloseTimerRef = useRef(null);

  const total = todos.length;
  const doneCount = todos.filter((t) => String(t.durum || "").toLowerCase() === "bitti").length;
  const activeCount = total - doneCount;
  const allDone = total > 0 && activeCount === 0;
  const pct = total > 0 ? Math.round((doneCount / total) * 100) : 0;

  // Aktif çalışan hedefi belirle: açıkça "devam" olan varsa onu, yoksa ajan çalışırken ilk bekleyen adımı aktif göster
  const explicitRunning = todos.find((t) => String(t.durum || "").toLowerCase() === "devam");
  const implicitRunning = !explicitRunning && streaming
    ? todos.find((t) => String(t.durum || "").toLowerCase() !== "bitti")
    : null;
  const activeStep = explicitRunning || implicitRunning || null;
  const activeId = activeStep?.id || null;

  const sig = todos.map((t) => `${t.id}:${t.durum}:${t.aciklama}`).join("|");

  useEffect(() => {
    if (autoCloseTimerRef.current) {
      clearTimeout(autoCloseTimerRef.current);
      autoCloseTimerRef.current = null;
    }

    if (total === 0) {
      setVisible(false);
      prevSigRef.current = sig;
      return;
    }

    const changed = sig !== prevSigRef.current;
    prevSigRef.current = sig;

    if (activeCount > 0) {
      if (changed || streaming) {
        setVisible(true);
        setCollapsed(false);
      }
    } else if (allDone) {
      if (changed) {
        setVisible(true);
        autoCloseTimerRef.current = setTimeout(() => {
          setVisible(false);
        }, 2800);
      }
    }

    return () => {
      if (autoCloseTimerRef.current) {
        clearTimeout(autoCloseTimerRef.current);
        autoCloseTimerRef.current = null;
      }
    };
  }, [sig, total, activeCount, allDone, streaming]);

  return (
    <AnimatePresence>
      {visible && total > 0 && (
        <motion.div
          key="agent-plan-dock"
          initial={{ opacity: 0, y: 8, scale: 0.99 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: 6, scale: 0.99 }}
          transition={SPRING_SNAPPY}
          className="mb-2 glass-panel rounded-2xl border border-[var(--border)] overflow-hidden"
        >
          <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-[var(--border-subtle)]/70">
            <button
              type="button"
              onClick={() => setCollapsed((c) => !c)}
              className="flex items-center gap-2 min-w-0 flex-1 cursor-pointer text-left"
            >
              {allDone ? (
                <CheckCircle2 className="w-3.5 h-3.5 text-[var(--success-text)] shrink-0" />
              ) : (
                <Loader2 className="w-3.5 h-3.5 text-[var(--accent-text)] animate-spin shrink-0" />
              )}
              <span className="text-[11.5px] font-semibold text-[var(--text-primary)] truncate">
                {allDone
                  ? "Plan tamamlandı"
                  : collapsed && activeStep
                    ? activeStep.aciklama
                    : "Ajan Planı"}
              </span>
              <span className="text-[10.5px] font-mono tabular px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)]/80 border border-[var(--border-subtle)] text-[var(--text-secondary)] shrink-0">
                {doneCount}/{total}
              </span>
              <div className="hidden sm:block w-16 h-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] overflow-hidden shrink-0">
                <div
                  className="h-full rounded-full transition-all duration-300"
                  style={{
                    width: `${pct}%`,
                    background: allDone ? "var(--success-text)" : "var(--accent)",
                  }}
                />
              </div>
            </button>

            <div className="flex items-center gap-0.5 shrink-0">
              <button
                type="button"
                onClick={() => setCollapsed((c) => !c)}
                className="w-6 h-6 rounded-lg hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
                title={collapsed ? "Genişlet" : "Daralt"}
              >
                {collapsed ? <ChevronUp className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
              </button>
              <button
                type="button"
                onClick={() => setVisible(false)}
                className="w-6 h-6 rounded-lg hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
                title="Kapat"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {!collapsed && (
            <div className="px-2.5 py-2 space-y-1 max-h-44 overflow-y-auto">
              {todos.map((item) => {
                const st = String(item.durum || "bekliyor").toLowerCase();
                const isDone = st === "bitti";
                const isRunning = !isDone && item.id === activeId;
                return (
                  <div
                    key={item.id}
                    className={`flex items-start gap-2 px-2 py-1 rounded-xl transition ${
                      isRunning ? "bg-[var(--accent-soft)]/60" : ""
                    }`}
                  >
                    <span className="mt-0.5 shrink-0 flex items-center justify-center relative">
                      {isDone ? (
                        <CheckCircle2 className="w-3.5 h-3.5 text-[var(--success-text)]" />
                      ) : isRunning ? (
                        <span className="relative flex items-center justify-center w-3.5 h-3.5">
                          <span className="absolute inset-0 rounded-full bg-[var(--accent)]/25 animate-ping" />
                          <Loader2 className="w-3.5 h-3.5 text-[var(--accent-text)] animate-spin relative" />
                        </span>
                      ) : (
                        <Circle className="w-3.5 h-3.5 text-[var(--text-muted)]/60" />
                      )}
                    </span>
                    <span
                      className={`flex-1 text-[11.5px] leading-snug break-words ${
                        isDone
                          ? "line-through text-[var(--text-muted)]"
                          : isRunning
                            ? "text-[var(--text-primary)] font-medium animate-pulse"
                            : "text-[var(--text-secondary)]"
                      }`}
                    >
                      {item.aciklama}
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
