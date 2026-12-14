import { type Plan, pos, type Tile } from "./model";
import type { Pos } from "./scene";

export type ChangePoint = Pos & { index: number; layers: string[]; rotation?: [number, number] };
type Baseline = readonly (Tile | null)[];
const opened = new WeakMap<Plan, Baseline>();

// Tiles are replaced rather than mutated. A shallow snapshot survives tool and
// language changes. A restored DMM draft must still compare to its source keys.
export function baseline(plan: Plan): Baseline {
  const prior = opened.get(plan);
  if (prior) return prior;
  const byKey = new Map<string, Tile>();
  const tiles = plan.source
    ? plan.source.keys.map((key) => {
      if (key === null) return null;
      if (!byKey.has(key)) byKey.set(key, { key });
      return byKey.get(key)!;
    })
    : plan.tiles.slice();
  opened.set(plan, tiles);
  return tiles;
}

// Per-layer comparisons omit the position of /obj relative to other kinds.
// Mirror DMM Edit::apply only for otherwise equal stacks. A retained object
// stays in its original slot unless the source indices were reordered.
function order(plan: Plan, tile: Tile) {
  const stack = plan.original(tile).map((p, i) => p.kind === "obj" ? i : p.kind);
  if (tile.turf && !stack.includes("turf")) {
    const area = stack.indexOf("area");
    stack.splice(area < 0 ? stack.length : area, 0, "turf");
  }
  if (tile.area && !stack.includes("area")) stack.push("area");
  if (!tile.objects) return stack.map(p => typeof p === "number" ? "obj" : p).join(",");
  const refs = tile.objects.flatMap(item => "source_index" in item ? [item.source_index] : []);
  const anchored = refs.every((i, j) => !j || i > refs[j - 1]);
  const kept = new Set(refs), result: string[] = [];
  let slot = -1, next = 0;
  for (const kind of stack) {
    if (typeof kind === "string") {
      result.push(kind);
      continue;
    }
    if (!anchored || kept.has(kind)) {
      while (next < tile.objects.length) {
        const item = tile.objects[next++];
        result.push("obj");
        if (!anchored || "source_index" in item) break;
      }
    }
    slot = result.length;
  }
  if (slot < 0) slot = result.findIndex(p => p === "turf" || p === "area");
  result.splice(slot < 0 ? result.length : slot, 0, ...tile.objects.slice(next).map(() => "obj"));
  return result.join(",");
}

// Compare the effective layers, not history length, dirty state or appearance.
// Several DM paths share a sprite, while distinct dictionary keys can be identical.
export function changes(plan: Plan, before: Baseline) {
  const points: ChangePoint[] = [];
  let left = Infinity, bottom = Infinity, right = 0, top = 0;
  const describe = (tile: Tile) => {
    const source = plan.original(tile);
    const layer = (kind: "turf" | "area") => {
      const parts = source.filter(p => p.kind === kind).map(p => [p.path, p.vars]);
      if (tile[kind] && tile[kind] !== parts[0]?.[0]) parts[0] = [tile[kind], []];
      return JSON.stringify(parts);
    };
    const directions: number[] = [];
    const items = plan.objects(tile).map(item => {
      const obj = plan.object(tile, item);
      // An absent dir inherits the type's direction. Never substitute the
      // approximate south-facing preview when comparing what will be saved.
      const dir = item.dir?.toString() ?? obj.vars.find(v => v.key === "dir")?.value;
      directions.push(Number(dir));
      return [obj.path, dir, obj.vars.filter(v => v.key !== "dir")];
    });
    const other = source.filter(p => !["area", "turf", "obj"].includes(p.kind));
    return {
      terrain: layer("turf"), area: layer("area"), fixtures: JSON.stringify(items),
      otherLayer: JSON.stringify(other), directions,
    };
  };
  const parts = ["terrain", "fixtures", "area", "otherLayer"] as const;
  const cache = new WeakMap<Tile, ReturnType<typeof describe>>();
  const read = (tile: Tile) => {
    if (!cache.has(tile)) cache.set(tile, describe(tile));
    return cache.get(tile)!;
  };
  for (let i = 0; i < before.length; i++) {
    const old = before[i], now = plan.tiles[i];
    if (!old || !now || old === now) continue;
    if (old.key && old.key === now.key && !now.area && !now.turf && !now.objects) continue;
    const a = read(old), b = read(now);
    const layers = parts.filter(key => a[key] !== b[key]);
    if (!layers.length && order(plan, old) !== order(plan, now)) layers.push("otherLayer");
    if (!layers.length) continue;
    const change: ChangePoint = { index: i, ...pos(i, plan.width), layers };
    if (layers.includes("fixtures") && a.directions.length === b.directions.length) {
      const j = a.directions.findIndex((d, n) =>
        Number.isFinite(d) && Number.isFinite(b.directions[n]) && d !== b.directions[n]
      );
      if (j >= 0) change.rotation = [a.directions[j], b.directions[j]];
    }
    points.push(change);
    left = Math.min(left, change.x);
    bottom = Math.min(bottom, change.y);
    right = Math.max(right, change.x);
    top = Math.max(top, change.y);
  }
  const bounds = points.length ? {
    from: plan.absolute({ x: left, y: bottom }),
    to: plan.absolute({ x: right, y: top }),
  } : undefined;
  return { points, bounds };
}
