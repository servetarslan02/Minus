import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (rel) => fs.readFileSync(new URL(rel, import.meta.url), "utf8");

const compareSrc = ["../components/compare/CompareModal.jsx", "../components/compare/useCompareState.js", "../components/compare/useRunCompare.js"].map(read).join("\n");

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

test("CompareModal cancels in-flight requests with AbortController", () => {
  assert.ok(
    compareSrc.includes("new AbortController()") && compareSrc.includes("signal: controller.signal"),
    "CompareModal must pass AbortController signal to /api/chat/compare"
  );
});
