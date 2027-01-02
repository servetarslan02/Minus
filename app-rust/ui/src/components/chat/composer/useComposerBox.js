// Kutunun geçmişi, boyu ve artı menüsünün dışarı tıklayınca kapanması.
import { watchSize } from "../../../utils/app/watchSize.js";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { buildPromptHistory, loadInputHistory, pushInputHistory } from "../../../utils/app/inputHistory.js";

export function useOutsideClose(open, ref, setOpen) {
  useEffect(() => {
    if (!open) return;
    const onDown = (e) => {
      if (ref.current && !ref.current.contains(e.target)) setOpen(false);
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [open, ref, setOpen]);
}

// Kutunun boyu hep içindeki metinden çıkar; metin nereden gelirse gelsin (yazma, geri alma, geçmiş, ses).
export function useAutoGrow(inputRef, input) {
  useLayoutEffect(() => {
    const box = inputRef.current;
    if (!box) return undefined;
    const fit = () => {
      box.style.height = "auto";
      box.style.height = `${Math.min(220, box.scrollHeight)}px`;
    };
    fit();
    let width = box.clientWidth;
    const seen = watchSize(() => {
      if (box.clientWidth === width) return;
      width = box.clientWidth;
      fit();
    });
    seen.observe(box);
    return () => seen.disconnect();
  }, [input, inputRef]);
}

export function usePromptHistory(messages) {
  const [storedHistory, setStoredHistory] = useState(() => loadInputHistory());
  const historyNavRef = useRef({ cursor: -1, draft: "" });
  const promptHistory = useMemo(() => buildPromptHistory(messages, storedHistory), [messages, storedHistory]);
  const recordSentPrompt = (txt) => {
    if (String(txt || "").trim()) setStoredHistory(pushInputHistory(txt));
    historyNavRef.current = { cursor: -1, draft: "" };
  };
  return { historyNavRef, promptHistory, recordSentPrompt };
}
