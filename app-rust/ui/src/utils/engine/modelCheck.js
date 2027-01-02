// 3B dosyasının içinde yazan sayılar, yer ayrılmadan önce dosyanın gerçek boyutuyla karşılaştırılır. Birkaç yüz baytlık
// dosya "300 milyon nokta" yazabilir; yükleyici buna inanıp gigabaytlarca yer ayırır.
import { TOO_BIG } from "../files/unzip.js";

const MB = 1024 * 1024;
const PARTS = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT2: 4, MAT3: 9, MAT4: 16 };
const BYTES = { 5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4 };
const MAX_EMPTY = 128 * MB; // verisi olmayan, sıfırla dolacak diziler
const MAX_OPEN = 1024 * MB;

/** glTF'in JSON bölümü; `.glb` ikilisinden de okunur. Okunamıyorsa `null`, hatayı yükleyici söyler. */
function gltfJson(data) {
  try {
    if (typeof data === "string") return JSON.parse(data);
    const view = new DataView(data);
    if (view.getUint32(0, true) !== 0x46546c67) return JSON.parse(new TextDecoder().decode(data));
    return JSON.parse(new TextDecoder().decode(new Uint8Array(data, 20, view.getUint32(12, true))));
  } catch {
    return null;
  }
}

export function checkGltf(data) {
  const json = gltfJson(data);
  if (!json) return;
  let empty = 0;
  let open = 0;
  const count = (n) => (Number.isFinite(n) && n > 0 ? n : 0);
  for (const a of json.accessors || []) {
    if (a.bufferView !== undefined || usedByDraco(json, a)) continue;
    empty += count(a.count) * (PARTS[a.type] || 1) * (BYTES[a.componentType] || 4);
  }
  for (const v of json.bufferViews || []) {
    const packed = v.extensions?.EXT_meshopt_compression || v.extensions?.KHR_meshopt_compression;
    if (!packed) continue;
    const size = count(packed.count) * count(packed.byteStride);
    if (size > 16 * MB && size > count(packed.byteLength) * 200) throw new Error(TOO_BIG);
    open += size;
  }
  if (empty > MAX_EMPTY || open > MAX_OPEN) throw new Error(TOO_BIG);
}

/** Draco ile sıkıştırılmış dizinin verisi kendi kaydında değil, sıkıştırılmış parçadadır; yükleyici ona yer ayırmaz. */
function usedByDraco(json, accessor) {
  if (!json.extensionsUsed?.includes("KHR_draco_mesh_compression")) return false;
  const at = json.accessors.indexOf(accessor);
  const packed = (json.meshes || []).flatMap((m) => m.primitives || []).filter((p) => p.extensions?.KHR_draco_mesh_compression);
  return packed.some((p) => p.indices === at || Object.values(p.attributes || {}).includes(at));
}

/** İkili FBX'teki sıkıştırılmış dizilerin yazılan boyu. Deflate 1 baytı en çok 1032 bayta açar; fazlası yalandır. */
export function checkFbx(data) {
  const head = "Kaydara FBX Binary  \0";
  const bytes = new Uint8Array(data);
  for (let i = 0; i < head.length; i += 1) if (bytes[i] !== head.charCodeAt(i)) return;
  const view = new DataView(data);
  const wide = view.getUint32(23, true) >= 7500;
  const size = { b: 1, c: 1, f: 4, i: 4, d: 8, l: 8 };
  const plain = { C: 1, B: 1, Y: 2, I: 4, F: 4, D: 8, L: 8 };
  const limit = Math.max(256 * MB, bytes.length * 12);
  let total = 0;
  let at = 27;
  try {
    // Alt düğümler özelliklerden hemen sonra gelir; dosya baştan sona düz okunur.
    while (at + 13 <= bytes.length) {
      const end = wide ? Number(view.getBigUint64(at, true)) : view.getUint32(at, true);
      const props = wide ? Number(view.getBigUint64(at + 8, true)) : view.getUint32(at + 4, true);
      at += wide ? 25 : 13;
      if (end === 0) continue;
      at += bytes[at - 1];
      for (let k = 0; k < props; k += 1) {
        const type = String.fromCharCode(bytes[at]);
        at += 1;
        if (type in plain) at += plain[type];
        else if (type === "S" || type === "R") at += 4 + view.getUint32(at, true);
        else if (type in size) {
          const opened = view.getUint32(at, true) * size[type];
          const packed = view.getUint32(at + 8, true);
          const zipped = view.getUint32(at + 4, true) === 1;
          total += opened;
          if (total > limit || opened > packed * 1032 + 1024) throw new Error(TOO_BIG);
          at += 12 + (zipped ? packed : opened);
        } else return; // bozuk dosyayı yükleyici söyler
      }
    }
  } catch (e) {
    if (e.message === TOO_BIG) throw e;
  }
}
