/** Zamanlanmış görevlerin ekrandaki metinleri. */

const KINDS = { prompt: "Model işi", rag_sync: "Belge eşitleme", health: "Sağlık denetimi" };
const LAST_DATE = 8.64e15;

export function kindLabel(kind) {
  return KINDS[kind] || kind;
}

export function when(ms) {
  return new Date(Number(ms)).toLocaleString("tr-TR", { dateStyle: "medium", timeStyle: "short" });
}

/** Sıradaki çalışma. `0`: duraklatılmış ya da henüz hesaplanmamış; çok büyük sayı: takvimde böyle bir gün yok. */
export function nextRun(task) {
  if (task.running) return "Şimdi çalışıyor";
  if (!task.enabled) return "Duraklatıldı";
  const at = Number(task.next_run_ms) || 0;
  if (at <= 0) return "Sıradaki zaman birazdan hesaplanacak";
  return at > LAST_DATE ? "Bir daha çalışmayacak" : `Sıradaki: ${when(at)}`;
}

/** Son çalışma hatayla bittiyse nedeni; okunur değilse yalnızca hatayı söyler, ayrıntısı geçmiştedir. */
export function lastError(task) {
  const status = String(task.last_status || "");
  if (task.running || status === "ok" || status === "idle" || !status) return "";
  const reason = status.replace(/^(hata: |error$)/, "").trim();
  return !reason || reason.startsWith("{") ? "Son çalışma hatayla bitti." : `Son çalışma hatayla bitti: ${reason}`;
}

export function runLength(run) {
  const seconds = Math.max(0, Math.round((run.finished_at_ms - run.started_at_ms) / 1000));
  if (seconds < 60) return `${seconds} sn`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes} dk ${seconds % 60} sn` : `${Math.floor(minutes / 60)} sa ${minutes % 60} dk`;
}

/** Çalışmanın çıktısı: komutun yanıtı olduğu gibi, denetim ve eşitleme sonucu okunur cümleyle. */
export function runText(kind, run) {
  const raw = String(run.output || "").trim();
  if (!raw) return "Çıktı yok.";
  if (kind === "prompt") return raw;
  let result;
  try {
    result = JSON.parse(raw);
  } catch {
    return raw;
  }
  if (kind === "health" && result?.dbs) {
    const all = Object.entries(result.dbs);
    const broken = all.filter(([, db]) => db.check !== "ok");
    return broken.length
      ? `Sorunlu veritabanı: ${broken.map(([name, db]) => `${name} (${db.check})`).join(", ")}`
      : `${all.length} veritabanının hepsi sağlam.`;
  }
  if (kind === "rag_sync" && result?.files_scanned !== undefined) {
    const gone = result.pruned_missing ? `, ${result.pruned_missing} silinmiş belge çıkarıldı` : "";
    return `${result.files_scanned} dosya tarandı, ${result.chunks_added ?? 0} yeni parça eklendi${gone}.`;
  }
  return raw;
}
