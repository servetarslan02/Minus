import test from "node:test";
import assert from "node:assert/strict";
import { engineState } from "../utils/engine/engineState.js";

const strata = { id: "strata-qwen-ud-q3", kind: "strata", strata_config: { model_name: "qwen-ud-q3" } };
const llama = { id: "Qwen-UD-Q3", in_ini: "Qwen-UD-Q3" };

test("Strata çalışırken aynı adlı llama.cpp kaydı çalışıyor görünmez", () => {
  const e = engineState({ services: { strata: { running: true, active_model_id: "qwen-ud-q3" } } }, {});
  assert.equal(e.isLive(strata), true);
  assert.equal(e.isLive(llama), false);
});

test("llama.cpp çalışırken aynı adlı Strata kaydı çalışıyor görünmez", () => {
  const e = engineState({ services: { llama: { running: true } }, active: { model: "Qwen-UD-Q3" } }, {});
  assert.equal(e.isLive(llama), true);
  assert.equal(e.isLive(strata), false);
});
