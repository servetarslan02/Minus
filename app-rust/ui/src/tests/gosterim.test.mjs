// Modelin yazdığı Markdown'ın sohbette ne olarak çizildiği. Çoğu, yerel modellerin gerçekte yaptığı yazım hatalarını sınar.
import test from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { readFileSync } from "node:fs";
import { transformSync } from "rolldown/experimental";

registerHooks({
  load: (url, context, next) =>
    url.endsWith(".jsx")
      ? { shortCircuit: true, format: "module", source: transformSync(url, readFileSync(new URL(url), "utf8"), { lang: "jsx", jsx: { runtime: "automatic" } }).code }
      : url.endsWith(".css") ? { shortCircuit: true, format: "module", source: "" } : next(url, context),
});
const React = await import("react");
const { renderToStaticMarkup } = await import("react-dom/server");
const { prerender } = await import("react-dom/static");
const { default: MarkdownBlock } = await import("../components/markdown/MarkdownBlock.jsx");

const el = (content) => React.createElement(MarkdownBlock, { content, theme: "dark" });
const html = (content) => renderToStaticMarkup(el(content));
/** Gerektiğinde inen parçaları da bekler. */
async function full(content) {
  const errors = [];
  const out = await new Response((await prerender(el(content), { onError: (e) => void errors.push(e.stack) })).prelude).text();
  assert.deepEqual(errors, []);
  return out;
}
const count = (text, part) => text.split(part).length - 1;
const text = (h) => h.replace(/<[^>]+>/g, " ").replace(/&quot;/g, '"').replace(/&#x27;/g, "'").replace(/\s+/g, " ").trim();

test("yerel dosya, yolunda boşluk ve Türkçe harf olsa da ham yazı olarak kalmaz", async () => {
  const cases = [
    "![Gün batımı](C:\\Users\\Ayşe Yılmaz\\gün batımı.png)",
    "![Gün batımı](<C:\\Users\\Ayşe Yılmaz\\gün batımı.png>)",
    "![Gün batımı](C:/Users/Ayşe Yılmaz/gün batımı.png)",
    "![Gün batımı](file:///C:/Users/Ay%C5%9Fe%20Y%C4%B1lmaz/g%C3%BCn%20bat%C4%B1m%C4%B1.png)",
    "![Gün batımı](gün batımı.png)",
  ];
  for (const md of cases) {
    const out = html(md);
    assert.ok(!out.includes("!["), `${md}\n${out}`);
    assert.match(out, /class="media-(figure|wait|picture)/, md);
  }
});

test("her uzantı kendi görüntüleyicisini açar", async () => {
  const want = { "a.mp3": "inline-audio-card", "a.opus": "inline-audio-card", "a.mp4": "inline-video-card", "a.mkv": "inline-video-card", "a.pdf": "inline-pdf-card", "a.glb": "model-3d-viewer", "a.ply": "model-3d-viewer", "a.csv": "data-table-card", "a.docx": "office-card", "a.xlsx": "office-card", "a.py": "text-card", "a.zzz": "file-card" };
  for (const [file, id] of Object.entries(want)) assert.ok((await full(`![Dosya](${file})`)).includes(`data-testid="${id}"`), file);
});

test("yan yana yazılan resimler galeri olur, arada yazı varsa olmaz", () => {
  assert.match(html("![a](a.png) ![b](b.png)"), /class="media-gallery" data-count="2"/);
  assert.match(html("![a](a.png)\n![b](b.png)\n![c](c.png)"), /data-count="3"/);
  assert.ok(!html("![a](a.png) ve ![b](b.png)").includes("media-gallery"));
  assert.ok(!html("![a](a.png) ![ses](b.mp3)").includes("media-gallery"));
});

test("önce ve sonra karşılaştırması dört yazımı da kabul eder", () => {
  const rows = [["![Önce](a.png)", "![Sonra](b.png)"], ["Önce: a.png", "Sonra: b.png"], ["C:\\r\\a.png | Önce", "C:\\r\\b.png | Sonra"], ["a.png", "b.png"]];
  for (const r of rows) {
    const out = html("```compare\n" + r.join("\n") + "\n```");
    assert.ok(!out.includes("code-card"), r.join());
  }
  assert.ok(html("```compare\nmerhaba\n```").includes("merhaba"), "okunamayan blok kaybolmaz");
});

test("uzak resim düğmeye basılmadan istenmez", () => {
  const out = html("![Logo](https://ornek.dev/iz.png?kim=ben)");
  assert.ok(!/<img/.test(out));
  assert.ok(out.includes("ornek.dev") && out.includes("Resmi yükle"));
});

test("HTML bloğu kod olarak açılır, kendiliğinden çalışmaz", () => {
  const out = html("```html\n<script>alert(1)</script>\n```");
  assert.ok(!out.includes("<iframe") && !out.includes("<script"));
  assert.ok(out.includes("Çalıştır"));
});

test("yazılırken yarım blok hata göstermez, bitince çizilir", async () => {
  const src = "```chart\nbar: Satış\nAy,Adet\nOca,120\nŞub,135\n```";
  for (let n = 10; n < src.length - 1; n += 3) {
    const out = html(src.slice(0, n));
    assert.ok(!out.includes('role="alert"'), src.slice(0, n));
  }
  const done = await full(src);
  assert.ok(text(done).includes("Satış"));
  assert.ok(!done.includes('role="alert"'));
});

test("bozuk grafik nedenini söyler ve yazılan veri kaybolmaz", async () => {
  const out = await full("```chart\nradar: Güç\nAy,Adet\nOca,120\n```");
  assert.ok(text(out).includes("radar") && text(out).includes("scatter") && text(out).includes("Oca"), text(out));
});

test("formül dolar işaretli fiyatla karışmaz", async () => {
  assert.ok(!html("Bu $5, öteki $10 tutar.").includes("math"));
  assert.ok(html("Hız $v = \\frac{d}{t}$ olur.").includes("math"));
  assert.ok(html("\\[ E = mc^2 \\]").includes("math"));
  assert.ok((await full("$$\n\\frac{1}{2}\n$$")).includes("\\frac{1}{2}"), "KaTeX inene kadar kaynak görünür");
});

test("paragrafın içinde geçen kart geçersiz HTML üretmez", () => {
  const out = html("Ses burada: ![kayıt](a.mp3) ve devam.");
  assert.ok(!/<p>[^]*<(div|section|figure)/.test(out), out.slice(0, 300));
});

test("metindeki yerel bağlantı düğme olur, web bağlantısı yeni pencerede açılır", () => {
  assert.match(html("[rapor](C:\\işler\\yıllık rapor.pdf)"), /<button[^>]*class="file-link"/);
  assert.match(html("[site](https://ornek.dev)"), /target="_blank" rel="noopener noreferrer"/);
  assert.ok(!html("[x](javascript:alert(1))").includes("javascript:"));
});

test("aynı yanıtta çok sayıda içerik tek tek çizilir", () => {
  const md = Array.from({ length: 40 }, (_, i) => `![Ses ${i}](ses${i}.mp3)`).join("\n\n");
  assert.equal(count(html(md), 'data-testid="inline-audio-card"'), 40);
});

test("modele öğretilen her yazım gerçekten çizilir", async () => {
  const skill = readFileSync(new URL("../../../../data/beceriler/gosterim/SKILL.md", import.meta.url), "utf8");
  const blocks = [...skill.matchAll(/^```(chart|compare)\n([^]*?)\n```$/gm)];
  assert.ok(blocks.length >= 3);
  for (const [block] of blocks) {
    const out = await full(block);
    assert.ok(!out.includes('role="alert"') && !out.includes('data-testid="code-card"'), block);
  }
});

test("gerçekçi isteklere yazılan yanıtlar doğru türde çizilir", async () => {
  const answers = [
    ["satışları grafikle göster", "Satışlar şubatta arttı.\n\n```chart\nbar: Aylık satış\nAy,Satış\nOcak,120\nŞubat,135\n```", "chart-card"],
    ["satışları grafikle göster (JSON yazan model)", '```chart\n{"type":"line","data":{"labels":["Oca","Şub"],"datasets":[{"label":"Satış","data":[120,135]}]}}\n```', "chart-card"],
    ["satışları grafikle göster (Markdown tablosu yazan model)", "```chart\ntype: bar\ntitle: Satış\n| Ay | Satış |\n|---|---|\n| Oca | 120 |\n| Şub | 135 |\n```", "chart-card"],
    ["bu modeli aç", "![Heykel](C:\\Minus\\calismalar\\sohbetler\\a1\\medya\\heykel son.glb)", "model-3d-viewer"],
    ["iki görseli yan yana koy", "![Eski](medya/eski hali.png) ![Yeni](medya/yeni hali.png)", "media-gallery"],
    ["öncesi sonrası karşılaştır", "```compare\nÖnce: medya/once.png\nSonra: medya/sonra.png\n```", "image-compare"],
    ["kaydı dinlet", "İşte kayıt:\n\n- ![Ses kaydı](medya/ses kaydı.mp3)", "inline-audio-card"],
    ["raporu aç", "[yıllık rapor](C:\\Minus\\yıllık rapor.pdf)", "file-link"],
    ["akışı çiz", "```mermaid\nflowchart LR\nA-->B\n```", "Diyagram"],
  ];
  for (const [ask, answer, want] of answers) {
    const out = want === "Diyagram" ? html(answer) : await full(answer); // diyagram belge ister, burada yalnız türü sınanır
    assert.ok(out.includes(want), `${ask}\n${out.slice(0, 400)}`);
    assert.ok(!out.includes('role="alert"'), ask);
  }
});
