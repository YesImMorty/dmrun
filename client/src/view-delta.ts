import type { App, Atom, PoseDelta, ViewMsg, ViewDelta } from './protocol.js';

type EncodedAppearance = App | number | [number, App, 1?];

/** Resolve rows in transmission order. A full view starts a fresh dictionary
 * even after the writer has discarded deltas for a slow connection. */
export class ViewAppearances {
  private slots: (App | undefined)[] = [];
  private layers: (App | undefined)[] = [];
  private atoms: number[] = [];
  private screen: number[] = [];

  decode(view: ViewMsg | ViewDelta): void {
    if (!view.ac) return;
    if (view.t === 'view') {
      this.slots.length = 0;
      this.layers.length = 0;
      this.atoms = view.atoms.map(row => row[0]);
      this.screen = view.screen.map(row => row[0]);
    } else {
      this.atoms = view.atom_order = expandOrder(this.atoms, view.atom_runs, view.atom_order);
      this.screen = view.screen_order = expandOrder(this.screen, view.screen_runs, view.screen_order);
    }
    for (const row of view.atoms) row[5] = this.resolve(row[5]);
    for (const row of view.screen) row[3] = this.resolve(row[3]);
  }

  private resolve(value: EncodedAppearance): App {
    if (typeof value === 'number') {
      const app = this.slots[value];
      if (!app) throw new Error(`Unknown view appearance ${value}`);
      return app;
    }
    if (!Array.isArray(value)) return value;
    const [slot, app, layered] = value;
    if (!Number.isInteger(slot) || slot < 0 || slot >= 1024 || !app) throw new Error('Invalid view appearance');
    if (layered) {
      // Properties and array entries arrive in wire order. A definition can
      // replace a layer slot before another element of the same row uses it.
      for (const field of Object.keys(app)) {
        if (field !== 'o' && field !== 'u') continue;
        const list = app[field];
        if (list) for (let i = 0; i < list.length; i++) list[i] = this.resolveLayer(list[i]);
      }
    }
    this.slots[slot] = app;
    return app;
  }
  private resolveLayer(value: App | number | [number, App]): App {
    if (typeof value === 'number') {
      const app = this.layers[value];
      if (!app) throw new Error(`Unknown view layer ${value}`);
      return app;
    }
    if (!Array.isArray(value)) return value;
    const [slot, app] = value;
    if (!Number.isInteger(slot) || slot < 0 || slot >= 2048 || !app) throw new Error('Invalid view layer');
    this.layers[slot] = app;
    return app;
  }
}

const MAX_ORDER_IDS = 1 << 20;

export function expandOrder(previous: number[], runs: (number | [number, number])[] | null | undefined, legacy: number[] = []): number[] {
  if (runs == null) {
    const source = runs === null ? previous : legacy;
    if (source.length > MAX_ORDER_IDS) throw new Error('View order exceeds limit');
    return source;
  }
  // Validate the entire stream before expanding overlapping copies.
  let count = 0;
  for (const part of runs) {
    if (typeof part === 'number') {
      if (!Number.isSafeInteger(part) || part < 0) throw new Error('Invalid view order ID');
      count++;
    } else {
      if (!Array.isArray(part) || part.length !== 2) throw new Error('Invalid view order range');
      const [start, length] = part;
      if (!Number.isInteger(start) || !Number.isInteger(length) || start < 0 || length <= 0 || start + length > previous.length)
        throw new Error('Invalid view order range');
      count += length;
    }
    if (count > MAX_ORDER_IDS) throw new Error('View order exceeds limit');
  }
  const next = new Array<number>(count);
  let index = 0;
  for (const part of runs) {
    if (typeof part === 'number') next[index++] = part;
    else for (let i = 0; i < part[1]; i++) next[index++] = previous[part[0] + i];
  }
  return next;
}

type RowTuple = [number, ...unknown[]];

/** Lightweight immutable overlay over a base row Map so small pose or in-place
 * delta updates avoid cloning a 5,000-entry Map while keeping prior snapshots intact. */
class OverlayRowMap<T extends RowTuple> implements ReadonlyMap<number, T> {
  constructor(readonly base: Map<number, T>, readonly overrides: Map<number, T>) {}
  get size(): number { return this.base.size; }
  has(key: number): boolean { return this.overrides.has(key) || this.base.has(key); }
  get(key: number): T | undefined { return this.overrides.get(key) ?? this.base.get(key); }
  *entries(): MapIterator<[number, T]> {
    for (const [k, v] of this.base) yield [k, this.overrides.get(k) ?? v];
  }
  keys(): MapIterator<number> { return this.base.keys(); }
  *values(): MapIterator<T> {
    for (const [k, v] of this.base) yield this.overrides.get(k) ?? v;
  }
  [Symbol.iterator](): MapIterator<[number, T]> { return this.entries(); }
  forEach(callbackfn: (value: T, key: number, map: ReadonlyMap<number, T>) => void, thisArg?: unknown): void {
    for (const [k, v] of this.base) callbackfn.call(thisArg, this.overrides.get(k) ?? v, k, this);
  }
}

function patchRowIndex<T extends RowTuple>(
  prev: ReadonlyMap<number, T>,
  updates: Map<number, T>,
): ReadonlyMap<number, T> {
  if (prev instanceof OverlayRowMap) {
    if (prev.overrides.size + updates.size <= 64) {
      const merged = new Map(prev.overrides);
      let allInBase = true;
      for (const [id, row] of updates) {
        if (!prev.base.has(id)) { allInBase = false; break; }
        merged.set(id, row);
      }
      if (allInBase) return new OverlayRowMap(prev.base, merged);
    }
    const flat = new Map<number, T>();
    for (const [k, v] of prev.base) flat.set(k, prev.overrides.get(k) ?? v);
    for (const [id, row] of updates) flat.set(id, row);
    return flat;
  }
  if (prev instanceof Map && updates.size <= 64) {
    let allInBase = true;
    for (const id of updates.keys()) {
      if (!prev.has(id)) { allInBase = false; break; }
    }
    if (allInBase) return new OverlayRowMap(prev, updates);
  }
  const flat = new Map(prev);
  for (const [id, row] of updates) flat.set(id, row);
  return flat;
}

const canonicalOrders = new WeakMap<object, readonly number[]>();
const rowIndices = new WeakMap<readonly RowTuple[], ReadonlyMap<number, RowTuple>>();

/** Shared per-array `id -> row` index so delta application, departing-edge
 * pruning, hover hit-testing, and moving-light resolution never rebuild
 * redundant 3,000-entry Maps/Sets on every ghost step. */
export function atomRowMap(atoms: readonly Atom[]): ReadonlyMap<number, Atom> {
  let map = rowIndices.get(atoms) as ReadonlyMap<number, Atom> | undefined;
  if (!map) {
    const built = new Map<number, Atom>();
    for (let i = 0; i < atoms.length; i++) built.set(atoms[i][0], atoms[i]);
    rowIndices.set(atoms, built);
    map = built;
  }
  return map;
}

// Reconstruct an ordered view from changed rows and the server's current ID
// order. A missing ID means the stream did not start with a full view.
export function applyRows<T extends RowTuple>(previous: T[], changes: T[], order: number[]): T[] {
  const known = canonicalOrders.get(previous);
  if (known && (known === order || (order.length === known.length && order.every((id, i) => id === known[i])))) {
    if (!changes.length) return previous;
    const changed = new Map<number, T>();
    for (let i = 0; i < changes.length; i++) changed.set(changes[i][0], changes[i]);
    const next = previous.slice();
    for (let i = 0; i < next.length; i++) {
      const replacement = changed.get(next[i][0]);
      if (replacement !== undefined) next[i] = replacement;
    }
    canonicalOrders.set(next, order);
    const prevMap = rowIndices.get(previous) as ReadonlyMap<number, T> | undefined;
    if (prevMap) rowIndices.set(next, patchRowIndex(prevMap, changed));
    return next;
  }
  let baseMap = rowIndices.get(previous);
  if (!baseMap) {
    const built = new Map<number, RowTuple>();
    for (let i = 0; i < previous.length; i++) built.set(previous[i][0], previous[i]);
    if (previous.length >= 64) rowIndices.set(previous, built);
    baseMap = built;
  }
  let changesMap: Map<number, T> | undefined;
  if (changes.length) {
    changesMap = new Map<number, T>();
    for (let i = 0; i < changes.length; i++) changesMap.set(changes[i][0], changes[i]);
  }
  const next = new Array<T>(order.length);
  const trackIndex = order.length >= 64;
  const nextMap = trackIndex ? new Map<number, RowTuple>() : undefined;
  let identical = order.length === previous.length;
  for (let i = 0; i < order.length; i++) {
    const id = order[i];
    const row = (changesMap?.get(id) ?? baseMap.get(id)) as T | undefined;
    if (!row) throw new Error(`view delta references unknown object ${id}`);
    next[i] = row;
    if (nextMap) nextMap.set(id, row);
    if (identical && row !== previous[i]) identical = false;
  }
  if (identical) {
    canonicalOrders.set(previous, order);
    if (nextMap) rowIndices.set(previous, nextMap);
    return previous;
  }
  canonicalOrders.set(next, order);
  if (nextMap) rowIndices.set(next, nextMap);
  return next;
}

export function applyPoses(atoms: Atom[], poses: PoseDelta[] | undefined): Atom[] {
  if (!poses?.length) return atoms;
  const prevMap = rowIndices.get(atoms) as ReadonlyMap<number, Atom> | undefined;
  const byId = new Map<number, PoseDelta>();
  let anyMatch = !prevMap;
  for (let i = 0; i < poses.length; i++) {
    const p = poses[i];
    byId.set(p[0], p);
    if (!anyMatch && prevMap!.has(p[0])) anyMatch = true;
  }
  if (!anyMatch) return atoms;
  let next: Atom[] | undefined;
  const updates = prevMap ? new Map<number, Atom>() : undefined;
  for (let i = 0; i < atoms.length; i++) {
    const row = atoms[i];
    const p = byId.get(row[0]);
    if (!p) continue;
    if (!next) next = atoms.slice();
    const [, x, y, sx, sy, dir, glide] = p;
    const oldApp = row[5] ?? {};
    const oldStep = oldApp.step ?? [0, 0];
    const basePx = (oldApp.x ?? 0) - oldStep[0];
    const basePy = (oldApp.y ?? 0) - oldStep[1];
    const { step: _step, x: _x, y: _y, ...rest } = oldApp;
    const app: App = { ...rest, d: dir };
    if (sx || sy) app.step = [sx, sy];
    if (basePx + sx) app.x = basePx + sx;
    if (basePy + sy) app.y = basePy + sy;
    const updated: Atom = [row[0], x, y, row[3], row[4], app];
    if (row.length > 7) {
      updated[6] = glide;
      for (let j = 7; j < row.length; j++) (updated as unknown[])[j] = (row as unknown[])[j];
    } else if (glide !== 0) {
      updated[6] = glide;
    }
    next[i] = updated;
    if (updates) updates.set(updated[0], updated);
  }
  if (!next) return atoms;
  const known = canonicalOrders.get(atoms);
  if (known) canonicalOrders.set(next, known);
  if (prevMap && updates) rowIndices.set(next, patchRowIndex(prevMap, updates));
  return next;
}
