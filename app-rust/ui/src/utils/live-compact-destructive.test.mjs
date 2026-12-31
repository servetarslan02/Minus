import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";

const REPO_ROOT = process.env.MINUS_ROOT || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");
const RELEASE_EXE = process.env.MINUS_EXE || path.join(REPO_ROOT, "app-rust", "target", "release", "Minus.exe");
const ROOT_EXE = path.join(REPO_ROOT, "Minus.exe");
const MINUS_EXE = fs.existsSync(RELEASE_EXE) ? RELEASE_EXE : ROOT_EXE;
const PORT = 18796;
const BASE_URL = `http://127.0.0.1:${PORT}`;
const TMP_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "minus-compact-live-"));
const SOHBETLER_DIR = process.env.MINUS_SOHBETLER_DIR || path.join(TMP_DIR, "sohbetler");
fs.mkdirSync(SOHBETLER_DIR, { recursive: true });
const TMP_SESSION_DB = path.join(TMP_DIR, "compact-live-session.db");

function initIsolatedSessionDb(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    CREATE TABLE IF NOT EXISTS sessions (
      id TEXT PRIMARY KEY,
      created_at TEXT,
      title TEXT,
      working_dir TEXT,
      input_tokens INTEGER DEFAULT 0,
      output_tokens INTEGER DEFAULT 0,
      cost REAL DEFAULT 0.0,
      starred INTEGER DEFAULT 0,
      safety_policy TEXT DEFAULT 'default',
      origin TEXT DEFAULT 'web'
    );
    CREATE TABLE IF NOT EXISTS session_items (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      session_id TEXT,
      position INTEGER,
      item_type TEXT,
      agent_name TEXT,
      message_json TEXT,
      summary_text TEXT,
      model TEXT,
      usage_json TEXT
    );
  `);
  db.close();
}

function seedItems(dbPath, sid, rows) {
  const db = new DatabaseSync(dbPath);
  const stmt = db.prepare(
    "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?, ?, 'message', '', ?, '', 'test-model', ?)"
  );
  for (const r of rows) {
    stmt.run(sid, r.pos, JSON.stringify(r.msg), r.usage ? JSON.stringify(r.usage) : "");
  }
  db.close();
}

let child = null;
let sohbetlerBefore = [];

async function waitForServer(timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const r = await fetch(`${BASE_URL}/api/ping`);
      if (r.ok) return true;
    } catch {}
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Live Minus server did not respond on ${BASE_URL}`);
}

test.before(async () => {
  assert.ok(fs.existsSync(MINUS_EXE), `Minus.exe bulunamadı: ${MINUS_EXE}`);
  sohbetlerBefore = fs.existsSync(SOHBETLER_DIR) ? fs.readdirSync(SOHBETLER_DIR).sort() : [];
  initIsolatedSessionDb(TMP_SESSION_DB);
  child = spawn(MINUS_EXE, ["serve"], {
    cwd: REPO_ROOT,
    env: {
      ...process.env,
      JARVIS_WEB_PORT: String(PORT),
      JARVIS_AUTO_HIZ: "0",
      JARVIS_WEB_SESSION_DB: TMP_SESSION_DB,
    },
    stdio: "ignore",
  });
  await waitForServer();
});

test.after(async () => {
  if (child && !child.killed) {
    child.kill("SIGTERM");
    await new Promise((r) => setTimeout(r, 400));
    if (!child.killed) child.kill("SIGKILL");
  }
  try {
    fs.rmSync(TMP_DIR, { recursive: true, force: true });
  } catch {}
});

test("LIVE-COMPACT-1: Olmayan oturum, keep_recent=0 ve kısa oturum sınırları", async () => {
  const rMissing = await fetch(`${BASE_URL}/api/sessions/olmayan-live-compact-999/compact`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ keep_recent: 6 }),
  });
  assert.equal(rMissing.status, 404);
  const jMissing = await rMissing.json();
  assert.equal(jMissing.ok, false);
  assert.equal(jMissing.compacted, false);

  const cr = await fetch(`${BASE_URL}/api/sessions`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
  }).then((r) => r.json());
  const sid = cr.id;

  const jZero = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ keep_recent: 0 }),
  }).then((r) => r.json());
  assert.equal(jZero.ok, true);
  assert.equal(jZero.compacted, false);

  const jShort = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ keep_recent: 6 }),
  }).then((r) => r.json());
  assert.equal(jShort.ok, true);
  assert.equal(jShort.compacted, false);

  await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}?delete_files=1`, { method: "DELETE" });
});

test("LIVE-COMPACT-2: 10 turlu gerçek iş + 5 paralel compact yarışı + metrik hizalama + idempotans + 2. tur birleştirme", async () => {
  const cr = await fetch(`${BASE_URL}/api/sessions`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
  }).then((r) => r.json());
  const sid = cr.id;

  const rows = [];
  for (let t = 0; t < 10; t++) {
    rows.push({
      pos: t * 2,
      msg: { role: "user", content: `Görev ${t}: İstanbul Şğüöçİı 🚀 modül_${t}.rs dosyasını refactor et.` },
    });
    rows.push({
      pos: t * 2 + 1,
      msg: { role: "assistant", content: `Modül ${t} güncellendi, ${t + 1} test geçti.` },
      usage: { context_length: (t + 1) * 1200, input_tokens: (t + 1) * 1100, output_tokens: 180 },
    });
  }
  seedItems(TMP_SESSION_DB, sid, rows);

  for (let t = 0; t < 10; t++) {
    const rm = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/metrics`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ turn_index: t, meta: { durMs: (t + 1) * 111, contextLen: (t + 1) * 1200 } }),
    });
    assert.equal(rm.status, 200);
  }

  // 5 paralel compact yarışı
  const storm = await Promise.all(
    Array.from({ length: 5 }, () =>
      fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ keep_recent: 6, max_chars: 2500 }),
      }).then(async (r) => {
        assert.ok(r.status === 200 || r.status === 409, `Beklenmeyen HTTP status: ${r.status}`);
        return r.json();
      })
    )
  );
  const wins = storm.filter((x) => x.compacted === true);
  assert.equal(wins.length, 1, `Tam 1 istek sıkıştırmayı kazanmalı: ${JSON.stringify(storm)}`);
  assert.equal(wins[0].removed_items, 14);
  assert.equal(wins[0].kept_items, 6);
  assert.ok(wins[0].new_context_len > 0);

  // DB ve metrik hizalama doğrulaması
  const after = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}`).then((r) => r.json());
  assert.equal(after.messages.length, 7);
  assert.match(after.messages[0].message.content, /\[Bağlam Sıkıştırma Özeti\]/);
  assert.equal(after.messages[1].message.role, "user");
  assert.equal(after.turn_metrics.length, 4);
  assert.deepEqual(after.turn_metrics[0], {});
  assert.equal(after.turn_metrics[1].durMs, 8 * 111);
  assert.equal(after.turn_metrics[2].durMs, 9 * 111);
  assert.equal(after.turn_metrics[3].durMs, 10 * 111);

  // İdempotans: hemen 2. compact -> compacted: false
  const second = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ keep_recent: 6 }),
  }).then((r) => r.json());
  assert.equal(second.ok, true);
  assert.equal(second.compacted, false);

  // 2. tur: 4 yeni tur (8 mesaj) ekle ve tekrar sıkıştır (eski özet + yeni turlar birleşmeli)
  const maxPos = Math.max(...after.messages.map((m) => m.position));
  const extraRows = [];
  for (let k = 0; k < 4; k++) {
    extraRows.push({ pos: maxPos + 1 + k * 2, msg: { role: "user", content: `Ek görev ${k}: API doğrulaması` } });
    extraRows.push({ pos: maxPos + 2 + k * 2, msg: { role: "assistant", content: `Ek görev ${k} tamamlandı.` } });
  }
  seedItems(TMP_SESSION_DB, sid, extraRows);

  const merged = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ keep_recent: 6 }),
  }).then((r) => r.json());
  assert.equal(merged.ok, true);
  assert.equal(merged.compacted, true);

  // Compact sonrası fork + truncate uyumluluğu
  const forked = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/fork`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ up_to_index: 3 }),
  }).then((r) => r.json());
  assert.equal(forked.ok, true);
  assert.ok(forked.id);

  const trunc = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(forked.id)}/truncate`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ user_turn_index: 0, include_user: false }),
  }).then((r) => r.json());
  assert.equal(trunc.ok, true);

  await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}?delete_files=1`, { method: "DELETE" });
  await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(forked.id)}?delete_files=1`, { method: "DELETE" });
});

test("LIVE-COMPACT-3: Tek aktif kullanıcı + yoğun araç döngüsü (PreserveUser) ve compact-preview uçları", async () => {
  const cr = await fetch(`${BASE_URL}/api/sessions`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
  }).then((r) => r.json());
  const sid = cr.id;

  const toolRows = [
    { pos: 0, msg: { role: "user", content: "Tüm kod tabanını tara ve açıkları raporla" } },
  ];
  let p = 1;
  for (let i = 0; i < 8; i++) {
    toolRows.push({
      pos: p++,
      msg: {
        role: "assistant",
        content: "",
        tool_calls: [{ id: `tc_${i}`, function: { name: "search_files", arguments: `{"q":"err_${i}"}` } }],
      },
    });
    toolRows.push({
      pos: p++,
      msg: { role: "tool", tool_call_id: `tc_${i}`, name: "search_files", content: `sonuc_${i} `.repeat(40) },
    });
  }
  seedItems(TMP_SESSION_DB, sid, toolRows);

  const pu = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ keep_recent: 6 }),
  }).then((r) => r.json());
  assert.equal(pu.ok, true);
  assert.equal(pu.compacted, true);

  const after = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}`).then((r) => r.json());
  assert.equal(after.messages[0].message.role, "user", "Tek kullanıcı mesajı en başta korunmalı");
  assert.match(after.messages[1].message.content, /\[Bağlam Sıkıştırma Özeti\]/);
  assert.notEqual(after.messages[2].message.role, "tool", "Özet sonrası yetim tool satırı olmamalı");

  // compact-preview: boş liste, max_chars=0 ve 20 KB Türkçe transkript
  const pEmpty = await fetch(`${BASE_URL}/api/sessions/compact-preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ messages: [], max_chars: 0 }),
  }).then((r) => r.json());
  assert.equal(pEmpty.ok, true);
  assert.equal(pEmpty.source, "empty");
  assert.equal(pEmpty.estimated_tokens, 0);

  const pZeroMax = await fetch(`${BASE_URL}/api/sessions/compact-preview`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      messages: [
        { role: "user", content: "Özet testi " + "İstanbul Şğüöçİı ".repeat(600) },
        { role: "assistant", content: "Büyük transkript özetlendi." },
      ],
      max_chars: 0,
    }),
  }).then((r) => r.json());
  assert.equal(pZeroMax.ok, true);
  assert.ok(pZeroMax.summary.length > 0 && pZeroMax.summary.length <= 250);
  assert.ok(pZeroMax.estimated_tokens > 0);

  await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}?delete_files=1`, { method: "DELETE" });

  // Diskte sıfır yetim klasör doğrulaması
  const sohbetlerAfter = fs.existsSync(SOHBETLER_DIR) ? fs.readdirSync(SOHBETLER_DIR).sort() : [];
  assert.deepEqual(sohbetlerAfter, sohbetlerBefore, "Canlı compact testleri sohbetler klasöründe yetim dizin bırakmamalı");
});
