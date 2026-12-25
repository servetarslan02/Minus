---
name: tarayici-otomasyon
description: Playwright ve Chrome DevTools MCP ile web sayfalarinda gezinme, form doldurma, ekran goruntusu alma ve uc-uca UI testi.
metadata:
  version: "1.0"
---

# Tarayici Otomasyonu (Playwright + Chrome DevTools)

## 1. Dogru Araci Sec
- **Gezinme, form doldurma, tiklama, E2E test:** `playwright` MCP sunucusunu kullan.
- **Konsol hatalari, ag istekleri, performans ve DOM/CSS inceleme:** `chrome-devtools` MCP sunucusunu kullan.
- **Sadece metin/dokuman okuma:** Tarayici acmak yerine once `web_ara` veya `fetch` tercih et.

## 2. Calisma Akisi
1. Hedef sayfaya git ve once **erisilebilirlik agacini (snapshot)** al; piksel koordinati tahmin etmek yerine snapshot icindeki `ref` kimlikleriyle tikla/yaz.
2. Her kritik adimdan sonra (form gonderimi, giris, sayfa gecisi) yeni snapshot veya konsol ciktisiyla sonucu dogrula.
3. Hata ayiklarken ag isteklerini (HTTP 4xx/5xx) ve tarayici konsol hatalarini birlikte kontrol et.

## 3. Guvenlik Sinirlari
- Odeme, hesap silme, sifre degisikligi veya geri alinamaz form gonderimleri oncesinde kullanicidan acik onay al.
- Parola veya gizli anahtarlari loglara ya da sohbet ozetine yazma.
