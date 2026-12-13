/** Serialized /generator expressions, shared with server/src/generator.rs. */
export type ParticleValue = number | string | number[] | ParticleGenerator;
export type ParticleGenerator =
  | { gen: string; a: ParticleValue; b: ParticleValue; rand: number }
  | { turn: number; of: ParticleGenerator }
  | { op: string; x: ParticleValue; of: ParticleGenerator };

function fraction(mode: number, random: () => number): number {
  const n = random();
  switch (mode) {
    case 1: return (n + random() + random()) / 3;
    case 2: return Math.sqrt(n);
    case 3: return Math.cbrt(n);
    default: return n;
  }
}

function vec(value: ParticleValue, dimensions = 3): number[] {
  if (typeof value === 'number') return Array(dimensions).fill(value);
  if (Array.isArray(value)) return Array.from({ length: dimensions }, (_, i) => value[i] ?? 0);
  return Array(dimensions).fill(0);
}

const NAMED_COLORS: Record<string, string> = {
  black: '#000000', silver: '#c0c0c0', gray: '#808080', grey: '#808080', white: '#ffffff',
  maroon: '#800000', red: '#ff0000', purple: '#800080', fuchsia: '#ff00ff', magenta: '#ff00ff',
  green: '#00c000', lime: '#00ff00', olive: '#808000', gold: '#808000', yellow: '#ffff00',
  navy: '#000080', blue: '#0000ff', teal: '#008080', aqua: '#00ffff', cyan: '#00ffff',
  none: '#00000000', transparent: '#00000000', orange: '#ffa500',
};

export function particleColorString(value: string): string {
  const key = value.toLowerCase();
  return Object.hasOwn(NAMED_COLORS, key) ? NAMED_COLORS[key] : value;
}

function colorComponents(value: ParticleValue): number[] | null {
  if (typeof value !== 'string') return null;
  let text = particleColorString(value).replace(/^#/, '');
  if (/^[a-f\d]{3,4}$/i.test(text)) text = [...text].map(c => c + c).join('');
  if (!/^(?:[a-f\d]{6}|[a-f\d]{8})$/i.test(text)) return null;
  return (text.match(/../g) ?? []).map(pair => parseInt(pair, 16));
}

const LUMA = [0.299, 0.587, 0.114];
// BYOND's forward HCY conversion uses 0.557 as the green weight (matching server/src/natives/color.rs).
const FORWARD_HCY_LUMA = [0.299, 0.557, 0.114];

function hueRgb(hue: number): number[] {
  const h = ((hue % 360) + 360) % 360 / 60;
  return [Math.max(0, Math.min(1, Math.abs(h - 3) - 1)), Math.max(0, Math.min(1, 2 - Math.abs(h - 2))), Math.max(0, Math.min(1, 2 - Math.abs(h - 4)))];
}

function rgbToSpace(rgb: number[], space: number): number[] {
  const c = rgb.slice(0, 3).map(v => v / 255);
  const max = Math.max(...c), min = Math.min(...c), chroma = max - min;
  let hue = 0;
  if (chroma) {
    if (max === c[0]) hue = 60 * ((((c[1] - c[2]) / chroma % 6) + 6) % 6);
    else if (max === c[1]) hue = 60 * ((c[2] - c[0]) / chroma + 2);
    else hue = 60 * ((c[0] - c[1]) / chroma + 4);
  }
  if (space === 1) return [hue, max ? chroma / max * 100 : 0, max * 100];
  if (space === 2) {
    const lightness = (max + min) / 2, d = 1 - Math.abs(2 * lightness - 1);
    return [hue, chroma && d ? chroma / d * 100 : 0, lightness * 100];
  }
  const pure = hueRgb(hue), y = c[0] * LUMA[0] + c[1] * LUMA[1] + c[2] * LUMA[2];
  const py = pure[0] * LUMA[0] + pure[1] * LUMA[1] + pure[2] * LUMA[2];
  const amount = !chroma ? 0 : y < py ? chroma * py / y : chroma * (1 - py) / (1 - y);
  const lightness = y * 100;
  return [hue, amount * 100, Math.abs(lightness - 100) < 1e-7 ? 100 : lightness];
}

function spaceToRgb(space: number, x: number, y: number, z: number): number[] {
  const s = Math.max(0, Math.min(1, y / 100)), v = Math.max(0, Math.min(1, z / 100));
  const hue = hueRgb(x);
  if (space === 1) return hue.map(h => ((h - 1) * s + 1) * v * 255);
  if (space === 2) {
    const c = (1 - Math.abs(2 * v - 1)) * s;
    return hue.map(h => ((h - 0.5) * c + v) * 255);
  }
  const py = hue[0] * FORWARD_HCY_LUMA[0] + hue[1] * FORWARD_HCY_LUMA[1] + hue[2] * FORWARD_HCY_LUMA[2];
  const c = v < py ? s * v / py : py < 1 ? s * (1 - v) / (1 - py) : s;
  return hue.map(h => ((h - py) * c + v) * 255);
}

export function interpolateColor(a: ParticleValue, b: ParticleValue, t: number, space = 0): ParticleValue {
  if (!Number.isFinite(t)) return a;
  t = Math.max(0, Math.min(1, t));
  if (![1, 2, 3].includes(space)) space = 0;
  const left = colorComponents(a), right = colorComponents(b);
  if (!left || !right) return a;
  const n = Math.max(left.length, right.length);
  const alpha = (left[3] ?? 255) + ((right[3] ?? 255) - (left[3] ?? 255)) * t;
  let rgb: number[];
  if (t <= 0) {
    rgb = left.slice(0, 3);
  } else if (t >= 1) {
    rgb = right.slice(0, 3);
  } else if (space) {
    const x = rgbToSpace(left, space), y = rgbToSpace(right, space);
    let dh = y[0] - x[0];
    if (dh > 180) dh -= 360;
    else if (dh < -180) dh += 360;
    rgb = spaceToRgb(space, x[0] + dh * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t);
  } else {
    rgb = Array.from({ length: 3 }, (_, i) => left[i] + (right[i] - left[i]) * t);
  }
  // RGB/HSV/HSL truncate; HCY rounds its converted channels.
  const byte = (v: number) => Math.max(0, Math.min(255, space === 3 ? Math.round(v) : Math.floor(v + 1e-3))).toString(16).padStart(2, '0');
  return '#' + [...rgb, ...(n > 3 ? [alpha] : [])].map(byte).join('');
}

/** Expand a 2D /matrix or 9-12 / 16-20 color matrix into BYOND's 20-entry 5x4 affine RGBA matrix. */
function expandColorMatrix(m: readonly number[]): number[] | null {
  if (m.length === 6) {
    return [
      m[0], m[3], 0, 0,
      m[1], m[4], 0, 0,
      0, 0, 0, 0,
      0, 0, 0, 0,
      m[2], m[5], 0, 0,
    ];
  }
  if (m.length >= 9 && m.length <= 12) {
    return [
      m[0], m[1], m[2], 0,
      m[3], m[4], m[5], 0,
      m[6], m[7], m[8], 0,
      0, 0, 0, 1,
      m[9] ?? 0, m[10] ?? 0, m[11] ?? 0, 0,
    ];
  }
  if (m.length >= 16 && m.length <= 20) {
    return Array.from({ length: 20 }, (_, i) => m[i] ?? 0);
  }
  return null;
}

/** Compose two 20-entry BYOND color matrices (row-vector convention: [r,g,b,a,1] * A * B). */
function multiplyColorMatrices(a: readonly number[], b: readonly number[]): number[] {
  const out = new Array<number>(20).fill(0);
  for (let r = 0; r < 4; r++) {
    for (let c = 0; c < 4; c++) {
      out[r * 4 + c] =
        a[r * 4] * b[c] +
        a[r * 4 + 1] * b[4 + c] +
        a[r * 4 + 2] * b[8 + c] +
        a[r * 4 + 3] * b[12 + c];
    }
  }
  for (let c = 0; c < 4; c++) {
    out[16 + c] =
      a[16] * b[c] +
      a[17] * b[4 + c] +
      a[18] * b[8 + c] +
      a[19] * b[12 + c] +
      b[16 + c];
  }
  return out;
}

/** Apply an affine or color matrix to a generated 2D/3D vector. */
function transformByMatrix(v: number[], m: number[]): number[] | null {
  const [x, y, z = 0] = v;
  if (m.length === 6) return [m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5], 0];
  if (m.length >= 9 && m.length <= 12) return [
    m[0] * x + m[3] * y + m[6] * z + (m[9] ?? 0),
    m[1] * x + m[4] * y + m[7] * z + (m[10] ?? 0),
    m[2] * x + m[5] * y + m[8] * z + (m[11] ?? 0),
  ];
  if (m.length >= 16 && m.length <= 20) return [
    m[0] * x + m[4] * y + m[8] * z + (m[16] ?? 0),
    m[1] * x + m[5] * y + m[9] * z + (m[17] ?? 0),
    m[2] * x + m[6] * y + m[10] * z + (m[18] ?? 0),
  ];
  return null;
}

/** Draw one value from a serialized generator, including chained expressions. */
export function sampleParticleValue(value: ParticleValue | null | undefined, random: () => number = Math.random): ParticleValue | null {
  if (value == null || typeof value !== 'object' || Array.isArray(value)) return value ?? null;
  if ('turn' in value) {
    const v = sampleParticleValue(value.of, random);
    if (!Array.isArray(v)) return v;
    const angle = value.turn * Math.PI / 180, c = Math.cos(angle), s = Math.sin(angle);
    return [v[0] * c - v[1] * s, v[0] * s + v[1] * c, ...v.slice(2)];
  }
  if ('op' in value) {
    const left = sampleParticleValue(value.of, random), right = sampleParticleValue(value.x, random);
    const calc = (a: number, b: number) => {
      switch (value.op) {
        case '+': return a + b;
        case '-': return a - b;
        case '*': return a * b;
        case '/': return b ? a / b : 0;
        default: return a;
      }
    };
    if (typeof left === 'number' && typeof right === 'number') return calc(left, right);
    if (value.op === '*' && Array.isArray(left) && left.length <= 3 && Array.isArray(right)) {
      const transformed = transformByMatrix(left, right);
      if (transformed) return transformed;
    }
    if (Array.isArray(left) && left.length >= 9) {
      const lm = expandColorMatrix(left);
      if (lm) {
        if (typeof right === 'number') return lm.map(v => calc(v, right));
        if (Array.isArray(right)) {
          const rm = expandColorMatrix(right);
          if (rm) {
            if (value.op === '*') return multiplyColorMatrices(lm, rm);
            if (value.op === '+' || value.op === '-') return lm.map((v, i) => calc(v, rm[i]));
            return null;
          }
        }
      }
    }
    if (Array.isArray(left) || Array.isArray(right)) {
      const n = Math.max(Array.isArray(left) ? left.length : 0, Array.isArray(right) ? right.length : 0);
      const a = vec(left ?? 0, n), b = vec(right ?? 0, n);
      return a.map((v, i) => calc(v, b[i]));
    }
    return left;
  }
  const a = sampleParticleValue(value.a, random) ?? 0, b = sampleParticleValue(value.b, random) ?? 0;
  const t = fraction(value.rand, random);
  const mix = (x: number, y: number, f: number) => x + (y - x) * f;
  if (value.gen === 'num') return mix(typeof a === 'number' ? a : 0, typeof b === 'number' ? b : 0, t);
  if (value.gen === 'color') {
    if (Array.isArray(a) && Array.isArray(b)) {
      const ma = expandColorMatrix(a), mb = expandColorMatrix(b);
      if (ma && mb) return ma.map((x, i) => mix(x, mb[i], t));
      return a.map((x, i) => mix(x, b[i] ?? 0, t));
    }
    return interpolateColor(a, b, t);
  }
  if (value.gen === 'vector' || value.gen === 'box') {
    const len = Math.max(2, Array.isArray(a) ? a.length : 0, Array.isArray(b) ? b.length : 0);
    const av = vec(a, len), bv = vec(b, len);
    return av.map((x, i) => mix(x, bv[i], value.gen === 'box' ? fraction(value.rand, random) : t));
  }
  const r = mix(typeof a === 'number' ? a : 0, typeof b === 'number' ? b : 0, t);
  if (value.gen === 'circle' || value.gen === 'sphere') {
    const angle = random() * Math.PI * 2;
    if (value.gen === 'circle') return [Math.cos(angle) * r, Math.sin(angle) * r];
    const z = random() * 2 - 1, xy = Math.sqrt(Math.max(0, 1 - z * z));
    return [Math.cos(angle) * xy * r, Math.sin(angle) * xy * r, z * r];
  }
  if (value.gen === 'square' || value.gen === 'cube') {
    const dims = value.gen === 'square' ? 2 : 3;
    const result = Array.from({ length: dims }, () => (random() * 2 - 1) * r);
    result[Math.min(dims - 1, Math.floor(random() * dims))] = random() < 0.5 ? -r : r;
    return result;
  }
  return null;
}
