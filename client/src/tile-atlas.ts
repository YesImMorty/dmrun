import { inflateBand } from './atlas-inflate.js';

// PNG onload may succeed even if a later IDAT cannot produce pixels.
const crcTable = Uint32Array.from({length:256}, (_, n) => {
  for (let i = 0; i < 8; i++) n = (n >>> 1) ^ ((n & 1) ? 0xedb88320 : 0);
  return n >>> 0;
});
function chunkCrc(bytes: Uint8Array, start: number, end: number): number {
  let crc = 0xffffffff;
  for (let i = start; i < end; i++) crc = (crc >>> 8) ^ crcTable[(crc ^ bytes[i]) & 255];
  return (~crc) >>> 0;
}

const PNG = 0x89504e47, IHDR = 0x49484452, IDAT = 0x49444154, IEND = 0x49454e44;
const bandCache = new Map<string, Uint8Array>();
const MAX_BAND_CACHE = 32 * 1024 * 1024;
let nextId = 0, resident = 0;
export const tileAtlases = new WeakMap<HTMLImageElement, TileAtlas>();

// The browser receives one ordinary PNG. Its independent, byte-aligned IDAT
// bands can also supply a GPU crop without decoding the complete image.
export class TileAtlas {
  private readonly id = ++nextId;
  private constructor(readonly wireBytes: Uint8Array<ArrayBuffer>, private png: Uint8Array<ArrayBuffer>,
      readonly width: number, readonly height: number, private rows: number, private spans: Uint8Array[]) {}

  static parse(bytes: Uint8Array<ArrayBuffer>): TileAtlas {
    if (bytes.byteLength < 64) throw new Error('Short DMI band index');
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
    if (view.getUint32(0) !== 0x44504e31 || view.getUint32(8) !== PNG
        || view.getUint32(12) !== 0x0d0a1a0a || view.getUint32(16) !== 13 || view.getUint32(20) !== IHDR
        || chunkCrc(bytes, 20, 37) !== view.getUint32(37))
      throw new Error('Invalid DMI band header');
    const rows = view.getUint32(4, true), width = view.getUint32(24), height = view.getUint32(28);
    if (!width || !height || width > 4096 || height > 4096 || rows !== 16 || bytes[32] !== 8 || bytes[33] !== 6
        || bytes[34] || bytes[35] || bytes[36]) throw new Error('Unsupported DMI band PNG');
    const spans: Uint8Array[] = [];
    let at = 41;
    while (at + 12 <= bytes.length) {
      const size = view.getUint32(at), tag = view.getUint32(at + 4);
      if (at + 12 + size > bytes.length) throw new Error('Truncated DMI band');
      if (chunkCrc(bytes, at + 4, at + 8 + size) !== view.getUint32(at + 8 + size)) throw new Error('Invalid DMI band CRC');
      if (tag === IEND) {
        if (size || at + 12 !== bytes.length || spans.length !== Math.ceil(height / rows)) break;
        return new TileAtlas(bytes, bytes.subarray(8), width, height, rows, spans);
      }
      if (tag !== IDAT || spans.length >= Math.ceil(height / rows)) break;
      const start = at + 8 + (spans.length === 0 ? 2 : 0);
      const end = at + 8 + size - (spans.length + 1 === Math.ceil(height / rows) ? 6 : 0);
      const rawLength = (width * 4 + 1) * Math.min(rows, height - spans.length * rows);
      if (end - start < 4 || end - start > rawLength + 1024 || view.getUint32(end - 4) !== 0x0000ffff) break;
      spans.push(bytes.subarray(start, end));
      at += size + 12;
    }
    throw new Error('Invalid DMI band table');
  }

  async image(): Promise<HTMLImageElement> {
    const url = URL.createObjectURL(new Blob([this.png], {type:'image/png'}));
    try {
      const img = new Image();
      await new Promise<void>((resolve, reject) => {
        img.onload = () => resolve();
        img.onerror = reject;
        img.src = url;
      });
      if (img.naturalWidth !== this.width || img.naturalHeight !== this.height) throw new Error('Invalid DMI band dimensions');
      tileAtlases.set(img, this);
      return img;
    } finally { URL.revokeObjectURL(url); }
  }

  private band(n: number): Uint8Array {
    const key = `${this.id}:${n}`;
    const cached = bandCache.get(key);
    if (cached) {
      bandCache.delete(key); bandCache.set(key, cached);
      return cached;
    }
    const stride = this.width * 4 + 1;
    const pixels = inflateBand(this.spans[n], stride * Math.min(this.rows, this.height - n * this.rows));
    for (let row = 0; row < pixels.length; row += stride)
      if (pixels[row] !== 0) throw new Error('Unsupported DMI row filter');
    while (resident + pixels.length > MAX_BAND_CACHE) {
      const [old, value] = bandCache.entries().next().value!;
      bandCache.delete(old); resident -= value.length;
    }
    resident += pixels.length; bandCache.set(key, pixels);
    return pixels;
  }

  pixelAt(x: number, y: number): Uint8Array {
    const band = Math.floor(y / this.rows), input = this.band(band);
    const start = (y % this.rows) * (this.width * 4 + 1) + 1 + x * 4;
    return input.subarray(start, start + 4);
  }

  pixelsFlipped(x: number, y: number, w: number, h: number): Uint8Array {
    const out = new Uint8Array(w * h * 4), stride = this.width * 4 + 1, rowBytes = w * 4;
    let dy = 0;
    while (dy < h) {
      const sy = y + dy, band = Math.floor(sy / this.rows), input = this.band(band);
      const count = Math.min(this.rows - sy % this.rows, h - dy);
      for (let row = 0; row < count; row++) {
        const start = (sy % this.rows + row) * stride + 1 + x * 4;
        out.set(input.subarray(start, start + rowBytes), (h - 1 - (dy + row)) * rowBytes);
      }
      dy += count;
    }
    return out;
  }

  canvas(x: number, y: number, w: number, h: number): HTMLCanvasElement {
    const image = new ImageData(w, h), stride = this.width * 4 + 1;
    let dy = 0;
    while (dy < h) {
      const sy = y + dy, band = Math.floor(sy / this.rows), input = this.band(band);
      const count = Math.min(this.rows - sy % this.rows, h - dy);
      for (let row = 0; row < count; row++) {
        const start = (sy % this.rows + row) * stride + 1 + x * 4;
        image.data.set(input.subarray(start, start + w * 4), (dy + row) * w * 4);
      }
      dy += count;
    }
    const canvas = cropCanvas(w,h);
    canvas.getContext('2d', {willReadFrequently: true})!.putImageData(image, 0, 0);
    return canvas;
  }
}

export function bandPixelAt(img: HTMLImageElement | HTMLCanvasElement, x: number, y: number): Uint8Array | undefined {
  if (typeof HTMLImageElement === 'undefined' || !(img instanceof HTMLImageElement) || !Number.isInteger(x) || !Number.isInteger(y)) return;
  const bands = tileAtlases.get(img);
  if (bands) {
    try { return bands.pixelAt(x, y); }
    catch { tileAtlases.delete(img); }
  }
}

export function bandPixelsFlipped(img: HTMLImageElement | HTMLCanvasElement, x: number, y: number,
    w: number, h: number): Uint8Array | undefined {
  if (!(img instanceof HTMLImageElement) || !Number.isInteger(x) || !Number.isInteger(y)
      || !Number.isInteger(w) || !Number.isInteger(h)) return;
  const bands = tileAtlases.get(img);
  if (bands) {
    try { return bands.pixelsFlipped(x, y, w, h); }
    catch { tileAtlases.delete(img); /* A valid native image can still draw an unsupported private band. */ }
  }
}

export function bandCanvas(img: HTMLImageElement | HTMLCanvasElement, x: number, y: number,
    w: number, h: number): HTMLCanvasElement | undefined {
  if (!(img instanceof HTMLImageElement) || !Number.isInteger(x) || !Number.isInteger(y)
      || !Number.isInteger(w) || !Number.isInteger(h)) return;
  const bands = tileAtlases.get(img);
  if (bands) {
    try { return bands.canvas(x,y,w,h); }
    catch { tileAtlases.delete(img); /* A valid native image can still draw an unsupported private band. */ }
  }
}

// The GPU uploader consumes a crop synchronously. Do not retain the canvas.
let scratch: HTMLCanvasElement | undefined;
export function cropCanvas(w:number, h:number): HTMLCanvasElement {
  const canvas = scratch ??= document.createElement('canvas');
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w; canvas.height = h;
  } else canvas.getContext('2d', {willReadFrequently:true})?.clearRect?.(0,0,w,h);
  return canvas;
}
