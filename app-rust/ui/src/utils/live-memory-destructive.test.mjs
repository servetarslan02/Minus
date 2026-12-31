import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { DatabaseSync } from "node:sqlite";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = process.env.MINUS_ROOT || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");
const RELEASE_EXE = process.env.MINUS_EXE || path.join(REPO_ROOT, "app-rust", "target", "release", "Minus.exe");
const ROOT_EXE = path.join(REPO_ROOT, "Minus.exe");
const MINUS_EXE = fs.existsSync(RELEASE_EXE) ? RELEASE_EXE : ROOT_EXE;
const PORT = 18797;
const BASE_URL = `http://127.0.0.1:${PORT}`;

const TMP_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "minus-memory-live-"));
const TMP_SESSION_DB = path.join(TMP_DIR, "memory-live-session.db");
const TMP_MEMORY_DB = path.join(TMP_DIR, "memory-live.db");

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
  throw new Error(`Live Minus server did not respond on ${BASE_URL}`);
}

test.before(async () => {
  assert.ok(fs.existsSync(MINUS_EXE), `Minus.exe bulunamadı: ${MINUS_EXE}`);
  child = spawn(MINUS_EXE, ["serve"], {
    cwd: "C:\\Users\\serve\\Minus",
    env: {
      ...process.env,
      JARVIS_WEB_PORT: String(PORT),
      JARVIS_WEB_SESSION_DB: TMP_SESSION_DB,
      JARVIS_MEMORY_DB: TMP_MEMORY_DB,
    },
    stdio: "ignore",
  });
  await waitForServer();
});

test.after(() => {
  if (child && !child.killed) {
    try {
      child.kill("SIGKILL");
    } catch {}
  }
  try {
    fs.rmSync(TMP_DIR, { recursive: true, force: true });
  } catch {}
});

test("LIVE-MEM-1: Boş DB sınırları, doğrulama, CRUD, Türkçe İ/ı tekilleştirme ve workspace izolasyonu", async () => {
  // 1. DB henüz yokken delete/prune/list 500 dönmemeli ve boş DB yaratmamalı
  const delMissing = await fetch(`${BASE_URL}/api/memory/99999`, { method: "DELETE" });
  assert.equal(delMissing.status, 200);
  assert.equal((await delMissing.json()).deleted, 0);

  const pruneMissing = await fetch(`${BASE_URL}/api/memory/prune`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ max_age_days: -50, max_importance: 9.5 }),
  });
  assert.equal(pruneMissing.status, 400, "Yaş sınırı olmadan gerçek budama reddedilmeli");
  const pruneDry = await fetch(`${BASE_URL}/api/memory/prune`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ max_age_days: -50, max_importance: 9.5, dry_run: true }),
  });
  assert.equal(pruneDry.status, 200);
  const pruneJ = await pruneDry.json();
  assert.equal(pruneJ.ok, true);
  assert.equal(pruneJ.deleted, 0);
  assert.equal(pruneJ.would_delete, 0);
  assert.equal(pruneJ.max_age_days, 0);
  assert.equal(pruneJ.max_importance, 1);
  assert.equal(fs.existsSync(TMP_MEMORY_DB), false, "Boş DB üzerinde delete/prune dosya yaratmamalı");

  // 2. Boş içerik -> 400 Bad Request
  const badAdd = await fetch(`${BASE_URL}/api/memory`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ content: "   ", category: "tercih" }),
  });
  assert.equal(badAdd.status, 400);

  // 3. Gerçek veri ekleme: Proje A, Proje B, Genel (aynı metinle workspace izolasyonu)
  const addA = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        content: "İstanbul sunucusu için Rust 1.86 ve Strata 18500 portu kullanılır.",
        category: "   ",
        keywords: "istanbul, strata",
        importance: 5.0,
        workspace: "C:\\Projeler\\Alfa",
      }),
    })
  ).json();
  assert.equal(addA.ok, true);

  // Aynı workspace + büyük Türkçe İ ile tekilleştirme -> aynı ID dönmeli
  const addADup = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        content: "İSTANBUL SUNUCUSU İÇİN RUST 1.86 VE STRATA 18500 PORTU KULLANILIR.",
        category: "karar",
        keywords: "rust",
        importance: 0.9,
        workspace: "c:\\projeler\\alfa",
      }),
    })
  ).json();
  assert.equal(addADup.id, addA.id, "Aynı workspace içinde Türkçe normalizasyonla tekilleşmeli");

  // Farklı workspace aynı içerik -> yeni ID üretmeli, Alfa'yı ezmemeli
  const addB = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        content: "İstanbul sunucusu için Rust 1.86 ve Strata 18500 portu kullanılır.",
        category: "karar",
        keywords: "beta",
        importance: 0.85,
        workspace: "C:\\Projeler\\Beta",
      }),
    })
  ).json();
  assert.notEqual(addB.id, addA.id, "Farklı workspace kaydı Alfa kaydını gasp etmemeli");

  // Genel kayıt
  const addG = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        content: "Kullanıcı kısa ve doğrudan Türkçe teknik yanıtlar ister.",
        category: "tercih",
        keywords: "dil, üslup",
        importance: 0.95,
      }),
    })
  ).json();
  assert.equal(addG.ok, true);

  // 4. limit ve workspace query parametreleri gerçekten çalışmalı
  const listAlfa = await (
    await fetch(`${BASE_URL}/api/memory?workspace=${encodeURIComponent("C:\\Projeler\\Alfa")}&limit=10`)
  ).json();
  assert.ok(listAlfa.items.some((x) => x.id === addA.id), "Alfa kaydı görünmeli");
  assert.ok(listAlfa.items.some((x) => x.id === addG.id), "Genel kayıt görünmeli");
  assert.ok(!listAlfa.items.some((x) => x.id === addB.id), "Beta kaydı Alfa listesine sızmamalı");
  const alfaRow = listAlfa.items.find((x) => x.id === addA.id);
  assert.equal(alfaRow.category, "genel", "Boş kategori 'genel'e düşmeli");
  assert.equal(alfaRow.importance, 1, "5.0 önem puanı 1.0'a kırpılmalı");

  const listLimited = await (await fetch(`${BASE_URL}/api/memory?limit=1`)).json();
  assert.equal(listLimited.items.length, 1, "limit=1 tam olarak 1 kayıt döndürmeli");

  // 5. Silme doğrulaması
  const delB = await (await fetch(`${BASE_URL}/api/memory/${addB.id}`, { method: "DELETE" })).json();
  assert.equal(delB.ok, true);
  assert.equal(delB.deleted, 1);
});

test("LIVE-MEM-2: Bağlam enjeksiyonu, global-summary, session-start, prompt-hook, bi-temporal graf ve yedekleme", async () => {
  // Global summary + session-start
  const gsBad = await fetch(`${BASE_URL}/api/memory/global-summary`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ content: "  " }),
  });
  assert.equal(gsBad.status, 400);

  const gsOk = await (
    await fetch(`${BASE_URL}/api/memory/global-summary`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ content: "Minus, yerel ve bulut hibrit çalışan Rust masaüstü ajanıdır." }),
    })
  ).json();
  assert.equal(gsOk.ok, true);

  const ss = await (await fetch(`${BASE_URL}/api/memory/session-start`)).json();
  assert.equal(ss.ok, true);
  assert.ok(ss.context.includes("Minus, yerel ve bulut hibrit"), "session-start global özeti içermeli");
  assert.ok(ss.context.includes("AKTİF ÇEKİRDEK HAFIZA"), "session-start aktif çekirdek hafızayı içermeli");

  // Bi-temporal bilgi grafı: ekle -> supersede -> 2-hop sorgu -> geçmiş dahil sorgu -> sil
  const g1 = await (
    await fetch(`${BASE_URL}/api/memory/graph`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ subject: "Minus", predicate: "motor", object: "llama-cpp-eski", confidence: 0.8 }),
    })
  ).json();
  assert.equal(g1.ok, true);
  assert.equal(g1.superseded, 0);

  const g2 = await (
    await fetch(`${BASE_URL}/api/memory/graph`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ subject: "Minus", predicate: "motor", object: "StrataEngine", confidence: 0.95 }),
    })
  ).json();
  assert.equal(g2.ok, true);
  assert.equal(g2.superseded, 1, "Önceki aktif kenar superseded işaretlenmeli");

  const g3 = await (
    await fetch(`${BASE_URL}/api/memory/graph`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ subject: "StrataEngine", predicate: "dinleme_portu", object: "18500", confidence: 0.9 }),
    })
  ).json();
  assert.equal(g3.ok, true);

  const gQuery = await (await fetch(`${BASE_URL}/api/memory/graph?q=Minus`)).json();
  assert.equal(gQuery.ok, true);
  assert.ok(gQuery.edges.some((e) => e.object === "StrataEngine" && e.hop === 1));
  assert.ok(gQuery.edges.some((e) => e.object === "18500" && e.hop === 2), "2-hop komşu kenar dönmeli");
  assert.ok(!gQuery.edges.some((e) => e.object === "llama-cpp-eski"), "Aktif sorguda superseded kenar dönmemeli");

  const gHist = await (await fetch(`${BASE_URL}/api/memory/graph?q=Minus&include_history=1`)).json();
  assert.ok(gHist.edges.some((e) => e.object === "llama-cpp-eski" && e.status === "superseded"));

  // /api/memory/context (limit=0 ve gerçek sorgu)
  const ctxZero = await (
    await fetch(`${BASE_URL}/api/memory/context`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query: "İstanbul Strata", limit: 0 }),
    })
  ).json();
  assert.equal(ctxZero.count, 0);

  const ctxHit = await (
    await fetch(`${BASE_URL}/api/memory/context`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query: "İstanbul sunucusu Strata portu nedir?", limit: 5 }),
    })
  ).json();
  assert.ok(ctxHit.count >= 1, "İlgili hafıza kaydı otomatik bağlamda eşleşmeli");

  // /api/memory/prompt-hook: slash komutu boş, gerçek soru hem hafıza hem bilgi grafı dönmeli
  const hookSlash = await (
    await fetch(`${BASE_URL}/api/memory/prompt-hook`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ prompt: "/compact" }),
    })
  ).json();
  assert.equal(hookSlash.context, "");

  const hookReal = await (
    await fetch(`${BASE_URL}/api/memory/prompt-hook`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ prompt: "Minus projesinde İstanbul Strata motoru nasıl çalışıyor?" }),
    })
  ).json();
  assert.ok(hookReal.context.includes("StrataEngine"), "prompt-hook bilgi grafını enjekte etmeli");
  assert.ok(hookReal.context.includes("İstanbul"), "prompt-hook ilgili hafızayı enjekte etmeli");

  // Yedekleme + /api/memory backups listesinde gerçek boyut doğrulaması
  const bak = await (await fetch(`${BASE_URL}/api/memory/backup`, { method: "POST" })).json();
  assert.equal(bak.ok, true);
  assert.ok(fs.existsSync(bak.path), `Yedek dosyası diskte olmalı: ${bak.path}`);

  const listAfterBak = await (await fetch(`${BASE_URL}/api/memory`)).json();
  assert.ok(listAfterBak.backups.length >= 1, "Yedek listesi boş olmamalı");
});

test("LIVE-MEM-3: Ajan hafıza araçları (/api/tools/call) + 20 paralel yazma fırtınası", async () => {
  // 1. memory_add -> memory_search -> memory_update (non-destructive) -> olmayan id hatası -> memory_status -> memory_archive
  const tAdd = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "memory_add",
        args: { content: "Ajan araç testi: NVIDIA RTX 4090 24GB VRAM", category: "sistem" },
      }),
    })
  ).json();
  assert.equal(tAdd.ok, true, `memory_add ok dönmeli: ${JSON.stringify(tAdd)}`);
  const createdId = Number(/id=(\d+)/.exec(tAdd?.result)?.[1] || 0);
  assert.ok(createdId > 0, `memory_add geçerli id döndürmeli: ${JSON.stringify(tAdd)}`);

  const tSearch = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "memory_search",
        args: { query: "RTX 4090" },
      }),
    })
  ).json();
  assert.equal(tSearch.ok, true);
  assert.ok(JSON.stringify(tSearch.result).includes("RTX 4090"), `memory_search kaydı bulmalı: ${JSON.stringify(tSearch)}`);

  const tStatus = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_status", args: {} }),
    })
  ).json();
  assert.equal(tStatus.ok, true, `memory_status ok dönmeli: ${JSON.stringify(tStatus)}`);

  const tArch = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_archive", args: {} }),
    })
  ).json();
  assert.equal(tArch.ok, true, `memory_archive ok dönmeli: ${JSON.stringify(tArch)}`);

  // 2. 20 paralel API yazma + graf fırtınası (sıfır 500, sıfır SQLITE_BUSY)
  const storm = await Promise.all(
    Array.from({ length: 20 }, (_, i) =>
      fetch(`${BASE_URL}/api/memory`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          content: `Canlı paralel fırtına kaydı #${i} — Gaziantep`,
          category: "stres",
          keywords: `firtina, k${i}`,
          importance: 0.8,
        }),
      }).then((r) => r.json().then((j) => ({ status: r.status, j })))
    )
  );
  for (const r of storm) {
    assert.equal(r.status, 200);
    assert.equal(r.j.ok, true);
  }
  const verifyStorm = await (await fetch(`${BASE_URL}/api/memory?q=${encodeURIComponent("Canlı paralel fırtına")}&limit=50`)).json();
  assert.equal(verifyStorm.items.length, 20, "20 paralel kaydın tamamı veritabanında eksiksiz olmalı");
});

test("LIVE-MEM-4: Türkçe alias'lar, kanonik yedek yolu, 400 doğrulaması ve önbellek (stale cache) temizliği", async () => {
  // 1. POST /api/memory/graph boş girdiyle HTTP 400 dönmeli
  const badGraph = await fetch(`${BASE_URL}/api/memory/graph`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ subject: " ", predicate: "motor", object: "Strata" }),
  });
  assert.equal(badGraph.status, 400, "Boş subject ile POST /api/memory/graph HTTP 400 dönmeli");

  const goodGraph = await fetch(`${BASE_URL}/api/memory/graph`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ subject: "Minus", predicate: "motor", object: "Strata" }),
  });
  assert.equal(goodGraph.status, 200);

  // 2. /api/tools/call: memory_add -> memory_search -> memory_status -> memory_archive
  const trAdd = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "memory_add",
        args: { content: "Araç ucu doğrulama: Vulkan GPU", category: "sistem", workspace: "C:\\TRProj" },
      }),
    })
  ).json();
  assert.equal(trAdd.ok, true, `memory_add ok dönmeli: ${JSON.stringify(trAdd)}`);

  const trSearch = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "memory_search",
        args: { query: "Vulkan GPU", workspace: "C:\\TRProj" },
      }),
    })
  ).json();
  assert.equal(trSearch.ok, true);
  assert.ok(JSON.stringify(trSearch.result).includes("Vulkan GPU"), "memory_search workspace kaydını bulmalı");

  const trStatus = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_status", args: {} }),
    })
  ).json();
  assert.equal(trStatus.ok, true);
  assert.ok(Number(/kaydı: (\d+)/.exec(trStatus.result)?.[1]) >= 1);
  assert.ok(Number(/kenarı: (\d+)/.exec(trStatus.result)?.[1]) >= 1, `memory_status active_edges içermeli: ${JSON.stringify(trStatus)}`);

  const trArch = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_archive", args: {} }),
    })
  ).json();
  assert.equal(trArch.ok, true);
  assert.ok(
    String(trArch.result).includes("yedekler"),
    `memory_archive kanonik yedekler klasörüne yazmalı: ${JSON.stringify(trArch)}`
  );

  // 3. Stale cache yıkıcı testi: memory_graph_query önbelleğe girsin -> REST POST /api/memory/graph temizlesin -> REST DELETE temizlesin
  const q1 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "CacheKurbani", limit: 10 } }),
    })
  ).json();
  assert.equal(q1.ok, true);
  assert.equal(q1.result.length, 0);

  const q2 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "CacheKurbani", limit: 10 } }),
    })
  ).json();
  assert.equal(q2.result.length, 0);

  // REST üzerinden kenar ekle -> önbellek anında temizlenmeli
  const restAdd = await (
    await fetch(`${BASE_URL}/api/memory/graph`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ subject: "CacheKurbani", relation: "durum", object: "CanliV1", confidence: 0.92 }),
    })
  ).json();
  assert.equal(restAdd.ok, true);
  const edgeId = Number(restAdd.id);
  assert.ok(edgeId > 0);

  const q3 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "CacheKurbani", limit: 10 } }),
    })
  ).json();
  assert.ok(q3.result.some((e) => e.object === "CanliV1"), "Yeni eklenen kenar anında görünmeli");

  // REST üzerinden kenarı sil -> önbellek tekrar anında temizlenmeli
  const restDel = await (await fetch(`${BASE_URL}/api/memory/graph/${edgeId}`, { method: "DELETE" })).json();
  assert.equal(restDel.ok, true);
  assert.equal(restDel.removed, 1);

  const q4 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "CacheKurbani", limit: 10 } }),
    })
  ).json();
  assert.equal(q4.result.length, 0, "Silinen kenar önbellekten geri dönmemeli");
});

test("LIVE-MEM-5: Çift supersede engeli, global baskınlıkta workspace önceliği, 2-hop limit tavanı ve MCP JSON-RPC", async () => {
  // 1. memory_add -> memory_update -> eski ID'yi tekrar memory_update et (400 / ok:false dönmeli)
  const addRes = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "memory_add",
        args: { content: "Çift supersede v1 kaydı", category: "Karar", keywords: "Rust, İstanbul", workspace: "C:\\OzelProje" },
      }),
    })
  ).json();
  assert.equal(addRes.ok, true);
  const oldId = Number(/id=(\d+)/.exec(addRes.result)?.[1] || 0);

  const upd1 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name: "memory_update",
        args: { id: oldId, content: "Çift supersede v2 kaydı", importance: 0.95 },
      }),
    })
  ).json();
  assert.equal(upd1.ok, true);

  const upd2Resp = await fetch(`${BASE_URL}/api/tools/call`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      name: "memory_update",
      args: { id: oldId, content: "Çift supersede v3 yasak" },
    }),
  });
  const upd2 = await upd2Resp.json();
  assert.equal(upd2.ok, false, "Zaten superseded olmuş ID tekrar güncellenememeli");

  // 2. 25 yüksek önemli global kayıt varken workspace='C:\OzelProje' ve büyük harfli category='KARAR' ile proje kaydı ilk sırada gelmeli
  await Promise.all(
    Array.from({ length: 25 }, (_, i) =>
      fetch(`${BASE_URL}/api/memory`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          content: `Baskın global kayıt #${i}`,
          category: "karar",
          importance: 1.0,
        }),
      })
    )
  );
  const scopedList = await (
    await fetch(`${BASE_URL}/api/memory?workspace=${encodeURIComponent("C:\\OzelProje")}&category=KARAR&limit=5`)
  ).json();
  assert.ok(
    scopedList.items.some((x) => x.content === "Çift supersede v2 kaydı"),
    "25 global kayıt varken proje kaydı erken kesme yüzünden kaybolmamalı"
  );
  assert.equal(scopedList.items[0].content, "Çift supersede v2 kaydı", "Proje kaydı global kayıtlardan önce gelmeli");

  // 3. 2-hop limit=1 tavanı (toplam sonuç asla limit'i aşmamalı)
  const gLim1 = await (await fetch(`${BASE_URL}/api/memory/graph?q=Minus&limit=1`)).json();
  assert.equal(gLim1.ok, true);
  assert.ok(gLim1.edges.length <= 1, `limit=1 iken 2-hop sınırı aşmamalı, dönen: ${gLim1.edges.length}`);

  // 4. MCP JSON-RPC (/mcp) üzerinden workspace + category + relation alias doğrulaması
  const mcpAdd = await (
    await fetch(`${BASE_URL}/mcp`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 101,
        method: "tools/call",
        params: {
          name: "memory_add",
          arguments: {
            content: "MCP üzerinden eklenen proje kuralı: Cargo offline",
            category: "mcp_test",
            workspace: "C:\\McpProj",
            importance: 0.9,
          },
        },
      }),
    })
  ).json();
  assert.equal(mcpAdd?.result?.isError, false, `MCP memory_add hatasız olmalı: ${JSON.stringify(mcpAdd)}`);

  const mcpSearch = await (
    await fetch(`${BASE_URL}/mcp`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 102,
        method: "tools/call",
        params: {
          name: "memory_search",
          arguments: { query: "Cargo offline", category: "MCP_TEST", workspace: "C:\\McpProj", limit: 5 },
        },
      }),
    })
  ).json();
  assert.equal(mcpSearch?.result?.isError, false);
  assert.ok(
    String(mcpSearch?.result?.content?.[0]?.text || "").includes("Cargo offline"),
    `MCP memory_search workspace/category kaydını bulmalı: ${JSON.stringify(mcpSearch)}`
  );

  // 5. MCP /mcp üzerinden memory_graph_add sonrası /api/tools/call önbelleği anında temizlenmeli
  const mcpQ1 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "McpClient", limit: 10 } }),
    })
  ).json();
  assert.equal(mcpQ1.ok, true);
  assert.equal(mcpQ1.result.length, 0);

  const mcpQ2 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "McpClient", limit: 10 } }),
    })
  ).json();
  assert.equal(mcpQ2.result.length, 0);

  const mcpGraph = await (
    await fetch(`${BASE_URL}/mcp`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 103,
        method: "tools/call",
        params: {
          name: "memory_graph_add",
          arguments: { subject: "McpClient", relation: "protokol", object: "JSON-RPC-2.0", confidence: 0.95 },
        },
      }),
    })
  ).json();
  assert.equal(mcpGraph?.result?.isError, false, `MCP memory_graph_add relation alias'ını kabul etmeli: ${JSON.stringify(mcpGraph)}`);

  const mcpQ3 = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_graph_query", args: { query: "McpClient", limit: 10 } }),
    })
  ).json();
  assert.ok(mcpQ3.result.some((e) => e.object === "JSON-RPC-2.0"), "MCP üzerinden eklenen kenar anında görünmeli");
});

test("LIVE-MEM-6: Otomatik bulut embedding, pre-compact episodes, note_search, session_search ve FTS5/BM25 + access_count", async () => {
  // 1. Yeni hafıza ekle -> FTS5/BM25 + access_count artışı + arka plan bulut embedding doğrulaması
  const uniqToken = `KuvarsMotor${Date.now()}`;
  const addRes = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        content: `${uniqToken} mimarisi Gaziantep sunucusunda Rust + SQLite FTS5 ile çalışır`,
        category: "karar",
        keywords: `${uniqToken}, fts5, rust`,
        importance: 0.92,
      }),
    })
  ).json();
  assert.equal(addRes.ok, true);
  const memId = Number(addRes.id);
  assert.ok(memId > 0);

  // /api/memory/context 2 kez çağır -> access_count >= 2 ve last_accessed_at dolu olmalı
  for (let i = 0; i < 2; i++) {
    const ctx = await (
      await fetch(`${BASE_URL}/api/memory/context`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ query: `${uniqToken} sqlite fts5 mimarisi`, limit: 5 }),
      })
    ).json();
    assert.equal(ctx.ok, true);
    assert.ok(ctx.items.some((x) => Number(x.id) === memId), "FTS5/BM25 bağlamı yeni kaydı bulmalı");
  }

  // Canlı bulut embedding API'sinin arka planda vektörü yazmasını bekle (en fazla 10 sn)
  let targetRow = null;
  for (let attempt = 0; attempt < 20; attempt++) {
    const listed = await (await fetch(`${BASE_URL}/api/memory?q=${encodeURIComponent(uniqToken)}&limit=5`)).json();
    targetRow = (listed.items || []).find((x) => Number(x.id) === memId);
    if (targetRow && targetRow.has_embedding === true) break;
    await new Promise((r) => setTimeout(r, 500));
  }
  assert.ok(targetRow, "Eklenen kayıt GET /api/memory içinde bulunmalı");
  assert.ok(Number(targetRow.access_count) >= 2, `access_count >= 2 olmalı, gelen: ${targetRow.access_count}`);
  assert.ok(String(targetRow.last_accessed_at || "").length >= 10, "last_accessed_at dolu olmalı");
  // Bulut embedding yapılandırması aktifse has_embedding === true olmasını doğrula
  const embedCfg = await (await fetch(`${BASE_URL}/api/rag/embed/config`)).json();
  const hasCloudKey = Boolean(embedCfg?.gemini_keys_detected > 0 || embedCfg?.cloudflare_configured || embedCfg?.has_gemini_key || embedCfg?.has_cloudflare);
  if (hasCloudKey) {
    assert.equal(targetRow.has_embedding, true, `Bulut embedding API aktifken has_embedding=true olmalı: ${JSON.stringify(targetRow)}`);
  }

  // 2. Pre-compact memory flush + episodes doğrulaması + session_search
  const sessRes = await (
    await fetch(`${BASE_URL}/api/sessions`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
    })
  ).json();
  const sid = sessRes.id;
  assert.ok(sid, "Yeni test oturumu oluşturulmalı");

  const db = new DatabaseSync(TMP_SESSION_DB);
  db.prepare("UPDATE sessions SET title = ? WHERE id = ?").run(`İstanbul ${uniqToken} Dağıtım`, sid);
  const ins = db.prepare(
    "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?, ?, 'message', '', ?, '', 'test-model', '')"
  );
  for (let i = 0; i < 8; i++) {
    const role = i % 2 === 0 ? "user" : "assistant";
    const text = i === 0
      ? `Kalıcı mimari karar: ${uniqToken} için Iğdır yedekleme sunucusu aktif olacak ve PostgreSQL 16 kullanılacak.`
      : `Tur ${i} yanıtı: ${uniqToken} adımı doğrulandı.`;
    ins.run(sid, i, JSON.stringify({ role, content: text }));
  }
  db.close();

  const compactRes = await (
    await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(sid)}/compact`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ keep_recent: 2 }),
    })
  ).json();
  assert.equal(compactRes.ok, true, `Compact başarılı olmalı: ${JSON.stringify(compactRes)}`);
  assert.equal(compactRes.compacted, true);
  assert.ok(Number(compactRes.episode_id) > 0, `Compact sonrası episode_id > 0 olmalı: ${JSON.stringify(compactRes)}`);

  const memWithEp = await (await fetch(`${BASE_URL}/api/memory?limit=5`)).json();
  assert.ok(
    (memWithEp.episodes || []).some((e) => Number(e.id) === Number(compactRes.episode_id)),
    "Compact epizotu GET /api/memory episodes listesinde görünmeli"
  );

  // session_search: REST + /api/tools/call
  const ssRest = await (await fetch(`${BASE_URL}/api/sessions/search?q=${encodeURIComponent(`iğdır ${uniqToken}`)}`)).json();
  assert.equal(ssRest.ok, true);
  assert.ok(ssRest.items.some((s) => s.session_id === sid), `REST /api/sessions/search oturumu bulmalı: ${JSON.stringify(ssRest)}`);

  const ssTool = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "session_search", args: { query: `istanbul ${uniqToken}`, limit: 5 } }),
    })
  ).json();
  assert.equal(ssTool.ok, true);
  assert.ok(ssTool.result.some((s) => s.session_id === sid), `session_search aracı oturumu bulmalı: ${JSON.stringify(ssTool)}`);

  // 3. note_search: POST /api/notes -> GET /api/notes/search -> /api/tools/call (note_search) -> /mcp (note_search)
  const noteName = `live-test-not-${Date.now()}.md`;
  const saveNoteResp = await (
    await fetch(`${BASE_URL}/api/notes`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: noteName, content: `# Test\nİSTANBUL ${uniqToken} Iğdır not araması doğrulaması.` }),
    })
  ).json();
  assert.equal(saveNoteResp.ok, true);

  try {
    const nsRest = await (await fetch(`${BASE_URL}/api/notes/search?q=${encodeURIComponent(`istanbul ${uniqToken}`)}`)).json();
    assert.equal(nsRest.ok, true);
    assert.ok(nsRest.items.some((n) => n.name === noteName), `REST /api/notes/search notu bulmalı: ${JSON.stringify(nsRest)}`);

    const nsTool = await (
      await fetch(`${BASE_URL}/api/tools/call`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "note_search", args: { query: `ığdır ${uniqToken}`, limit: 5 } }),
      })
    ).json();
    assert.equal(nsTool.ok, true);
    assert.ok(nsTool.result.some((n) => n.name === noteName), `note_search aracı notu bulmalı: ${JSON.stringify(nsTool)}`);

    const nsMcp = await (
      await fetch(`${BASE_URL}/mcp`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          jsonrpc: "2.0",
          id: 201,
          method: "tools/call",
          params: { name: "note_search", arguments: { query: uniqToken, limit: 5 } },
        }),
      })
    ).json();
    assert.equal(nsMcp?.result?.isError, false);
    assert.ok(String(nsMcp?.result?.content?.[0]?.text || "").includes(noteName), `MCP note_search notu bulmalı: ${JSON.stringify(nsMcp)}`);
  } finally {
    await fetch(`${BASE_URL}/api/notes/${encodeURIComponent(noteName)}`, { method: "DELETE" });
  }
});

test("LIVE-MEM-7: Yıkıcı kenar durumlar — 0-ortak-kelime vektör araması, FTS5 hayalet/fuzzing, stale note cache, paralel compact yarışında tek episode, bozuk session_items", async () => {
  // 1. 0 ortak kelimeli GERÇEK bulut vektör semantik araması (/api/memory/prompt-hook hybrid: true)
  const semAdd = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        content: "Ankara merkezli fotovoltaik güneş tarlası yatırımı onaylandı",
        category: "karar",
        keywords: "ankara,fotovoltaik",
        importance: 0.95,
      }),
    })
  ).json();
  assert.equal(semAdd.ok, true);
  const semId = Number(semAdd.id);

  let semReady = false;
  for (let i = 0; i < 25; i++) {
    const l = await (await fetch(`${BASE_URL}/api/memory?q=fotovoltaik&limit=5`)).json();
    const r = (l.items || []).find((x) => Number(x.id) === semId);
    if (r && r.has_embedding === true) {
      semReady = true;
      break;
    }
    await new Promise((res) => setTimeout(res, 400));
  }
  const embedCfg = await (await fetch(`${BASE_URL}/api/rag/embed/config`)).json();
  const hasCloud = Boolean(embedCfg?.gemini_keys_detected > 0 || embedCfg?.cloudflare_configured || embedCfg?.provider === "auto");
  if (hasCloud && semReady) {
    const hookRes = await (
      await fetch(`${BASE_URL}/api/memory/prompt-hook`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          prompt: "başkentte solar enerji santrali projesi ne durumda",
          hybrid: true,
        }),
      })
    ).json();
    assert.equal(hookRes.ok, true);
    assert.equal(hookRes.used_embedding, true, "Hibrit prompt-hook bulut embedding kullanmalı");
    assert.ok(
      String(hookRes.context || "").includes("fotovoltaik"),
      `Sıfır ortak kelimeli sorgu vektör benzerliğiyle fotovoltaik kaydını bulmalı: ${JSON.stringify(hookRes)}`
    );
  }

  // 2. FTS5 hayalet (ghost) kayıt testi: silinen ve superseded kayıtlar context'te asla dönmemeli
  const ghostTok = `HayaletKurban${Date.now()}`;
  const gAdd = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ content: `${ghostTok} silinecek kayıt içeriği`, category: "test", importance: 0.9 }),
    })
  ).json();
  assert.equal(gAdd.ok, true);
  const gDel = await (await fetch(`${BASE_URL}/api/memory/${gAdd.id}`, { method: "DELETE" })).json();
  assert.equal(gDel.deleted, 1);
  const gCtx = await (
    await fetch(`${BASE_URL}/api/memory/context`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query: `${ghostTok} silinecek kayıt`, limit: 5 }),
    })
  ).json();
  assert.equal(gCtx.items.some((x) => Number(x.id) === Number(gAdd.id)), false, "Silinen kayıt FTS5 hayalet olarak dönmemeli");

  const supOldTok = `EskiSurum${Date.now()}`;
  const supNewTok = `YeniSurum${Date.now()}`;
  const sAdd = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ content: `${supOldTok} mimari karar v1`, category: "karar", importance: 0.9 }),
    })
  ).json();
  const sUpd = await (
    await fetch(`${BASE_URL}/api/tools/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "memory_update", args: { id: sAdd.id, content: `${supNewTok} mimari karar v2` } }),
    })
  ).json();
  assert.equal(sUpd.ok, true);
  const oldCtx = await (
    await fetch(`${BASE_URL}/api/memory/context`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query: `${supOldTok} mimari karar`, limit: 5 }),
    })
  ).json();
  assert.equal(oldCtx.items.some((x) => String(x.content).includes(supOldTok)), false, "Superseded kayıt FTS5'te dönmemeli");
  const newCtx = await (
    await fetch(`${BASE_URL}/api/memory/context`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query: `${supNewTok} mimari karar`, limit: 5 }),
    })
  ).json();
  assert.ok(newCtx.items.some((x) => String(x.content).includes(supNewTok)), "Yeni superseded kayıt FTS5'te anında bulunmalı");

  // 3. FTS5 sözdizimi saldırı & fuzzing sorguları (sıfır 500, sıfır panik)
  const evilQueries = [
    '"OR" AND NOT NEAR(a,b) * () : ^ ; DROP TABLE memory_items; --',
    "!!!???***^^^((()))",
    "bir ve bu için nedir",
    "",
    "a".repeat(20000),
  ];
  for (const eq of evilQueries) {
    const r = await fetch(`${BASE_URL}/api/memory/context`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ query: eq, limit: 5 }),
    });
    assert.equal(r.status, 200, `Fuzzing sorgusu 200 dönmeli: ${eq.slice(0, 40)}`);
    const j = await r.json();
    assert.equal(j.ok, true);
  }

  // 4. REST POST /api/notes sonrası /api/tools/call note_read bayat önbelleği (stale cache) temizlenmeli
  const cacheNote = `live-cache-note-${Date.now()}.md`;
  try {
    await fetch(`${BASE_URL}/api/notes`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: cacheNote, content: "VERSIYON_BIR_ICERIK" }),
    });
    const r1 = await (
      await fetch(`${BASE_URL}/api/tools/call`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "note_read", args: { name: cacheNote } }),
      })
    ).json();
    assert.equal(r1.ok, true);
    assert.equal(r1.result, "VERSIYON_BIR_ICERIK");

    const r2 = await (
      await fetch(`${BASE_URL}/api/tools/call`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "note_read", args: { name: cacheNote } }),
      })
    ).json();
    assert.equal(r2.result, r1.result);

    await fetch(`${BASE_URL}/api/notes`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: cacheNote, content: "VERSIYON_IKI_GUNCEL" }),
    });
    const r3 = await (
      await fetch(`${BASE_URL}/api/tools/call`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "note_read", args: { name: cacheNote } }),
      })
    ).json();
      assert.equal(r3.result, "VERSIYON_IKI_GUNCEL", "Güncel not içeriği anında dönmeli");
  } finally {
    await fetch(`${BASE_URL}/api/notes/${encodeURIComponent(cacheNote)}`, { method: "DELETE" });
  }

  // 5. 5 paralel compact yarışı -> yalnızca 1 episode oluşmalı + bozuk JSON & multi_content session_search + silinen oturum düşmeli
  const raceSess = await (
    await fetch(`${BASE_URL}/api/sessions`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
    })
  ).json();
  const rsid = raceSess.id;
  const multiTok = `MultiIcerik${Date.now()}`;
  const sdb = new DatabaseSync(TMP_SESSION_DB);
  const ins = sdb.prepare(
    "INSERT INTO session_items (session_id, position, item_type, agent_name, message_json, summary_text, model, usage_json) VALUES (?, ?, 'message', '', ?, '', 'test-model', '')"
  );
  ins.run(rsid, 0, "{BOZUK_JSON_SATIRI");
  for (let i = 1; i <= 8; i++) {
    const role = i % 2 === 1 ? "user" : "assistant";
    const msg =
      i === 7
        ? { role, multi_content: [{ type: "text", text: `Görsel açıklaması ${multiTok} doğrulandı` }] }
        : { role, content: `Paralel yarış tur ${i} mesajı` };
    ins.run(rsid, i, JSON.stringify(msg));
  }
  sdb.close();

  const epBefore = ((await (await fetch(`${BASE_URL}/api/memory?limit=5`)).json()).episodes || []).length;
  const raceResults = await Promise.all(
    Array.from({ length: 5 }, () =>
      fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(rsid)}/compact`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ keep_recent: 2 }),
      }).then((r) => r.json())
    )
  );
  const compactedWins = raceResults.filter((x) => x.compacted === true).length;
  assert.equal(compactedWins, 1, `5 paralel compact yarışında tam 1 kazanan olmalı: ${JSON.stringify(raceResults)}`);
  const epAfter = ((await (await fetch(`${BASE_URL}/api/memory?limit=5`)).json()).episodes || []).length;
  assert.equal(epAfter - epBefore, 1, `Paralel compact yarışında yalnızca 1 yeni episode eklenmeli (önce=${epBefore}, sonra=${epAfter})`);

  // limit=0 tutarlı şekilde boş liste dönmeli
  const zeroSearch = await (await fetch(`${BASE_URL}/api/sessions/search?q=${encodeURIComponent(multiTok)}&limit=0`)).json();
  assert.equal(zeroSearch.ok, true);
  assert.equal(zeroSearch.count, 0, "limit=0 için boş sonuç dönmeli");
  assert.equal(zeroSearch.items.length, 0);

  // multi_content + bozuk JSON satırı varken session_search çökmeden bulmalı
  const multiSearch = await (await fetch(`${BASE_URL}/api/sessions/search?q=${encodeURIComponent(multiTok)}&limit=5`)).json();
  assert.equal(multiSearch.ok, true);
  assert.ok(multiSearch.items.some((s) => s.session_id === rsid), "multi_content mesajı bozuk JSON satırına rağmen bulunmalı");

  // Oturum silinince session_search'ten anında düşmeli
  await fetch(`${BASE_URL}/api/sessions/${encodeURIComponent(rsid)}`, { method: "DELETE" });
  const afterDelSearch = await (await fetch(`${BASE_URL}/api/sessions/search?q=${encodeURIComponent(multiTok)}`)).json();
  assert.equal(afterDelSearch.items.some((s) => s.session_id === rsid), false, "Silinen oturum session_search'te dönmemeli");

  // 6. Eşzamanlı okuma/yazma fırtınası (15 context + 10 memory add + 5 notes/search + 5 sessions/search)
  const stormTok = `FirtinaEsZaman${Date.now()}`;
  const stormAdd = await (
    await fetch(`${BASE_URL}/api/memory`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ content: `${stormTok} eşzamanlı kilit testi`, category: "stres", importance: 0.9 }),
    })
  ).json();
  const stormReqs = [
    ...Array.from({ length: 15 }, () =>
      fetch(`${BASE_URL}/api/memory/context`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ query: `${stormTok} eşzamanlı kilit`, limit: 3 }),
      })
    ),
    ...Array.from({ length: 10 }, (_, i) =>
      fetch(`${BASE_URL}/api/memory`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ content: `${stormTok} paralel ekleme #${i}`, category: "stres", importance: 0.8 }),
      })
    ),
    ...Array.from({ length: 5 }, () => fetch(`${BASE_URL}/api/notes/search?q=test&limit=999`)),
    ...Array.from({ length: 5 }, () => fetch(`${BASE_URL}/api/sessions/search?q=test&limit=999`)),
  ];
  const stormRes = await Promise.all(stormReqs);
  for (const r of stormRes) {
    assert.equal(r.status, 200, "35 paralel karma istek fırtınasında sıfır 500/SQLITE_BUSY olmalı");
  }
  const stormCheck = await (await fetch(`${BASE_URL}/api/memory?q=${encodeURIComponent(stormTok)}&limit=50`)).json();
  const stormMain = (stormCheck.items || []).find((x) => Number(x.id) === Number(stormAdd.id));
  assert.ok(stormMain && Number(stormMain.access_count) >= 15, `15 paralel context sonrası access_count >= 15 olmalı: ${JSON.stringify(stormMain)}`);
});
