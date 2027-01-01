import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Columns2, Loader2, Play, Sparkles, X } from "lucide-react";
import { api } from "../api.js";
import MarkdownBlock from "./MarkdownBlock.jsx";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

export default function CompareModal({ open, onClose, activeModel, theme = "dark" }) {
  const [prompt, setPrompt] = useState("");
  const [cloudProviders, setCloudProviders] = useState([]);
  const [targetA, setTargetA] = useState("local");
  const [targetB, setTargetB] = useState("local");
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState([]);
  const [error, setError] = useState("");
  const runIdRef = useRef(0);
  const openRef = useRef(open);
  const abortRef = useRef(null);
  openRef.current = open;

  useEffect(() => {
    if (!open && abortRef.current) {
      abortRef.current.abort();
      abortRef.current = null;
    }
    return () => {
      if (abortRef.current) {
        abortRef.current.abort();
        abortRef.current = null;
      }
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    api("/api/cloud/providers")
      .then((res) => {
        if (cancelled) return;
        const list = Array.isArray(res?.providers) ? res.providers : [];
        const usable = list.filter((p) => p && p.enabled && p.has_key);
        setCloudProviders(usable);
        setTargetB((prev) => {
          if (prev === "local" && usable.length > 0) {
            return `cloud:${usable[0].id}`;
          }
          if (prev.startsWith("cloud:") && !usable.some((p) => `cloud:${p.id}` === prev)) {
            return usable.length > 0 ? `cloud:${usable[0].id}` : "local";
          }
          return prev;
        });
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        e.stopImmediatePropagation?.();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open, onClose]);


  const options = [
    { value: "local", label: `Yerel: ${activeModel || "Strata"}`, kind: "local", model: activeModel || "strata", provider_id: "" },
    ...cloudProviders.map((p) => ({
      value: `cloud:${p.id}`,
      label: `Bulut: ${p.name || p.provider} (${p.model || "varsayılan"})`,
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
    if (abortRef.current) abortRef.current.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    const myRunId = ++runIdRef.current;
    setRunning(true);
    setError("");
    setResults([]);
    try {
      const res = await api("/api/chat/compare", {
        method: "POST",
        timeoutMs: 0,
        signal: controller.signal,
        body: JSON.stringify({
          prompt: clean,
          targets: [resolveOpt(targetA, "A"), resolveOpt(targetB, "B")],
        }),
      });
      if (!openRef.current || runIdRef.current !== myRunId) return;
      if (Array.isArray(res?.results)) {
        setResults(res.results);
      }
      if (!res?.ok) {
        setError(res?.error || "Karşılaştırma başarısız.");
      }
    } catch (e) {
      if (e?.name === "AbortError" || !openRef.current || runIdRef.current !== myRunId) return;
      setError(e.message || "Bağlantı hatası.");
    } finally {
      if (runIdRef.current === myRunId) {
        setRunning(false);
        if (abortRef.current === controller) abortRef.current = null;
      }
    }
  };

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          key="compare-modal-backdrop"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16 }}
          className="fixed inset-0 z-[90] bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
          data-testid="compare-modal"
          onClick={(e) => {
            if (e.target === e.currentTarget) onClose();
          }}
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label="Model Karşılaştırma"
            initial={{ opacity: 0, scale: 0.96, y: 10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.975, y: 6 }}
            transition={SPRING_SNAPPY}
            className="glass-panel w-full max-w-[1040px] max-h-[88vh] rounded-3xl border border-[var(--border)] bg-[var(--bg-canvas)] flex flex-col overflow-hidden"
          >
        {/* Başlık — sol ikon (32px) ve sağ kapatma butonu (32px) tam simetrik, 20px yatay hiza */}
        <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] bg-[var(--bg-sidebar)]/60 flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-8 h-8 rounded-xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)] shrink-0">
              <Columns2 className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <div className="text-[13.5px] font-semibold tracking-[-0.01em] text-[var(--text-primary)] leading-tight truncate">
                Yan Yana Model Karşılaştırma (Arena)
              </div>
              <div className="text-[11px] text-[var(--text-muted)] mt-0.5 truncate">
                Aynı istemi yerel ve bulut modellere paralel gönderip kıyasla
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="w-8 h-8 rounded-xl hover:bg-[var(--bg-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center justify-center cursor-pointer transition shrink-0"
            title="Kapat (Esc)"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Kontrol Alanı — 20px yatay hiza, eşit 2 sütunlu model seçici */}
        <div className="px-5 py-4 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)]/45 space-y-3 shrink-0">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
            <label className="flex flex-col gap-1.5 min-w-0">
              <span className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--info-text)]">
                Model A
              </span>
              <select
                value={targetA}
                onChange={(e) => setTargetA(e.target.value)}
                className="ui-input h-9 px-3 rounded-xl text-[12.5px] text-[var(--text-primary)] focus:outline-none transition"
              >
                {options.map((o) => (
                  <option key={o.value} value={o.value}>{o.label}</option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1.5 min-w-0">
              <span className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--accent-text)]">
                Model B
              </span>
              <select
                value={targetB}
                onChange={(e) => setTargetB(e.target.value)}
                className="ui-input h-9 px-3 rounded-xl text-[12.5px] text-[var(--text-primary)] focus:outline-none transition"
              >
                {options.map((o) => (
                  <option key={o.value} value={o.value}>{o.label}</option>
                ))}
              </select>
            </label>
          </div>
          <div className="flex items-center gap-2.5">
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
              className="ui-input flex-1 h-10 px-3.5 rounded-xl text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none transition"
              data-testid="compare-prompt-input"
            />
            <button
              type="button"
              disabled={running || !prompt.trim()}
              onClick={runCompare}
              data-testid="compare-run-btn"
              style={{ background: "var(--accent)", color: "var(--accent-fg)" }}
              className="h-10 px-4 rounded-xl hover:brightness-110 text-[12.5px] font-semibold inline-flex items-center gap-1.5 disabled:opacity-40 cursor-pointer shrink-0 transition"
            >
              {running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Play className="w-3.5 h-3.5" />}
              <span>Karşılaştır</span>
            </button>
          </div>
          {error && (
            <div className="text-[11.5px] font-mono text-[var(--danger-text)] bg-[var(--danger-soft)] border border-[var(--danger-border)] px-3 py-2 rounded-xl">
              {error}
            </div>
          )}
        </div>

        {/* Sonuç Alanı — 20px yatay hiza, eşit 2 kolonlu kart ızgarası */}
        <div className="flex-1 overflow-y-auto p-5 grid grid-cols-1 md:grid-cols-2 gap-4">
          {results.length === 0 ? (
            <div className="md:col-span-2 py-14 text-center flex flex-col items-center justify-center gap-2.5">
              <div className="w-11 h-11 rounded-2xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
                <Sparkles className="w-5 h-5" />
              </div>
              <div className="text-[13px] font-medium text-[var(--text-primary)]">
                Paralel kıyaslamaya hazır
              </div>
              <div className="text-[11.5px] text-[var(--text-muted)] max-w-[420px]">
                İstemini yazıp Karşılaştır&apos;a tıkladığında iki modelin yanıtı burada eşit sütunlarda yan yana görünür.
              </div>
            </div>
          ) : (
            results.map((r, ri) => (
              <div
                key={r.id}
                data-testid={`compare-card-${r.id}`}
                className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3 min-w-0"
              >
                <div className="flex items-center justify-between gap-2 pb-2.5 border-b border-[var(--border-subtle)] text-xs font-mono">
                  <span className={`font-semibold truncate ${ri === 0 ? "text-[var(--info-text)]" : "text-[var(--accent-text)]"}`}>
                    {r.label}
                  </span>
                  <span
                    className={`px-2 py-0.5 rounded-lg border text-[10.5px] tabular shrink-0 ${
                      r.ok
                        ? "bg-[var(--success-soft)] border-[var(--success-border)] text-[var(--success-text)]"
                        : "bg-[var(--danger-soft)] border-[var(--danger-border)] text-[var(--danger-text)]"
                    }`}
                  >
                    {r.ms} ms · {r.ok ? "OK" : "Hata"}
                  </span>
                </div>
                {r.ok ? (
                  <div className="text-[13px] leading-relaxed text-[var(--text-primary)] min-w-0">
                    <MarkdownBlock content={r.text || "(boş yanıt)"} theme={theme} />
                  </div>
                ) : (
                  <div className="text-xs font-mono text-[var(--danger-text)] whitespace-pre-wrap">{r.error}</div>
                )}
              </div>
            ))
          )}
        </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
