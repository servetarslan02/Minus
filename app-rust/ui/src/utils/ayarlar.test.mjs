import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { FIELDS as ALL_FIELDS, SAMPLING_PRESETS, applyEdits, fieldsFor, presetOf, sameValue, savedForm } from "./modelSettings.js";
import { MODULE, MODULES, OTHER_ITEMS, SECTION, SECTIONS, findSettings, placeOf } from "../components/settings/sections.js";
import { ENGINE, engineList, engineOf } from "./engines.js";
import { OLD_PAGES } from "./eski-ayar-sayfalari.js";
import { cronOf, cronText } from "./cron.js";

const FIELDS = fieldsFor("strata");
const dir = (rel) => {
  const base = new URL(rel, import.meta.url);
  return readdirSync(base).filter((f) => f.endsWith(".jsx")).map((f) => readFileSync(new URL(f, base), "utf8")).join("\n");
};
const sources = ["../components/settings/", "../components/studio/", "../components/v4/", "../components/"].map(dir).join("\n");

test("aramada çıkan her satır sayfada gerçekten var", () => {
  const missing = OTHER_ITEMS.filter((x) => !new RegExp(`(data-setting=|\\bid=)("|\\{[^}]*")${x.id}"`).test(sources)).map((x) => x.id);
  assert.deepEqual(missing, []);
  const ids = [...OTHER_ITEMS.map((x) => x.id), ...FIELDS.map((f) => f.key)];
  assert.equal(new Set(ids).size, ids.length);
  for (const f of FIELDS) assert.equal(MODULE[f.page]?.sheet, "model", f.key);
  for (const x of OTHER_ITEMS) assert.ok(!x.module || MODULE[x.module], x.module);
});

test("her ayar kendi adıyla aranınca ilk sıralarda gelir", () => {
  for (const x of [...FIELDS.map((f) => ({ id: f.key, label: f.label })), ...OTHER_ITEMS]) {
    assert.ok(findSettings(x.label).slice(0, 5).some((r) => r.id === x.id), x.label);
  }
});

test("arama Türkçe harfe ve teknik ada takılmaz", () => {
  const ids = (q) => findSettings(q).map((x) => x.id);
  assert.ok(ids("BAĞLAM").includes("ctx-size"));
  assert.ok(ids("baglam").length === 0 || ids("bağlam").length > 0);
  assert.ok(ids("strata_kv").includes("strata_kv"));
  assert.ok(ids("KARANLIK").includes("theme"));
  assert.ok(ids("karanlık").includes("theme"));
  assert.deepEqual(ids("   "), []);
});

test("eski sekme adları yeni yerini bulur", () => {
  const at = (tab) => Object.values(placeOf(tab)).filter(Boolean).join("/");
  const want = { models: "models", v4hub: "links/programs", agent: "assistant/rules", memory: "memory", skills: "assistant/skills", notes: "memory/notes", tools: "links/tools", system: "system", logs: "system/logs", yok: "models" };
  for (const [tab, place] of Object.entries(want)) assert.equal(at(tab), place, tab);
  for (const m of MODULES) assert.equal(at(m.id), `${m.section}/${m.id}`);
});

test("yedi başlık var, kart adları tek ve her kart ekranda", () => {
  assert.equal(SECTIONS.length, 7);
  assert.equal(new Set([...SECTIONS, ...MODULES].map((x) => x.id)).size, SECTIONS.length + MODULES.length);
  for (const m of MODULES) assert.ok(SECTION[m.section], m.id);
  const model = ["answers", "engine", "sampling", "server"];
  const missing = MODULES.filter((m) => !model.includes(m.id) && m.sheet !== "add" && !new RegExp(`<Module(Link)?\\s+id="${m.id}"`).test(sources)).map((m) => m.id);
  assert.deepEqual(missing, []);
});

test("önceki 22 sayfanın hiçbir satırı kaybolmadı", () => {
  assert.equal(OLD_PAGES.length, 22);
  const now = new Set(OTHER_ITEMS.map((x) => x.id));
  const lost = OLD_PAGES.flatMap(([, , ids]) => ids).filter((id) => !now.has(id));
  assert.deepEqual(lost, []);
});

test("kaydedilmemiş değişiklik: eski haline dönen ayar listeden düşer", () => {
  const saved = savedForm({ id: "m", strata_config: { sampling: { temperature: 0.7 } } });
  const one = applyEdits({}, { temp: "0.9" }, saved);
  assert.deepEqual(one, { temp: "0.9" });
  assert.deepEqual(applyEdits(one, { temp: saved.temp }, saved), {});
  assert.deepEqual(applyEdits(one, { temp: undefined }, saved), {});
  assert.ok(sameValue("1.0", "1"));
  assert.ok(!sameValue("", "0"));
});

test("her örnekleme ayarı değişince kaydedilmemiş sayılır", () => {
  const saved = savedForm({ id: "m" });
  for (const f of FIELDS.filter((x) => x.page === "sampling")) {
    assert.ok(Object.keys(applyEdits({}, { [f.key]: "0.123" }, saved)).includes(f.key), f.key);
  }
  for (const p of SAMPLING_PRESETS) assert.equal(presetOf({ ...saved, ...p.set }), p.id);
});

test("zamanlama: sıklık ve saat cron ifadesine döner, ifade okunur yazılır", () => {
  assert.equal(cronOf({ every: "workday", time: "09:05" }), "5 9 * * 1-5");
  assert.equal(cronText("5 9 * * 1-5"), "Hafta içi 09:05");
  assert.equal(cronText(cronOf({ every: "week", time: "18:30", day: "0" })), "Her Pazar 18:30");
  assert.equal(cronText("*/7 2 1 * *"), "*/7 2 1 * *");
});

test("motor değişince yalnız onun ayarları görünür, ötekinin yazılmış değeri durur", () => {
  const keys = (e) => fieldsFor(e).map((f) => f.key);
  assert.ok(keys("strata").includes("strata_kv") && !keys("strata").includes("n-gpu-layers"));
  assert.ok(keys("llama").includes("n-gpu-layers") && !keys("llama").some((k) => k.startsWith("strata_")));
  for (const shared of ["ctx-size", "max_tokens", "temp", "top-p", "top-k", "reasoning-effort"]) assert.ok(keys("strata").includes(shared) && keys("llama").includes(shared), shared);
  assert.equal(new Set([...keys("strata"), ...keys("llama")]).size, ALL_FIELDS.length);
  const saved = savedForm({ id: "m", ini_config: { "n-gpu-layers": "20" }, strata_config: { kv: "fp8" } });
  const draft = applyEdits({}, { strata_kv: "q4_0", "n-gpu-layers": "30" }, saved);
  assert.deepEqual(draft, { strata_kv: "q4_0", "n-gpu-layers": "30" });
  for (const f of ALL_FIELDS) assert.notEqual(saved[f.key], undefined, f.key);
});

test("hazır olmayan motor listede durur ama seçilmez, ayarı aramada çıkmaz", () => {
  const list = engineList({ checks: { runtime_llama_exe: true }, services: { strata: { running: true, port: 47831 } } }, { models: [{ provider: "strata" }, { kind: "gguf" }] });
  assert.deepEqual(list.map((e) => [e.id, e.ready, e.running, e.models]), [["strata", true, true, 1], ["llama", false, false, 1]]);
  // Motor değiştirme kapalı olsa da kurulu llama.cpp kendi modelini açabilir; kurulu değilse açamaz.
  assert.equal(list[1].usable, true);
  assert.equal(engineList({ checks: { runtime_llama_exe: false } }, {})[1].usable, false);
  assert.equal(engineList({ checks: { runtime_llama_exe: false }, services: { llama: { running: true } } }, {})[1].usable, true);
  assert.ok(ENGINE.llama.note);
  assert.equal(engineOf({ kind: "gguf" }), "llama");
  assert.ok(!findSettings("katman").some((x) => x.id === "n-gpu-layers"));
});
