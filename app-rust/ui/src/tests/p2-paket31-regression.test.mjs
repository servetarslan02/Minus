import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const readComp = (rel) => fs.readFileSync(path.resolve(__dirname, "../components", rel), "utf8");

const CONFIRM = /(?:window\.confirm|confirmAction)\(/;
/** Adı verilen işlevin gövdesi: bir sonraki aynı girintili const'a kadar. */
const body = (src, name) => {
  const at = src.indexOf(`const ${name} = `);
  assert.ok(at >= 0, `${name} bulunamadı`);
  const next = src.indexOf("\n  const ", at + 1);
  return src.slice(at, next < 0 ? undefined : next);
};

test("P2-31.1 NotesPage protects unsaved edits on new note and note switch", () => {
  const src = readComp("studio/documents/NotesPage.jsx");
  assert.match(src, /const isDirty = Boolean\(\(noteName\?\.trim\(\) \|\| noteContent\?\.trim\(\)\)/, "isDirty must detect unsaved content even without filename");
  assert.match(body(src, "mayLeave"), CONFIRM);
  assert.ok((src.match(/await mayLeave\(/g) || []).length >= 2, "new note and note switch must both ask");
  assert.match(src, /isDirty \? ", kaydedilmedi"/, "dirty state must be visible");
});

test("P2-31.2 SchedulePage confirms deletions and reports load failures via Promise.allSettled", () => {
  const src = readComp("studio/agent/SchedulePage.jsx");
  assert.match(src, /Promise\.allSettled\(/);
  assert.doesNotMatch(src, /\.catch\(\(\)\s*=>\s*\(\{\s*tasks:\s*\[\]\s*\}\)\)/, "errors must not be swallowed as empty tasks");
  assert.match(src, /Otomasyon verileri yüklenemedi/);
  assert.match(body(src, "deleteTask"), CONFIRM);
});

test("P2-31.3 character and template deletions are confirmed", () => {
  assert.match(body(readComp("../hooks/app/useStoredList.js"), "remove"), CONFIRM);
  for (const page of ["CharactersPage", "TemplatesPage"]) {
    const src = readComp(`studio/agent/${page}.jsx`);
    assert.match(src, /useStoredList\(/, page);
    assert.doesNotMatch(src, /method: "DELETE"/, `${page} must delete only through useStoredList`);
  }
});

test("P2-31.4 undo and cache clear are confirmed, errors are shown, port list includes 18500", () => {
  assert.match(readComp("studio/system/ConsolePage.jsx"), /18500/);
  const files = readComp("studio/documents/FilesPage.jsx");
  assert.match(files, /\} catch \(e\) \{/);
  assert.match(files, CONFIRM);
  const care = readComp("studio/system/MaintenancePage.jsx");
  assert.match(care, /job\.ask && !\(await confirmAction\(job\.ask\)\)/);
  assert.match(care, /ask: \{[\s\S]{0,400}?\/api\/tools\/cache\/clear/, "cache clear must ask");
});

test("P2-31.6 document ingest and archive requests abort, search hits have stable keys", () => {
  const src = readComp("studio/documents/DocumentAdd.jsx");
  for (const ref of ["ingestAbortRef", "archiveAbortRef"]) assert.ok((src.match(new RegExp(`${ref}\\.current\\?\\.abort\\(\\)`, "g")) || []).length >= 2, ref);
  for (const fn of ["syncFolder", "ingestFile", "archiveSessions"]) assert.match(body(src, fn), /signal:\s*ctrl\.signal/, fn);
  assert.match(readComp("studio/documents/DocumentsPage.jsx"), /key=\{h\.id \?\?/);
});

test("P2-31.7 McpPage surfaces pool reset errors", () => {
  assert.match(readComp("studio/StudioModal.jsx"), /place, go, tick, toast,/, "pages must receive toast");
  assert.match(body(readComp("studio/agent/McpPage.jsx"), "resetPoolItem"), /catch[\s\S]*toast\?\.\(/);
});

test("P2-31.8 graph edge deletion is confirmed and auto-learn read errors are shown", () => {
  assert.match(body(readComp("studio/memory/MemoryGraph.jsx"), "deleteEdge"), CONFIRM);
  assert.match(readComp("studio/memory/MemoryPage.jsx"), /Otomatik çıkarım ayarı okunamadı/);
});

test("P2-31.9 tool arguments accept only JSON objects or empty string", () => {
  assert.match(readComp("studio/agent/ToolsPage.jsx"), /parsed && typeof parsed === "object" && !Array\.isArray\(parsed\) \? parsed : null/);
  const isValidArgs = (raw) => {
    try {
      if (!raw.trim()) return true;
      const parsed = JSON.parse(raw);
      return Boolean(parsed && typeof parsed === "object" && !Array.isArray(parsed));
    } catch {
      return false;
    }
  };
  assert.equal(isValidArgs(""), true);
  assert.equal(isValidArgs("   "), true);
  assert.equal(isValidArgs("{}"), true);
  assert.equal(isValidArgs('{"path":"a.txt"}'), true);
  assert.equal(isValidArgs('"metin"'), false);
  assert.equal(isValidArgs("123"), false);
  assert.equal(isValidArgs("null"), false);
  assert.equal(isValidArgs("[]"), false);
  assert.equal(isValidArgs("[1,2]"), false);
  assert.equal(isValidArgs("{broken"), false);
});
