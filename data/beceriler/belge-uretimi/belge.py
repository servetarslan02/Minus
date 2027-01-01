"""Word, Excel, PowerPoint ve PDF için okuma, denetim, dönüştürme ve form doldurma.

Ağa çıkmaz, hiçbir şey kurmaz, kaynak dosyayı değiştirmez (tek istisna: `hesapla`, Excel dosyasına yalnızca
formüllerin hesaplanmış değerlerini yazar). Kullanım: python belge.py --help
"""
import argparse
import copy
import json
import math
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

PAKETLER = {"docx": "python-docx", "openpyxl": "openpyxl", "pptx": "python-pptx", "pypdf": "pypdf",
            "pdfplumber": "pdfplumber", "pypdfium2": "pdfplumber", "reportlab": "reportlab", "lxml": "python-docx"}
OFIS = {".docx": "Word", ".doc": "Word", ".rtf": "Word", ".odt": "Word", ".xlsx": "Excel", ".xlsm": "Excel",
        ".xls": "Excel", ".csv": "Excel", ".pptx": "PowerPoint", ".ppt": "PowerPoint"}
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
S = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
ARTIK = re.compile(r"lorem ipsum|\bx{3,}\b|\bTODO\b|\[(?:buraya|insert|ad|isim|tarih|tutar)[^\]]*\]|\{\{.*?\}\}", re.I)


class Hata(Exception):
    pass


# ---- Ortam ----

def program(ad):
    """Kurulu programın yolu ya da None."""
    kokler = [os.environ.get(k, "") for k in ("ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA")]
    adaylar = {
        "libreoffice": (["soffice"], [r"LibreOffice\program\soffice.exe"]),
        "tarayici": (["msedge", "chrome", "chromium", "google-chrome"],
                     [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe"]),
    }[ad]
    for isim in adaylar[0]:
        if shutil.which(isim):
            return shutil.which(isim)
    return next((os.path.join(k, y) for y in adaylar[1] for k in kokler if k and os.path.isfile(os.path.join(k, y))), None)


def office_var(uygulama):
    """Office kaldırılınca kayıtları kalabilir; programın dosyası da yerinde olmalı."""
    if os.name != "nt":
        return False
    import winreg
    kok = winreg.HKEY_CLASSES_ROOT
    try:
        kimlik = winreg.QueryValue(kok, f"{uygulama}.Application\\CLSID")
        komut = winreg.QueryValue(kok, f"CLSID\\{kimlik}\\LocalServer32")
    except OSError:
        return False
    yol = re.match(r'\s*"?(.+?\.exe)', os.path.expandvars(komut), re.I)
    return bool(yol) and os.path.isfile(yol.group(1))


def yazi_tipi(kalin=False):
    """Türkçe harfleri olan, PDF'e gömülebilen bir TTF."""
    win = os.path.join(os.environ.get("WINDIR", r"C:\Windows"), "Fonts")
    son = ["arialbd.ttf", "segoeuib.ttf"] if kalin else ["arial.ttf", "segoeui.ttf"]
    linux = ["/usr/share/fonts/truetype/liberation/LiberationSans-%s.ttf" % ("Bold" if kalin else "Regular"),
             "/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf" % ("-Bold" if kalin else "")]
    yol = next((y for y in [os.path.join(win, s) for s in son] + linux if os.path.isfile(y)), None)
    if not yol:
        raise Hata("Türkçe harfleri olan bir yazı tipi bulunamadı (Arial ya da Segoe UI).")
    return yol


def cmd_durum(_):
    eksik = []
    for modul, paket in PAKETLER.items():
        try:
            __import__(modul)
        except ImportError:
            if paket not in eksik:
                eksik.append(paket)
    print("Python:", sys.version.split()[0])
    print("Paketler:", "tamam" if not eksik else "eksik: " + ", ".join(eksik))
    ofis = [u for u in ("Word", "Excel", "PowerPoint") if office_var(u)]
    print("Microsoft Office:", ", ".join(ofis) or "yok")
    print("LibreOffice:", program("libreoffice") or "yok")
    print("Tarayıcı (HTML'den PDF için):", program("tarayici") or "yok")
    if eksik:
        print("\nŞunu çalıştır, sonra devam et:\n  python -m pip install " + " ".join(eksik))
    if not ofis and not program("libreoffice"):
        print("\nOffice da LibreOffice da yok: belge üretilir ve `kontrol` edilir, ama PDF'e çevrilemez, resmi alınamaz, "
              "formül hesaplanamaz. Bunu kullanıcıya söyle.")
    return 0


def girdi(yol, *uzantilar):
    p = Path(yol).resolve()
    if not p.is_file():
        raise Hata(f"Dosya yok: {p}")
    if uzantilar and p.suffix.lower() not in uzantilar:
        raise Hata(f"{p.name}: bu komut yalnızca {', '.join(uzantilar)} ile çalışır.")
    return p


def cikti_yolu(istenen, varsayilan, uzerine, kaynak=None):
    p = Path(istenen or varsayilan).resolve()
    if kaynak and p == kaynak:
        raise Hata("Çıktı kaynak dosyanın üstüne yazılamaz; -o ile başka ad ver.")
    if p.exists() and not uzerine:
        raise Hata(f"{p} zaten var. Başka ad ver ya da --uzerine ekle.")
    p.parent.mkdir(parents=True, exist_ok=True)
    return p


# ---- Dönüştürme ----

# Yollar ortam değişkeniyle geçer; komut metnine karışmaz. Belge salt okunur açılır, makrolar kapalıdır.
_COM = {
    "Word": """$a=New-Object -ComObject Word.Application; try { $a.Visible=$false; $a.DisplayAlerts=0; $a.AutomationSecurity=3
$d=$a.Documents.Open($env:BELGE_GIRDI,$false,$true); $d.ExportAsFixedFormat($env:BELGE_CIKTI,17); $d.Close($false) } finally { $a.Quit() }""",
    "Excel": """$a=New-Object -ComObject Excel.Application; try { $a.Visible=$false; $a.DisplayAlerts=$false; $a.AutomationSecurity=3
$d=$a.Workbooks.Open($env:BELGE_GIRDI,0,$true); $d.ExportAsFixedFormat(0,$env:BELGE_CIKTI); $d.Close($false) } finally { $a.Quit() }""",
    # PowerPoint tek örnek çalışır: kullanıcının açık sunumu varsa program kapatılmaz.
    "PowerPoint": """$a=New-Object -ComObject PowerPoint.Application; try { $a.AutomationSecurity=3
$d=$a.Presentations.Open($env:BELGE_GIRDI,-1,0,0); $d.SaveAs($env:BELGE_CIKTI,32); $d.Close() } finally { if ($a.Presentations.Count -eq 0) { $a.Quit() } }""",
    "hesap": """$a=New-Object -ComObject Excel.Application; try { $a.Visible=$false; $a.DisplayAlerts=$false; $a.AutomationSecurity=3
$d=$a.Workbooks.Open($env:BELGE_GIRDI,0,$false); $a.CalculateFullRebuild(); $d.Save(); $d.Close($false) } finally { $a.Quit() }""",
}


def office_calistir(is_, kaynak, hedef=""):
    ortam = dict(os.environ, BELGE_GIRDI=str(kaynak), BELGE_CIKTI=str(hedef))
    komut = ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ErrorActionPreference='Stop'; " + _COM[is_]]
    try:
        r = subprocess.run(komut, env=ortam, capture_output=True, encoding="utf-8", errors="replace", timeout=180)
    except subprocess.TimeoutExpired:
        raise Hata("Office 3 dakikada yanıt vermedi; açık kalmış bir iletişim kutusu olabilir.") from None
    if r.returncode:
        raise Hata("Office işlemi başarısız: " + " ".join(r.stderr.split())[:400])


def libreoffice_calistir(kaynak, klasor, bicim):
    yol = program("libreoffice")
    if not yol:
        raise Hata("Bunun için Microsoft Office ya da LibreOffice gerekir; ikisi de kurulu değil. Belgeyi yine teslim et; bu adımın yapılamadığını kullanıcıya söyle.")
    with tempfile.TemporaryDirectory(prefix="belge_lo_", ignore_cleanup_errors=True) as profil:
        komut = [yol, f"-env:UserInstallation={Path(profil).as_uri()}", "--headless", "--norestore",
                 "--convert-to", bicim, "--outdir", str(klasor), str(kaynak)]
        try:
            r = subprocess.run(komut, capture_output=True, text=True, errors="replace", timeout=180)
        except subprocess.TimeoutExpired:
            raise Hata("LibreOffice 3 dakikada yanıt vermedi.") from None
    sonuc = Path(klasor) / f"{Path(kaynak).stem}.{bicim.split(':')[0]}"
    if not sonuc.is_file():
        raise Hata("LibreOffice dönüştüremedi: " + " ".join((r.stderr or r.stdout).split())[:400])
    return sonuc


def pdf_yap(kaynak, hedef):
    """Belgeyi ya da HTML'i PDF'e çevirir; kullanılan programın adını döner."""
    uzanti = kaynak.suffix.lower()
    with tempfile.TemporaryDirectory(prefix="belge_", ignore_cleanup_errors=True) as gecici:
        ara = Path(gecici) / "cikti.pdf"
        if uzanti in (".html", ".htm"):
            tarayici = program("tarayici")
            if not tarayici:
                raise Hata("HTML'den PDF için Edge ya da Chrome gerekir.")
            komut = [tarayici, "--headless=new", "--disable-gpu", "--no-first-run", "--no-pdf-header-footer",
                     f"--user-data-dir={Path(gecici) / 'profil'}", f"--print-to-pdf={ara}", kaynak.as_uri()]
            try:
                subprocess.run(komut, capture_output=True, timeout=120)
            except subprocess.TimeoutExpired:
                raise Hata("Tarayıcı 2 dakikada PDF üretmedi.") from None
            motor = Path(tarayici).stem
        elif uzanti in OFIS:
            if office_var(OFIS[uzanti]):
                office_calistir(OFIS[uzanti], kaynak, ara)
                motor = "Microsoft " + OFIS[uzanti]
            else:
                libreoffice_calistir(kaynak, gecici, "pdf").replace(ara)
                motor = "LibreOffice"
        else:
            raise Hata(f"{uzanti} PDF'e çevrilemiyor.")
        if not ara.is_file() or ara.read_bytes()[:5] != b"%PDF-":
            raise Hata(f"{motor} geçerli bir PDF üretmedi.")
        shutil.move(ara, hedef)
    return motor


def cmd_pdf(a):
    kaynak = girdi(a.dosya)
    hedef = cikti_yolu(a.o, kaynak.with_suffix(".pdf"), a.uzerine, kaynak)
    motor = pdf_yap(kaynak, hedef)
    from pypdf import PdfReader
    print(f"{hedef} ({len(PdfReader(hedef).pages)} sayfa, {motor})")
    return 0


def sayfa_araligi(metin, toplam):
    if not metin:
        return list(range(min(toplam, 10)))
    secim = []
    for parca in metin.split(","):
        bas, _, son = parca.partition("-")
        if not bas.strip().isdigit() or (son and not son.strip().isdigit()):
            raise Hata(f"Sayfa aralığı anlaşılmadı: {metin} (örnek: 1-3,7)")
        secim += [n - 1 for n in range(int(bas), int(son or bas) + 1) if 1 <= n <= toplam]
    return secim


def cmd_resim(a):
    import pypdfium2
    kaynak = girdi(a.dosya)
    klasor = Path(a.o or kaynak.with_name(kaynak.stem + "-resim")).resolve()
    klasor.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="belge_", ignore_cleanup_errors=True) as gecici:
        pdf = kaynak
        if kaynak.suffix.lower() != ".pdf":
            pdf = Path(gecici) / "belge.pdf"
            pdf_yap(kaynak, pdf)
        belge = pypdfium2.PdfDocument(pdf)
        try:
            belge.init_forms()  # yoksa form alanlarına yazılanlar görüntüde çıkmaz
            secim = sayfa_araligi(a.sayfa, len(belge))
            for i in secim:
                yol = klasor / f"sayfa-{i + 1:02}.png"
                belge[i].render(scale=a.dpi / 72).to_pil().save(yol)
                print(yol)
            if len(secim) < len(belge):
                print(f"({len(belge)} sayfanın {len(secim)} tanesi; ötekiler için --sayfa 11-20)")
        finally:
            belge.close()
    return 0


# ---- Okuma ----

def tablo_md(satirlar):
    satirlar = [[" ".join(str("" if h is None else h).split()).replace("|", "\\|") for h in s] for s in satirlar]
    if not satirlar:
        return []
    en = max(map(len, satirlar))
    satirlar = [s + [""] * (en - len(s)) for s in satirlar]
    return ["| " + " | ".join(satirlar[0]) + " |", "|" + "---|" * en] + ["| " + " | ".join(s) + " |" for s in satirlar[1:]]


def oku_docx(p, _):
    import docx
    belge = docx.Document(str(p))
    yield from _docx_govde(belge)
    for i, b in enumerate(belge.sections, 1):
        for ad, kisim in (("üst bilgi", b.header), ("alt bilgi", b.footer)):
            metin = " / ".join(x.text for x in kisim.paragraphs if x.text.strip()) if not kisim.is_linked_to_previous else ""
            if metin:
                yield f"[bölüm {i} {ad}] {metin}"
    yorumlar = list(getattr(belge, "comments", []))
    for y in yorumlar:
        yield f"[yorum, {y.author}] {y.text}"


def _docx_govde(belge):
    for oge in belge.iter_inner_content():
        if hasattr(oge, "rows"):
            yield ""
            yield from tablo_md([[h.text for h in satir.cells] for satir in oge.rows])
            yield ""
        elif oge.text.strip():
            stil = oge.style.name if oge.style is not None else ""
            seviye = re.fullmatch(r"(?:Heading|Başlık) (\d)", stil)
            on = "#" * int(seviye[1]) + " " if seviye else "# " if stil == "Title" else "- " if "List" in stil else ""
            yield on + oge.text


def oku_xlsx(p, sinir):
    import openpyxl
    formul = openpyxl.load_workbook(p)
    deger = openpyxl.load_workbook(p, data_only=True)
    for ad in formul.sheetnames:
        f, d = formul[ad], deger[ad]
        yield f"## {ad} ({f.dimensions})"
        if not hasattr(f, "iter_rows"):
            yield "(grafik sayfası)"
            continue
        satirlar, formuller = [], []
        for n, (sf, sd) in enumerate(zip(f.iter_rows(), d.iter_rows()), f.min_row):
            if n - f.min_row >= sinir:
                satirlar.append([f"... {f.max_row - n + 1} satır daha (--satir ile artır)"])
                break
            satirlar.append([n] + [x.value for x in sd])
            formuller += [f"{x.coordinate}: {formul_metni(x.value)}" + ("" if y.value is not None else "  (henüz hesaplanmamış)")
                          for x, y in zip(sf, sd) if formul_metni(x.value)]
        if satirlar:
            basliklar = ["satır"] + [openpyxl.utils.get_column_letter(c) for c in range(f.min_column, f.max_column + 1)]
            yield from tablo_md([basliklar] + satirlar)
        if formuller:
            yield "Formüller: " + "; ".join(formuller[:60]) + (f"; ... toplam {len(formuller)}" if len(formuller) > 60 else "")
        yield ""


def sekiller(kapsayici):
    for s in kapsayici.shapes if hasattr(kapsayici, "shapes") else kapsayici:
        yield s
        if s.shape_type == 6:
            yield from sekiller(s.shapes)


def oku_pptx(p, _):
    from pptx import Presentation
    for i, slayt in enumerate(Presentation(str(p)).slides, 1):
        yield f"## Slayt {i} ({slayt.slide_layout.name})"
        for s in sekiller(slayt):
            if s.has_text_frame and s.text_frame.text.strip():
                yield f"[{s.name}] " + " / ".join(x.text for x in s.text_frame.paragraphs if x.text.strip())
            elif getattr(s, "has_table", False) and s.has_table:
                yield from tablo_md([[h.text for h in r.cells] for r in s.table.rows])
            elif getattr(s, "has_chart", False) and s.has_chart:
                for c in s.chart.plots:
                    yield f"[grafik {s.name}] kategoriler: {list(c.categories)}; " + "; ".join(f"{d.name}: {list(d.values)}" for d in c.series)
            elif s.shape_type == 13:
                yield f"[resim {s.name}]"
        if slayt.has_notes_slide and slayt.notes_slide.notes_text_frame and slayt.notes_slide.notes_text_frame.text.strip():
            yield "Not: " + slayt.notes_slide.notes_text_frame.text
        yield ""


def oku_pdf(p, _):
    import pdfplumber
    with pdfplumber.open(p) as pdf:
        for i, sayfa in enumerate(pdf.pages, 1):
            yield f"## Sayfa {i} / {len(pdf.pages)}"
            metin = sayfa.extract_text() or ""
            yield metin or "(metin yok: taranmış olabilir; `resim` ile görüntüsünü al ve bak)"
            for n, t in enumerate(sayfa.extract_tables(), 1):
                yield f"\n[tablo {n}]"
                yield from tablo_md(t)


OKUYUCU = {".docx": oku_docx, ".xlsx": oku_xlsx, ".xlsm": oku_xlsx, ".pptx": oku_pptx, ".pdf": oku_pdf}


def cmd_oku(a):
    p = girdi(a.dosya, *OKUYUCU)
    metin = "\n".join(OKUYUCU[p.suffix.lower()](p, a.satir)).strip()
    if a.o:
        hedef = cikti_yolu(a.o, None, a.uzerine, p)
        hedef.write_text(metin + "\n", encoding="utf-8")
        print(f"{hedef} ({len(metin.splitlines())} satır)")
    else:
        print(metin)
    return 0


# ---- Denetim ----

class Bulgular:
    def __init__(self):
        self.hata, self.uyari, self.bilgi = [], [], []


def ornekler(liste, en=5):
    return ", ".join(map(str, liste[:en])) + (f" ve {len(liste) - en} yer daha" if len(liste) > en else "")


def denetle_artik(b, metinler):
    bulunan = [f"{yer}: {m[0][:40]}" for yer, t in metinler if (m := ARTIK.search(t or ""))]
    if bulunan:
        b.hata.append("Doldurulmamış yer tutucu: " + ornekler(bulunan))


# Excel dosyası işlev adlarını İngilizce ve virgülle saklar; Türkçe Excel yalnızca ekranda çevirir.
TURKCE_ISLEV = {"TOPLA": "SUM", "ORTALAMA": "AVERAGE", "EĞER": "IF", "EĞERHATA": "IFERROR", "ETOPLA": "SUMIF",
                "ÇOKETOPLA": "SUMIFS", "EĞERSAY": "COUNTIF", "ÇOKEĞERSAY": "COUNTIFS", "DÜŞEYARA": "VLOOKUP",
                "YATAYARA": "HLOOKUP", "ÇAPRAZARA": "XLOOKUP", "İNDİS": "INDEX", "KAÇINCI": "MATCH", "MAK": "MAX",
                "BAĞ_DEĞ_SAY": "COUNT", "BAĞ_DEĞ_DOLU_SAY": "COUNTA", "YUVARLA": "ROUND", "BUGÜN": "TODAY",
                "ŞİMDİ": "NOW", "VE": "AND", "YADA": "OR", "METNEÇEVİR": "TEXT", "TOPLA.ÇARPIM": "SUMPRODUCT",
                "YIL": "YEAR", "AY": "MONTH", "GÜN": "DAY", "SOLDAN": "LEFT", "SAĞDAN": "RIGHT", "PARÇAAL": "MID"}
ONEKLI = set("TEXTJOIN CONCAT IFS SWITCH MAXIFS MINIFS XLOOKUP XMATCH SORT SORTBY FILTER UNIQUE SEQUENCE LET LAMBDA "
             "RANDARRAY TEXTBEFORE TEXTAFTER TEXTSPLIT VSTACK HSTACK".split())
TASAN = {"SORT", "SORTBY", "FILTER", "UNIQUE", "SEQUENCE", "RANDARRAY", "TEXTSPLIT", "VSTACK", "HSTACK"}
HATA_DEGERI = ("#REF!", "#NAME?", "#VALUE!", "#DIV/0!", "#N/A", "#NUM!", "#NULL!")


def formul_metni(deger):
    metin = getattr(deger, "text", deger)
    return metin if isinstance(metin, str) and metin.startswith("=") and len(metin) > 1 else None


def formul_hatalari(formul, sayfalar):
    """Dosyayı açmadan anlaşılan formül yanlışları."""
    sade = re.sub(r'"(?:[^"]|"")*"', '""', formul)
    tirnaksiz = re.sub(r"'(?:[^']|'')*'!", "X!", sade)
    if tirnaksiz.count("(") != tirnaksiz.count(")"):
        yield "parantezler eşit değil"
    if ";" in re.sub(r"\{[^}]*\}", "", tirnaksiz):
        yield "ayraç noktalı virgül; dosyada virgül olmalı"
    for ad in re.findall(r"([^\W\d][\w.]*)\(", tirnaksiz):
        cip = ad.upper().replace("_XLFN.", "").replace("_XLWS.", "")
        if ad.replace("i", "İ").upper() in TURKCE_ISLEV:
            yield f"Türkçe işlev {ad}; dosyada {TURKCE_ISLEV[ad.replace('i', 'İ').upper()]} olmalı"
        elif cip in ONEKLI and not ad.upper().startswith("_XL"):
            yield f"{ad} başına _xlfn. ister"
        if cip in TASAN:
            yield f"{cip} sonucu yalnızca ilk hücreye yazılır; işi Python'da yapıp değeri yaz"
    if "#REF!" in sade:
        yield "silinmiş hücreye bağlı (#REF!)"
    for tirnakli, duz in re.findall(r"(?:'((?:[^']|'')+)'|([^\W\d][\w.]*))!", sade):
        ad = tirnakli.replace("''", "'") or duz
        if "[" not in ad and ad.casefold() not in sayfalar:
            yield f"'{ad}' adlı sayfa yok"


def denetle_xlsx(p, b):
    import openpyxl
    from openpyxl.utils import get_column_letter
    kitap = openpyxl.load_workbook(p)
    deger = openpyxl.load_workbook(p, data_only=True)
    sayfalar = {s.casefold() for s in kitap.sheetnames}
    formul_sayisi, hesapsiz, kotu, hatali, sabit, dar, metinler = 0, [], [], [], [], [], []
    for sayfa in kitap.worksheets:
        hesap = deger[sayfa.title]
        for satir in sayfa.iter_rows():
            etiket = next((str(h.value) for h in satir if isinstance(h.value, str) and not h.value.startswith("=")), "")
            for h in satir:
                if h.value is None:
                    continue
                yer, hv = f"{sayfa.title}!{h.coordinate}", hesap[h.coordinate].value
                f = formul_metni(h.value)
                if f:
                    formul_sayisi += 1
                    kotu += [f"{yer} {n}" for n in formul_hatalari(f, sayfalar)]
                    if hv is None:
                        hesapsiz.append(yer)
                elif isinstance(h.value, str):
                    metinler.append((yer, h.value))
                elif isinstance(h.value, (int, float)) and not isinstance(h.value, bool):
                    if re.search(r"\b(?:genel |ara )?(?:toplam|total|ortalama)\b", etiket, re.I) and h.row > 2:
                        sabit.append(yer)
                if isinstance(hv, str) and hv in HATA_DEGERI:
                    hatali.append(f"{yer} {hv}")
                gorunen = hv if f else h.value
                if isinstance(gorunen, (int, float)) and not isinstance(gorunen, bool):
                    en = sayfa.column_dimensions[get_column_letter(h.column)].width or 8.43
                    if sayi_eni(gorunen, h.number_format) > en + 0.5:
                        dar.append(yer)
    if kotu:
        b.hata.append("Formül yanlış: " + ornekler(kotu))
    if hatali:
        b.hata.append("Hücrede hata değeri: " + ornekler(hatali))
    if hesapsiz:
        b.uyari.append(f"{len(hesapsiz)} formül henüz hesaplanmamış ({ornekler(hesapsiz, 3)}); `hesapla` çalıştır, yoksa önizlemede boş görünür")
    if sabit:
        b.uyari.append("Toplam/ortalama satırında formül yerine sabit sayı: " + ornekler(sabit))
    if dar:
        b.uyari.append("Sütun dar, sayı yerine ##### görünür: " + ornekler(dar))
    denetle_artik(b, metinler)
    b.bilgi.append(f"{len(kitap.sheetnames)} sayfa, {formul_sayisi} formül")


def sayi_eni(sayi, bicim):
    """Sayının ekrandaki yaklaşık karakter eni. Genel biçim sığmayınca yuvarlanır, ##### olmaz."""
    if bicim == "General":
        return len(str(int(abs(sayi)))) if abs(sayi) < 1e11 else 0
    if re.search(r"[ymdhs]", re.sub(r'"[^"]*"|\[[^\]]*\]', "", bicim), re.I):
        return 0
    kesir = re.search(r"\.([0#]+)", bicim)
    yuzde = "%" in bicim
    metin = f"{abs(sayi) * (100 if yuzde else 1):{',' if ',' in bicim else ''}.{len(kesir[1]) if kesir else 0}f}"
    simge = re.sub(r"[#0,.\s;()\-_*\\]|\[[^\]]*\]", "", bicim.split(";")[0]).replace('"', "")
    return len(metin) + len(simge) + (sayi < 0)


def denetle_docx(p, b):
    import docx
    belge = docx.Document(str(p))
    paragraflar = list(belge.element.body.iter(f"{W}p"))
    from docx.text.paragraph import Paragraph
    sahte, elle, bos, ust_uste, metinler, baslik = [], [], 0, 0, [], 0
    for ham in paragraflar:
        x = Paragraph(ham, belge._body)
        t, stil = x.text.strip(), x.style.name if x.style is not None else ""
        bos = bos + 1 if not t and not ham.findall(f".//{W}drawing") and not ham.findall(f".//{W}br") else 0
        ust_uste += bos == 3
        baslik += bool(re.match(r"(?:Heading|Başlık) \d|Title", stil))
        metinler.append((t[:30], t))
        dolu = [r for r in x.runs if r.text.strip()]
        hucrede = any(u.tag == f"{W}tc" for u in ham.iterancestors())
        if stil in ("Normal", "Body Text") and t and not hucrede:
            if len(t) < 80 and not t.endswith((".", ":", ",")) and dolu and all(r.bold for r in dolu):
                sahte.append(f"“{t[:40]}”")
            if re.match(r"[•●▪–·]\s*\S|-\s+\S", t) and ham.find(f"{W}pPr/{W}numPr") is None:
                elle.append(f"“{t[:30]}”")
    if sahte:
        b.uyari.append("Kalın yazıyla taklit edilmiş başlık; Heading stili kullan: " + ornekler(sahte))
    if elle:
        b.uyari.append("Elle yazılmış madde işareti; 'List Bullet' stili kullan: " + ornekler(elle))
    if ust_uste:
        b.uyari.append(f"{ust_uste} yerde boşluk için üst üste boş paragraf; paragraf aralığı (space_after) ya da sayfa sonu kullan")
    b0 = belge.sections[0]
    if abs(b0.page_width.mm - 210) > 3 and abs(b0.page_height.mm - 210) > 3:
        b.uyari.append(f"Sayfa A4 değil ({b0.page_width.mm:.0f}x{b0.page_height.mm:.0f} mm); python-docx varsayılanı Letter'dır")
    alan = b0.page_width - b0.left_margin - b0.right_margin
    genis = [i for i, t in enumerate(belge.tables, 1) if sum((c.width or 0) for c in t.columns) > alan * 1.03]
    if genis:
        b.hata.append(f"Tablo sayfa alanından geniş: {ornekler(genis)}. tablo")
    buyuk = [i for i, s in enumerate(belge.inline_shapes, 1) if s.width > alan * 1.01]
    if buyuk:
        b.hata.append(f"Resim sayfa alanından geniş: {ornekler(buyuk)}. resim")
    altsiz = sum(not (s._inline.docPr.get("descr") or "").strip() for s in belge.inline_shapes)
    if altsiz:
        b.uyari.append(f"{altsiz} resmin alternatif metni yok")
    if not any(t for _, t in metinler) and belge.element.body.find(f".//{W}drawing") is None:
        b.hata.append("Belge boş: hiç içerik yok")
    dil = belge.styles.element.find(f".//{W}docDefaults//{W}lang")
    metin = " ".join(t for _, t in metinler)
    if re.search(r"[ğşıİĞŞ]", metin) and (dil is None or not dil.get(f"{W}val", "").startswith("tr")):
        b.uyari.append("Belge dili Türkçe değil; Word her sözcüğün altını kırmızı çizer")
    izli = len(belge.element.body.findall(f".//{W}ins")) + len(belge.element.body.findall(f".//{W}del"))
    if izli:
        b.bilgi.append(f"{izli} izlenen değişiklik kabul bekliyor")
    denetle_artik(b, metinler)
    b.bilgi.append(f"{len(metin.split())} sözcük, {baslik} başlık, {len(belge.tables)} tablo, {len(belge.inline_shapes)} resim")


def punto(run, paragraf, sekil, slayt):
    """Yazının geçerli boyutu: metin, şekil, yerleşim, ana slayt sırasıyla."""
    for f in (run.font if run is not None else None, paragraf.font):
        if f is not None and f.size:
            return f.size.pt
    seviye = f"{A}lvl{paragraf.level + 1}pPr"
    tip, sira = None, None
    if sekil.is_placeholder:
        tip, sira = sekil.placeholder_format.type, sekil.placeholder_format.idx
    zincir = [sekil._element]
    yerlesim = slayt.slide_layout
    if tip is not None:
        zincir += [s._element for s in yerlesim.placeholders if s.placeholder_format.idx == sira]
        zincir += [s._element for s in yerlesim.slide_master.placeholders if s.placeholder_format.type == tip]
    for oge in zincir:
        d = oge.find(f".//{A}lstStyle/{seviye}/{A}defRPr")
        if d is not None and d.get("sz"):
            return int(d.get("sz")) / 100
    ad = "titleStyle" if tip in (1, 3) else "bodyStyle" if tip is not None else "otherStyle"
    d = yerlesim.slide_master._element.find(f".//{{*}}{ad}/{seviye}/{A}defRPr")
    return int(d.get("sz")) / 100 if d is not None and d.get("sz") else 18.0


def metin_yuksekligi(sekil, slayt):
    """Yazının kaplayacağı yaklaşık yükseklik (punto). Harf eni ortalama 0,5 punto sayılır.

    Kenar boşluğu katılmaz ve son satır yalnızca harf boyu sayılır: bunlar taşsa da ekranda yazı taşmaz."""
    cerceve = sekil.text_frame
    en = (sekil.width - cerceve.margin_left - cerceve.margin_right) / 12700
    toplam = boyut = 0
    for x in cerceve.paragraphs:
        boyut = max([punto(r, x, sekil, slayt) for r in x.runs] or [punto(None, x, sekil, slayt)])
        satir = 0
        for parca in re.split(r"[\n\v]", x.text):
            dolu, satir = 0.0, satir + 1
            for sozcuk in parca.split():
                u = len(sozcuk) * boyut * 0.5
                if dolu and dolu + u > en and cerceve.word_wrap is not False:
                    satir, dolu = satir + 1, 0.0
                dolu += u + boyut * 0.25
        toplam += satir * boyut * 1.2
    return toplam - boyut * 0.2


def denetle_pptx(p, b):
    from pptx import Presentation
    sunum = Presentation(str(p))
    en, boy, pay = sunum.slide_width, sunum.slide_height, 12700
    tasan, sigmayan, bos, kucuk, basliksiz, cakisan, metinler, basliklar, duz = [], [], [], [], [], [], [], [], []
    for i, slayt in enumerate(sunum.slides, 1):
        kutular, gorsel = [], False
        baslik = slayt.shapes.title
        if baslik is None or not baslik.text_frame.text.strip():
            basliksiz.append(i)
        else:
            basliklar.append(baslik.text_frame.text.strip())
        for s in slayt.shapes:
            if None in (s.left, s.top, s.width, s.height):
                continue
            t = s.text_frame.text.strip() if s.has_text_frame else ""
            ad = " ".join(t.split())[:30] or s.name or "adsız şekil"
            yer = f"{i}. slayt “{ad}”"
            # Yazısız şekil ya da resim kenardan bilerek taşırılabilir; yazı, tablo ve grafik taşamaz.
            # Kutunun iç boşluğu kadar (10 punto) taşma da yazıyı kesmez; dik çevrilmiş kutunun eni boyuyla yer değiştirir.
            dik = 45 < getattr(s, "rotation", 0) % 180 < 135
            gen, yuk = (s.height, s.width) if dik else (s.width, s.height)
            sol, ust = s.left + (s.width - gen) / 2, s.top + (s.height - yuk) / 2
            if (t or s.has_table or s.has_chart) and (min(sol, ust) < -10 * pay or sol + gen > en + 10 * pay or ust + yuk > boy + 10 * pay):
                tasan.append(yer)
            if not s.has_text_frame:
                gorsel = True
                if s.has_table or s.has_chart or s.shape_type == 13:  # 13: resim; grup ve çizgi süs olabilir
                    kutular.append((yer, ad, s))
                continue
            metinler.append((yer, t))
            if not t:
                if s.is_placeholder and s.placeholder_format.type not in (13, 15, 16):
                    bos.append(yer)
                continue
            kutular.append((yer, ad, s))
            gerek = metin_yuksekligi(s, slayt)
            if gerek > s.height / 12700 * 1.1:
                sigmayan.append(f"{yer} (yaklaşık {gerek:.0f} pt ister, kutu {s.height / 12700:.0f} pt)")
            en_kucuk = min((punto(r, x, s, slayt) for x in s.text_frame.paragraphs for r in x.runs if r.text.strip()), default=18)
            if en_kucuk < 12 and len(t) > 25:
                kucuk.append(f"{yer} {en_kucuk:g} pt")
        if not gorsel and len(kutular) > 1 and len(slayt.shapes) <= 3:
            duz.append(i)
        for n, (ya, _, x) in enumerate(kutular):
            for _, yb, y in kutular[n + 1:]:
                ort_en = min(x.left + x.width, y.left + y.width) - max(x.left, y.left)
                ort_boy = min(x.top + x.height, y.top + y.height) - max(x.top, y.top)
                if ort_en <= 0 or ort_boy <= 0:
                    continue
                kesisim, kucugu = ort_en * ort_boy, min(x.width * x.height, y.width * y.height)
                # Bir şeklin tümüyle üstünde duran yazı (kart içindeki metin) bilerek yapılmıştır.
                if 0.15 * kucugu < kesisim < 0.95 * kucugu:
                    cakisan.append(f"{ya} ile “{yb}”")
    for liste, metin in ((tasan, "Slayt dışına taşan şekil: "), (sigmayan, "Yazı kutusuna sığmıyor: "), (bos, "Boş bırakılmış yer tutucu (sil ya da doldur): ")):
        if liste:
            b.hata.append(metin + ornekler(liste))
    for liste, metin in ((cakisan, "Üst üste binen öğeler: "), (kucuk, "Yazı 12 puntodan küçük: "), (basliksiz, "Başlığı olmayan slayt: "),
                         (duz, "Yalnızca yazıdan oluşan slayt (grafik, tablo ya da resim düşün): ")):
        if liste:
            b.uyari.append(metin + ornekler(liste))
    yinelenen = [t for t, n in Counter(basliklar).items() if n > 1]
    if yinelenen:
        b.uyari.append("Aynı başlık birden çok slaytta: " + ornekler([f"“{t[:40]}”" for t in yinelenen]))
    denetle_artik(b, metinler)
    if not any(len(x.shapes) for x in sunum.slides):
        b.hata.append("Belge boş: hiç içerik yok")
    b.bilgi.append(f"{len(sunum.slides)} slayt, {en / 914400:.2f} x {boy / 914400:.2f} inç")


def denetle_pdf(p, b):
    import pdfplumber
    with pdfplumber.open(p) as pdf:
        bos, resimli, bozuk, disari, gomulmemis, turkce, metinler = [], [], [], [], set(), set(), []
        for i, s in enumerate(pdf.pages, 1):
            metin = s.extract_text() or ""
            metinler.append((f"{i}. sayfa", metin))
            if not metin.strip():
                (resimli if s.images else bos).append(i)
            # reportlab, yazı tipinde olmayan harfin yerine ZapfDingbats karesi basar.
            turkce |= {k["fontname"] for k in s.chars if k["text"] in "ğşıİĞŞ"}
            kare = any("ZapfDingbats" in k["fontname"] and k["text"] in "n■" for k in s.chars)
            if kare or re.search(r"[■□\ufffd]|\(cid:\d+\)", metin):
                bozuk.append(i)
            if any(k["x0"] < s.bbox[0] - 1 or k["x1"] > s.bbox[2] + 1 or k["top"] < s.bbox[1] - 1 or k["bottom"] > s.bbox[3] + 1
                   for k in s.chars if k["text"].strip()):
                disari.append(i)
        sayfa = len(pdf.pages)
    from pypdf import PdfReader
    okur = PdfReader(p)
    for s in okur.pages:
        kaynak = s.get("/Resources")
        yazilar = (kaynak.get_object().get("/Font") if kaynak is not None else None) or {}
        for f in yazilar.get_object().values() if hasattr(yazilar, "get_object") else yazilar.values():
            f = f.get_object()
            alt = f["/DescendantFonts"][0].get_object() if "/DescendantFonts" in f else f
            tanim = alt.get("/FontDescriptor")
            if f.get("/Subtype") != "/Type3" and (tanim is None or not any(k in tanim.get_object() for k in ("/FontFile", "/FontFile2", "/FontFile3"))):
                gomulmemis.add(str(alt.get("/BaseFont", "?")).lstrip("/"))
    if bozuk:
        b.hata.append(f"Basılamayan harf (kare ya da boş) var, sayfa {ornekler(bozuk)}; Türkçe harfleri olan yazı tipi göm")
    if disari:
        b.hata.append(f"Yazı sayfa dışına taşıyor, sayfa {ornekler(disari)}")
    if bos:
        b.uyari.append(f"Boş sayfa: {ornekler(bos)}")
    gomulmemis &= turkce
    if gomulmemis:
        b.uyari.append(f"Gömülü olmayan yazı tipi ({ornekler(sorted(gomulmemis))}); ğ, ş, ı, İ başka bilgisayarda bozulabilir")
    if resimli:
        b.bilgi.append(f"Yalnızca görüntü olan sayfa (metin aranamaz): {ornekler(resimli)}")
    denetle_artik(b, metinler)
    b.bilgi.append(f"{sayfa} sayfa" + (", doldurulabilir form" if okur.get_fields() else ""))


DENETCI = {".xlsx": denetle_xlsx, ".xlsm": denetle_xlsx, ".docx": denetle_docx, ".pptx": denetle_pptx, ".pdf": denetle_pdf}


def cmd_kontrol(a):
    p = girdi(a.dosya, *DENETCI)
    b = Bulgular()
    DENETCI[p.suffix.lower()](p, b)
    print(f"{p.name}: {'; '.join(b.bilgi)}")
    for baslik, liste in (("HATA", b.hata), ("UYARI", b.uyari)):
        for satir in liste:
            print(f"{baslik}: {satir}")
    if not b.hata and not b.uyari:
        print("Sorun bulunmadı. Görünüm için `resim` ile bak.")
    return 1 if b.hata else 0


# ---- Formül hesaplama ----

def sayfa_parcalari(paket):
    """Sayfa adı → zip içindeki dosya."""
    from lxml import etree
    ayristir = etree.XMLParser(resolve_entities=False, no_network=True)
    iliski = {r.get("Id"): r.get("Target") for r in etree.fromstring(paket.read("xl/_rels/workbook.xml.rels"), ayristir)}
    rid = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
    kitap = etree.fromstring(paket.read("xl/workbook.xml"), ayristir)
    return {s.get("name"): posixpath.normpath(posixpath.join("xl", iliski[s.get(rid)])) if not iliski[s.get(rid)].startswith("/")
            else iliski[s.get(rid)].lstrip("/") for s in kitap.iter(f"{S}sheet")}


def hesaplanan(yol):
    """(sayfa, hücre) → (tür, değer), yalnızca formüllü hücreler."""
    from lxml import etree
    ayristir = etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True)
    sonuc = {}
    with zipfile.ZipFile(yol) as z:
        ortak = []
        if "xl/sharedStrings.xml" in z.namelist():
            ortak = ["".join(t.text or "" for t in si.iter(f"{S}t")) for si in etree.fromstring(z.read("xl/sharedStrings.xml"), ayristir).iter(f"{S}si")]
        for ad, parca in sayfa_parcalari(z).items():
            for c in etree.fromstring(z.read(parca), ayristir).iter(f"{S}c"):
                if c.find(f"{S}f") is None:
                    continue
                v, tur = c.findtext(f"{S}v"), c.get("t", "n")
                sonuc[ad, c.get("r")] = ("str", ortak[int(v)]) if tur == "s" and v else (tur, v)
    return sonuc


def cmd_hesapla(a):
    from lxml import etree
    p = girdi(a.dosya, ".xlsx", ".xlsm")
    with tempfile.TemporaryDirectory(prefix="belge_", ignore_cleanup_errors=True) as gecici:
        kopya = Path(gecici) / ("kopya" + p.suffix.lower())
        shutil.copyfile(p, kopya)
        if office_var("Excel"):
            office_calistir("hesap", kopya)
            motor = "Excel"
        else:
            (Path(gecici) / "sonuc").mkdir()
            kopya = libreoffice_calistir(kopya, Path(gecici) / "sonuc", "xlsx:Calc MS Excel 2007 XML")
            motor = "LibreOffice"
        degerler = hesaplanan(kopya)
    yeni, hatali, yapilamayan, yazilan = {}, [], [], 0
    with zipfile.ZipFile(p) as z:
        for ad, parca in sayfa_parcalari(z).items():
            agac = etree.fromstring(z.read(parca), etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True))
            for c in agac.iter(f"{S}c"):
                f = c.find(f"{S}f")
                if f is None:
                    continue
                tur, v = degerler.get((ad, c.get("r")), ("n", None))
                yer = f"{ad}!{c.get('r')}"
                yeni_islev = re.search(r"_xlfn\.|_xlws\.|\[\d+\]", f.text or "")
                if v is None or (motor == "LibreOffice" and v == "#NAME?" and yeni_islev):
                    yapilamayan.append(yer)
                    continue
                if tur == "e":
                    hatali.append(f"{yer} {v}")
                hedef = c.find(f"{S}v")
                if hedef is None:
                    hedef = etree.Element(f"{S}v")
                    f.addnext(hedef)
                hedef.text = v
                c.attrib.pop("t", None)
                if tur != "n":
                    c.set("t", tur)
                yazilan += 1
            yeni[parca] = etree.tostring(agac, xml_declaration=True, encoding="UTF-8", standalone=True)
        if yazilan:
            gecici_yol = p.with_name(p.name + ".yeni")
            with zipfile.ZipFile(gecici_yol, "w", zipfile.ZIP_DEFLATED) as cikti:
                for bilgi in z.infolist():
                    cikti.writestr(bilgi, yeni.get(bilgi.filename) or z.read(bilgi))
    if yazilan:
        try:
            os.replace(gecici_yol, p)
        except PermissionError:
            gecici_yol.unlink()
            raise Hata(f"{p.name} yazılamadı; Excel'de açıksa kullanıcıdan kapatmasını iste. Dosya değişmedi.") from None
    print(f"{p.name}: {yazilan} formül {motor} ile hesaplandı, değerler dosyaya yazıldı.")
    if yapilamayan:
        print(f"Hesaplanamadı, Excel açınca hesaplar: {ornekler(yapilamayan)}")
    if hatali:
        print("HATA: " + ornekler(hatali, 20))
    return 1 if hatali else 0


# ---- Bul ve değiştir ----

def docx_kokleri(belge):
    yield belge.element.body
    for b in belge.sections:
        for k in (b.header, b.footer, b.first_page_header, b.first_page_footer, b.even_page_header, b.even_page_footer):
            if not k.is_linked_to_previous:
                yield k._element


def paragraf_degistir(p, ad, eski, yeni):
    """Yazı Word'ün böldüğü parçalara dağılmış olsa da değiştirir; biçim ilk parçanınkidir."""
    parcalar = [t for t in p.iter(f"{ad}t") if next(t.iterancestors(f"{ad}p")) is p]
    metin = "".join(t.text or "" for t in parcalar)
    yerler = [m.start() for m in re.finditer(re.escape(eski), metin)]
    for bas in reversed(yerler):
        son, konum, ilk = bas + len(eski), 0, True
        for t in parcalar:
            uzun = t.text or ""
            x, y = max(bas - konum, 0), min(son - konum, len(uzun))
            konum += len(uzun)
            if x < y:
                t.text = uzun[:x] + (yeni if ilk else "") + uzun[y:]
                t.set("{http://www.w3.org/XML/1998/namespace}space", "preserve") if ad == W else None
                ilk = False
    return len(yerler)


def paragraf_izle(p, eski, yeni, yazar, sayac):
    """Aynı iş, izlenen değişiklik olarak: eskisi <w:del>, yenisi <w:ins>."""
    from lxml import etree
    for r in [r for r in p.iter(f"{W}r") if r.findall(f"{W}t")]:
        icerik = [c for c in r if c.tag != f"{W}rPr"]
        for c in icerik[1:]:
            tek = etree.Element(f"{W}r")
            if r.find(f"{W}rPr") is not None:
                tek.append(copy.deepcopy(r.find(f"{W}rPr")))
            tek.append(c)
            r.addnext(tek)
            r = tek
    parcalar = [r for r in p.iter(f"{W}r") if r.find(f"{W}t") is not None and next(r.iterancestors(f"{W}p")) is p]
    metin = "".join(r.find(f"{W}t").text or "" for r in parcalar)
    yerler = [m.start() for m in re.finditer(re.escape(eski), metin)]
    an = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    def sar(etiket):
        sayac[0] += 1
        return etree.Element(f"{W}{etiket}", {f"{W}id": str(sayac[0]), f"{W}author": yazar, f"{W}date": an})

    def yaz(r, metin_, etiket="t"):
        t = r.find(f"{W}t") if r.find(f"{W}t") is not None else r.find(f"{W}delText")
        t.tag, t.text = f"{W}{etiket}", metin_
        t.set("{http://www.w3.org/XML/1998/namespace}space", "preserve")
        return r

    for bas in reversed(yerler):
        son, konum, ekle = bas + len(eski), 0, None
        for r in list(parcalar):
            uzun = r.find(f"{W}t").text or ""
            x, y = max(bas - konum, 0), min(son - konum, len(uzun))
            konum += len(uzun)
            if x >= y:
                continue
            silinen, kalan = copy.deepcopy(r), copy.deepcopy(r)
            kutu = sar("del")
            kutu.append(yaz(silinen, uzun[x:y], "delText"))
            r.addnext(kutu)
            if uzun[y:]:
                kutu.addnext(yaz(kalan, uzun[y:]))
            if uzun[:x]:
                yaz(r, uzun[:x])
            else:
                yaz(r, "")
            if ekle is None:
                ekle = copy.deepcopy(r)
            son_kutu = kutu
        if yeni:
            kutu = sar("ins")
            kutu.append(yaz(ekle, yeni))
            son_kutu.addnext(kutu)
    for r in [r for r in p.iter(f"{W}r") if yerler and r.find(f"{W}t") is not None and not r.find(f"{W}t").text]:
        r.getparent().remove(r)
    return len(yerler)


def cmd_degistir(a):
    p = girdi(a.dosya, ".docx", ".pptx")
    if not a.eski:
        raise Hata("Aranacak metin boş olamaz.")
    hedef = cikti_yolu(a.o, p.with_name(f"{p.stem}-yeni{p.suffix}"), a.uzerine, p)
    if p.suffix.lower() == ".docx":
        import docx
        belge = docx.Document(str(p))
        sayac = [max([int(i) for i in belge.element.xpath("//w:ins/@w:id | //w:del/@w:id") if i.lstrip("-").isdigit()] or [0]) + 1000]
        adet = sum(paragraf_izle(x, a.eski, a.yeni, a.yazar, sayac) if a.izle else paragraf_degistir(x, W, a.eski, a.yeni)
                   for kok in docx_kokleri(belge) for x in list(kok.iter(f"{W}p")))
    else:
        if a.izle:
            raise Hata("PowerPoint'te değişiklik izleme yoktur; --izle olmadan çalıştır.")
        from pptx import Presentation
        belge = Presentation(str(p))
        kokler = [s._element for s in belge.slides] + [s.notes_slide._element for s in belge.slides if s.has_notes_slide]
        adet = sum(paragraf_degistir(x, A, a.eski, a.yeni) for kok in kokler for x in kok.iter(f"{A}p"))
    if not adet:
        raise Hata(f"“{a.eski}” bulunamadı, dosya yazılmadı. Metni `oku` çıktısından aynen kopyala.")
    belge.save(str(hedef))
    print(f"{adet} yerde değişti{' (izlenen değişiklik)' if a.izle else ''}: {hedef}")
    return 0


# ---- PDF formu ----

def alan_kutulari(sayfalar):
    """Sayfalardaki form kutuları: (tam alan adı, kutu)."""
    for s in sayfalar:
        for n in s.get("/Annots") or []:
            n, ad = n.get_object(), []
            dugum = n
            while dugum is not None:
                if "/T" in dugum:
                    ad.append(str(dugum["/T"]))
                dugum = dugum["/Parent"].get_object() if "/Parent" in dugum else None
            yield ".".join(reversed(ad)), n


def latin1(metin):
    try:
        metin.encode("latin-1")
        return True
    except UnicodeEncodeError:
        return False


def miras(n, anahtar, yoksa=None):
    while n is not None:
        if anahtar in n:
            return n[anahtar]
        n = n["/Parent"].get_object() if "/Parent" in n else None
    return yoksa


def turkce_gorunum(yazar, n, metin):
    """Alanın görüntüsünü gömülü yazı tipiyle çizer: tek ve çok satırlı, hizalı ve kutucuklu (comb) alanlar."""
    import io
    from pypdf import PdfReader
    from pypdf.generic import ArrayObject, DecodedStreamObject, DictionaryObject, FloatObject, NameObject
    from reportlab.lib.utils import simpleSplit
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.ttfonts import TTFont
    from reportlab.pdfgen import canvas
    pdfmetrics.registerFont(TTFont("BelgeYazi", yazi_tipi()))
    x0, y0, x1, y1 = (float(v) for v in n["/Rect"])
    en, boy = abs(x1 - x0), abs(y1 - y0)
    bayrak, sinir, hiza = int(miras(n, "/Ff", 0)), int(miras(n, "/MaxLen", 0) or 0), int(miras(n, "/Q", 0) or 0)
    cok, kutucuk = bool(bayrak & (1 << 12)), bool(bayrak & (1 << 24)) and sinir
    da = re.search(r"([\d.]+)\s+Tf", str(miras(n, "/DA", "")))
    boyut = float(da[1]) if da and float(da[1]) else (10.0 if cok else min(12.0, boy * 0.65))
    while True:
        satirlar = simpleSplit(metin, "BelgeYazi", boyut, en - 4) if cok else [metin]
        sigar = len(satirlar) * boyut * 1.2 <= boy if cok else kutucuk or pdfmetrics.stringWidth(metin, "BelgeYazi", boyut) <= en - 4
        if sigar or boyut <= 5:
            break
        boyut -= 0.5
    tampon = io.BytesIO()
    t = canvas.Canvas(tampon, pagesize=(en, boy))
    mk = n.get("/MK", {}).get_object() if "/MK" in n else {}
    renk = {k: [float(v) for v in mk.get(k, [])] for k in ("/BG", "/BC")}
    renk = {k: v * 3 if len(v) == 1 else v for k, v in renk.items()}
    dolgu, cizgi = len(renk["/BG"]) == 3, len(renk["/BC"]) == 3
    if dolgu:
        t.setFillColorRGB(*renk["/BG"])
    if cizgi:
        t.setStrokeColorRGB(*renk["/BC"])
    if dolgu or cizgi:
        t.rect(0.5, 0.5, en - 1, boy - 1, fill=dolgu, stroke=cizgi)
    t.setFillColorRGB(0, 0, 0)
    t.setFont("BelgeYazi", boyut)
    y = boy - boyut * 1.05 - 1 if cok else (boy - boyut) / 2 + boyut * 0.22
    if kutucuk:
        for i, harf in enumerate(metin[:sinir]):
            t.drawCentredString(en / sinir * (i + 0.5), y, harf)
    else:
        for satir in satirlar:
            {1: t.drawCentredString, 2: t.drawRightString}.get(hiza, t.drawString)({1: en / 2, 2: en - 2}.get(hiza, 2), y, satir)
            y -= boyut * 1.2
    t.save()
    sayfa = PdfReader(io.BytesIO(tampon.getvalue())).pages[0]
    gorunum = DecodedStreamObject()
    gorunum.set_data(sayfa.get_contents().get_data())
    gorunum.update({NameObject("/Type"): NameObject("/XObject"), NameObject("/Subtype"): NameObject("/Form"),
                    NameObject("/BBox"): ArrayObject(map(FloatObject, (0, 0, en, boy))),
                    NameObject("/Resources"): sayfa["/Resources"].clone(yazar)})
    n[NameObject("/AP")] = DictionaryObject({NameObject("/N"): yazar._add_object(gorunum)})


def form_alanlari(okur):
    from pypdf.generic import ArrayObject
    sayfalar = {}
    for i, s in enumerate(okur.pages, 1):
        for ad, n in alan_kutulari([s]):
            sayfalar.setdefault(ad, (i, n))
    for ad, f in (okur.get_fields() or {}).items():
        if ad not in sayfalar:
            continue
        sayfa, n = sayfalar[ad]
        tur, bayrak = f.get("/FT"), int(f.get("/Ff", 0) or 0)
        alan = {"ad": ad, "sayfa": sayfa, "etiket": str(f.get("/TU", "") or ""), "deger": str(f.get("/V", "") or "")}
        if tur == "/Tx":
            alan["tur"] = "metin"
        elif tur == "/Ch":
            secenek = [x.get_object() for x in f.get("/Opt", n.get("/Opt", []))]
            alan |= {"tur": "liste", "secenekler": [str(x[0]) if isinstance(x, ArrayObject) else str(x) for x in secenek]}
        elif tur == "/Btn" and bayrak & (1 << 16):
            continue
        elif tur == "/Btn":
            durumlar = [str(x) for x in f.get("/_States_", [])] or [str(x) for x in n.get("/AP", {}).get("/N", {})]
            alan |= {"tur": "tek seçim" if bayrak & (1 << 15) else "kutu", "secenekler": [x for x in durumlar if x != "/Off"]}
        elif tur == "/Sig":
            alan["tur"] = "imza (kullanıcı imzalar)"
        else:
            continue
        yield alan


def cmd_form(a):
    from pypdf import PdfReader
    p = girdi(a.dosya, ".pdf")
    alanlar = list(form_alanlari(PdfReader(p)))
    if alanlar:
        print(json.dumps(alanlar, ensure_ascii=False, indent=1))
        print('\nDeğer dosyası: {"alan adı": "değer"}; kutu için true ya da false.')
        return 0
    import pdfplumber
    print("Bu PDF'te form alanı yok. Yazıların yeri (punto; sol üst köşe 0,0):")
    with pdfplumber.open(p) as pdf:
        for i, s in enumerate(pdf.pages, 1):
            print(f"## Sayfa {i} ({s.width:.0f} x {s.height:.0f})")
            for k in s.extract_text_lines():
                print(f"x={k['x0']:.0f}-{k['x1']:.0f} taban={k['bottom']:.0f}  {k['text']}")
    print('\nDeğer dosyası: [{"sayfa": 1, "x": 150, "y": 212, "metin": "...", "boyut": 11}]; y yazının taban çizgisi.')
    return 0


def cmd_doldur(a):
    from pypdf import PdfReader, PdfWriter
    p = girdi(a.dosya, ".pdf")
    try:
        degerler = json.loads(girdi(a.degerler).read_text(encoding="utf-8-sig"))
    except ValueError as e:
        raise Hata(f"Değer dosyası geçerli JSON değil: {e}") from None
    hedef = cikti_yolu(a.o, p.with_name(p.stem + "-dolu.pdf"), a.uzerine, p)
    okur = PdfReader(p)
    yazar = PdfWriter(clone_from=okur)
    if isinstance(degerler, dict):
        alanlar = {f["ad"]: f for f in form_alanlari(okur)}
        sorun, yazilacak = [], {}
        for ad, d in degerler.items():
            f = alanlar.get(ad)
            if f is None:
                sorun.append(f"“{ad}” adlı alan yok")
                continue
            if f["tur"].startswith("imza"):
                sorun.append(f"“{ad}” imza alanı; onu kullanıcı imzalar")
                continue
            if f["tur"] == "kutu":
                d = (f["secenekler"][0] if f["secenekler"] else "/Yes") if d in (True, "true", "evet", "Evet", *f["secenekler"]) else "/Off"
            elif f["tur"] != "metin" and str(d) not in f["secenekler"]:
                sorun.append(f"“{ad}” için geçerli değerler: {', '.join(f['secenekler'])}")
                continue
            yazilacak[ad] = str(d)
        if sorun:
            raise Hata("; ".join(sorun))
        for sayfa in yazar.pages:
            if "/Annots" in sayfa:
                yazar.update_page_form_field_values(sayfa, yazilacak, auto_regenerate=False)
        for ad, n in alan_kutulari(yazar.pages):
            # Formun kendi yazı tipi çoğunlukla Latin-1'dir; ğ, ş, ı, İ yerine yanlış harf basılır.
            if ad in yazilacak and alanlar[ad]["tur"] in ("metin", "liste") and not latin1(yazilacak[ad]):
                turkce_gorunum(yazar, n, yazilacak[ad])
        yazar.set_need_appearances_writer(False)
        adet = len(yazilacak)
    else:
        adet = ustune_yaz(yazar, degerler)
    with open(hedef, "wb") as f:
        yazar.write(f)
    print(f"{adet} alan yazıldı: {hedef}")
    return 0


def ustune_yaz(yazar, ogeler):
    """Form alanı olmayan PDF'in üstüne yazı basar."""
    import io
    from pypdf import PdfReader
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.ttfonts import TTFont
    from reportlab.pdfgen import canvas
    pdfmetrics.registerFont(TTFont("BelgeYazi", yazi_tipi()))
    for n in sorted({int(o["sayfa"]) for o in ogeler}):
        if not 1 <= n <= len(yazar.pages):
            raise Hata(f"{n}. sayfa yok; PDF {len(yazar.pages)} sayfa.")
        sayfa = yazar.pages[n - 1]
        en, boy = float(sayfa.mediabox.width), float(sayfa.mediabox.height)
        tampon = io.BytesIO()
        tuval = canvas.Canvas(tampon, pagesize=(en, boy))
        for o in (o for o in ogeler if int(o["sayfa"]) == n):
            boyut = float(o.get("boyut", 11))
            if float(o["x"]) + pdfmetrics.stringWidth(str(o["metin"]), "BelgeYazi", boyut) > en:
                raise Hata(f"“{o['metin']}” sayfanın sağından taşıyor; x ya da boyut küçülmeli.")
            tuval.setFont("BelgeYazi", boyut)
            tuval.drawString(float(o["x"]), boy - float(o["y"]), str(o["metin"]))
        tuval.save()
        sayfa.merge_page(PdfReader(io.BytesIO(tampon.getvalue())).pages[0])
    return len(ogeler)


def main(argv=None):
    for akis in (sys.stdout, sys.stderr):
        if hasattr(akis, "reconfigure"):
            akis.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(prog="belge.py", description="Word, Excel, PowerPoint ve PDF yardımcısı")
    alt = ap.add_subparsers(dest="komut", required=True)

    def komut(ad, islev, yardim, cikti=False):
        k = alt.add_parser(ad, help=yardim, description=yardim)
        k.set_defaults(islev=islev)
        if ad != "durum":
            k.add_argument("dosya")
        if cikti:
            k.add_argument("-o", help="çıktı yolu")
            k.add_argument("--uzerine", action="store_true", help="var olan çıktının üstüne yaz")
        return k

    komut("durum", cmd_durum, "hangi paket ve program kurulu")
    komut("oku", cmd_oku, "belgeyi metin olarak ver", True).add_argument("--satir", type=int, default=100, help="sayfa başına satır (Excel)")
    komut("kontrol", cmd_kontrol, "belgedeki hataları bul")
    komut("hesapla", cmd_hesapla, "Excel formüllerini hesapla, değerlerini dosyaya yaz")
    komut("pdf", cmd_pdf, "Office belgesini ya da HTML'i PDF'e çevir", True)
    k = komut("resim", cmd_resim, "sayfaların PNG görüntüsünü al")
    k.add_argument("-o", help="çıktı klasörü")
    k.add_argument("--sayfa", help="örnek: 1-3,7 (varsayılan ilk 10)")
    k.add_argument("--dpi", type=int, default=110)
    k = komut("degistir", cmd_degistir, "docx/pptx içinde biçimi bozmadan bul ve değiştir", True)
    k.add_argument("eski")
    k.add_argument("yeni")
    k.add_argument("--izle", action="store_true", help="Word'de izlenen değişiklik olarak yaz")
    k.add_argument("--yazar", default="Minus", help="izlenen değişikliğin sahibi")
    komut("form", cmd_form, "PDF'teki form alanlarını ya da yazı konumlarını listele")
    komut("doldur", cmd_doldur, "PDF formunu doldur", True).add_argument("degerler", help="JSON dosyası")
    a = ap.parse_args(argv)
    try:
        return a.islev(a)
    except ModuleNotFoundError as e:
        paket = PAKETLER.get((e.name or "").split(".")[0], e.name)
        print(f"HATA: {paket} paketi kurulu değil. Kur ve yeniden dene: python -m pip install {paket}", file=sys.stderr)
        return 3
    except Hata as e:
        print(f"HATA: {e}", file=sys.stderr)
        return 2
    except Exception as e:  # bozuk dosyada her kitaplık kendi hatasını verir; model iz dökümü yerine tek satır görür
        print(f"HATA: dosya okunamadı ya da yazılamadı: {type(e).__name__}: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
