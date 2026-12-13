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

function expandOrder(previous: number[], runs: (number | [number, number])[] | null | undefined, legacy: number[]): number[] {
  if (runs === undefined) return legacy;
  if (runs === null) return previous;
  const next: number[] = [];
  for (const part of runs) {
    if (typeof part === 'number') {
      next.push(part);
    } else {
      const [start, length] = part;
      if (!Number.isInteger(start) || !Number.isInteger(length) || start < 0 || length <= 0 || start + length > previous.length) {
        throw new Error('Invalid view order range');
      }
      for (let i = start; i < start + length; i++) next.push(previous[i]);
    }
  }
  return next;
}

const canonicalOrders = new WeakMap<object, readonly number[]>();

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
    return next;
  }
  const rows = new Map<number, T>();
  for (const row of previous) rows.set(row[0], row);
  for (const row of changes) rows.set(row[0], row);
  const next = order.map((id) => {
    const row = rows.get(id);
    if (!row) throw new Error(`view delta references unknown object ${id}`);
    return row;
  });
  if (next.length === previous.length && next.every((row, i) => row === previous[i])) {
    canonicalOrders.set(previous, order);
    return previous;
  }
  canonicalOrders.set(next, order);
  return next;
}

export function applyPoses(atoms: Atom[], poses: PoseDelta[] | undefined): Atom[] {
  if (!poses?.length) return atoms;
  const byId = new Map<number, PoseDelta>();
  for (const p of poses) byId.set(p[0], p);
  let changed = false;
  const next = atoms.map((row) => {
    const p = byId.get(row[0]);
    if (!p) return row;
    changed = true;
    const [, x, y, sx, sy, dir, glide] = p;
    const oldApp = row[5] ?? {};
    const oldStep = oldApp.step ?? [0, 0];
    const basePx = (oldApp.x ?? 0) - oldStep[0];
    const basePy = (oldApp.y ?? 0) - oldStep[1];
    const app: App = { ...oldApp, d: dir };
    if (sx !== 0 || sy !== 0) app.step = [sx, sy];
    else delete app.step;
    const nx = basePx + sx;
    if (nx !== 0) app.x = nx;
    else delete app.x;
    const ny = basePy + sy;
    if (ny !== 0) app.y = ny;
    else delete app.y;
    const updated: Atom = [row[0], x, y, row[3], row[4], app];
    if (row.length > 7) {
      updated[6] = glide !== 0 ? glide : (row[6] ?? 0);
      for (let i = 7; i < row.length; i++) (updated as unknown[])[i] = (row as unknown[])[i];
    } else if (glide !== 0) {
      updated[6] = glide;
    }
    return updated;
  });
  if (!changed) return atoms;
  const known = canonicalOrders.get(atoms);
  if (known) canonicalOrders.set(next, known);
  return next;
}
