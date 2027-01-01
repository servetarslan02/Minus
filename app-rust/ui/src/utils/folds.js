// Sohbette tek satıra kapatılan gösterimler. Yalnız kapalı olanların kısa anahtarı saklanır, içerik saklanmaz.

const KEY = "minus_media_closed";
const MAX = 800; // en eskiler düşer

const read = () => {
  try {
    const list = JSON.parse(localStorage.getItem(KEY));
    return Array.isArray(list) ? list.filter((v) => typeof v === "string") : [];
  } catch {
    return [];
  }
};

/** 53 bitlik özet (cyrb53); gizlilik için değil, kısa anahtar için. */
export function shortHash(text) {
  let a = 0xdeadbeef;
  let b = 0x41c6ce57;
  for (let i = 0; i < text.length; i += 1) {
    const c = text.charCodeAt(i);
    a = Math.imul(a ^ c, 2654435761);
    b = Math.imul(b ^ c, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return (4294967296 * (2097151 & b) + (a >>> 0)).toString(36);
}

/** Aynı dosya başka bir turda yeniden gösterilirse o ayrı bir gösterimdir ve açık gelir. */
export const foldId = (chat, turn, what) => `${chat}:${turn}:${shortHash(what)}`;

const save = (list) => {
  try {
    localStorage.setItem(KEY, JSON.stringify(list.slice(-MAX)));
  } catch {}
};

/** Dallanan sohbet, kapalı gösterimleri kapalı olarak devralır. */
export function copyFolds(from, to) {
  const list = read();
  const mine = list.filter((id) => id.startsWith(`${from}:`)).map((id) => to + id.slice(from.length));
  if (mine.length) save([...list, ...mine]);
}

export const isClosed = (id) => read().includes(id);

export function setClosed(id, closed) {
  const rest = read().filter((v) => v !== id); // öteki pencerenin yazdığı da korunur
  if (closed) rest.push(id);
  save(rest);
}
