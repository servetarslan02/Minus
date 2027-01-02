import test from "node:test";
import assert from "node:assert/strict";
import { createReader, pieces } from "../utils/chat/speechText.js";

test("cümle cümle gelen kod bloğu okunmaz", () => {
  const read = createReader();
  const got = ["Şöyle yap:", "```python", "print(1)", "```", "Bitti."].map(read).filter(Boolean);
  assert.deepEqual(got, ["Şöyle yap:", "Bitti."]);
  assert.equal(createReader()("Önce ```x = 1``` sonra."), "Önce sonra.");
});

test("bağlantının adresi harf harf okunmaz", () => {
  assert.equal(createReader()("[Rehber](https://a.b/c) ve https://a.b/d burada"), "Rehber ve bağlantı burada");
});

test("uzun metin kesilmeden cümle sınırından bölünür", () => {
  const text = "Bu bir cümle. ".repeat(200).trim();
  const parts = pieces(text, 100);
  assert.ok(parts.every((p) => p.length <= 100 && p.endsWith(".")), parts[0]);
  assert.equal(parts.join(" "), text);
});
