import { checkMapSize, MAX_MAP_TILES, parseAllDmmZLevels } from "./dmm-client-parse";
import { classifyPrefabCategory, extractPipingLayer, isPrefabLocked, isPrefabVisible } from "./layers";
import type {
  AtomKind,
  FullMapResponse,
  LayerCategory,
  LayerFilterState,
  MapRenderSource,
  MergeMapResponse,
  PrefabDto,
  ProjectIndexV2,
  TypeMeta,
  VarEntry,
} from "./project-types";

export type PaintMode = "add" | "replace_same" | "replace_layer";
export type PasteMergeMode = "replace" | "overlay";

export interface TileBlock {
  width: number;
  height: number;
  /** Row-major (bottom-to-top, left-to-right): index = dy * width + dx */
  tiles: (PrefabDto[] | null)[];
  label?: string;
}

export interface SaveTileEdit {
  x: number;
  y: number;
  z: number;
  stack: PrefabDto[];
  repeat?: [number, number, number][];
}

export interface SaveMapPayload {
  path: string;
  sha256: string;
  edits: SaveTileEdit[];
  sanitize?: boolean;
  prune_unused_keys?: boolean;
  dme?: string;
}

export interface ExportFullPayload {
  path?: string;
  sha256?: string;
  width?: number;
  height?: number;
  edits: SaveTileEdit[];
  sanitize?: boolean;
  prune_unused_keys?: boolean;
  dme?: string;
}

export interface MapDraftSnapshot {
  format: "dmrun-world-doc-v2";
  path: string | null;
  sha256: string | null;
  width: number;
  height: number;
  z: number;
  z_levels: number[];
  edits: SaveTileEdit[];
  updated_at: number;
  title?: string;
  suggested_path?: string;
  z_names?: [number, string][];
  z_sources?: [number, { path: string; sourceZ: number }][];
  live?: { z?: number; x: number; y: number };
}

interface UndoEntry {
  z: number;
  idx: number;
  before: PrefabDto[] | null;
  after: PrefabDto[] | null;
}

interface UndoBatch {
  label?: string;
  entries: UndoEntry[];
}

const MAX_UNDO_BATCHES = 200;

const CW_DIR: Record<number, number> = {
  1: 4,
  4: 2,
  2: 8,
  8: 1,
  5: 6,
  6: 10,
  10: 9,
  9: 5,
};

const CCW_DIR: Record<number, number> = {
  1: 8,
  8: 2,
  2: 4,
  4: 1,
  5: 9,
  9: 10,
  10: 6,
  6: 5,
};

const MIRROR_H_DIR: Record<number, number> = {
  1: 1,
  2: 2,
  4: 8,
  8: 4,
  5: 9,
  9: 5,
  6: 10,
  10: 6,
};

const MIRROR_V_DIR: Record<number, number> = {
  1: 2,
  2: 1,
  4: 4,
  8: 8,
  5: 6,
  6: 5,
  9: 10,
  10: 9,
};

export function inferAtomKind(path: string): AtomKind {
  if (path === "/area" || path.startsWith("/area/")) return "area";
  if (path === "/turf" || path.startsWith("/turf/")) return "turf";
  if (path === "/obj" || path.startsWith("/obj/")) return "obj";
  if (path === "/mob" || path.startsWith("/mob/")) return "mob";
  return "unknown";
}

export function makePrefab(path: string, vars: VarEntry[] = []): PrefabDto {
  return {
    kind: inferAtomKind(path),
    path,
    vars: vars.map((v) => ({ key: v.key, value: v.value })),
  };
}

export function clonePrefab(p: PrefabDto): PrefabDto {
  return {
    kind: p.kind || inferAtomKind(p.path),
    path: p.path,
    vars: p.vars.length ? p.vars.map((v) => ({ key: v.key, value: v.value })) : [],
  };
}

export function cloneStack(stack: readonly PrefabDto[] | null): PrefabDto[] | null {
  if (stack === null) return null;
  return stack.map(clonePrefab);
}

export function getPrefabVar(p: PrefabDto, key: string): string | undefined {
  for (let i = 0; i < p.vars.length; i++) {
    if (p.vars[i].key === key) return p.vars[i].value;
  }
  return undefined;
}

export function setPrefabVar(p: PrefabDto, key: string, value: string | null): PrefabDto {
  const next = clonePrefab(p);
  const idx = next.vars.findIndex((v) => v.key === key);
  if (value === null) {
    if (idx >= 0) next.vars.splice(idx, 1);
  } else if (idx >= 0) {
    next.vars[idx].value = value;
  } else {
    next.vars.push({ key, value });
  }
  return next;
}

export function parseNumericVar(p: PrefabDto, key: string): number | undefined {
  const raw = getPrefabVar(p, key);
  if (raw === undefined) return undefined;
  const trimmed = raw.trim();
  if (!/^-?\d+(?:\.\d+)?$/.test(trimmed)) return undefined;
  const num = Number(trimmed);
  return Number.isFinite(num) ? num : undefined;
}

function formatNumber(n: number): string {
  const normalized = Object.is(n, -0) ? 0 : n;
  return Number.isInteger(normalized) ? String(normalized) : String(normalized);
}

export function rotateDirCW(dir: number): number {
  return CW_DIR[dir] ?? dir;
}

export function rotateDirCCW(dir: number): number {
  return CCW_DIR[dir] ?? dir;
}

export function mirrorDirH(dir: number): number {
  return MIRROR_H_DIR[dir] ?? dir;
}

export function mirrorDirV(dir: number): number {
  return MIRROR_V_DIR[dir] ?? dir;
}

function lookupMeta(index: ProjectIndexV2 | undefined, path: string): TypeMeta | undefined {
  return index?.types[path];
}

function transformPrefab(
  p: PrefabDto,
  dirMap: Record<number, number>,
  transformPxPy: (px: number, py: number) => [number, number],
  index?: ProjectIndexV2,
): PrefabDto {
  let next = clonePrefab(p);
  const explicitDir = parseNumericVar(next, "dir");
  if (explicitDir !== undefined && dirMap[explicitDir] !== undefined) {
    next = setPrefabVar(next, "dir", String(dirMap[explicitDir]));
  } else if (explicitDir === undefined && index && (next.kind === "obj" || next.kind === "mob")) {
    const metaDir = lookupMeta(index, next.path)?.dir;
    if (metaDir !== undefined && dirMap[metaDir] !== undefined) {
      const rotated = dirMap[metaDir];
      if (rotated !== metaDir) {
        next = setPrefabVar(next, "dir", String(rotated));
      }
    }
  }

  const px = parseNumericVar(next, "pixel_x");
  const py = parseNumericVar(next, "pixel_y");
  if (px !== undefined || py !== undefined) {
    const [npx, npy] = transformPxPy(px ?? 0, py ?? 0);
    next = setPrefabVar(next, "pixel_x", npx === 0 ? null : formatNumber(npx));
    next = setPrefabVar(next, "pixel_y", npy === 0 ? null : formatNumber(npy));
  }

  const pw = parseNumericVar(next, "pixel_w");
  const pz = parseNumericVar(next, "pixel_z");
  if (pw !== undefined || pz !== undefined) {
    const [npw, npz] = transformPxPy(pw ?? 0, pz ?? 0);
    next = setPrefabVar(next, "pixel_w", npw === 0 ? null : formatNumber(npw));
    next = setPrefabVar(next, "pixel_z", npz === 0 ? null : formatNumber(npz));
  }

  return next;
}

export function rotatePrefabCW(p: PrefabDto, index?: ProjectIndexV2): PrefabDto {
  return transformPrefab(p, CW_DIR, (px, py) => [py, -px], index);
}

export function rotatePrefabCCW(p: PrefabDto, index?: ProjectIndexV2): PrefabDto {
  return transformPrefab(p, CCW_DIR, (px, py) => [-py, px], index);
}

export function mirrorPrefabH(p: PrefabDto, index?: ProjectIndexV2): PrefabDto {
  return transformPrefab(p, MIRROR_H_DIR, (px, py) => [-px, py], index);
}

export function mirrorPrefabV(p: PrefabDto, index?: ProjectIndexV2): PrefabDto {
  return transformPrefab(p, MIRROR_V_DIR, (px, py) => [px, -py], index);
}

/**
 * Rotate a row-major bottom-to-top TileBlock 90° clockwise.
 * Y-up coordinate rotation: (dx, dy) in (W, H) -> (dy, W - 1 - dx) in (H, W).
 * Also rotates prefab `dir` and `pixel_x`/`pixel_y` (`(px, py) -> (py, -px)`).
 */
export function rotateBlockCW(block: TileBlock, index?: ProjectIndexV2): TileBlock {
  const newWidth = block.height;
  const newHeight = block.width;
  const tiles: (PrefabDto[] | null)[] = new Array(newWidth * newHeight).fill(null);
  for (let dy = 0; dy < block.height; dy++) {
    for (let dx = 0; dx < block.width; dx++) {
      const src = block.tiles[dy * block.width + dx];
      const nx = dy;
      const ny = block.width - 1 - dx;
      tiles[ny * newWidth + nx] = src ? src.map((p) => rotatePrefabCW(p, index)) : null;
    }
  }
  return { width: newWidth, height: newHeight, tiles, label: block.label };
}

/** Mirror a TileBlock horizontally (left <-> right, East <-> West). */
export function mirrorBlockH(block: TileBlock, index?: ProjectIndexV2): TileBlock {
  const tiles: (PrefabDto[] | null)[] = new Array(block.width * block.height).fill(null);
  for (let dy = 0; dy < block.height; dy++) {
    for (let dx = 0; dx < block.width; dx++) {
      const src = block.tiles[dy * block.width + dx];
      const nx = block.width - 1 - dx;
      tiles[dy * block.width + nx] = src ? src.map((p) => mirrorPrefabH(p, index)) : null;
    }
  }
  return { width: block.width, height: block.height, tiles, label: block.label };
}

/** Mirror a TileBlock vertically (bottom <-> top, South <-> North). */
export function mirrorBlockV(block: TileBlock, index?: ProjectIndexV2): TileBlock {
  const tiles: (PrefabDto[] | null)[] = new Array(block.width * block.height).fill(null);
  for (let dy = 0; dy < block.height; dy++) {
    for (let dx = 0; dx < block.width; dx++) {
      const src = block.tiles[dy * block.width + dx];
      const ny = block.height - 1 - dy;
      tiles[ny * block.width + dx] = src ? src.map((p) => mirrorPrefabV(p, index)) : null;
    }
  }
  return { width: block.width, height: block.height, tiles, label: block.label };
}

export function canonicalStackKey(stack: readonly PrefabDto[] | null): string {
  if (stack === null) return "NULL";
  let out = "";
  for (let i = 0; i < stack.length; i++) {
    const p = stack[i];
    if (i > 0) out += "\x1e";
    out += p.kind + "\x1f" + p.path;
    if (p.vars.length) {
      for (let j = 0; j < p.vars.length; j++) {
        out += "\x1d" + p.vars[j].key + "=" + p.vars[j].value;
      }
    }
  }
  return out;
}

export function stacksEqual(
  a: readonly PrefabDto[] | null,
  b: readonly PrefabDto[] | null,
): boolean {
  if (a === b) return true;
  if (a === null || b === null) return false;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const pa = a[i];
    const pb = b[i];
    if (pa.path !== pb.path || pa.kind !== pb.kind || pa.vars.length !== pb.vars.length) {
      return false;
    }
    for (let j = 0; j < pa.vars.length; j++) {
      if (pa.vars[j].key !== pb.vars[j].key || pa.vars[j].value !== pb.vars[j].value) {
        return false;
      }
    }
  }
  return true;
}

/**
 * SS14-style Smart Replace grouping key for `/obj` and `/mob` atoms.
 * Two atoms with the same key will replace each other in `"replace_same"` paint mode.
 */
export function smartReplaceKey(p: PrefabDto, index?: ProjectIndexV2): string {
  const path = p.path;
  const meta = lookupMeta(index, path);
  const dir = parseNumericVar(p, "dir") ?? meta?.dir ?? 2;

  if (p.kind === "turf") return "turf";
  if (p.kind === "area") return "area";

  if (/^\/obj\/structure\/cable(?:\/|$)/.test(path)) return "cable";
  if (/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(path)) {
    const layer = extractPipingLayer(p, meta) ?? parseNumericVar(p, "piping_layer") ?? meta?.piping_layer ?? 2;
    return `pipe:${layer}`;
  }
  if (/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(path)) return "disposalpipe";
  if (/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(path)) return "firedoor";
  if (/^\/obj\/machinery\/door(?:\/|$)/.test(path)) return "door";
  if (/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(path)) {
    const isFull = /fulltile|reinforced\/full|spawner\/structure\/window/.test(path);
    return isFull ? "window:full" : `window:${dir}`;
  }
  if (/^\/obj\/structure\/grille(?:\/|$)/.test(path)) return "grille";
  if (/^\/obj\/structure\/lattice(?:\/|$)/.test(path)) return "lattice";
  if (/^\/obj\/machinery\/light(?:\/|$)/.test(path)) return `light:${dir}`;
  if (/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(path)) return "apc";
  if (/^\/obj\/structure\/table(?:\/|$)/.test(path)) return "table";
  if (/^\/obj\/structure\/chair(?:\/|$)/.test(path)) return "chair";
  if (/^\/obj\/machinery\/computer(?:\/|$)/.test(path)) return "computer";
  if (/^\/obj\/structure\/closet(?:\/|$)/.test(path)) return "closet";
  if (/^\/obj\/effect\/turf_decal(?:\/|$)/.test(path)) return `decal:${path}:${dir}`;

  return `exact:${path}:${dir}`;
}

/** Bresenham integer line points (inclusive of endpoints). */
export function linePoints(x0: number, y0: number, x1: number, y1: number): { x: number; y: number }[] {
  const pts: { x: number; y: number }[] = [];
  let cx = x0;
  let cy = y0;
  const dx = Math.abs(x1 - x0);
  const dy = Math.abs(y1 - y0);
  const sx = x0 < x1 ? 1 : -1;
  const sy = y0 < y1 ? 1 : -1;
  let err = dx - dy;
  while (true) {
    pts.push({ x: cx, y: cy });
    if (cx === x1 && cy === y1) break;
    const e2 = 2 * err;
    if (e2 > -dy) {
      err -= dy;
      cx += sx;
    }
    if (e2 < dx) {
      err += dx;
      cy += sy;
    }
  }
  return pts;
}

/** Rectangle tile points (filled or 1-tile outline). */
export function rectPoints(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  filled: boolean,
): { x: number; y: number }[] {
  const minX = Math.min(x0, x1);
  const maxX = Math.max(x0, x1);
  const minY = Math.min(y0, y1);
  const maxY = Math.max(y0, y1);
  const pts: { x: number; y: number }[] = [];
  for (let y = minY; y <= maxY; y++) {
    for (let x = minX; x <= maxX; x++) {
      if (filled || x === minX || x === maxX || y === minY || y === maxY) {
        pts.push({ x, y });
      }
    }
  }
  return pts;
}

/** Iterative 4-neighbor flood fill points starting at (startX, startY). */
export function floodFillPoints(
  doc: MapDocument,
  startX: number,
  startY: number,
  matchFn: (stack: readonly PrefabDto[] | null) => boolean,
  maxTiles = 65536,
): { x: number; y: number }[] {
  if (!doc.contains(startX, startY)) return [];
  if (!matchFn(doc.getStack(startX, startY))) return [];
  const total = doc.width * doc.height;
  const visited = new Uint8Array(total);
  const queueX = new Int32Array(Math.min(total, maxTiles + 1));
  const queueY = new Int32Array(Math.min(total, maxTiles + 1));
  const out: { x: number; y: number }[] = [];

  let head = 0;
  let tail = 0;
  const startIdx = doc.tileIndex(startX, startY);
  visited[startIdx] = 1;
  queueX[tail] = startX;
  queueY[tail] = startY;
  tail++;

  while (head < tail && out.length < maxTiles) {
    const cx = queueX[head];
    const cy = queueY[head];
    head++;
    out.push({ x: cx, y: cy });

    const neighbors: [number, number][] = [
      [cx + 1, cy],
      [cx - 1, cy],
      [cx, cy + 1],
      [cx, cy - 1],
    ];
    for (let i = 0; i < 4; i++) {
      const nx = neighbors[i][0];
      const ny = neighbors[i][1];
      if (!doc.contains(nx, ny)) continue;
      const nIdx = doc.tileIndex(nx, ny);
      if (visited[nIdx]) continue;
      if (!matchFn(doc.getStack(nx, ny))) continue;
      visited[nIdx] = 1;
      if (tail < queueX.length) {
        queueX[tail] = nx;
        queueY[tail] = ny;
        tail++;
      }
    }
  }
  return out;
}

function stripZSuffix(stem: string): string {
  const cleaned = stem.replace(/(?:[._-]?z\d+|_level\d+)$/i, "");
  return cleaned || stem;
}

function deriveMergedTitle(paths: string[]): string {
  const first = paths[0] ?? "merged";
  const base = first.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i, "") ?? "merged";
  const root = stripZSuffix(base);
  return paths.length > 1 ? `${root} (${paths.length} files)` : base;
}

function deriveSuggestedSavePath(paths: string[], label?: string): string {
  const first = (paths[0] ?? "").replace(/\\/g, "/");
  const lastSlash = first.lastIndexOf("/");
  const dir = lastSlash >= 0 ? first.slice(0, lastSlash) : "_maps";
  const rawStem = label
    ? label.trim().replace(/[^\w.-]+/g, "_").replace(/^_+|_+$/g, "")
    : stripZSuffix((lastSlash >= 0 ? first.slice(lastSlash + 1) : first).replace(/\.dmm$/i, "") || "station");
  const stem = rawStem || "station";
  const suffix = stem.endsWith("_merged") ? "" : "_merged";
  return `${dir}/${stem}${suffix}.dmm`;
}

export class MapDocument implements MapRenderSource {
  path: string | null = null;
  sha256: string | null = null;
  tgm = true;
  width: number;
  height: number;
  z: number;
  zLevels: number[];
  zSources?: Map<number, { path: string; sourceZ: number }>;
  zNames?: Map<number, string>;
  displayTitle?: string;
  suggestedSavePath?: string;
  /** True when created from a live-server capture (export-only, never overwrites workspace disk). */
  isLiveSnapshot = false;
  /** Actual 1-based live server Z-level captured by this virtual snapshot. */
  liveZ?: number;
  /** 1-based live server X/Y origin corresponding to local tile (1, 1) of this snapshot. */
  liveOriginX = 1;
  liveOriginY = 1;
  revision = 1;
  savedRevision = 1;

  diffTiles: Set<number>;
  lintHighlights = new Map<number, "error" | "warning" | "info">();
  searchHighlights = new Set<number>();
  player?: { x: number; y: number; dir: number };

  private layers = new Map<number, (PrefabDto[] | null)[]>();
  private originals = new Map<number, (PrefabDto[] | null)[]>();
  private diffByZ = new Map<number, Set<number>>();

  private dirtyIndices = new Set<number>();
  private dirtyAll = true;

  private undoStack: UndoBatch[] = [];
  private redoStack: UndoBatch[] = [];
  private activeBatch: {
    label?: string;
    depth: number;
    byKey: Map<string, UndoEntry>;
  } | null = null;

  constructor(width: number, height: number, z = 1, zLevels: number[] = [z]) {
    this.width = Math.max(1, Math.floor(width));
    this.height = Math.max(1, Math.floor(height));
    this.z = z;
    this.zLevels = zLevels.length ? [...zLevels] : [z];
    this.diffTiles = new Set<number>();
    this.diffByZ.set(z, this.diffTiles);
  }

  static createBlank(
    width = 32,
    height = 32,
    zCount = 1,
    turfPath = "/turf/open/floor/iron",
    areaPath = "/area/space",
  ): MapDocument {
    const zLevels = Array.from({ length: Math.max(1, Math.min(32, zCount)) }, (_, i) => i + 1);
    const doc = new MapDocument(width, height, 1, zLevels);
    const baseStack: PrefabDto[] = [makePrefab(turfPath), makePrefab(areaPath)];
    const size = doc.width * doc.height;
    checkMapSize(doc.width, doc.height, zLevels.length);
    const tiles = new Array<PrefabDto[] | null>(size).fill(baseStack);
    for (const zl of zLevels) {
      doc.layers.set(zl, tiles);
      doc.originals.set(zl, tiles);
      doc.diffByZ.set(zl, new Set<number>());
    }
    doc.diffTiles = doc.diffByZ.get(1)!;
    doc.dirtyAll = true;
    return doc;
  }

  static createLiveSnapshot(opts: {
    width: number;
    height: number;
    liveZ: number;
    liveOriginX?: number;
    liveOriginY?: number;
    title: string;
    zLabel?: string;
    tiles: (PrefabDto[] | null)[];
  }): MapDocument {
    const w = Math.max(1, Math.floor(opts.width));
    const h = Math.max(1, Math.floor(opts.height));
    checkMapSize(w, h, 1);
    const doc = new MapDocument(w, h, 1, [1]);
    doc.path = null;
    doc.sha256 = null;
    doc.isLiveSnapshot = true;
    doc.liveZ = Math.max(1, Math.floor(opts.liveZ));
    doc.liveOriginX = Math.max(1, Math.floor(opts.liveOriginX ?? 1));
    doc.liveOriginY = Math.max(1, Math.floor(opts.liveOriginY ?? 1));
    doc.displayTitle = opts.title;
    doc.zNames = new Map([[1, opts.zLabel || `Live Z${doc.liveZ}`]]);
    const size = w * h;
    const spaceTile: PrefabDto[] = [makePrefab("/turf/open/space"), makePrefab("/area/space")];
    const current = new Array<PrefabDto[] | null>(size);
    const baseline = new Array<PrefabDto[] | null>(size);
    for (let i = 0; i < size; i++) {
      const stack = opts.tiles[i];
      const safe = stack && stack.length > 0 ? stack.map(clonePrefab) : spaceTile;
      current[i] = safe;
      baseline[i] = safe;
    }
    doc.layers.set(1, current);
    doc.originals.set(1, baseline);
    doc.diffByZ.set(1, new Set<number>());
    doc.diffTiles = doc.diffByZ.get(1)!;
    doc.dirtyAll = true;
    return doc;
  }

  static createStarterStation(): MapDocument {
    const w = 32;
    const h = 24;
    const doc = new MapDocument(w, h, 1, [1]);
    const size = w * h;
    const spaceTile: PrefabDto[] = [
      makePrefab("/turf/open/space"),
      makePrefab("/area/space"),
    ];
    const floorTile: PrefabDto[] = [
      makePrefab("/turf/open/floor/iron"),
      makePrefab("/area/station/hallway/primary"),
    ];
    const wallTile: PrefabDto[] = [
      makePrefab("/turf/closed/wall"),
      makePrefab("/area/station/hallway/primary"),
    ];
    const medFloor: PrefabDto[] = [
      makePrefab("/turf/open/floor/iron/white"),
      makePrefab("/area/station/medical/medbay"),
    ];
    const medWall: PrefabDto[] = [
      makePrefab("/turf/closed/wall"),
      makePrefab("/area/station/medical/medbay"),
    ];
    const engFloor: PrefabDto[] = [
      makePrefab("/turf/open/floor/plating"),
      makePrefab("/area/station/engineering"),
    ];
    const engHazard: PrefabDto[] = [
      makePrefab("/turf/open/floor/hazard"),
      makePrefab("/area/station/engineering"),
    ];
    const engWall: PrefabDto[] = [
      makePrefab("/turf/closed/wall"),
      makePrefab("/area/station/engineering"),
    ];
    const rwallTile: PrefabDto[] = [
      makePrefab("/turf/closed/wall/r_wall"),
      makePrefab("/area/station/command/bridge"),
    ];
    const bridgeFloor: PrefabDto[] = [
      makePrefab("/turf/open/floor/iron/dark"),
      makePrefab("/area/station/command/bridge"),
    ];
    const makeWindowTile = (areaPath: string): PrefabDto[] => [
      makePrefab("/obj/structure/grille"),
      makePrefab("/obj/structure/window/reinforced/fulltile"),
      makePrefab("/turf/open/floor/plating"),
      makePrefab(areaPath),
    ];
    const hallWindow = makeWindowTile("/area/station/hallway/primary");
    const medWindow = makeWindowTile("/area/station/medical/medbay");
    const bridgeWindow = makeWindowTile("/area/station/command/bridge");

    const tiles: (PrefabDto[] | null)[] = new Array(size).fill(spaceTile);
    const set = (x: number, y: number, s: PrefabDto[]) => {
      tiles[(y - 1) * w + (x - 1)] = s;
    };
    const prepend = (x: number, y: number, ...items: PrefabDto[]) => {
      const idx = (y - 1) * w + (x - 1);
      const cur = tiles[idx] ?? spaceTile;
      tiles[idx] = [...items, ...cur];
    };

    // 1. Central Hallway & East Command Bridge shell (x = 4..29, y = 4..21)
    for (let y = 4; y <= 21; y++) {
      for (let x = 4; x <= 29; x++) {
        // East Command Bridge (x = 21..29, y = 4..21)
        if (x >= 21) {
          const onBorder = x === 21 || x === 29 || y === 4 || y === 21;
          if (onBorder) {
            if ((y === 4 || y === 21) && x >= 24 && x <= 26) {
              set(x, y, bridgeWindow);
            } else if (x === 29 && y >= 10 && y <= 14) {
              set(x, y, bridgeWindow);
            } else {
              set(x, y, rwallTile);
            }
          } else {
            set(x, y, bridgeFloor);
          }
          continue;
        }

        // North-West Medbay alcove (x = 4..11, y = 15..21)
        if (x <= 11 && y >= 15) {
          const onBorder = x === 4 || x === 11 || y === 15 || y === 21;
          if (onBorder) {
            if (y === 21 && (x === 6 || x === 7)) set(x, y, medWindow);
            else set(x, y, medWall);
          } else {
            set(x, y, medFloor);
          }
          continue;
        }

        // South-West Engineering alcove (x = 4..11, y = 4..10)
        if (x <= 11 && y <= 10) {
          const onBorder = x === 4 || x === 11 || y === 4 || y === 10;
          set(x, y, onBorder ? engWall : engFloor);
          continue;
        }

        // Central Hallway (x = 4..11, y = 11..14) + (x = 12..20, y = 4..21)
        const onHallBorder = x === 4 || y === 4 || y === 21;
        if (onHallBorder) {
          if ((y === 4 || y === 21) && x >= 14 && x <= 17) set(x, y, hallWindow);
          else set(x, y, wallTile);
        } else {
          set(x, y, floorTile);
        }
      }
    }

    // Engineering industrial hazard threshold tiles
    set(8, 9, engHazard);
    set(6, 7, engHazard);

    // 2. Department Airlocks (External, Medical, Engineering, Command)
    set(4, 12, [
      makePrefab("/obj/machinery/door/airlock/external", [{ key: "dir", value: "4" }]),
      makePrefab("/turf/open/floor/plating"),
      makePrefab("/area/station/hallway/primary"),
    ]);
    set(8, 15, [
      makePrefab("/obj/machinery/door/airlock/medical", [{ key: "dir", value: "2" }]),
      ...medFloor,
    ]);
    set(8, 10, [
      makePrefab("/obj/machinery/door/airlock/engineering", [{ key: "dir", value: "2" }]),
      ...engFloor,
    ]);
    set(21, 12, [
      makePrefab("/obj/machinery/door/airlock/command", [{ key: "dir", value: "4" }]),
      ...bridgeFloor,
    ]);

    // 3. Connected Infrastructure Spine: Power Cable + Supply (L4) + Scrubbers (L2) + Disposals
    const addSpine = (x: number, y: number, cableState: string, pipeDir: number, disposalKind = "segment") => {
      prepend(
        x,
        y,
        makePrefab("/obj/structure/cable", [{ key: "icon_state", value: cableState }]),
        makePrefab("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4", [
          { key: "piping_layer", value: "4" },
          { key: "dir", value: String(pipeDir) },
        ]),
        makePrefab("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2", [
          { key: "piping_layer", value: "2" },
          { key: "dir", value: String(pipeDir) },
        ]),
        makePrefab(`/obj/structure/disposalpipe/${disposalKind}`, [{ key: "dir", value: String(pipeDir) }]),
      );
    };

    // Engineering power terminal & spine head -> elbow north -> hallway -> Bridge
    prepend(
      6,
      6,
      makePrefab("/obj/machinery/power/terminal", [{ key: "dir", value: "8" }]),
      makePrefab("/obj/structure/cable", [{ key: "icon_state", value: "0-4" }]),
    );
    addSpine(7, 6, "4-8", 4);
    addSpine(8, 6, "1-8", 9);
    for (let y = 7; y <= 11; y++) {
      addSpine(8, y, "1-2", 2);
    }
    addSpine(8, 12, "2-4", 6);
    for (let x = 9; x <= 25; x++) {
      addSpine(x, 12, "4-8", 4);
    }
    addSpine(26, 12, "0-8", 4, "trunk");

    // 4. North-West Medbay furnishings
    prepend(5, 19, makePrefab("/obj/structure/bed"));
    prepend(5, 17, makePrefab("/obj/structure/bed"));
    prepend(9, 20, makePrefab("/obj/machinery/computer/med_data", [{ key: "dir", value: "2" }]));
    prepend(9, 19, makePrefab("/obj/structure/chair/office", [{ key: "dir", value: "1" }]));
    prepend(10, 20, makePrefab("/obj/structure/closet/medical"));
    prepend(7, 20, makePrefab("/obj/machinery/light", [{ key: "dir", value: "1" }]));
    prepend(6, 16, makePrefab("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4", [{ key: "dir", value: "2" }]));

    // 5. South-West Engineering furnishings
    prepend(5, 9, makePrefab("/obj/machinery/power/apc", [{ key: "dir", value: "1" }]));
    prepend(6, 9, makePrefab("/obj/structure/closet/engineering"));
    prepend(9, 9, makePrefab("/obj/machinery/light", [{ key: "dir", value: "1" }]));
    prepend(5, 8, makePrefab("/obj/machinery/computer/power", [{ key: "dir", value: "4" }]));
    prepend(6, 8, makePrefab("/obj/structure/chair", [{ key: "dir", value: "8" }]));
    prepend(5, 6, makePrefab("/obj/machinery/power/smes/engineering"));
    prepend(10, 6, makePrefab("/obj/structure/closet/crate"));

    // 6. Central Hallway furnishings, decals, vending & lights
    prepend(5, 12, makePrefab("/obj/effect/turf_decal", [{ key: "dir", value: "8" }]));
    prepend(20, 12, makePrefab("/obj/effect/turf_decal/tile/blue", [{ key: "dir", value: "4" }]));
    prepend(15, 12, makePrefab("/obj/effect/landmark/start"));
    prepend(6, 14, makePrefab("/obj/machinery/light", [{ key: "dir", value: "1" }]));
    prepend(12, 20, makePrefab("/obj/machinery/vending"));
    prepend(13, 20, makePrefab("/obj/machinery/disposal/bin"));
    prepend(15, 20, makePrefab("/obj/machinery/light", [{ key: "dir", value: "1" }]));
    prepend(18, 20, makePrefab("/obj/machinery/power/apc", [{ key: "dir", value: "1" }]));
    prepend(19, 20, makePrefab("/obj/machinery/light", [{ key: "dir", value: "1" }]));
    prepend(14, 16, makePrefab("/obj/structure/table"));
    prepend(15, 16, makePrefab("/obj/structure/table"));
    prepend(16, 16, makePrefab("/obj/structure/table"));
    prepend(14, 15, makePrefab("/obj/structure/chair", [{ key: "dir", value: "1" }]));
    prepend(16, 15, makePrefab("/obj/structure/chair", [{ key: "dir", value: "1" }]));
    prepend(15, 17, makePrefab("/obj/structure/chair", [{ key: "dir", value: "2" }]));
    prepend(15, 7, makePrefab("/obj/structure/table"));
    prepend(16, 7, makePrefab("/obj/structure/table"));
    prepend(15, 6, makePrefab("/obj/structure/chair", [{ key: "dir", value: "1" }]));
    prepend(12, 5, makePrefab("/obj/structure/closet"));
    prepend(13, 5, makePrefab("/obj/structure/closet"));
    prepend(15, 5, makePrefab("/obj/machinery/light", [{ key: "dir", value: "2" }]));
    prepend(19, 5, makePrefab("/obj/machinery/light", [{ key: "dir", value: "2" }]));

    // 7. East Command Bridge consoles, crewman, lockers, APC & tactical desk
    prepend(24, 16, makePrefab("/obj/machinery/computer/communications", [{ key: "dir", value: "2" }]));
    prepend(25, 16, makePrefab("/obj/machinery/computer/crew", [{ key: "dir", value: "2" }]));
    prepend(26, 16, makePrefab("/obj/machinery/computer/security", [{ key: "dir", value: "2" }]));
    prepend(24, 15, makePrefab("/obj/structure/chair/office", [{ key: "dir", value: "1" }]));
    prepend(25, 15, makePrefab("/obj/structure/chair/office", [{ key: "dir", value: "1" }]));
    prepend(26, 15, makePrefab("/obj/structure/chair/office", [{ key: "dir", value: "1" }]));
    prepend(25, 13, makePrefab("/mob/living/carbon/human", [{ key: "dir", value: "2" }]));
    prepend(24, 8, makePrefab("/obj/structure/table"));
    prepend(25, 8, makePrefab("/obj/structure/table"));
    prepend(26, 8, makePrefab("/obj/structure/table"));
    prepend(25, 9, makePrefab("/obj/structure/chair/office", [{ key: "dir", value: "2" }]));
    prepend(22, 19, makePrefab("/obj/structure/closet/command"));
    prepend(22, 18, makePrefab("/obj/structure/closet"));
    prepend(22, 6, makePrefab("/obj/structure/closet/security"));
    prepend(23, 20, makePrefab("/obj/machinery/power/apc", [{ key: "dir", value: "1" }]));
    prepend(25, 20, makePrefab("/obj/machinery/light", [{ key: "dir", value: "1" }]));
    prepend(25, 5, makePrefab("/obj/machinery/light", [{ key: "dir", value: "2" }]));
    prepend(26, 10, makePrefab("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2", [{ key: "dir", value: "1" }]));

    doc.layers.set(1, tiles);
    doc.originals.set(1, tiles);
    doc.diffByZ.set(1, new Set<number>());
    doc.diffTiles = doc.diffByZ.get(1)!;
    doc.savedRevision = doc.revision;
    doc.dirtyAll = true;
    return doc;
  }

  static fromFullMap(resp: FullMapResponse): MapDocument {
    const zLevels = resp.z_levels?.length ? [...resp.z_levels] : [resp.z || 1];
    const doc = new MapDocument(resp.width, resp.height, resp.z || zLevels[0], zLevels);
    doc.path = resp.path;
    doc.sha256 = resp.sha256;
    doc.tgm = resp.tgm;
    doc.loadZLevel(resp);
    doc.savedRevision = doc.revision;
    return doc;
  }

  /**
   * Construct a unified multi-Z `MapDocument` from `POST /api/v1/atelier/dmm/merge`.
   * Z1 is populated immediately from `resp.first_layer`; remaining Z-levels are tracked
   * in `zSources` for lazy loading and padding on demand.
   */
  static fromMergedMap(resp: MergeMapResponse, label?: string, zNames?: string[]): MapDocument {
    const zLevels = resp.z_levels?.length ? [...resp.z_levels] : [1];
    const doc = new MapDocument(resp.width, resp.height, 1, zLevels);
    doc.tgm = true;
    doc.loadZLevelPadded(resp.first_layer, 1, true);

    if (zNames && zNames.length > 0) {
      doc.zNames = new Map<number, string>();
      zNames.forEach((n, idx) => {
        if (n && n.trim()) doc.zNames!.set(idx + 1, n.trim());
      });
    }

    if (resp.saved_path && resp.sha256) {
      doc.path = resp.saved_path;
      doc.sha256 = resp.sha256;
      doc.zSources = undefined;
      doc.displayTitle = undefined;
      doc.suggestedSavePath = resp.saved_path;
    } else {
      doc.path = null;
      doc.sha256 = null;
      doc.zSources = new Map<number, { path: string; sourceZ: number }>();
      for (const s of resp.sources) {
        doc.zSources.set(s.z, { path: s.path, sourceZ: s.source_z });
      }
      const uniquePaths = Array.from(new Set(resp.sources.map((s) => s.path)));
      doc.displayTitle = label?.trim() || deriveMergedTitle(uniquePaths);
      doc.suggestedSavePath = deriveSuggestedSavePath(uniquePaths, label);
    }

    doc.savedRevision = doc.revision;
    doc.dirtyAll = true;
    return doc;
  }

  /**
   * Merge one or more locally parsed `.dmm` texts directly in memory (preserving all
   * Z-levels inside each file and padding smaller layers to the unified max bounds
   * with `/turf/open/space` + `/area/space`).
   */
  static mergeParsedMaps(maps: Array<{ name: string; text: string }>): MapDocument {
    if (!maps.length) {
      throw new Error("mergeParsedMaps requires at least one .dmm map");
    }

    const parsedLayers: FullMapResponse[] = [];
    let maxW = 1;
    let maxH = 1;
    let remaining = MAX_MAP_TILES;
    for (const item of maps) {
      const layers = parseAllDmmZLevels(item.text, item.name, remaining);
      for (const layer of layers) {
        maxW = Math.max(maxW, layer.width);
        maxH = Math.max(maxH, layer.height);
        checkMapSize(maxW, maxH, parsedLayers.length + 1);
        remaining -= layer.keys.length;
        parsedLayers.push(layer);
      }
    }

    const zLevels = parsedLayers.map((_, idx) => idx + 1);
    const doc = new MapDocument(maxW, maxH, 1, zLevels);
    doc.path = null;
    doc.sha256 = null;
    doc.tgm = true;
    doc.displayTitle = deriveMergedTitle(maps.map((m) => m.name));
    doc.suggestedSavePath = deriveSuggestedSavePath(maps.map((m) => m.name));

    for (let i = 0; i < parsedLayers.length; i++) {
      doc.loadZLevelPadded(parsedLayers[i], i + 1, i === 0);
    }

    doc.switchZ(1);
    doc.savedRevision = doc.revision;
    doc.dirtyAll = true;
    return doc;
  }

  get isMerged(): boolean {
    return Boolean(this.zSources && this.zSources.size > 0);
  }

  /**
   * Load or refresh a Z-level from a `FullMapResponse`.
   * Dictionary entries are normalized once and shared by reference until mutated,
   * making 512×512 map loads fast and memory-light.
   */
  loadZLevel(resp: FullMapResponse, opts?: { switchTo?: boolean; targetZ?: number }): void {
    const switchTo = opts?.switchTo ?? true;
    const zl = opts?.targetZ ?? (resp.z || 1);
    const isInitialLoad = this.layers.size === 0;

    if (isInitialLoad) {
      this.path = resp.path;
      this.sha256 = resp.sha256;
      this.tgm = resp.tgm;
      this.width = resp.width;
      this.height = resp.height;
      if (resp.z_levels?.length) this.zLevels = [...resp.z_levels];
    } else if (resp.z_levels?.length && !this.zSources) {
      this.zLevels = [...resp.z_levels];
    }

    this.installLayer(resp, zl, switchTo, null);
  }

  /** Pad missing tiles and the margins of smaller merged maps with space. */
  loadZLevelPadded(resp: FullMapResponse, targetZ: number, switchTo = true): void {
    this.installLayer(resp, targetZ, switchTo, [makePrefab("/turf/open/space"), makePrefab("/area/space")]);
  }

  private installLayer(resp: FullMapResponse, zl: number, switchTo: boolean, padding: PrefabDto[] | null): void {
    checkMapSize(this.width, this.height, this.layers.size + Number(!this.layers.has(zl)));
    const dict = new Map<string, PrefabDto[]>();
    for (const [key, stack] of Object.entries(resp.dictionary)) {
      dict.set(key, stack.map(p => ({
        kind: p.kind || inferAtomKind(p.path),
        path: p.path,
        vars: p.vars?.map(v => ({ key: v.key, value: v.value })) ?? [],
      })));
    }
    const tiles = new Array<PrefabDto[] | null>(this.width * this.height).fill(padding);
    const w = Math.min(this.width, resp.width), h = Math.min(this.height, resp.height);
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const key = resp.keys[y * resp.width + x];
        if (key != null) tiles[y * this.width + x] = dict.get(key) ?? padding;
      }
    }
    this.layers.set(zl, tiles);
    this.originals.set(zl, tiles);
    if (!this.zLevels.includes(zl)) this.zLevels = [...this.zLevels, zl].sort((a, b) => a - b);
    const diff = new Set<number>();
    this.diffByZ.set(zl, diff);
    if (switchTo) this.z = zl;
    if (this.z === zl) this.diffTiles = diff;
    this.markAllDirty();
    this.revision++;
  }

  hasZLoaded(z: number): boolean {
    return this.layers.has(z);
  }

  hasOpenspaceTurf(z = this.z): boolean {
    const tiles = this.layers.get(z);
    if (!tiles) return false;
    const seen = new Set<readonly PrefabDto[]>();
    for (let i = 0; i < tiles.length; i++) {
      const stack = tiles[i];
      if (!stack || seen.has(stack)) continue;
      seen.add(stack);
      for (let j = 0; j < stack.length; j++) {
        const p = stack[j];
        if (
          (p.kind === "turf" || p.path.startsWith("/turf")) &&
          (p.path === "/turf/open/openspace" || p.path.startsWith("/turf/open/openspace/"))
        ) {
          return true;
        }
      }
    }
    return false;
  }

  switchZ(z: number): boolean {
    if (!this.layers.has(z)) return false;
    if (this.z === z) return true;
    this.z = z;
    let diff = this.diffByZ.get(z);
    if (!diff) {
      diff = new Set<number>();
      this.diffByZ.set(z, diff);
    }
    this.diffTiles = diff;
    this.dirtyAll = true;
    this.dirtyIndices.clear();
    this.revision++;
    return true;
  }

  contains(x: number, y: number): boolean {
    return x >= 1 && x <= this.width && y >= 1 && y <= this.height;
  }

  tileIndex(x: number, y: number): number {
    return (y - 1) * this.width + (x - 1);
  }

  tileCoords(idx: number): { x: number; y: number } {
    return { x: (idx % this.width) + 1, y: Math.floor(idx / this.width) + 1 };
  }

  getStack(x: number, y: number, z = this.z): readonly PrefabDto[] | null {
    if (!this.contains(x, y)) return null;
    const layer = this.layers.get(z);
    if (!layer) return null;
    return layer[(y - 1) * this.width + (x - 1)] ?? null;
  }

  getOriginalStack(x: number, y: number, z = this.z): readonly PrefabDto[] | null {
    if (!this.contains(x, y)) return null;
    const layer = this.originals.get(z);
    if (!layer) return null;
    return layer[(y - 1) * this.width + (x - 1)] ?? null;
  }

  consumeDirty(): ReadonlySet<number> | "all" {
    if (this.dirtyAll) {
      this.dirtyAll = false;
      this.dirtyIndices.clear();
      return "all";
    }
    if (this.dirtyIndices.size === 0) return this.dirtyIndices;
    const snap = new Set(this.dirtyIndices);
    this.dirtyIndices.clear();
    return snap;
  }

  markAllDirty(): void {
    this.dirtyAll = true;
    this.dirtyIndices.clear();
  }

  get totalChangedTiles(): number {
    let sum = 0;
    for (const s of this.diffByZ.values()) sum += s.size;
    return sum;
  }

  get dirty(): boolean {
    return this.totalChangedTiles > 0;
  }

  get canUndo(): boolean {
    return this.undoStack.length > 0;
  }

  get canRedo(): boolean {
    return this.redoStack.length > 0;
  }

  beginBatch(label?: string): void {
    if (this.activeBatch) {
      this.activeBatch.depth++;
      return;
    }
    this.activeBatch = {
      label,
      depth: 1,
      byKey: new Map<string, UndoEntry>(),
    };
  }

  commitBatch(): void {
    if (!this.activeBatch) return;
    this.activeBatch.depth--;
    if (this.activeBatch.depth > 0) return;

    const batch = this.activeBatch;
    this.activeBatch = null;

    const entries: UndoEntry[] = [];
    for (const entry of batch.byKey.values()) {
      if (!stacksEqual(entry.before, entry.after)) {
        entries.push(entry);
      }
    }
    if (!entries.length) return;
    this.undoStack.push({ label: batch.label, entries });
    if (this.undoStack.length > MAX_UNDO_BATCHES) {
      this.undoStack.shift();
    }
    this.redoStack.length = 0;
  }

  abortBatch(): void {
    if (!this.activeBatch) return;
    const batch = this.activeBatch;
    this.activeBatch = null;
    // Revert all tentative edits from the aborted batch
    for (const entry of batch.byKey.values()) {
      this.applyDirect(entry.z, entry.idx, entry.before);
    }
  }

  private applyDirect(z: number, idx: number, stack: PrefabDto[] | null): void {
    let layer = this.layers.get(z);
    if (!layer) return;
    // All edits, including undo and redo, replace stacks here. Share the
    // saved array until the first write to this Z level.
    if (layer === this.originals.get(z)) {
      layer = layer.slice();
      this.layers.set(z, layer);
    }
    layer[idx] = stack;
    const orig = this.originals.get(z)?.[idx] ?? null;
    let diff = this.diffByZ.get(z);
    if (!diff) {
      diff = new Set<number>();
      this.diffByZ.set(z, diff);
    }
    if (stacksEqual(stack, orig)) {
      diff.delete(idx);
    } else {
      diff.add(idx);
    }
    if (z === this.z) {
      this.diffTiles = diff;
      if (!this.dirtyAll) this.dirtyIndices.add(idx);
    }
    this.revision++;
  }

  setTileStack(x: number, y: number, nextStack: readonly PrefabDto[] | null, z = this.z): boolean {
    if (!this.contains(x, y)) return false;
    const layer = this.layers.get(z);
    if (!layer) return false;
    const idx = this.tileIndex(x, y);
    const current = layer[idx] ?? null;
    const cloned = cloneStack(nextStack);
    if (stacksEqual(current, cloned)) return false;

    const autoBatch = !this.activeBatch;
    if (autoBatch) this.beginBatch("edit");
    const key = `${z}:${idx}`;
    const existing = this.activeBatch!.byKey.get(key);
    if (existing) {
      existing.after = cloned;
    } else {
      this.activeBatch!.byKey.set(key, {
        z,
        idx,
        before: cloneStack(current),
        after: cloned,
      });
    }
    this.applyDirect(z, idx, cloned);
    if (autoBatch) this.commitBatch();
    return true;
  }

  paintPrefab(
    x: number,
    y: number,
    prefab: PrefabDto,
    mode: PaintMode = "replace_same",
    index?: ProjectIndexV2,
    filter?: LayerFilterState,
  ): boolean {
    if (!this.contains(x, y)) return false;
    const current = this.getStack(x, y);
    if (current === null) return false;

    const item = clonePrefab(prefab);
    item.kind = item.kind || inferAtomKind(item.path);
    const meta = lookupMeta(index, item.path);
    if (filter && isPrefabLocked(item, filter, meta)) return false;

    const next = current.map(clonePrefab);

    if (item.kind === "area") {
      const existingIdx = next.findIndex((p) => p.kind === "area");
      if (existingIdx >= 0) next[existingIdx] = item;
      else next.push(item);
      return this.setTileStack(x, y, next);
    }

    if (item.kind === "turf") {
      const existingIdx = next.findIndex((p) => p.kind === "turf");
      if (existingIdx >= 0) next[existingIdx] = item;
      else {
        const areaIdx = next.findIndex((p) => p.kind === "area");
        if (areaIdx >= 0) next.splice(areaIdx, 0, item);
        else next.push(item);
      }
      return this.setTileStack(x, y, next);
    }

    // obj / mob / unknown
    if (mode === "replace_layer") {
      const targetCat = classifyPrefabCategory(item, meta);
      for (let i = next.length - 1; i >= 0; i--) {
        if (next[i].kind === "turf" || next[i].kind === "area") continue;
        const pMeta = lookupMeta(index, next[i].path);
        if (classifyPrefabCategory(next[i], pMeta) === targetCat) {
          if (!filter || !isPrefabLocked(next[i], filter, pMeta)) {
            next.splice(i, 1);
          }
        }
      }
    } else if (mode === "replace_same") {
      const key = smartReplaceKey(item, index);
      let replaced = false;
      for (let i = next.length - 1; i >= 0; i--) {
        if (next[i].kind === "turf" || next[i].kind === "area") continue;
        const pMeta = lookupMeta(index, next[i].path);
        if (filter && isPrefabLocked(next[i], filter, pMeta)) continue;
        if (smartReplaceKey(next[i], index) === key) {
          next[i] = item;
          replaced = true;
          break;
        }
      }
      if (replaced) {
        return this.setTileStack(x, y, next);
      }
    }

    // Insert right before turf/area to maintain canonical DMM stack order
    const insertAt = next.findIndex((p) => p.kind === "turf" || p.kind === "area");
    if (insertAt >= 0) next.splice(insertAt, 0, item);
    else next.push(item);

    return this.setTileStack(x, y, next);
  }

  eraseTopVisible(
    x: number,
    y: number,
    filter: LayerFilterState,
    index?: ProjectIndexV2,
    spaceTurf = "/turf/open/space",
  ): boolean {
    const current = this.getStack(x, y);
    if (!current || current.length === 0) return false;
    const next = current.map(clonePrefab);

    // First look for topmost visible & unlocked obj/mob/unknown
    for (let i = next.length - 1; i >= 0; i--) {
      const p = next[i];
      if (p.kind === "turf" || p.kind === "area") continue;
      const meta = lookupMeta(index, p.path);
      if (!isPrefabVisible(p, filter, meta)) continue;
      if (isPrefabLocked(p, filter, meta)) continue;
      next.splice(i, 1);
      return this.setTileStack(x, y, next);
    }

    // If no objects/mobs left to erase, reset turf to space if turf is visible & unlocked
    const turfIdx = next.findIndex((p) => p.kind === "turf");
    if (turfIdx >= 0) {
      const turf = next[turfIdx];
      const meta = lookupMeta(index, turf.path);
      if (
        isPrefabVisible(turf, filter, meta) &&
        !isPrefabLocked(turf, filter, meta) &&
        turf.path !== spaceTurf
      ) {
        next[turfIdx] = makePrefab(spaceTurf);
        return this.setTileStack(x, y, next);
      }
    }
    return false;
  }

  eraseCategory(
    x: number,
    y: number,
    category: LayerCategory,
    index?: ProjectIndexV2,
    spaceTurf = "/turf/open/space",
  ): boolean {
    const current = this.getStack(x, y);
    if (!current) return false;
    const next = current.map(clonePrefab);
    let changed = false;

    if (category === "turf") {
      const ti = next.findIndex((p) => p.kind === "turf");
      if (ti >= 0 && next[ti].path !== spaceTurf) {
        next[ti] = makePrefab(spaceTurf);
        changed = true;
      }
    } else if (category === "area") {
      const ai = next.findIndex((p) => p.kind === "area");
      if (ai >= 0 && next[ai].path !== "/area/space") {
        next[ai] = makePrefab("/area/space");
        changed = true;
      }
    } else {
      for (let i = next.length - 1; i >= 0; i--) {
        const p = next[i];
        if (p.kind === "turf" || p.kind === "area") continue;
        if (classifyPrefabCategory(p, lookupMeta(index, p.path)) === category) {
          next.splice(i, 1);
          changed = true;
        }
      }
    }
    return changed ? this.setTileStack(x, y, next) : false;
  }

  eraseRect(
    x1: number,
    y1: number,
    x2: number,
    y2: number,
    filter: LayerFilterState,
    index?: ProjectIndexV2,
  ): number {
    const minX = Math.max(1, Math.min(x1, x2));
    const maxX = Math.min(this.width, Math.max(x1, x2));
    const minY = Math.max(1, Math.min(y1, y2));
    const maxY = Math.min(this.height, Math.max(y1, y2));
    let count = 0;
    this.beginBatch("erase_rect");
    for (let y = minY; y <= maxY; y++) {
      for (let x = minX; x <= maxX; x++) {
        if (this.eraseTopVisible(x, y, filter, index)) count++;
      }
    }
    this.commitBatch();
    return count;
  }

  mutateVar(x: number, y: number, stackIdx: number, key: string, value: string | null): boolean {
    const current = this.getStack(x, y);
    if (!current || stackIdx < 0 || stackIdx >= current.length) return false;
    const next = current.map(clonePrefab);
    next[stackIdx] = setPrefabVar(next[stackIdx], key, value);
    return this.setTileStack(x, y, next);
  }

  replaceStackItemPath(x: number, y: number, stackIdx: number, newPath: string): boolean {
    const current = this.getStack(x, y);
    if (!current || stackIdx < 0 || stackIdx >= current.length) return false;
    const next = current.map(clonePrefab);
    next[stackIdx] = {
      ...next[stackIdx],
      kind: inferAtomKind(newPath),
      path: newPath,
    };
    return this.setTileStack(x, y, next);
  }

  reorderStack(x: number, y: number, fromIdx: number, toIdx: number): boolean {
    const current = this.getStack(x, y);
    if (!current) return false;
    if (
      fromIdx < 0 ||
      fromIdx >= current.length ||
      toIdx < 0 ||
      toIdx >= current.length ||
      fromIdx === toIdx
    ) {
      return false;
    }
    const next = current.map(clonePrefab);
    const [moved] = next.splice(fromIdx, 1);
    next.splice(toIdx, 0, moved);
    return this.setTileStack(x, y, next);
  }

  deleteStackItem(x: number, y: number, idx: number): boolean {
    const current = this.getStack(x, y);
    if (!current || idx < 0 || idx >= current.length) return false;
    // Prevent deleting the sole turf or area so DMM stays valid
    const item = current[idx];
    if (item.kind === "turf" && current.filter((p) => p.kind === "turf").length <= 1) {
      return false;
    }
    if (item.kind === "area" && current.filter((p) => p.kind === "area").length <= 1) {
      return false;
    }
    const next = current.map(clonePrefab);
    next.splice(idx, 1);
    return this.setTileStack(x, y, next);
  }

  duplicateStackItem(x: number, y: number, idx: number): boolean {
    const current = this.getStack(x, y);
    if (!current || idx < 0 || idx >= current.length) return false;
    const item = current[idx];
    if (item.kind === "turf" || item.kind === "area") return false;
    const next = current.map(clonePrefab);
    next.splice(idx + 1, 0, clonePrefab(item));
    return this.setTileStack(x, y, next);
  }

  addStackItem(x: number, y: number, prefab: PrefabDto): boolean {
    return this.paintPrefab(x, y, prefab, "add");
  }

  countPath(path: string): number {
    let count = 0;
    for (const stack of this.layers.get(this.z) ?? []) for (const item of stack ?? []) if (item.path === path) count++;
    return count;
  }

  replacePath(path: string, prefab: PrefabDto): number {
    let count = 0;
    this.beginBatch("replace_all");
    for (let y = 1; y <= this.height; y++) {
      for (let x = 1; x <= this.width; x++) {
        const stack = this.getStack(x, y);
        if (!stack?.some((item) => item.path === path)) continue;
        this.setTileStack(x, y, stack.map((item) => {
          if (item.path !== path) return item;
          count++;
          return prefab;
        }));
      }
    }
    this.commitBatch();
    return count;
  }

  sanitizePrefab(x: number, y: number, stackIdx: number, defaults: Record<string, string>): number {
    const current = this.getStack(x, y);
    if (!current || stackIdx < 0 || stackIdx >= current.length) return 0;
    const item = current[stackIdx];
    const kept = item.vars.filter((v) => {
      const def = defaults[v.key];
      if (def === undefined) return true;
      return v.value.trim() !== def.trim();
    });
    const removed = item.vars.length - kept.length;
    if (removed <= 0) return 0;
    const next = current.map(clonePrefab);
    next[stackIdx].vars = kept.map((v) => ({ key: v.key, value: v.value }));
    this.setTileStack(x, y, next);
    return removed;
  }

  sanitizeTile(
    x: number,
    y: number,
    lookupDefaults: (path: string) => Record<string, string> | undefined,
  ): number {
    const current = this.getStack(x, y);
    if (!current) return 0;
    let totalRemoved = 0;
    const next = current.map((p) => {
      const defs = lookupDefaults(p.path);
      if (!defs || !p.vars.length) return clonePrefab(p);
      const kept = p.vars.filter((v) => {
        const def = defs[v.key];
        return def === undefined || v.value.trim() !== def.trim();
      });
      totalRemoved += p.vars.length - kept.length;
      return {
        kind: p.kind,
        path: p.path,
        vars: kept.map((v) => ({ key: v.key, value: v.value })),
      };
    });
    if (totalRemoved > 0) this.setTileStack(x, y, next);
    return totalRemoved;
  }

  undo(): boolean {
    if (this.activeBatch) this.commitBatch();
    const batch = this.undoStack.pop();
    if (!batch) return false;
    for (let i = batch.entries.length - 1; i >= 0; i--) {
      const e = batch.entries[i];
      this.applyDirect(e.z, e.idx, cloneStack(e.before));
    }
    this.redoStack.push(batch);
    return true;
  }

  redo(): boolean {
    if (this.activeBatch) this.commitBatch();
    const batch = this.redoStack.pop();
    if (!batch) return false;
    for (let i = 0; i < batch.entries.length; i++) {
      const e = batch.entries[i];
      this.applyDirect(e.z, e.idx, cloneStack(e.after));
    }
    this.undoStack.push(batch);
    return true;
  }

  copyRegion(x1: number, y1: number, x2: number, y2: number): TileBlock {
    const minX = Math.max(1, Math.min(x1, x2));
    const maxX = Math.min(this.width, Math.max(x1, x2));
    const minY = Math.max(1, Math.min(y1, y2));
    const maxY = Math.min(this.height, Math.max(y1, y2));
    const width = Math.max(1, maxX - minX + 1);
    const height = Math.max(1, maxY - minY + 1);
    const tiles: (PrefabDto[] | null)[] = new Array(width * height).fill(null);
    for (let dy = 0; dy < height; dy++) {
      for (let dx = 0; dx < width; dx++) {
        tiles[dy * width + dx] = cloneStack(this.getStack(minX + dx, minY + dy));
      }
    }
    return {
      width,
      height,
      tiles,
      label: `${width}×${height} (${minX},${minY})`,
    };
  }

  pasteBlock(
    originX: number,
    originY: number,
    block: TileBlock,
    mergeMode: PasteMergeMode = "replace",
    index?: ProjectIndexV2,
  ): number {
    let changed = 0;
    this.beginBatch("paste");
    for (let dy = 0; dy < block.height; dy++) {
      for (let dx = 0; dx < block.width; dx++) {
        const tx = originX + dx;
        const ty = originY + dy;
        if (!this.contains(tx, ty)) continue;
        const src = block.tiles[dy * block.width + dx];
        if (!src) continue;

        if (mergeMode === "replace") {
          if (this.setTileStack(tx, ty, src)) changed++;
        } else {
          // Overlay: keep target turf/area unless source overrides non-space turf, append non-duplicate objs/mobs
          let tileChanged = false;
          for (const prefab of src) {
            if (prefab.kind === "area") continue;
            if (prefab.kind === "turf" && prefab.path.includes("/space")) continue;
            if (this.paintPrefab(tx, ty, prefab, "replace_same", index)) {
              tileChanged = true;
            }
          }
          if (tileChanged) changed++;
        }
      }
    }
    this.commitBatch();
    return changed;
  }

  /**
   * Pick top visible non-area atom at (x, y) for Eyedropper (Alt+Click).
   */
  pickTopVisible(
    x: number,
    y: number,
    filter: LayerFilterState,
    index?: ProjectIndexV2,
  ): PrefabDto | null {
    const stack = this.getStack(x, y);
    if (!stack) return null;
    for (let i = stack.length - 1; i >= 0; i--) {
      const p = stack[i];
      if (p.kind === "area") continue;
      if (isPrefabVisible(p, filter, lookupMeta(index, p.path))) {
        return clonePrefab(p);
      }
    }
    const turf = stack.find((p) => p.kind === "turf");
    return turf ? clonePrefab(turf) : stack[0] ? clonePrefab(stack[0]) : null;
  }

  /**
   * Build compact edits containing ONLY tiles modified vs original snapshots.
   * When `groupRepeats` is true, identical stacks are deduplicated with `repeat`.
   */
  buildDiffEdits(groupRepeats = true): SaveTileEdit[] {
    const grouped = new Map<string, SaveTileEdit>();
    const flat: SaveTileEdit[] = [];
    for (const [zl, diffSet] of this.diffByZ.entries()) {
      const layer = this.layers.get(zl);
      if (!layer || diffSet.size === 0) continue;
      for (const idx of diffSet) {
        const stack = layer[idx];
        if (!stack) continue;
        const { x, y } = this.tileCoords(idx);
        if (!groupRepeats) {
          flat.push({ x, y, z: zl, stack: stack.map(clonePrefab) });
          continue;
        }
        const key = canonicalStackKey(stack);
        const existing = grouped.get(key);
        if (existing) {
          existing.repeat ??= [];
          existing.repeat.push([x, y, zl]);
        } else {
          grouped.set(key, { x, y, z: zl, stack: stack.map(clonePrefab) });
        }
      }
    }
    return groupRepeats ? Array.from(grouped.values()) : flat;
  }

  /**
   * Build grouped edits representing ALL tiles across all loaded Z-levels
   * (for exporting a newly created unsaved map).
   */
  buildAllEdits(): SaveTileEdit[] {
    const grouped = new Map<string, SaveTileEdit>();
    for (const [zl, layer] of this.layers.entries()) {
      for (let idx = 0; idx < layer.length; idx++) {
        const stack = layer[idx];
        if (!stack) continue;
        const { x, y } = this.tileCoords(idx);
        const key = canonicalStackKey(stack);
        const existing = grouped.get(key);
        if (existing) {
          existing.repeat ??= [];
          existing.repeat.push([x, y, zl]);
        } else {
          grouped.set(key, { x, y, z: zl, stack: stack.map(clonePrefab) });
        }
      }
    }
    return Array.from(grouped.values());
  }

  buildSavePayload(opts?: {
    sanitize?: boolean;
    pruneUnusedKeys?: boolean;
    dme?: string;
    groupRepeats?: boolean;
  }): SaveMapPayload {
    if (!this.path || !this.sha256) {
      throw new Error("Cannot save in-place: map has no workspace path or sha256");
    }
    return {
      path: this.path,
      sha256: this.sha256,
      edits: this.buildDiffEdits(opts?.groupRepeats ?? true),
      ...(opts?.sanitize !== undefined && { sanitize: opts.sanitize }),
      ...(opts?.pruneUnusedKeys !== undefined && { prune_unused_keys: opts.pruneUnusedKeys }),
      ...(opts?.dme && { dme: opts.dme }),
    };
  }

  buildExportFullPayload(opts?: {
    sanitize?: boolean;
    pruneUnusedKeys?: boolean;
    dme?: string;
    groupRepeats?: boolean;
  }): ExportFullPayload {
    if (this.path && this.sha256) {
      return this.buildSavePayload(opts);
    }
    return {
      width: this.width,
      height: this.height,
      edits: this.buildAllEdits(),
      ...(opts?.sanitize !== undefined && { sanitize: opts.sanitize }),
      ...(opts?.pruneUnusedKeys !== undefined && { prune_unused_keys: opts.pruneUnusedKeys }),
      ...(opts?.dme && { dme: opts.dme }),
    };
  }

  /**
   * Alias for `exportToTgmString()`: serialize all loaded Z-levels `(1,1,1)`..`(1,1,N)` into TGM `.dmm`.
   */
  serializeTgm(): string {
    return this.exportToTgmString();
  }

  /**
   * Serialize the active/loaded map document directly into a valid TGM-formatted `.dmm` string
   * covering all loaded Z-levels for offline/demo mode, merged maps, or newly created maps.
   */
  exportToTgmString(): string {
    const alphabet = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const base = alphabet.length;
    const formatPrefab = (p: PrefabDto): string => {
      if (!p.vars || p.vars.length === 0) return p.path;
      const entries = p.vars.map((v) => `\t${v.key} = ${v.value}`).join(";\n");
      return `${p.path}{\n${entries}\n\t}`;
    };

    const defaultSpaceStack: PrefabDto[] = [
      makePrefab("/turf/open/space"),
      makePrefab("/area/space"),
    ];
    const keyByCanonical = new Map<string, string>();
    const defs: { key: string; stack: PrefabDto[] }[] = [];
    const sortedZ = this.getLoadedZLevels();

    // First pass: collect unique stacks so we pick a minimal key length.
    const canonicalList: { canonical: string; stack: PrefabDto[] }[] = [];
    const seen = new Set<string>();
    let hasNullTile = false;
    for (const zl of sortedZ) {
      const layer = this.layers.get(zl);
      if (!layer) continue;
      for (let i = 0; i < layer.length; i++) {
        const stack = layer[i];
        if (!stack) {
          hasNullTile = true;
          continue;
        }
        const c = canonicalStackKey(stack);
        if (!seen.has(c)) {
          seen.add(c);
          canonicalList.push({ canonical: c, stack });
        }
      }
    }
    if (hasNullTile || canonicalList.length === 0) {
      const c = canonicalStackKey(defaultSpaceStack);
      if (!seen.has(c)) {
        seen.add(c);
        canonicalList.push({ canonical: c, stack: defaultSpaceStack });
      }
    }

    let keyLen = 1;
    let capacity = base;
    while (capacity < Math.max(1, canonicalList.length)) {
      keyLen++;
      capacity *= base;
    }

    const encodeKey = (idx: number): string => {
      let n = idx;
      let out = "";
      for (let i = 0; i < keyLen; i++) {
        out = alphabet[n % base] + out;
        n = Math.floor(n / base);
      }
      return out;
    };

    canonicalList.forEach(({ canonical, stack }, idx) => {
      const key = encodeKey(idx);
      keyByCanonical.set(canonical, key);
      defs.push({ key, stack });
    });

    const lines: string[] = ["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];
    for (const def of defs) {
      lines.push(`"${def.key}" = (`);
      def.stack.forEach((p, idx) => {
        const comma = idx < def.stack.length - 1 ? "," : ")";
        lines.push(`${formatPrefab(p)}${comma}`);
      });
    }
    lines.push("");

    const spaceKey =
      keyByCanonical.get(canonicalStackKey(defaultSpaceStack)) ??
      defs[0]?.key ??
      encodeKey(0);
    const totalCells = this.width * this.height * sortedZ.length;
    const useTgmColumns = totalCells <= 2_000_000;

    for (const zl of sortedZ) {
      const layer = this.layers.get(zl);
      if (!layer) continue;
      if (useTgmColumns) {
        for (let x = 1; x <= this.width; x++) {
          lines.push(`(${x},1,${zl}) = {"`);
          for (let y = this.height; y >= 1; y--) {
            const stack = layer[this.tileIndex(x, y)];
            const key = stack ? (keyByCanonical.get(canonicalStackKey(stack)) ?? spaceKey) : spaceKey;
            lines.push(key);
          }
          lines.push('"}');
        }
      } else {
        lines.push(`(1,1,${zl}) = {"`);
        for (let y = this.height; y >= 1; y--) {
          let row = "";
          for (let x = 1; x <= this.width; x++) {
            const stack = layer[this.tileIndex(x, y)];
            row += stack ? (keyByCanonical.get(canonicalStackKey(stack)) ?? spaceKey) : spaceKey;
          }
          lines.push(row);
        }
        lines.push('"}');
      }
    }
    return lines.join("\n") + "\n";
  }

  /** The tiles as they are now, for a save that takes a while */
  tilesNow(): ReadonlyMap<number, (PrefabDto[] | null)[]> {
    return new Map([...this.layers].map(([z, layer]) => [z, layer === this.originals.get(z) ? layer : layer.slice()]));
  }

  *changedTiles(): Generator<{ x: number; y: number; z: number }> {
    for (const [z, tiles] of this.diffByZ) for (const index of tiles) yield { ...this.tileCoords(index), z };
  }

  markSaved(newSha256?: string, saved?: ReadonlyMap<number, (PrefabDto[] | null)[]>): void {
    if (newSha256) this.sha256 = newSha256;
    for (const [zl, diffSet] of this.diffByZ.entries()) {
      const layer = this.layers.get(zl);
      if (!layer) continue;
      if (saved && !saved.has(zl)) continue;
      const base = saved?.get(zl) ?? layer;
      this.originals.set(zl, base);
      diffSet.clear();
      if (base === layer) continue;
      for (let i = 0; i < layer.length; i++) if (layer[i] !== base[i] && !stacksEqual(layer[i], base[i])) diffSet.add(i);
      // Equal levels share one array again, the next edit copies it
      if (!diffSet.size) this.layers.set(zl, base);
    }
    this.savedRevision = this.revision;
    this.dirtyAll = true;
  }

  collectAllPaths(): Set<string> {
    const seenStacks = new Set<readonly PrefabDto[]>();
    const paths = new Set<string>();
    for (const layer of this.layers.values()) {
      for (let i = 0; i < layer.length; i++) {
        const stack = layer[i];
        if (!stack || seenStacks.has(stack)) continue;
        seenStacks.add(stack);
        for (let j = 0; j < stack.length; j++) {
          paths.add(stack[j].path);
        }
      }
    }
    return paths;
  }

  /**
   * Collect all loaded Z-levels for global search / replace.
   */
  getLoadedZLevels(): number[] {
    return Array.from(this.layers.keys()).sort((a, b) => a - b);
  }

  toDraftSnapshot(): MapDraftSnapshot {
    return {
      format: "dmrun-world-doc-v2",
      path: this.path,
      sha256: this.sha256,
      width: this.width,
      height: this.height,
      z: this.z,
      z_levels: [...this.zLevels],
      edits: this.path && this.sha256 && !this.zSources ? this.buildDiffEdits(true) : this.buildAllEdits(),
      updated_at: Date.now(),
      ...(this.displayTitle && { title: this.displayTitle }),
      ...(this.suggestedSavePath && { suggested_path: this.suggestedSavePath }),
      ...(this.zNames && { z_names: [...this.zNames] }),
      ...(this.zSources?.size && { z_sources: [...this.zSources] }),
      ...(this.isLiveSnapshot && { live: { z: this.liveZ, x: this.liveOriginX, y: this.liveOriginY } }),
    };
  }

  /** A map that has no file of its own, its draft holds every tile of the levels that were loaded */
  static fromDraft(snap: MapDraftSnapshot): MapDocument {
    const doc = MapDocument.createBlank(snap.width, snap.height, snap.z_levels?.length || 1);
    doc.displayTitle = snap.title;
    doc.suggestedSavePath = snap.suggested_path;
    if (snap.z_names) doc.zNames = new Map(snap.z_names);
    if (snap.z_sources) {
      doc.zSources = new Map(snap.z_sources);
      const drawn = draftLevels(snap);
      for (const z of doc.zLevels) {
        if (drawn.has(z)) continue;
        doc.layers.delete(z);
        doc.originals.delete(z);
      }
    }
    if (snap.live) {
      doc.isLiveSnapshot = true;
      doc.liveZ = snap.live.z;
      doc.liveOriginX = snap.live.x;
      doc.liveOriginY = snap.live.y;
    }
    doc.applyDraftSnapshot(snap);
    doc.switchZ(snap.z);
    return doc;
  }

  applyDraftSnapshot(snap: MapDraftSnapshot): number {
    if (snap.format !== "dmrun-world-doc-v2") {
      throw new Error("Unsupported draft format");
    }
    let applied = 0;
    this.beginBatch("restore_draft");
    for (const edit of snap.edits) {
      if (this.hasZLoaded(edit.z) && this.setTileStack(edit.x, edit.y, edit.stack, edit.z)) {
        applied++;
      }
      if (edit.repeat) {
        for (const [rx, ry, rz] of edit.repeat) {
          if (this.hasZLoaded(rz) && this.setTileStack(rx, ry, edit.stack, rz)) {
            applied++;
          }
        }
      }
    }
    this.commitBatch();
    return applied;
  }
}

export function draftLevels(snap: MapDraftSnapshot): Set<number> {
  return new Set(snap.edits.flatMap((edit) => [edit.z, ...(edit.repeat ?? []).map(([, , z]) => z)]));
}
