import { MAX_GRID_CELLS } from './sight-grid.js';
import { sortDrawOps } from './layer.js';
import type { App, Atom, ViewMsg } from './protocol.js';
import { flatten, TILE, type DrawOp } from './sprites.js';
import { withTransform } from './transform.js';

const directions = [[-1, -1], [0, -1], [1, -1], [-1, 0], [1, 0], [-1, 1], [0, 1], [1, 1]];
const atlasColumns = 32;
const paletteHeight = (256 / atlasColumns) * TILE;
const penumbraColors = [[5, 8, 14], [7, 9, 15], [4, 9, 14], [5, 8, 16]] as const;
const fadeBand = penumbraColors.length * paletteHeight;

const tileKey = (x: number, y: number) => `${x}:${y}`;
export const SURFACE_PAGE_TILES = 8;

export interface SurfacePixels {
  image: HTMLCanvasElement;
  pixels?: Uint8Array;
}

export interface RememberedSurface extends SurfacePixels {
  page: object;
  pageIndex: number;
  slot: number;
}

export const SEE_MOBS = 4;
export const SEE_OBJS = 8;
export const SEE_TURFS = 16;
export const SEE_THRU = 512;

export function isFullXray(flags = 0): boolean {
  return (flags & SEE_THRU) !== 0 || (flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) === (SEE_MOBS | SEE_OBJS | SEE_TURFS);
}

export function xrayRevealsOp(rank: number, loc: number | undefined, flags = 0, fogMode = 0): boolean {
  if (!flags || isFullXray(flags)) return false;
  if (rank === 2 && (flags & SEE_MOBS)) return true;
  if (fogMode === 1) {
    // Under SEE_TURFS dimmed-architecture fog, turfs, /objs and non-thermal images
    // are already rendered dimmed inside RENDER_PLANE_GAME; only SEE_MOBS thermals
    // pop through fullbright above the fog.
    return loc !== undefined && (flags & SEE_MOBS) !== 0;
  }
  if (rank === 1 && (flags & SEE_OBJS)) return true;
  return loc !== undefined && (flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) !== 0;
}

/** Pack (2*rx+1) x (2*ry+1) bottom-up RGBA8 grid:
 * R = anyOpaque (turf | movable), G = solid occlusion (legacy turf mask or R), B = sightShade, A = 255. */
export function buildFogGrid(view: ViewMsg): Uint8Array | null {
  if (!view.sightOpaque) return null;
  const cols = 2 * view.rx + 1, rows = 2 * view.ry + 1;
  if (cols <= 0 || rows <= 0 || cols * rows > MAX_GRID_CELLS) return null;
  const expected = Math.ceil((cols * rows) / 4);
  if (view.sightOpaque.length !== expected) return null;
  if (view.sightShade !== undefined && view.sightShade.length !== expected) return null;
  const turfOpaque = view.sightSolidOpaque?.length === expected ? view.sightSolidOpaque : view.sightTurfOpaque && view.sightTurfOpaque.length === expected
    ? view.sightTurfOpaque
    : view.sightOpaque;
  const out = new Uint8Array(cols * rows * 4);
  for (let i = 0; i < cols * rows; i++) {
    const opqNib = Number.parseInt(view.sightOpaque[i >> 2], 16) || 0;
    const turfNib = turfOpaque === view.sightOpaque ? opqNib : (Number.parseInt(turfOpaque[i >> 2], 16) || 0);
    const shadeNib = view.sightShade ? (Number.parseInt(view.sightShade[i >> 2], 16) || 0) : 0;
    const bit = 1 << (i & 3);
    const off = i * 4;
    out[off] = (opqNib & bit) ? 255 : 0;
    out[off + 1] = (turfNib & bit) ? 255 : 0;
    out[off + 2] = (shadeNib & bit) ? 255 : 0;
    out[off + 3] = 255;
  }
  return out;
}

export function ordinaryEye(view: ViewMsg): boolean {
  return view.sightShade !== undefined && view.mobId !== undefined && view.cz !== undefined
    && !((view.sightFlags ?? 0) & (SEE_MOBS | SEE_OBJS | SEE_TURFS | SEE_THRU));
}

function turfLight(app: App): App | undefined {
  const isLight = (child: App) => child.i === 'icons/effects/lighting_object.dmi';
  return app.u?.find(isLight) ?? app.o?.find(isLight);
}

/** Pixel snapshots from the ordinary eye, scoped to its current character and floor. */
export class SurfaceMemory {
  private cells = new Map<string, RememberedSurface>();
  private pages: object[] = [];
  private free: number[] = [];
  private nextSlot = 0;
  private scope?: string;
  revision = 0;

  scopeTo(view: ViewMsg) {
    const scope = `${view.mobId}:${view.cz}`;
    if (this.scope !== scope) this.clear();
    this.scope = scope;
  }

  save(x: number, y: number, surface: SurfacePixels | null) {
    const key = tileKey(x, y), previous = this.cells.get(key);
    const slotsPerPage = SURFACE_PAGE_TILES ** 2;
    const release = (cell: RememberedSurface) => this.free.push(cell.pageIndex * slotsPerPage + cell.slot);
    this.cells.delete(key);
    if (surface) {
      if (this.cells.size === 2048) {
        const oldest = this.cells.keys().next().value!;
        release(this.cells.get(oldest)!);
        this.cells.delete(oldest);
      }
      const absoluteSlot = previous
        ? previous.pageIndex * slotsPerPage + previous.slot
        : this.free.pop() ?? this.nextSlot++;
      const pageIndex = Math.floor(absoluteSlot / slotsPerPage);
      this.pages[pageIndex] ??= {};
      this.cells.set(key, { ...surface, page: this.pages[pageIndex], pageIndex, slot: absoluteSlot % slotsPerPage });
    } else if (previous) release(previous);
    if (surface || previous) this.revision++;
  }

  get(x: number, y: number) {
    return this.cells.get(tileKey(x, y));
  }

  clear() {
    this.cells.clear();
    this.free = [];
    this.nextSlot = 0;
    this.scope = undefined;
    this.revision++;
  }
}

/** Compose integer tile pixels from a previous ordinary view. Crop any oversized
 * sprites to the proven cell, and keep only that cell's already-published light. */
export function freezeSurface(
  ground: Atom, rows: readonly Atom[], lighting: boolean,
  frameFor: (op: DrawOp) => { image: CanvasImageSource; sw: number; sh: number } | null,
  prepareUpload = false,
): SurfacePixels | null {
  const light = turfLight(ground[5]);
  if (light?.s === 'lighting_dark' || (lighting && !light)) return null;
  const ops: DrawOp[] = [];
  const seq = { n: 0 };
  const staticAppearance = (app: App, plane: number | undefined, root = false): App | undefined => {
    if (app === light || app.an || app.particles || app.vi !== undefined || app.oid !== undefined || app.rs || app.rt ||
        app.filters?.length || (!root && app.p !== undefined && app.p > -32767 && app.p !== plane)) return;
    const keep = (children: App[] | undefined) => children?.flatMap(child => staticAppearance(child, plane) ?? []);
    return { ...app, mt: undefined, u: keep(app.u), o: keep(app.o) };
  };
  for (const row of rows) {
    const app = staticAppearance(row[5], row[5].p, true);
    if (app) flatten([0, 0, 0, row[3], '', app], ops, seq);
    else if (row === ground) return null;
  }
  if (!ops.some(op => !!op.icon)) return null;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = TILE;
  const ctx = canvas.getContext('2d', prepareUpload ? { willReadFrequently: true } : undefined)!;
  ctx.imageSmoothingEnabled = false;
  ctx.fillStyle = '#06080c';
  ctx.fillRect(0, 0, TILE, TILE);
  for (const op of sortDrawOps(ops)) {
    if (!op.icon || op.blend > 1 || op.layer >= 5000) continue;
    const frame = frameFor(op);
    if (!frame) return null;
    ctx.globalAlpha = op.alpha;
    const { image, sw, sh } = frame;
    withTransform(ctx, op.transform, op.px, TILE - op.py - sh, sw, sh, (x, y) => ctx.drawImage(image, x, y));
  }
  ctx.globalAlpha = 1;
  if (light) {
    const lightOps: DrawOp[] = [];
    flatten([0, 0, 0, 0, '', light], lightOps, { n: 0 });
    const frame = lightOps[0] && frameFor(lightOps[0]);
    if (!frame) return null;
    ctx.globalCompositeOperation = 'multiply';
    ctx.drawImage(frame.image, 0, 0, TILE, TILE);
    ctx.globalCompositeOperation = 'source-over';
  }
  // Keep the recorded light gradient and material contrast. This tint is
  // applied to the already-lit pixels rather than lifting the lighting floor.
  ctx.fillStyle = 'rgba(0, 0, 0, .58)';
  ctx.fillRect(0, 0, TILE, TILE);
  if (!prepareUpload) return { image: canvas, pixels: undefined };
  const pixels = trySurfaceUploadPixels(canvas);
  return pixels ? { image: canvas, pixels } : null;
}

/** Bottom-up opaque RGBA for WebGPU. Normal captures already have a CPU canvas;
 * a tile retained across a renderer switch can be read once on its first upload. */
export function surfaceUploadPixels(canvas: HTMLCanvasElement): Uint8Array {
  const { width, height } = canvas;
  const image = canvas.getContext('2d')!.getImageData(0, 0, width, height).data;
  const rowBytes = width * 4;
  const pixels = new Uint8Array(height * rowBytes);
  for (let y = 0; y < height; y++) {
    const from = (height - y - 1) * rowBytes;
    pixels.set(image.subarray(from, from + rowBytes), y * rowBytes);
  }
  return pixels;
}

/** Tainted-canvas-safe variant of `surfaceUploadPixels` used during movement memory capture. */
export function trySurfaceUploadPixels(canvas: HTMLCanvasElement): Uint8Array | undefined {
  try {
    return surfaceUploadPixels(canvas);
  } catch {
    return undefined;
  }
}

interface ShadeCell {
  x: number;
  y: number;
  sx: number;
  sy: number;
}

/** Hints from published light corners on visible turf. A sight-guard row
 * and a tile behind the current visibility mask contribute no color. */
export function sightShadeLights(view: ViewMsg): Int8Array {
  const cols = 2 * view.rx + 1;
  const tones = new Int8Array(cols * (2 * view.ry + 1));
  const guard = new Set(view.edgeGuard);
  for (const [id, x, y, rank, , app] of view.atoms) {
    const col = x - view.cx + view.rx, row = y - view.cy + view.ry;
    if (rank || col < 0 || col >= cols || row < 0 || row > 2 * view.ry || guard.has(id) ||
        sightShadeBlocks(view, col * TILE, row * TILE)) continue;
    const light = turfLight(app);
    const m = light?.c;
    if (light?.s === 'lighting_dark' || !Array.isArray(m) || m.length !== 20) continue;
    const corners = (channel: number) =>
      (Number(m[channel]) + Number(m[4 + channel]) + Number(m[8 + channel]) + Number(m[12 + channel])) / 4;
    const r = corners(0), g = corners(1), b = corners(2);
    const peak = Math.max(r, g, b), min = Math.min(r, g, b);
    if (!Number.isFinite(peak - min) || peak < .05 || peak - min < .1) continue;
    tones[row * cols + col] = peak === r ? 1 : peak === g ? 2 : 3;
  }
  return tones;
}

export function sightShadeBlocks(view: ViewMsg, x: number, y: number): boolean {
  const mask = view.sightShade, cols = 2 * view.rx + 1, rows = 2 * view.ry + 1;
  const col = Math.floor(x / TILE), row = Math.floor(y / TILE);
  if (!mask || mask.length !== Math.ceil(cols * rows / 4) || col < 0 || col >= cols || row < 0 || row >= rows) return false;
  const index = row * cols + col;
  return !!(Number.parseInt(mask[index >> 2], 16) & (1 << (index & 3)));
}

/** Decode the server's geometry. Each hidden tile chooses a procedural
 * edge pattern solely from its visible neighbors inside the viewport. */
export function sightShadeCells(mask: string, cols: number, rows: number, lights?: Int8Array): ShadeCell[] {
  const hidden = shadeMask(mask, cols, rows);
  if (!hidden) return [];
  const cells: ShadeCell[] = [];
  for (let row = 0; row < rows; row++) for (let col = 0; col < cols; col++) {
    if (!hidden(col, row)) continue;
    let edges = 0, tone = 0, toneDistance = Infinity;
    for (let i = 0; i < directions.length; i++) {
      const [dx, dy] = directions[i], nx = col + dx, ny = row + dy;
      if (nx < 0 || nx >= cols || ny < 0 || ny >= rows || hidden(nx, ny)) continue;
      edges |= 1 << i;
      const neighborTone = lights?.[ny * cols + nx];
      const distance = Math.abs(dx) + Math.abs(dy);
      if (neighborTone && distance < toneDistance) {
        tone = neighborTone;
        toneDistance = distance;
      }
    }
    cells.push({ x: col * TILE, y: row * TILE, sx: (edges % atlasColumns) * TILE, sy: Math.floor(edges / atlasColumns) * TILE + tone * paletteHeight });
  }
  return cells;
}

function shadeMask(mask: string, cols: number, rows: number) {
  if (mask.length !== Math.ceil(cols * rows / 4) || !/^[0-9a-f]+$/.test(mask)) return;
  const bits = Uint8Array.from(mask, digit => Number.parseInt(digit, 16));
  return (col: number, row: number) => {
    const i = row * cols + col;
    return (bits[i >> 2] >> (i & 3)) & 1;
  };
}

/** Fade the published world into the opaque shade. Saved tiles separately
 * meet unknown neighbors at the same dark boundary so saved texture never
 * ends in a bright rectangular edge. Nothing here changes the visibility mask. */
export function sightShadeFades(mask: string, cols: number, rows: number, remembered: ReadonlySet<number>): ShadeCell[] {
  const hidden = shadeMask(mask, cols, rows);
  if (!hidden) return [];
  const cells: ShadeCell[] = [];
  for (let row = 0; row < rows; row++) for (let col = 0; col < cols; col++) {
    const shaded = hidden(col, row);
    const saved = remembered.has(row * cols + col);
    let edges = 0;
    for (let i = 0; i < directions.length; i++) {
      const [dx, dy] = directions[i], nx = col + dx, ny = row + dy;
      if (nx < 0 || nx >= cols || ny < 0 || ny >= rows || !hidden(nx, ny)) continue;
      if (!shaded || saved !== remembered.has(ny * cols + nx)) edges |= 1 << i;
    }
    if (edges) cells.push({ x: col * TILE, y: row * TILE, sx: (edges % atlasColumns) * TILE,
      sy: Math.floor(edges / atlasColumns) * TILE + fadeBand });
  }
  return cells;
}

export function sightFadeAlpha(distance: number): number {
  const t = Math.max(0, 1 - distance / 18);
  return .84 * t * t * (3 - 2 * t);
}

let atlas: HTMLCanvasElement | undefined;

/** Share opaque shade and translucent falloff patterns across renderers. */
export function sightShadeAtlas(): HTMLCanvasElement {
  if (atlas) return atlas;
  const canvas = document.createElement('canvas');
  canvas.width = atlasColumns * TILE;
  canvas.height = fadeBand + paletteHeight;
  const ctx = canvas.getContext('2d')!;
  const image = ctx.createImageData(canvas.width, canvas.height);
  const tilePixels = TILE * TILE;
  const bandPixels = paletteHeight * canvas.width;
  // Distances use half-pixel units so the pixel-center samples index a
  // small integer table. The RGBA lookup and destination share native order.
  const radius = 2 * TILE;
  const farthest = radius * radius;
  const fadeBytes = new Uint8ClampedArray((farthest + 1) * 4);
  for (let d = 0; d <= farthest; d++) fadeBytes[d * 4 + 3] = sightFadeAlpha(Math.sqrt(d) / 2) * 255;
  const fade = new Uint32Array(fadeBytes.buffer);
  const palette = penumbraColors.map(([r, g, b]) => {
    const bytes = new Uint8ClampedArray((farthest + 1) * 4);
    for (let d = 0; d <= farthest; d++) {
      const distance = Math.sqrt(d);
      const t = distance / radius;
      // Contact darkens the first few pixels before the falloff blends into fog.
      const contact = Math.max(0, 1 - distance / 10);
      const penumbra = (1 - t) ** 2 * (1 + 2 * t) * (1 - .27 * contact);
      const i = d * 4;
      bytes[i] = 4 + penumbra * r;
      bytes[i + 1] = 5 + penumbra * g;
      bytes[i + 2] = 7 + penumbra * b;
      bytes[i + 3] = 255;
    }
    return new Uint32Array(bytes.buffer);
  });
  const edgeDistances = directions.map(([dx, dy]) => {
    const pixels = new Uint16Array(tilePixels);
    for (let y = 0; y < TILE; y++) for (let x = 0; x < TILE; x++) {
      const ex = dx < 0 ? 2 * x + 1 : dx > 0 ? 2 * (TILE - x) - 1 : 0;
      const ey = dy < 0 ? 2 * (TILE - y) - 1 : dy > 0 ? 2 * y + 1 : 0;
      pixels[y * TILE + x] = ex * ex + ey * ey;
    }
    return pixels;
  });
  const pixels = new Uint32Array(image.data.buffer, image.data.byteOffset, image.data.length / 4);
  const distances = new Uint16Array(256 * tilePixels);
  for (let edges = 0; edges < 256; edges++) {
    // Add the lowest selected direction to a mask whose distances already exist.
    const lowest = edges & -edges;
    const extra = lowest ? edgeDistances[31 - Math.clz32(lowest)] : undefined;
    const previous = (edges - lowest) * tilePixels;
    const current = edges * tilePixels;
    const left = (edges % atlasColumns) * TILE, top = Math.floor(edges / atlasColumns) * TILE;
    for (let y = 0; y < TILE; y++) for (let x = 0; x < TILE; x++) {
      const at = y * TILE + x;
      const distance = extra ? Math.min(distances[previous + at], extra[at]) : farthest;
      distances[current + at] = distance;
      const p = (top + y) * canvas.width + left + x;
      for (let tone = 0; tone < palette.length; tone++) {
        pixels[p + tone * bandPixels] = palette[tone][distance];
      }
      pixels[p + palette.length * bandPixels] = fade[distance];
    }
  }
  ctx.putImageData(image, 0, 0);
  return atlas = canvas;
}
