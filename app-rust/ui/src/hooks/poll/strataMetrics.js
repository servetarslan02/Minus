// Tek kaynak kuralı: Strata /metrics verisi geliyorsa istemci tarafında hiçbir tahmin/toplama/EMA yapılmaz.
export function applyStrataMetrics(t, d, setLiveMetrics) {
  const st = d.strata_turn;
  Object.assign(t, {
    readTarget: Number(st.new_prompt_tokens || 0),
    readDone: Number(st.read_done_tokens || 0),
    cached: Number(st.cached_tokens || 0),
    readSpeed: Number(st.read_tps || 0),
    writeSpeed: Number(st.write_tps || 0),
    readFromLogMetrics: true,
    writeFromLogMetrics: true,
    wasProcessing: !!d.is_processing,
  });
  setLiveMetrics({
    fromStrata: true,
    state: String(st.state || "idle"),
    promptTokens: Number(st.prompt_tokens || 0),
    outputTokens: Number(st.output_tokens || 0),
    cacheHitPct: Number(st.cache_hit_pct || 0),
    readTarget: t.readTarget,
    readDone: t.readDone,
    readRemaining: Number(st.read_remaining_tokens || 0),
    readPct: Number(st.read_pct || 0),
    readEtaSec: Number(st.read_eta_s || 0),
    cached: t.cached,
    readSpeed: t.readSpeed,
    writeSpeed: t.writeSpeed,
    decoded: Number(st.output_tokens || 0),
    reasonTokens: 0,
  });
}
