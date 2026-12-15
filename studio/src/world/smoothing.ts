import { resolveTypeMeta } from "./atlas";
import { getBuiltinSmoothingMeta } from "./builtin-sprites";
import type { MapRenderSource, PrefabDto, ProjectIndexV2, TypeMeta } from "./project-types";

export const SMOOTH_BITMASK = 1;
export const SMOOTH_DIAGONAL_CORNERS = 2;
export const SMOOTH_BORDER = 4;
export const SMOOTH_OBJ = 8;
export const SMOOTH_CORNERS = 16;

export const BIT_N = 1;
export const BIT_S = 2;
export const BIT_E = 4;
export const BIT_W = 8;
export const BIT_NE = 16;
export const BIT_NW = 32;
export const BIT_SE = 64;
export const BIT_SW = 128;

export interface SmoothOverlay {
  state: string;
  dir: number;
  dx?: number;
  dy?: number;
}

const RE_SMOOTHABLE_PATH =
  /\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i;
const RE_BITMASK_SUFFIX = /^(.+)-(\d+)$/;
const RE_WALL_PATH = /^\/turf\/closed\/wall(\/|$)/i;
const RE_WALL_NEIGHBOR_OBJ =
  /^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;

function resolveSmoothMeta(
  index: ProjectIndexV2 | undefined,
  path: string,
): TypeMeta | undefined {
  const meta = resolveTypeMeta(index, path);
  if (meta) return meta;
  if (!index || index.type_count === 0) {
    return getBuiltinSmoothingMeta(path) as TypeMeta | undefined;
  }
  return undefined;
}

function readStringVar(prefab: PrefabDto, key: string): string | undefined {
  if (!prefab.vars?.length) return undefined;
  for (let i = prefab.vars.length - 1; i >= 0; i--) {
    const v = prefab.vars[i];
    if (v.key === key) {
      const s = v.value.trim();
      if (!s || s === "null") return "";
      if (s.length >= 2 && ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'")))) {
        return s.slice(1, -1);
      }
      return s;
    }
  }
  return undefined;
}

function readNumericVar(prefab: PrefabDto, key: string): number | undefined {
  if (!prefab.vars?.length) return undefined;
  for (let i = prefab.vars.length - 1; i >= 0; i--) {
    const v = prefab.vars[i];
    if (v.key === key) {
      const n = Number(v.value.trim());
      return Number.isFinite(n) ? n : undefined;
    }
  }
  return undefined;
}

function effectiveSmoothingFlags(prefab: PrefabDto, meta: TypeMeta | undefined): number {
  const varFlags = readNumericVar(prefab, "smoothing_flags");
  if (varFlags !== undefined) return varFlags | 0;
  if (meta?.smoothing_flags) return meta.smoothing_flags | 0;

  // Legacy TG/Bay `smooth` var support (SMOOTH_TRUE=1, SMOOTH_MORE=2, SMOOTH_DIAGONAL=4, SMOOTH_BORDER=8)
  const legacySmooth = readNumericVar(prefab, "smooth");
  if (legacySmooth && legacySmooth > 0) {
    let mapped = SMOOTH_BITMASK;
    if (legacySmooth & 4) mapped |= SMOOTH_DIAGONAL_CORNERS;
    if (legacySmooth & 8) mapped |= SMOOTH_BORDER;
    return mapped;
  }

  // Infer bitmask smoothing when icon_state follows `<base>-0` convention on smoothable types
  const iconState = readStringVar(prefab, "icon_state") ?? meta?.icon_state ?? "";
  if (meta?.base_icon_state && iconState === `${meta.base_icon_state}-0`) {
    return SMOOTH_BITMASK;
  }
  if (iconState.endsWith("-0") && RE_SMOOTHABLE_PATH.test(prefab.path || "")) {
    return SMOOTH_BITMASK;
  }

  return 0;
}

function resolveBaseIconState(prefab: PrefabDto, meta: TypeMeta | undefined): string {
  const baseOverride = readStringVar(prefab, "base_icon_state");
  if (baseOverride) return baseOverride;
  if (meta?.base_icon_state) return meta.base_icon_state;

  const state = readStringVar(prefab, "icon_state") ?? meta?.icon_state ?? "";
  if (!state) return "";
  const m = RE_BITMASK_SUFFIX.exec(state);
  if (m) return m[1];
  return state;
}

function smoothBasePrefix(path: string): string {
  const clean = path.startsWith("/") ? path.slice(1) : path;
  const parts = clean.split("/");
  if (parts.length >= 4 && parts[0] === "turf" && parts[1] === "open" && parts[2] === "floor") {
    return "/" + parts.slice(0, 4).join("/");
  }
  return "/" + parts.slice(0, Math.min(3, parts.length)).join("/");
}

function matchesGroupOrPath(
  targets: readonly string[],
  neighbor: PrefabDto,
  nbMeta: TypeMeta | undefined,
): boolean {
  const nbGroups = nbMeta?.smoothing_groups;
  const nbPath = neighbor.path || "";
  for (let i = 0; i < targets.length; i++) {
    const t = targets[i];
    if (!t) continue;
    if (nbGroups && nbGroups.length > 0 && nbGroups.includes(t)) {
      return true;
    }
    if (t.charCodeAt(0) === 47 /* '/' */) {
      if (nbPath === t || nbPath.startsWith(t + "/")) {
        return true;
      }
    }
  }
  return false;
}

function canSmoothWith(
  self: PrefabDto,
  selfMeta: TypeMeta | undefined,
  selfPrefix: string,
  selfIsWall: boolean,
  flags: number,
  neighbor: PrefabDto,
  nbMeta: TypeMeta | undefined,
): boolean {
  if (neighbor.kind === "area" || neighbor.path.startsWith("/area")) return false;

  const canList = selfMeta?.can_smooth_with;
  const selfGroups = selfMeta?.smoothing_groups;

  if (canList && canList.length > 0) {
    if (matchesGroupOrPath(canList, neighbor, nbMeta)) return true;
    // If neighbor lacks metadata (unindexed), fall back to same exact type path
    if (!nbMeta && neighbor.path === self.path) return true;
    return false;
  }

  if (selfGroups && selfGroups.length > 0) {
    const nbGroups = nbMeta?.smoothing_groups;
    if (nbGroups && nbGroups.length > 0) {
      for (let i = 0; i < selfGroups.length; i++) {
        if (nbGroups.includes(selfGroups[i])) return true;
      }
      return false;
    }
    if (nbMeta) return false;
  }

  // Fallback when no smoothing groups are defined: match by base type prefix
  if (neighbor.path === self.path) return true;
  if (neighbor.kind === self.kind && smoothBasePrefix(neighbor.path) === selfPrefix) {
    return true;
  }
  if ((flags & SMOOTH_OBJ) !== 0 && smoothBasePrefix(neighbor.path) === selfPrefix) {
    return true;
  }
  if (selfIsWall && RE_WALL_NEIGHBOR_OBJ.test(neighbor.path)) {
    return true;
  }

  return false;
}

export function computeNeighborBitmask(
  source: MapRenderSource,
  x: number,
  y: number,
  prefab: PrefabDto,
  meta: TypeMeta | undefined,
  flags: number,
  index: ProjectIndexV2 | undefined,
): number {
  const borderConnects = (flags & SMOOTH_BORDER) !== 0;
  const selfPrefix = smoothBasePrefix(prefab.path || "");
  const selfIsWall = RE_WALL_PATH.test(prefab.path || "");

  const hasNeighbor = (nx: number, ny: number): boolean => {
    if (nx < 1 || nx > source.width || ny < 1 || ny > source.height) {
      return borderConnects;
    }
    const stack = source.getStack(nx, ny);
    if (!stack || stack.length === 0) return false;
    for (let i = 0; i < stack.length; i++) {
      const nb = stack[i];
      if (nb.kind === "area") continue;
      const nbMeta = resolveSmoothMeta(index, nb.path);
      if (canSmoothWith(prefab, meta, selfPrefix, selfIsWall, flags, nb, nbMeta)) {
        return true;
      }
    }
    return false;
  };

  // BYOND/DMM coordinates: Y increases going North, X increases going East
  const n = hasNeighbor(x, y + 1);
  const s = hasNeighbor(x, y - 1);
  const e = hasNeighbor(x + 1, y);
  const w = hasNeighbor(x - 1, y);

  let mask = (n ? BIT_N : 0) | (s ? BIT_S : 0) | (e ? BIT_E : 0) | (w ? BIT_W : 0);

  // Diagonal bits are only set when BOTH adjacent cardinals are connected
  if (n && e && hasNeighbor(x + 1, y + 1)) mask |= BIT_NE;
  if (n && w && hasNeighbor(x - 1, y + 1)) mask |= BIT_NW;
  if (s && e && hasNeighbor(x + 1, y - 1)) mask |= BIT_SE;
  if (s && w && hasNeighbor(x - 1, y - 1)) mask |= BIT_SW;

  return mask;
}

function buildCornerOverlays(mask: number): SmoothOverlay[] {
  const n = (mask & BIT_N) !== 0;
  const s = (mask & BIT_S) !== 0;
  const e = (mask & BIT_E) !== 0;
  const w = (mask & BIT_W) !== 0;
  const ne = (mask & BIT_NE) !== 0;
  const nw = (mask & BIT_NW) !== 0;
  const se = (mask & BIT_SE) !== 0;
  const sw = (mask & BIT_SW) !== 0;

  const q1 = n && w ? (nw ? "1-f" : "1-nw") : n ? "1-n" : w ? "1-w" : "1-i";
  const q2 = n && e ? (ne ? "2-f" : "2-ne") : n ? "2-n" : e ? "2-e" : "2-i";
  const q3 = s && w ? (sw ? "3-f" : "3-sw") : s ? "3-s" : w ? "3-w" : "3-i";
  const q4 = s && e ? (se ? "4-f" : "4-se") : s ? "4-s" : e ? "4-e" : "4-i";

  return [
    { state: q1, dir: 2 },
    { state: q2, dir: 2 },
    { state: q3, dir: 2 },
    { state: q4, dir: 2 },
  ];
}

export function resolveSmoothing(
  source: MapRenderSource,
  x: number,
  y: number,
  prefab: PrefabDto,
  index: ProjectIndexV2 | undefined,
): SmoothOverlay[] | undefined {
  if (prefab.kind === "area" || prefab.kind === "mob") return undefined;

  const meta = resolveSmoothMeta(index, prefab.path);
  const flags = effectiveSmoothingFlags(prefab, meta);
  if (flags === 0) return undefined;

  const mask = computeNeighborBitmask(source, x, y, prefab, meta, flags, index);

  // Corner-based 4-quadrant smoothing (classic TG / Bay / Paradise)
  if ((flags & SMOOTH_CORNERS) !== 0 && (flags & SMOOTH_BITMASK) === 0) {
    return buildCornerOverlays(mask);
  }

  // Bitmask smoothing (modern TGstation / NovaSector): `<base>-<mask>`
  const base = resolveBaseIconState(prefab, meta);
  if (!base) return undefined;

  return [{ state: `${base}-${mask}`, dir: 2 }];
}
