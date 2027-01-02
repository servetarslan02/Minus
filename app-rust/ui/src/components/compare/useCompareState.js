import { useState, useRef, useEffect } from 'react';
import { api } from '../../api.js';
import { activeTitle } from '../../utils/engine/pickModels.js';

// Karşılaştırma penceresinin durumu ve açılış kapanış işleri.
export function useCompareState({ open, onClose, models, activeModel }) {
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
  return {
    options, prompt, running, abortRef, runIdRef, setRunning, setError, setResults, targetA, targetB,
    setAsked, openRef, results, asked, setTargetA, setTargetB, setPrompt, waited, cloudProviders, error,
  };
}
