#!/usr/bin/env python3
"""Build the macOS ICNS resource from icons/icon.png."""

from pathlib import Path
import struct
import subprocess

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "icons" / "icon.png"
ICONSET = ROOT / "icons" / "icon.iconset"
OUTPUT = ROOT / "icons" / "icon.icns"

SIZES = {
    "icon_16x16.png": ("icp4", 16),
    "icon_16x16@2x.png": ("icp5", 32),
    "icon_32x32.png": ("icp5", 32),
    "icon_32x32@2x.png": ("icp6", 64),
    "icon_128x128.png": ("ic07", 128),
    "icon_128x128@2x.png": ("ic08", 256),
    "icon_256x256.png": ("ic08", 256),
    "icon_256x256@2x.png": ("ic09", 512),
    "icon_512x512.png": ("ic09", 512),
    "icon_512x512@2x.png": ("ic10", 1024),
}

ICONSET.mkdir(parents=True, exist_ok=True)
chunks: dict[str, bytes] = {}
for name, (kind, size) in SIZES.items():
    destination = ICONSET / name
    subprocess.run(
        ["sips", "-z", str(size), str(size), str(SOURCE), "--out", str(destination)],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    if kind not in chunks:
        chunks[kind] = destination.read_bytes()

payload = bytearray()
for kind in ("icp4", "icp5", "icp6", "ic07", "ic08", "ic09", "ic10"):
    data = chunks[kind]
    payload.extend(kind.encode("ascii"))
    payload.extend(struct.pack(">I", len(data) + 8))
    payload.extend(data)

OUTPUT.write_bytes(b"icns" + struct.pack(">I", len(payload) + 8) + payload)
print(f"Built {OUTPUT}")
