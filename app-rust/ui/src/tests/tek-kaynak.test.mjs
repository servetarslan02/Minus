// Tek yerden kontrol: ortak araçların işi başka yerde yeniden yazılmaz, işlevler yeniden şişmez.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SRC = fileURLToPath(new URL("..", import.meta.url));
const MAX_FN_LINES = 100;

// [kalıp, ortak aracın dosyası]
const SINGLE_SOURCE = [
  [/localStorage\.(getItem|setItem|removeItem)\(/, "utils/app/storage.js"],
  [/\/api\/sessions\/\$\{/, "utils/app/sessionUrl.js"],
];

// Henüz bölünmemiş ekran işlevleri: satır sayıları yalnız azalabilir, listeye ekleme yapılmaz.
const NOT_YET_SPLIT = JSON.parse(fs.readFileSync(new URL("../tests/uzun-islevler.json", import.meta.url), "utf8"));

const files = fs.readdirSync(SRC, { recursive: true })
  .map((f) => f.replaceAll("\\", "/"))
  .filter((f) => /\.jsx?$/.test(f) && !f.includes(".test."));

function longFunctions(lines) {
  return lines.flatMap((line, i) => {
    const m = line.match(/^(\s*)(?:export )?(?:default )?(?:async )?function (\w+)/);
    if (!m) return [];
    const end = lines.findIndex((l, j) => j > i && l.trimEnd() === `${m[1]}}`);
    return end < 0 || end - i + 1 <= MAX_FN_LINES ? [] : [[m[2], end - i + 1]];
  });
}

test("ortak işler tek yerde yazılır", () => {
  const problems = files.flatMap((f) => {
    const text = fs.readFileSync(path.join(SRC, f), "utf8");
    return SINGLE_SOURCE.filter(([pattern, home]) => f !== home && pattern.test(text)).map(([, home]) => `${f}: ${home} kullanılmalı`);
  });
  assert.deepEqual(problems, []);
});

test("işlevler 100 satırı geçmez; bölünmemiş olanlar büyümez", () => {
  const problems = files.flatMap((f) => {
    const lines = fs.readFileSync(path.join(SRC, f), "utf8").split(/\r?\n/);
    return longFunctions(lines)
      .filter(([name, len]) => len > (NOT_YET_SPLIT[`${f}:${name}`] ?? MAX_FN_LINES))
      .map(([name, len]) => `${f}: ${name} ${len} satır`);
  });
  assert.deepEqual(problems, []);
});
