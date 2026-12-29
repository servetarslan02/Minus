import React, { useEffect, useRef, useState } from "react";
import { CheckCircle2, Circle, Loader2, ChevronDown, ChevronUp, Trash2, X } from "lucide-react";
import FloatingDockShell from "./FloatingDockShell.jsx";

export default function TodoDock({ todos = [], streaming = false, hidden = false, hasTopDock = false, onClearAll }) {
  const [visible, setVisible] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const prevSigRef = useRef("");
  const autoCloseTimerRef = useRef(null);

  const total = todos.length;
  const doneCount = todos.filter((t) => String(t.durum || "").toLowerCase() === "bitti").length;
  const activeCount = total - doneCount;
  const allDone = total > 0 && activeCount === 0;
  const pct = total > 0 ? Math.round((doneCount / total) * 100) : 0;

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

  if (hidden || !visible || total === 0) return null;

  return (
    <FloatingDockShell
      storageKey="agent_plan"
      widthClass="w-[232px]"
      zIndexClass="z-30"
      testId="agent-plan-dock"
      headerLeft={
        <div className="flex items-center gap-1.5 min-w-0 flex-1">
          {allDone ? (
            <CheckCircle2 className="w-3 h-3 text-[var(--success-text)]/90 shrink-0" />
          ) : (
            <Loader2 className={`w-3 h-3 text-[var(--accent-text)]/90 shrink-0 ${streaming ? "animate-spin" : ""}`} />
          )}
          <span className="text-[11px] font-medium tracking-[-0.01em] text-[var(--text-primary)]/90 truncate">
            {allDone
              ? "Plan tamamlandı"
              : collapsed && activeStep
                ? activeStep.aciklama
                : "Ajan Planı"}
          </span>
          <span className="text-[9.5px] font-mono tabular px-1.5 py-0.5 rounded-full bg-[var(--bg-hover)] text-[var(--text-secondary)] shrink-0">
            {doneCount}/{total}
          </span>
        </div>
      }
      headerRight={
        <>
          <button
            type="button"
            onClick={() => setCollapsed((c) => !c)}
            className="w-5 h-5 rounded-md hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
            title={collapsed ? "Genişlet" : "Daralt"}
          >
            {collapsed ? <ChevronDown className="w-3 h-3" /> : <ChevronUp className="w-3 h-3" />}
          </button>
          <button
            type="button"
            onClick={() => setVisible(false)}
            className="w-5 h-5 rounded-md hover:bg-[var(--bg-hover)] flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition"
            title="Gizle"
          >
            <X className="w-3 h-3" />
          </button>
        </>
      }
    >
      <div className="px-2.5 pt-1.5 pb-0.5">
        <div className="w-full h-[3px] rounded-full bg-[var(--bg-hover)] overflow-hidden">
          <div
            className="h-full rounded-full transition-all duration-300"
            style={{
              width: `${pct}%`,
              background: allDone ? "var(--success-text)" : "var(--accent)",
            }}
          />
        </div>
      </div>

      {!collapsed && (
        <>
          <div className="px-1.5 py-1.5 space-y-0.5 max-h-52 overflow-y-auto">
            {todos.map((item) => {
              const st = String(item.durum || "bekliyor").toLowerCase();
              const isDone = st === "bitti";
              const isRunning = !isDone && item.id === activeId;
              return (
                <div
                  key={item.id}
                  className={`flex items-start gap-1.5 px-1.5 py-1 rounded-lg transition-colors ${
                    isRunning ? "bg-[var(--accent-soft)]/50" : "hover:bg-white/[0.04]"
                  }`}
                >
                  <span className="mt-0.5 shrink-0 flex items-center justify-center relative">
                    {isDone ? (
                      <CheckCircle2 className="w-3 h-3 text-[var(--success-text)]/85" />
                    ) : isRunning ? (
                      <span className="relative flex items-center justify-center w-3 h-3">
                        <span className="absolute inset-0 rounded-full bg-[var(--accent)]/25 animate-ping" />
                        <Loader2 className="w-3 h-3 text-[var(--accent-text)] animate-spin relative" />
                      </span>
                    ) : (
                      <Circle className="w-3 h-3 text-[var(--text-muted)]/50" />
                    )}
                  </span>
                  <span
                    className={`flex-1 text-[10.5px] font-normal leading-snug break-words ${
                      isDone
                        ? "line-through text-[var(--text-muted)]/70"
                        : isRunning
                          ? "text-[var(--text-primary)]/95 animate-pulse"
                          : "text-[var(--text-secondary)]/85"
                    }`}
                  >
                    {item.aciklama}
                  </span>
                </div>
              );
            })}
          </div>

          {typeof onClearAll === "function" && (
            <div className="px-2 py-1.5 border-t border-white/[0.07] bg-white/[0.02] flex items-center justify-between gap-1.5">
              <span className="text-[9.5px] font-mono tabular text-[var(--text-muted)]/80">
                %{pct} tamamlandı
              </span>
              <button
                type="button"
                onClick={() => {
                  onClearAll();
                  setVisible(false);
                }}
                className="h-6 px-2 rounded-lg hover:bg-[var(--danger-soft)]/70 text-[var(--text-muted)] hover:text-[var(--danger-text)] text-[10px] font-medium inline-flex items-center gap-1 cursor-pointer transition"
                title="Tüm planı kalıcı olarak temizle"
              >
                <Trash2 className="w-2.5 h-2.5" />
                <span>Temizle</span>
              </button>
            </div>
          )}
        </>
      )}
    </FloatingDockShell>
  );
}
