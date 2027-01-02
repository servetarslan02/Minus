// Kod bloğu olarak yazılan değişiklik ve resim listelerinin okunması.
import { decodePath, detectMediaKind } from "../files/media.js";

/** Birleşik fark metni: satırlar, numaralar ve sayılar. Başlıksız `+`/`-` listesi de okunur. */
export function readDiff(text) {
  const lines = [];
  let file = "";
  let added = 0;
  let removed = 0;
  let a = null;
  let b = null;
  for (const line of String(text).split("\n")) {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(line);
    const name = /^(?:\+\+\+|---) (?:[ab]\/)?(.+?)(?:\t.*)?$/.exec(line);
    if (hunk) {
      a = Number(hunk[1]);
      b = Number(hunk[2]);
      if (lines.length) lines.push({ text: hunk[3] || "", type: "ctx" });
    } else if (name && a === null) {
      if (name[1] !== "/dev/null") file = name[1];
    } else if (/^(diff --git|index |new file|deleted file|similarity|rename )/.test(line)) {
      a = null;
      b = null;
    } else if (line.startsWith("+")) {
      added += 1;
      lines.push({ text: line.slice(1), type: "add", num: b === null ? undefined : b++ });
    } else if (line.startsWith("-")) {
      removed += 1;
      lines.push({ text: line.slice(1), type: "del", num: a === null ? undefined : a++ });
    } else if (!line.startsWith("\\")) {
      lines.push({ text: line.replace(/^ /, ""), type: "ctx", num: b === null ? undefined : b++ });
      if (a !== null) a += 1;
    }
  }
  return { file, lines, added, removed };
}

/** Her satırda bir resim: `![Önce](yol)`, `Önce: yol`, `yol | Önce` ya da yalnız yol. */
export function readImageList(text) {
  const out = [];
  for (const raw of String(text).split("\n")) {
    const line = raw.trim().replace(/^[-*]\s+/, "");
    if (!line) continue;
    const md = /^!?\[([^\]]*)\]\(<?(.+?)>?\)$/.exec(line);
    const named = /^([^:\\/]{2,40}):\s+(.+)$/.exec(line);
    const split = line.split("|").map((v) => v.trim()); // dosya adında | olamaz
    const at = split.length === 2 ? split.findIndex((v) => detectMediaKind(v).kind === "image") : -1;
    const [alt, path] = md ? [md[1], md[2]] : at >= 0 ? [split[1 - at], split[at]] : named ? [named[1].trim(), named[2]] : ["", line];
    const clean = decodePath(path.replace(/^["'<]|["'>]$/g, "").replace(/^file:\/{0,3}/i, ""));
    if (!/^https?:/i.test(clean) && detectMediaKind(clean).kind === "image") out.push({ alt, path: clean });
  }
  return out;
}
