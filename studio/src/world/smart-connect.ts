import { extractPipingLayer } from "./layers";
import {
  clonePrefab,
  getPrefabVar,
  inferAtomKind,
  makePrefab,
  type MapDocument,
  parseNumericVar,
  setPrefabVar,
} from "./map-doc";
import type { PrefabDto, ProjectIndexV2, VarEntry } from "./project-types";

export type SmartNetworkKind = "cable" | "pipe" | "disposal";
export type PipingLayer = 1 | 2 | 3 | 4 | 5;

export interface SmartConnectConfig {
  kind: SmartNetworkKind;
  basePath: string;
  pipingLayer: PipingLayer;
  color?: string;
  label?: string;
}

export interface TilePoint {
  x: number;
  y: number;
}

// BYOND cardinal direction bitflags (Y-up: North = y+1, South = y-1, East = x+1, West = x-1)
export const DIR_NORTH = 1;
export const DIR_SOUTH = 2;
export const DIR_EAST = 4;
export const DIR_WEST = 8;

const CARDINAL_DIRS: readonly { dir: number; opp: number; dx: number; dy: number }[] = [
  { dir: DIR_NORTH, opp: DIR_SOUTH, dx: 0, dy: 1 },
  { dir: DIR_SOUTH, opp: DIR_NORTH, dx: 0, dy: -1 },
  { dir: DIR_EAST, opp: DIR_WEST, dx: 1, dy: 0 },
  { dir: DIR_WEST, opp: DIR_EAST, dx: -1, dy: 0 },
];

const RE_CABLE_PATH = /^\/obj\/structure\/cable(?:\/|$)/;
const RE_PIPE_PATH = /^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/;
const RE_REPLACEABLE_PIPE = /^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/;
const RE_SMART_PIPE = /^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/;
const RE_DISPOSAL_PATH = /^\/obj\/structure\/disposalpipe(?:\/|$)/;
const RE_REPLACEABLE_DISPOSAL = /^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/;
const RE_LAYER_SUFFIX = /\/layer_?([1-5])$/i;

function tileKey(x: number, y: number): string {
  return `${x},${y}`;
}

function unquoteDmString(raw: string | undefined): string {
  if (!raw) return "";
  const s = raw.trim();
  if (s.length >= 2 && ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'")))) {
    return s.slice(1, -1).replace(/\\(["'\\])/g, "$1");
  }
  return s;
}

function quoteDmString(raw: string): string {
  const s = raw.trim();
  if (s === "null") return "null";
  if (s.length >= 2 && s.startsWith('"') && s.endsWith('"')) return s;
  return `"${s.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
}

function oppositeDir(dir: number): number {
  switch (dir) {
    case DIR_NORTH: return DIR_SOUTH;
    case DIR_SOUTH: return DIR_NORTH;
    case DIR_EAST: return DIR_WEST;
    case DIR_WEST: return DIR_EAST;
    default: return 0;
  }
}

function maskToBits(mask: number): number[] {
  const bits: number[] = [];
  if (mask & DIR_NORTH) bits.push(DIR_NORTH);
  if (mask & DIR_SOUTH) bits.push(DIR_SOUTH);
  if (mask & DIR_EAST) bits.push(DIR_EAST);
  if (mask & DIR_WEST) bits.push(DIR_WEST);
  return bits;
}

function canonicalCableState(a: number, b: number): string {
  return a <= b ? `${a}-${b}` : `${b}-${a}`;
}

/**
 * Orthogonal Manhattan path between (x0, y0) and (x1, y1), inclusive.
 * Moves along the longer axis first by default unless `horizontalFirst` is specified.
 */
export function manhattanPoints(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  horizontalFirst?: boolean,
): TilePoint[] {
  const pts: TilePoint[] = [{ x: x0, y: y0 }];
  const dx = x1 - x0;
  const dy = y1 - y0;
  const horiz = horizontalFirst ?? Math.abs(dx) >= Math.abs(dy);
  let cx = x0;
  let cy = y0;

  const stepX = () => {
    const sx = dx > 0 ? 1 : -1;
    while (cx !== x1) {
      cx += sx;
      pts.push({ x: cx, y: cy });
    }
  };
  const stepY = () => {
    const sy = dy > 0 ? 1 : -1;
    while (cy !== y1) {
      cy += sy;
      pts.push({ x: cx, y: cy });
    }
  };

  if (horiz) {
    stepX();
    stepY();
  } else {
    stepY();
    stepX();
  }
  return pts;
}

/**
 * Append a pointer drag position onto a freehand orthogonal stroke path.
 * Bridges skipped tiles with cardinal Manhattan steps and supports smooth backtracking
 * when the pointer returns to the penultimate tile.
 */
export function appendOrthogonalStep(
  path: readonly TilePoint[],
  targetX: number,
  targetY: number,
): TilePoint[] {
  if (path.length === 0) return [{ x: targetX, y: targetY }];
  const next = path.slice();
  const last = next[next.length - 1];
  if (last.x === targetX && last.y === targetY) return next;

  // Smooth backtrack when stepping directly onto the penultimate tile
  if (next.length >= 2) {
    const prev = next[next.length - 2];
    if (prev.x === targetX && prev.y === targetY) {
      next.pop();
      return next;
    }
  }

  const bridge = manhattanPoints(last.x, last.y, targetX, targetY);
  for (let i = 1; i < bridge.length; i++) {
    const pt = bridge[i];
    if (next.length >= 2) {
      const prev = next[next.length - 2];
      if (prev.x === pt.x && prev.y === pt.y) {
        next.pop();
        continue;
      }
    }
    next.push(pt);
  }
  return next;
}

/**
 * Decompose a 4-bit cardinal connection mask (`N=1, S=2, E=4, W=8`) into valid SS13
 * `/obj/structure/cable` `icon_state` segments.
 */
export function decomposeCableMask(mask: number): string[] {
  const m = mask & 15;
  switch (m) {
    case 0: return ["0-2"];
    case DIR_NORTH: return ["0-1"];
    case DIR_SOUTH: return ["0-2"];
    case DIR_EAST: return ["0-4"];
    case DIR_WEST: return ["0-8"];
    case DIR_NORTH | DIR_SOUTH: return ["1-2"];
    case DIR_EAST | DIR_WEST: return ["4-8"];
    case DIR_NORTH | DIR_EAST: return ["1-4"];
    case DIR_NORTH | DIR_WEST: return ["1-8"];
    case DIR_SOUTH | DIR_EAST: return ["2-4"];
    case DIR_SOUTH | DIR_WEST: return ["2-8"];
    // 3-way T-junctions: straight trunk + connected perpendicular branch
    case DIR_NORTH | DIR_SOUTH | DIR_EAST: return ["1-2", "2-4"];
    case DIR_NORTH | DIR_SOUTH | DIR_WEST: return ["1-2", "2-8"];
    case DIR_NORTH | DIR_EAST | DIR_WEST: return ["4-8", "1-4"];
    case DIR_SOUTH | DIR_EAST | DIR_WEST: return ["4-8", "2-4"];
    // 4-way cross
    case 15: return ["1-2", "4-8"];
    default: return ["0-2"];
  }
}

interface ParsedCableSeg {
  d1: number;
  d2: number;
  state: string;
  prefab: PrefabDto;
}

function parseCableSegment(prefab: PrefabDto, index?: ProjectIndexV2): ParsedCableSeg | null {
  const rawState = unquoteDmString(getPrefabVar(prefab, "icon_state"))
    || (index?.types[prefab.path]?.icon_state ?? "");
  const m = /^([01248])-([01248])$/.exec(rawState.trim());
  if (m) {
    const a = Number(m[1]);
    const b = Number(m[2]);
    const d1 = Math.min(a, b);
    const d2 = Math.max(a, b);
    if (d2 > 0) {
      return { d1, d2, state: `${d1}-${d2}`, prefab };
    }
  }
  const v1 = parseNumericVar(prefab, "d1");
  const v2 = parseNumericVar(prefab, "d2");
  if (v1 !== undefined && v2 !== undefined) {
    const d1 = Math.min(v1, v2);
    const d2 = Math.max(v1, v2);
    if (d2 > 0) {
      return { d1, d2, state: `${d1}-${d2}`, prefab };
    }
  }
  return null;
}

function normalizeColor(raw: string | undefined): string {
  return unquoteDmString(raw).trim().toLowerCase();
}

function isCablePath(path: string): boolean {
  return RE_CABLE_PATH.test(path);
}

function isMatchingCable(prefab: PrefabDto, cfg: SmartConnectConfig): boolean {
  if (!isCablePath(prefab.path)) return false;
  const pColor = normalizeColor(getPrefabVar(prefab, "color"));
  const cfgColor = normalizeColor(cfg.color);

  if (prefab.path === cfg.basePath) {
    if (pColor && cfgColor && pColor !== cfgColor) return false;
    return true;
  }

  // Generic /obj/structure/cable connects cleanly with same-color or untinted cables
  const pGeneric = prefab.path === "/obj/structure/cable";
  const cGeneric = cfg.basePath === "/obj/structure/cable";
  if (pGeneric || cGeneric) {
    if (pColor && cfgColor && pColor !== cfgColor) return false;
    return true;
  }

  return false;
}

function makeCablePrefab(cfg: SmartConnectConfig, state: string): PrefabDto {
  const vars: VarEntry[] = [{ key: "icon_state", value: quoteDmString(state) }];
  if (cfg.color && cfg.color.trim()) {
    vars.push({ key: "color", value: quoteDmString(cfg.color.trim()) });
  }
  return makePrefab(cfg.basePath, vars);
}

/**
 * Merge required cable directions into any existing matching cable segments on a tile,
 * preserving existing non-overlapping 2-direction segments while upgrading knots cleanly.
 */
function mergeCableTile(
  existingStack: readonly PrefabDto[],
  requiredMask: number,
  cfg: SmartConnectConfig,
  index?: ProjectIndexV2,
): PrefabDto[] {
  const nonMatching: PrefabDto[] = [];
  const fullSegs: ParsedCableSeg[] = [];
  const knots: ParsedCableSeg[] = [];
  const seenFull = new Set<string>();

  for (const p of existingStack) {
    if (!isMatchingCable(p, cfg)) {
      nonMatching.push(clonePrefab(p));
      continue;
    }
    const seg = parseCableSegment(p, index);
    if (!seg) {
      // Preserve unrecognizable cable variant rather than dropping it silently
      nonMatching.push(clonePrefab(p));
      continue;
    }
    if (seg.d1 > 0 && seg.d2 > 0) {
      if (!seenFull.has(seg.state)) {
        seenFull.add(seg.state);
        fullSegs.push(seg);
      }
    } else if (seg.d1 === 0 && seg.d2 > 0) {
      knots.push(seg);
    }
  }

  let knotMask = 0;
  for (const k of knots) knotMask |= k.d2;

  const resultingCables: PrefabDto[] = [];

  if (fullSegs.length === 0) {
    const totalMask = (requiredMask | knotMask) & 15;
    const states = decomposeCableMask(totalMask);
    for (const st of states) {
      resultingCables.push(makeCablePrefab(cfg, st));
    }
  } else {
    // Always preserve existing full 2-direction segments!
    let fullMask = 0;
    const adj = new Map<number, Set<number>>();
    const addEdge = (a: number, b: number) => {
      if (!adj.has(a)) adj.set(a, new Set());
      if (!adj.has(b)) adj.set(b, new Set());
      adj.get(a)!.add(b);
      adj.get(b)!.add(a);
    };

    for (const seg of fullSegs) {
      resultingCables.push(clonePrefab(seg.prefab));
      fullMask |= seg.d1 | seg.d2;
      addEdge(seg.d1, seg.d2);
    }

    const addSegIfNew = (a: number, b: number) => {
      const st = canonicalCableState(a, b);
      if (seenFull.has(st)) return;
      seenFull.add(st);
      resultingCables.push(makeCablePrefab(cfg, st));
      fullMask |= a | b;
      addEdge(a, b);
    };

    const neededMask = (requiredMask | knotMask) & ~fullMask & 15;
    const neededBits = maskToBits(neededMask);

    if (neededBits.length === 1) {
      const d = neededBits[0];
      const opp = oppositeDir(d);
      let anchor = 0;
      if (fullMask & opp) {
        anchor = opp;
      } else if ((d === DIR_EAST || d === DIR_WEST) && (fullMask & DIR_SOUTH)) {
        anchor = DIR_SOUTH;
      } else if ((d === DIR_NORTH || d === DIR_SOUTH) && (fullMask & DIR_EAST)) {
        anchor = DIR_EAST;
      } else {
        anchor = maskToBits(fullMask)[0] ?? 0;
      }
      if (anchor > 0) {
        addSegIfNew(d, anchor);
      } else {
        addSegIfNew(0, d);
      }
    } else if (neededBits.length === 2) {
      // Connects the two newly required directions cleanly without touching existing non-overlapping segments
      addSegIfNew(neededBits[0], neededBits[1]);
    } else if (neededBits.length >= 3) {
      for (const st of decomposeCableMask(neededMask)) {
        const [a, b] = st.split("-").map(Number);
        addSegIfNew(a, b);
      }
    }

    // If requiredMask spans multiple disconnected existing segments (e.g. "1-8" and "2-4"
    // already on the tile and stroke bridges N+S), link components without removing either.
    const reqBits = maskToBits(requiredMask & fullMask);
    if (reqBits.length >= 2) {
      const reachable = (start: number): Set<number> => {
        const vis = new Set<number>([start]);
        const q = [start];
        while (q.length) {
          const cur = q.shift()!;
          for (const nb of adj.get(cur) ?? []) {
            if (!vis.has(nb)) {
              vis.add(nb);
              q.push(nb);
            }
          }
        }
        return vis;
      };
      let comp = reachable(reqBits[0]);
      for (let i = 1; i < reqBits.length; i++) {
        if (!comp.has(reqBits[i])) {
          addSegIfNew(reqBits[0], reqBits[i]);
          comp = reachable(reqBits[0]);
        }
      }
    }
  }

  return insertBeforeTurfOrArea(nonMatching, resultingCables);
}

// --- Atmos Pipes ---

function resolvePipeLayer(prefab: PrefabDto, index?: ProjectIndexV2): PipingLayer {
  const meta = index?.types[prefab.path];
  const layer = extractPipingLayer(prefab, meta);
  if (layer !== undefined && layer >= 1 && layer <= 5) {
    return layer as PipingLayer;
  }
  return 2;
}

function isSmartPipePath(path: string): boolean {
  return RE_SMART_PIPE.test(path);
}

function isAtmosPipeOrComponent(path: string): boolean {
  return RE_PIPE_PATH.test(path);
}

function isReplaceablePipe(path: string): boolean {
  return RE_REPLACEABLE_PIPE.test(path);
}

function pipeMaskToClassicShapeAndDir(mask: number): { shape: "simple" | "manifold" | "manifold4w"; dir: number } {
  const m = mask & 15;
  switch (m) {
    case 0:
    case DIR_NORTH:
    case DIR_SOUTH:
    case DIR_NORTH | DIR_SOUTH:
      return { shape: "simple", dir: DIR_SOUTH };
    case DIR_EAST:
    case DIR_WEST:
    case DIR_EAST | DIR_WEST:
      return { shape: "simple", dir: DIR_EAST };
    case DIR_NORTH | DIR_EAST:
      return { shape: "simple", dir: 5 };
    case DIR_SOUTH | DIR_EAST:
      return { shape: "simple", dir: 6 };
    case DIR_NORTH | DIR_WEST:
      return { shape: "simple", dir: 9 };
    case DIR_SOUTH | DIR_WEST:
      return { shape: "simple", dir: 10 };
    // 3-way T-junctions: manifold dir points toward the MISSING side (15 ^ mask)
    case DIR_SOUTH | DIR_EAST | DIR_WEST:
      return { shape: "manifold", dir: DIR_NORTH };
    case DIR_NORTH | DIR_EAST | DIR_WEST:
      return { shape: "manifold", dir: DIR_SOUTH };
    case DIR_NORTH | DIR_SOUTH | DIR_WEST:
      return { shape: "manifold", dir: DIR_EAST };
    case DIR_NORTH | DIR_SOUTH | DIR_EAST:
      return { shape: "manifold", dir: DIR_WEST };
    case 15:
      return { shape: "manifold4w", dir: DIR_SOUTH };
    default:
      return { shape: "simple", dir: DIR_SOUTH };
  }
}

function inferExistingPipeMask(
  prefab: PrefabDto,
  index?: ProjectIndexV2,
  doc?: MapDocument,
  x?: number,
  y?: number,
  cfg?: SmartConnectConfig,
  excludeKeys?: ReadonlySet<string>,
): number {
  const path = prefab.path;
  const dir = parseNumericVar(prefab, "dir") ?? index?.types[path]?.dir ?? DIR_SOUTH;

  if (!isSmartPipePath(path) && /\/manifold4w(?:\/|$)/.test(path)) {
    return 15;
  }
  if (!isSmartPipePath(path) && /\/manifold(?:\/|$)/.test(path)) {
    if (dir === DIR_NORTH || dir === DIR_SOUTH || dir === DIR_EAST || dir === DIR_WEST) {
      return 15 & ~dir;
    }
    return 15 & ~DIR_SOUTH;
  }
  if (dir === 5 || dir === 6 || dir === 9 || dir === 10) return dir;

  const isHorizontal = dir === DIR_EAST || dir === DIR_WEST;
  const sideA = isHorizontal ? DIR_EAST : DIR_NORTH;
  const sideB = isHorizontal ? DIR_WEST : DIR_SOUTH;

  // If this is an open endpoint of an existing straight pipe (exactly one side connects),
  // preserve just the connected side so turning a corner produces a clean bent pipe instead of a stub T-junction.
  if (doc && x !== undefined && y !== undefined && cfg) {
    const aPos = isHorizontal ? [x + 1, y] : [x, y + 1];
    const bPos = isHorizontal ? [x - 1, y] : [x, y - 1];
    const hasA = !excludeKeys?.has(tileKey(aPos[0], aPos[1])) &&
      doc.contains(aPos[0], aPos[1]) &&
      tileHasCompatibleNetwork(doc.getStack(aPos[0], aPos[1]), cfg, index);
    const hasB = !excludeKeys?.has(tileKey(bPos[0], bPos[1])) &&
      doc.contains(bPos[0], bPos[1]) &&
      tileHasCompatibleNetwork(doc.getStack(bPos[0], bPos[1]), cfg, index);
    if (hasA && !hasB) return sideA;
    if (hasB && !hasA) return sideB;
  }

  return sideA | sideB;
}

function rewriteClassicPipePath(
  basePath: string,
  shape: "simple" | "manifold" | "manifold4w",
  index?: ProjectIndexV2,
): string {
  let candidate: string;
  if (/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(basePath)) {
    candidate = basePath.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/, `/${shape}`);
  } else {
    candidate = `${basePath.replace(/\/+$/, "")}/${shape}`;
  }
  if (!index || index.types[candidate]) return candidate;

  // Fallback: check stripped layer suffix or generic shape path if present in index
  const noLayer = candidate.replace(RE_LAYER_SUFFIX, "");
  if (index.types[noLayer]) return noLayer;
  const generic = `/obj/machinery/atmospherics/pipe/${shape}`;
  if (index.types[generic]) return generic;
  return candidate;
}

function resolveSmartPipePathForLayer(
  basePath: string,
  pipingLayer: PipingLayer,
  index?: ProjectIndexV2,
): { path: string; pathEncodesLayer: boolean } {
  const m = RE_LAYER_SUFFIX.exec(basePath);
  if (m) {
    const baseWithoutLayer = basePath.slice(0, m.index);
    const targetLayerPath = `${baseWithoutLayer}/layer${pipingLayer}`;
    if (index?.types[targetLayerPath]) {
      return { path: targetLayerPath, pathEncodesLayer: true };
    }
    if (Number(m[1]) === pipingLayer) {
      return { path: basePath, pathEncodesLayer: true };
    }
    // Strip mismatched /layerN suffix so piping_layer var controls the layer cleanly
    if (!index || index.types[baseWithoutLayer]) {
      return { path: baseWithoutLayer, pathEncodesLayer: false };
    }
  } else if (index && pipingLayer !== 2) {
    const layerSub = `${basePath}/layer${pipingLayer}`;
    if (index.types[layerSub]) {
      return { path: layerSub, pathEncodesLayer: true };
    }
  }
  return { path: basePath, pathEncodesLayer: false };
}

function buildPipePrefab(
  mask: number,
  cfg: SmartConnectConfig,
  index?: ProjectIndexV2,
  baseOverride?: PrefabDto,
): PrefabDto {
  const sourcePath = baseOverride?.path ?? cfg.basePath;
  const { shape, dir } = pipeMaskToClassicShapeAndDir(mask);
  const smart = isSmartPipePath(sourcePath);

  let targetPath: string;
  let pathEncodesLayer = false;
  if (smart) {
    const resolved = resolveSmartPipePathForLayer(sourcePath, cfg.pipingLayer, index);
    targetPath = resolved.path;
    pathEncodesLayer = resolved.pathEncodesLayer;
  } else {
    let classicBase = sourcePath;
    const lm = RE_LAYER_SUFFIX.exec(classicBase);
    if (lm && Number(lm[1]) !== cfg.pipingLayer) {
      classicBase = classicBase.slice(0, lm.index);
    }
    targetPath = rewriteClassicPipePath(classicBase, shape, index);
  }

  let prefab: PrefabDto = baseOverride
    ? {
        kind: inferAtomKind(targetPath),
        path: targetPath,
        vars: baseOverride.vars.map((v) => ({ key: v.key, value: v.value })),
      }
    : makePrefab(targetPath);

  prefab = setPrefabVar(prefab, "dir", String(dir));

  // Automatically set piping_layer var (1..5): omit when standard default 2 (unless meta/path overrides it),
  // set explicitly whenever != 2.
  const metaLayer = index?.types[targetPath]?.piping_layer;
  if (cfg.pipingLayer !== 2) {
    prefab = setPrefabVar(prefab, "piping_layer", String(cfg.pipingLayer));
  } else if (pathEncodesLayer || (typeof metaLayer === "number" && metaLayer !== 2)) {
    prefab = setPrefabVar(prefab, "piping_layer", "2");
  } else {
    prefab = setPrefabVar(prefab, "piping_layer", null);
  }

  if (cfg.color && cfg.color.trim() && !baseOverride) {
    prefab = setPrefabVar(prefab, "pipe_color", quoteDmString(cfg.color.trim()));
  }

  return prefab;
}

function mergePipeTile(
  existingStack: readonly PrefabDto[],
  addedMask: number,
  cfg: SmartConnectConfig,
  isNeighborUpgrade: boolean,
  index?: ProjectIndexV2,
  doc?: MapDocument,
  x?: number,
  y?: number,
  excludeKeys?: ReadonlySet<string>,
): PrefabDto[] {
  const kept: PrefabDto[] = [];
  let existingSameLayer: PrefabDto | undefined;
  let existingMask = 0;

  for (const p of existingStack) {
    if (isReplaceablePipe(p.path) && resolvePipeLayer(p, index) === cfg.pipingLayer) {
      existingMask |= inferExistingPipeMask(p, index, doc, x, y, cfg, excludeKeys);
      if (!existingSameLayer) existingSameLayer = p;
    } else {
      kept.push(clonePrefab(p));
    }
  }

  // If upgrading a neighbor tile that has no replaceable pipe (e.g. a vent_pump or mixer), leave untouched!
  if (isNeighborUpgrade && !existingSameLayer) {
    return existingStack.map(clonePrefab);
  }

  const finalMask = (addedMask | existingMask) & 15;
  const nextPipe = buildPipePrefab(
    finalMask,
    cfg,
    index,
    isNeighborUpgrade ? existingSameLayer : undefined,
  );
  return insertBeforeTurfOrArea(kept, [nextPipe]);
}

// --- Disposal Pipes ---

function isDisposalPath(path: string): boolean {
  return RE_DISPOSAL_PATH.test(path);
}

function isReplaceableDisposal(path: string): boolean {
  return RE_REPLACEABLE_DISPOSAL.test(path);
}

function resolveDisposalPaths(basePath: string, index?: ProjectIndexV2): { segment: string; junction: string } {
  const root = basePath.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/, "") || "/obj/structure/disposalpipe";
  const segment = basePath.includes("/segment")
    ? basePath
    : index?.types[`${root}/segment`]
    ? `${root}/segment`
    : "/obj/structure/disposalpipe/segment";
  const junction = index?.types[`${root}/junction`]
    ? `${root}/junction`
    : "/obj/structure/disposalpipe/junction";
  return { segment, junction };
}

function inferExistingDisposalMask(prefab: PrefabDto, index?: ProjectIndexV2): number {
  const path = prefab.path;
  const dir = parseNumericVar(prefab, "dir") ?? index?.types[path]?.dir ?? DIR_SOUTH;
  if (/\/junction(?:\/|$)/.test(path)) {
    switch (dir) {
      case DIR_NORTH: return DIR_NORTH | DIR_SOUTH | DIR_EAST;
      case DIR_SOUTH: return DIR_NORTH | DIR_SOUTH | DIR_WEST;
      case DIR_EAST: return DIR_EAST | DIR_WEST | DIR_SOUTH;
      case DIR_WEST: return DIR_EAST | DIR_WEST | DIR_NORTH;
      default: return DIR_NORTH | DIR_SOUTH | DIR_EAST;
    }
  }
  if (dir === 5 || dir === 6 || dir === 9 || dir === 10) return dir;
  if (dir === DIR_EAST || dir === DIR_WEST) return DIR_EAST | DIR_WEST;
  return DIR_NORTH | DIR_SOUTH;
}

function buildDisposalPrefabs(mask: number, cfg: SmartConnectConfig, index?: ProjectIndexV2): PrefabDto[] {
  const { segment, junction } = resolveDisposalPaths(cfg.basePath, index);
  const m = mask & 15;
  switch (m) {
    case 0:
    case DIR_NORTH:
    case DIR_SOUTH:
    case DIR_NORTH | DIR_SOUTH:
      return [makePrefab(segment, [{ key: "dir", value: String(DIR_SOUTH) }])];
    case DIR_EAST:
    case DIR_WEST:
    case DIR_EAST | DIR_WEST:
      return [makePrefab(segment, [{ key: "dir", value: String(DIR_EAST) }])];
    case DIR_NORTH | DIR_EAST:
      return [makePrefab(segment, [{ key: "dir", value: "5" }])];
    case DIR_SOUTH | DIR_EAST:
      return [makePrefab(segment, [{ key: "dir", value: "6" }])];
    case DIR_NORTH | DIR_WEST:
      return [makePrefab(segment, [{ key: "dir", value: "9" }])];
    case DIR_SOUTH | DIR_WEST:
      return [makePrefab(segment, [{ key: "dir", value: "10" }])];
    case DIR_NORTH | DIR_SOUTH | DIR_EAST:
      return [makePrefab(junction, [{ key: "dir", value: String(DIR_NORTH) }])];
    case DIR_NORTH | DIR_SOUTH | DIR_WEST:
      return [makePrefab(junction, [{ key: "dir", value: String(DIR_SOUTH) }])];
    case DIR_EAST | DIR_WEST | DIR_SOUTH:
      return [makePrefab(junction, [{ key: "dir", value: String(DIR_EAST) }])];
    case DIR_EAST | DIR_WEST | DIR_NORTH:
      return [makePrefab(junction, [{ key: "dir", value: String(DIR_WEST) }])];
    case 15:
      return [
        makePrefab(segment, [{ key: "dir", value: String(DIR_SOUTH) }]),
        makePrefab(segment, [{ key: "dir", value: String(DIR_EAST) }]),
      ];
    default:
      return [makePrefab(segment, [{ key: "dir", value: String(DIR_SOUTH) }])];
  }
}

function mergeDisposalTile(
  existingStack: readonly PrefabDto[],
  addedMask: number,
  cfg: SmartConnectConfig,
  isNeighborUpgrade: boolean,
  index?: ProjectIndexV2,
): PrefabDto[] {
  const kept: PrefabDto[] = [];
  let hasReplaceable = false;
  let existingMask = 0;

  for (const p of existingStack) {
    if (isReplaceableDisposal(p.path)) {
      hasReplaceable = true;
      existingMask |= inferExistingDisposalMask(p, index);
    } else {
      kept.push(clonePrefab(p));
    }
  }

  if (isNeighborUpgrade && !hasReplaceable) {
    return existingStack.map(clonePrefab);
  }

  const finalMask = (addedMask | existingMask) & 15;
  const nextDisp = buildDisposalPrefabs(finalMask, cfg, index);
  return insertBeforeTurfOrArea(kept, nextDisp);
}

// --- Shared Stack & Adjacency Helpers ---

function insertBeforeTurfOrArea(stack: PrefabDto[], additions: PrefabDto[]): PrefabDto[] {
  const out = stack.slice();
  const insertAt = out.findIndex((p) => p.kind === "turf" || p.kind === "area");
  if (insertAt >= 0) {
    out.splice(insertAt, 0, ...additions);
  } else {
    out.push(...additions);
  }
  return out;
}

function tileHasCompatibleNetwork(
  stack: readonly PrefabDto[] | null,
  cfg: SmartConnectConfig,
  index?: ProjectIndexV2,
): boolean {
  if (!stack) return false;
  if (cfg.kind === "cable") {
    return stack.some((p) => isMatchingCable(p, cfg));
  }
  if (cfg.kind === "pipe") {
    return stack.some((p) => isAtmosPipeOrComponent(p.path) && resolvePipeLayer(p, index) === cfg.pipingLayer);
  }
  return stack.some((p) => isDisposalPath(p.path));
}

function computeStrokeMasks(points: readonly TilePoint[]): {
  ordered: TilePoint[];
  byKey: Map<string, TilePoint>;
  masks: Map<string, number>;
} {
  const ordered: TilePoint[] = [];
  const byKey = new Map<string, TilePoint>();
  const masks = new Map<string, number>();

  for (const pt of points) {
    const x = Math.round(pt.x);
    const y = Math.round(pt.y);
    const k = tileKey(x, y);
    if (!byKey.has(k)) {
      const clean = { x, y };
      byKey.set(k, clean);
      ordered.push(clean);
      masks.set(k, 0);
    }
  }

  for (const pt of ordered) {
    const k = tileKey(pt.x, pt.y);
    let mask = masks.get(k) ?? 0;
    for (const c of CARDINAL_DIRS) {
      if (byKey.has(tileKey(pt.x + c.dx, pt.y + c.dy))) {
        mask |= c.dir;
      }
    }
    masks.set(k, mask);
  }

  return { ordered, byKey, masks };
}

// --- Public API ---

function prettyPresetLabel(path: string, prefix: string): string {
  const tail = path.startsWith(prefix) ? path.slice(prefix.length).replace(/^\/+/, "") : path;
  if (!tail) return path.split("/").at(-1) || path;
  return tail.replace(/\//g, " · ");
}

/**
 * Auto-detect available SS13 cable, atmos pipe (TG/Nova Smart Pipes & Classic),
 * and disposal pipe presets from `ProjectIndexV2`, with sensible built-in defaults.
 */
export function detectSmartPresets(index?: ProjectIndexV2): Record<SmartNetworkKind, SmartConnectConfig[]> {
  const defaultCables: SmartConnectConfig[] = [
    { kind: "cable", basePath: "/obj/structure/cable", pipingLayer: 2, label: "Default Cable" },
    { kind: "cable", basePath: "/obj/structure/cable/yellow", pipingLayer: 2, color: "#ffd447", label: "Yellow" },
    { kind: "cable", basePath: "/obj/structure/cable/red", pipingLayer: 2, color: "#ff4d4d", label: "Red (HV)" },
    { kind: "cable", basePath: "/obj/structure/cable/blue", pipingLayer: 2, color: "#4da6ff", label: "Blue" },
    { kind: "cable", basePath: "/obj/structure/cable/green", pipingLayer: 2, color: "#4dff88", label: "Green" },
  ];

  const defaultPipes: SmartConnectConfig[] = [
    {
      kind: "pipe",
      basePath: "/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",
      pipingLayer: 4,
      color: "#0099ff",
      label: "Smart Supply (hidden)",
    },
    {
      kind: "pipe",
      basePath: "/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",
      pipingLayer: 2,
      color: "#ff3333",
      label: "Smart Scrubbers (hidden)",
    },
    {
      kind: "pipe",
      basePath: "/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",
      pipingLayer: 3,
      label: "Smart General (visible)",
    },
    {
      kind: "pipe",
      basePath: "/obj/machinery/atmospherics/pipe/simple/supply/hidden",
      pipingLayer: 2,
      label: "Classic Supply (hidden)",
    },
    {
      kind: "pipe",
      basePath: "/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",
      pipingLayer: 2,
      label: "Classic Scrubbers (hidden)",
    },
    {
      kind: "pipe",
      basePath: "/obj/machinery/atmospherics/pipe/simple/general/visible",
      pipingLayer: 2,
      label: "Classic General (visible)",
    },
  ];

  const defaultDisposals: SmartConnectConfig[] = [
    { kind: "disposal", basePath: "/obj/structure/disposalpipe/segment", pipingLayer: 2, label: "Disposal Segment" },
  ];

  if (!index?.types) {
    return { cable: defaultCables, pipe: defaultPipes, disposal: defaultDisposals };
  }

  const allPaths = Object.keys(index.types);

  // 1. Detect cables
  const cables: SmartConnectConfig[] = [];
  const seenCable = new Set<string>();
  const cablePriority = [
    "/obj/structure/cable",
    "/obj/structure/cable/yellow",
    "/obj/structure/cable/red",
    "/obj/structure/cable/blue",
    "/obj/structure/cable/green",
    "/obj/structure/cable/orange",
    "/obj/structure/cable/cyan",
    "/obj/structure/cable/white",
  ];
  const pushCable = (p: string) => {
    if (seenCable.has(p) || !index.types[p]) return;
    seenCable.add(p);
    const meta = index.types[p];
    cables.push({
      kind: "cable",
      basePath: p,
      pipingLayer: 2,
      color: meta?.color ?? undefined,
      label: p === "/obj/structure/cable" ? "cable (default)" : prettyPresetLabel(p, "/obj/structure/cable"),
    });
  };
  for (const p of cablePriority) pushCable(p);
  for (const p of allPaths) {
    if (cables.length >= 12) break;
    if (!RE_CABLE_PATH.test(p)) continue;
    // Skip deeply nested helper/abstract subtypes
    const rest = p.slice("/obj/structure/cable".length);
    if (!rest || rest.split("/").length > 3) continue;
    if (/\/(?:debug|abstract|broken|multiz|coil)/i.test(rest)) continue;
    pushCable(p);
  }

  // 2. Detect atmos pipes (TG/Nova Smart Pipes first, then Classic SS13 simple/manifold pipes)
  const smartPipes: SmartConnectConfig[] = [];
  const seenSmart = new Set<string>();
  const smartPrefix = "/obj/machinery/atmospherics/pipe/smart/manifold4w";
  const smartPreferred = [
    `${smartPrefix}/supply/hidden`,
    `${smartPrefix}/scrubbers/hidden`,
    `${smartPrefix}/general/hidden`,
    `${smartPrefix}/general/visible`,
    `${smartPrefix}/supply/visible`,
    `${smartPrefix}/scrubbers/visible`,
    `${smartPrefix}/cyan/hidden`,
    `${smartPrefix}/orange/hidden`,
    `${smartPrefix}/yellow/hidden`,
    `${smartPrefix}/green/hidden`,
    `${smartPrefix}/purple/hidden`,
    `${smartPrefix}/dark/hidden`,
  ];

  const pushSmartPipe = (rawPath: string) => {
    const normalized = rawPath.replace(RE_LAYER_SUFFIX, "");
    const chosenPath = index.types[normalized] ? normalized : rawPath;
    if (seenSmart.has(chosenPath)) return;
    seenSmart.add(chosenPath);
    const meta = index.types[chosenPath];
    const layerFromMeta = meta?.piping_layer;
    const lm = RE_LAYER_SUFFIX.exec(chosenPath);
    const defaultLayer: PipingLayer =
      typeof layerFromMeta === "number" && layerFromMeta >= 1 && layerFromMeta <= 5
        ? (layerFromMeta as PipingLayer)
        : lm
        ? (Number(lm[1]) as PipingLayer)
        : chosenPath.includes("/supply")
        ? 4
        : chosenPath.includes("/scrubbers")
        ? 2
        : 3;
    smartPipes.push({
      kind: "pipe",
      basePath: chosenPath,
      pipingLayer: defaultLayer,
      color: meta?.color ?? undefined,
      label: `Smart · ${prettyPresetLabel(chosenPath, smartPrefix)}`,
    });
  };

  for (const p of smartPreferred) {
    if (index.types[p]) pushSmartPipe(p);
  }
  for (const p of allPaths) {
    if (smartPipes.length >= 14) break;
    if (p === smartPrefix || p.startsWith(`${smartPrefix}/`)) {
      pushSmartPipe(p);
    }
  }

  const classicPipes: SmartConnectConfig[] = [];
  const seenClassic = new Set<string>();
  const simplePrefix = "/obj/machinery/atmospherics/pipe/simple";
  const classicPreferred = [
    `${simplePrefix}/supply/hidden`,
    `${simplePrefix}/scrubbers/hidden`,
    `${simplePrefix}/hidden/supply`,
    `${simplePrefix}/hidden/scrubbers`,
    `${simplePrefix}/general/hidden`,
    `${simplePrefix}/general/visible`,
    `${simplePrefix}/visible`,
    `${simplePrefix}/hidden`,
    simplePrefix,
  ];
  const pushClassicPipe = (rawPath: string) => {
    const normalized = rawPath.replace(RE_LAYER_SUFFIX, "");
    const chosenPath = index.types[normalized] ? normalized : rawPath;
    if (seenClassic.has(chosenPath) || !index.types[chosenPath]) return;
    seenClassic.add(chosenPath);
    const meta = index.types[chosenPath];
    const layerFromMeta = meta?.piping_layer;
    const defaultLayer: PipingLayer =
      typeof layerFromMeta === "number" && layerFromMeta >= 1 && layerFromMeta <= 5
        ? (layerFromMeta as PipingLayer)
        : 2;
    classicPipes.push({
      kind: "pipe",
      basePath: chosenPath,
      pipingLayer: defaultLayer,
      color: meta?.color ?? undefined,
      label: `Classic · ${prettyPresetLabel(chosenPath, simplePrefix)}`,
    });
  };

  for (const p of classicPreferred) pushClassicPipe(p);
  for (const p of allPaths) {
    if (classicPipes.length >= 10) break;
    if (p === simplePrefix || p.startsWith(`${simplePrefix}/`)) {
      if (/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(p)) continue;
      pushClassicPipe(p);
    }
  }

  const pipes = [...smartPipes, ...classicPipes];

  // 3. Detect disposal pipes
  const disposals: SmartConnectConfig[] = [];
  const seenDisp = new Set<string>();
  const dispCandidates = [
    "/obj/structure/disposalpipe/segment",
    ...allPaths.filter((p) => /^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(p)),
  ];
  for (const p of dispCandidates) {
    if (seenDisp.has(p) || !index.types[p]) continue;
    seenDisp.add(p);
    disposals.push({
      kind: "disposal",
      basePath: p,
      pipingLayer: 2,
      label: prettyPresetLabel(p, "/obj/structure/disposalpipe"),
    });
    if (disposals.length >= 6) break;
  }

  return {
    cable: cables.length ? cables : defaultCables,
    pipe: pipes.length ? pipes : defaultPipes,
    disposal: disposals.length ? disposals : defaultDisposals,
  };
}

/**
 * Apply an auto-connected pipe / cable / disposal stroke to `doc` AND cleanly upgrade
 * adjacent compatible network tiles inside a single Undoable `beginBatch()`/`commitBatch()`
 * transaction. Returns the total count of modified tiles.
 */
export function applySmartStroke(
  doc: MapDocument,
  points: { x: number; y: number }[],
  cfg: SmartConnectConfig,
  index?: ProjectIndexV2,
): number {
  const validPoints = points.filter((p) => doc.contains(Math.round(p.x), Math.round(p.y)));
  if (validPoints.length === 0) return 0;

  const { ordered, byKey, masks } = computeStrokeMasks(validPoints);
  const neighborAdditions = new Map<string, { x: number; y: number; addMask: number }>();

  // Detect adjacent existing compatible network tiles outside the stroke
  for (const pt of ordered) {
    const k = tileKey(pt.x, pt.y);
    let mask = masks.get(k) ?? 0;

    for (const c of CARDINAL_DIRS) {
      const nx = pt.x + c.dx;
      const ny = pt.y + c.dy;
      if (!doc.contains(nx, ny)) continue;
      const nk = tileKey(nx, ny);
      if (byKey.has(nk)) continue;

      const nStack = doc.getStack(nx, ny);
      if (tileHasCompatibleNetwork(nStack, cfg, index)) {
        mask |= c.dir;
        const entry = neighborAdditions.get(nk);
        if (entry) {
          entry.addMask |= c.opp;
        } else {
          neighborAdditions.set(nk, { x: nx, y: ny, addMask: c.opp });
        }
      }
    }

    masks.set(k, mask);
  }

  const strokeKeys = new Set<string>(byKey.keys());
  const plannedUpdates: { x: number; y: number; nextStack: PrefabDto[] }[] = [];

  // Compute all next tile stacks against the pre-stroke document snapshot so straight-pipe
  // endpoint detection is order-independent and accurate.
  for (const pt of ordered) {
    const current = doc.getStack(pt.x, pt.y);
    if (!current) continue;
    const mask = masks.get(tileKey(pt.x, pt.y)) ?? 0;
    let nextStack: PrefabDto[];

    if (cfg.kind === "cable") {
      nextStack = mergeCableTile(current, mask, cfg, index);
    } else if (cfg.kind === "pipe") {
      nextStack = mergePipeTile(current, mask, cfg, false, index, doc, pt.x, pt.y, strokeKeys);
    } else {
      nextStack = mergeDisposalTile(current, mask, cfg, false, index);
    }
    plannedUpdates.push({ x: pt.x, y: pt.y, nextStack });
  }

  for (const nb of neighborAdditions.values()) {
    const current = doc.getStack(nb.x, nb.y);
    if (!current) continue;
    let nextStack: PrefabDto[];

    if (cfg.kind === "cable") {
      nextStack = mergeCableTile(current, nb.addMask, cfg, index);
    } else if (cfg.kind === "pipe") {
      nextStack = mergePipeTile(current, nb.addMask, cfg, true, index, doc, nb.x, nb.y, strokeKeys);
    } else {
      nextStack = mergeDisposalTile(current, nb.addMask, cfg, true, index);
    }
    plannedUpdates.push({ x: nb.x, y: nb.y, nextStack });
  }

  let modified = 0;
  doc.beginBatch(`smart_${cfg.kind}`);
  try {
    for (const upd of plannedUpdates) {
      if (doc.setTileStack(upd.x, upd.y, upd.nextStack)) {
        modified++;
      }
    }
  } finally {
    doc.commitBatch();
  }

  return modified;
}

/**
 * Compute per-tile preview prefabs for a drawn stroke (for Ghost preview overlays).
 */
export function previewSmartStrokeTiles(
  points: { x: number; y: number }[],
  cfg: SmartConnectConfig,
  index?: ProjectIndexV2,
): { x: number; y: number; prefabs: PrefabDto[] }[] {
  if (!points.length) return [];
  const { ordered, masks } = computeStrokeMasks(points);
  const out: { x: number; y: number; prefabs: PrefabDto[] }[] = [];

  for (const pt of ordered) {
    const mask = masks.get(tileKey(pt.x, pt.y)) ?? 0;
    let prefabs: PrefabDto[];
    if (cfg.kind === "cable") {
      prefabs = decomposeCableMask(mask).map((st) => makeCablePrefab(cfg, st));
    } else if (cfg.kind === "pipe") {
      prefabs = [buildPipePrefab(mask, cfg, index)];
    } else {
      prefabs = buildDisposalPrefabs(mask, cfg, index);
    }
    out.push({ x: pt.x, y: pt.y, prefabs });
  }
  return out;
}

/**
 * Compute preview `PrefabDto[]` for live Ghost preview while dragging a smart stroke.
 */
export function previewSmartStroke(
  points: { x: number; y: number }[],
  cfg: SmartConnectConfig,
  index?: ProjectIndexV2,
): PrefabDto[] {
  const tiles = previewSmartStrokeTiles(points, cfg, index);
  const flat: PrefabDto[] = [];
  for (const item of tiles) {
    for (const p of item.prefabs) flat.push(p);
  }
  return flat;
}
