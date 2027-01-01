// Görüntüleyicilerin çalışırken istediği yan dosyalar: PDF ve Draco çözücüleri. İnternetten değil, uygulamanın içinden gelir.
// Sürüm klasör adındadır; /assets altı bir yıl önbellekte kaldığı için yeni sürüm yeni adres ister.
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";

const root = path.dirname(createRequire(import.meta.url).resolve("vite/package.json")).replace(/vite$/, "");
const read = (p, enc) => fs.readFileSync(path.join(root, p), enc);
const version = (name) => JSON.parse(read(`${name}/package.json`, "utf8")).version;

function dracoWorker() {
  const src = read("three/examples/jsm/loaders/DRACOLoader.js", "utf8");
  const at = src.indexOf("function DRACOWorker() {");
  if (at < 0) throw new Error("DRACOLoader değişmiş: DRACOWorker bulunamadı");
  const body = src.slice(src.indexOf("{", at) + 1, src.indexOf("\n}", at));
  return `${read("three/examples/jsm/libs/draco/gltf/draco_wasm_wrapper.js", "utf8")}\n${body}\n`;
}

export function mediaAssets() {
  const pdf = `assets/pdfjs-${version("pdfjs-dist")}`;
  const draco = `assets/draco-${version("three")}`;
  const files = () => ({
    ...Object.fromEntries(["openjpeg.wasm", "jbig2.wasm", "qcms_bg.wasm"].map((f) => [`${pdf}/${f}`, read(`pdfjs-dist/wasm/${f}`)])),
    [`${draco}/draco_decoder.wasm`]: read("three/examples/jsm/libs/draco/gltf/draco_decoder.wasm"),
    [`${draco}/worker.js`]: dracoWorker(),
  });
  return {
    name: "minus-media",
    enforce: "pre", // Vite dosya adreslerini toplamadan önce
    config: () => ({ define: { __PDF_WASM__: JSON.stringify(`/${pdf}/`), __DRACO__: JSON.stringify(`/${draco}`) } }),
    transform(code, id) {
      // KaTeX her yazı tipini üç biçimde verir; WebView2 yalnız woff2 ister.
      if (/katex(\.min)?\.css/.test(id)) return { code: code.replace(/,url\([^)]*\.(?:woff|ttf)\)\s*format\("[^"]+"\)/g, ""), map: null };
      // Çözücü aşağıda kendi adresinden verilir; yükleyicinin beş kopyası pakete girmesin.
      if (/DRACOLoader\.js/.test(id)) return { code: code.replace(/new URL\(\s*'[^']+',\s*import\.meta\.url\s*\)\.toString\(\)/g, '""'), map: null };
      return null;
    },
    generateBundle() {
      for (const [fileName, source] of Object.entries(files())) this.emitFile({ type: "asset", fileName, source });
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const hit = files()[String(req.url).split("?")[0].slice(1)];
        if (!hit) return next();
        res.setHeader("Content-Type", req.url.includes(".wasm") ? "application/wasm" : "text/javascript");
        res.end(hit);
        return undefined;
      });
    },
  };
}
