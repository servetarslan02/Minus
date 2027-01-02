// Akış bittiğinde, kesildiğinde ya da hata verdiğinde turu kapatır.
import { dropPendingCompaction, settleToolBlocks } from "../../utils/chat/chatHelpers.js";
import { completeMeta, readStrataSpeeds, saveMeta } from "./turnMetrics.js";
import { dispatchSteer, hasPendingSteer, sendNextQueued } from "./afterTurn.js";
import { refreshCheckpoint } from "./refreshCheckpoint.js";

/** Akan balonu kapatır; bağlanılacak akış yoksa boş balonu kaldırır. */
function closeBubble(prev, turn) {
  const copy = [...prev];
  if (turn.reattachNoStream) {
    const last = copy[copy.length - 1];
    if (last && last.role === "assistant" && last.live && (!last.blocks || last.blocks.length === 0)) copy.pop();
    return copy;
  }
  if (copy.length) {
    const last = { ...copy[copy.length - 1], live: false, meta: { ...copy[copy.length - 1].meta, ...turn.meta } };
    // Yarım kalan tool varsa işaretle
    if (last.blocks) last.blocks = settleToolBlocks(dropPendingCompaction(last.blocks));
    copy[copy.length - 1] = last;
  }
  return copy;
}

function release(deps) {
  if (deps.streamingRef) deps.streamingRef.current = false;
  deps.setStreaming(false);
  deps.abortRef.current = null;
}

export async function finishTurn(deps, turn) {
  const { meta, sid, myGen } = turn;
  turn.applyEventBatch?.dispose?.();
  completeMeta(meta, deps.turnRef.current);
  const cancelled = meta.status === "İptal";
  if (!turn.reattachNoStream && !hasPendingSteer(deps, sid) && !cancelled && (!meta.readFromStrata || !meta.writeFromStrata)) {
    await readStrataSpeeds(deps.turnRef, meta, turn.startStrataLastId);
  }
  const isCurrentGen = deps.activeSessionRef.current === sid && deps.streamGenRef.current === myGen;
  if (!turn.reattachNoStream && isCurrentGen) saveMeta(turn);
  if (isCurrentGen) {
    deps.setMessages((prev) => closeBubble(prev, turn));
    if (dispatchSteer(deps, turn)) return;
    release(deps);
    // Hatalı turda kuyruk bekler; yoksa model kapalıyken bütün mesajlar tek tek harcanırdı.
    if (!turn.reattachNoStream && meta.status !== "İptal" && meta.status !== "Hata") sendNextQueued(deps, turn);
  } else if (deps.abortRef.current === turn.ctrl) {
    // Akış devam ederken oturum değiştirildiyse streamingRef kalıcı kilitli kalmamalı (P0-19)
    release(deps);
  }
  deps.loadSessions();
  refreshCheckpoint(deps, sid, myGen);
}
