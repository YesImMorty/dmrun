import { blurKernel, type GPUPlaneFilter, type GPUSprite, type GPUSurface } from './gpu-types.js';
import { expandSpriteBounds, finishSpriteBounds, isEmptyBounds, relayContentBounds, type SurfaceBounds } from './gpu-sprite-bounds.js';

export interface SurfaceWrite {
  revision: number;
  previous: number;
  region?: SurfaceBounds;
}

interface SpriteSnapshot {
  sprite: GPUSprite;
  imageRevision: number;
  premultiplied: boolean;
  smooth: boolean;
  coverage: SurfaceBounds;
}

const same = (a?: readonly number[], b?: readonly number[]) =>
  a === b || !!a && !!b && a.length === b.length && a.every((value, i) => value === b[i]);

function sameGeometry(a: GPUSprite, b: GPUSprite): boolean {
  return a.image === b.image && a.x === b.x && a.y === b.y &&
    a.width === b.width && a.height === b.height && a.alpha === b.alpha &&
    a.blend === b.blend && same(a.uv, b.uv) && same(a.transform, b.transform) &&
    same(a.pivot, b.pivot) && same(a.corners, b.corners) &&
    same(a.clip, b.clip) && same(a.matrix, b.matrix);
}

export function unionDamage(a: SurfaceBounds, b: SurfaceBounds): SurfaceBounds {
  if (isEmptyBounds(a)) return b;
  if (isEmptyBounds(b)) return a;
  return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])];
}

export function spriteDamage(sprites: readonly GPUSprite[], width: number, height: number,
  getWrite: (image: GPUSurface) => SurfaceWrite, getBounds: (image: GPUSurface) => SurfaceBounds | undefined, previous?: readonly SpriteSnapshot[]) {
  const snapshots = sprites.map((sprite, i) => {
    const { image } = sprite;
    const imageRevision = getWrite(image).revision;
    const smooth = !!image.smooth;
    const old = previous?.[i];
    if (old && old.imageRevision === imageRevision && old.premultiplied === image.premultiplied &&
        old.smooth === smooth && sameGeometry(old.sprite, sprite)) return old;
    const sourceBounds = relayContentBounds(sprite, getBounds(image));
    const coverage: SurfaceBounds = [width, height, 0, 0];
    return {
      sprite: {
        ...sprite, uv: sprite.uv?.slice() as GPUSprite['uv'],
        transform: sprite.transform?.slice() as GPUSprite['transform'],
        pivot: sprite.pivot?.slice() as GPUSprite['pivot'],
        corners: sprite.corners?.slice(),
        matrix: sprite.matrix?.slice(),
        clip: sprite.clip?.slice() as GPUSprite['clip'],
      },
      imageRevision,
      premultiplied: image.premultiplied,
      smooth,
      coverage: expandSpriteBounds(coverage, sprite, 1, 1, sourceBounds)
        ? finishSpriteBounds(coverage, width, height) : [0, 0, width, height] as SurfaceBounds,
    };
  });
  if (!previous) return { snapshots, region: undefined };
  let region: SurfaceBounds = [0, 0, 0, 0];
  const compare = (old: SpriteSnapshot, current: SpriteSnapshot): boolean => {
    if (old === current) return true;
    const sprite = current.sprite;
    if (!sameGeometry(old.sprite, sprite) || old.premultiplied !== current.premultiplied ||
        old.smooth !== current.smooth) return false;
    if (old.imageRevision === current.imageRevision) return true;
    const write = getWrite(sprite.image);
    if (write.previous === old.imageRevision && write.region &&
        // A nearest, untransformed full-size relay maps the dirty pixels 1:1.
        relayContentBounds(sprite, write.region)) {
      region = unionDamage(region, write.region);
      return true;
    }
    return false;
  };
  let start = 0, oldEnd = previous.length, newEnd = snapshots.length;
  while (start < oldEnd && start < newEnd && compare(previous[start], snapshots[start])) start++;
  while (oldEnd > start && newEnd > start && compare(previous[oldEnd - 1], snapshots[newEnd - 1])) {
    oldEnd--;
    newEnd--;
  }
  if (oldEnd - start === newEnd - start) {
    for (let i = start; i < oldEnd; i++) {
      if (!compare(previous[i], snapshots[i])) {
        region = unionDamage(unionDamage(region, previous[i].coverage), snapshots[i].coverage);
      }
    }
  } else {
    for (let i = start; i < oldEnd; i++) region = unionDamage(region, previous[i].coverage);
    for (let i = start; i < newEnd; i++) region = unionDamage(region, snapshots[i].coverage);
  }
  return { snapshots, region };
}

/** Propagate input damage through each sampling pass, in execution order. */
export function spatialDamage(damage: SurfaceBounds, width: number, height: number,
  filter: Extract<GPUPlaneFilter, { type: 'shadow' | 'bloom' | 'blur' }>): SurfaceBounds[] {
  const expand = (region: SurfaceBounds, x: number, y: number): SurfaceBounds => finishSpriteBounds(
    [region[0] - x, region[1] - y, region[2] + x, region[3] + y], width, height);
  if (filter.type === 'shadow') {
    const grow = Math.min(16, Math.max(0, Math.ceil(filter.offset ?? 0)));
    const radius = Math.ceil(filter.blur * 1.5);
    const grown = expand(damage, grow, grow);
    // Linear taps may reach the texel past the last nominal sample.
    const horizontal = expand(grown, radius + 1, 0);
    const vertical = expand(horizontal, Math.ceil(Math.abs(filter.x)) + 1,
      radius + Math.ceil(Math.abs(filter.y)) + 1);
    return grow > 0 ? [grown, horizontal, vertical] : [horizontal, vertical];
  } else {
    const radius = blurKernel(filter.size, width, height).radius;
    if (filter.type === 'bloom') {
      const grow = Math.min(32, Math.max(0, Math.ceil(filter.offset)));
      const extract = expand(damage, grow, grow);
      const horizontal = expand(extract, radius, 0);
      const vertical = expand(horizontal, 0, radius);
      return filter.size > 0 ? [extract, horizontal, vertical, vertical] : [extract, extract];
    } else {
      const horizontal = expand(damage, radius, 0);
      return [horizontal, expand(horizontal, 0, radius)];
    }
  }
}
