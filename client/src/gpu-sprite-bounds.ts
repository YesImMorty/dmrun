import type { GPUSprite } from './gpu-types.js';

/** Half-open bounds of potentially nonzero texels, in bottom-left texture coordinates. */
export type SurfaceBounds = [left: number, bottom: number, right: number, top: number];

export function isEmptyBounds(bounds: SurfaceBounds): boolean {
  return bounds[2] <= bounds[0] || bounds[3] <= bounds[1];
}

/** Whether a relay maps source texels directly to the same pixels in the destination.
 * The caller must also ensure the logical and backing coordinate scales are 1:1. */
export function relayContentBounds(sprite: GPUSprite, bounds: SurfaceBounds | undefined): SurfaceBounds | undefined {
  const source = sprite.image;
  if (!bounds || source.smooth || source.width < 480 || source.height < 480 || sprite.x !== 0 || sprite.y !== 0 ||
      source.width !== sprite.width || source.height !== sprite.height ||
      (sprite.blend !== 0 && sprite.blend !== 1) || !Number.isFinite(sprite.alpha) || sprite.matrix || sprite.uv ||
      sprite.transform || sprite.corners || sprite.clip) return undefined;
  return bounds;
}

/** Project known transparent margins into a higher-density destination.
 * Keep the original vertices and sampler, and pad beyond the source texel
 * footprint and destination rounding before using these bounds as a scissor. */
export function scaledRelayContentBounds(sprite: GPUSprite, bounds: SurfaceBounds | undefined, sx: number, sy: number,
  width: number, height: number): SurfaceBounds | undefined {
  const source = sprite.image;
  if (!bounds || source.width < 480 || source.height < 480 || sprite.x !== 0 || sprite.y !== 0 ||
      Math.abs(sprite.width * sx - width) > 1e-6 || Math.abs(sprite.height * sy - height) > 1e-6 ||
      (sprite.blend !== 0 && sprite.blend !== 1) || !Number.isFinite(sprite.alpha) || sprite.matrix || sprite.uv ||
      sprite.transform || sprite.corners || sprite.clip) return undefined;
  if (isEmptyBounds(bounds)) return [0, 0, 0, 0];
  const dx = width / source.width, dy = height / source.height;
  const pad = source.smooth ? 1 : 0;
  return finishSpriteBounds([
    Math.floor((bounds[0] - pad) * dx) - 1,
    Math.floor((bounds[1] - pad) * dy) - 1,
    Math.ceil((bounds[2] + pad) * dx) + 1,
    Math.ceil((bounds[3] + pad) * dy) + 1,
  ], width, height);
}

/** An empty full-plane relay is independent of its sampling scale. */
export function isEmptyScaledRelay(sprite: GPUSprite, bounds: SurfaceBounds | undefined, sx: number, sy: number,
  width: number, height: number): boolean {
  const source = sprite.image;
  return !!bounds && isEmptyBounds(bounds)
    && source.width >= 480 && source.height >= 480 && sprite.x === 0 && sprite.y === 0
    && Math.abs(sprite.width * sx - width) <= 1e-6 && Math.abs(sprite.height * sy - height) <= 1e-6
    && (sprite.blend === 0 || sprite.blend === 1) && Number.isFinite(sprite.alpha)
    && !sprite.matrix && !sprite.uv && !sprite.transform && !sprite.corners && !sprite.clip;
}

/** Include the sprite's output only when its geometry has known bounds.
 * The caller starts from a transparent surface and stops using bounds on false. */
export function expandSpriteBounds(bounds: SurfaceBounds, sprite: GPUSprite, sx: number, sy: number,
  sourceBounds?: SurfaceBounds, maxRight?: number, maxTop?: number): boolean {
  if (maxRight !== undefined && maxTop !== undefined &&
      bounds[0] <= 0 && bounds[1] <= 0 && bounds[2] >= maxRight && bounds[3] >= maxTop) {
    return true;
  }
  if (sprite.transform || sprite.corners || sprite.width < 0 || sprite.height < 0 ||
      !Number.isFinite(sprite.x + sprite.y + sprite.width + sprite.height)) return false;
  // Leave a texel at each geometry edge for float vertex rounding.
  const left = sourceBounds ? sourceBounds[0] : Math.floor(sprite.x * sx) - 1;
  const bottom = sourceBounds ? sourceBounds[1] : Math.floor(sprite.y * sy) - 1;
  const right = sourceBounds ? sourceBounds[2] : Math.ceil((sprite.x + sprite.width) * sx) + 1;
  const top = sourceBounds ? sourceBounds[3] : Math.ceil((sprite.y + sprite.height) * sy) + 1;
  if (left < bounds[0]) bounds[0] = left;
  if (bottom < bounds[1]) bounds[1] = bottom;
  if (right > bounds[2]) bounds[2] = right;
  if (top > bounds[3]) bounds[3] = top;
  return true;
}

export function finishSpriteBounds(bounds: SurfaceBounds, width: number, height: number): SurfaceBounds {
  bounds[0] = Math.max(0, bounds[0]);
  bounds[1] = Math.max(0, bounds[1]);
  bounds[2] = Math.min(width, bounds[2]);
  bounds[3] = Math.min(height, bounds[3]);
  return isEmptyBounds(bounds) ? [0, 0, 0, 0] : bounds;
}

export function relayBoundsClip(bounds: SurfaceBounds, sprite: GPUSprite, sx = 1, sy = 1): GPUSprite['clip'] {
  if (bounds[0] || bounds[1] || bounds[2] !== sprite.width * sx || bounds[3] !== sprite.height * sy) {
    return [bounds[0] / sx, bounds[1] / sy, (bounds[2] - bounds[0]) / sx, (bounds[3] - bounds[1]) / sy];
  }
  return undefined;
}
