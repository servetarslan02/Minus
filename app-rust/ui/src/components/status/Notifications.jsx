import React, { useEffect, useRef, useState } from "react";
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
import { SPRING_SNAPPY } from "../common/MotionPrimitives.jsx";
import { resolveConfirmEnterTarget } from "../../utils/app/confirmDialogKey.js";
export { resolveConfirmEnterTarget };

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
    iconBorder: "rgba(245, 158, 11, 0.32)",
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
  const secondaryBtnRef = useRef(null);
  const inputRef = useRef(null);
  const [inputVal, setInputVal] = useState("");
  const isPrompt = Boolean(dialog?.input);
  const isDanger = (dialog?.tone || "danger") === "danger";

  useEffect(() => {
    if (dialog?.input) {
      setInputVal(dialog.defaultValue || "");
      const t = setTimeout(() => inputRef.current?.focus(), 20);
      return () => clearTimeout(t);
    }
    setInputVal("");
  }, [dialog]);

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
        if (dialog.input) {
          onResolve(inputVal);
          return;
        }
        onResolve(
          resolveConfirmEnterTarget(
            typeof document !== "undefined" ? document.activeElement : null,
            cancelBtnRef.current,
            secondaryBtnRef.current
          )
        );
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [dialog, onResolve, inputVal]);

  const tone = CONFIRM_TONES[dialog?.tone || "danger"] || CONFIRM_TONES.danger;
  // Çöp kutusu yalnızca bir şey silinecekse görünür.
  const Icon = CONFIRM_ICONS[dialog?.icon] || (/\bsil\b/i.test(dialog?.confirmText || "") ? Trash2 : AlertTriangle);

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
          className="fixed inset-0 z-[120] bg-black/28 backdrop-blur-[3px] flex items-center justify-center p-4"
        >
          <motion.div
            key="confirm-dialog-card"
            initial={{ opacity: 0, scale: 0.94, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96, y: 4 }}
            transition={SPRING_SNAPPY}
            onClick={(e) => e.stopPropagation()}
            role="alertdialog"
            aria-modal="true"
            className="w-full max-w-[330px] rounded-[22px] border border-[var(--border-strong)] bg-[var(--bg-elevated)]/92 backdrop-blur-xl p-5 shadow-[0_24px_64px_-16px_rgba(0,0,0,0.45)] text-center"
          >
            <div
              className="w-10 h-10 rounded-full border mx-auto mb-3 flex items-center justify-center"
              style={{
                background: tone.iconBg,
                borderColor: tone.iconBorder,
                color: tone.iconColor,
              }}
            >
              <Icon className="w-[18px] h-[18px]" />
            </div>

            <h3 className="text-[14.5px] font-semibold tracking-tight text-[var(--text-primary)] leading-snug">
              {dialog.title || "İşlemi Onayla"}
            </h3>
            {dialog.description && (
              <p className="mt-1.5 text-[12px] text-[var(--text-secondary)] leading-relaxed break-words">
                {dialog.description}
              </p>
            )}

            {isPrompt && (
              <div className="mt-3">
                <input
                  ref={inputRef}
                  type={dialog.inputType || "text"}
                  value={inputVal}
                  onChange={(e) => setInputVal(e.target.value)}
                  placeholder={dialog.placeholder || ""}
                  data-testid="confirm-input"
                  className="w-full h-9 px-3 rounded-xl border border-[var(--border)] bg-[var(--bg-canvas)] text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--accent)]"
                />
              </div>
            )}

            <div className="mt-4 flex flex-col gap-1.5">
              <button
                type="button"
                autoFocus={!isDanger && !isPrompt}
                onClick={() => onResolve(isPrompt ? inputVal : true)}
                data-testid="confirm-primary-btn"
                style={{
                  background: tone.btnBg,
                  color: tone.btnText,
                }}
                className="w-full h-9 rounded-full text-[12.5px] font-semibold hover:brightness-110 active:scale-[0.98] transition cursor-pointer"
              >
                {dialog.confirmText || "Onayla"}
              </button>
              {dialog.secondaryText && (
                <button
                  ref={secondaryBtnRef}
                  type="button"
                  onClick={() => onResolve("secondary")}
                  data-testid="confirm-secondary-btn"
                  className="w-full h-9 rounded-full text-[12.5px] font-medium border border-[var(--border)] bg-[var(--bg-surface)]/80 text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
                >
                  {dialog.secondaryText}
                </button>
              )}
              <button
                ref={cancelBtnRef}
                type="button"
                autoFocus={isDanger}
                onClick={() => onResolve(false)}
                data-testid="confirm-cancel-btn"
                className="w-full h-8 rounded-full text-[12px] font-medium text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition cursor-pointer"
              >
                {dialog.cancelText || "Vazgeç"}
              </button>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

const ERR_META = {
  Icon: XCircle,
  dot: "var(--danger)",
  iconBg: "var(--danger-soft)",
  iconColor: "var(--danger-text)",
};

const TOAST_META = {
  ok: {
    Icon: CheckCircle2,
    dot: "var(--success)",
    iconBg: "var(--success-soft)",
    iconColor: "var(--success-text)",
  },
  err: ERR_META,
  error: ERR_META,
  warn: {
    Icon: AlertTriangle,
    dot: "var(--warning)",
    iconBg: "var(--warning-soft)",
    iconColor: "var(--warning-text)",
  },
  info: {
    Icon: Info,
    dot: "var(--accent)",
    iconBg: "var(--accent-soft)",
    iconColor: "var(--accent-text)",
  },
};

export function ToastStack({ toasts, onDismiss }) {
  return (
    <div className="fixed bottom-5 right-5 z-[110] flex flex-col items-end gap-1.5 pointer-events-none max-w-[calc(100vw-2rem)]">
      <AnimatePresence initial={false}>
        {toasts.map((t) => {
          const meta = TOAST_META[t.kind] || TOAST_META.ok;
          const Icon = meta.Icon;
          return (
            <motion.div
              key={t.id}
              layout
              initial={{ opacity: 0, y: 12, scale: 0.94 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 8, scale: 0.94 }}
              transition={SPRING_SNAPPY}
              className="group pointer-events-auto flex items-center gap-2 max-w-[380px] rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-elevated)]/88 backdrop-blur-xl pl-2 pr-2.5 py-1.5 shadow-[0_12px_32px_-8px_rgba(0,0,0,0.38),inset_0_1px_0_rgba(255,255,255,0.08)]"
            >
              <span
                className="w-5 h-5 rounded-full flex items-center justify-center shrink-0"
                style={{
                  background: meta.iconBg,
                  color: meta.iconColor,
                }}
              >
                <Icon className="w-3 h-3" />
              </span>
              <span className="text-[12px] font-medium leading-snug text-[var(--text-primary)] min-w-0 break-words line-clamp-3" title={t.msg}>
                {t.msg}
              </span>
              {onDismiss && (
                <button
                  type="button"
                  onClick={() => onDismiss(t.id)}
                  aria-label="Kapat"
                  className="p-0.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition shrink-0 cursor-pointer opacity-70 hover:opacity-100"
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
}
