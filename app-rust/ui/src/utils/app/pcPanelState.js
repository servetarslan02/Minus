import { TOOL } from "../chat/toolNames.js";
import { describeTool } from "../chat/toolActivity.js";

export const EMPTY = { thought: "", kind: "", step: 0, action: null, failed: false, over: "" };
const KEEP = 4000;
// Plan listesi işin kendisi değildir; ekranda yapılan son iş yerinde kalır.
const QUIET = new Set([TOOL.MANAGE_TODOS]);

/** Sohbetin canlı olaylarından panelin gösterdiği: son düşünce ya da söz, o anki iş ve kaçıncı adımda olunduğu. */
export function panelReducer(state, events) {
  if (events === "reset") return EMPTY;
  let s = state;
  const say = (kind, text) => {
    if (!text) return;
    const before = s.kind === kind ? s.thought : "";
    s = { ...s, kind, thought: (before + text).slice(-KEEP) };
  };
  for (const ev of events) {
    if (ev.type === "agent_choice_reasoning") say("thinking", ev.content);
    else if (ev.type === "agent_choice" || ev.type === "message_chunk") say("saying", ev.content);
    else if (ev.type === "tool_call") {
      const call = ev.tool_call;
      const fn = call?.function || {};
      if (QUIET.has(fn.name)) {
        s = { ...s, kind: "" };
        continue;
      }
      const block = { type: "tool", id: call?.id, name: fn.name, args: typeof fn.arguments === "string" ? fn.arguments : JSON.stringify(fn.arguments || {}) };
      const again = s.action && s.action.id === block.id;
      // Sonraki düşünce yeni adıma aittir, eskisine eklenmez; yenisi gelene kadar eskisi okunur.
      s = { ...s, action: block, failed: false, step: again ? s.step : s.step + 1, kind: "" };
    } else if (ev.type === "tool_call_response" && s.action && s.action.id === ev.tool_call_id) {
      s = { ...s, action: { ...s.action, done: true, isError: ev.is_error, result: String(ev.response || "") }, failed: Boolean(ev.is_error) };
    } else if (ev.type === "error") s = { ...s, over: "error" };
    else if (ev.type === "ended") s = { ...s, over: s.over || ev.how };
  }
  return s;
}

/** Panelin kalın satırı. */
export function actionLine(state) {
  if (!state.action) return { verb: "Başlıyor", target: "" };
  return describeTool(state.action);
}

/** Küçük panelde biçim işaretleri okunur yazıya döner. */
export const plain = (text) => text.replace(/\*\*|__|`/g, "").replace(/^#+\s+/gm, "").replace(/\n{2,}/g, "\n").trim();
