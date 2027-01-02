// Belirteç tahmini; ağırlıkların kaynağı `minus_agent::estimate_tokens`.
export function estimateTextTokens(text) {
  const s = text || "";
  let units = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (c > 127) units += c >= 0xdc00 && c <= 0xdfff ? 0 : 95; // çift kodlu harfin ikinci yarısı sayılmaz
    else if ((c | 32) >= 97 && (c | 32) <= 122) units += 25;
    else if (c >= 48 && c <= 57) units += 130;
    else if (c === 10) units += 110;
    else if (c === 32 || (c >= 9 && c <= 13)) units += 3;
    else units += 55;
  }
  return Math.ceil(units / 100);
}

// Sohbet her yazı parçasında yeniden sayılmaz: bitmiş parçanın sayısı saklanır, yalnız büyüyen parça yeniden sayılır.
const counted = new WeakMap();
function countOnce(item, mark, count) {
  const known = counted.get(item);
  if (known?.mark === mark) return known.tokens;
  const tokens = count();
  counted.set(item, { mark, tokens });
  return tokens;
}

function toolTokens(b) {
  const args = typeof b.args === "string" ? b.args : null;
  // `result` zaten stdout ile stderr'in birleşimidir; yalnızca biri sayılır.
  const out = b.result || [b.stdout, b.stderr, b.out].filter(Boolean).join("\n");
  // Canlı akışta `offloadedPath`, veritabanından `offloaded_path` gelir.
  const inContext = (b.offloadedPath || b.offloaded_path) && out.length > 2400 ? out.slice(0, 2400) : out;
  return countOnce(b, `${inContext.length}/${args?.length ?? "o"}`, () => 16 + estimateTextTokens(b.name) + estimateTextTokens(args ?? JSON.stringify(b.args || {})) + estimateTextTokens(inContext));
}

const textTokens = (item, text = "") => countOnce(item, text.length, () => estimateTextTokens(text));

/** Modelin olduğu gibi gördüğü kısım: son özet ayracından sonrası. */
function sinceLastCompaction(messages) {
  for (let i = messages.length - 1; i >= 0; i--) {
    const blocks = messages[i].blocks || [];
    const at = blocks.findLastIndex((b) => b.type === "compaction" && !b.pending);
    if (at >= 0) {
      return { compacted: true, messages: [{ ...messages[i], content: "", blocks: blocks.slice(at + 1) }, ...messages.slice(i + 1)] };
    }
  }
  return { compacted: false, messages };
}

export function computeContextRingState({
  streaming = false,
  slots = null,
  sessionCtx = 0,
  maxCtx = 0,
  cloudActive = false,
  messages = [],
  cachedTokens = 0,
}) {
  // Gerçek Strata /metrics verisi YALNIZCA aktif akış (streaming) sırasında ve anlamlı
  // bir doluluk (used > 0) raporlandığında birebir kullanılır; soğuk başlangıçta veya akış
  // yeni başlamışken Strata used=0 dönerse oturumun kaydedilmiş sessionCtx değeri korunur.
  const strataFill =
    streaming &&
    !cloudActive &&
    slots?.context_fill?.source === "strata-metrics" &&
    Number(slots.context_fill.max_context || 0) > 0 &&
    (Number(slots.context_fill.used || 0) > 0 || !(Number(sessionCtx || 0) > 0))
      ? slots.context_fill
      : null;

  if (strataFill) {
    const activeLimit = Number(strataFill.max_context || 0);
    const strataCached = Number(strataFill.cached || 0);
    const strataReading = Number(strataFill.reading || 0);
    const strataAnswer = Number(strataFill.answer || 0);
    const totalUsed = Number(strataFill.used || 0);
    const remaining = Number(strataFill.free ?? Math.max(0, activeLimit - totalUsed));
    const pct = Number(
      strataFill.pct ?? (activeLimit > 0 ? Math.min(100, Math.round((totalUsed / activeLimit) * 100)) : 0)
    );
    const livePrompt = Number(slots?.strata_live?.prompt_tokens || slots?.n_prompt_tokens || 0);
    const isReading = strataFill.state === "reading" || (streaming && slots?.phase === "reading");
    const prefillDone = Number(slots?.strata_live?.prompt_read || slots?.strata_live?.prompt_done || strataCached + strataReading);
    const prefillTotal = Number(slots?.strata_live?.prompt_total || livePrompt || 0);
    const cacheHitPct =
      strataCached > 0 && (livePrompt > 0 || totalUsed > 0)
        ? Math.min(100, Math.round((strataCached / (livePrompt || totalUsed)) * 100))
        : 0;

    return {
      isStrataExact: true,
      strataState: strataFill.state || "idle",
      strataCached,
      strataReading,
      strataAnswer,
      activeLimit,
      currentCtx: totalUsed,
      effectiveCached: strataCached,
      cacheHitPct,
      isReading,
      prefillDone,
      prefillTotal,
      estChatSum: 0,
      tokSystem: 0,
      tokUser: 0,
      tokAssistant: 0,
      tokThink: 0,
      tokTool: 0,
      totalUsed,
      pct,
      remaining,
      isDanger: totalUsed > activeLimit || pct >= 85,
      isWarn: pct >= 65 && pct < 85,
    };
  }

  const activeLimit = cloudActive
    ? (maxCtx || Number(slots?.n_ctx || 0) || 0)
    : (Number(slots?.n_ctx || 0) || maxCtx || 0);
  const livePast = streaming && !cloudActive ? Number(slots?.n_past || 0) : 0;
  const livePrompt = streaming && !cloudActive ? Number(slots?.n_prompt_tokens || 0) : 0;
  const liveDecoded = streaming && !cloudActive ? Number(slots?.n_decoded || 0) : 0;
  const liveCtx = livePast > 0 ? livePast : livePrompt > 0 ? livePrompt + liveDecoded : 0;
  const rawCtx = streaming ? Math.max(liveCtx, sessionCtx || 0) : (sessionCtx || 0);
  const currentCtx = activeLimit > 0 ? Math.min(rawCtx, activeLimit) : rawCtx;

  const effectiveCached = streaming
    ? Math.max(
        Number(cachedTokens || 0),
        cloudActive ? 0 : Number(slots?.n_prompt_tokens_cache || 0),
        cloudActive ? 0 : Number(slots?.strata_live?.reused || 0)
      )
    : currentCtx > 0
      ? Number(cachedTokens || 0)
      : 0;
  const rawHitRate = streaming ? slots?.strata_last?.hit_rate : null;
  const cacheHitPct =
    typeof rawHitRate === "number" && Number.isFinite(rawHitRate) && rawHitRate > 0
      ? Math.min(100, Math.round(rawHitRate <= 1 ? rawHitRate * 100 : rawHitRate))
      : effectiveCached > 0 && (livePrompt > 0 || currentCtx > 0)
        ? Math.min(100, Math.round((effectiveCached / (livePrompt || currentCtx)) * 100))
        : 0;
  const isReading = streaming && slots?.phase === "reading";
  const prefillDone = Number(slots?.strata_live?.prompt_done || slots?.n_prompt_tokens_processed || 0);
  const prefillTotal = Number(slots?.strata_live?.prompt_total || slots?.n_prompt_tokens || 0);

  let estUser = 0;
  let estAssistant = 0;
  let estThink = 0;
  let estTool = 0;
  const { messages: activeMessages, compacted } = sinceLastCompaction(messages);
  for (const m of activeMessages) {
    if (m.role === "user") {
      estUser += 4 + textTokens(m, m.content || "") + (m.image ? 256 : 0);
    } else if (m.role === "assistant") {
      estAssistant += 4;
      if (!m.blocks?.length) estAssistant += textTokens(m, m.content || "");
      for (const b of m.blocks || []) {
        if (b.type === "text") estAssistant += textTokens(b, b.text || "");
        else if (b.type === "reasoning" || b.type === "think") estThink += textTokens(b, b.text || "");
        else if (b.type === "tool") estTool += toolTokens(b);
      }
    }
  }
  const estChatSum = estUser + estAssistant + estThink + estTool;

  let tokSystem = 0;
  let tokUser = estUser;
  let tokAssistant = estAssistant;
  let tokThink = estThink;
  let tokTool = estTool;

  if (currentCtx > 0) {
    if (estChatSum === 0) {
      tokSystem = currentCtx;
    } else if (currentCtx > estChatSum) {
      tokSystem = currentCtx - estChatSum;
    } else {
      const sysFloor = currentCtx >= 800 ? Math.min(Math.round(currentCtx * 0.16), 3200) : 0;
      tokSystem = sysFloor;
      const chatBudget = Math.max(0, currentCtx - sysFloor);
      const scale = chatBudget / estChatSum;
      tokUser = Math.round(estUser * scale);
      tokAssistant = Math.round(estAssistant * scale);
      tokThink = Math.round(estThink * scale);
      tokTool = Math.max(0, chatBudget - tokUser - tokAssistant - tokThink);
    }
  }

  const totalUsed = currentCtx > 0 ? currentCtx : estChatSum;
  const pct = activeLimit > 0 ? Math.min(100, Math.round((totalUsed / activeLimit) * 100)) : 0;
  const remaining = Math.max(0, activeLimit - totalUsed);

  return {
    activeLimit,
    currentCtx,
    effectiveCached,
    cacheHitPct,
    isReading,
    prefillDone,
    prefillTotal,
    estChatSum,
    tokSystem,
    tokUser,
    tokAssistant,
    tokThink,
    tokTool,
    totalUsed,
    pct,
    remaining,
    compacted,
    isDanger: pct >= 85,
    isWarn: pct >= 65 && pct < 85,
  };
}

export function mergeSessionContextsFromServer(prev, sessions, activeSessionId, isStreaming) {
  const next = { ...prev };
  for (const s of sessions || []) {
    if (!s || !s.id) continue;
    const isActiveStreaming = Boolean(isStreaming) && activeSessionId === s.id;
    const serverCtx = Number(s.context_len || 0);
    if (isActiveStreaming) {
      if (serverCtx > 0) next[s.id] = Math.max(next[s.id] || 0, serverCtx);
    } else {
      next[s.id] = serverCtx;
    }
  }
  return next;
}
