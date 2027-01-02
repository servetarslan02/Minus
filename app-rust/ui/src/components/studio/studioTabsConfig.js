import { Box, ListChecks, Plug, Settings2, Sparkles } from "lucide-react";
import { TABS } from "../../utils/app/settingPlaces.js";

const page = (id, desc, wide = false) => ({ id, label: TABS[id], desc, wide });

/** Ayarlar menüsü: başlıklar tıklanınca açılır, her işin kendi sayfası var. `wide` sayfalar bütün genişliği kullanır, ötekiler ortalanır. */
export const TAB_GROUPS = [
  {
    title: "Model",
    icon: Box,
    items: [
      page("models", "Model seç, motoru başlat ya da durdur, yeni model ekle."),
      page("model-settings", "Seçili modelin context'i, belleği, hızı ve yanıt biçimi."),
      page("cloud", "API anahtarıyla çalışan sağlayıcılar."),
    ],
  },
  {
    title: "Asistan",
    icon: Sparkles,
    items: [
      page("characters", "Modele kişilik ver, o karakterle sohbet aç."),
      page("rules", "Asistanın her sohbette uyduğu kurallar."),
      page("skills", "Asistanın iş üstünde açıp uyguladığı yönergeler.", true),
      page("memory", "Asistanın senin hakkında hatırladıkları."),
      page("templates", "Sık yazdığın istekleri sakla, tek tıkla kullan."),
      page("voice", "Konuşarak yaz, yanıtları sesli dinle."),
    ],
  },
  {
    title: "Çalışma",
    icon: ListChecks,
    items: [
      page("notes", "Notlarını yaz, eski sürümlerine dön.", true),
      page("todos", "Açık işlerin ve bitirdiklerin."),
      page("documents", "Dosyalarını ekle; asistan içlerinde arayıp yanıtlasın."),
      page("schedule", "Belirli saatlerde kendiliğinden çalışan görevler."),
    ],
  },
  {
    title: "Bağlantılar",
    icon: Plug,
    items: [
      page("tools", "Asistanın kullandığı araçlar. Seçip kendin de deneyebilirsin.", true),
      page("mcp", "Dışarıdan araç ekleyen sunucular."),
      page("web", "İnternet araması ve tarayıcının davranışı."),
      page("gateway", "Claude Code, Codex ve başka programlar Minus'taki modeli kullansın."),
      page("remote", "Minus'a telefonundan ya da başka bir bilgisayardan bağlan."),
    ],
  },
  {
    title: "Sistem",
    icon: Settings2,
    items: [
      page("appearance", "Koyu ya da açık tema."),
      page("maintenance", "Sağlık kontrolü ve yer açma."),
      page("backups", "Ayarlarının ve verilerinin kopyaları."),
      page("files", "Asistanın değiştirdiği dosyaları eski hâline döndür."),
      page("console", "PowerShell komutu çalıştır, projenin git durumuna bak.", true),
      page("logs", "Motorun ve sunucuların günlük dosyaları.", true),
    ],
  },
];

export const ALL_TABS = TAB_GROUPS.flatMap((g) => g.items.map((x) => ({ ...x, icon: g.icon })));
