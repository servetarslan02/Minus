import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = process.env.MINUS_ROOT || path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");
import {
  detectPrismLang,
  getVsCodeChrome,
  classifyTerminalLine,
  detectGenericOutputKind,
  parseSearchLine,
  parseDirListLine,
} from "../utils/chat/codeTheme.js";
import { formatDuration, parsePartialJsonFields } from "../utils/chat/chatHelpers.js";

test("detectPrismLang survives null, weird types, Windows paths, dotfiles, and 100KB strings", () => {
  assert.equal(detectPrismLang(null), "clike");
  assert.equal(detectPrismLang(undefined), "clike");
  assert.equal(detectPrismLang(12345), "clike");
  assert.equal(detectPrismLang(""), "clike");
  assert.equal(detectPrismLang("C:\\Users\\serve\\Minus\\src\\main.rs"), "rust");
  assert.equal(detectPrismLang("C:/Proje/şğüöçİ/bileşen.tsx"), "tsx");
  assert.equal(detectPrismLang("Dockerfile"), "docker");
  assert.equal(detectPrismLang("Makefile"), "makefile");
  assert.equal(detectPrismLang(".env"), "clike");
  assert.equal(detectPrismLang("archive.tar.gz"), "clike");
  assert.equal(detectPrismLang("svg"), "markup");
  assert.equal(detectPrismLang("a".repeat(100000) + ".py"), "python");
});

test("getVsCodeChrome returns valid dark/light palettes for any input", () => {
  const dark = getVsCodeChrome("dark");
  const light = getVsCodeChrome("light");
  const fallback = getVsCodeChrome(undefined);
  assert.equal(dark.isLight, false);
  assert.equal(light.isLight, true);
  assert.equal(fallback.isLight, false);
  assert.ok(dark.boxCls.includes("#1e1e1e"));
  assert.ok(light.boxCls.includes("#ffffff"));
});

test("classifyTerminalLine handles errors, warnings, success, prompts, Turkish, and garbage inputs", () => {
  assert.ok(classifyTerminalLine("error[E0425]: cannot find value", false).includes("#f48771"));
  assert.ok(classifyTerminalLine("Hata: dosya bulunamadı", false).includes("#f48771"));
  assert.ok(classifyTerminalLine("warning: unused variable", false).includes("#cca700"));
  assert.ok(classifyTerminalLine("✓ built in 12.3s", false).includes("#89d185"));
  assert.ok(classifyTerminalLine("PS C:\\Users\\serve> cargo build", false).includes("#4ec9b0"));
  assert.ok(classifyTerminalLine(null, false).includes("#d4d4d4"));
  assert.ok(classifyTerminalLine("", true).includes("#1e1e1e"));
});

test("detectGenericOutputKind resists malformed JSON and huge >60KB JSON DoS", () => {
  assert.equal(detectGenericOutputKind("directory_tree", "src/\n  main.rs"), "tree");
  assert.equal(detectGenericOutputKind("list_directory", "file\ta.rs\t12"), "tree");
  assert.equal(detectGenericOutputKind("search_files", "a.rs\n10: fn main()"), "search");
  assert.equal(detectGenericOutputKind("search_files_content", "a.rs:10: fn main()"), "search");
  assert.equal(detectGenericOutputKind("mcp_tool", '{"ok":true,"items":[1,2,3]}'), "json");
  assert.equal(detectGenericOutputKind("mcp_tool", '{"broken": [1, 2'), "plain");
  // >60KB JSON must bypass synchronous JSON.parse to protect UI frame budget
  const hugeJson = JSON.stringify({ data: "x".repeat(70000) });
  const t0 = performance.now();
  const kind = detectGenericOutputKind("mcp_tool", hugeJson);
  const dt = performance.now() - t0;
  assert.equal(kind, "plain");
  assert.ok(dt < 25, `huge JSON check took ${dt}ms`);
});

test("parseSearchLine handles Windows drive paths, relative paths, col numbers, and non-matches", () => {
  assert.deepEqual(
    parseSearchLine("C:\\Users\\serve\\Minus\\src\\main.rs:42: fn main() {"),
    { file: "C:\\Users\\serve\\Minus\\src\\main.rs", lineNum: "42", content: "fn main() {", isMatch: true }
  );
  assert.deepEqual(
    parseSearchLine("src/app.jsx:108:15: const x = 1;"),
    { file: "src/app.jsx", lineNum: "108", content: "const x = 1;", isMatch: true }
  );
  assert.equal(parseSearchLine("Eşleşme bulunamadı: foo"), null);
  assert.deepEqual(parseSearchLine("12: let a = 1;"), { file: "", lineNum: "12", content: "let a = 1;", isMatch: true });
  assert.equal(parseSearchLine("13- ctx").isMatch, false);
  assert.equal(parseSearchLine(null), null);
});

test("parseDirListLine handles Turkish names, spaces, 0-byte, and multi-GB files", () => {
  assert.deepEqual(
    parseDirListLine("dir\tYeni Klasör (2)\t0"),
    { isFolder: true, name: "Yeni Klasör (2)", sizeBytes: 0 }
  );
  assert.deepEqual(
    parseDirListLine("file\tmodel_3d_sahne.glb\t1610612736"),
    { isFolder: false, name: "model_3d_sahne.glb", sizeBytes: 1610612736 }
  );
  assert.equal(parseDirListLine("├── src/"), null);
  assert.equal(parseDirListLine(undefined), null);
});

test("formatDuration handles boundary values, hours, negatives, NaN, and Infinity", () => {
  assert.equal(formatDuration(0), "");
  assert.equal(formatDuration(-5000), "");
  assert.equal(formatDuration(NaN), "");
  assert.equal(formatDuration(Infinity), "");
  assert.equal(formatDuration(NaN, { showZero: true }), "0sn");
  assert.equal(formatDuration(59400), "59sn");
  assert.equal(formatDuration(60000), "1dk");
  assert.equal(formatDuration(125000), "2dk 5sn");
  assert.equal(formatDuration(3600000), "1sa");
  assert.equal(formatDuration(3665000), "1sa 1dk 5sn");
  assert.equal(formatDuration(90061000), "25sa 1dk 1sn");
});

test("parsePartialJsonFields stress test: 300KB streaming dosya_yaz with escapes and Turkish UTF-8", () => {
  const bigCode = 'fn merhaba() { println!("ŞĞÜÖÇİ \\"tırnak\\" \\\\ters"); }\n'.repeat(5000);
  const partialJson = `{"path":"C:\\\\Users\\\\serve\\\\Minus\\\\test.rs","content":${JSON.stringify(bigCode).slice(0, -1)}`; // unclosed string!
  const t0 = performance.now();
  const parsed = parsePartialJsonFields(partialJson);
  const dt = performance.now() - t0;
  assert.equal(parsed?.path, "C:\\Users\\serve\\Minus\\test.rs");
  assert.ok(parsed?.content?.includes("ŞĞÜÖÇİ"));
  assert.ok(parsed?.content?.length > 250000);
  assert.ok(dt < 500, `300KB partial parse took ${dt}ms`);
});

test("ComposerPopups @ menüsü klavye kaydırma (scrollIntoView) ve sınır güvenliği", async () => {
  const fs = await import("node:fs");
  const popSrc = ["composer/ComposerPopups.jsx", "popups/AtFileMenu.jsx"]
    .map((f) => fs.readFileSync(path.join(REPO_ROOT, "app-rust", "ui", "src", "components", "chat", f), "utf8"))
    .join("\n");
  assert.match(popSrc, /key="at-file-menu"[\s\S]*?ref=\{atPopRef\}/, "@ menü konteynerinde atPopRef olmalı");
  assert.match(popSrc, /data-at-idx=\{i\}/, "@ menü öğelerinde data-at-idx olmalı");
  assert.match(popSrc, /querySelector\(`\[data-at-idx="\$\{clampedIdx\}"\]`\)/, "Seçili @ öğesi data-at-idx ile bulunmalı");
  assert.match(popSrc, /scrollIntoView\(\{\s*block:\s*"nearest"\s*\}\)/, "Klavye ile gezerken scrollIntoView çağrılmalı");
  assert.match(popSrc, /container\.scrollTop = 0/, "İlk öğeye dönünce en üste kaydırmalı");
  assert.match(popSrc, /atHoverRef\.current = true/, "Fare hover kaydırmayı sıçratmamalı");
});

test("scrollLatch yıkıcı testi: 60fps akışta küçük yukarı kaydırma, scrollbar sürükleme ve kilit direnci SIFIR", async () => {
  const {
    createScrollLatch,
    onContainerScroll,
    onContentGrowth,
    onProgrammaticScrollToBottom,
    onUserWheel,
    UPWARD_LOCK_MS,
  } = await import("../utils/stream/scrollLatch.js");

  const latch = createScrollLatch();
  let t = 1000;
  let scrollHeight = 2000;
  const clientHeight = 600;
  let scrollTop = scrollHeight - clientHeight; // 1400 (en altta)
  onProgrammaticScrollToBottom(latch, scrollTop);

  // 1. Kullanıcı akış sürerken tekerleği sadece -20px yukarı çeviriyor (eski 100px eşiğinin çok içinde!)
  assert.equal(onUserWheel(latch, -20, t), true);
  scrollTop -= 20; // 1380 (dist = 20px)
  const r1 = onContainerScroll(latch, { scrollTop, scrollHeight, clientHeight }, t + 4);
  assert.equal(r1.atBottom, false, "20px yukarı kaydırma sonrası scroll olayı atBottom'u tekrar true yapmamalı");

  // 2. 60fps (her 16ms) 50 token geliyor ve içerik 1500px büyüyor -> ASLA aşağı çekmemeli!
  for (let i = 0; i < 50; i++) {
    t += 16;
    scrollHeight += 30;
    const grow = onContentGrowth(latch, { scrollTop, scrollHeight, clientHeight });
    assert.equal(grow.shouldScrollToBottom, false, `Token #${i} kullanıcıyı aşağı çekti!`);
    assert.equal(grow.showScrollDown, true, "Aşağı in düğmesi görünür olmalı");
  }

  // 3. Kullanıcı aşağı yarıya kadar kaydırıyor (hala en altta değil) -> yapışmamalı
  t += 500;
  scrollTop += 600;
  const mid = onContainerScroll(latch, { scrollTop, scrollHeight, clientHeight }, t);
  assert.equal(mid.atBottom, false);

  // 4. Kullanıcı en alta kadar (dist = 8px <= 16px) aşağı kaydırıyor -> temizce tekrar yapışmalı
  t += 400;
  scrollTop = scrollHeight - clientHeight - 8;
  const bottom = onContainerScroll(latch, { scrollTop, scrollHeight, clientHeight }, t);
  assert.equal(bottom.atBottom, true, "En alta inince otomatik takip tekrar açılmalı");

  // 5. Wheel olmadan sadece scrollbar sürükleyerek 5px yukarı çıkma -> anında çözülmeli
  t += 50;
  scrollTop -= 5;
  const dragUp = onContainerScroll(latch, { scrollTop, scrollHeight, clientHeight }, t);
  assert.equal(dragUp.atBottom, false, "Scrollbar ile 5px yukarı sürükleme anında kilidi çözmeli");

  // 6. Kilit süresi (UPWARD_LOCK_MS) dolmadan 2px aşağı titreme tekrar yapıştırmamalı
  scrollTop += 2;
  const jitter = onContainerScroll(latch, { scrollTop, scrollHeight, clientHeight }, t + UPWARD_LOCK_MS - 50);
  assert.equal(jitter.atBottom, false, "Yukarı kilit penceresinde küçük titreme tekrar yapıştırmamalı");

  // 7. "Aşağı in" butonu -> anında yapışmalı
  scrollTop = scrollHeight - clientHeight;
  onProgrammaticScrollToBottom(latch, scrollTop);
  assert.equal(latch.atBottom, true);
  assert.equal(onContentGrowth(latch, { scrollTop, scrollHeight: scrollHeight + 50, clientHeight }).shouldScrollToBottom, true);
});
