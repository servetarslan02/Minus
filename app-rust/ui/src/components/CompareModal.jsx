import React, { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Columns2, Loader2, Play, Sparkles, X } from "lucide-react";
import { api } from "../api.js";
import { activeTitle } from "../utils/pickModels.js";
import { CopyBtn } from "./chat/ChatWidgets.jsx";
import MarkdownBlock from "./MarkdownBlock.jsx";
import { SPRING_SNAPPY } from "./MotionPrimitives.jsx";

export default function CompareModal({ open, onClose, activeModel, models = [], onOpenCloud, theme = "dark" }) {
  const [prompt, setPrompt] = useState("");
  const [cloudProviders, setCloudProviders] = useState([]);
  const [targetA, setTargetA] = useState("local");
  const [targetB, setTargetB] = useState("local");
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState([]);
  const [error, setError] = useState("");
  const [asked, setAsked] = useState([]);
  const [waited, setWaited] = useState(0);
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
      .catch((e) => {
        if (!cancelled) setError(`Bulut modelleri okunamadı: ${e.message}`);
      });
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

  useEffect(() => {
    if (!running) return undefined;
    const from = Date.now();
    setWaited(0);
    const t = setInterval(() => setWaited(Math.round((Date.now() - from) / 1000)), 1000);
    return () => clearInterval(t);
  }, [running]);

  const options = [
    { value: "local", label: activeTitle(models, activeModel) || "Yerel model", kind: "local", model: activeModel || "strata", provider_id: "" },
    ...cloudProviders.map((p) => ({
      value: `cloud:${p.id}`,
      label: `${p.name || p.provider}${p.model ? `, ${p.model}` : ""}`,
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
    const targets = [resolveOpt(targetA, "A"), resolveOpt(targetB, "B")];
    setAsked(targets);
    try {
      const res = await api("/api/chat/compare", {
        method: "POST",
        timeoutMs: 0,
        signal: controller.signal,
        body: JSON.stringify({
          prompt: clean,
          targets,
        }),
      });
      if (!openRef.current || runIdRef.current !== myRunId) return;
      if (Array.isArray(res?.results)) {
        setResults(res.results);
      }
      if (!res?.ok) {
        setError(res?.error || "Karşılaştırma yapılamadı.");
      }
    } catch (e) {
      if (e?.name === "AbortError" || !openRef.current || runIdRef.current !== myRunId) return;
      setError(e.message || "Minus'a ulaşılamadı.");
    } finally {
      if (runIdRef.current === myRunId) {
        setRunning(false);
        if (abortRef.current === controller) abortRef.current = null;
      }
    }
  };

  const done = results.filter((r) => r.ok);
  const fastest = done.length > 1 ? done.reduce((a, b) => (b.ms < a.ms ? b : a)).id : "";
  const columns = results.length ? results : running ? asked : [];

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
                Modelleri karşılaştır
              </div>
              <div className="text-[11px] text-[var(--text-muted)] mt-0.5 truncate">
                Aynı soruyu iki modele birden sor, yanıtları yan yana gör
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
              <span className="text-[12px] font-semibold text-[var(--info-text)]">
                Birinci model
              </span>
              <select
                value={targetA}
                disabled={running}
                onChange={(e) => setTargetA(e.target.value)}
                className="ui-input h-9 px-3 rounded-xl text-[12.5px] text-[var(--text-primary)] focus:outline-none transition"
              >
                {options.map((o) => (
                  <option key={o.value} value={o.value}>{o.label}</option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1.5 min-w-0">
              <span className="text-[12px] font-semibold text-[var(--accent-text)]">
                İkinci model
              </span>
              <select
                value={targetB}
                disabled={running}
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
              placeholder="İkisine de aynı soruyu sor…"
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
              <span>{running ? `Bekleniyor, ${waited} sn` : "Karşılaştır"}</span>
            </button>
          </div>
          {targetA === targetB && (
            <div className="flex flex-wrap items-center justify-between gap-2 text-[12px] text-[var(--text-secondary)] bg-[var(--bg-code)] border border-[var(--border-subtle)] px-3 py-2 rounded-xl">
              <span className="min-w-0 flex-1 basis-60">
                {cloudProviders.length === 0
                  ? "Karşılaştıracak ikinci model yok. Aynı anda tek yerel model çalışır; ikincisi için bulut modeli ekle ya da aynı modelin iki yanıtını karşılaştır."
                  : "İki tarafta da aynı model seçili, iki ayrı yanıtı karşılaştırılır."}
              </span>
              {cloudProviders.length === 0 && onOpenCloud && (
                <button type="button" onClick={onOpenCloud} className="glass-btn h-8 px-3 rounded-xl text-[12px] font-medium text-[var(--text-primary)] cursor-pointer shrink-0">
                  Bulut modeli ekle
                </button>
              )}
            </div>
          )}
          {error && (
            <div role="alert" className="text-[12px] text-[var(--danger-text)] bg-[var(--danger-soft)] border border-[var(--danger-border)] px-3 py-2 rounded-xl">
              {error}
            </div>
          )}
        </div>

        {/* Sonuç Alanı — 20px yatay hiza, eşit 2 kolonlu kart ızgarası */}
        <div className="flex-1 overflow-y-auto p-5 grid grid-cols-1 md:grid-cols-2 gap-4">
          {columns.length === 0 ? (
            <div className="md:col-span-2 py-14 text-center flex flex-col items-center justify-center gap-2.5">
              <div className="w-11 h-11 rounded-2xl bg-[var(--accent-soft)] border border-[var(--accent-border)] flex items-center justify-center text-[var(--accent-text)]">
                <Sparkles className="w-5 h-5" />
              </div>
              <div className="text-[13px] font-medium text-[var(--text-primary)]">
                Karşılaştırmaya hazır
              </div>
              <div className="text-[11.5px] text-[var(--text-muted)] max-w-[420px]">
                Sorunu yazıp Karşılaştır&apos;a bas; iki yanıt burada yan yana görünür.
              </div>
            </div>
          ) : (
            columns.map((r, ri) => (
              <div
                key={r.id}
                data-testid={`compare-card-${r.id}`}
                className="rounded-2xl border border-[var(--border)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3 min-w-0"
              >
                <div className="flex items-center justify-between gap-2 pb-2.5 border-b border-[var(--border-subtle)] text-xs font-mono">
                  <span className={`font-semibold truncate ${ri === 0 ? "text-[var(--info-text)]" : "text-[var(--accent-text)]"}`}>
                    {r.label}
                  </span>
                  <span className="flex items-center gap-1.5 shrink-0">
                    {r.id === fastest && <span className="px-2 py-0.5 rounded-lg border text-[11px] font-sans font-medium bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]">Daha hızlı</span>}
                    {"ok" in r && (
                      <span
                        className={`px-2 py-0.5 rounded-lg border text-[11px] tabular ${
                          r.ok
                            ? "bg-[var(--success-soft)] border-[var(--success-border)] text-[var(--success-text)]"
                            : "bg-[var(--danger-soft)] border-[var(--danger-border)] text-[var(--danger-text)]"
                        }`}
                      >
                        {r.ok ? `${(r.ms / 1000).toLocaleString("tr-TR", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} sn` : "Yanıt yok"}
                      </span>
                    )}
                    {r.ok && r.text && <CopyBtn text={r.text} />}
                  </span>
                </div>
                {!("ok" in r) ? (
                  <div className="flex items-center gap-2 text-[12.5px] text-[var(--text-muted)]"><Loader2 className="w-3.5 h-3.5 animate-spin" /> Yanıt bekleniyor</div>
                ) : r.ok ? (
                  <div className="text-[13px] leading-relaxed text-[var(--text-primary)] min-w-0">
                    <MarkdownBlock content={r.text || "Boş yanıt geldi."} theme={theme} />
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
