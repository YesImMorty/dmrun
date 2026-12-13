// BYOND bloom filter (reference: /{notes}/filters/bloom, BYOND 514+).
//
// Pixels whose red, green, or blue component exceeds the same component of
// `threshold` become light sources. Their light is grown outwards by `offset`
// pixels, blurred by a Gaussian of radius `size`, and then added to the
// original image scaled by `alpha`.
//
// The Canvas, WebGL2 and WebGPU paths compare straight RGB bytes against
// the same thresholds. GPU blur intermediates use RGBA8 surfaces.

import type { Color } from './color.js';

/** Authored highlights already include their additive halo. */
export function hasAuthoredBloom(filters?: readonly { type?: string }[], target?: string): boolean {
  return !!filters?.some(filter => filter.type === 'bloom') || /emissive/i.test(target ?? '');
}

/** The bloom fields of an appearance filter. Mirrors AppearanceFilter. */
export interface BloomFilterFields {
  threshold?: Color | number;
  size?: number;
  offset?: number;
  alpha?: number;
}

export interface BloomOptions {
  /** Per-channel 0..255 cutoffs. */
  threshold: readonly [number, number, number];
  /** Gaussian blur radius, as in BYOND's drop shadow: sigma = size / 2. */
  size: number;
  /** Circular growth radius applied before the blur. */
  offset: number;
  /** Opacity of the added light, 0..255. */
  alpha: number;
}

/** BYOND color values are optional; a missing threshold behaves as black, so
 * any pixel with a nonzero color channel blooms. */
function parseThreshold(value: Color | number | undefined): [number, number, number] {
  if (typeof value === 'number' && Number.isFinite(value)) {
    const n = Math.abs(Math.trunc(value));
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  if (typeof value === 'string') {
    let hex = value.replace(/^#/, '');
    if (/^(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(hex)) {
      if (hex.length <= 4) hex = [...hex].map((c) => c + c).join('');
      return [
        parseInt(hex.slice(0, 2), 16),
        parseInt(hex.slice(2, 4), 16),
        parseInt(hex.slice(4, 6), 16),
      ];
    }
  }
  return [0, 0, 0];
}

/** Normalize filter arguments, or return null when the filter contributes
 * nothing (alpha 0). Invalid numeric fields fall back to their defaults so a
 * malformed filter still renders instead of silently disappearing. */
export function bloomOptions(filter: BloomFilterFields): BloomOptions | null {
  const alpha = filter.alpha === undefined ? 255 : Number(filter.alpha);
  if (!Number.isFinite(alpha) || alpha <= 0) return null;
  const rawSize = filter.size === undefined ? 0 : Number(filter.size);
  const rawOffset = filter.offset === undefined ? 0 : Number(filter.offset);
  const size = Number.isFinite(rawSize) ? Math.max(0, rawSize) : 0;
  const offset = Number.isFinite(rawOffset) ? Math.max(0, Math.ceil(rawOffset)) : 0;
  return { threshold: parseThreshold(filter.threshold), size, offset, alpha: Math.min(255, alpha) };
}

/** Separable Gaussian blur of straight RGBA pixels. Colors are convolved
 * premultiplied and divided back out, so transparent pixels do not darken
 * their neighbours. Samples outside the image are transparent and still count
 * against the kernel weight, matching the GPU shadow approximation. */
function blur(source: ImageData, sigma: number, fullRadius: number): ImageData {
  const { width: w, height: h } = source;
  const input = source.data;
  // Beyond the image there are no samples, but those Gaussian weights still
  // contribute to normalization because the outside is transparent.
  const radius = Math.min(fullRadius, Math.max(w, h) - 1);
  const weights = new Float32Array(radius * 2 + 1);
  let total = 1;
  if (fullRadius <= 100_000) {
    for (let i = 1; i <= fullRadius; i++) total += 2 * Math.exp(-0.5 * (i / sigma) ** 2);
  } else {
    // At this scale the discrete kernel is indistinguishable from the
    // integral over its three-sigma support.
    total = sigma * 2.499860889483095;
  }
  for (let i = -radius; i <= radius; i++) {
    weights[i + radius] = Math.exp(-0.5 * (i / sigma) ** 2) / total;
  }
  const horizontal = new Float32Array(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let i = -radius; i <= radius; i++) {
        const sx = x + i;
        if (sx < 0 || sx >= w) continue;
        const si = (y * w + sx) * 4, weight = weights[i + radius], alpha = input[si + 3];
        r += weight * input[si] * alpha;
        g += weight * input[si + 1] * alpha;
        b += weight * input[si + 2] * alpha;
        a += weight * alpha;
      }
      const di = (y * w + x) * 4;
      horizontal[di + 3] = a;
      if (a > 0) { horizontal[di] = r / a; horizontal[di + 1] = g / a; horizontal[di + 2] = b / a; }
    }
  }
  const out = new ImageData(w, h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let i = -radius; i <= radius; i++) {
        const sy = y + i;
        if (sy < 0 || sy >= h) continue;
        const si = (sy * w + x) * 4, weight = weights[i + radius], alpha = horizontal[si + 3];
        r += weight * horizontal[si] * alpha;
        g += weight * horizontal[si + 1] * alpha;
        b += weight * horizontal[si + 2] * alpha;
        a += weight * alpha;
      }
      const di = (y * w + x) * 4;
      out.data[di + 3] = a;
      if (a > 0) { out.data[di] = r / a; out.data[di + 1] = g / a; out.data[di + 2] = b / a; }
    }
  }
  return out;
}

/** Additive light layer placed over the caller's (straight RGBA) Canvas. */
export function applyBloom(ctx: CanvasRenderingContext2D, width: number, height: number, options: BloomOptions): void {
  if (width <= 0 || height <= 0 || options.alpha <= 0) return;
  const source = ctx.getImageData(0, 0, width, height);
  const pixels = source.data;
  const [tr, tg, tb] = options.threshold;
  let minX = width, minY = height, maxX = -1, maxY = -1;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      if (!(pixels[i] > tr || pixels[i + 1] > tg || pixels[i + 2] > tb)) continue;
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
      if (y < minY) minY = y;
      if (y > maxY) maxY = y;
    }
  }
  if (maxX < 0) return;

  const sigma = options.size / 2;
  const blurRadius = sigma > 0 ? Math.ceil(sigma * 3) : 0;
  // The grown and blurred light must stay inside the local canvas.
  const offset = Math.min(options.offset, Math.ceil(Math.hypot(width, height)));
  const margin = offset + Math.min(blurRadius, Math.max(width, height));
  const left = Math.max(0, minX - margin), top = Math.max(0, minY - margin);
  const right = Math.min(width, maxX + 1 + margin), bottom = Math.min(height, maxY + 1 + margin);
  const w = right - left, h = bottom - top;

  const light = document.createElement('canvas');
  light.width = w;
  light.height = h;
  const lightCtx = light.getContext('2d', { willReadFrequently: true })!;
  const bright = lightCtx.createImageData(w, h);
  for (let y = minY; y <= maxY; y++) {
    for (let x = minX; x <= maxX; x++) {
      const si = (y * width + x) * 4;
      if (!(pixels[si] > tr || pixels[si + 1] > tg || pixels[si + 2] > tb)) continue;
      const di = ((y - top) * w + (x - left)) * 4;
      bright.data[di] = pixels[si];
      bright.data[di + 1] = pixels[si + 1];
      bright.data[di + 2] = pixels[si + 2];
      bright.data[di + 3] = pixels[si + 3];
    }
  }
  lightCtx.putImageData(bright, 0, 0);

  // Grow the light outwards. Per-channel max keeps each source color instead of
  // saturating overlaps, and is what the drop shadow's outline stage does to
  // its silhouette.
  let glow = light;
  if (offset > 0) {
    glow = document.createElement('canvas');
    glow.width = w;
    glow.height = h;
    const grow = glow.getContext('2d')!;
    grow.globalCompositeOperation = 'lighten';
    const radius = offset;
    for (let dy = -radius; dy <= radius; dy++) {
      for (let dx = -radius; dx <= radius; dx++) {
        if (dx * dx + dy * dy > radius * radius) continue;
        grow.drawImage(light, dx, dy);
      }
    }
    grow.globalCompositeOperation = 'source-over';
  }

  if (blurRadius > 0) {
    const image = glow.getContext('2d', { willReadFrequently: true })!.getImageData(0, 0, w, h);
    const blurred = blur(image, sigma, blurRadius);
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    canvas.getContext('2d')!.putImageData(blurred, 0, 0);
    glow = canvas;
  }

  ctx.save();
  ctx.globalAlpha = options.alpha / 255;
  ctx.globalCompositeOperation = 'lighter';
  ctx.drawImage(glow, left, top);
  ctx.restore();
}
