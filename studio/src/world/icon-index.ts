import type { Sheet } from "../types";
import { BYOND_DIRS_8, dmiSlotRect } from "../pixel-core";
import { type Plan, type Prefab, type Tile, validPath } from "./model";

export const indexBytes = 16 * 1024 * 1024;
export type Frame = { file: string; state: string; dir: number };
export type IconIndex = ReadonlyMap<string, Frame>;
export type Appearance<T> = { ground: T | undefined; props: (T | undefined)[] };
const dirs: readonly number[] = BYOND_DIRS_8;

// Neither an imported type name nor an icon filename is a URL. Even valid
// paths go through the authenticated, workspace-scoped DMI reader.
export const iconFile = (file: unknown): file is string =>
  typeof file === "string" && file.length <= 512 && /\.dmi$/i.test(file) &&
  !/[\0-\x1f\x7f\\:%?#]/.test(file) &&
  file.split("/").every((s) => !!s && s !== "." && s !== ".." && s === s.trim());
const iconState = (state: unknown): state is string =>
  typeof state === "string" && state.length <= 256 && !/[\0-\x1f\x7f]/.test(state);

export function parseIcons(raw: string): IconIndex {
  if (raw.length > indexBytes) throw Error("badIcons");
  const data = JSON.parse(raw);
  if (
    data?.format !== "dmrun-atelier-icons-v1" || !Array.isArray(data.types) ||
    !data.types.length || data.types.length > 100000
  ) throw Error("badIcons");
  const types = new Map<string, Frame>();
  for (const row of data.types) {
    if (!Array.isArray(row) || row.length !== 4) throw Error("badIcons");
    const [path, file, state, dir] = row;
    if (
      typeof path !== "string" || !(validPath(path, "obj") || validPath(path, "turf")) ||
      !iconFile(file) || !iconState(state) || !dirs.includes(dir) || types.has(path)
    ) throw Error("badIcons");
    types.set(path, { file, state, dir });
  }
  return types;
}

// DMM literals take precedence over static defaults. Never evaluate a
// variable expression or guess another state when a literal is missing.
export function appearance(
  types: IconIndex,
  path: string,
  vars: Prefab["vars"] = [],
  paintedDir?: number,
): Frame | undefined {
  const defaults = types.get(path);
  let file = defaults?.file, state = defaults?.state, dir = defaults?.dir ?? 2;
  for (const v of vars) {
    const raw = v.value.trim();
    if (v.key === "icon") {
      const match = /^'([^']+)'$/.exec(raw);
      if (!match) return;
      file = match[1];
    } else if (v.key === "icon_state") {
      const match = /^"([^"\\\[\]]*)"$/.exec(raw);
      if (!match) return;
      state = match[1];
    } else if (v.key === "dir") {
      dir = /^\d+$/.test(raw) ? Number(raw) : 0;
    }
  }
  dir = paintedDir ?? dir;
  if (!iconFile(file) || !iconState(state) || !dirs.includes(dir)) return;
  return { file, state, dir };
}

export function tileAppearance(plan: Plan, tile: Tile, types: IconIndex): Appearance<Frame> {
  const source = plan.original(tile);
  const turf = tile.turf === undefined ? source.find((p) => p.kind === "turf") : undefined;
  return {
    ground: appearance(types, plan.path(tile, "turf"), turf?.vars),
    props: plan.objects(tile).map((o) => {
      const obj = plan.object(tile, o);
      return appearance(types, obj.path, obj.vars, o.dir);
    }),
  };
}

// Only a square, stationary first frame is a meaningful one-tile preview.
// Offsets, animation, planes, runtime color and overlays belong to the game.
export function frameRect(sheet: Sheet, frame: Frame) {
  const state = sheet.states.find((s) => s.name === frame.state && !s.movement);
  if (!state || ![1, 4, 8].includes(state.dirs) || state.frames < 1) return;
  const dir = dirs.indexOf(frame.dir);
  const slot = state.first_slot + (dir >= 0 && dir < state.dirs ? dir : 0);
  if (!Number.isSafeInteger(slot) || slot < 0 || slot >= sheet.cols * sheet.rows) return;
  return dmiSlotRect(slot, sheet.cols, sheet.width, sheet.height);
}
