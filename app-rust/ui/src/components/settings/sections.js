import { Blocks, BookOpen, Bot, Brain, Cable, Clock3, Cloud, Cpu, Dices, FileCog, FileText, Gauge, MessageSquareText, MicVocal, NotebookPen, Palette, ScrollText, Server, Terminal, Users, Wrench, DatabaseBackup } from "lucide-react";
import { fieldsFor } from "../../utils/modelSettings.js";
import { ENGINES } from "../../utils/engines.js";
import { foldTr } from "../../utils/chatHelpers.js";

/** Ayarlar'ın bölümleri. `data` sayfa açılınca okunacak veriyi, `sub` ileri düzey sayfayı söyler. */
export const SECTIONS = [
  {
    title: "Model",
    pages: [
      { id: "models", label: "Modeller", icon: Cpu, data: "models" },
      { id: "answers", label: "Yanıtlar", icon: MessageSquareText, data: "models" },
      { id: "engine", label: "Bellek ve hız", icon: Gauge, data: "models", sub: true },
      { id: "sampling", label: "Örnekleme", icon: Dices, data: "models", sub: true },
      { id: "server", label: "Sunucu ve dosyalar", icon: Server, data: "models", sub: true },
      { id: "cloud", label: "Bulut modelleri", icon: Cloud },
    ],
  },
  {
    title: "Asistan",
    pages: [
      { id: "rules", label: "Kurallar", icon: Bot, data: "config" },
      { id: "memory", label: "Hafıza", icon: Brain, data: "memory" },
      { id: "skills", label: "Beceriler", icon: BookOpen, data: "skills" },
      { id: "notes", label: "Notlar ve görevler", icon: NotebookPen, data: "notes" },
      { id: "characters", label: "Karakterler ve şablonlar", icon: Users },
    ],
  },
  {
    title: "Bağlantılar",
    pages: [
      { id: "tools", label: "Araçlar", icon: Wrench, data: "tools" },
      { id: "mcp", label: "MCP sunucuları", icon: Blocks, data: "tools" },
      { id: "documents", label: "Belge arama", icon: FileText },
      { id: "apps", label: "Dış programlar", icon: Cable },
      { id: "voice", label: "Ses", icon: MicVocal },
      { id: "schedule", label: "Zamanlanmış görevler", icon: Clock3 },
    ],
  },
  {
    title: "Sistem",
    pages: [
      { id: "appearance", label: "Görünüm", icon: Palette },
      { id: "maintenance", label: "Bakım ve yedek", icon: DatabaseBackup },
      { id: "console", label: "Konsol", icon: Terminal },
      { id: "logs", label: "Kayıtlar", icon: ScrollText, data: "logs" },
      { id: "files", label: "Ayar dosyaları", icon: FileCog, data: "config" },
    ],
  },
];
export const PAGES = SECTIONS.flatMap((s) => s.pages);
export const PAGE = Object.fromEntries(PAGES.map((p) => [p.id, p]));

/** Eski sekme adları sohbet komutlarında ve kısayollarda yaşıyor; her biri yeni yerini bulur. */
const OLD_TABS = { v4hub: "apps", agent: "rules", system: "maintenance" };
export const pageOf = (tab) => (PAGE[tab] ? tab : OLD_TABS[tab] || "models");

const item = (page, id, label, words = "") => ({ page, id, label, words });
/** Model ayarları dışındaki satırlar. Kimlik, sayfadaki satırın `data-setting` değeridir. */
export const OTHER_ITEMS = [
  item("models", "engine-status", "Modeli başlat, durdur, yeniden başlat", "motor strata vram gpu cpu ram disk ekran kartı kullanım"),
  item("models", "model-list", "Model seç", "değiştir geç quant"),
  item("models", "model-add", "Model ekle", "gguf strata klasör tara profil oluştur içe aktar"),
  item("models", "compare", "İki modeli karşılaştır", "arena yan yana"),
  item("answers", "compaction", "Sohbeti özetleme", "compaction bağlam dolunca"),
  item("engine", "ssd-guard", "SSD koruması", "io guard disk ısınma hız limiti"),
  item("engine", "ssd-limit", "SSD hız sınırı", "mb/s io guard"),
  item("engine", "ssd-priority", "Motoru düşük öncelikte çalıştır", "cpu disk önceliği kasma"),
  item("sampling", "preset", "Hazır örnekleme ayarı", "kod dengeli yaratıcı profil"),
  item("server", "model-files", "Model dosyaları", "shard mmproj mtp loop ple yol düzenle profil sil"),
  item("server", "engine-command", "Motorun başlatma komutu", "bayrak flag önizleme"),
  item("cloud", "cloud-providers", "Bulut sağlayıcı ve API anahtarı", "gemini openai anthropic claude cloudflare openrouter api key"),
  item("cloud", "cloud-custom", "Başka bir API ekle", "özel openai uyumlu"),
  item("rules", "rules", "Davranış kuralları", "kurallar.md sistem yönergesi"),
  item("memory", "memory-add", "Hafızaya bilgi ekle", "hatırla kalıcı"),
  item("memory", "memory-list", "Hafıza kayıtları", "arşiv kategori kapsam ara sil"),
  item("memory", "memory-care", "Hafızayı birleştir, yedekle, eskileri arşivle", "consolidate prune backup"),
  item("memory", "memory-runs", "Görevden beceri yap", "epizodik görev geçmişi özet"),
  item("memory", "memory-graph", "Bilgi ilişkileri", "graf özne nesne"),
  item("memory", "memory-auto", "Sohbetten kendiliğinden öğren", "otomatik çıkarım auto extract"),
  item("skills", "skills", "Beceriler", "skill.md yönerge yeni beceri"),
  item("notes", "notes", "Notlar", "markdown defter"),
  item("notes", "todos", "Yapılacaklar", "görev panosu todo"),
  item("characters", "characters", "Karakterler", "rol kişilik sistem talimatı"),
  item("characters", "templates", "Komut şablonları", "hazır prompt"),
  item("tools", "tools", "Araçları dene", "katalog şema json çalıştır"),
  item("mcp", "mcp-add", "MCP sunucusu ekle", "stdio http npx"),
  item("mcp", "mcp-import", "MCP ayarı içe aktar", "claude desktop cursor json mcpservers"),
  item("mcp", "mcp-list", "Bağlı MCP sunucuları", "aç kapat sıfırla sil havuz"),
  item("documents", "embed", "Anlam araması kaynağı", "embedding gemini cloudflare yerel api anahtarı"),
  item("documents", "embed-server", "Yerel arama sunucusu", "embedding 18084 başlat durdur"),
  item("documents", "rag-search", "Belgelerde ara", "rag karma arama"),
  item("documents", "rag-add", "Belge ekle", "klasör dosya metin pdf docx indeksle senkronize"),
  item("documents", "rag-archive", "Sohbetleri aranabilir yap", "arşivle"),
  item("apps", "agents", "Claude Code, Codex, OpenCode, Aider", "dış ajan başlatma komutu lean powershell proxy"),
  item("apps", "endpoints", "API adresleri", "v1 chat completions messages responses mcp"),
  item("apps", "remote-key", "Uzaktan erişim anahtarı", "api key doğrulama"),
  item("apps", "remote-lan", "Yerel ağdan erişim", "lan 0.0.0.0 telefon"),
  item("apps", "remote-tunnel", "İnternetten erişim tüneli", "cloudflare tunnel cloudflared"),
  item("apps", "monitor", "Gelen istekler", "izleyici önbellek hız istatistik"),
  item("voice", "voice-services", "Konuşma tanıma ve seslendirme", "whisper stt tts audio.cpp 18082 18083"),
  item("voice", "voice-test", "Sesi dene", "tts cümle akışı oku"),
  item("voice", "auto-speak", "Yanıtları sesli oku", "otomatik okuma tts"),
  item("schedule", "schedule", "Zamanlanmış görev ekle", "cron saat her gün"),
  item("schedule", "queue", "Mesaj kuyruğu", "prompt sıradaki"),
  item("schedule", "background", "Arka plan araçları", "iptal çalışan"),
  item("appearance", "theme", "Tema", "koyu açık karanlık renk"),
  item("maintenance", "health", "Sağlık kontrolü", "denetle rapor"),
  item("maintenance", "backup", "Tam yedek al", "yedekle backup geri yükle"),
  item("maintenance", "clean", "Geçici dosyaları temizle", "oto bakım önbellek"),
  item("maintenance", "clean-images", "Eski görselleri temizle", "sohbet resim"),
  item("maintenance", "rotate-logs", "Kayıtları arşivle", "log rotasyonu"),
  item("maintenance", "retention", "Eski sohbetleri tara", "15 gün retention"),
  item("maintenance", "tool-cache", "Araç önbelleği", "cache isabet temizle"),
  item("maintenance", "file-history", "Dosyaları geri al", "dosya geçmişi sürüm undo"),
  item("console", "console", "PowerShell komutu çalıştır", "terminal shell port ram disk"),
  item("logs", "logs", "Kayıt dosyaları", "log hata"),
  item("files", "config-files", "qwen4.yaml ve tarayıcı ayarları", "yaml json tarayici-ayar"),
  item("files", "git", "Proje git durumu", "status diff log branch"),
];

const INDEX = [
  ...PAGES.map((p) => ({ page: p.id, id: "", label: p.label, words: "" })),
  // Hazır olmayan motorun ayarı aramada çıkmaz.
  ...[...new Set(ENGINES.filter((e) => e.ready).flatMap((e) => fieldsFor(e.id)))].map((f) => ({ page: f.page, id: f.key, label: f.label, words: `${f.key} ${f.words} ${typeof f.desc === "string" ? f.desc : ""}` })),
  ...OTHER_ITEMS,
].map((x) => ({ ...x, name: foldTr(x.label), all: foldTr(`${x.label} ${x.words} ${PAGE[x.page].label}`).replaceAll("_", " ") }));

/** Her kelimesi geçen ayarlar; adı eşleşenler önce gelir. */
export function findSettings(query, limit = 24) {
  const words = foldTr(query).replaceAll("_", " ").split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const rank = (x) => (x.name.startsWith(words[0]) ? 0 : words.every((w) => x.name.includes(w)) ? 1 : 2);
  return INDEX.filter((x) => words.every((w) => x.all.includes(w)))
    .map((x, i) => [rank(x), i, x])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1])
    .slice(0, limit)
    .map(([, , x]) => x);
}
