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
            } else if (
              (name === "href" || name === "xlink:href" || name === "src" || name === "action") &&
              /^(javascript|vbscript|data:text\/html)/i.test(val.replace(/\s+/g, ""))
            ) {
              el.removeAttribute(attr.name);
            }
          }
        }
        return new XMLSerializer().serializeToString(root);
      }
    } catch {}
  }
  return s
    .replace(/<script[\s\S]*?>[\s\S]*?<\/script>/gi, "")
    .replace(/\son[a-z]+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "")
    .replace(/(href|xlink:href)\s*=\s*(['"])\s*javascript:[^'"]*\2/gi, "$1=$2#$2");
}
