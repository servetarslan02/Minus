/** Zamanlama ekranının kullandığı kalıplar: sıklık ve saatten cron ifadesi, cron ifadesinden okunur metin. */
const DAYS = ["Pazar", "Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi"];
export const WEEKDAYS = [1, 2, 3, 4, 5, 6, 0].map((n) => ({ value: String(n), label: DAYS[n] }));

export function cronOf({ every, time = "09:00", day = "1", cron = "", at = "" }) {
  if (every === "once") return at ? `@${at.slice(0, 16)}` : "";
  const [h, m] = time.split(":").map((x) => Number(x) || 0);
  if (every === "hour") return `${m} * * * *`;
  if (every === "day") return `${m} ${h} * * *`;
  if (every === "workday") return `${m} ${h} * * 1-5`;
  if (every === "week") return `${m} ${h} * * ${day}`;
  return cron.trim().replace(/\s+/g, " ");
}

export function cronText(cron) {
  const once = /^@(\d{4}-\d\d-\d\dT\d\d:\d\d)$/.exec(String(cron || "").trim());
  if (once) return `Bir kez, ${new Date(once[1]).toLocaleString("tr-TR", { dateStyle: "medium", timeStyle: "short" })}`;
  const parts = String(cron || "").trim().split(/\s+/);
  const [m, h, dom, mon, dow] = parts;
  const num = (s) => /^\d{1,2}$/.test(s);
  if (parts.length !== 5 || !num(m) || dom !== "*" || mon !== "*") return String(cron || "");
  if (h === "*" && dow === "*") return Number(m) ? `Her saat, ${Number(m)} geçe` : "Her saat başı";
  if (!num(h)) return String(cron);
  const at = `${h.padStart(2, "0")}:${m.padStart(2, "0")}`;
  if (dow === "*") return `Her gün ${at}`;
  if (dow === "1-5") return `Hafta içi ${at}`;
  return num(dow) && DAYS[dow % 7] ? `Her ${DAYS[dow % 7]} ${at}` : String(cron);
}
