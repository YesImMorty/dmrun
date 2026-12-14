#!/usr/bin/env python3
"""Exercise the offline game asset check on a disposable game directory."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / "tools/check-browser-assets.py"
PROFILE = ROOT / "ops/browser-assets.example.json"


class Assets(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.game = self.root / "game"
        self.record = self.root / "release.json"
        self.spec = self.root / "profile.json"
        self.profile = json.loads(PROFILE.read_bytes())
        self.spec.write_bytes(PROFILE.read_bytes())
        self.css = self.game / "tgui/packages/tgfont/dist/tgfont.css"
        self.font = self.css.with_suffix(".woff2")
        for name in self.profile["files"]:
            path = self.game / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"fixture")
        # These bytes stand in for the small portion of a header we inspect.
        # Browser decoding and actual glyphs are tested in the game copy.
        for css, fonts in self.profile["font_styles"].items():
            sheet = self.game / css
            sheet.parent.mkdir(parents=True, exist_ok=True)
            faces = []
            for alias, name in fonts.items():
                path = self.game / name
                path.parent.mkdir(parents=True, exist_ok=True)
                data = bytearray(64)
                if name.endswith(".woff2"):
                    data[:4] = b"wOF2"
                    data[11], data[13], data[23] = 64, 1, 10
                else:
                    data[1], data[5] = 1, 1
                path.write_bytes(data)
                faces.append(f"@font-face {{src: url('{alias}?t=123')}}")
            sheet.write_text("\n".join(faces), encoding="utf-8")

    def run_tool(self, *args, error=None):
        result = subprocess.run(
            [sys.executable, "-I", "-B", TOOL, self.game, "--spec", self.spec, *args],
            capture_output=True, text=True, timeout=10,
        )
        if error is None:
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("PASS 24 browser assets, 3 font stylesheets", result.stdout)
        else:
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn(error, result.stderr)
            self.assertNotIn("PASS", result.stdout)
        return result.stderr

    def test_record_and_compare_locally_generated_outputs(self):
        self.run_tool("--write-manifest", self.record)
        original = self.record.read_bytes()
        self.run_tool("--against", self.record)
        self.font.write_bytes(self.font.read_bytes()[:-1] + b"x")
        self.run_tool("--against", self.record, error="manifest mismatch: tgui/packages/tgfont/dist/tgfont.woff2")
        self.run_tool("--write-manifest", self.record, error="Browser asset check failed")
        self.assertEqual(self.record.read_bytes(), original)

    def test_missing_pair_reports_both_and_never_publishes(self):
        self.css.unlink()
        self.font.unlink()
        message = self.run_tool("--write-manifest", self.record, error="tgfont.css")
        self.assertIn("tgfont.woff2", message)
        self.assertFalse(self.record.exists())

    def test_fails_even_when_other_scripts_are_available(self):
        bundle = self.game / "tgui/public/tgui-panel.bundle.js"
        for payload in (b"", b"   ", b"\0", b"<!DOCTYPE html>", b"version https://git-lfs.github.com/spec/v1"):
            with self.subTest(payload=payload):
                bundle.write_bytes(payload)
                self.run_tool(error="tgui-panel.bundle.js")

    def test_font_headers_and_empty_directories(self):
        font = self.font.read_bytes()
        for payload in (b"wOF2", b"junk" + font[4:], font[:-1], font + b"x"):
            self.font.write_bytes(payload)
            self.run_tool(error="invalid WOFF2")
        self.font.write_bytes(font)
        ttf = self.game / "interface/fonts/Pixellari.ttf"
        ttf.write_bytes(b"\0\1\0\0\0\5")
        self.run_tool(error="invalid TrueType")
        ttf.unlink()
        ttf.mkdir()
        self.run_tool(error="regular file")

    def test_css_aliases_must_resolve_in_their_own_namespace(self):
        for value in ("", "../tgfont.woff2", "TGFont.woff2", "https://example.invalid/x.woff2",
                      "Pixellari.ttf", "tgfont.woff2') url('extra.ttf"):
            self.css.write_text("/* url(tgfont.woff2) */ @font-face {src:url('" + value + "')}")
            self.run_tool(error="tgfont.css")
        self.css.write_text("body {background: url(tgfont.woff2)}")
        self.run_tool(error="outside a font-face source")
        self.css.write_text('/* url(ignored) */ @font-face {src:URL("tgfont.woff2#v")}')
        self.run_tool()

    def test_links_are_not_packaged_resources(self):
        directory = self.css.parent
        other = self.root / "other"
        directory.rename(other)
        directory.symlink_to(other, target_is_directory=True)
        self.run_tool(error="linked path")
        directory.unlink()
        other.rename(directory)
        target = self.root / "outside"
        self.font.rename(target)
        self.font.symlink_to(target)
        self.run_tool(error="linked path")

    def test_path_and_manifest_validation(self):
        self.run_tool("--write-manifest", self.record)
        baseline = json.loads(self.record.read_bytes())
        for name in ("../outside", "/outside", "./file.css", r"C:\file", "a//b"):
            self.spec.write_text(json.dumps({"files": [name], "font_styles": {}}))
            self.run_tool(error="invalid relative")
        self.spec.write_text('{"files":[],"font_styles":{},"files":[]}')
        self.run_tool(error="duplicate key")
        self.spec.write_text('{"files":[],"font_styles":{}}')
        self.run_tool(error="empty browser asset")
        self.spec.write_bytes(PROFILE.read_bytes())
        self.record.write_text(json.dumps(dict(baseline, spec="0" * 64)))
        self.run_tool("--against", self.record, error="spec mismatch")
        baseline["files"]["extra"] = None
        self.record.write_text(json.dumps(baseline))
        self.run_tool("--against", self.record, error="manifest mismatch")
        self.record.write_text("{")
        self.run_tool("--against", self.record, error="Browser asset check failed")


if __name__ == "__main__":
    unittest.main()
