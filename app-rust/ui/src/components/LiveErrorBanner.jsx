import React, { useEffect, useRef, useState } from "react";
import { AlertOctagon, Send, X } from "lucide-react";

export default function LiveErrorBanner({ slots, onSendErrorToAgent }) {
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
        source: d.source || "Tarayıcı / Konsol",
        title: d.title || "Canlı Hata Yakalandı",
        message: String(d.message),
      });
    };
    window.addEventListener("minus:live-error", onLiveErr);
    return () => window.removeEventListener("minus:live-error", onLiveErr);
  }, []);

  useEffect(() => {
    const jobs = Array.isArray(slots?.bg_jobs) ? slots.bg_jobs : [];
    const failed = jobs.find(
      (j) =>
        (j.status === "failed" || j.status === "error" || (typeof j.exit_code === "number" && j.exit_code !== 0)) &&
        !dismissedIdsRef.current.has(`job:${j.job_id || j.id}`)
    );
    if (failed) {
      const id = `job:${failed.job_id || failed.id}`;
      setLiveErr({
        id,
        source: `Arka Plan İşi (${failed.job_id || failed.id})`,
        title: `Komut hata kodu ${failed.exit_code ?? "?"} ile sonlandı`,
        message: String(failed.stderr || failed.tail || failed.command || "Çıktı yok").slice(-1500),
      });
    }
  }, [slots]);

  if (!liveErr) return null;

  const dismiss = () => {
    dismissedIdsRef.current.add(liveErr.id);
    setLiveErr(null);
  };

  const sendToAgent = () => {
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

  return (
    <div className="px-4 pt-2.5 shrink-0 z-20" data-testid="live-error-banner">
      <div className="max-w-[760px] mx-auto px-3.5 py-2 rounded-xl border border-rose-500/35 bg-rose-950/55 text-rose-100 flex items-center justify-between gap-3 shadow-md">
        <div className="flex items-center gap-2 min-w-0">
          <AlertOctagon className="w-4 h-4 text-rose-400 shrink-0" />
          <div className="min-w-0 text-xs">
            <span className="font-semibold text-rose-200">{liveErr.source}:</span>{" "}
            <span className="text-rose-100/90 truncate">{liveErr.title}</span>
          </div>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={sendToAgent}
            data-testid="send-error-to-agent-btn"
            className="px-2.5 py-1 rounded-lg bg-rose-500/25 hover:bg-rose-500/40 border border-rose-400/40 text-[11px] font-semibold text-rose-100 inline-flex items-center gap-1 cursor-pointer transition"
          >
            <Send className="w-3 h-3" />
            <span>Hatayı Ajana Gönder</span>
          </button>
          <button
            type="button"
            onClick={dismiss}
            className="p-1 rounded-lg hover:bg-white/10 text-rose-200/70 hover:text-white cursor-pointer"
            title="Kapat"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
}
