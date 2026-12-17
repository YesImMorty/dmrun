/** BYOND color matrices are row-major, with one row per input channel and
 * a final constant row. Values in string rows are normalized to 0..1. */
export type Color = string | (number | string | null)[];
export type Matrix = number[];

const COLOR_IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0];
const stringMatrixCache = new Map<string, Matrix | null>();
const arrayMatrixCache = new WeakMap<readonly (number | string | null)[], Matrix | null>();

function parseHexColor(value: string): number[] | null {
  let hex = value.startsWith('#') ? value.slice(1) : value;
  if (!/^(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(hex)) return null;
  if (hex.length <= 4) hex = [...hex].map(c => c + c).join('');
  const out: number[] = [];
  for (let i = 0; i < hex.length; i += 2) out.push(parseInt(hex.slice(i, i + 2), 16) / 255);
  return out;
}

export function colorMatrix(color: Color): Matrix | null {
  if (typeof color === 'string') {
    const cached = stringMatrixCache.get(color);
    if (cached !== undefined) return cached;
    const rgba = parseHexColor(color);
    let m: Matrix | null = null;
    if (rgba) {
      m = COLOR_IDENTITY.slice();
      for (let i = 0; i < rgba.length; i++) m[i * 4 + i] = rgba[i];
    }
    if (stringMatrixCache.size >= 4096) stringMatrixCache.clear();
    stringMatrixCache.set(color, m);
    return m;
  }
  const cachedArr = arrayMatrixCache.get(color);
  if (cachedArr !== undefined) return cachedArr;
  let result: Matrix | null = null;
  const m = COLOR_IDENTITY.slice();
  if (color.every(v => typeof v === 'number')) {
    const n = color.length;
    if (n >= 9 && n <= 12) {
      for (let i = 0; i < n; i++) m[(i < 9 ? Math.floor(i / 3) : 4) * 4 + i % 3] = color[i] as number;
      result = m;
    } else if (n >= 16 && n <= 20) {
      for (let i = 0; i < n; i++) m[i] = color[i] as number;
      result = m;
    }
  } else if (color.length >= 3 && color.length <= 5) {
    let valid = true;
    for (let row = 0; row < color.length; row++) {
      const v = color[row];
      if (v === null) continue;
      if (typeof v !== 'string') { valid = false; break; }
      const rgba = parseHexColor(v);
      if (!rgba) { valid = false; break; }
      for (let col = 0; col < 4; col++) m[row * 4 + col] = rgba[col] ?? 0;
    }
    if (valid) result = m;
  }
  arrayMatrixCache.set(color, result);
  return result;
}

export function applyColorMatrix(data: Uint8ClampedArray, m: Matrix, space = 0, preserveTransparent = false): void {
  transformPixels(data, m, space);
  if (!preserveTransparent) {
    for (let i = 0; i < data.length; i += 4)
      if (!data[i + 3]) data[i] = data[i + 1] = data[i + 2] = 0;
  }
}

function transformPixels(data: Uint8ClampedArray, m: Matrix, space: number): void {
  if (space) {
    applyColorMatrixSpace(data, m, space);
    return;
  }
  // If every input contributes at least 255 to every output, any nonzero
  // input saturates the whole pixel. This includes alpha-strengthening masks.
  if (m[16] === 0 && m[17] === 0 && m[18] === 0 && m[19] === 0 && m.slice(0, 16).every(value => value >= 255)) {
    for (let i = 0; i < data.length; i += 4) {
      const value = (data[i] | data[i + 1] | data[i + 2] | data[i + 3]) ? 255 : 0;
      data[i] = value; data[i + 1] = value; data[i + 2] = value; data[i + 3] = value;
    }
    return;
  }
  // Most plane color filters independently scale and offset each channel
  // (including tg's two lighting cutoffs). Avoid the general 4x4 product.
  if (m[1] === 0 && m[2] === 0 && m[3] === 0 &&
      m[4] === 0 && m[6] === 0 && m[7] === 0 &&
      m[8] === 0 && m[9] === 0 && m[11] === 0 &&
      m[12] === 0 && m[13] === 0 && m[14] === 0) {
    const r = m[0], g = m[5], b = m[10], a = m[15];
    const ro = 255 * m[16], go = 255 * m[17], bo = 255 * m[18], ao = 255 * m[19];
    for (let i = 0; i < data.length; i += 4) {
      data[i] = data[i] * r + ro;
      data[i + 1] = data[i + 1] * g + go;
      data[i + 2] = data[i + 2] * b + bo;
      data[i + 3] = data[i + 3] * a + ao;
    }
    return;
  }
  const [rr, rg, rb, ra, gr, gg, gb, ga, br, bg, bb, ba, ar, ag, ab, aa, cr, cg, cb, ca] = m;
  // A grayscale or mask matrix may produce the same value in all three
  // color channels. Compute it once while retaining a separate alpha row.
  if (rr === rg && rr === rb && gr === gg && gr === gb && br === bg && br === bb && ar === ag && ar === ab && cr === cg && cr === cb) {
    if (rr === 0 && gr === 0 && br === 0 && ar === 0) {
      const gray = 255 * cr;
      for (let i = 0; i < data.length; i += 4) {
        const r = data[i], g = data[i + 1], b = data[i + 2], a = data[i + 3];
        data[i] = gray; data[i + 1] = gray; data[i + 2] = gray;
        data[i + 3] = r * ra + g * ga + b * ba + a * aa + 255 * ca;
      }
      return;
    }
    for (let i = 0; i < data.length; i += 4) {
      const r = data[i], g = data[i + 1], b = data[i + 2], a = data[i + 3];
      const gray = r * rr + g * gr + b * br + a * ar + 255 * cr;
      data[i] = gray;
      data[i + 1] = gray;
      data[i + 2] = gray;
      data[i + 3] = r * ra + g * ga + b * ba + a * aa + 255 * ca;
    }
    return;
  }
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i], g = data[i + 1], b = data[i + 2], a = data[i + 3];
    data[i] = r * rr + g * gr + b * br + a * ar + 255 * cr;
    data[i + 1] = r * rg + g * gg + b * bg + a * ag + 255 * cg;
    data[i + 2] = r * rb + g * gb + b * bb + a * ab + 255 * cb;
    data[i + 3] = r * ra + g * ga + b * ba + a * aa + 255 * ca;
  }
}

const LUMA = [0.299, 0.587, 0.114] as const;

function hueToRgb(hNorm: number): [number, number, number] {
  const h = (((hNorm % 1) + 1) % 1) * 6;
  return [
    Math.max(0, Math.min(1, Math.abs(h - 3) - 1)),
    Math.max(0, Math.min(1, 2 - Math.abs(h - 2))),
    Math.max(0, Math.min(1, 2 - Math.abs(h - 4))),
  ];
}

function rgbToNormalizedSpace(r: number, g: number, b: number, space: number): [number, number, number] {
  const max = Math.max(r, g, b), min = Math.min(r, g, b), chroma = max - min;
  let hue = 0;
  if (chroma > 1e-6) {
    if (max === r) hue = ((((g - b) / chroma) % 6) + 6) % 6 / 6;
    else if (max === g) hue = ((b - r) / chroma + 2) / 6;
    else hue = ((r - g) / chroma + 4) / 6;
  }
  if (space === 1) return [hue, max > 1e-6 ? chroma / max : 0, max];
  if (space === 2) {
    const l = (max + min) * 0.5, d = 1 - Math.abs(2 * l - 1);
    return [hue, chroma > 1e-6 && d > 1e-6 ? chroma / d : 0, l];
  }
  const pure = hueToRgb(hue);
  const y = r * LUMA[0] + g * LUMA[1] + b * LUMA[2];
  const py = pure[0] * LUMA[0] + pure[1] * LUMA[1] + pure[2] * LUMA[2];
  const c = chroma <= 1e-6 ? 0 : y < py && py > 1e-6 ? (y > 1e-6 ? chroma * py / y : 0) : (1 - y > 1e-6 && 1 - py > 1e-6 ? chroma * (1 - py) / (1 - y) : 0);
  return [hue, c, y];
}

function normalizedSpaceToRgb(space: number, x: number, y: number, z: number): [number, number, number] {
  const h = x - Math.floor(x);
  const s = Math.max(0, Math.min(1, y));
  const v = Math.max(0, Math.min(1, z));
  const hue = hueToRgb(h);
  if (space === 1) return [((hue[0] - 1) * s + 1) * v, ((hue[1] - 1) * s + 1) * v, ((hue[2] - 1) * s + 1) * v];
  if (space === 2) {
    const c = (1 - Math.abs(2 * v - 1)) * s;
    return [(hue[0] - 0.5) * c + v, (hue[1] - 0.5) * c + v, (hue[2] - 0.5) * c + v];
  }
  const py = hue[0] * LUMA[0] + hue[1] * LUMA[1] + hue[2] * LUMA[2];
  const c = v < py && py > 1e-6 ? s * v / py : 1 - py > 1e-6 ? s * (1 - v) / (1 - py) : s;
  return [(hue[0] - py) * c + v, (hue[1] - py) * c + v, (hue[2] - py) * c + v];
}

/** Apply a BYOND color matrix in HSV (1), HSL (2), or HCY (3) space. */
export function applyColorMatrixSpace(data: Uint8ClampedArray, m: Matrix, space: number): void {
  const [rr, rg, rb, ra, gr, gg, gb, ga, br, bg, bb, ba, ar, ag, ab, aa, cr, cg, cb, ca] = m;
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i] / 255, g = data[i + 1] / 255, b = data[i + 2] / 255, a = data[i + 3] / 255;
    const [c0, c1, c2] = rgbToNormalizedSpace(r, g, b, space);
    const n0 = c0 * rr + c1 * gr + c2 * br + a * ar + cr;
    const n1 = c0 * rg + c1 * gg + c2 * bg + a * ag + cg;
    const n2 = c0 * rb + c1 * gb + c2 * bb + a * ab + cb;
    const na = c0 * ra + c1 * ga + c2 * ba + a * aa + ca;
    const [or, og, ob] = normalizedSpaceToRgb(space, n0, n1, n2);
    data[i] = Math.round(Math.max(0, Math.min(1, or)) * 255);
    data[i + 1] = Math.round(Math.max(0, Math.min(1, og)) * 255);
    data[i + 2] = Math.round(Math.max(0, Math.min(1, ob)) * 255);
    data[i + 3] = Math.round(Math.max(0, Math.min(1, na)) * 255);
  }
}

const unit = (value: number) => Math.min(1, Math.max(0, value));

/** Keep straight RGB available for emissive filters. Clamp after every pass,
 * but quantize only when the final result is written to the RGBA8 canvas. */
export function applyColorMatrixChain(pixel: number[], matrices: readonly Matrix[], preserveTransparent = false): number[] {
  for (const m of matrices) {
    const [r, g, b, a] = pixel;
    for (let i = 0; i < 4; i++)
      pixel[i] = unit(r * m[i] + g * m[i+4] + b * m[i+8] + a * m[i+12] + m[i+16]);
    if (!preserveTransparent && pixel[3] < .5 / 255) pixel.fill(0);
  }
  return pixel;
}

export function applyColorMatrices(data: Uint8ClampedArray, matrices: readonly Matrix[], preserveTransparent = false): void {
  if (!matrices.length) return;
  if (matrices.length === 1) return applyColorMatrix(data, matrices[0], 0, preserveTransparent);
  const pixel = [0, 0, 0, 0];
  for (let i = 0; i < data.length; i += 4) {
    for (let c = 0; c < 4; c++) pixel[c] = data[i + c] / 255;
    applyColorMatrixChain(pixel, matrices, preserveTransparent);
    for (let c = 0; c < 4; c++) data[i + c] = pixel[c] * 255;
  }
}

/** Consecutive appearance tints can use invisible RGB to recover coverage. */
export function applyAppearanceColors(data: Uint8ClampedArray, colors: readonly Color[]): void {
  const matrices = colors.map(colorMatrix).filter((m): m is Matrix => m !== null);
  applyColorMatrices(data, matrices, true);
}
