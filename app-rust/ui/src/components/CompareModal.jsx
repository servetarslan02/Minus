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
      <div className="glass-panel w-full max-w-[1060px] max-h-[88vh] rounded-2xl border border-[var(--border-strong)] flex flex-col overflow-hidden shadow-2xl">
        <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Columns2 className="w-4 h-4 text-[var(--accent-text)]" />
            <span className="text-sm font-semibold text-[var(--text-primary)]">
              Yan Yana Model Karşılaştırma (Arena)
            </span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-4 border-b border-[var(--border-subtle)] space-y-3">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-mono text-[10.5px] uppercase text-[var(--text-muted)]">Model A</span>
              <select
                value={targetA}
                onChange={(e) => setTargetA(e.target.value)}
                className="h-9 px-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border)] text-xs text-[var(--text-primary)]"
              >
                {options.map((o) => (
                  <option key={o.value} value={o.value}>{o.label}</option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1 text-xs">
              <span className="font-mono text-[10.5px] uppercase text-[var(--text-muted)]">Model B</span>
              <select
                value={targetB}
                onChange={(e) => setTargetB(e.target.value)}
                className="h-9 px-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border)] text-xs text-[var(--text-primary)]"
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
              className="flex-1 h-10 px-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border)] text-xs text-[var(--text-primary)] focus:outline-none focus:border-[var(--accent)]"
              data-testid="compare-prompt-input"
            />
            <button
              type="button"
              disabled={running || !prompt.trim()}
              onClick={runCompare}
              data-testid="compare-run-btn"
              className="h-10 px-4 rounded-xl bg-[var(--accent)] text-white text-xs font-semibold inline-flex items-center gap-1.5 disabled:opacity-50 cursor-pointer"
            >
              {running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Play className="w-3.5 h-3.5" />}
              <span>Karşılaştır</span>
            </button>
          </div>
          {error && <div className="text-xs text-rose-400 font-mono">{error}</div>}
        </div>

        <div className="flex-1 overflow-y-auto p-4 grid grid-cols-1 md:grid-cols-2 gap-4">
          {results.length === 0 ? (
            <div className="md:col-span-2 py-12 text-center text-xs text-[var(--text-muted)] flex flex-col items-center gap-2">
              <Sparkles className="w-5 h-5 text-[var(--accent-text)] opacity-70" />
              <span>İstemini yazıp Karşılaştır&apos;a tıkladığında iki modelin yanıtı burada yan yana görünür.</span>
            </div>
          ) : (
            results.map((r) => (
              <div
                key={r.id}
                data-testid={`compare-card-${r.id}`}
                className="rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-canvas)]/80 p-3.5 flex flex-col gap-2.5"
              >
                <div className="flex items-center justify-between gap-2 pb-2 border-b border-[var(--border-subtle)] text-xs font-mono">
                  <span className="font-semibold text-[var(--accent-text)] truncate">{r.label}</span>
                  <span className="text-[10.5px] text-[var(--text-muted)] shrink-0">
                    {r.ms} ms · {r.ok ? "OK" : "Hata"}
                  </span>
                </div>
                {r.ok ? (
                  <div className="text-xs leading-relaxed">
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
