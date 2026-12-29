import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

const DEBUG_EXE = "C:\\Users\\serve\\Minus\\app-rust\\target\\debug\\Minus.exe";
const PORT = 18801;
const BASE_URL = `http://127.0.0.1:${PORT}`;

const TMP_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "minus-live-en-destructive-"));
const TMP_SESSION_DB = path.join(TMP_DIR, "en-test-session.db");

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

let child = null;
let serverLogs = "";

async function waitForServer(timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const r = await fetch(`${BASE_URL}/api/ping`);
      if (r.ok) return true;
    } catch {}
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Live Minus debug server did not respond on ${BASE_URL} within ${timeoutMs}ms.\nLogs:\n${serverLogs}`);
}

async function callTool(payload) {
  const res = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  const text = await res.text();
  let json = null;
  try {
    json = JSON.parse(text);
  } catch {}
  return { status: res.status, text, json };
}

test.before(async () => {
  assert.ok(fs.existsSync(DEBUG_EXE), `Debug Minus.exe bulunamadı: ${DEBUG_EXE}`);
  initIsolatedSessionDb(TMP_SESSION_DB);
  child = spawn(DEBUG_EXE, ["serve"], {
    cwd: "C:\\Users\\serve\\Minus",
    env: {
      ...process.env,
      JARVIS_WEB_PORT: String(PORT),
      JARVIS_AUTO_HIZ: "0",
      JARVIS_WEB_SESSION_DB: TMP_SESSION_DB,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout?.on("data", (d) => { serverLogs += d.toString(); });
  child.stderr?.on("data", (d) => { serverLogs += d.toString(); });
  await waitForServer(20000);
});

test.after(async () => {
  if (child && !child.killed) {
    child.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 300));
  }
  try {
    fs.rmSync(TMP_DIR, { recursive: true, force: true });
  } catch {}
});

test("LIVE-EN-1: Canlı Minus sunucusu ayakta, gömülü İngilizce UI bundle servis ediliyor", async () => {
  const [ping, health, status, rootHtml] = await Promise.all([
    fetch(`${BASE_URL}/api/ping`),
    fetch(`${BASE_URL}/api/health`),
    fetch(`${BASE_URL}/api/status`),
    fetch(`${BASE_URL}/`),
  ]);
  assert.equal(ping.status, 200);
  assert.equal(health.status, 200);
  assert.equal(status.status, 200);
  assert.equal(rootHtml.status, 200);

  const html = await rootHtml.text();
  const jsMatch = html.match(/src="(\/assets\/index-[^"]+\.js)"/i);
  assert.ok(jsMatch, "index.html içinde gömülü JS bundle bulunmalı");
  const jsBody = await (await fetch(`${BASE_URL}${jsMatch[1]}`)).text();
  assert.ok(
    jsBody.includes("Arka Planda") && jsBody.includes("read_file"),
    "Gömülü UI içinde Türkçe durum etiketi (Arka Planda) ve kanonik İngilizce araç adı (read_file) olmalı"
  );
});

test("LIVE-EN-2: Canlı /api/tools/call üzerinde İngilizce + eski Türkçe takma ad paritesi", async () => {
  // 1. analyze_project vs proje_analiz
  const paEn = await callTool({ name: "analyze_project", args: { path: "C:\\Users\\serve\\Minus\\app-rust\\ui" } });
  const paTr = await callTool({ name: "proje_analiz", args: { path: "C:\\Users\\serve\\Minus\\app-rust\\ui" } });
  assert.equal(paEn.status, 200);
  assert.equal(paTr.status, 200);
  assert.equal(paEn.json?.ok, true, `analyze_project failed: ${paEn.text}`);
  assert.equal(paTr.json?.ok, true, `proje_analiz failed: ${paTr.text}`);

  // 2. find_tool vs arac_bul
  const ftEn = await callTool({ name: "find_tool", args: { query: "file" } });
  const ftTr = await callTool({ name: "arac_bul", args: { sorgu: "file" } });
  assert.equal(ftEn.status, 200);
  assert.equal(ftTr.status, 200);
  assert.equal(ftEn.json?.ok, true, `find_tool failed: ${ftEn.text}`);
  assert.equal(ftTr.json?.ok, true, `arac_bul failed: ${ftTr.text}`);

  // 3. memory_status (memory ns) vs hafiza_durum (hafiza ns)
  const msEn = await callTool({ ns: "memory", name: "memory_status", args: {} });
  const msTr = await callTool({ ns: "hafiza", name: "hafiza_durum", args: {} });
  assert.equal(msEn.status, 200);
  assert.equal(msTr.status, 200);
  assert.equal(msEn.json?.ok, true, `memory_status failed: ${msEn.text}`);
  assert.equal(msTr.json?.ok, true, `hafiza_durum failed: ${msTr.text}`);

  // 4. notes_list (notes ns) vs not_listele (notlar ns)
  const nlEn = await callTool({ ns: "notes", name: "notes_list", args: {} });
  const nlTr = await callTool({ ns: "notlar", name: "not_listele", args: {} });
  assert.equal(nlEn.status, 200);
  assert.equal(nlTr.status, 200);
  assert.equal(nlEn.json?.ok, true, `notes_list failed: ${nlEn.text}`);
  assert.equal(nlTr.json?.ok, true, `not_listele failed: ${nlTr.text}`);

  // 5. list_tools vs arac_listele
  const ltEn = await callTool({ name: "list_tools", args: {} });
  const ltTr = await callTool({ name: "arac_listele", args: {} });
  assert.equal(ltEn.status, 200);
  assert.equal(ltTr.status, 200);
  assert.equal(ltEn.json?.ok, true);
  assert.equal(ltTr.json?.ok, true);
});

test("LIVE-EN-3: Yıkıcı ve düşmanca girdiler (path traversal, bozuk JSON, boş parametre, C:\\Windows engeli)", async () => {
  // 3a. C:\Windows yazma engeli (write_file)
  const winBlock = await callTool({
    name: "write_file",
    args: { path: "C:\\Windows\\System32\\minus_evil_test.txt", content: "blocked" },
  });
  assert.ok(winBlock.status === 200 || winBlock.status === 400, `C:\\Windows engeli 200 veya 400 dönmeli, döndü: ${winBlock.status}`);
  assert.ok(
    !fs.existsSync("C:\\Windows\\System32\\minus_evil_test.txt"),
    "C:\\Windows altına kesinlikle yazılmamalı"
  );

  // 3b. Path traversal saldırısı (note_read)
  const trav = await callTool({ ns: "notes", name: "note_read", args: { name: "..\\..\\..\\Windows\\win.ini" } });
  assert.ok(trav.status === 200 || trav.status === 400 || trav.status === 500);
  assert.ok(!trav.text.includes("[extensions]"), "Path traversal win.ini içeriğini sızdırmamalı");

  // 3c. Boş name / bilinmeyen araç / bozuk JSON gövdesi
  const emptyName = await callTool({ name: "", args: {} });
  assert.equal(emptyName.status, 400);

  const badJsonRes = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{bozuk_json::: [1, 2",
  });
  assert.ok(badJsonRes.status >= 400 && badJsonRes.status < 500, `Bozuk JSON 4xx dönmeli, döndü: ${badJsonRes.status}`);

  // 3d. Eksik parametre ile call_sculta ve manage_todos
  const scBad = await callTool({ name: "call_sculta", args: { tool: "" } });
  assert.ok(scBad.status === 200 || scBad.status === 400 || scBad.status === 500);

  const tdBad = await callTool({ ns: "core", name: "manage_todos", args: { action: "add", title: "" } });
  assert.ok(tdBad.status === 200 || tdBad.status === 400 || tdBad.status === 500);

  // Sunucu tüm yıkıcı saldırılardan sonra hâlâ 200 OK ayakta olmalı
  const alive = await fetch(`${BASE_URL}/api/ping`);
  assert.equal(alive.status, 200);
});

test("LIVE-EN-4: Eşzamanlı 25 paralel stres fırtınası (İngilizce + Türkçe karışık canlı yük)", async () => {
  const batch = [];
  for (let i = 0; i < 5; i++) {
    batch.push(callTool({ name: "analyze_project", args: { path: "C:\\Users\\serve\\Minus\\app-rust\\ui" } }));
    batch.push(callTool({ name: "proje_analiz", args: { path: "C:\\Users\\serve\\Minus\\app-rust\\ui" } }));
    batch.push(callTool({ name: "find_tool", args: { query: "memory" } }));
    batch.push(callTool({ ns: "memory", name: "memory_status", args: {} }));
    batch.push(callTool({ ns: "notlar", name: "not_listele", args: {} }));
  }
  const results = await Promise.all(batch);
  assert.equal(results.length, 25);
  for (let i = 0; i < results.length; i++) {
    assert.equal(results[i].status, 200, `Paralel istek #${i} başarısız: ${results[i].text}`);
    assert.equal(results[i].json?.ok, true, `Paralel istek #${i} ok=true dönmedi: ${results[i].text}`);
  }
  const healthAfter = await fetch(`${BASE_URL}/api/health`);
  assert.equal(healthAfter.status, 200);
});
