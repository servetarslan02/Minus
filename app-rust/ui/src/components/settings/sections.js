import { Archive, Blocks, BookOpen, Bot, Brain, Cable, Clock3, Cloud, CloudCog, Cpu, DatabaseBackup, Dices, Download, FileCog, FilePlus2, FileSearch, FolderCog, FolderPlus, Gauge, GitBranch, Globe, HardDrive, History, Import, Lightbulb, Link2, ListChecks, ListOrdered, MessageSquareText, MicVocal, NotebookPen, Palette, Plus, Radio, ScrollText, Server, Search, Share2, ShieldCheck, SlidersHorizontal, Sparkles, Stethoscope, Terminal, TextQuote, Users, Volume2, Waypoints, Wrench, Zap } from "lucide-react";
import { ADVANCED, FIELDS, fieldsFor } from "../../utils/modelSettings.js";
import { ENGINES } from "../../utils/engines.js";
import { foldTr } from "../../utils/chatHelpers.js";

/** Ayarlar'ın ana başlıkları. `data` sayfa açılınca okunacak verileri söyler. */
export const SECTIONS = [
  { id: "models", label: "Modeller", icon: Cpu, tone: "green", hint: "Modeller, motor ve bulut", data: ["models"] },
  { id: "assistant", label: "Asistan", icon: Bot, tone: "blue", hint: "Kurallar ve beceriler", data: ["config", "skills"] },
  { id: "memory", label: "Hafıza", icon: Brain, tone: "violet", hint: "Kayıtlar, notlar, belgeler", data: ["memory", "notes"] },
  { id: "links", label: "Bağlantılar", icon: Cable, tone: "cyan", hint: "Araçlar ve programlar", data: ["tools"] },
  { id: "automation", label: "Otomasyon", icon: Clock3, tone: "amber", hint: "Zamanlı görevler", data: [] },
  { id: "look", label: "Ses ve görünüm", icon: Palette, tone: "pink", hint: "Tema ve konuşma", data: [] },
  { id: "system", label: "Sistem", icon: DatabaseBackup, tone: "gray", hint: "Yedek, bakım, kayıtlar", data: ["logs", "config"] },
];
export const SECTION = Object.fromEntries(SECTIONS.map((s) => [s.id, s]));

const card = (section, id, label, icon, tone, more = {}) => ({ id, section, label, icon, tone, ...more });
/** Açılıp kapanan kartlar. `sheet` kartın hangi pencerede durduğunu, `open` ilk açılışta açık geldiğini söyler. */
export const MODULES = [
  card("models", "answers", "Yanıtlar", MessageSquareText, "blue", { sheet: "model", open: true }),
  card("models", "engine", "Bellek ve hız", Gauge, "green", { sheet: "model" }),
  card("models", "sampling", "Yaratıcılık", Dices, "amber", { sheet: "model" }),
  card("models", "server", "Sunucu", Server, "cyan", { sheet: "model" }),
  card("models", "advanced", "Gelişmiş", SlidersHorizontal, "gray", { sheet: "model" }),
  card("models", "files", "Dosyalar", FolderCog, "violet", { sheet: "model" }),
  card("models", "ssd", "SSD koruması", HardDrive, "blue", { sheet: "engine", open: true }),
  card("models", "engine-version", "Sürüm", Download, "green", { sheet: "engine", open: true }),
  card("models", "command", "Başlatma komutu", Terminal, "gray", { sheet: "engine" }),
  card("models", "cloud", "Sağlayıcılar", Cloud, "blue", { sheet: "cloud", open: true }),
  card("models", "cloud-other", "Başka bir API", CloudCog, "gray", { sheet: "cloud" }),
  card("models", "model-new", "Model ekle", FolderPlus, "green", { sheet: "add" }),

  card("assistant", "rules", "Kurallar", ScrollText, "blue", { sheet: "rules" }),
  card("assistant", "skills", "Beceriler", BookOpen, "violet", { open: true }),
  card("assistant", "self-review", "Kendini denetleme", ShieldCheck, "green", { open: true, offered: true }),
  card("assistant", "characters", "Karakterler", Users, "pink", { open: true }),
  card("assistant", "templates", "Komut şablonları", TextQuote, "amber"),

  card("memory", "memory-items", "Kayıtlar", Archive, "violet", { open: true }),
  card("memory", "memory-new", "Bilgi ekle", Plus, "green"),
  card("memory", "memory-learn", "Kendiliğinden öğrenme", Lightbulb, "amber"),
  card("memory", "memory-links", "İlişkiler", Share2, "pink"),
  card("memory", "memory-tasks", "Biten görevler", ListChecks, "gray"),
  card("memory", "notes", "Notlar", NotebookPen, "blue", { sheet: "notes" }),
  card("memory", "todos", "Yapılacaklar", ListOrdered, "green", { open: true }),
  card("memory", "docs", "Belgelerde ara", FileSearch, "cyan", { open: true }),
  card("memory", "docs-add", "Belge ekle", FilePlus2, "green"),
  card("memory", "docs-source", "Anlam araması", Sparkles, "violet"),

  card("links", "mcp", "MCP sunucuları", Blocks, "violet", { open: true }),
  card("links", "mcp-new", "Sunucu ekle", Plus, "green"),
  card("links", "mcp-from", "Başka programdan al", Import, "gray"),
  card("links", "tools", "Araçlar", Wrench, "amber", { sheet: "tools" }),
  card("links", "web-search", "Web araması", Search, "blue", { offered: true }),
  card("links", "programs", "Kodlama programını bağla", Terminal, "blue", { open: true }),
  card("links", "addresses", "API adresleri", Link2, "cyan"),
  card("links", "remote", "Uzaktan erişim", Globe, "green"),
  card("links", "requests", "Gelen istekler", Radio, "gray"),

  card("automation", "tasks", "Görevler", Clock3, "amber", { open: true }),
  card("automation", "task-new", "Görev ekle", Plus, "green", { open: true }),
  card("automation", "running", "Arka planda çalışan araçlar", Waypoints, "gray", { open: true }),

  card("look", "colors", "Görünüm", Palette, "pink", { open: true }),
  card("look", "voice", "Ses motorları", MicVocal, "violet", { open: true }),
  card("look", "voice-try", "Sesi dene", Volume2, "blue"),

  card("system", "backups", "Yedek", DatabaseBackup, "green", { open: true }),
  card("system", "care", "Bakım", Stethoscope, "blue", { open: true }),
  card("system", "history", "Dosya geçmişi", History, "violet"),
  card("system", "cache", "Araç önbelleği", Zap, "amber"),
  card("system", "logs", "Kayıt dosyaları", ScrollText, "gray", { sheet: "logs" }),
  card("system", "console", "Konsol", Terminal, "gray", { sheet: "console" }),
  card("system", "files-raw", "Ayar dosyaları", FileCog, "gray", { sheet: "files-raw" }),
  card("system", "project", "Proje git durumu", GitBranch, "gray"),
];
export const MODULE = Object.fromEntries(MODULES.map((m) => [m.id, m]));

/** Eski sekme ve sayfa adları sohbet komutlarında ve kısayollarda yaşıyor; her biri yeni yerini bulur. */
const OLD = { agent: "rules", v4hub: "programs", apps: "programs", documents: "docs", schedule: "automation", appearance: "look", maintenance: "system" };
/** Bir sekme, bölüm ya da kart adının yeri: `{ section, module }`. Bilinmeyen ad Modeller'i açar. */
export function placeOf(tab) {
  const id = OLD[tab] || tab;
  if (SECTION[id]) return { section: id, module: "" };
  return MODULE[id] ? { section: MODULE[id].section, module: id } : { section: "models", module: "" };
}

const item = (module, id, label, words = "") => ({ module, id, label, words });
/** Model ayarları dışındaki satırlar. Kimlik, ekrandaki satırın `data-setting` değeridir; `module` boşsa satır sayfanın kendisindedir. */
export const OTHER_ITEMS = [
  item("", "engine-status", "Modeli başlat, durdur, yeniden başlat", "motor strata vram gpu cpu ram disk ekran kartı kullanım"),
  item("", "model-list", "Model seç", "değiştir geç quant"),
  item("", "engines", "Motor seç", "strata llama.cpp motor ayarları"),
  item("model-new", "model-add", "Model ekle", "gguf strata klasör tara profil oluştur içe aktar"),
  item("", "compare", "İki modeli karşılaştır", "arena yan yana"),
  item("answers", "compaction", "Sohbeti özetleme", "compaction bağlam dolunca"),
  item("ssd", "ssd-guard", "SSD koruması", "io guard disk ısınma hız limiti"),
  item("ssd", "ssd-limit", "SSD hız sınırı", "mb/s io guard"),
  item("ssd", "ssd-priority", "Motoru düşük öncelikte çalıştır", "cpu disk önceliği kasma"),
  item("engine-version", "engine-update", "Strata güncellemesi", "sürüm yeni versiyon indir"),
  item("sampling", "preset", "Hazır örnekleme ayarı", "kod dengeli yaratıcı profil"),
  item("files", "model-files", "Model dosyaları", "shard mmproj mtp loop ple yol düzenle profil sil"),
  item("command", "engine-command", "Motorun başlatma komutu", "bayrak flag önizleme"),
  item("cloud", "cloud-providers", "Bulut sağlayıcı ve API anahtarı", "gemini openai anthropic claude cloudflare openrouter api key"),
  item("cloud-other", "cloud-custom", "Başka bir API ekle", "özel openai uyumlu"),
  item("rules", "rules", "Davranış kuralları", "kurallar.md sistem yönergesi"),
  item("memory-new", "memory-add", "Hafızaya bilgi ekle", "hatırla kalıcı"),
  item("memory-items", "memory-list", "Hafıza kayıtları", "arşiv kategori kapsam ara sil"),
  item("memory-items", "memory-care", "Hafızayı birleştir, yedekle, eskileri arşivle", "consolidate prune backup"),
  item("memory-tasks", "memory-runs", "Görevden beceri yap", "epizodik görev geçmişi özet"),
  item("memory-links", "memory-graph", "Bilgi ilişkileri", "graf özne nesne"),
  item("memory-learn", "memory-auto", "Sohbetten kendiliğinden öğren", "otomatik çıkarım auto extract"),
  item("skills", "skills", "Beceriler", "skill.md yönerge yeni beceri"),
  item("notes", "notes", "Notlar", "markdown defter"),
  item("todos", "todos", "Yapılacaklar", "görev panosu todo"),
  item("self-review", "self-review", "Büyük işleri bitirmeden dene", "eleştiri denetim kontrol test doğrula self review"),
  item("web-search", "web-backup", "Web aramasında yedek kaynak", "duckduckgo exa internet arama fallback"),
  item("characters", "characters", "Karakterler", "rol kişilik sistem talimatı"),
  item("templates", "templates", "Komut şablonları", "hazır prompt"),
  item("tools", "tools", "Araçları dene", "katalog şema json çalıştır"),
  item("mcp-new", "mcp-add", "MCP sunucusu ekle", "stdio http npx"),
  item("mcp-from", "mcp-import", "MCP ayarı içe aktar", "claude desktop cursor json mcpservers"),
  item("mcp", "mcp-list", "Bağlı MCP sunucuları", "aç kapat sıfırla sil havuz"),
  item("docs-source", "embed", "Anlam araması kaynağı", "embedding gemini cloudflare yerel api anahtarı"),
  item("docs-source", "embed-server", "Yerel arama sunucusu", "embedding 18084 başlat durdur"),
  item("docs", "rag-search", "Belgelerde ara", "rag karma arama"),
  item("docs-add", "rag-add", "Belge ekle", "klasör dosya metin pdf docx indeksle senkronize"),
  item("docs-add", "rag-archive", "Sohbetleri aranabilir yap", "arşivle"),
  item("programs", "agents", "Claude Code, Codex, OpenCode, Aider", "dış ajan başlatma komutu lean powershell proxy"),
  item("addresses", "endpoints", "API adresleri", "v1 chat completions messages responses mcp"),
  item("remote", "remote-key", "Uzaktan erişim anahtarı", "api key doğrulama"),
  item("remote", "remote-phone", "Telefonla bağlan", "karekod qr mobil uzaktan"),
  item("remote", "remote-write", "Uzaktan tam kullanım", "telefondan yazma izin araç"),
  item("remote", "remote-lan", "Yerel ağdan erişim", "lan 0.0.0.0 telefon"),
  item("remote", "remote-tunnel", "İnternetten erişim tüneli", "cloudflare tunnel cloudflared"),
  item("requests", "monitor", "Gelen istekler", "izleyici önbellek hız istatistik"),
  item("voice", "voice-services", "Konuşma tanıma ve seslendirme", "whisper stt tts audio.cpp 18082 18083"),
  item("voice-try", "voice-test", "Sesi dene", "tts cümle akışı oku"),
  item("voice", "auto-speak", "Yanıtları sesli oku", "otomatik okuma tts"),
  item("task-new", "schedule", "Zamanlanmış görev ekle", "cron saat her gün"),
  item("tasks", "schedule-list", "Zamanlanmış görevler", "duraklat sil aç kapat"),
  item("running", "background", "Arka plan araçları", "iptal çalışan"),
  item("colors", "theme", "Tema", "koyu açık karanlık renk"),
  item("care", "health", "Sağlık kontrolü", "denetle rapor"),
  item("backups", "backup", "Tam yedek al", "yedekle backup geri yükle"),
  item("care", "clean", "Geçici dosyaları temizle", "oto bakım önbellek"),
  item("care", "clean-images", "Eski görselleri temizle", "sohbet resim"),
  item("care", "rotate-logs", "Kayıtları arşivle", "log rotasyonu"),
  item("care", "retention", "Eski sohbetleri tara", "15 gün retention"),
  item("cache", "tool-cache", "Araç önbelleği", "cache isabet temizle"),
  item("history", "file-history", "Dosyaları geri al", "dosya geçmişi sürüm undo"),
  item("console", "console", "PowerShell komutu çalıştır", "terminal shell port ram disk"),
  item("logs", "logs", "Kayıt dosyaları", "log hata"),
  item("files-raw", "config-files", "qwen4.yaml ve tarayıcı ayarları", "yaml json tarayici-ayar"),
  item("project", "git", "Proje git durumu", "status diff log branch"),
];

const whereOf = (module) => (module ? MODULE[module].label : SECTION.models.label);
const INDEX = [
  ...SECTIONS.map((s) => ({ section: s.id, module: "", id: "", label: s.label, words: s.hint })),
  ...MODULES.map((m) => ({ module: m.id, id: "", label: m.label, words: "" })),
  ...[...FIELDS, ...ADVANCED].map((f) => ({ module: f.page, id: f.key, label: f.label, field: true, words: `${f.key} ${f.words} ${typeof f.desc === "string" ? f.desc : ""}` })),
  ...OTHER_ITEMS,
]
  // Kartla aynı adı taşıyan satır varsa kart ayrıca listelenmez.
  .filter((x, _, all) => x.id || !x.module || !all.some((y) => y.id && y.module === x.module && y.label === x.label))
  .map((x) => {
    const section = x.section || (x.module ? MODULE[x.module].section : "models");
    return { ...x, section, where: !x.module && !x.id ? "Bölüm" : x.id && x.module ? `${SECTION[section].label}, ${whereOf(x.module)}` : SECTION[section].label, name: foldTr(x.label), all: foldTr(`${x.label} ${x.words} ${whereOf(x.module)}`).replaceAll("_", " ") };
  });

// Hazır olmayan motorun ve sunucunun desteklemediği ayar, model seçilmeden aramada çıkmaz.
const USUAL = new Set(ENGINES.filter((e) => e.ready).flatMap((e) => fieldsFor(e.id)).map((f) => f.key));

// Yalnız bazı sunucularda bulunan kartlar; sunucu bildirmeden aramada çıkmaz.
const offered = new Set();
export function setOffered(id, yes) {
  if (yes) offered.add(id);
  else offered.delete(id);
}

/** Her kelimesi geçen ayarlar; adı eşleşenler önce gelir. `shown` seçili modelde görünen alan adlarıdır. */
export function findSettings(query, limit = 24, shown = USUAL) {
  const words = foldTr(query).replaceAll("_", " ").split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const rank = (x) => (x.name.startsWith(words[0]) ? 0 : words.every((w) => x.name.includes(w)) ? 1 : 2);
  return INDEX.filter((x) => (!x.field || shown.has(x.id)) && (!MODULE[x.module]?.offered || offered.has(x.module)) && (x.id !== "" || x.module !== "advanced" || shown.has(ADVANCED[0].key)) && words.every((w) => x.all.includes(w)))
    .map((x, i) => [rank(x), i, x])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1])
    .slice(0, limit)
    .map(([, , x]) => x);
}
