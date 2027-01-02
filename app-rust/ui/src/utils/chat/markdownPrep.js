// Modelin yazdığı metni Markdown okuyucusundan önce düzeltir: Windows yolları, sık yazım kaymaları ve formüller.
// Kod bloklarına ve satır içi koda dokunulmaz.
import { detectMediaKind } from "../files/media.js";

const LOCAL = /^(?:file:\/{0,3})?(?:[a-zA-Z]:[\\/]|\\\\\?\\)/i;
const FENCE = /^\s*(?:>\s?|[-*+]\s+|\d+[.)]\s+)*(`{3,}|~{3,})(.*)$/;

const isLocal = (s) => LOCAL.test(s);
const shownKind = (s) => detectMediaKind(s).kind !== "unknown";

/** Yolu Markdown adresi olarak bozulmayacak hâle getirir. */
const safeEncode = (raw) => {
  const s = raw.trim().replace(/^file:\/{0,3}/i, "").replace(/^\\\\\?\\/, "");
  let plain = s;
  if (/%[0-9a-f]{2}/i.test(s)) {
    try {
      plain = decodeURIComponent(s);
    } catch {}
  }
  return Array.from(plain.replace(/\\/g, "/"), (c) => (/[a-zA-Z0-9\-_.~:/]/.test(c) ? c : encodeURIComponent(c).replace(/[()!'*]/g, (x) => `%${x.charCodeAt(0).toString(16)}`))).join("");
};

const HREF = "#dosya=";
/** Yerel dosya bağlantısının yolu; değilse boş. */
export const localLinkPath = (href) => (String(href || "").startsWith(HREF) ? decodeURIComponent(String(href).slice(HREF.length)) : "");

// ![başlık](adres) ve [başlık](adres). Yolda boşluk ve parantez olabilir: adres, uzantıdan hemen sonra gelen parantezde biter.
const LINK = /(!?)\[((?:\\.|[^\]\\\n])*)\] ?\((?:<([^>\n]+)>|([^\n]*?\.[a-zA-Z0-9]{1,5}))(?:\s+(?:"[^"\n]*"|'[^'\n]*'))?\s*\)/g;
const MEDIA_TAG = /<(img|video|audio|source)\b[^>\n]*?\bsrc\s*=\s*(?:"([^"\n]+)"|'([^'\n]+)')[^>\n]*>(?:\s*<\/(?:video|audio)>)?/gi;

function fixLinks(text) {
  return text
    .replace(MEDIA_TAG, (all, _tag, a, b) => {
      const src = a || b;
      const alt = /\balt\s*=\s*(?:"([^"\n]*)"|'([^'\n]*)')/i.exec(all);
      return isLocal(src) || /^https?:/i.test(src) || shownKind(src) ? `![${alt?.[1] || alt?.[2] || ""}](<${src}>)` : all;
    })
    .replace(LINK, (all, bang, label, quoted, bare) => {
      const dest = (quoted || bare || "").trim();
      const local = isLocal(dest);
      if (!local && (/^[a-z][a-z0-9+.-]*:/i.test(dest) || /^(?:#|\/(?!\/)|\/\/)/.test(dest) || !shownKind(dest))) return all;
      return bang ? `![${label}](${safeEncode(dest)})` : `[${label}](${HREF}${encodeURIComponent(decodeURIComponent(safeEncode(dest)))})`;
    })
    // Tek başına duran yol: gösterilebilen bir dosyaysa bağlantı olur.
    .replace(/^([ \t]*)((?:file:\/{0,3})?[a-zA-Z]:[\\/][^\n`*<>|"?]+\.[a-zA-Z0-9]{1,5})[ \t]*$/gim, (all, pad, path) => {
      if (!shownKind(path)) return all;
      const clean = decodeURIComponent(safeEncode(path));
      return `${pad}[${clean.split("/").pop().replace(/[[\]]/g, "\\$&")}](${HREF}${encodeURIComponent(clean)})`;
    });
}

// `$5 ile $10 arası` formül değildir: açan işaretten sonra, kapatandan önce boşluk olmaz ve kapatanı rakam izlemez (Pandoc kuralı).
const INLINE_DOLLAR = /(^|[^\\$\w])\$(?![\s$])((?:\\.|[^$\\\n])+?)(?<![\s\\])\$(?![\w$])/g;

function fixMath(text) {
  if (!/[$\\]/.test(text)) return text;
  return text
    .replace(/\\\[([\s\S]+?)\\\]/g, (_, tex) => `\n\n$$\n${tex.trim()}\n$$\n\n`)
    .replace(/\\\(([^\n]+?)\\\)/g, (_, tex) => `$$${tex.trim()}$$`)
    .replace(/^([ \t]*)\$\$([^\n$]+)\$\$[ \t]*$/gm, (_, pad, tex) => `${pad}$$\n${pad}${tex.trim()}\n${pad}$$`)
    .replace(INLINE_DOLLAR, (_, before, tex) => `${before}$$${tex}$$`);
}

function fixProse(text) {
  // Satır içi kod olduğu gibi kalır; formül, yolların içindeki işaretlere karışmaz.
  return text
    .split(/((`+)(?!`)[\s\S]*?[^`]\2(?!`))/)
    .filter((_, i) => i % 3 !== 2)
    .map((part, i) => {
      if (i % 2) return part;
      const kept = [];
      const linked = fixLinks(part).replace(/!?\[(?:\\.|[^\]\\\n])*\]\([^)\n]*\)/g, (m) => `\uE000${kept.push(m) - 1}\uE001`);
      return fixMath(linked).replace(/\uE000(\d+)\uE001/g, (_, n) => kept[Number(n)]);
    })
    .join("");
}

const STARTS_LIST = /^(?:[-*+]|\d+[.)])\s/;

/**
 * Düzeltilmiş metnin bağımsız parçaları. Yazım sürerken yalnız son parça değişir, öncekiler yeniden çizilmez.
 * `open`: son kod bloğu henüz kapanmadı.
 */
export function prepareMarkdown(source) {
  const text = String(source || "").replace(/\r\n?/g, "\n");
  const out = [];
  let prose = [];
  let fence = null;
  const flush = () => {
    if (prose.length) out.push(fixProse(prose.join("\n")));
    prose = [];
  };
  for (const line of text.split("\n")) {
    const m = FENCE.exec(line);
    if (fence) {
      out.push(line);
      if (m && m[1][0] === fence[0] && m[1].length >= fence.length && !m[2].trim()) fence = null;
    } else if (m && !(m[1][0] === "`" && m[2].includes("`"))) {
      flush();
      fence = m[1];
      out.push(line);
    } else prose.push(line);
  }
  flush();
  const fixed = out.join("\n");
  return { blocks: splitBlocks(fixed), open: fence !== null };
}

function splitBlocks(text) {
  // Dipnot ve adres tanımları bütün metni bağlar; o metin bölünmez.
  if (/^ {0,3}\[[^\]\n]+\]:/m.test(text)) return [text];
  const lines = text.split("\n");
  const blocks = [];
  let from = 0;
  let fence = null;
  let math = false;
  let html = false;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const m = FENCE.exec(line);
    if (fence) {
      if (m && m[1][0] === fence[0] && m[1].length >= fence.length && !m[2].trim()) fence = null;
      continue;
    }
    if (m && !(m[1][0] === "`" && m[2].includes("`"))) {
      fence = m[1];
      continue;
    }
    if (/^\s*\$\$\s*$/.test(line)) math = !math;
    if (/^\s*<[a-z!]/i.test(line)) html = true;
    const next = lines[i + 1];
    if (line.trim() || math || next === undefined || !next.trim()) continue;
    // Boş satırdan sonra girintisiz ve madde olmayan satır yeni bir parçadır.
    if (/^\s/.test(next) || (STARTS_LIST.test(next) && STARTS_LIST.test(lines[from])) || (html && !/^(?:#|```|!\[)/.test(next))) continue;
    blocks.push(lines.slice(from, i).join("\n"));
    from = i + 1;
    html = false;
  }
  blocks.push(lines.slice(from).join("\n"));
  return blocks.filter((b) => b.trim());
}
