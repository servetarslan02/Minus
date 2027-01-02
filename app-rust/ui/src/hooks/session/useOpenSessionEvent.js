import { useEffect, useEffectEvent } from "react";

const OPEN_SESSION = "minus:open-session";

/** Stüdyo gibi sohbetin dışındaki ekranlardan bir sohbeti açar. */
export function requestOpenSession(id) {
  window.dispatchEvent(new CustomEvent(OPEN_SESSION, { detail: { id } }));
}

export function useOpenSessionEvent(open) {
  const onOpen = useEffectEvent((e) => e.detail?.id && open(e.detail.id));
  useEffect(() => {
    const listener = (e) => onOpen(e);
    window.addEventListener(OPEN_SESSION, listener);
    return () => window.removeEventListener(OPEN_SESSION, listener);
  }, []);
}
