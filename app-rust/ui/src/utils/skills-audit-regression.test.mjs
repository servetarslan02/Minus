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
