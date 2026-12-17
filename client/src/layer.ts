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
  sidePhysY?: number;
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

/** Resolve BYOND 516 SIDE_MAP physical-Y interval overlaps within each contiguous
 * `(plane, band <= 0, !screen, !background)` run after baseline sorting.
 *
 * Per Lummox's BYOND SIDE_MAP specification (TG VISUALS.md):
 * 1. Icons that do not visually overlap impose no constraint.
 * 2. Icons whose physical Y intervals `[physY, physY + 32)` do not overlap
 *    (`|physY_a - physY_b| >= 32`) sort back-to-front (larger `physY` first).
 * 3. Icons whose physical Y intervals DO overlap (`|physY_a - physY_b| < 32`,
 *    e.g. a bottle with `pixel_y = -12` on a northern table overlapping the
 *    southern table) sort by `layer` first, then descending `physY`, then
 *    descending `sideY`, then baseline order.
 *
 * Uses column-bucketed neighbor checks (O(M) edge build) + iterative Tarjan SCC
 * condensation with a min-heap over each SCC's minimum baseline index so acyclic
 * subgraphs keep exact minimal-perturbation topological order and any cycle breaks
 * locally in its original baseline order without deferring behind southern rows. */
export function resolveSideMapOverlaps<T extends DepthSortable & { tx?: number; ty?: number; px?: number; py?: number }>(ops: T[]): T[] {
  const n = ops.length;
  if (n <= 1) return ops;

  const isSideEligible = (op: T) =>
    !op.screen && op.layer < BACKGROUND_LAYER && Math.floor(op.layer / EFFECTS_LAYER) <= 0 && op.sideY !== undefined;

  let start = 0;
  while (start < n) {
    if (!isSideEligible(ops[start])) {
      start++;
      continue;
    }
    const runPlane = ops[start].plane;
    const runBand = Math.floor(ops[start].layer / EFFECTS_LAYER);
    let end = start + 1;
    while (
      end < n &&
      isSideEligible(ops[end]) &&
      ops[end].plane === runPlane &&
      Math.floor(ops[end].layer / EFFECTS_LAYER) === runBand
    ) {
      end++;
    }
    const m = end - start;
    if (m > 1) {
      const firstLayer = ops[start].layer;
      let hasMultiLayer = false;
      let hasFractional = false;
      const physY = new Float64Array(m);
      for (let k = 0; k < m; k++) {
        const op = ops[start + k];
        const py = op.sidePhysY ?? op.sideY!;
        physY[k] = py;
        if (!hasMultiLayer && op.layer !== firstLayer) hasMultiLayer = true;
        if (!hasFractional) {
          const rem = Math.abs(py % 32);
          if (rem > 1e-4 && Math.abs(rem - 32) > 1e-4) hasFractional = true;
        }
      }
      if (hasMultiLayer && hasFractional) {
        const hasCoords = ops[start].tx !== undefined && ops[start].ty !== undefined;
        const visX = hasCoords ? new Float64Array(m) : null;
        const visY = hasCoords ? new Float64Array(m) : null;
        const cols = hasCoords ? new Map<number, number[]>() : null;
        if (hasCoords && visX && visY && cols) {
          for (let k = 0; k < m; k++) {
            const op = ops[start + k];
            const vx = (op.tx ?? 0) * 32 + (op.px ?? 0);
            const vy = (op.ty ?? 0) * 32 + (op.py ?? 0);
            visX[k] = vx;
            visY[k] = vy;
            const col = Math.floor(vx / 32);
            let bucket = cols.get(col);
            if (!bucket) {
              bucket = [];
              cols.set(col, bucket);
            }
            bucket.push(k);
          }
        }

        const adj: number[][] = Array.from({ length: m }, () => []);

        const addEdge = (i: number, j: number) => {
          const pi = physY[i];
          const pj = physY[j];
          const dp = pi - pj;
          let iBeforeJ: boolean;
          if (Math.abs(dp) >= 32) {
            iBeforeJ = dp > 0;
          } else {
            const ai = ops[start + i];
            const aj = ops[start + j];
            if (ai.layer !== aj.layer) {
              iBeforeJ = ai.layer < aj.layer;
            } else if (pi !== pj) {
              iBeforeJ = pi > pj;
            } else if (ai.sideY !== aj.sideY) {
              iBeforeJ = ai.sideY! > aj.sideY!;
            } else {
              iBeforeJ = true; // i < j already follows baseline sub -> seq order
            }
          }
          if (iBeforeJ) {
            adj[i].push(j);
          } else {
            adj[j].push(i);
          }
        };

        if (hasCoords && visX && visY && cols) {
          for (let i = 0; i < m; i++) {
            const vxi = visX[i];
            const vyi = visY[i];
            const col = Math.floor(vxi / 32);
            for (let dc = -1; dc <= 1; dc++) {
              const bucket = cols.get(col + dc);
              if (!bucket) continue;
              for (let bi = 0; bi < bucket.length; bi++) {
                const j = bucket[bi];
                if (j <= i) continue;
                if (Math.abs(vxi - visX[j]) >= 32) continue;
                if (Math.abs(vyi - visY[j]) >= 32) continue;
                addEdge(i, j);
              }
            }
          }
        } else {
          for (let i = 0; i < m; i++) {
            const pi = physY[i];
            for (let j = i + 1; j < m; j++) {
              if (Math.abs(pi - physY[j]) >= 32) continue;
              addEdge(i, j);
            }
          }
        }

        // Iterative Tarjan SCC condensation so cycles break locally in baseline order.
        let indexCounter = 0;
        const indices = new Int32Array(m).fill(-1);
        const lowlink = new Int32Array(m);
        const onStack = new Uint8Array(m);
        const tarjanStack: number[] = [];
        const callNode: number[] = [];
        const callEdge: number[] = [];
        const compOf = new Int32Array(m);
        const sccs: number[][] = [];
        const sccMin: number[] = [];

        for (let startV = 0; startV < m; startV++) {
          if (indices[startV] !== -1) continue;
          indices[startV] = indexCounter;
          lowlink[startV] = indexCounter;
          indexCounter++;
          onStack[startV] = 1;
          tarjanStack.push(startV);
          callNode.push(startV);
          callEdge.push(0);

          while (callNode.length > 0) {
            const top = callNode.length - 1;
            const u = callNode[top];
            const e = callEdge[top];
            const nbrs = adj[u];
            if (e < nbrs.length) {
              callEdge[top] = e + 1;
              const v = nbrs[e];
              if (indices[v] === -1) {
                indices[v] = indexCounter;
                lowlink[v] = indexCounter;
                indexCounter++;
                onStack[v] = 1;
                tarjanStack.push(v);
                callNode.push(v);
                callEdge.push(0);
              } else if (onStack[v]) {
                if (indices[v] < lowlink[u]) lowlink[u] = indices[v];
              }
            } else {
              callNode.pop();
              callEdge.pop();
              if (callNode.length > 0) {
                const parent = callNode[callNode.length - 1];
                if (lowlink[u] < lowlink[parent]) lowlink[parent] = lowlink[u];
              }
              if (lowlink[u] === indices[u]) {
                const cid = sccs.length;
                const members: number[] = [];
                while (true) {
                  const w = tarjanStack.pop()!;
                  onStack[w] = 0;
                  compOf[w] = cid;
                  members.push(w);
                  if (w === u) break;
                }
                if (members.length > 1) members.sort((a, b) => a - b);
                sccs.push(members);
                sccMin.push(members[0]);
              }
            }
          }
        }

        const numSccs = sccs.length;
        const sccAdj: number[][] = Array.from({ length: numSccs }, () => []);
        const sccInDeg = new Int32Array(numSccs);
        for (let u = 0; u < m; u++) {
          const cu = compOf[u];
          const nbrs = adj[u];
          for (let ni = 0; ni < nbrs.length; ni++) {
            const cv = compOf[nbrs[ni]];
            if (cu !== cv) {
              sccAdj[cu].push(cv);
              sccInDeg[cv]++;
            }
          }
        }

        // Binary min-heap over SCC ids keyed by each SCC's unique minimum baseline index.
        const heap: number[] = [];
        const heapPush = (cid: number) => {
          let idx = heap.length;
          heap.push(cid);
          while (idx > 0) {
            const parent = (idx - 1) >> 1;
            if (sccMin[heap[parent]] <= sccMin[heap[idx]]) break;
            const tmp = heap[parent];
            heap[parent] = heap[idx];
            heap[idx] = tmp;
            idx = parent;
          }
        };
        const heapPop = (): number => {
          const top = heap[0];
          const last = heap.pop()!;
          if (heap.length > 0) {
            heap[0] = last;
            let idx = 0;
            const len = heap.length;
            while (true) {
              const l = (idx << 1) + 1;
              const r = l + 1;
              let smallest = idx;
              if (l < len && sccMin[heap[l]] < sccMin[heap[smallest]]) smallest = l;
              if (r < len && sccMin[heap[r]] < sccMin[heap[smallest]]) smallest = r;
              if (smallest === idx) break;
              const tmp = heap[idx];
              heap[idx] = heap[smallest];
              heap[smallest] = tmp;
              idx = smallest;
            }
          }
          return top;
        };

        for (let cid = 0; cid < numSccs; cid++) {
          if (sccInDeg[cid] === 0) heapPush(cid);
        }

        const out = new Array<T>(m);
        let outLen = 0;
        while (heap.length > 0) {
          const cid = heapPop();
          const members = sccs[cid];
          for (let mi = 0; mi < members.length; mi++) {
            out[outLen++] = ops[start + members[mi]];
          }
          const nbrs = sccAdj[cid];
          for (let ni = 0; ni < nbrs.length; ni++) {
            const nextCid = nbrs[ni];
            sccInDeg[nextCid]--;
            if (sccInDeg[nextCid] === 0) heapPush(nextCid);
          }
        }
        for (let k = 0; k < m; k++) ops[start + k] = out[k];
      }
    }
    start = end;
  }
  return ops;
}

/** A wide map has thousands of sprites sharing a few depths. Group equal depths
 * before sorting. The flatten pass already emits most such groups in sequence. */
export function sortDrawOps(ops: DrawOp[], sequence = ownSequence): DrawOp[] {
  const hasSide = ops.some(op => op.sideY !== undefined);
  if (ops.length < 256 || hasSide) {
    ops.sort((a, b) => compareDrawOps(a, b, sequence));
    if (hasSide) resolveSideMapOverlaps(ops);
    return ops;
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
