#!/usr/bin/env python3
"""Prepare content-addressed browser tile dictionaries for large DMIs, offline."""
import argparse
import zlib
import hashlib
import os
from pathlib import Path
import re
import struct
import tempfile

from PIL import Image


def pack(path):
    source = path.read_bytes()
    if not source.startswith(b'\x89PNG\r\n\x1a\n'):
        return
    offset = 8
    while offset + 12 <= len(source):
        size, tag = struct.unpack_from('>I4s', source, offset)
        # Unsupported color spaces, APNG and EXIF orientation go to Chromium.
        if tag not in (b'IHDR', b'IDAT', b'IEND', b'tRNS', b'PLTE', b'tEXt', b'zTXt', b'iTXt', b'pHYs', b'tIME', b'bKGD'):
            return
        offset += size + 12
    if offset != len(source):
        return
    with Image.open(path) as png:
        w, h = png.size
        if not (512**2 < w*h <= 4096**2) or w%32 or h%32 or source[24] > 8:
            return
        # A single draw should never expand an unbounded image. Plain PNG
        # callers lacking DMI frame dimensions use the browser's original path.
        description = png.info.get('Description', '')
        frame = [re.search(r'^\s*'+axis+r'\s*=\s*(\d+)\s*$', description, re.MULTILINE)
                 for axis in ('width', 'height')]
        if not all(frame) or any(not 1 <= int(value[1]) <= 128 for value in frame):
            return
        if png.mode != 'RGBA' or w > 4096 or h > 4096:
            return
        pixels = png.tobytes()
    def chunk(tag, data):
        return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
    rows = 16
    png = bytearray(b'\x89PNG\r\n\x1a\n')
    png.extend(chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)))
    stride = w * 4
    adler = 1
    for y in range(0, h, rows):
        raw = b''.join(b'\0' + pixels[i*stride:(i+1)*stride] for i in range(y, min(h, y+rows)))
        adler = zlib.adler32(raw, adler)
        codec = zlib.compressobj(6, wbits=-15)
        segment = (b'\x78\x9c' if y == 0 else b'') + codec.compress(raw) + codec.flush(zlib.Z_SYNC_FLUSH)
        if y + rows >= h:
            segment += b'\x03\x00' + struct.pack('>I', adler)
        png.extend(chunk(b'IDAT', segment))
    png.extend(chunk(b'IEND', b''))
    return source, b'DPN1' + struct.pack('<I', rows) + png


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--max-bytes', type=int, default=256 * 1024**2)
    parser.add_argument('directory', type=Path)
    parser.add_argument('files', type=Path, nargs='+')
    args = parser.parse_args()
    args.directory.mkdir(parents=True, exist_ok=True)
    total = sum(p.stat().st_size for p in args.directory.glob('*.tile'))
    for path in args.files:
        if path.stat().st_size > 1024**2:
            continue
        result = pack(path)
        if not result:
            continue
        source, packed = result
        framed = struct.pack('<I', len(packed)) + packed
        codec = zlib.compressobj(6, wbits=-15)
        span = codec.compress(framed) + codec.flush(zlib.Z_SYNC_FLUSH)
        encoded = struct.pack('<4sII', b'DTP1', len(framed), zlib.crc32(framed)) + span
        # A slightly larger member can spend savings from earlier members.
        # The server also checks the final wire size and expansion budget.
        if len(span) + 20 > len(source) * 1.05 or len(packed) > 4*1024**2:
            continue
        name = hashlib.sha256(source).hexdigest()
        output = args.directory / (name + '.tile')
        previous = output.stat().st_size if output.is_file() else 0
        if total + len(encoded) - previous > args.max_bytes:
            continue
        total += len(encoded) - previous
        with tempfile.NamedTemporaryFile(dir=args.directory, delete=False) as temp:
            temp.write(encoded)
        os.replace(temp.name, output)
        print(f'{name} {len(source)} {len(packed)} {len(encoded)} {path}', flush=True)


if __name__ == '__main__':
    main()
