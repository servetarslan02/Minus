import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import { classifyTerminalLine, detectGenericOutputKind } from "./codeTheme.js";

const REPO_ROOT = process.env.MINUS_ROOT || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");
const RELEASE_EXE = process.env.MINUS_EXE || path.join(REPO_ROOT, "app-rust", "target", "release", "Minus.exe");
const ROOT_EXE = path.join(REPO_ROOT, "Minus.exe");
const MINUS_EXE = fs.existsSync(RELEASE_EXE) ? RELEASE_EXE : ROOT_EXE;
const PORT = 18798;
const BASE_URL = `http://127.0.0.1:${PORT}`;

const TMP_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "minus-a2z-destructive-"));
const TMP_SESSION_DB = path.join(TMP_DIR, "a2z-session.db");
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

test("A2Z-A: Çekirdek uçlar, gömülü UI, CORS saldırı engeli ve statik path traversal koruması", async () => {
  const urls = [
    "/api/ping",
    "/api/health",
    "/api/status",
    "/api/slots",
    "/metrics",
    "/api/capabilities",
    "/api/config",
    "/api/models",
  ];
  const resps = await Promise.all(urls.map((u) => fetch(`${BASE_URL}${u}`)));
  for (let i = 0; i < urls.length; i++) {
    assert.equal(resps[i].status, 200, `${urls[i]} 200 dönmeli, döndü: ${resps[i].status}`);
  }

  // CORS: kötü amaçlı origin engellenmeli
  const evilCors = await fetch(`${BASE_URL}/api/ping`, {
    headers: { Origin: "https://evil-attacker.example" },
  });
  assert.notEqual(
    evilCors.headers.get("access-control-allow-origin"),
    "https://evil-attacker.example",
    "Dış kaynaklı kötü amaçlı CORS origin kabul edilmemeli"
  );

  // CORS: yerel localhost origin izinli olmalı
  const goodCors = await fetch(`${BASE_URL}/api/ping`, {
    headers: { Origin: `http://127.0.0.1:${PORT}` },
  });
  assert.equal(goodCors.headers.get("access-control-allow-origin"), `http://127.0.0.1:${PORT}`);

  // Statik traversal: modeller.ini veya sistem dosyası sızmamalı
  for (const badPath of ["/../../modeller.ini", "/%2e%2e/modeller.ini", "/..%5cmodeller.ini"]) {
    const r = await fetch(`${BASE_URL}${badPath}`);
    const body = await r.text();
    assert.doesNotMatch(body, /\[models\]|gguf/i, `Statik traversal dosya sızdırdı: ${badPath}`);
  }
});

test("A2Z-B: Oturumlar, 20 paralel SQLite yazma fırtınası, 10 KB başlık ve tam yaşam döngüsü", async () => {
  // 20 eşzamanlı oturum oluşturma (SQLite WAL kilit / SQLITE_BUSY stres testi)
  const createdList = await Promise.all(
    Array.from({ length: 20 }, () =>
      fetch(`${BASE_URL}/api/sessions`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
      })
    )
  );
  const ids = [];
  for (const r of createdList) {
    assert.equal(r.status, 200, `Eşzamanlı session create hatası: ${r.status}`);
    const j = await r.json();
    assert.ok(j.id);
    ids.push(j.id);
  }
  assert.equal(new Set(ids).size, 20, "20 paralel oturumun tamamı benzersiz ID almalı");

  const targetId = ids[0];
  // 10 KB Türkçe + emoji başlıkla yeniden adlandırma
  const hugeTitle = "İstanbul Şğüöçİı 🚀 ".repeat(500);
  const ren = await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}/rename`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ title: hugeTitle }),
  });
  assert.equal(ren.status, 200);

  // Oku, yıldızla, forkla, truncate, checkpoint, sandbox, compact-preview
  const [getR, starR, forkR, truncR, cpR, sbR, cmpR] = await Promise.all([
    fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}`),
    fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}/star`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ starred: true }),
    }),
    fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}/fork`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({}),
    }),
    fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}/truncate`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ keep_count: 0 }),
    }),
    fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}/checkpoint`),
    fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(targetId)}/sandbox`),
    fetch(`${BASE_URL}/api/sessions/compact-preview`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ session_id: targetId }),
    }),
  ]);
  for (const [label, r] of [
    ["get", getR],
    ["star", starR],
    ["fork", forkR],
    ["truncate", truncR],
    ["checkpoint", cpR],
    ["sandbox", sbR],
    ["compact-preview", cmpR],
  ]) {
    assert.ok(r.status < 500, `Session ${label} 500 dönmemeli: ${r.status}`);
  }

  // Var olmayan oturum ID'leri 500 döndürmemeli
  const ghostStop = await fetch(`${BASE_URL}/api/sessions/olmayan-oturum-xyz/stop`, { method: "POST" });
  assert.ok(ghostStop.status < 500);

  // 20 oturumu paralel sil
  const dels = await Promise.all(
    ids.map((id) => fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(id)}?delete_files=1`, { method: "DELETE" }))
  );
  for (const r of dels) {
    assert.equal(r.status, 200);
  }
});

test("A2Z-C: Dosya sistemi, Diff, Semboller ve v4 Workspace dosya güvenliği", async () => {
  const relFile = "_minus_a2z_tmp_file.txt";
  const absFile = path.join(REPO_ROOT, relFile);
  try {
    // 250 KB Türkçe dosya yaz + oku
    const content = "Satır Şğüöçıİ 0123456789 abcdefghijklmnopqrstuvwxyz\n".repeat(4500);
    const wr = await fetch(`${BASE_URL}/api/file`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ path: relFile, content }),
    });
    assert.equal(wr.status, 200);

    const rd = await fetch(`${BASE_URL}/api/file?path=${encodeURIComponent(relFile)}`);
    assert.equal(rd.status, 200);
    assert.equal((await rd.json()).content, content);

    // v4 /api/workspace/file + /api/workspace/files
    const wfList = await fetch(`${BASE_URL}/api/workspace/files`);
    assert.equal(wfList.status, 200);

    const wfRead = await fetch(`${BASE_URL}/api/workspace/file?path=${encodeURIComponent(relFile)}`);
    assert.equal(wfRead.status, 200);
    assert.equal((await wfRead.json()).ok, true);

    const wfBlocked = await fetch(`${BASE_URL}/api/workspace/file?path=${encodeURIComponent("C:\\Windows\\win.ini")}`);
    assert.equal(wfBlocked.status, 200);
    assert.equal((await wfBlocked.json()).ok, false, "v4 workspace/file C:\\Windows\\win.ini okumamalı");

    // Semboller + dosya geçmişi
    const [sym, hist, diff] = await Promise.all([
      fetch(`${BASE_URL}/api/workspace/symbols?q=formatDuration`),
      fetch(`${BASE_URL}/api/file-history`),
      fetch(`${BASE_URL}/api/file-history/diff?path=${encodeURIComponent(relFile)}`),
    ]);
    assert.equal(sym.status, 200);
    assert.equal(hist.status, 200);
    assert.equal(diff.status, 200);
  } finally {
    try {
      if (fs.existsSync(absFile)) fs.unlinkSync(absFile);
    } catch {}
  }
});

test("A2Z-D: Medya/Görsel güvenliği (file:// bypass engeli), 10 paralel akış ve Range işkencesi", async () => {
  // file:/// prefix bypass denemesi
  const fileProtoBypass = await fetch(
    `${BASE_URL}/api/local-media?path=${encodeURIComponent("file:///C:/Windows/System32/drivers/etc/hosts")}`
  );
  assert.equal(fileProtoBypass.status, 403);

  const imgBypass = await fetch(
    `${BASE_URL}/api/local-image?path=${encodeURIComponent("file:///C:/Windows/win.ini")}`
  );
  assert.equal(imgBypass.status, 403);

  // 4 MB dosya + 10 eşzamanlı akış + SHA-256
  const mediaFile = path.join(MEDIA_DIR, "concurrent_4mb.wav");
  const chunk = Buffer.from('{"minus":"A2Z_STRESS_TEST_DATA_12345"}\n'.repeat(1024));
  const fd = fs.openSync(mediaFile, "w");
  for (let i = 0; i < 110; i++) fs.writeSync(fd, chunk);
  fs.closeSync(fd);
  const expectedHash = crypto.createHash("sha256").update(fs.readFileSync(mediaFile)).digest("hex");

  const parallelStreams = await Promise.all(
    Array.from({ length: 10 }, () => fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(mediaFile)}`))
  );
  for (const r of parallelStreams) {
    assert.equal(r.status, 200);
    const buf = Buffer.from(await r.arrayBuffer());
    assert.equal(crypto.createHash("sha256").update(buf).digest("hex"), expectedHash);
  }
});

test("A2Z-E: Shell, güvenlik duvarı (403 engeli) ve Hook doğrulayıcıları", async () => {
  // Boş komut -> 400
  const emptySh = await fetch(`${BASE_URL}/api/shell`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ command: "   " }),
  });
  assert.equal(emptySh.status, 400);

  // Tehlikeli komut -> 403 Forbidden
  const dangerSh = await fetch(`${BASE_URL}/api/shell`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ command: "Remove-Item -Recurse -Force C:\\Windows\\System32" }),
  });
  assert.equal(dangerSh.status, 403, `Tehlikeli shell komutu 403 ile engellenmeli, döndü: ${dangerSh.status}`);

  // Hatalı çıkış kodu + stderr + Türkçe çıktı
  const failSh = await fetch(`${BASE_URL}/api/shell`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ command: 'Write-Output "Şğüöçİı"; exit 7' }),
  });
  assert.equal(failSh.status, 200);
  const failJson = await failSh.json();
  assert.equal(failJson.ok, false);
  assert.equal(failJson.returncode, 7);
  assert.ok(classifyTerminalLine(failJson.stdout || "", false).startsWith("text-"));

  // Hooks list & 150 KB kod denetimi
  const bigJs = "const x = 1;\n".repeat(12000);
  const chk = await fetch(`${BASE_URL}/api/hooks/check-code`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path: "big.js", content: bigJs }),
  });
  assert.equal(chk.status, 200);
});

test("A2Z-F: Evrensel araçlar, önbellek, MCP JSON-RPC, Notlar/Loglar traversal koruması ve Kuyruk", async () => {
  const [tools, schemaEmpty, schemaMissing, cacheStats, skills, mcps, mcpPool, mem, memStart, notes, todos, logs] = await Promise.all([
    fetch(`${BASE_URL}/api/tools`),
    fetch(`${BASE_URL}/api/tools/schema`),
    fetch(`${BASE_URL}/api/tools/schema?arac=olmayan.arac`),
    fetch(`${BASE_URL}/api/tools/cache/stats`),
    fetch(`${BASE_URL}/api/skills`),
    fetch(`${BASE_URL}/api/mcps`),
    fetch(`${BASE_URL}/api/mcps/pool`),
    fetch(`${BASE_URL}/api/memory`),
    fetch(`${BASE_URL}/api/memory/session-start`),
    fetch(`${BASE_URL}/api/notes`),
    fetch(`${BASE_URL}/api/todos`),
    fetch(`${BASE_URL}/api/logs`),
  ]);
  assert.equal(schemaEmpty.status, 400);
  assert.equal(schemaMissing.status, 404);
  for (const r of [tools, cacheStats, skills, mcps, mcpPool, mem, memStart, notes, todos, logs]) {
    assert.equal(r.status, 200);
  }

  // Var olmayan araç -> 4xx (500 değil)
  const missingTool = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "olmayan_arac_xyz_999", args: {} }),
  });
  assert.ok(missingTool.status >= 400 && missingTool.status < 500);

  // Notlar ve Loglar path traversal koruması
  const noteTrav = await fetch(`${BASE_URL}/api/notes/..%2F..%2Fmodeller.ini`);
  assert.ok(noteTrav.status >= 400 && noteTrav.status < 500, `Not traversal engellenmeli: ${noteTrav.status}`);
  const logTrav = await fetch(`${BASE_URL}/api/logs/..%2F..%2Fmodeller.ini`);
  assert.ok(logTrav.status >= 400 && logTrav.status < 500, `Log traversal engellenmeli: ${logTrav.status}`);

  // MCP JSON-RPC uç noktası
  const mcpInit = await fetch(`${BASE_URL}/mcp`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }),
  });
  assert.equal(mcpInit.status, 200);
  const mcpJson = await mcpInit.json();
  assert.equal(detectGenericOutputKind("mcp", JSON.stringify(mcpJson)), "json");

  // Kuyruk (queue) yaşam döngüsü: ekle -> listele -> pop
  const qSid = `a2z-queue-${Date.now()}`;
  const qAdd = await fetch(`${BASE_URL}/api/queue/${qSid}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ content: "Yıkıcı kuyruk mesajı Şğüöç" }),
  });
  assert.equal(qAdd.status, 200);
  const qPop = await fetch(`${BASE_URL}/api/queue/${qSid}/pop`, { method: "POST" });
  assert.equal(qPop.status, 200);
  assert.equal((await qPop.json()).item.content, "Yıkıcı kuyruk mesajı Şğüöç");
});

test("A2Z-G: Tüm v4 alt sistemleri (Proxy, Engine, RAG, Graph, Audio, Automation, Browser, Eval) & 60 paralel fırtına", async () => {
  const v4Gets = [
    "/v1/models",
    "/api/monitor",
    "/api/stats",
    "/api/engine/route",
    "/api/rag/stats",
    "/api/rag/embed/config",
    "/api/scheduled-tasks",
    "/api/tool-tasks",
    "/api/research/runs",
    "/api/library/templates",
    "/api/characters",
    "/api/audio/status",
    "/api/browser/live/state",
    "/api/browser/native/state",
    "/api/memory/graph",
    "/api/memory/auto-extract/config",
    "/api/remote/config",
  ];
  const v4Res = await Promise.all(v4Gets.map((u) => fetch(`${BASE_URL}${u}`)));
  for (let i = 0; i < v4Gets.length; i++) {
    assert.equal(v4Res[i].status, 200, `v4 uç noktası 200 dönmeli: ${v4Gets[i]} -> ${v4Res[i].status}`);
  }
  const evalRunRes = await fetch(`${BASE_URL}/api/eval/run`, { method: "POST" });
  assert.equal(evalRunRes.status, 200, `v4 eval POST 200 dönmeli: ${evalRunRes.status}`);

  // RAG arama (boş + Türkçe)
  const ragEmpty = await fetch(`${BASE_URL}/api/rag/search`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query: "", limit: 5 }),
  });
  assert.equal(ragEmpty.status, 200);

  const ragTr = await fetch(`${BASE_URL}/api/rag/search`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query: "İstanbul şğüöçİı", limit: 10 }),
  });
  assert.equal(ragTr.status, 200);

  // Bozuk OpenAI/Anthropic uyumluluk gövdeleri -> 4xx/502 (sunucu çökmeden)
  for (const ep of ["/v1/chat/completions", "/v1/embeddings", "/v1/messages"]) {
    const r = await fetch(`${BASE_URL}${ep}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: "{bozuk_json",
    });
    assert.ok(r.status >= 400 && r.status < 500, `${ep} bozuk JSON'da 4xx dönmeli: ${r.status}`);
  }

  // 60 eşzamanlı karma fırtına
  const t0 = performance.now();
  const storm60 = await Promise.all(
    Array.from({ length: 60 }, (_, i) => fetch(`${BASE_URL}${v4Gets[i % v4Gets.length]}`))
  );
  const dt = performance.now() - t0;
  for (const r of storm60) {
    assert.equal(r.status, 200);
  }
  assert.ok(dt < 10_000, `60 paralel v4 fırtınası çok yavaş: ${dt.toFixed(1)}ms`);

  // Son canlılık kontrolü
  assert.equal((await fetch(`${BASE_URL}/api/ping`)).status, 200);
});

test("A2Z-H: Kalan tüm uçlar — Upload-Drop, Undo/Revert, Git, Launch-Profile, Offload-Plan, Parallel-Fetch & Send/Stream", async () => {
  // 1. /api/upload-drop: boş base64 -> 400, traversal dosya adı temizleme
  const upEmpty = await fetch(`${BASE_URL}/api/upload-drop`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ filename: "test.txt", content_base64: "" }),
  });
  assert.equal(upEmpty.status, 400);

  const upValid = await fetch(`${BASE_URL}/api/upload-drop`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      filename: "..\\..\\Windows\\hack_test.txt",
      content_base64: Buffer.from("Minus upload testi Şğüöç", "utf8").toString("base64"),
    }),
  });
  assert.equal(upValid.status, 200);
  const upJson = await upValid.json();
  assert.equal(upJson.ok, true);
  assert.ok(!upJson.path.toLowerCase().includes("\\windows\\"), "Upload Windows dizinine düşmemeli");
  try {
    if (upJson.path && fs.existsSync(upJson.path)) fs.unlinkSync(upJson.path);
  } catch {}

  // 2. /api/undo/revert-files: boş liste -> 400, korumalı Windows yolu -> reddedilmeli
  const undoEmpty = await fetch(`${BASE_URL}/api/undo/revert-files`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ paths: [] }),
  });
  assert.equal(undoEmpty.status, 400);

  const undoWin = await fetch(`${BASE_URL}/api/undo/revert-files`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ paths: ["C:\\Windows\\win.ini"] }),
  });
  assert.equal(undoWin.status, 200);
  assert.equal((await undoWin.json()).ok, false);

  // 3. /api/project/git: sadece izinli salt-okunur işlemler, geçersiz op engeli
  const gitStatus = await fetch(`${BASE_URL}/api/project/git`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "status" }),
  });
  assert.equal(gitStatus.status, 200);

  const gitInject = await fetch(`${BASE_URL}/api/project/git`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ op: "push --force" }),
  });
  assert.equal(gitInject.status, 200);
  assert.equal((await gitInject.json()).ok, false, "İzin dışı git op engellenmeli");

  // 4. /api/agents/launch-profile & /api/engine/offload-plan
  const lpRes = await fetch(`${BASE_URL}/api/agents/launch-profile`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ agent: "claude", lean: true }),
  });
  assert.equal(lpRes.status, 200);

  const offRes = await fetch(`${BASE_URL}/api/engine/offload-plan`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ model_size_gb: 14, vram_gb: 12 }),
  });
  assert.equal(offRes.status, 200);

  // 5. /api/browser/parallel-fetch: boş dizi -> ok:false
  const pfEmpty = await fetch(`${BASE_URL}/api/browser/parallel-fetch`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ urls: [] }),
  });
  assert.equal(pfEmpty.status, 200);
  assert.equal((await pfEmpty.json()).ok, false);

  // 6. /api/sessions/{id}/send (boş mesaj) + /stream (var olmayan oturum) -> 500 olmadan dönmeli
  const sendEmpty = await fetch(`${BASE_URL}/api/sessions/nonexistent-sid/send`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ content: "" }),
  });
  assert.ok(sendEmpty.status < 500, `Boş send 500 dönmemeli: ${sendEmpty.status}`);

  const streamGhost = await fetch(`${BASE_URL}/api/sessions/nonexistent-sid/stream`);
  assert.ok(streamGhost.status < 500, `Olmayan stream 500 dönmemeli: ${streamGhost.status}`);

  // 7. /api/notes traversal ile yazma engeli
  const noteWriteTrav = await fetch(`${BASE_URL}/api/notes`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "../../evil_note.md", content: "test" }),
  });
  assert.ok(noteWriteTrav.status >= 200 && noteWriteTrav.status < 500, `Traversal 500 dönmemeli: ${noteWriteTrav.status}`);
  if (noteWriteTrav.status === 200) {
    const travJson = await noteWriteTrav.json().catch(() => null);
    assert.equal(travJson?.ok, false, "Traversal yazma ok:false dönmeli");
  }
  assert.ok(
    !fs.existsSync(path.join(REPO_ROOT, "evil_note.md")) && !fs.existsSync(path.join(REPO_ROOT, "data", "evil_note.md")),
    "Traversal üst dizine evil_note.md yazmamalı"
  );
});

test("A2Z-I: Son düzeltmeler — Kuyruk/Yönlendirme stresi, 4 MB Range OOM tavanı, 10 KB upload adı, file:// SSRF ve Composer tek-buton sözleşmesi", async () => {
  // 1. Kuyruk / yönlendirme uçtan uca stresi ({ content } sözleşmesi + FIFO + iptal)
  const qSid = `a2z-steer-${Date.now()}`;
  const emptyQ = await fetch(`${BASE_URL}/api/queue/${qSid}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ content: "   " }),
  });
  assert.equal(emptyQ.status, 400);
  assert.equal((await emptyQ.json()).ok, false, "Boş kuyruk mesajı reddedilmeli");

  const msgs = Array.from({ length: 10 }, (_, i) => `Yönlendirme #${i + 1}: İstanbul şğüöç 🚀\nSatır 2`);
  const ids = [];
  for (const m of msgs) {
    const r = await fetch(`${BASE_URL}/api/queue/${qSid}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ content: m }),
    });
    assert.equal(r.status, 200);
    const j = await r.json();
    assert.equal(j.ok, true);
    assert.ok(j.id > 0);
    ids.push(j.id);
  }
  const listR = await fetch(`${BASE_URL}/api/queue/${qSid}`);
  const listJ = await listR.json();
  assert.equal(listJ.items.length, 10, "10 kuyruk mesajının tamamı listelenmeli");

  // İlk mesajı pop et (FIFO doğrulaması)
  const popR = await fetch(`${BASE_URL}/api/queue/${qSid}/pop`, { method: "POST" });
  const popJ = await popR.json();
  assert.equal(popJ.ok, true);
  assert.equal(popJ.item.content, msgs[0]);

  // Kalan 9 mesajı paralel iptal et (DELETE)
  const cancels = await Promise.all(
    ids.slice(1).map((id) => fetch(`${BASE_URL}/api/queue/${qSid}/${id}`, { method: "DELETE" }))
  );
  for (const c of cancels) assert.equal(c.status, 200);
  const afterList = await (await fetch(`${BASE_URL}/api/queue/${qSid}`)).json();
  assert.equal(afterList.items.length, 0, "İptal sonrası kuyruk tamamen boşalmalı");

  // 2. 6 MB dosyada Range: bytes=0-1999999999 -> 4 MB tavanı (OOM engeli) + 416 sınır dışı
  const big6 = path.join(MEDIA_DIR, "range_oom_6mb.wav");
  const blk = Buffer.from('{"r":"0123456789abcdef"}\n'.repeat(1024));
  const fd = fs.openSync(big6, "w");
  for (let i = 0; i < 260; i++) fs.writeSync(fd, blk);
  fs.closeSync(fd);
  const sz6 = fs.statSync(big6).size;
  assert.ok(sz6 > 5 * 1024 * 1024);

  const oomRange = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(big6)}`, {
    headers: { Range: "bytes=0-1999999999" },
  });
  assert.equal(oomRange.status, 206);
  const oomLen = (await oomRange.arrayBuffer()).byteLength;
  assert.equal(oomLen, 4 * 1024 * 1024, `Range isteği 4 MB tavanında kesilmeli, dönen: ${oomLen}`);

  const oob416 = await fetch(`${BASE_URL}/api/local-media?path=${encodeURIComponent(big6)}`, {
    headers: { Range: `bytes=${sz6 + 500}-` },
  });
  assert.equal(oob416.status, 416, `Sınır dışı Range 416 dönmeli, döndü: ${oob416.status}`);

  // 3. 10.000 karakterlik dosya adıyla /api/upload-drop -> MAX_PATH çökmeden <= 120 karakterle 200 OK
  const longName = `${"a".repeat(10000)}.txt`;
  const upLong = await fetch(`${BASE_URL}/api/upload-drop`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      filename: longName,
      content_base64: Buffer.from("uzun ad testi", "utf8").toString("base64"),
    }),
  });
  assert.equal(upLong.status, 200);
  const upLongJ = await upLong.json();
  assert.equal(upLongJ.ok, true);
  assert.ok(upLongJ.filename.length <= 120, `Dosya adı <=120 karakter olmalı: ${upLongJ.filename.length}`);
  try {
    if (upLongJ.path && fs.existsSync(upLongJ.path)) fs.unlinkSync(upLongJ.path);
  } catch {}

  // 4. /api/browser/parallel-fetch -> file:// şeması reddedilmeli
  const ssrfFile = await fetch(`${BASE_URL}/api/browser/parallel-fetch`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ urls: ["file:///C:/Windows/win.ini", "ftp://example.com/a"] }),
  });
  assert.equal(ssrfFile.status, 200);
  const ssrfJ = await ssrfFile.json();
  assert.ok(
    ssrfJ.ok === false || (Array.isArray(ssrfJ.pages) && ssrfJ.pages.length === 2 && ssrfJ.pages.every((p) => p.ok === false)),
    "file:// ve ftp:// şemaları reddedilmeli"
  );

  // 5. ChatComposer tek-buton & enqueuePrompt sözleşme doğrulaması
  const composerSrc = fs.readFileSync(
    path.join(REPO_ROOT, "app-rust", "ui", "src", "components", "chat", "ChatComposer.jsx"),
    "utf8"
  );
  assert.match(composerSrc, /streaming && !input\.trim\(\) && !attachUrl && attachedDocs\.length === 0 \?[\s\S]{0,80}?key="stop-btn"/, "Durdur butonu sadece kutu boşken görünmeli");
  assert.match(composerSrc, /key="queue-send-btn"[\s\S]*?enqueuePrompt\(input\)/, "Akışta gönder ikonu enqueuePrompt(input) çağırmalı");
  assert.doesNotMatch(composerSrc, /<span>Gönder<\/span>/, "Fazladan Gönder metin butonu olmamalı");
});
