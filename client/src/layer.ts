import type { DrawOp } from './sprites.js';

// BACKGROUND_LAYER is a special offset, not a foreground layer. It takes
// precedence even over EFFECTS_LAYER and TOPDOWN_LAYER on the same plane.
export const BACKGROUND_LAYER = 20000;
export const EFFECTS_LAYER = 5000;
export const TOPDOWN_LAYER = 10000;
export const SIDE_MAP = 2;

// Core rows use saturating i32 arithmetic, even for off-map pixel offsets.
const clampRow = (row: number) => Math.max(-2147483648, Math.min(2147483647, row));

/** Physical tile row for a pixel-stepped atom (`step_y`) under BYOND SIDE_MAP.
 * Matches both DMRun's centered step range (`[-16, +15]` staying on tile `ty`)
 * and BYOND pixel movement (`[0, 15]` on `ty`, `[16, 31]` advancing to `ty + 1`),
 * keeping world-Y row transitions continuous across tile boundaries. */
export function sideMapStepRow(ty: number, stepY: number): number {
  return clampRow(ty + sideMapRow(stepY));
}

/** Apply BYOND SIDE_MAP's half-tile `pixel_y` rounding to a base tile row.
 * Per BYOND's SIDE_MAP rules, `pixel_y` only shifts depth row after strictly
 * crossing half a tile (`|pixel_y| > 16px`), so both table-top items (`[-16, +16]`)
 * and south-shifted / centered large sprites (`pixel_y = -16`) stay on their own row,
 * while wall mounts (`±24..32`) and status-display text (`-32`) move to adjacent rows. */
export function sideMapOffsetRow(baseRow: number, pixelY: number): number {
  const abs = Math.abs(pixelY);
  if (abs <= 16) return baseRow;
  return clampRow(baseRow + clampRow(Math.sign(pixelY) * Math.ceil((abs - 16) / 32)));
}

/** Row shift for a live vertical glide (`glideY` in pixels) under BYOND SIDE_MAP.
 * Per BYOND's SIDE_MAP rules, when gliding places an atom across multiple turfs,
 * it sorts on the nearer (southernmost) occupied turf: `glideY < 0` (gliding north
 * from `ty - 1` into `ty`) stays on row `ty - 1` until `Math.round(glideY) === 0`,
 * while `0 <= Math.round(glideY) < 32` (gliding south into `ty`) sorts on row `ty`. */
export function sideMapGlideRowDelta(glideY: number): number {
  const rgy = Math.round(glideY);
  return rgy === 0 ? 0 : clampRow(Math.floor(rgy / 32));
}

/** Fallback physical tile row from combined `sideY` when an explicit `sideRow`
 * is not provided. Rounds half-up so `-16px` stays on its tile row. */
export function sideMapRow(sideY: number): number {
  return clampRow(Math.floor((sideY + 16) / 32));
}

/** Screen objects normally draw above map objects on the same plane.
 * Background/effects/topdown offsets take precedence over that distinction. */
export function compareLayers(a: number, b: number, screenA = false, screenB = false): number {
  const backgroundA = a >= BACKGROUND_LAYER;
  const backgroundB = b >= BACKGROUND_LAYER;
  if (backgroundA !== backgroundB) return backgroundA ? -1 : 1;
  const bandA = Math.floor((a - (backgroundA ? BACKGROUND_LAYER : 0)) / EFFECTS_LAYER);
  const bandB = Math.floor((b - (backgroundB ? BACKGROUND_LAYER : 0)) / EFFECTS_LAYER);
  if (bandA !== bandB) return bandA - bandB;
  if (screenA !== screenB) return screenA ? 1 : -1;
  return a - b;
}

export interface DepthSortable {
  plane: number;
  layer: number;
  sub: number;
  screen: boolean;
  sideY?: number;
  sideRow?: number;
}

/** Compare two sprites or maptexts by BYOND plane, layer band, and SIDE_MAP depth.
 * Under SIDE_MAP (`sideY !== undefined` on non-screen, non-background, band <= 0 sprites),
 * tiles further north (larger `sideRow`) draw behind tiles further south (smaller
 * `sideRow`) regardless of layer; within the same row, `layer` is primary and
 * descending exact `sideY` breaks equal-layer ties (matching BYOND's physical Y rules). */
export function compareDepth(a: DepthSortable, b: DepthSortable, ignoreSide = false): number {
  if (a.plane !== b.plane) return a.plane - b.plane;
  const backgroundA = a.layer >= BACKGROUND_LAYER;
  const backgroundB = b.layer >= BACKGROUND_LAYER;
  if (backgroundA !== backgroundB) return backgroundA ? -1 : 1;
  const bandA = Math.floor((a.layer - (backgroundA ? BACKGROUND_LAYER : 0)) / EFFECTS_LAYER);
  const bandB = Math.floor((b.layer - (backgroundB ? BACKGROUND_LAYER : 0)) / EFFECTS_LAYER);
  if (bandA !== bandB) return bandA - bandB;
  if (a.screen !== b.screen) return a.screen ? 1 : -1;
  if (!ignoreSide && !a.screen && !backgroundA && bandA <= 0 && a.sideY !== undefined && b.sideY !== undefined) {
    const rowA = a.sideRow ?? sideMapRow(a.sideY);
    const rowB = b.sideRow ?? sideMapRow(b.sideY);
    const rowDiff = rowB - rowA;
    if (rowDiff !== 0) return rowDiff;
    if (a.layer !== b.layer) return a.layer - b.layer;
    if (a.sideY !== b.sideY) return b.sideY - a.sideY;
    return a.sub - b.sub;
  }
  return a.layer - b.layer || a.sub - b.sub;
}

const ownSequence = (op: DrawOp) => op.seq;

export function compareDrawOps(a: DrawOp, b: DrawOp, sequence = ownSequence, ignoreSide = false): number {
  return compareDepth(a, b, ignoreSide) || sequence(a) - sequence(b);
}

/** A wide map has thousands of sprites sharing a few depths. Group equal depths
 * before sorting. The flatten pass already emits most such groups in sequence. */
export function sortDrawOps(ops: DrawOp[], sequence = ownSequence): DrawOp[] {
  if (ops.length < 256 || ops.some(op => op.sideY !== undefined)) {
    return ops.sort((a, b) => compareDrawOps(a, b, sequence));
  }
  type Bucket = { items: DrawOp[]; needsSort: boolean };
  type Layers = Map<number, Map<number, Bucket>>;
  const planes = new Map<number, [Layers, Layers]>();
  const buckets: Bucket[] = [];
  for (const op of ops) {
    let plane = planes.get(op.plane);
    if (!plane) {
      plane = [new Map(), new Map()];
      planes.set(op.plane, plane);
    }
    const layers = plane[op.screen ? 1 : 0];
    let subs = layers.get(op.layer);
    if (!subs) {
      subs = new Map();
      layers.set(op.layer, subs);
    }
    let bucket = subs.get(op.sub);
    if (!bucket) {
      bucket = { items: [], needsSort: false };
      subs.set(op.sub, bucket);
      buckets.push(bucket);
    } else if (sequence(op) < sequence(bucket.items[bucket.items.length - 1])) {
      bucket.needsSort = true;
    }
    bucket.items.push(op);
  }
  buckets.sort((a, b) => compareDrawOps(a.items[0], b.items[0], sequence));
  let index = 0;
  for (const { items, needsSort } of buckets) {
    if (needsSort) items.sort((a, b) => sequence(a) - sequence(b));
    for (const item of items) ops[index++] = item;
  }
  return ops;
}

/** Order DrawOps while keeping KEEP_TOGETHER/filtered groups contiguous and
 * sorting each group's members by depth (layer, sub, sequence) just like
 * top-level sprites. */
export function orderGroupedDrawOps(
  ops: DrawOp[],
  sortRoots: (roots: DrawOp[]) => DrawOp[] = (roots) => sortDrawOps(roots, ownSequence),
  sequence = ownSequence,
): DrawOp[] {
  if (!ops.some(op => op.group !== undefined)) return sortRoots(ops);
  type Unit = { key: DrawOp; items: Unit[] };
  const groupNodes = new Map<number, { anchor?: DrawOp; parent?: number; ops: DrawOp[] }>();
  const plain: DrawOp[] = [];
  for (const op of ops) {
    if (op.group === undefined) { plain.push(op); continue; }
    let node = groupNodes.get(op.group);
    if (!node) { node = { ops: [] }; groupNodes.set(op.group, node); }
    if (op.groupAnchor) { node.anchor = op; node.parent = op.parentGroup; }
    else node.ops.push(op);
  }
  const built = new Set<number>();
  const buildGroup = (id: number): Unit | null => {
    const node = groupNodes.get(id);
    if (!node?.anchor || built.has(id)) return null;
    built.add(id);
    const items: Unit[] = node.ops.map((op) => ({ key: op, items: [] }));
    for (const [childId, child] of groupNodes) {
      if (child.parent !== id) continue;
      const unit = buildGroup(childId);
      if (unit) items.push(unit);
    }
    items.sort((a, b) => compareDrawOps(a.key, b.key, sequence, true));
    return { key: node.anchor, items: [{ key: node.anchor, items: [] }, ...items] };
  };
  const roots = plain;
  const trees = new Map<DrawOp, Unit>();
  for (const [id, node] of groupNodes) {
    if (node.parent !== undefined) continue;
    const unit = buildGroup(id);
    if (unit) { roots.push(unit.key); trees.set(unit.key, unit); }
    else for (const op of node.ops) roots.push(op);
  }
  // A group whose parent is missing still has to draw somewhere.
  for (const [id, node] of groupNodes) {
    if (built.has(id)) continue;
    const unit = buildGroup(id);
    if (unit) { roots.push(unit.key); trees.set(unit.key, unit); }
    else for (const op of node.ops) roots.push(op);
  }
  sortRoots(roots);
  const result: DrawOp[] = [];
  const expand = (unit: Unit) => {
    if (!unit.items.length) result.push(unit.key);
    else for (const item of unit.items) expand(item);
  };
  for (const op of roots) {
    const tree = trees.get(op);
    if (tree) expand(tree);
    else result.push(op);
  }
  return result;
}
