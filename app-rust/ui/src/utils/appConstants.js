import { Cpu, Sliders, Wrench, BookOpen, Brain, CheckSquare, Terminal, Sparkles } from "lucide-react";

export const BUILTIN_SLASH_COMMANDS = [
  { key: "compact", desc: "Aktif sohbet bağlamını özetleyip sıkıştır", kind: "action", badge: "Bağlam" },
  { key: "new", desc: "Yeni temiz sohbet başlat", kind: "action", badge: "Sohbet" },
  { key: "clear", desc: "Mevcut sohbeti temizle ve yeni oturum aç", kind: "action", badge: "Sohbet" },
  { key: "effort", desc: "Düşünme eforunu değiştir (off | low | medium | high | xhigh)", kind: "action", badge: "Efor" },
  { key: "models", desc: "Modeller & Context ayarlarını aç", kind: "action", badge: "Stüdyo" },
  { key: "v4", desc: "v4 Hub & Proxy sekmesini aç", kind: "action", badge: "Stüdyo" },
  { key: "agent", desc: "Ajan & Kurallar ayarlarını aç", kind: "action", badge: "Stüdyo" },
  { key: "tools", desc: "Araçlar & MCP ayarlarını aç", kind: "action", badge: "Stüdyo" },
  { key: "skills", desc: "Beceriler sekmesini aç", kind: "action", badge: "Stüdyo" },
  { key: "memory", desc: "Hafıza & Kayıtlar sekmesini aç", kind: "action", badge: "Stüdyo" },
  { key: "notes", desc: "Notlar & Görevler sekmesini aç", kind: "action", badge: "Stüdyo" },
  { key: "system", desc: "Sistem & Konsol sekmesini aç", kind: "action", badge: "Stüdyo" },
  { key: "studio", desc: "Minus Stüdyo ayar penceresini aç", kind: "action", badge: "Stüdyo" },
  { key: "export", desc: "Aktif sohbeti Markdown (.md) olarak dışa aktar", kind: "action", badge: "Dosya" },
  { key: "theme", desc: "Koyu / Açık tema arasında geçiş yap", kind: "action", badge: "Görünüm" },
  { key: "ozet", desc: "Verilen metni veya konuşmayı maddeler halinde özetle", kind: "prompt", badge: "Şablon", prompt: "Aşağıdaki metni veya konuşmayı kısa, net maddeler halinde özetle:" },
  { key: "kod", desc: "Temiz, üretim kalitesinde kod yaz ve kısaca açıkla", kind: "prompt", badge: "Şablon", prompt: "Aşağıdaki isteği temiz, üretim kalitesinde kodla çöz ve kısaca açıkla:" },
  { key: "incele", desc: "Kodu hata, güvenlik ve performans açısından incele", kind: "prompt", badge: "Şablon", prompt: "Aşağıdaki kodu hata, mantık, güvenlik ve performans açısından incele:" },
  { key: "cevir", desc: "Metni doğal ve akıcı Türkçeye çevir", kind: "prompt", badge: "Şablon", prompt: "Aşağıdaki metni doğal ve akıcı Türkçeye çevir:" },
];

export function buildSidebarTools(modelUp) {
  return [
    { id: "models", label: "Modeller & Context", icon: Cpu, dot: modelUp },
    { id: "v4hub", label: "v4 Hub & Proxy", icon: Sparkles },
    { id: "agent", label: "Ajan & Kurallar", icon: Sliders },
    { id: "tools", label: "Araçlar & MCP", icon: Wrench },
    { id: "skills", label: "Beceriler", icon: BookOpen },
    { id: "memory", label: "Hafıza & Kayıtlar", icon: Brain },
    { id: "notes", label: "Notlar & Görevler", icon: CheckSquare },
    { id: "system", label: "Sistem & Konsol", icon: Terminal },
  ];
}
