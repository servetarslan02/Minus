# PDF

## Yeni PDF: önce HTML yaz
En iyi görünen yol: `write_file` ile HTML yaz, `belge.py pdf rapor.html` ile çevir. Edge ya da Chrome kullanır, Türkçe harfleri kendisi gömer.

```html
<!doctype html><html lang="tr"><head><meta charset="utf-8"><title>Fiyat teklifi</title><style>
@page { size: A4; margin: 20mm 18mm; }
body { font: 11pt/1.5 "Segoe UI", Arial, sans-serif; color: #1b2a33; margin: 0; }
h1 { font-size: 22pt; margin: 0 0 6mm; } h2 { font-size: 14pt; margin: 8mm 0 2mm; break-after: avoid; }
table { width: 100%; border-collapse: collapse; } thead { display: table-header-group; }
th, td { padding: 2mm; border-bottom: .3mm solid #c9d1d6; text-align: left; } tr { break-inside: avoid; }
.sayi { text-align: right; font-variant-numeric: tabular-nums; }
</style></head><body><h1>Fiyat teklifi</h1>
<table><thead><tr><th>Kalem</th><th class="sayi">Tutar</th></tr></thead>
<tbody><tr><td>Kurulum</td><td class="sayi">1.250,00 TL</td></tr></tbody></table></body></html>
```

- Resim ve stil dosyaları yerel olsun; internetten çekilen dosya gelmeyebilir.
- Başlık sayfa sonunda yalnız kalmasın: `break-after: avoid`. Yeni sayfa: `break-before: page`.

Edge de Chrome da yoksa `reportlab`. Yerleşik Helvetica'da ğ, ş, ı, İ yoktur, kare basar; yazı tipini göm:

```python
import os
from reportlab.lib.pagesizes import A4
from reportlab.lib.styles import getSampleStyleSheet
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.platypus import Paragraph, SimpleDocTemplate, Spacer

yazi = os.path.join(os.environ.get("WINDIR", "C:/Windows"), "Fonts", "arial.ttf")
pdfmetrics.registerFont(TTFont("Arial", yazi))
pdfmetrics.registerFontFamily("Arial", normal="Arial", bold="Arial", italic="Arial", boldItalic="Arial")
stil = getSampleStyleSheet()
for ad in ("Normal", "Title", "Heading1"):
    stil[ad].fontName = "Arial"
SimpleDocTemplate("rapor.pdf", pagesize=A4, title="Rapor").build(
    [Paragraph("Işık raporu", stil["Title"]), Spacer(1, 12), Paragraph("Ciro arttı.", stil["Normal"])])
```

## Oku ve veri çıkar
- `belge.py oku dosya.pdf` metni ve tabloları verir. Tablo yanlış bölünmüşse `pdfplumber` ile `page.extract_tables({"vertical_strategy": "text"})` dene.
- Metin boş gelirse sayfa taranmıştır: `belge.py resim` ile görüntüsünü al, `read_file` ile bak. Göremiyorsan OCR gerektiğini söyle; tahminle doldurma.
- Çıkardığın sayıların toplamını belgedeki toplamla karşılaştır.

## Birleştir, böl, döndür, şifrele
```python
from pypdf import PdfReader, PdfWriter
y = PdfWriter()
y.append("a.pdf")
y.append("b.pdf", pages=(0, 2))          # ilk iki sayfa
y.pages[0].rotate(90)
y.write("birlesik.pdf")
```

- Şifre koyma: `y.encrypt(parola, algorithm="AES-256")`, `cryptography` paketi ister. Parolayı kullanıcıdan al, betik dosyasında ya da özette bırakma.
- Şifreli PDF'i yalnızca kullanıcının verdiği parolayla aç; kırmaya çalışma.
- Filigran: filigran sayfasını `page.merge_page(filigran.pages[0])` ile üstüne bas.

## Form doldur
1. `belge.py form dosya.pdf` alanları verir. Hangi alanın ne olduğu belli değilse `belge.py resim` ile bak.
2. Değerleri `degerler.json` dosyasına yaz. Bilmediğin kişisel bilgiyi (TC kimlik, adres, IBAN) kullanıcıya sor, uydurma, hafızaya yazma.
3. `belge.py doldur dosya.pdf degerler.json`, sonra `resim` ile kontrol et.

- Form alanı yoksa `form` yazıların yerini punto olarak verir; `[{"sayfa": 1, "x": 110, "y": 81, "metin": "..."}]` biçiminde yaz.
- İmza, onay ve "okudum, kabul ediyorum" kutuları kullanıcınındır: boş bırak ve söyle.
