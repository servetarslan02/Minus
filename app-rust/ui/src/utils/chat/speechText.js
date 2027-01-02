// Yanıt metnini okunacak hâle getirir. Metin cümle cümle geldiği için kod bloğunun içinde olunduğu akılda tutulur.
export const MAX_PIECE = 800;

export function createReader() {
  let inCode = false;
  return (text) => {
    const spoken = String(text || "")
      .split("```")
      .map((part, i) => {
        if (i > 0) inCode = !inCode;
        return inCode ? " " : part;
      })
      .join("")
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/https?:\/\/\S+/g, "bağlantı")
      .replace(/[`*_#>[\]()|]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
    return spoken.length < 2 ? "" : spoken;
  };
}

/** Uzun metni kesmeden, cümle ya da sözcük sınırından `max` harflik parçalara böler. */
export function pieces(text, max = MAX_PIECE) {
  const out = [];
  let rest = text;
  while (rest.length > max) {
    const head = rest.slice(0, max + 1);
    const sentence = Math.max(head.lastIndexOf(". "), head.lastIndexOf("! "), head.lastIndexOf("? "));
    const space = head.lastIndexOf(" ");
    const at = sentence > max / 3 ? sentence + 1 : space > 0 ? space : max;
    out.push(rest.slice(0, at).trim());
    rest = rest.slice(at).trim();
  }
  if (rest) out.push(rest);
  return out;
}
