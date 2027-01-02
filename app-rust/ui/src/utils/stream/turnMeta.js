// Akış olaylarından turun ölçümleri: süreler, hızlar ve jeton sayıları.
function closeTurn(turnMeta, turnRef, cancelled) {
  const now = Date.now();
  const st = turnMeta.startTs || now;
  const ft = turnMeta.firstTokenTs || 0;
  const saat = new Date().toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const live = turnRef.current;
  Object.assign(turnMeta, {
    durMs: now - st,
    writeMs: ft ? now - ft : 0,
    readMs: ft ? ft - st : 0,
    saat,
    measuredReadSpeed: turnMeta.measuredReadSpeed > 0 ? turnMeta.measuredReadSpeed : live.readSpeed || 0,
    measuredWriteSpeed: turnMeta.measuredWriteSpeed > 0 ? turnMeta.measuredWriteSpeed : live.writeSpeed || 0,
    status: cancelled ? "İptal" : "Tamamlandı",
  });
}

// Yeni bağlam uzunluğunu döndürür (yoksa 0).
function applyUsage(turnMeta, usage) {
  const u = usage || {};
  const ctxLen = u.context_length || u.input_tokens || 0;
  const readTps = Number(u.prompt_tps || 0);
  const writeTps = Number(u.decode_tps || 0);
  Object.assign(turnMeta, {
    inputTokens: u.input_tokens || 0,
    outputTokens: u.output_tokens || 0,
    contextLen: ctxLen,
    contextLimit: u.context_limit || 0,
    cachedInput: (u.last_message || {}).cached_input_tokens || 0,
    ...(readTps > 0 ? { measuredReadSpeed: readTps, readFromStrata: true } : {}),
    ...(writeTps > 0 ? { measuredWriteSpeed: writeTps, writeFromStrata: true } : {}),
  });
  return ctxLen > 0 ? ctxLen : 0;
}

function countToken(turnMeta, turnRef, kind) {
  turnRef.current[kind] += 1;
  if (!turnMeta.firstTokenTs) turnMeta.firstTokenTs = Date.now();
}

/** Bir olayın ölçümlere etkisi; olay bağlam uzunluğu taşıyorsa onu döndürür. */
export function trackTurn(ev, { turnMeta, turnRef, isReattach, startTs }) {
  const t = ev.type || "";
  if (t === "agent_choice" || t === "message_chunk") countToken(turnMeta, turnRef, "decoded");
  else if (t === "agent_choice_reasoning" || t === "reasoning") countToken(turnMeta, turnRef, "reasonTokens");
  else if (t === "stream_started") turnMeta.startTs = isReattach ? startTs : Date.now();
  else if (t === "stream_stopped") closeTurn(turnMeta, turnRef, ev.reason === "user_cancelled");
  else if (t === "token_usage") return applyUsage(turnMeta, ev.usage);
  else if (t === "context_compacted" || t === "context_pruned") return Math.max(Number(ev.after_tokens || 0), 0);
  return 0;
}
