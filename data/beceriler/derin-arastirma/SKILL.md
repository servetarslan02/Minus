---
name: derin-arastirma
description: Cok kaynakli teknik arastirma, kutuphane dokumani dogrulama (Context7), adim adim analiz (Sequential Thinking) ve kaynakli raporlama.
metadata:
  version: "1.0"
---

# Derin Arastirma ve Teknik Dogrulama

## 1. Kaynak Hiyerarsisi
1. **Kutuphane / Framework API sorulari:** Once `context7` (`resolve-library-id` + `query-docs`) ile guncel resmi dokumantasyonu oku.
2. **Guncel web bilgisi / karsilastirmalar:** `web_search` ve gerekirse `web_fetch_content` ile resmi dokuman, GitHub repo ve birincil kaynaklari tara.
3. **Karmasik cok adimli kararlar:** `sequential-thinking` MCP ile problemi alt parcalara bol, varsayimlari kontrol et.

## 2. Dogrulama ve Raporlama
- Tek bir blog yazisina guvenme; fiyat, surum, API imzasi veya guvenlik iddialarini birincil kaynaktan teyit et.
- Bulamadigin veya dogrulayamadigin degeri tahminle doldurma, acikca belirt.
- Sonucu kisa ozet, karsilastirma tablosu (gerekliyse) ve dogrudan uygulanabilir sonraki adimlarla sun.
