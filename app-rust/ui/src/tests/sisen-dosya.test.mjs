// Küçük ama açılınca şişen dosyalar: bellek dosyanın söylediğine göre değil, sınıra göre harcanır.
import test from "node:test";
import assert from "node:assert/strict";
import JSZip from "jszip";

class El {
  constructor(tag) { Object.assign(this, { localName: tag.split(":").pop(), attrs: {}, children: [], txt: "" }); }
  getAttribute(n) { return this.attrs[n] ?? null; }
  getAttributeNS(_, n) { return this.attrs[`r:${n}`] ?? null; }
  getElementsByTagNameNS(_, n) { const out = []; const go = (e) => { for (const c of e.children) { if (c.localName === n) out.push(c); go(c); } }; go(this); return out; }
  getElementsByTagName(n) { return this.getElementsByTagNameNS("*", n); }
  get textContent() { return this.txt + this.children.map((c) => c.textContent).join(""); }
}
// Node'da tarayıcının XML okuyucusu yok; bu, okuyucunun kullandığı kadarını yapar.
globalThis.DOMParser = class {
  parseFromString(s) {
    const st = [new El("#doc")];
    for (const m of s.matchAll(/<([/?]?)([\w:#]+)([^>]*?)(\/?)>([^<]*)/g)) {
      if (m[1] === "?") continue;
      if (m[1] === "/") { st.pop(); continue; }
      const e = new El(m[2]);
      for (const a of m[3].matchAll(/([\w:]+)="([^"]*)"/g)) e.attrs[a[1]] = a[2];
      e.parentNode = st.at(-1);
      st.at(-1).children.push(e);
      if (!m[4]) { st.push(e); e.txt = m[5]; }
    }
    return st[0];
  }
};
const { readWorkbook } = await import("../utils/files/office.js");
const { checkZip } = await import("../utils/files/unzip.js");
const { checkFbx, checkGltf } = await import("../utils/engine/modelCheck.js");
const { copyFolds, isClosed, setClosed } = await import("../utils/chat/folds.js");

const pack = async (files) => {
  const z = new JSZip();
  for (const [name, text] of Object.entries(files)) z.file(name, text);
  return z.generateAsync({ type: "uint8array", compression: "DEFLATE" });
};
const book = (sheet, shared) => pack({
  "xl/workbook.xml": '<workbook><sheets><sheet name="S" r:id="r1"/></sheets></workbook>',
  "xl/_rels/workbook.xml.rels": '<Relationships><Relationship Id="r1" Target="worksheets/sheet1.xml"/></Relationships>',
  "xl/worksheets/sheet1.xml": sheet,
  ...(shared && { "xl/sharedStrings.xml": shared }),
});
/** Zip'in iki yerinde yazan gerçek boyutu küçültür. */
function lie(data, real) {
  const out = Buffer.from(data);
  const mark = Buffer.alloc(4);
  mark.writeUInt32LE(real);
  for (let i = out.indexOf(mark); i >= 0; i = out.indexOf(mark, i + 4)) out.writeUInt32LE(1000, i);
  return out;
}

test("büyük sayfa parça parça, eksiksiz ve sırasıyla okunur", async () => {
  const rows = Array.from({ length: 30_000 }, (_, i) => `<x:row r="${i + 1}"><x:c r="A${i + 1}" t="s"><x:v>${i % 2}</x:v></x:c><x:c r="C${i + 1}"><x:v>${i}</x:v></x:c></x:row>`).join("");
  const data = await book(`<?xml version="1.0"?><x:worksheet xmlns:x="a>b"><x:cols><x:col/></x:cols><x:sheetData>${rows}<x:row r="9"/></x:sheetData><x:mergeCells/></x:worksheet>`, "<sst><si><t>ğüş</t></si><si><r><t>İ</t></r><rPh><t>yok</t></rPh><r><t>ı</t></r></si></sst>");
  const { table, more } = (await readWorkbook(data)).sheets[0];
  assert.equal(more, "");
  assert.equal(table.rows.length, 29_999);
  assert.deepEqual([table.rows[0], table.rows[29_998]], [["İı", "", "1"], ["İı", "", "29999"]]);
});

test("uzak sütundaki tek hücre satırları şişirmez ve kullanıcıya söylenir", async () => {
  const rows = Array.from({ length: 20_000 }, (_, i) => `<row><c r="A${i + 1}"><v>1</v></c><c r="XFD${i + 1}"><v>1</v></c></row>`).join("");
  const { table, more } = (await readWorkbook(await book(`<worksheet><sheetData>${rows}</sheetData></worksheet>`))).sheets[0];
  assert.equal(table.rows.length, 19_999);
  assert.ok(table.rows.every((r) => r.length === 1));
  assert.match(more, /500 sütun/);
});

test("boyutunu küçük yazan zip sınırda durur, yarım sayfa bozuk sayılır", async () => {
  const big = `<w:document>${"<w:p></w:p>".repeat(5_000_000)}</w:document>`;
  const data = lie(await pack({ "word/document.xml": big }), big.length);
  await assert.rejects(checkZip(data), /çok büyüyor/);
  await assert.rejects(readWorkbook(lie(await book(`<worksheet><sheetData><row><c t="inlineStr"><t>${" ".repeat(60e6)}`), 60e6 + 54)), /çok büyüyor/);
  await assert.rejects(readWorkbook(await book("<worksheet><sheetData><row><c><v>1</v></c></row><row>")), /bozuk/);
  await checkZip(await pack({ "word/document.xml": "<w:document/>" }));
});

test("3B dosyasının yazdığı sayıya inanılmaz", () => {
  const gltf = (o) => JSON.stringify({ asset: { version: "2.0" }, ...o });
  const dots = (count, extra) => ({ accessors: [{ componentType: 5126, type: "VEC3", count, ...extra }] });
  assert.throws(() => checkGltf(gltf(dots(300_000_000))), /çok büyüyor/);
  assert.throws(() => checkGltf(gltf({ bufferViews: [{ extensions: { EXT_meshopt_compression: { count: 1e8, byteStride: 16, byteLength: 90 } } }] })), /çok büyüyor/);
  checkGltf(gltf(dots(300_000_000, { bufferView: 0 }))); // verisi olan diziyi yükleyici gerçek boyla karşılaştırır
  checkGltf(gltf(dots(50_000)));
  checkGltf("bozuk");
  const fbx = (length) => {
    const b = new ArrayBuffer(27 + 13 + 1 + 1 + 12 + 20);
    const v = new DataView(b);
    new Uint8Array(b).set(new TextEncoder().encode("Kaydara FBX Binary  \0"));
    v.setUint32(23, 7400, true);
    v.setUint32(27, b.byteLength, true);
    v.setUint32(31, 1, true);
    v.setUint8(39, 1);
    v.setUint8(41, "d".charCodeAt(0));
    v.setUint32(42, length, true);
    v.setUint32(46, 1, true);
    v.setUint32(50, 20, true);
    return b;
  };
  assert.throws(() => checkFbx(fbx(200_000_000)), /çok büyüyor/);
  checkFbx(fbx(10));
});

test("dallanan sohbette kapalı kartlar kapalı kalır", () => {
  const store = {};
  globalThis.localStorage = { getItem: (k) => store[k] ?? null, setItem: (k, v) => (store[k] = v) };
  setClosed("eski:2:abc", true);
  setClosed("eski2:2:abc", true);
  copyFolds("eski", "yeni");
  assert.deepEqual(["eski:2:abc", "yeni:2:abc", "yeni2:2:abc"].map(isClosed), [true, true, false]);
});

test("boş sayfası olan Excel açılır", async () => {
  assert.deepEqual((await readWorkbook(await book("<worksheet><sheetData/></worksheet>"))).sheets[0].table.rows, []);
  await assert.rejects(readWorkbook(await book("<worksheet><sheetData><row>")), /yarım yazılmış/);
});

test("parolalı dosyaya bozuk denmez", async () => {
  const { readFileSync } = await import("node:fs");
  const data = readFileSync(new URL("../../../crates/rag/testdata/parolali.xlsx", import.meta.url));
  await assert.rejects(readWorkbook(data), /parola istiyor/);
});
