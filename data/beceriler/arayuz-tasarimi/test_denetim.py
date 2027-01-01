"""Çalıştırma: python -m unittest test_denetim"""
import contextlib
import io
import re
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import denetim


class TestDenetim(unittest.TestCase):
    def kurallar(self, metin, ad="a.css", **baska):
        with tempfile.TemporaryDirectory() as k:
            for isim, icerik in {ad: metin, **{n.replace("_", "."): v for n, v in baska.items()}}.items():
                (Path(k) / isim).write_text(icerik, encoding="utf-8")
            return {kural: (onem, yerler) for (onem, kural, _), yerler in denetim.tara([k])[1].items()}

    def test_css_kusurlari(self):
        for css, kural in {
            ".a{outline:none}": "Odak halkası kaldırılmış", ".a{transition: all .2s}": "transition: all",
            ".a{transform: scale(0)}": "Sıfırdan büyüyen giriş", ".a{transition: opacity .2s ease-in}": "ease-in yavaş başlar",
            ".a{transition: width .2s ease}": "Yerleşimi oynatan animasyon", ".a{background-clip:text}": "Gradyanlı yazı",
            ".a{border-left: 4px solid #f00}": "Kenarı renkli şeritli kutu", ".a{box-shadow: 0 0 20px #7c3aed}": "Parlayan gölge",
            ".a{font-size: 11px}": "Çok küçük yazı", ".a{text-align:justify}": "İki yana yaslı yazı",
            ".a{transition: opacity 800ms ease}": "Uzun arayüz geçişi", ".a{transition: opacity 1.2s ease}": "Uzun arayüz geçişi",
            ".a{min-height:100vh}": "100vh mobilde taşar", ".a{color:#999;background:#fff}": "Yazı kontrastı düşük",
            "@keyframes x{from{opacity:0}}": "Azaltılmış hareket desteği yok",
        }.items():
            with self.subTest(css=css):
                self.assertIn(kural, self.kurallar(css))

    def test_dogru_css_temiz_cikar(self):
        css = """:root{--ease-out:cubic-bezier(.23,1,.32,1)}
        .a{outline:none;transition:opacity 180ms var(--ease-out),transform .2s ease-in-out;transform:scale(0.95);height:100dvh}
        .a:focus-visible{outline:2px solid #123}
        .b{color:#111;background:#fff;font-size:12px;border-left:1px solid #ccc;box-shadow:0 2px 20px rgba(0,0,0,.1);scale:0.5}
        .c{color:#777;background:#fff;font-size:32px} /* transition: all; outline:none */
        @media (prefers-reduced-motion: reduce){.a{transform:none}}"""
        self.assertEqual(self.kurallar(css), {})

    def test_isaretleme_kusurlari(self):
        tsx = """export const A = () => <main>
          <img src="/a.png" />
          <div className="x" onClick={() => a > 1}>Aç</div>
          <button onClick={() => b()}><X className="w-4" /></button>
          <p>Lorem ipsum</p><span>🚀 Hız</span>
          <h1 className="bg-clip-text from-purple-500 transition-all">Yeni nesil</h1>
        </main>"""
        b = self.kurallar(tsx, "a.tsx")
        for kural in ("Resmin alt metni yok", "Klavyeyle ulaşılamayan tıklama", "Yalnızca ikonlu düğmenin adı yok", "Örnek metin kalmış",
                      "İkon yerine emoji", "Gradyanlı yazı", "Mor-mavi hazır gradyan", "transition: all", "Boş tanıtım sözü"):
            self.assertIn(kural, b)
        self.assertTrue(b["Resmin alt metni yok"][1][0].endswith("a.tsx:2"))
        self.assertIn("a.tsx:3", b["Klavyeyle ulaşılamayan tıklama"][1][0])

    def test_dogru_isaretleme_temiz_cikar(self):
        self.assertEqual(self.kurallar("""<><img src="a.png" alt="" /><img {...p} /><button aria-label="Kapat"><X /></button>
          <button><X /> Kapat</button><button onClick={() => a > 1}>{etiket}</button><button><X /><span className="sr-only">Kapat</span></button>
          <div onClick={(e) => e.stopPropagation()}>x</div><div role="button" tabIndex={0} onClick={f}>x</div>{/* <img src="b.png"> */}</>""", "a.tsx"), {})

    def test_alinti_cizgisi_ve_kod_ornegi_kusur_sayilmaz(self):
        b = self.kurallar("""<blockquote style="border-left: 4px solid #d1d5db">söz</blockquote>
          <div style="border-left: 4px solid #e5e7eb">nötr</div><div className="border-l-4 border-gray-200">nötr</div>
          <pre><code>.a { background-clip: text; background: linear-gradient(#667eea, #764ba2); outline: none }</code></pre>""", "a.tsx")
        self.assertEqual(b, {})
        b = self.kurallar('<div style="border-left: 4px solid #6366f1">x</div>\n<div className="border-l-4 border-indigo-500">x</div>', "a.tsx")
        self.assertEqual(len(b["Kenarı renkli şeritli kutu"][1]), 2)

    def test_html_belgesi(self):
        b = self.kurallar("<html><head><style>\n.k{color:#aaa;\nbackground:#fff}</style></head><body></body></html>", "a.html")
        self.assertEqual(b["Yazı kontrastı düşük"][1][0].split("a.html:")[1], "2 (.k 2.3:1)")
        for kural in ("Sayfa dili yazılmamış", "Mobil viewport etiketi yok", "Karakter kodlaması yazılmamış"):
            self.assertIn(kural, b)

    def test_yoksay_notu_ve_genel_odak(self):
        self.assertEqual(self.kurallar("/* denetim: yoksay, marka gradyanı */\n.a{background-clip:text}"), {})
        self.assertEqual(self.kurallar(".a{outline:none}", genel_css=":focus-visible{outline:2px solid}")["Odak halkası kaldırılmış"][0], "UYARI")

    def test_buyuk_dosya_cabuk_biter_ve_paketler_atlanir(self):
        with tempfile.TemporaryDirectory() as k:
            (Path(k) / "node_modules").mkdir()
            (Path(k) / "node_modules/a.css").write_text(".a{outline:none}")
            (Path(k) / "a.tsx").write_text("<div className='a'>metin</div>\n" * 15000)
            (Path(k) / "a.html").write_text(" \n" * 200000)
            (Path(k) / "a.css").write_text(".a{color:red}\n" * 30000)
            an = time.monotonic()
            taranan, bulgu = denetim.tara([k])
            self.assertLess(time.monotonic() - an, 20)
            self.assertEqual((taranan, bulgu), (3, {}))

    def test_cikis_kodu(self):
        for icerik, kod in ((".a{outline:none}", 1), (".a{text-align:justify}", 0), (".a{color:red}", 0)):
            with tempfile.TemporaryDirectory() as k, contextlib.redirect_stdout(io.StringIO()):
                (Path(k) / "a.css").write_text(icerik)
                self.assertEqual(denetim.main([k]), kod)
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(denetim.main(["/boyle/yol/yok"]), 2)

    def test_rehberdeki_css_kendi_kurallarina_uyar(self):
        metin = (Path(__file__).parent / "hareket.md").read_text(encoding="utf-8")
        self.assertEqual(self.kurallar("\n".join(re.findall(r"```css\n(.*?)```", metin, re.S))), {})


if __name__ == "__main__":
    unittest.main()
