import { engineList, engineOf } from "./engines.js";

export const shortCtx = (n) => {
  const v = Number(n || 0);
  return !v ? "" : v >= 1048576 ? `${Math.round(v / 1048576)}M` : v >= 1024 ? `${Math.round(v / 1024)}K` : String(v);
};

/** Motorun durumu ve hangi modelin çalıştığı, tek yerden. */
export function engineState(status, modelsData) {
  const svc = status?.services?.strata || {};
  const path = (p) => String(p || "").trim().replace(/\\/g, "/").toLowerCase();
  const id = (v) => String(v || "").trim().toLowerCase();
  const livePath = path(svc.active_config_path || modelsData?.active_strata_config_path);
  const liveId = id(svc.active_model_id || modelsData?.active_strata_model_id) || (livePath ? "" : id(status?.active?.model || modelsData?.active?.model));
  const up = Boolean(svc.running);
  const starting = !up && Boolean(svc.starting);
  const isLive = (m) => {
    // Aynı dosyanın llama.cpp kaydı da aynı adı taşır; Strata'nın çalıştırdığı o değildir.
    if (!m || engineOf(m) !== "strata" || (!up && !starting)) return false;
    if (livePath && path(m.strata_config?.config_path) === livePath) return true;
    if (up ? m.active_strata : m.starting_strata) return true;
    const names = [id(m.id), id(m.strata_config?.model_name)].filter(Boolean);
    return Boolean(liveId) && names.some((n) => n === liveId || n === `strata-${liveId}` || `strata-${n}` === liveId);
  };
  const live = svc.live;
  const doing = !up ? (starting ? "Yükleniyor" : "Kapalı") : live?.state === "reading" ? `Okuyor, ${Math.round(live.prefill_tok_s || 0)} token/sn` : live?.state === "generating" ? `Yazıyor, ${(live.tok_s || 0).toFixed(1)} token/sn` : svc.ready ? "Hazır" : "Bağlandı";
  const llama = status?.services?.llama || {};
  if (!up && !starting && (llama.running || llama.starting)) {
    const activeId = id(status?.active?.model || modelsData?.active?.model);
    const on = Boolean(llama.running);
    return {
      kind: "llama",
      svc: llama,
      up: on,
      starting: !on,
      isLive: (m) => engineOf(m) === "llama" && Boolean(activeId) && [id(m.in_ini), id(m.id)].includes(activeId),
      doing: on ? "Çalışıyor" : "Yükleniyor",
      live: null,
      port: llama.port || 0,
      name: status?.active?.model || "",
    };
  }
  return { kind: "strata", svc, up, starting, isLive, doing, live, port: svc.port || modelsData?.strata_port || 18500, name: svc.active_model_name || svc.active_model_id || "" };
}

/** Bu model şu an açılabilir mi: kurulumu bitmiş ve motoru kurulu. */
export function canStart(m, status) {
  if (engineOf(m) === "strata") return Boolean(m.has_strata_config);
  return !m.missing_on_disk && m.is_complete !== false && engineList(status).find((e) => e.id === "llama").usable;
}
