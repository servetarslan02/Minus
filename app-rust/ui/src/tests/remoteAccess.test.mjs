import assert from "node:assert/strict";
import test from "node:test";
import { connectLink, keyLabel, reachableAddress, takeKeyFromLink } from "../utils/features/remoteAccess.js";

test("karekod bağlantısı anahtarı kaydeder ve adresten siler", () => {
  const link = new URL(connectLink("https://a.trycloudflare.com", "mns_abc123"));
  assert.equal(link.search, "", "anahtar sunucuya giden bölümde olmamalı");
  const saved = {};
  let shown = "";
  const taken = takeKeyFromLink(link, { replaceState: (_a, _b, url) => (shown = url) }, { setItem: (k, v) => (saved[k] = v) });
  assert.equal(taken, true);
  assert.deepEqual(saved, { minus_api_key: "mns_abc123" });
  assert.equal(shown, "/");
  assert.equal(takeKeyFromLink({ hash: "#baska" }, null, null), false);
});

test("adres yalnızca gerçekten ulaşılabiliyorsa gösterilir", () => {
  const lan = { enabled: true, active_bind_lan: true, lan_address: "http://192.168.1.5:8765" };
  assert.equal(reachableAddress(lan, null), lan.lan_address);
  assert.equal(reachableAddress(lan, "https://t"), "https://t");
  assert.equal(reachableAddress({ ...lan, active_bind_lan: false }, null), "");
  assert.equal(reachableAddress({ ...lan, enabled: false }, "https://t"), "");
  assert.match(keyLabel({ name: "", created_ms: 0 }), /Adsız/);
});
