import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (rel) => fs.readFileSync(new URL(rel, import.meta.url), "utf8");

const artifactSrc = read("../components/ArtifactDrawer.jsx");
const cmdPaletteSrc = read("../components/CommandPalette.jsx");
const chatCmdsSrc = read("../hooks/useChatCommands.js");
const appSrc = read("../App.jsx");

test("ArtifactDrawer disables scripts for SVG previews", () => {
  assert.ok(
    artifactSrc.includes('sandbox={artifact.lang === "svg" ? "" : "allow-scripts"}'),
    "ArtifactDrawer must run SVG previews with empty sandbox (no scripts)"
  );
});

test("useChatCommands /effort includes medium", () => {
  assert.ok(
    chatCmdsSrc.includes('const order = ["off", "low", "medium", "high", "xhigh"];'),
    "/effort slash command must include medium level"
  );
});

test("CommandPalette filters before slicing DOM results", () => {
  assert.ok(!cmdPaletteSrc.includes('models.filter((x) => x.kind !== "embedding").slice(0, 12)'));
  assert.ok(!cmdPaletteSrc.includes("skills.slice(0, 20)"));
  assert.ok(!cmdPaletteSrc.includes("sessions.slice(0, 15)"));
  assert.ok(cmdPaletteSrc.includes("actions.slice(0, 40)"));
});

test("App.jsx re-enqueues popped message on busy race and memoizes fileSummary", () => {
  assert.ok(
    appSrc.includes("Pop edilmiş mesajı düşürme"),
    "App.jsx must re-enqueue popped messages when busy state returns during drain delay"
  );
  assert.ok(
    appSrc.includes("useMemo(\n    () => extractSessionFileChanges(messages, acceptedCount),") ||
      appSrc.includes("extractSessionFileChanges(messages, acceptedCount),"),
    "App.jsx must memoize extractSessionFileChanges"
  );
  assert.ok(appSrc.includes("const currentSessionCtx = sessionId ? sessionCtxById[sessionId] || 0 : 0;"));
});

test("DiffDrawer guards stale async diffs and includes createdInSession in memo deps", () => {
  const diffSrc = read("../components/DiffDrawer.jsx");
  assert.ok(diffSrc.includes("loadReqIdRef.current"));
  assert.ok(diffSrc.includes("}, [data, file?.toolDiff, file?.createdInSession]);"));
});

test("MarkdownBlock disables scripts for inline SVG previews", () => {
  const mdSrc = read("../components/MarkdownBlock.jsx");
  assert.ok(
    mdSrc.includes('sandbox={rawLang === "svg" ? "" : "allow-scripts"}'),
    "MarkdownBlock must run inline SVG previews with empty sandbox (no scripts)"
  );
});

test("MermaidBlock cleans up copy timer and KaggleJobsWidget skips hidden polling", () => {
  const mermaidSrc = read("../components/MermaidBlock.jsx");
  const kaggleSrc = read("../components/chat/KaggleJobsWidget.jsx");
  assert.ok(mermaidSrc.includes("clearTimeout(copyTimerRef.current)"));
  assert.ok(mermaidSrc.includes("mermaidReady = null;"));
  assert.ok(kaggleSrc.includes("document.hidden"));
});

test("DataTableCard scopes auth headers to local API, caps size, deduplicates CSV headers, and uses tr-TR search", () => {
  const dtSrc = read("../components/DataTableCard.jsx");
  assert.ok(dtSrc.includes("isLocalApi ? { headers: getAuthHeaders() } : { credentials: \"omit\" }"));
  assert.ok(dtSrc.includes("MAX_TABLE_BYTES = 5 * 1024 * 1024"));
  assert.ok(dtSrc.includes("const seenCols = new Map();"));
  assert.ok(dtSrc.includes('toLocaleLowerCase("tr-TR")'));
});

test("MarkdownBlock avoids auto-running HTML and avoids auto-embedding external links", () => {
  const mdSrc = read("../components/MarkdownBlock.jsx");
  assert.ok(mdSrc.includes('rawLang === "html" || rawLang === "htm" ? "code" : "preview"'));
  assert.ok(mdSrc.includes('referrerPolicy="no-referrer"'));
  assert.ok(mdSrc.includes("if (!isExternalHttp &&"));
});

test("ArtifactDrawer uses local MermaidBlock instead of external CDN", () => {
  assert.ok(!artifactSrc.includes("cdn.jsdelivr.net"));
  assert.ok(artifactSrc.includes('const MermaidBlock = lazy(() => import("./MermaidBlock.jsx"))'));
});

test("Model3DViewer avoids WebGL re-init on expand, pauses when hidden, and cleans timers", () => {
  const m3dSrc = read("../components/Model3DViewer.jsx");
  assert.ok(m3dSrc.includes("}, [mediaUrl, ext]);"));
  assert.ok(m3dSrc.includes("document.hidden"));
  assert.ok(m3dSrc.includes("applyLoaderAuth"));
  assert.ok(m3dSrc.includes("clearTimeout(snapTimerRef.current)"));
  assert.ok(m3dSrc.includes("frameCameraOnObject"));
});

test("useChatStream executes builtin slash commands before streaming early return", () => {
  const streamSrc = read("../hooks/useChatStream.js");
  const slashPos = streamSrc.indexOf("runBuiltinSlashCommand(cmd, rest)");
  const guardPos = streamSrc.indexOf("if (!isReattach && !isSteer && (streaming || streamingRef?.current)) return;");
  assert.ok(slashPos > 0 && guardPos > slashPos, "Builtin slash commands must run before streaming guard");
});

test("DiffDrawer cleans up resize listeners on unmount and clears stale data on file switch", () => {
  const diffSrc = read("../components/DiffDrawer.jsx");
  assert.ok(diffSrc.includes("resizeCleanupRef.current?.();"));
  assert.ok(diffSrc.includes("setData(null);"));
});

test("main.jsx provides RootErrorBoundary and minus:live-error global dispatch", () => {
  const mainSrc = read("../main.jsx");
  assert.ok(mainSrc.includes("class RootErrorBoundary"));
  assert.ok(mainSrc.includes('new CustomEvent("minus:live-error"'));
});

test("CommandPalette and ChatOutline use Turkish locale-aware case folding", () => {
  const outlineSrc = read("../components/chat/ChatOutline.jsx");
  assert.ok(cmdPaletteSrc.includes('toLocaleLowerCase("tr-TR")'));
  assert.ok(outlineSrc.includes('toLocaleLowerCase("tr-TR")'));
});
