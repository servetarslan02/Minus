---
name: arayuz-tasarimi
description: Web sitesi, landing page, dashboard ve arayuz tasarlama/kodlama (Next.js, Tailwind, shadcn/ui, React Hook Form/Zod, Recharts ve Playwright gorsel dogrulama).
metadata:
  version: "1.1"
---

# Arayuz Tasarimi Is Akisi

Amac: her seferinde ayni, temiz ve tutarli sonuc. Rastgele paket secme; asagidaki varsayilanlari kullan.

## 1. Mevcut Projeyi Oku
- `package.json`, `components.json`, `tailwind.config.*`, `app/` veya `src/` yapisina bak. Proje zaten bir arayuz kutuphanesi kullaniyorsa ONU kullan; ikinci bir tane ekleme.
- Kullanici bir stil/renk/marka verdiyse varsayilanlar yerine onu uygula.

## 2. Varsayilan Paket (Yeni Proje)
| Is | Kullan |
|---|---|
| Tek sayfalik basit site | duz HTML + Tailwind (CDN olabilir) + Lucide SVG + Google Font |
| Dashboard / uygulama / cok sayfa | Next.js (App Router, TypeScript) + Tailwind + shadcn/ui |
| Ikon | Lucide (`lucide-react`) |
| Yazi tipi | `next/font` ile Geist veya Inter; baska font gerekirse en fazla 1 tane daha |
| Grafik | shadcn `chart` bileseni (Recharts) |
| Tablo | shadcn Data Table (TanStack Table) |
| Form | React Hook Form + Zod (shadcn `form`) |
| Tema | `next-themes` ile acik/koyu |
| Animasyon | CSS `transition` ve Tailwind sinifi. Framer Motion veya MagicUI yalnizca gerektiginde |
| Backend | Next.js route handler; ayri servis gerekirse FastAPI/Axum. Veritabani SQLite (+ Drizzle) |
| Giris/kullanici | Auth.js gibi hazir cozum. Parola/oturum kodunu kendin yazma |
| Fotograf | yer tutucu (gri blok veya gradyan); gercek foto/video gerekirse `gorsel-bulma` becerisi (Pixabay, telifsiz, indirip yerel kullan) |

## 3. Bilesenleri shadcn ile Ekle
- Proje kokunde `components.json` yoksa once: `npx shadcn@latest init`. `components.json` olmadan shadcn MCP hata verir.
- Bilesen lazimsa uydurma: `shadcn` MCP ile `search_items_in_registries`, `get_item_examples_from_registries`, `get_add_command_for_items` kullan.
- Dashboard icin sifirdan cizme: once `dashboard-01` gibi hazir blogu ara, uzerinde degistir.
- Bir kutuphanenin API'sinden emin degilsen (Next.js, Tailwind, Recharts) `context7` MCP ile `resolve-library-id` + `query-docs` cagir.

## 4. Gorsel Kurallar
- Tek ana renk + gri tonlari. Renk anlam tasir (kirmizi hata, yesil basari); suslemek icin kullanma.
- Cok bosluk: bolumler arasi buyuk, ogeler arasi tutarli (Tailwind 4 / 8 px kati sinifi). Ekrani karta bogma.
- Tipografi: en fazla 2 font, 3-4 boyut. Sayilarda `tabular-nums`.
- Her veri ekraninin 3 durumu olsun: yukleniyor (Skeleton), bos (aciklama + eylem), hata (mesaj + yeniden dene).
- Kontrast yeterli, tiklanir alanlar en az 40 px, odak halkasi (focus) gorunur, gorsellere `alt`.
- Mobil once: 375 px'de bozulmasin; tablo yatay kaydirilsin; menu mobilde daralsin.
- Gereksiz animasyon, golge, gradyan ve renk ekleme.

## 5. Gorsel Dogrulama (Bitti Demeden Zorunlu)
1. Gelistirme sunucusunu baslat (port 3000 veya 5173; Minus portlari 8765 / 18081 / 47831 ASLA). Hazir olana kadar bekle.
2. `playwright` MCP ile `browser_navigate` ac. `browser_resize` ile 375x812, 768x1024 ve 1280x800 boyutlarinda `browser_take_screenshot` al ve kontrol et; tasma, ust uste binen oge, kirik hizalama ara.
3. Koyu tema varsa `browser_emulate_media` (colorScheme dark) ile bir kez daha bak.
4. Menu, buton, kart gibi etkilesimli ogelerde `browser_hover` ve `browser_click` dene.
5. `browser_console_messages` ile konsol hatasi/uyarisi kontrol et; gerekirse `chrome-devtools` MCP uzerinden `lighthouse_audit` veya `tools/cdp/fps-olcu.mjs` ile performans olc.
6. Buldugun sorunu duzelt, ilgili boyutu yeniden kontrol et ve gelistirme sunucusunu kapat.

## 6. Raporla
- Ne yapildi (dosya), hangi boyutlarda bakildi, bulunan/duzeltilen sorunlar ve kalan eksikler.
