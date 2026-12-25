---
name: site-yayin-seo
description: Web sitesi tasarimi sonrasi responsive kontrol, konsol/ag hata taramasi, SEO/OpenGraph etiketleri ve performans/erisebilirlik denetimi.
metadata:
  version: "1.0"
---

# Site Yayin, Responsive ve SEO Kontrolu

## 1. Canli Gorunum ve Responsive Testi
- Siteyi yerel sunucuda ac (`npm run dev` veya `vite preview`) ve `playwright` MCP ile en az 2 genislikte kontrol et:
  - **Masauustu:** `1440x900`
  - **Mobil:** `390x844`
- Yatay tasma (`overflow-x`), kirik gorsel, ust uste binen metin veya tiklanamayan buton olmadigini dogrula.

## 2. Konsol ve Ag Sagligi
- `chrome-devtools` MCP ile tarayici konsolunda sifir `error` / yakalanmamis `rejection` oldugunu kontrol et.
- Ag sekmesinde `404` / `500` donen eksik asset, font veya API istegi varsa duzelt.

## 3. SEO, Meta ve Erisilebilirlik
- Her sayfada anlamli `<title>`, `<meta name="description">`, `lang` niteligi ve sosyal paylasim icin temel OpenGraph (`og:title`, `og:description`, `og:image`) etiketlerini ekle.
- Tek bir `<h1>`, mantikli baslik hiyerarsisi (`h2`/`h3`), tum gorsellerde `alt` metni ve klavyeyle odaklanabilen buton/linkler kullan.

## 4. Yayin Oncesi Derleme
- `npm run build` calistir, uretim derlemesinin uyarisiz/hatasiz bittigini ve bundle boyutunun makul oldugunu dogrula.
