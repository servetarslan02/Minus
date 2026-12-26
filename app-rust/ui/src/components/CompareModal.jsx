import React, { useEffect, useState } from "react";
import { Columns2, Loader2, Play, Sparkles, X } from "lucide-react";
import { api } from "../api.js";
import MarkdownBlock from "./MarkdownBlock.jsx";

export default function CompareModal({ open, onClose, activeModel, theme = "dark" }) {
  const [prompt, setPrompt] = useState("");
  const [cloudProviders, setCloudProviders] = useState([]);
  const [targetA, setTargetA] = useState("local");
  const [targetB, setTargetB] = useState("local");
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState([]);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    api("/api/cloud/providers")
      .then((res) => {
        const list = Array.isArray(res?.providers) ? res.providers : [];
        setCloudProviders(list);
        if (list.length > 0 && targetB === "local") {
          setTargetB(`cloud:${list[0].id}`);
        }
      })
      .catch(() => {});
  }, [open]);

  if (!open) return null;

  const options = [
    { value: "local", label: `Yerel: ${activeModel || "Strata"}`, kind: "local", model: activeModel || "strata", provider_id: "" },
    ...cloudProviders.map((p) => ({
      value: `cloud:${p.id}`,
      label: `Bulut: ${p.name || p.kind} (${p.model || "varsayılan"})`,
      kind: "cloud",
      model: p.model || "",
      provider_id: p.id,
    })),
  ];

  const resolveOpt = (val, id) => {
    const found = options.find((o) => o.value === val) || options[0];
    return {
      id,
      label: found.label,
      kind: found.kind,
      model: found.model,
      provider_id: found.provider_id,
    };
  };

  const runCompare = async () => {
    const clean = prompt.trim();
    if (!clean || running) return;
    setRunning(true);
    setError("");
    setResults([]);
    try {
      const res = await api("/api/chat/compare", {
        method: "POST",
        body: JSON.stringify({
          prompt: clean,
          targets: [resolveOpt(targetA, "A"), resolveOpt(targetB, "B")],
        }),
      });
      if (res?.ok && Array.isArray(res.results)) {
        setResults(res.results);
      } else {
        setError(res?.error || "Karşılaştırma başarısız.");
      }
    } catch (e) {
      setError(e.message || "Bağlantı hatası.");
    } finally {
      setRunning(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-[90] bg-black/70 backdrop-blur-sm flex items-center justify-center p-4"
      data-testid="compare-modal"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full max-w-[1060px] max-h-[88vh] rounded-3xl border border-white/[0.1] bg-gradient-to-b from-[#10172a]/98 to-[#090d19]/98 backdrop-blur-2xl flex flex-col overflow-hidden shadow-[0_24px_80px_rgba(0,0,0,0.65)]">
        <div className="px-5 py-3.5 border-b border-white/[0.07] bg-white/[0.02] flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="w-7 h-7 rounded-xl bg-sky-500/15 border border-sky-400/30 flex items-center justify-center text-sky-300">
              <Columns2 className="w-4 h-4" />
            </div>
            <div>
              <div className="text-[13.5px] font-semibold text-slate-100 leading-tight">
                Yan Yana Model Karşılaştırma (Arena)
              </div>
              <div className="text-[10.5px] text-slate-400">
                Aynı istemi yerel ve bulut modellere paralel gönderip kıyasla
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="w-8 h-8 rounded-xl hover:bg-white/[0.08] text-slate-400 hover:text-white inline-flex items-center justify-center cursor-pointer transition"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 border-b border-white/[0.06] bg-white/[0.015] space-y-3">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-mono text-[10px] uppercase tracking-wider text-sky-300/80">Model A</span>
              <select
                value={targetA}
                onChange={(e) => setTargetA(e.target.value)}
                className="h-9 px-3 rounded-xl bg-[#0a0f1d] border border-white/[0.1] focus:border-sky-400/50 text-xs text-slate-100 focus:outline-none transition"
              >
                {options.map((o) => (
                  <option key={o.value} value={o.value}>{o.label}</option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-mono text-[10px] uppercase tracking-wider text-violet-300/80">Model B</span>
              <select
                value={targetB}
                onChange={(e) => setTargetB(e.target.value)}
                className="h-9 px-3 rounded-xl bg-[#0a0f1d] border border-white/[0.1] focus:border-violet-400/50 text-xs text-slate-100 focus:outline-none transition"
              >
                {options.map((o) => (
                  <option key={o.value} value={o.value}>{o.label}</option>
                ))}
              </select>
            </label>
          </div>
          <div className="flex items-center gap-2">
            <input
              type="text"
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  runCompare();
                }
              }}
              placeholder="İki modele aynı anda göndermek istediğin istemi yaz…"
              className="flex-1 h-10 px-3.5 rounded-xl bg-[#0a0f1d] border border-white/[0.1] text-xs text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-sky-400/60 transition"
              data-testid="compare-prompt-input"
            />
            <button
              type="button"
              disabled={running || !prompt.trim()}
              onClick={runCompare}
              data-testid="compare-run-btn"
              className="h-10 px-4 rounded-xl bg-gradient-to-r from-sky-500 to-indigo-500 hover:from-sky-400 hover:to-indigo-400 text-white text-xs font-semibold inline-flex items-center gap-1.5 disabled:opacity-45 cursor-pointer shadow-[0_6px_20px_-6px_rgba(56,189,248,0.6)] transition"
            >
              {running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Play className="w-3.5 h-3.5" />}
              <span>Karşılaştır</span>
            </button>
          </div>
          {error && <div className="text-xs text-rose-400 font-mono">{error}</div>}
        </div>

        <div className="flex-1 overflow-y-auto p-4 grid grid-cols-1 md:grid-cols-2 gap-4">
          {results.length === 0 ? (
            <div className="md:col-span-2 py-14 text-center text-xs text-slate-400 flex flex-col items-center gap-2.5">
              <div className="w-10 h-10 rounded-2xl bg-sky-500/10 border border-sky-400/20 flex items-center justify-center text-sky-300">
                <Sparkles className="w-5 h-5" />
              </div>
              <span>İstemini yazıp Karşılaştır&apos;a tıkladığında iki modelin yanıtı burada yan yana görünür.</span>
            </div>
          ) : (
            results.map((r, ri) => (
              <div
                key={r.id}
                data-testid={`compare-card-${r.id}`}
                className="rounded-2xl border border-white/[0.08] bg-white/[0.025] p-4 flex flex-col gap-3 shadow-inner"
              >
                <div className="flex items-center justify-between gap-2 pb-2.5 border-b border-white/[0.07] text-xs font-mono">
                  <span className={`font-semibold truncate ${ri === 0 ? "text-sky-300" : "text-violet-300"}`}>
                    {r.label}
                  </span>
                  <span className="px-2 py-0.5 rounded-md bg-white/[0.05] border border-white/[0.07] text-[10px] text-slate-300 shrink-0">
                    {r.ms} ms · {r.ok ? "OK" : "Hata"}
                  </span>
                </div>
                {r.ok ? (
                  <div className="text-xs leading-relaxed text-slate-200">
                    <MarkdownBlock content={r.text || "(boş yanıt)"} theme={theme} />
                  </div>
                ) : (
                  <div className="text-xs font-mono text-rose-300 whitespace-pre-wrap">{r.error}</div>
                )}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
