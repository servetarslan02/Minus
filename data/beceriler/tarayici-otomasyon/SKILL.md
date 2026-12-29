---
name: tarayici-otomasyon
description: Vercel agent-browser CLI (birincil, hafif @e1 snapshot agaci) ile Playwright ve Chrome DevTools MCP kullanarak web sayfalarinda gezinme, form doldurma, ekran goruntusu alma ve uc-uca UI testi.
metadata:
  version: "2.0"
---

# Tarayici Otomasyonu (agent-browser CLI + Playwright + Chrome DevTools)

## 1. Dogru Araci Sec
- **Hizli gezinme, form doldurma, tiklama, E2E test (Birincil — en dusuk token maliyeti):** Minus icindeki tasinabilir `agent-browser` CLI'sini kullan:
  - Komut yolu: `C:\Users\serve\Minus\tools\agent-browser\agent-browser.cmd`
  - Gerekirse tam kullanim rehberi icin: `C:\Users\serve\Minus\tools\agent-browser\agent-browser.cmd skills get core`
- **Konsol hatalari, ag istekleri, performans ve derin DOM/CSS inceleme:** `chrome-devtools` MCP sunucusunu (veya `agent-browser console` / `agent-browser errors`) kullan.
- **MCP tabanli cok adimli tarayici oturumu gerektiginde:** `playwright` MCP sunucusunu kullan.
- **Sadece metin/dokuman okuma:** Tarayici acmak yerine once `web_search` veya `web_fetch_content` tercih et.

## 2. agent-browser Calisma Akisi (Ac -> Snapshot -> Etkiles -> Dogrula -> Kapat)
1. Sayfayi ac:
   `C:\Users\serve\Minus\tools\agent-browser\agent-browser.cmd open <url>`
2. Yalnizca etkilesimli ogelerin kompakt referans agacini (`@e1`, `@e2`, ...) al:
   `C:\Users\serve\Minus\tools\agent-browser\agent-browser.cmd snapshot -i`
3. Piksel koordinati tahmin etmek yerine snapshot icindeki `ref` kimlikleriyle islem yap:
   - Tikla: `... click @e1`
   - Form doldur: `... fill @e2 "metin"`
   - Bekle: `... wait --load networkidle`
   - Bilgi/Ekran goruntusu al: `... get title` / `... get url` / `... screenshot yol.png`
4. Sayfa gecisi veya DOM degisikliginden sonra **yeni `snapshot -i`** al; eski `@eN` referanslarini tekrar kullanma.
5. Isin bitince tarayici oturumunu mutlaka kapat:
   `C:\Users\serve\Minus\tools\agent-browser\agent-browser.cmd close`

## 3. Guvenlik Sinirlari
- Odeme, hesap silme, sifre degisikligi veya geri alinamaz form gonderimleri oncesinde kullanicidan acik onay al.
- Parola veya gizli anahtarlari loglara ya da sohbet ozetine yazma.
