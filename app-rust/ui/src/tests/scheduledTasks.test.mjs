import test from "node:test";
import assert from "node:assert/strict";
import { kindLabel, lastError, nextRun, runLength, runText } from "../utils/features/scheduledTasks.js";

test("sıradaki zaman duraklatılmış, çalışan ve günü olmayan görevde yanlış tarih göstermez", () => {
  assert.equal(nextRun({ enabled: false, next_run_ms: 0 }), "Duraklatıldı");
  assert.equal(nextRun({ enabled: true, running: true, next_run_ms: 5 }), "Şimdi çalışıyor");
  assert.match(nextRun({ enabled: true, next_run_ms: 0 }), /birazdan/);
  assert.equal(nextRun({ enabled: true, next_run_ms: 9223372036854775807 }), "Bir daha çalışmayacak");
  assert.match(nextRun({ enabled: true, next_run_ms: 1798790400000 }), /^Sıradaki: .*2027/);
});

test("süre okunur yazılır", () => {
  const ran = (ms) => runLength({ started_at_ms: 1000, finished_at_ms: 1000 + ms });
  assert.deepEqual([400, 42_000, 61_000, 3_720_000, -5000].map(ran), ["0 sn", "42 sn", "1 dk 1 sn", "1 sa 2 dk", "0 sn"]);
});

test("denetim ve eşitleme sonucu cümleye döner, komutun yanıtı değişmez", () => {
  const health = (check) => JSON.stringify({ ok: check === "ok", dbs: { "a.db": { check: "ok" }, "b.db": { check } } });
  assert.equal(runText("health", { output: health("ok") }), "2 veritabanının hepsi sağlam.");
  assert.equal(runText("health", { output: health("malformed") }), "Sorunlu veritabanı: b.db (malformed)");
  assert.equal(runText("rag_sync", { output: '{"files_scanned":3,"chunks_added":7,"pruned_missing":1}' }), "3 dosya tarandı, 7 yeni parça eklendi, 1 silinmiş belge çıkarıldı.");
  assert.equal(runText("prompt", { output: '{"files_scanned":3}' }), '{"files_scanned":3}');
  assert.equal(runText("health", { output: "yarıda kesilmiş {" }), "yarıda kesilmiş {");
  assert.equal(runText("prompt", { output: " " }), "Çıktı yok.");
  assert.equal(kindLabel("rag_sync"), "Belge eşitleme");
});

test("son hatanın nedeni görünür, ham JSON görünmez", () => {
  const shown = (last_status, running = false) => lastError({ last_status, running });
  assert.deepEqual(["ok", "idle", undefined].map((s) => shown(s)), ["", "", ""]);
  assert.equal(shown("hata: kota doldu"), "Son çalışma hatayla bitti: kota doldu");
  assert.equal(shown('hata: {"ok":false'), "Son çalışma hatayla bitti.");
  assert.equal(shown("hata: x", true), "");
});
