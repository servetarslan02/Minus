import { appSource } from "../tests/testAppSource.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (rel) => fs.readFileSync(new URL(rel, import.meta.url), "utf8");

const appSrc = appSource() + read("../hooks/chat/useBusyQueueDrain.js");
const composerSrc = ["composer/ChatComposer.jsx", "composer/SendControls.jsx", "composer/SendButtons.jsx", "composer/composerKeys.js"]
  .map((f) => read(`../components/chat/${f}`)).join("\n");
const popupsSrc = ["composer/ComposerPopups.jsx", "popups/SlashMenu.jsx", "popups/AtFileMenu.jsx", "popups/QueueStrip.jsx"].map((f) => read(`../components/chat/${f}`)).join("\n");
const streamSrc = read("../hooks/chat/sendTurn.js");
const attachSrc = read("../hooks/attach/usePromptQueue.js");
const modelCtrlSrc = read("../hooks/engine/useModelControl.js");

test("ChatComposer routes Enter and send button to enqueuePrompt during compacting or modelLoading", () => {
  assert.ok(
    composerSrc.includes("const queueMode = Boolean(streaming || compacting || modelLoading);"),
    "queueMode must include streaming, compacting, and modelLoading"
  );
  assert.match(
    composerSrc,
    /streaming && !input\.trim\(\) && !attachUrl && attachedDocs\.length === 0 \?/,
    "Stop button contract must remain intact when streaming with empty input and no attachments"
  );
  assert.match(
    composerSrc,
    /key="queue-send-btn"[\s\S]*?enqueuePrompt\(input\)/,
    "Queue send button must invoke enqueuePrompt(input)"
  );
  assert.ok(
    composerSrc.includes("Sıkıştırma bitince gönder (kuyruğa ekle)") &&
      composerSrc.includes("Model yüklenince gönder (kuyruğa ekle)"),
    "Queue button tooltips must reflect compacting and modelLoading states"
  );
  assert.ok(
    composerSrc.includes("if (queueMode && !input.trim().startsWith(\"/\"))"),
    "Enter key must enqueue non-slash messages while in queueMode"
  );
});

test("ComposerPopups shows compaction/loading queue hints and hides steer button while busy", () => {
  assert.ok(popupsSrc.includes("Sıkıştırma bitince sırayla gönderilir"));
  assert.ok(popupsSrc.includes("Model yüklenince sırayla gönderilir"));
  assert.ok(
    popupsSrc.includes("{!compacting && !modelLoading && ("),
    "Steer button must be hidden during compaction or model loading"
  );
});

test("useChatStream redirects sendMessage to enqueuePromptRef during compacting or modelLoading", () => {
  const slashIdx = streamSrc.indexOf("ranBuiltinCommand(deps, submission)");
  const guardIdx = streamSrc.indexOf("await queuedWhileBusy(deps, submission, baseMessages)");
  assert.ok(slashIdx > 0 && guardIdx > slashIdx, "Queue redirect must run after builtin slash commands");
  assert.ok(
    streamSrc.includes("(compactingRef?.current || modelLoadingRef?.current) || !enqueuePromptRef?.current") &&
      streamSrc.includes("await enqueuePromptRef.current(submission.text);"),
    "sendMessage must enqueue text instead of firing /send while compacting or loading"
  );
});

test("useAttachments enqueuePrompt auto-creates a session when none exists and preserves attached docs", () => {
  const fnStart = attachSrc.indexOf("const enqueuePrompt = async");
  const fnSlice = attachSrc.slice(fnStart, fnStart + 2600);
  assert.ok(fnSlice.includes('api("/api/sessions"'), "enqueuePrompt must auto-create session on fresh chat");
  assert.ok(fnSlice.includes("[Ekli Belge:"), "enqueuePrompt must preserve attachedDocs");
  assert.ok(fnSlice.includes("onEnqueuedDuringBusy?.()"), "enqueuePrompt must flag busy drain when queued during compacting/modelLoading");
});

test("useModelControl toggles modelSwitching around activateModel", () => {
  assert.ok(modelCtrlSrc.includes("setModelSwitching?.(true);"));
  assert.ok(modelCtrlSrc.includes("setModelSwitching?.(false);"));
});

test("App.jsx computes modelLoading and auto-drains queued messages once compacting & modelLoading clear", () => {
  assert.ok(appSrc.includes("status?.services?.model_loading"), "App must read backend services.model_loading");
  assert.ok(appSrc.includes("modelSwitching ||"), "App must include modelSwitching in modelLoading");
  assert.ok(appSrc.includes("pendingBusyDrainRef.current = true;"), "App must track pending busy drain");
  assert.match(
    appSrc,
    /api\(`\/api\/queue\/\$\{encodeURIComponent\(targetSid\)\}\/pop`,\s*\{\s*method:\s*"POST"\s*\}\)[\s\S]*?sendMessageRef\.current\?\.\(nextContent\)/,
    "App must pop and automatically send queued messages when compacting and modelLoading finish"
  );
});
