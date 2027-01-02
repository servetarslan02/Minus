// Bir mesajın baştan sona yolu: girdiyi oku, sohbeti hazırla, ekrana koy, akışı işle, turu kapat.
import { buildPrompt, ranBuiltinCommand, readSubmission, showTurn } from "./turnInput.js";
import { ensureSession } from "./ensureSession.js";
import { runStream } from "./runStream.js";
import { finishTurn } from "./finishTurn.js";

/** Model meşgulken gelen mesaj kuyruğa girer. */
async function queuedWhileBusy(deps, submission, baseMessages) {
  const { compactingRef, modelLoadingRef, enqueuePromptRef } = deps;
  if (!(compactingRef?.current || modelLoadingRef?.current) || !enqueuePromptRef?.current) return false;
  // Düzenlenen mesaj sunucudan silindi; ekranda eski hâli kalmasın.
  if (Array.isArray(baseMessages)) deps.setMessages(baseMessages);
  if (submission.own) await enqueuePromptRef.current(submission.text, submission.own);
  else await enqueuePromptRef.current(submission.text);
  return true;
}

function beginStream(deps) {
  deps.resetTurnMetrics();
  deps.setLatestCheckpoint?.(null);
  deps.setStreaming(true);
  deps.atBottomRef.current = true;
  const ctrl = new AbortController();
  deps.abortRef.current = ctrl;
  return ctrl;
}

export async function sendTurn(deps, overrideText, baseMessages, reattachOpts = null) {
  const submission = readSubmission(deps, overrideText, reattachOpts);
  const { isReattach, isSteer, text, img, docsSnap } = submission;
  if (!isReattach && !text && !img && docsSnap.length === 0) return;
  if (ranBuiltinCommand(deps, submission)) return;
  if (!isReattach && !isSteer) {
    if (deps.streaming || deps.streamingRef?.current) return;
    if (await queuedWhileBusy(deps, submission, baseMessages)) return;
  }

  const myGen = ++deps.streamGenRef.current;
  if (deps.streamingRef) deps.streamingRef.current = true;
  const sid = await ensureSession(deps, { isReattach, reattachSid: reattachOpts?.sid, myGen });
  if (!sid) return;

  const prompt = buildPrompt(deps, submission);
  const startingList = Array.isArray(baseMessages) ? baseMessages : deps.messages;
  const assistantTurnIndex = startingList.filter((m) => m.role === "assistant").length;
  const startTs = isReattach ? Number(reattachOpts.startTs || Date.now()) : Date.now();
  const startStrataLastId = deps.turnRef.current?.lastStrataId ?? null;
  showTurn(deps, submission, baseMessages, startTs);

  const turn = {
    ...submission, sid, myGen, prompt, baseMessages, assistantTurnIndex, startTs, startStrataLastId,
    meta: { startTs }, ctrl: beginStream(deps), reattachNoStream: false, applyEventBatch: null,
  };
  try {
    await runStream(deps, turn);
  } finally {
    await finishTurn(deps, turn);
  }
}
