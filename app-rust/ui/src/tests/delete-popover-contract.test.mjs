import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const sidebar = ["sidebar/ChatSidebar.jsx", "sidebar/SessionRow.jsx", "sidebar/DeleteSessionPopover.jsx", "sidebar/useDeletePopover.js", "sidebar/SidebarList.jsx"]
  .map((name) => fs.readFileSync(new URL(`../components/chat/${name}`, import.meta.url), "utf8"))
  .join("\n");
const crud = fs.readFileSync(
  new URL("../hooks/session/deleteSession.js", import.meta.url),
  "utf8"
);

test("delete-files checkbox is never disabled by empty or missing folder", () => {
  assert.ok(!sidebar.includes("disabled={!canToggle}"), "REGRESSION: checkbox disabled when folder missing");
  assert.ok(sidebar.includes('data-testid="delete-files-checkbox"'));
  assert.ok(sidebar.includes('role="checkbox"'));
  assert.ok(sidebar.includes("aria-checked={Boolean(delPop.deleteFiles)}"));
});

test("checkbox toggles cleanly with stopPropagation and survives async sandbox fetch", () => {
  const cbStart = sidebar.indexOf('data-testid="delete-files-checkbox"');
  const cbSlice = sidebar.slice(cbStart, cbStart + 420);
  assert.ok(cbSlice.includes("e.stopPropagation()"));
  assert.ok(cbSlice.includes("setDelPop((prev) =>"));
  assert.ok(cbSlice.includes("deleteFiles: !prev.deleteFiles"));

  const fetchStart = sidebar.indexOf("/sandbox");
  const fetchBlock = sidebar.slice(fetchStart, fetchStart + 500);
  assert.ok(fetchBlock.includes("...prev, fileCount, totalBytes, exists, checking: false"));
});

test("confirm button passes withFiles flag and toggles Sil vs Hepsini Sil label", () => {
  const btnStart = sidebar.indexOf('data-testid="delete-confirm-btn"');
  const btnSlice = sidebar.slice(btnStart, btnStart + 650);
  assert.ok(btnSlice.includes("e.stopPropagation()"));
  assert.ok(btnSlice.includes("const withFiles = Boolean(delPop.deleteFiles);"));
  assert.ok(btnSlice.includes("deleteSession(targetId, withFiles);"));
  assert.ok(btnSlice.includes('"Hepsini Sil"') && btnSlice.includes('"Sil"'));
});

test("floating iOS popover prevents clipping, row crushing, and stacked inline regressions", () => {
  assert.ok(!sidebar.includes("confirmDelFiles"), "old stacked confirmDelFiles box leaked");
  assert.ok(sidebar.includes("createPortal("));
  assert.ok(sidebar.includes('window.addEventListener("pointerdown", onPointerDown)'));
  assert.ok(sidebar.includes('if (e.key === "Escape") closeDelPop();'));
  assert.ok(sidebar.includes("onScroll={delPop ? closeDelPop : undefined}"));
});

test("useSessionCrud sends delete_files=1 only when deleteFiles is true and surfaces errors", () => {
  assert.ok(crud.includes('const qs = deleteFiles ? "?delete_files=1" : "";'));
  assert.ok(crud.includes("if (res?.delete_files_error)"));
  assert.ok(crud.includes("Sohbet silindi ama klasör silinemedi:"));
});
