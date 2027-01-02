import test from "node:test";
import assert from "node:assert/strict";
import { backupState, defaultParts, restoreQuestion, restoreResult } from "../utils/files/backups.js";

const none = { count: 0, names: [] };
const part = (id, label, diff = {}) => ({ id, label, lost: none, changed: none, returned: none, replaced: none, unreadable: none, ...diff });
const parts = [
  part("chats", "Sohbetler", { lost: { count: 3, names: [] }, returned: { count: 1, names: [] } }),
  part("notes", "Notlar"),
  part("memory", "Hafıza", { changed: { count: 2, names: [] } }),
];

test("yalnızca farkı olan bölümler seçili gelir", () => {
  assert.deepEqual(defaultParts(parts), ["chats", "memory"]);
  assert.deepEqual(defaultParts(undefined), []);
});

test("onay metni seçilen bölümlerin kaybını söyler, seçilmeyeni saymaz", () => {
  const ask = (chosen) => restoreQuestion({ created_ms: 1767225600000 }, parts, chosen);
  assert.match(ask(["chats"]), /yüklenecek: Sohbetler\. 3 kayıt silinecek, 1 kayıt geri gelecek\./);
  assert.match(ask(["memory"]), /Hafıza\. 2 kayıt yedekteki hâline dönecek\./);
  assert.doesNotMatch(ask(["memory"]), /silinecek/);
});

test("sonuç metni geri dönüş yedeğini ve eksik anahtarları söyler", () => {
  const text = restoreResult({ restored: ["a", "b"], previous_state: "C:\\Minus\\data\\yedekler\\tam-yedek-1767225600000", secrets_to_reenter: 2 });
  assert.match(text, /^2 dosya geri yüklendi\. Önceki durumun .*2026.* yedeğinde duruyor\. .*2 anahtarı/);
  assert.doesNotMatch(restoreResult({ restored: [], previous_state: "", secrets_to_reenter: 0 }), /anahtar|Önceki/);
});

test("eksik ve eski yedek tam görünmez", () => {
  assert.deepEqual([true, false, null].map((complete) => backupState({ complete }).text), ["Tam", "Eksik", "Eski sürüm"]);
});
