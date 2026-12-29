import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const read = (rel) => fs.readFileSync(new URL(rel, import.meta.url), "utf8");

const skillsTabSrc = read("../components/studio/SkillsTab.jsx");
const skillsHookSrc = read("../hooks/useStudioSkillsMemory.js");

test("useStudioSkillsMemory normalizes skill slug, JSON-quotes YAML description, and auto-selects created skill", () => {
  assert.ok(skillsHookSrc.includes("const normalizeSkillSlug ="), "createSkill must normalize skill slug");
  assert.ok(skillsHookSrc.includes("const quotedDesc = JSON.stringify("), "YAML description must be safely JSON-quoted");
  assert.ok(
    skillsHookSrc.includes("const created = list.find((s) => s.name === name);") &&
      skillsHookSrc.includes("setSelectedSkill(created);"),
    "createSkill must auto-select newly created skill"
  );
});

test("SkillsTab tracks isDirty, warns before discarding unsaved edits, and displays Kaydedilmedi badge", () => {
  assert.ok(
    skillsTabSrc.includes("const isDirty = Boolean("),
    "SkillsTab must track unsaved edits with isDirty"
  );
  assert.ok(
    skillsTabSrc.includes("const confirmDiscardIfDirty = async"),
    "SkillsTab must confirm before discarding unsaved changes"
  );
  assert.ok(
    !skillsTabSrc.includes("window.confirm(") && skillsTabSrc.includes("confirmAction({"),
    "SkillsTab must use native Studio confirmAction dialog instead of browser window.confirm"
  );
  assert.ok(
    skillsTabSrc.includes("Kaydedilmedi"),
    "SkillsTab must show Kaydedilmedi badge when dirty"
  );
});

test("normalizeSkillSlug preserves Turkish dotted I (İ) without inserting stray hyphen", () => {
  const m = skillsHookSrc.match(/const normalizeSkillSlug = (\([\s\S]*?\n\s*\.slice\(0, 64\));/);
  assert.ok(m, "normalizeSkillSlug definition must be present");
  const normalizeSkillSlug = new Function(`return ${m[1]};`)();
  assert.equal(normalizeSkillSlug("İleri Rust"), "ileri-rust");
  assert.equal(normalizeSkillSlug("IŞIK ÜSTÜ"), "isik-ustu");
  assert.equal(normalizeSkillSlug("Çalışma_Örneği 2026!"), "calisma_ornegi-2026");
  assert.equal(normalizeSkillSlug("ĞÜŞÖÇİı"), "gusocii");
});

test("CommandPalette uses compact=1 skills endpoint and Studio confirms overwrites + checks index_synced", () => {
  const paletteSrc = read("../components/CommandPalette.jsx");
  assert.ok(
    paletteSrc.includes('api("/api/skills?compact=1")'),
    "CommandPalette must use compact=1 to avoid fetching full SKILL.md bodies"
  );
  assert.ok(
    skillsHookSrc.includes("Mevcut Becerinin Üzerine Yaz"),
    "createSkill must confirm before overwriting an existing skill"
  );
  assert.ok(
    skillsHookSrc.includes("res?.index_synced === false"),
    "useStudioSkillsMemory must surface index_synced failure warnings"
  );
});
