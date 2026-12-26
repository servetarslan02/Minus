import React, { useEffect, useRef } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  AlertTriangle,
  BookOpen,
  Brain,
  CheckCircle2,
  Info,
  Sparkles,
  Trash2,
  Undo2,
  Wrench,
  X,
  XCircle,
} from "lucide-react";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

const CONFIRM_ICONS = {
  trash: Trash2,
  rewind: Undo2,
  prune: Sparkles,
  mcp: Wrench,
  skill: BookOpen,
  memory: Brain,
  alert: AlertTriangle,
};

const CONFIRM_TONES = {
  danger: {
    iconBg: "var(--danger-soft)",
    iconBorder: "var(--danger-border)",
    iconColor: "var(--danger-text)",
    btnBg: "var(--danger)",
    btnText: "#ffffff",
  },
  warn: {
    iconBg: "var(--warning-soft)",
    iconBorder: "rgba(245, 158, 11, 0.35)",
    iconColor: "var(--warning-text)",
    btnBg: "var(--warning)",
    btnText: "#111318",
  },
  info: {
    iconBg: "var(--accent-soft)",
    iconBorder: "var(--accent-border)",
    iconColor: "var(--accent-text)",
    btnBg: "var(--accent)",
    btnText: "#ffffff",
  },
};

export function ConfirmDialog({ dialog, onResolve }) {
  const cancelBtnRef = useRef(null);

  const isDanger = (dialog?.tone || "danger") === "danger";

  useEffect(() => {
    if (!dialog) return;
    const onKey = (e) => {
      if (e.repeat) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onResolve(false);
      } else if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        if (document.activeElement === cancelBtnRef.current) {
          onResolve(false);
        } else {
          onResolve(true);
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [dialog, onResolve]);

  const tone = CONFIRM_TONES[dialog?.tone || "danger"] || CONFIRM_TONES.danger;
  const Icon = CONFIRM_ICONS[dialog?.icon || "trash"] || Trash2;

  return (
    <AnimatePresence>
      {dialog && (
        <motion.div
          key="confirm-dialog-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.14 }}
          onClick={() => onResolve(false)}
          className="fixed inset-0 z-[120] bg-black/50 flex items-center justify-center p-4"
        >
          <motion.div
            key="confirm-dialog-card"
            initial={{ opacity: 0, scale: 0.96, y: 6 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 4 }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            role="alertdialog"
            aria-modal="true"
            className="glass-modal w-full max-w-[400px] rounded-2xl p-5 shadow-2xl"
          >
            <div className="flex items-start gap-3.5">
              <div
                className="w-10 h-10 rounded-xl border flex items-center justify-center shrink-0 mt-0.5"
                style={{
                  background: tone.iconBg,
                  borderColor: tone.iconBorder,
                  color: tone.iconColor,
                }}
              >
                <Icon className="w-5 h-5" />
              </div>

              <div className="min-w-0 flex-1 space-y-1">
                <h3 className="text-[14.5px] font-semibold tracking-tight text-[var(--text-primary)] leading-snug">
                  {dialog.title || "İşlemi Onayla"}
                </h3>
                {dialog.description && (
                  <p className="text-[12.5px] text-[var(--text-secondary)] leading-relaxed break-words">
                    {dialog.description}
                  </p>
                )}
              </div>
            </div>

            <div className="mt-5 flex flex-wrap items-center justify-end gap-2">
              <button
                ref={cancelBtnRef}
                type="button"
                autoFocus={isDanger}
                onClick={() => onResolve(false)}
                data-testid="confirm-cancel-btn"
                className="px-3.5 py-2 rounded-xl text-[12.5px] font-medium border border-[var(--border)] bg-[var(--bg-surface)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
              >
                {dialog.cancelText || "Vazgeç"}
              </button>
              {dialog.secondaryText && (
                <button
                  type="button"
                  onClick={() => onResolve("secondary")}
                  data-testid="confirm-secondary-btn"
                  className="px-3.5 py-2 rounded-xl text-[12.5px] font-medium border border-amber-400/35 bg-amber-500/15 text-amber-200 hover:bg-amber-500/25 transition cursor-pointer"
                >
                  {dialog.secondaryText}
                </button>
              )}
              <button
                type="button"
                autoFocus={!isDanger}
                onClick={() => onResolve(true)}
                data-testid="confirm-primary-btn"
                style={{
                  background: tone.btnBg,
                  color: tone.btnText,
                }}
                className="px-4 py-2 rounded-xl text-[12.5px] font-semibold hover:brightness-110 active:scale-[0.98] transition cursor-pointer shadow-sm"
              >
                {dialog.confirmText || "Onayla"}
              </button>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

const TOAST_META = {
  ok: {
    Icon: CheckCircle2,
    stripe: "var(--success)",
    iconBg: "var(--success-soft)",
    iconColor: "var(--success-text)",
    border: "var(--border-strong)",
  },
  err: {
    Icon: XCircle,
    stripe: "var(--danger)",
    iconBg: "var(--danger-soft)",
    iconColor: "var(--danger-text)",
    border: "var(--danger-border)",
  },
  warn: {
    Icon: AlertTriangle,
    stripe: "var(--warning)",
    iconBg: "var(--warning-soft)",
    iconColor: "var(--warning-text)",
    border: "rgba(245, 158, 11, 0.35)",
  },
  info: {
    Icon: Info,
    stripe: "var(--accent)",
    iconBg: "var(--accent-soft)",
    iconColor: "var(--accent-text)",
    border: "var(--accent-border)",
  },
};

export function ToastStack({ toasts, onDismiss }) {
  return (
    <div className="fixed right-4 bottom-4 z-[110] flex flex-col gap-2 pointer-events-none max-w-[calc(100vw-2rem)]">
      <AnimatePresence initial={false}>
        {toasts.map((t) => {
          const meta = TOAST_META[t.kind] || TOAST_META.ok;
          const Icon = meta.Icon;
          return (
            <motion.div
              key={t.id}
              layout
              initial={{ opacity: 0, x: 24, scale: 0.96 }}
              animate={{ opacity: 1, x: 0, scale: 1 }}
              exit={{ opacity: 0, x: 20, scale: 0.95 }}
              transition={SPRING_SNAPPY}
              style={{ borderColor: meta.border }}
              className="glass-panel relative min-w-[250px] max-w-[380px] rounded-xl pl-3.5 pr-2.5 py-2.5 flex items-center gap-2.5 pointer-events-auto overflow-hidden shadow-lg"
            >
              <span
                className="absolute left-0 top-0 bottom-0 w-[3px]"
                style={{ background: meta.stripe }}
              />
              <span
                className="w-6 h-6 rounded-lg flex items-center justify-center shrink-0"
                style={{
                  background: meta.iconBg,
                  color: meta.iconColor,
                }}
              >
                <Icon className="w-3.5 h-3.5" />
              </span>
              <span className="text-[12.5px] font-medium leading-snug text-[var(--text-primary)] flex-1 min-w-0 break-words">
                {t.msg}
              </span>
              {onDismiss && (
                <button
                  type="button"
                  onClick={() => onDismiss(t.id)}
                  title="Kapat"
                  className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition shrink-0 cursor-pointer"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
}
