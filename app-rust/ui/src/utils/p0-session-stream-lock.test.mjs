import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { registerHooks } from "node:module";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const hooksDir = path.resolve(__dirname, "..", "hooks");

// Node'da React component disinda gercek useChatStream.js modulunu yuklemek icin minimal useRef stub'i
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "react") {
      return {
        shortCircuit: true,
        url: "virtual:react-stub",
      };
    }
    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    if (url === "virtual:react-stub") {
      return {
        shortCircuit: true,
        format: "module",
        source: [
          "export function useRef(init){return {current:init};}",
          "export function createContext(d){return {Provider:()=>null,Consumer:()=>null,_currentValue:d};}",
          "export function forwardRef(fn){return fn;}",
          "export function memo(fn){return fn;}",
          "export function createElement(type,props,...children){return {type,props,children};}",
          "export default {useRef,createContext,forwardRef,memo,createElement};",
        ].join("\n"),
      };
    }
    return nextLoad(url, context);
  },
});

function createDeferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeHarness({ initialSessionId = "s1" } = {}) {
  const state = {
    sessionId: initialSessionId,
    streaming: false,
    messages: [],
    sessions: [],
  };
  const refs = {
    abortRef: { current: null },
    streamingRef: { current: false },
    activeSessionRef: { current: initialSessionId },
    atBottomRef: { current: true },
    autoSpeakRef: { current: false },
    turnRef: { current: { readSpeed: 0, writeSpeed: 0, lastStrataId: null } },
    inputRef: { current: null },
    sendMessageRef: { current: null },
    compactingRef: { current: false },
    modelLoadingRef: { current: false },
    enqueuePromptRef: { current: null },
  };
  const noop = () => {};
  const shared = {
    status: { active: { commands: {} } },
    input: "",
    setInput: noop,
    attachUrl: "",
    setAttachUrl: noop,
    attachedDocs: [],
    setAttachedDocs: noop,
    get streaming() {
      return state.streaming;
    },
    setStreaming: (v) => {
      state.streaming = v;
    },
    get sessionId() {
      return state.sessionId;
    },
    setSessionId: (v) => {
      state.sessionId = v;
    },
    get sessions() {
      return state.sessions;
    },
    setSessions: (updater) => {
      state.sessions = typeof updater === "function" ? updater(state.sessions) : updater;
    },
    get messages() {
      return state.messages;
    },
    setMessages: (updater) => {
      state.messages = typeof updater === "function" ? updater(state.messages) : updater;
    },
    setTokenMeta: noop,
    setSessionCtxById: noop,
    setQueuedItems: noop,
    setBrowserOpen: noop,
    setBrowserRefreshTick: noop,
    setSlashOpen: noop,
    setAtOpen: noop,
    setTodos: noop,
    setEditingIdx: noop,
    setEditDraft: noop,
    setRenamingId: noop,
    setRenameDraft: noop,
    setLatestCheckpoint: noop,
    effort: "medium",
    resetTurnMetrics: noop,
    loadSessions: noop,
    toast: noop,
    askConfirm: async () => false,
    renameDraft: "",
    runBuiltinSlashCommand: () => false,
    ...refs,
  };
  return { state, refs, shared };
}

test("P0-19: useSessionCrud resets streamingRef and abortRef synchronously on newChat and openSession", async () => {
  const src = fs.readFileSync(path.join(hooksDir, "useSessionCrud.js"), "utf8");
  assert.match(
    src,
    /const newChat[\s\S]*?abortRef\.current\?\.abort\(\);\s*[\s\S]*?abortRef\.current = null;\s*streamingRef\.current = false;\s*setStreaming\(false\);/,
    "newChat aktif akışta abortRef ve streamingRef'i senkron sıfırlamalı"
  );
  assert.match(
    src,
    /const openSession[\s\S]*?abortRef\.current\?\.abort\(\);\s*[\s\S]*?abortRef\.current = null;\s*streamingRef\.current = false;\s*setStreaming\(false\);/,
    "openSession aktif akışta abortRef ve streamingRef'i senkron sıfırlamalı"
  );
});

test("P0-19: useChatStream finally resets streamingRef even after session switch", () => {
  const src = fs.readFileSync(path.join(hooksDir, "useChatStream.js"), "utf8");
  assert.match(
    src,
    /else if \(abortRef\.current === ctrl\)[\s\S]*?abortRef\.current = null;[\s\S]*?streamingRef\.current = false;[\s\S]*?setStreaming\(false\);/,
    "useChatStream finally oturum değişmiş olsa bile streamingRef'i serbest bırakmalı"
  );
});

test("P0-19 real integration: useChatStream + useSessionCrud handle hanging stream -> newChat/openSession -> late finally without lock or clobber", async () => {
  const { useChatStream } = await import("../hooks/useChatStream.js");
  const { useSessionCrud } = await import("../hooks/useSessionCrud.js");

  const origFetch = globalThis.fetch;
  const sendCalls = [];
  const abortedSignals = [];
  const holdStreamClose = new Map();
  let nextSessionCounter = 2;

  globalThis.fetch = async (url, opts = {}) => {
    const u = String(url);
    if (u === "/api/sessions" && opts.method === "POST") {
      const id = `s${nextSessionCounter++}`;
      return {
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        text: async () => JSON.stringify({ id }),
        json: async () => ({ id }),
      };
    }
    if (u.endsWith("/send")) {
      const body = JSON.parse(opts.body || "{}");
      const entry = { url: u, content: body.content, started: createDeferred(), aborted: false };
      sendCalls.push(entry);
      const streamKey = body.content;
      const closeGate = holdStreamClose.get(streamKey) || createDeferred();
      holdStreamClose.set(streamKey, closeGate);
      entry.started.resolve();

      if (opts.signal) {
        opts.signal.addEventListener("abort", () => {
          entry.aborted = true;
          abortedSignals.push(streamKey);
        });
      }

      // Acik kalan SSE akisi: closeGate cozulene kadar askida kalir
      return {
        ok: true,
        status: 200,
        headers: { get: () => "text/event-stream" },
        body: new ReadableStream({
          start(controller) {
            closeGate.promise.then(
              () => {
                controller.enqueue(new TextEncoder().encode('data: {"type":"done"}\n\n'));
                controller.close();
              },
              (err) => controller.error(err)
            );
          },
        }),
      };
    }
    return {
      ok: true,
      status: 200,
      headers: { get: () => "application/json" },
      text: async () => JSON.stringify({ items: [], messages: [] }),
      json: async () => ({ items: [], messages: [] }),
    };
  };

  try {
    const h = makeHarness({ initialSessionId: "s1" });
    const stream = useChatStream(h.shared);
    const crud = useSessionCrud(h.shared);
    h.refs.sendMessageRef.current = stream.sendMessage;

    // 1) s1 uzerinde askida kalan akis baslat
    const s1Gate = createDeferred();
    holdStreamClose.set("msg-s1", s1Gate);
    const p1 = stream.sendMessage("msg-s1");
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(h.refs.streamingRef.current, true);
    assert.ok(h.refs.abortRef.current, "s1 abortRef atanmis olmali");

    // 2) Akis surerken newChat() cagir
    crud.newChat();
    assert.equal(h.refs.streamingRef.current, false, "newChat streamingRef'i senkron serbest birakmali");
    assert.equal(h.refs.abortRef.current, null, "newChat abortRef'i senkron temizlemeli");
    assert.equal(h.state.streaming, false, "newChat streaming state'i false yapmali");
    assert.deepEqual(abortedSignals, ["msg-s1"], "newChat onceki AbortController'i iptal etmeli");

    // 3) Eski akisin finally blogu henuz calismamisken yeni mesaj gonderilebilmeli (yeni s2 oturumu)
    const s2Gate = createDeferred();
    holdStreamClose.set("msg-s2", s2Gate);
    const p2 = stream.sendMessage("msg-s2");
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(sendCalls.length, 2, "newChat sonrasi ikinci sendMessage kilitlenmeden fetch'e cikmali");
    assert.equal(h.refs.streamingRef.current, true);
    const s2Ctrl = h.refs.abortRef.current;

    // 4) Eski s1 akisinin finally'si GEC calisir — s2'nin kilidini ve abortRef'ini BOZMAMALI
    s1Gate.reject(Object.assign(new Error("Aborted"), { name: "AbortError" }));
    await p1;
    assert.equal(h.refs.streamingRef.current, true, "eski s1 finally aktif s2 streamingRef'i bozmamali");
    assert.equal(h.refs.abortRef.current, s2Ctrl, "eski s1 finally aktif s2 abortRef'i silmemeli");

    // 5) s2 akirken openSession("s3") cagir ve s2'nin gec finally'sini test et
    await crud.openSession("s3");
    assert.equal(h.refs.streamingRef.current, false, "openSession streamingRef'i senkron serbest birakmali");
    assert.equal(h.refs.abortRef.current, null, "openSession abortRef'i senkron temizlemeli");
    s2Gate.reject(Object.assign(new Error("Aborted"), { name: "AbortError" }));
    await p2;

    // 6) openSession("s3") sonrasi yeni sendMessage calismali ve temiz kapanmali
    const s3Gate = createDeferred();
    holdStreamClose.set("msg-s3", s3Gate);
    const p3 = stream.sendMessage("msg-s3");
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(sendCalls.length, 3, "openSession sonrasi sendMessage kilitlenmeden fetch'e cikmali");

    // 7) Biri activeSessionRef'i abortRef'i sifirlamadan degistirse bile else-if dali kilidi acmali
    h.refs.activeSessionRef.current = "s4";
    s3Gate.resolve();
    await p3;
    assert.equal(h.refs.streamingRef.current, false, "else-if (abortRef === ctrl) dali streamingRef'i serbest birakmali");
    assert.equal(h.refs.abortRef.current, null, "else-if dali abortRef'i null yapmali");
    assert.equal(h.state.streaming, false, "else-if dali streaming state'i false yapmali");
  } finally {
    globalThis.fetch = origFetch;
  }
});
