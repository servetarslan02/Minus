// Sohbette gösterilebilen dosya türleri ve adresleri.

const KINDS = {
  image: "png apng jpg jpeg webp avif gif svg bmp ico",
  "3d": "glb gltf fbx obj stl ply 3mf",
  audio: "wav mp3 ogg oga opus m4a aac flac weba",
  video: "mp4 m4v mov webm mkv ogv",
  pdf: "pdf",
  table: "csv tsv",
  office: "docx xlsx xlsm pptx",
  json: "json",
  text: "txt md log ini toml yaml yml xml html css js mjs jsx ts tsx py rs c h cpp cs java go rb php sql sh ps1 bat",
};
const KIND_OF = new Map(Object.entries(KINDS).flatMap(([kind, exts]) => exts.split(" ").map((ext) => [ext, kind])));

// Sunucudaki `opens_outside` listesiyle aynıdır: betik ya da makro çalıştırabilen türler (html, svg, xlsm, js, bat…) yoktur.
const OUTSIDE = new Set("png apng jpg jpeg webp avif gif bmp ico glb gltf fbx obj stl ply 3mf wav mp3 ogg oga opus m4a aac flac weba mp4 m4v mov webm mkv ogv pdf csv tsv docx xlsx pptx txt log md".split(" "));
export const opensOutside = (path) => OUTSIDE.has(detectMediaKind(path).ext);

export function decodePath(raw) {
  const s = String(raw || "").trim();
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

export function basenameOf(path) {
  const parts = String(path || "").split(/[\\/]/);
  return parts[parts.length - 1] || String(path || "");
}

/** `{ kind, ext }`; tanınmayan tür `unknown`. */
export function detectMediaKind(path) {
  const clean = /^https?:/i.test(path) ? String(path).split(/[?#]/)[0] : String(path || "");
  const ext = (/\.([a-zA-Z0-9]+)$/.exec(clean.trim())?.[1] || "").toLowerCase();
  return { kind: KIND_OF.get(ext) || "unknown", ext };
}

const PAGES = new Set(["md", "html", "txt"]);
/** Sohbetin ortaya koyduğu dosya mı: belge, resim, 3B, ses, video ya da sayfa. Kod ve ayar dosyaları değişikliklerde görünür. */
export function isOutput(path) {
  const { kind, ext } = detectMediaKind(path);
  return kind === "text" ? PAGES.has(ext) : kind !== "unknown" && kind !== "json";
}

export const isRemote = (src) => /^https?:\/\//i.test(src);

/** Dosyanın sunucudaki adresi. `opts`: `sid` sohbet, `part` modelin ek dosyası, `info`, `download`. */
export function localMediaUrl(path, kind, opts = {}) {
  const q = new URLSearchParams({ path });
  if (opts.sid) q.set("sid", opts.sid);
  if (opts.part) q.set("part", opts.part);
  if (opts.info) q.set("info", "1");
  if (opts.download) q.set("download", "1");
  return `/api/local-${kind === "image" && !opts.part ? "image" : "media"}?${q}`;
}

export function formatBytes(n) {
  if (!Number.isFinite(n) || n < 0) return "";
  if (n < 1024) return `${n} bayt`;
  const units = ["KB", "MB", "GB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1000 && i < 2) {
    v /= 1024;
    i += 1;
  }
  return `${v.toLocaleString("tr-TR", { maximumFractionDigits: v < 10 ? 1 : 0 })} ${units[i]}`;
}

export function formatTime(sec) {
  if (!Number.isFinite(sec) || sec < 0) return "0:00";
  const s = Math.floor(sec);
  const mm = Math.floor(s / 60) % 60;
  const tail = `${String(s % 60).padStart(2, "0")}`;
  return s >= 3600 ? `${Math.floor(s / 3600)}:${String(mm).padStart(2, "0")}:${tail}` : `${mm}:${tail}`;
}

/** Ses örneklerinden `count` çubukluk dalga biçimi; en yüksek çubuk 1. */
export function wavePeaks(channels, count) {
  const len = channels[0]?.length || 0;
  const peaks = new Float32Array(count);
  if (!len) return peaks;
  const step = len / count;
  let top = 0;
  for (let i = 0; i < count; i += 1) {
    let sum = 0;
    let n = 0;
    const end = Math.min(len, Math.floor((i + 1) * step));
    const hop = Math.max(1, Math.floor(step / 400));
    for (let j = Math.floor(i * step); j < end; j += hop) {
      for (const c of channels) {
        sum += c[j] * c[j];
        n += 1;
      }
    }
    peaks[i] = n ? Math.sqrt(sum / n) : 0;
    top = Math.max(top, peaks[i]);
  }
  if (top > 0) for (let i = 0; i < count; i += 1) peaks[i] /= top;
  return peaks;
}

/** İmlecin altındaki nokta yerinde kalacak biçimde yakınlaştırır. Görünüm: `{ scale, x, y }`, `px`,`py` ortaya göre imleç. */
export function zoomAt(view, factor, px = 0, py = 0, min = 1, max = 16) {
  const scale = Math.min(max, Math.max(min, view.scale * factor));
  if (scale === min) return { scale, x: 0, y: 0 };
  const k = scale / view.scale;
  return { scale, x: px - (px - view.x) * k, y: py - (py - view.y) * k };
}

/** Resim ekranın dışına kaçmaz. `box` görünen alan, `size` ölçek 1'deki resim. */
export function keepInside(view, box, size) {
  const lim = (b, s) => Math.max(0, (s * view.scale - b) / 2);
  const clamp = (v, m) => Math.min(m, Math.max(-m, v));
  return { ...view, x: clamp(view.x, lim(box.w, size.w)), y: clamp(view.y, lim(box.h, size.h)) };
}
