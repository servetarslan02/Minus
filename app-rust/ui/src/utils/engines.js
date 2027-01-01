/**
 * Modeli çalıştıran motorlar. Yeni motor buraya eklenir; ayarlar, model kartı ve arama bu listeden çalışır.
 * `ready: false` olan motor görünür ama seçilemez. Bir modelin motoru bugün dosyanın bulunduğu yerden gelir:
 * sunucuda modele motor atayan alan yoktur.
 */
export const ENGINES = [
  { id: "strata", name: "Strata", ready: true, note: "" },
  { id: "llama", name: "llama.cpp", ready: false, note: "Henüz hazır değil" },
];
export const ENGINE = Object.fromEntries(ENGINES.map((e) => [e.id, e]));

export const engineOf = (model) => (!model || model.provider === "strata" || model.kind === "strata" ? "strata" : "llama");

/** Ayar hangi motorlarda var: `strata_` ile başlayan yalnız Strata'da, `engines` yazılı olan yazdıklarında, öteki hepsinde. */
export const supports = (field, engine) => (field.engines ? field.engines.includes(engine) : engine === "strata" || !field.key.startsWith("strata_"));

/** Motorların şu anki hâli: kurulu mu (`null`: bilinmiyor), çalışıyor mu, hangi kapıda. */
export function engineList(status, modelsData) {
  const services = status?.services || {};
  const live = {
    strata: { installed: modelsData?.strata_installed ?? null, running: Boolean(services.strata?.running), port: services.strata?.port || modelsData?.strata_port || 0 },
    llama: { installed: status?.checks?.runtime_llama_exe ?? null, running: Boolean(services.llama?.running), port: services.llama?.port || 0 },
  };
  return ENGINES.map((e) => ({ ...e, ...live[e.id], models: (modelsData?.models || []).filter((m) => m.kind !== "embedding" && engineOf(m) === e.id).length }));
}
