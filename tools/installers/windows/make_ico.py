#!/usr/bin/env python3
"""Zero-dependency PNG-to-Windows-ICO converter for DMRun Client.

Converts an input PNG (such as native-client/assets/app-icon.png) into a crisp
multi-resolution Windows .ico containing 16, 32, 48, 64, 128, and 256 px frames.

Format choices (maximum compatibility with NSIS makensis, Explorer, Taskbar,
Shell32 shortcuts, and Add/Remove Programs on Windows 10/11):
- Frames <= 128 px: 32-bit BGRA DIB (BITMAPINFOHEADER + bottom-up BGRA + 1-bpp AND mask)
- 256 px frame: PNG-in-ICO (standard Vista+ format, bWidth=0, bHeight=0)
- Optional --png-only mode stores all frames as PNG-in-ICO.

Uses Pillow (LANCZOS) if installed; otherwise uses a built-in pure-Python PNG
decoder/encoder with premultiplied-alpha progressive box/area resampling (zero
external dependencies).
"""

from __future__ import annotations

import argparse
import os
import struct
import sys
import zlib
from pathlib import Path
from typing import Iterable, List, Tuple

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
DEFAULT_SIZES = (16, 32, 48, 64, 128, 256)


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


def decode_png_rgba(data: bytes) -> Tuple[int, int, bytearray]:
    """Decode a non-interlaced 8-bit PNG into (width, height, RGBA bytearray)."""
    if len(data) < 8 or data[:8] != PNG_SIGNATURE:
        raise ValueError("Input file is not a valid PNG (bad signature)")

    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    idat_parts: List[bytes] = []
    palette: bytes = b""
    trns: bytes = b""

    while pos + 8 <= len(data):
        length, chunk_type = struct.unpack(">I4s", data[pos : pos + 8])
        pos += 8
        chunk_data = data[pos : pos + length]
        pos += length + 4  # skip CRC
        if chunk_type == b"IHDR":
            width, height, bit_depth, color_type, comp, flt, interlace = struct.unpack(
                ">IIBBBBB", chunk_data
            )
            if comp != 0 or flt != 0:
                raise ValueError(f"Unsupported PNG compression/filter method: {comp}/{flt}")
            if interlace != 0:
                raise ValueError("Interlaced PNG is not supported by pure-Python decoder")
            if bit_depth != 8:
                raise ValueError(f"Unsupported PNG bit depth {bit_depth} (expected 8)")
        elif chunk_type == b"PLTE":
            palette = chunk_data
        elif chunk_type == b"tRNS":
            trns = chunk_data
        elif chunk_type == b"IDAT":
            idat_parts.append(chunk_data)
        elif chunk_type == b"IEND":
            break

    if width <= 0 or height <= 0:
        raise ValueError("Missing or invalid IHDR chunk")

    channels_map = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    if color_type not in channels_map:
        raise ValueError(f"Unsupported PNG color type: {color_type}")
    bpp = channels_map[color_type]
    stride = width * bpp

    raw = zlib.decompress(b"".join(idat_parts))
    expected = height * (1 + stride)
    if len(raw) < expected:
        raise ValueError(f"Truncated PNG image data: got {len(raw)}, expected {expected}")

    recon = bytearray(height * stride)
    prev_row = bytes(stride)
    raw_view = memoryview(raw)

    for y in range(height):
        row_start = y * (1 + stride)
        ftype = raw_view[row_start]
        src = raw_view[row_start + 1 : row_start + 1 + stride]
        dst_off = y * stride

        if ftype == 0:  # None
            recon[dst_off : dst_off + stride] = src
        elif ftype == 1:  # Sub
            row = bytearray(stride)
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                row[i] = (src[i] + left) & 0xFF
            recon[dst_off : dst_off + stride] = row
        elif ftype == 2:  # Up
            row = bytearray(stride)
            for i in range(stride):
                row[i] = (src[i] + prev_row[i]) & 0xFF
            recon[dst_off : dst_off + stride] = row
        elif ftype == 3:  # Average
            row = bytearray(stride)
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                up = prev_row[i]
                row[i] = (src[i] + ((left + up) >> 1)) & 0xFF
            recon[dst_off : dst_off + stride] = row
        elif ftype == 4:  # Paeth
            row = bytearray(stride)
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                up = prev_row[i]
                up_left = prev_row[i - bpp] if i >= bpp else 0
                row[i] = (src[i] + _paeth(left, up, up_left)) & 0xFF
            recon[dst_off : dst_off + stride] = row
        else:
            raise ValueError(f"Unknown PNG filter type {ftype} at row {y}")

        prev_row = recon[dst_off : dst_off + stride]

    if color_type == 6:
        return width, height, recon

    rgba = bytearray(width * height * 4)
    if color_type == 2:  # RGB
        for idx in range(width * height):
            s = idx * 3
            d = idx * 4
            rgba[d] = recon[s]
            rgba[d + 1] = recon[s + 1]
            rgba[d + 2] = recon[s + 2]
            rgba[d + 3] = 255
    elif color_type == 0:  # Grayscale
        for idx in range(width * height):
            g = recon[idx]
            d = idx * 4
            rgba[d] = g
            rgba[d + 1] = g
            rgba[d + 2] = g
            rgba[d + 3] = 255
    elif color_type == 4:  # GrayAlpha
        for idx in range(width * height):
            s = idx * 2
            d = idx * 4
            g = recon[s]
            rgba[d] = g
            rgba[d + 1] = g
            rgba[d + 2] = g
            rgba[d + 3] = recon[s + 1]
    elif color_type == 3:  # Indexed palette
        for idx in range(width * height):
            pi = recon[idx]
            d = idx * 4
            rgba[d] = palette[pi * 3]
            rgba[d + 1] = palette[pi * 3 + 1]
            rgba[d + 2] = palette[pi * 3 + 2]
            rgba[d + 3] = trns[pi] if pi < len(trns) else 255

    return width, height, rgba


def encode_png_rgba(width: int, height: int, rgba: bytes | bytearray) -> bytes:
    """Encode an 8-bit RGBA buffer into a valid PNG byte string."""

    def chunk(tag: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(tag)
        crc = zlib.crc32(payload, crc) & 0xFFFFFFFF
        return struct.pack(">I4s", len(payload), tag) + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    stride = width * 4
    # Use Sub filter (type 1) or None (type 0); Sub compresses smooth icons nicely
    raw = bytearray(height * (1 + stride))
    mv = memoryview(rgba)
    for y in range(height):
        src_off = y * stride
        dst_off = y * (1 + stride)
        raw[dst_off] = 0
        raw[dst_off + 1 : dst_off + 1 + stride] = mv[src_off : src_off + stride]
    compressed = zlib.compress(bytes(raw), level=9)
    return PNG_SIGNATURE + chunk(b"IHDR", ihdr) + chunk(b"IDAT", compressed) + chunk(b"IEND", b"")


def _halve_rgba_premul(w: int, h: int, src: bytearray) -> Tuple[int, int, bytearray]:
    """Fast 2x premultiplied-alpha box downscale (requires even w, h >= 2)."""
    nw, nh = w // 2, h // 2
    dst = bytearray(nw * nh * 4)
    row_stride = w * 4
    for y in range(nh):
        sy0 = (y * 2) * row_stride
        sy1 = sy0 + row_stride
        dy = y * nw * 4
        for x in range(nw):
            i00 = sy0 + x * 8
            i10 = i00 + 4
            i01 = sy1 + x * 8
            i11 = i01 + 4

            a00 = src[i00 + 3]
            a10 = src[i10 + 3]
            a01 = src[i01 + 3]
            a11 = src[i11 + 3]
            a_sum = a00 + a10 + a01 + a11
            doff = dy + x * 4
            if a_sum == 0:
                continue
            r_sum = src[i00] * a00 + src[i10] * a10 + src[i01] * a01 + src[i11] * a11
            g_sum = (
                src[i00 + 1] * a00
                + src[i10 + 1] * a10
                + src[i01 + 1] * a01
                + src[i11 + 1] * a11
            )
            b_sum = (
                src[i00 + 2] * a00
                + src[i10 + 2] * a10
                + src[i01 + 2] * a01
                + src[i11 + 2] * a11
            )
            dst[doff] = (r_sum + (a_sum >> 1)) // a_sum
            dst[doff + 1] = (g_sum + (a_sum >> 1)) // a_sum
            dst[doff + 2] = (b_sum + (a_sum >> 1)) // a_sum
            dst[doff + 3] = (a_sum + 2) >> 2
    return nw, nh, dst


def _area_resize_rgba_premul(
    sw: int, sh: int, src: bytearray, dw: int, dh: int
) -> bytearray:
    """Premultiplied-alpha exact fractional area-box resampler."""
    if sw == dw and sh == dh:
        return bytearray(src)

    # Progressively halve while >= 2x target for both speed and high quality.
    cw, ch, cur = sw, sh, src
    while cw >= dw * 2 and ch >= dh * 2 and (cw % 2 == 0) and (ch % 2 == 0):
        cw, ch, cur = _halve_rgba_premul(cw, ch, cur)
        if cw == dw and ch == dh:
            return cur

    # Exact fractional area box filter from (cw, ch) -> (dw, dh)
    dst = bytearray(dw * dh * 4)
    scale_x = cw / dw
    scale_y = ch / dh

    # Precompute horizontal source pixel coverage spans
    x_spans: List[List[Tuple[int, float]]] = []
    for dx in range(dw):
        x0 = dx * scale_x
        x1 = (dx + 1) * scale_x
        ix0 = int(x0)
        ix1 = min(cw - 1, int(x1 - 1e-9))
        spans: List[Tuple[int, float]] = []
        for sx in range(ix0, ix1 + 1):
            w_overlap = min(x1, sx + 1.0) - max(x0, float(sx))
            if w_overlap > 0.0:
                spans.append((sx * 4, w_overlap))
        x_spans.append(spans)

    row_stride = cw * 4
    for dy in range(dh):
        y0 = dy * scale_y
        y1 = (dy + 1) * scale_y
        iy0 = int(y0)
        iy1 = min(ch - 1, int(y1 - 1e-9))
        y_spans: List[Tuple[int, float]] = []
        for sy in range(iy0, iy1 + 1):
            h_overlap = min(y1, sy + 1.0) - max(y0, float(sy))
            if h_overlap > 0.0:
                y_spans.append((sy * row_stride, h_overlap))

        d_row = dy * dw * 4
        for dx, xs in enumerate(x_spans):
            total_w = 0.0
            a_acc = 0.0
            r_acc = 0.0
            g_acc = 0.0
            b_acc = 0.0
            for y_off, wy in y_spans:
                for x_off, wx in xs:
                    weight = wx * wy
                    total_w += weight
                    idx = y_off + x_off
                    a = cur[idx + 3]
                    if a:
                        aw = weight * a
                        a_acc += aw
                        r_acc += cur[idx] * aw
                        g_acc += cur[idx + 1] * aw
                        b_acc += cur[idx + 2] * aw
            doff = d_row + dx * 4
            if a_acc > 0.0 and total_w > 0.0:
                dst[doff] = min(255, int(r_acc / a_acc + 0.5))
                dst[doff + 1] = min(255, int(g_acc / a_acc + 0.5))
                dst[doff + 2] = min(255, int(b_acc / a_acc + 0.5))
                dst[doff + 3] = min(255, int(a_acc / total_w + 0.5))
    return dst


def encode_ico_dib_32(width: int, height: int, rgba: bytes | bytearray) -> bytes:
    """Encode a 32-bit BGRA ICO DIB entry (BITMAPINFOHEADER + XOR + 1-bpp AND mask)."""
    xor_size = width * height * 4
    and_row_stride = ((width + 31) // 32) * 4
    and_size = and_row_stride * height

    # BITMAPINFOHEADER (40 bytes): biHeight is doubled (XOR + AND masks)
    header = struct.pack(
        "<IIIHHIIIIII",
        40,  # biSize
        width,  # biWidth
        height * 2,  # biHeight
        1,  # biPlanes
        32,  # biBitCount
        0,  # biCompression (BI_RGB)
        xor_size + and_size,  # biSizeImage
        0,  # biXPelsPerMeter
        0,  # biYPelsPerMeter
        0,  # biClrUsed
        0,  # biClrImportant
    )

    xor_buf = bytearray(xor_size)
    and_buf = bytearray(and_size)

    for y in range(height):
        src_y = height - 1 - y  # bottom-up DIB scanline order
        src_row = src_y * width * 4
        dst_xor_row = y * width * 4
        dst_and_row = y * and_row_stride
        for x in range(width):
            s = src_row + x * 4
            d = dst_xor_row + x * 4
            r = rgba[s]
            g = rgba[s + 1]
            b = rgba[s + 2]
            a = rgba[s + 3]
            xor_buf[d] = b
            xor_buf[d + 1] = g
            xor_buf[d + 2] = r
            xor_buf[d + 3] = a
            if a == 0:
                and_buf[dst_and_row + (x >> 3)] |= 0x80 >> (x & 7)

    return header + bytes(xor_buf) + bytes(and_buf)


def build_ico_bytes(
    src_png: Path,
    sizes: Iterable[int] = DEFAULT_SIZES,
    png_only: bool = False,
) -> bytes:
    """Generate complete multi-resolution Windows .ico bytes from src_png."""
    ordered_sizes = sorted({int(s) for s in sizes})
    for s in ordered_sizes:
        if s < 1 or s > 256:
            raise ValueError(f"ICO size must be in 1..256, got {s}")

    frames: List[Tuple[int, bytes]] = []

    # Try Pillow first if available (faster C LANCZOS); otherwise use pure-Python path.
    pil_frames = _render_frames_with_pil(src_png, ordered_sizes, png_only)
    if pil_frames is not None:
        frames = pil_frames
    else:
        raw_png = src_png.read_bytes()
        sw, sh, src_rgba = decode_png_rgba(raw_png)

        # Build descending from largest to smallest using progressive halving cache
        # when power-of-two sizes are requested, keeping every frame razor sharp.
        cache: dict[Tuple[int, int], bytearray] = {(sw, sh): src_rgba}
        for s in reversed(ordered_sizes):
            # Pick smallest cached source >= s (preferring exact power-of-two multiples)
            best_key = (sw, sh)
            for cw, ch in sorted(cache.keys()):
                if cw >= s and ch >= s:
                    if cw % s == 0 and ch % s == 0:
                        best_key = (cw, ch)
                        break
                    if best_key == (sw, sh) or (cw < best_key[0] and ch < best_key[1]):
                        best_key = (cw, ch)
            bw, bh = best_key
            resized = _area_resize_rgba_premul(bw, bh, cache[best_key], s, s)
            cache[(s, s)] = resized

        for s in ordered_sizes:
            rgba = cache[(s, s)]
            if png_only or s >= 256:
                payload = encode_png_rgba(s, s, rgba)
            else:
                payload = encode_ico_dib_32(s, s, rgba)
            frames.append((s, payload))

    # Pack ICONDIR (6 bytes) + ICONDIRENTRY[N] (16 bytes each) + payloads
    count = len(frames)
    header = struct.pack("<HHH", 0, 1, count)
    entries = bytearray()
    offset = 6 + count * 16
    blobs: List[bytes] = []

    for size, payload in frames:
        b_dim = 0 if size == 256 else size
        entries.extend(
            struct.pack(
                "<BBBBHHII",
                b_dim,  # bWidth (0 = 256)
                b_dim,  # bHeight (0 = 256)
                0,  # bColorCount
                0,  # bReserved
                1,  # wPlanes
                32,  # wBitCount
                len(payload),  # dwBytesInRes
                offset,  # dwImageOffset
            )
        )
        blobs.append(payload)
        offset += len(payload)

    return header + bytes(entries) + b"".join(blobs)


def _render_frames_with_pil(
    src_png: Path, sizes: List[int], png_only: bool
) -> List[Tuple[int, bytes]] | None:
    try:
        from PIL import Image  # type: ignore
    except ImportError:
        return None

    resampling = getattr(getattr(Image, "Resampling", Image), "LANCZOS")
    with Image.open(src_png) as img:
        base = img.convert("RGBA")
        frames: List[Tuple[int, bytes]] = []
        for s in sizes:
            resized = base.resize((s, s), resampling)
            rgba = resized.tobytes("raw", "RGBA")
            if png_only or s >= 256:
                payload = encode_png_rgba(s, s, rgba)
            else:
                payload = encode_ico_dib_32(s, s, rgba)
            frames.append((s, payload))
        return frames


def verify_ico_bytes(ico: bytes, expected_sizes: Iterable[int] | None = None) -> List[Tuple[int, str, int]]:
    """Validate ICO binary structure and return [(size, kind, byte_len), ...]."""
    if len(ico) < 6:
        raise ValueError("ICO truncated before header")
    reserved, ico_type, count = struct.unpack("<HHH", ico[:6])
    if reserved != 0 or ico_type != 1 or count == 0:
        raise ValueError(f"Invalid ICONDIR header: reserved={reserved}, type={ico_type}, count={count}")

    info: List[Tuple[int, str, int]] = []
    for i in range(count):
        off = 6 + i * 16
        bw, bh, _, _, planes, bpp, byte_len, img_off = struct.unpack("<BBBBHHII", ico[off : off + 16])
        w = 256 if bw == 0 else bw
        h = 256 if bh == 0 else bh
        if w != h:
            raise ValueError(f"Non-square ICO frame #{i}: {w}x{h}")
        if img_off + byte_len > len(ico):
            raise ValueError(f"ICO frame #{i} ({w}px) out of bounds")
        blob = ico[img_off : img_off + byte_len]
        if blob.startswith(PNG_SIGNATURE):
            pw, ph = struct.unpack(">II", blob[16:24])
            if pw != w or ph != h:
                raise ValueError(f"PNG frame #{i} dimension mismatch: header={w}x{h} png={pw}x{ph}")
            kind = "PNG"
        else:
            bi_size, bi_w, bi_h, bi_planes, bi_bpp = struct.unpack("<IIIHH", blob[:16])
            if bi_size != 40 or bi_w != w or bi_h != h * 2 or bi_planes != 1 or bi_bpp != 32:
                raise ValueError(
                    f"DIB frame #{i} header mismatch: size={bi_size} {bi_w}x{bi_h} planes={bi_planes} bpp={bi_bpp}"
                )
            kind = "DIB32"
        if planes not in (0, 1) or bpp != 32:
            raise ValueError(f"Unexpected planes/bpp for frame #{i}: {planes}/{bpp}")
        info.append((w, kind, byte_len))

    if expected_sizes is not None:
        got = sorted(s for s, _, _ in info)
        want = sorted(int(s) for s in expected_sizes)
        if got != want:
            raise ValueError(f"ICO sizes mismatch: got {got}, expected {want}")
    return info


def main(argv: List[str] | None = None) -> int:
    repo_root = Path(__file__).resolve().parents[3]
    default_in = repo_root / "native-client" / "assets" / "app-icon.png"
    default_out = Path(__file__).resolve().parent / "dmrun-client.ico"

    parser = argparse.ArgumentParser(
        description="Convert a PNG into a multi-size Windows .ico (zero external deps)."
    )
    parser.add_argument("input", nargs="?", type=Path, default=default_in, help="Source PNG path")
    parser.add_argument("output", nargs="?", type=Path, default=default_out, help="Destination ICO path")
    parser.add_argument(
        "--sizes",
        default=",".join(str(s) for s in DEFAULT_SIZES),
        help="Comma-separated icon sizes in px (default: 16,32,48,64,128,256)",
    )
    parser.add_argument(
        "--png-only",
        action="store_true",
        help="Store all frames as PNG-in-ICO instead of DIB32 (<=128) + PNG (256)",
    )
    args = parser.parse_args(argv)

    sizes = [int(x.strip()) for x in args.sizes.split(",") if x.strip()]
    if not args.input.is_file():
        print(f"[make_ico] ERROR: input PNG not found: {args.input}", file=sys.stderr)
        return 1

    ico_bytes = build_ico_bytes(args.input, sizes=sizes, png_only=args.png_only)
    frames = verify_ico_bytes(ico_bytes, expected_sizes=sizes)

    args.output.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = args.output.with_suffix(args.output.suffix + f".tmp.{os.getpid()}")
    try:
        tmp_path.write_bytes(ico_bytes)
        tmp_path.replace(args.output)
    finally:
        if tmp_path.exists():
            tmp_path.unlink()

    summary = ", ".join(f"{sz}px:{kind}({blen}B)" for sz, kind, blen in frames)
    print(f"[make_ico] wrote {args.output} ({len(ico_bytes)} bytes) [{summary}]")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
