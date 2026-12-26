import test from "node:test";
import assert from "node:assert/strict";
import { readSseStream } from "./sseReader.js";
import { createApplyEventBatch } from "./sseEventBatch.js";
import { appendBlock, summarizeToolArgs, upsertToolBlock } from "./chatHelpers.js";

function makeChunkReader(chunks, throwOnEnd = null) {
  const enc = new TextEncoder();
  let idx = 0;
  return {
    async read() {
      if (idx < chunks.length) {
        return { value: enc.encode(chunks[idx++]), done: false };
      }
      if (throwOnEnd) {
        const err = throwOnEnd;
        throwOnEnd = null;
        throw err;
      }
      return { value: undefined, done: true };
    },
  };
}

test("readSseStream flushes trailing line without newline and handles CRLF", async () => {
  const received = [];
  const reader = makeChunkReader([
    'data: {"type":"message_chunk","content":"mer"}\r\n',
    'data: {"type":"message_chunk","content":"haba"}',
  ]);
  await readSseStream(reader, (batch) => received.push(...batch));
  assert.equal(received.length, 2);
  assert.equal(received[0].content, "mer");
  assert.equal(received[1].content, "haba");
});

test("readSseStream flushes buffered events even when reader throws", async () => {
  const received = [];
  const reader = makeChunkReader(
    ['data: {"type":"message_chunk","content":"ilk"}\n'],
    new Error("network drop")
  );
  await assert.rejects(
    () => readSseStream(reader, (batch) => received.push(...batch)),
    /network drop/
  );
  assert.equal(received.length, 1);
  assert.equal(received[0].content, "ilk");
});

test("createApplyEventBatch runs side-effects once even under React StrictMode double updater", () => {
  let messages = [{ role: "assistant", blocks: [], meta: {} }];
  let browserOpenCalls = 0;
  let refreshTickCalls = 0;
  const turnRef = { current: { decoded: 0, reasonTokens: 0 } };
  const turnMeta = {};
  const autoSpeakRef = { current: false };

  // Simulates React StrictMode invoking setMessages updater twice
  const setMessages = (updater) => {
    updater(messages);
    messages = updater(messages);
  };

  const applyBatch = createApplyEventBatch({
    sid: "s1",
    isReattach: false,
    startTs: 1000,
    turnMeta,
    turnRef,
    autoSpeakRef,
    setMessages,
    setTokenMeta: () => {},
    setSessionCtxById: () => {},
    setBrowserOpen: () => {
      browserOpenCalls += 1;
    },
    setBrowserRefreshTick: () => {
      refreshTickCalls += 1;
    },
  });

  applyBatch([
    { type: "message_chunk", content: "selam" },
    { type: "reasoning", content: "düşünce" },
    { type: "browser_event" },
  ]);

  assert.equal(turnRef.current.decoded, 1);
  assert.equal(turnRef.current.reasonTokens, 1);
  assert.equal(browserOpenCalls, 1);
  assert.equal(refreshTickCalls, 1);
  assert.equal(messages[0].blocks.length, 2);
  assert.equal(messages[0].blocks[0].text, "selam");
  assert.equal(messages[0].blocks[1].text, "düşünce");
});

test("summarizeToolArgs handles null, primitive JSON, and object args safely", () => {
  assert.equal(summarizeToolArgs("null"), "null");
  assert.equal(summarizeToolArgs("42"), "42");
  assert.equal(summarizeToolArgs('{"command":"git status"}'), "git status");
  assert.equal(summarizeToolArgs({ path: "/tmp/test.txt" }), "/tmp/test.txt");
});

test("appendBlock and upsertToolBlock preserve block order and update in place", () => {
  let blocks = appendBlock([], "text", "A");
  blocks = appendBlock(blocks, "text", "B");
  assert.equal(blocks.length, 1);
  assert.equal(blocks[0].text, "AB");

  blocks = upsertToolBlock(blocks, { id: "t1", name: "shell", argsDelta: '{"cmd":', partial: true });
  blocks = upsertToolBlock(blocks, { id: "t1", name: "shell", argsDelta: '"ls"}', done: true, result: "ok" });
  assert.equal(blocks.length, 2);
  assert.equal(blocks[1].args, '{"cmd":"ls"}');
  assert.equal(blocks[1].result, "ok");
  assert.equal(blocks[1].done, true);
});

test("createApplyEventBatch handles context_compacted and updates sessionCtxById", () => {
  let messages = [{ role: "assistant", blocks: [], meta: {} }];
  let ctxMap = { s1: 120000 };
  const applyBatch = createApplyEventBatch({
    sid: "s1",
    isReattach: false,
    startTs: 1000,
    turnMeta: {},
    turnRef: { current: { decoded: 0, reasonTokens: 0 } },
    autoSpeakRef: { current: false },
    setMessages: (updater) => {
      messages = updater(messages);
    },
    setTokenMeta: () => {},
    setSessionCtxById: (updater) => {
      ctxMap = updater(ctxMap);
    },
    setBrowserOpen: () => {},
    setBrowserRefreshTick: () => {},
  });

  applyBatch([
    { type: "context_compacted", tier: 2, before_tokens: 120000, after_tokens: 34000, persisted: true },
  ]);

  assert.equal(ctxMap.s1, 34000);
  assert.equal(messages[0].blocks.length, 1);
  assert.match(messages[0].blocks[0].text, /Bağlam otomatik sıkıştırıldı/);
});

test("createApplyEventBatch handles full tool lifecycle, offloaded_path, token_usage, and todos_updated", () => {
  let messages = [{ role: "assistant", blocks: [], meta: {} }];
  let ctxMap = {};
  let lastTokenMeta = "";
  let latestTodos = [];
  let todoOpen = false;
  const turnMeta = {};

  const applyBatch = createApplyEventBatch({
    sid: "s2",
    isReattach: false,
    startTs: 1000,
    turnMeta,
    turnRef: { current: { decoded: 0, reasonTokens: 0 } },
    autoSpeakRef: { current: false },
    setMessages: (updater) => {
      messages = updater(messages);
    },
    setTokenMeta: (v) => {
      lastTokenMeta = v;
    },
    setSessionCtxById: (updater) => {
      ctxMap = updater(ctxMap);
    },
    setBrowserOpen: () => {},
    setBrowserRefreshTick: () => {},
    setTodos: (t) => {
      latestTodos = t;
    },
    setTodoOpen: (v) => {
      todoOpen = v;
    },
  });

  applyBatch([
    { type: "stream_started" },
    { type: "tool_call", tool_call: { id: "tc1", function: { name: "dosya_oku", arguments: '{"path":"src/main.rs"}' } } },
    { type: "tool_call_output", tool_call_id: "tc1", name: "dosya_oku", output: "satır 1\n" },
    {
      type: "tool_call_response",
      tool_call_id: "tc1",
      name: "dosya_oku",
      response: "tam çıktı özeti",
      exit_code: 0,
      is_error: false,
      duration_ms: 42,
      offloaded_path: "C:\\temp\\offload_1.txt",
    },
    {
      type: "token_usage",
      usage: { input_tokens: 4200, output_tokens: 180, context_length: 4380, context_limit: 262144, last_message: { cached_input_tokens: 3100 } },
    },
    { type: "todos_updated", session_id: "s2", todos: [{ id: "1", aciklama: "Test yaz", durum: "devam" }] },
  ]);

  assert.equal(ctxMap.s2, 4380);
  assert.equal(turnMeta.cachedInput, 3100);
  assert.match(lastTokenMeta, /4[.,]200.*180/);
  assert.equal(latestTodos.length, 1);
  assert.equal(todoOpen, true);

  const toolBlock = messages[0].blocks.find((b) => b.type === "tool");
  assert.ok(toolBlock);
  assert.equal(toolBlock.done, true);
  assert.equal(toolBlock.offloadedPath, "C:\\temp\\offload_1.txt");
  assert.equal(toolBlock.durationMs, 42);
});

test("createApplyEventBatch handles overflow_retry, error, and user_cancelled stream_stopped", () => {
  let messages = [{ role: "assistant", blocks: [], meta: {} }];
  let ctxMap = { s3: 130000 };
  let lastTokenMeta = "";

  const applyBatch = createApplyEventBatch({
    sid: "s3",
    isReattach: false,
    startTs: 1000,
    turnMeta: {},
    turnRef: { current: { decoded: 0, reasonTokens: 0 } },
    autoSpeakRef: { current: false },
    setMessages: (updater) => {
      messages = updater(messages);
    },
    setTokenMeta: (v) => {
      lastTokenMeta = v;
    },
    setSessionCtxById: (updater) => {
      ctxMap = updater(ctxMap);
    },
    setBrowserOpen: () => {},
    setBrowserRefreshTick: () => {},
  });

  applyBatch([
    { type: "context_compacted", reason: "overflow_retry", before_tokens: 130000, after_tokens: 45000 },
    { type: "error", error: "Bağlantı kesildi" },
    { type: "stream_stopped", reason: "user_cancelled" },
  ]);

  assert.equal(ctxMap.s3, 45000);
  assert.equal(lastTokenMeta, "İptal edildi");
  assert.equal(messages[0].meta.status, "İptal");
  assert.match(messages[0].blocks[0].text, /Bağlam taşması önlendi/);
  assert.match(messages[0].blocks[0].text, /Bağlantı kesildi/);
});

test("readSseStream immediately flushes critical events and decodes split multi-byte Turkish UTF-8", async () => {
  const full = 'data: {"type":"message_chunk","content":"Türkçe ğüşöçıİ"}\ndata: {"type":"context_compacted","tier":2,"before_tokens":50000,"after_tokens":12000}\n';
  const bytes = new TextEncoder().encode(full);
  // UTF-8 çok baytlı karakterin ortasından böl
  const cut = bytes.indexOf(0xc3) > 0 ? bytes.indexOf(0xc3) + 1 : 40;
  const rawChunks = [bytes.slice(0, cut), bytes.slice(cut)];
  let idx = 0;
  const reader = {
    async read() {
      if (idx < rawChunks.length) return { value: rawChunks[idx++], done: false };
      return { value: undefined, done: true };
    },
  };

  const batches = [];
  await readSseStream(reader, (b) => batches.push(b));
  const flat = batches.flat();
  assert.equal(flat.length, 2);
  assert.equal(flat[0].content, "Türkçe ğüşöçıİ");
  assert.equal(flat[1].type, "context_compacted");
  assert.equal(flat[1].after_tokens, 12000);
});
