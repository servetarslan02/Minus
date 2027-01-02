import React, { useEffect, useState } from "react";
import { copyText } from "../../utils/files/clipboard.js";
import { useFlash } from "./files.js";

let katex = null;
let pending = null;
const load = () => (pending ??= Promise.all([import("katex"), import("katex/dist/katex.min.css")]).then(([m]) => (katex = m.default)).catch((e) => {
  pending = null;
  throw e;
}));

/** Formül. KaTeX ilk formülde iner; o ana kadar ve hatalı yazımda kaynağı görünür. Çift tıklayınca kaynağı kopyalanır. */
export default function MathView({ tex, block = false }) {
  const [, redraw] = useState(0);
  const [copied, flash] = useFlash();
  useEffect(() => {
    if (!katex) load().then(() => redraw((n) => n + 1)).catch(() => {});
  }, []);
  const Tag = block ? "div" : "span";
  if (!katex) return <Tag className="math-wait" data-block={block || undefined}>{tex}</Tag>;
  let html = "";
  try {
    html = katex.renderToString(tex, { displayMode: block, throwOnError: true, trust: false, strict: false, maxSize: 20, maxExpand: 500 });
  } catch (e) {
    return <Tag className="math-bad" data-block={block || undefined} title={String(e.message).replace(/^KaTeX parse error:\s*/, "Formül hatası: ")}>{tex}</Tag>;
  }
  return <Tag className={block ? "math-block" : "math-inline"} title={copied ? "Kopyalandı" : "Çift tıkla: LaTeX kaynağını kopyala"} onDoubleClick={() => copyText(tex).then((ok) => ok && flash())} dangerouslySetInnerHTML={{ __html: html }} />;
}
