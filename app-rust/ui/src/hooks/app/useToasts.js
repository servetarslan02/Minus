import { useCallback, useEffect, useRef, useState } from "react";
// Kısa bildirimler: aynı bildirim yinelenirse süresi uzar.
export function useToasts() {
  const [toasts, setToasts] = useState([]);
  const toastTimersRef = useRef(new Map());
  const toast = useCallback((msg, kind = "ok") => {
    const text = String(msg || "").trim();
    if (!text) return;
    setToasts((prev) => {
      const existing = prev.find((t) => t.msg === text && t.kind === kind);
      if (existing) {
        const oldTimer = toastTimersRef.current.get(existing.id);
        if (oldTimer) clearTimeout(oldTimer);
        const timer = setTimeout(() => {
          toastTimersRef.current.delete(existing.id);
          setToasts((cur) => cur.filter((t) => t.id !== existing.id));
        }, 3600);
        toastTimersRef.current.set(existing.id, timer);
        return prev;
      }
      const id = Date.now() + Math.random();
      const timer = setTimeout(() => {
        toastTimersRef.current.delete(id);
        setToasts((cur) => cur.filter((t) => t.id !== id));
      }, 3600);
      toastTimersRef.current.set(id, timer);
      return [...prev.slice(-2), { id, msg: text, kind }];
    });
  }, []);
  useEffect(() => {
    const timers = toastTimersRef.current;
    return () => {
      timers.forEach((t) => clearTimeout(t));
      timers.clear();
    };
  }, []);

  const dismissToast = (id) => {
    const timer = toastTimersRef.current.get(id);
    if (timer) {
      clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
    setToasts((prev) => prev.filter((t) => t.id !== id));
  };

  return { toasts, toast, dismissToast };
}
