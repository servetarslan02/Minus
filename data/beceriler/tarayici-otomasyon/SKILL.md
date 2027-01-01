---
name: tarayici-otomasyon
description: Yerleşik browser_control aracıyla web sitesinde gezinme, sayfa açma ve okuma, siteye giriş, düğmeye tıklama, form doldurma, dosya indirme, ekran görüntüsü alma.
metadata:
  version: "3.2"
---

# Tarayici Otomasyonu

## 1. Dogru araci sec
- **Yalnizca metin okunacaksa** tarayici acma: `web_search` ya da `web_fetch_content` yeter.
- **Gezinme, tiklama, form, ekran goruntusu:** `browser_control`. Tarayici acik kalir, oturum turlar arasinda korunur.
- **Performans izi ve derin ag incelemesi:** `chrome-devtools` MCP sunucusu (`find_tool` cagri bicimini verir).

## 2. Akis
1. `browser_control(tool="browser_navigate", args={"url": "..."})`
2. `browser_control(tool="browser_snapshot")`: ogeler `[ref=e12]` kimligiyle gelir.
3. Kimlikle islem yap, piksel tahmin etme:
   - Tikla: `browser_click`, `{"target": "e12"}`
   - Yaz: `browser_type`, `{"target": "e5", "text": "...", "submit": true}`
   - Birden cok alan: tek `browser_fill_form` cagrisi
   - Bekle: `browser_wait_for`, `{"text": "..."}`; sabit sure bekleme
4. Sayfa degistiyse yeni snapshot al; eski kimlikler gecersizdir.
5. Dogrula: `browser_console_messages` `{"level": "error"}`, gorunum onemliyse `browser_take_screenshot`.
6. Is bitince `browser_close`.

Gelistirdigin uygulamayi sinamak icin `web-testi` becerisi.

Ayni sayfada art arda snapshot alma; aradigin metin belliyse `browser_find` daha ucuzdur.
