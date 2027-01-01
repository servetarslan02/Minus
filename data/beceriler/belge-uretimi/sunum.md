# PowerPoint (.pptx)

`python-pptx` kullan.

## Önce içeriği kur
- Kimin için, kaç dakika, sonunda ne karar verilecek? Canlı sunumda slayt başına yaklaşık 2 dakika.
- Slayt başına tek mesaj. Başlık konu adı değil, sonuç cümlesi olsun: "Satışlar" değil "Satışlar üç ayda ikiye katlandı". Sonuna nokta koyma.
- Ana mesaj en başta; son slayt yapılacakları söylesin.
- Gövde en fazla 4 kısa madde. Ayrıntı konuşmacı notuna gider.

## Yeni sunum
```python
from pptx import Presentation
from pptx.chart.data import CategoryChartData
from pptx.dml.color import RGBColor
from pptx.enum.chart import XL_CHART_TYPE, XL_LABEL_POSITION
from pptx.enum.text import MSO_ANCHOR
from pptx.util import Inches, Pt

KOYU, VURGU, GRI = RGBColor(0x1B, 0x2A, 0x33), RGBColor(0xC2, 0x4E, 0x2B), RGBColor(0x5B, 0x67, 0x6F)
s = Presentation()
s.slide_width, s.slide_height = Inches(13.333), Inches(7.5)        # varsayılan 4:3'tür
bos = s.slide_layouts[5]                                            # yalnızca başlık yer tutucusu

def slayt(baslik, notlar=""):
    x = s.slides.add_slide(bos)
    t = x.shapes.title
    t.left, t.top, t.width, t.height = Inches(0.7), Inches(0.5), Inches(11.9), Inches(1.1)
    t.text_frame.text = baslik
    t.text_frame.vertical_anchor = MSO_ANCHOR.TOP
    p = t.text_frame.paragraphs[0]
    p.alignment, p.font.size, p.font.bold, p.font.color.rgb, p.font.name = 1, Pt(32), True, KOYU, "Calibri"
    if notlar:
        x.notes_slide.notes_text_frame.text = notlar
    return x

def metin(x, sol, ust, en, boy, satirlar, boyut=18, renk=KOYU, kalin=False):
    k = x.shapes.add_textbox(Inches(sol), Inches(ust), Inches(en), Inches(boy)).text_frame
    k.word_wrap = True                                              # yoksa yazı tek satırda slayttan taşar
    for i, satir in enumerate(satirlar):
        p = k.paragraphs[0] if i == 0 else k.add_paragraph()
        r = p.add_run()
        r.text, r.font.size, r.font.bold, r.font.color.rgb, r.font.name = satir, Pt(boyut), kalin, renk, "Calibri"
        p.space_after = Pt(8)

x = slayt("Satışlar üç ayda ikiye katlandı", "Mart artışı yeni bayi ağından geldi.")
v = CategoryChartData()
v.categories = ["Ocak", "Şubat", "Mart"]
v.add_series("Ciro (bin TL)", (120, 180, 245))
g = x.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Inches(0.7), Inches(1.9), Inches(7.6), Inches(4.9), v).chart
g.has_legend = g.has_title = False
g.value_axis.visible = g.value_axis.has_major_gridlines = False
g.category_axis.tick_labels.font.size = Pt(14)
c = g.plots[0]
c.gap_width, c.has_data_labels = 60, True
c.data_labels.font.size, c.data_labels.position = Pt(16), XL_LABEL_POSITION.OUTSIDE_END
c.series[0].format.fill.solid()
c.series[0].format.fill.fore_color.rgb = VURGU
metin(x, 8.8, 2.2, 3.8, 1.2, ["+%104"], 54, VURGU, True)
metin(x, 8.8, 3.6, 3.8, 1.8, ["Ocaktan marta büyüme", "Kaynak: satış raporu"], 16, GRI)
s.save("sunum.pptx")
```

## Görünüm kuralları
- Sayı varsa grafik ya da büyük rakam, karşılaştırma varsa tablo, süreç varsa adımlar. Arka arkaya aynı düzeni kullanma.
- Başlık 28-36, gövde 16-20, kaynak ve açıklama en az 12 punto. Sığmıyorsa yazıyı küçültme; sözcük at ya da slaytı böl.
- Kenardan en az 0,5 inç, öğeler arasında 0,3-0,5 inç. Başlık her slaytta aynı yerde.
- Bir baskın renk, bir vurgu rengi, gri. Renk konudan gelsin. Başlık altına çizgi, kenara renkli şerit, her yere kutu koyma.
- Yazı tipi: Calibri, Arial, Cambria. Yazıyı sola hizala.
- Grafik PowerPoint grafiği olsun (`add_chart`), resim değil; kullanıcı düzenleyebilsin.

## Şablonla ya da var olan sunumla çalışma
- `belge.py oku` ile slaytları, `belge.py resim` ile görünümü gör. `Presentation("sablon.pptx")` ile aç, `slide_layouts` içinden uygun düzeni seç.
- Metni `text_frame.text = ...` ile değil `run.text = ...` ile değiştir; ilki biçimi siler. Aynı metin birçok yerdeyse `belge.py degistir`.
- Fazla kalan yer tutucuyu sil: `sekil._element.getparent().remove(sekil._element)`. Şablonda 4 kişi, sende 3 varsa dördüncünün resmini de sil.
- python-pptx slayt kopyalayamaz; aynı düzenden yeni slayt ekle.
