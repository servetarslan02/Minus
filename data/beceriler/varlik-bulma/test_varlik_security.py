import os
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
import zipfile
from unittest import mock

import varlik


class TestVarlikSecurity(unittest.TestCase):
    def test_zip_slip_parent_traversal_blocked(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "evil.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w") as z:
                z.writestr("../escape.txt", b"PWNED")
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest)
            self.assertFalse(os.path.exists(os.path.join(tmp, "escape.txt")))

    def test_zip_absolute_path_blocked(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "abs.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w") as z:
                z.writestr("/etc/evil.txt", b"PWNED")
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest)

    def test_zip_symlink_blocked(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "sym.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w") as z:
                info = zipfile.ZipInfo("link_to_secret")
                info.external_attr = (0o120777 << 16)
                z.writestr(info, "/etc/passwd")
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest)

    def test_zip_bomb_size_limit_blocked(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "bomb.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w", compression=zipfile.ZIP_DEFLATED) as z:
                z.writestr("big.bin", b"A" * 4096)
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest, max_bytes=1024)

    def test_valid_zip_extracts_cleanly(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "good.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w") as z:
                z.writestr("textures/brick.png", b"PNGDATA")
            varlik.guvenli_zip_ac(zp, dest)
            with open(os.path.join(dest, "textures", "brick.png"), "rb") as f:
                self.assertEqual(f.read(), b"PNGDATA")

    def test_guvenli_ad_and_yol_block_traversal(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                varlik.guvenli_ad("../evil")
            with self.assertRaises(ValueError):
                varlik.guvenli_ad("a/b")
            with self.assertRaises(ValueError):
                varlik.guvenli_yol(tmp, "../../outside.txt")
            ok = varlik.guvenli_yol(tmp, "sub/file.png")
            self.assertTrue(ok.startswith(os.path.realpath(tmp)))

    def test_zip_slip_windows_backslash_drive_and_nested_traversal_blocked(self):
        for evil_name in (r"..\..\evil.txt", "C:evil.txt", "sub/../../escape.txt", r"sub\..\..\win_escape.txt"):
            with self.subTest(evil_name=evil_name), tempfile.TemporaryDirectory() as tmp:
                zp = os.path.join(tmp, "evil.zip")
                dest = os.path.join(tmp, "out")
                with zipfile.ZipFile(zp, "w") as z:
                    z.writestr(evil_name, b"PWNED")
                with self.assertRaises(ValueError):
                    varlik.guvenli_zip_ac(zp, dest)
                self.assertFalse(os.path.exists(os.path.join(tmp, "evil.txt")))
                self.assertFalse(os.path.exists(os.path.join(tmp, "escape.txt")))
                self.assertFalse(os.path.exists(os.path.join(tmp, "win_escape.txt")))

    def test_zip_two_stage_atomicity_writes_nothing_if_later_entry_is_malicious(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "mixed.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w") as z:
                z.writestr("safe/first.txt", b"SHOULD_NOT_BE_WRITTEN")
                z.writestr("../escape.txt", b"PWNED")
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest)
            self.assertFalse(os.path.exists(os.path.join(dest, "safe", "first.txt")))
            self.assertFalse(os.path.exists(dest))
            self.assertFalse(os.path.exists(os.path.join(tmp, "escape.txt")))

    def test_zip_bomb_mid_stream_cleanup_and_max_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "many.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w") as z:
                for i in range(5):
                    z.writestr(f"f{i}.txt", b"x")
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest, max_files=3)
            self.assertFalse(os.path.exists(os.path.join(dest, "f0.txt")))

        # Baslik boyutu sahtelense bile 2. asamada yazilan onceki dosya geri alinmali
        with tempfile.TemporaryDirectory() as tmp:
            zp = os.path.join(tmp, "spoof.zip")
            dest = os.path.join(tmp, "out")
            with zipfile.ZipFile(zp, "w", compression=zipfile.ZIP_DEFLATED) as z:
                z.writestr("first.txt", b"A" * 100)
                z.writestr("second.bin", b"B" * 2048)
            with self.assertRaises(ValueError):
                varlik.guvenli_zip_ac(zp, dest, max_bytes=500)
            self.assertFalse(os.path.exists(os.path.join(dest, "first.txt")))

    def test_itch_and_kenney_block_host_injection_and_invalid_ids(self):
        for bad_id in ("no-slash", "evil.com/foo", "user@evil.com/pkg", "a.b/pkg", "good/bad?x=1", "good/../../etc"):
            with self.subTest(bad_id=bad_id):
                with self.assertRaises(ValueError):
                    varlik.itch_indir(bad_id, tempfile.gettempdir(), [])
        for bad_slug in ("../etc", "pkg?x=1", "pkg/sub", "UPPER"):
            with self.subTest(bad_slug=bad_slug):
                with self.assertRaises(ValueError):
                    varlik.kenney_indir(bad_slug, tempfile.gettempdir(), [])

    def test_freesound_uses_authorization_header_not_query_param(self):
        captured = []
        orig_getir = varlik.getir
        orig_kaydet = varlik.kaydet
        orig_env = os.environ.get("FREESOUND_KEY")
        os.environ["FREESOUND_KEY"] = "fs_secret_test_key"

        def fake_getir(url, baslik=None, ham=False):
            captured.append((url, baslik))
            if "/search/text/" in url:
                return {"results": [], "count": 0}
            return {
                "name": "sword",
                "license": "https://creativecommons.org/publicdomain/zero/1.0/",
                "url": "https://freesound.org/s/123/",
                "username": "tester",
                "previews": {"preview-hq-mp3": "https://freesound.org/p/123.mp3"},
            }

        varlik.getir = fake_getir
        varlik.kaydet = lambda *a, **kw: None
        try:
            with tempfile.TemporaryDirectory() as tmp:
                varlik.fs_ara("sword", [])
                varlik.fs_indir("123", tmp, [])
        finally:
            varlik.getir = orig_getir
            varlik.kaydet = orig_kaydet
            if orig_env is None:
                os.environ.pop("FREESOUND_KEY", None)
            else:
                os.environ["FREESOUND_KEY"] = orig_env

        self.assertEqual(len(captured), 2)
        for url, headers in captured:
            self.assertNotIn("token=", url)
            self.assertNotIn("fs_secret_test_key", url)
            self.assertEqual(headers.get("Authorization"), "Token fs_secret_test_key")

    def test_polyhaven_blocks_invalid_include_scheme_and_traversal(self):
        orig_getir = varlik.getir
        orig_kaydet = varlik.kaydet
        varlik.kaydet = lambda *a, **kw: None
        try:
            with tempfile.TemporaryDirectory() as tmp:
                varlik.getir = lambda url, **kw: {
                    "gltf": {
                        "1k": {
                            "gltf": {
                                "url": "https://dl.polyhaven.org/file/a.gltf",
                                "include": {"../evil.bin": {"url": "https://dl.polyhaven.org/file/evil.bin"}},
                            }
                        }
                    }
                }
                with self.assertRaises(ValueError):
                    varlik.ph_indir("crate", tmp, [])

                varlik.getir = lambda url, **kw: {
                    "gltf": {
                        "1k": {
                            "gltf": {
                                "url": "https://dl.polyhaven.org/file/a.gltf",
                                "include": {"tex.png": {"url": "file:///etc/passwd"}},
                            }
                        }
                    }
                }
                with self.assertRaises(SystemExit):
                    varlik.ph_indir("crate", tmp, [])
        finally:
            varlik.getir = orig_getir
            varlik.kaydet = orig_kaydet

    def test_getir_catches_urlerror_cleanly(self):
        import urllib.error
        import urllib.request

        orig_urlopen = urllib.request.urlopen

        def raise_urlerr(*a, **kw):
            raise urllib.error.URLError("offline")

        urllib.request.urlopen = raise_urlerr
        try:
            with self.assertRaises(SystemExit) as ctx:
                varlik.getir("https://example.com/test?token=secret")
            self.assertNotIn("token=secret", str(ctx.exception))
        finally:
            urllib.request.urlopen = orig_urlopen


class SahteCevap:
    """urlopen cevabinin yerine gecer; `kopar` ile veri yarida kesilir."""

    def __init__(self, veri, uzunluk=None, kopar=False):
        self.veri, self.kopar, self.headers = veri, kopar, {} if uzunluk is None else {"Content-Length": str(uzunluk)}

    def read(self, n=-1):
        if not self.veri and self.kopar:
            raise ConnectionResetError("koptu")
        parca, self.veri = (self.veri, b"") if n < 0 else (self.veri[:n], self.veri[n:])
        return parca

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


class TestVarlikIndirme(unittest.TestCase):
    def sunucu(self, cevaplar):
        def ac(istek, timeout=None):
            cevap = next((c for parca, c in cevaplar.items() if parca in istek.full_url), None)
            if cevap is None:
                raise urllib.error.HTTPError(istek.full_url, 404, "Not Found", {}, None)
            return cevap() if callable(cevap) else SahteCevap(cevap)
        return mock.patch.object(urllib.request, "urlopen", ac)

    def test_opengameart_download_works_end_to_end(self):
        sayfa = ("<title>Battle &amp; Theme | OpenGameArt.org</title><div class='license-name'>CC0</div>"
                 "field-name-field-art-files <a href=\"https://opengameart.org/sites/default/files/battle%20a.mp3\">x</a>")
        with tempfile.TemporaryDirectory() as tmp, self.sunucu({"/content/battle-theme-a": sayfa.encode(), "battle%20a.mp3": b"MP3"}):
            varlik.oga_indir("battle-theme-a", tmp, [])
            with open(os.path.join(tmp, "battle-theme-a", "battle a.mp3"), "rb") as f:
                self.assertEqual(f.read(), b"MP3")
            with open(os.path.join(tmp, "KAYNAKLAR.md"), encoding="utf-8") as f:
                self.assertIn("Battle & Theme (opengameart, id=battle-theme-a) - lisans: CC0", f.read())
            with self.assertRaises(ValueError):
                varlik.oga_indir("../../user/1", tmp, [])

    def test_failed_download_leaves_no_file_and_keeps_the_old_one(self):
        durumlar = {
            "404": {},
            "koptu": {"a.mp3": lambda: SahteCevap(b"yarim", kopar=True)},
            "eksik": {"a.mp3": lambda: SahteCevap(b"yarim", uzunluk=100)},
        }
        for ad, cevaplar in durumlar.items():
            with self.subTest(ad), tempfile.TemporaryDirectory() as tmp, self.sunucu(cevaplar):
                yol = os.path.join(tmp, "x", "a.mp3")
                with self.assertRaises(SystemExit) as hata:
                    varlik.kaydet("https://ornek.test/a.mp3", yol)
                self.assertTrue(str(hata.exception).startswith("HATA: https://ornek.test/a.mp3"))
                self.assertEqual(os.listdir(os.path.dirname(yol)), [])
                with open(yol, "wb") as f:
                    f.write(b"eski")
                with self.assertRaises(SystemExit):
                    varlik.kaydet("https://ornek.test/a.mp3", yol)
                with open(yol, "rb") as f:
                    self.assertEqual(f.read(), b"eski")

    def test_polyhaven_search_matches_words_in_any_order(self):
        liste = b'{"barrel_03": {"name": "Barrel 03", "tags": ["rusty", "metal"]}, "crate_01": {"name": "Crate", "tags": ["wood"]}}'
        with self.sunucu({"assets?t=models": liste}), mock.patch("builtins.print") as yaz:
            varlik.ph_ara("rusty barrel", [])
        self.assertIn("id=barrel_03", yaz.call_args_list[0].args[0])

    def test_output_survives_names_outside_the_windows_code_page(self):
        betik = ("import io, sys; sys.path.insert(0, sys.argv.pop(1)); import varlik; "
                 "varlik.KAYNAKLAR['kenney'] = (lambda *_: print('\u6728\u306e\u6a3d'), None); varlik.main()")
        r = subprocess.run([sys.executable, "-c", betik, os.path.dirname(os.path.abspath(varlik.__file__)), "ara", "kenney", "x"],
                           capture_output=True, env={**os.environ, "PYTHONIOENCODING": "cp1254", "PYTHONUTF8": "0"}, timeout=60)
        self.assertEqual((r.returncode, r.stdout.decode("utf-8").strip()), (0, "\u6728\u306e\u6a3d"), r.stderr)


if __name__ == "__main__":
    unittest.main()
