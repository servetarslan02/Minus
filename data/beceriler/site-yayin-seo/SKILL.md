---
name: site-yayin-seo
description: "Web sitesi yayın öncesi kontrol: mobil/responsive görünüm, konsol ve ağ hataları, SEO/OpenGraph etiketleri, performans ve erişilebilirlik denetimi."
metadata:
  version: "1.1"
---

# Site Yayin, Responsive ve SEO Kontrolu

## 1. Canli Gorunum ve Responsive Testi
- Siteyi yerel sunucuda ac (`npm run dev` veya `vite preview`) ve `browser_control` (`browser_resize` + `browser_take_screenshot`) ile en az 2 genislikte kontrol et:
  - **Masauustu:** `1440x900`
  - **Mobil:** `390x844`
- Yatay tasma (`overflow-x`), kirik gorsel, ust uste binen metin veya tiklanamayan buton olmadigini dogrula.

## 2. Konsol ve Ag Sagligi
- `browser_console_messages` ile tarayici konsolunda sifir `error` / yakalanmamis `rejection` oldugunu kontrol et.
- Ag isteklerinde (`browser_network_requests`) `404` / `500` donen eksik asset, font veya API istegi varsa duzelt.

## 3. SEO, Meta ve Erisilebilirlik
- Her sayfada anlamli `<title>`, `<meta name="description">`, `lang` niteligi ve sosyal paylasim icin temel OpenGraph (`og:title`, `og:description`, `og:image`) etiketlerini ekle.
- Tek bir `<h1>`, mantikli baslik hiyerarsisi (`h2`/`h3`), tum gorsellerde `alt` metni ve klavyeyle odaklanabilen buton/linkler kullan.

## 4. Yayin Oncesi Derleme
- `npm run build` calistir, uretim derlemesinin uyarisiz/hatasiz bittigini ve bundle boyutunun makul oldugunu dogrula.
