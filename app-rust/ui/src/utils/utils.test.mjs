import test from "node:test";
import assert from "node:assert/strict";
import { readSseStream } from "./sseReader.js";
import { createApplyEventBatch } from "./sseEventBatch.js";
import { appendBlock, summarizeToolArgs, upsertToolBlock, parsePartialJsonFields } from "./chatHelpers.js";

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
  assert.equal(summarizeToolArgs({ path: "/tmp/test.txt" }), "test.txt");
  // Yarım streaming JSON'da dosya adı ve komut anında çıkarılır
  assert.equal(summarizeToolArgs('{"path":"C:\\\\work\\\\demo.py","content":"print(1)\\nprint('), "demo.py");
  assert.equal(summarizeToolArgs('{"command":"npm run build\\necho'), "npm run build echo");
});

test("parsePartialJsonFields extracts incomplete streaming dosya_yaz / dosya_duzenle / powershell fields", () => {
  const partialWrite = '{"path":"src/app.py","content":"def selam():\\n    print(\\"merhaba \\u00e7a\\u011f\\")\\n    return 1\\';
  const parsed = parsePartialJsonFields(partialWrite);
  assert.equal(parsed.path, "src/app.py");
  assert.equal(parsed.content, 'def selam():\n    print("merhaba çağ")\n    return 1');

  const partialEdit = '{"path":"a.js","old_text":"const x = 1;\\nconst y = 2;","new_text":"const x = 10;\\nconst y = 20';
  const parsedEdit = parsePartialJsonFields(partialEdit);
  assert.equal(parsedEdit.old_text, "const x = 1;\nconst y = 2;");
  assert.equal(parsedEdit.new_text, "const x = 10;\nconst y = 20");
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
    { type: "context_compacted", tier: 3, reason: "length_exhausted_retry", before_tokens: 128000, after_tokens: 41000 },
  ]);

  assert.equal(ctxMap.s1, 41000);
  assert.equal(messages[0].blocks.length, 1);
  assert.match(messages[0].blocks[0].text, /Bağlam otomatik sıkıştırıldı/);
  assert.match(messages[0].blocks[0].text, /Çıktı uzunluk sınırına ulaşıldı/);
});

import { computeContextRingState, estimateTextTokens, mergeSessionContextsFromServer } from "./contextMath.js";

test("real UI pipeline: sseEventBatch offloadedPath feeds ContextRing without blowing up token estimate", async () => {
  // Gerçekçi uçtan uca UI zinciri: readSseStream -> createApplyEventBatch -> computeContextRingState
  // Bu test daha önce ContextRing.jsx'te bulunan `offloaded_path` vs `offloadedPath` (camelCase) bug'ını yakalar.
  const hugeOut = "satir_verisi_1234567890\n".repeat(400); // ~9600 karakter
  const sseLines = [
    `data: ${JSON.stringify({ type: "stream_started" })}\n`,
    `data: ${JSON.stringify({ type: "tool_call", tool_call: { id: "t1", function: { name: "dosya_oku", arguments: '{"path":"big.log"}' } } })}\n`,
    `data: ${JSON.stringify({
      type: "tool_call_response",
      tool_call_id: "t1",
      name: "dosya_oku",
      response: hugeOut,
      stdout: hugeOut,
      stderr: "",
      offloaded_path: "C:\\temp\\offload_big.txt",
    })}\n`,
    `data: ${JSON.stringify({
      type: "token_usage",
      usage: { input_tokens: 4500, output_tokens: 120, context_length: 4620, context_limit: 262144, last_message: { cached_input_tokens: 3000 } },
    })}\n`,
  ];

  let messages = [
    { role: "user", content: "Büyük log dosyasını incele" },
    { role: "assistant", blocks: [], meta: {} },
  ];
  let ctxMap = {};
  const applyBatch = createApplyEventBatch({
    sid: "live_1",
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

  await readSseStream(makeChunkReader(sseLines), applyBatch);

  const ring = computeContextRingState({
    streaming: true,
    slots: { n_ctx: 262144, n_past: 4620, n_decoded: 120, n_prompt_tokens_cache: 3000, strata_last: { hit_rate: 0.66 } },
    sessionCtx: ctxMap.live_1,
    maxCtx: 131072,
    messages,
    cachedTokens: 3000,
  });

  // 1) Canlı Strata n_ctx (262144) statik maxCtx (131072) üzerine baskın gelmeli
  assert.equal(ring.activeLimit, 262144);
  // 2) n_past üzerine n_decoded tekrar eklenmemeli
  assert.equal(ring.currentCtx, 4620);
  // 3) Offload edilen 9600 karakterlik çıktı 2400 karaktere kırpıldığı ve stdout ile çift sayılmadığı için estTool < 1500 olmalı
  assert.ok(ring.tokTool < 1500, `Offload kırpması çalışmalı, bulunan tokTool=${ring.tokTool}`);
  // 4) Sistem & Araç şeması payı sıfırlanmamalı
  assert.ok(ring.tokSystem > 2000, `Sistem payı korunmalı, bulunan tokSystem=${ring.tokSystem}`);
  assert.equal(ring.cacheHitPct, 66);
});

test("ContextRing isolates stale Strata slots when idle and handles corrupted/NaN values", () => {
  const idleRing = computeContextRingState({
    streaming: false,
    slots: { n_ctx: 262144, n_past: 99000, n_prompt_tokens_cache: 80000, strata_last: { hit_rate: Number.NaN } },
    sessionCtx: 1200,
    maxCtx: 131072,
    messages: [{ role: "user", content: "Türkçe karakter ağırlığı testi: ğüşöçıİ" }],
    cachedTokens: 0,
  });

  // Boştayken başka oturumun canlı n_past (99000) veya cache (80000) verisi sızmamalı
  assert.equal(idleRing.currentCtx, 1200);
  assert.equal(idleRing.effectiveCached, 0);

  // Bulut sağlayıcı aktifken yerel slots.n_ctx (32768) yerine bulut maxCtx (1000000) baskın gelmeli
  const cloudRing = computeContextRingState({
    streaming: true,
    slots: { n_ctx: 32768, n_past: 9000, n_prompt_tokens_cache: 5000 },
    sessionCtx: 4200,
    maxCtx: 1_000_000,
    cloudActive: true,
    messages: [{ role: "user", content: "Bulut testi" }],
    cachedTokens: 0,
  });
  assert.equal(cloudRing.activeLimit, 1_000_000);
  assert.equal(cloudRing.currentCtx, 4200);
  assert.equal(cloudRing.effectiveCached, 0);
  assert.equal(idleRing.cacheHitPct, 0);
  assert.ok(
    estimateTextTokens("Türkçe ğüşöçıİ") > estimateTextTokens("English abcdef"),
    "Türkçe non-ASCII karakterler daha yüksek BPE token tahmini üretmeli"
  );
});

test("readSseStream survives corrupt JSON frames and mid-character Turkish UTF-8 splits", async () => {
  const payload =
    'data: {bozuk_json\n' +
    'data: {"type":"message_chunk","content":"İstanbul çağrı: ğüşöçıİ"}\n' +
    'data: {"type":"context_compacted","reason":"overflow_retry","before_tokens":130000,"after_tokens":42000}\n';
  const bytes = new TextEncoder().encode(payload);
  const splitIdx = bytes.indexOf(0xc4) > 0 ? bytes.indexOf(0xc4) + 1 : 35;
  const rawChunks = [bytes.slice(0, splitIdx), bytes.slice(splitIdx)];
  let i = 0;
  const reader = {
    async read() {
      if (i < rawChunks.length) return { value: rawChunks[i++], done: false };
      return { value: undefined, done: true };
    },
  };
  const events = [];
  await readSseStream(reader, (b) => events.push(...b));
  assert.equal(events.length, 2);
  assert.equal(events[0].content, "İstanbul çağrı: ğüşöçıİ");
  assert.equal(events[1].reason, "overflow_retry");
});

test("mergeSessionContextsFromServer clears stale ghost context after truncate/compact while protecting active stream", () => {
  // Daha önce useAppTelemetry.js `if (s.context_len > 0)` kontrolü yüzünden truncate sonrası 0 olan bağlamı silmiyordu.
  const prev = { s_trunc: 48000, s_stream: 12000, s_other: 9000 };
  const serverList = [
    { id: "s_trunc", context_len: 0 },
    { id: "s_stream", context_len: 4000 },
    { id: "s_other", context_len: 3200 },
  ];

  // s_stream aktif akıştayken sunucunun eski 4000 değeri canlı 12000 değerini düşürmemeli,
  // ama boşta olan s_trunc 0'a sıfırlanmalı ve s_other 3200'e inmeli.
  const next = mergeSessionContextsFromServer(prev, serverList, "s_stream", true);
  assert.equal(next.s_trunc, 0, "Truncate sonrası 0 dönen oturumda hayalet bağlam kalmamalı");
  assert.equal(next.s_stream, 12000, "Aktif stream oturumunun canlı bağlamı sunucu eski değeriyle geriye sarılmamalı");
  assert.equal(next.s_other, 3200, "Boştaki oturum sıkıştırma sonrası yeni küçük değere düşebilmeli");

  // Stream bittiğinde s_stream de sunucudan gelen kesin değere (0 dahil) güncellenmeli
  const afterStop = mergeSessionContextsFromServer(next, [{ id: "s_stream", context_len: 0 }], "s_stream", false);
  assert.equal(afterStop.s_stream, 0);
});

import { formatDuration, extractPlainText, localDateStr } from "./chatHelpers.js";

test("sseEventBatch preserves Strata token_usage speeds when stream_stopped arrives after token_usage", () => {
  const messagesRef = { current: [{ role: "assistant", live: true, blocks: [], meta: {} }] };
  let captured = null;
  const setMessages = (updater) => {
    captured = updater(messagesRef.current);
    messagesRef.current = captured;
  };
  const applyBatch = createApplyEventBatch({
    sid: "s1",
    activeSessionRef: { current: "s1" },
    setMessages,
    setSessionCtxById: () => {},
    setTokenMeta: () => {},
    turnRef: { current: { readSpeed: 552.4, writeSpeed: 29.9, startTs: 1000, firstTokenTs: 1500 } },
    turnMeta: {},
    atBottomRef: { current: true },
    scrollToBottom: () => {},
  });
  applyBatch([
    { type: "token_usage", usage: { input_tokens: 6463, output_tokens: 937, context_length: 7400, prompt_tps: 1126.0, decode_tps: 31.9 } },
    { type: "stream_stopped", reason: "completed" },
  ]);
  const m = captured[0].meta;
  assert.equal(m.measuredReadSpeed, 1126.0);
  assert.equal(m.measuredWriteSpeed, 31.9);
});

test("chatHelpers handles edge-case tool updates, null/negative durations, and mixed block extraction", () => {
  // 1. Background job tespiti + artımlı argsDelta/resultDelta + partial->done geçişi
  let blocks = [];
  blocks = upsertToolBlock(blocks, { id: "bg1", name: "run_background_job", argsDelta: '{"cmd":"echo ', partial: true });
  blocks = upsertToolBlock(blocks, { id: "bg1", argsDelta: 'ok"}', resultDelta: "satir1\n" });
  blocks = upsertToolBlock(blocks, { id: "bg1", resultDelta: "satir2", done: true, partial: false, exitCode: 0 });
  assert.equal(blocks.length, 1);
  assert.equal(blocks[0].isBackground, true);
  assert.equal(blocks[0].args, '{"cmd":"echo ok"}');
  assert.equal(blocks[0].result, "satir1\nsatir2");
  assert.equal(blocks[0].done, true);

  // 2. formatDuration sınır durumları
  assert.equal(formatDuration(0), "");
  assert.equal(formatDuration(-50), "");
  assert.equal(formatDuration(null), "");
  assert.equal(formatDuration(450), "");
  assert.equal(formatDuration(0, { showZero: true }), "0sn");
  assert.equal(formatDuration(2350), "2sn");
  assert.equal(formatDuration(75000), "1dk 15sn");
  assert.equal(formatDuration(86800), "1dk 27sn");
  assert.equal(formatDuration(86800, { showZero: true }), "1dk 26sn");
  assert.equal(formatDuration(180000), "3dk");
  assert.equal(formatDuration(3600000), "1sa");
  assert.equal(formatDuration(3665000), "1sa 1dk 5sn");
  assert.equal(formatDuration(7205000), "2sa 5sn");

  // 3. extractPlainText yalnızca text bloklarını birleştirir, tool/reasoning gürültüsünü dışlar
  const plain = extractPlainText({
    blocks: [
      { type: "reasoning", text: "iç düşünce" },
      { type: "text", text: "İlk paragraf" },
      { type: "tool", name: "dosya_oku", result: "ham çıktı" },
      { type: "text", text: "İkinci paragraf" },
    ],
  });
  assert.equal(plain, "İlk paragraf\n\nİkinci paragraf");
  assert.equal(extractPlainText({ content: "Düz mesaj" }), "Düz mesaj");
  assert.match(localDateStr(new Date(2026, 11, 26)), /^2026-12-26$/);
});

test("computeContextRingState uses exact Strata context_fill during live reading/generating/idle without synthetic estimates or Math.max lock", () => {
  // 1) reading fazı
  const r1 = computeContextRingState({
    streaming: true,
    sessionCtx: 99000, // eski hatalı yüksek değer olsa bile Strata gerçeğini ezmemeli
    maxCtx: 131072,
    messages: [{ role: "user", content: "kısa" }],
    slots: {
      phase: "reading",
      context_fill: {
        source: "strata-metrics",
        state: "reading",
        max_context: 262144,
        used: 55000,
        pct: 21,
        cached: 40000,
        reading: 15000,
        answer: 0,
        free: 207144,
      },
      strata_live: { prompt_tokens: 60000, prompt_read: 55000, prompt_total: 60000 },
    },
  });
  assert.equal(r1.isStrataExact, true);
  assert.equal(r1.activeLimit, 262144);
  assert.equal(r1.totalUsed, 55000);
  assert.equal(r1.pct, 21);
  assert.equal(r1.strataCached, 40000);
  assert.equal(r1.strataReading, 15000);
  assert.equal(r1.strataAnswer, 0);
  assert.equal(r1.remaining, 207144);
  assert.equal(r1.tokSystem, 0);

  // 2) generating fazı (61k / 256K -> %23)
  const r2 = computeContextRingState({
    streaming: true,
    sessionCtx: 99000,
    slots: {
      phase: "writing",
      context_fill: {
        source: "strata-metrics",
        state: "generating",
        max_context: 262144,
        used: 61000,
        pct: 23,
        cached: 40000,
        reading: 20000,
        answer: 1000,
        free: 201144,
      },
    },
  });
  assert.equal(r2.totalUsed, 61000);
  assert.equal(r2.pct, 23);
  assert.equal(r2.strataAnswer, 1000);

  // 3) boşta (idle) iken Strata 0 veya başka bir oturumun değerini dönse bile kayıtlı sessionCtx korunmalı
  const r3 = computeContextRingState({
    streaming: false,
    sessionCtx: 61000,
    maxCtx: 262144,
    slots: {
      phase: "idle",
      context_fill: {
        source: "strata-metrics",
        state: "idle",
        max_context: 262144,
        used: 0,
        pct: 0,
        cached: 0,
        reading: 0,
        answer: 0,
        free: 262144,
      },
    },
  });
  assert.equal(r3.totalUsed, 61000);
  assert.equal(r3.pct, 23);
  assert.equal(Boolean(r3.isStrataExact), false);

  // 4) boşta iken başka bir sohbetten kalan Strata değeri (29000) kayıtlı oturum değerini (5000) ezmemeli
  const r4 = computeContextRingState({
    streaming: false,
    sessionCtx: 5000,
    maxCtx: 262144,
    slots: {
      phase: "idle",
      context_fill: {
        source: "strata-metrics",
        state: "idle",
        max_context: 262144,
        used: 29000,
        pct: 11,
        cached: 29000,
        reading: 0,
        answer: 0,
        free: 233144,
      },
    },
  });
  assert.equal(r4.totalUsed, 5000);
});
