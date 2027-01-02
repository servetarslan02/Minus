import { localDateStr } from "../chat/chatHelpers.js";

/** Görüşmenin son hareketi; bilinmiyorsa 0. */
export function activityMs(s) {
  if (Number(s?.updated_at_ms) > 0) return Number(s.updated_at_ms);
  for (const v of [s?.updated_at, s?.created_at]) {
    const t = Date.parse(String(v || ""));
    if (!Number.isNaN(t)) return t;
  }
  return 0;
}

/** Yıldızlılar önce, sonra en son kullanılan. */
export function sortSessions(list) {
  return [...list].sort(
    (a, b) => Number(Boolean(b.starred)) - Number(Boolean(a.starred)) || activityMs(b) - activityMs(a) || String(b.created_at || "").localeCompare(String(a.created_at || "")),
  );
}

/** Sıralı listeyi `[başlık, görüşmeler]` öbeklerine ayırır; boş öbek dönmez. */
export function groupSessions(list, now = Date.now()) {
  const today = localDateStr(new Date(now));
  const week = localDateStr(new Date(now - 7 * 864e5));
  const groups = { "Yıldızlı": [], "Bugün": [], "Son 7 gün": [], "Daha eski": [] };
  for (const s of list) {
    const ms = activityMs(s);
    const day = ms ? localDateStr(new Date(ms)) : "";
    groups[s.starred ? "Yıldızlı" : day >= today ? "Bugün" : day >= week ? "Son 7 gün" : "Daha eski"].push(s);
  }
  return Object.entries(groups).filter(([, items]) => items.length);
}

/** Kısa geçen süre: şimdi, 5dk, 3sa, 2g, 1ay. */
export function shortAge(s, now = Date.now()) {
  const ms = activityMs(s);
  if (!ms) return "";
  const sec = Math.max(0, Math.floor((now - ms) / 1000));
  if (sec < 60) return "şimdi";
  if (sec < 3600) return `${Math.floor(sec / 60)}dk`;
  if (sec < 86400) return `${Math.floor(sec / 3600)}sa`;
  if (sec < 86400 * 30) return `${Math.floor(sec / 86400)}g`;
  return `${Math.floor(sec / (86400 * 30))}ay`;
}
