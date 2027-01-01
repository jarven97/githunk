#!/usr/bin/env python3
"""Write GitHunk's updater manifest and checksums for packaged release assets.

Asset contract (all eight keys are required):
  macos-aarch64 / macos-x86_64         -> ZIP fallback
  macos-aarch64-dmg / macos-x86_64-dmg -> preferred macOS disk image
  windows-x86_64 / windows-aarch64     -> NSIS setup.exe
  linux-x86_64 / linux-aarch64         -> Linux desktop tar.gz
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import pathlib
import re
import sys

PACKAGE = re.compile(
    r"^GitHunk-{version}-"
    r"(?P<platform>macos-(?:aarch64|x86_64)|windows-(?:x86_64|aarch64)|linux-(?:x86_64|aarch64))"
    r"(?P<suffix>-setup|-dmg)?\.(?P<ext>zip|exe|dmg|tar\.gz)$"
)
EXPECTED_KEYS = {
    "macos-aarch64", "macos-aarch64-dmg",
    "macos-x86_64", "macos-x86_64-dmg",
    "windows-x86_64", "windows-aarch64",
    "linux-x86_64", "linux-aarch64",
}


def asset_key(name: str, pattern: re.Pattern[str]) -> str | None:
    match = pattern.match(name)
    if match is None:
        return None
    platform = match["platform"]
    suffix, extension = match["suffix"], match["ext"]
    if platform.startswith("macos-"):
        if suffix == "-dmg" or extension == "dmg":
            return f"{platform}-dmg"
        return platform if extension == "zip" and suffix is None else None
    if platform.startswith("linux-"):
        return platform if suffix is None and extension == "tar.gz" else None
    return platform if suffix == "-setup" and extension == "exe" else None


def sha256(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dir", required=True, type=pathlib.Path)
    parser.add_argument("--version", required=True)
    parser.add_argument("--repo", required=True, help="GitHub owner/repository")
    parser.add_argument("--tag")
    parser.add_argument("--notes-file", type=pathlib.Path)
    parser.add_argument("--base-url", help="Override download URL, e.g. for a local test server")
    args = parser.parse_args()
    tag = args.tag or f"v{args.version}"
    base_url = (args.base_url or f"https://github.com/{args.repo}/releases/download/{tag}").rstrip("/")
    notes = args.notes_file.read_text(encoding="utf-8").strip() if args.notes_file else ""
    pattern = re.compile(PACKAGE.pattern.format(version=re.escape(args.version)))
    files = sorted(
        path for path in args.dir.iterdir()
        if path.is_file() and path.name not in ("latest.json", "SHA256SUMS.txt")
    )
    assets: dict[str, dict[str, object]] = {}
    for path in files:
        key = asset_key(path.name, pattern)
        if key is None:
            continue
        if key in assets:
            print(f"error: duplicate updater asset key {key}: {assets[key]['url']} and {path.name}", file=sys.stderr)
            return 1
        assets[key] = {"url": f"{base_url}/{path.name}", "sha256": sha256(path), "size": path.stat().st_size}
    missing = EXPECTED_KEYS - assets.keys()
    if missing:
        print(f"error: missing release asset keys: {', '.join(sorted(missing))}", file=sys.stderr)
        return 1
    empty = [path.name for path in files if path.stat().st_size == 0]
    if empty:
        print(f"error: empty release files: {', '.join(empty)}", file=sys.stderr)
        return 1

    manifest = {
        "version": args.version,
        "notes": notes,
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "assets": dict(sorted(assets.items())),
    }
    manifest_path = args.dir / "latest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    sums = [f"{sha256(path)}  {path.name}" for path in files + [manifest_path]]
    (args.dir / "SHA256SUMS.txt").write_text("\n".join(sums) + "\n", encoding="utf-8")
    for key, asset in manifest["assets"].items():
        print(f"{key}: {asset['url']} ({asset['size']} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
