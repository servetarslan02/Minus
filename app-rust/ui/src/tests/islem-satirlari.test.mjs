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
const { default: Bubble } = await import("../components/chat/messages/AssistantMessageBubble.jsx");
const { upsertToolBlock } = await import("../utils/chat/chatHelpers.js");

const visible = (m, ctx = {}) =>
  renderToStaticMarkup(React.createElement(Bubble, { m, idx: 0, liveMetrics: {}, theme: "dark", ...ctx }))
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
  const started = upsertToolBlock([], { id: "a", name: "run_background_job", result: '{"job_id":"job_x1y2_3","pid":42}', done: true });
  assert.equal(started[0].bgJobId, "job_x1y2_3", "iş kimliği açılış ekiyle gelir");
  const job = { type: "tool", id: "j", name: "run_background_job", args: '{"command":"npm run dev"}', done: true, bgJobId: "job_1", isBackground: true, result: '{"job_id":"job_1","pid":42,"status":"running"}' };
  const look = (id) => ({ type: "tool", id, name: "view_background_job", args: '{"job_id":"job_1"}', done: true, result: '{"job_id":"job_1","pid":42,"status":"running","output":"hazır"}' });
  const text = visible(live([job, look("v1"), look("v2")]), { jobsById: new Map([["job_1", { job_id: "job_1", pid: 42, status: "running", started_at_ms: Date.now() }]]) });
  assert.equal(times(text, "npm run dev"), 1);
  assert.equal(times(text, "İşin çıktısına"), 0);
});

test("yazılan kod önceki ve yeni hâliyle sıralanır, henüz gelmeyen kısım silinmiş görünmez", async () => {
  const { liveEditRows } = await import("../components/chat/messages/ToolActivity.jsx");
  const before = "function f() {\n  a();\n  b();\n}";
  assert.deepEqual(liveEditRows(before, undefined).map((r) => r.type), ["wait", "wait", "wait", "wait"]);
  assert.deepEqual(liveEditRows(before, "function f() {\n  a();\n  yeni();\n").map((r) => [r.type, r.text]), [
    ["ctx", "function f() {"], ["ctx", "  a();"], ["add", "  yeni();"], ["wait", "  b();"], ["wait", "}"],
  ]);
});

test("aynı oturumda işlem satırı, dosya kutusu, genel bakış ve değişiklikler paneli aynı sayıyı verir", async () => {
  const { collectFileChanges } = await import("../utils/files/fileChanges.js");
  const { default: OverviewPanel } = await import("../components/chat/context/OverviewPanel.jsx");
  globalThis.window ??= { innerWidth: 1440, addEventListener() {}, removeEventListener() {} };
  const { default: ReviewPanel } = await import("../components/review/ReviewPanel.jsx");
  const file = (name, path, fileChanges, extra = {}) => ({ type: "tool", id: `${path}${fileChanges.length}${JSON.stringify(fileChanges)}`, name, args: JSON.stringify({ path }), done: true, result: "", fileChanges, startedAt: 1, ...extra });
  const change = (path, kind, added, removed, snapshot = null) => ({ path: `C:\\p\\${path}`, kind, added, removed, snapshot });
  const m = {
    role: "assistant",
    meta: {},
    blocks: [
      file("write_file", "fiyat.js", [change("fiyat.js", "created", 6, 0)]),
      file("edit_file", "sepet.js", [change("sepet.js", "modified", 2, 1, 7)]),
      file("edit_file", "sepet.js", [change("sepet.js", "modified", 3, 1, 7)]),
      file("edit_file", "yok.js", [], { isError: true, result: "bulunamadı" }),
      file("powershell", "", [change("eski.js", "deleted", 0, 9, 8)]),
    ],
  };
  const summary = collectFileChanges([m]);
  const text = (type, props) => renderToStaticMarkup(React.createElement(type, props)).replace(/<(script|style)[\s\S]*?<\/\1>/g, "").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
  const bubble = text(Bubble, { m, idx: 0, liveMetrics: {}, theme: "dark" });
  const overview = text(OverviewPanel, { messages: [m], fileSummary: summary });
  const review = text(ReviewPanel, { files: summary.files, allSessionFiles: summary.files, onWidthWanted: () => {}, width: 540 });
  const total = /\+9 −10/;
  assert.equal(bubble.match(new RegExp(total, "g"))?.length, 2, "işlem satırı ve dosya kutusu");
  assert.match(bubble, /3 dosya değiştirildi/);
  assert.match(overview, total);
  assert.match(review, total);
  for (const view of [renderToStaticMarkup(React.createElement(OverviewPanel, { messages: [m], fileSummary: summary })), renderToStaticMarkup(React.createElement(ReviewPanel, { files: summary.files, allSessionFiles: summary.files, onWidthWanted: () => {}, width: 540 }))]) {
    for (const kind of ["Yeni dosya", "Değişti", "Silindi"]) assert.equal(times(view, `aria-label="${kind}"`), 1, kind);
  }
});

test("hata metni çalışma klasöründeki dosyayı kısa yoluyla yazar, modele verilen ipucunu göstermez", async () => {
  const { readableOutput } = await import("../utils/chat/toolActivity.js");
  const raw = "Okuma hatası (Z:\\root\\work\\root\\calismalar\\sohbetler\\1a2-0\\src\\yok.js): bulunamadı\n\n[KURTARMA İPUCU: Önce find_files ile yolu doğrula.]";
  assert.equal(readableOutput(raw, "src/yok.js"), "Okuma hatası (src\\yok.js): bulunamadı");
  assert.equal(readableOutput("C:\\Oyun\\src\\a.js: hata, C:\\Oyun\\src\\a.json", "src/a.js"), "src/a.js: hata, C:\\Oyun\\src\\a.json");
  assert.equal(readableOutput("C:\\Oyun\\a.js", "C:\\Oyun\\a.js"), "C:\\Oyun\\a.js");
  const view = visible({ role: "assistant", blocks: [{ type: "tool", id: "e", name: "edit_file", args: '{"path":"src/yok.js"}', done: true, isError: true, result: raw }], meta: {} });
  assert.doesNotMatch(view, /KURTARMA|sohbetler/);
});

test("yanıt beklenirken tek gösterge vardır", () => {
  const html = renderToStaticMarkup(React.createElement(Bubble, { m: { role: "assistant", live: true, blocks: [], meta: { startTs: Date.now() } }, idx: 0, liveMetrics: {}, theme: "dark" }));
  assert.equal(times(html, 'class="mark'), 1);
  assert.doesNotMatch(html, /animate-bounce/);
  assert.match(html, /Yanıt hazırlanıyor/);
});
