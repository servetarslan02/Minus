import test from "node:test";
import assert from "node:assert/strict";
import { clampDiffDrawerWidth, clampFloatingPos, extractSessionFileChanges, resolveAcceptedMutationCount } from "./floatingDockLayout.js";

test("clampFloatingPos survives NaN, Infinity, extreme negatives, and tiny viewports", () => {
  const nanRes = clampFloatingPos({ x: NaN, y: Infinity, parentW: 1280, parentH: 720, elW: 216, elH: 180 });
  assert.ok(Number.isFinite(nanRes.x) && Number.isFinite(nanRes.y));
  assert.ok(nanRes.x >= 12 && nanRes.x <= 1280 - 216 - 12);
  assert.ok(nanRes.y >= 60 && nanRes.y <= 720 - 180 - 16);

  const negRes = clampFloatingPos({ x: -99999, y: -5000, parentW: 1440, parentH: 900, elW: 216, elH: 200 });
  assert.equal(negRes.x, 12); // snapped cleanly to left margin
  assert.equal(negRes.y, 60);

  const overRes = clampFloatingPos({ x: 99999, y: 99999, parentW: 1440, parentH: 900, elW: 216, elH: 200 });
  assert.equal(overRes.x, 1440 - 216 - 12); // snapped cleanly to right margin
  assert.equal(overRes.y, 900 - 200 - 16);

  // Tiny viewport never produces negative coordinates
  const tiny = clampFloatingPos({ x: 100, y: 100, parentW: 230, parentH: 200, elW: 216, elH: 180 });
  assert.equal(tiny.x, 12);
  assert.equal(tiny.y, 60);
});

test("clampFloatingPos magnetic edge-snap preserves mid-canvas drops", () => {
  const mid = clampFloatingPos({ x: 500, y: 240, parentW: 1440, parentH: 900, elW: 216, elH: 160, snapEdge: true });
  assert.equal(mid.x, 500);
  assert.equal(mid.y, 240);

  const nearRight = clampFloatingPos({ x: 1200, y: 240, parentW: 1440, parentH: 900, elW: 216, elH: 160, snapEdge: true });
  assert.equal(nearRight.x, 1440 - 216 - 12);
});

test("clampDiffDrawerWidth enforces min/max bounds and survives corrupt values", () => {
  assert.equal(clampDiffDrawerWidth(NaN, 1440), 440);
  assert.equal(clampDiffDrawerWidth(Infinity, 1440), 440);
  assert.equal(clampDiffDrawerWidth(-500, 1440), 320);
  assert.equal(clampDiffDrawerWidth(9999, 1440), Math.round(1440 * 0.78));
  assert.equal(clampDiffDrawerWidth(520, 1440), 520);
  assert.equal(clampDiffDrawerWidth(600, 380), 320);
});

test("extractSessionFileChanges updates live during streaming, survives corrupt args, and increments signature", () => {
  const baseMsgs = [
    { role: "user", content: "dosyayı güncelle" },
    {
      role: "assistant",
      blocks: [
        { type: "tool", name: "edit_file", args: "{CORRUPT JSON", result: "Düzenlendi: C:\\proj\\a.rs\n```diff\n+line1\n+line2\n-old1\n```" },
      ],
    },
  ];
  const r1 = extractSessionFileChanges(baseMsgs);
  assert.equal(r1.files.length, 1);
  assert.equal(r1.files[0].name, "a.rs");
  assert.equal(r1.files[0].added, 2);
  assert.equal(r1.files[0].removed, 1);

  // Second edit to SAME file must mutate signature so dismissed dock re-opens live
  const nextMsgs = [
    ...baseMsgs,
    {
      role: "assistant",
      blocks: [
        { type: "tool", name: "edit_file", args: JSON.stringify({ path: "C:\\proj\\a.rs" }), result: "```diff\n+line3\n```" },
        { type: "tool", name: "write_file", args: JSON.stringify({ path: "C:\\proj\\new.js", content: "a\nb\nc\n" }), result: "Yazıldı: C:\\proj\\new.js" },
      ],
    },
  ];
  const r2 = extractSessionFileChanges(nextMsgs);
  assert.equal(r2.files.length, 2);
  assert.notEqual(r1.signature, r2.signature);
  assert.equal(r2.files[0].added, 3);
  assert.equal(r2.files[1].added, 3);
  assert.equal(r2.files[1].createdInSession, true);

  // Null/empty/corrupt messages never throw
  assert.deepEqual(extractSessionFileChanges(null).files, []);
  assert.deepEqual(extractSessionFileChanges([null, { role: "assistant", blocks: null }]).files, []);
});

test("extractSessionFileChanges skips already-approved mutations and shows ONLY post-approval files", () => {
  const msgs = [
    {
      role: "assistant",
      blocks: [
        { type: "tool", name: "write_file", args: JSON.stringify({ path: "C:\\proj\\old1.md", content: "a\nb\n" }), result: "Yazıldı: C:\\proj\\old1.md" },
        { type: "tool", name: "write_file", args: JSON.stringify({ path: "C:\\proj\\old2.md", content: "c\n" }), result: "Yazıldı: C:\\proj\\old2.md" },
      ],
    },
  ];
  const beforeAccept = extractSessionFileChanges(msgs, 0);
  assert.equal(beforeAccept.files.length, 2);
  assert.equal(beforeAccept.totalMutations, 2);

  // User clicks "Onayla" -> acceptedCount = 2 -> list becomes empty
  const rightAfterAccept = extractSessionFileChanges(msgs, beforeAccept.totalMutations);
  assert.equal(rightAfterAccept.files.length, 0);
  assert.equal(rightAfterAccept.totalMutations, 2);

  // Model edits 1 new file -> ONLY the new file appears, NOT old1.md / old2.md
  const afterNewEdit = extractSessionFileChanges(
    [
      ...msgs,
      {
        role: "assistant",
        blocks: [
          { type: "tool", name: "write_file", args: JSON.stringify({ path: "C:\\proj\\brand_new.md", content: "x\ny\nz\n" }), result: "Yazıldı: C:\\proj\\brand_new.md" },
        ],
      },
    ],
    beforeAccept.totalMutations
  );
  assert.equal(afterNewEdit.files.length, 1);
  assert.equal(afterNewEdit.files[0].name, "brand_new.md");
  assert.equal(afterNewEdit.totalMutations, 3);

  // Backward-compatible legacy string signature parsing
  assert.equal(resolveAcceptedMutationCount("4:11:12"), 12);
  assert.equal(resolveAcceptedMutationCount({ acceptedCount: 7, sig: "2:3:7" }), 7);
  assert.equal(resolveAcceptedMutationCount(null), 0);
});
