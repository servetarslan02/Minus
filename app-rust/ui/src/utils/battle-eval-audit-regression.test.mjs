import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (rel) => fs.readFileSync(new URL(rel, import.meta.url), "utf8");

const compareSrc = read("../components/CompareModal.jsx");
const engineTabSrc = read("../components/v4/V4EngineTab.jsx");
const evalBattleSrc = read("../components/v4/V4EngineEvalBattle.jsx");

test("CompareModal filters usable cloud providers, reads p.provider, and cancels stale requests", () => {
  assert.ok(
    compareSrc.includes("const usable = list.filter((p) => p && p.enabled && p.has_key);"),
    "CompareModal must filter out disabled/keyless seed providers"
  );
  assert.ok(
    !compareSrc.includes("p.kind") && compareSrc.includes("p.provider"),
    "CompareModal must read p.provider to match backend to_public_json contract"
  );
  assert.ok(
    compareSrc.includes("let cancelled = false;") && compareSrc.includes("setTargetB((prev) =>"),
    "CompareModal must guard against stale async fetches and use functional setTargetB"
  );
  assert.ok(
    compareSrc.includes("const myRunId = ++runIdRef.current;") &&
      compareSrc.includes("if (!openRef.current || runIdRef.current !== myRunId) return;"),
    "CompareModal must guard runCompare against stale or post-close responses"
  );
});

test("V4EngineTab reports error toast when eval suite fails", () => {
  assert.ok(
    engineTabSrc.includes("r?.ok === false || rep?.passed === false"),
    "V4EngineTab must check eval pass status before showing success toast"
  );
});

test("V4EngineEvalBattle displays protocol_translation_clean, latency ms, and error styling", () => {
  assert.ok(evalBattleSrc.includes("evalReport.protocol_translation_clean"));
  assert.ok(evalBattleSrc.includes("{ms} ms"));
  assert.ok(evalBattleSrc.includes("const hasError = Boolean(side.data?.error);"));
  assert.ok(!evalBattleSrc.includes("Yanıt A (Hassas)"));
});

test("CompareModal and V4EngineTab cancel in-flight requests with AbortController", () => {
  assert.ok(
    compareSrc.includes("new AbortController()") && compareSrc.includes("signal: controller.signal"),
    "CompareModal must pass AbortController signal to /api/chat/compare"
  );
  assert.ok(
    engineTabSrc.includes("battleAbortRef") &&
      engineTabSrc.includes("evalAbortRef") &&
      engineTabSrc.includes("signal: controller.signal"),
    "V4EngineTab must pass AbortController signal and clean up on unmount"
  );
});
