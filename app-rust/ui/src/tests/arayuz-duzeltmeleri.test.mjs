import test from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

// Kancayı bileşen dışında çalıştıran küçük React taklidi: durum `cells` içinde, çağrı sırasıyla tutulur.
globalThis.__react = { cells: [], at: 0 };
registerHooks({
  resolve: (s, c, next) => (s === "react" ? { shortCircuit: true, url: "virtual:react-stub" } : next(s, c)),
  load: (u, c, next) =>
    u === "virtual:react-stub"
      ? {
          shortCircuit: true,
          format: "module",
          source: `
            const r = globalThis.__react;
            const cell = (init) => { const i = r.at++; if (!(i in r.cells)) r.cells[i] = init(); return i; };
            export const useState = (v) => { const i = cell(() => (typeof v === "function" ? v() : v)); return [r.cells[i], (n) => { r.cells[i] = typeof n === "function" ? n(r.cells[i]) : n; }]; };
            export const useRef = (v) => r.cells[cell(() => ({ current: v }))];
            export const useEffect = () => {}; export const useCallback = (f) => f; export const useMemo = (f) => f();
            export const createContext = () => ({}); export const forwardRef = (f) => f; export const memo = (f) => f; export const createElement = () => null;
            export default {};`,
        }
      : next(u, c),
});
function mount(hook, params) {
  const cells = [];
  return () => {
    Object.assign(globalThis.__react, { cells, at: 0 });
    return hook(params);
  };
}

const { upsertToolBlock, foldTr, freeName } = await import("../utils/chat/chatHelpers.js");
const { markdownUrlTransform } = await import("../utils/chat/safeHtml.js");
const { useStudioNotesSystem } = await import("../hooks/studio/useStudioNotesSystem.js");
const { useStudioCore } = await import("../hooks/studio/useStudioCore.js");
const { useAttachments } = await import("../hooks/chat/useAttachments.js");
const { useChatCommands } = await import("../hooks/chat/useChatCommands.js");

const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { "Content-Type": "application/json" } });
const calls = [];
let answer = () => ({ ok: true });
globalThis.fetch = async (url, opts = {}) => {
  calls.push([String(url), opts.body ? JSON.parse(opts.body) : null, opts.signal]);
  const r = answer(String(url), opts);
  return r instanceof Response ? r : json(r);
};

test("aynı aracın iki çağrısı ayrı kart kalır", () => {
  let b = [];
  for (const id of ["a", "b"]) b = upsertToolBlock(b, { id, name: "edit_file", argsReplace: `{"path":"${id}.rs"}`, done: false });
  for (const id of ["a", "b"]) b = upsertToolBlock(b, { id, name: "edit_file", result: `sonuç ${id}`, done: true });
  assert.deepEqual(b.map((x) => [x.args, x.result]), [['{"path":"a.rs"}', "sonuç a"], ['{"path":"b.rs"}', "sonuç b"]]);

  // Canlı akış: geçici kimlikle başlar, gerçek kimlikle kesinleşir.
  let live = [];
  for (const [id, part] of [["call_0_0", '{"p":1'], ["call_0_1", '{"p":2'], ["call_0_0", "}"]]) live = upsertToolBlock(live, { id, name: "read_file", argsDelta: part, partial: true });
  live = upsertToolBlock(live, { id: "x1", name: "read_file", argsReplace: '{"p":1}', partial: false });
  live = upsertToolBlock(live, { id: "x2", name: "read_file", argsReplace: '{"p":2}', partial: false });
  assert.deepEqual(live.map((x) => [x.id, x.args]), [["x1", '{"p":1}'], ["x2", '{"p":2}']]);
  // Kimliksiz parça adıyla bulunur.
  assert.equal(upsertToolBlock(live, { name: "read_file", resultDelta: "s" }).length, 2);
});

test("yerel görsel yolu gösterilir, bağlantı olarak açılmaz", () => {
  for (const p of ["C:\\Oyun\\a.png", "C:/Oyun/a.png", "D:%5COyun%5Ca.png"]) {
    assert.equal(markdownUrlTransform(p, "src"), p);
    assert.equal(markdownUrlTransform(p, "href"), "");
  }
  assert.equal(markdownUrlTransform("file:///C:/a.png", "src"), "");
});

test("Türkçe arama ve boş ad", () => {
  assert.ok(foldTr("IŞIK ve İstanbul.md").includes(foldTr("ışık")) && foldTr("İSTANBUL").includes(foldTr("istanbul")));
  assert.equal(freeName("yeni-not.md", ["Yeni-Not.md", "yeni-not-2.md"]), "yeni-not-3.md");
  assert.equal(freeName("yeni-not.md", []), "yeni-not.md");
});

test("kaydedilemeyen not kaydedilmiş sayılmaz, yeni not eskisini ezmez", async () => {
  const notes = mount(useStudioNotesSystem, { setBusy() {}, toast() {} });
  answer = () => ({ notes: [{ name: "yeni-not.md" }] });
  await notes().loadNotes();
  notes().newNote();
  assert.equal(notes().noteName, "yeni-not-2.md");
  notes().setNoteContent("yazdıklarım");
  answer = () => json({ error: "disk dolu" }, 500);
  await notes().saveNote();
  assert.notEqual(notes().savedNote.content, notes().noteContent);
  answer = () => ({ ok: true, notes: [] });
  await notes().saveNote();
  assert.equal(notes().savedNote.content, "yazdıklarım");
});

test("bir ayar dosyası kaydedilince ötekindeki yazı durur", async () => {
  const core = mount(useStudioCore, { setBusy() {}, toast() {}, tab: "agent", askConfirm: async () => true });
  const disk = { yaml_raw: "models: {}", kurallar: "eski kural", tarayici_ayar: "{}" };
  answer = (u, o) => (o.method === "POST" ? (Object.assign(disk, JSON.parse(o.body)), { ok: true }) : { ...disk });
  await core().loadConfig();
  core().setKurallar("yeni kural");
  core().setYamlRaw("models: {a: {}}");
  await core().saveConfig({ yaml_raw: core().yamlRaw }, "qwen4.yaml");
  assert.deepEqual([core().yamlRaw, core().kurallar], ["models: {a: {}}", "yeni kural"]);
  await core().loadConfig(true);
  assert.equal(core().kurallar, "eski kural", "Yenile düğmesi diski gösterir");
});

test("görselli mesaj kuyrukta görselini kaybetmez, başka mesaja yapışmaz", async () => {
  const st = { input: "buna bak", url: "data:image/png;base64,AAAA", toasts: [] };
  const hook = mount(useAttachments, {
    sessionId: "s", activeSessionRef: { current: "s" }, attachUrl: st.url, attachedDocs: [], setAttachedDocs() {}, setQueuedItems() {},
    setInput: (v) => (st.input = v), setAttachUrl: (v) => (st.url = v), toast: (m) => st.toasts.push(m),
  });
  calls.length = 0;
  await hook().enqueuePrompt("buna bak");
  assert.deepEqual([calls.length, st.input, st.toasts.length], [0, "buna bak", 1]);
});

test("sunucunun almadığı görsel türü çevrilir", async () => {
  let drawn = null;
  globalThis.createImageBitmap = async () => ({ width: 6144, height: 1000 });
  globalThis.OffscreenCanvas = class {
    constructor(w, h) { drawn = [w, h]; }
    getContext() { return { fillRect() {}, drawImage() {} }; }
    async convertToBlob(o) { return { type: o.type }; }
  };
  globalThis.FileReader = class { readAsDataURL(b) { this.result = `data:${b.type};base64,AA`; this.onload(); } };
  let url = "";
  const attach = (file) => mount(useAttachments, { setAttachUrl: (v) => (url = v), toast() {} })().attachImageFile(file);
  await attach({ type: "image/bmp", size: 1000 });
  assert.deepEqual([url, drawn], ["data:image/jpeg;base64,AA", [3072, 500]]);
  await attach({ type: "image/png", size: 9 * 1024 * 1024 });
  assert.ok(url.startsWith("data:image/jpeg"), "8 MB üstü küçültülür");
  await attach({ type: "image/png", size: 1000 });
  assert.ok(url.startsWith("data:image/png"), "küçük PNG olduğu gibi gider");
});

test("/effort en üstte takılmaz, /compact 30 saniyede kesilmez", async () => {
  let effort = "xhigh";
  const cmds = () => mount(useChatCommands, { effort, setEffort: (v) => (effort = v), toast() {}, messages: [1, 2], sessionId: "s", setCompacting() {}, openSession() {} })();
  cmds().runBuiltinSlashCommand("effort", "");
  assert.equal(effort, "off");
  cmds().runBuiltinSlashCommand("effort", "max");
  assert.equal(effort, "xhigh");
  calls.length = 0;
  answer = () => ({ ok: true, reason: "gerek yok" });
  const real = AbortSignal.timeout;
  const limits = [];
  AbortSignal.timeout = (ms) => (limits.push(ms), real.call(AbortSignal, ms));
  await cmds().runCompactSession();
  AbortSignal.timeout = real;
  assert.ok(calls[0][0].endsWith("/compact"));
  assert.deepEqual(limits, []);
});
