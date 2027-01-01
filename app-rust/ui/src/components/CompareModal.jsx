import React, { useEffect, useRef, useState } from "react";
import { Cloud, Cpu, X } from "lucide-react";
import { api } from "../api.js";
import MarkdownBlock from "./MarkdownBlock.jsx";
import Modal from "./Modal.jsx";
import { PanelButton } from "./SidePanel.jsx";
import { CopyButton, Notice } from "./settings/kit.jsx";
import { activeTitle } from "../utils/pickModels.js";
import { Button } from "./ui.jsx";

export default function CompareModal({ open, onClose, activeModel, models = [], onOpenCloud, theme = "dark" }) {
  const [prompt, setPrompt] = useState("");
  const [cloudProviders, setCloudProviders] = useState([]);
  const [targetA, setTargetA] = useState("local");
  const [targetB, setTargetB] = useState("local");
  const [running, setRunning] = useState(false);
  const [results, setResults] = useState([]);
  const [error, setError] = useState("");
  const [asked, setAsked] = useState(null);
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

  const sides = [["Birinci model", targetA, setTargetA], ["İkinci model", targetB, setTargetB]];
  const done = results.filter((r) => r.ok);
  const fastest = done.length > 1 ? done.reduce((a, b) => (b.ms < a.ms ? b : a)).id : "";
  const columns = results.length ? results : running ? asked : [];
  return (
    <Modal open={open} onClose={onClose} label="Modelleri karşılaştır" testId="compare-modal" className="modal-wide">
      <header className="modal-head">
        <h3>Modelleri karşılaştır</h3>
        <PanelButton icon={X} label="Kapat" onClick={onClose} />
      </header>
      <form className="cmp-form" onSubmit={(e) => { e.preventDefault(); runCompare(); }}>
        {sides.map(([name, value, set]) => {
          const Icon = value === "local" ? Cpu : Cloud;
          return (
            <label key={name} className="cmp-pick">
              <span><Icon className="w-3.5 h-3.5" aria-hidden="true" /> {name}</span>
              <select value={value} disabled={running} onChange={(e) => set(e.target.value)} className="ui-input">
                {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
              </select>
            </label>
          );
        })}
        <div className="cmp-ask">
          <textarea autoFocus rows={2} value={prompt} aria-label="İki modele de sorulacak" onChange={(e) => setPrompt(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); runCompare(); } }} placeholder="İkisine de aynı soruyu sor" className="ui-input" data-testid="compare-prompt-input" />
          <Button type="submit" size="md" variant="primary" disabled={running || !prompt.trim()} data-testid="compare-run-btn">{running ? `Bekleniyor, ${waited} sn` : "Karşılaştır"}</Button>
        </div>
        {targetA === targetB && (
          <div className="cmp-note">
            <Notice action={cloudProviders.length === 0 && onOpenCloud && <Button onClick={onOpenCloud}>Bulut modeli ekle</Button>}>
              {cloudProviders.length === 0 ? "Karşılaştıracak ikinci model yok. Aynı anda tek yerel model çalışır; ikincisi için bulut modeli ekle ya da aynı modelin iki yanıtını karşılaştır." : "İki tarafta da aynı model seçili, iki ayrı yanıtı karşılaştırılır."}
            </Notice>
          </div>
        )}
        {error && <p role="alert" className="cmp-note text-[var(--danger-text)]">{error}</p>}
      </form>
      <div className="cmp-answers" aria-live="polite">
        {columns.length === 0 && <p className="cmp-empty">Yanıtlar burada yan yana görünür.</p>}
        {columns.map((r) => (
          <section key={r.id} data-testid={`compare-card-${r.id}`}>
            <header>
              <h4 title={r.label}>{r.label}</h4>
              {r.id === fastest && <span className="set-tag" data-tone="good">Daha hızlı</span>}
              {"ok" in r && <span className="tabular" data-bad={!r.ok || undefined}>{r.ok ? `${(r.ms / 1000).toLocaleString("tr-TR", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} sn` : "Yanıt yok"}</span>}
              {r.ok && r.text && <CopyButton text={r.text} label="Yanıtı kopyala" />}
            </header>
            {!("ok" in r) ? <p className="text-[var(--text-muted)]">Yanıt bekleniyor</p> : r.ok ? <MarkdownBlock content={r.text || "Boş yanıt geldi."} theme={theme} /> : <p className="whitespace-pre-wrap break-words text-[var(--danger-text)]">{r.error}</p>}
          </section>
        ))}
      </div>
    </Modal>
  );
}
