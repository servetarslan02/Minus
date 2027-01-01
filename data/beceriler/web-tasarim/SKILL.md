---
name: web-tasarim
description: "Web sitesi görünüm tasarımı: renk, tipografi, düzen, animasyon, modern CSS/JS, şablon havasından kaçınma ve görerek doğrulama."
metadata:
  version: "1.1"
---

# Web Tasarim & Arayuz Isciligi Is Akisi

## 1. Tasarim Sistemini Sabitle (Kod Yazmadan Once)
- Projede `DESIGN.md` veya tema/token dosyasi varsa once onu oku. Yoksa ve yeni bir site/ekran basliyorsa once kisa bir tasarim sozlesmesi belirle:
  - **Palet:** En fazla 1 ana vurgu rengi + 1 notr yuzey skalasi (`--bg-canvas`, `--bg-surface`, `--text-primary`, `--text-muted`, `--border`). Koyu ve acik temada WCAG AA kontrastini (>= 4.5:1 metin, >= 3:1 buyuk baslik/ikon) koru.
  - **Tipografi:** Net bir hiyerarsi kur (baslik icin karakterli display/sans font + govde icin okunakli sans + kod/sayi icin mono + `tabular-nums`).
  - **Bosluk & Ritm:** 4px/8px izgarasina uy; sikisik kart yigini yerine nefes alan bolum bosluklari (`py-16`/`py-24`) kullan.

## 2. "Zevksiz AI Sablonu" (Anti-Slop) Yasaklari
- Klise mor-mavi/pembe neon gradyan arka planlardan, her karta agir golge (`shadow-2xl`) ve gereksiz parlama eklemekten kacin.
- Emojiyi arayuz ikonu olarak kullanma; tutarli vektor ikon seti (`lucide-react` / `tabler`) kullan.
- Tum sayfayi ayni 3 sutunlu esit kartlarla doldurma; asimetrik grid, bento duzeni, editoryal bolumler veya net odakli tek sutun kullan.
- "Lorem ipsum", "John Doe", "Feature 1/2/3" gibi sahte yer tutucular yerine projeye uygun gercekci metinler yaz.

## 3. Hazir Kaliteli Bilesen, Animasyon & Guncel Dokuman Kullan
Sifirdan kaba bilesen yazmak yerine bagli ucretsiz MCP sunucularini kullan (hangisinin bagli oldugunu `find_tool` gosterir; bagli degilse bilesenleri projeye `npx shadcn@4.24.1 add <bilesen>` ile ekle):
- **Bilesenler (`shadcn`):** `call_expert_tool(server: "shadcn", tool, args)` ile form, tablo, modal, drawer, command palette gibi erisilebilir bilesenleri kayitlardan (shadcn/ui, Origin UI, Aceternity, React Bits) cek.
- **Animasyon & Efektler (`magicui`):** `call_expert_tool(server: "magicui", tool, args)` ile `listRegistryItems` / `getRegistryItem` uzerinden akici metin girisleri, marquee, bento grid, arka plan dokulari ve mikro etkilesimler ekle.
- **Guncel CSS / JS / Backend Dokumani (`context7`):** Tailwind v4, React, Next.js, Motion/GSAP, FastAPI, Axum, Prisma vb. kütüphanelerde eski API uydurmak yerine `call_expert_tool(server: "context7", tool: "resolve-library-id", args)` ve `query-docs` ile guncel belgeyi cek.

## 4. Modern CSS & Animasyon Kurallari
- Agir JS animasyonlari yerine once modern CSS ozelliklerini tercih et: `@container`, CSS Grid `subgrid`, `clamp()` akiskan tipografi, `color-mix()`, `View Transitions`, CSS scroll animasyonlari.
- Mikro-etkilesimleri kisa ve fiziksel tut (150-300 ms, yumusak `cubic-bezier` veya spring); `transform` ve `opacity` disinda layout tetikleyen ozellikleri (`width`, `top`, `left`) anime etme.
- Her zaman `@media (prefers-reduced-motion: reduce)` destegi ekle.

## 5. Gorerek Dogrula (Kor Kodlama Yapma)
- Sayfayi derledikten sonra `browser_control` (`browser_navigate`) ile canli tarayicida ac:
  1. Masaustu ve mobil genislikte ekran goruntusu al, hizalama/tasma/kesilme var mi kontrol et.
  2. Konsol hatalarini, kirik gorsel/font yuklemelerini ve ag (4xx/5xx) hatalarini sifirla.
  3. Klavye odagi (`Tab`, `Esc`), tiklama alani boyutu ve renk kontrastini (a11y) dogrula; gordugun kusurlari duzeltip tekrar kontrol et.
