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
import xml.etree.ElementTree as ElementTree
import zlib


def icns_entry(kind: bytes, data: bytes) -> bytes:
    return kind + struct.pack(">I", len(data) + 8) + data


def monochrome_tray_svg(source: pathlib.Path) -> bytes:
    tree = ElementTree.parse(source)
    root = tree.getroot()
    namespace = "{http://www.w3.org/2000/svg}"

    def prune_excluded(parent: ElementTree.Element) -> None:
        for child in list(parent):
            if (
                child.get("data-tray-exclude") == "true"
                or child.tag == f"{namespace}defs"
                or (
                    child.tag == f"{namespace}rect"
                    and child.get("width") == "1024"
                    and child.get("height") == "1024"
                )
            ):
                parent.remove(child)
            else:
                prune_excluded(child)

    prune_excluded(root)
    for element in root.iter():
        element.attrib.pop("filter", None)
        for attribute in ("fill", "stroke"):
            value = element.get(attribute)
            if value and value != "none":
                element.set(attribute, "#000000")
        if element.tag in (f"{namespace}line", f"{namespace}path") and element.get("stroke-width"):
            element.set("stroke-width", "116")
        if element.tag == f"{namespace}circle":
            r = element.get("r")
            if r == "38":
                element.set("r", "58")
            elif r == "50":
                element.set("r", "74")
    ElementTree.register_namespace("", "http://www.w3.org/2000/svg")
    return ElementTree.tostring(root, encoding="utf-8", xml_declaration=True)


def main() -> None:
    root = pathlib.Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=pathlib.Path, default=root / "assets/githunk-icon.png")
    parser.add_argument("--svg-source", type=pathlib.Path, default=root / "assets/githunk-icon.svg")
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

        tray_svg = temporary / "githunk-tray.svg"
        tray_svg.write_bytes(monochrome_tray_svg(args.svg_source))
        subprocess.run(
            ["sips", "-s", "format", "png", "-z", "1024", "1024", str(tray_svg), "--out", str(args.out_dir / "githunk-tray.png")],
            check=True,
            stdout=subprocess.DEVNULL,
        )
    print(f"wrote {args.out_dir / 'githunk.icns'}")
    print(f"wrote {args.out_dir / 'githunk.ico'}")
    print(f"wrote {args.out_dir / 'githunk-tray.png'}")


if __name__ == "__main__":
    main()
