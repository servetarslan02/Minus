// Açık sohbetin bağlam doluluğu. Strata kesin sayıyı veriyorsa o, yoksa akış sürerken yalnız büyüyen tahmin.
export function trackContext({ activeSessionRef, streamingRef, setSessionCtxById }, d) {
  const sid = activeSessionRef?.current;
  if (!sid || !streamingRef.current) return;
  const exact = d.context_fill?.source === "strata-metrics" ? Number(d.context_fill.used || 0) : 0;
  if (exact > 0) {
    setSessionCtxById((prev) => (prev[sid] === exact ? prev : { ...prev, [sid]: exact }));
    return;
  }
  const past = Number(d.n_past || 0);
  const live = past > 0 ? past : Number(d.n_prompt_tokens || 0) + Number(d.n_decoded || 0);
  if (d.is_processing && live > 0) {
    setSessionCtxById((prev) => (live > (prev[sid] || 0) ? { ...prev, [sid]: live } : prev));
  }
}
