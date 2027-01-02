// Strata dışı motorlar: hız, motorun günlüğünden, Prometheus sayaçlarından ya da iki yoklama arasından hesaplanır.
const smooth = (old, now, keep) => (old > 0 ? old * keep + now * (1 - keep) : now);

/** İşlem sürerken okunacak ve okunan jeton sayıları. */
function trackRead(t, d, slotSampleRef, { promptTotal, cached, proc }) {
  if (d.is_processing) {
    if (!t.wasProcessing) {
      Object.assign(t, { readTarget: 0, readDone: 0, readSpeed: 0, writeSpeed: 0, readFromLogMetrics: false, writeFromLogMetrics: false });
      slotSampleRef.current = null;
    }
    const needNow = Math.max(promptTotal - cached, 0);
    if (needNow > 0 && (t.readTarget === 0 || (proc === 0 && needNow > t.readTarget))) t.readTarget = needNow;
    t.cached = Math.max(t.cached, cached);
    t.readDone = Math.max(t.readDone, proc);
  }
  t.wasProcessing = !!d.is_processing;
}

function fromEngineLog(t, d) {
  const exact = { read: false, write: false };
  if (d.log_metrics) {
    const read = Number(d.log_metrics.read_tps || 0);
    const write = Number(d.log_metrics.write_tps || 0);
    if (read >= 0 && read < 50000) {
      Object.assign(t, { readSpeed: read, readFromLogMetrics: true });
      exact.read = true;
    }
    if (write >= 0 && write < 20000) {
      Object.assign(t, { writeSpeed: write, writeFromLogMetrics: true });
      exact.write = true;
    }
  }
  if (d.backend === "strata") {
    Object.assign(t, { readFromLogMetrics: true, writeFromLogMetrics: true });
    exact.read = true;
    exact.write = true;
  }
  return exact;
}

function counterRate(dTok, dSec, limit) {
  if (!(dTok > 0 && dSec >= 0.05)) return 0;
  const rate = dTok / dSec;
  return rate > 0 && rate < limit ? rate : 0;
}

function fromCounters(t, m, exact) {
  const now = {
    pTok: m.prompt_tokens_total || 0,
    pSec: m.prompt_seconds_total || 0,
    gTok: m.tokens_predicted_total || 0,
    gSec: m.tokens_predicted_seconds_total || 0,
  };
  if (!t.metricsStart) t.metricsStart = now;
  t.metricsLast = now;
  const before = t.metricsPrev;
  if (before) {
    const read = exact.read ? 0 : counterRate(now.pTok - before.pTok, now.pSec - before.pSec, 4000);
    const write = exact.write ? 0 : counterRate(now.gTok - before.gTok, now.gSec - before.gSec, 500);
    if (read) {
      t.readSpeed = smooth(t.readSpeed, read, 0.55);
      exact.read = true;
    }
    if (write) {
      t.writeSpeed = smooth(t.writeSpeed, write, 0.55);
      exact.write = true;
    }
  }
  if (!before || now.pTok !== before.pTok || now.gTok !== before.gTok) t.metricsPrev = now;
}

// Yalnız sayaç ve günlük yokken çalışır.
function fromSamples(t, prev, sample, { hasCounters, exact }) {
  if (!prev || sample.ts - prev.ts < 400) return;
  const dt = (sample.ts - prev.ts) / 1000;
  const read = (sample.processed - prev.processed) / dt;
  const write = (sample.decoded - prev.decoded) / dt;
  if (!hasCounters && !exact.read && prev.processed > 0 && read > 0 && read < 2500) t.readSpeed = smooth(t.readSpeed, read, 0.65);
  if (!exact.write && prev.decoded > 0 && write > 0 && write < 500) t.writeSpeed = smooth(t.writeSpeed, write, 0.65);
}

export function applyEstimatedMetrics(t, d, slotSampleRef, setLiveMetrics) {
  const now = Date.now();
  const promptTotal = d.n_prompt_tokens || 0;
  const cached = d.n_prompt_tokens_cache || 0;
  const proc = d.n_prompt_tokens_processed || 0;
  const decodedNow = d.n_decoded || t.decoded || 0;
  trackRead(t, d, slotSampleRef, { promptTotal, cached, proc });

  const prev = slotSampleRef.current;
  const exact = fromEngineLog(t, d);
  const m = d.metrics;
  if (m && d.backend !== "strata" && (!exact.read || !exact.write)) fromCounters(t, m, exact);
  const sample = { ts: now, processed: proc, decoded: decodedNow };
  fromSamples(t, prev, sample, { hasCounters: Boolean(m), exact });
  slotSampleRef.current = sample;

  setLiveMetrics({
    fromStrata: false,
    promptTokens: promptTotal,
    outputTokens: decodedNow,
    cacheHitPct: promptTotal > 0 ? Math.min(100, Math.round((t.cached / promptTotal) * 100)) : 0,
    readTarget: t.readTarget,
    readDone: t.readDone,
    cached: t.cached,
    readSpeed: t.readSpeed,
    writeSpeed: t.writeSpeed,
    decoded: t.decoded,
    reasonTokens: t.reasonTokens,
  });
}
