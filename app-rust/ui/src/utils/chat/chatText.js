// Sohbet metni, başlık, tarih ve süre yazımı.
/** Türkçe duyarlı arama anahtarı: "IŞIK", "ışık" ve "İstanbul", "istanbul" eşleşir. */
export function foldTr(text) {
  return String(text ?? "").toLowerCase().replace(/\u0307/g, "").replace(/ı/g, "i");
}

/** `yeni-not.md` doluysa `yeni-not-2.md`, o da doluysa `yeni-not-3.md`… */
export function freeName(wanted, taken) {
  const used = new Set((taken || []).map(foldTr));
  const [, stem, ext] = /^(.*?)(\.[^.]*)?$/.exec(wanted);
  let name = wanted;
  for (let n = 2; used.has(foldTr(name)); n++) name = `${stem}-${n}${ext || ""}`;
  return name;
}

export function localDateStr(date = new Date()) {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function formatDuration(ms, { showZero = false } = {}) {
  if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) return showZero ? "0sn" : "";
  if (!showZero && ms < 1000) return "";
  const totalSec = showZero ? Math.floor(ms / 1000) : Math.round(ms / 1000);
  if (totalSec < 60) return `${totalSec}sn`;
  const hours = Math.floor(totalSec / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const rem = totalSec % 60;
  if (hours > 0) {
    const parts = [`${hours}sa`];
    if (mins > 0) parts.push(`${mins}dk`);
    if (rem > 0) parts.push(`${rem}sn`);
    return parts.join(" ");
  }
  return rem > 0 ? `${mins}dk ${rem}sn` : `${mins}dk`;
}

// Claude Code /context tarzı kategorili bağlam dağılım çubuğu ve açılır paneli

export function extractPlainText(msg) {
  if (msg.blocks && msg.blocks.length) {
    return msg.blocks
      .filter((b) => b.type === "text")
      .map((b) => b.text)
      .join("\n\n");
  }
  return msg.content || "";
}

/**
 * Dalda kaynaktan gelen mesajlar: `inherited` kaçı kaynaktan, `folded` kaçı katlı durur. Kaynaktan gelen son soru ve
 * yanıtı açık kalır ki dalın nereden sürdüğü görünsün.
 */
export function branchParts(messages, branch) {
  if (!branch?.items) return { inherited: 0, folded: 0 };
  let inherited = 0;
  while (inherited < messages.length && Number.isInteger(messages[inherited].dbPosition) && messages[inherited].dbPosition < branch.items) inherited += 1;
  const lastAsked = messages.slice(0, inherited).findLastIndex((m) => m.role === "user");
  return { inherited, folded: Math.max(0, lastAsked) };
}

/** Sohbetin görünen adı; ilk mesajı yazılmamış dal kaynağının adıyla görünür. */
export const sessionTitle = (s) => s?.title || (s?.branch?.title ? `Dal: ${s.branch.title}` : "Yeni görüşme");
