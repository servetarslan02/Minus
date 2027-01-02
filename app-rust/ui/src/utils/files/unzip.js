// Zip dosyalarını sınırlı açma. Zip'in içinde yazan boyuta güvenilmez: açılırken gelen veri sayılır ve sınırda durulur.
// Birkaç KB'lık dosya açılınca gigabaytlara çıkabilir; kart ekrana gelince kendiliğinden açıldığı için bu uygulamayı çökertir.

export const TOO_BIG = "Dosya açılınca çok büyüyor; burada gösterilmez.";
const MB = 1024 * 1024;
const MAX_TOTAL = 300 * MB;
const MAX_XML = 40 * MB; // bir kerede ağaca dönen XML
const MAX_PIECE = 16 * MB; // tek satır ya da tek metin

/** Parolalı Office dosyası zip değil, içinde `EncryptedPackage` bulunan eski tür bir kaptır. */
function notZipReason(data) {
  const bytes = new Uint8Array(data);
  if (![0xd0, 0xcf, 0x11, 0xe0].every((b, i) => bytes[i] === b)) return "";
  const names = new TextDecoder("latin1").decode(bytes).replaceAll("\0", "");
  return names.includes("EncryptedPackage") ? "Bu dosya parola istiyor; burada açılamıyor." : "Bu dosya eski Office biçiminde; burada açılamıyor.";
}

export async function openZip(data) {
  const reason = notZipReason(data);
  if (reason) throw new Error(reason);
  const { default: JSZip } = await import("jszip");
  const zip = await JSZip.loadAsync(data);
  let room = MAX_TOTAL;

  /** Dosyayı parça parça verir; `take` yanlış dönerse okuma biter. */
  const stream = (name, type, limit, take) =>
    new Promise((resolve, reject) => {
      const file = zip.file(name);
      if (!file) return resolve(false);
      if ((file._data?.uncompressedSize || 0) > limit) return reject(new Error(TOO_BIG));
      let left = limit;
      let over = false;
      const source = file.internalStream(type);
      const stop = (finish) => {
        if (over) return;
        over = true;
        source.pause();
        finish();
      };
      source
        .on("data", (chunk) => {
          if (over) return;
          left -= chunk.length;
          room -= chunk.length;
          if (left < 0 || room < 0) return stop(() => reject(new Error(TOO_BIG)));
          try {
            if (take(chunk) === false) stop(() => resolve(true));
          } catch (e) {
            stop(() => reject(e));
          }
        })
        .on("error", (e) => stop(() => reject(e)))
        .on("end", () => stop(() => resolve(true)))
        .resume();
      return undefined;
    });

  const text = async (name, limit) => {
    const parts = [];
    return (await stream(name, "string", limit, (s) => void parts.push(s))) ? parts.join("") : null;
  };

  return {
    names: Object.keys(zip.files).filter((n) => !zip.files[n].dir),
    stream,
    async xml(name) {
      const s = await text(name, MAX_XML);
      return s === null ? null : parseXml(s);
    },
    /** Büyük XML'i `item` öğeleriyle bölerek okur: `take(küçük belge)`. Bellekte yalnız o an okunan parça durur. */
    async pieces(name, { root, list, item }, take) {
      let buf = "";
      let open = "";
      let close = "";
      let end = "";
      let last = "";
      const TAG = String.raw`(?:"[^"]*"|'[^']*'|[^>"'])*>`;
      const found = await stream(name, "string", MAX_TOTAL, (chunk) => {
        buf += chunk;
        if (!open) {
          const m = new RegExp(`<([\\w.-]+:)?${root}\\b${TAG}`).exec(buf);
          const from = m && list ? new RegExp(`<(?:[\\w.-]+:)?${list}\\b${TAG}`).exec(buf) : m;
          if (!from) {
            if (buf.length > MAX_PIECE) throw new Error(TOO_BIG);
            return true;
          }
          const p = m[1] || "";
          [open, close, end, last] = [m[0], `</${p}${root}>`, `</${p}${item}>`, `</${p}${list || root}>`];
          buf = buf.slice(from.index + from[0].length);
          if (from[0].endsWith("/>")) {
            buf = last; // boş liste (`<sheetData/>`) eksik dosya değildir
            return false;
          }
        }
        const stop = buf.indexOf(last);
        if (stop < 0 && buf.length < MB) return true;
        const cut = buf.lastIndexOf(end, stop < 0 ? undefined : stop);
        if (cut < 0 && stop < 0 && buf.length > MAX_PIECE) throw new Error(TOO_BIG);
        if (cut >= 0) {
          const body = buf.slice(0, cut + end.length);
          buf = buf.slice(cut + end.length);
          if (take(parseXml(open + body + close)) === false) {
            buf = last;
            return false;
          }
        }
        return stop < 0;
      });
      if (open && !open.endsWith("/>") && !buf.includes(last)) throw new Error("Dosya bozuk ya da yarım yazılmış.");
      return found;
    },
  };
}

function parseXml(text) {
  const doc = new DOMParser().parseFromString(text, "application/xml");
  if (doc.getElementsByTagName("parsererror").length) throw new Error("Dosya bozuk ya da yarım yazılmış.");
  return doc;
}

/** Zip'i kendi açan kitaplıklara (Word, 3MF) verilmeden önce: açılınca sınırı aşıyorsa hata verir. */
export async function checkZip(data, { xml = MAX_XML, seen } = {}) {
  const zip = await openZip(data);
  for (const name of zip.names) await zip.stream(name, seen ? "string" : "uint8array", /\.(xml|rels|model)$/i.test(name) ? xml : MAX_TOTAL, (chunk) => seen?.(name, chunk));
}
