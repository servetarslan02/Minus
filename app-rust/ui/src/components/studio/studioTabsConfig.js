import { Cpu, Sliders, Wrench, BookOpen, Brain, CheckSquare, Terminal, Sparkles } from "lucide-react";

export const TAB_GROUPS = [
  {
    title: "Çekirdek",
    items: [
      {
        id: "models",
        label: "Modeller & Context",
        desc: "Bilgisayarındaki yapay zeka modellerini seç, bellek sınırını ayarla ve ekran kartı kullanımını izle",
        icon: Cpu,
      },
      {
        id: "v4hub",
        label: "v4 Hub & Proxy",
        desc: "Dış uygulamalara bağlanma, belge arşivi (RAG), web araştırması, ses ve zamanlanmış işleri yönet",
        icon: Sparkles,
      },
      {
        id: "agent",
        label: "Ajan & Kurallar",
        desc: "Asistanın davranış kurallarını, çalışma ayarlarını ve tarayıcı tercihlerini düzenle",
        icon: Sliders,
      },
    ],
  },
  {
    title: "Veri & Araçlar",
    items: [
      {
        id: "tools",
        label: "Araçlar & MCP",
        desc: "Asistanın kullandığı yerleşik araçları ve harici eklentileri (MCP) test et ve yönet",
        icon: Wrench,
      },
      {
        id: "skills",
        label: "Beceriler",
        desc: "Asistana özel görevler öğretmek için hazır yönergeler oluştur ve düzenle",
        icon: BookOpen,
      },
      {
        id: "memory",
        label: "Hafıza & Kayıtlar",
        desc: "Asistanın hatırladığı kalıcı bilgileri ara, kategorilere göre düzenle ve yedekle",
        icon: Brain,
      },
      {
        id: "notes",
        label: "Notlar & Görevler",
        desc: "Çalışma notlarını yaz, sakla ve yapılacak işlerini tek ekrandan takip et",
        icon: CheckSquare,
      },
    ],
  },
  {
    title: "Sistem",
    items: [
      {
        id: "system",
        label: "Sistem & Konsol",
        desc: "Komut çalıştır, sistem kayıtlarını incele, dosya değişikliklerini geri al ve bakım yap",
        icon: Terminal,
      },
    ],
  },
];

export const ALL_TABS = TAB_GROUPS.flatMap((g) => g.items);
