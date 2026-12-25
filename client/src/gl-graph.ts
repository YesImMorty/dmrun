import { cacheKey as structuralKey } from './render-cache.js';
import { spriteDamage, unionDamage } from './plane-damage.js';
import { isEmptyBounds, type SurfaceBounds } from './gpu-sprite-bounds.js';
import { hasBeams, UltraWorld, upscalerMode } from './ultra-pipeline.js';
import { qualityPreset, worldBackingSize, worldEffects, protectPresentation, reconstructsWorldPixels, type MapSize, type GraphicsQuality } from './graphics-quality.js';
import { IDENTITY_COLOR, displacementRegion, PostPass, scaleGPUTransform } from './gpu-types.js';
import { colorMatrix, type Color } from './color.js';
import { bloomOptions, hasAuthoredBloom } from './filter-bloom.js';
import type { AppearanceFilter } from './protocol.js';
import type { GPUFallback, GPUResult, GPUTextureRegion, GPUBackend, GPUPlane, GPUPlaneFilter, GPUPlaneOperation, GPUSprite, GPUSurface } from './gpu-types.js';

export type GLSurface = GPUSurface;
export type GLSprite = GPUSprite;
export type GLPlaneOperation = GPUPlaneOperation;
export type GLPlaneFilter = GPUPlaneFilter;
export type GLPlane = GPUPlane;

export function gpuBlendFallback(blend = 0): GPUFallback | null {
  if (blend === 0 || blend === 1) return null;
  if (!Number.isFinite(blend)) return { code: 'non_finite_param', detail: 'blend' };
  return Number.isInteger(blend) && blend >= 0 && blend <= 5 ? null : { code: 'unsupported_blend', detail: String(blend) };
}

function numericFallback<T extends object>(value: T, label: string): GPUFallback | null {
  for (const key in value) {
    const v = value[key];
    if (typeof v === 'number' && !Number.isFinite(v)) return { code: 'non_finite_param', detail: `${label}.${key}` };
    if (Array.isArray(v)) for (const n of v) {
      if (typeof n === 'number' && !Number.isFinite(n)) return { code: 'non_finite_param', detail: `${label}.${key}` };
    }
  }
  return null;
}

function filterFallback(f: GPUPlaneFilter): GPUFallback | null {
  const numeric = numericFallback(f, f.type);
  if (numeric) return numeric;
  switch (f.type) {
    case 'outline':
      if (Number.isInteger(f.radius) && f.radius >= 1 && f.radius <= 16 && f.color.length === 4) return null;
      break;
    case 'shadow':
      if (f.blur >= 0 && f.blur <= 32 && (f.offset ?? 0) <= 16 && f.color.length === 4) return null;
      break;
    case 'bloom':
      if (f.offset <= 32 && f.size <= 64) return null; // 3 sigma fits the 96-tap radius
      break;
    case 'color':
      if (f.matrix.length === 20) return null;
      break;
    case 'layer':
      if ((!f.matrix || f.matrix.length === 20) && (!f.transform || f.transform.length === 6)) return gpuBlendFallback(f.blend);
      break;
    case 'displace': case 'mask': case 'rays': case 'wave': case 'ripple': case 'blur':
    case 'angular_blur': case 'radial_blur': case 'motion_blur':
      return null;
  }
  const detail = f.type === 'outline' ? `outline radius ${f.radius} (1..16) or color`
    : f.type === 'shadow' ? `shadow blur ${f.blur} (0..32), offset ${f.offset ?? 0} (max 16) or color`
    : f.type === 'bloom' ? `bloom size ${f.size} (max 64), offset ${f.offset} (max 32)`
    : f.type;
  return { code: 'unsupported_filter', detail };
}

function filterColor(color: Color | number | undefined): Color | undefined {
  if (typeof color !== 'number') return color;
  return '#' + (Math.round(color) & 0xffffff).toString(16).padStart(6, '0');
}

function rgba(value: Color | undefined, fallback: string): number[] {
  const color = colorMatrix(typeof value === 'string' ? value : fallback) ?? colorMatrix(fallback)!;
  return [color[0], color[5], color[10], color[15]];
}

/** Compile wire filters before allocating targets. Keep file paths symbolic
 * until the graph requests the current frame from its texture cache. */
export function compileGPUFilters(
  filters: readonly AppearanceFilter[], sourceFor: (name: string) => number | undefined,
  iconMaskFor?: (path: string) => number | null | undefined,
): GPUResult<GPUPlaneFilter[]> {
  const result: GPUPlaneFilter[] = [];
  for (const f of filters) {
    const numeric = numericFallback(f, f.type ?? 'filter');
    if (numeric) return { ok: false, reason: numeric };
    const { x = 0, y = 0, flags = 0, offset = 0 } = f;
    let filter: GPUPlaneFilter;
    switch (f.type) {
      case 'displace':
      case 'alpha':
      case 'layer': {
        if (!f.render_source && !f.icon) continue;
        if (f.type === 'displace' && !f.render_source && f.icon) {
          filter = { type: 'displace', icon: f.icon, x, y, flags, size: f.size ?? 32 };
          break;
        }
        const source = f.render_source ? sourceFor(f.render_source) : iconMaskFor?.(f.icon!);
        // The browser can receive a filter before it finishes loading its DMI.
        // Like Canvas, draw without the mask until that resource is available.
        if (source === null) continue;
        if (source === undefined) return { ok: false, reason: { code: 'missing_resource', detail: f.render_source || f.icon! } };
        if (f.type === 'layer') {
          const color = filterColor(f.color);
          const matrix = color === undefined ? undefined : colorMatrix(color);
          if (matrix === null) return { ok: false, reason: { code: 'unsupported_filter', detail: 'layer.color' } };
          filter = { type: 'layer', source, x, y, underlay: !!(flags & 2), blend: f.blend_mode ?? 0,
            matrix, transform: f.transform };
        } else {
          filter = f.type === 'displace' ? { type: 'displace', source, x, y, flags, size: f.size ?? 32 }
            : { type: 'mask', source, x, y, inverse: !!(flags & 1), swap: !!(flags & 2) };
        }
        break;
      }
      case 'color': {
        const color = filterColor(f.color);
        if (color === undefined) continue;
        const matrix = colorMatrix(color);
        if (!matrix) return { ok: false, reason: { code: 'unsupported_filter', detail: 'color.matrix' } };
        filter = { type: 'color', matrix, space: f.space ?? 0 };
        break;
      }
      case 'outline': {
        const radius = Math.ceil(f.size ?? 1);
        if (radius <= 0) continue;
        filter = { type: 'outline', radius, square: !!(flags & 2), sharp: !!(flags & 1), color: rgba(filterColor(f.color), '#000000') };
        break;
      }
      case 'drop_shadow':
        if ((f.size ?? 0) < 0) continue;
        filter = { type: 'shadow', blur: f.size ?? 0, x: f.x ?? 1, y: f.y ?? -1, offset, color: rgba(filterColor(f.color), '#00000080') };
        break;
      case 'bloom': {
        const options = bloomOptions(f);
        if (!options) continue;
        filter = { type: 'bloom', ...options };
        break;
      }
      case 'blur': filter = { type: 'blur', size: Math.max(0, f.size ?? 1) }; break;
      case 'wave': filter = { type: 'wave', x, y, flags, size: f.size ?? 2, offset }; break;
      case 'ripple':
        filter = { type: 'ripple', x, y, flags, size: f.size ?? 2, repeat: f.repeat ?? 2, radius: f.radius ?? 0, falloff: f.falloff ?? 1 };
        break;
      case 'rays':
        filter = { type: 'rays', x, y, flags: f.flags ?? 3, size: f.size ?? 16, offset, color: rgba(filterColor(f.color), '#ffffff'),
          density: f.density ?? 20, threshold: Number(f.threshold ?? 0.5), factor: f.factor ?? 0 };
        break;
      case 'angular_blur': case 'radial_blur': filter = { type: f.type, x, y, size: f.size ?? 1 }; break;
      case 'motion_blur': filter = { type: f.type, x, y }; break;
      default: return { ok: false, reason: { code: 'unsupported_filter', detail: String(f.type) } };
    }
    const reason = filterFallback(filter);
    if (reason) return { ok: false, reason };
    result.push(filter);
  }
  return { ok: true, value: result };
}

export function finiteVector(values: readonly number[] | undefined): boolean {
  if (values) for (let i = 0; i < values.length; i++) if (!Number.isFinite(values[i])) return false;
  return true;
}

function geometryFallback(op: {
  x?: number; y?: number; alpha?: number; width?: number; height?: number; transform?: readonly number[];
  clip?: readonly number[]; pivot?: readonly number[]; matrix?: readonly number[]; corners?: readonly number[]; uv?: readonly number[];
}): GPUFallback | null {
  if (Number.isFinite(op.x ?? 0) && Number.isFinite(op.y ?? 0) && Number.isFinite(op.alpha ?? 1)
      && Number.isFinite(op.width ?? 0) && Number.isFinite(op.height ?? 0)
      && finiteVector(op.transform) && finiteVector(op.clip) && finiteVector(op.pivot)
      && finiteVector(op.matrix) && finiteVector(op.corners) && finiteVector(op.uv)) return null;
  return { code: 'non_finite_param', detail: 'draw geometry or color' };
}

type IconResolver = (path: string) => GPUTextureRegion | null | undefined;

/** Return the first frame-local failure before drawing or caching any plane. */
export function preflightGPUGraph(planes: readonly GPUPlane[], iconReady?: (path: string) => boolean,
  checkedBatches?: ReadonlySet<GPUPlaneOperation>): GPUFallback | null {
  const byId = new Map<number, GPUPlane>();
  for (const plane of planes) byId.set(plane.id, plane);
  const state = new Map<number, 'active' | 'done'>();
  function checkFilters(filters?: readonly GPUPlaneFilter[]): GPUFallback | null {
    if (!filters) return null;
    for (const f of filters) {
      const reason = filterFallback(f);
      if (reason) return reason;
      if (f.type === 'displace' && f.icon !== undefined) {
        if (!iconReady?.(f.icon)) return { code: 'missing_resource', detail: f.icon };
      } else if (f.type === 'mask' || f.type === 'displace' || f.type === 'layer') {
        const dependency = visit(f.source);
        if (dependency) return dependency;
      }
    }
    return null;
  }
  function checkOps(operations: readonly GPUPlaneOperation[]): GPUFallback | null {
    for (const op of operations) {
      if (op.type === 'sprites') {
        if (checkedBatches?.has(op)) continue;
        for (const sprite of op.sprites) {
          const reason = gpuBlendFallback(sprite.blend) ?? geometryFallback(sprite);
          if (reason) return reason;
        }
      } else {
        const reason = gpuBlendFallback(op.blend) ?? geometryFallback(op) ?? (op.type === 'relay'
          ? visit(op.source) ?? (op.lightSource !== undefined ? visit(op.lightSource) : null)
          : checkFilters(op.filters) ?? checkOps(op.operations));
        if (reason) return reason;
      }
    }
    return null;
  }
  function visit(id: number): GPUFallback | null {
    const status = state.get(id);
    if (status === 'done') return null;
    if (status === 'active') return { code: 'cycle_detected', detail: String(id), plane: id };
    const plane = byId.get(id);
    if (!plane) return { code: 'missing_resource', detail: `plane ${id}` };
    state.set(id, 'active');
    const reason = gpuBlendFallback(plane.blend) ?? geometryFallback(plane)
      ?? (plane.color ? filterFallback({ type: 'color', matrix: plane.color }) : null) ?? checkFilters(plane.filters) ?? checkOps(plane.operations);
    state.set(id, 'done');
    return reason && { plane: id, ...reason };
  }
  for (const plane of planes) {
    if (plane.target?.startsWith('*')) continue;
    const reason = visit(plane.id);
    if (reason) return reason;
  }
  return null;
}

const ALPHA_MATRIX = (alpha: number) => [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,alpha, 0,0,0,0];

export function colorMatrixHasOffset(matrix?: readonly number[]): boolean {
  return !!matrix && (matrix[16] !== 0 || matrix[17] !== 0 || matrix[18] !== 0 || matrix[19] !== 0);
}

export function filterCanMaterialize(filter: GPUPlaneFilter): boolean {
  return filter.type === 'layer' || (filter.type === 'color' && colorMatrixHasOffset(filter.matrix));
}

/** Fuse consecutive RGB color matrices when the first cannot exceed [0, 1],
 * making the intermediate clamp a mathematical no-op. */
function composeColorMatricesIfSafe(m1: readonly number[], m2: readonly number[]): number[] | null {
  for (let k = 0; k < 4; k++) {
    let minY = m1[16 + k], maxY = m1[16 + k];
    for (let j = 0; j < 4; j++) {
      const v = m1[j * 4 + k];
      if (v < 0) minY += v;
      else maxY += v;
    }
    if (minY < -1e-5 || maxY > 1 + 1e-5) return null;
  }
  const out = new Array<number>(20);
  for (let j = 0; j < 4; j++) {
    for (let o = 0; o < 4; o++) {
      out[j * 4 + o] = m1[j * 4] * m2[o] + m1[j * 4 + 1] * m2[4 + o]
        + m1[j * 4 + 2] * m2[8 + o] + m1[j * 4 + 3] * m2[12 + o];
    }
  }
  for (let o = 0; o < 4; o++) {
    out[16 + o] = m2[16 + o] + m1[16] * m2[o] + m1[17] * m2[4 + o]
      + m1[18] * m2[8 + o] + m1[19] * m2[12 + o];
  }
  return out;
}

type PlaneSize = (id: number) => MapSize;

function scaleFilter(filter: GPUPlaneFilter, sx: number, sy: number): GPUPlaneFilter {
  if (sx === 1 && sy === 1) return filter;
  const scale = Math.max(sx, sy);
  switch (filter.type) {
    case 'color': return filter;
    case 'mask': return { ...filter, x: (filter.x ?? 0) * sx, y: (filter.y ?? 0) * sy };
    case 'layer': return { ...filter, x: filter.x * sx, y: filter.y * sy, transform: scaleGPUTransform(filter.transform, sx, sy) };
    case 'outline': return { ...filter, radius: Math.min(16, Math.ceil(filter.radius * scale)) };
    case 'shadow': return { ...filter, x: filter.x * sx, y: filter.y * sy, blur: Math.min(32, filter.blur * scale), offset: (filter.offset ?? 0) * scale };
    case 'bloom': return { ...filter, size: filter.size * scale, offset: filter.offset * scale };
    case 'blur': return { ...filter, size: filter.size * scale };
    case 'wave': return { ...filter, x: filter.x * sx, y: filter.y * sy, size: filter.size * scale };
    case 'ripple': return { ...filter, x: filter.x * sx, y: filter.y * sy, size: filter.size * scale, radius: filter.radius * scale, repeat: filter.repeat * scale };
    case 'rays': return { ...filter, x: filter.x * sx, y: filter.y * sy, size: filter.size * scale };
    case 'displace': return { ...filter, x: filter.x * sx, y: filter.y * sy, size: filter.size * scale };
    case 'motion_blur':
    case 'angular_blur': return { ...filter, x: filter.x * sx, y: filter.y * sy };
    case 'radial_blur': return { ...filter, x: filter.x * sx, y: filter.y * sy, size: filter.size * Math.min(sx, sy) };
  }
}

/** Render a dependency graph without transferring intermediate pixels to the CPU.
 * The caller owns sprite textures. The returned surface remains valid until the
 * next render or disposal. */
const REGION_CACHE_LIMIT = 128 * 1024 * 1024;
const REGION_IDLE_FRAMES = 60;


export class GLPlaneGraph {
  private pool: GPUSurface[] = [];
  private relayGrades = new Map<GPUSurface, Map<GPUSurface | undefined, GPUSurface>>();
  private relayGradesNoSmaa = new Map<GPUSurface, Map<GPUSurface | undefined, GPUSurface>>();
  private readonly retainedSurfaces = new Set<GPUSurface>();
  private readonly regionPlanes = new Map<string, {
    surface: GPUSurface; snapshots: ReturnType<typeof spriteDamage>['snapshots']; lastEpoch: number;
  }>();
  private readonly regionFilters = new Map<string, {
    surfaces: GPUSurface[]; source: GPUSurface; revision: number; encoding: boolean; signature: string; lastEpoch: number;
  }>();
  private readonly regionPointwise = new Map<string, {
    surface: GPUSurface; inputs: [GPUSurface, number, boolean][]; signature: string; lastEpoch: number;
  }>();
  private regionBytes = 0;
  worldOrigin?: readonly [number, number];
  private priorRasterOrigin?: readonly [number, number];
  private focusedPlanes?: ReadonlySet<number>;

  private shadowDependencies(planes: readonly GPUPlane[]): Set<number> {
    const focused = new Set<number>();
    const prior = this.priorRasterOrigin, current = this.worldOrigin;
    this.priorRasterOrigin = current;
    if (!prior || !current || prior[0] !== current[0] || prior[1] !== current[1] ||
        this.quality.resolutionScale !== 'auto-integer') return focused;

    const byId = new Map(planes.map(plane => [plane.id, plane]));
    for (const plane of planes) {
      if (plane.overlay || plane.hiDpi || !plane.filters?.some(filter => filter.type === 'shadow' && filter.blur > 0)) continue;
      focused.add(plane.id);
      for (const operation of plane.operations) {
        if (operation.type !== 'relay') continue;
        focused.add(operation.source);
        for (const input of byId.get(operation.source)?.operations ?? []) {
          if (input.type === 'relay') focused.add(input.source);
        }
      }
    }
    return focused;
  }

  private tracksRegions(id: number): boolean {
    return !!this.gpu.regionLighting && (!this.gpu.focusedLighting || !!this.focusedPlanes?.has(id));
  }



  private releaseRetained(surface: GPUSurface): void {
    this.retainedSurfaces.delete(surface);
    this.regionBytes -= surface.width * surface.height * 4;
    // A cached alias owns the final image until its normal revision eviction.
    if (!this.references.has(surface)) this.gpu.destroy(surface);
  }

  private releaseRegions(idleFrames: number, required = REGION_CACHE_LIMIT): void {
    for (const [key, entry] of this.regionPlanes) {
      if (this.regionBytes + required <= REGION_CACHE_LIMIT) return;
      if (this.epoch - entry.lastEpoch < idleFrames) continue;
      this.regionPlanes.delete(key);
      this.releaseRetained(entry.surface);
    }
    for (const [key, entry] of this.regionFilters) {
      if (this.regionBytes + required <= REGION_CACHE_LIMIT) return;
      if (this.epoch - entry.lastEpoch < idleFrames) continue;
      this.regionFilters.delete(key);
      for (const surface of entry.surfaces) this.releaseRetained(surface);
    }
    for (const [key, entry] of this.regionPointwise) {
      if (this.regionBytes + required <= REGION_CACHE_LIMIT) return;
      if (this.epoch - entry.lastEpoch < idleFrames) continue;
      this.regionPointwise.delete(key);
      this.releaseRetained(entry.surface);
    }
  }

  private reserveRegion(bytes: number): boolean {
    if (this.regionBytes + bytes > REGION_CACHE_LIMIT) this.releaseRegions(2, bytes);
    return this.regionBytes + bytes <= REGION_CACHE_LIMIT;
  }

  private compositePlane(w: number, h: number, sprites: readonly GPUSprite[], sx: number, sy: number,
    planeId?: number): { surface: GPUSurface; owned: boolean } {
    const key = `${planeId}/${w}x${h}`;
    if (planeId !== undefined && this.tracksRegions(planeId) && this.gpu.surfaceWrite && this.gpu.surfaceBounds &&
        sx === 1 && sy === 1 && w * h >= 256 * 256 && sprites.length <= 512) {
      const old = this.regionPlanes.get(key);
      const bytes = w * h * 4;
      if (old || this.reserveRegion(bytes)) {
        const surface = old?.surface ?? this.gpu.create(w, h);
        const { snapshots, region } = spriteDamage(sprites, w, h,
          image => this.gpu.surfaceWrite!(image), image => this.gpu.surfaceBounds!(image), old?.snapshots);
        if (!region || !isEmptyBounds(region)) {
          const area = region && (region[2] - region[0]) * (region[3] - region[1]);
          this.gpu.sprites(surface, sprites, true, 1, 1, area !== undefined && area < w * h * 0.8 ? region : undefined);
        }
        if (!old) {
          this.retainedSurfaces.add(surface);
          this.regionBytes += bytes;
        }
        this.regionPlanes.set(key, { surface, snapshots, lastEpoch: this.epoch });
        return { surface, owned: false };
      }
    }
    const surface = this.takeFor(w, h);
    this.gpu.sprites(surface, sprites, true, sx, sy);
    return { surface, owned: true };
  }

  private pinnedGrades = new Set<GPUSurface>();
  private used = new Set<GPUSurface>();
  private sizedPool = new Map<string, GPUSurface[]>();
  private usedSized = new Set<GPUSurface>();
  private sizedPoolBytes = 0;
  private cache = new Map<number, { revision: number; surface: GPUSurface | null; hud?: GPUSurface | null }>();
  private references = new Map<GPUSurface, number>();
  private cacheBytes = 0;
  private groupCache = new Map<string, { epoch: number; surface: GPUSurface; bytes: number }>();
  private groupCacheBytes = 0;
  private epoch = 0;
  private highlights = new Map<string, { half: GPUSurface; blur: GPUSurface }>();
  private readonly ultra: UltraWorld;
  private authoredBloom = false;
  private hudGuard?: GPUSurface;

  present(source: GPUSurface, size: MapSize): void {
    if (protectPresentation(this.quality)) this.ultra.present(source, size, this.quality, this.hudGuard);
    else this.gpu.present(source, size, this.quality.antiAliasing === 'sharp-bilinear');
  }

  private planeVersions = new Map<number, number>();
  private worldVersion(id: number): string | undefined {
    const revision = this.planeVersions.get(id);
    return revision === undefined ? undefined : `${id}:${revision}`;
  }

  lighting?: import('./gpu-types.js').LightingFrame;
  physicalMotion = false;
  walls?: import('./gpu-types.js').WallGrid;
  setAdaptiveFast(enabled: boolean): void {
    this.ultra.adaptiveFast = enabled;
  }
  setRapidMotion(enabled: boolean): void {
    this.ultra.rapidMotion = enabled;
  }
  private packedLights = new Set<GPUSurface>();
  private lightInputs = new Map<number, GPUSurface>();
  private emissivePlanes = new Set<number>();
  private specularMaskPlanes = new Set<number>();
  private padded = new Map<number, MapSize>();

  private wallGrid(id?: number) {
    const walls = this.walls, size = id === undefined ? undefined : this.padded.get(id);
    if (!walls || !size) return walls;
    const transform = [size.width, size.height, (size.width-this.width)/2, (size.height-this.height)/2] as const;
    const baseVersion = walls.version.split('|t=')[0];
    return { ...walls, transform, version: `${baseVersion}|t=${transform.join(',')}` };
  }

  private smaaPass(source: GPUSurface, smooth: boolean): GPUSurface {
    const edges = this.takeFor(source.width, source.height);
    const weights = this.takeFor(source.width, source.height);
    this.gpu.post(edges, source, source, PostPass.SmaaEdges);
    this.gpu.post(weights, edges, edges, PostPass.SmaaWeights);
    this.release(edges);
    const result = this.takeFor(source.width, source.height);
    this.gpu.post(result, source, weights, PostPass.SmaaBlend);
    this.release(weights);
    return smooth ? this.smoothText(result, true) : result;
  }

  private worldPass(input: GPUSurface, light?: GPUSurface, worldRevision?: string, id?: number, skipSmaa = false, lightRevision?: string): GPUSurface {
    const webglFast = this.gpu.kind === 'webgl' && this.ultra.adaptiveFast;
    this.ultra.walls = this.wallGrid(id);
    const size = id === undefined ? undefined : this.padded.get(id);
    this.ultra.lighting = size && this.lighting ? { ...this.lighting,
      transform: [size.width,size.height,(size.width-this.width)/2,(size.height-this.height)/2] } : this.lighting;
    this.ultra.plane = id;
    const packed = !!light && this.packedLights.has(light);
    this.ultra.packedLight = packed;
    let source = input;
    const { bloom, tonemap, antiAliasing } = this.quality;
    const runShade = !webglFast && (this.quality.gi2d || hasBeams(this.quality, this.lighting?.lights));
    // On WebGL2, a premultiplied non-opaque pixel-art world surface forces 4-tap software
    // unpremultiply inside every sampleStraight() call across GI/Bloom/Combine/Upscale.
    // Convert once to straight RGBA before multi-pass post-processing.
    if (this.gpu.kind === 'webgl' && source.premultiplied && !source.opaque && !source.smooth
        && (runShade || bloom !== 'off' || tonemap === 'aces')) {
      const straight = this.takeFor(source.width, source.height);
      this.gpu.unpremultiply(straight, source);
      source = straight;
    }
    if (runShade) {
      const cached = worldRevision !== undefined
        ? this.ultra.cachedShade(source, light, this.quality, worldRevision, () => this.takeFor(source.width, source.height), lightRevision) : undefined;
      let next: GPUSurface;
      if (cached) next = cached;
      else {
        next = this.takeFor(source.width, source.height);
        this.ultra.shade(next, source, light, this.quality);
      }
      if (source !== input && next !== source) this.release(source);
      source = next;
      if (input.smooth) source = this.smoothText(source, true);
    }
    if (bloom !== 'off' || tonemap === 'aces') {
      let glow = source;
      if (bloom !== 'off') {
        const { width, height } = source;
        const hKey = `${width}x${height}`;
        let entry = this.highlights.get(hKey);
        if (!entry) {
          if (this.highlights.size >= 4) this.clearHighlight();
          const half = this.gpu.create(Math.ceil(width / 2), Math.ceil(height / 2), true);
          const blur = this.gpu.create(half.width, half.height, true);
          entry = { half, blur };
          this.highlights.set(hKey, entry);
        }
        const { half, blur } = entry;
        this.gpu.post(half, source, packed ? light! : source, PostPass.Extract, Number(packed));
        this.gpu.post(blur, half, half, PostPass.Kawase);
        glow = blur;
      }
      const graded = this.takeFor(source.width, source.height);
      const flags = Number(bloom !== 'off') | (Number(tonemap === 'aces') << 1)
        | (Number(bloom === 'medium') << 2) | (Number(this.authoredBloom) << 3);
      this.gpu.post(graded, source, glow, PostPass.Combine, flags);
      if (input !== source) this.release(source);
      source = graded;
    }
    if (skipSmaa || webglFast || antiAliasing !== 'smaa') return input.smooth && source !== input ? this.smoothText(source, true) : source;
    const result = this.smaaPass(source, !!input.smooth);
    if (input !== source) this.release(source);
    return result;
  }

  private clearHighlight(): void {
    for (const entry of this.highlights.values()) {
      this.gpu.destroy(entry.half);
      this.gpu.destroy(entry.blur);
    }
    this.highlights.clear();
  }

  private lightPass(source: GPUSurface, id?: number): GPUSurface {
    const result = this.takeFor(source.width, source.height);
    const walls = this.wallGrid(id);
    this.gpu.post(result, source, walls?.grid ?? source, PostPass.Lighting, Number(!!walls), undefined, walls?.transform);
    return source.smooth ? this.smoothText(result, true) : result;
  }

  private upscale(source: GPUSurface, width: number, height: number, protectedPixels?: GPUSurface): GPUSurface {
    if (width === source.width && height === source.height) return source;
    const result = this.takeFor(width, height);
    const mode = upscalerMode(this.quality.antiAliasing);
    if (source.smooth) {
      this.gpu.sprites(result, [{ image: source, x: 0, y: 0, width, height, alpha: 1, blend: 0 }]);
      result.smooth = true;
    } else if (mode) {
      this.gpu.post(result, source, protectedPixels ?? source, PostPass.Upscale, mode | (protectedPixels ? 4 : 0));
    } else this.gpu.color(result, source, IDENTITY_COLOR);
    return result;
  }

  /** Every linearly sampled text surface carries premultiplied texels. Apply
   * this after filters or color matrices, which produce straight RGBA. */
  private smoothText(surface: GPUSurface, owned: boolean): GPUSurface {
    if (surface.smooth) return surface;
    if (owned && surface.premultiplied) {
      surface.smooth = true;
      return surface;
    }
    const result = this.takeFor(surface.width, surface.height);
    this.gpu.premultiply(result, surface);
    result.smooth = true;
    if (owned) this.release(surface);
    return result;
  }

  constructor(private gpu: GPUBackend, private width: number, private height: number, private cacheLimit = 128 * 1024 * 1024, private groupLimit = 64 * 1024 * 1024,
    private readonly quality: GraphicsQuality = qualityPreset('original')) { this.ultra = new UltraWorld(gpu); }

  private take(): GPUSurface {
    const surface = this.pool.pop() ?? this.gpu.create(this.width, this.height);
    surface.smooth = false;
    this.used.add(surface);
    return surface;
  }
  private release(surface: GPUSurface): void {
    if (this.pinnedGrades.has(surface)) return;
    if (this.used.delete(surface)) this.pool.push(surface);
    else this.releaseSized(surface);
  }
  private takeFor(w: number, h: number): GPUSurface {
    if (w === this.width && h === this.height) return this.take();
    const key = `${w}x${h}`, bucket = this.sizedPool.get(key);
    let surface = bucket?.pop();
    if (surface) this.sizedPoolBytes -= w * h * 4;
    else surface = this.gpu.create(w, h);
    surface.smooth = false;
    this.usedSized.add(surface);
    return surface;
  }
  private releaseSized(surface: GPUSurface): void {
    if (!this.usedSized.delete(surface)) return;
    if (surface.width === this.width && surface.height === this.height) { this.pool.push(surface); return; }
    const key = `${surface.width}x${surface.height}`;
    let bucket = this.sizedPool.get(key);
    if (!bucket) { bucket = []; this.sizedPool.set(key, bucket); }
    bucket.push(surface);
    this.sizedPoolBytes += surface.width * surface.height * 4;
  }
  private reset(): void {
    this.relayGrades.clear();
    this.relayGradesNoSmaa.clear();
    this.pinnedGrades.clear();
    for (const surface of this.used) this.pool.push(surface);
    this.used.clear();
    for (const surface of [...this.usedSized]) this.releaseSized(surface);
  }
  private cacheSurface(id: number, revision: number, surface: GPUSurface | null, hud?: GPUSurface | null): void {
    const retain = (s: GPUSurface) => {
      this.used.delete(s);
      this.usedSized.delete(s);
      const references = this.references.get(s) ?? 0;
      this.references.set(s, references + 1);
      if (!references) this.cacheBytes += s.width * s.height * 4;
    };
    if (surface) retain(surface);
    if (hud && hud !== surface) retain(hud);
    this.cache.set(id, { revision, surface, hud });
  }
  private uncache(id: number): void {
    const entry = this.cache.get(id);
    if (!entry) return;
    this.cache.delete(id);
    const releaseCached = (s: GPUSurface) => {
      const references = this.references.get(s)! - 1;
      if (references) this.references.set(s, references);
      else {
        this.references.delete(s); this.cacheBytes -= s.width * s.height * 4;
        if (this.retainedSurfaces.has(s)) return;
        if (s.width === this.width && s.height === this.height) this.pool.push(s);
        else this.releaseSizedForce(s);
      }
    };
    if (entry.surface) releaseCached(entry.surface);
    if (entry.hud && entry.hud !== entry.surface) releaseCached(entry.hud);
  }
  private releaseSizedForce(surface: GPUSurface): void {
    const key = `${surface.width}x${surface.height}`;
    let bucket = this.sizedPool.get(key);
    if (!bucket) { bucket = []; this.sizedPool.set(key, bucket); }
    bucket.push(surface);
    this.sizedPoolBytes += surface.width * surface.height * 4;
  }
  private trim(surfaceBytes: number, planes: number): void {
    const mib = 1024 * 1024;
    // A cached relay elides its dependencies on quiet frames. Keep room for
    // those retained planes as well as this frame's completed working set.
    const workingSet = Math.max(24, planes + 4, this.cache.size + 4);
    const cacheLimit = Math.max(this.cacheLimit, Math.min(512 * mib, surfaceBytes * workingSet));
    const poolLimit = Math.max(32 * mib, Math.min(256 * mib, surfaceBytes * 16));
    while (this.cacheBytes > cacheLimit) {
      const oldest = this.cache.entries().next().value;
      if (!oldest) break;
      this.uncache(oldest[0]);
    }
    while (this.groupCacheBytes > this.groupLimit) {
      const oldest = this.groupCache.entries().next().value;
      if (!oldest) break;
      this.groupCache.delete(oldest[0]);
      this.groupCacheBytes -= oldest[1].bytes;
      this.gpu.destroy(oldest[1].surface);
    }
    const maxPool = Math.min(40, Math.floor(64 * 1024 * 1024 / (this.width * this.height * 4)));
    while (this.pool.length > maxPool) this.gpu.destroy(this.pool.pop()!);
    if (this.sizedPoolBytes > poolLimit) {
      for (const [key, bucket] of this.sizedPool) {
        while (bucket.length && this.sizedPoolBytes > poolLimit) {
          const surface = bucket.pop()!;
          this.sizedPoolBytes -= surface.width * surface.height * 4;
          this.gpu.destroy(surface);
        }
        if (!bucket.length) this.sizedPool.delete(key);
      }
    }
  }
  dispose(): void {
    this.gpu.clearLocalFilters?.();
    this.clearHighlight();
    this.ultra.dispose();
    for (const surface of this.packedLights) this.gpu.destroy(surface);
    this.packedLights.clear();
    this.lightInputs.clear();
    this.reset();
    for (const surface of this.pool) this.gpu.destroy(surface);
    this.pool = [];
    for (const bucket of this.sizedPool.values()) for (const surface of bucket) this.gpu.destroy(surface);
    this.sizedPool.clear(); this.sizedPoolBytes = 0;
    for (const surface of this.references.keys()) if (!this.retainedSurfaces.has(surface)) this.gpu.destroy(surface);
    for (const surface of this.retainedSurfaces) this.gpu.destroy(surface);
    this.retainedSurfaces.clear();
    this.regionPlanes.clear();
    this.regionFilters.clear();
    this.regionPointwise.clear();
    this.regionBytes = 0;
    this.cache.clear(); this.references.clear(); this.cacheBytes = 0;
    for (const entry of this.groupCache.values()) this.gpu.destroy(entry.surface);
    this.groupCache.clear(); this.groupCacheBytes = 0;
  }
  hasCached(id: number, revision: number | undefined): boolean {
    return revision !== undefined && this.cache.get(id)?.revision === revision;
  }

  /** Resample a mask/data source at the receiving surface's texel density.
   * Use a straight color copy so even RGB values under zero alpha survive. */
  private filterInput(image: GPUSurface, width: number, height: number, uv?: GPUTextureRegion['uv']): GPUSurface {
    if (!uv && image.width === width && image.height === height) return image;
    const output = this.takeFor(width, height);
    this.gpu.color(output, image, IDENTITY_COLOR, uv, true);
    return output;
  }

  private spatialFilter(source: GPUSurface, filter: Extract<GPUPlaneFilter, { type: 'blur' | 'shadow' | 'bloom' }>,
    key?: string, fieldOnly = false): GPUSurface {
    const { width, height } = source;
    if (key !== undefined && filter.type === 'shadow' && this.worldOrigin && this.gpu.worldShadowReuse && this.gpu.worldShadow) {
      const target = this.takeFor(width, height);
      const scratch = this.takeFor(width, height);
      const rendered = this.gpu.worldShadow(target, scratch, source, filter, key, this.worldOrigin, fieldOnly);
      this.release(scratch);
      if (rendered) return target;
      this.release(target);
    }
    if (key !== undefined && this.gpu.regionLighting && this.gpu.regionSpatial && this.gpu.surfaceWrite &&
        width * height >= 256 * 256 && (filter.type !== 'blur' || filter.size > 0)) {
      const cacheKey = `${key}/${width}x${height}`;
      const signature = structuralKey([filter, fieldOnly]);
      const old = this.regionFilters.get(cacheKey);
      const count = filter.type === 'bloom' ? 4 : 3;
      const bytes = width * height * 4 * count;
      if (old && old.surfaces.length !== count) {
        this.regionFilters.delete(cacheKey);
        for (const surface of old.surfaces) this.releaseRetained(surface);
      }
      if (old?.surfaces.length === count || this.reserveRegion(bytes)) {
        const surfaces = old?.surfaces.length === count ? old.surfaces : Array.from({ length: count }, () => this.gpu.create(width, height));
        const encoding = source.premultiplied;
        const write = this.gpu.surfaceWrite(source);
        const sameInput = old && old.surfaces === surfaces && old.signature === signature &&
          old.source === source && old.encoding === encoding;
        const region = sameInput && write.previous === old.revision ? write.region : undefined;
        const area = region && (region[2] - region[0]) * (region[3] - region[1]);
        const update = this.gpu.focusedLighting && area !== undefined && area > width * height * 0.6 ? undefined : region;
        if (!sameInput || write.revision !== old.revision) this.gpu.regionSpatial(surfaces, source, filter, update, fieldOnly);
        if (surfaces !== old?.surfaces) {
          for (const surface of surfaces) this.retainedSurfaces.add(surface);
          this.regionBytes += bytes;
        }
        this.regionFilters.set(cacheKey, { surfaces, source, revision: write.revision, encoding, signature, lastEpoch: this.epoch });
        return surfaces[0];
      }
    }
    const target = this.takeFor(width, height);
    if (key !== undefined && filter.type !== 'blur' && this.gpu.localFilter?.(target, source, filter, key, fieldOnly)) {
      return target;
    }
    const scratch = this.takeFor(width, height);
    if (filter.type === 'blur') {
      this.gpu.blur(target, scratch, source, filter.size);
    } else if (filter.type === 'shadow') {
      const grow = filter.offset ? this.takeFor(width, height) : undefined;
      this.gpu.shadow(target, scratch, source, filter.blur, filter.x, filter.y, filter.color, filter.offset, grow, fieldOnly);
      if (grow) this.release(grow);
    } else {
      const vertical = this.takeFor(width, height);
      this.gpu.bloom(target, source, scratch, vertical, filter.threshold, filter.size, filter.offset, filter.alpha, fieldOnly);
      this.release(vertical);
    }
    this.release(scratch);
    return target;
  }

  /** Upsample the low-frequency field in premultiplied space. The foreground
   * of a shadow or bloom stays on its original pixel grid. */
  private logicalFilter(source: GPUSurface, filter: Extract<GPUPlaneFilter, { type: 'blur' | 'shadow' | 'bloom' }>,
    sx: number, sy: number, key?: string): GPUSurface {
    const width = Math.max(1, Math.round(source.width / sx)), height = Math.max(1, Math.round(source.height / sy));
    const input = this.filterInput(source, width, height);
    const field = this.spatialFilter(input, filter, key, true);
    if (input !== source) this.release(input);
    const smooth = this.smoothText(field, true);
    const result = this.takeFor(source.width, source.height);
    const sprite = (image: GPUSurface, blend = 0): GPUSprite => ({
      image, x: 0, y: 0, width: result.width, height: result.height, blend, alpha: 1,
    });
    const sprites = filter.type === 'shadow' ? [sprite(smooth), sprite(source)]
      : filter.type === 'bloom' ? [sprite(source), sprite(smooth, 2)] : [sprite(smooth)];
    this.gpu.sprites(result, sprites);
    this.release(smooth);
    return result;
  }

  /** Retain passes that sample their dependencies at corresponding texels. */
  private pointwisePlane(source: GPUSurface, inputs: GPUSurface[], signature: string,
    draw: (target: GPUSurface, damage?: SurfaceBounds) => void, key?: string): GPUSurface {
    const { width, height } = source;
    if (this.gpu.regionLighting && this.gpu.surfaceWrite && key !== undefined && width * height >= 256 * 256) {
      const cacheKey = `${key}/${width}x${height}`;
      const old = this.regionPointwise.get(cacheKey);
      const bytes = width * height * 4;
      if (old || this.reserveRegion(bytes)) {
        const surface = old?.surface ?? this.gpu.create(width, height);
        const versions: [GPUSurface, number, boolean][] = [];
        let region: SurfaceBounds | undefined = old?.signature === signature ? [0, 0, 0, 0] : undefined;
        for (const image of inputs) {
          const before = old?.inputs[versions.length];
          const write = this.gpu.surfaceWrite(image);
          versions.push([image, write.revision, image.premultiplied]);
          if (!region) continue;
          if (before?.[0] !== image || before[2] !== image.premultiplied) {
            region = undefined;
          } else if (before[1] !== write.revision) {
            region = before[1] === write.previous && write.region ? unionDamage(region, write.region) : undefined;
          }
        }
        if (!region || !isEmptyBounds(region)) draw(surface, region);
        if (!old) {
          this.retainedSurfaces.add(surface);
          this.regionBytes += bytes;
        }
        this.regionPointwise.set(cacheKey, { surface, inputs: versions, signature, lastEpoch: this.epoch });
        return surface;
      }
    }
    const destination = this.takeFor(width, height);
    draw(destination);
    return destination;
  }

  private isMaskedEmpty(filters: readonly GPUPlaneFilter[], resolvePlane: (id: number) => GPUSurface | null): boolean {
    let lastMaterialize = -1;
    for (let i = filters.length - 1; i >= 0; i--) {
      if (filterCanMaterialize(filters[i])) {
        lastMaterialize = i;
        break;
      }
    }
    for (let i = lastMaterialize + 1; i < filters.length; i++) {
      const f = filters[i];
      if (f.type === 'mask' && !f.inverse && resolvePlane(f.source) === null) return true;
    }
    return false;
  }

  private applyFilters(
    initial: GPUSurface | null,
    initialOwned: boolean,
    w: number,
    h: number,
    filters: readonly GPUPlaneFilter[],
    isPlane: boolean,
    resolvePlane: (id: number) => GPUSurface | null,
    filterIcon: IconResolver,
    planeSize: PlaneSize, sx: number, sy: number, logicalEffects = false, logicalBlur = logicalEffects, planeId?: number,
    startEmpty = false,
  ): { surface: GPUSurface | null; owned: boolean } {
    let output = initial, owned = initialOwned;
    if (!output && !startEmpty) {
      output = this.takeFor(w, h);
      this.gpu.clear(output);
      owned = true;
    }
    const materializeEmpty = (): GPUSurface => {
      const surf = this.takeFor(w, h);
      this.gpu.clear(surf);
      owned = true;
      output = surf;
      return surf;
    };
    for (let i = 0; i < filters.length; i++) {
      const authored = filters[i];
      if (!output) {
        if (authored.type === 'color') {
          if (!colorMatrixHasOffset(authored.matrix)) continue;
          materializeEmpty();
        } else if (authored.type === 'layer') {
          if (!resolvePlane(authored.source)) continue;
          materializeEmpty();
        } else if (authored.type === 'mask') {
          if (!authored.swap || !resolvePlane(authored.source)) continue;
          materializeEmpty();
        } else {
          continue;
        }
      }
      const current = output!;
      const regional = planeId !== undefined && this.tracksRegions(planeId) &&
        (!this.gpu.focusedLighting || authored.type === 'shadow');
      const worldShadow = this.gpu.worldShadowReuse && this.gpu.worldShadow && this.worldOrigin &&
        this.quality.resolutionScale === 'auto-integer' && authored.type === 'shadow' && sx === 1 && sy === 1;
      const key = planeId !== undefined && (this.gpu.localFilter || regional || worldShadow) ? planeId + '/' + i : undefined;
      if (logicalEffects && (sx > 1.25 || sy > 1.25) &&
          (authored.type === 'shadow' || authored.type === 'bloom' || (logicalBlur && authored.type === 'blur')) &&
          (authored.type === 'shadow' ? authored.blur > 0 : authored.size > 0)) {
        const next = this.logicalFilter(current, authored, sx, sy, key);
        if (owned) this.release(current);
        output = next; owned = true;
        continue;
      }
      const filter = scaleFilter(filters[i], sx, sy);
      if (filter.type === 'color') {
        let matrix = filter.matrix;
        const space = filter.space ?? 0;
        if (space === 0) {
          while (i + 1 < filters.length) {
            const nextFilter = filters[i + 1];
            if (nextFilter.type !== 'color' || (nextFilter.space ?? 0) !== 0) break;
            const composed = composeColorMatricesIfSafe(matrix, nextFilter.matrix);
            if (!composed) break;
            matrix = composed;
            i++;
          }
        }
        const preserve = filters[i + 1]?.type === 'color';
        const draw = (surface: GPUSurface, damage?: SurfaceBounds) =>
          this.gpu.color(surface, current, matrix, [0, 0, 1, 1], preserve, space, damage);
        const next = key === undefined ? this.takeFor(w, h)
          : this.pointwisePlane(current, [current], structuralKey([matrix, space, preserve]), draw, key);
        if (key === undefined) draw(next);
        if (owned) this.release(current);
        output = next; owned = true;
      } else if (filter.type === 'mask') {
        const source = resolvePlane(filter.source);
        const { x = 0, y = 0, inverse = false, swap = false } = filter;
        if (!source && isPlane) {
          if (!inverse) {
            if (owned) this.release(current);
            output = null; owned = false;
            continue;
          }
          if (!swap) {
            if (planeId !== undefined && this.quality.smoothLighting && this.emissivePlanes.has(filter.source)) {
              const smooth = this.lightPass(current, planeId);
              if (owned) this.release(current);
              output = smooth; owned = true;
            }
            continue;
          }
          const next = this.takeFor(w, h);
          this.gpu.color(next, current, [0,0,0,0, 0,0,0,0, 0,0,0,0, 0,0,0,1, 0,0,0,0]);
          if (owned) this.release(current);
          output = next; owned = true;
          continue;
        }
        const size = planeSize(filter.source);
        const mw = Math.max(1, Math.round(size.width * sx)), mh = Math.max(1, Math.round(size.height * sy));
        let mask: GPUSurface;
        if (!source) {
          mask = this.takeFor(mw, mh);
          this.gpu.clear(mask);
        } else {
          mask = this.filterInput(source, mw, mh);
        }
        let base = current;
        if (planeId !== undefined && inverse && (this.quality.gi2d || this.quality.smoothLighting || this.quality.bloom !== 'off') &&
            this.emissivePlanes.has(filter.source) && !this.lightInputs.has(planeId)) {
          // Keep pre-cutout RGB and the independent emissive coverage across cached frames.
          // Allocate from the surface pool so lighting plane updates do not thrash GPU textures/FBOs.
          const packed = this.takeFor(w, h);
          this.used.delete(packed);
          this.usedSized.delete(packed);
          this.lightInputs.set(planeId, packed);
          this.packedLights.add(packed);
          this.gpu.post(packed, base, mask, PostPass.PackLight);
          if (this.quality.smoothLighting) {
            const smooth = this.lightPass(base, planeId);
            if (owned) this.release(base);
            base = smooth; output = smooth; owned = true;
          }
        } else if (planeId !== undefined && !inverse && this.quality.smoothLighting &&
            this.specularMaskPlanes.has(filter.source)) {
          const smooth = this.lightPass(base, planeId);
          if (owned) this.release(base);
          base = smooth; output = smooth; owned = true;
        }
        const draw = (target: GPUSurface, damage?: SurfaceBounds) =>
          this.gpu.mask(target, mask, base, x, y, inverse, swap, damage);
        const local = key !== undefined && !x && !y && w === mask.width && h === mask.height;
        const next = local ? this.pointwisePlane(base, [mask, base], structuralKey([filter]), draw, key)
          : this.takeFor(w, h);
        if (!local) draw(next);
        if (mask !== source) this.release(mask);
        if (owned) this.release(base);
        output = next; owned = true;
      } else if (filter.type === 'layer') {
        const layer = resolvePlane(filter.source);
        if (!layer) {
          if (filter.underlay && filter.blend >= 3) {
            if (owned) this.release(current);
            output = null; owned = false;
          }
          continue;
        }
        const size = planeSize(filter.source);
        const lw = size.width * sx, lh = size.height * sy;
        const base: GPUSprite = { image: current, x: 0, y: 0, width: w, height: h, alpha: 1, blend: 0 };
        const second: GPUSprite = { image: layer, x: (w - lw) / 2 + filter.x,
          y: (h - lh) / 2 + filter.y, width: lw, height: lh,
          alpha: 1, blend: 0, matrix: filter.matrix, transform: filter.transform };
        const sprites = filter.underlay ? [second, base] : [base, second];
        sprites[1].blend = filter.blend;
        const premultiplied = this.takeFor(w, h), next = this.takeFor(w, h);
        this.gpu.sprites(premultiplied, sprites);
        this.gpu.unpremultiply(next, premultiplied);
        this.release(premultiplied);
        if (owned) this.release(current);
        output = next; owned = true;
      } else if (filter.type === 'displace') {
        let map: GPUSurface, uv: GPUTextureRegion['uv'] | undefined;
        if (filter.icon !== undefined) {
          const region = filterIcon(filter.icon);
          if (!region) throw Object.assign(new Error(filter.icon), { code: 'missing_resource' });
          ({ image: map, uv } = region);
        } else {
          const resolved = resolvePlane(filter.source);
          if (!resolved) continue;
          map = resolved;
        }
        const [, , rw, rh] = displacementRegion(map, uv);
        const size = filter.source !== undefined ? planeSize(filter.source) : { width: rw, height: rh };
        const mw = Math.max(1, Math.round(size.width * sx)), mh = Math.max(1, Math.round(size.height * sy));
        const input = mw === rw && mh === rh ? map : this.filterInput(map, mw, mh, uv);
        const next = this.takeFor(w, h);
        this.gpu.displace(next, input, current, filter.x, filter.y, filter.size, filter.flags, input === map ? uv : undefined);
        if (input !== map) this.release(input);
        if (owned) this.release(current);
        output = next; owned = true;
      } else if (filter.type === 'outline') {
        const next = this.takeFor(w, h);
        this.gpu.outline(next, current, filter.radius, filter.square, filter.color, filter.sharp);
        if (owned) this.release(current);
        output = next; owned = true;
      } else if (filter.type === 'shadow' || filter.type === 'blur' || filter.type === 'bloom') {
        const next = this.spatialFilter(current, filter, key);
        if (owned) this.release(current);
        output = next; owned = true;
      } else {
        const next = this.takeFor(w, h);
        this.gpu.effect(next, current, filter, isPlane);
        if (owned) this.release(current);
        output = next; owned = true;
      }
    }
    return { surface: output, owned };
  }

  private renderOperations(
    w: number,
    h: number,
    operations: readonly GPUPlaneOperation[],
    resolvePlane: (id: number) => GPUSurface | null,
    filterIcon: IconResolver,
    allowRelayFastPath: boolean,
    planeSize: PlaneSize, sx: number, sy: number, text = false, planeId?: number,
    directTarget?: GPUSurface,
    allowNativeSize = false,
  ): { surface: GPUSurface | null; owned: boolean; culled: boolean } {
    let output: GPUSurface | null = null, owned = false;
    const only = operations.length === 1 ? operations[0] : undefined;
    if (!directTarget && only?.type === 'sprites' && only.sprites.length) {
      const comp = this.compositePlane(w, h, only.sprites, sx, sy, planeId);
      return { surface: comp.surface, owned: comp.owned, culled: false };
    }
    if (only?.type === 'relay') {
      if (only.alpha !== undefined && only.alpha <= 0) return { surface: null, owned: false, culled: true };
      const fastSource = resolvePlane(only.source);
      if (!fastSource) return { surface: null, owned: false, culled: true };
      if (allowRelayFastPath && !only.enhance && !only.smoothLight && !only.fog && !only.transform && !only.x && !only.y
        && (!only.uv || (only.uv[0] === 0 && only.uv[1] === 0 && only.uv[2] === 1 && only.uv[3] === 1))
        && (only.width === undefined || Math.round(only.width * sx) === w)
        && (only.height === undefined || Math.round(only.height * sy) === h)
        && !only.grid && !only.tiles?.length && !only.clip
        && Math.round(planeSize(only.source).width * sx) === w && Math.round(planeSize(only.source).height * sy) === h
        && fastSource.width === w && fastSource.height === h) {
        let rendered = fastSource;
        const colors = only.colors ?? [];
        for (let i = 0; i < colors.length; i++) {
          const next = this.takeFor(w, h);
          this.gpu.color(next, rendered, colors[i], [0, 0, 1, 1], i < colors.length - 1);
          if (rendered !== fastSource) this.release(rendered);
          rendered = next;
        }
        if (only.alpha !== undefined && only.alpha !== 1) {
          const next = this.takeFor(w, h);
          this.gpu.color(next, rendered, ALPHA_MATRIX(only.alpha));
          if (rendered !== fastSource) this.release(rendered);
          rendered = next;
        }
        if (only.blend !== 4 && only.blend !== 5) {
          output = rendered; owned = rendered !== fastSource;
        } else if (rendered !== fastSource) {
          this.release(rendered);
        }
        return { surface: output, owned, culled: output === null };
      }
    }

    const sprites: GPUSprite[] = [], temporary: GPUSurface[] = [];
    for (const operation of operations) {
      if (operation.type === 'sprites') {
        for (const sprite of operation.sprites) sprites.push(sprite);
        continue;
      }
      if (operation.type === 'group') {
        if (operation.alpha !== undefined && operation.alpha <= 0) continue;
        const gw = Math.max(1, Math.round(operation.width * sx)), gh = Math.max(1, Math.round(operation.height * sy));
        const gx = gw / operation.width, gy = gh / operation.height;
        const groupKey = operation.cacheKey && `${operation.cacheKey}|${gw}x${gh}|${text}`;
        let groupSurf: GPUSurface | undefined;
        if (groupKey) {
          const hit = this.groupCache.get(groupKey);
          if (hit) {
            hit.epoch = this.epoch;
            this.groupCache.delete(groupKey);
            this.groupCache.set(groupKey, hit);
            groupSurf = hit.surface;
          }
        }
        if (!groupSurf) {
          const rendered = this.renderOperations(gw, gh, operation.operations, resolvePlane, filterIcon, false, planeSize, gx, gy, text);
          let surf = rendered.surface, surfOwned = rendered.owned;
          if (!surf && rendered.culled && !operation.filters?.some(filterCanMaterialize)) continue;
          if (operation.filters?.length) {
            const filtered = this.applyFilters(surf, surfOwned, gw, gh, operation.filters, false, resolvePlane, filterIcon, planeSize, gx, gy, false, false, undefined, rendered.culled);
            surf = filtered.surface; surfOwned = filtered.owned;
            if (!surf) continue;
          }
          if (!surf) { surf = this.takeFor(gw, gh); this.gpu.clear(surf); surfOwned = true; }
          groupSurf = text ? this.smoothText(surf, surfOwned) : surf;
          if (groupKey && surfOwned) {
            this.usedSized.delete(groupSurf);
            this.used.delete(groupSurf);
            const bytes = groupSurf.width * groupSurf.height * 4;
            this.groupCache.set(groupKey, { epoch: this.epoch, surface: groupSurf, bytes });
            this.groupCacheBytes += bytes;
          } else if (surfOwned) {
            temporary.push(groupSurf);
          }
        }
        sprites.push({
          image: groupSurf,
          x: operation.x,
          y: operation.y,
          width: operation.width,
          height: operation.height,
          alpha: operation.alpha ?? 1,
          blend: operation.blend ?? 0,
          transform: operation.transform,
          pivot: operation.pivot,
          clip: operation.clip,
        });
        continue;
      }

      if (operation.alpha !== undefined && operation.alpha <= 0) continue;
      const source = resolvePlane(operation.source);
      if (!source) continue;
      const colors = operation.colors ?? [];
      const size = planeSize(operation.source);
      let image = source;
      let relayUv = operation.uv;
      let relayX = operation.x ?? 0, relayY = operation.y ?? 0;
      let relayW = operation.width ?? size.width, relayH = operation.height ?? size.height;
      const canCropOverscan = !!(operation.enhance && (sx > 1 || sy > 1)
        && relayUv && !operation.transform && !operation.clip
        && !operation.tiles?.length && !operation.grid
        && source.width === size.width && source.height === size.height
        && relayW === this.width && relayH === this.height
        && (size.width > this.width || size.height > this.height)
        && relayUv[0] >= 0 && relayUv[1] >= 0 && relayUv[2] <= 1 && relayUv[3] <= 1
        && Math.abs((relayUv[2] - relayUv[0]) * size.width - this.width) < 1e-3
        && Math.abs((relayUv[3] - relayUv[1]) * size.height - this.height) < 1e-3
        && Math.abs(relayUv[0] * size.width - Math.round(relayUv[0] * size.width)) < 1e-3
        && Math.abs(relayUv[1] * size.height - Math.round(relayUv[1] * size.height)) < 1e-3);
      const deferSmaa = canCropOverscan && this.quality.antiAliasing === 'smaa' && !(this.gpu.kind === 'webgl' && this.ultra.adaptiveFast) && !colors.length && !operation.fog;
      if (operation.smoothLight && !this.lightInputs.has(operation.source)) image = this.lightPass(source, operation.source);
      else if (operation.enhance) {
        // Resolving the producer may capture its pre-cutout light for the first time.
        const resolved = operation.lightSource === undefined ? undefined : (resolvePlane(operation.lightSource) ?? undefined);
        const light = operation.lightSource === undefined ? undefined : this.lightInputs.get(operation.lightSource) ?? resolved;
        const version = this.worldVersion(operation.source);
        const lamp = operation.lightSource === undefined ? '' : this.worldVersion(operation.lightSource);
        const gradeMap = deferSmaa ? this.relayGradesNoSmaa : this.relayGrades;
        let grades = gradeMap.get(source);
        if (!grades) gradeMap.set(source, grades = new Map());
        const cached = grades.get(light);
        if (cached) image = cached;
        else {
          image = this.worldPass(source, light, version !== undefined && lamp !== undefined ? `relay/${version}/${lamp}` : undefined, operation.source, deferSmaa, lamp);
          grades.set(light, image);
          if (image !== source) this.pinnedGrades.add(image);
        }
      }
      if (colors.length > 1) {
        for (let i = 0; i < colors.length; i++) {
          const next = this.takeFor(image.width, image.height);
          this.gpu.color(next, image, colors[i], [0, 0, 1, 1], i < colors.length - 1);
          if (image !== source) this.release(image);
          image = next;
        }
      }
      if (operation.fog && this.gpu.fogOfWar) {
        const fogged = this.takeFor(image.width, image.height);
        this.gpu.fogOfWar(fogged, image, { ...operation.fog, logicalWidth: size.width, logicalHeight: size.height });
        if (image !== source) this.release(image);
        image = fogged;
      }
      if (image !== source && source.smooth) image = this.smoothText(image, true);
      // Scale a world relay before blending the higher-density HUD siblings.
      // When the active AA mode uses nearest scaling (SMAA / Off) and the source
      // is crisp pixel art, skip the redundant full-display copy and let the final
      // sprite draw / blendOpaque sample the logical surface directly.
      if (operation.enhance && (sx > 1 || sy > 1)) {
        const nearestUpscale = !image.smooth && upscalerMode(this.quality.antiAliasing) === 0;
        // When relaying an overscanned world plate via a viewport UV crop, crop to the
        // visible logical viewport first so offscreen overscan margins do not burn fillrate
        // or allocate giant off-pool FBOs (and run SMAA on the cropped logical viewport).
        if (canCropOverscan && image.width === size.width && image.height === size.height) {
          if (deferSmaa || !nearestUpscale || !directTarget) {
            let cropped = this.takeFor(this.width, this.height);
            this.gpu.color(cropped, image, IDENTITY_COLOR, relayUv);
            if (image !== source) this.release(image);
            if (deferSmaa) {
              const aa = this.smaaPass(cropped, !!source.smooth);
              this.release(cropped);
              cropped = aa;
            }
            if (!nearestUpscale) {
              const upscaled = this.upscale(cropped, Math.max(1, Math.round(this.width * sx)), Math.max(1, Math.round(this.height * sy)));
              if (upscaled !== cropped) this.release(cropped);
              image = upscaled;
            } else {
              image = cropped;
            }
            relayUv = undefined;
          }
        } else if (!nearestUpscale) {
          const upscaled = this.upscale(image, Math.max(1, Math.round(size.width * sx)), Math.max(1, Math.round(size.height * sy)));
          if (image !== source && upscaled !== image) this.release(image);
          image = upscaled;
        }
      }
      if (image !== source) temporary.push(image);
      const matrix = colors.length === 1 ? colors[0] : undefined;
      const alpha = operation.alpha ?? 1;
      const baseProps = {
        image,
        uv: relayUv,
        width: relayW,
        height: relayH,
        alpha,
        blend: operation.blend,
        matrix,
        transform: operation.transform,
        pivot: operation.pivot,
        clip: operation.clip,
      };
      if (operation.tiles?.length) {
        for (const [tx, ty] of operation.tiles) {
          sprites.push({ ...baseProps, x: tx, y: ty });
        }
      } else if (operation.grid && operation.grid[0] > 0 && operation.grid[1] > 0) {
        const [cols, rows] = operation.grid;
        for (let row = 0; row < rows; row++) {
          for (let col = 0; col < cols; col++) {
            sprites.push({ ...baseProps, x: relayX + col * 32, y: relayY + row * 32 });
          }
        }
      } else {
        sprites.push({ ...baseProps, x: relayX, y: relayY });
      }
    }
    if (sprites.length) {
      if (directTarget) {
        directTarget.premultiplied = true;
        this.gpu.sprites(directTarget, sprites, false, sx, sy);
        directTarget.premultiplied = false;
        output = directTarget;
        owned = false;
      } else if (sprites.length === 1 && sprites[0].x === 0 && sprites[0].y === 0
          && Math.round(sprites[0].width * sx) === w && Math.round(sprites[0].height * sy) === h
          && !sprites[0].uv && !sprites[0].transform && !sprites[0].clip && !sprites[0].matrix
          && !sprites[0].corners && sprites[0].alpha === 1 && sprites[0].blend <= 1
          && !sprites[0].image.premultiplied
          && (
            (sprites[0].image.width === w && sprites[0].image.height === h
              && !this.pinnedGrades.has(sprites[0].image) && temporary.includes(sprites[0].image))
            || (allowNativeSize && !sprites[0].image.smooth && upscalerMode(this.quality.antiAliasing) === 0)
          )) {
        const single = sprites[0].image;
        const tempIdx = !this.pinnedGrades.has(single) ? temporary.indexOf(single) : -1;
        if (tempIdx >= 0) {
          temporary.splice(tempIdx, 1);
          output = single;
          owned = true;
        } else {
          output = single;
          owned = false;
        }
      } else {
        ({ surface: output, owned } = this.compositePlane(w, h, sprites, sx, sy, planeId));
      }
    }
    for (const surface of temporary) this.release(surface);
    return { surface: output, owned, culled: operations.length > 0 && output === null };
  }

  /** The frame starts opaque black. Over it, source-over accumulates exactly the
   * same premultiplied RGB as a transparent plane. Over other colors, only
   * binary coverage is associative after RGBA8 quantization. */
  private directSprites(plane: GPUPlane, output: GPUSurface, backing: MapSize, logical: MapSize, black: boolean): boolean {
    if (plane.target || plane.hiDpi || plane.filters?.length || plane.transform || plane.color ||
        (plane.alpha ?? 1) !== 1 || (plane.blend ?? 0) > 1 || this.cache.has(plane.id) ||
        output.width !== backing.width || output.height !== backing.height) return false;
    for (const op of plane.operations) {
      if (op.type !== 'sprites') return false;
      for (const sprite of op.sprites) {
        if (sprite.blend > 1) return false;
        const m = sprite.matrix;
        if (!black && (sprite.alpha !== 1 || sprite.image.smooth ||
            (m && (m[3] !== 0 || m[7] !== 0 || m[11] !== 0 || m[15] !== 1 || m[19] !== 0)) ||
            !sprite.image.binaryAlpha)) return false;
      }
    }
    const sx = output.width / logical.width, sy = output.height / logical.height;
    output.premultiplied = true;
    for (const op of plane.operations) {
      if (op.type === 'sprites' && op.sprites.length) this.gpu.sprites(output, op.sprites, false, sx, sy);
    }
    output.premultiplied = false; // Opaque before and after every source-over draw.
    return true;
  }

  tryRender(planes: readonly GPUPlane[], resolveIcon?: IconResolver, display?: MapSize,
    checkedBatches?: ReadonlySet<GPUPlaneOperation>): GPUResult<GPUSurface> {
    const lost = (): GPUResult<GPUSurface> => ({ ok: false, reason: { code: 'device_lost', detail: this.gpu.kind } });
    if (this.gpu.deviceLost) return lost();
    const paths = new Set<string>();
    const reason = preflightGPUGraph(planes, path => { paths.add(path); return true; }, checkedBatches);
    if (reason) return { ok: false, reason };
    const icons = new Map<string, GPUTextureRegion>();
    try {
      for (const path of paths) {
        const region = resolveIcon?.(path);
        if (!region) return { ok: false, reason: { code: 'missing_resource', detail: path } };
        icons.set(path, region);
      }
      return { ok: true, value: this.renderPrepared(planes, path => icons.get(path), display) };
    } catch (error) {
      if (this.gpu.deviceLost) return lost();
      throw error;
    }
  }

  render(planes: readonly GPUPlane[], resolveIcon?: IconResolver): GPUSurface {
    // Preserve direct callers' original clamp/throw behavior. Interactive
    // callers use tryRender to select Canvas on a frame-local failure.
    return this.renderPrepared(planes, resolveIcon ?? (() => null));
  }

  private renderPrepared(planes: readonly GPUPlane[], filterIcon: IconResolver, display?: MapSize): GPUSurface {
    this.reset();
    this.epoch++;
    if (this.gpu.focusedLighting) this.focusedPlanes = this.shadowDependencies(planes);
    if (this.regionBytes) this.releaseRegions(REGION_IDLE_FRAMES);
    this.ultra.beginFrame();
    this.authoredBloom = planes.some(plane => plane.authoredBloom || hasAuthoredBloom(plane.filters, plane.target));
    const byId = new Map<number, GPUPlane>();
    this.planeVersions.clear();
    this.emissivePlanes.clear();
    this.specularMaskPlanes.clear();
    this.padded.clear();
    for (const plane of planes) {
      if (plane.target?.includes('RENDER_PLANE_EMISSIVE')) this.emissivePlanes.add(plane.id);
      if (plane.target?.includes('RENDER_PLANE_SPECULAR_MASK')) this.specularMaskPlanes.add(plane.id);
      if (plane.width && plane.height) this.padded.set(plane.id, {width:plane.width, height:plane.height});
      if ((this.quality.gi2d || this.quality.volumetric) && plane.revision !== undefined) this.planeVersions.set(plane.id, plane.revision);
      if (byId.has(plane.id)) throw new Error('Duplicate plane');
      byId.set(plane.id, plane);
    }
    // Reconstruction filters need the native sprite texel grid as input.
    const webglFast = this.gpu.kind === 'webgl' && this.ultra.adaptiveFast;
    const reconstruct = reconstructsWorldPixels(this.quality);
    const scaled = this.quality.resolutionScale !== 'auto-integer' && !!display;
    const outputSize = worldBackingSize({ width: this.width, height: this.height }, display, this.quality.resolutionScale);
    const physical = { width: Math.max(this.width, display?.width ?? 0), height: Math.max(this.height, display?.height ?? 0) };
    const motionDensity = {
      width: Math.min(physical.width, this.width * 2),
      height: Math.min(physical.height, this.height * 2),
    };
    const worldSize = webglFast
      ? { width: this.width, height: this.height }
      : this.physicalMotion && this.quality.resolutionScale === 'auto-integer' ? motionDensity : outputSize;
    const planeSize: PlaneSize = id => ({ width: byId.get(id)?.width ?? this.width, height: byId.get(id)?.height ?? this.height });
    const backing = (id: number): MapSize => {
      const { width, height } = planeSize(id);
      const plane = byId.get(id);
      // Lighting, mask, emissive, and specular data planes never benefit from
      // supersampling to display resolution and run heavy spatial passes.
      const dataPlane = !!plane?.lighting || this.emissivePlanes.has(id) || this.specularMaskPlanes.has(id)
        || /mask|light|emissive|shadow|ambient|specular/i.test(plane?.target ?? '');
      // Synthetic sprite and displacement inputs retain their authored texel size.
      let density: MapSize | undefined;
      if (plane?.hiDpi || plane?.displayBacking) density = physical;
      else if (this.physicalMotion && !webglFast && !dataPlane && !reconstruct
        && (this.quality.resolutionScale === 'auto-integer' || this.quality.resolutionScale === '100%')
        && (plane?.width === undefined || (this.padded.has(id) && width >= this.width && height >= this.height))) {
        density = motionDensity;
      } else if (scaled && plane?.width === undefined && plane?.height === undefined) {
        if (plane?.overlay) density = display;
        else if (!webglFast && !reconstruct && !dataPlane && (!plane?.target?.startsWith('*') || plane.world)) density = worldSize;
      }
      return density ? {
        width: Math.max(1, Math.round(width * density.width / this.width)),
        height: Math.max(1, Math.round(height * density.height / this.height)),
      } : { width, height };
    };
    for (const [id, entry] of this.cache) {
      const plane = byId.get(id);
      const { width: pw, height: ph } = backing(id);
      if (plane?.revision !== entry.revision || (entry.surface !== null && (entry.surface.width !== pw || entry.surface.height !== ph))) {
        this.uncache(id);
      }
    }
    for (const [id, surface] of this.lightInputs) {
      if (!this.cache.has(id)) {
        this.packedLights.delete(surface);
        this.lightInputs.delete(id);
        if (surface.width === this.width && surface.height === this.height) this.pool.push(surface);
        else this.releaseSizedForce(surface);
      }
    }
    const done = new Map<number, GPUSurface | null>(), active = new Set<number>();
    const renderPlane = (id: number): GPUSurface | null => {
      if (done.has(id)) return done.get(id)!;
      if (active.has(id)) throw new Error('Cyclic render graph');
      const plane = byId.get(id);
      if (!plane) throw new Error('Missing render source');
      if (plane.empty || (plane.alpha !== undefined && plane.alpha <= 0)) {
        done.set(id, null);
        return null;
      }
      const { width: pw, height: ph } = backing(id), size = planeSize(id);
      const sx = pw / size.width, sy = ph / size.height;
      const cached = this.cache.get(id);
      if (cached && cached.revision === plane.revision && (cached.surface === null || (cached.surface.width === pw && cached.surface.height === ph))) {
        this.cache.delete(id); this.cache.set(id, cached);
        done.set(id, cached.surface); return cached.surface;
      }
      active.add(id);
      const filters: GPUPlaneFilter[] = plane.color ? [{ type: 'color', matrix: plane.color }, ...(plane.filters ?? [])] : [...(plane.filters ?? [])];
      if (filters.length && this.isMaskedEmpty(filters, renderPlane)) {
        active.delete(id); done.set(id, null);
        if (plane.revision !== undefined) this.cacheSurface(id, plane.revision, null);
        return null;
      }
      const rendered = this.renderOperations(pw, ph, plane.operations, renderPlane, filterIcon, true, planeSize, sx, sy, plane.hiDpi, plane.hiDpi ? undefined : id);
      let output = rendered.surface, owned = rendered.owned;
      if (!output && rendered.culled && !filters.some(filterCanMaterialize)) {
        active.delete(id); done.set(id, null);
        if (plane.revision !== undefined) this.cacheSurface(id, plane.revision, null);
        return null;
      }
      if (filters.length) {
        const logicalPlane = !plane.hiDpi && ((plane.width === undefined && plane.height === undefined) || this.padded.has(id));
        const filtered = this.applyFilters(output, owned, pw, ph, filters, true, renderPlane, filterIcon, planeSize, sx, sy,
          logicalPlane, !plane.overlay, id, rendered.culled);
        output = filtered.surface; owned = filtered.owned;
        if (!output) {
          active.delete(id); done.set(id, null);
          if (plane.revision !== undefined) this.cacheSurface(id, plane.revision, null);
          return null;
        }
      }
      if (!output) { output = this.takeFor(pw, ph); this.gpu.clear(output); owned = true; }
      if (plane.transform) {
        if (plane.hiDpi) {
          const smooth = this.smoothText(output, owned);
          owned ||= smooth !== output;
          output = smooth;
        }
        const premultiplied = this.takeFor(pw, ph);
        this.gpu.sprites(premultiplied, [{
          image: output,
          x: 0,
          y: 0,
          width: pw,
          height: ph,
          alpha: plane.alpha ?? 1,
          blend: 0,
          transform: scaleGPUTransform(plane.transform, sx, sy),
        }]);
        if (owned) this.release(output);
        output = premultiplied;
        if (!plane.hiDpi) {
          output = this.takeFor(pw, ph);
          this.gpu.unpremultiply(output, premultiplied);
          this.release(premultiplied);
        }
        owned = true;
      } else if (plane.alpha !== undefined && plane.alpha !== 1) {
        const next = this.takeFor(pw, ph);
        this.gpu.color(next, output, ALPHA_MATRIX(plane.alpha));
        if (owned) this.release(output);
        output = next; owned = true;
      }
      if (plane.hiDpi) output = this.smoothText(output, owned);
      active.delete(id); done.set(id, output);
      if (plane.revision !== undefined) this.cacheSurface(id, plane.revision, output);
      return output;
    };
    try {
      const sortedPlanes = [...planes].sort((a, b) => a.id - b.id);
      const firstVisible = sortedPlanes.find(p => !p.empty && (p.alpha === undefined || p.alpha > 0) && !p.target?.startsWith('*'));
      const firstDisplaySize = firstVisible
        ? (firstVisible.hiDpi || firstVisible.displayBacking ? physical : scaled && firstVisible.overlay ? display : undefined)
        : undefined;
      const initialSize = firstDisplaySize ?? worldSize;
      let output = this.takeFor(initialSize.width, initialSize.height); this.gpu.clear(output, [0,0,0,1]);
      // A visible mixed master already grades the lit game at its relay.
      // Backdrops and additive effects outside that master composite directly.
      const grade = worldEffects(this.quality);
      const gradeVisible = grade && !planes.some(plane => plane.gameRelay);
      const protect = protectPresentation(this.quality);
      const needsFinalGuard = protect && (this.quality.sharpening > 0 || this.quality.atmosphere || !display);
      this.hudGuard = undefined;
      let coverage: GPUSurface | undefined;
      let coverageSingle: GPUSurface | undefined;
      let coverageSingleOwned = false;
      let worldLight: GPUSurface | undefined;
      const updateCoverage = (image: GPUSurface, screen: boolean, takeOwnership = false) => {
        if (!screen && !coverage && !coverageSingle) return;
        if (screen && !coverage && !coverageSingle) {
          coverageSingle = image;
          coverageSingleOwned = takeOwnership;
          return;
        }
        const { width, height } = output;
        const base = coverage ?? coverageSingle!;
        const next = this.takeFor(width, height);
        this.gpu.post(next, base, image, PostPass.Coverage, Number(screen));
        if (coverage) this.release(coverage);
        if (coverageSingle) {
          if (coverageSingleOwned) this.release(coverageSingle);
          coverageSingle = undefined;
          coverageSingleOwned = false;
        }
        if (takeOwnership) this.release(image);
        coverage = next;
      };
      let worldRevision: string | undefined = '';
      let lightRevision: string | undefined = '';
      const appendWorld = (plane: GPUPlane) => {
        const version = this.worldVersion(plane.id);
        worldRevision = version === undefined || worldRevision === undefined ? undefined
          : `${worldRevision}/${version}:${plane.blend ?? 0}`;
      };
      const plateVersion = (kind: string) => worldRevision === undefined || lightRevision === undefined ? undefined
        : `${kind}${worldRevision}/light=${lightRevision}`;
      const direct = !grade && !protect && !this.quality.smoothLighting;
      let black = true;
      let worldPrefix = false, encounteredOverlay = false;
      const foreground: GPUSprite[] = [];
      const lightSurfaces: GPUSurface[] = [];
      const composite = (image: GPUSurface, mode: number, upscaleWorld = false) => {
        if (!grade && !protect && !image.smooth && this.gpu.blendOpaque) {
          this.gpu.blendOpaque(output, image, mode);
          return;
        }
        const source = upscaleWorld || image.smooth ? this.upscale(image, output.width, output.height) : image;
        if (this.gpu.blendOpaque && source.width === output.width && source.height === output.height) {
          this.gpu.blendOpaque(output, source, mode);
          if (source !== image) this.release(source);
          return;
        }
        const next = this.takeFor(output.width, output.height);
        this.gpu.blend(next, source, output, mode);
        if (source !== image) this.release(source);
        this.release(output); output = next;
      };
      const finishWorld = () => {
        if (worldPrefix) {
          const enhanced = this.worldPass(output, worldLight, plateVersion('prefix'), undefined, false, lightRevision);
          if (enhanced !== output) this.release(output);
          output = enhanced;
          worldPrefix = false;
          worldRevision = '';
        }
        if (!foreground.length) return;
        // A screen backdrop can precede an entire station. Grade the lit
        // foreground together and leave the backdrop out of the bright pass.
        const hasPhysicalWorld = foreground.some(({ image, blend }) => blend !== 4 &&
          (image.width > this.width || image.height > this.height));
        const width = hasPhysicalWorld ? output.width : worldSize.width;
        const height = hasPhysicalWorld ? output.height : worldSize.height;
        const premultiplied = this.takeFor(width, height), straight = this.takeFor(width, height);
        this.gpu.sprites(premultiplied, foreground.map(sprite => ({ ...sprite, width, height })));
        this.gpu.unpremultiply(straight, premultiplied);
        this.release(premultiplied);
        const enhanced = this.worldPass(straight, worldLight, plateVersion('foreground'), undefined, false, lightRevision);
        if (enhanced !== straight) this.release(straight);
        composite(enhanced, 0, true);
        this.release(enhanced);
        foreground.length = 0;
        worldRevision = '';
        for (const light of lightSurfaces) this.release(light);
        lightSurfaces.length = 0;
      };
      const ensureOutputSize = (plane: GPUPlane) => {
        const displaySize = plane.hiDpi || plane.displayBacking ? physical : scaled && plane.overlay ? display : undefined;
        const desired = displaySize ?? (black ? worldSize : undefined);
        if (desired && (output.width !== desired.width || output.height !== desired.height)) {
          if (plane.overlay) finishWorld();
          if (black) {
            this.release(output);
            output = this.takeFor(desired.width, desired.height);
            this.gpu.clear(output, [0, 0, 0, 1]);
          } else {
            const next = this.upscale(output, desired.width, desired.height, coverage ?? coverageSingle);
            this.release(output);
            output = next;
          }
        }
      };
      for (const plane of sortedPlanes) {
        if (plane.empty || (plane.alpha !== undefined && plane.alpha <= 0) || plane.target?.startsWith('*')) continue;
        const mode = plane.blend ?? 0;
        const displaySize = plane.hiDpi || plane.displayBacking ? physical : scaled && plane.overlay ? display : undefined;
        const targetSize = displaySize ?? (black ? worldSize : output);
        if (direct && plane.operations.every(op => op.type === 'sprites')) {
          const hasSprites = plane.operations.some(op => op.type === 'sprites' && op.sprites.length > 0);
          if (plane.operations.length > 0 && !hasSprites) continue;
          const planeBacking = backing(plane.id);
          if (!plane.target && !plane.hiDpi && !plane.filters?.length && !plane.transform && !plane.color &&
              (plane.alpha ?? 1) === 1 && mode <= 1 && !this.cache.has(plane.id) &&
              targetSize.width === planeBacking.width && targetSize.height === planeBacking.height) {
            ensureOutputSize(plane);
            if (this.directSprites(plane, output, planeBacking, planeSize(plane.id), black)) {
              if (hasSprites) black = false;
              continue;
            }
          }
        }
        const light = plane.lighting && mode === 4;
        const needCoverage = protect && (needsFinalGuard || targetSize.width < physical.width || targetSize.height < physical.height);
        // Fast path for the root visible master plane on High/Custom (no coverage mask needed):
        // composite its world relay + HUD directly onto the opaque black output surface instead of
        // allocating a full-display intermediate FBO and copying 2M+ pixels a second time.
        const canDirectRoot = black && !needCoverage && !light && (direct || plane.overlay) && !plane.target && !plane.transform
          && !plane.filters?.length && !plane.color && (plane.alpha === undefined || plane.alpha === 1) && mode <= 1
          && !!this.gpu.blendOpaque && !this.cache.has(plane.id) && !done.has(plane.id)
          && !foreground.length && !worldPrefix
          && plane.operations.length > 0
          && plane.operations.every(op => op.type === 'sprites' ? op.sprites.every(s => s.blend <= 1) : (op.blend ?? 0) <= 1);
        if (canDirectRoot) {
          const { width: pw, height: ph } = backing(plane.id), size = planeSize(plane.id);
          if (pw === targetSize.width && ph === targetSize.height) {
            ensureOutputSize(plane);
            const sx = pw / size.width, sy = ph / size.height;
            const rendered = this.renderOperations(pw, ph, plane.operations, renderPlane, filterIcon,
              false, planeSize, sx, sy, plane.hiDpi, undefined, output);
            if (rendered.surface) {
              black = false;
              encounteredOverlay = true;
              worldLight = undefined; lightRevision = '';
            }
            continue;
          }
        }
        // For the standard game + HUD relay, render HUD siblings once into an FBO,
        // composite onto the world relay, and reuse the same HUD FBO for coverage.
        const mixed = needCoverage && !light && plane.overlay && !plane.transform && !plane.filters?.length && !plane.color &&
          (plane.alpha === undefined || plane.alpha === 1) &&
          plane.operations[0]?.type === 'relay' && plane.operations[0].enhance;
        const canSplitHud = mixed && !done.has(plane.id) && !plane.target && plane.operations.length > 1
          && plane.operations.slice(1).every(op =>
            op.type === 'sprites' ? op.sprites.every(s => s.blend <= 1) : (op.blend ?? 0) <= 1);
        let raw: GPUSurface | null;
        let hudSurface: GPUSurface | null | undefined;
        let hudOwned = false;
        if (canSplitHud) {
          const { width: pw, height: ph } = backing(plane.id), size = planeSize(plane.id);
          const sx = pw / size.width, sy = ph / size.height;
          const cached = this.cache.get(plane.id);
          if (cached && cached.revision === plane.revision && (cached.surface === null || (cached.surface.width === pw && cached.surface.height === ph)) && cached.hud !== undefined) {
            this.cache.delete(plane.id); this.cache.set(plane.id, cached);
            raw = cached.surface;
            hudSurface = cached.hud;
            done.set(plane.id, raw);
            if (!raw) continue;
            ensureOutputSize(plane);
            black = false;
          } else if (black && mode <= 1 && !!this.gpu.blendOpaque && !foreground.length && !worldPrefix
              && pw === targetSize.width && ph === targetSize.height) {
            // Composite world + HUD directly onto output on Ultra (even when the root master
            // carries hiDpi maptext), avoiding `combined`, `smoothText` premultiply, and a
            // redundant second full-display copy while keeping `hudSurface` for Guard.
            const world = this.renderOperations(pw, ph, [plane.operations[0]], renderPlane, filterIcon,
              size.width === this.width && size.height === this.height, planeSize, sx, sy, plane.hiDpi, plane.hiDpi ? undefined : plane.id, undefined, true);
            const hud = this.renderOperations(pw, ph, plane.operations.slice(1), renderPlane, filterIcon,
              true, planeSize, sx, sy, plane.hiDpi);
            if (!world.surface && !hud.surface) continue;
            ensureOutputSize(plane);
            black = false;
            if (world.surface) {
              this.gpu.blendOpaque(output, world.surface, 0);
              if (world.owned) this.release(world.surface);
            }
            if (hud.surface) {
              this.gpu.blendOpaque(output, hud.surface, 0);
              updateCoverage(hud.surface, true, hud.owned);
            }
            encounteredOverlay = true;
            worldLight = undefined; lightRevision = '';
            continue;
          } else {
            const world = this.renderOperations(pw, ph, [plane.operations[0]], renderPlane, filterIcon,
              size.width === this.width && size.height === this.height, planeSize, sx, sy, plane.hiDpi, plane.hiDpi ? undefined : plane.id, undefined, true);
            const hud = this.renderOperations(pw, ph, plane.operations.slice(1), renderPlane, filterIcon,
              false, planeSize, sx, sy, plane.hiDpi);
            if (!world.surface && !hud.surface) {
              done.set(plane.id, null);
              if (plane.revision !== undefined) this.cacheSurface(plane.id, plane.revision, null, null);
              continue;
            }
            hudSurface = hud.surface;
            hudOwned = hud.owned;
            let rawOwned = false;
            if (world.surface && hud.surface) {
              const combined = this.takeFor(pw, ph);
              this.gpu.blend(combined, hud.surface, world.surface, 0);
              if (world.owned) this.release(world.surface);
              raw = combined;
              rawOwned = true;
            } else if (world.surface) {
              raw = world.surface;
              rawOwned = world.owned;
            } else {
              raw = hud.surface!;
              rawOwned = hud.owned;
              hudOwned = false;
            }
            if (plane.hiDpi) {
              const smooth = this.smoothText(raw, rawOwned);
              rawOwned ||= smooth !== raw;
              raw = smooth;
            }
            done.set(plane.id, raw);
            if (plane.revision !== undefined) {
              this.cacheSurface(plane.id, plane.revision, raw, hudOwned ? hudSurface : null);
              if (hudOwned) hudOwned = false;
            }
            ensureOutputSize(plane);
            black = false;
          }
        } else {
          raw = renderPlane(plane.id);
          if (!raw) continue;
          ensureOutputSize(plane);
          black = false;
        }
        const image = light && this.quality.smoothLighting && !this.lightInputs.has(plane.id) ? this.lightPass(raw, plane.id) : raw;
        if (light) { worldLight = this.lightInputs.get(plane.id) ?? raw; lightRevision = this.worldVersion(plane.id); }
        if (needCoverage && !light) {
          if (mixed) {
            if (mode <= 1) updateCoverage(raw, false);
            if (canSplitHud) {
              if (hudSurface) {
                updateCoverage(hudSurface, true, hudOwned);
              }
            } else if (plane.operations.length > 1) {
              const size = planeSize(plane.id);
              const hud = this.renderOperations(raw.width, raw.height, plane.operations.slice(1), renderPlane, filterIcon,
                false, planeSize, raw.width / size.width, raw.height / size.height);
              if (hud.surface) {
                updateCoverage(hud.surface, true, hud.owned);
              }
            }
          } else if (plane.overlay || (plane.world && mode <= 1)) updateCoverage(raw, !!plane.overlay);
        }
        // Multiplication distributes over foreground-over-background. Apply
        // the same attenuation to both, preserving translucent sprite edges.
        if (encounteredOverlay && gradeVisible && (plane.world && mode <= 1 || light && foreground.length)) {
          appendWorld(plane);
          foreground.push({ image, x: 0, y: 0, width: this.width, height: this.height, blend: mode, alpha: 1 });
          if (light) composite(image, mode);
          if (image !== raw) lightSurfaces.push(image);
          continue;
        }
        if (plane.overlay || foreground.length) { finishWorld(); worldLight = undefined; lightRevision = ''; }
        if (plane.overlay) encounteredOverlay = true;
        if ((this.quality.gi2d || this.quality.volumetric) && !encounteredOverlay) appendWorld(plane);
        if (gradeVisible && plane.world && !encounteredOverlay) worldPrefix = true;
        composite(image, mode, plane.world && !light);
        if (image !== raw) this.release(image);
      }
      finishWorld();
      const covSource = coverage ?? coverageSingle;
      if (covSource) {
        this.hudGuard = this.takeFor(output.width, output.height);
        this.gpu.post(this.hudGuard, covSource, covSource, PostPass.Guard);
        if (coverage) this.release(coverage);
      }
      if (coverageSingleOwned && coverageSingle) this.release(coverageSingle);
      this.relayGrades.clear();
      this.relayGradesNoSmaa.clear();
      for (const image of this.pinnedGrades) {
        this.pinnedGrades.delete(image);
        this.release(image);
      }
      for (const image of done.values()) if (image) this.release(image);
      this.trim(display ? physical.width * physical.height * 4 : 0, done.size);
      return output;
    } catch (error) {
      this.reset();
      this.trim(display ? physical.width * physical.height * 4 : 0, done.size);
      throw error;
    }
  }
}
