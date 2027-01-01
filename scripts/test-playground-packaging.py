#!/usr/bin/env python3
"""Unit tests for scripts/bundle-playground.py."""

from __future__ import annotations

import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT_PATH = Path(__file__).resolve().parent / "bundle-playground.py"
SPEC = importlib.util.spec_from_file_location("bundle_playground", SCRIPT_PATH)
assert SPEC and SPEC.loader
MOD = importlib.util.module_from_spec(SPEC)
sys.modules["bundle_playground"] = MOD
SPEC.loader.exec_module(MOD)


class BundlePlaygroundTests(unittest.TestCase):
    def test_short_hash_matches_sha256_prefix(self) -> None:
        self.assertEqual(MOD.short_hash(b"hello"), "2cf24dba5fb0")

    def test_package_playground_splits_wasm_and_rewrites_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            src = tmp / "src"
            wasm_out = tmp / "wasm_out"
            dist = tmp / "dist"
            src.mkdir()
            wasm_out.mkdir()

            (src / "index.html").write_text(
                f"<!doctype html><html><body>{MOD.BOOT_SCRIPT_TAG}</body></html>",
                encoding="utf-8",
            )
            (src / "boot.js").write_bytes(b"console.log('boot');")
            (src / "logo.svg").write_text("<svg></svg>", encoding="utf-8")
            (wasm_out / "githunk_web.js").write_bytes(b"export default function() {}")
            (wasm_out / "githunk_web_bg.wasm").write_bytes(bytes(range(25)))

            summary = MOD.package_playground(src, wasm_out, dist, chunk_size=10)

            self.assertTrue((dist / "logo.svg").is_file())

            self.assertEqual(summary["wasm_bytes"], 25)
            self.assertEqual(summary["chunk_count"], 3)
            self.assertFalse((dist / "pkg/githunk_web_bg.wasm").exists())
            self.assertFalse((dist / "pkg/githunk_web.js").exists())
            self.assertFalse((dist / "boot.js").exists())

            for idx in range(3):
                part = dist / "pkg" / f"githunk_web_bg.{summary['wasm_hash']}.part{idx}.wasm"
                self.assertTrue(part.is_file(), f"missing {part}")

            self.assertTrue((dist / "pkg" / f"githunk_web.{summary['js_hash']}.js").is_file())
            self.assertTrue((dist / f"boot.{summary['boot_hash']}.js").is_file())

            html = (dist / "index.html").read_text(encoding="utf-8")
            self.assertIn("window.__PLAYGROUND_ASSETS__ = ", html)
            self.assertIn(f"./pkg/githunk_web.{summary['js_hash']}.js", html)
            self.assertIn(f"./boot.{summary['boot_hash']}.js", html)
            marker = "window.__PLAYGROUND_ASSETS__ = "
            raw_json = html.split(marker, 1)[1].split(";</script>", 1)[0]
            manifest = json.loads(raw_json)
            self.assertEqual(manifest["wasmTotalBytes"], 25)
            self.assertEqual(len(manifest["wasmChunks"]), 3)

            headers = (dist / "_headers").read_text(encoding="utf-8")
            self.assertEqual(headers, MOD.HEADERS_CONTENT)


if __name__ == "__main__":
    unittest.main()
