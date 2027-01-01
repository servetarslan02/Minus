import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { ADVANCED, FIELD, FIELDS as ALL_FIELDS, SAMPLING_PRESETS, applyEdits, fieldsFor, fieldsOf, percentOf, presetOf, sameValue, savedForm } from "./modelSettings.js";
import { MODULE, MODULES, OTHER_ITEMS, SECTION, SECTIONS, findSettings, placeOf, setOffered } from "../components/settings/sections.js";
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
  for (const m of MODULES.filter((x) => x.offered)) setOffered(m.id, true);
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
  const model = ["answers", "engine", "sampling", "server", "advanced"];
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
  assert.equal(cronOf({ every: "once", at: "2027-01-05T09:30" }), "@2027-01-05T09:30");
  assert.match(cronText("@2027-01-05T09:30"), /^Bir kez, .*2027.*09:30$/);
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

const model = (id, sc) => ({ id, provider: "strata", has_strata_config: true, strata_config: { config_path: `C:/${id}.json`, ...sc } });
const keysOf = (m) => fieldsOf(m).map((f) => f.key);

test("gelişmiş seçenekler yalnız sunucu destekliyorsa görünür, aranır ve kaydedilir", () => {
  const advanced = { answer_room: true, loop_recovery: "off", repeat_stop_tokens: "256", level_at_end: false, deterministic: false, chat_cache_mib: "auto", chat_cache_slots: "4", extra_args: "" };
  const [old, fresh] = [model("qwen4-a", {}), model("qwen4-a", { advanced })];
  assert.deepEqual(ADVANCED.map((f) => f.key.slice(7)).sort(), Object.keys(advanced).sort());
  assert.ok(!ADVANCED.some((f) => keysOf(old).includes(f.key) || f.key in savedForm(old)));
  for (const f of ADVANCED) assert.ok(keysOf(fresh).includes(f.key) && savedForm(fresh)[f.key] === advanced[f.key.slice(7)], f.key);
  assert.ok(!findSettings("gelişmiş").some((x) => x.module === "advanced"));
  assert.ok(findSettings("gelişmiş", 24, new Set(keysOf(fresh))).some((x) => x.module === "advanced"));
  assert.ok(findSettings("deterministic", 24, new Set(keysOf(fresh))).length === 1);
});

test("Qwen4'te üç tahmin ayarı tektir, başka ailede üçü de durur", () => {
  const trio = ["strata_mtp_mode", "strata_drafting", "strata_spec"];
  assert.deepEqual(trio.filter((k) => keysOf(model("qwen4-35b", {})).includes(k)), ["strata_mtp_mode"]);
  assert.equal(keysOf(model("benim-modelim", { arch: "qwen4exp_q4_lite" })).includes("strata_spec"), false);
  assert.equal(keysOf(model("qwen4-baska-motor", { arch: "qwen4moe" })).includes("strata_spec"), true);
  for (const id of ["glimmer-2-9b", "gemma-4-27b"]) assert.deepEqual(trio.filter((k) => keysOf(model(id, {})).includes(k)), trio, id);
  const { read, write } = FIELD.strata_mtp_mode.join({ qwen4: true });
  for (const from of [{ strata_mtp_mode: "auto", strata_spec: "3", strata_drafting: "off" }, { strata_mtp_mode: "off", strata_spec: "0", strata_drafting: "dflash2" }]) {
    for (const o of FIELD.strata_mtp_mode.options({ qwen4: true })) {
      const next = { ...from, ...write(o.value, from) };
      assert.equal(read(next), o.value, `${from.strata_mtp_mode} > ${o.value}`);
      assert.notEqual(next.strata_drafting, "dflash2");
    }
  }
  assert.equal(read({ ...write("3", {}) }), "3");
  assert.equal(FIELD.strata_mtp_mode.join({ qwen4: false }), null);
});

test("seçili modelde olmayan ayar aramada çıkmaz", () => {
  const llama = { id: "gemma", kind: "gguf" };
  const shown = new Set(keysOf(llama));
  assert.ok(findSettings("katman", 24, shown).some((x) => x.id === "n-gpu-layers"));
  assert.ok(!findSettings("mtp", 24, shown).some((x) => x.id === "strata_mtp_mode"));
  assert.ok(findSettings("yedek", 24, shown).length > 0);
});

test("özetleme eşiği oran da yüzde de olsa aynı okunur", () => {
  assert.deepEqual([0.8, "0.92", 95, "70", "", 0.1, 200].map(percentOf), [80, 92, 95, 70, 95, 50, 98]);
  assert.equal(savedForm({ id: "m", yaml_config: { compaction_threshold: "0.9" } }).compaction_threshold, "90");
});

test("yalnız bazı sunucularda bulunan ayar, sunucu bildirmeden aramada çıkmaz", () => {
  const ids = () => [...findSettings("yedek kaynak"), ...findSettings("büyük işleri"), ...findSettings("web araması"), ...findSettings("kendini denetleme")].map((x) => x.module);
  const mine = MODULES.filter((m) => m.offered).map((m) => m.id);
  assert.deepEqual(mine.sort(), ["self-review", "web-search"]);
  for (const id of mine) setOffered(id, false);
  assert.ok(!ids().some((id) => mine.includes(id)));
  for (const id of mine) setOffered(id, true);
  for (const id of mine) assert.ok(ids().includes(id), id);
});
