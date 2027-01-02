const SRCDOC_CSP_META =
  '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'unsafe-inline\'; style-src \'unsafe-inline\'; img-src data: blob:; font-src data:; connect-src \'none\';">';

export function injectSrcDocCsp(html) {
  const raw = String(html || "");
  if (!raw.trim()) return "";
  if (/<head(\s[^>]*)?>/i.test(raw)) {
    return raw.replace(/<head(\s[^>]*)?>/i, (m) => `${m}\n${SRCDOC_CSP_META}`);
  }
  if (/<html(\s[^>]*)?>/i.test(raw)) {
    return raw.replace(/<html(\s[^>]*)?>/i, (m) => `${m}\n<head>${SRCDOC_CSP_META}</head>`);
  }
  return `<!doctype html><html><head><meta charset="utf-8">${SRCDOC_CSP_META}</head><body>${raw}</body></html>`;
}

export function markdownUrlTransform(url, key) {
  const s = String(url || "").trim();
  if (!s) return "";
  // Decode control chars / whitespace obfuscation check
  const compact = s.replace(/[\p{Cc}\s]+/gu, "").toLowerCase();
  if (/^(javascript|vbscript|file):/.test(compact)) return "";
  // Yerel resim ve medya yolu (`C:\…\a.png`) bağlantı olarak açılmaz; yalnız kart bileşeni sunucunun denetimli ucundan okur.
  if (/^[a-zA-Z]:(?:[\\/]|%5c|%2f)/i.test(s)) return key === "src" ? s : "";

  if (key === "src" || key === "href") {
    if (/^https?:/i.test(compact)) return s;
    if (key === "href" && /^mailto:/i.test(compact)) return s;
    if (key === "src" && /^data:image\/(png|jpeg|jpg|gif|webp);base64,/i.test(compact)) return s;
    if (s.startsWith("#") || (s.startsWith("/") && !s.startsWith("//"))) return s;
    // Relative path without scheme (e.g. "assets/img.png")
    if (!/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(compact) && !s.startsWith("//")) return s;
    return "";
  }
  if (/^(javascript|vbscript|data|file):/i.test(compact)) return "";
  return s;
}

export function sanitizeMermaidSvg(rawSvg) {
  const s = String(rawSvg || "");
  if (!s) return "";
  if (typeof DOMParser !== "undefined") {
    try {
      const doc = new DOMParser().parseFromString(s, "image/svg+xml");
      const root = doc.documentElement;
      if (root && root.nodeName.toLowerCase() === "svg") {
        const forbidden = root.querySelectorAll("script, iframe, object, embed, link[rel='import']");
        forbidden.forEach((el) => el.remove());
        const all = root.querySelectorAll("*");
        for (const el of [root, ...all]) {
          for (const attr of Array.from(el.attributes)) {
            const name = attr.name.toLowerCase();
            const val = String(attr.value || "").trim().toLowerCase();
            if (name.startsWith("on")) {
              el.removeAttribute(attr.name);
            } else if (/^(href|xlink:href|src)$/.test(name) && !/^(#|data:image\/)/.test(val) && !/^a$/i.test(el.localName)) {
              // Dış resim ve yazı tipi kendiliğinden inmez; adres sohbetteki bilgiyi dışarı taşıyabilir.
              el.removeAttribute(attr.name);
            } else if (/url\(\s*['"]?\s*(?!['"]?(?:#|data:))/.test(val) && name !== "d") {
              el.removeAttribute(attr.name);
            } else if (
              (name === "href" || name === "xlink:href" || name === "src" || name === "action") &&
              /^(javascript|vbscript|data:text\/html)/i.test(val.replace(/\s+/g, ""))
            ) {
              el.removeAttribute(attr.name);
            }
          }
        }
        for (const st of root.querySelectorAll("style")) st.textContent = st.textContent.replace(/@import[^;]*;?/gi, "").replace(/url\(\s*['"]?\s*(?!#|data:)[^)]*\)/gi, "none");
        return new XMLSerializer().serializeToString(root);
      }
    } catch {}
  }
  return s
    .replace(/<script[\s\S]*?>[\s\S]*?<\/script>/gi, "")
    .replace(/\son[a-z]+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "")
    .replace(/(href|xlink:href)\s*=\s*(['"])\s*javascript:[^'"]*\2/gi, "$1=$2#$2");
}

/**
 * Yazılan SVG'yi resme çevirir: `{ src, width, height }`, bozuksa `null`. Resim olarak açılan SVG'de betik çalışmaz,
 * dışarıdan hiçbir şey inmez.
 */
export function svgImage(text) {
  const from = String(text || "").indexOf("<svg");
  if (from < 0) return null;
  const doc = new DOMParser().parseFromString(String(text).slice(from).replace(/^<svg(?![^>]*\sxmlns=)/, '<svg xmlns="http://www.w3.org/2000/svg"').replace(/^<svg(?=[^>]*>)(?![^>]*xmlns:xlink)/, '<svg xmlns:xlink="http://www.w3.org/1999/xlink"'), "image/svg+xml");
  const svg = doc.documentElement;
  if (svg.localName !== "svg" || doc.getElementsByTagName("parsererror").length) return null;
  const px = (name) => (/^[\d.]+(px)?$/.test(svg.getAttribute(name) || "") ? parseFloat(svg.getAttribute(name)) : 0);
  const view = (svg.getAttribute("viewBox") || "").trim().split(/[\s,]+/).map(Number);
  let width = px("width") || view[2] || 300;
  let height = px("height") || (view[2] && view[3] ? (width * view[3]) / view[2] : 150);
  if (!view[2]) svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
  // Simge boyunda yazılmış çizim okunur boya gelir.
  const grow = Math.max(1, Math.min(4, 240 / Math.max(width, height)));
  width = Math.round(width * grow);
  height = Math.round(height * grow);
  svg.setAttribute("width", String(width));
  svg.setAttribute("height", String(height));
  return { src: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(svg))}`, width, height };
}
