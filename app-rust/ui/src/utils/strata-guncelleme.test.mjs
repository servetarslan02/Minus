import test from "node:test";
import assert from "node:assert/strict";
import { itemState, updateView } from "./strataUpdate.js";

const info = { has_update: true, items: [{ component: "a", title: "Qwen4", installed: "1.0", offered: "1.1", download_bytes: 300 }, { component: "b", title: "Genel motor", installed: "", offered: "2.0", download_bytes: 100 }] };
const run = (extra) => ({ active: true, phase: "download", component: "a", done_bytes: 150, total_bytes: 300, overall_done_bytes: 150, completed_components: [], message: "İndiriliyor…", can_cancel: true, ...extra });
const id = (job, more = {}, where) => updateView({ info, job, ...more }, where).id;

test("güncellemenin her hâli ayrı anlatılır", () => {
  assert.equal(id(null), "offer");
  assert.equal(id(null, { info: { has_update: false, items: [] } }), "none");
  assert.equal(id(null, { waiting: true }), "waiting");
  assert.equal(id(run()), "running");
  assert.equal(id({ active: false, ok: true, model_restarted: true }), "done");
  assert.equal(id({ active: false, ok: false, cancelled: true }), "stopped");
  assert.equal(id({ active: false, ok: false, message: "İndirilemedi" }), "failed");
  assert.equal(id({ active: false, ok: false, refused: true, message: "Model yazıyor" }), "refused");
});

test("çalışan modele ne olacağı her adımda yazar", () => {
  const model = (job, where) => updateView({ info, job }, where).model?.text || "";
  assert.match(model(null, { modelUp: true }), /kapanır, bitince kendiliğinden açılır/);
  assert.match(model(null), /çalışan model yok/);
  assert.match(model(run()), /sıraya girer/);
  assert.match(model(run(), { cloud: true }), /etkilenmez/);
  assert.match(model(run({ phase: "restarting" })), /yeniden açılıyor/);
  const down = { active: false, ok: true, model_restarted: false };
  assert.equal(updateView({ info, job: down }).modelDown, true);
  assert.equal(updateView({ info, job: down }, { modelUp: true }).modelDown, false, "sonradan açılan model kapalı görünmez");
});

test("yüzde yalnız indirirken yazar, kurulum %100'de donmuş görünmez", () => {
  assert.equal(updateView({ info, job: run() }).percent, 37);
  assert.equal(updateView({ info, job: run({ phase: "verify", overall_done_bytes: 400 }) }).percent, null);
  assert.equal(updateView({ info, job: run() }).canStop, true);
  assert.equal(updateView({ info, job: run({ phase: "switch", can_cancel: false }) }).canStop, false);
});

test("paket satırları sırasını, indirmesini ve kurulduğunu söyler", () => {
  const [a, b] = info.items;
  assert.equal(itemState(a, null).text, "");
  assert.equal(itemState(a, run()).id, "now");
  assert.equal(itemState(b, run()).text, "Sırada");
  assert.equal(itemState(a, run({ phase: "test" })).text, "Kuruluyor");
  assert.equal(itemState(a, run({ component: "b", completed_components: ["a"] })).text, "Kuruldu");
});
