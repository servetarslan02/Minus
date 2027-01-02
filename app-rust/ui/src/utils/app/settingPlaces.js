import { foldTr } from "../chat/chatHelpers.js";
import { ENGINES } from "../engine/engines.js";
import { ADVANCED, FIELDS, fieldsFor } from "../engine/modelSettings.js";

/** Model ayarlarının sekmeleri; satırlar yazıldıkları sırayla çizilir. */
export const MODEL_TABS = [
  { id: "general", label: "Genel", keys: ["ctx-size", "max_tokens", "strata_fit_max_tokens", "strata_resource_profile", "reasoning-effort", "strata_reasoning_budget_tokens", "strata_effort_position", "strata_anthropic_thinking", "compaction_threshold"] },
  { id: "memory", label: "Bellek", keys: ["strata_kv", "strata_kv_grow", "strata_kv_resident", "strata_prompt_cache_spread", "strata_vram_elastic", "strata_prefill", "strata_expert_cache", "strata_vram_reserve", "strata_ram_keep_gib", "n-gpu-layers", "flash-attn", "cache-type-k", "cache-type-v", "batch-size", "ubatch-size"] },
  { id: "serving", label: "Hız ve görsel", keys: ["strata_mtp_mode", "strata_drafting", "strata_spec", "strata_spec_min_p", "strata_batch_mtp", "strata_vision", "strata_vision_tokens", "strata_vision_min_tokens", "strata_parallel", "parallel", "strata_idle_unload_s", "strata_lazy_load", "strata_engine_silence_s", "strata_api_monitor", "strata_aliases"] },
  { id: "sampling", label: "Yanıt üslubu", keys: ["temp", "top-p", "strata_min_p", "top-k", "strata_repetition_penalty", "strata_presence_penalty", "strata_frequency_penalty", "strata_penalty_last_n", "strata_seed"] },
  { id: "advanced", label: "Gelişmiş", keys: ADVANCED.map((f) => f.key) },
];

/** Satırların Stüdyo'daki adları; burada olmayan kendi adıyla görünür. */
const TITLES = {
  "ctx-size": "Context uzunluğu", max_tokens: "Maksimum Yanıt Uzunluğu", strata_fit_max_tokens: "Yanıtı Kalan Alana Sığdır", strata_resource_profile: "Kaynak Kullanım Profili", "reasoning-effort": "Düşünme Düzeyi", strata_reasoning_budget_tokens: "Düşünme Sınırı", strata_effort_position: "Düşünme Ayarının Konumu", strata_anthropic_thinking: "Claude Uyumlu Düşünme Kuralı", compaction_threshold: "Context özetleme",
  strata_kv: "KV cache biçimi", strata_kv_grow: "Esnek KV cache", strata_kv_resident: "Sabit Ekran Kartı Penceresi", strata_prompt_cache_spread: "Hızlı Yeniden Okuma Noktaları", strata_vram_elastic: "Esnek Ekran Kartı Uzman Önbelleği", strata_prefill: "İlk Okuma Parça Boyutu", strata_expert_cache: "Uzman Önbelleği", strata_vram_reserve: "Ekran Kartı Güvenlik Payı", strata_ram_keep_gib: "RAM Güvenlik Payı",
  strata_mtp_mode: "Hızlı Yazım Katmanı (MTP)", strata_drafting: "Hızlı Yazım Yöntemi", strata_spec: "Tahmin Adımı", strata_spec_min_p: "Tahmin Güven Eşiği", strata_batch_mtp: "Çoklu İstek İçin Hızlı Yazım", strata_vision: "Görsel Okuma Desteği", strata_vision_tokens: "Görsel Detay Sınırı", strata_vision_min_tokens: "En Az Görsel Detayı", strata_parallel: "Aynı Anda İşlenen İstek Sayısı", strata_idle_unload_s: "Boşta Kapatma", strata_lazy_load: "İhtiyaçta Yükleme", strata_engine_silence_s: "Yanıt Zaman Aşımı", strata_api_monitor: "İstek Kaydı", strata_aliases: "Alternatif Model Adları",
  temp: "Yaratıcılık (Sıcaklık)", "top-p": "Kelime Seçim Eşiği (Top-P)", strata_min_p: "En Düşük Olasılık (Min-P)", "top-k": "Aday Kelime Sayısı (Top-K)", strata_repetition_penalty: "Tekrar Cezası", strata_presence_penalty: "Konu Cezası", strata_frequency_penalty: "Sıklık Cezası", strata_penalty_last_n: "Tekrar Kontrol Penceresi", strata_seed: "Rastgelelik Tohumu",
};
export const settingTitle = (f) => TITLES[f.key] || f.label;

/** Ayarlar'ın sayfaları, menüdeki adlarıyla. */
export const TABS = {
  models: "Modeller",
  "model-settings": "Model ayarları",
  cloud: "Bulut modeller",
  characters: "Karakterler",
  rules: "Kurallar",
  skills: "Beceriler",
  memory: "Hafıza",
  templates: "Şablonlar",
  voice: "Ses",
  notes: "Notlar",
  todos: "Yapılacaklar",
  documents: "Belgeler",
  schedule: "Zamanlama",
  tools: "Araçlar",
  mcp: "MCP sunucuları",
  web: "Web ve tarayıcı",
  gateway: "API ve dış ajanlar",
  remote: "Uzaktan erişim",
  appearance: "Görünüm",
  maintenance: "Bakım",
  backups: "Yedekler",
  files: "Dosya geçmişi",
  console: "Konsol",
  logs: "Kayıtlar",
};
const SUBS = { files: "Dosyalar", profiles: "Profiller", add: "Ekle", source: "Arama kaynağı", requests: "Gelen istekler", git: "Git durumu", episodic: "Görev geçmişi", graph: "Bilgi grafı", ...Object.fromEntries(MODEL_TABS.map((t) => [t.id, t.label])) };

/** Sohbet komutlarının kullandığı kısa adlar. */
const NAMES = { agent: "rules", assistant: "rules", apps: "gateway", proxy: "gateway", v4hub: "gateway", docs: "documents", rag: "documents", automation: "schedule", tasks: "schedule", system: "maintenance" };
/** `sayfa`, `sayfa/sekme` ya da `sayfa/sekme#satır`. Bilinmeyen ad Modeller'i açar. */
export function placeOf(target) {
  const [path, item = ""] = String(target || "models").split("#");
  const [tab, sub = ""] = (NAMES[path] || path).split("/");
  return TABS[tab] ? { tab, sub, item } : { tab: "models", sub: "", item: "" };
}

const item = (place, label, words = "") => ({ place, label, words });
const OTHER = [
  ...Object.entries(TABS).map(([id, label]) => item(id, label)),
  item("models#engine-status", "Modeli başlat, durdur, yeniden başlat", "motor strata vram gpu cpu ram disk ekran kartı kullanım"),
  item("models#model-list", "Model seç", "değiştir geç quant"),
  item("models#model-add", "Model ekle", "gguf strata klasör tara profil oluştur içe aktar"),
  item("models#engine-update", "Strata güncellemesi", "sürüm yeni versiyon indir"),
  item("models#compare", "Modelleri karşılaştır", "yan yana arena kıyasla"),
  item("model-settings/memory#ssd-guard", "SSD ısınma koruması", "io guard disk hız limiti"),
  item("model-settings/memory#ssd-limit", "SSD hız sınırı", "mb/s io guard"),
  item("model-settings/sampling#preset", "Hızlı örnekleme profili", "kod dengeli yaratıcı hazır"),
  item("model-settings/files#model-files", "Model dosyaları ve profil", "shard mmproj mtp loop ple yol düzenle sil"),
  item("model-settings/files#engine-command", "Motorun başlatma komutu", "bayrak flag önizleme"),
  item("cloud", "Bulut sağlayıcı ve API anahtarı", "gemini openai anthropic claude cloudflare openrouter api key özel uyumlu"),
  item("characters#character-new", "Yeni karakter", "rol kişilik sistem talimatı persona model karakteri"),
  item("rules", "Davranış kuralları", "kurallar.md sistem yönergesi"),
  item("rules/profiles", "Model çalışma profilleri", "qwen4.yaml yaml asistan ayar dosyası"),
  item("rules#self-review", "Büyük işleri bitirmeden dene", "eleştiri denetim kontrol test doğrula self review"),
  item("skills", "Yeni beceri", "skill.md yönerge"),
  item("memory", "Hafızaya bilgi ekle", "hatırla kalıcı kayıt kategori ara sil"),
  item("memory", "Hafızayı birleştir ve yedekle", "consolidate prune backup eskileri arşivle"),
  item("memory#memory-archive-toggle", "Hafıza arşivi", "kayıtları arşivle arşivdekiler geri getir"),
  item("memory#auto-learn", "Sohbetten kendiliğinden öğren", "otomatik çıkarım auto extract"),
  item("memory/episodic", "Görev geçmişi", "epizodik sohbeti özetleme ders çıkar"),
  item("memory/graph", "Bilgi ilişkileri", "graf özne nesne"),
  item("templates", "Komut şablonları", "hazır prompt"),
  item("voice", "Konuşma tanıma ve seslendirme", "mikrofon ses dene oku sesli okuma"),
  item("voice#auto-speak", "Yanıtları sesli oku", "seslendir otomatik tts"),
  item("notes", "Yeni not", "markdown defter"),
  item("todos", "Görev ekle", "görev panosu todo"),
  item("documents", "Belgelerde ara", "rag karma arama pdf docx indeks"),
  item("documents/add", "Belge ekle", "klasör dosya yükle pdf docx indeksle senkronize"),
  item("documents/add#index-chats", "Sohbetleri aranabilir yap", "sohbet arşivle indeksle rag"),
  item("documents/source", "Anlam araması kaynağı", "embedding gemini cloudflare yerel 18084 api anahtarı"),
  item("schedule", "Zamanlanmış görevler", "cron saat her gün bir kez duraklat"),
  item("schedule", "Arka plan araçları", "iptal çalışan"),
  item("tools", "Araçları dene", "katalog şema json çalıştır"),
  item("mcp", "MCP sunucusu ekle", "stdio http npx aç kapat sil"),
  item("mcp#mcp-import", "MCP içe aktar", "claude desktop cursor json"),
  item("web#web-search", "Web aramasında yedek kaynak", "duckduckgo exa internet arama fallback"),
  item("web", "Tarayıcı ayarı", "tarayici-ayar json chrome"),
  item("gateway", "Claude Code, Codex, OpenCode, Aider", "dış ajan başlatma komutu lean powershell proxy"),
  item("gateway", "API adresleri", "v1 chat completions messages responses mcp"),
  item("gateway/requests", "Gelen istekler", "izleyici önbellek hız istatistik"),
  item("remote", "Telefonla bağlan", "karekod qr mobil"),
  item("remote", "Erişim anahtarları", "api key tam kullanım"),
  item("remote", "Yerel ağa açma ve internet tüneli", "lan cloudflare tunnel"),
  item("appearance#theme", "Tema", "koyu açık karanlık aydınlık renk görünüm"),
  item("model-settings/general#fastest", "En hızlı ayarlar", "hız profili okuma yazma token saniye performans varsayılan"),
  item("maintenance", "Sağlık kontrolü", "denetle rapor bakım"),
  item("maintenance", "Kayıtları arşivle", "log rotasyonu"),
  item("maintenance", "Eski görselleri temizle", "geçici dosya 15 gün oto bakım"),
  item("maintenance", "Eski sohbetleri tara", "sil temizle"),
  item("maintenance", "Araç önbelleği", "cache temizle"),
  item("backups", "Tam yedek al", "yedekle backup geri yükle"),
  item("files", "Dosyaları geri al", "dosya geçmişi sürüm undo"),
  item("console", "PowerShell komutu çalıştır", "terminal shell port ram disk konsol"),
  item("console/git", "Proje git durumu", "status diff log branch"),
  item("logs", "Kayıt dosyaları", "log hata"),
];

const tabOfKey = Object.fromEntries(MODEL_TABS.flatMap((t) => t.keys.map((k) => [k, t.id])));
export const INDEX = [
  ...OTHER,
  ...[...FIELDS, ...ADVANCED].map((f) => ({ key: f.key, place: `model-settings/${tabOfKey[f.key]}#${f.key}`, label: settingTitle(f), words: `${f.key} ${f.label} ${f.words} ${typeof f.desc === "string" ? f.desc : ""}` })),
  { place: "model-settings/general#compaction_threshold", label: TITLES.compaction_threshold, words: "compaction dolunca özetle sohbeti özetleme" },
].map((x) => {
  const { tab, sub } = placeOf(x.place);
  const where = x.label === TABS[tab] ? "Ayarlar" : [TABS[tab], x.label !== SUBS[sub] && SUBS[sub]].filter(Boolean).join(", ");
  return { ...x, where, name: foldTr(x.label), all: foldTr(`${x.label} ${x.words} ${where}`).replaceAll("_", " ") };
});
// Hazır olmayan motorun ve eski sunucunun desteklemediği ayar aramada çıkmaz.
const USUAL = new Set(ENGINES.filter((e) => e.ready).flatMap((e) => fieldsFor(e.id)).map((f) => f.key));

/** Eski sunucuda olmayan ayarlar; Ayarlar açılınca sunucuya sorulur. */
const missing = new Set();
export const setOffered = (id, yes) => (yes ? missing.delete(id) : missing.add(id));

/** Her kelimesi geçen ayarlar; adı eşleşenler önce gelir. */
export function findSettings(query, limit = 24) {
  const words = foldTr(query).replaceAll("_", " ").split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const rank = (x) => (x.name.startsWith(words[0]) ? 0 : words.every((w) => x.name.includes(w)) ? 1 : 2);
  return INDEX.filter((x) => !missing.has(x.place.split("#")[1]) && (!x.key || USUAL.has(x.key)) && words.every((w) => x.all.includes(w)))
    .map((x, i) => [rank(x), i, x])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1])
    .slice(0, limit)
    .map(([, , x]) => x);
}
