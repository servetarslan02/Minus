import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import {
  detectGenericOutputKind,


  classifyTerminalLine,

} from "./codeTheme.js";

const REPO_ROOT = process.env.MINUS_ROOT || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");
const RELEASE_EXE = process.env.MINUS_EXE || path.join(REPO_ROOT, "app-rust", "target", "release", "Minus.exe");
const ROOT_EXE = path.join(REPO_ROOT, "Minus.exe");
const MINUS_EXE = fs.existsSync(RELEASE_EXE) ? RELEASE_EXE : ROOT_EXE;
const PORT = 18799;
const BASE_URL = `http://127.0.0.1:${PORT}`;

const TMP_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "minus-live-destructive-"));
const TMP_SESSION_DB = path.join(TMP_DIR, "test-session.db");
// Medya ucu yalnız çalışma alanındaki medya uzantılarını sunar; test dosyaları bu yüzden depo içinde açılır.
fs.mkdirSync(path.join(REPO_ROOT, "calismalar"), { recursive: true });
const MEDIA_DIR = fs.mkdtempSync(path.join(REPO_ROOT, "calismalar", "_canli-test-"));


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

async function waitForServer(timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const r = await fetch(`${BASE_URL}/api/ping`);
      if (r.ok) return true;
    } catch {}
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Live Minus server did not respond on ${BASE_URL} within ${timeoutMs}ms`);
}

test.before(async () => {
  assert.ok(fs.existsSync(MINUS_EXE), `Minus.exe bulunamadı: ${MINUS_EXE}`);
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
  await waitForServer(15000);
});

test.after(async () => {
  if (child && !child.killed) {
    child.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 300));
  }
  try {
    fs.rmSync(MEDIA_DIR, { recursive: true, force: true });
    fs.rmSync(TMP_DIR, { recursive: true, force: true });
  } catch {}
});

test("LIVE 1: health, status, metrics ve gömülü UI bundle + JS/CSS assetleri 200 OK döner", async () => {
  const [ping, health, status, metrics, rootHtml] = await Promise.all([
    fetch(`${BASE_URL}/api/ping`),
    fetch(`${BASE_URL}/api/health`),
    fetch(`${BASE_URL}/api/status`),
    fetch(`${BASE_URL}/metrics`),
    fetch(`${BASE_URL}/`),
  ]);

  assert.equal(ping.status, 200);
  assert.equal(health.status, 200);
  assert.equal(status.status, 200);
  assert.equal(metrics.status, 200);
  assert.equal(rootHtml.status, 200);

  const statusJson = await status.json();
  assert.equal(typeof statusJson, "object");
  assert.equal(detectGenericOutputKind("api_status", JSON.stringify(statusJson)), "json");

  const html = await rootHtml.text();
  assert.match(html, /<html/i);
  const jsMatch = html.match(/src="(\/assets\/index-[^"]+\.js)"/i);
  assert.ok(jsMatch, "index.html içinde gömülü Vite JS bundle bulunmalı");
  const jsAsset = await fetch(`${BASE_URL}${jsMatch[1]}`);
  assert.equal(jsAsset.status, 200);
  const jsBody = await jsAsset.text();
  assert.ok(jsBody.length > 50_000, "Gömülü UI JS bundle boş olmamalı");
});

test("LIVE 2: /api/tools/call (analyze_project, find_tool), /api/hooks/check-code & check-shell canlı doğrulama", async () => {
  // 2a. analyze_project canlı çağrı -> JSON UI algılama
  const paRes = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "analyze_project", args: { path: path.join(REPO_ROOT, "app-rust", "ui") } }),
  });
  assert.equal(paRes.status, 200);
  const paJson = await paRes.json();
  assert.equal(paJson.ok, true);
  assert.equal(detectGenericOutputKind("analyze_project", JSON.stringify(paJson.result)), "json");

  // 2b. find_tool canlı çağrı
  const abRes = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "find_tool", args: { query: "analyze project" } }),
  });
  assert.equal(abRes.status, 200);
  const abJson = await abRes.json();
  assert.equal(abJson.ok, true);

  // 2c. /api/hooks/check-code -> geçerli ve bozuk kod testi
  const goodCode = await fetch(`${BASE_URL}/api/hooks/check-code`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path: "test.json", content: '{"ok": true}' }),
  });
  assert.equal(goodCode.status, 200);

  const badCode = await fetch(`${BASE_URL}/api/hooks/check-code`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path: "broken.json", content: '{"ok": [1, 2,' }),
  });
  assert.equal(badCode.status, 200);

  // 2d. /api/hooks/check-shell -> tehlikeli komut denetimi
  const badShell = await fetch(`${BASE_URL}/api/hooks/check-shell`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ command: "Remove-Item -Recurse -Force C:\\Windows\\System32" }),
  });
  assert.equal(badShell.status, 200);
  const badShellJson = await badShell.json();
  assert.equal(typeof badShellJson, "object");
});

test("LIVE 3: /api/file (oku/yaz) + /api/file-history/diff + /api/shell canlı UTF-8 & UI renklendirme uyumu", async () => {
  const relTestFile = "_minus_live_destructive_tmp.txt";
  const absTestFile = path.join(REPO_ROOT, relTestFile);
  try {
    // 3a. /api/file POST ile Türkçe + 120 satırlık dosya yazma
    const lines = Array.from({ length: 120 }, (_, i) => `satir_${i + 1}: İstanbul şğüöçİı — ${i * 7}`).join("\n");
    const wr = await fetch(`${BASE_URL}/api/file`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path: relTestFile, content: lines }),
    });
    assert.equal(wr.status, 200);
    const wrJson = await wr.json();
    assert.equal(wrJson.ok, true);

    // 3b. /api/file GET ile geri okuma ve birebir UTF-8 doğrulaması
    const rd = await fetch(`${BASE_URL}/api/file?path=${encodeURIComponent(relTestFile)}`);
    assert.equal(rd.status, 200);
    const rdJson = await rd.json();
    assert.equal(rdJson.ok, true);
    assert.equal(rdJson.content, lines);

    // 3c. /api/file-history/diff canlı çağrı
    const df = await fetch(`${BASE_URL}/api/file-history/diff?path=${encodeURIComponent(relTestFile)}`);
    assert.equal(df.status, 200);
    const dfJson = await df.json();
    assert.equal(dfJson.ok, true);

    // 3d. Path traversal ile korumalı dosya okuma engeli
    const trav = await fetch(`${BASE_URL}/api/file?path=${encodeURIComponent("..\\..\\Windows\\win.ini")}`);
    assert.ok(trav.status >= 400, `Path traversal 4xx dönmeli, döndü: ${trav.status}`);

    // 3e. /api/shell canlı çalıştırma + UI classifyTerminalLine uyumu
    const sh = await fetch(`${BASE_URL}/api/shell`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ command: 'Write-Output "OK: Minus canli terminal testi"; Write-Output "WARN: uyari satiri"' }),
    });
    assert.equal(sh.status, 200);
    const shJson = await sh.json();
    const outStr = String(shJson.stdout || shJson.output || "");
    assert.match(outStr, /Minus canli terminal testi/);
    for (const ln of outStr.split(/\r?\n/).filter(Boolean)) {
      const cls = classifyTerminalLine(ln, false);
      assert.equal(typeof cls, "string");
      assert.ok(cls.startsWith("text-"));
    }
  } finally {
    try {
      if (fs.existsSync(absTestFile)) fs.unlinkSync(absTestFile);
    } catch {}
  }
});

test("LIVE 4: /api/local-media & /api/local-image güvenlik, 206 Range, 0-bayt ve 6 MB akış SHA-256 doğrulaması", async () => {
  const winHosts = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent("C:\\Windows\\System32\\drivers\\etc\\hosts")}`);
  assert.equal(winHosts.status, 403);

  const exeBlock = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(MINUS_EXE)}`);
  assert.equal(exeBlock.status, 403);

  const imgNonImg = await fetch(`${BASE_URL}/api/local-image?path=${encodeURIComponent(MINUS_EXE)}`);
  assert.equal(imgNonImg.status, 403);

  // Çalışma alanı dışı ve medya olmayan uzantı -> 403
  const outside = path.join(TMP_DIR, "disari.wav");
  fs.writeFileSync(outside, "x");
  assert.equal((await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(outside)}`)).status, 403);
  const table = path.join(MEDIA_DIR, "tablo.csv");
  fs.writeFileSync(table, "şehir;nüfus\nİstanbul;15\n");
  assert.equal((await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(table)}`)).status, 403);
  // Sohbetteki tablo kartı aynı dosyayı mutlak yolla /api/file üzerinden okur
  const tableRes = await fetch(`${BASE_URL}/api/file?path=${encodeURIComponent(table)}`);
  assert.equal(tableRes.status, 200);
  assert.equal((await tableRes.json()).content, "şehir;nüfus\nİstanbul;15\n");

  // 0-bayt boş medya dosyası
  const emptyMedia = path.join(MEDIA_DIR, "empty.wav");
  fs.writeFileSync(emptyMedia, "");
  const emptyNormal = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(emptyMedia)}`);
  assert.equal(emptyNormal.status, 200);
  assert.equal((await emptyNormal.arrayBuffer()).byteLength, 0);

  const emptyRange = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(emptyMedia)}`, {
    headers: { Range: "bytes=0-100" },
  });
  assert.ok([200, 416].includes(emptyRange.status));

  // 6 MB medya dosyası: tam akış + SHA-256 + 206 Partial Content + bozuk & sınır dışı Range
  const mediaFile = path.join(MEDIA_DIR, "stream_6mb.wav");
  const chunk = Buffer.from('{"k":"MinusCanliTest1234567890"}\n'.repeat(1024));
  const fd = fs.openSync(mediaFile, "w");
  for (let i = 0; i < 180; i++) fs.writeSync(fd, chunk);
  fs.closeSync(fd);
  const expectedSize = fs.statSync(mediaFile).size;
  const expectedHash = crypto.createHash("sha256").update(fs.readFileSync(mediaFile)).digest("hex");

  const fullRes = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(mediaFile)}`);
  assert.equal(fullRes.status, 200);
  assert.equal(fullRes.headers.get("accept-ranges"), "bytes");
  const fullBuf = Buffer.from(await fullRes.arrayBuffer());
  assert.equal(fullBuf.length, expectedSize);
  assert.equal(crypto.createHash("sha256").update(fullBuf).digest("hex"), expectedHash);

  const rangeRes = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(mediaFile)}`, {
    headers: { Range: "bytes=100-1123" },
  });
  assert.equal(rangeRes.status, 206);
  assert.equal(rangeRes.headers.get("content-range"), `bytes 100-1123/${expectedSize}`);
  assert.equal((await rangeRes.arrayBuffer()).byteLength, 1024);

  const badRange = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(mediaFile)}`, {
    headers: { Range: "bytes=abc-def" },
  });
  assert.ok([200, 206, 400, 416].includes(badRange.status));

  const oobRange = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(mediaFile)}`, {
    headers: { Range: `bytes=${expectedSize + 9999}-` },
  });
  assert.ok([200, 416].includes(oobRange.status));
});

test("LIVE 5: 40 eşzamanlı istek fırtınası + fuzzing + izole oturum tam yaşam döngüsü", async () => {
  // 5a. 40 paralel istek fırtınası
  const endpoints = ["/api/status", "/api/tools", "/api/sessions", "/api/models", "/api/hooks", "/api/logs", "/api/ping", "/api/health"];
  const storm = Array.from({ length: 40 }, (_, i) => fetch(`${BASE_URL}${endpoints[i % endpoints.length]}`));
  const t0 = performance.now();
  const responses = await Promise.all(storm);
  const elapsed = performance.now() - t0;
  for (const r of responses) {
    assert.equal(r.status, 200, `40 paralel istekte hata: ${r.status}`);
  }
  assert.ok(elapsed < 5000, `40 paralel istek çok yavaş: ${elapsed.toFixed(1)}ms`);

  // 5b. Bozuk JSON + geçersiz oturum ID fuzzing
  const fuzz1 = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{bozuk_json:::!!!",
  });
  assert.ok(fuzz1.status >= 400 && fuzz1.status < 500);

  const fuzz2 = await fetch(`${BASE_URL}/api/sessions/..%2F..%2Fhack/rename`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ title: "test" }),
  });
  assert.ok(fuzz2.status < 500);

  // 5c. İzole oturum yaşam döngüsü (oluştur -> oku -> yeniden adlandır -> yıldızla -> fork -> sil)
  const createRes = await fetch(`${BASE_URL}/api/sessions`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
  });
  assert.equal(createRes.status, 200);
  const created = await createRes.json();
  const sid = created.id;
  assert.ok(sid, "Oturum ID dönmeli");

  const getRes = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}`);
  assert.equal(getRes.status, 200);

  const renRes = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/rename`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ title: "Yıkıcı Test Şğüöç" }),
  });
  assert.equal(renRes.status, 200);

  const starRes = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/star`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ starred: true }),
  });
  assert.equal(starRes.status, 200);

  const delRes = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}?delete_files=1`, {
    method: "DELETE",
  });
  assert.equal(delRes.status, 200);

  // 5d. Son canlılık kontrolü
  const finalPing = await fetch(`${BASE_URL}/api/ping`);
  assert.equal(finalPing.status, 200);
});
