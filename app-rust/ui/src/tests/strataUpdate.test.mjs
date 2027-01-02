import test from "node:test";
import assert from "node:assert/strict";
import { formatBytes, formatEta, offerKey, overallPercent } from "../utils/engine/strataUpdate.js";

const items = [
  { component: "strata-q4-lite", offered: "0.1.100", download_bytes: 300 },
  { component: "control", offered: "0.1.100", download_bytes: 100 },
];

test("Sonra denen güncelleme yalnızca yeni sürüm çıkınca yeniden sorulur", () => {
  const key = offerKey({ items });
  assert.equal(key, "control@0.1.100 strata-q4-lite@0.1.100");
  assert.equal(offerKey({ items: [...items].reverse() }), key);
  assert.notEqual(offerKey({ items: items.map((i) => ({ ...i, offered: "0.1.101" })) }), key);
  assert.equal(offerKey(null), "");
});

test("ilerleme tüm paketleri tek toplamda sayar", () => {
  assert.equal(overallPercent({ overall_done_bytes: 200 }, items), 50);
  assert.equal(overallPercent({ overall_done_bytes: 900 }, items), 100);
  assert.equal(overallPercent({}, []), null);
});

test("boyut ve süre okunur yazılır", () => {
  assert.equal(formatBytes(708275236), "675 MB");
  assert.equal(formatBytes(1.5 * 1024 ** 3), "1,5 GB");
  assert.deepEqual([0, 42, 61].map(formatEta), ["", "42 sn kaldı", "2 dk kaldı"]);
});
