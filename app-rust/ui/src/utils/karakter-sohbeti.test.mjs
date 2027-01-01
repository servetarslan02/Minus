import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (file) => fs.readFileSync(new URL(`../${file}`, import.meta.url), "utf8");

test("karakter kartı sohbet açar ve sohbet karakterini gösterir", () => {
  assert.match(read("components/studio/CharactersPage.jsx"), /<StartCharacterChat character=\{c\}/);
  assert.match(read("components/v4/StartCharacterChat.jsx"), /\/api\/characters\/\$\{[^}]+\}\/chat`[\s\S]*requestOpenSession\(id\)/);
  const app = read("App.jsx");
  assert.match(app, /useOpenSessionEvent\(\(id\) => \{[\s\S]*?openSession\(id\)/);
  assert.match(app, /<CharacterIntro character=\{character\}/);
  const composer = read("components/chat/ChatComposer.jsx");
  assert.match(composer, /<CharacterPicker character=\{character\}.*onPick=\{pickCharacter\}/);
});
