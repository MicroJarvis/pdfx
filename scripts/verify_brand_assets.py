#!/usr/bin/env python3
"""Dependency-free PNG geometry checks for the PDFX brand assets."""
from __future__ import annotations

import json
import struct
import sys
import zlib
from pathlib import Path


def read_rgba(path: Path):
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise AssertionError(f"{path}: not a PNG")
    pos = 8
    width = height = color_type = bit_depth = None
    payload = bytearray()
    while pos < len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        kind = data[pos + 4:pos + 8]
        chunk = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            payload.extend(chunk)
        elif kind == b"IEND":
            break
    if (bit_depth, color_type) != (8, 6):
        raise AssertionError(f"{path}: expected 8-bit RGBA, got bit depth {bit_depth}, color type {color_type}")
    raw = zlib.decompress(payload)
    stride = width * 4
    rows = []
    previous = bytearray(stride)
    offset = 0
    for _ in range(height):
        filter_type = raw[offset]
        offset += 1
        current = bytearray(raw[offset:offset + stride])
        offset += stride
        for i in range(stride):
            left = current[i - 4] if i >= 4 else 0
            up = previous[i]
            up_left = previous[i - 4] if i >= 4 else 0
            if filter_type == 1:
                current[i] = (current[i] + left) & 255
            elif filter_type == 2:
                current[i] = (current[i] + up) & 255
            elif filter_type == 3:
                current[i] = (current[i] + ((left + up) // 2)) & 255
            elif filter_type == 4:
                estimate = left + up - up_left
                pa, pb, pc = abs(estimate - left), abs(estimate - up), abs(estimate - up_left)
                predictor = left if pa <= pb and pa <= pc else up if pb <= pc else up_left
                current[i] = (current[i] + predictor) & 255
            elif filter_type != 0:
                raise AssertionError(f"{path}: unsupported PNG filter {filter_type}")
        rows.append(current)
        previous = current
    pixels = [tuple(row[i:i + 4]) for row in rows for i in range(0, stride, 4)]
    return width, height, pixels


def verify(path: Path, expected_size: tuple[int, int], expected_bbox: tuple[int, int, int, int], min_margin: int, subject_threshold: int):
    width, height, pixels = read_rgba(path)
    assert (width, height) == expected_size, (path, width, height)
    corners = [pixels[0], pixels[width - 1], pixels[(height - 1) * width], pixels[-1]]
    assert all(pixel[3] == 0 for pixel in corners), f"{path}: corners must be transparent"
    center = pixels[(height // 2) * width + width // 2]
    assert center[3] >= 250, f"{path}: center must be opaque, got alpha {center[3]}"
    opaque = [(x, y) for y in range(height) for x in range(width) if pixels[y * width + x][3] >= subject_threshold]
    bbox = (min(x for x, _ in opaque), min(y for _, y in opaque), max(x for x, _ in opaque), max(y for _, y in opaque))
    assert bbox == expected_bbox, f"{path}: opaque subject bbox {bbox}, expected {expected_bbox}"
    margins = (bbox[0], bbox[1], width - 1 - bbox[2], height - 1 - bbox[3])
    assert min(margins) >= min_margin, f"{path}: transparent safety margin {margins} < {min_margin}"
    return {"path": path.as_posix(), "size": [width, height], "mode": "RGBA", "corners_alpha": [p[3] for p in corners], "center_alpha": center[3], "opaque_bbox": list(bbox), "transparent_margin": list(margins)}


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    results = [
        verify(root / "src-tauri/icons/icon.png", (1024, 1024), (100, 100, 923, 923), 100, 64),
        verify(root / "public/pdfx-brand-mark.png", (128, 128), (4, 4, 123, 123), 4, 1),
    ]
    for result in results:
        result["path"] = str(Path(result["path"]).relative_to(root))
    print(json.dumps({"assets": results}, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
