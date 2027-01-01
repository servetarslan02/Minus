import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { FIELDS, SAMPLING_PRESETS, applyEdits, presetOf, sameValue, savedForm } from "./modelSettings.js";
import { OTHER_ITEMS, PAGE, PAGES, findSettings, pageOf } from "../components/settings/sections.js";
import { cronOf, cronText } from "./cron.js";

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
  for (const x of [...OTHER_ITEMS, ...FIELDS]) assert.ok(PAGE[x.page], x.page);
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

test("eski sekme adları yeni sayfasını bulur", () => {
  for (const old of ["models", "v4hub", "agent", "memory", "skills", "notes", "tools", "system", "logs"]) assert.ok(PAGE[pageOf(old)], old);
  assert.equal(pageOf("v4hub"), "apps");
  assert.equal(pageOf("agent"), "rules");
  assert.equal(pageOf("yok"), "models");
  assert.equal(new Set(PAGES.map((p) => p.id)).size, PAGES.length);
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
