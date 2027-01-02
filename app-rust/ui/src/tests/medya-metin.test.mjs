// Modelin yazdığı dosya yolu, formül ve kod bloklarının okunması.
import test from "node:test";
import assert from "node:assert/strict";
import { localLinkPath, prepareMarkdown } from "../utils/chat/markdownPrep.js";
import { decodePath, detectMediaKind, formatBytes, formatTime, keepInside, localMediaUrl, wavePeaks, zoomAt } from "../utils/files/media.js";

const one = (s) => prepareMarkdown(s).blocks.join("\n\n").trim();
const shown = (s) => decodePath(/!\[[^\]]*\]\(([^)]+)\)/.exec(one(s))?.[1] || "");

test("Windows yolu boşluk, parantez, alt çizgi ve Türkçe harfle bozulmaz", () => {
  for (const path of ["C:\\Belgeler\\gün batımı.png", "C:\\x\\foto (1).png", "C:\\x\\_taslak\\a.png", "C:\\x\\[2026] şık.glb", "D:/çıktı/a b.mp4"]) {
    assert.equal(shown(`![Resim](${path})`), path.replace(/\\/g, "/"), path);
    assert.equal(shown(`![Resim](<${path}>)`), path.replace(/\\/g, "/"), path);
  }
  assert.equal(shown('![a](C:\\x\\b c.png "başlık")'), "C:/x/b c.png");
  assert.equal(shown("![a](C:/x/g%C3%BCn%20bat%C4%B1m%C4%B1.png)"), "C:/x/gün batımı.png");
  assert.equal(shown("![a](file:///C:/x/a.png)"), "C:/x/a.png");
  assert.equal(shown("![a](medya\\grafik son.png)"), "medya/grafik son.png");
});

test("küçük yazım kaymaları yine gösterir", () => {
  assert.equal(shown("![a] (C:\\x\\a.png)"), "C:/x/a.png");
  assert.equal(shown('<img src="C:\\x\\a b.png" alt="Kedi" width="200">'), "C:/x/a b.png");
  assert.equal(shown('<video src="C:\\x\\f.mp4" controls></video>'), "C:/x/f.mp4");
  assert.equal(one("![iki](C:\\a b.png) ve ![üç](C:\\c d.png)"), "![iki](C:/a%20b.png) ve ![üç](C:/c%20d.png)");
});

test("yerel dosya bağlantısı tıklanabilir, uzak bağlantı olduğu gibi kalır", () => {
  const link = (s) => localLinkPath(/\]\(([^)]+)\)/.exec(one(s))?.[1]);
  assert.equal(link("[rapor](C:\\x\\yıllık rapor.pdf)"), "C:/x/yıllık rapor.pdf");
  assert.equal(link("C:\\x\\yıllık rapor.pdf"), "C:/x/yıllık rapor.pdf");
  for (const same of ["[site](https://a.dev/b.png)", "[bölüm](#kisim.md)", "![u](https://a.dev/b c.png)", "Dosya C:\\x\\a.png yazıldı.", "[a](/api/x.png)"]) assert.equal(one(same), same);
});

test("koda dokunulmaz", () => {
  const code = "```md\n![a](C:\\x\\a b.png) $x$ \\(y\\)\n```";
  assert.equal(one(code), code);
  const inline = "Yaz: `![a](C:\\x\\a b.png)` ve ``$x$``";
  assert.equal(one(inline), inline);
  assert.equal(one("````\n```\n$a$\n```\n````"), "````\n```\n$a$\n```\n````");
});

test("formül yazımlarının hepsi tanınır, para tutarı formül sanılmaz", () => {
  assert.equal(one("Hız $v = d/t$ olur"), "Hız $$v = d/t$$ olur");
  assert.equal(one("Hız \\(v_1\\) olur"), "Hız $$v_1$$ olur");
  assert.match(one("\\[ E = mc^2 \\]"), /^\$\$\nE = mc\^2\n\$\$$/);
  assert.match(one("$$a+b$$"), /^\$\$\na\+b\n\$\$$/);
  for (const money of ["$5 ile $10 arası", "Fiyat $5, sonra $7 oldu", "PATH=$HOME/$USER", "\\$5 ve \\$6"]) assert.equal(one(money), money);
});

test("yazım sürerken biten parçalar değişmez", () => {
  const full = "# Başlık\n\nİlk paragraf.\n\n- a\n- b\n\n  devam\n\n1. x\n\n2. y\n\nSon.\n\n```js\na\n\nb\n```\n\n$$\nx\n\ny\n$$\n\nBitti.";
  const { blocks, open } = prepareMarkdown(full);
  assert.equal(open, false);
  assert.deepEqual(blocks.slice(0, 3), ["# Başlık", "İlk paragraf.", "- a\n- b\n\n  devam\n\n1. x\n\n2. y"]);
  assert.deepEqual(blocks.slice(4), ["```js\na\n\nb\n```", "$$\nx\n\ny\n$$", "Bitti."]);
  for (let i = 1; i < full.length; i += 1) {
    if (/\n\d+\.?$/.test(full.slice(0, i))) continue; // "1." henüz madde mi belli değil
    const part = prepareMarkdown(full.slice(0, i)).blocks;
    assert.deepEqual(part.slice(0, -1), blocks.slice(0, part.length - 1), `${i}. harf`);
  }
  assert.equal(prepareMarkdown("a\n\n```svg\n<svg>").open, true);
  assert.equal(prepareMarkdown("a[^1]\n\nb\n\n[^1]: not").blocks.length, 1);
});

test("tür, adres ve ölçüler", () => {
  assert.deepEqual(detectMediaKind("C:\\x\\Rapor #2.PDF"), { kind: "pdf", ext: "pdf" });
  assert.equal(detectMediaKind("C:\\x\\a.exe").kind, "unknown");
  const u = new URL(localMediaUrl("C:/x/a&b #1.png", "image", { sid: "s-1", info: true }), "http://x");
  assert.deepEqual([u.pathname, u.searchParams.get("path"), u.searchParams.get("sid"), u.searchParams.get("info")], ["/api/local-image", "C:/x/a&b #1.png", "s-1", "1"]);
  assert.deepEqual([formatBytes(900), formatBytes(1536), formatBytes(5 * 1024 ** 3), formatBytes(NaN)], ["900 bayt", "1,5 KB", "5 GB", ""]);
  assert.deepEqual([formatTime(62.9), formatTime(3725), formatTime(Infinity)], ["1:02", "1:02:05", "0:00"]);
  const peaks = wavePeaks([Float32Array.from({ length: 1000 }, (_, i) => (i < 500 ? 0.1 : 0.5))], 10);
  assert.ok(Math.abs(peaks[0] - 0.2) < 1e-6 && peaks[9] === 1);
  const v = zoomAt({ scale: 1, x: 0, y: 0 }, 2, 100, 0);
  assert.deepEqual(v, { scale: 2, x: -100, y: 0 });
  assert.deepEqual(zoomAt(v, 0.1), { scale: 1, x: 0, y: 0 });
  assert.equal(keepInside({ scale: 2, x: -900, y: 50 }, { w: 400, h: 400 }, { w: 400, h: 100 }).x, -200);
});

test("3B dosyanın içine gömülü doku ve veri, içerik politikasının kapattığı fetch(data:/blob:) ile okunmaz", async () => {
  const { readFileSync } = await import("node:fs");
  const scene = readFileSync(new URL("../components/media/scene3d.js", import.meta.url), "utf8");
  const page = readFileSync(new URL("../../index.html", import.meta.url), "utf8");
  const connect = /connect-src ([^;]*);/.exec(page)[1];
  assert.ok(!/blob:|data:/.test(connect), "politika gevşetilmedi");
  assert.ok(scene.includes(".register((parser) => insideFiles(parser, manager))"));
  for (const f of ["media/ImageView.jsx", "media/Lightbox.jsx"]) assert.ok(!/fetch\((src|shot\.src)\)/.test(readFileSync(new URL(`../components/${f}`, import.meta.url), "utf8")), f);
});

test("3B sahne yetişemeyen ekran kartında çözünürlüğü iner, rahatlayınca geri çıkar", async () => {
  const { framePace } = await import("../components/media/scene3d.js");
  const pace = framePace(2);
  const run = (gap, n) => Array.from({ length: n }, () => pace.moving(gap)).at(-1);
  assert.equal(run(16, 50), 2);
  assert.equal(run(50, 4), 1.5);
  assert.equal(run(50, 20), 1, "en az yarısı");
  assert.equal(pace.moving(5000), 1, "arka plandan dönüş yavaş kare sayılmaz");
  assert.equal(run(10, 180), 2);
});
