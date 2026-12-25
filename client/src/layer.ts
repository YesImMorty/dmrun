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
  stackSeq?: number;
  sub: number;
  screen: boolean;
  sideY?: number;
  sidePhysY?: number;
  sideRow?: number;
}

function effectiveStack(op: DepthSortable, sequence?: (op: DrawOp) => number): number {
  if (op.stackSeq === undefined) return 0;
  if (sequence && 'seq' in op && typeof op.seq === 'number') {
    return op.stackSeq + (sequence(op as DrawOp) - op.seq);
  }
  return op.stackSeq;
}

/** Compare two sprites or maptexts by BYOND plane, layer band, and SIDE_MAP depth.
 * Under SIDE_MAP (`sideY !== undefined` on non-screen, non-background, band <= 0 sprites),
 * tiles further north (larger `sideRow`) draw behind tiles further south (smaller
 * `sideRow`) regardless of layer; within the same row, `layer` is primary and
 * descending exact `sideY` breaks equal-layer ties (matching BYOND's physical Y rules).
 * Within equal `(plane, band, screen, row, layer, sideY)`, each absolute-layer
 * appearance stack (`stackSeq`) completes its float-layer underlays/overlays (`sub`)
 * before subsequent same-layer atoms or `vis_contents` children draw. */
export function compareDepth(
  a: DepthSortable,
  b: DepthSortable,
  ignoreSide = false,
  sequence?: (op: DrawOp) => number,
): number {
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
    return (effectiveStack(a, sequence) - effectiveStack(b, sequence)) || (a.sub - b.sub);
  }
  return (a.layer - b.layer) || (effectiveStack(a, sequence) - effectiveStack(b, sequence)) || (a.sub - b.sub);
}

const ownSequence = (op: DrawOp) => op.seq;

export function compareDrawOps(a: DrawOp, b: DrawOp, sequence = ownSequence, ignoreSide = false): number {
  return compareDepth(a, b, ignoreSide, sequence) || sequence(a) - sequence(b);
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
let scratchPhysY = new Float64Array(0);
let scratchVisX = new Float64Array(0);
let scratchVisY = new Float64Array(0);
let scratchColOf = new Int32Array(0);
let scratchRowOf = new Int32Array(0);
let scratchCellHead = new Int32Array(0);
let scratchCellNext = new Int32Array(0);
let scratchInA = new Uint8Array(0);
let scratchIsShifted = new Uint8Array(0);
let scratchShiftedIdx = new Int32Array(0);
let scratchLocalOf = new Int32Array(0);

function ensureF64(buf: Float64Array, n: number): Float64Array {
  return buf.length >= n ? buf : new Float64Array(Math.max(n, buf.length * 2));
}
function ensureI32(buf: Int32Array, n: number): Int32Array {
  return buf.length >= n ? buf : new Int32Array(Math.max(n, buf.length * 2));
}
function ensureU8(buf: Uint8Array, n: number): Uint8Array {
  return buf.length >= n ? buf : new Uint8Array(Math.max(n, buf.length * 2));
}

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
      scratchPhysY = ensureF64(scratchPhysY, m);
      scratchIsShifted = ensureU8(scratchIsShifted, m);
      scratchShiftedIdx = ensureI32(scratchShiftedIdx, m);
      const physY = scratchPhysY;
      const isShifted = scratchIsShifted;
      const shiftedIdx = scratchShiftedIdx;
      let shiftedCount = 0;
      for (let k = 0; k < m; k++) {
        const op = ops[start + k];
        const py = op.sidePhysY ?? op.sideY!;
        physY[k] = py;
        if (!hasMultiLayer && op.layer !== firstLayer) hasMultiLayer = true;
        const row = op.sideRow ?? sideMapRow(op.sideY!);
        if (Math.abs(py - row * 32) > 1e-4) {
          isShifted[k] = 1;
          shiftedIdx[shiftedCount++] = k;
        } else {
          isShifted[k] = 0;
        }
      }
      if (hasMultiLayer && shiftedCount > 0) {
        const hasCoords = ops[start].tx !== undefined && ops[start].ty !== undefined;
        let visX: Float64Array | null = null;
        let visY: Float64Array | null = null;
        let colOf: Int32Array | null = null;
        let rowOf: Int32Array | null = null;
        let minCol = 0, numCols = 0, minRow = 0, numRows = 0;
        let cellHead: Int32Array | null = null;
        let cellNext: Int32Array | null = null;
        let colMap: Map<number, number[]> | null = null;
        if (hasCoords) {
          scratchVisX = ensureF64(scratchVisX, m);
          scratchVisY = ensureF64(scratchVisY, m);
          scratchColOf = ensureI32(scratchColOf, m);
          scratchRowOf = ensureI32(scratchRowOf, m);
          visX = scratchVisX;
          visY = scratchVisY;
          colOf = scratchColOf;
          rowOf = scratchRowOf;
          let loC = Infinity, hiC = -Infinity, loR = Infinity, hiR = -Infinity;
          for (let k = 0; k < m; k++) {
            const op = ops[start + k];
            const vx = (op.tx ?? 0) * 32 + (op.px ?? 0);
            const vy = (op.ty ?? 0) * 32 + (op.py ?? 0);
            visX[k] = vx;
            visY[k] = vy;
            const col = Math.floor(vx / 32);
            const row = Math.floor(vy / 32);
            colOf[k] = col;
            rowOf[k] = row;
            if (col < loC) loC = col;
            if (col > hiC) hiC = col;
            if (row < loR) loR = row;
            if (row > hiR) hiR = row;
          }
          const spanC = hiC - loC + 1;
          const spanR = hiR - loR + 1;
          const totalCells = spanC * spanR;
          if (spanC > 0 && spanR > 0 && totalCells <= 16384) {
            minCol = loC;
            numCols = spanC;
            minRow = loR;
            numRows = spanR;
            scratchCellHead = ensureI32(scratchCellHead, totalCells);
            scratchCellNext = ensureI32(scratchCellNext, m);
            cellHead = scratchCellHead;
            cellNext = scratchCellNext;
            cellHead.fill(-1, 0, totalCells);
            for (let k = m - 1; k >= 0; k--) {
              const cell = (rowOf[k] - minRow) * numCols + (colOf[k] - minCol);
              cellNext[k] = cellHead[cell];
              cellHead[cell] = k;
            }
          } else {
            colMap = new Map<number, number[]>();
            for (let k = 0; k < m; k++) {
              const col = colOf[k];
              let bucket = colMap.get(col);
              if (!bucket) {
                bucket = [];
                colMap.set(col, bucket);
              }
              bucket.push(k);
            }
          }
        }

        const isBackward = (i: number, j: number): boolean => {
          const pi = physY[i];
          const pj = physY[j];
          const dp = pi - pj;
          if (Math.abs(dp) >= 32) return dp < 0;
          const ai = ops[start + i];
          const aj = ops[start + j];
          if (ai.layer !== aj.layer) return ai.layer > aj.layer;
          if (pi !== pj) return pi < pj;
          if (ai.sideY !== aj.sideY) return ai.sideY! < aj.sideY!;
          return false;
        };

        // Pass 1: detect backward edges (j -> i with j > i) without allocating graph structures.
        // Two row-aligned sprites (physY === sideRow * 32) in baseline order can never form a
        // backward edge, so only test neighbor pairs where at least one endpoint is shifted.
        scratchInA = ensureU8(scratchInA, m);
        const inA = scratchInA;
        inA.fill(0, 0, m);
        const seeds: number[] = [];
        const markSeed = (i: number, j: number) => {
          if (!inA[i]) { inA[i] = 1; seeds.push(i); }
          if (!inA[j]) { inA[j] = 1; seeds.push(j); }
        };

        if (hasCoords && visX && visY && colOf && rowOf) {
          if (cellHead && cellNext) {
            for (let si = 0; si < shiftedCount; si++) {
              const u = shiftedIdx[si];
              const vxu = visX[u];
              const vyu = visY[u];
              const ci0 = colOf[u] - minCol;
              const ri0 = rowOf[u] - minRow;
              const cLo = ci0 > 0 ? ci0 - 1 : 0;
              const cHi = ci0 + 1 < numCols ? ci0 + 1 : numCols - 1;
              const rLo = ri0 > 0 ? ri0 - 1 : 0;
              const rHi = ri0 + 1 < numRows ? ri0 + 1 : numRows - 1;
              for (let ri = rLo; ri <= rHi; ri++) {
                const rowBase = ri * numCols;
                for (let ci = cLo; ci <= cHi; ci++) {
                  for (let v = cellHead[rowBase + ci]; v !== -1; v = cellNext[v]) {
                    if (v === u) continue;
                    if (v < u && isShifted[v]) continue;
                    if (Math.abs(vxu - visX[v]) >= 32) continue;
                    if (Math.abs(vyu - visY[v]) >= 32) continue;
                    const i = u < v ? u : v;
                    const j = u < v ? v : u;
                    if (isBackward(i, j)) markSeed(i, j);
                  }
                }
              }
            }
          } else if (colMap) {
            for (let si = 0; si < shiftedCount; si++) {
              const u = shiftedIdx[si];
              const vxu = visX[u];
              const vyu = visY[u];
              const col = colOf[u];
              for (let dc = -1; dc <= 1; dc++) {
                const bucket = colMap.get(col + dc);
                if (!bucket) continue;
                for (let bi = 0; bi < bucket.length; bi++) {
                  const v = bucket[bi];
                  if (v === u) continue;
                  if (v < u && isShifted[v]) continue;
                  if (Math.abs(vxu - visX[v]) >= 32) continue;
                  if (Math.abs(vyu - visY[v]) >= 32) continue;
                  const i = u < v ? u : v;
                  const j = u < v ? v : u;
                  if (isBackward(i, j)) markSeed(i, j);
                }
              }
            }
          }
        } else {
          for (let si = 0; si < shiftedCount; si++) {
            const u = shiftedIdx[si];
            const pu = physY[u];
            for (let v = 0; v < m; v++) {
              if (v === u) continue;
              if (v < u && isShifted[v]) continue;
              if (Math.abs(pu - physY[v]) >= 32) continue;
              const i = u < v ? u : v;
              const j = u < v ? v : u;
              if (isBackward(i, j)) markSeed(i, j);
            }
          }
        }

        // No backward edge in this run means baseline order is already the exact topological order.
        if (seeds.length === 0) {
          start = end;
          continue;
        }

        // Pass 2: expand seeds to the exact weakly connected components containing backward edges.
        // Vertices outside A have only forward edges internal to B, so Tarjan + min-heap on A
        // merged with sorted B produces the exact same output as running on all m vertices.
        for (let q = 0; q < seeds.length; q++) {
          const u = seeds[q];
          if (hasCoords && visX && visY && colOf && rowOf) {
            const vxu = visX[u];
            const vyu = visY[u];
            if (cellHead && cellNext) {
              const ci0 = colOf[u] - minCol;
              const ri0 = rowOf[u] - minRow;
              const cLo = ci0 > 0 ? ci0 - 1 : 0;
              const cHi = ci0 + 1 < numCols ? ci0 + 1 : numCols - 1;
              const rLo = ri0 > 0 ? ri0 - 1 : 0;
              const rHi = ri0 + 1 < numRows ? ri0 + 1 : numRows - 1;
              for (let ri = rLo; ri <= rHi; ri++) {
                const rowBase = ri * numCols;
                for (let ci = cLo; ci <= cHi; ci++) {
                  for (let v = cellHead[rowBase + ci]; v !== -1; v = cellNext[v]) {
                    if (inA[v] || v === u) continue;
                    if (Math.abs(vxu - visX[v]) >= 32) continue;
                    if (Math.abs(vyu - visY[v]) >= 32) continue;
                    inA[v] = 1;
                    seeds.push(v);
                  }
                }
              }
            } else if (colMap) {
              const col = colOf[u];
              for (let dc = -1; dc <= 1; dc++) {
                const bucket = colMap.get(col + dc);
                if (!bucket) continue;
                for (let bi = 0; bi < bucket.length; bi++) {
                  const v = bucket[bi];
                  if (inA[v] || v === u) continue;
                  if (Math.abs(vxu - visX[v]) >= 32) continue;
                  if (Math.abs(vyu - visY[v]) >= 32) continue;
                  inA[v] = 1;
                  seeds.push(v);
                }
              }
            }
          } else {
            const pu = physY[u];
            for (let v = 0; v < m; v++) {
              if (inA[v] || v === u) continue;
              if (Math.abs(pu - physY[v]) >= 32) continue;
              inA[v] = 1;
              seeds.push(v);
            }
          }
        }

        seeds.sort((a, b) => a - b);
        const aCount = seeds.length;
        scratchLocalOf = ensureI32(scratchLocalOf, m);
        const localOf = scratchLocalOf;
        localOf.fill(-1, 0, m);
        for (let li = 0; li < aCount; li++) localOf[seeds[li]] = li;

        const adj: number[][] = Array.from({ length: aCount }, () => []);
        const addLocalEdge = (li: number, lj: number) => {
          const gi = seeds[li];
          const gj = seeds[lj];
          if (isBackward(gi, gj)) adj[lj].push(li);
          else adj[li].push(lj);
        };

        if (hasCoords && visX && visY && colOf && rowOf) {
          if (cellHead && cellNext) {
            for (let li = 0; li < aCount; li++) {
              const i = seeds[li];
              const vxi = visX[i];
              const vyi = visY[i];
              const ci0 = colOf[i] - minCol;
              const ri0 = rowOf[i] - minRow;
              const cLo = ci0 > 0 ? ci0 - 1 : 0;
              const cHi = ci0 + 1 < numCols ? ci0 + 1 : numCols - 1;
              const rLo = ri0 > 0 ? ri0 - 1 : 0;
              const rHi = ri0 + 1 < numRows ? ri0 + 1 : numRows - 1;
              for (let ri = rLo; ri <= rHi; ri++) {
                const rowBase = ri * numCols;
                for (let ci = cLo; ci <= cHi; ci++) {
                  for (let j = cellHead[rowBase + ci]; j !== -1; j = cellNext[j]) {
                    if (j <= i) continue;
                    const lj = localOf[j];
                    if (lj < 0) continue;
                    if (Math.abs(vxi - visX[j]) >= 32) continue;
                    if (Math.abs(vyi - visY[j]) >= 32) continue;
                    addLocalEdge(li, lj);
                  }
                }
              }
            }
          } else if (colMap) {
            for (let li = 0; li < aCount; li++) {
              const i = seeds[li];
              const vxi = visX[i];
              const vyi = visY[i];
              const col = colOf[i];
              for (let dc = -1; dc <= 1; dc++) {
                const bucket = colMap.get(col + dc);
                if (!bucket) continue;
                for (let bi = 0; bi < bucket.length; bi++) {
                  const j = bucket[bi];
                  if (j <= i) continue;
                  const lj = localOf[j];
                  if (lj < 0) continue;
                  if (Math.abs(vxi - visX[j]) >= 32) continue;
                  if (Math.abs(vyi - visY[j]) >= 32) continue;
                  addLocalEdge(li, lj);
                }
              }
            }
          }
        } else {
          for (let li = 0; li < aCount; li++) {
            const pi = physY[seeds[li]];
            for (let lj = li + 1; lj < aCount; lj++) {
              if (Math.abs(pi - physY[seeds[lj]]) >= 32) continue;
              addLocalEdge(li, lj);
            }
          }
        }

        // Iterative Tarjan SCC condensation on A: orders SCCs by minimum baseline index and
        // breaks multi-node overlap cycles locally via Kahn's algorithm picking lowest layer first.
        let indexCounter = 0;
        const indices = new Int32Array(aCount).fill(-1);
        const lowlink = new Int32Array(aCount);
        const onStack = new Uint8Array(aCount);
        const tarjanStack: number[] = [];
        const callNode: number[] = [];
        const callEdge: number[] = [];
        const compOf = new Int32Array(aCount).fill(-1);
        const sccs: number[][] = [];
        const sccMin: number[] = [];

        for (let startV = 0; startV < aCount; startV++) {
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
                let orderedMembers = members;
                let minLocal = members[0];
                if (members.length > 1) {
                  members.sort((a, b) => a - b);
                  minLocal = members[0];
                  const k = members.length;
                  const localInDeg = new Int32Array(k);
                  const localAdj: number[][] = Array.from({ length: k }, () => []);
                  const findSlot = (target: number): number => {
                    let lo = 0, hi = k - 1;
                    while (lo <= hi) {
                      const mid = (lo + hi) >> 1;
                      const mv = members[mid];
                      if (mv === target) return mid;
                      if (mv < target) lo = mid + 1;
                      else hi = mid - 1;
                    }
                    return -1;
                  };
                  for (let li = 0; li < k; li++) {
                    const nodeNbrs = adj[members[li]];
                    for (let ni = 0; ni < nodeNbrs.length; ni++) {
                      const nb = nodeNbrs[ni];
                      if (compOf[nb] === cid) {
                        const lj = findSlot(nb);
                        if (lj >= 0) {
                          localAdj[li].push(lj);
                          localInDeg[lj]++;
                        }
                      }
                    }
                  }
                  const emitted = new Uint8Array(k);
                  const ordered: number[] = [];
                  for (let step = 0; step < k; step++) {
                    let chosen = -1;
                    for (let li = 0; li < k; li++) {
                      if (!emitted[li] && localInDeg[li] === 0) {
                        chosen = li;
                        break;
                      }
                    }
                    if (chosen < 0) {
                      for (let li = 0; li < k; li++) {
                        if (emitted[li]) continue;
                        if (chosen < 0) {
                          chosen = li;
                          continue;
                        }
                        const gu = seeds[members[li]];
                        const gb = seeds[members[chosen]];
                        const ou = ops[start + gu];
                        const ob = ops[start + gb];
                        const pu = physY[gu];
                        const pb = physY[gb];
                        const syu = ou.sideY ?? 0;
                        const syb = ob.sideY ?? 0;
                        const better = ou.layer !== ob.layer
                          ? ou.layer < ob.layer
                          : pu !== pb
                            ? pu > pb
                            : syu !== syb
                              ? syu > syb
                              : gu < gb;
                        if (better) chosen = li;
                      }
                    }
                    emitted[chosen] = 1;
                    ordered.push(members[chosen]);
                    const nextList = localAdj[chosen];
                    for (let ni = 0; ni < nextList.length; ni++) {
                      const nextLj = nextList[ni];
                      if (!emitted[nextLj]) localInDeg[nextLj]--;
                    }
                  }
                  orderedMembers = ordered;
                }
                sccs.push(orderedMembers);
                sccMin.push(seeds[minLocal]);
              }
            }
          }
        }

        const numSccs = sccs.length;
        const sccAdj: number[][] = Array.from({ length: numSccs }, () => []);
        const sccInDeg = new Int32Array(numSccs);
        for (let u = 0; u < aCount; u++) {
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
        let bCursor = 0;
        while (bCursor < m && inA[bCursor]) bCursor++;
        while (heap.length > 0) {
          const cid = heapPop();
          const minGlobal = sccMin[cid];
          while (bCursor < m && bCursor < minGlobal) {
            out[outLen++] = ops[start + bCursor];
            bCursor++;
            while (bCursor < m && inA[bCursor]) bCursor++;
          }
          const members = sccs[cid];
          for (let mi = 0; mi < members.length; mi++) {
            out[outLen++] = ops[start + seeds[members[mi]]];
          }
          const nbrs = sccAdj[cid];
          for (let ni = 0; ni < nbrs.length; ni++) {
            const nextCid = nbrs[ni];
            sccInDeg[nextCid]--;
            if (sccInDeg[nextCid] === 0) heapPush(nextCid);
          }
        }
        while (bCursor < m) {
          out[outLen++] = ops[start + bCursor];
          bCursor++;
          while (bCursor < m && inA[bCursor]) bCursor++;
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
  let hasSide = false;
  let mixedSide = false;
  for (let i = 0; i < ops.length; i++) {
    const op = ops[i];
    if (op.sideY !== undefined) hasSide = true;
    else if (!op.screen && op.layer < BACKGROUND_LAYER && Math.floor(op.layer / EFFECTS_LAYER) <= 0) mixedSide = true;
  }
  if (ops.length < 256 || (hasSide && mixedSide)) {
    ops.sort((a, b) => compareDrawOps(a, b, sequence));
    if (hasSide) resolveSideMapOverlaps(ops);
    return ops;
  }
  type Bucket = {
    items: DrawOp[]; needsSort: boolean; stackMonotonic: boolean; side: boolean;
    lastSideY: number; lastStack: number; lastSub: number; lastSeq: number;
  };
  type Layers = Map<number, Bucket>;
  type SideRows = Map<number, Map<number, Bucket>>;
  const planes = new Map<number, [Layers, Layers, SideRows]>();
  const buckets: Bucket[] = [];
  for (let i = 0; i < ops.length; i++) {
    const op = ops[i];
    let plane = planes.get(op.plane);
    if (!plane) {
      plane = [new Map(), new Map(), new Map()];
      planes.set(op.plane, plane);
    }
    const effSeq = sequence(op);
    const opStack = op.stackSeq === undefined ? 0 : op.stackSeq + (effSeq - op.seq);
    const isSide = hasSide && !op.screen && op.layer < BACKGROUND_LAYER && Math.floor(op.layer / EFFECTS_LAYER) <= 0 && op.sideY !== undefined;
    if (isSide) {
      const sideY = op.sideY!;
      const row = op.sideRow ?? sideMapRow(sideY);
      let byLayer = plane[2].get(row);
      if (!byLayer) {
        byLayer = new Map();
        plane[2].set(row, byLayer);
      }
      let bucket = byLayer.get(op.layer);
      if (!bucket) {
        bucket = {
          items: [op], needsSort: false, stackMonotonic: true, side: true,
          lastSideY: sideY, lastStack: opStack, lastSub: op.sub, lastSeq: effSeq,
        };
        byLayer.set(op.layer, bucket);
        buckets.push(bucket);
      } else {
        if (!bucket.needsSort) {
          if (sideY > bucket.lastSideY
              || (sideY === bucket.lastSideY
                && (opStack < bucket.lastStack
                  || (opStack === bucket.lastStack && (op.sub < bucket.lastSub || (op.sub === bucket.lastSub && effSeq < bucket.lastSeq)))))) {
            bucket.needsSort = true;
            bucket.stackMonotonic = false;
          }
        }
        bucket.lastSideY = sideY;
        bucket.lastStack = opStack;
        bucket.lastSub = op.sub;
        bucket.lastSeq = effSeq;
        bucket.items.push(op);
      }
    } else {
      const layers = plane[op.screen ? 1 : 0];
      let bucket = layers.get(op.layer);
      if (!bucket) {
        bucket = {
          items: [op], needsSort: false, stackMonotonic: true, side: false,
          lastSideY: 0, lastStack: opStack, lastSub: op.sub, lastSeq: effSeq,
        };
        layers.set(op.layer, bucket);
        buckets.push(bucket);
      } else {
        if (opStack < bucket.lastStack) {
          bucket.needsSort = true;
          bucket.stackMonotonic = false;
        } else if (!bucket.needsSort && opStack === bucket.lastStack
            && (op.sub < bucket.lastSub || (op.sub === bucket.lastSub && effSeq < bucket.lastSeq))) {
          bucket.needsSort = true;
        }
        bucket.lastStack = opStack;
        bucket.lastSub = op.sub;
        bucket.lastSeq = effSeq;
        bucket.items.push(op);
      }
    }
  }
  buckets.sort((a, b) => compareDrawOps(a.items[0], b.items[0], sequence));
  let index = 0;
  for (let bi = 0; bi < buckets.length; bi++) {
    const { items, needsSort, stackMonotonic, side } = buckets[bi];
    const k = items.length;
    if (needsSort) {
      const seqs = new Float64Array(k);
      const stacks = new Float64Array(k);
      for (let ii = 0; ii < k; ii++) {
        const op = items[ii];
        const s = sequence(op);
        seqs[ii] = s;
        stacks[ii] = op.stackSeq === undefined ? 0 : op.stackSeq + (s - op.seq);
      }
      if (!side && stackMonotonic) {
        // Stacks are already non-decreasing; only short same-stack float runs need local insertion sort.
        for (let ii = 1; ii < k; ii++) {
          const st = stacks[ii];
          if (st !== stacks[ii - 1]) continue;
          const op = items[ii];
          const sub = op.sub;
          const sq = seqs[ii];
          let jj = ii - 1;
          while (jj >= 0 && stacks[jj] === st && (items[jj].sub > sub || (items[jj].sub === sub && seqs[jj] > sq))) {
            items[jj + 1] = items[jj];
            seqs[jj + 1] = seqs[jj];
            jj--;
          }
          items[jj + 1] = op;
          seqs[jj + 1] = sq;
        }
        for (let ii = 0; ii < k; ii++) ops[index++] = items[ii];
      } else {
        const order = new Array<number>(k);
        for (let ii = 0; ii < k; ii++) order[ii] = ii;
        if (side) {
          order.sort((a, b) => (items[b].sideY! - items[a].sideY!)
            || (stacks[a] - stacks[b])
            || (items[a].sub - items[b].sub)
            || (seqs[a] - seqs[b]));
        } else {
          order.sort((a, b) => (stacks[a] - stacks[b])
            || (items[a].sub - items[b].sub)
            || (seqs[a] - seqs[b]));
        }
        for (let ii = 0; ii < k; ii++) ops[index++] = items[order[ii]];
      }
    } else {
      for (let ii = 0; ii < k; ii++) ops[index++] = items[ii];
    }
  }
  if (hasSide) resolveSideMapOverlaps(ops);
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
  for (const op of ops) {
    if (op.group === undefined) continue;
    let node = groupNodes.get(op.group);
    if (!node) { node = { ops: [] }; groupNodes.set(op.group, node); }
    if (op.groupAnchor) { node.anchor = op; node.parent = op.parentGroup; }
    else node.ops.push(op);
  }
  const childrenByParent = new Map<number, number[]>();
  for (const [id, node] of groupNodes) {
    if (node.parent === undefined) continue;
    let children = childrenByParent.get(node.parent);
    if (!children) { children = []; childrenByParent.set(node.parent, children); }
    children.push(id);
  }
  const built = new Set<number>();
  const buildGroup = (id: number): Unit | null => {
    const node = groupNodes.get(id);
    if (!node?.anchor || built.has(id)) return null;
    built.add(id);
    const items: Unit[] = node.ops.map((op) => ({ key: op, items: [] }));
    const children = childrenByParent.get(id);
    if (children) {
      for (let i = 0; i < children.length; i++) {
        const unit = buildGroup(children[i]);
        if (unit) items.push(unit);
      }
    }
    items.sort((a, b) => compareDrawOps(a.key, b.key, sequence, true));
    return { key: node.anchor, items: [{ key: node.anchor, items: [] }, ...items] };
  };
  const trees = new Map<DrawOp, Unit>();
  const unanchored = new Set<number>();
  for (const [id, node] of groupNodes) {
    if (node.parent !== undefined) continue;
    const unit = buildGroup(id);
    if (unit) trees.set(unit.key, unit);
    else unanchored.add(id);
  }
  // A group whose parent is missing still has to draw somewhere.
  for (const [id] of groupNodes) {
    if (built.has(id) || unanchored.has(id)) continue;
    const unit = buildGroup(id);
    if (unit) trees.set(unit.key, unit);
    else unanchored.add(id);
  }
  // Collect roots in original ops order so group anchors preserve monotonic
  // sequence/stack order in sortDrawOps instead of tripping full bucket sorts.
  const roots: DrawOp[] = [];
  for (let i = 0; i < ops.length; i++) {
    const op = ops[i];
    if (op.group === undefined) {
      roots.push(op);
    } else if (op.groupAnchor && trees.has(op)) {
      roots.push(op);
    } else if (!op.groupAnchor && unanchored.has(op.group)) {
      roots.push(op);
    }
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
