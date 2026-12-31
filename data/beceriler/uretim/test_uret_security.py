import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import uret


class TestUretSecurity(unittest.TestCase):
    def test_dogrula_ad_rejects_traversal_and_special_chars(self):
        self.assertEqual(uret.dogrula_ad("goblin_01-a"), "goblin_01-a")
        for bad in ("", "../evil", "a/b", "a\\b", "name with spaces", "a" * 65, "bad;cmd"):
            with self.subTest(bad=bad):
                with self.assertRaises(SystemExit):
                    uret.dogrula_ad(bad)

    def test_secenek_missing_value_exits_cleanly_instead_of_indexerror(self):
        with self.assertRaises(SystemExit):
            uret.secenek(["gorsel", "prompt", "--ad"], "--ad")
        self.assertEqual(uret.secenek(["gorsel", "--ad", "ok"], "--ad"), "ok")
        self.assertEqual(uret.secenek(["gorsel"], "--ad", "def"), "def")

    def test_bekle_indir_blocks_path_traversal_in_rapor(self):
        orig_kaggle = uret.kaggle
        orig_sleep = uret.time.sleep
        uret.time.sleep = lambda *_: None

        with tempfile.TemporaryDirectory() as tmp:
            hedef = os.path.join(tmp, "hedef")

            def fake_kaggle(*args, **kw):
                if args[:2] == ("kernels", "status"):
                    return 0, "COMPLETE"
                if args[:2] == ("kernels", "output"):
                    out_dir = args[args.index("-p") + 1]
                    os.makedirs(os.path.join(out_dir, "cikti"), exist_ok=True)
                    with open(os.path.join(out_dir, "cikti", "rapor.json"), "w", encoding="utf-8") as rf:
                        json.dump([{"ad": "t", "dosyalar": ["../../outside.txt"]}], rf)
                    return 0, "ok"
                return 0, ""

            uret.kaggle = fake_kaggle
            try:
                with self.assertRaises(ValueError):
                    uret.bekle_indir("user/jarvis-gorsel", "gorsel", hedef)
            finally:
                uret.kaggle = orig_kaggle
                uret.time.sleep = orig_sleep


if __name__ == "__main__":
    unittest.main()
