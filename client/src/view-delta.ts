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

const canonicalOrders = new WeakMap<object, readonly number[]>();
const rowIndices = new WeakMap<readonly [number, ...unknown[]][], Map<number, [number, ...unknown[]]>>();

/** Shared per-array `id -> row` index so delta application, departing-edge
 * pruning, hover hit-testing, and moving-light resolution never rebuild
 * redundant 3,000-entry Maps/Sets on every ghost step. */
export function atomRowMap(atoms: readonly Atom[]): ReadonlyMap<number, Atom> {
  let map = rowIndices.get(atoms) as Map<number, Atom> | undefined;
  if (!map) {
    map = new Map<number, Atom>();
    for (let i = 0; i < atoms.length; i++) map.set(atoms[i][0], atoms[i]);
    rowIndices.set(atoms, map);
  }
  return map;
}

// Reconstruct an ordered view from changed rows and the server's current ID
// order. A missing ID means the stream did not start with a full view.
export function applyRows<T extends [number, ...unknown[]]>(previous: T[], changes: T[], order: number[]): T[] {
  const known = canonicalOrders.get(previous);
  if (known && (known === order || (order.length === known.length && order.every((id, i) => id === known[i])))) {
    if (!changes.length) return previous;
    const changed = new Map<number, T>();
    for (const row of changes) changed.set(row[0], row);
    const next = previous.map(row => changed.get(row[0]) ?? row);
    canonicalOrders.set(next, order);
    const prevMap = rowIndices.get(previous);
    if (prevMap) {
      const nextMap = new Map(prevMap);
      for (const [id, row] of changed) nextMap.set(id, row);
      rowIndices.set(next, nextMap);
    }
    return next;
  }
  const prevMap = rowIndices.get(previous);
  const rows = prevMap ? new Map(prevMap) : new Map<number, [number, ...unknown[]]>();
  if (!prevMap) {
    for (let i = 0; i < previous.length; i++) rows.set(previous[i][0], previous[i]);
  }
  for (let i = 0; i < changes.length; i++) rows.set(changes[i][0], changes[i]);
  const next = new Array<T>(order.length);
  const trackIndex = order.length >= 64;
  const nextMap = trackIndex ? new Map<number, [number, ...unknown[]]>() : undefined;
  let identical = order.length === previous.length;
  for (let i = 0; i < order.length; i++) {
    const id = order[i];
    const row = rows.get(id) as T | undefined;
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
  const byId = new Map<number, PoseDelta>();
  for (const p of poses) byId.set(p[0], p);
  let changed = false;
  const prevMap = rowIndices.get(atoms);
  const nextMap = prevMap ? new Map(prevMap) : undefined;
  const next = atoms.map((row) => {
    const p = byId.get(row[0]);
    if (!p) return row;
    changed = true;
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
      for (let i = 7; i < row.length; i++) (updated as unknown[])[i] = (row as unknown[])[i];
    } else if (glide !== 0) {
      updated[6] = glide;
    }
    if (nextMap) nextMap.set(updated[0], updated);
    return updated;
  });
  if (!changed) return atoms;
  const known = canonicalOrders.get(atoms);
  if (known) canonicalOrders.set(next, known);
  if (nextMap) rowIndices.set(next, nextMap);
  return next;
}
