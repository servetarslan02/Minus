import { useRef } from "react";
import { sendTurn } from "./sendTurn.js";
import { steerMessage, stopStream } from "./stopAndSteer.js";

/** Mesaj gönderme, durdurma ve araya girme; `props` uygulamanın durum ve başvuruları. */
export function useChatStream(props) {
  const pendingSteerRef = useRef(null);
  const streamGenRef = useRef(0);
  const deps = { ...props, pendingSteerRef, streamGenRef };
  return {
    sendMessage: (overrideText, baseMessages, reattachOpts) => sendTurn(deps, overrideText, baseMessages, reattachOpts),
    stopStream: (options) => stopStream(deps, options),
    steerMessage: (text, queuedItemId) => steerMessage(deps, text, queuedItemId),
  };
}
