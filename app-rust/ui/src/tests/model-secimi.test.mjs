import test from "node:test";
import assert from "node:assert/strict";
import { activeTitle, pickModels } from "../utils/engine/pickModels.js";

const m = (id, more = {}) => ({ id, name: `Strata — ${id}`, kind: "strata", provider: "strata", quant: "Q4", size_gb: 21.4, is_complete: true, ...more });
const ids = (list) => list.map((x) => x.model.id);

test("kullanılan model en üstte, eksik dosyalı en altta, gömme modeli listede yok", () => {
  const list = pickModels([m("b"), m("a", { is_complete: false }), m("c", { missing_on_disk: true }), m("z"), m("e", { kind: "embedding" })], "z");
  assert.deepEqual(ids(list), ["z", "b", "a", "c"]);
  assert.equal(list[0].active, true);
  assert.equal(list[2].problem, "Dosyaları eksik");
  assert.equal(list[0].note, "Q4, 21,4 GB");
});

test("500 modelde sözcükler sırası ve büyük harfiyle uğraşmadan bulunur", () => {
  const many = Array.from({ length: 500 }, (_, i) => m(`Model-${i}`, { quant: i % 2 ? "Q8_K" : "IQ3" }));
  assert.equal(pickModels(many, "", "q8 model-31").length, 6, "31, 311, 313, 315, 317, 319");
  assert.equal(pickModels([m("IŞIK")], "", "ışık").length, 1);
  assert.deepEqual(ids(pickModels([m("m-10"), m("m-9")])), ["m-9", "m-10"]);
});

test("düğmede kimlik yerine modelin adı yazar", () => {
  const list = [m("strata-x", { active_strata: true, strata_config: { model_name: "x", shape_title: "Qwen4 35B" } })];
  assert.equal(activeTitle(list, "x"), "Qwen4 35B");
  assert.equal(activeTitle(list, "gpt-5-mini"), "gpt-5-mini", "bulut modeli yerel modelin adını almaz");
});
