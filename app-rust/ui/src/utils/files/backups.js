/** Yedekler ekranının metinleri ve seçim kuralları. */
import { formatBytes } from "../engine/strataUpdate.js";

export function backupDate(ms) {
  return new Date(Number(ms) || 0).toLocaleString("tr-TR", { dateStyle: "medium", timeStyle: "short" });
}

export function backupSize(bytes) {
  return bytes < 1024 ** 2 ? "1 MB'tan küçük" : formatBytes(bytes);
}

/** Yedeğin durumu: eski sürümün yedeğinde liste yoktur, eksik yedek yine de geri yüklenebilir. */
export function backupState(backup) {
  if (backup.complete === true) return { tone: "success", text: "Tam" };
  if (backup.complete === false) return { tone: "warn", text: "Eksik" };
  return { tone: "neutral", text: "Eski sürüm" };
}

/** Geri yükleme bu bölümde bir şeyi değiştirir mi? */
export function partChanges(part) {
  return ["lost", "changed", "returned", "replaced", "unreadable"].some((key) => part[key]?.count > 0);
}

/** Başlangıçta yalnızca farkı olan bölümler seçilidir. */
export function defaultParts(parts) {
  return (parts || []).filter(partChanges).map((part) => part.id);
}

/** Onay kutusunun metni: hangi bölümler, kaç kayıt kaybolacak. */
export function restoreQuestion(backup, parts, chosen) {
  const picked = (parts || []).filter((part) => chosen.includes(part.id));
  const sum = (key) => picked.reduce((total, part) => total + (part[key]?.count || 0), 0);
  const [lost, changed, returned] = [sum("lost"), sum("changed"), sum("returned")];
  const effects = [
    lost && `${lost} kayıt silinecek`,
    changed && `${changed} kayıt yedekteki hâline dönecek`,
    returned && `${returned} kayıt geri gelecek`,
  ].filter(Boolean);
  return [
    `${backupDate(backup.created_ms)} yedeğinden şunlar geri yüklenecek: ${picked.map((part) => part.label).join(", ")}.`,
    effects.length ? `${effects.join(", ")}.` : "",
    "Önce bugünkü durumun yedeği alınır; sonucu beğenmezsen o yedeğe dönebilirsin.",
  ].filter(Boolean).join(" ");
}

export function restoreResult(report) {
  const keys = report.secrets_to_reenter;
  const undo = String(report.previous_state || "").split(/[\\/]/).pop();
  const at = Number(undo.replace("tam-yedek-", ""));
  return [
    `${report.restored?.length ?? 0} dosya geri yüklendi.`,
    at ? `Önceki durumun ${backupDate(at)} yedeğinde duruyor.` : "",
    keys ? `Yedekler anahtar saklamaz: ${keys} anahtarı ayarlardan yeniden gir.` : "",
    "Her şeyin yeni veriyle çalışması için Minus'u kapatıp yeniden aç.",
  ].filter(Boolean).join(" ");
}
