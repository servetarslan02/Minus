// Word madde işaretlerini ve simgeleri Symbol ile Wingdings yazı tiplerinin özel kodlarıyla (U+F0xx)
// saklar. O yazı tipi yoksa ya da kodu çizmezse kutu görünür; burada gerçek Unicode karşılığına çevrilir.
const SYMBOL = {};
const fill = (to, from, chars) => [...chars].forEach((c, i) => { if (c !== "\0") to[from + i] = c; });
fill(SYMBOL, 0x20, " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼");
fill(SYMBOL, 0xa0, "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊〈®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\0〉∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭");

const WINGDINGS = { 0x20: " ", 0x21: "✏", 0x22: "✂", 0x28: "☎", 0x2a: "✉", 0x45: "☜", 0x46: "☞", 0x4a: "☺", 0x4c: "☹", 0x9e: "·", 0x9f: "•", 0xa1: "○", 0xa4: "◉", 0xa7: "▪", 0xa8: "◻", 0xab: "★", 0xd8: "➢", 0xe8: "➔", 0xf0: "⇨", 0xfb: "✗", 0xfc: "✔", 0xfd: "☒", 0xfe: "☑" };
fill(WINGDINGS, 0x6c, "●❍■□❐❑❒⬧⧫◆❖⬥");
fill(WINGDINGS, 0x80, "⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿");
fill(WINGDINGS, 0xdf, "←→↑↓↖↗↙↘");

const PRIVATE = /[\uf020-\uf0ff]/;
const tableFor = (font) => (/wingdings\s*[23]|webdings/i.test(font) ? null : /wingdings/i.test(font) ? WINGDINGS : /symbol/i.test(font) ? SYMBOL : null);

/** Metni çevirir; yazı tipinin karşılığı bilinmeyen bir işaret varsa null döner ve yazı tipine bırakılır. */
export function plainSymbols(text, font = "") {
  const table = tableFor(font) || (font ? null : SYMBOL);
  if (!table) return null;
  let out = "";
  for (const c of String(text)) {
    const code = c.charCodeAt(0);
    const plain = table[code >= 0xf020 && code <= 0xf0ff ? code - 0xf000 : code];
    if (plain === undefined) return null;
    out += plain;
  }
  return out;
}

/** Numaralama stilindeki işaretleri çevirir; işaret artık belgenin kendi yazı tipiyle çizilir. */
export function plainBulletCss(css) {
  return String(css).replace(/\{[^{}]*\}/g, (rule) => {
    if (!PRIVATE.test(rule)) return rule;
    const font = /font-family:\s*([^;}]*)/i.exec(rule)?.[1] || "";
    let all = true;
    const next = rule.replace(/[\uf020-\uf0ff]/g, (c) => {
      const plain = plainSymbols(c, font);
      if (plain === null) all = false;
      return plain ?? c;
    });
    return all ? next.replace(/font-family:[^;}]*;?/gi, "") : rule;
  });
}

/** Çizilen sayfadaki simgeleri çevirir. */
export function plainSymbolsIn(page) {
  const walk = page.ownerDocument.createTreeWalker(page, 4);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const span = n.parentElement;
    const font = span?.style?.fontFamily || "";
    if (!tableFor(font) && !(PRIVATE.test(n.data) && !font)) continue;
    const plain = plainSymbols(n.data, font);
    if (plain === null) continue;
    n.data = plain;
    span.style.fontFamily = "";
  }
}
