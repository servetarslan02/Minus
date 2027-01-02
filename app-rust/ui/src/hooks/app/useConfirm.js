import { useCallback, useEffect, useRef, useState } from "react";
import { registerConfirmHandler } from "../../utils/app/confirmDialog.js";
// Uygulama içi onay kutusu.
export function useConfirm() {
  const [confirmDialog, setConfirmDialog] = useState(null);
  const confirmResolverRef = useRef(null);
  const askConfirm = useCallback(
    (opts) =>
      new Promise((resolve) => {
        if (confirmResolverRef.current) {
          confirmResolverRef.current(false);
        }
        confirmResolverRef.current = resolve;
        setConfirmDialog(opts);
      }),
    []
  );

  useEffect(() => {
    registerConfirmHandler(askConfirm);
    return () => registerConfirmHandler(null);
  }, [askConfirm]);

  const resolveConfirm = (val) => {
    const fn = confirmResolverRef.current;
    confirmResolverRef.current = null;
    setConfirmDialog(null);
    if (fn) fn(typeof val === "string" ? val : Boolean(val));
  };

  return { confirmDialog, askConfirm, resolveConfirm };
}
