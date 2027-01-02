import { appSource } from "../tests/testAppSource.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (file) => fs.readFileSync(new URL(`../${file}`, import.meta.url), "utf8");

test("karakter kartı sohbet açar ve sohbet karakterini gösterir", () => {
  assert.match(read("components/studio/agent/CharactersPage.jsx"), /<StartCharacterChat character=\{c\}/);
  assert.match(read("components/v4/StartCharacterChat.jsx"), /\/api\/characters\/\$\{[^}]+\}\/chat`[\s\S]*requestOpenSession\(id\)/);
  const app = appSource() + read("components/chat/ChatStage.jsx");
  assert.match(app, /useOpenSessionEvent\(\(id\) => \{[\s\S]*?openSession\(id\)/);
  assert.match(app, /<CharacterIntro character=\{character\}/);
  const composer = read("components/chat/composer/ComposerToolbar.jsx");
  assert.match(composer, /<CharacterPicker character=\{character\}.*onPick=\{pickCharacter\}/);
});

test("hazır karakterlerin hepsinin resmi, kısa tanıtımı ve sınırı aşmayan metni var", async () => {
  const { STARTERS, faceOf, nameTaken } = await import("../utils/features/characters.js");
  const art = read("components/common/characterArt.jsx");
  for (const s of STARTERS) {
    assert.ok(new RegExp(`^  ${s.face}: \\[`, "m").test(art), `${s.name}: çizim yok`);
    assert.ok(s.tags && s.first_message && s.system_prompt.length > 200, s.name);
    assert.ok(s.tags.length <= 60 && !nameTaken(STARTERS.filter((o) => o !== s), s.name), s.name);
  }
  assert.equal(new Set(STARTERS.map((s) => s.face)).size, STARTERS.length);
  assert.equal(faceOf({ name: "kod ustası" }), "kod", "resimsiz kaydedilmiş eski kart da resmini bulur");
  assert.equal(faceOf({ name: "Başka", face: "kedi" }), "kedi");
  assert.equal(faceOf({ name: "Başka" }), "");
});
