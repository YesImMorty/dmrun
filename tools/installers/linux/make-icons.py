#!/usr/bin/env python3
"""Generate multi-size Freedesktop hicolor PNG icons from app-icon.png.

Uses ImageMagick (`magick`/`convert`) or Pillow when available for fastest
execution, and falls back to a pure Python 3 stdlib (zlib + struct) PNG
decoder/resizer/encoder with full PNG scanline filter & area-box downsampling
support so icon generation works on any minimal Linux system with zero extra
dependencies.

Usage:
  make-icons.py <source.png> <hicolor-root-dir> [--name dmrun-client] [--sizes 32,48,64,128,256]
"""

from __future__ import annotations

import argparse
import os
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path


DEFAULT_SIZES = (32, 48, 64, 128, 256)
PNG_SIG = b"\x89PNG\r\n\x1a\n"


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_png_rgba(path: Path) -> tuple[int, int, bytearray]:
    """Decode an 8-bit non-interlaced RGB/RGBA/Gray/GrayA PNG to RGBA bytes."""
    data = path.read_bytes()
    if data[:8] != PNG_SIG:
        raise ValueError(f"{path}: not a PNG file")

    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    idat_chunks: list[bytes] = []
    palette: bytes | None = None
    trns: bytes | None = None

    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, bit_depth, color_type, _comp, _filt, interlace = (
                struct.unpack(">IIBBBBB", chunk)
            )
        elif ctype == b"PLTE":
            palette = chunk
        elif ctype == b"tRNS":
            trns = chunk
        elif ctype == b"IDAT":
            idat_chunks.append(chunk)
        elif ctype == b"IEND":
            break

    if bit_depth != 8 or interlace != 0:
        raise ValueError(
            f"{path}: pure-Python fallback expects 8-bit non-interlaced PNG "
            f"(got bit_depth={bit_depth}, interlace={interlace})"
        )

    channels_map = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    if color_type not in channels_map:
        raise ValueError(f"{path}: unsupported PNG color type {color_type}")
    bpp = channels_map[color_type]
    stride = width * bpp

    raw = zlib.decompress(b"".join(idat_chunks))
    if len(raw) < height * (stride + 1):
        raise ValueError(f"{path}: truncated PNG image data")

    recon = bytearray(height * stride)
    in_off = 0
    for y in range(height):
        filt = raw[in_off]
        in_off += 1
        row_start = y * stride
        prev_start = (y - 1) * stride
        if filt == 0:
            recon[row_start : row_start + stride] = raw[in_off : in_off + stride]
        elif filt == 1:
            for x in range(stride):
                a = recon[row_start + x - bpp] if x >= bpp else 0
                recon[row_start + x] = (raw[in_off + x] + a) & 0xFF
        elif filt == 2:
            for x in range(stride):
                b = recon[prev_start + x] if y > 0 else 0
                recon[row_start + x] = (raw[in_off + x] + b) & 0xFF
        elif filt == 3:
            for x in range(stride):
                a = recon[row_start + x - bpp] if x >= bpp else 0
                b = recon[prev_start + x] if y > 0 else 0
                recon[row_start + x] = (raw[in_off + x] + ((a + b) >> 1)) & 0xFF
        elif filt == 4:
            for x in range(stride):
                a = recon[row_start + x - bpp] if x >= bpp else 0
                b = recon[prev_start + x] if y > 0 else 0
                c = recon[prev_start + x - bpp] if (x >= bpp and y > 0) else 0
                recon[row_start + x] = (raw[in_off + x] + _paeth(a, b, c)) & 0xFF
        else:
            raise ValueError(f"{path}: invalid PNG filter {filt}")
        in_off += stride

    if color_type == 6:
        return width, height, recon

    rgba = bytearray(width * height * 4)
    out = 0
    if color_type == 2:
        for i in range(0, len(recon), 3):
            rgba[out] = recon[i]
            rgba[out + 1] = recon[i + 1]
            rgba[out + 2] = recon[i + 2]
            rgba[out + 3] = 255
            out += 4
    elif color_type == 4:
        for i in range(0, len(recon), 2):
            v = recon[i]
            rgba[out] = v
            rgba[out + 1] = v
            rgba[out + 2] = v
            rgba[out + 3] = recon[i + 1]
            out += 4
    elif color_type == 0:
        for v in recon:
            rgba[out] = v
            rgba[out + 1] = v
            rgba[out + 2] = v
            rgba[out + 3] = 255
            out += 4
    elif color_type == 3:
        if palette is None:
            raise ValueError(f"{path}: indexed PNG missing PLTE")
        for idx in recon:
            pi = idx * 3
            rgba[out] = palette[pi]
            rgba[out + 1] = palette[pi + 1]
            rgba[out + 2] = palette[pi + 2]
            rgba[out + 3] = trns[idx] if (trns is not None and idx < len(trns)) else 255
            out += 4
    return width, height, rgba


def encode_png_rgba(width: int, height: int, rgba: bytes | bytearray) -> bytes:
    """Encode an 8-bit RGBA buffer as a standard non-interlaced PNG."""

    def make_chunk(ctype: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(ctype)
        crc = zlib.crc32(payload, crc) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    stride = width * 4
    raw = bytearray(height * (stride + 1))
    for y in range(height):
        raw[y * (stride + 1)] = 0  # Filter None
        src_off = y * stride
        dst_off = y * (stride + 1) + 1
        raw[dst_off : dst_off + stride] = rgba[src_off : src_off + stride]
    compressed = zlib.compress(bytes(raw), level=9)
    return (
        PNG_SIG
        + make_chunk(b"IHDR", ihdr)
        + make_chunk(b"IDAT", compressed)
        + make_chunk(b"IEND", b"")
    )


def downscale_box_rgba(
    src_w: int, src_h: int, rgba: bytearray, dst_w: int, dst_h: int
) -> bytearray:
    """Premultiplied-alpha box/area downscale for crisp icon edges."""
    if src_w == dst_w and src_h == dst_h:
        return bytearray(rgba)

    out = bytearray(dst_w * dst_h * 4)
    src_stride = src_w * 4

    # Precompute source pixel spans per destination coordinate.
    x_spans = []
    for dx in range(dst_w):
        x0 = (dx * src_w) // dst_w
        x1 = max(x0 + 1, ((dx + 1) * src_w) // dst_w)
        x_spans.append((x0, min(x1, src_w)))

    y_spans = []
    for dy in range(dst_h):
        y0 = (dy * src_h) // dst_h
        y1 = max(y0 + 1, ((dy + 1) * src_h) // dst_h)
        y_spans.append((y0, min(y1, src_h)))

    for dy, (y0, y1) in enumerate(y_spans):
        dst_row = dy * dst_w * 4
        for dx, (x0, x1) in enumerate(x_spans):
            r_sum = g_sum = b_sum = a_sum = 0
            count = 0
            for sy in range(y0, y1):
                row_off = sy * src_stride
                for sx in range(x0, x1):
                    p = row_off + sx * 4
                    a = rgba[p + 3]
                    r_sum += rgba[p] * a
                    g_sum += rgba[p + 1] * a
                    b_sum += rgba[p + 2] * a
                    a_sum += a
                    count += 1
            dp = dst_row + dx * 4
            avg_a = (a_sum + (count >> 1)) // count
            if a_sum > 0:
                out[dp] = min(255, (r_sum + (a_sum >> 1)) // a_sum)
                out[dp + 1] = min(255, (g_sum + (a_sum >> 1)) // a_sum)
                out[dp + 2] = min(255, (b_sum + (a_sum >> 1)) // a_sum)
                out[dp + 3] = min(255, avg_a)
            else:
                out[dp] = out[dp + 1] = out[dp + 2] = out[dp + 3] = 0
    return out


def find_imagemagick() -> list[str] | None:
    for candidate in ("magick", "convert"):
        found = shutil.which(candidate)
        if found:
            return [found]
    # Also check NixOS store when PATH does not expose ImageMagick directly.
    nix_store = Path("/nix/store")
    if nix_store.is_dir():
        for p in sorted(nix_store.glob("*-imagemagick-*/bin/magick"), reverse=True):
            if os.access(p, os.X_OK):
                return [str(p)]
    return None


def resize_with_pil(src: Path, targets: list[tuple[int, Path]]) -> bool:
    try:
        from PIL import Image  # type: ignore
    except Exception:
        return False
    resample = getattr(getattr(Image, "Resampling", Image), "LANCZOS", Image.BICUBIC)
    with Image.open(src) as img:
        rgba = img.convert("RGBA")
        for size, dst in targets:
            dst.parent.mkdir(parents=True, exist_ok=True)
            if rgba.size == (size, size):
                rgba.save(dst, format="PNG", optimize=True)
            else:
                rgba.resize((size, size), resample=resample).save(
                    dst, format="PNG", optimize=True
                )
    return True


def resize_with_imagemagick(src: Path, targets: list[tuple[int, Path]]) -> bool:
    cmd_base = find_imagemagick()
    if not cmd_base:
        return False
    for size, dst in targets:
        dst.parent.mkdir(parents=True, exist_ok=True)
        cmd = [
            *cmd_base,
            str(src),
            "-filter",
            "Lanczos",
            "-resize",
            f"{size}x{size}!",
            "-strip",
            f"PNG32:{dst}",
        ]
        res = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        if res.returncode != 0:
            return False
    return True


def resize_pure_python(src: Path, targets: list[tuple[int, Path]]) -> None:
    src_w, src_h, rgba = decode_png_rgba(src)
    # Generate largest to smallest so progressive halving stays fast and sharp.
    cur_w, cur_h, cur_rgba = src_w, src_h, rgba
    for size, dst in sorted(targets, key=lambda item: item[0], reverse=True):
        dst.parent.mkdir(parents=True, exist_ok=True)
        if size == src_w and size == src_h:
            shutil.copyfile(src, dst)
            continue
        # Step down from the nearest larger mip when exact power-of-2 reduction applies.
        w_in, h_in, buf_in = (
            (cur_w, cur_h, cur_rgba)
            if (cur_w >= size and cur_h >= size)
            else (src_w, src_h, rgba)
        )
        resized = downscale_box_rgba(w_in, h_in, buf_in, size, size)
        dst.write_bytes(encode_png_rgba(size, size, resized))
        if cur_w >= size and cur_h >= size:
            cur_w, cur_h, cur_rgba = size, size, resized


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate multi-size hicolor PNG icons.")
    parser.add_argument("source", type=Path, help="Source PNG icon (e.g. app-icon.png)")
    parser.add_argument("hicolor_dir", type=Path, help="Destination hicolor icon root")
    parser.add_argument("--name", default="dmrun-client", help="Icon basename without .png")
    parser.add_argument(
        "--sizes",
        default=",".join(str(s) for s in DEFAULT_SIZES),
        help="Comma-separated icon sizes (default: 32,48,64,128,256)",
    )
    parser.add_argument(
        "--include-original",
        action="store_true",
        help="Also copy original icon into 1024x1024/apps/<name>.png",
    )
    parser.add_argument(
        "--pure-python",
        action="store_true",
        help="Force pure-Python PNG resizer (for deterministic testing)",
    )
    args = parser.parse_args()

    src: Path = args.source
    if not src.is_file():
        print(f"error: source icon not found: {src}", file=sys.stderr)
        return 1

    sizes = sorted({int(s.strip()) for s in args.sizes.split(",") if s.strip()})
    targets = [
        (size, args.hicolor_dir / f"{size}x{size}" / "apps" / f"{args.name}.png")
        for size in sizes
    ]

    if not args.pure_python:
        if resize_with_pil(src, targets):
            backend = "pillow"
        elif resize_with_imagemagick(src, targets):
            backend = "imagemagick"
        else:
            resize_pure_python(src, targets)
            backend = "pure-python"
    else:
        resize_pure_python(src, targets)
        backend = "pure-python"

    if args.include_original:
        orig_dst = args.hicolor_dir / "1024x1024" / "apps" / f"{args.name}.png"
        orig_dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, orig_dst)

    for _, dst in targets:
        os.chmod(dst, 0o644)
    if args.include_original:
        os.chmod(args.hicolor_dir / "1024x1024" / "apps" / f"{args.name}.png", 0o644)

    print(f"[make-icons] backend={backend} generated={len(targets)} sizes={sizes}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
