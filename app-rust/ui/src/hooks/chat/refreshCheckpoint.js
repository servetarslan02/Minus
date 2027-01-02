import { api } from "../../api.js";
import { sessionUrl } from "../../utils/app/sessionUrl.js";

/** Yarım kalan işin devam düğmesi her durdurmadan sonra yeniden gelir; kayıt turun sonunda yazıldığı için biraz beklenir. */
export async function refreshCheckpoint(deps, sid, gen) {
  for (const wait of [300, 1200, 3000]) {
    await new Promise((r) => setTimeout(r, wait));
    const r = await api(sessionUrl(sid, "/checkpoint")).catch(() => null);
    if (deps.activeSessionRef.current !== sid || deps.streamGenRef.current !== gen || deps.streamingRef?.current) return;
    deps.setLatestCheckpoint?.(r?.checkpoint || null);
    if (r?.checkpoint && r.checkpoint.status !== "running") return;
  }
}
