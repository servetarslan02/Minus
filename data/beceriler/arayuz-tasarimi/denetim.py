"""Arayüz kaynak kodunda (HTML, CSS, JSX, TSX, Vue, Svelte) erişim, hareket ve şablon kusurlarını arar.

Yalnızca dosya okur; ağa çıkmaz, hiçbir şey değiştirmez, ek paket istemez.
Kullanım: python denetim.py <klasör|dosya>... [--hepsi]
Bilerek yazılmış satır: aynı satıra ya da bir üstüne `denetim: yoksay` notu.
Kurallar Impeccable (Apache-2.0) ve Emil Kowalski (MIT) becerilerinden seçildi; ../_lisanslar/KAYNAKLAR.md.
"""
import argparse
import os
import re
import sys
from pathlib import Path

ISARET = {".html", ".htm", ".jsx", ".tsx", ".vue", ".svelte", ".astro"}
STIL = {".css", ".scss", ".less"}
ATLA = {"node_modules", "dist", "build", "out", "coverage", "vendor", "target", "__pycache__"}
EN_BUYUK = 1_000_000

# (önem, kural, hangi dosyada, desen, çözüm)
SATIR = [
    ("HATA", "Odak halkası kaldırılmış", "hepsi", r"outline\s*:\s*(?:none|0)\b|\b(?:focus:)?outline-none\b", "aynı öğeye :focus-visible için görünür bir halka ver"),
    ("HATA", "Yakınlaştırma kapatılmış", "isaret", r"user-scalable\s*=\s*(?:no|0)|maximum-scale\s*=\s*1\b", "viewport etiketinden kaldır"),
    ("HATA", "Boş resim adresi", "isaret", r"<img\b[^>]*\bsrc=(?:\"\"|''|\"#\")", "gerçek resim koy ya da etiketi sil"),
    ("HATA", "Örnek metin kalmış", "isaret", r"lorem ipsum|\bjohn doe\b|\bjane doe\b", "gerçek metin yaz"),
    ("UYARI", "transition: all", "hepsi", r"transition(?:-property)?\s*:\s*[\"']?all\b|\btransition-all\b", "değişen özellikleri tek tek yaz"),
    ("UYARI", "Sıfırdan büyüyen giriş", "hepsi", r"scale\(\s*0\s*\)|scale3d\(\s*0\b|(?<![\w.-])scale-0\b|\bscale:\s*0\s*[,}]", "scale(0.95) ve opacity: 0 ile başla"),
    ("UYARI", "ease-in yavaş başlar", "hepsi", r"(?:transition|animation)[^;{}]*\bease-in\b(?!-)|(?<![\w-])ease-in(?![\w-])(?=[^;{}]*[\"'`])", "girişte ve çıkışta ease-out"),
    ("UYARI", "Yerleşimi oynatan animasyon", "hepsi", r"transition(?:-property)?\s*:[^;{}]*(?<![\w-])(?:width|height|top|left|right|bottom|margin|padding)\b|\btransition-\[(?:width|height|top|left|margin|padding)", "transform ve opacity kullan"),
    ("UYARI", "Gradyanlı yazı", "hepsi", r"(?<!-webkit-)background-clip\s*:\s*text|\bbg-clip-text\b|backgroundClip:\s*[\"']text", "düz renk, vurgu için kalınlık ya da boyut"),
    ("UYARI", "Mor-mavi hazır gradyan", "hepsi", r"\b(?:from|via|to)-(?:purple|violet|indigo|fuchsia)-\d+|linear-gradient\([^)]*#(?:667eea|764ba2|8b5cf6|7c3aed|6366f1|a855f7)", "konudan gelen bir renk seç"),
    ("UYARI", "Kenarı renkli şeritli kutu", "hepsi", r"border-(?:left|right)\s*:\s*(?:[3-9]|\d\d)px\s+solid|\bborder-[lr]-(?:4|8)\b", "tam kenarlık, hafif zemin ya da ikon"),
    ("UYARI", "Parlayan gölge", "hepsi", r"(?:box|text)-shadow\s*:\s*0(?:px)?\s+0(?:px)?\s+[1-9]\d+px[^;]*(?:#(?!000|fff)[0-9a-f]{3,8}|rgba?\((?!\s*(?:0\s*,\s*0\s*,\s*0|255\s*,\s*255\s*,\s*255)))", "aşağı kayan nötr gölge"),
    ("UYARI", "İkon yerine emoji", "isaret", r"<(?:button|a|h[1-6]|li|span|div|i)\b[^>]*>\s*[\U0001F300-\U0001FAFF\u2600-\u27BF]", "ikon setinden SVG"),
    ("UYARI", "Çok küçük yazı", "hepsi", r"font-size\s*:\s*(?:[1-9]|1[01])(?:\.\d+)?px|\btext-\[(?:[1-9]|1[01])px\]|fontSize:\s*(?:[1-9]|1[01])\b", "en az 12 px, gövdede 16"),
    ("UYARI", "İki yana yaslı yazı", "hepsi", r"text-align\s*:\s*justify|\btext-justify\b", "sola yasla"),
    ("UYARI", "Uzun arayüz geçişi", "hepsi", r"transition[^;{}]*?(?<![\d.])(?:[6-9]\d\d|[1-9]\d{3,})ms|transition[^;{}]*?(?<![\d.])(?:0?\.[6-9]\d*|[1-9]\d*(?:\.\d+)?)s\b|\bduration-(?:700|1000)\b", "200-300 ms; yalnızca çekmece ve bildirim 500 ms'ye çıkar"),
    ("UYARI", "100vh mobilde taşar", "hepsi", r"(?<![\w-])(?:min-)?height\s*:\s*100vh|\b(?:min-)?h-screen\b", "100dvh (Tailwind: h-dvh, min-h-dvh)"),
]
BOS_SOZ = re.compile(r"yeni nesil|dünya standartlarında|kusursuz deneyim|bir üst seviyeye|potansiyelinizi|güçlendirin|cutting-edge|next-generation|supercharge|seamless(?:ly)?|game.changer", re.I)


def dosyalar(yollar):
    for yol in yollar:
        p = Path(yol)
        if p.is_file():
            yield p
        for kok, klasorler, adlar in os.walk(p) if p.is_dir() else ():
            klasorler[:] = sorted(k for k in klasorler if k not in ATLA and not k.startswith("."))
            for ad in sorted(adlar):
                f = Path(kok) / ad
                if f.suffix.lower() in ISARET | STIL and ".min." not in ad and f.stat().st_size <= EN_BUYUK:
                    yield f


def yorumsuz(metin):
    """Yorumları aynı uzunlukta boşlukla değiştirir; satır numaraları kaymaz."""
    return re.sub(r"/\*.*?\*/|<!--.*?-->|\{/\*.*?\*/\}", lambda m: re.sub(r"[^\n]", " ", m[0]), metin, flags=re.S)


def bosalt(metin, desen):
    """Desenin ilk grubu dışındaki her şeyi aynı uzunlukta boşluk yapar; konumlar kaymaz."""
    parcalar, son = [], 0
    for m in re.finditer(desen, metin, re.S | re.I):
        parcalar += [re.sub(r"[^\n]", " ", metin[son:m.start(1)]), m[1]]
        son = m.end(1)
    return "".join(parcalar + [re.sub(r"[^\n]", " ", metin[son:])])


def notr_serit(metin, m):
    """Alıntı çizgisi ya da gri ayraç: kenar şeridi kusuru değil."""
    satir = metin[metin.rfind("\n", 0, m.start()) + 1:(metin.find("\n", m.end()) + 1 or len(metin))]
    bas = max(metin.rfind(h, 0, m.start()) for h in "<}")
    if re.match(r"[<}]?\s*[^{<]*\bblockquote\b", metin[max(bas, 0):m.start()], re.I):
        return True
    renk = re.match(r"\s*(#[0-9a-f]{3,8}\b|transparent)", metin[m.end():], re.I)
    if renk:
        h = renk[1].lstrip("#")
        h = "".join(k * 2 for k in h[:3]) if len(h) in (3, 4) else h
        kanal = [int(h[i:i + 2], 16) for i in (0, 2, 4)] if renk[1][0] == "#" and len(h) >= 6 else [0]
        return max(kanal) - min(kanal) <= 24
    return "solid" not in m[0] and bool(re.search(r"\bborder-(?:[lr]-)?(?:gray|slate|zinc|neutral|stone|border|muted)\b", satir))


def parlaklik(renk):
    renk = renk.lstrip("#")
    if len(renk) in (3, 4):
        renk = "".join(h * 2 for h in renk[:3])
    k = [int(renk[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    r, g, b = (v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4 for v in k)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def kontrast(a, b):
    x, y = sorted((parlaklik(a), parlaklik(b)), reverse=True)
    return (x + 0.05) / (y + 0.05)


def css_kurallari(metin):
    """Basit kural blokları: (seçici, bildirimler, konum). İç içe @media içindekiler de gelir."""
    for m in re.finditer(r"\{([^{}]*)\}", metin):
        bas = max(metin.rfind(h, 0, m.start()) for h in "{};") + 1
        secici = metin[bas:m.start()]
        yield secici.strip(), m[1], m.start() - len(secici.lstrip())


def etiketler(metin, ad):
    """`<ad ...>` açılışları; JSX içindeki `=>` ve `{...}` etiketi bitirmez."""
    for m in re.finditer(rf"<{ad}\b", metin):
        i, derin, tirnak = m.end(), 0, ""
        while i < len(metin):
            h = metin[i]
            if tirnak:
                tirnak = "" if h == tirnak else tirnak
            elif h in "\"'`":
                tirnak = h
            elif h in "{}":
                derin += 1 if h == "{" else -1
            elif h == ">" and derin <= 0:
                break
            i += 1
        yield m.start(), metin[m.end():i], i + 1


def tara(yollar):
    bulgu = {}
    taranan, hareketli, azaltma, genel_odak, aileler = 0, None, False, False, {}

    def ekle(onem, kural, f, metin, konum, cozum, ek=""):
        satir = metin.count("\n", 0, konum) + 1
        ham = metin_ham.splitlines()
        cevre = " ".join(ham[max(0, satir - 2):satir])
        if "denetim: yoksay" not in cevre:
            yer = f"{f}:{satir}" + (f" ({ek})" if ek else "")
            liste = bulgu.setdefault((onem, kural, cozum), [])
            if yer not in liste:
                liste.append(yer)

    for f in dosyalar(yollar):
        try:
            metin_ham = f.read_text(encoding="utf-8-sig")
        except (UnicodeDecodeError, OSError):
            continue
        taranan += 1
        isaret = f.suffix.lower() in ISARET
        metin = yorumsuz(metin_ham)
        if isaret:  # sayfada gösterilen kod örneği, sayfanın kendi stili değildir
            metin = re.sub(r"(<(pre|code)\b[^>]*>)(.*?)(?=</\2>)", lambda m: m[1] + re.sub(r"[^\n]", " ", m[3]), metin, flags=re.S)
        odakli = re.search(r":focus-visible|focus-visible:|focus:ring|:focus\b[^{]*\{[^}]*(?:box-shadow|border|outline\s*:\s*\d*[1-9])", metin)
        for onem, kural, nerede, desen, cozum in SATIR:
            if (nerede == "isaret" and not isaret) or (kural.startswith("Odak") and odakli):
                continue
            for m in re.finditer(desen, metin, re.I):
                if kural.startswith("Kenarı") and notr_serit(metin, m):
                    continue
                ekle(onem, kural, f, metin, m.start(), cozum)

        azaltma |= bool(re.search(r"prefers-reduced-motion|useReducedMotion|motion-(?:reduce|safe):", metin))
        genel_odak |= bool(re.search(r"(?:^|[,}\s*]):focus-visible\s*[,{]", metin))
        m = re.search(r"@keyframes|transition[^;{}]*transform|\banimate-(?!none)|\bmotion\.\w+", metin)
        if m and hareketli is None:
            hareketli = f"{f}:{metin.count(chr(10), 0, m.start()) + 1}"
        for m in re.finditer(r"font-family\s*:\s*([^;}\n]+)", metin):
            ilk = m[1].split(",")[0].strip(" \"'")
            if ilk and not re.match(r"var\(|inherit|ui-|system-ui|monospace|-apple", ilk, re.I):
                aileler.setdefault(ilk.lower(), f"{ilk}: {f}:{metin.count(chr(10), 0, m.start()) + 1}")

        stil = bosalt(metin, r"<style[^>]*>(.*?)</style>") if isaret else metin
        for secici, icerik, konum in css_kurallari(stil):
            on = re.search(r"(?<![\w-])color\s*:\s*(#[0-9a-f]{3,8})\b", icerik, re.I)
            arka = re.search(r"background(?:-color)?\s*:\s*(#[0-9a-f]{3,8})\s*(?:;|$)", icerik, re.I)
            if on and arka and len(on[1]) in (4, 7) and len(arka[1]) in (4, 7):
                oran = kontrast(on[1], arka[1])
                buyuk = re.search(r"font-size\s*:\s*(?:(?:2[4-9]|[3-9]\d|\d{3,})px|(?:1\.[5-9]|[2-9])\d*rem)", icerik)
                if oran < (3 if buyuk else 4.5):
                    ekle("HATA", "Yazı kontrastı düşük", f, stil, konum, "yazıda en az 4,5:1, büyük başlıkta 3:1", f"{secici.split(',')[0][:30]} {oran:.1f}:1")
        if not isaret:
            continue
        for konum, ic, _ in etiketler(metin, "img"):
            if not re.search(r"(?<![\w-]):?alt\b|\{\.\.\.", ic):
                ekle("HATA", "Resmin alt metni yok", f, metin, konum, 'anlamlı resme açıklama, süse alt=""')
        for ad in ("div", "span", "li"):
            for konum, ic, _ in etiketler(metin, ad):
                if re.search(r"\bon:?[cC]lick\b|@click\b", ic) and not re.search(r"\brole=|\btabIndex|\btabindex|aria-hidden|=>\s*\{?\s*\w+\.stopPropagation\(\);?\s*\}|@click\.stop\b[^=]", ic):
                    ekle("HATA", "Klavyeyle ulaşılamayan tıklama", f, metin, konum, "<button> ya da <a> kullan", f"<{ad} onClick>")
        for konum, ic, son in etiketler(metin, "button"):
            govde = metin[son:metin.find("</button>", son)] if "</button>" in metin[son:] else ""
            if not ic.endswith("/") and not re.search(r"aria-label|title=|\{\.\.\.", ic) and govde and not re.search(r"sr-only|aria-label|<title>", govde):
                if re.search(r"<(?:svg|[A-Z]\w*|i|img)\b", govde) and not re.sub(r"<[^>]*>|\{/\*.*?\*/\}|\s", "", re.sub(r"<svg.*?</svg>", "", govde, flags=re.S)):
                    ekle("HATA", "Yalnızca ikonlu düğmenin adı yok", f, metin, konum, "aria-label ekle")
        m = BOS_SOZ.search(re.sub(r"<(script|style)\b.*?</\1>", lambda m: re.sub(r"[^\n]", " ", m[0]), metin, flags=re.S))
        if m:
            ekle("UYARI", "Boş tanıtım sözü", f, metin, m.start(), "ürünün tam olarak ne yaptığını yaz", m[0])
        if f.suffix.lower() in (".html", ".htm") and re.search(r"<html\b", metin, re.I):
            if not re.search(r"<html\b[^>]*\blang=", metin, re.I):
                ekle("HATA", "Sayfa dili yazılmamış", f, metin, metin.lower().find("<html"), '<html lang="tr">')
            if not re.search(r"<meta\b[^>]*name=[\"']?viewport", metin, re.I):
                ekle("HATA", "Mobil viewport etiketi yok", f, metin, metin.lower().find("<html"), '<meta name="viewport" content="width=device-width, initial-scale=1">')
            if not re.search(r"<meta\b[^>]*charset", metin, re.I):
                ekle("HATA", "Karakter kodlaması yazılmamış", f, metin, metin.lower().find("<html"), '<meta charset="utf-8">; yoksa Türkçe harf bozulur')
    odak = next((k for k in bulgu if k[1].startswith("Odak")), None)
    if odak and genel_odak:  # projede genel bir halka var; sınıfın onu ezip ezmediği sayfada görülür
        bulgu["UYARI", odak[1], "genel :focus-visible kuralı var; Tab ile halkanın göründüğünü doğrula"] = bulgu.pop(odak)
    if hareketli and not azaltma:
        bulgu["HATA", "Azaltılmış hareket desteği yok", "prefers-reduced-motion için hafif bir karşılık yaz"] = [hareketli]
    if len(aileler) > 3:
        bulgu["UYARI", "Çok fazla yazı ailesi", "en çok iki aile (ve kod için bir tane)"] = list(aileler.values())
    return taranan, bulgu


def main(argv=None):
    for akis in (sys.stdout, sys.stderr):
        if hasattr(akis, "reconfigure"):
            akis.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description="Arayüz kaynak kodunda tasarım ve erişim kusurlarını arar.")
    ap.add_argument("yol", nargs="+")
    ap.add_argument("--hepsi", action="store_true", help="her kuralın bütün yerlerini yaz")
    a = ap.parse_args(argv)
    yok = [y for y in a.yol if not os.path.exists(y)]
    if yok:
        print(f"HATA: yol yok: {', '.join(yok)}", file=sys.stderr)
        return 2
    taranan, bulgu = tara(a.yol)
    if not taranan:
        print("Taranacak HTML, CSS, JSX, TSX, Vue ya da Svelte dosyası bulunamadı.")
        return 2
    for (onem, kural, cozum), yerler in sorted(bulgu.items(), key=lambda x: (x[0][0], -len(x[1]))):
        goster = yerler if a.hepsi else yerler[:5]
        fazla = f" ... {len(yerler) - len(goster)} yer daha (--hepsi)" if len(yerler) > len(goster) else ""
        print(f"{onem}: {kural} [{len(yerler)}]. Çözüm: {cozum}\n    " + "\n    ".join(goster) + fazla)
    hata = sum(len(y) for (o, _, _), y in bulgu.items() if o == "HATA")
    print(f"{taranan} dosya tarandı: {hata} hata, {sum(map(len, bulgu.values())) - hata} uyarı." + ("" if bulgu else " Kaynakta kusur bulunmadı; sayfaya yine de bak."))
    return 1 if hata else 0


if __name__ == "__main__":
    sys.exit(main())
