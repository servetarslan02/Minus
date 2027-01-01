# Excel (.xlsx) ve CSV

`openpyxl` kullan.

## Yeni tablo
```python
from openpyxl import Workbook
from openpyxl.chart import BarChart, Reference
from openpyxl.styles import Alignment, Font, PatternFill
from openpyxl.utils import get_column_letter
from openpyxl.worksheet.properties import PageSetupProperties

w = Workbook()
s = w.active
s.title = "Bütçe"
s.append(["Kalem", "Birim fiyat", "Adet", "Tutar"])
for ad, fiyat, adet in [("Kira", 15000, 1), ("Lisans", 450.5, 12)]:
    s.append([ad, fiyat, adet, f"=B{s.max_row + 1}*C{s.max_row + 1}"])
son = s.max_row
s.append(["KDV oranı", 0.20])
s.append(["Ara toplam", None, None, f"=SUM(D2:D{son})"])
s.append(["KDV", None, None, f"=D{son + 2}*B{son + 1}"])
s.append(["Genel toplam", None, None, f"=D{son + 2}+D{son + 3}"])

for h in s[1]:
    h.font, h.fill = Font(name="Calibri", bold=True, color="FFFFFF"), PatternFill("solid", fgColor="1F3A4D")
    h.alignment = Alignment(horizontal="center")
for satir in s.iter_rows(min_row=2):
    for h in satir:
        if h.column in (2, 4):
            h.number_format = '#,##0.00 "TL"'
s.cell(son + 1, 2).number_format = "0%"                  # oran kesir saklanır: 0.20
s.cell(son + 1, 2).font = Font(name="Calibri", color="0000FF")           # mavi: kullanıcının değiştireceği girdi
for i, en in enumerate((22, 16, 8, 18), 1):
    s.column_dimensions[get_column_letter(i)].width = en
s.freeze_panes = "A2"
s.page_setup.orientation, s.page_setup.paperSize = "landscape", 9        # A4 yatay
s.sheet_properties.pageSetUpPr = PageSetupProperties(fitToPage=True)     # baskıda ene sığdır
s.page_setup.fitToHeight = 0

g = BarChart()
g.add_data(Reference(s, min_col=4, min_row=1, max_row=son), titles_from_data=True)
g.set_categories(Reference(s, min_col=1, min_row=2, max_row=son))
g.title, g.legend = "Kalemlere göre tutar", None
g.title.overlay = False
g.x_axis.delete = g.y_axis.delete = False                # yoksa Excel eksenleri çizmez
s.add_chart(g, "F2")
w.save("butce.xlsx")
```

Sonra: `belge.py hesapla butce.xlsx`, ardından `belge.py kontrol butce.xlsx`.

## Formül kuralları
- Toplam, oran ve ortalamayı Python'da hesaplayıp sayı yazma; formül yaz. Oran, kur, KDV gibi varsayımlar kendi etiketli hücresinde dursun: `=B5*(1+$B$6)`.
- **İşlev adı İngilizce, ayraç virgül.** Dosyada `=IF(A1>0,"var","yok")` durur, Türkçe Excel onu kendisi `EĞER` ve `;` ile gösterir. `=EĞER(...)` ya da `;` yazarsan `#AD?` çıkar. Ondalık ayracı da noktadır: `1.5`.
- Boşluklu ya da Türkçe harfli sayfa adı tek tırnak ister: `='Satış Verisi'!B5`.
- Sıfıra bölünebilecek yerde `=IF(C2=0,0,B2/C2)`.
- Arama için `INDEX` ile `MATCH`. `TEXTJOIN`, `IFS`, `MAXIFS`, `XLOOKUP` başına `_xlfn.` ister. `FILTER`, `SORT`, `UNIQUE` yazma; o işi Python'da yap, sonucu yaz.
- `hesapla` hatasız bitti diye formül doğru sayılmaz: iki üç sonucu elle hesaplayıp karşılaştır.

## Var olan dosyayı düzenle
- Önce `belge.py oku`. Değerler ve formüller birlikte görünür; girdi hücrelerini bul, formüllere dokunma.
- `load_workbook(yol, data_only=True)` ile açtığını **kaydetme**: bütün formüller sabit sayıya döner. Okumak için aç, yazmak için `data_only` olmadan yeniden aç.
- `.xlsm` için `keep_vba=True`, yoksa makrolar silinir.
- openpyxl kaydederken metin kutusu, şekil ve dilimleyiciyi düşürür. Dosyada bunlar varsa kullanıcıya önce söyle.
- Birleşik hücrede yalnızca sol üst hücreye yaz.
- Yeni adla kaydet; kullanıcı isterse aslının yerine koy.

## CSV
- Türkçe Excel'in verdiği CSV çoğunlukla `;` ayraçlı, ondalığı virgüllü ve `cp1254` kodludur. Önce ilk satırlara bak, sonra ayracı ve kodlamayı seç.
- `"1.234,50"` metnini sayıya çevir: `float(x.replace(".", "").replace(",", "."))`. Tarihi `datetime` yap, `number_format = "DD.MM.YYYY"` ver. Telefon, TC kimlik ve posta kodu metin kalsın, baştaki sıfır silinmesin.
- Excel'de açılacak CSV'yi `encoding="utf-8-sig"` ile yaz.
