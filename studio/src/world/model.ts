import { type Cell, type Facing, type Ground, grounds, type Kind, type Pos, type Prop, props } from "./scene";

export type Crop = Pos & { z: number; width: number; height: number; path: string };
export type Prefab = { kind: string; path: string; vars: { key: string; value: string }[] };
export type Source = Crop & {
  sha256: string;
  keys: (string | null)[];
  dictionary: Record<string, Prefab[]>;
};
export type Item = { path: string; dir?: number } | { source_index: number; dir?: number };
export type Layer = "turf" | "obj" | "area";
// Omitted layers retain the original definitions, including unrecognized vars,
// /mob and custom layers. Null is an unpopulated coordinate, never painted.
export type Tile = { key?: string; turf?: string; area?: string; objects?: readonly Item[] };
export type Brush = {
  layer: Layer;
  path: string;
  dir: Facing;
  tool: "paint" | "erase" | "stamp";
  stamp?: Tile;
};
type Destination = [number, number, number];
export type TileEdit = Tile & Pos & { z: number; repeat?: Destination[] };
type Change = { i: number; before: Tile; after: Tile };
export const ground = (k: Kind): k is Ground => (grounds as readonly string[]).includes(k);
export const ownPath = (k: Kind) => (ground(k) ? "/turf/" : "/obj/") + "atelier/" + k;
export const validPath = (path: string, layer: Layer) =>
  path.length <= 512 &&
  path.split("/")[1] === layer && /^(?:\/[A-Za-z_]\w{0,127})+$/.test(path);
export const turn = (d: Facing): Facing => ({ 1: 4, 4: 2, 2: 8, 8: 1 } as const)[d];
export const cardinal = (d: number): Facing => [1, 2, 4, 8].includes(d) ? d as Facing : 2;
const facing = (p: Prefab) => Number(p.vars.find((v) => v.key === "dir")?.value ?? 2);
const clamp = (n: number, max: number) => Math.max(1, Math.min(max, n));
export function near(path: string, x: number, y: number, z: number, w: number, h: number): Crop {
  const width = Math.min(w, 35), height = Math.min(h, 23);
  return {
    path,
    z,
    width,
    height,
    x: clamp(x - Math.floor(width / 2), w - width + 1),
    y: clamp(y - Math.floor(height / 2), h - height + 1),
  };
}

// Approximate visuals for unknown station types never replace their raw paths.
export function material(path: string): Ground {
  if (path.includes("/space")) return "space";
  if (/window|glass/.test(path)) return "window";
  if (/wall|closed|rock/.test(path)) return "wall";
  if (/water|pool|liquid|river/.test(path)) return "water";
  if (/grate|catwalk|lattice/.test(path)) return "grate";
  if (/plate|plating/.test(path)) return "plate";
  return "floor";
}
export function fixture(path: string): Prop {
  // Match type segments. A spawner, a tablet or a portable device must
  // never silently become a spawn point or obstruct a corridor as a table.
  if (/\/(?:spawn|spawn_point|landmark\/start)(?:\/|$)/.test(path)) return "spawn";
  if (/^\/obj\/effect\/(?:spawner|mapping_helpers)(?:\/|$)/.test(path)) return "unknown";
  if (/(?:\/|_)(?:door|airlock|poddoor|firelock)(?:\/|_|$)/.test(path)) return "door";
  if (/(?:\/|_)(?:light|lamp)(?:\/|_|$)/.test(path)) return "lamp";
  if (/(?:\/|_)(?:crate|closet|locker)(?:\/|_|$)/.test(path)) return "crate";
  if (/(?:\/|_)(?:console|computer|terminal)(?:\/|_|$)/.test(path)) return "console";
  if (/(?:\/|_)(?:tree|flora|plant)(?:\/|_|$)/.test(path)) return "plant";
  if (/(?:\/|_)(?:chair|stool|sofa)(?:\/|_|$)/.test(path)) return "chair";
  if (/(?:\/|_)(?:table|desk)(?:\/|_|$)/.test(path)) return "table";
  return "unknown";
}
export const index = (p: Pos, w: number) => (p.y - 1) * w + p.x - 1;
export const pos = (i: number, w: number) => ({ x: i % w + 1, y: Math.floor(i / w) + 1 });
export const blankTile = (k: Ground): Tile => ({ turf: ownPath(k), area: "/area/atelier" });

export class Plan {
  readonly cells: Cell[];
  readonly tiles: (Tile | null)[];
  private undoStack: Change[][] = [];
  private redoStack: Change[][] = [];
  private points = 0;
  private version = 0;
  private saved = 0;
  private previous: number[] = [];
  private future: number[] = [];
  private serial = 0;
  // Cap the grouped wire format before changing the plan or clearing redo.
  // Paths and dictionary keys are ASCII. Allow for the filename, hash, wrappers,
  // object fields and 3 coordinates in 1..4096. No JSON encoding on every frame.
  private sizes = new Map<string, number>();
  private estimated = 16384;
  private signatures = new WeakMap<Tile, string>();
  // Direction edits replace immutable items. Remember the original locally
  // so a playtest can follow an object through rotations and stack changes.
  private origins = new WeakMap<Item, Item>();
  readonly sample: boolean;

  constructor(readonly width: number, readonly height: number, readonly source?: Source, tiles?: Tile[]) {
    if (![width, height].every((n) => Number.isInteger(n) && n > 0 && n <= 128)) {
      throw Error("invalid_size");
    }
    this.sample = !!tiles && !source;
    const n = width * height;
    this.tiles = source
      ? source.keys.map((key) => key === null ? null : { key })
      : tiles ?? Array.from({ length: n }, () => blankTile("floor"));
    if (this.tiles.length !== n) throw Error("invalid_map");
    const initial = new Map<string, Cell>();
    this.cells = this.tiles.map((t) => {
      if (t?.key) {
        if (!initial.has(t.key)) initial.set(t.key, this.view(t));
        return initial.get(t.key)!;
      }
      return this.view(t);
    });
    this.recount();
  }
  private signature(t: Tile) {
    let encoded = this.signatures.get(t);
    if (encoded === undefined) {
      // Layer insertion order reflects brush history, not DMM content. Keep
      // the object stack ordered and the same fields as the grouped wire edit.
      const { key, area, turf, objects } = t;
      encoded = JSON.stringify({ key, area, turf, objects });
      this.signatures.set(t, encoded);
    }
    return encoded;
  }
  private originalAt(i: number, t: Tile) {
    return this.source && t.key === this.source.keys[i] && !t.area && !t.turf && !t.objects;
  }
  private account(i: number, t: Tile, delta: 1 | -1) {
    if (this.originalAt(i, t)) return;
    const key = this.signature(t);
    const n = (this.sizes.get(key) ?? 0) + delta;
    if (!n) this.sizes.delete(key);
    else this.sizes.set(key, n);
    this.estimated += 18 * delta;
    if (n === 0 || n === 1 && delta === 1) this.estimated += (key.length + 52) * delta;
  }
  recount() {
    this.sizes.clear();
    this.estimated = 16384;
    this.tiles.forEach((tile, i) => {
      if (tile) this.account(i, tile, 1);
    });
    if (this.estimated > 4 * 1024 * 1024) throw Error("edit_budget");
  }
  checkStack(t: Tile) {
    const original = this.original(t);
    let size = t.objects?.length ?? 0;
    let hasArea = false, hasTurf = false;
    for (const p of original) {
      if (p.kind === "area") hasArea = true;
      if (p.kind === "turf") hasTurf = true;
      if (p.kind !== "obj" || !t.objects) size++;
    }
    if (!hasArea && t.area) size++;
    if (!hasTurf && t.turf) size++;
    if (size < 1 || size > 256) throw Error("invalid_stack");
  }
  get dirty() {
    return this.saved !== this.version;
  }
  get canUndo() {
    return !!this.undoStack.length;
  }
  get canRedo() {
    return !!this.redoStack.length;
  }
  get revision() {
    return this.version;
  }
  savedAt(revision: number) {
    this.saved = revision;
  }
  contains(p: Pos) {
    return p.x >= 1 && p.x <= this.width && p.y >= 1 && p.y <= this.height;
  }
  absolute(p: Pos) {
    const s = this.source;
    return { x: p.x + (s?.x ?? 1) - 1, y: p.y + (s?.y ?? 1) - 1, z: s?.z ?? 1 };
  }
  original(t: Tile): Prefab[] {
    return this.source?.dictionary[t.key!] ?? [];
  }
  objects(t: Tile): readonly Item[] {
    return t.objects ?? this.original(t).flatMap((p, i) => p.kind === "obj" ? [{ source_index: i }] : []);
  }
  identities(t: Tile | null): readonly object[] {
    if (!t) return [];
    return this.objects(t).map((o) =>
      "source_index" in o ? this.original(t)[o.source_index] : this.origins.get(o) ?? o
    );
  }
  oriented(item: Item, dir: number): Item {
    const updated = { ...item, dir };
    if ("path" in item) this.origins.set(updated, this.origins.get(item) ?? item);
    return updated;
  }
  withObjects(t: Tile, objects: readonly Item[]): Tile {
    // Returning to the exact source stack also restores the untouched DMM
    // dictionary key (no new definition after four turns).
    if (t.key && JSON.stringify(objects) === JSON.stringify(this.objects({ key: t.key }))) {
      const { objects: _, ...base } = t;
      return base;
    }
    return { ...t, objects };
  }
  path(t: Tile, part: "turf" | "area") {
    return t[part] ?? this.original(t).find((p) => p.kind === part)?.path ?? "/" + part;
  }
  object(t: Tile, item: Item) {
    const source = "path" in item ? undefined : this.original(t)[item.source_index];
    return {
      path: "path" in item ? item.path : source!.path,
      dir: item.dir ?? (source ? facing(source) : 2),
      vars: source?.vars ?? [],
    };
  }
  view(t: Tile | null): Cell {
    if (!t) return { ground: "space", props: [] };
    return {
      ground: material(this.path(t, "turf")),
      props: this.objects(t).map((item) => {
        const { path, dir } = this.object(t, item);
        const kind = fixture(path);
        return { kind, dir: cardinal(dir), ...(kind === "console" && { lit: false }) };
      }),
    };
  }
  // Find a native path in the crop before suggesting a portable prototype.
  suggest(kind: Kind) {
    if (!this.source) return ownPath(kind);
    for (const def of Object.values(this.source.dictionary)) {
      for (const item of def) {
        if (
          item.kind === "obj" && fixture(item.path) === kind ||
          item.kind === "turf" && material(item.path) === kind
        ) return item.path;
      }
    }
    return ground(kind) ? "/turf/" + kind : "/obj/" + kind;
  }
  private painted(t: Tile, brush: Brush): Tile {
    if (brush.tool === "stamp" && brush.stamp) return brush.stamp;
    const { layer, path, dir } = brush;
    const erase = brush.tool === "erase";
    if (layer !== "obj") {
      const value = erase ? (layer === "turf" ? this.suggest("space") : "/area") : path;
      if (!validPath(value, layer)) throw Error("invalid_path");
      // path() supplies a preview fallback even when this definition has
      // no such prefab. Painting a root type must explicitly add that layer.
      const original = this.original(t).find(p => p.kind === layer)?.path;
      const target = erase && t.key && !original ? undefined : value;
      if ((t[layer] ?? original) === target) return t;
      const out = { ...t, [layer]: target };
      if (target === original) delete out[layer];
      return out;
    }
    const objects = [...this.objects(t)];
    if (erase) {
      if (!objects.length) return t;
      objects.pop();
    } else {
      if (!validPath(path, "obj")) throw Error("invalid_path");
      const last = objects.at(-1);
      if (last && this.object(t, last).path === path) {
        // The preview's fallback SOUTH does not establish a project's type default.
        const raw = last.dir ?? this.object(t, last).vars.find(v => v.key === "dir")?.value;
        if (Number(raw) === dir) return t;
        objects[objects.length - 1] = this.oriented(last, dir);
      } else {
        if (objects.length >= 256) throw Error("invalid_stack");
        objects.push({ path, dir });
      }
    }
    return this.withObjects(t, objects);
  }
  paint(indices: Iterable<number>, brush: Brush) {
    return this.edit(indices, (t) => this.painted(t, brush));
  }
  edit(indices: Iterable<number>, update: (tile: Tile, i: number) => Tile) {
    const changes: Change[] = [];
    for (const i of new Set(indices)) {
      const before = this.tiles[i];
      if (!before) continue;
      const after = update(before, i);
      if (before !== after && this.signature(before) !== this.signature(after)) {
        this.checkStack(after);
        changes.push({ i, before, after });
      }
    }
    if (!changes.length) return [];
    this.reserve(changes, true);
    this.redoStack = [];
    this.future = [];
    this.undoStack.push(changes);
    this.previous.push(this.version);
    this.version = ++this.serial;
    this.points += changes.length;
    while (this.undoStack.length > 100 || this.points > 100000) {
      this.points -= this.undoStack.shift()!.length;
      this.previous.shift();
    }
    return this.apply(changes, true);
  }
  private reserve(changes: Change[], forward: boolean) {
    const update = (direction: boolean) => {
      for (const { i, before, after } of changes) {
        this.account(i, direction ? before : after, -1);
        this.account(i, direction ? after : before, 1);
      }
    };
    update(forward);
    if (this.estimated > 4 * 1024 * 1024) {
      update(!forward);
      throw Error("edit_budget");
    }
  }
  private apply(changes: Change[], forward: boolean) {
    const views = new Map<string, Cell>();
    for (const { i, before, after } of changes) {
      this.tiles[i] = forward ? after : before;
      const tile = this.tiles[i]!, key = this.signature(tile);
      if (!views.has(key)) views.set(key, this.view(tile));
      this.cells[i] = views.get(key)!;
    }
    return changes.map((c) => c.i);
  }
  history(redo = false) {
    const changes = (redo ? this.redoStack : this.undoStack).pop();
    if (!changes) return [];
    this.reserve(changes, redo);
    (redo ? this.undoStack : this.redoStack).push(changes);
    (redo ? this.previous : this.future).push(this.version);
    this.version = (redo ? this.future : this.previous).pop()!;
    this.points += changes.length * (redo ? 1 : -1);
    return this.apply(changes, redo);
  }
  export() {
    const s = this.source;
    const edits: TileEdit[] = [];
    const grouped = new Map<string, TileEdit>();
    this.tiles.forEach((t, i) => {
      if (!t || this.originalAt(i, t)) return;
      const key = this.signature(t), p = this.absolute(pos(i, this.width));
      const first = grouped.get(key);
      if (first) (first.repeat ??= []).push([p.x, p.y, p.z]);
      else {
        const next: TileEdit = { ...p, ...t };
        edits.push(next);
        grouped.set(key, next);
      }
    });
    return s ? { path: s.path, sha256: s.sha256, edits } : { width: this.width, height: this.height, edits };
  }
  // Flood by the active layer and never traverse a void in a sparse map.
  fill(at: Pos, layer: Layer | "tile") {
    const start = index(at, this.width), first = this.tiles[start];
    if (!first || !this.contains(at)) return [];
    // Compare what the layer stores. Inherited direction is not necessarily
    // SOUTH and a path alone cannot distinguish area names or turf overrides.
    // Intern raw variables once per shared prefab, not once per grid cell.
    const groups = new Map([["[]", 0]]);
    const cache = new WeakMap<Prefab, { group: number; dir?: string }>();
    const attributes = (p?: Prefab): { group: number; dir?: string } => {
      if (!p?.vars.length) return { group: 0 };
      const prior = cache.get(p);
      if (prior) return prior;
      const dir = p.kind === "obj" ? p.vars.find(v => v.key === "dir")?.value : undefined;
      const raw = JSON.stringify(dir === undefined ? p.vars : p.vars.filter(v => v.key !== "dir"));
      const group = groups.get(raw) ?? groups.size;
      groups.set(raw, group);
      const result = { group, dir };
      cache.set(p, result);
      return result;
    };
    const match = (t: Tile) => {
      if (layer === "tile") return this.signature(t);
      const source = this.original(t);
      if (layer === "obj") {
        return JSON.stringify(this.objects(t).map(item => {
          const p = "source_index" in item ? source[item.source_index] : undefined;
          const { group, dir } = attributes(p);
          return ["path" in item ? item.path : p!.path, item.dir?.toString() ?? dir, group];
        }));
      }
      const p = source.find(part => part.kind === layer);
      const path = t[layer] ?? p?.path;
      return JSON.stringify([path, attributes(path === p?.path ? p : undefined).group]);
    };
    const key = match(first), visited = new Set([start]), result: number[] = [];
    for (const i of visited) {
      const t = this.tiles[i];
      if (!t || match(t) !== key) continue;
      result.push(i);
      if (i % this.width > 0) visited.add(i - 1);
      if (i % this.width < this.width - 1) visited.add(i + 1);
      if (i >= this.width) visited.add(i - this.width);
      if (i + this.width < this.tiles.length) visited.add(i + this.width);
    }
    return result;
  }
}

export function stroke(a: Pos, b: Pos, w: number, rect = false) {
  const out: number[] = [];
  const dx = b.x - a.x, dy = b.y - a.y;
  if (rect) {
    for (let y = Math.min(a.y, b.y); y <= Math.max(a.y, b.y); y++) {
      for (let x = Math.min(a.x, b.x); x <= Math.max(a.x, b.x); x++) out.push(index({ x, y }, w));
    }
  } else {
    const n = Math.max(Math.abs(dx), Math.abs(dy), 1);
    if (!dx && !dy) return [index(a, w)];
    for (let k = 0; k <= n; k++) {
      out.push(index({ x: Math.round(a.x + dx * k / n), y: Math.round(a.y + dy * k / n) }, w));
    }
  }
  return out;
}

export function station() {
  const w = 23, h = 15;
  const tiles = Array.from({ length: w * h }, () => blankTile("space"));
  const at = (x: number, y: number) => index({ x, y }, w);
  const lay = (x: number, y: number, k: Ground) => {
    tiles[at(x, y)] = blankTile(k);
  };
  const add = (x: number, y: number, k: Prop, dir: Facing = 2) => {
    const t = tiles[at(x, y)];
    t.objects = [...(t.objects ?? []), { path: ownPath(k), dir }];
  };
  function room(l: number, b: number, r: number, t: number) {
    for (let x = l; x <= r; x++) {
      for (let y = b; y <= t; y++) lay(x, y, x === l || x === r || y === b || y === t ? "wall" : "floor");
    }
  }
  room(2, 4, 9, 12);
  room(8, 2, 16, 14);
  room(15, 4, 22, 12);
  for (const x of [3, 4, 6, 7, 17, 18, 20, 21]) lay(x, 12, "window");
  for (const x of [10, 11, 13, 14]) lay(x, 14, "window");
  for (const x of [4, 5, 6, 18, 19, 20]) lay(x, 4, "window");
  for (const x of [2, 22]) for (const y of [6, 7, 9, 10]) lay(x, y, "window");
  for (let x = 3; x <= 21; x++) lay(x, 8, "grate");
  for (let y = 3; y <= 13; y++) lay(12, y, "plate");
  for (const x of [8, 16]) {
    lay(x, 8, "plate");
    add(x, 8, "door", 4);
  }
  for (const x of [3, 7, 9, 14, 17, 21]) add(x, x === 9 || x === 14 ? 13 : 11, "lamp");
  for (const x of [3, 7, 17, 21]) add(x, 5, "plant");
  for (const x of [4, 5, 6, 18, 19, 20, 10, 11, 13, 14]) add(x, x > 8 && x < 16 ? 12 : 11, "console");
  for (const x of [4, 6, 18, 20, 10, 14]) add(x, x > 8 && x < 16 ? 11 : 10, "chair", 1);
  for (let x = 4; x <= 6; x++) for (let y = 5; y <= 6; y++) lay(x, y, "water");
  for (const [x, y] of [[18, 5], [19, 5], [19, 6], [20, 6], [10, 4], [11, 4]]) add(x, y, "crate");
  for (const x of [10, 11, 13, 14]) add(x, 6, "table");
  for (const x of [10, 14]) add(x, 7, "chair");
  add(12, 8, "spawn");
  for (const x of [9, 15]) add(x, 3, "lamp");
  lay(12, 2, "plate");
  add(12, 2, "door");
  return new Plan(w, h, undefined, tiles);
}
