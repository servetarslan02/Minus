import { Cpu, Sliders, Wrench, BookOpen, Brain, CheckSquare, Terminal, Sparkles } from "lucide-react";

export const TAB_GROUPS = [
  {
    title: "Çekirdek",
    items: [
      {
        id: "models",
        label: "Modeller & Context",
        desc: "Yerel GGUF modelleri, bağlam penceresi, GPU telemetrisi ve servis kontrolü",
        icon: Cpu,
      },
      {
        id: "v4hub",
        label: "v4 Hub & Proxy",
        desc: "OpenAI/Anthropic proxy, RAG bilgi tabanı, araştırma, motor kalitesi ve otomasyon",
        icon: Sparkles,
      },
      {
        id: "agent",
        label: "Ajan & Kurallar",
        desc: "Sistem talimatları, qwen-kod.yaml ve tarayıcı oturum ayarları",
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
        desc: "Yerleşik ve harici araç testi, şema denetimi ve MCP sunucu yönetimi",
        icon: Wrench,
      },
      {
        id: "skills",
        label: "Beceriler",
        desc: "Özel beceri tanımları ve Markdown yönergeleri",
        icon: BookOpen,
      },
      {
        id: "memory",
        label: "Hafıza & Kayıtlar",
        desc: "Kalıcı SQLite hafıza kayıtları, kategoriler, yedekleme ve arama",
        icon: Brain,
      },
      {
        id: "notes",
        label: "Notlar & Görevler",
        desc: "Markdown çalışma notları ve yapılacaklar listesi",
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
        desc: "PowerShell konsolu, bakım araçları, loglar ve hook'lar",
        icon: Terminal,
      },
    ],
  },
];

export const ALL_TABS = TAB_GROUPS.flatMap((g) => g.items);
