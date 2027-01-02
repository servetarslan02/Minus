import test from "node:test";
import assert from "node:assert/strict";
import { groupSessions, shortAge, sortSessions } from "../utils/app/sessionGroups.js";

const now = new Date(2027, 0, 10, 12).getTime();
const at = (id, hours, rest = {}) => ({ id, updated_at_ms: now - hours * 36e5, ...rest });

test("görüşmeler gününe göre öbeklenir, boş öbek görünmez", () => {
  const list = sortSessions([at("eski", 24 * 30), at("bugun", 1), at("hafta", 24 * 3), at("yildiz", 24 * 90, { starred: true }), at("yeni", 0)]);
  assert.deepEqual(groupSessions(list, now).map(([n, s]) => [n, s.map((x) => x.id)]), [["Yıldızlı", ["yildiz"]], ["Bugün", ["yeni", "bugun"]], ["Son 7 gün", ["hafta"]], ["Daha eski", ["eski"]]]);
  assert.deepEqual(groupSessions([at("a", 1)], now).map(([n]) => n), ["Bugün"]);
  assert.deepEqual(groupSessions([], now), []);
});

test("tarihi olmayan görüşme kaybolmaz", () => {
  assert.deepEqual(groupSessions([{ id: "x" }], now), [["Daha eski", [{ id: "x" }]]]);
  assert.equal(shortAge({ id: "x" }, now), "");
  assert.deepEqual([0, 0.5, 5, 50, 24 * 61].map((h) => shortAge(at("a", h), now)), ["şimdi", "30dk", "5sa", "2g", "2ay"]);
});
