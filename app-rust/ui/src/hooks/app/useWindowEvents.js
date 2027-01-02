import { useEffect } from 'react';

// Pencereden gelen tarayıcı, görsel ekleme ve bildirim olayları.
export function useWindowEvents({ setBrowserOpen, setBrowserRefreshTick, setAttachUrl, toast, inputRef }) {
  useEffect(() => {
    const onOpenBrowser = () => {
      setBrowserOpen(true);
      setBrowserRefreshTick((t) => t + 1);
    };
    const onAttachImage = (ev) => {
      const dataUrl = ev?.detail?.dataUrl;
      if (typeof dataUrl === "string" && dataUrl.startsWith("data:image/")) {
        setAttachUrl(dataUrl);
        toast(`3B açıdan fotoğraf sohbete eklendi${ev?.detail?.name ? `: ${ev.detail.name}` : "."}`);
        setTimeout(() => inputRef.current?.focus(), 40);
      }
    };
    window.addEventListener("minus:open-browser", onOpenBrowser);
    window.addEventListener("minus:attach-image", onAttachImage);
    const onToast = (e) => toast(e.detail?.message, e.detail?.kind);
    window.addEventListener("minus:toast", onToast);
    return () => {
      window.removeEventListener("minus:open-browser", onOpenBrowser);
      window.removeEventListener("minus:attach-image", onAttachImage);
      window.removeEventListener("minus:toast", onToast);
    };
  }, [toast]);
}
