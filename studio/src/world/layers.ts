import type { LayerCategory, LayerFilterState, PrefabDto, TypeMeta } from "./project-types";

export const ALL_LAYER_CATEGORIES: readonly LayerCategory[] = [
  "area",
  "turf",
  "cables",
  "pipes",
  "disposals",
  "decals",
  "objects",
  "mobs",
  "helpers",
];

export type LayerPresetId = "all" | "structure" | "atmos" | "power" | "areas" | "playview";

const RE_HELPERS =
  /\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i;
const RE_DECALS = /\/(effect\/decal|effect\/turf_decal)(\/|$)/i;
const RE_CABLES = /\/(cable|wire|wiring)(\/|$)/i;
const RE_DISPOSALS = /\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i;
const RE_PIPES = /\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i;
const RE_PIPE_LAYER_PATH = /(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;

function makeVisible(overrides: Partial<Record<LayerCategory, boolean>> = {}): Record<LayerCategory, boolean> {
  return {
    area: true,
    turf: true,
    cables: true,
    pipes: true,
    disposals: true,
    decals: true,
    objects: true,
    mobs: true,
    helpers: false,
    ...overrides,
  };
}

function makeLocked(overrides: Partial<Record<LayerCategory, boolean>> = {}): Record<LayerCategory, boolean> {
  return {
    area: false,
    turf: false,
    cables: false,
    pipes: false,
    disposals: false,
    decals: false,
    objects: false,
    mobs: false,
    helpers: false,
    ...overrides,
  };
}

function makePipeLayers(): Record<1 | 2 | 3 | 4 | 5, boolean> {
  return { 1: true, 2: true, 3: true, 4: true, 5: true };
}

export function defaultLayerFilter(): LayerFilterState {
  return {
    visible: makeVisible(),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: false,
    areaLabels: false,
    includePaths: [],
    excludePaths: [],
  };
}

export const LAYER_PRESETS: Record<LayerPresetId, LayerFilterState> = {
  all: {
    visible: makeVisible({ helpers: true }),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: false,
    areaLabels: false,
    includePaths: [],
    excludePaths: [],
  },
  structure: {
    visible: makeVisible({
      area: false,
      turf: true,
      cables: false,
      pipes: false,
      disposals: false,
      decals: false,
      objects: true,
      mobs: false,
      helpers: false,
    }),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: false,
    areaLabels: false,
    includePaths: [],
    excludePaths: [],
  },
  atmos: {
    visible: makeVisible({
      area: false,
      turf: true,
      cables: false,
      pipes: true,
      disposals: true,
      decals: false,
      objects: false,
      mobs: false,
      helpers: false,
    }),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: false,
    areaLabels: false,
    includePaths: [],
    excludePaths: [],
  },
  power: {
    visible: makeVisible({
      area: false,
      turf: true,
      cables: true,
      pipes: false,
      disposals: false,
      decals: false,
      objects: false,
      mobs: false,
      helpers: false,
    }),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: false,
    areaLabels: false,
    includePaths: [],
    excludePaths: [],
  },
  areas: {
    visible: makeVisible({
      area: true,
      turf: true,
      cables: false,
      pipes: false,
      disposals: false,
      decals: false,
      objects: false,
      mobs: false,
      helpers: false,
    }),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: true,
    areaLabels: true,
    includePaths: [],
    excludePaths: [],
  },
  playview: {
    visible: makeVisible({
      area: false,
      turf: true,
      cables: true,
      pipes: true,
      disposals: true,
      decals: true,
      objects: true,
      mobs: true,
      helpers: false,
    }),
    locked: makeLocked(),
    pipeLayers: makePipeLayers(),
    areaTint: false,
    areaLabels: false,
    includePaths: [],
    excludePaths: [],
  },
};

export function cloneLayerFilter(state: LayerFilterState): LayerFilterState {
  return {
    visible: { ...state.visible },
    locked: { ...state.locked },
    pipeLayers: { ...state.pipeLayers },
    areaTint: state.areaTint,
    areaLabels: state.areaLabels,
    includePaths: [...state.includePaths],
    excludePaths: [...state.excludePaths],
  };
}

export function applyLayerPreset(preset: LayerPresetId, preserveLocks?: LayerFilterState): LayerFilterState {
  const next = cloneLayerFilter(LAYER_PRESETS[preset]);
  if (preserveLocks) next.locked = { ...preserveLocks.locked };
  return next;
}

function parseNumericVar(prefab: PrefabDto, key: string): number | undefined {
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

export function classifyPrefabCategory(prefab: PrefabDto, meta?: TypeMeta): LayerCategory {
  const path = prefab.path || "";
  if (prefab.kind === "area" || path === "/area" || path.startsWith("/area/")) return "area";
  if (prefab.kind === "turf" || path === "/turf" || path.startsWith("/turf/")) return "turf";
  if (prefab.kind === "mob" || path === "/mob" || path.startsWith("/mob/")) return "mobs";

  if (RE_HELPERS.test(path)) return "helpers";
  if (RE_DECALS.test(path)) return "decals";
  if (RE_CABLES.test(path)) return "cables";
  if (RE_DISPOSALS.test(path)) return "disposals";
  if (RE_PIPES.test(path)) return "pipes";

  const invis = parseNumericVar(prefab, "invisibility") ?? meta?.invisibility ?? 0;
  if (invis >= 100) return "helpers";

  return "objects";
}

export function extractPipingLayer(prefab: PrefabDto, meta?: TypeMeta): number | undefined {
  const varVal = parseNumericVar(prefab, "piping_layer");
  if (varVal !== undefined && Number.isInteger(varVal) && varVal >= 1 && varVal <= 5) {
    return varVal;
  }

  const metaVal = meta?.piping_layer;
  if (typeof metaVal === "number" && Number.isInteger(metaVal) && metaVal >= 1 && metaVal <= 5) {
    return metaVal;
  }

  const m = RE_PIPE_LAYER_PATH.exec(prefab.path || "");
  if (m) {
    const parsed = Number(m[1]);
    if (parsed >= 1 && parsed <= 5) return parsed;
  }

  return undefined;
}

export function isPrefabVisible(
  prefab: PrefabDto,
  filter: LayerFilterState,
  meta?: TypeMeta,
): boolean {
  const cat = classifyPrefabCategory(prefab, meta);
  if (!filter.visible[cat]) return false;

  if (cat === "pipes") {
    const pl = extractPipingLayer(prefab, meta);
    if (pl !== undefined && pl >= 1 && pl <= 5) {
      if (filter.pipeLayers[pl as 1 | 2 | 3 | 4 | 5] === false) return false;
    }
  }

  const hasIncludes = filter.includePaths && filter.includePaths.length > 0;
  const hasExcludes = filter.excludePaths && filter.excludePaths.length > 0;
  if (hasIncludes || hasExcludes) {
    const lower = (prefab.path || "").toLowerCase();
    if (hasIncludes) {
      let anyPattern = false;
      let matched = false;
      for (const raw of filter.includePaths) {
        const needle = raw.trim().toLowerCase();
        if (!needle) continue;
        anyPattern = true;
        if (lower.includes(needle)) {
          matched = true;
          break;
        }
      }
      if (anyPattern && !matched) return false;
    }
    if (hasExcludes) {
      for (const raw of filter.excludePaths) {
        const needle = raw.trim().toLowerCase();
        if (needle && lower.includes(needle)) return false;
      }
    }
  }

  return true;
}

export function isPrefabLocked(
  prefab: PrefabDto,
  filter: LayerFilterState,
  meta?: TypeMeta,
): boolean {
  const cat = classifyPrefabCategory(prefab, meta);
  return Boolean(filter.locked[cat]);
}

function areaHueDegrees(path: string): number {
  let hash = 2166136261;
  for (let i = 0; i < path.length; i++) {
    hash = Math.imul(hash ^ path.charCodeAt(i), 16777619);
  }
  return (hash >>> 0) % 360;
}

export function areaHueColor(path: string, alpha = 0.35): string {
  return `hsla(${areaHueDegrees(path)}, 78%, 55%, ${alpha})`;
}

export function areaHueRgba(path: string, alpha = 0.35): [number, number, number, number] {
  const h = areaHueDegrees(path) / 60;
  const s = 0.78;
  const l = 0.55;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs((h % 2) - 1));
  const m = l - c / 2;
  let r = 0, g = 0, b = 0;
  if (h < 1) { r = c; g = x; }
  else if (h < 2) { r = x; g = c; }
  else if (h < 3) { g = c; b = x; }
  else if (h < 4) { g = x; b = c; }
  else if (h < 5) { r = x; b = c; }
  else { r = c; b = x; }
  return [r + m, g + m, b + m, alpha];
}

export function categoryPlaceholderRgba(cat: LayerCategory, path = ""): [number, number, number, number] {
  const lower = path.toLowerCase();
  switch (cat) {
    case "turf":
      if (lower.includes("space") || lower.includes("openspace") || lower.includes("open_space")) {
        return [0.05, 0.08, 0.14, 0.35];
      }
      if (lower.includes("wall")) return [0.36, 0.42, 0.52, 1];
      if (lower.includes("plating")) return [0.28, 0.32, 0.38, 1];
      if (lower.includes("floor") || lower.includes("carpet")) return [0.46, 0.50, 0.56, 1];
      if (lower.includes("lava")) return [0.85, 0.32, 0.12, 1];
      if (lower.includes("water") || lower.includes("chasm")) return [0.14, 0.30, 0.52, 1];
      return [0.30, 0.35, 0.42, 1];
    case "cables":
      return [0.98, 0.75, 0.25, 0.85];
    case "pipes":
      return [0.25, 0.82, 0.96, 0.85];
    case "disposals":
      return [0.68, 0.52, 0.38, 0.85];
    case "decals":
      return [0.55, 0.62, 0.70, 0.45];
    case "mobs":
      return [0.42, 0.92, 0.58, 0.92];
    case "helpers":
      return [0.86, 0.45, 0.96, 0.68];
    case "area":
      return areaHueRgba(path, 0.28);
    case "objects":
    default:
      if (lower.includes("window") || lower.includes("grille")) return [0.42, 0.76, 0.94, 0.78];
      if (lower.includes("door") || lower.includes("airlock")) return [0.74, 0.66, 0.44, 0.92];
      if (lower.includes("table") || lower.includes("rack") || lower.includes("chair")) return [0.56, 0.64, 0.72, 0.88];
      if (lower.includes("machinery") || lower.includes("computer")) return [0.34, 0.68, 0.88, 0.90];
      return [0.64, 0.70, 0.78, 0.82];
  }
}
