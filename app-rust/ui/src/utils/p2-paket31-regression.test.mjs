import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const readComp = (rel) => fs.readFileSync(path.resolve(__dirname, "../components", rel), "utf8");

test("P2-31.1 NotesTab protects unsaved edits on new note and note switch", () => {
  const src = readComp("studio/NotesTab.jsx");
  assert.match(src, /const isDirty = Boolean\(/, "isDirty flag must exist");
  assert.match(src, /noteName\?\.trim\(\)\s*\|\|\s*noteContent\?\.trim\(\)/, "isDirty must detect unsaved content even without filename");
  assert.match(src, /(?:window\.confirm\(|confirmAction\([\s\S]*?)"Kaydedilmemiş değişiklikler kaybolacak\. Yeni not açılsın mı\?"/, "New note must confirm when dirty");
  assert.match(src, /(?:window\.confirm\(|confirmAction\([\s\S]*?)"Kaydedilmemiş değişiklikler kaybolacak\. Başka nota geçilsin mi\?"/, "Note switch must confirm when dirty");
  assert.match(src, /isDirty \? "Kaydet \*" : "Kaydet"/, "Save button must visually indicate dirty state");
});

test("P2-31.2 V4AutomationTab confirms deletions and reports loadAll failures via Promise.allSettled", () => {
  const src = readComp("v4/V4AutomationTab.jsx");
  assert.match(src, /Promise\.allSettled\(/, "loadAll must use Promise.allSettled");
  assert.doesNotMatch(src, /\.catch\(\(\)\s*=>\s*\(\{\s*tasks:\s*\[\]\s*\}\)\)/, "loadAll must not silently swallow errors as empty tasks");
  assert.match(src, /Otomasyon verileri yüklenemedi/, "loadAll must report failure to user");
  assert.match(src, /const deleteTask[\s\S]*?(?:window\.confirm|confirmAction)\(/, "deleteTask must require confirmation");
  assert.match(src, /const deleteQueueItem[\s\S]*?(?:window\.confirm|confirmAction)\(/, "deleteQueueItem must require confirmation");
});

test("P2-31.3 V4CreativeTab confirms character and template deletions", () => {
  const src = readComp("v4/V4CreativeTab.jsx");
  assert.match(src, /const deleteCharacter[\s\S]*?(?:window\.confirm|confirmAction)\(/, "deleteCharacter must require confirmation");
  assert.match(src, /const deleteTemplate[\s\S]*?(?:window\.confirm|confirmAction)\(/, "deleteTemplate must require confirmation");
});

test("P2-31.4 SystemTab confirms undo/cache-clear, reports errors, and includes Strata port 18500", () => {
  const src = readComp("studio/SystemTab.jsx");
  assert.match(src, /18500/, "QUICK_CMDS must include Strata port 18500");
  assert.match(src, /const loadCacheStats[\s\S]*?setHistMsg\(/, "loadCacheStats must report errors");
  assert.match(src, /const loadFileHist[\s\S]*?setHistMsg\(/, "loadFileHist must report errors");
  assert.match(src, /const clearToolCache[\s\S]*?(?:window\.confirm|confirmAction)\(/, "clearToolCache must confirm");
  assert.match(src, /const undoFile[\s\S]*?(?:window\.confirm|confirmAction)\(/, "undoFile must confirm");
});

test("P2-31.6 V4RagTab aborts long-running ingest/archive requests and uses stable search result keys", () => {
  const src = readComp("v4/V4RagTab.jsx");
  assert.match(src, /ingestAbortRef\.current\?\.abort\(\)/, "syncFolder/ingestFile must abort previous/unmounted requests");
  assert.match(src, /archiveAbortRef\.current\?\.abort\(\)/, "archiveSessions must abort previous/unmounted requests");
  assert.match(src, /const syncFolder[\s\S]*?signal:\s*ctrl\.signal/, "syncFolder must pass AbortSignal");
  assert.match(src, /const ingestFile[\s\S]*?signal:\s*ctrl\.signal/, "ingestFile must pass AbortSignal");
  assert.match(src, /const archiveSessions[\s\S]*?signal:\s*ctrl\.signal/, "archiveSessions must pass AbortSignal");
  assert.doesNotMatch(src, /hits\.map\(\(h,\s*i\)\s*=>\s*\(\s*<div\s+key=\{i\}/, "RAG search hits must not use bare array index key");
});

test("P2-31.7 ToolsMcpSubTab surfaces resetPoolItem errors and receives toast prop from ToolsTab/StudioModal", () => {
  const modalSrc = readComp("StudioModal.jsx");
  const tabSrc = readComp("studio/ToolsTab.jsx");
  const subSrc = readComp("studio/ToolsMcpSubTab.jsx");
  assert.match(modalSrc, /<ToolsTab[\s\S]*?toast=\{toast\}/, "StudioModal must pass toast to ToolsTab");
  assert.match(tabSrc, /<ToolsMcpSubTab[\s\S]*?toast=\{toast\}/, "ToolsTab must pass toast to ToolsMcpSubTab");
  assert.match(subSrc, /const resetPoolItem[\s\S]*?toast\?\.\(`MCP havuzu sıfırlanamadı/, "resetPoolItem must notify user on error");
});

test("P2-31.8 MemoryTab confirms deleteEdge and reports loadAutoExtractCfg errors", () => {
  const src = readComp("studio/MemoryTab.jsx");
  assert.match(src, /const deleteEdge[\s\S]*?(?:window\.confirm|confirmAction)\(/, "deleteEdge must require confirmation");
  assert.match(src, /const loadAutoExtractCfg[\s\S]*?Otomatik çıkarım ayarı okunamadı/, "loadAutoExtractCfg must surface errors");
});

test("P2-31.9 ToolsTab argsValid accepts only JSON objects or empty string", () => {
  const src = readComp("studio/ToolsTab.jsx");
  assert.match(
    src,
    /const parsed = JSON\.parse\(toolArgsJson\);\s*return Boolean\(parsed && typeof parsed === "object" && !Array\.isArray\(parsed\)\);/,
    "argsValid must reject primitives, null, and arrays"
  );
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
