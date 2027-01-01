// Aynı ada yeniden yazılan dosya: yeni kart yeni ölçüyü ve adresi alır.
import test from "node:test";
import assert from "node:assert/strict";
const React = (await import("react")).default;
const IN = React.__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
const { useFile } = await import("../components/media/files.js");

/** Yeni kart kurulmuş gibi kancayı baştan çalıştırır, etkiler bitince son durumu verir. */
async function kart(path) {
  let cells = [], at = 0, effects = [], out;
  const run = () => {
    at = 0; effects = [];
    IN.H = { useContext: () => "s1", useCallback: (f) => f, useRef: (v) => ({ current: v }), useState: (v) => { const i = at++; if (!(i in cells)) cells[i] = v; return [cells[i], (n) => { cells[i] = typeof n === "function" ? n(cells[i]) : n; }]; }, useEffect: (f) => effects.push(f) };
    out = useFile(path, "image"); IN.H = null;
  };
  run(); effects.forEach((f) => f()); await new Promise((r) => setTimeout(r, 20)); run();
  return out;
}
const servis = (info) => { globalThis.fetch = async () => ({ ok: true, json: async () => info }); };

test("s1: dosya aynı adla yenilenince yeni kart yeni ölçüyü ve adresi alır", async () => {
  servis({ size: 10, changed_ms: 1, width: 100, height: 100, path: "a.png" });
  await kart("a.png");
  servis({ size: 99, changed_ms: 2, width: 400, height: 100, path: "a.png" });
  const k = await kart("a.png");
  assert.equal(k.info.width, 400);
  assert.match(k.src, /v=2/);
});
test("s2: ilk bakışta boş olan dosya sonra dolunca 'Dosya boş' kalmaz", async () => {
  servis({ size: 0, changed_ms: 1, path: "b.xlsx" });
  await kart("b.xlsx");
  servis({ size: 5000, changed_ms: 2, path: "b.xlsx" });
  assert.equal((await kart("b.xlsx")).info.size, 5000);
});
