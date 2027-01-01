import test from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { readFileSync } from "node:fs";
import { transformSync } from "rolldown/experimental";

registerHooks({
  load: (url, context, next) =>
    url.endsWith(".jsx")
      ? { shortCircuit: true, format: "module", source: transformSync(url, readFileSync(new URL(url), "utf8"), { lang: "jsx", jsx: { runtime: "automatic" } }).code }
      : next(url, context),
});
const React = await import("react");
const { renderToStaticMarkup } = await import("react-dom/server");
const { default: Bubble } = await import("../components/chat/AssistantMessageBubble.jsx");

const visible = (m, ctx = {}) =>
  renderToStaticMarkup(React.createElement(Bubble, { m, idx: 0, ctx: { messages: [], liveMetrics: {}, theme: "dark", ...ctx } }))
    .replace(/<[^>]+>/g, "")
    .replace(/&gt;/g, ">").replace(/&amp;/g, "&").replace(/&quot;/g, '"').replace(/&#x27;/g, "'");
const times = (text, part) => text.split(part).length - 1;
const shell = (command, extra = {}) => ({ type: "tool", id: command, name: "powershell", args: JSON.stringify({ command }), done: true, result: "", startedAt: 1, ...extra });
const live = (blocks) => ({ role: "assistant", live: true, blocks, meta: {} });

const LONG = "npm test -- --reporter=verbose src/sepet.test.js src/fiyat.test.js src/odeme.test.js 2>&1 | Select-Object -First 40";

test("çalışan komut ekranda bir kez yazar", () => {
  for (const command of ["npm run build", LONG]) {
    const head = command.slice(0, 13);
    const states = {
      yazılırken: shell(command, { done: false, partial: true }),
      çalışırken: shell(command, { done: false }),
      "çıktı akarken": shell(command, { done: false, stdout: "derleniyor\n" }),
    };
    for (const [state, block] of Object.entries(states)) {
      assert.equal(times(visible(live([block])), head), 1, `tek komut, ${state}: ${head}`);
      const group = visible(live([shell("dir"), { type: "reasoning", text: "şimdi derleyeyim" }, block]));
      assert.equal(times(group, head), 1, `grupta, ${state}: ${head}`);
    }
  }
});

test("bitmiş komut yeniden açılan sohbette bir kez yazar, bitmeyen çalışıyor görünmez", () => {
  const done = { role: "assistant", blocks: [shell(LONG, { result: "tamam" })], meta: {} };
  assert.equal(times(visible(done), LONG.slice(0, 13)), 1);
  const stopped = visible({ role: "assistant", blocks: [shell("npm run dev", { aborted: true })], meta: {} });
  assert.match(stopped, /durduruldu/);
  assert.doesNotMatch(stopped, /Çalışıyor/);
});

test("arka plan işinin güncel çıktısı kendi satırında kalır, işe her bakış yeni satır açmaz", () => {
  const job = { type: "tool", id: "j", name: "run_background_job", args: '{"command":"npm run dev"}', done: true, bgJobId: "job_1", isBackground: true, result: '{"job_id":"job_1","pid":42,"status":"running"}' };
  const look = (id) => ({ type: "tool", id, name: "view_background_job", args: '{"job_id":"job_1"}', done: true, result: '{"job_id":"job_1","pid":42,"status":"running","output":"hazır"}' });
  const text = visible(live([job, look("v1"), look("v2")]), { slots: { bg_jobs: [{ job_id: "job_1", pid: 42, status: "running", started_at_ms: Date.now() }] } });
  assert.equal(times(text, "npm run dev"), 1);
  assert.equal(times(text, "İşin çıktısına"), 0);
});

test("yazılan kod önceki ve yeni hâliyle sıralanır, henüz gelmeyen kısım silinmiş görünmez", async () => {
  const { liveEditRows } = await import("../components/chat/ToolActivity.jsx");
  const before = "function f() {\n  a();\n  b();\n}";
  assert.deepEqual(liveEditRows(before, undefined).map((r) => r.type), ["wait", "wait", "wait", "wait"]);
  assert.deepEqual(liveEditRows(before, "function f() {\n  a();\n  yeni();\n").map((r) => [r.type, r.text]), [
    ["ctx", "function f() {"], ["ctx", "  a();"], ["add", "  yeni();"], ["wait", "  b();"], ["wait", "}"],
  ]);
});
