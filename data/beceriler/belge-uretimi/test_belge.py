"""Çalıştırma: python -m unittest test_belge (python-docx, openpyxl, python-pptx, pypdf, pdfplumber, reportlab gerekir)."""
import contextlib
import io
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

BURASI = Path(__file__).resolve().parent
sys.path.insert(0, str(BURASI))
import belge

import docx
import openpyxl
import pdfplumber
from docx.shared import Cm
from pptx import Presentation
from pptx.util import Inches, Pt
from pypdf import PdfReader
from reportlab.pdfgen import canvas

OFIS_VAR = bool(belge.program("libreoffice")) or belge.office_var("Word")


class Taban(unittest.TestCase):
    def setUp(self):
        self.k = Path(tempfile.mkdtemp(prefix="belge test ı_"))
        self.addCleanup(shutil.rmtree, self.k, True)

    def calistir(self, *args):
        cikti, hata = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(cikti), contextlib.redirect_stderr(hata):
            kod = belge.main([str(a) for a in args])
        return kod, cikti.getvalue() + hata.getvalue()

    def sozlesme(self):
        d = docx.Document()
        d.styles.element.find(f".//{belge.W}lang").set(f"{belge.W}val", "tr-TR")
        d.sections[0].page_width, d.sections[0].page_height = Cm(21), Cm(29.7)
        d.add_heading("Sözleşme", 1)
        p = d.add_paragraph("Taraf: ")
        p.add_run("Işık ").bold = True
        p.add_run("Yazı")
        p.add_run("lım A.Ş.").italic = True
        p.add_run(" kabul eder; Işık Yazılım A.Ş. öder.")
        d.add_table(1, 1).cell(0, 0).text = "Işık Yazılım A.Ş. payı"
        d.sections[0].footer.paragraphs[0].text = "Işık Yazılım A.Ş."
        yol = self.k / "sozlesme.docx"
        d.save(str(yol))
        return yol

    def tablo(self, hucreler, ad="t.xlsx"):
        w = openpyxl.Workbook()
        for yer, deger in hucreler.items():
            w.active[yer] = deger
        yol = self.k / ad
        w.save(yol)
        return yol


class TestDegistir(Taban):
    def test_bolunmus_yaziyi_bicimi_bozmadan_degistirir(self):
        yol = self.sozlesme()
        once = yol.read_bytes()
        kod, cikti = self.calistir("degistir", yol, "Işık Yazılım A.Ş.", "Güneş Ltd.")
        self.assertEqual(kod, 0, cikti)
        self.assertIn("4 yerde", cikti)
        self.assertEqual(yol.read_bytes(), once, "kaynak değişmemeli")
        d = docx.Document(str(self.k / "sozlesme-yeni.docx"))
        self.assertEqual(d.paragraphs[1].text, "Taraf: Güneş Ltd. kabul eder; Güneş Ltd. öder.")
        self.assertTrue(next(r for r in d.paragraphs[1].runs if "Güneş" in r.text).bold)
        self.assertEqual(d.tables[0].cell(0, 0).text, "Güneş Ltd. payı")
        self.assertEqual(d.sections[0].footer.paragraphs[0].text, "Güneş Ltd.")

    def test_izlenen_degisiklik_reddedilince_eski_metin_geri_gelir(self):
        yol = self.sozlesme()
        kod, cikti = self.calistir("degistir", yol, "Işık Yazılım A.Ş.", "Güneş Ltd.", "--izle", "--yazar", "Ada", "-o", self.k / "i.docx")
        self.assertEqual(kod, 0, cikti)
        govde = docx.Document(str(self.k / "i.docx")).element.body
        p = list(govde.iter(f"{belge.W}p"))[1]

        def metin(atla, etiketler):
            return "".join(t.text or "" for t in p.iter() if t.tag in etiketler and not any(u.tag == belge.W + atla for u in t.iterancestors()))
        W = belge.W
        self.assertEqual(metin("ins", (W + "t", W + "delText")), "Taraf: Işık Yazılım A.Ş. kabul eder; Işık Yazılım A.Ş. öder.")
        self.assertEqual(metin("del", (W + "t",)), "Taraf: Güneş Ltd. kabul eder; Güneş Ltd. öder.")
        kimlikler = [e.get(W + "id") for e in govde.iter(W + "ins", W + "del")]
        self.assertEqual(len(kimlikler), len(set(kimlikler)))
        self.assertEqual({e.get(W + "author") for e in govde.iter(W + "ins", W + "del")}, {"Ada"})

    def test_izlenirken_bir_parcadaki_sekme_ve_birden_cok_eslesme(self):
        d = docx.Document()
        d.add_paragraph("ab\tab ab")
        d.save(str(self.k / "s.docx"))
        self.assertEqual(self.calistir("degistir", self.k / "s.docx", "ab", "xyz", "--izle", "-o", self.k / "c.docx")[0], 0)
        p = docx.Document(str(self.k / "c.docx")).paragraphs[0]._p
        W = belge.W
        self.assertEqual("".join("\t" if t.tag == W + "tab" else t.text for t in p.iter(W + "t", W + "tab")), "xyz\txyz xyz")

    def test_bulunamayan_metin_ve_var_olan_cikti_reddedilir(self):
        yol = self.sozlesme()
        self.assertEqual(self.calistir("degistir", yol, "yok böyle", "x")[0], 2)
        self.assertFalse((self.k / "sozlesme-yeni.docx").exists())
        self.assertEqual(self.calistir("degistir", yol, "Işık", "x", "-o", yol, "--uzerine")[0], 2, "kaynağın üstüne yazılmaz")
        (self.k / "var.docx").write_text("dokunma")
        self.assertEqual(self.calistir("degistir", yol, "Işık", "x", "-o", self.k / "var.docx")[0], 2)
        self.assertEqual((self.k / "var.docx").read_text(), "dokunma")


class TestKontrol(Taban):
    def test_formul_yanlislari_acmadan_bulunur(self):
        for formul, beklenen in {
            "=TOPLA(A1:A2)": "SUM", "=eğer(A1>0,1,2)": "IF", "=IF(A1>0;1;2)": "noktalı virgül", "=SUM(A1:A2": "parantez",
            "=Yok!A1": "'Yok'", "='Eski Sayfa'!A1": "Eski Sayfa", "=TEXTJOIN(1,1,A1)": "_xlfn", "=#REF!+1": "#REF!", "=_xlfn.UNIQUE(A1:A3)": "ilk hücre",
        }.items():
            with self.subTest(formul=formul):
                self.assertIn(beklenen, " ".join(belge.formul_hatalari(formul, {"sheet"})))
        for dogru in ('=IF(A1>0,"a;b(","c")', "=SUM(Sheet!A1:A3)", "='Sheet'!A1", "=INDEX({1,2;3,4},1,2)", "=_xlfn.IFS(A1>0,1,TRUE,2)", "=AVERAGE(A1:A3)",
                      "=SUMIFS(C:C,A:A,\"x\")", "=ROUND(A1,2)&\" TL\""):
            with self.subTest(formul=dogru):
                self.assertEqual(list(belge.formul_hatalari(dogru, {"sheet"})), [])

    def test_excel_uyarilari(self):
        yol = self.tablo({"A1": "Ay", "B1": "Tutar", "A2": "Oca", "B2": 1234567.5, "A3": "Toplam", "B3": 1234567.5})
        w = openpyxl.load_workbook(yol)
        w.active["B2"].number_format = '#,##0.00 "TL"'
        w.save(yol)
        kod, cikti = self.calistir("kontrol", yol)
        self.assertEqual(kod, 0)
        self.assertIn("sabit sayı: Sheet!B3", cikti)
        self.assertIn("#####", cikti)

    def test_word_kusurlari(self):
        d = docx.Document()
        d.add_paragraph().add_run("Giriş").bold = True
        d.add_paragraph("• elle")
        for _ in range(3):
            d.add_paragraph("")
        d.add_paragraph("[buraya ad] için ğ")
        t = d.add_table(1, 3)
        for c in t.columns:
            c.width = Cm(9)
        d.save(str(self.k / "k.docx"))
        kod, cikti = self.calistir("kontrol", self.k / "k.docx")
        self.assertEqual(kod, 1)
        for parca in ("taklit edilmiş başlık", "madde işareti", "boş paragraf", "A4 değil", "dili Türkçe değil", "Tablo sayfa alanından geniş", "yer tutucu"):
            self.assertIn(parca, cikti)
        self.assertEqual(self.calistir("kontrol", self.sozlesme())[1].count("HATA"), 0)

    def test_slayt_kusurlari(self):
        s = Presentation()
        x = s.slides.add_slide(s.slide_layouts[1])
        x.shapes.title.text = "Başlık"
        x.placeholders[1].text = "uzun uzun metin " * 80
        y = s.slides.add_slide(s.slide_layouts[1])
        y.shapes.title.text = "Lorem ipsum"
        y.shapes.add_textbox(Inches(9), Inches(1), Inches(4), Inches(1)).text_frame.text = "taşar"
        s.save(str(self.k / "k.pptx"))
        kod, cikti = self.calistir("kontrol", self.k / "k.pptx")
        self.assertEqual(kod, 1)
        for parca in ("sığmıyor: 1. slayt", "dışına taşan şekil: 2. slayt", "Boş bırakılmış yer tutucu", "Lorem"):
            self.assertIn(parca, cikti)

    def test_slaytta_bilerek_yapilan_yerlesim_kusur_sayilmaz(self):
        s = Presentation()
        x = s.slides.add_slide(s.slide_layouts[6])
        def yazi(metin, punto, *yer):
            k = x.shapes.add_textbox(*map(Pt, yer))
            k.name, k.text_frame.word_wrap = "", True
            k.text_frame.text = metin
            k.text_frame.paragraphs[0].runs[0].font.size = Pt(punto)
        yazi("Gelir", 24, 300, 100, 85, 23)  # tek satır, kutu harf boyunda: ekranda taşmıyor
        yazi("2", 24, 600, 100, 60, 21 + 4)
        sus = x.shapes.add_shape(1, Pt(-20), Pt(90), Pt(340), Pt(30))  # kenardan taşan boş süs, yazının altına giriyor
        sus.name = ""
        yazi("Dik başlık", 24, 500, 300, 400, 40)
        x.shapes[-1].rotation = 90  # çevrilmeden sağdan taşıyor görünür, ekranda içeride
        s.save(str(self.k / "iyi.pptx"))
        kod, cikti = self.calistir("kontrol", self.k / "iyi.pptx")
        self.assertEqual(kod, 0, cikti)
        self.assertNotIn("Üst üste", cikti)

        yazi("Birinci kutu", 20, 100, 300, 200, 40)
        yazi("İkinci kutu", 20, 200, 310, 200, 40)
        s.save(str(self.k / "kotu.pptx"))
        cikti = self.calistir("kontrol", self.k / "kotu.pptx")[1]
        self.assertIn("“Birinci kutu” ile “İkinci kutu”", cikti)  # adsız şekil yazısıyla anılır

    def test_bos_belge_soylenir(self):
        Presentation().save(str(self.k / "b.pptx"))
        docx.Document().save(str(self.k / "b.docx"))
        for ad in ("b.pptx", "b.docx"):
            kod, cikti = self.calistir("kontrol", self.k / ad)
            self.assertEqual((kod, "HATA: Belge boş" in cikti), (1, True), cikti)

    def test_pdfte_kaybolan_turkce_harf(self):
        c = canvas.Canvas(str(self.k / "k.pdf"))
        c.drawString(100, 700, "ışık")
        c.drawString(580, 600, "taşan yazı")
        c.save()
        kod, cikti = self.calistir("kontrol", self.k / "k.pdf")
        self.assertEqual(kod, 1)
        self.assertIn("Basılamayan harf", cikti)
        self.assertIn("dışına taşıyor", cikti)

    def test_bozuk_ve_eksik_dosya_anlasilir_hata_verir(self):
        (self.k / "b.docx").write_bytes(b"PK bozuk")
        for args in (("oku", self.k / "b.docx"), ("kontrol", self.k / "yok.xlsx"), ("kontrol", self.k / "b.txt")):
            kod, cikti = self.calistir(*args)
            self.assertEqual(kod, 2, args)
            self.assertIn("HATA:", cikti)


class TestOku(Taban):
    def test_excel_formul_ve_hesaplanmamis(self):
        kod, cikti = self.calistir("oku", self.tablo({"A1": "ş|x", "A2": 2, "A3": "=A2*2"}))
        self.assertEqual(kod, 0)
        self.assertIn("A3: =A2*2  (henüz hesaplanmamış)", cikti)
        self.assertIn("ş\\|x", cikti)

    def test_uzun_tablo_sinirlanir_ve_dosyaya_yazilir(self):
        yol = self.tablo({f"A{i}": i for i in range(1, 300)})
        self.assertIn("... 199 satır daha", self.calistir("oku", yol)[1])
        self.calistir("oku", yol, "--satir", 1000, "-o", self.k / "c.md")
        self.assertIn("| 299 | 299 |", (self.k / "c.md").read_text(encoding="utf-8"))


class TestForm(Taban):
    def form(self):
        yol = self.k / "f.pdf"
        c = canvas.Canvas(str(yol))
        c.drawString(50, 790, "Form")
        f = c.acroForm
        f.textfield(name="ad", x=50, y=750, width=200, height=20)
        f.textfield(name="kod", x=50, y=700, width=200, height=20, maxlen=6, fieldFlags="comb")
        f.choice(name="il", options=["Ankara", "İzmir"], value="Ankara", x=50, y=650, width=100, height=20)
        f.checkbox(name="onay", x=50, y=600)
        c.save()
        return yol

    def doldur(self, yol, deger):
        (self.k / "d.json").write_text(json.dumps(deger, ensure_ascii=False), encoding="utf-8")
        return self.calistir("doldur", yol, self.k / "d.json", "--uzerine")

    def test_turkce_deger_gomulu_yaziyla_cizilir(self):
        kod, cikti = self.doldur(self.form(), {"ad": "Işıl Şağan", "kod": "ŞĞ12", "il": "İzmir", "onay": True})
        self.assertEqual(kod, 0, cikti)
        okur = PdfReader(self.k / "f-dolu.pdf")
        self.assertEqual({k: str(v.get("/V")) for k, v in okur.get_fields().items()}, {"ad": "Işıl Şağan", "kod": "ŞĞ12", "il": "İzmir", "onay": "/Yes"})
        for ad, kutu in belge.alan_kutulari(okur.pages):
            if ad == "onay":
                continue
            yazilar = kutu["/AP"]["/N"].get_object()["/Resources"]["/Font"]
            self.assertTrue(any("/FontFile2" in f.get_object().get("/FontDescriptor", {}) for f in yazilar.values()), ad)

    def test_gecersiz_alan_ve_deger_dosya_yazmaz(self):
        kod, cikti = self.doldur(self.form(), {"adi": "x", "il": "Van"})
        self.assertEqual(kod, 2)
        self.assertIn("“adi” adlı alan yok", cikti)
        self.assertIn("Ankara, İzmir", cikti)
        self.assertFalse((self.k / "f-dolu.pdf").exists())

    def test_duz_pdfin_ustune_yazar(self):
        yol = self.k / "duz.pdf"
        c = canvas.Canvas(str(yol))
        c.drawString(50, 760, "Ad Soyad:")
        c.save()
        self.assertIn("taban=", self.calistir("form", yol)[1])
        self.assertEqual(self.doldur(yol, [{"sayfa": 1, "x": 110, "y": 82, "metin": "Şükrü İnce"}])[0], 0)
        with pdfplumber.open(self.k / "duz-dolu.pdf") as pdf:
            self.assertIn("Ad Soyad: Şükrü İnce", pdf.pages[0].extract_text())
        self.assertEqual(self.doldur(yol, [{"sayfa": 1, "x": 580, "y": 82, "metin": "uzun metin"}])[0], 2)
        self.assertEqual(self.doldur(yol, [{"sayfa": 4, "x": 1, "y": 82, "metin": "x"}])[0], 2)


class TestDonusturme(Taban):
    @unittest.skipUnless(os.name == "nt", "Windows kayıt defteri")
    def test_kaldirilmis_officein_kaydi_kurulu_sayilmaz(self):
        import winreg
        for komut, var in [(r"C:\yok\WINWORD.EXE /Automation", False), (f'"{sys.executable}" /Automation', True)]:
            with mock.patch.object(winreg, "QueryValue", side_effect=["{kimlik}", komut]):
                self.assertIs(belge.office_var("Word"), var)

    def test_program_yoksa_soyler(self):
        with mock.patch.object(belge, "program", return_value=None), mock.patch.object(belge, "office_var", return_value=False):
            kod, cikti = self.calistir("pdf", self.sozlesme())
            self.assertEqual(kod, 2)
            self.assertIn("yapılamadığını kullanıcıya söyle", cikti)
            self.assertIn("yok", self.calistir("durum")[1])

    def test_eksik_paketin_komutunu_verir(self):
        with mock.patch.dict(sys.modules, {"docx": None}):
            kod, cikti = self.calistir("oku", self.sozlesme())
        self.assertEqual(kod, 3)
        self.assertIn("Kur ve yeniden dene", cikti)
        self.assertIn("python-docx", cikti)

    @unittest.skipIf(os.name == "nt", "sahte tarayıcı kabuk betiğidir")
    def test_html_tarayiciya_dogru_secenekle_verilir(self):
        sahte = self.k / "tarayici"
        kaynak = self.k / "kaynak.pdf"
        c = canvas.Canvas(str(kaynak))
        c.drawString(50, 50, "x")
        c.save()
        sahte.write_text(f'#!/bin/sh\necho "$@" > "{self.k}/args"\nfor a; do case "$a" in --print-to-pdf=*) cp "{kaynak}" "${{a#*=}}";; esac; done\n')
        sahte.chmod(sahte.stat().st_mode | stat.S_IEXEC)
        (self.k / "r.html").write_text("<p>ş</p>", encoding="utf-8")
        with mock.patch.object(belge, "program", return_value=str(sahte)):
            kod, cikti = self.calistir("pdf", self.k / "r.html")
        self.assertEqual(kod, 0, cikti)
        args = (self.k / "args").read_text()
        for parca in ("--headless=new", "--no-pdf-header-footer", "--user-data-dir=", "file:///"):
            self.assertIn(parca, args)

    def test_office_yollari_komut_metnine_girmez(self):
        cagri = {}

        def sahte(komut, **kw):
            cagri.update(komut=komut, ortam=kw["env"])
            return subprocess.CompletedProcess(komut, 0, "", "")
        with mock.patch.object(belge.subprocess, "run", sahte):
            belge.office_calistir("Word", Path("a'; Remove-Item x.docx"), Path("b.pdf"))
        self.assertNotIn("Remove-Item", " ".join(cagri["komut"]))
        self.assertIn("Remove-Item", cagri["ortam"]["BELGE_GIRDI"])
        for ad, betik in belge._COM.items():
            self.assertIn("AutomationSecurity=3", betik, ad)
            self.assertEqual(betik.count("{"), betik.count("}"), ad)

    @unittest.skipUnless(OFIS_VAR, "Office ya da LibreOffice yok")
    def test_hesapla_deger_yazar_baska_seye_dokunmaz(self):
        yol = self.tablo({"A1": 2, "A2": "=A1*3", "A3": '=IF(A1>1,"çok","az")', "A4": "=A1/0", "A5": "=A1>1"})
        w = openpyxl.load_workbook(yol)
        w.create_sheet("Özet ş")["A1"] = "=Sheet!A2+1"
        w.active["A2"].number_format = "0.00"
        w.save(yol)
        once = zipfile.ZipFile(yol)
        oncekiler = {n: once.read(n) for n in once.namelist() if "worksheets" not in n}
        once.close()
        kod, cikti = self.calistir("hesapla", yol)
        self.assertEqual(kod, 1)
        self.assertIn("Sheet!A4 #DIV/0!", cikti)
        d = openpyxl.load_workbook(yol, data_only=True)
        self.assertEqual([d["Sheet"][f"A{i}"].value for i in range(2, 6)], [6, "çok", "#DIV/0!", True])
        self.assertEqual(d["Özet ş"]["A1"].value, 7)
        self.assertEqual(openpyxl.load_workbook(yol)["Sheet"]["A2"].value, "=A1*3")
        with zipfile.ZipFile(yol) as z:
            self.assertEqual({n: z.read(n) for n in oncekiler}, oncekiler)

    @unittest.skipUnless(OFIS_VAR, "Office ya da LibreOffice yok")
    def test_acik_dosyada_hesapla_iz_birakmaz(self):
        yol = self.tablo({"A1": 2, "A2": "=A1*3"})
        once = yol.read_bytes()
        with mock.patch.object(belge.os, "replace", side_effect=PermissionError):
            kod, cikti = self.calistir("hesapla", yol)
        self.assertEqual(kod, 2)
        self.assertIn("açıksa", cikti)
        self.assertEqual([x.name for x in self.k.iterdir()], [yol.name])
        self.assertEqual(yol.read_bytes(), once)

    @unittest.skipUnless(OFIS_VAR, "Office ya da LibreOffice yok")
    def test_pdf_ve_resim(self):
        yol = self.sozlesme()
        self.assertEqual(self.calistir("pdf", yol)[0], 0)
        with pdfplumber.open(self.k / "sozlesme.pdf") as pdf:
            self.assertIn("Işık Yazılım", pdf.pages[0].extract_text())
        kod, cikti = self.calistir("resim", self.k / "sozlesme.pdf", "--sayfa", "1")
        self.assertEqual(kod, 0)
        self.assertEqual((self.k / "sozlesme-resim/sayfa-01.png").read_bytes()[1:4], b"PNG")
        self.assertEqual(self.calistir("resim", self.k / "sozlesme.pdf", "--sayfa", "abc")[0], 2)


class TestRehberler(Taban):
    """Rehberlerdeki kod parçaları olduğu gibi çalışmalı; model onları kopyalar."""

    def bloklar(self, dosya):
        return re.findall(r"```python\n(.*?)```", (BURASI / dosya).read_text(encoding="utf-8"), re.S)

    def calistir_blok(self, kod):
        ortam = dict(os.environ, PYTHONUTF8="1")
        if os.name != "nt":
            (self.k / "Fonts").mkdir(exist_ok=True)
            shutil.copy(belge.yazi_tipi(), self.k / "Fonts/arial.ttf")
            ortam["WINDIR"] = str(self.k)
        r = subprocess.run([sys.executable, "-c", kod], cwd=self.k, env=ortam, capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)

    def temiz(self, dosya):
        kod, cikti = self.calistir("kontrol", self.k / dosya)
        self.assertEqual(kod, 0, cikti)
        return cikti

    def test_word(self):
        yeni, yorum = self.bloklar("word.md")
        self.calistir_blok(yeni)
        self.assertNotIn("UYARI", self.temiz("rapor.docx"))
        d = docx.Document()
        d.add_paragraph("Fesih hakkı saklıdır.")
        d.save(str(self.k / "sozlesme.docx"))
        self.calistir_blok(yorum)
        self.assertIn("[yorum, Minus] Süre belirtilmemiş.", self.calistir("oku", self.k / "sozlesme-yorumlu.docx")[1])

    def test_excel(self):
        self.calistir_blok(self.bloklar("excel.md")[0])
        self.assertNotIn("sütun", self.temiz("butce.xlsx").lower())
        if OFIS_VAR:
            self.assertEqual(self.calistir("hesapla", self.k / "butce.xlsx")[0], 0)
            self.assertNotIn("UYARI", self.temiz("butce.xlsx"))
            s = openpyxl.load_workbook(self.k / "butce.xlsx", data_only=True).active
            self.assertAlmostEqual(s["D7"].value, (15000 + 450.5 * 12) * 1.2)

    def test_sunum(self):
        self.calistir_blok(self.bloklar("sunum.md")[0])
        self.assertNotIn("UYARI", self.temiz("sunum.pptx"))

    def test_pdf(self):
        rapor, birlestir = self.bloklar("pdf.md")
        self.calistir_blok(rapor)
        self.assertNotIn("UYARI", self.temiz("rapor.pdf"))
        for ad in "ab":
            shutil.copy(self.k / "rapor.pdf", self.k / f"{ad}.pdf")
        self.calistir_blok(birlestir.replace("(0, 2)", "(0, 1)"))
        self.assertEqual(len(PdfReader(self.k / "birlesik.pdf").pages), 2)

    def test_komutlar_gercekten_var(self):
        var = set(re.findall(r'komut\("(\w+)"', (BURASI / "belge.py").read_text(encoding="utf-8")))
        for dosya in BURASI.glob("*.md"):
            for ad in re.findall(r"belge\.py (\w+)", dosya.read_text(encoding="utf-8")):
                self.assertIn(ad, var, dosya.name)


if __name__ == "__main__":
    unittest.main()
