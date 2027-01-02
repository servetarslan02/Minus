// Yoklama yanıtı ekranda gösterilen hiçbir şeyi değiştirmiyorsa eski nesne korunur; ekran boşuna çizilmez.
const FIELDS = [
  "is_processing", "phase", "n_ctx", "n_past", "n_prompt_tokens", "n_prompt_tokens_cache", "n_prompt_tokens_processed",
  "n_decoded", "bg_jobs_running", "bg_recall_seq",
];
const NESTED = {
  context_fill: ["source", "state", "used", "max_context", "pct", "cached", "reading", "answer"],
  strata_turn: ["state", "read_done_tokens", "read_eta_s", "output_tokens", "read_tps", "write_tps"],
  strata_live: ["prompt_done"],
  strata_last: ["hit_rate"],
};

export function sameSlots(prev, d) {
  if (!prev || FIELDS.some((f) => prev[f] !== d[f])) return false;
  const nestedDiffers = Object.entries(NESTED).some(([key, fields]) => fields.some((f) => prev[key]?.[f] !== d[key]?.[f]));
  return !nestedDiffers && JSON.stringify(prev.bg_jobs || []) === JSON.stringify(d.bg_jobs || []);
}
