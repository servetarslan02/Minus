import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { plainBulletCss, plainSymbols } from "../utils/chat/wordSymbols.js";

test("Symbol ve Wingdings işaretleri kutu değil, gerçek karakter olur", () => {
  assert.equal(plainSymbols("\uf0b7", "Symbol"), "•");
  assert.equal(plainSymbols("\uf0a7", "Wingdings"), "▪");
  assert.equal(plainSymbols("\uf0a7", '"Symbol"'), "♣");
  assert.equal(plainSymbols("\uf0d8\uf0fc", "Wingdings"), "➢✔");
  assert.equal(plainSymbols("\uf061\uf0a3\uf070\uf0f0", "Symbol"), null, "karşılığı olmayan işaret bozulmaz");
  assert.equal(plainSymbols("\uf061\uf0a3\uf070", "Symbol"), "α≤π");
  assert.equal(plainSymbols("\uf06c", "Wingdings 2"), null);
  assert.equal(plainSymbols("\uf0b7", "Calibri"), null);
});

test("madde işareti stili çevrilir, sayılı liste ve bilinmeyen işaret olduğu gibi kalır", () => {
  const css = 'p.a:before {\n  content: "\uf0b7\\9";\n  font-family: Symbol;\n  color: red;\n}\np.b:before { content: ""counter(x, decimal)".\\9"; font-family: Arial; }\np.c:before { content: "\uf033"; font-family: Webdings; }';
  const out = plainBulletCss(css);
  assert.ok(out.includes('content: "•\\9"') && out.includes("color: red") && !out.includes("Symbol"));
  assert.ok(out.includes("counter(x, decimal)") && out.includes("font-family: Arial"));
  assert.ok(out.includes("\uf033") && out.includes("Webdings"));
});

test("Word görünümü çeviriyi çizimden sonra uygular", () => {
  const s = readFileSync(new URL("../components/media/OfficeView.jsx", import.meta.url), "utf8");
  assert.ok(s.indexOf("await renderAsync") < s.indexOf("plainBulletCss(el.textContent)"));
});
