// Veritabanındaki kayıtlardan ekrandaki mesaj listesini kurar.
import { appendBlock, appendStoredText, setCompactionBlock, settleToolBlocks, upsertToolBlock } from "./chatHelpers.js";

const hasKeys = (o) => Boolean(o && typeof o === "object" && Object.keys(o).length > 0);

// Sunucu bağlam boyunu vermediyse kayıtlı son turun ölçümü kullanılır.
function lastContext(d, savedTurns) {
  const given = Number(d.context_len || 0);
  if (given > 0) return given;
  for (let ti = savedTurns.length - 1; ti >= 0; ti--) {
    const turnCtx = Number(savedTurns[ti]?.contextLen || savedTurns[ti]?.inputTokens || 0);
    if (turnCtx > 0) return turnCtx;
  }
  return given;
}

function addUser(parsed, m, position) {
  let t = m.content || "";
  if (!t && Array.isArray(m.multi_content)) {
    t = m.multi_content.map((p) => (p.type === "text" ? p.text : "[Görsel]")).join("\n");
  }
  // Yalnız görsel gönderilmişse metin boştur; mesaj yine görünür, önceki yanıt sonrakine yapışmaz.
  parsed.push({ role: "user", content: t || "[Görsel]", dbPosition: position });
}

function assistantBlocks(blocks, m) {
  if (m.reasoning_content) blocks = appendBlock(blocks, "reasoning", m.reasoning_content);
  if (m.content) blocks = appendStoredText(blocks, m.content);
  for (const tc of m.tool_calls || []) {
    blocks = upsertToolBlock(blocks, {
      id: tc.id || "",
      name: tc.function?.name || tc.id || "tool",
      argsReplace:
        typeof tc.function?.arguments === "string"
          ? tc.function.arguments
          : JSON.stringify(tc.function?.arguments || {}, null, 2),
      done: false,
    });
  }
  return blocks;
}

function usageMeta(u) {
  if (!u) return {};
  return {
    inputTokens: u.input_tokens || 0,
    outputTokens: u.output_tokens || 0,
    contextLen: u.context_length || 0,
    contextLimit: u.context_limit || 0,
    cachedInput: u.last_message?.cached_input_tokens || 0,
  };
}

// web_metrics.json'daki turn_index birleştirilmiş görünür asistan turunu sayar
// (assistantTurnIndex = startingList.filter(m => m.role === "assistant").length).
function nextSavedMeta(state) {
  const index = state.assistantIdx;
  state.assistantIdx += 1;
  const raw = state.savedTurns[index];
  if (!hasKeys(raw)) return {};
  state.usedSavedIdx.add(index);
  return raw;
}

function addAssistant(state, item) {
  const { parsed } = state;
  const m = item.message;
  const prevMsg = parsed.length > 0 ? parsed[parsed.length - 1] : null;
  const merge = prevMsg && prevMsg.role === "assistant";
  let blocks = merge ? [...(prevMsg.blocks || [])] : [];
  if (state.pendingDivider) {
    blocks = setCompactionBlock(blocks, {});
    state.pendingDivider = false;
  }
  blocks = assistantBlocks(blocks, m);
  const measured = Object.entries(usageMeta(item.usage)).filter(([, v]) => Number(v) > 0);
  const saved = merge ? {} : nextSavedMeta(state);
  const meta = { ...(merge ? prevMsg.meta || {} : {}), ...saved, ...Object.fromEntries(measured) };
  if (merge) parsed[parsed.length - 1] = { ...prevMsg, dbPosition: item.position, blocks, meta };
  else parsed.push({ role: "assistant", dbPosition: item.position, blocks, meta });
}

function addToolResult(last, m, position) {
  const tm = m.tool_meta && typeof m.tool_meta === "object" ? m.tool_meta : {};
  last.dbPosition = position;
  last.blocks = upsertToolBlock(last.blocks, {
    id: m.tool_call_id || "",
    name: m.name || "",
    result: String(m.content || "").slice(0, 4000),
    stdout: tm.stdout !== undefined ? String(tm.stdout).slice(0, 4000) : undefined,
    stderr: tm.stderr !== undefined ? String(tm.stderr).slice(0, 4000) : undefined,
    exitCode: tm.exit_code !== undefined ? tm.exit_code : undefined,
    isError: tm.is_error !== undefined ? !!tm.is_error : undefined,
    aborted: tm.stopped || undefined,
    durationMs: tm.duration_ms !== undefined ? tm.duration_ms : undefined,
    cached: tm.cached !== undefined ? !!tm.cached : undefined,
    offloadedPath: tm.offloaded_path || "",
    fileChanges: Array.isArray(tm.file_changes) ? tm.file_changes : undefined,
    done: true,
  });
}

// Son yanıtın ölçümü yoksa başka bir yanıta bağlanmamış en yeni kayıt ona verilir.
function attachUnusedMetrics({ parsed, savedTurns, usedSavedIdx }) {
  const at = parsed.findLastIndex((msg) => msg.role === "assistant");
  if (at < 0) return;
  const meta = parsed[at].meta || {};
  if (meta.durMs || meta.measuredWriteSpeed) return;
  const j = savedTurns.findLastIndex((turn, i) => !usedSavedIdx.has(i) && hasKeys(turn));
  if (j >= 0) parsed[at] = { ...parsed[at], meta: { ...savedTurns[j], ...meta } };
}

/** `{ messages, lastCtx }`: ekrandaki mesajlar ve sohbetin son bağlam boyu. */
export function messagesFromHistory(d) {
  const savedTurns = Array.isArray(d.turn_metrics) ? d.turn_metrics : [];
  const state = { parsed: [], savedTurns, usedSavedIdx: new Set(), assistantIdx: 0, pendingDivider: false };
  const { parsed } = state;
  const boundaries = (Array.isArray(d.compactions) ? d.compactions : []).map((c) => Number(c.position));

  for (const item of d.messages || []) {
    const m = item.message;
    if (!m) continue;
    while (boundaries.length && item.position >= boundaries[0]) {
      boundaries.shift();
      state.pendingDivider = true;
    }
    const before = parsed[parsed.length - 1];
    if (state.pendingDivider && before?.role === "assistant") {
      before.blocks = setCompactionBlock(before.blocks, {});
      state.pendingDivider = false;
    }
    if (m.role === "user") addUser(parsed, m, item.position);
    else if (m.role === "assistant") addAssistant(state, item);
    else if (m.role === "tool" && parsed.length > 0 && parsed[parsed.length - 1].role === "assistant") {
      addToolResult(parsed[parsed.length - 1], m, item.position);
    }
  }

  attachUnusedMetrics(state);
  for (const msg of parsed) if (msg.role === "assistant") msg.blocks = settleToolBlocks(msg.blocks);
  return { messages: parsed, lastCtx: lastContext(d, savedTurns) };
}
