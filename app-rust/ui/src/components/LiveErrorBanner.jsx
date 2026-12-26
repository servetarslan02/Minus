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
      <div className="max-w-[760px] mx-auto px-3 py-2 rounded-2xl border border-rose-400/25 bg-gradient-to-r from-rose-950/75 via-rose-950/55 to-[#160b14]/75 backdrop-blur-xl text-rose-100 flex items-center justify-between gap-3 shadow-[0_8px_24px_-8px_rgba(244,63,94,0.35)]">
        <div className="flex items-center gap-2.5 min-w-0">
          <div className="w-6.5 h-6.5 rounded-lg bg-rose-500/20 border border-rose-400/30 flex items-center justify-center text-rose-300 shrink-0">
            <AlertOctagon className="w-3.5 h-3.5" />
          </div>
          <div className="min-w-0 text-[11.5px] leading-snug">
            <span className="font-semibold text-rose-200">{liveErr.source}</span>
            <span className="mx-1.5 text-rose-400/60">·</span>
            <span className="text-rose-100/85 truncate font-mono">{liveErr.title}</span>
          </div>
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={sendToAgent}
            data-testid="send-error-to-agent-btn"
            className="h-7 px-2.5 rounded-xl bg-rose-500/25 hover:bg-rose-500/35 border border-rose-400/35 text-[11px] font-semibold text-rose-50 inline-flex items-center gap-1.5 cursor-pointer transition"
          >
            <Send className="w-3 h-3" />
            <span>Ajana Gönder</span>
          </button>
          <button
            type="button"
            onClick={dismiss}
            className="w-7 h-7 rounded-xl hover:bg-white/10 text-rose-200/70 hover:text-white inline-flex items-center justify-center cursor-pointer transition"
            title="Kapat"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
}
