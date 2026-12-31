import json
import os
import pathlib
import re
import sys
import unittest

REPO_ROOT = pathlib.Path(__file__).resolve().parents[3]


class TestPaket32Regression(unittest.TestCase):
    def test_p2_32_1_no_hardcoded_personal_windows_path(self):
        targets = [
            *(REPO_ROOT / "data" / "beceriler").rglob("*.md"),
            *(REPO_ROOT / "data").glob("kurallar*.md"),
        ]
        for p in targets:
            text = p.read_text(encoding="utf-8")
            self.assertNotRegex(
                text,
                r"(?i)[a-z]:[\\/]+Users[\\/]+\w",
                f"Hardcoded personal path found in {p}",
            )

    def test_p2_32_2_mcps_example_hardened(self):
        p = REPO_ROOT / "data" / "mcps.example.json"
        items = json.loads(p.read_text(encoding="utf-8"))
        self.assertIsInstance(items, list)
        self.assertGreater(len(items), 0)
        for item in items:
            cmd = str(item.get("command", "")).lower()
            args = str(item.get("args", ""))
            self.assertNotIn("cmd.exe", cmd, f"cmd.exe dependency in {item.get('name')}")
            self.assertNotIn("@latest", args.lower(), f"unpinned @latest in {item.get('name')}")
            self.assertFalse(item.get("enable"), f"example MCP should default to enable=false: {item.get('name')}")

    def test_p2_32_3_sira_kilidi_supports_msvcrt_and_fcntl_and_acquires_lock(self):
        import uret
        src = (REPO_ROOT / "data" / "beceriler" / "uretim" / "uret.py").read_text(encoding="utf-8")
        self.assertIn("import fcntl", src)
        self.assertIn("fcntl.flock", src)
        # Real behavioral test: acquire and close lock on current OS
        lock_file = uret.sira_kilidi(f"test_{os.getpid()}")
        try:
            self.assertFalse(lock_file.closed)
        finally:
            lock_file.close()

    def test_p2_32_4_secenek_bounds_check(self):
        import importlib.util
        import uret

        self.assertEqual(uret.secenek(["--ad", "test"], "--ad"), "test")
        self.assertEqual(uret.secenek([], "--ad", "def"), "def")
        with self.assertRaises(SystemExit):
            uret.secenek(["--ad"], "--ad")

        varlik_path = REPO_ROOT / "data" / "beceriler" / "varlik-bulma" / "varlik.py"
        spec = importlib.util.spec_from_file_location("varlik_mod", varlik_path)
        varlik = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(varlik)
        self.assertEqual(varlik.secenek(["--tur", "models"], "--tur"), "models")
        self.assertEqual(varlik.secenek([], "--tur", "models"), "models")
        with self.assertRaises(SystemExit):
            varlik.secenek(["--tur"], "--tur")

    def test_p2_32_5_uret_uses_context_managers_for_all_file_opens(self):
        import ast
        import shutil
        import tempfile
        import uret

        src = (REPO_ROOT / "data" / "beceriler" / "uretim" / "uret.py").read_text(encoding="utf-8")
        tree = ast.parse(src)
        with_open_nodes = set()
        for node in ast.walk(tree):
            if isinstance(node, ast.With):
                for item in node.items:
                    if isinstance(item.context_expr, ast.Call):
                        with_open_nodes.add(id(item.context_expr))
        bare_opens = []
        for fn in [n for n in ast.walk(tree) if isinstance(n, ast.FunctionDef)]:
            if fn.name == "sira_kilidi":
                continue  # intentionally returns open lock handle
            for node in ast.walk(fn):
                if (
                    isinstance(node, ast.Call)
                    and isinstance(node.func, ast.Name)
                    and node.func.id == "open"
                    and id(node) not in with_open_nodes
                ):
                    bare_opens.append((fn.name, node.lineno))
        self.assertEqual(bare_opens, [], f"Bare open() calls without with: {bare_opens}")
        td = tempfile.mkdtemp(prefix="p2_32_5_")
        try:
            p = os.path.join(td, "SESLER.md")
            with open(p, "w", encoding="utf-8") as f:
                f.write("| kahraman | ElevenLabs Harry | eleven:Harry |\n")
            rec = uret.sesler_kaydi(td)
            self.assertEqual(rec.get("kahraman"), "eleven:Harry")
            b64 = uret._b64_dosya(p)
            self.assertTrue(len(b64) > 0)
        finally:
            shutil.rmtree(td)

    def test_p2_32_6_iskelet_no_shell_true_and_checks_apt_get(self):
        import ast

        src = (REPO_ROOT / "data" / "beceriler" / "uretim" / "sablonlar" / "iskelet.py").read_text(encoding="utf-8")
        tree = ast.parse(src)
        apt_found = False
        for node in ast.walk(tree):
            if isinstance(node, ast.Call):
                for kw in node.keywords:
                    if kw.arg == "shell" and isinstance(kw.value, ast.Constant) and kw.value.value is True:
                        self.fail(f"Forbidden shell=True at line {node.lineno}")
                if (
                    isinstance(node.func, ast.Attribute)
                    and node.func.attr == "run"
                    and node.args
                    and isinstance(node.args[0], ast.List)
                    and node.args[0].elts
                    and isinstance(node.args[0].elts[0], ast.Constant)
                    and node.args[0].elts[0].value == "apt-get"
                ):
                    apt_found = True
                    check_kw = next((kw for kw in node.keywords if kw.arg == "check"), None)
                    self.assertIsNotNone(check_kw, "apt-get subprocess.run must pass check=True")
                    self.assertIs(check_kw.value.value, True)
        self.assertTrue(apt_found, "apt-get call with argv list not found")


if __name__ == "__main__":
    unittest.main()
