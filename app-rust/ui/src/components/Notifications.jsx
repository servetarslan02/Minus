import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import Modal from "./Modal.jsx";
import { PanelButton } from "./SidePanel.jsx";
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

const ERR = { Icon: XCircle, tone: "danger" };
const TOAST = {
  ok: { Icon: CheckCircle2, tone: "success" },
  err: ERR,
  error: ERR,
  warn: { Icon: AlertTriangle, tone: "warning" },
  info: { Icon: Info, tone: "info" },
};

export function ToastStack({ toasts, onDismiss }) {
  return (
    <div data-over-modal role="status" aria-live="polite" className="toasts">
      <AnimatePresence initial={false}>
        {toasts.map((t) => {
          const { Icon, tone } = TOAST[t.kind] || TOAST.ok;
          return (
            <motion.div key={t.id} layout initial={{ opacity: 0, y: -10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }} transition={SPRING_SNAPPY} className="toast" data-tone={tone}>
              <Icon className="w-4 h-4 shrink-0" aria-hidden="true" />
              <span className="toast-text" title={t.msg}>{t.msg}</span>
              {onDismiss && <PanelButton icon={X} label="Kapat" iconClassName="!w-3.5 !h-3.5" onClick={() => onDismiss(t.id)} />}
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
}
