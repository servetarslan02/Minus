import { useEffect } from "react";
import { api } from "../../api.js";
// Model meşgulken (sıkıştırma, yükleme) kuyruğa alınan mesajı iş bitince gönderir.
export function useBusyQueueDrain({
  compacting, modelLoading, streaming, sessionId, queuedItems, setQueuedItems, setInput, toast,
  pendingBusyDrainRef, busyDrainInFlightRef, activeSessionRef, streamingRef, compactingRef, modelLoadingRef, sendMessageRef,
}) {
  useEffect(() => {
    if (compacting || modelLoading) {
      if (queuedItems.length > 0) {
        pendingBusyDrainRef.current = true;
      }
      return;
    }
    if (
      !pendingBusyDrainRef.current ||
      busyDrainInFlightRef.current ||
      streaming ||
      streamingRef.current ||
      !sessionId ||
      queuedItems.length === 0
    ) {
      return;
    }
    const targetSid = sessionId;
    pendingBusyDrainRef.current = false;
    busyDrainInFlightRef.current = true;
    api(`/api/queue/${encodeURIComponent(targetSid)}/pop`, { method: "POST" })
      .then((qRes) => {
        if (activeSessionRef.current !== targetSid) {
          busyDrainInFlightRef.current = false;
          return;
        }
        const nextContent = qRes?.item?.content;
        if (nextContent) {
          setQueuedItems((prev) => prev.filter((it) => it.id !== qRes.item.id));
          toast("Sıradaki mesaj gönderiliyor.");
          setTimeout(() => {
            try {
              if (
                activeSessionRef.current === targetSid &&
                !compactingRef.current &&
                !modelLoadingRef.current &&
                !streamingRef.current
              ) {
                sendMessageRef.current?.(nextContent);
              } else {
                // Pop edilmiş mesajı düşürme: durum yeniden meşgulse aynı oturumun kuyruğuna geri ekle.
                api(`/api/queue/${encodeURIComponent(targetSid)}`, {
                  method: "POST",
                  body: JSON.stringify({ content: nextContent }),
                })
                  .then((re) => {
                    pendingBusyDrainRef.current = true;
                    if (activeSessionRef.current === targetSid && re?.item) {
                      setQueuedItems((prev) => [re.item, ...prev]);
                    }
                  })
                  .catch(() => {
                    if (activeSessionRef.current === targetSid) {
                      setInput((prev) => prev || nextContent);
                    }
                    toast("Mesaj gönderilemedi, metin kutusuna geri kondu.", "err");
                  });
              }
            } finally {
              busyDrainInFlightRef.current = false;
            }
          }, 120);
        } else {
          busyDrainInFlightRef.current = false;
        }
      })
      .catch(() => {
        busyDrainInFlightRef.current = false;
      });
  }, [compacting, modelLoading, streaming, sessionId, queuedItems.length, toast]);

}
