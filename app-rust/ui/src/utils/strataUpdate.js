/** Sunulan sürümlerin kimliği: "Sonra" denen güncelleme, yenisi çıkana dek kendiliğinden gösterilmez. */
export function offerKey(info) {
  return (info?.items || [])
    .map((item) => `${item.component}@${item.offered}`)
    .sort()
    .join(" ");
}

export function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toLocaleString("tr-TR", { maximumFractionDigits: 2 })} GB`;
  return `${Math.round(n / 1024 ** 2)} MB`;
}

export function formatEta(seconds) {
  const s = Math.round(Number(seconds) || 0);
  if (s <= 0) return "";
  return s < 60 ? `${s} sn kaldı` : `${Math.ceil(s / 60)} dk kaldı`;
}

/** Çubuğun yüzdesi: tüm paketler tek toplamda sayılır. Boyut bilinmiyorsa `null`. */
export function overallPercent(job, items) {
  const total = (items || []).reduce((sum, item) => sum + (Number(item.download_bytes) || 0), 0);
  if (!total) return null;
  return Math.min(100, Math.floor((100 * (Number(job.overall_done_bytes) || 0)) / total));
}
