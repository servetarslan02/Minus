import { readStored, writeStored } from "../../utils/app/storage.js";
import { useEffect, useRef, useState } from "react";
import { hush } from "../../utils/chat/speak.js";
// Yanıtların sesli okunması.
export function useAutoSpeak(sessionId) {
  const [autoSpeak, setAutoSpeak] = useState(() => {
    return readStored("minus_auto_speak") === "1";
  });
  const autoSpeakRef = useRef(autoSpeak);
  useEffect(() => {
    autoSpeakRef.current = autoSpeak;
  }, [autoSpeak]);
  const toggleAutoSpeak = () => {
    setAutoSpeak((prev) => {
      const next = !prev;
      writeStored("minus_auto_speak", next ? "1" : "0");
      if (!next) hush();
      return next;
    });
  };
  // Sohbet değişince eski yanıtın okuması sürmez.
  useEffect(() => hush, [sessionId]);

  return { autoSpeak, autoSpeakRef, toggleAutoSpeak };
}
