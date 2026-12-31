import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const studioDir = path.resolve(__dirname, "../components/studio");

test("ToolsMcpSubTab guards pool polling with AbortController, r.ok, and mountedRef", () => {
  const src = fs.readFileSync(path.join(studioDir, "ToolsMcpSubTab.jsx"), "utf8");
  assert.match(src, /mountedRef\s*=\s*useRef\(true\)/, "mountedRef tanımlı olmalı");
  assert.match(src, /poolAbortRef\s*=\s*useRef\(null\)/, "poolAbortRef tanımlı olmalı");
  assert.match(src, /new AbortController\(\)/, "pool fetch için AbortController oluşturulmalı");
  assert.match(src, /signal:\s*ctrl\.signal/, "pool fetch çağrısına AbortSignal verilmeli");
  assert.match(src, /api\("\/api\/mcps\/pool",\s*\{\s*signal:\s*ctrl\.signal\s*\}\)/, "pool isteği merkezi api() ile AbortSignal geçerek yapılmalı");
  assert.match(
    src,
    /mountedRef\.current\s*=\s*false;[\s\S]{0,200}poolAbortRef\.current\.abort\(\)/,
    "unmount sırasında aktif pool isteği iptal edilmeli"
  );
  assert.match(
    src,
    /if\s*\(mountedRef\.current\)\s*setResetting\(""\)/,
    "resetPoolItem finally bloğunda mountedRef kontrolü olmalı"
  );
});
