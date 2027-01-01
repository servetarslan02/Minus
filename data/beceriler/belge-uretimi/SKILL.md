---
name: belge-uretimi
description: "PDF, Word (docx), Excel (xlsx) tablosu ve PowerPoint (pptx) sunumu oluşturma, düzenleme, dönüştürme ve veri çıkarma: rapor, fatura, özgeçmiş, bütçe."
metadata:
  version: "1.1"
---

# Belge Uretimi ve Duzenleme

## 1. Format Secimi
- **Rapor / yazdirilabilir dokuman / fatura / ozgecmis:** PDF (HTML->PDF veya ReportLab/WeasyPrint).
- **Duzenlenebilir metin / sozlesme / dokumantasyon:** Word (`.docx`, `python-docx`).
- **Tablo / butce / analiz / formul:** Excel (`.xlsx`, `openpyxl` — sabit sayi yerine gercek Excel formulleri kullan).
- **Sunum / pitch deck:** PowerPoint (`.pptx`, `python-pptx`).

## 2. Kalite Kurallari
- Kullanici veya kaynak dosyalardan gelmeyen isim, tarih, tutar veya metrik uydurma.
- Tablo basliklarini net, sutun genisliklerini metin tasmayacak sekilde ayarla.
- Excel dosyalarinda toplam/ortalama/yuzde gibi alanlari elle hesaplayip yapistirmak yerine `=SUM(...)`, `=AVERAGE(...)` formulleriyle yaz.
- Uzun dokumanlarda tutarli yazi tipi, hiyerarsik basliklar ve yeterli kenar boslugu birak.

## 3. Dogrulama
- Dosyayi olusturduktan sonra varligini, boyutunu ve icerigini kontrol et.
- Mumkunse sayfa sayisini, formul hatalarini (`#REF!`, `#DIV/0!`, `#VALUE!`) veya metin ciktisini okuyarak teyit et.
- Cikti dosyasinin tam yolunu kullaniciya bildir.
