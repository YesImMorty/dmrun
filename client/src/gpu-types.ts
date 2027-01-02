import type { SurfaceBounds } from './gpu-sprite-bounds.js';
import type { SurfaceWrite } from './plane-damage.js';
import type { MapSize } from './graphics-quality.js';
import type { Transform } from './transform.js';
import { classifyGpuTier, type GpuInfo } from './gpu-info.js';

export type GPUBackendKind = 'webgpu' | 'webgl';

export type GPUFallbackCode = 'unsupported_filter' | 'unsupported_blend' | 'non_finite_param'
  | 'cycle_detected' | 'missing_resource' | 'device_lost';

export interface GPUFallback {
  code: GPUFallbackCode;
  detail: string;
  plane?: number;
}

export type GPUResult<T> = { ok: true; value: T } | { ok: false; reason: GPUFallback };

export interface GPUTextureRegion {
  image: GPUSurface;
  uv: [number, number, number, number];
}

/** Integer texel origin and extent in the bottom-up atlas. Offsets into the
 * atlas are independent of the map's position on the destination surface. */
export function displacementRegion(map: GPUSurface, uv?: GPUTextureRegion['uv']): [number, number, number, number] {
  if (!uv) return [0, 0, map.width, map.height];
  const x = Math.round(uv[0] * map.width), y = Math.round(uv[1] * map.height);
  return [x, y, Math.round(uv[2] * map.width) - x, Math.round(uv[3] * map.height) - y];
}

/** Rectangular scissor, optionally followed by the origin (relative to the
 * scissor) and the two edge vectors of an inscribed parallelogram. */
export type SurfaceClip = [number, number, number, number]
  | [number, number, number, number, number, number, number, number, number, number];

/** Prefer the adapter's explicit fallback bit; a software device may still
 * expose a vendor name or be wrapped by ANGLE. Redacted names are inconclusive. */
export function hardwareAdapter(description: string, fallback?: boolean): boolean | undefined {
  const tier = classifyGpuTier(description, fallback);
  if (tier === 'software') return false;
  if (tier !== 'unknown' || fallback === false || /radeon|\bamd\b|intel|adreno|mali|powervr|videocore|tegra|nouveau|asahi/i.test(description)) return true;
  return undefined;
}

export interface GPUSurface {
  width: number;
  height: number;
  premultiplied: boolean;
  /** True when the surface's alpha channel is guaranteed 1.0 everywhere. */
  opaque?: boolean;
  /** Immutable nearest-sampled atlas with exclusively zero or full alpha. */
  binaryAlpha?: boolean;
  /** A supersampled text surface uses linear sampling and premultiplied texels. */
  smooth?: boolean;
}

/** Linear post passes interpolate smooth premultiplied images directly.
 * Pixel-art planes decode to their straight RGBA8 texels before interpolation,
 * unless alpha is guaranteed 1.0 everywhere (where straight === premultiplied). */
export function postEncoding(surface: GPUSurface): number {
  if (!surface.premultiplied || surface.opaque) return 0;
  return surface.smooth ? 1 : 2;
}

/** Consecutive Gaussian weights have ratios q, q³, q⁵, ... . */
export function gaussianRatio(sigma: number): number {
  return sigma > 0 ? Math.exp(-0.5 / (sigma * sigma)) : 0;
}

export function blurKernel(size: number, width: number, height: number) {
  const sigma = Math.max(0, size) / 2;
  const fullRadius = Math.ceil(sigma * 3);
  const ratio = gaussianRatio(sigma);
  let total = 1;
  if (fullRadius > 100_000) total = sigma * 2.499860889483095;
  else {
    let weight = 1, step = ratio;
    for (let i = 1; i <= fullRadius; i++) {
      weight *= step;
      step *= ratio * ratio;
      total += 2 * weight;
    }
  }
  // Include off-image taps in the normalization (transparent borders).
  return { radius: Math.min(fullRadius, Math.max(width, height) - 1, 96), ratio, total };
}

/** 12 floats for projective corners [(u=0,v=0), (1,0), (0,1), (1,1)] as
 * (surfaceX * w, surfaceY * w, w) before GPU perspective divide. */
export interface GPUSprite {
  image: GPUSurface;
  x: number;
  y: number;
  width: number;
  height: number;
  alpha: number;
  blend: number;
  /** Normalized texture rectangle, bottom-left to top-right. */
  uv?: [number, number, number, number];
  /** BYOND affine transform, applied around the sprite center (or custom pivot). */
  transform?: Transform;
  /** Explicit transform pivot in target pixel coordinates (defaults to sprite center). */
  pivot?: [number, number];
  /** Exact 4-corner homogeneous coordinates for perspective particles. */
  corners?: readonly number[];
  /** Bottom-left clip rectangle in target pixels. */
  clip?: SurfaceClip;
  /** A single BYOND color matrix applied before sprite opacity and blending. */
  matrix?: readonly number[];
}

/** Scale a logical, y-up sprite and its clip into the target's texel space. */
export function scaleGPUSprite(sprite: GPUSprite, sx: number, sy: number): GPUSprite {
  if (sx === 1 && sy === 1) return sprite;
  const { transform, pivot, clip, corners } = sprite;
  return {
    ...sprite,
    x: sprite.x * sx, y: sprite.y * sy, width: sprite.width * sx, height: sprite.height * sy,
    transform: scaleGPUTransform(transform, sx, sy),
    pivot: pivot && [pivot[0] * sx, pivot[1] * sy],
    clip: clip?.map((v, i) => v * (i % 2 ? sy : sx)) as SurfaceClip | undefined,
    corners: corners?.map((v, i) => i % 3 === 0 ? v * sx : i % 3 === 1 ? v * sy : v),
  };
}

export function scaleGPUTransform(transform: Transform | undefined, sx: number, sy: number): Transform | undefined {
  if (!transform || sx === 1 && sy === 1) return transform;
  const [a, b, c, d, e, f] = transform;
  return [a, b * sx / sy, c * sx, d * sy / sx, e, f * sy];
}

export type GPUPlaneFilter =
  | { type: 'color'; matrix: readonly number[]; space?: number }
  | { type: 'mask'; source: number; x?: number; y?: number; inverse?: boolean; swap?: boolean }
  | { type: 'layer'; source: number; x: number; y: number; underlay: boolean; blend: number;
      matrix?: readonly number[]; transform?: Transform }
  | ({ type: 'displace'; x: number; y: number; size: number; flags: number }
      & ({ source: number; icon?: never } | { icon: string; source?: never }))
  | { type: 'outline'; radius: number; square: boolean; color: readonly number[]; sharp?: boolean }
  | { type: 'shadow'; blur: number; x: number; y: number; offset?: number; color: readonly number[] }
  | { type: 'bloom'; threshold: readonly [number, number, number]; size: number; offset: number; alpha: number }
  | { type: 'blur'; size: number }
  | { type: 'wave'; x: number; y: number; size: number; offset: number; flags: number }
  | { type: 'ripple'; x: number; y: number; size: number; repeat: number; radius: number; falloff: number; flags: number }
  | { type: 'rays'; x: number; y: number; size: number; color: readonly number[]; offset: number; density: number; threshold: number; factor: number; flags: number }
  | { type: 'angular_blur'; x: number; y: number; size: number }
  | { type: 'radial_blur'; x: number; y: number; size: number }
  | { type: 'motion_blur'; x: number; y: number };

export enum PostPass {
  Extract = 21, Kawase, Combine, Lighting,
  Plate, Seed, Flood, Transport, Bilateral, Material, Coverage, Guard, Upscale, Finish, SmaaEdges, SmaaWeights, SmaaBlend, PackLight, Occlude, Peaks, Direct, Carve, Protect, Reproject,
}

export type WallTransform = readonly [number, number, number, number];
export interface WallGrid { grid: GPUSurface; transform: WallTransform; version: string }

export interface LightingFrame {
  lights?: import('./protocol.js').VisibleLight[];
  lightsKey?: string;
  origin: [number,number];
  z?: number;
  solid?: string;
  transform: WallTransform;
}

export const ultraEntry = {
  [PostPass.Peaks]: 'peaks', [PostPass.Direct]: 'directLight', [PostPass.Carve]: 'carve',
  [PostPass.Protect]: 'protect', [PostPass.Reproject]: 'reproject',
  [PostPass.PackLight]: 'packLight', [PostPass.Occlude]: 'occlude',
  [PostPass.SmaaEdges]: 'smaaEdges', [PostPass.SmaaWeights]: 'smaaWeights', [PostPass.SmaaBlend]: 'smaaBlend',
  [PostPass.Plate]: 'plate', [PostPass.Seed]: 'seed', [PostPass.Flood]: 'flood',
  [PostPass.Transport]: 'transport', [PostPass.Bilateral]: 'bilateral', [PostPass.Material]: 'material',
  [PostPass.Coverage]: 'coverage', [PostPass.Guard]: 'guard', [PostPass.Upscale]: 'upscale', [PostPass.Finish]: 'finishPixel',
} as Partial<Record<PostPass, string>>;

export interface GPUFogSpec {
  grid: GPUSurface;
  gridPixels?: Uint8Array;
  gridVersion?: string;
  eyeX: number;
  eyeY: number;
  padPx: number;
  padY?: number;
  cols: number;
  rows: number;
  mode: number;
  logicalWidth?: number;
  logicalHeight?: number;
}

export interface GPURelayTransform {
  /** Presentation effects apply to this use, never to a shared filter input. */
  enhance?: boolean;
  smoothLight?: boolean;
  fog?: GPUFogSpec;
  /** Pixel-grid phase of a final world plate sampled at display resolution. */
  uv?: GPUSprite['uv'];
  /** Override output quad dimensions (used when cropping an overscanned world plate). */
  width?: number;
  height?: number;
  lightSource?: number;
  x?: number;
  y?: number;
  transform?: Transform;
  pivot?: [number, number];
  grid?: [number, number];
  tiles?: readonly [number, number][];
  clip?: SurfaceClip;
}

export type GPUPlaneOperation =
  | { type: 'sprites'; sprites: readonly GPUSprite[] }
  | ({ type: 'relay'; source: number; blend: number; colors?: readonly (readonly number[])[]; alpha?: number } & GPURelayTransform)
  | {
      type: 'group';
      x: number;
      y: number;
      width: number;
      height: number;
      operations: readonly GPUPlaneOperation[];
      filters?: readonly GPUPlaneFilter[];
      alpha?: number;
      blend?: number;
      transform?: Transform;
      pivot?: [number, number];
      clip?: SurfaceClip;
      cacheKey?: string;
    };

export interface GPUPlane {
  /** A visible master composites the enhanced game plate, including on a cache hit. */
  gameRelay?: boolean;
  authoredBloom?: boolean;
  /** This plane carries maptext, directly or through a render source. */
  hiDpi?: boolean;
  displayBacking?: boolean;
  /** True when the caller skipped populating operations to reuse a cached surface. */
  operationsElided?: boolean;
  /** Known transparent from the wire before cached operations are elided. */
  empty?: boolean;
  world?: boolean;
  overlay?: boolean;
  lighting?: boolean;
  id: number;
  width?: number;
  height?: number;
  /** Optional revision including all render-source and resource dependencies. */
  revision?: number;
  operations: readonly GPUPlaneOperation[];
  color?: readonly number[];
  filters?: readonly GPUPlaneFilter[];
  alpha?: number;
  blend?: number;
  /** Optional BYOND affine transform applied around the plane center. */
  transform?: Transform;
  /** A named target beginning with * is available to relays but not drawn. */
  target?: string;
}

export interface GPUColorStage {
  values: readonly number[];
  space?: number;
  preserveTransparent?: boolean;
}

export interface GPUBackend {
  readonly kind: GPUBackendKind;
  readonly hardware: boolean;
  readonly deviceLost?: boolean;
  readonly lossReason?: string;
  readonly canvas: HTMLCanvasElement;
  readonly gpuInfo: GpuInfo;
  lastGpuMs?: number;
  readonly localLightingBytes?: number;
  /** A busy presentation queue can keep its old pixels while the client
   * samples input, animations and subsequent views on the normal clock. */
  canPresentFrame?(): boolean;
  beginFrame?(timing: boolean): void;
  endFrame?(): void;
  localFilter?(target: GPUSurface, source: GPUSurface, filter: Extract<GPUPlaneFilter, { type: 'shadow' | 'bloom' }>,
    key: string, fieldOnly?: boolean): boolean;
  clearLocalFilters?(): void;
  worldShadow?(target: GPUSurface, scratch: GPUSurface, source: GPUSurface,
    filter: Extract<GPUPlaneFilter, { type: 'shadow' }>, key: string, origin: readonly [number, number, number?],
    fieldOnly: boolean): boolean;
  enableLocalLighting?(): void;
  regionLighting?: boolean;
  focusedLighting?: boolean;
  readonly supportsWorldShadow?: boolean;
  worldShadowReuse?: boolean;
  efficientPostFX?: boolean;
  surfaceWrite?(surface: GPUSurface): SurfaceWrite;
  surfaceBounds?(surface: GPUSurface): SurfaceBounds | undefined;
  regionSpatial?(surfaces: readonly GPUSurface[], source: GPUSurface,
    filter: Extract<GPUPlaneFilter, { type: 'shadow' | 'bloom' | 'blur' }>,
    damage?: SurfaceBounds, fieldOnly?: boolean): void;
  create(width: number, height: number, hdr?: boolean): GPUSurface;
  cascades?(target: GPUSurface, far: GPUSurface, plate: GPUSurface, distance: GPUSurface,
    history: GPUSurface, world: GPUSurface, tile: number, shift?: readonly number[]): void;
  post(target: GPUSurface, source: GPUSurface, auxiliary: GPUSurface, pass: PostPass, flags?: number, giScale?: number, walls?: WallTransform, elapsedSeconds?: number): void;
  destroy(surface: GPUSurface): void;
  clear(surface: GPUSurface, rgba?: [number, number, number, number]): void;
  /** Upload bottom-up RGBA. WebGPU also supports uploading a pixel rectangle. */
  upload(surface: GPUSurface, pixels: Uint8Array, region?: readonly [x: number, y: number, width: number, height: number]): void;
  uploadImage(surface: GPUSurface, image: HTMLCanvasElement | HTMLImageElement, premultiply?: boolean, origin?: readonly [number, number]): void;
  /** Upload a top-left sub-rectangle of an image directly on WebGPU without 2D canvas getImageData readback. */
  uploadImageRegion?(surface: GPUSurface, image: HTMLCanvasElement | HTMLImageElement,
    sourceRect: readonly [sx: number, sy: number, sw: number, sh: number], premultiply?: boolean, origin?: readonly [number, number]): void;
  /** Scale logical coordinates at vertex packing time, including the scissor. */
  sprites(target: GPUSurface, sprites: readonly GPUSprite[], clear?: boolean, sx?: number, sy?: number, damage?: SurfaceBounds): void;
  color(target: GPUSurface, source: GPUSurface, values: readonly number[], bounds?: [number, number, number, number], preserveTransparent?: boolean, space?: number, damage?: SurfaceBounds): void;
  /** Fuse two consecutive color filter stages into one RenderPass with exact RGBA8 intermediate rounding. */
  colorPair?(target: GPUSurface, source: GPUSurface, first: GPUColorStage, second: GPUColorStage, bounds?: [number, number, number, number], damage?: SurfaceBounds): void;
  blend(target: GPUSurface, source: GPUSurface, destination: GPUSurface, mode: number, alpha?: number): void;
  /** Blend a straight-alpha plane directly into an opaque world surface. */
  blendOpaque?(target: GPUSurface, source: GPUSurface, mode: number): void;
  /** Batch consecutive opaque-target plane composites into a single RenderPass. */
  blendOpaqueBatch?(target: GPUSurface, sprites: readonly GPUSprite[]): void;
  unpremultiply(target: GPUSurface, source: GPUSurface): void;
  premultiply(target: GPUSurface, source: GPUSurface): void;
  mask(target: GPUSurface, mask: GPUSurface, destination: GPUSurface, x?: number, y?: number, inverse?: boolean, swap?: boolean, damage?: SurfaceBounds): void;
  displace(target: GPUSurface, map: GPUSurface, destination: GPUSurface, x: number, y: number, size: number, flags?: number, mapUV?: GPUTextureRegion['uv']): void;
  outline(target: GPUSurface, source: GPUSurface, radius: number, square: boolean, color: readonly number[], sharp?: boolean, intermediate?: GPUSurface): void;
  shadow(target: GPUSurface, scratch: GPUSurface, source: GPUSurface, blur: number, x: number, y: number, color: readonly number[], offset?: number, scratch2?: GPUSurface, fieldOnly?: boolean): void;
  bloom(target: GPUSurface, source: GPUSurface, scratchA: GPUSurface, scratchB: GPUSurface, threshold: readonly [number, number, number], size: number, offset: number, alpha: number, fieldOnly?: boolean): void;
  blur(target: GPUSurface, scratch: GPUSurface, source: GPUSurface, size: number): void;
  effect(target: GPUSurface, source: GPUSurface, filter: GPUPlaneFilter, isPlane?: boolean): void;
  fogOfWar?(target: GPUSurface, source: GPUSurface, fog: GPUFogSpec): void;
  present(source: GPUSurface, size?: MapSize, sharp?: boolean, pass?: PostPass, flags?: number, auxiliary?: GPUSurface): void;
  readAsync(surface: GPUSurface): Promise<Uint8Array>;
  dispose(): void;
}

export const SPRITE_STRIDE = 30; // pos(3) + uv(2) + opacity(1) + colored(1) + mat4x4(16) + offset(4) + clip(3)
export const SPRITE_FLOATS = SPRITE_STRIDE * 6;
export const IDENTITY_COLOR = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0];

/** Integer pixel coverage for the scissor. Both GPU backends store row zero
 * at the bottom. A degenerate clip stays empty even at fractional positions. */
export function spriteScissor(clip: SurfaceClip, width: number, height: number, sx = 1, sy = 1,
  out: [number, number, number, number] = [0,0,0,0]): [number, number, number, number] {
  const x = clip[0] * sx, y = clip[1] * sy, w = clip[2] * sx, h = clip[3] * sy;
  const left = Math.max(0, Math.ceil(x - 0.5)), bottom = Math.max(0, Math.ceil(y - 0.5));
  const right = Math.min(width, Math.ceil(x + w - 0.5)), top = Math.min(height, Math.ceil(y + h - 0.5));
  if (left < right && bottom < top) {
    out[0] = left; out[1] = bottom; out[2] = right - left; out[3] = top - bottom;
  } else out.fill(0);
  return out;
}

export function sameSpriteClip(
  a: Readonly<SurfaceClip> | undefined,
  b: Readonly<SurfaceClip> | undefined,
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function writeSpriteVertex(
  out: Float32Array,
  pos: number,
  x: number,
  y: number,
  w: number,
  u: number,
  v: number,
  alpha: number,
  coloredFlag: number,
  matrix: readonly number[] | undefined,
  texSlot: number | undefined,
): number {
  out[pos] = x;
  out[pos + 1] = y;
  out[pos + 2] = w;
  out[pos + 3] = u;
  out[pos + 4] = v;
  out[pos + 5] = alpha;
  out[pos + 6] = coloredFlag;
  pos += 7;
  if (matrix) {
    for (let m = 0; m < 20; m++) out[pos + m] = matrix[m];
  }
  out[pos + 22] = 0; // zero W disables the oriented clip
  if (texSlot === undefined) return pos + 23;
  out[pos + 23] = texSlot;
  return pos + 24;
}

function packSpriteInstanceGeneral(
  out: Float32Array,
  pos: number,
  sprite: GPUSprite,
  coloredFlag: number,
  invW2: number,
  invH2: number,
  texSlot: number,
  scaleX: number,
  scaleY: number,
  matrixIndex: number,
  clipIndex: number,
  u0: number,
  v0: number,
  u1: number,
  v1: number,
): number {
  let x0: number, y0: number, w0: number;
  let x1: number, y1: number, w1: number;
  let x2: number, y2: number, w2: number;
  let x3: number, y3: number, w3: number;
  const corners = sprite.corners;
  if (corners && corners.length === 12) {
    w0 = corners[2]; x0 = corners[0] * scaleX * invW2 - w0; y0 = corners[1] * scaleY * invH2 - w0;
    w1 = corners[5]; x1 = corners[3] * scaleX * invW2 - w1; y1 = corners[4] * scaleY * invH2 - w1;
    w2 = corners[8]; x2 = corners[6] * scaleX * invW2 - w2; y2 = corners[7] * scaleY * invH2 - w2;
    w3 = corners[11]; x3 = corners[9] * scaleX * invW2 - w3; y3 = corners[10] * scaleY * invH2 - w3;
  } else {
    const xf = sprite.transform;
    const sx = sprite.x * scaleX, sy = sprite.y * scaleY;
    const sw = sprite.width * scaleX, sh = sprite.height * scaleY;
    if (xf) {
      const a = xf[0], b = xf[1] * scaleX / scaleY, c = xf[2] * scaleX;
      const d = xf[3] * scaleY / scaleX, e = xf[4], f = xf[5] * scaleY;
      const pivot = sprite.pivot;
      const px = pivot ? pivot[0] * scaleX : sx + sw * 0.5;
      const py = pivot ? pivot[1] * scaleY : sy + sh * 0.5;
      const lx0 = sx - px, lx1 = lx0 + sw, ly0 = sy - py, ly1 = ly0 + sh;
      x0 = (px + a * lx0 + b * ly0 + c) * invW2 - 1; y0 = (py + d * lx0 + e * ly0 + f) * invH2 - 1;
      x1 = (px + a * lx1 + b * ly0 + c) * invW2 - 1; y1 = (py + d * lx1 + e * ly0 + f) * invH2 - 1;
      x2 = (px + a * lx0 + b * ly1 + c) * invW2 - 1; y2 = (py + d * lx0 + e * ly1 + f) * invH2 - 1;
      x3 = (px + a * lx1 + b * ly1 + c) * invW2 - 1; y3 = (py + d * lx1 + e * ly1 + f) * invH2 - 1;
    } else {
      x0 = x2 = sx * invW2 - 1;
      x1 = x3 = (sx + sw) * invW2 - 1;
      y0 = y1 = sy * invH2 - 1;
      y2 = y3 = (sy + sh) * invH2 - 1;
    }
    w0 = w1 = w2 = w3 = 1;
  }
  out[pos] = x0; out[pos + 1] = y0; out[pos + 2] = w0;
  out[pos + 3] = x1; out[pos + 4] = y1; out[pos + 5] = w1;
  out[pos + 6] = x2; out[pos + 7] = y2; out[pos + 8] = w2;
  out[pos + 9] = x3; out[pos + 10] = y3; out[pos + 11] = w3;
  out[pos + 12] = u0; out[pos + 13] = v0; out[pos + 14] = u1; out[pos + 15] = v1;
  out[pos + 16] = sprite.alpha; out[pos + 17] = texSlot * 4 + coloredFlag;
  out[pos + 18] = matrixIndex; out[pos + 19] = clipIndex;
  return pos + 20;
}

/** Monomorphic 20-float instanced sprite packer with an axis-aligned fast path. */
export function packSpriteInstance(
  out: Float32Array,
  pos: number,
  sprite: GPUSprite,
  coloredFlag: number,
  invW2: number,
  invH2: number,
  texSlot: number,
  scaleX: number,
  scaleY: number,
  matrixIndex: number,
  clipIndex: number,
): number {
  const matrix = sprite.matrix;
  if (matrix !== undefined && matrix.length !== 20) throw new Error('Invalid sprite color matrix');
  const uv = sprite.uv;
  const u0 = uv !== undefined ? uv[0] : 0;
  const v0 = uv !== undefined ? uv[1] : 0;
  const u1 = uv !== undefined ? uv[2] : 1;
  const v1 = uv !== undefined ? uv[3] : 1;
  if (sprite.corners === undefined && sprite.transform === undefined) {
    const sx = scaleX === 1 ? sprite.x : sprite.x * scaleX;
    const sy = scaleY === 1 ? sprite.y : sprite.y * scaleY;
    const sw = scaleX === 1 ? sprite.width : sprite.width * scaleX;
    const sh = scaleY === 1 ? sprite.height : sprite.height * scaleY;
    const x0 = sx * invW2 - 1;
    const x1 = (sx + sw) * invW2 - 1;
    const y0 = sy * invH2 - 1;
    const y1 = (sy + sh) * invH2 - 1;
    out[pos] = x0; out[pos + 1] = y0; out[pos + 2] = 1;
    out[pos + 3] = x1; out[pos + 4] = y0; out[pos + 5] = 1;
    out[pos + 6] = x0; out[pos + 7] = y1; out[pos + 8] = 1;
    out[pos + 9] = x1; out[pos + 10] = y1; out[pos + 11] = 1;
    out[pos + 12] = u0; out[pos + 13] = v0; out[pos + 14] = u1; out[pos + 15] = v1;
    out[pos + 16] = sprite.alpha; out[pos + 17] = texSlot * 4 + coloredFlag;
    out[pos + 18] = matrixIndex; out[pos + 19] = clipIndex;
    return pos + 20;
  }
  return packSpriteInstanceGeneral(
    out, pos, sprite, coloredFlag, invW2, invH2, texSlot, scaleX, scaleY, matrixIndex, clipIndex, u0, v0, u1, v1,
  );
}

/** Pack a sprite's four indexed corners or its six triangle vertices. */
export function packSpriteVertices(
  out: Float32Array,
  pos: number,
  sprite: GPUSprite,
  coloredFlag: number,
  invW2: number,
  invH2: number,
  texSlot?: number,
  scaleX = 1,
  scaleY = 1,
  indexed = false,
  matrixIndex?: number,
  clipIndex = -1,
): number {
  if (matrixIndex !== undefined) {
    return packSpriteInstance(out, pos, sprite, coloredFlag, invW2, invH2, texSlot ?? 0, scaleX, scaleY, matrixIndex, clipIndex);
  }
  const matrix = sprite.matrix;
  if (matrix && matrix.length !== 20) throw new Error('Invalid sprite color matrix');
  const uv = sprite.uv;
  const u0 = uv ? uv[0] : 0;
  const v0 = uv ? uv[1] : 0;
  const u1 = uv ? uv[2] : 1;
  const v1 = uv ? uv[3] : 1;
  const alpha = sprite.alpha;

  let x0: number, y0: number, w0: number;
  let x1: number, y1: number, w1: number;
  let x2: number, y2: number, w2: number;
  let x3: number, y3: number, w3: number;

  const corners = sprite.corners;
  if (corners && corners.length === 12) {
    w0 = corners[2]; x0 = corners[0] * scaleX * invW2 - w0; y0 = corners[1] * scaleY * invH2 - w0;
    w1 = corners[5]; x1 = corners[3] * scaleX * invW2 - w1; y1 = corners[4] * scaleY * invH2 - w1;
    w2 = corners[8]; x2 = corners[6] * scaleX * invW2 - w2; y2 = corners[7] * scaleY * invH2 - w2;
    w3 = corners[11]; x3 = corners[9] * scaleX * invW2 - w3; y3 = corners[10] * scaleY * invH2 - w3;
  } else {
    const xf = sprite.transform;
    const sx = scaleX === 1 ? sprite.x : sprite.x * scaleX;
    const sy = scaleY === 1 ? sprite.y : sprite.y * scaleY;
    const sw = scaleX === 1 ? sprite.width : sprite.width * scaleX;
    const sh = scaleY === 1 ? sprite.height : sprite.height * scaleY;
    if (xf) {
      const a = xf[0], b = xf[1] * scaleX / scaleY, c = xf[2] * scaleX;
      const d = xf[3] * scaleY / scaleX, e = xf[4], f = xf[5] * scaleY;
      const pivot = sprite.pivot;
      const px = pivot ? pivot[0] * scaleX : sx + sw * 0.5;
      const py = pivot ? pivot[1] * scaleY : sy + sh * 0.5;
      const lx0 = sx - px, lx1 = lx0 + sw, ly0 = sy - py, ly1 = ly0 + sh;
      x0 = (px + a * lx0 + b * ly0 + c) * invW2 - 1; y0 = (py + d * lx0 + e * ly0 + f) * invH2 - 1;
      x1 = (px + a * lx1 + b * ly0 + c) * invW2 - 1; y1 = (py + d * lx1 + e * ly0 + f) * invH2 - 1;
      x2 = (px + a * lx0 + b * ly1 + c) * invW2 - 1; y2 = (py + d * lx0 + e * ly1 + f) * invH2 - 1;
      x3 = (px + a * lx1 + b * ly1 + c) * invW2 - 1; y3 = (py + d * lx1 + e * ly1 + f) * invH2 - 1;
    } else {
      x0 = x2 = sx * invW2 - 1;
      x1 = x3 = (sx + sw) * invW2 - 1;
      y0 = y1 = sy * invH2 - 1;
      y2 = y3 = (sy + sh) * invH2 - 1;
    }
    w0 = w1 = w2 = w3 = 1;
  }

  pos = writeSpriteVertex(out, pos, x0, y0, w0, u0, v0, alpha, coloredFlag, matrix, texSlot);
  pos = writeSpriteVertex(out, pos, x1, y1, w1, u1, v0, alpha, coloredFlag, matrix, texSlot);
  pos = writeSpriteVertex(out, pos, x2, y2, w2, u0, v1, alpha, coloredFlag, matrix, texSlot);
  if (!indexed) {
    pos = writeSpriteVertex(out, pos, x2, y2, w2, u0, v1, alpha, coloredFlag, matrix, texSlot);
    pos = writeSpriteVertex(out, pos, x1, y1, w1, u1, v0, alpha, coloredFlag, matrix, texSlot);
  }
  pos = writeSpriteVertex(out, pos, x3, y3, w3, u1, v1, alpha, coloredFlag, matrix, texSlot);
  const clip = sprite.clip;
  if (clip?.length === 10) {
    const x = clip[0] * scaleX, y = clip[1] * scaleY;
    const dx = clip[4] * scaleX, dy = clip[5] * scaleY;
    const ux = clip[6] * scaleX, uy = clip[7] * scaleY;
    const vx = clip[8] * scaleX, vy = clip[9] * scaleY;
    const det = ux * vy - uy * vx;
    // Homogeneous clip coordinates interpolate correctly even on projective quads.
    const stride = SPRITE_STRIDE + Number(texSlot !== undefined);
    for (let i = pos - (indexed ? 4 : 6) * stride; i < pos; i += stride) {
      const w = out[i + 2];
      const lx = (out[i] + w) / invW2 - (x + dx) * w;
      const ly = (out[i + 1] + w) / invH2 - (y + dy) * w;
      out[i + 27] = (lx * vy - ly * vx) / det;
      out[i + 28] = (ly * ux - lx * uy) / det;
      out[i + 29] = w;
    }
  }
  return pos;
}
