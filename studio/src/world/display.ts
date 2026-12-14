import type { Plan, Tile } from "./model";
import type { DisplayTile } from "./scene";

export const modes = [
  "structureView",
  "allView",
  "terrainView",
  "serviceView",
  "areaView",
  "routeView",
] as const;
export type DisplayMode = typeof modes[number];

// A local visibility hint only. A pipe or cable remains part of the tile
// for inspection, copy, undo, DM simulation, collision checks and export.
export function service(path: string) {
  if (/\/(?:cable|wire|wiring)(?:\/|$)/.test(path)) return "wire";
  if (/\/(?:pipe|pipes|disposalpipe|disposal_pipe|disposal_pipes)(?:\/|$)/.test(path)) return "pipe";
  return undefined;
}

export function areaColor(path: string) {
  let hue = 2166136261;
  for (let i = 0; i < path.length; i++) hue = Math.imul(hue ^ path.charCodeAt(i), 16777619);
  return "hsla(" + ((hue >>> 0) % 360) + ",80%,60%,.57)";
}

export function displayTile(plan: Plan, tile: Tile, mode: DisplayMode): DisplayTile {
  const tint = mode === "areaView" ? areaColor(plan.path(tile, "area")) : undefined;
  const overlays = plan.objects(tile).map((item) => {
    if (mode === "terrainView") return "hidden";
    const path = plan.object(tile, item).path;
    const kind = service(path);
    if (mode === "serviceView") return kind ?? "hidden";
    if (mode === "allView") return "visible";
    if (kind || /^\/obj\/effect\/(?:mapping_helpers|abstract|spawner|trigger)(?:\/|$)/.test(path)) {
      return "hidden";
    }
    return "visible";
  });
  return { tint, overlays };
}

// Reuse entries for unchanged tiles. Replacing the source or the display
// mode creates a new cache. Neither the dictionary nor the draft is mutated.
export function display(plan: Plan, mode: DisplayMode) {
  const cache = new WeakMap<Tile, DisplayTile>();
  return {
    mode,
    at(i: number) {
      const tile = plan.tiles[i];
      if (!tile) return;
      let entry = cache.get(tile);
      if (!entry) {
        entry = displayTile(plan, tile, mode);
        cache.set(tile, entry);
      }
      return entry;
    },
  };
}
