// Biten turun süre ve hız ölçümleri.
import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";

const usableRead = (v) => v > 0 && v < 50000;
const usableWrite = (v) => v > 0 && v < 20000;

/** Akışın göndermediği alanları ekranın kendi ölçümüyle tamamlar. */
export function completeMeta(meta, live) {
  const endNow = Date.now();
  if (!meta.durMs && meta.startTs) meta.durMs = endNow - meta.startTs;
  if (!meta.writeMs && meta.firstTokenTs) meta.writeMs = endNow - meta.firstTokenTs;
  if (!meta.readMs && meta.firstTokenTs && meta.startTs) meta.readMs = meta.firstTokenTs - meta.startTs;
  if (!meta.saat) {
    meta.saat = new Date().toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  }
  if (!meta.measuredReadSpeed && usableRead(live.readSpeed)) meta.measuredReadSpeed = live.readSpeed;
  if (!meta.measuredWriteSpeed && usableWrite(live.writeSpeed)) meta.measuredWriteSpeed = live.writeSpeed;
  if (!meta.status) meta.status = "Tamamlandı";
}

// Yalnızca token_usage ile Strata hızı gelmediyse /api/slots?fresh=1 yedeğine bakılır.
export async function readStrataSpeeds(turnRef, meta, startLastId) {
  try {
    let sd = null;
    for (let attempt = 0; attempt < 6; attempt++) {
      sd = await api("/api/slots?fresh=1");
      const newId = sd?.strata_last?.id ?? null;
      const idChanged = startLastId === null || (newId !== null && newId !== startLastId);
      if (!sd?.is_processing && idChanged) break;
      await new Promise((r) => setTimeout(r, 150));
    }
    const last = sd?.strata_last;
    if (last?.id !== undefined && last?.id !== null) turnRef.current.lastStrataId = last.id;
    const exactRead = Number(last?.prefill_tok_s || 0);
    const exactWrite = Number(last?.decode_tok_s || 0);
    if (!meta.readFromStrata && usableRead(exactRead)) {
      meta.measuredReadSpeed = exactRead;
      meta.readFromStrata = true;
    }
    if (!meta.writeFromStrata && usableWrite(exactWrite)) {
      meta.measuredWriteSpeed = exactWrite;
      meta.writeFromStrata = true;
    }
  } catch {
    /* yoksay */
  }
}

export function saveMeta(turn) {
  const { meta } = turn;
  if (!(meta.durMs > 0 || meta.contextLen > 0 || meta.inputTokens > 0)) return;
  api(sessionUrl(turn.sid, "/metrics"), {
    method: "POST",
    body: JSON.stringify({ turn_index: turn.assistantTurnIndex, meta }),
  }).catch(() => {});
}
