// Sunucudaki turu başlatır (ya da süren turuna bağlanır) ve olaylarını ekrana işler.
import { getAuthHeaders } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";
import { appendBlock } from "../../utils/chat/chatHelpers.js";
import { readSseStream } from "../../utils/stream/sseReader.js";
import { createApplyEventBatch } from "../../utils/stream/sseEventBatch.js";
import { giveBack } from "./returnMessage.js";

function openStream(deps, turn) {
  const { signal } = turn.ctrl;
  if (turn.isReattach) {
    return fetch(sessionUrl(turn.sid, "/stream"), { method: "GET", headers: getAuthHeaders(), signal });
  }
  return fetch(sessionUrl(turn.sid, "/send"), {
    method: "POST",
    headers: { "Content-Type": "application/json", ...getAuthHeaders() },
    signal,
    body: JSON.stringify({ content: turn.prompt, image_data_url: turn.img || undefined, reasoning_effort: deps.effort }),
  });
}

async function applyStream(deps, turn, resp) {
  const reader = resp.body.getReader();
  const { sid, isReattach, startTs, meta, myGen } = turn;
  turn.applyEventBatch = createApplyEventBatch({
    sid, isReattach, startTs, turnMeta: meta, turnRef: deps.turnRef, autoSpeakRef: deps.autoSpeakRef,
    setMessages: deps.setMessages, setSessionCtxById: deps.setSessionCtxById, setBrowserOpen: deps.setBrowserOpen,
    setBrowserRefreshTick: deps.setBrowserRefreshTick, setTodos: deps.setTodos,
    activeSessionRef: deps.activeSessionRef, streamGenRef: deps.streamGenRef, expectedGen: myGen,
  });
  await readSseStream(reader, turn.applyEventBatch);
}

function showError(prev, message) {
  if (!prev.length) return prev;
  const copy = [...prev];
  const last = { ...copy[copy.length - 1] };
  last.blocks = appendBlock(last.blocks || [], "text", `\n\n**Bağlantı hatası:** ${message}`);
  copy[copy.length - 1] = last;
  return copy;
}

export async function runStream(deps, turn) {
  let accepted = turn.isReattach;
  try {
    const resp = await openStream(deps, turn);
    if (turn.isReattach && resp.status === 204) {
      turn.reattachNoStream = true;
      return;
    }
    if (!resp.ok) {
      const err = await resp.json().catch(() => ({}));
      throw new Error(err.error || `HTTP ${resp.status}`);
    }
    accepted = true;
    if (!resp.body) throw new Error("Akış gövdesi alınamadı");
    await applyStream(deps, turn, resp);
  } catch (e) {
    const cancelled = e.name === "AbortError";
    turn.meta.status = cancelled ? "İptal" : "Hata";
    if (cancelled) return;
    if (!accepted) giveBack(deps, turn);
    if (deps.activeSessionRef.current === turn.sid && deps.streamGenRef.current === turn.myGen) {
      deps.setMessages((prev) => showError(prev, e.message));
    }
  }
}
