// Araç çağrısı olaylarının yanıt bloklarına işlenmesi.
import { upsertToolBlock } from "../chat/chatHelpers.js";

const callOf = (ev) => {
  const tc = ev.tool_call || ev;
  const fn = tc.function || {};
  return { id: tc.id || ev.tool_call_id || "", name: fn.name || tc.name || "tool", args: fn.arguments };
};

function result(blocks, ev) {
  const raw = ev.response ?? ev.content ?? ev.output ?? "";
  const txt = typeof raw === "string" ? raw : JSON.stringify(raw, null, 2);
  const clip = (v) => (v !== undefined ? String(v).slice(0, 4000) : undefined);
  return upsertToolBlock(blocks, {
    id: ev.tool_call_id || ev.id || "",
    name: ev.name || ev.tool_name || "tool",
    result: txt.slice(0, 4000),
    stdout: clip(ev.stdout),
    stderr: clip(ev.stderr),
    exitCode: ev.exit_code !== undefined ? ev.exit_code : undefined,
    isError: ev.is_error !== undefined ? !!ev.is_error : undefined,
    aborted: ev.stopped || undefined,
    durationMs: ev.duration_ms !== undefined ? ev.duration_ms : undefined,
    cached: ev.cached !== undefined ? !!ev.cached : undefined,
    offloadedPath: ev.offloaded_path || "",
    fileChanges: Array.isArray(ev.file_changes) ? ev.file_changes : undefined,
    done: true,
    partial: false,
  });
}

export const TOOL_EVENTS = {
  partial_tool_call(blocks, ev) {
    const { id, name, args } = callOf(ev);
    return upsertToolBlock(blocks, { id, name, argsDelta: args || "", partial: true, done: false });
  },
  tool_call(blocks, ev) {
    const { id, name, args } = callOf(ev);
    const argsReplace = typeof args === "string" ? args : JSON.stringify(args || {}, null, 2);
    return upsertToolBlock(blocks, { id, name, argsReplace, partial: false, done: false });
  },
  tool_call_output(blocks, ev) {
    const txt = typeof ev.output === "string" ? ev.output : ev.content || "";
    if (!txt) return blocks;
    return upsertToolBlock(blocks, { id: ev.tool_call_id || "", name: ev.name || ev.tool_name || "", resultDelta: txt });
  },
  tool_call_response: result,
  tool_result: result,
};
