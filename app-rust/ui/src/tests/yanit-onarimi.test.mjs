// Sunucunun sonradan düzelttiği yanıt: canlı ekran ile yeniden açılan sohbet aynı metni gösterir.
import test from "node:test";
import assert from "node:assert/strict";
import { appendStoredText, mendText } from "../utils/chat/chatHelpers.js";
import { createApplyEventBatch } from "../utils/stream/sseEventBatch.js";

const text = (t) => ({ type: "text", text: t });

test("düzeltilen yanıtın bozuk hâli ekrandan kalkar, sırası değişmez", () => {
  const tool = { type: "tool", id: "c1" };
  const before = [text("Bak ![a](yok.png) bitti"), tool, text("Sonra")];
  const after = mendText(before, "Bak ![a](yok.png) bitti", "Bak bitti");
  assert.deepEqual(after, [text("Bak bitti"), tool, text("Sonra")]);
  assert.equal(before[0].text, "Bak ![a](yok.png) bitti");
  assert.deepEqual(mendText([text("İlk"), tool, text("Yeni")], "İlk", ""), [tool, text("Yeni")]);
  assert.deepEqual(mendText([text("İlk\n\nYeni")], "İlk", ""), [text("Yeni")]);
  assert.equal(mendText(before, "ekranda olmayan", "x"), before);
  assert.equal(mendText(before, "", "x"), before);
  assert.equal(mendText(undefined, "a", "b"), undefined);
});

test("ayrı satırlarda saklanan iki metin birbirine yapışmaz", () => {
  assert.deepEqual(appendStoredText([text("Bir.")], "İki."), [text("Bir.\n\nİki.")]);
  assert.deepEqual(appendStoredText([{ type: "tool" }], "İki."), [{ type: "tool" }, text("İki.")]);
  assert.deepEqual(appendStoredText([], "İki."), [text("İki.")]);
});

test("akıştaki düzeltme olayı son yanıta uygulanır", () => {
  let messages = [{ role: "assistant", blocks: [], live: true, meta: {} }];
  const apply = createApplyEventBatch({
    sid: "s", turnMeta: {}, turnRef: { current: { decoded: 0 } }, setMessages: (f) => (messages = f(messages)),
    setSessionCtxById: () => {}, activeSessionRef: { current: "s" },
  });
  apply([{ type: "agent_choice", content: "Özet ![a](yok.png)" }, { type: "agent_choice", content: "\n\n" }]);
  apply([{ type: "reasoning", content: "düşünce" }, { type: "agent_choice", content: "![a](var.png)" }, { type: "answer_mended", from: "Özet ![a](yok.png)", to: "Özet" }]);
  assert.deepEqual(messages[0].blocks.map((b) => b.text.trim()), ["Özet", "düşünce", "![a](var.png)"]);
});
