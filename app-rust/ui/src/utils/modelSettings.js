import { engineOf, supports } from "./engines.js";

/**
 * Bir modelin bütün ayarları. Satırlar, arama, kaydedilmemiş değişiklik ve geri alma bu listeden çalışır.
 * `page` ayarın hangi sayfada durduğunu, `words` aramada geçen teknik adlarını söyler.
 */
const opts = (...list) => list.map((x) => (Array.isArray(x) ? { value: x[0], label: x[1] } : { value: x, label: x }));
const ON_OFF = { type: "switch" };

const KV_DESC = {
  int8: "Varsayılan. Kaliteyi düşürmeden hızlı okur.",
  fp8: "NVIDIA ekran kartları için dengeli seçenek.",
  k8v4: "Uzun sohbette daha az ekran kartı belleği kullanır.",
  q4_0: "En az belleği kullanır, çok uzun sohbetler için.",
  fp16: "Tam hassasiyet. En çok belleği kullanır.",
  auto: "Motor donanıma göre kendisi seçer.",
  q8_0: "8 bit, yüksek hassasiyet.",
  q5_0: "5 bit, dengeli.",
  q4_1: "4 bit, doğruluğu yüksek.",
  nvfp4: "Yeni nesil NVIDIA ekran kartları için.",
};

/** Qwen4'ün tek hızlı yazım ayarı: okurken üç alandan tek değer, yazarken tek değerden üç alan. */
const QWEN4_GUESS = {
  keys: ["strata_mtp_mode", "strata_spec", "strata_drafting"],
  // Hızlı yazım açıkken motor 0 tahmini kabul etmez, 3 kullanır.
  read: (f) => (f.strata_mtp_mode === "off" ? "off" : sameValue(f.strata_spec, 0) || (f.strata_mtp_mode === "auto" && sameValue(f.strata_spec, 3)) ? "auto" : String(f.strata_spec)),
  write: (v, f) => ({
    ...(v === "off" ? { strata_mtp_mode: "off" } : v === "auto" ? { strata_mtp_mode: "auto", strata_spec: "3" } : { strata_mtp_mode: "on", strata_spec: v }),
    // Strata dflash2 seçiliyken MTP'yi kapalı saymaz; kapatınca yöntem de bırakılır.
    ...(v === "off" && f.strata_drafting === "dflash2" ? { strata_drafting: "auto" } : {}),
  }),
};

export const FIELDS = [
  // ---- Yanıtlar
  { key: "ctx-size", page: "answers", group: "Uzunluk", label: "Context uzunluğu", desc: "Modelin bir sohbette aklında tutabileceği en fazla metin. Büyüdükçe daha çok bellek kullanır.", words: "context ctx token bağlam hafıza penceresi", type: "choice", input: true, options: opts(["8192", "8K"], ["32768", "32K"], ["65536", "64K"], ["131072", "128K"], ["262144", "256K"], ["524288", "512K"], ["1048576", "1M"]) },
  { key: "max_tokens", page: "answers", group: "Uzunluk", label: "En uzun yanıt", desc: "Tek yanıtta yazabileceği en fazla kelime parçası (token).", words: "max tokens maksimum yanıt uzunluğu", type: "choice", input: true, options: opts("2048", "4096", "8192", "12288", "16384", "32768") },
  { key: "strata_fit_max_tokens", page: "answers", group: "Uzunluk", label: "Yanıtı kalan alana sığdır", desc: "Yer azaldığında yanıt kısalır. Kapalıyken hata verir.", words: "fit max tokens", ...ON_OFF },
  { key: "reasoning-effort", page: "answers", group: "Düşünme", label: "Düşünme düzeyi", desc: (_, ctx) => `Yanıttan önce ne kadar düşüneceği. Kapalıyken doğrudan yanıtlar.${ctx.qwen4 ? " Qwen4'te Orta ile Yüksek aynı çalışır." : ""}`, words: "reasoning effort thinking", type: "choice", options: opts(["off", "Kapalı"], ["low", "Düşük"], ["medium", "Orta"], ["high", "Yüksek"], ["xhigh", "Çok yüksek"]) },
  { key: "strata_reasoning_budget_tokens", page: "answers", group: "Düşünme", label: "Düşünme sınırı", desc: (f) => (sameValue(f.strata_reasoning_budget_tokens, 0) && f.strata_answer_room !== false ? "Sınırsızken de en uzun yanıtın dörtte biri cevaba ayrılır." : "Bir yanıtta düşünmeye harcayabileceği en fazla token."), words: "reasoning budget", type: "choice", input: true, options: opts(["0", "Sınırsız"], ["1024", "1K"], ["4096", "4K"], ["8192", "8K"], ["16384", "16K"], ["32768", "32K"]) },
  { key: "strata_vision", page: "answers", group: "Görsel", label: "Görsel okuma", desc: "Fotoğrafları ve ekran görüntülerini modele gösterir.", words: "vision mmproj resim", ...ON_OFF },
  { key: "strata_vision_tokens", page: "answers", group: "Görsel", label: "Görsel ayrıntısı", desc: "Yüksek değer küçük yazıları daha iyi okur, daha çok yer tutar.", words: "vision tokens", type: "choice", options: opts("256", "512", "1024", "2048", "4096") },

  // ---- Bellek ve hız
  { key: "strata_resource_profile", page: "engine", group: "Öncelik", label: "Çalışma önceliği", desc: "Dengeli, bilgisayarda başka iş yaparken akıcılığı korur.", words: "resource profile work performance performans kaynak profili", type: "choice", options: opts(["work", "Dengeli"], ["performance", "Performans"]) },
  { key: "strata_vram_reserve", page: "engine", group: "Boş bırakılan bellek", label: "Ekran kartında boş bırak", desc: "Windows ve tarayıcı takılmasın diye ayrılan ekran kartı belleği.", words: "vram reserve güvenlik payı", type: "choice", input: true, unit: "MiB", options: opts("0", "256", "512", "700", "1024", "2048") },
  { key: "strata_ram_keep_gib", page: "engine", group: "Boş bırakılan bellek", label: "RAM'de boş bırak", desc: "Windows için ayrılan sistem belleği. 0 kapatır.", words: "ram keep güvenlik payı", type: "choice", input: true, unit: "GiB", options: opts("0", "1", "2", "4", "5", "8") },
  { key: "strata_kv", page: "engine", group: "KV cache", label: "KV cache biçimi", desc: (f) => KV_DESC[f.strata_kv] || "Sohbetin bellekte hangi hassasiyetle tutulacağı.", words: "kv cache int8 fp8 q4 konuşma hafızası formatı", type: "choice", options: (ctx) => opts(...(ctx.glimmer ? ["auto", "fp16", "q8_0", "q5_0", "q4_1", "nvfp4", "q4_0"] : ["int8", "fp8", "k8v4", "q4_0", "fp16"])) },
  { key: "strata_kv_grow", page: "engine", group: "KV cache", label: "Sohbet uzadıkça büyüt", desc: "Belleği baştan ayırmaz, gerektikçe büyütür. Açınca sabit bölüm kapanır.", words: "kv grow esnek konuşma hafızası", ...ON_OFF, link: (v) => (v ? { strata_kv_resident: "0" } : {}) },
  { key: "strata_kv_resident", page: "engine", group: "KV cache", label: "Ekran kartında sabit bölüm", desc: "Uzun sohbetin ekran kartında kalacak kısmı. Açınca büyüyen bellek kapanır.", words: "kv resident sabit ekran kartı penceresi", type: "choice", options: opts(["0", "Kapalı"], ["20480", "20K"], ["32768", "32K"], ["49152", "48K"], ["65536", "64K"]), link: (v) => (String(v) !== "0" ? { strata_kv_grow: false } : {}) },
  { key: "strata_prompt_cache_spread", page: "engine", group: "KV cache", label: "Hızlı yeniden okuma noktaları", desc: "Özetlemeden sonra sohbetin baştan okunmasını kısaltır.", words: "prompt cache spread önbellek", ...ON_OFF },
  { key: "strata_prefill", page: "engine", group: "Okuma", label: "Okuma parçası", desc: "Uzun metinde bir adımda işlenen parça. Otomatik, boş belleğe bakar.", words: "prefill batch ilk okuma", type: "choice", input: true, options: opts(["auto", "Otomatik"], "2048", "4096", "6144", "8192", ["auto:16384", "oto 16K"], ["auto:32768", "oto 32K"]) },
  { key: "strata_expert_cache", page: "engine", group: "Okuma", label: "Ekran kartındaki uzman katmanlar", desc: "Modelin ne kadarının ekran kartında duracağı. Otomatik önerilir.", words: "expert cache moe uzman önbelleği", type: "choice", input: true, options: opts(["auto", "Otomatik"], "0", "1024", "2048", "4096", "8192") },
  { key: "strata_vram_elastic", page: "engine", group: "Okuma", label: "Uzman katmanları doluluğa göre ayarla", desc: "Ekran kartı doldukça çalışırken kendisi küçültür.", words: "vram elastic esnek", ...ON_OFF },
  {
    key: "strata_mtp_mode", page: "engine", group: "Hızlı yazım", label: "Hızlı yazım (MTP)", words: "mtp speculative drafting spec tahmin yöntemi adım başına", type: "choice",
    desc: (_, ctx) => (ctx.qwen4 ? "Bir adımda birkaç kelime parçasını birden tahmin eder. Sayı, adım başına tahmindir. Kapatmak yaklaşık 1 GB ekran kartı belleği açar." : "Birkaç kelimeyi birden tahmin ederek yazar. Kapatmak yaklaşık 1 GB ekran kartı belleği açar."),
    options: (ctx) => (ctx.qwen4 ? opts(["auto", "Otomatik"], "2", "3", "4", "6", "8", ["off", "Kapalı"]) : opts(["auto", "Otomatik"], ["on", "Açık"], ["off", "Kapalı"])),
    // Qwen4'te tahmin yöntemi, MTP ve adım sayısı aynı şeyi yönetir; üçü tek ayardır.
    join: (ctx) => (ctx.qwen4 ? QWEN4_GUESS : null),
  },
  { key: "strata_drafting", page: "engine", group: "Hızlı yazım", label: "Tahmin yöntemi", desc: "Kelimeleri önceden tahmin eden yöntem.", words: "drafting dflash2 mtp", type: "choice", options: opts(["auto", "Otomatik"], "mtp", "dflash2", ["off", "Kapalı"]), hidden: (ctx) => ctx.qwen4 },
  { key: "strata_spec", page: "engine", group: "Hızlı yazım", label: "Adım başına tahmin", desc: "Her adımda kaç parça tahmin edileceği.", words: "spec tahmin adımı", type: "choice", options: opts(["0", "Kapalı"], "1", "2", "3", "4"), hidden: (ctx) => ctx.qwen4 },
  { key: "strata_spec_min_p", page: "engine", group: "Hızlı yazım", label: "Tahmini kabul eşiği", desc: "Bu orandan daha emin olduğu tahminleri kullanır.", words: "spec min p güven eşiği", type: "choice", input: true, options: opts("0.3", "0.45", "0.5", "0.6", "0.7") },
  { key: "strata_batch_mtp", page: "engine", group: "Hızlı yazım", label: "Çoklu istekte hızlı yazım", desc: "Yalnız aynı anda 2 ve daha çok istek yanıtlanırken işe yarar.", words: "batch mtp", ...ON_OFF },

  // ---- Örnekleme
  { key: "temp", page: "sampling", group: "Çeşitlilik", label: "Yaratıcılık", desc: "Düşük değer tutarlı, yüksek değer daha çeşitli yanıt verir.", words: "temperature sıcaklık", type: "range", min: 0, max: 2, step: 0.05, digits: 2 },
  { key: "top-p", page: "sampling", group: "Çeşitlilik", label: "Top-p", desc: "Toplam olasılığı bu orana ulaşan kelimelerden seçer.", words: "top_p kelime seçim eşiği", type: "range", min: 0.05, max: 1, step: 0.01, digits: 2 },
  { key: "strata_min_p", page: "sampling", group: "Çeşitlilik", label: "Min-p", desc: "En olası kelimeye göre bu oranın altında kalanları eler.", words: "min_p kelime seçim eşiği", type: "range", min: 0, max: 1, step: 0.01, digits: 2 },
  { key: "top-k", page: "sampling", group: "Çeşitlilik", label: "Top-k", desc: "Her adımda bakılan en olası kelime sayısı.", words: "top_k aday kelime sayısı", type: "range", min: 1, max: 64, step: 1, digits: 0 },
  { key: "strata_seed", page: "sampling", group: "Çeşitlilik", label: "Rastgelelik tohumu", desc: "Aynı sayı aynı yanıtı üretir. Boşken rastgele.", words: "seed tohum", type: "text", placeholder: "rastgele", width: 120 },
  { key: "strata_repetition_penalty", page: "sampling", group: "Tekrarı önleme", label: "Tekrar cezası", desc: "Aynı kelimeyi yeniden kullanmayı zorlaştırır. 1 etkisizdir.", words: "repetition penalty", type: "range", min: 0.8, max: 2, step: 0.05, digits: 2 },
  { key: "strata_presence_penalty", page: "sampling", group: "Tekrarı önleme", label: "Konu cezası", desc: "Bir kez geçen kelimeden uzaklaştırır.", words: "presence penalty", type: "range", min: 0, max: 2, step: 0.05, digits: 2 },
  { key: "strata_frequency_penalty", page: "sampling", group: "Tekrarı önleme", label: "Sıklık cezası", desc: "Çok geçen kelimeden uzaklaştırır.", words: "frequency penalty", type: "range", min: 0, max: 2, step: 0.05, digits: 2 },
  { key: "strata_penalty_last_n", page: "sampling", group: "Tekrarı önleme", label: "Geriye bakılan parça", desc: "Cezaların baktığı son token sayısı.", words: "penalty last n tekrar kontrol penceresi", type: "choice", options: opts("64", "128", "256", "512") },

  // ---- Sunucu
  { key: "strata_idle_unload_s", page: "server", group: "Açılma ve kapanma", label: "Boştayken belleği boşalt", desc: "Bu süre kullanılmazsa model ekran kartından çıkar.", words: "idle unload boşta kapatma", type: "choice", options: opts(["0", "Hiçbir zaman"], ["300", "5 dk"], ["900", "15 dk"], ["1800", "30 dk"], ["3600", "1 saat"]) },
  { key: "strata_lazy_load", page: "server", group: "Açılma ve kapanma", label: "İlk soruda yükle", desc: "Model açılışta değil, ilk mesajda yüklenir.", words: "lazy load ihtiyaçta yükle", ...ON_OFF },
  { key: "strata_parallel", page: "server", group: "İstekler", label: "Aynı anda yanıtlanan istek", desc: "Sayı arttıkça daha çok bellek kullanır.", words: "parallel eşzamanlı", type: "choice", options: opts("1", "2", "4", "8") },
  { key: "strata_engine_silence_s", page: "server", group: "İstekler", label: "Sessiz kalırsa durdur", desc: "Motor bu süre yanıt vermezse istek kesilir.", words: "engine silence zaman aşımı timeout", type: "choice", options: opts(["0", "Hep bekle"], ["60", "1 dk"], ["180", "3 dk"], ["300", "5 dk"], ["600", "10 dk"]) },
  { key: "strata_api_monitor", page: "server", group: "İstekler", label: "Son istekleri kaydet", desc: "Son 100 isteği izlemek için saklar.", words: "api monitor izleme istek kaydı", ...ON_OFF },
  { key: "strata_vision_min_tokens", page: "server", group: "Uyumluluk", label: "En az görsel ayrıntısı", desc: "Küçük görsellere de en az bu kadar yer ayırır.", words: "vision min tokens", type: "choice", options: opts("0", "64", "128", "256") },
  { key: "strata_effort_position", page: "server", group: "Uyumluluk", label: "Düşünme ayarının yeri", desc: (f, ctx) => (ctx.qwen4 ? "Qwen4 ailesinde her zaman başta durur." : "Sondayken düzeyi değiştirmek sohbet önbelleğini bozmaz."), words: "effort position", type: "choice", options: opts(["start", "Başta"], ["end", "Sonda"]), locked: (ctx) => ctx.qwen4, hidden: (ctx) => ctx.qwen4 && ctx.advanced },
  { key: "strata_anthropic_thinking", page: "server", group: "Uyumluluk", label: "Claude uyumlu isteklerde düşünme", desc: "Yalnız Strata'ya doğrudan bağlanan programlar için; Minus düzeyi her istekte kendisi yazar.", words: "anthropic thinking v1/messages", type: "choice", options: opts(["model", "Modelin ayarı"], ["on_request", "Yalnız istenince"]) },
  { key: "strata_aliases", page: "server", group: "Uyumluluk", label: "Başka adlar", desc: "Dış programların bu modeli çağırabileceği adlar, virgülle.", words: "aliases alternatif model adları", type: "text", placeholder: "qwen4, local-default", width: 260 },

  // ---- Yalnız llama.cpp: değerleri okunup saklanır, motor hazır olunca görünür
  { key: "n-gpu-layers", engines: ["llama"], page: "engine", group: "Ekran kartı", label: "Ekran kartındaki katman", desc: "Modelin kaç katmanının ekran kartında duracağı.", words: "gpu layers ngl", type: "choice", input: true, options: opts(["auto", "Otomatik"], ["all", "Hepsi"], ["0", "Hiçbiri"]) },
  { key: "flash-attn", engines: ["llama"], page: "engine", group: "Ekran kartı", label: "Hızlı dikkat", desc: "Uzun sohbette daha az bellek kullanır.", words: "flash attention", type: "choice", options: opts(["on", "Açık"], ["off", "Kapalı"], ["auto", "Otomatik"]) },
  { key: "cache-type-k", engines: ["llama"], page: "engine", group: "KV cache", label: "Anahtar biçimi", desc: "KV cache'in anahtar kısmı.", words: "cache type k kv", type: "choice", options: opts("q4_0", "q8_0", "f16") },
  { key: "cache-type-v", engines: ["llama"], page: "engine", group: "KV cache", label: "Değer biçimi", desc: "KV cache'in değer kısmı.", words: "cache type v kv", type: "choice", options: opts("q4_0", "q8_0", "f16") },
  { key: "batch-size", engines: ["llama"], page: "engine", group: "Okuma", label: "Okuma grubu", desc: "Uzun metinde bir adımda alınan parça.", words: "batch size", type: "choice", input: true, options: opts("512", "1024", "2048") },
  { key: "ubatch-size", engines: ["llama"], page: "engine", group: "Okuma", label: "İşleme grubu", desc: "Ekran kartına bir kerede giden parça.", words: "ubatch size", type: "choice", input: true, options: opts("256", "512", "1024") },
  { key: "parallel", engines: ["llama"], page: "server", group: "İstekler", label: "Aynı anda yanıtlanan istek", desc: "Sayı arttıkça daha çok bellek kullanır.", words: "parallel eşzamanlı", type: "choice", options: opts("1", "2", "4", "8") },
];
/** Strata'nın ender gereken seçenekleri. Yalnız sunucu `strata_config.advanced` gönderiyorsa görünür ve kaydedilir. */
export const ADVANCED = [
  { key: "strata_answer_room", page: "advanced", group: "Düşünme", label: "Cevaba yer ayır", desc: "Düşünme uzasa da cevap için yer kalır. Kapatınca cevap yarım kalabilir.", words: "answer room", ...ON_OFF },
  { key: "strata_loop_recovery", page: "advanced", group: "Düşünme", label: "Düşünürken döngüye girerse", desc: "Aynı şeyleri yineleyen düşünmeyi yakalar. Yinelenen kodu da döngü sanabilir.", words: "loop recovery reasoning döngü", type: "choice", options: opts(["off", "Karışma"], ["stop", "Durdur"], ["recover", "Cevaba geçir"]) },
  { key: "strata_level_at_end", page: "advanced", group: "Düşünme", label: "Düzey değişse de sohbet baştan okunmasın", desc: "Uzun sohbette düşünme düzeyini değiştirince beklemezsin. Yanıt biraz değişebilir.", words: "level at end effort position tail", ...ON_OFF, hidden: (ctx) => !ctx.qwen4 },
  { key: "strata_repeat_stop_tokens", page: "advanced", group: "Yanıt", label: "Aynı parçayı yineleyince durdur", desc: "Bu kadar token boyunca aynı parça yinelenirse yanıt kesilir.", words: "repeat stop tokens", type: "choice", input: true, options: opts("128", "256", "512", "1024") },
  { key: "strata_deterministic", page: "advanced", group: "Yanıt", label: "Hep aynı yanıt", desc: "Aynı soruya aynı yanıtı verir, karşılaştırma için. Strata'ya göre yazmayı yaklaşık %3 yavaşlatır.", words: "deterministic", ...ON_OFF },
  { key: "strata_chat_cache_mib", page: "advanced", group: "RAM'de bekleyen sohbetler", label: "Ayrılan RAM", desc: "Sohbetler arasında geçince baştan okumamak için. 16 GB RAM'de Otomatik kalsın.", words: "conversation cache mib", type: "choice", input: true, unit: "MiB", options: opts(["auto", "Otomatik"], "2048", "4096", "8192") },
  { key: "strata_chat_cache_slots", page: "advanced", group: "RAM'de bekleyen sohbetler", label: "En çok sohbet", desc: "Kaç sohbetin hazır bekleyeceği.", words: "conversation cache slots", type: "choice", options: opts("2", "4", "8", "16") },
  { key: "strata_extra_args", page: "advanced", group: "Ek seçenekler", label: "Ek motor seçenekleri", desc: "Strata'nın ekranda olmayan seçenekleri. Yanlış yazılan seçenek modelin açılmasını engelleyebilir.", words: "user args bayrak flag extra", type: "text", placeholder: "--ad değer", width: 260 },
];
/** Strata ayarı değil, Minus'un kendi ayarı: ayrı bir istekle kaydedilir. */
const COMPACTION = { key: "compaction_threshold", label: "Dolunca özetle", type: "choice", input: true, options: opts(["70", "%70"], ["80", "%80"], ["90", "%90"], ["95", "%95"]) };

export const fieldsFor = (engine) => FIELDS.filter((f) => supports(f, engine));
export const FIELD = Object.fromEntries([...FIELDS, ...ADVANCED, COMPACTION].map((f) => [f.key, f]));

/** Modelin ailesi ve sunucunun neleri desteklediği; alanların görünürlüğü ve seçenekleri buna bakar. */
export function traitsOf(model) {
  const sc = model?.strata_config;
  const arch = String(sc?.arch || "").toLowerCase();
  const name = `${model?.id || ""} ${model?.name || ""}`;
  const glimmer = /glimmer/i.test(`${name} ${arch}`);
  // Qwen4 kuralları Strata'nın Qwen4 motoruna aittir; mimari yazmıyorsa ada bakılır.
  const qwen4 = !glimmer && (arch && arch !== "strata" ? arch.startsWith("qwen4exp") : /qwen4/i.test(name));
  return { glimmer, qwen4, advanced: Boolean(sc?.advanced) };
}
/** Bu modelde gerçekten bir şey değiştiren ayarlar. */
export function fieldsOf(model) {
  const ctx = traitsOf(model);
  const engine = engineOf(model);
  return [...fieldsFor(engine), ...(engine === "strata" && ctx.advanced ? ADVANCED : [])].filter((f) => !f.hidden?.(ctx));
}
/** Yüzde olarak yazılmış özetleme eşiği; `0.95` ve `95` aynıdır. */
export const percentOf = (raw) => {
  const n = Number(raw) || 0.95;
  return Math.min(98, Math.max(50, Math.round(n <= 1 ? n * 100 : n)));
};

/** Tek dokunuşla birlikte değişen örnekleme ayarları. */
export const SAMPLING_PRESETS = [
  { id: "kod", label: "Kod", desc: "Tutarlı", set: { temp: "0.2", "top-p": "0.85", "top-k": "40", strata_min_p: "0.05", strata_repetition_penalty: "1.0" } },
  { id: "dengeli", label: "Dengeli", desc: "Günlük kullanım", set: { temp: "0.7", "top-p": "0.95", "top-k": "64", strata_min_p: "0.0", strata_repetition_penalty: "1.0" } },
  { id: "yaratici", label: "Yaratıcı", desc: "Daha çeşitli", set: { temp: "1.0", "top-p": "0.98", "top-k": "64", strata_min_p: "0.0", strata_repetition_penalty: "1.05" } },
].map((p) => ({ ...p, set: { ...p.set, strata_presence_penalty: "0.0", strata_frequency_penalty: "0.0", strata_penalty_last_n: "64" } }));

/** Sayılar yazılışına göre değil değerine göre karşılaştırılır: "1.0" ile "1" aynıdır. */
export function sameValue(a, b) {
  if (typeof a === "boolean" || typeof b === "boolean") return Boolean(a) === Boolean(b);
  const [x, y] = [String(a ?? "").trim(), String(b ?? "").trim()];
  return x === y || (x !== "" && y !== "" && Number(x) === Number(y));
}
/** Profil, bu model için ölçülmüş en hızlı ayarlarda mı? `fastest` sunucudan gelir. */
export const isFastest = (form, fastest) => Object.entries(fastest || {}).every(([k, v]) => sameValue(form[k], v));
export const presetOf = (form) => SAMPLING_PRESETS.find((p) => Object.entries(p.set).every(([k, v]) => sameValue(form[k], v)))?.id || "";

export const modelKey = (m) => (m ? String(m.strata_config?.config_path || `${m.id}|${m.path || ""}`).toLowerCase() : "");

/** Modelin diskteki ayarları. `star`, modeller.ini içindeki ortak bölümdür. */
export function savedForm(m, star = {}) {
  const ic = m.ini_config || {};
  const yc = m.yaml_config || {};
  const sc = m.strata_config || {};
  const provider = yc.provider_opts || {};
  const samp = sc.sampling || {};
  const text = (...values) => String(values.find((v) => v !== undefined && v !== null) ?? "");
  const effort = String(sc.effort || ic["reasoning-effort"] || provider.extra_body?.chat_template_kwargs?.reasoning_effort || star["reasoning-effort"] || "high");
  const level = effort === "none" ? "off" : effort;
  return {
    id: m.in_ini || m.id,
    path: m.path || "",
    mmproj: ic.mmproj || m.suggested_mmproj || "",
    "ctx-size": text(sc.max_context, ic["ctx-size"], provider.context_size, star["ctx-size"], 131072),
    max_tokens: text(yc.max_tokens, ic.max_tokens, 12288),
    "n-gpu-layers": text(ic["n-gpu-layers"], star["n-gpu-layers"], "auto"),
    "flash-attn": text(ic["flash-attn"], star["flash-attn"], "on"),
    "cache-type-k": text(ic["cache-type-k"], star["cache-type-k"], "q4_0"),
    "cache-type-v": text(ic["cache-type-v"], star["cache-type-v"], "q4_0"),
    "batch-size": text(ic["batch-size"], star["batch-size"], 512),
    "ubatch-size": text(ic["ubatch-size"], star["ubatch-size"], 512),
    parallel: text(ic.parallel, star.parallel, 1),
    temp: text(samp.temperature, ic.temp, yc.temperature, star.temp, 0.8),
    "top-p": text(samp.top_p, ic["top-p"], yc.top_p, star["top-p"], 0.95),
    "top-k": text(samp.top_k, ic["top-k"], provider.top_k, star["top-k"], 64),
    compaction_threshold: String(percentOf(yc.compaction_threshold ?? ic.compaction_threshold)),
    "reasoning-effort": ["off", "low", "medium", "high", "xhigh", "max"].includes(level) ? level : "high",
    strata_config_path: sc.config_path || "",
    strata_kv: String(sc.kv || "int8"),
    strata_kv_grow: Boolean(sc.kv_grow),
    strata_kv_resident: text(sc.kv_resident, 0),
    strata_prompt_cache_spread: Boolean(sc.prompt_cache_spread),
    strata_vram_elastic: Boolean(sc.vram_elastic),
    strata_mtp_mode: String(sc.mtp_mode || "auto"),
    strata_drafting: String(sc.drafting || "auto"),
    strata_batch_mtp: Boolean(sc.batch_mtp),
    strata_parallel: text(sc.parallel, 1),
    strata_reasoning_budget_tokens: text(sc.reasoning_budget_tokens, 0),
    strata_fit_max_tokens: Boolean(sc.fit_max_tokens ?? true),
    strata_effort_position: String(sc.effort_position || "start"),
    strata_anthropic_thinking: String(sc.anthropic_thinking || "model"),
    strata_idle_unload_s: text(sc.idle_unload_s, 0),
    strata_lazy_load: Boolean(sc.lazy_load),
    strata_engine_silence_s: text(sc.engine_silence_s, 300),
    strata_api_monitor: Boolean(sc.api_monitor),
    strata_aliases: String(sc.aliases || ""),
    strata_vision_tokens: text(sc.vision_tokens, 1024),
    strata_vision_min_tokens: text(sc.vision_min_tokens, 0),
    strata_min_p: text(samp.min_p, 0),
    strata_repetition_penalty: text(samp.repetition_penalty, "1.0"),
    strata_presence_penalty: text(samp.presence_penalty, 0),
    strata_frequency_penalty: text(samp.frequency_penalty, 0),
    strata_penalty_last_n: text(samp.penalty_last_n, 64),
    strata_seed: text(samp.seed),
    strata_expert_cache: String(sc.expert_cache || "auto"),
    strata_vram_reserve: text(sc.vram_reserve_mib, 512),
    strata_prefill: text(sc.prefill, 4096),
    strata_spec: text(sc.spec, 3),
    strata_spec_min_p: text(sc.spec_min_p, "0.5"),
    strata_resource_profile: sc.resource_profile === "performance" ? "performance" : "work",
    strata_vision: Boolean(sc.vision ?? true),
    strata_ram_keep_gib: text(sc.ram_keep_gib, 5),
    ...Object.fromEntries(ADVANCED.filter(({ key }) => sc.advanced?.[key.slice(7)] !== undefined).map(({ key, type }) => [key, type === "switch" ? Boolean(sc.advanced[key.slice(7)]) : text(sc.advanced[key.slice(7)])])),
  };
}

/** Yazılan değişiklikleri taslağa ekler; diskteki hâline dönen ayar taslaktan düşer. `undefined` ayarı geri alır. */
export function applyEdits(draft, patch, saved) {
  const next = { ...draft };
  for (const [key, value] of Object.entries(patch)) {
    for (const [k, v] of Object.entries({ [key]: value, ...(value === undefined ? {} : FIELD[key]?.link?.(value)) })) {
      if (v === undefined || sameValue(v, saved[k])) delete next[k];
      else next[k] = v;
    }
  }
  return next;
}

/** Motorun bu ayarlarla başlayacağı komut. */
export function enginePreview(form, port, userArgs = []) {
  const on = (key, flag) => (form[key] ? [flag] : []);
  const parts = [
    `STRATA_RAM_KEEP_GIB=${form.strata_ram_keep_gib || "5"}`,
    `strata --serve --port ${port}`,
    `--max-context ${form["ctx-size"] || "262144"}`,
    `--kv ${form.strata_kv || "int8"}`,
    ...on("strata_kv_grow", "--kv-grow"),
    ...(String(form.strata_kv_resident || "0") !== "0" ? [`--kv-resident ${form.strata_kv_resident}`] : []),
    ...on("strata_prompt_cache_spread", "--prompt-cache-spread"),
    ...on("strata_vram_elastic", "--vram-elastic"),
    ...on("strata_batch_mtp", "--batch-mtp"),
    ...(Number(form.strata_parallel || 1) > 1 ? [`--parallel ${form.strata_parallel}`] : []),
    `--prefill ${form.strata_prefill || "4096"}`,
    `--expert-cache ${form.strata_expert_cache || "auto"}`,
    `--vram-reserve-mib ${form.strata_vram_reserve || "512"}`,
    `--spec ${form.strata_spec ?? "3"}`,
    `--spec-min-p ${form.strata_spec_min_p || "0.5"}`,
    ...on("strata_vision", "--vision"),
  ];
  const known = new Set(parts.map((p) => p.split(" ")[0]));
  for (let i = 0; i < userArgs.length; i += 1) {
    const flag = String(userArgs[i] ?? "").trim();
    if (!flag.startsWith("--")) continue;
    const value = userArgs[i + 1] !== undefined && !String(userArgs[i + 1]).startsWith("--") ? String(userArgs[++i]) : null;
    if (known.has(flag)) continue;
    known.add(flag);
    parts.push(value === null ? flag : `${flag} ${value}`);
  }
  return parts.join(" ");
}
