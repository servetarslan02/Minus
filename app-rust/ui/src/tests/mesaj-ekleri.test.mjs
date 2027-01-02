import test from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

// React bileşeni dışında gerçek kancaları çağırmak için küçük useRef taklidi
registerHooks({
  resolve: (s, c, next) => (s === "react" ? { shortCircuit: true, url: "virtual:react-stub" } : next(s, c)),
  load: (u, c, next) =>
    u === "virtual:react-stub"
      ? {
          shortCircuit: true,
          format: "module",
          source: "export const useRef=(i)=>({current:i});export const createContext=()=>({});export const forwardRef=(f)=>f;export const memo=(f)=>f;export const createElement=()=>null;export default {};",
        }
      : next(u, c),
});

const { useSessionCrud } = await import("../hooks/session/useSessionCrud.js");
const { useMessageActions } = await import("../hooks/chat/useMessageActions.js");
const { useChatStream } = await import("../hooks/chat/useChatStream.js");

const sends = [];
let queued = null;
let sendStatus = 200;
const requeued = [];
globalThis.fetch = async (url, opts = {}) => {
  const u = String(url);
  const json = (b) => new Response(JSON.stringify(b), { headers: { "Content-Type": "application/json" } });
  if (u.endsWith("/send")) {
    sends.push(JSON.parse(opts.body));
    if (sendStatus !== 200) return new Response('{"error":"Çalışan model yok"}', { status: sendStatus });
    return new Response("data: [DONE]\n\n", { headers: { "Content-Type": "text/event-stream" } });
  }
  if (u.endsWith("/pop")) {
    const item = queued;
    queued = null;
    return json({ ok: true, item });
  }
  if (u.includes("/api/queue/") && opts.method === "POST") {
    requeued.push(JSON.parse(opts.body).content);
    return json({ ok: true, id: 77 });
  }
  if (/\/api\/sessions\/s1\?/.test(u)) return json({ messages: [{ position: 0, message: { role: "user", content: "selam" } }] });
  return json({ ok: true, is_processing: false, strata_last: { id: Math.random() } });
};

function chat() {
  const st = { messages: [], input: "", attachUrl: "", attachedDocs: [], editDraft: "", toasts: [] };
  const noop = () => {};
  const set = (k) => (v) => {
    st[k] = typeof v === "function" ? v(st[k]) : v;
  };
  const refs = {};
  for (const k of ["abortRef", "atBottomRef", "autoSpeakRef", "inputRef", "sendMessageRef", "compactingRef", "modelLoadingRef", "enqueuePromptRef"]) {
    refs[k] = { current: null };
  }
  Object.assign(refs, { activeSessionRef: { current: "s1" }, streamingRef: { current: false }, turnRef: { current: {} } });
  const params = () => ({
    ...refs, ...st, sessions: [], sessionId: "s1", streaming: false, effort: "low", renameDraft: "Yeni ad",
    status: {}, askConfirm: async () => true, toast: (m, k) => st.toasts.push([m, k]), runBuiltinSlashCommand: () => false,
    setMessages: set("messages"), setInput: set("input"), setAttachUrl: set("attachUrl"), setAttachedDocs: set("attachedDocs"), setEditDraft: set("editDraft"),
    ...Object.fromEntries(
      ["setStreaming", "setSessionId", "setSessions", "setSessionCtxById", "setQueuedItems", "setBrowserOpen", "setBrowserRefreshTick", "setSlashOpen", "setAtOpen", "setTodos", "setEditingIdx", "setRenamingId", "setRenameDraft", "setLatestCheckpoint", "resetTurnMetrics", "loadSessions"].map((k) => [k, noop])
    ),
  });
  refs.sendMessageRef.current = (...a) => useChatStream(params()).sendMessage(...a);
  return { st, send: refs.sendMessageRef.current, actions: () => useMessageActions(params()), crud: () => useSessionCrud(params()) };
}

const doc = { filename: "rapor.txt", text: "BELGE İÇERİĞİ", chars: 13 };
const image = "data:image/png;base64,AAAA";

test("yıldızlama ve yeniden adlandırma hatasız biter", async () => {
  const { crud, st } = chat();
  await crud().toggleStarSession({ id: "s1" });
  await crud().commitRenameSession({ id: "s1", title: "Eski" });
  assert.deepEqual(st.toasts.map((t) => t[0]), ["Sohbet yeniden adlandırıldı."]);
});

test("yeniden üretme, düzenleme ve geri alma belgeyi ve görseli korur", async () => {
  const { st, send, actions } = chat();
  Object.assign(st, { input: "Özetle", attachedDocs: [doc], attachUrl: image });
  sends.length = 0;
  await send();
  const first = sends[0];
  assert.ok(first.content.includes("BELGE İÇERİĞİ") && first.image_data_url === image);

  Object.assign(st, { input: "hazırladığım yeni soru", attachedDocs: [{ ...doc, filename: "baska.txt" }] });
  await actions().regenerateFromAssistant(1);
  assert.deepEqual(sends[1], first, "aynı istek gider");
  assert.equal(st.input, "hazırladığım yeni soru", "kutudaki yazı silinmez");
  assert.equal(st.attachedDocs[0].filename, "baska.txt");

  actions().startEditMessage(0);
  assert.equal(st.editDraft, "Özetle", "ek etiketi düzenlenecek metne karışmaz");
  st.editDraft = "Madde madde özetle";
  await actions().saveEditAndResend(0);
  assert.ok(sends[2].content.includes("BELGE İÇERİĞİ") && sends[2].content.endsWith("Madde madde özetle"));
  assert.equal(sends[2].image_data_url, image);

  await actions().rewindMessage(0);
  assert.deepEqual([st.input, st.attachedDocs, st.attachUrl], ["Madde madde özetle", [doc], image]);
});

test("kuyruktan giden mesaj kutudaki yazıyı silmez", async () => {
  const { st, send } = chat();
  sends.length = 0;
  queued = { id: 1, content: "sıradaki iş" };
  await send("ilk iş");
  Object.assign(st, { input: "yazmaya devam ediyorum", attachUrl: image });
  await new Promise((r) => setTimeout(r, 500));
  assert.deepEqual(sends.map((s) => s.content), ["ilk iş", "sıradaki iş"]);
  assert.equal(sends[1].image_data_url, undefined);
  assert.deepEqual([st.input, st.attachUrl], ["yazmaya devam ediyorum", image]);
});

test("gönderilemeyen mesaj kutuya döner, kuyruk boşa harcanmaz", async () => {
  const { st, send } = chat();
  Object.assign(st, { input: "uzun uzun yazılmış soru", attachedDocs: [doc], attachUrl: image });
  sends.length = 0;
  queued = { id: 1, content: "sıradaki iş" };
  sendStatus = 503;
  await send();
  await new Promise((r) => setTimeout(r, 350));
  assert.deepEqual([st.input, st.attachedDocs, st.attachUrl], ["uzun uzun yazılmış soru", [doc], image]);
  assert.equal(sends.length, 1);
  assert.ok(queued, "kuyruktaki mesaj yerinde durur");
  requeued.length = 0;
  Object.assign(st, { input: "yeni taslak", attachedDocs: [], attachUrl: "" });
  await send("kuyruktan gelen");
  sendStatus = 200;
  assert.deepEqual([requeued, st.input], [["kuyruktan gelen"], "yeni taslak"]);
  queued = null;
});

test("açık sohbet yenilenince ekran ve kutu silinmez", async () => {
  const { st, crud } = chat();
  Object.assign(st, { messages: [{ role: "user", content: "selam" }], attachedDocs: [doc], attachUrl: image, editDraft: "düzeltme" });
  const opening = crud().openSession("s1");
  assert.equal(st.messages.length, 1);
  await opening;
  assert.deepEqual([st.attachedDocs, st.attachUrl, st.editDraft], [[doc], image, "düzeltme"]);
});
