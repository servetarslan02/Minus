import React, { useEffect, useRef, useState } from "react";
import { AlertOctagon, X } from "lucide-react";
import { PanelButton } from "./SidePanel.jsx";
import { Button } from "./ui.jsx";

// Kaynak adları tarayıcıdan gelir; ekranda ne olduğu yazar.
const SOURCES = { ErrorBoundary: "Ekran", "window.error": "Arayüz", unhandledrejection: "Arayüz", browser: "Tarayıcı" };

export default function LiveErrorBanner({ onSendErrorToAgent }) {
  const [liveErr, setLiveErr] = useState(null);
  const dismissedIdsRef = useRef(new Set());

  useEffect(() => {
    const onLiveErr = (ev) => {
      const d = ev?.detail;
      if (!d || !d.message) return;
      const key = d.id || `${d.source || "browser"}:${String(d.message).slice(0, 80)}`;
      if (dismissedIdsRef.current.has(key)) return;
      setLiveErr({
        id: key,
        source: d.source || "Tarayıcı",
        title: d.title || "Sayfada hata oluştu",
        message: String(d.message),
      });
    };
    window.addEventListener("minus:live-error", onLiveErr);
    return () => window.removeEventListener("minus:live-error", onLiveErr);
  }, []);

  const dismiss = () => {
    if (!liveErr) return;
    dismissedIdsRef.current.add(liveErr.id);
    setLiveErr(null);
  };

  const sendToAgent = () => {
    if (!liveErr) return;
    const report = [
      "[CANLI HATA RAPORU]",
      `Kaynak: ${liveErr.source}`,
      `Özet: ${liveErr.title}`,
      "```",
      liveErr.message,
      "```",
      "Bu hatayı inceleyip kök nedenini bul ve düzelt.",
    ].join("\n");
    onSendErrorToAgent(report);
    dismiss();
  };

  if (!liveErr) return null;
  return (
    <div role="alert" data-testid="live-error-banner" className="top-alert" data-tone="danger">
      <AlertOctagon className="w-4 h-4 shrink-0" aria-hidden="true" />
      <span className="min-w-0 flex-1 truncate" title={liveErr.message}><strong>{SOURCES[liveErr.source] || liveErr.source}:</strong> {liveErr.title === "Sayfada hata oluştu" ? liveErr.message : liveErr.title}</span>
      <Button size="xs" variant="danger" data-testid="send-error-to-agent-btn" onClick={sendToAgent}>Minus'a düzelttir</Button>
      <PanelButton icon={X} label="Kapat" iconClassName="!w-3.5 !h-3.5" onClick={dismiss} />
    </div>
  );
}
