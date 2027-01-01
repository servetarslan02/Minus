---
name: derin-arastirma
description: Çok kaynaklı araştırma ve karşılaştırma, kütüphane dokümanı doğrulama (Context7), adım adım analiz (Sequential Thinking) ve kaynaklı rapor.
metadata:
  version: "1.1"
---

# Derin Arastirma ve Teknik Dogrulama

## 1. Kaynak Hiyerarsisi
1. **Kutuphane / Framework API sorulari:** Once `context7` (`resolve-library-id` + `query-docs`) ile guncel resmi dokumantasyonu oku; sunucu bagli degilse resmi belgeyi `web_search` + `web_fetch_content` ile bul.
2. **Guncel web bilgisi / karsilastirmalar:** `web_search` ve gerekirse `web_fetch_content` ile resmi dokuman, GitHub repo ve birincil kaynaklari tara.
3. **Karmasik cok adimli kararlar:** `sequential-thinking` MCP ile problemi alt parcalara bol, varsayimlari kontrol et.

## 2. Dogrulama ve Raporlama
- Tek bir blog yazisina guvenme; fiyat, surum, API imzasi veya guvenlik iddialarini birincil kaynaktan teyit et.
- Bulamadigin veya dogrulayamadigin degeri tahminle doldurma, acikca belirt.
- Sonucu kisa ozet, karsilastirma tablosu (gerekliyse) ve dogrudan uygulanabilir sonraki adimlarla sun.
