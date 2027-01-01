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

const INSTALLING = new Set(["verify", "test", "switch", "repair"]);

/** Biten işin kimliği: aynı sonuç ikinci kez gösterilmesin. */
export const endKey = (job) => [job?.ok, Boolean(job?.cancelled), job?.message, job?.detail, job?.overall_done_bytes, job?.model_restarted].join("|");

/** Bir paketin listedeki hâli; iş yokken `text` boştur, yerine boyutu yazılır. */
export function itemState(item, job) {
  if (!job) return { id: "", text: "" };
  if (job.completed_components?.includes(item.component) || job.ok === true) return { id: "done", text: "Kuruldu" };
  if (!job.active) return { id: "", text: "" };
  if (job.component !== item.component) return { id: "next", text: "Sırada" };
  if (job.phase === "download" && job.total_bytes > 0) return { id: "now", text: `${formatBytes(job.done_bytes)} / ${formatBytes(job.total_bytes)}` };
  return { id: "now", text: INSTALLING.has(job.phase) ? "Kuruluyor" : "Hazırlanıyor" };
}

const DOWN = "Model yeniden açılamadı, şu an kapalı.";

/**
 * Güncellemenin ekranda anlatılan hâli: `offer`, `waiting` (süren yanıt beklenir), `refused`, `running`, `done`,
 * `stopped`, `failed`, `none`. Çalışan modele ve sohbete ne olacağı her hâlde `model` satırında yazar.
 */
export function updateView({ info, job, waiting, lost }, { modelUp = false, cloud = false } = {}) {
  if (job?.active && lost) return { id: "running", mark: "wait", title: "Güncellemenin durumu bilinmiyor", text: "Minus'un sunucusuna ulaşılamıyor. Bağlantı gelince gidişat yeniden görünür.", step: "Yeniden deneniyor", percent: null };
  if (job?.active) {
    const reopening = job.phase === "restarting";
    const percent = reopening || job.phase !== "download" ? null : overallPercent(job, info?.items);
    return {
      id: "running",
      mark: "on",
      title: percent === null ? "Strata güncelleniyor" : `Strata güncelleniyor, %${percent}`,
      text: reopening ? "Strata güncellendi, son adım modelin açılması." : "Kartı kapatsan da güncelleme sürer.",
      step: String(job.message || "").replace(/…$/, ""),
      percent,
      canStop: Boolean(job.can_cancel),
      model: cloud && !reopening ? { state: "on", text: "Bulut modeli etkilenmez, sohbete devam edebilirsin." } : reopening ? { state: "wait", busy: true, text: "Model yeniden açılıyor. Yazdığın mesajlar açılınca gönderilir." } : { state: "off", text: "Model şu an kapalı. Yazdığın mesajlar sıraya girer, güncelleme bitince gönderilir." },
    };
  }
  if (waiting) return { id: "waiting", mark: "wait", title: "Yanıtın bitmesi bekleniyor", text: "Model yanıtını bitirince güncelleme kendiliğinden başlar.", canStop: true };
  const modelDown = job?.model_restarted === false && !modelUp;
  const down = modelDown ? { state: "bad", text: DOWN } : null;
  if (job?.ok === true) return { id: "done", mark: modelDown ? "bad" : "on", title: "Strata güncellendi", text: "Yeni sürüm kullanılıyor.", modelDown, model: down || (job.model_restarted ? { state: "on", text: "Model yeniden açıldı, kaldığın yerden yazabilirsin." } : null) };
  if (job?.refused) return { id: "refused", mark: "wait", title: "Güncelleme başlamadı", text: job.message, action: "Yeniden dene", canLater: true };
  if (job?.cancelled) return { id: "stopped", mark: "wait", title: "Güncelleme durduruldu", text: "İnen kısım saklandı, kaldığı yerden sürer. Eski sürüm kullanılıyor.", action: "Sürdür", canLater: true, modelDown, model: down || (job.model_restarted ? { state: "on", text: "Model yeniden açıldı." } : null) };
  if (job) return { id: "failed", mark: "bad", title: "Strata güncellenemedi", text: job.message || "Güncelleme tamamlanamadı.", action: "Yeniden dene", canLater: true, modelDown, model: down || (job.model_restarted ? { state: "on", text: "Model eski sürümle yeniden açıldı." } : null) };
  if (!info?.has_update) return { id: "none", mark: "on", title: "Strata güncel", text: info ? "Yüklü sürüm en yenisi." : "Strata'nın yeni sürümü aranır." };
  const total = (info.items || []).reduce((sum, item) => sum + (Number(item.download_bytes) || 0), 0);
  return {
    id: "offer",
    mark: "info",
    title: "Strata için yeni sürüm var",
    text: `${total > 0 ? `${formatBytes(total)} indirilecek. ` : ""}İndirirken durdurabilirsin, inen kısım saklanır.`,
    action: "Güncelle",
    canLater: true,
    model: modelUp ? { state: "on", text: "Çalışan model güncelleme boyunca kapanır, bitince kendiliğinden açılır. Sohbetlerin durur." } : { state: "off", text: "Şu an çalışan model yok, hemen güncellenebilir." },
  };
}
