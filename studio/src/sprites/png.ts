import type { Cell } from "../sheet.ts";

const HEAD = [137, 80, 78, 71, 13, 10, 26, 10];
const CHANNELS: Record<number, number> = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
const DEPTHS: Record<number, readonly number[]> = { 0: [1, 2, 4, 8, 16], 2: [8, 16], 3: [1, 2, 4, 8], 4: [8, 16], 6: [8, 16] };
// Each pass of an interlaced picture: first column and row, then the steps
const PASSES = [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]];

export const canPack = () => typeof CompressionStream === "function" && typeof DecompressionStream === "function";

// A canvas multiplies color by alpha, so it cannot return half transparent pixels as they were stored
export async function readPng(bytes: Uint8Array): Promise<Cell> {
  if (!HEAD.every((byte, i) => bytes[i] === byte)) throw Error("Not a PNG");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const packed: Uint8Array[] = [];
  let head: Uint8Array | undefined, colors: Uint8Array | undefined, clear: Uint8Array | undefined;
  for (let at = 8; at + 12 <= bytes.length;) {
    const size = view.getUint32(at);
    if (at + 12 + size > bytes.length) throw Error("Damaged PNG");
    const name = String.fromCharCode(...bytes.subarray(at + 4, at + 8)), body = bytes.subarray(at + 8, at + 8 + size);
    if (name === "IHDR") head = body;
    else if (name === "PLTE") colors = body;
    else if (name === "tRNS") clear = body;
    else if (name === "IDAT") packed.push(body);
    else if (name === "IEND") break;
    at += size + 12;
  }
  if (!head || head.length < 13 || !packed.length) throw Error("Damaged PNG");
  const headView = new DataView(head.buffer, head.byteOffset, head.byteLength);
  const width = headView.getUint32(0), height = headView.getUint32(4);
  const [depth, kind, compression, filterMethod, interlaced] = head.subarray(8);
  if (
    !width || !height || !(kind in CHANNELS) || !DEPTHS[kind].includes(depth) ||
    compression !== 0 || filterMethod !== 0 || interlaced > 1
  ) throw Error("Damaged PNG");
  const raw = await pipe(packed, new DecompressionStream("deflate"));
  const data = new Uint8ClampedArray(width * height * 4), bits = depth * CHANNELS[kind];
  const write = pixelWriter(data, depth, kind, colors, clear);
  let from = 0;
  for (const [x0, y0, dx, dy] of interlaced ? PASSES : [[0, 0, 1, 1]]) {
    const w = Math.ceil((width - x0) / dx), h = Math.ceil((height - y0) / dy);
    if (w <= 0 || h <= 0) continue;
    const row = Math.ceil(w * bits / 8);
    if (from + h * (row + 1) > raw.length) throw Error("Damaged PNG");
    unfilter(raw, from, row, h, Math.max(1, bits >> 3));
    for (let y = 0; y < h; y++) {
      const line = raw.subarray(from + 1, from + 1 + row), to = (y0 + y * dy) * width;
      for (let x = 0; x < w; x++) write(line, x, (to + x0 + x * dx) * 4);
      from += row + 1;
    }
  }
  return { width, height, data };
}

export async function writePng({ width, height, data }: Cell, description?: string): Promise<Uint8Array<ArrayBuffer>> {
  const head = new Uint8Array(13), view = new DataView(head.buffer);
  view.setUint32(0, width);
  view.setUint32(4, height);
  head.set([8, 6], 8);
  const parts = [new Uint8Array(HEAD), chunk("IHDR", head)];
  if (description !== undefined) {
    const text = await pipe([new TextEncoder().encode(description)], new CompressionStream("deflate"));
    parts.push(chunk("zTXt", join([new TextEncoder().encode("Description\0\0"), text])));
  }
  parts.push(chunk("IDAT", await pipe([filtered(width, height, data)], new CompressionStream("deflate"))), chunk("IEND", new Uint8Array()));
  return join(parts);
}

export function toBase64(bytes: Uint8Array): string {
  let text = "";
  for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  return btoa(text);
}

function pixelWriter(data: Uint8ClampedArray, depth: number, kind: number, colors?: Uint8Array, clear?: Uint8Array) {
  const wide = depth === 16 ? 2 : 1, channels = CHANNELS[kind], scale = depth < 8 ? 255 / ((1 << depth) - 1) : 1;
  const key = clear && (kind === 0 || kind === 2) ? [0, 2, 4].slice(0, channels).map((at) => clear[at] << 8 | clear[at + 1]) : undefined;
  const small = (line: Uint8Array, x: number) => line[x * depth >> 3] >> 8 - depth - x * depth % 8 & (1 << depth) - 1;
  const full = (line: Uint8Array, at: number) => wide === 2 ? line[at] << 8 | line[at + 1] : line[at];
  return (line: Uint8Array, x: number, to: number) => {
    if (kind === 3) {
      const index = depth < 8 ? small(line, x) : line[x];
      for (let i = 0; i < 3; i++) data[to + i] = colors?.[index * 3 + i] ?? 0;
      data[to + 3] = clear?.[index] ?? 255;
      return;
    }
    const at = x * channels * wide, gray = channels < 3;
    if (depth < 8) data[to] = data[to + 1] = data[to + 2] = small(line, x) * scale;
    else for (let i = 0; i < 3; i++) data[to + i] = line[at + (gray ? 0 : i * wide)];
    const hidden = key?.every((value, i) => value === (depth < 8 ? small(line, x) : full(line, at + i * wide)));
    data[to + 3] = kind & 4 ? line[at + (channels - 1) * wide] : hidden ? 0 : 255;
  };
}

function unfilter(raw: Uint8Array, start: number, row: number, height: number, step: number) {
  for (let y = 0; y < height; y++) {
    const at = start + y * (row + 1), filter = raw[at];
    if (filter > 4) throw Error("Damaged PNG");
    if (!filter) continue;
    for (let i = 1; i <= row; i++) {
      const left = i > step ? raw[at + i - step] : 0, up = y ? raw[at + i - row - 1] : 0, corner = y && i > step ? raw[at + i - row - 1 - step] : 0;
      raw[at + i] += filter === 1 ? left : filter === 2 ? up : filter === 3 ? left + up >> 1 : nearest(left, up, corner);
    }
  }
}

function nearest(left: number, up: number, corner: number) {
  const guess = left + up - corner, a = Math.abs(guess - left), b = Math.abs(guess - up), c = Math.abs(guess - corner);
  return a <= b && a <= c ? left : b <= c ? up : corner;
}

// Every row takes the filter that leaves the smallest numbers, large sheets have to fit into one request
function filtered(width: number, height: number, data: Uint8ClampedArray) {
  const row = width * 4, out = new Uint8Array((row + 1) * height);
  const size = (value: number) => value < 128 ? value : 256 - value;
  for (let y = 0; y < height; y++) {
    const from = y * row, sums = [0, 0, 0];
    for (let i = 0; i < row; i++) {
      const value = data[from + i];
      sums[0] += size(value);
      sums[1] += size(value - (i > 3 ? data[from + i - 4] : 0) & 255);
      sums[2] += size(value - (y ? data[from + i - row] : 0) & 255);
    }
    const filter = sums.indexOf(Math.min(...sums)), to = y * (row + 1);
    out[to] = filter;
    for (let i = 0; i < row; i++) {
      out[to + 1 + i] = data[from + i] - (filter === 1 ? i > 3 ? data[from + i - 4] : 0 : filter === 2 && y ? data[from + i - row] : 0);
    }
  }
  return out;
}

async function pipe(parts: Uint8Array[], stream: CompressionStream | DecompressionStream) {
  return new Uint8Array(await new Response(new Blob(parts as BlobPart[]).stream().pipeThrough(stream)).arrayBuffer());
}

function join(parts: Uint8Array[]) {
  const all = new Uint8Array(parts.reduce((size, part) => size + part.length, 0));
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

function chunk(name: string, body: Uint8Array) {
  const all = new Uint8Array(body.length + 12), view = new DataView(all.buffer);
  view.setUint32(0, body.length);
  for (let i = 0; i < 4; i++) all[4 + i] = name.charCodeAt(i);
  all.set(body, 8);
  view.setUint32(body.length + 8, checksum(all.subarray(4, body.length + 8)));
  return all;
}

const TABLE = Uint32Array.from({ length: 256 }, (_, i) => {
  for (let bit = 0; bit < 8; bit++) i = i & 1 ? 0xedb88320 ^ i >>> 1 : i >>> 1;
  return i;
});

function checksum(bytes: Uint8Array) {
  let sum = -1;
  for (const byte of bytes) sum = TABLE[(sum ^ byte) & 255] ^ sum >>> 8;
  return (sum ^ -1) >>> 0;
}
