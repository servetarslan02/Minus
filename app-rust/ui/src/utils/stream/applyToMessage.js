// Olayların açık yanıtın bloklarına ve alt bilgisine işlenmesi.
import { appendBlock, dropPendingCompaction, mendText, setCompactionBlock } from "../chat/chatHelpers.js";
import { TOOL_EVENTS } from "./toolEvents.js";

/** Motor açılırken de gelebilen olaylar; bunlar "yeniden başlatılıyor" yazısını kaldırmaz. */
const KEEPS_NOTICE = new Set(["token_usage", "browser_event", "todos_updated", "mcp_init_started", "context_pruned"]);

function addChunk(state, ev, kind, counter, snapshot) {
  state.blocks = appendBlock(state.blocks, kind, ev.content || "");
  state.meta[counter] = (state.meta[counter] || 0) + 1;
  state.meta.firstTokenTs = state.meta.firstTokenTs || snapshot.firstTokenTs || Date.now();
}

const text = (state, ev, snapshot) => addChunk(state, ev, "text", "liveContent", snapshot);
const reasoning = (state, ev, snapshot) => addChunk(state, ev, "reasoning", "liveReason", snapshot);

const verification = (ev) => ({
  passed: Boolean(ev.passed),
  checked: Number(ev.checked || 0),
  failed: Number(ev.failed || 0),
  unchecked: Number(ev.unchecked || 0),
  attempt: Number(ev.attempt || 1),
  details: Array.isArray(ev.details) ? ev.details : [],
});

const HANDLERS = {
  agent_choice: text,
  message_chunk: text,
  agent_choice_reasoning: reasoning,
  reasoning,
  answer_mended: (state, ev) => {
    state.blocks = mendText(state.blocks, ev.from || "", ev.to || "");
  },
  stream_started: (state, _ev, snapshot) => {
    state.meta.startTs = snapshot.startTs;
  },
  stream_stopped: (state, _ev, snapshot) => {
    state.meta = { ...state.meta, ...snapshot, reviewing: false };
    state.blocks = dropPendingCompaction(state.blocks);
  },
  error: (state, ev) => {
    state.blocks = appendBlock(state.blocks, "text", `\n\n**Hata:** ${ev.error || ev.message || ""}`);
  },
  token_usage: (state, _ev, snapshot) => {
    state.meta = { ...state.meta, ...snapshot };
  },
  self_review: (state, ev) => {
    state.meta = { ...state.meta, reviewing: ev.phase === "started" };
  },
  verification_result: (state, ev) => {
    state.meta = { ...state.meta, verification: verification(ev) };
  },
  context_compacting: (state) => {
    state.blocks = setCompactionBlock(state.blocks, { pending: true });
  },
  context_compacted: (state, ev) => {
    state.blocks = setCompactionBlock(state.blocks, {
      reason: ev.reason || "auto",
      source: ev.source || "",
      before: Number(ev.before_tokens || 0),
      after: Number(ev.after_tokens || 0),
    });
  },
};

function applyOne(state, ev, snapshot) {
  const t = ev.type || "";
  // Motorun durumu süren yanıtın altında yazar; mesaj kutusunun yerini değiştirmez.
  if (t === "engine_restarting") state.meta.notice = "Model motoru yeniden başlatılıyor";
  else if (state.meta.notice && !KEEPS_NOTICE.has(t)) state.meta.notice = "";
  if (Object.hasOwn(HANDLERS, t)) HANDLERS[t](state, ev, snapshot);
  else if (Object.hasOwn(TOOL_EVENTS, t)) state.blocks = TOOL_EVENTS[t](state.blocks, ev);
}

export function applyToMessage(message, events, snapshot) {
  const state = { blocks: message.blocks || [], meta: { ...message.meta } };
  for (const ev of events) applyOne(state, ev, snapshot);
  return { ...message, blocks: state.blocks, meta: state.meta };
}
