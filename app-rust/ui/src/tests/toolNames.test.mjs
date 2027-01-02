import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { TOOL } from "../utils/chat/toolNames.js";

test("arayüzdeki araç adları sunucudakiyle aynı", () => {
  const rust = readFileSync(new URL("../../../crates/core/src/tool_names.rs", import.meta.url), "utf8");
  const server = Object.fromEntries([...rust.matchAll(/pub const (\w+): &str = "([a-z_0-9]+)";/g)].map((m) => [m[1], m[2]]));
  assert.deepEqual({ ...TOOL }, server);
});
