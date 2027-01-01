/** Model dosyalarının rolleri ve ekrandaki adları. */
export const ROLE_LABEL = {
  model: "Ana model", shard1: "Ana model", shard2: "İkinci parça / PLE", ple: "PLE katmanı", pack: "Paket klasörü", expert_profile: "Uzman profili", mmproj: "Görsel (mmproj)", vision: "Görsel",
  mtp: "Hızlı yazım (MTP)", loop: "Loop adaptörü", other: "Diğer",
};
export const roleLabel = (role) => ROLE_LABEL[String(role || "other").toLowerCase()] || role;

/** Elle seçilebilen dosya kutuları. */
export const FILE_ROWS = [
  { key: "shard1", label: "Ana model", ph: "Ana .gguf / .strata dosyası" },
  { key: "shard2", label: "İkinci parça / PLE", ph: "Model tek dosyaysa boş bırak" },
  { key: "mmproj", label: "Görsel (mmproj)", ph: "Yoksa boş bırak" },
  { key: "mtp", label: "Hızlı yazım (MTP)", ph: "Yoksa boş bırak" },
  { key: "loop", label: "Loop adaptörü", ph: "Yoksa boş bırak" },
];

export function fmtBytes(bytes) {
  const n = Number(bytes || 0);
  if (!n) return "—";
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(2)} GB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.round(n / 1024)} KB`;
}

export function fmtSpeed(bytesPerSec) {
  const b = Math.max(0, Number(bytesPerSec) || 0);
  if (b < 1024) return "0 KB/sn";
  const kb = b / 1024;
  if (kb < 1024) return `${Math.round(kb)} KB/sn`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb >= 100 ? mb.toFixed(0) : mb.toFixed(1)} MB/sn`;
  return `${(mb / 1024).toFixed(2)} GB/sn`;
}
