import { foldTr } from "../chat/chatHelpers.js";

/** Modelin ekranda yazan adı. */
export const modelTitle = (m) => m?.strata_config?.shape_title || String(m?.name || m?.id || "").replace(/^Strata\s*[—-]\s*/i, "");

/** Sunucunun bildirdiği model kimliğinin ekranda yazan adı; listede yoksa (bulut modeli) kimliğin kendisi. */
export const activeTitle = (models, activeModel) => {
  const m = (models || []).find((x) => x.active_strata) || (models || []).find((x) => isActiveModel(x, activeModel));
  return m && isActiveModel({ ...m, active_strata: false }, activeModel) ? modelTitle(m) : activeModel;
};

export const isActiveModel = (m, activeModel) => Boolean(m.active_strata) || (Boolean(activeModel) && [m.in_ini, m.id, m.strata_config?.model_name].includes(activeModel));

const problemOf = (m) => (m.missing_on_disk ? "Dosyası diskte yok" : m.is_complete === false ? "Dosyaları eksik" : "");

/**
 * Model seçme listesi: kullanılan en üstte, sorunlular en altta, ötekiler ada göre.
 * Arama sözcükleri ad, biçim ve kimlikte herhangi bir sırada bulunur.
 */
export function pickModels(models = [], activeModel = "", query = "") {
  const words = foldTr(query).split(/\s+/).filter(Boolean);
  return models
    .filter((m) => m.kind !== "embedding")
    .filter((m) => words.every((w) => foldTr(`${modelTitle(m)} ${m.id} ${m.quant || ""}`).includes(w)))
    .map((m) => ({
      model: m,
      active: isActiveModel(m, activeModel),
      problem: problemOf(m),
      note: [m.quant, m.size_gb > 0 && `${Number(m.size_gb).toLocaleString("tr-TR")} GB`].filter(Boolean).join(", "),
    }))
    .sort((a, b) => Number(b.active) - Number(a.active) || Number(Boolean(a.problem)) - Number(Boolean(b.problem)) || modelTitle(a.model).localeCompare(modelTitle(b.model), "tr", { numeric: true }));
}
