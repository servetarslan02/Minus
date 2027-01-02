// Yarım gelen JSON alanlarını okur.
const DANGEROUS_JSON_KEYS = new Set(["__proto__", "constructor", "prototype"]);

// Yardımcı: Yarım (streaming) JSON içinden üst seviye string alanlarını güvenle çıkarır
export function parsePartialJsonFields(raw) {
  if (!raw) return null;
  if (typeof raw === "object") return raw;
  const s = String(raw);
  try {
    const parsed = JSON.parse(s);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const safe = Object.create(null);
      for (const [k, v] of Object.entries(parsed)) {
        if (!DANGEROUS_JSON_KEYS.has(k)) safe[k] = v;
      }
      return safe;
    }
  } catch {}

  const len = s.length;
  let i = 0;
  const skipWs = () => {
    while (i < len && (s[i] === " " || s[i] === "\t" || s[i] === "\n" || s[i] === "\r")) i++;
  };
  const readJsonString = () => {
    if (i >= len || s[i] !== '"') return null;
    i++; // opening quote
    let out = "";
    let closed = false;
    while (i < len) {
      const ch = s[i];
      if (ch === '"') {
        i++;
        closed = true;
        break;
      }
      if (ch === "\\") {
        if (i + 1 >= len) {
          // Yarım escape — token henüz bitmedi
          i = len;
          break;
        }
        const esc = s[i + 1];
        if (esc === "n") { out += "\n"; i += 2; }
        else if (esc === "r") { out += "\r"; i += 2; }
        else if (esc === "t") { out += "\t"; i += 2; }
        else if (esc === '"') { out += '"'; i += 2; }
        else if (esc === "\\") { out += "\\"; i += 2; }
        else if (esc === "/") { out += "/"; i += 2; }
        else if (esc === "b") { out += "\b"; i += 2; }
        else if (esc === "f") { out += "\f"; i += 2; }
        else if (esc === "u") {
          if (i + 6 <= len) {
            const hex = s.slice(i + 2, i + 6);
            if (/^[0-9a-fA-F]{4}$/.test(hex)) {
              out += String.fromCharCode(parseInt(hex, 16));
              i += 6;
            } else {
              out += "\\u";
              i += 2;
            }
          } else {
            // Yarım \uXXXX — kalan karakterleri bekle
            i = len;
            break;
          }
        } else {
          out += esc;
          i += 2;
        }
      } else {
        out += ch;
        i++;
      }
    }
    return { value: out, closed };
  };

  skipWs();
  if (i >= len || s[i] !== "{") return null;
  i++;
  const result = Object.create(null);
  let foundAny = false;

  while (i < len) {
    skipWs();
    if (i >= len || s[i] === "}") break;
    if (s[i] === ",") { i++; continue; }
    const keyRes = readJsonString();
    if (!keyRes || !keyRes.closed) break;
    const key = keyRes.value;
    const isDangerousKey = DANGEROUS_JSON_KEYS.has(key);
    skipWs();
    if (i >= len || s[i] !== ":") break;
    i++;
    skipWs();
    if (i >= len) break;

    const ch = s[i];
    if (ch === '"') {
      const valRes = readJsonString();
      if (valRes) {
        if (!isDangerousKey) {
          result[key] = valRes.value;
          foundAny = true;
        }
        if (!valRes.closed) break;
      }
    } else if (ch === "{" || ch === "[") {
      // İç içe nesne/diziyi atla
      let depth = 0;
      let inStr = false;
      let esc = false;
      while (i < len) {
        const c = s[i++];
        if (inStr) {
          if (esc) esc = false;
          else if (c === "\\") esc = true;
          else if (c === '"') inStr = false;
        } else {
          if (c === '"') inStr = true;
          else if (c === "{" || c === "[") depth++;
          else if (c === "}" || c === "]") {
            depth--;
            if (depth === 0) break;
          }
        }
      }
    } else {
      // sayı / boolean / null
      const start = i;
      while (i < len && s[i] !== "," && s[i] !== "}" && !/\s/.test(s[i])) i++;
      const token = s.slice(start, i);
      if (!isDangerousKey) {
        if (token === "true") { result[key] = true; foundAny = true; }
        else if (token === "false") { result[key] = false; foundAny = true; }
        else if (token === "null") { result[key] = null; foundAny = true; }
        else if (token !== "" && !Number.isNaN(Number(token))) { result[key] = Number(token); foundAny = true; }
      }
    }
  }
  return foundAny ? result : null;
}
