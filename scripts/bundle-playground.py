#!/usr/bin/env python3
"""Package GitHunk Playground static assets with content hashing and Wasm chunking.

Mirrors the Web OS (`jarven-apps`) packaging strategy so deployments stay well
under Cloudflare Workers Static Assets per-file size limits (25 MiB).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import sys
from pathlib import Path

DEFAULT_CHUNK_SIZE = 8 * 1024 * 1024
BOOT_SCRIPT_TAG = '<script type="module" src="./boot.js"></script>'
HEADERS_CONTENT = """\
/*
  X-Content-Type-Options: nosniff
  Referrer-Policy: strict-origin-when-cross-origin

/
  Cache-Control: no-cache, no-store, must-revalidate

/index.html
  Cache-Control: no-cache, no-store, must-revalidate

/boot.*.js
  Cache-Control: public, max-age=31536000, immutable

/logo.svg
  Cache-Control: public, max-age=86400

/pkg/*
  Cache-Control: public, max-age=31536000, immutable
"""


def short_hash(data: bytes) -> str:
    """Return the first 12 lowercase hex characters of SHA-256 digest."""
    return hashlib.sha256(data).hexdigest()[:12]


def package_playground(
    source_dir: Path,
    wasm_out_dir: Path,
    dist_dir: Path,
    chunk_size: int = DEFAULT_CHUNK_SIZE,
) -> dict[str, object]:
    if chunk_size <= 0:
        raise ValueError("chunk_size must be greater than zero")

    src_index = source_dir / "index.html"
    src_boot = source_dir / "boot.js"
    src_js = wasm_out_dir / "githunk_web.js"
    src_wasm = wasm_out_dir / "githunk_web_bg.wasm"

    for required in (src_index, src_boot, src_js, src_wasm):
        if not required.is_file():
            raise FileNotFoundError(f"missing required asset: {required}")

    if dist_dir.exists():
        shutil.rmtree(dist_dir)
    pkg_dir = dist_dir / "pkg"
    pkg_dir.mkdir(parents=True, exist_ok=True)

    # Copy static icon asset when present.
    src_logo = source_dir / "logo.svg"
    if src_logo.is_file():
        shutil.copy2(src_logo, dist_dir / "logo.svg")

    # Copy any extra wasm-bindgen outputs (e.g. snippets) while keeping top-level clean.
    for item in wasm_out_dir.iterdir():
        if item.name in ("githunk_web.js", "githunk_web_bg.wasm"):
            continue
        target = pkg_dir / item.name
        if item.is_dir():
            shutil.copytree(item, target)
        elif item.is_file():
            shutil.copy2(item, target)

    # 1. Split githunk_web_bg.wasm into content-hashed chunks.
    wasm_bytes = src_wasm.read_bytes()
    wasm_hash = short_hash(wasm_bytes)
    wasm_chunks: list[str] = []
    for idx, start in enumerate(range(0, len(wasm_bytes), chunk_size)):
        chunk = wasm_bytes[start : start + chunk_size]
        chunk_name = f"githunk_web_bg.{wasm_hash}.part{idx}.wasm"
        (pkg_dir / chunk_name).write_bytes(chunk)
        wasm_chunks.append(f"./pkg/{chunk_name}")

    # 2. Content-hash githunk_web.js and boot.js for immutable CDN caching.
    js_bytes = src_js.read_bytes()
    js_hash = short_hash(js_bytes)
    js_name = f"githunk_web.{js_hash}.js"
    (pkg_dir / js_name).write_bytes(js_bytes)

    boot_bytes = src_boot.read_bytes()
    boot_hash = short_hash(boot_bytes)
    boot_name = f"boot.{boot_hash}.js"
    (dist_dir / boot_name).write_bytes(boot_bytes)

    # 3. Inject asset manifest and hashed boot script into dist/index.html.
    manifest = {
        "js": f"./pkg/{js_name}",
        "wasmTotalBytes": len(wasm_bytes),
        "wasmChunks": wasm_chunks,
    }
    manifest_json = json.dumps(manifest, separators=(",", ":"))
    index_html = src_index.read_text(encoding="utf-8")
    if BOOT_SCRIPT_TAG not in index_html:
        raise ValueError(f"expected script tag not found in {src_index}")
    replacement = (
        f"<script>window.__PLAYGROUND_ASSETS__ = {manifest_json};</script>\n"
        f'    <script type="module" src="./{boot_name}"></script>'
    )
    (dist_dir / "index.html").write_text(
        index_html.replace(BOOT_SCRIPT_TAG, replacement, 1),
        encoding="utf-8",
    )

    # 4. Write Cloudflare Workers Static Assets cache headers.
    (dist_dir / "_headers").write_text(HEADERS_CONTENT, encoding="utf-8")

    summary = {
        "wasm_bytes": len(wasm_bytes),
        "chunk_count": len(wasm_chunks),
        "wasm_hash": wasm_hash,
        "js_hash": js_hash,
        "boot_hash": boot_hash,
    }
    mib = len(wasm_bytes) / (1024 * 1024)
    print(
        f"Packaged {mib:.2f} MiB Wasm into {len(wasm_chunks)} hashed chunks "
        f"(wasm={wasm_hash}, js={js_hash}, boot={boot_hash})"
    )
    return summary


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source-dir",
        type=Path,
        required=True,
        help="Directory containing playground index.html and boot.js",
    )
    parser.add_argument(
        "--wasm-out-dir",
        type=Path,
        required=True,
        help="Directory containing wasm-bindgen output (githunk_web.js / githunk_web_bg.wasm)",
    )
    parser.add_argument(
        "--dist-dir",
        type=Path,
        required=True,
        help="Output static assets directory",
    )
    parser.add_argument(
        "--chunk-size",
        type=int,
        default=DEFAULT_CHUNK_SIZE,
        help=f"Wasm chunk size in bytes (default: {DEFAULT_CHUNK_SIZE})",
    )
    args = parser.parse_args()
    package_playground(args.source_dir, args.wasm_out_dir, args.dist_dir, args.chunk_size)
    return 0


if __name__ == "__main__":
    sys.exit(main())
