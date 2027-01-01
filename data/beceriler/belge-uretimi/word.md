# Word (.docx)

`python-docx` kullan. Hem yeni belge yazar hem var olanı açar.

## Yeni belge
```python
from docx import Document
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Mm, Pt, RGBColor

d = Document()
s = d.sections[0]
s.page_width, s.page_height = Mm(210), Mm(297)          # varsayılan Letter'dır, A4 yap
s.left_margin = s.right_margin = Mm(25)
d.styles.element.find(".//" + qn("w:lang")).set(qn("w:val"), "tr-TR")   # yoksa her sözcük kırmızı çizilir

def yazi(stil, boyut, renk=None, once=0, sonra=6):
    st = d.styles[stil]
    st.font.name, st.font.size = "Calibri", Pt(boyut)
    f = st.element.get_or_add_rPr().get_or_add_rFonts()
    for a in ("w:asciiTheme", "w:hAnsiTheme", "w:eastAsiaTheme", "w:cstheme"):
        f.attrib.pop(qn(a), None)                        # tema yazı tipi, verdiğin adı ezer
    if renk:
        st.font.color.rgb = RGBColor.from_string(renk)
    st.paragraph_format.space_before, st.paragraph_format.space_after = Pt(once), Pt(sonra)

yazi("Normal", 11)
yazi("Title", 24, "1F3A4D", sonra=12)
yazi("Heading 1", 16, "1F3A4D", once=18)
yazi("Heading 2", 13, "1F3A4D", once=12)

d.add_heading("Yıllık rapor", 0)
d.add_heading("Özet", 1)
p = d.add_paragraph("Ciro geçen yıla göre ")
p.add_run("yüzde 12").bold = True
p.add_run(" arttı.")
d.add_paragraph("İlk madde", style="List Bullet")        # sıralı liste: "List Number"

t = d.add_table(rows=1, cols=2, style="Light Grid Accent 1")
t.autofit = False
t.rows[0].cells[0].text, t.rows[0].cells[1].text = "Kalem", "Tutar"
for ad, tutar in [("Yazılım", "1.250,00 TL")]:
    h = t.add_row().cells
    h[0].text, h[1].text = ad, tutar
    h[1].paragraphs[0].alignment = WD_ALIGN_PARAGRAPH.RIGHT
for i, en in enumerate((Mm(110), Mm(50))):               # toplam, sayfa eninden kenarlar çıkınca kalanı geçmesin
    t.columns[i].width = en
    for h in t.columns[i].cells:                         # Word hücreye, LibreOffice sütuna bakar
        h.width = en
t.rows[0]._tr.get_or_add_trPr().append(OxmlElement("w:tblHeader"))   # başlık satırı her sayfada yinelenir

def alan(paragraf, kod):                                 # PAGE: sayfa numarası, NUMPAGES: toplam
    for tur, metin in (("begin", None), (None, kod), ("end", None)):
        r = paragraf.add_run()._r
        e = OxmlElement("w:fldChar" if tur else "w:instrText")
        if tur:
            e.set(qn("w:fldCharType"), tur)
        else:
            e.text = metin
        r.append(e)

alt = s.footer.paragraphs[0]
alt.alignment = WD_ALIGN_PARAGRAPH.CENTER
alan(alt, "PAGE")
d.save("rapor.docx")
```

- Başlık için `add_heading`, madde için `List Bullet` ve `List Number` stili. Kalın yazıyla başlık, elle `•` ya da `1.` yazma.
- Boşluğu `space_before` ve `space_after`, yeni sayfayı `d.add_page_break()` ile ver; boş paragraf dizme.
- Resim: `d.add_picture("g.png", width=Mm(160))`; alternatif metin: `d.inline_shapes[-1]._inline.docPr.set("descr", "Aylık ciro grafiği")`.
- Yatay sayfada eni ve boyu değiş tokuş et, `orientation = WD_ORIENT.LANDSCAPE` ver; biri yetmez.
- İçindekiler: paragrafa `alan(p, 'TOC \\o "1-2" \\h')` ekle. Sayfa numaraları Word'de F9 ile dolar, kullanıcıya söyle.

## Var olan belgeyi düzenle
1. `belge.py oku` ile içeriğe bak.
2. Yalnızca metin değişecekse `belge.py degistir sozlesme.docx "Eski Ltd." "Yeni A.Ş." -o sozlesme-yeni.docx`. Word yazıyı parçalara böldüğü için `run.text` içinde arama çoğu kez bulamaz; `paragraph.text = ...` ise biçimi siler.
   - Büyük/küçük harf ve ekler aynen aranır: `Ltd.'nin` gibi hâlleri `oku` çıktısında ara, her birini ayrı çalıştır.
3. Sözleşme ya da başkasının metniyse `--izle --yazar "Kullanıcının adı"` ekle: kullanıcı Word'de her değişikliği kabul ya da reddeder.
4. Yorum ekleme (`python-docx` 1.2 ve sonrası):

```python
from docx import Document
d = Document("sozlesme.docx")
p = next(p for p in d.paragraphs if "fesih" in p.text.lower())
d.add_comment(p.runs, text="Süre belirtilmemiş.", author="Minus", initials="M")
d.save("sozlesme-yorumlu.docx")
```

- Eski `.doc` açılmaz. Word ya da LibreOffice varsa önce docx yap; yoksa kullanıcıdan docx iste.
