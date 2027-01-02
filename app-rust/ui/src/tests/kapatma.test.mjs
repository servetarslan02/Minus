// Gösterimlerin tek satıra kapanması ve düğmelerin hatayı saklamaması.
import test from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { readFileSync, readdirSync } from "node:fs";
import { transformSync } from "rolldown/experimental";

const store = new Map();
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => void store.set(k, String(v)) };
registerHooks({
  load: (url, context, next) =>
    url.endsWith(".jsx")
      ? { shortCircuit: true, format: "module", source: transformSync(url, readFileSync(new URL(url), "utf8"), { lang: "jsx", jsx: { runtime: "automatic" } }).code }
      : url.endsWith(".css") ? { shortCircuit: true, format: "module", source: "" } : next(url, context),
});
const React = await import("react");
const { renderToStaticMarkup } = await import("react-dom/server");
const { default: MarkdownBlock } = await import("../components/markdown/MarkdownBlock.jsx");
const { ChatSession, ChatTurn, onThisPc } = await import("../components/media/files.js");
const { foldId, isClosed, setClosed } = await import("../utils/chat/folds.js");
const { opensOutside } = await import("../utils/files/media.js");

const html = (content, chat = "s1", turn = 1) =>
  renderToStaticMarkup(React.createElement(ChatSession.Provider, { value: chat }, React.createElement(ChatTurn.Provider, { value: turn }, React.createElement(MarkdownBlock, { content, theme: "dark" }))));
const src = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

const SHOWN = [
  ["resim", "![Ad](a.png)", "a.png"], ["ses", "![Ad](a.mp3)", "a.mp3"], ["video", "![Ad](a.mp4)", "a.mp4"], ["3B", "![Ad](a.glb)", "a.glb"], ["PDF", "![Ad](a.pdf)", "a.pdf"],
  ["Word", "![Ad](a.docx)", "a.docx"], ["Excel", "![Ad](a.xlsx)", "a.xlsx"], ["PowerPoint", "![Ad](a.pptx)", "a.pptx"], ["tablo", "![Ad](a.csv)", "a.csv"], ["json", "![Ad](a.json)", "a.json"], ["metin", "![Ad](a.py)", "a.py"],
  ["galeri", "![a](a.png) ![b](b.png)", "a.png\nb.png"],
  ...[["compare", "![Önce](a.png)\n![Sonra](b.png)"], ["chart", "bar: Ad\nAy,Adet\nOca,1"], ["mermaid", "flowchart LR\nA-->B"], ["html", "<title>Ad</title>"], ["svg", "<svg viewBox='0 0 1 1'></svg>"], ["csv", "a,b\n1,2"], ["diff", "-a\n+b"], ["python", "print(1)"]].map(([lang, text]) => [lang, `\`\`\`${lang}\n${text}\n\`\`\``, `${lang}\n${text}`]),
];

test("kapatılan her tür, sohbet yeniden açılınca tek satır gelir ve içeriği kurulmaz", () => {
  for (const [name, md, what] of SHOWN) {
    store.clear();
    const draws = name !== "svg"; // açık çizim tarayıcının DOMParser'ını ister
    if (draws) assert.ok(!html(md).includes("media-row"), `${name}: açık gelir`);
    setClosed(foldId("s1", 1, what), true);
    const out = html(md);
    assert.match(out, /data-testid="media-row"[^>]*aria-expanded="false"/, name);
    assert.ok(!/<(img|video|audio|canvas|iframe|table|section)\b/.test(out), `${name}: ${out.slice(0, 300)}`);
    if (!draws) continue;
    assert.ok(!html(md, "s2").includes("media-row"), `${name}: başka sohbet etkilenmez`);
    assert.ok(!html(md, "s1", 2).includes("media-row"), `${name}: aynı dosya sonraki yanıtta açık gelir`);
  }
});

test("kapalı kayıtları sınırlıdır, bozuk kayıt sohbeti bozmaz", () => {
  store.clear();
  for (let i = 0; i < 900; i += 1) setClosed(`k${i}`, true);
  assert.ok(!isClosed("k0") && isClosed("k899"));
  assert.equal(JSON.parse(store.get("minus_media_closed")).length, 800);
  setClosed("k899", false);
  assert.ok(!isClosed("k899"));
  for (const bad of ["{", "5", "null", '{"a":1}']) {
    store.set("minus_media_closed", bad);
    assert.ok(!isClosed("x") && html("![Ad](a.png)"));
  }
});

test("kendi programında açılan türler sunucununkiyle aynıdır ve çalışabilen tür içermez", () => {
  const rust = src("../../../crates/app/src/server/api/media_api.rs");
  const served = [...rust.slice(rust.indexOf("fn media_type"), rust.indexOf("fn opens_outside")).matchAll(/^\s+((?:"[a-z0-9]+"(?: \| )?)+) => \(.*"(\w+)"\),$/gm)].flatMap(([, exts, kind]) => exts.match(/[a-z0-9]+/g).map((ext) => [ext, kind]));
  assert.ok(served.length > 30);
  for (const [ext, kind] of served) assert.equal(opensOutside(`a.${ext}`), !["json", "text"].includes(kind) && ext !== "svg" && ext !== "xlsm", ext);
  for (const ext of ["exe", "bat", "cmd", "ps1", "js", "lnk", "html", "docm", "msi", "py"]) assert.ok(!opensOutside(`a.${ext}`), ext);
});

test("düğmeler başarısızlığı sessizce yutmaz", () => {
  const dir = new URL("../components/media/", import.meta.url);
  const files = [...readdirSync(dir).filter((f) => f.endsWith(".jsx")).map((f) => `../components/media/${f}`), "../components/markdown/MermaidBlock.jsx", "../components/media/Model3DViewer.jsx", "../components/markdown/DataTableCard.jsx"];
  for (const f of files) for (const line of src(f).split("\n")) assert.ok(!/(onClick=\{|onSelect: )\(\) => [^}]*\.catch\(\(\) => \{\}\)/.test(line), `${f}: ${line.trim().slice(0, 120)}`);
});

test("uzaktan bağlanan cihazda bu bilgisayarda pencere açan düğme çıkmaz", () => {
  const was = Object.getOwnPropertyDescriptor(globalThis, "location");
  const at = (hostname) => {
    Object.defineProperty(globalThis, "location", { value: { hostname }, configurable: true });
    return onThisPc();
  };
  assert.deepEqual(["127.0.0.1", "localhost", "[::1]", "192.168.1.20", "minus.example.com", "127.0.0.1.example.com"].map(at), [true, true, true, false, false, false]);
  if (was) Object.defineProperty(globalThis, "location", was);
  else delete globalThis.location;
});
