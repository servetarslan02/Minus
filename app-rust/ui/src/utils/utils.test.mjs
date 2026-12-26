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
