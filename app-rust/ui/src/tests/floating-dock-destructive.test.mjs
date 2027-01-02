import test from "node:test";
import assert from "node:assert/strict";
import { clampReviewPanelWidth, fitLayout, extractSessionFileChanges, resolveAcceptedMutationCount } from "../utils/app/floatingDockLayout.js";

test("clampReviewPanelWidth enforces min/max bounds and survives corrupt values", () => {
  assert.equal(clampReviewPanelWidth(NaN, 1440), 440);
  assert.equal(clampReviewPanelWidth(Infinity, 1440), 440);
  assert.equal(clampReviewPanelWidth(-500, 1440), 320);
  assert.equal(clampReviewPanelWidth(9999, 1440), Math.round(1440 * 0.78));
  assert.equal(clampReviewPanelWidth(520, 1440), 520);
  assert.equal(clampReviewPanelWidth(600, 380), 320);
});

test("fitLayout never lets sidebar, chat and pane overlap at any window size", () => {
  for (let viewportW = 320; viewportW <= 3000; viewportW += 7) {
    for (const paneWidth of [0, 320, 520, 1100, 2500]) {
      for (const sidebarOpen of [true, false]) {
        const l = fitLayout({ viewportW, sidebarOpen, paneWidth });
        const sidebar = sidebarOpen && l.sidebarFits ? 268 : 0;
        const chat = viewportW - sidebar - l.paneWidth;
        assert.ok(chat >= 0, `taşma: ${viewportW}/${paneWidth}`);
        if (paneWidth && l.chatVisible) assert.ok(chat >= 400 && l.paneWidth >= 360, `dar: ${viewportW}/${paneWidth}`);
      }
    }
  }
  assert.deepEqual(fitLayout({ viewportW: 820, sidebarOpen: true, paneWidth: 520 }), { sidebarFits: false, chatVisible: true, paneWidth: 420 });
  assert.deepEqual(fitLayout({ viewportW: 1920, sidebarOpen: true, paneWidth: 520 }), { sidebarFits: true, chatVisible: true, paneWidth: 520 });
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
