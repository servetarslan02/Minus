import { api } from '../../api.js';

// Soruyu iki modele sorar.
export function useRunCompare({
  prompt, running, abortRef, runIdRef, setRunning, setError, setResults, resolveOpt, targetA, targetB,
  setAsked, openRef,
}) {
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
  return { runCompare };
}
