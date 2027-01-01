import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import Modal from "./Modal.jsx";
import { Button } from "./ui.jsx";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";
import { resolveConfirmEnterTarget } from "../utils/confirmDialogKey.js";
export { resolveConfirmEnterTarget };

export function ConfirmDialog({ dialog, onResolve }) {
  const primaryBtnRef = useRef(null);
  const cancelBtnRef = useRef(null);
  const secondaryBtnRef = useRef(null);
  const inputRef = useRef(null);
  const [inputVal, setInputVal] = useState("");
  const isPrompt = Boolean(dialog?.input);
  const isDanger = (dialog?.tone || "danger") === "danger";

  useEffect(() => setInputVal(dialog?.input ? dialog.defaultValue || "" : ""), [dialog]);

  useEffect(() => {
    if (!dialog) return;
    const onKey = (e) => {
      if (e.repeat) return;
      if (e.key === "Enter") {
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

  return (
    <Modal open={Boolean(dialog)} onClose={() => onResolve(false)} role="alertdialog" label={dialog?.title || "Onay"} className="modal-confirm" onOpenAutoFocus={(e) => { e.preventDefault(); (isPrompt ? inputRef : isDanger ? cancelBtnRef : primaryBtnRef).current?.focus(); }}>
      {dialog && (
        <>
          <h3>{dialog.title || "Emin misin?"}</h3>
          {dialog.description && <p>{dialog.description}</p>}
          {isPrompt && (
            <input ref={inputRef} type={dialog.inputType || "text"} value={inputVal} aria-label={dialog.placeholder || dialog.title} onChange={(e) => setInputVal(e.target.value)} placeholder={dialog.placeholder || ""} data-testid="confirm-input" className="ui-input mt-4 !h-9 w-full" />
          )}
          <div className="modal-actions">
            <Button ref={cancelBtnRef} size="md" variant="ghost" onClick={() => onResolve(false)} data-testid="confirm-cancel-btn">{dialog.cancelText || "Vazgeç"}</Button>
            {dialog.secondaryText && <Button ref={secondaryBtnRef} size="md" onClick={() => onResolve("secondary")} data-testid="confirm-secondary-btn">{dialog.secondaryText}</Button>}
            <Button ref={primaryBtnRef} size="md" variant={isDanger ? "danger" : "primary"} onClick={() => onResolve(isPrompt ? inputVal : true)} data-testid="confirm-primary-btn">{dialog.confirmText || "Onayla"}</Button>
          </div>
        </>
      )}
    </Modal>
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
    <div data-over-modal className="fixed bottom-5 right-5 z-[110] flex flex-col items-end gap-1.5 pointer-events-none max-w-[calc(100vw-2rem)]">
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
              className="group pointer-events-auto flex items-center gap-2 max-w-[340px] rounded-full border border-[var(--border-strong)] bg-[var(--bg-elevated)]/88 backdrop-blur-xl pl-2 pr-2.5 py-1.5 shadow-[0_12px_32px_-8px_rgba(0,0,0,0.38),inset_0_1px_0_rgba(255,255,255,0.08)]"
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
              <span className="text-[12px] font-medium leading-snug text-[var(--text-primary)] truncate">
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
