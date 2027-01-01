import React, { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { api } from "../api.js";
import MarkdownBlock from "./MarkdownBlock.jsx";
import Modal from "./Modal.jsx";
import { PanelButton } from "./SidePanel.jsx";
import { Button } from "./ui.jsx";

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

  const sides = [["Birinci", targetA, setTargetA], ["İkinci", targetB, setTargetB]];
  return (
    <Modal open={open} onClose={onClose} label="Modelleri karşılaştır" testId="compare-modal" className="modal-wide">
      <header className="modal-head">
        <h3>Modelleri karşılaştır</h3>
        <PanelButton icon={X} label="Kapat" onClick={onClose} />
      </header>
      <form className="flex flex-col gap-3 px-5 pb-4" onSubmit={(e) => { e.preventDefault(); if (prompt.trim() && !running) runCompare(); }}>
        <div className="grid grid-cols-2 gap-3">
          {sides.map(([name, value, set]) => (
            <select key={name} aria-label={`${name} model`} value={value} onChange={(e) => set(e.target.value)} className="ui-input !h-9 !py-0">
              {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
            </select>
          ))}
        </div>
        <div className="flex gap-2">
          <input autoFocus value={prompt} aria-label="İki modele de sorulacak" onChange={(e) => setPrompt(e.target.value)} placeholder="İkisine de sor" className="ui-input !h-9 min-w-0 flex-1" data-testid="compare-prompt-input" />
          <Button type="submit" size="md" variant="primary" disabled={running || !prompt.trim()} data-testid="compare-run-btn">{running ? "Bekleniyor" : "Karşılaştır"}</Button>
        </div>
        {error && <p role="alert" className="text-[12.5px] text-[var(--danger-text)]">{error}</p>}
      </form>
      <div className="grid min-h-[260px] flex-1 grid-cols-1 overflow-y-auto border-t border-[var(--border)] sm:grid-cols-2 sm:divide-x sm:divide-[var(--border)]">
        {results.length === 0 && <p className="m-auto p-8 text-center text-[var(--text-muted)] sm:col-span-2">Yanıtlar burada yan yana görünür.</p>}
        {results.map((r) => (
          <section key={r.id} data-testid={`compare-card-${r.id}`} className="min-w-0 p-5">
            <div className="flex items-baseline justify-between gap-3 pb-3">
              <h4 className="truncate font-medium">{r.label}</h4>
              <span className={`tabular shrink-0 text-[12px] ${r.ok ? "text-[var(--text-muted)]" : "text-[var(--danger-text)]"}`}>{r.ok ? `${(r.ms / 1000).toFixed(1)} sn` : "Hata"}</span>
            </div>
            {r.ok ? <MarkdownBlock content={r.text || "Boş yanıt geldi."} theme={theme} /> : <p className="whitespace-pre-wrap break-words text-[12.5px] text-[var(--danger-text)]">{r.error}</p>}
          </section>
        ))}
      </div>
    </Modal>
  );
}
