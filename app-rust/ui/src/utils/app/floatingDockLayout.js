import { collectFileChanges } from "../files/fileChanges.js";

export const SIDEBAR_PX = 268;
const CHAT_MIN_PX = 400;
const PANE_MIN_PX = 360;

/**
 * Kenar çubuğu, sohbet ve sağ paneli pencereye üst üste binmeden sığdırır. `paneWidth` panelin istenen genişliğidir
 * (panel kapalıysa 0). Yer yetmezse önce kenar çubuğu gizlenir, sonra panel daralır; en dar pencerede panel tek kalır.
 */
export function fitLayout({ viewportW, sidebarOpen, paneWidth = 0 }) {
  const free = viewportW - CHAT_MIN_PX;
  const wanted = paneWidth > 0 ? Math.max(PANE_MIN_PX, Math.min(paneWidth, viewportW * 0.5)) : 0;
  const sidebarFits = free - SIDEBAR_PX >= wanted;
  const room = free - (sidebarOpen && sidebarFits ? SIDEBAR_PX : 0);
  const alone = paneWidth > 0 && room < PANE_MIN_PX;
  return {
    sidebarFits,
    chatVisible: !alone,
    paneWidth: paneWidth > 0 ? Math.round(alone ? viewportW : Math.min(Math.max(paneWidth, PANE_MIN_PX), room)) : 0,
  };
}

/**
 * Sağ değişiklik inceleme panelinin (ReviewPanel) genişliğini güvenli sınırda tutar.
 * Varsayılan 440px, alt sınır 320px, üst sınır görünümün %78'i.
 */
export function clampReviewPanelWidth(width, viewportW = 1440) {
  const vw = Number.isFinite(viewportW) && viewportW > 0 ? viewportW : 1440;
  const minW = 320;
  const maxW = Math.max(minW, Math.round(vw * 0.78));
  const fallback = Math.min(440, maxW);
  const raw = Number.isFinite(width) ? width : fallback;
  return Math.round(Math.min(Math.max(raw, minW), maxW));
}

export function extractSessionFileChanges(messages, skipMutations = 0) {
  return collectFileChanges(messages, { skip: skipMutations });
}

/** Eski string biçimli veya yeni { acceptedCount, sig } onay kaydından skip sayısını çözer. */
export function resolveAcceptedMutationCount(record) {
  if (!record) return 0;
  if (typeof record === "number" && Number.isFinite(record)) return Math.max(0, Math.floor(record));
  if (typeof record === "object" && Number.isFinite(record.acceptedCount)) {
    return Math.max(0, Math.floor(record.acceptedCount));
  }
  if (typeof record === "string") {
    const parts = record.split(":");
    const cnt = Number(parts[2]);
    if (Number.isFinite(cnt) && cnt > 0) return Math.floor(cnt);
  }
  return 0;
}
