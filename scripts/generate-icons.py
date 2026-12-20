#!/usr/bin/env python3
"""Generate app icons and the monochrome macOS tray icon from the source assets.

Requires macOS sips. Generated files are checked in so Windows/macOS release builds
are reproducible without image libraries.
"""

import argparse
import pathlib
import struct
import subprocess
import tempfile


def icns_entry(kind: bytes, data: bytes) -> bytes:
    return kind + struct.pack(">I", len(data) + 8) + data


def main() -> None:
    root = pathlib.Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=pathlib.Path, default=root / "assets/githunk-icon.png")
    parser.add_argument("--tray-svg", type=pathlib.Path, default=root / "assets/githunk-tray.svg")
    parser.add_argument("--skip-tray-render", action="store_true", help="Skip rasterizing githunk-tray.svg via sips")
    parser.add_argument("--out-dir", type=pathlib.Path, default=root / "assets")
    args = parser.parse_args()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    # (ICNS type, pixel size). Retina types represent the same logical sizes.
    representations = [
        (b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128),
        (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024),
        (b"ic11", 32), (b"ic12", 64), (b"ic13", 128), (b"ic14", 256),
    ]
    with tempfile.TemporaryDirectory(prefix="githunk-icons-") as temporary:
        temporary = pathlib.Path(temporary)
        icns_entries = []
        for kind, size in representations:
            output = temporary / f"{kind.decode()}.png"
            subprocess.run(["sips", "-s", "format", "png", "-z", str(size), str(size), str(args.source), "--out", str(output)], check=True, stdout=subprocess.DEVNULL)
            icns_entries.append(icns_entry(kind, output.read_bytes()))
        payload = b"".join(icns_entries)
        (args.out_dir / "githunk.icns").write_bytes(b"icns" + struct.pack(">I", len(payload) + 8) + payload)

        ico_sizes = [16, 24, 32, 48, 64, 128, 256]
        images = []
        for size in ico_sizes:
            output = temporary / f"ico-{size}.png"
            subprocess.run(["sips", "-s", "format", "png", "-z", str(size), str(size), str(args.source), "--out", str(output)], check=True, stdout=subprocess.DEVNULL)
            images.append(output.read_bytes())
        header = struct.pack("<HHH", 0, 1, len(images))
        offset = 6 + 16 * len(images)
        entries, payloads = [], []
        for size, data in zip(ico_sizes, images):
            entries.append(struct.pack("<BBBBHHII", size if size < 256 else 0, size if size < 256 else 0, 0, 0, 1, 32, len(data), offset))
            payloads.append(data)
            offset += len(data)
        (args.out_dir / "githunk.ico").write_bytes(header + b"".join(entries) + b"".join(payloads))

        if not args.skip_tray_render:
            subprocess.run(
                ["sips", "-s", "format", "png", "-z", "1024", "1024", str(args.tray_svg), "--out", str(args.out_dir / "githunk-tray.png")],
                check=True,
                stdout=subprocess.DEVNULL,
            )
    print(f"wrote {args.out_dir / 'githunk.icns'}")
    print(f"wrote {args.out_dir / 'githunk.ico'}")
    if not args.skip_tray_render:
        print(f"wrote {args.out_dir / 'githunk-tray.png'}")


if __name__ == "__main__":
    main()
