//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).

import type { ResolvedVisual, SpriteEntry } from "./atlas";
import type { PrefabDto, TypeMeta } from "./project-types";

export const BUILTIN_ICON_PREFIX = "__builtin__/";
export const BUILTIN_ICON_TURFS = "__builtin__/turfs";
export const BUILTIN_ICON_OBJS = "__builtin__/objs";
export const BUILTIN_ICON_PIPES = "__builtin__/pipes";
export const BUILTIN_ICON_MOBS = "__builtin__/mobs";

const BUILTIN_SMOOTH_BITMASK = 1;
const MAX_BUILTIN_CACHE = 1024;

const NAMED_HEX: Record<string, string> = {
  black: "#1a1e24",
  white: "#e8eef5",
  red: "#e05252",
  crimson: "#dc2646",
  green: "#3dd67a",
  lime: "#5ce668",
  blue: "#4a9eff",
  cyan: "#4cc9f0",
  aqua: "#4cc9f0",
  yellow: "#f2c94c",
  gold: "#f2c94c",
  orange: "#f2943c",
  amber: "#e6a832",
  purple: "#a66cff",
  violet: "#a66cff",
  pink: "#f279b8",
  magenta: "#e65cd0",
  teal: "#2ca6a4",
  gray: "#8a96a6",
  grey: "#8a96a6",
  silver: "#b8c4d2",
  brown: "#9e6d47",
};

const NAMED_DIRS: Record<string, number> = {
  NORTH: 1,
  SOUTH: 2,
  EAST: 4,
  WEST: 8,
  NORTHEAST: 5,
  SOUTHEAST: 6,
  NORTHWEST: 9,
  SOUTHWEST: 10,
};

const VALID_DIRS = new Set<number>([1, 2, 4, 5, 6, 8, 9, 10]);

const TURF_STATIC_STATES: readonly string[] = [
  "space",
  "floor_iron",
  "floor_dark",
  "floor_white",
  "floor_plating",
  "floor_engine",
  "floor_hazard",
  "floor_catwalk",
  ...Array.from({ length: 16 }, (_, i) => `wall-${i}`),
  ...Array.from({ length: 16 }, (_, i) => `rwall-${i}`),
];

const OBJ_STATIC_STATES: readonly string[] = [
  "grille",
  "window",
  "window_reinforced",
  "window_spawner",
  "lattice",
  "catwalk",
  "airlock",
  "airlock_command",
  "airlock_engineering",
  "airlock_medical",
  "airlock_security",
  "airlock_external",
  "airlock_glass",
  "airlock_command_glass",
  "airlock_engineering_glass",
  "airlock_medical_glass",
  "airlock_security_glass",
  "airlock_external_glass",
  "firedoor",
  "computer",
  "computer_comms",
  "computer_crew",
  "computer_sec",
  "computer_eng",
  "chair",
  "chair_office",
  ...Array.from({ length: 16 }, (_, i) => `table-${i}`),
  "light",
  "closet",
  "closet_command",
  "closet_engineering",
  "closet_medical",
  "closet_security",
  "crate",
  "apc",
  "airalarm",
  "firealarm",
  "vending",
  "bed",
  "smes",
  "power_terminal",
  "vent_pump",
  "vent_scrubber",
  "disposal_bin",
  "decal_hazard",
  "decal_blue",
  "decal_teal",
  "decal_red",
  "decal_amber",
  "landmark",
  "landmark_start",
  "spawner",
];

const MOB_STATIC_STATES: readonly string[] = [
  "human",
  "human_command",
  "human_medical",
  "human_eng",
  "human_sec",
];

const TURF_STATE_SET = new Set<string>(TURF_STATIC_STATES);
const OBJ_STATE_SET = new Set<string>(OBJ_STATIC_STATES);
const MOB_STATE_SET = new Set<string>(MOB_STATIC_STATES);

const spriteCache = new Map<string, SpriteEntry | null>();

export function isBuiltinIcon(iconPath: string | null | undefined): boolean {
  return typeof iconPath === "string" && iconPath.startsWith(BUILTIN_ICON_PREFIX);
}

export function hasBuiltinState(iconPath: string, stateName: string): boolean {
  if (!isBuiltinIcon(iconPath)) return false;
  if (iconPath === BUILTIN_ICON_TURFS) {
    return TURF_STATE_SET.has(stateName) || stateName.startsWith("space:");
  }
  if (iconPath === BUILTIN_ICON_OBJS) {
    return OBJ_STATE_SET.has(stateName);
  }
  if (iconPath === BUILTIN_ICON_PIPES) {
    return (
      stateName.startsWith("cable:") ||
      stateName.startsWith("pipe:") ||
      stateName.startsWith("disposal:")
    );
  }
  if (iconPath === BUILTIN_ICON_MOBS) {
    return MOB_STATE_SET.has(stateName);
  }
  return false;
}

export function getBuiltinSheetStates(iconPath: string): string[] | undefined {
  if (iconPath === BUILTIN_ICON_TURFS) return [...TURF_STATIC_STATES];
  if (iconPath === BUILTIN_ICON_OBJS) return [...OBJ_STATIC_STATES];
  if (iconPath === BUILTIN_ICON_MOBS) return [...MOB_STATIC_STATES];
  if (iconPath === BUILTIN_ICON_PIPES) {
    return ["cable:4-8:#f2c94c", "pipe:supply:smart:4", "pipe:scrubbers:smart:2", "disposal:segment"];
  }
  return undefined;
}

export function getBuiltinSmoothingMeta(path: string): Partial<TypeMeta> | undefined {
  const lower = (path || "").toLowerCase();
  if (!lower) return undefined;

  if (lower === "/turf/closed/wall" || lower.startsWith("/turf/closed/wall/") || /^\/turf\/.*\/wall(\/|$)/.test(lower)) {
    const isReinforced =
      lower.includes("r_wall") ||
      lower.includes("reinforced") ||
      lower.includes("plastitanium") ||
      lower.includes("titanium") ||
      lower.includes("vault");
    const base = isReinforced ? "rwall" : "wall";
    return {
      kind: "turf",
      smoothing_flags: BUILTIN_SMOOTH_BITMASK,
      base_icon_state: base,
      icon_state: `${base}-0`,
      smoothing_groups: ["builtin_wall"],
      can_smooth_with: ["builtin_wall", "builtin_wall_neighbor"],
    };
  }

  if (
    /^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(lower) ||
    /^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(lower) ||
    /^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(lower)
  ) {
    return {
      kind: "obj",
      smoothing_groups: ["builtin_wall_neighbor"],
    };
  }

  if (/^\/obj\/structure\/table(\/|$)/.test(lower)) {
    return {
      kind: "obj",
      smoothing_flags: BUILTIN_SMOOTH_BITMASK,
      base_icon_state: "table",
      icon_state: "table-0",
      smoothing_groups: ["builtin_table"],
      can_smooth_with: ["builtin_table"],
    };
  }

  return undefined;
}

// --- Parsing helpers ---

function unquote(raw: string | undefined): string | null {
  if (!raw) return null;
  const s = raw.trim();
  if (!s || s === "null") return null;
  if (s.length >= 2 && ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'")))) {
    return s.slice(1, -1).replace(/\\(["'\\])/g, "$1");
  }
  return s;
}

function parseVarNum(raw: string | undefined): number | undefined {
  if (!raw) return undefined;
  const s = raw.trim();
  if (!s || s === "null") return undefined;
  const n = Number(s);
  return Number.isFinite(n) ? n : undefined;
}

function parseVarDir(raw: string | undefined): number | undefined {
  if (!raw) return undefined;
  const s = raw.trim();
  const up = s.toUpperCase();
  if (up in NAMED_DIRS) return NAMED_DIRS[up];
  const n = Number(s);
  return Number.isInteger(n) && VALID_DIRS.has(n) ? n : undefined;
}

function clamp01(n: number): number {
  return n < 0 ? 0 : n > 1 ? 1 : n;
}

function clamp255(n: number): number {
  return n < 0 ? 0 : n > 255 ? 255 : Math.round(n);
}

function parseHexOrNamedRgb(raw: string | null | undefined): [number, number, number] | null {
  if (!raw) return null;
  const unq = unquote(raw);
  if (!unq) return null;
  const s = unq.trim().toLowerCase();
  if (!s || s === "null" || s === "none") return null;
  if (s in NAMED_HEX) {
    return parseHexOrNamedRgb(NAMED_HEX[s]);
  }
  if (s.startsWith("#")) {
    const h = s.slice(1);
    if (h.length === 3 && /^[0-9a-f]{3}$/.test(h)) {
      return [parseInt(h[0], 16) * 17, parseInt(h[1], 16) * 17, parseInt(h[2], 16) * 17];
    }
    if ((h.length === 6 || h.length === 8) && /^[0-9a-f]+$/.test(h)) {
      return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
    }
  }
  return null;
}

function rgbToHex(r: number, g: number, b: number): string {
  const h = (v: number) => clamp255(v).toString(16).padStart(2, "0");
  return `#${h(r)}${h(g)}${h(b)}`;
}

function normalizeColorHex(raw: string | null | undefined, fallback: string): string {
  const rgb = parseHexOrNamedRgb(raw);
  return rgb ? rgbToHex(rgb[0], rgb[1], rgb[2]) : fallback;
}

function shadeHex(hex: string, mul: number): string {
  const rgb = parseHexOrNamedRgb(hex) ?? [180, 180, 180];
  return rgbToHex(rgb[0] * mul, rgb[1] * mul, rgb[2] * mul);
}

function tintWhiteHex(hex: string, amount: number): string {
  const rgb = parseHexOrNamedRgb(hex) ?? [180, 180, 180];
  return rgbToHex(
    rgb[0] + (255 - rgb[0]) * amount,
    rgb[1] + (255 - rgb[1]) * amount,
    rgb[2] + (255 - rgb[2]) * amount,
  );
}

function parseRgbaColor(raw: string | null | undefined, alpha?: number): [number, number, number, number] {
  const a = alpha !== undefined && Number.isFinite(alpha) ? clamp01(alpha / 255) : 1;
  const rgb = parseHexOrNamedRgb(raw);
  if (!rgb) return [1, 1, 1, a];
  return [rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, a];
}

function inferDirectionalPathDir(lowerPath: string): number | undefined {
  if (/\/directional\/north(\/|$)/.test(lowerPath)) return 1;
  if (/\/directional\/south(\/|$)/.test(lowerPath)) return 2;
  if (/\/directional\/east(\/|$)/.test(lowerPath)) return 4;
  if (/\/directional\/west(\/|$)/.test(lowerPath)) return 8;
  return undefined;
}

function toCardinalDir(dir: number): 1 | 2 | 4 | 8 {
  if (dir === 1 || dir === 2 || dir === 4 || dir === 8) return dir;
  if (dir & 2) return 2;
  if (dir & 1) return 1;
  if (dir & 4) return 4;
  if (dir & 8) return 8;
  return 2;
}

// --- Resolution: PrefabDto -> Built-in ResolvedVisual ---

export function resolveBuiltinVisual(prefab: PrefabDto): ResolvedVisual | undefined {
  const path = (prefab.path || "").trim();
  if (!path) return undefined;
  const lower = path.toLowerCase();

  // Areas are rendered via areaTint / areaLabels in renderer-gl.ts & colored swatches in tree.ts
  if (prefab.kind === "area" || lower === "/area" || lower.startsWith("/area/")) {
    return undefined;
  }

  // Extract prefab instance overrides
  let varState: string | null = null;
  let varDir: number | undefined;
  let varColor: string | null | undefined;
  let varAlpha: number | undefined;
  let varLayer: number | undefined;
  let varPlane: number | undefined;
  let pixelX = 0;
  let pixelY = 0;
  let pixelW = 0;
  let pixelZ = 0;
  let invisibility = 0;
  let varPipingLayer: number | undefined;

  if (prefab.vars && prefab.vars.length > 0) {
    for (let i = 0; i < prefab.vars.length; i++) {
      const { key, value } = prefab.vars[i];
      switch (key) {
        case "icon_state":
          varState = unquote(value);
          break;
        case "dir": {
          const d = parseVarDir(value);
          if (d !== undefined) varDir = d;
          break;
        }
        case "color":
          varColor = value.trim() === "null" ? null : value;
          break;
        case "alpha": {
          const a = parseVarNum(value);
          if (a !== undefined) varAlpha = a;
          break;
        }
        case "layer": {
          const l = parseVarNum(value);
          if (l !== undefined) varLayer = l;
          break;
        }
        case "plane": {
          const p = parseVarNum(value);
          if (p !== undefined) varPlane = p;
          break;
        }
        case "pixel_x": {
          const n = parseVarNum(value);
          if (n !== undefined) pixelX = n;
          break;
        }
        case "pixel_y": {
          const n = parseVarNum(value);
          if (n !== undefined) pixelY = n;
          break;
        }
        case "pixel_w": {
          const n = parseVarNum(value);
          if (n !== undefined) pixelW = n;
          break;
        }
        case "pixel_z": {
          const n = parseVarNum(value);
          if (n !== undefined) pixelZ = n;
          break;
        }
        case "invisibility": {
          const n = parseVarNum(value);
          if (n !== undefined) invisibility = n;
          break;
        }
        case "piping_layer": {
          const n = parseVarNum(value);
          if (n !== undefined && Number.isInteger(n) && n >= 1 && n <= 5) varPipingLayer = n;
          break;
        }
        default:
          break;
      }
    }
  }

  const alphaMul = varAlpha !== undefined && Number.isFinite(varAlpha) ? clamp01(varAlpha / 255) : 1;
  const baseVisual = (
    icon: string,
    state: string,
    defaultLayer: number,
    dirOverride?: number,
    useEmbeddedColor = false,
  ): ResolvedVisual => ({
    icon,
    state,
    dir: dirOverride ?? varDir ?? inferDirectionalPathDir(lower) ?? 2,
    color: useEmbeddedColor ? [1, 1, 1, alphaMul] : parseRgbaColor(varColor, varAlpha),
    layer: varLayer ?? defaultLayer,
    plane: varPlane ?? 0,
    pixelX: pixelX + pixelW,
    pixelY: pixelY + pixelZ,
    invisibility,
    gagsConfig: null,
    gagsColors: null,
  });

  // 1. TURFS
  if (prefab.kind === "turf" || lower === "/turf" || lower.startsWith("/turf/")) {
    if (lower.includes("space") || lower.includes("openspace") || lower.includes("open_space")) {
      const seed = varState && varState.trim() ? `space:${varState.trim()}` : "space";
      return baseVisual(BUILTIN_ICON_TURFS, seed, 2, 2);
    }
    if (lower.includes("/closed/") || lower.includes("wall")) {
      const isReinforced =
        lower.includes("r_wall") ||
        lower.includes("reinforced") ||
        lower.includes("plastitanium") ||
        lower.includes("titanium") ||
        lower.includes("vault");
      return baseVisual(BUILTIN_ICON_TURFS, isReinforced ? "rwall-0" : "wall-0", 2, 2);
    }
    if (lower.includes("plating")) return baseVisual(BUILTIN_ICON_TURFS, "floor_plating", 2, 2);
    if (lower.includes("catwalk")) return baseVisual(BUILTIN_ICON_TURFS, "floor_catwalk", 2, 2);
    if (lower.includes("hazard")) return baseVisual(BUILTIN_ICON_TURFS, "floor_hazard", 2, 2);
    if (lower.includes("engine")) return baseVisual(BUILTIN_ICON_TURFS, "floor_engine", 2, 2);
    if (lower.includes("white") || lower.includes("medical") || lower.includes("sterile") || lower.includes("freezer")) {
      return baseVisual(BUILTIN_ICON_TURFS, "floor_white", 2, 2);
    }
    if (lower.includes("dark") || lower.includes("blue") || lower.includes("command") || lower.includes("bridge")) {
      return baseVisual(BUILTIN_ICON_TURFS, "floor_dark", 2, 2);
    }
    return baseVisual(BUILTIN_ICON_TURFS, "floor_iron", 2, 2);
  }

  // 2. MOBS
  if (prefab.kind === "mob" || lower === "/mob" || lower.startsWith("/mob/")) {
    let mobState = "human";
    if (lower.includes("captain") || lower.includes("command") || lower.includes("hop")) mobState = "human_command";
    else if (lower.includes("medical") || lower.includes("doctor") || lower.includes("cmo")) mobState = "human_medical";
    else if (lower.includes("engineer") || lower.includes("atmos") || lower.includes("ce")) mobState = "human_eng";
    else if (lower.includes("security") || lower.includes("officer") || lower.includes("warden")) mobState = "human_sec";
    return baseVisual(BUILTIN_ICON_MOBS, mobState, 4);
  }

  // 3. OBJECTS — Effects, Decals, Landmarks, Spawners
  if (lower.includes("/effect/spawner/structure/window")) {
    return baseVisual(BUILTIN_ICON_OBJS, "window_spawner", 3.2, 2);
  }
  if (lower.includes("/effect/turf_decal") || lower.includes("/effect/decal")) {
    let decalState = "decal_hazard";
    if (lower.includes("blue") || lower.includes("command")) decalState = "decal_blue";
    else if (lower.includes("green") || lower.includes("teal") || lower.includes("medical")) decalState = "decal_teal";
    else if (lower.includes("red") || lower.includes("sec")) decalState = "decal_red";
    else if (lower.includes("yellow") || lower.includes("amber") || lower.includes("delivery")) decalState = "decal_amber";
    return baseVisual(BUILTIN_ICON_OBJS, decalState, 2.04);
  }
  if (lower.includes("/effect/landmark")) {
    const isStart = lower.includes("start") || lower.includes("latejoin") || lower.includes("spawn");
    return baseVisual(BUILTIN_ICON_OBJS, isStart ? "landmark_start" : "landmark", 10, 2);
  }
  if (lower.includes("/effect/spawner") || lower.includes("/effect/mapping_helpers") || lower.includes("/effect/abstract")) {
    return baseVisual(BUILTIN_ICON_OBJS, "spawner", 10, 2);
  }

  // 4. OBJECTS — Smart Infrastructure (Cables, Atmos Pipes, Disposals)
  if (/\/(cable|wire|wiring)(\/|$)/.test(lower)) {
    const rawSeg = (varState && /^[0-9]+(?:-[0-9]+)*$/.test(varState.trim())) ? varState.trim() : "4-8";
    let defaultHex = "#f2c94c";
    if (lower.includes("/red")) defaultHex = "#e05252";
    else if (lower.includes("/blue")) defaultHex = "#4a9eff";
    else if (lower.includes("/green")) defaultHex = "#3dd67a";
    else if (lower.includes("/orange")) defaultHex = "#f2943c";
    else if (lower.includes("/cyan")) defaultHex = "#4cc9f0";
    else if (lower.includes("/white")) defaultHex = "#dce6f2";
    else if (lower.includes("/pink")) defaultHex = "#f279b8";
    const hex = normalizeColorHex(varColor, defaultHex);
    return baseVisual(BUILTIN_ICON_PIPES, `cable:${rawSeg}:${hex}`, 2.44, 2, true);
  }

  if (/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(lower)) {
    let kind = "segment";
    if (lower.includes("junction")) kind = "junction";
    else if (lower.includes("trunk")) kind = "trunk";
    return baseVisual(BUILTIN_ICON_PIPES, `disposal:${kind}`, 2.35);
  }

  if (lower.includes("vent_pump")) {
    return baseVisual(BUILTIN_ICON_OBJS, "vent_pump", 2.46);
  }
  if (lower.includes("vent_scrubber")) {
    return baseVisual(BUILTIN_ICON_OBJS, "vent_scrubber", 2.46);
  }

  if (/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(lower)) {
    const layerMatch = /(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(lower);
    const pLayer = varPipingLayer ?? (layerMatch ? Number(layerMatch[1]) : (lower.includes("supply") ? 4 : lower.includes("scrub") ? 2 : 3));

    let net = "general";
    if (lower.includes("supply")) net = "supply";
    else if (lower.includes("scrub")) net = "scrubbers";
    else if (lower.includes("fuel") || lower.includes("orange")) net = "orange";
    else if (lower.includes("yellow")) net = "yellow";
    else if (lower.includes("cyan")) net = "cyan";
    else if (lower.includes("blue")) net = "blue";
    else if (lower.includes("red")) net = "red";
    else if (lower.includes("green")) net = "green";
    else if (lower.includes("violet") || lower.includes("purple")) net = "purple";
    if (varColor) {
      net = normalizeColorHex(varColor, "#74b88a");
    }

    let shape = "smart";
    if (!lower.includes("/smart/")) {
      if (lower.includes("manifold4w")) shape = "manifold4w";
      else if (lower.includes("manifold")) shape = "manifold";
      else shape = "simple";
    }

    return baseVisual(
      BUILTIN_ICON_PIPES,
      `pipe:${net}:${shape}:${pLayer}`,
      2.4 + pLayer * 0.004,
      varDir ?? 2,
      Boolean(varColor),
    );
  }

  // 5. OBJECTS — Doors, Windows, Grilles, Lattice
  if (lower.includes("firedoor") || lower.includes("firelock")) {
    return baseVisual(BUILTIN_ICON_OBJS, "firedoor", 3.12);
  }
  if (lower.includes("airlock") || lower.includes("/door")) {
    const isGlass = lower.includes("glass");
    let st = "airlock";
    if (lower.includes("external") || lower.includes("highsecurity") || lower.includes("vault")) {
      st = "airlock_external";
    } else if (lower.includes("command") || lower.includes("bridge")) {
      st = "airlock_command";
    } else if (lower.includes("engineering") || lower.includes("atmos")) {
      st = "airlock_engineering";
    } else if (lower.includes("medical") || lower.includes("virology") || lower.includes("medbay")) {
      st = "airlock_medical";
    } else if (lower.includes("security") || lower.includes("brig")) {
      st = "airlock_security";
    }
    if (isGlass) st += "_glass";
    return baseVisual(BUILTIN_ICON_OBJS, st, 3.1);
  }
  if (lower.includes("grille")) {
    return baseVisual(BUILTIN_ICON_OBJS, "grille", 2.9, 2);
  }
  if (lower.includes("window")) {
    const isReinforced = lower.includes("reinforced") || lower.includes("plastitanium") || lower.includes("fulltile");
    return baseVisual(BUILTIN_ICON_OBJS, isReinforced ? "window_reinforced" : "window", 3.2, 2);
  }
  if (lower.includes("lattice/catwalk")) {
    return baseVisual(BUILTIN_ICON_OBJS, "catwalk", 2.2, 2);
  }
  if (lower.includes("lattice")) {
    return baseVisual(BUILTIN_ICON_OBJS, "lattice", 2.2, 2);
  }

  // 6. OBJECTS — Machinery & Furniture
  if (lower.includes("computer") || lower.includes("console")) {
    let st = "computer";
    if (lower.includes("communications") || lower.includes("comms")) st = "computer_comms";
    else if (lower.includes("crew") || lower.includes("med_data") || lower.includes("medical")) st = "computer_crew";
    else if (lower.includes("security") || lower.includes("sec_data") || lower.includes("brig")) st = "computer_sec";
    else if (lower.includes("power") || lower.includes("atmos") || lower.includes("engine") || lower.includes("solar")) st = "computer_eng";
    return baseVisual(BUILTIN_ICON_OBJS, st, 3.05);
  }
  if (lower.includes("chair") || lower.includes("stool")) {
    const isOffice = lower.includes("office") || lower.includes("comfy") || lower.includes("captain");
    return baseVisual(BUILTIN_ICON_OBJS, isOffice ? "chair_office" : "chair", 3.02);
  }
  if (lower.includes("/table")) {
    return baseVisual(BUILTIN_ICON_OBJS, "table-0", 3.0, 2);
  }
  if (/\/machinery\/light(\/|$)/.test(lower) || lower.endsWith("/light")) {
    return baseVisual(BUILTIN_ICON_OBJS, "light", 3.3);
  }
  if (lower.includes("/closet/crate") || lower.includes("/crate")) {
    return baseVisual(BUILTIN_ICON_OBJS, "crate", 3.04, 2);
  }
  if (lower.includes("/closet") || lower.includes("/locker")) {
    let st = "closet";
    if (lower.includes("command") || lower.includes("captain")) st = "closet_command";
    else if (lower.includes("engineering") || lower.includes("atmos")) st = "closet_engineering";
    else if (lower.includes("medical") || lower.includes("medbay") || lower.includes("doctor")) st = "closet_medical";
    else if (lower.includes("security") || lower.includes("warden") || lower.includes("hos")) st = "closet_security";
    return baseVisual(BUILTIN_ICON_OBJS, st, 3.06, 2);
  }
  if (lower.includes("/power/apc") || lower.endsWith("/apc")) {
    return baseVisual(BUILTIN_ICON_OBJS, "apc", 3.3, varDir ?? inferDirectionalPathDir(lower) ?? 1);
  }
  if (lower.includes("/power/smes") || lower.endsWith("/smes")) {
    return baseVisual(BUILTIN_ICON_OBJS, "smes", 3.06, 2);
  }
  if (lower.includes("/power/terminal")) {
    return baseVisual(BUILTIN_ICON_OBJS, "power_terminal", 2.45);
  }
  if (lower.includes("airalarm")) {
    return baseVisual(BUILTIN_ICON_OBJS, "airalarm", 3.3, varDir ?? inferDirectionalPathDir(lower) ?? 1);
  }
  if (lower.includes("firealarm")) {
    return baseVisual(BUILTIN_ICON_OBJS, "firealarm", 3.3, varDir ?? inferDirectionalPathDir(lower) ?? 1);
  }
  if (lower.includes("vending")) {
    return baseVisual(BUILTIN_ICON_OBJS, "vending", 3.06, 2);
  }
  if (lower.includes("/bed")) {
    return baseVisual(BUILTIN_ICON_OBJS, "bed", 3.01, 2);
  }
  if (lower.includes("/machinery/disposal")) {
    return baseVisual(BUILTIN_ICON_OBJS, "disposal_bin", 3.05, 2);
  }

  return undefined;
}

// --- Canvas & Pixel Primitives ---

interface Plotter {
  px: (x: number, y: number, color: string) => void;
  rect: (x: number, y: number, w: number, h: number, color: string) => void;
  hline: (x: number, y: number, len: number, color: string) => void;
  vline: (x: number, y: number, len: number, color: string) => void;
  box: (x: number, y: number, w: number, h: number, color: string) => void;
}

function makePlotter(ctx: CanvasRenderingContext2D, rotateFromNorthDir: 1 | 2 | 4 | 8 = 1): Plotter {
  const rect = (x: number, y: number, w: number, h: number, color: string) => {
    if (w <= 0 || h <= 0) return;
    ctx.fillStyle = color;
    const ix = Math.round(x);
    const iy = Math.round(y);
    const iw = Math.round(w);
    const ih = Math.round(h);
    if (rotateFromNorthDir === 1) {
      ctx.fillRect(ix, iy, iw, ih);
    } else if (rotateFromNorthDir === 4) {
      ctx.fillRect(32 - iy - ih, ix, ih, iw);
    } else if (rotateFromNorthDir === 2) {
      ctx.fillRect(32 - ix - iw, 32 - iy - ih, iw, ih);
    } else {
      ctx.fillRect(iy, 32 - ix - iw, ih, iw);
    }
  };
  const px = (x: number, y: number, color: string) => rect(x, y, 1, 1, color);
  const hline = (x: number, y: number, len: number, color: string) => rect(x, y, len, 1, color);
  const vline = (x: number, y: number, len: number, color: string) => rect(x, y, 1, len, color);
  const box = (x: number, y: number, w: number, h: number, color: string) => {
    hline(x, y, w, color);
    hline(x, y + h - 1, w, color);
    vline(x, y, h, color);
    vline(x + w - 1, y, h, color);
  };
  return { px, rect, hline, vline, box };
}

function hashString(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  }
  return h >>> 0;
}

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// --- Turf Drawing Routines ---

function drawSpace(ctx: CanvasRenderingContext2D, seedKey: string): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#080d18");

  // Subtle deep cosmic nebula dust pixels
  const rng = mulberry32(hashString(seedKey || "space") ^ 0x9e3779b9);
  for (let i = 0; i < 14; i++) {
    const x = Math.floor(rng() * 32);
    const y = Math.floor(rng() * 32);
    p.px(x, y, i % 2 === 0 ? "#0d1526" : "#101b30");
  }

  // Deterministic crisp stars in white, pale cyan, faint amber, cool blue
  const starPalette = ["#e8f2ff", "#9fe3ff", "#ffd694", "#b8ccf2", "#6ec5eb"];
  const starCount = 7;
  for (let i = 0; i < starCount; i++) {
    const sx = 2 + Math.floor(rng() * 28);
    const sy = 2 + Math.floor(rng() * 28);
    const col = starPalette[Math.floor(rng() * starPalette.length)];
    p.px(sx, sy, col);
    if (i === 0) {
      // One crisp 3x3 cross twinkle star
      const glow = "rgba(180, 224, 255, 0.38)";
      p.px(sx - 1, sy, glow);
      p.px(sx + 1, sy, glow);
      p.px(sx, sy - 1, glow);
      p.px(sx, sy + 1, glow);
      p.px(sx, sy, "#ffffff");
    }
  }
}

function drawFloorIron(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#5b6470");
  // 2x2 brushed station steel tiles
  for (let ty = 0; ty < 2; ty++) {
    for (let tx = 0; tx < 2; tx++) {
      const ox = tx * 16;
      const oy = ty * 16;
      const base = (tx + ty) % 2 === 0 ? "#616b78" : "#5c6673";
      p.rect(ox + 1, oy + 1, 15, 15, base);
      // Subtle top-left bevel highlight
      p.hline(ox + 1, oy + 1, 14, "#727e8e");
      p.vline(ox + 1, oy + 1, 14, "#6c7787");
      // Subtle bottom-right recess shade
      p.hline(ox + 2, oy + 15, 14, "#4f5865");
      p.vline(ox + 15, oy + 2, 14, "#4f5865");
      // Brushed metal micro-grain
      p.hline(ox + 4, oy + 5, 6, "#677280");
      p.hline(ox + 7, oy + 10, 5, "#677280");
      // Dark grout seams
      p.hline(ox, oy, 16, "#3b434f");
      p.vline(ox, oy, 16, "#3b434f");
      // Corner rivets
      p.px(ox + 3, oy + 3, "#464f5c");
      p.px(ox + 13, oy + 3, "#464f5c");
      p.px(ox + 3, oy + 13, "#464f5c");
      p.px(ox + 13, oy + 13, "#464f5c");
    }
  }
}

function drawFloorDark(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#3a4556");
  for (let ty = 0; ty < 2; ty++) {
    for (let tx = 0; tx < 2; tx++) {
      const ox = tx * 16;
      const oy = ty * 16;
      p.rect(ox + 1, oy + 1, 15, 15, (tx + ty) % 2 === 0 ? "#3c485a" : "#374252");
      p.hline(ox + 1, oy + 1, 14, "#4a586e");
      p.vline(ox + 1, oy + 1, 14, "#455267");
      p.hline(ox + 2, oy + 15, 14, "#2f3847");
      p.vline(ox + 15, oy + 2, 14, "#2f3847");
      // Dark grout
      p.hline(ox, oy, 16, "#232a36");
      p.vline(ox, oy, 16, "#232a36");
    }
  }
  // Steel-blue command trim accents along inner cross seams
  p.hline(2, 15, 12, "#4d6d96");
  p.hline(18, 15, 12, "#4d6d96");
  p.vline(15, 2, 12, "#4d6d96");
  p.vline(15, 18, 12, "#4d6d96");
  // Subtle center diamond stud
  p.rect(15, 15, 2, 2, "#6389b8");
}

function drawFloorWhite(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#cfd8e0");
  for (let ty = 0; ty < 2; ty++) {
    for (let tx = 0; tx < 2; tx++) {
      const ox = tx * 16;
      const oy = ty * 16;
      p.rect(ox + 1, oy + 1, 15, 15, (tx + ty) % 2 === 0 ? "#d5dfe7" : "#cdd7e0");
      p.hline(ox + 1, oy + 1, 14, "#e6eef4");
      p.vline(ox + 1, oy + 1, 14, "#e0e9f0");
      p.hline(ox + 2, oy + 15, 14, "#b8c5d1");
      p.vline(ox + 15, oy + 2, 14, "#b8c5d1");
      // Clinical cross-hatch grout
      p.hline(ox, oy, 16, "#9aaab8");
      p.vline(ox, oy, 16, "#9aaab8");
    }
  }
  // Subtle sterile cross-point dot
  p.rect(15, 15, 2, 2, "#879dae");
  p.px(0, 0, "#879dae");
}

function drawFloorPlating(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#3c434d");
  // Outer recessed dark hull seam
  p.box(0, 0, 32, 32, "#252a32");
  p.hline(1, 1, 30, "#4c5562");
  p.vline(1, 1, 30, "#48515d");
  p.hline(1, 30, 30, "#2f353e");
  p.vline(30, 1, 30, "#2f353e");

  // Horizontal & vertical welded girder recess seams
  p.hline(2, 16, 28, "#292f38");
  p.hline(2, 17, 28, "#47505c");
  p.vline(16, 2, 28, "#292f38");
  p.vline(17, 2, 28, "#47505c");

  // Diagonal welded seam across plate
  for (let i = 4; i < 28; i++) {
    if (i > 13 && i < 19) continue;
    p.px(i, i, "#2c323b");
    p.px(i + 1, i, "#48515e");
  }

  // Heavy corner & seam rivets
  const rivets: [number, number][] = [
    [3, 3], [27, 3], [3, 27], [27, 27],
    [13, 3], [19, 3], [13, 27], [19, 27],
    [3, 13], [3, 19], [27, 13], [27, 19],
  ];
  for (const [rx, ry] of rivets) {
    p.px(rx, ry, "#22272f");
    p.px(rx + 1, ry + 1, "#596370");
  }
}

function drawFloorHazard(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#3d444f");
  p.box(0, 0, 32, 32, "#252a32");
  // Top and bottom diagonal yellow/black hazard warning stripes
  for (let y = 1; y < 7; y++) {
    for (let x = 1; x < 31; x++) {
      const band = ((x + y) >> 2) & 1;
      p.px(x, y, band === 0 ? "#d9a226" : "#242830");
      p.px(x, 31 - y, band === 0 ? "#d9a226" : "#242830");
    }
  }
  p.hline(1, 7, 30, "#232830");
  p.hline(1, 24, 30, "#232830");
  // Center brushed plate
  p.rect(2, 8, 28, 16, "#49525f");
  p.hline(2, 8, 28, "#5d6878");
  p.hline(2, 23, 28, "#38404b");
  p.px(4, 10, "#2c323c");
  p.px(27, 10, "#2c323c");
  p.px(4, 21, "#2c323c");
  p.px(27, 21, "#2c323c");
}

function drawFloorEngine(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(0, 0, 32, 32, "#363d47");
  p.box(0, 0, 32, 32, "#22272e");
  // Heavy reinforced grate slots
  for (let y = 4; y <= 26; y += 6) {
    for (let x = 4; x <= 24; x += 8) {
      p.rect(x, y, 5, 3, "#1f242c");
      p.hline(x, y + 3, 5, "#505a68");
    }
  }
  // Amber industrial corner strips
  p.rect(1, 1, 5, 2, "#d49b28");
  p.rect(26, 1, 5, 2, "#d49b28");
  p.rect(1, 29, 5, 2, "#d49b28");
  p.rect(26, 29, 5, 2, "#d49b28");
}

function drawFloorCatwalk(ctx: CanvasRenderingContext2D, transparentBg: boolean): void {
  const p = makePlotter(ctx);
  if (!transparentBg) {
    p.rect(0, 0, 32, 32, "#19202a");
  }
  // Outer steel frame
  p.box(0, 0, 32, 32, "#2c3440");
  p.box(1, 1, 30, 30, "#647080");
  p.hline(1, 1, 30, "#8391a3");
  p.vline(1, 1, 30, "#7a8799");
  // Mesh grate bars
  for (let x = 5; x < 28; x += 4) {
    p.vline(x, 2, 28, "#4c5766");
    p.vline(x + 1, 2, 28, "#768394");
  }
  for (let y = 5; y < 28; y += 4) {
    p.hline(2, y, 28, "#4c5766");
    p.hline(2, y + 1, 28, "#768394");
  }
  // Center cross support beams
  p.rect(2, 15, 28, 2, "#5b6778");
  p.rect(15, 2, 2, 28, "#5b6778");
  // Corner bolts
  for (const [bx, by] of [[2, 2], [28, 2], [2, 28], [28, 28]]) {
    p.rect(bx, by, 2, 2, "#98a6b8");
  }
}

// --- Smoothed Walls (16 bitmask states each: bit 1=N, 2=S, 4=E, 8=W) ---

function drawWallBitmask(ctx: CanvasRenderingContext2D, mask: number, reinforced: boolean): void {
  const p = makePlotter(ctx);
  const connN = (mask & 1) !== 0;
  const connS = (mask & 2) !== 0;
  const connE = (mask & 4) !== 0;
  const connW = (mask & 8) !== 0;

  if (!reinforced) {
    // Standard station steel bulkhead wall
    p.rect(0, 0, 32, 32, "#7e8b9b");

    // Subtle brushed steel top-cap panel texture
    const topY = connN ? 0 : 4;
    const botY = connS ? 32 : 24;
    const leftX = connW ? 0 : 4;
    const rightX = connE ? 32 : 28;
    p.rect(leftX, topY, rightX - leftX, botY - topY, "#7e8b9b");

    // Subtle recessed inner panel groove on cap
    if (rightX - leftX >= 12 && botY - topY >= 12) {
      p.box(leftX + 3, topY + 3, rightX - leftX - 6, botY - topY - 6, "#6d7a8a");
      p.hline(leftX + 4, topY + 4, rightX - leftX - 8, "#8c99aa");
    }

    // Center panel seam rhythm
    p.hline(leftX, 12, rightX - leftX, "#738090");
    p.vline(16, topY, botY - topY, "#738090");

    // Exposed West edge
    if (!connW) {
      p.rect(0, 0, 2, 32, "#242b36");
      p.rect(2, connN ? 0 : 2, 2, connS ? 32 - (connN ? 0 : 2) : 28 - (connN ? 0 : 2), "#98a6b8");
    }
    // Exposed East edge
    if (!connE) {
      p.rect(30, 0, 2, 32, "#242b36");
      p.rect(28, connN ? 0 : 2, 2, connS ? 32 - (connN ? 0 : 2) : 28 - (connN ? 0 : 2), "#546070");
    }
    // Exposed North edge
    if (!connN) {
      p.rect(0, 0, 32, 2, "#242b36");
      p.rect(connW ? 0 : 2, 2, (connE ? 32 : 30) - (connW ? 0 : 2), 2, "#a4b3c4");
      p.hline(connW ? 0 : 3, 4, (connE ? 32 : 29) - (connW ? 0 : 3), "#8b98a8");
    }
    // Exposed South edge (classic SS13 3/4 vertical front bulkhead skirt)
    if (!connS) {
      const sx = connW ? 0 : 2;
      const sw = (connE ? 32 : 30) - sx;
      p.hline(sx, 23, sw, "#627082");
      p.rect(sx, 24, sw, 6, "#546070");
      // Vertical bulkhead ribs along front skirt
      for (let rx = 6; rx <= 26; rx += 6) {
        if (rx > sx + 1 && rx < sx + sw - 2) {
          p.vline(rx, 24, 6, "#465160");
          p.vline(rx + 1, 24, 6, "#5e6b7c");
        }
      }
      p.rect(0, 30, 32, 2, "#242b36");
      if (!connW) p.rect(0, 24, 2, 8, "#242b36");
      if (!connE) p.rect(30, 24, 2, 8, "#242b36");
    }

    // Corner rivets on exposed corners
    if (!connN && !connW) {
      p.px(5, 5, "#4a5564");
      p.px(6, 6, "#9aa8ba");
    }
    if (!connN && !connE) {
      p.px(26, 5, "#4a5564");
      p.px(25, 6, "#9aa8ba");
    }
    if (!connS && !connW) {
      p.px(5, 20, "#4a5564");
      p.px(6, 21, "#9aa8ba");
    }
    if (!connS && !connE) {
      p.px(26, 20, "#4a5564");
      p.px(25, 21, "#9aa8ba");
    }
    return;
  }

  // Reinforced Plasteel Hull Wall (rwall-0..15)
  p.rect(0, 0, 32, 32, "#8e99a8");

  const topY = connN ? 0 : 4;
  const botY = connS ? 32 : 24;
  const leftX = connW ? 0 : 4;
  const rightX = connE ? 32 : 28;

  // Armored interior recess panel with iconic X-truss girder
  const px0 = Math.max(4, leftX + 2);
  const py0 = Math.max(4, topY + 1);
  const px1 = Math.min(28, rightX - 2);
  const py1 = Math.min(24, botY - 2);
  const pw = px1 - px0;
  const ph = py1 - py0;

  if (pw >= 8 && ph >= 8) {
    p.rect(px0, py0, pw, ph, "#626d7d");
    p.box(px0, py0, pw, ph, "#333c4a");
    // Diagonal steel X-truss girders inside armored recess
    const steps = Math.max(pw, ph) - 2;
    for (let i = 0; i < steps; i++) {
      const dx = px0 + 1 + Math.floor((i * (pw - 3)) / Math.max(1, steps - 1));
      const dy1 = py0 + 1 + Math.floor((i * (ph - 3)) / Math.max(1, steps - 1));
      const dy2 = py1 - 2 - Math.floor((i * (ph - 3)) / Math.max(1, steps - 1));
      p.rect(dx, dy1, 2, 2, "#394352");
      p.px(dx, dy1, "#9aa6b5");
      p.rect(dx, dy2, 2, 2, "#394352");
      p.px(dx, dy2, "#9aa6b5");
    }
    // Center armored cross plate
    const cx = Math.floor((px0 + px1) / 2) - 2;
    const cy = Math.floor((py0 + py1) / 2) - 2;
    p.rect(cx, cy, 4, 4, "#7a8696");
    p.box(cx, cy, 4, 4, "#2f3745");
    p.px(cx + 1, cy + 1, "#b4c0cf");
  }

  // Continuous horizontal/vertical steel girder bridges to connected neighbors
  if (connN) {
    p.rect(13, 0, 6, py0 + 1, "#6f7b8c");
    p.vline(13, 0, py0 + 1, "#333c4a");
    p.vline(18, 0, py0 + 1, "#333c4a");
    p.vline(14, 0, py0, "#a6b3c2");
  }
  if (connS) {
    p.rect(13, py1 - 1, 6, 33 - py1, "#6f7b8c");
    p.vline(13, py1 - 1, 33 - py1, "#333c4a");
    p.vline(18, py1 - 1, 33 - py1, "#333c4a");
    p.vline(14, py1, 32 - py1, "#a6b3c2");
  }
  if (connW) {
    p.rect(0, 11, px0 + 1, 6, "#6f7b8c");
    p.hline(0, 11, px0 + 1, "#333c4a");
    p.hline(0, 16, px0 + 1, "#333c4a");
    p.hline(0, 12, px0, "#a6b3c2");
  }
  if (connE) {
    p.rect(px1 - 1, 11, 33 - px1, 6, "#6f7b8c");
    p.hline(px1 - 1, 11, 33 - px1, "#333c4a");
    p.hline(px1 - 1, 16, 33 - px1, "#333c4a");
    p.hline(px1, 12, 32 - px1, "#a6b3c2");
  }

  // Heavy outer armored rim on unconnected sides
  if (!connW) {
    p.rect(0, 0, 2, 32, "#1c222b");
    p.rect(2, connN ? 0 : 2, 2, connS ? 32 - (connN ? 0 : 2) : 28 - (connN ? 0 : 2), "#aebacc");
    p.vline(4, connN ? 0 : 4, (connS ? 32 : 24) - (connN ? 0 : 4), "#465060");
  }
  if (!connE) {
    p.rect(30, 0, 2, 32, "#1c222b");
    p.rect(28, connN ? 0 : 2, 2, connS ? 32 - (connN ? 0 : 2) : 28 - (connN ? 0 : 2), "#586475");
    p.vline(27, connN ? 0 : 4, (connS ? 32 : 24) - (connN ? 0 : 4), "#38414f");
  }
  if (!connN) {
    p.rect(0, 0, 32, 2, "#1c222b");
    p.rect(connW ? 0 : 2, 2, (connE ? 32 : 30) - (connW ? 0 : 2), 2, "#b8c4d4");
    p.hline(connW ? 0 : 4, 4, (connE ? 32 : 28) - (connW ? 0 : 4), "#465060");
  }
  if (!connS) {
    const sx = connW ? 0 : 2;
    const sw = (connE ? 32 : 30) - sx;
    p.hline(sx, 23, sw, "#333c4a");
    p.rect(sx, 24, sw, 6, "#495364");
    p.hline(sx, 24, sw, "#6b788a");
    // Armored vertical plate joints & bolts on front skirt
    for (let rx = 8; rx <= 24; rx += 8) {
      if (rx > sx + 1 && rx < sx + sw - 2) {
        p.vline(rx, 24, 6, "#28303b");
        p.vline(rx + 1, 24, 6, "#657285");
      }
    }
    p.rect(0, 30, 32, 2, "#1c222b");
    if (!connW) p.rect(0, 24, 2, 8, "#1c222b");
    if (!connE) p.rect(30, 24, 2, 8, "#1c222b");
  }

  // Heavy corner plasteel bolts
  const bolts: [number, number][] = [
    [3, 3], [27, 3], [3, 21], [27, 21],
  ];
  for (const [bx, by] of bolts) {
    p.rect(bx, by, 2, 2, "#28303d");
    p.px(bx, by, "#c6d2e0");
  }
}

// --- Windows, Grilles & Lattice ---

function drawGrille(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  // Outer metal wire frame
  p.box(1, 1, 30, 30, "#2f3844");
  p.box(2, 2, 28, 28, "#7c8896");

  // Crisp metallic cross-grid lattice on transparent background
  for (let i = 7; i <= 25; i += 6) {
    p.vline(i, 2, 28, "#333d4a");
    p.vline(i + 1, 2, 28, "#8a96a6");
    p.hline(2, i, 28, "#333d4a");
    p.hline(2, i + 1, 28, "#8a96a6");
  }
  // Specular glint at grid intersections
  for (let y = 7; y <= 25; y += 6) {
    for (let x = 7; x <= 25; x += 6) {
      p.px(x + 1, y + 1, "#bcc8d6");
    }
  }
}

function drawLattice(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  // Space girder cross-beams on transparent background
  p.rect(0, 14, 32, 4, "#38424f");
  p.hline(0, 15, 32, "#7e8c9e");
  p.hline(0, 17, 32, "#242a33");
  p.rect(14, 0, 4, 32, "#38424f");
  p.vline(15, 0, 32, "#7e8c9e");
  p.vline(17, 0, 32, "#242a33");
  // Diagonal braces
  for (let i = 3; i < 14; i++) {
    p.px(i, i, "#5c6878");
    p.px(31 - i, i, "#5c6878");
    p.px(i, 31 - i, "#5c6878");
    p.px(31 - i, 31 - i, "#5c6878");
  }
  p.rect(13, 13, 6, 6, "#4d5866");
  p.box(13, 13, 6, 6, "#242a33");
  p.px(15, 15, "#a4b2c4");
}

function drawWindow(ctx: CanvasRenderingContext2D, reinforced: boolean, includeGrille = false): void {
  if (includeGrille) {
    drawGrille(ctx);
  }
  const p = makePlotter(ctx);
  // Translucent cyan-tinted glass
  const glassFill = reinforced ? "rgba(110, 210, 245, 0.52)" : "rgba(130, 224, 252, 0.44)";
  p.rect(2, 2, 28, 28, glassFill);

  // Subtle cyan inner edge glow
  p.box(3, 3, 26, 26, "rgba(165, 238, 255, 0.55)");

  // Crisp white diagonal specular glass streaks
  for (let i = 0; i < 9; i++) {
    p.px(6 + i, 14 - i, "rgba(245, 253, 255, 0.78)");
    p.px(7 + i, 14 - i, "rgba(245, 253, 255, 0.42)");
  }
  for (let i = 0; i < 6; i++) {
    p.px(16 + i, 24 - i, "rgba(235, 250, 255, 0.62)");
  }
  for (let i = 0; i < 4; i++) {
    p.px(11 + i, 20 - i, "rgba(255, 255, 255, 0.48)");
  }

  if (reinforced) {
    // Heavy plasteel perimeter frame + corner brackets
    p.box(0, 0, 32, 32, "#242c38");
    p.box(1, 1, 30, 30, "#68778a");
    p.hline(1, 1, 30, "#97a6b8");
    p.vline(1, 1, 30, "#8c9bad");
    p.box(2, 2, 28, 28, "#364150");
    // Corner reinforced gussets
    for (const [cx, cy] of [[1, 1], [27, 1], [1, 27], [27, 27]]) {
      p.rect(cx, cy, 4, 4, "#586678");
      p.box(cx, cy, 4, 4, "#242c38");
      p.px(cx + 1, cy + 1, "#aebcc9");
    }
  } else {
    p.box(0, 0, 32, 32, "#354556");
    p.box(1, 1, 30, 30, "#8ad6f2");
  }
}

// --- Airlocks & Firedoors ---

interface AirlockPalette {
  panel: string;
  panelHi: string;
  panelLo: string;
  stripe: string;
  led: string;
  hazard?: boolean;
  medicalCross?: boolean;
  glass?: boolean;
}

const AIRLOCK_THEMES: Record<string, AirlockPalette> = {
  airlock: { panel: "#7a8796", panelHi: "#9aa7b8", panelLo: "#566170", stripe: "#495463", led: "#3de678" },
  airlock_command: { panel: "#2d64b8", panelHi: "#4884de", panelLo: "#1e4582", stripe: "#e0b84c", led: "#3de678" },
  airlock_engineering: { panel: "#d49b28", panelHi: "#edb947", panelLo: "#966b14", stripe: "#2d333d", led: "#3de678" },
  airlock_medical: { panel: "#dce6ee", panelHi: "#f2f7fa", panelLo: "#b2c2d0", stripe: "#2ca6a4", led: "#3de678", medicalCross: true },
  airlock_security: { panel: "#b83238", panelHi: "#da4d54", panelLo: "#7d1d22", stripe: "#2d333d", led: "#ffaa33" },
  airlock_external: { panel: "#3f4754", panelHi: "#5c6676", panelLo: "#2a303a", stripe: "#e6b32e", led: "#ff5c5c", hazard: true },
};

function drawAirlock(ctx: CanvasRenderingContext2D, state: string, dir: number): void {
  const isGlass = state.endsWith("_glass");
  const baseKey = isGlass ? state.slice(0, -6) : state;
  const theme = AIRLOCK_THEMES[baseKey] ?? AIRLOCK_THEMES.airlock;
  // dir 4 or 8 => E-W passage (rotate 90° so jambs anchor cleanly onto N & S walls)
  const rotDir: 1 | 2 | 4 | 8 = dir === 4 || dir === 8 ? 4 : 1;
  const p = makePlotter(ctx, rotDir);

  // Outer armored steel frame
  p.rect(0, 0, 32, 32, "#222933");
  p.rect(1, 1, 30, 30, "#4b5564");
  // Heavy side wall jamb caps (left & right for N/S passage; top & bottom for E/W)
  p.rect(1, 1, 4, 30, "#626e7f");
  p.vline(1, 1, 30, "#8391a3");
  p.rect(27, 1, 4, 30, "#4d5866");
  p.vline(30, 1, 30, "#2f3742");
  // Top & bottom door tracks
  p.rect(5, 1, 22, 3, "#363f4c");
  p.rect(5, 28, 22, 3, "#363f4c");

  // Twin sliding door leaves (left leaf x=5..15, right leaf x=16..26)
  p.rect(5, 4, 10, 24, theme.panel);
  p.rect(17, 4, 10, 24, theme.panel);
  // Bevel highlights & shadows on leaves
  p.hline(5, 4, 10, theme.panelHi);
  p.vline(5, 4, 24, theme.panelHi);
  p.hline(17, 4, 10, theme.panelHi);
  p.vline(17, 4, 24, theme.panelHi);
  p.hline(5, 27, 10, theme.panelLo);
  p.vline(14, 4, 24, theme.panelLo);
  p.hline(17, 27, 10, theme.panelLo);
  p.vline(26, 4, 24, theme.panelLo);

  // Department accent bands
  if (theme.hazard) {
    for (let y = 5; y <= 8; y++) {
      for (let x = 6; x <= 25; x++) {
        if (x === 15 || x === 16) continue;
        const band = ((x + y) >> 2) & 1;
        p.px(x, y, band === 0 ? "#e6b32e" : "#1e232b");
        p.px(x, 31 - y, band === 0 ? "#e6b32e" : "#1e232b");
      }
    }
  } else {
    p.rect(6, 6, 8, 3, theme.stripe);
    p.rect(18, 6, 8, 3, theme.stripe);
    p.rect(6, 23, 8, 3, theme.stripe);
    p.rect(18, 23, 8, 3, theme.stripe);
  }

  if (isGlass) {
    // Translucent reinforced glass vision panes in each leaf
    p.rect(7, 10, 6, 12, "rgba(110, 212, 245, 0.72)");
    p.rect(19, 10, 6, 12, "rgba(110, 212, 245, 0.72)");
    p.box(6, 9, 8, 14, "#2b3542");
    p.box(18, 9, 8, 14, "#2b3542");
    p.px(8, 12, "#e8faff");
    p.px(9, 11, "#e8faff");
    p.px(20, 12, "#e8faff");
    p.px(21, 11, "#e8faff");
  } else if (theme.medicalCross) {
    // Crisp teal medical cross emblem spanning the door center
    p.rect(11, 14, 10, 4, "#2ca6a4");
    p.rect(14, 11, 4, 10, "#2ca6a4");
  } else {
    // Recessed metallic panel detail in each leaf
    p.box(7, 11, 6, 10, theme.panelLo);
    p.box(19, 11, 6, 10, theme.panelLo);
  }

  // Dark vertical center seam between twin sliding panels
  p.rect(15, 3, 2, 26, "#1a2029");
  // Glowing green/status access indicator lights on jamb & seam
  p.rect(15, 13, 2, 6, theme.led);
  p.px(15, 14, "#d6ffe4");
  p.rect(2, 14, 2, 4, theme.led);
  p.rect(28, 14, 2, 4, theme.led);
}

function drawFiredoor(ctx: CanvasRenderingContext2D, dir: number): void {
  const rotDir: 1 | 2 | 4 | 8 = dir === 4 || dir === 8 ? 4 : 1;
  const p = makePlotter(ctx, rotDir);
  // Crimson shutter frame with industrial warning slats
  p.box(0, 0, 32, 32, "#24191b");
  p.rect(1, 1, 30, 5, "#b83832");
  p.rect(1, 26, 30, 5, "#b83832");
  p.rect(1, 1, 4, 30, "#992c27");
  p.rect(27, 1, 4, 30, "#992c27");
  // Semi-open shutter bars
  p.rect(5, 6, 22, 4, "#5d6672");
  p.rect(5, 22, 22, 4, "#5d6672");
  p.hline(5, 6, 22, "#e6b32e");
  p.hline(5, 25, 22, "#e6b32e");
  p.rect(2, 14, 2, 4, "#ff6b35");
  p.rect(28, 14, 2, 4, "#ff6b35");
}

// --- Computers (4-dir authentic 3/4 CRT terminals) ---

interface ComputerPalette {
  bg: string;
  fg: string;
  hi: string;
  led: string;
}

const COMPUTER_THEMES: Record<string, ComputerPalette> = {
  computer: { bg: "#10323c", fg: "#46d8d0", hi: "#a8fff8", led: "#3de678" },
  computer_comms: { bg: "#0e2f56", fg: "#48c9ff", hi: "#b8f0ff", led: "#48c9ff" },
  computer_crew: { bg: "#0d3824", fg: "#3df288", hi: "#b5ffd4", led: "#3df288" },
  computer_sec: { bg: "#42141a", fg: "#ff5c66", hi: "#ffb8bd", led: "#ff5c66" },
  computer_eng: { bg: "#3b290c", fg: "#ffc845", hi: "#fff0b3", led: "#ffc845" },
};

function drawComputer(ctx: CanvasRenderingContext2D, state: string, dir: number): void {
  const p = makePlotter(ctx);
  const cdir = toCardinalDir(dir);
  const theme = COMPUTER_THEMES[state] ?? COMPUTER_THEMES.computer;

  // Grounded drop shadow
  p.rect(4, 26, 24, 4, "rgba(8, 12, 20, 0.42)");

  if (cdir === 2) {
    // Facing SOUTH (front view: CRT screen + keyboard row visible)
    p.rect(4, 3, 24, 25, "#1d232c");
    // Sloped metallic top hood
    p.rect(5, 4, 22, 5, "#8390a1");
    p.hline(5, 4, 22, "#a3b0c2");
    // Dark CRT bezel
    p.rect(5, 9, 22, 12, "#39424f");
    p.rect(6, 10, 20, 10, "#19202a");
    // Glowing screen
    p.rect(7, 11, 18, 8, theme.bg);
    if (state === "computer_crew") {
      // Green vitals ECG pulse line + status rows
      p.hline(8, 15, 3, theme.fg);
      p.px(11, 14, theme.hi);
      p.px(12, 12, theme.hi);
      p.px(13, 16, theme.fg);
      p.px(14, 15, theme.fg);
      p.hline(15, 15, 4, theme.fg);
      p.px(19, 13, theme.hi);
      p.px(20, 16, theme.fg);
      p.hline(21, 15, 3, theme.fg);
      p.hline(8, 12, 4, "#24a85a");
      p.hline(8, 17, 10, "#24a85a");
    } else if (state === "computer_comms") {
      // Blue/cyan comm wave + header bar
      p.hline(8, 12, 16, theme.hi);
      p.hline(8, 14, 11, theme.fg);
      p.hline(8, 16, 14, theme.fg);
      p.rect(21, 14, 3, 4, theme.hi);
    } else {
      p.hline(8, 12, 12, theme.hi);
      p.hline(8, 14, 15, theme.fg);
      p.hline(8, 16, 9, theme.fg);
      p.hline(8, 18, 13, theme.fg);
    }
    // Keyboard console desk deck
    p.rect(5, 21, 22, 6, "#677485");
    p.hline(5, 21, 22, "#8794a6");
    // Keycap rows
    for (let kx = 7; kx <= 21; kx += 2) {
      p.px(kx, 23, "#2b333f");
      p.px(kx, 25, "#2b333f");
    }
    // Status LEDs
    p.px(24, 23, theme.led);
    p.px(24, 25, "#ff5c5c");
  } else if (cdir === 1) {
    // Facing NORTH (rear of CRT housing with cooling vents)
    p.rect(4, 3, 24, 25, "#1d232c");
    p.rect(5, 4, 22, 3, theme.fg); // subtle screen glow peeking over top
    p.rect(5, 7, 22, 20, "#6c7888");
    p.hline(5, 7, 22, "#92a0b2");
    p.rect(7, 10, 18, 13, "#546070");
    for (let vy = 12; vy <= 20; vy += 2) {
      p.hline(9, vy, 14, "#2b333f");
    }
    p.rect(5, 24, 22, 3, "#495463");
  } else if (cdir === 4) {
    // Facing EAST (screen & keyboard facing right)
    p.rect(4, 4, 24, 24, "#1d232c");
    p.rect(5, 5, 13, 22, "#738091");
    p.hline(5, 5, 13, "#99a7b8");
    p.vline(5, 5, 22, "#8c99ab");
    // Rear cooling slats on west side
    for (let vy = 9; vy <= 21; vy += 3) {
      p.hline(7, vy, 7, "#4b5666");
    }
    // Side bezel + glowing east-facing screen
    p.rect(18, 7, 5, 18, "#252d38");
    p.rect(19, 9, 4, 14, theme.bg);
    p.vline(20, 10, 12, theme.fg);
    p.vline(21, 11, 8, theme.hi);
    // East keyboard tray
    p.rect(23, 8, 4, 16, "#667384");
    for (let ky = 10; ky <= 21; ky += 2) {
      p.px(25, ky, "#2b333f");
    }
    p.px(25, 23, theme.led);
  } else {
    // Facing WEST (screen & keyboard facing left)
    p.rect(4, 4, 24, 24, "#1d232c");
    p.rect(14, 5, 13, 22, "#738091");
    p.hline(14, 5, 13, "#99a7b8");
    for (let vy = 9; vy <= 21; vy += 3) {
      p.hline(18, vy, 7, "#4b5666");
    }
    // West-facing screen
    p.rect(9, 7, 5, 18, "#252d38");
    p.rect(9, 9, 4, 14, theme.bg);
    p.vline(11, 10, 12, theme.fg);
    p.vline(10, 11, 8, theme.hi);
    // West keyboard tray
    p.rect(5, 8, 4, 16, "#667384");
    for (let ky = 10; ky <= 21; ky += 2) {
      p.px(6, ky, "#2b333f");
    }
    p.px(6, 23, theme.led);
  }
}

// --- Chairs (4-dir: backrest on OPPOSITE side of facing dir) ---

function drawChair(ctx: CanvasRenderingContext2D, office: boolean, dir: number): void {
  const p = makePlotter(ctx);
  const cdir = toCardinalDir(dir);

  const seat = office ? "#35537a" : "#515f70";
  const seatHi = office ? "#4b71a3" : "#6c7c91";
  const seatLo = office ? "#233956" : "#3a4554";
  const frame = office ? "#2a313c" : "#8896a8";
  const outline = "#1a2029";

  // Subtle floor shadow
  p.rect(8, 24, 16, 4, "rgba(8, 12, 20, 0.38)");

  // Legs / office casters
  if (office) {
    // 5-point swivel base casters peeking beneath seat
    p.rect(8, 22, 3, 3, "#272e38");
    p.rect(21, 22, 3, 3, "#272e38");
    p.rect(14, 24, 4, 3, "#272e38");
    p.rect(10, 21, 12, 2, "#4b5563");
  } else {
    p.rect(9, 21, 2, 6, "#626e7e");
    p.rect(21, 21, 2, 6, "#626e7e");
    p.px(9, 26, outline);
    p.px(21, 26, outline);
  }

  // Seat cushion base (centered)
  p.rect(8, 11, 16, 12, outline);
  p.rect(9, 12, 14, 10, seat);
  p.hline(9, 12, 14, seatHi);
  p.hline(9, 21, 14, seatLo);

  // Armrests on office chairs
  if (office) {
    if (cdir === 1 || cdir === 2) {
      p.rect(6, 12, 3, 10, outline);
      p.rect(7, 13, 1, 8, "#4b5769");
      p.rect(23, 12, 3, 10, outline);
      p.rect(24, 13, 1, 8, "#4b5769");
    } else {
      p.rect(10, 9, 12, 3, outline);
      p.rect(11, 10, 10, 1, "#4b5769");
      p.rect(10, 21, 12, 3, outline);
      p.rect(11, 22, 10, 1, "#4b5769");
    }
  }

  // Directional backrest (opposite of facing direction!)
  if (cdir === 1) {
    // Facing NORTH => backrest on SOUTH (bottom) edge
    p.rect(8, 18, 16, 6, outline);
    p.rect(9, 19, 14, 4, seatLo);
    p.hline(9, 19, 14, seatHi);
    p.hline(10, 22, 12, frame);
  } else if (cdir === 2) {
    // Facing SOUTH => backrest on NORTH (top) edge
    p.rect(8, 5, 16, 8, outline);
    p.rect(9, 6, 14, 6, seat);
    p.hline(9, 6, 14, seatHi);
    p.hline(9, 11, 14, seatLo);
    if (office) p.rect(12, 4, 8, 3, seatHi);
  } else if (cdir === 4) {
    // Facing EAST => backrest on WEST (left) edge
    p.rect(6, 7, 6, 16, outline);
    p.rect(7, 8, 4, 14, seat);
    p.vline(7, 8, 14, seatHi);
    p.vline(10, 8, 14, seatLo);
  } else {
    // Facing WEST => backrest on EAST (right) edge
    p.rect(20, 7, 6, 16, outline);
    p.rect(21, 8, 4, 14, seat);
    p.vline(21, 8, 14, seatHi);
    p.vline(24, 8, 14, seatLo);
  }
}

// --- Smoothed Tables (16 bitmask states) ---

function drawTableBitmask(ctx: CanvasRenderingContext2D, mask: number): void {
  const p = makePlotter(ctx);
  const connN = (mask & 1) !== 0;
  const connS = (mask & 2) !== 0;
  const connE = (mask & 4) !== 0;
  const connW = (mask & 8) !== 0;

  const x0 = connW ? 0 : 2;
  const x1 = connE ? 32 : 30;
  const y0 = connN ? 0 : 3;
  const y1 = connS ? 32 : 25;

  // Drop shadow & table legs on unconnected south edge
  if (!connS) {
    p.rect(x0 + 1, 28, x1 - x0 - 2, 3, "rgba(8, 12, 20, 0.36)");
    if (!connW) {
      p.rect(x0 + 1, 25, 3, 5, "#242c36");
      p.vline(x0 + 2, 25, 4, "#6f7d8f");
    }
    if (!connE) {
      p.rect(x1 - 4, 25, 3, 5, "#242c36");
      p.vline(x1 - 3, 25, 4, "#6f7d8f");
    }
  }

  // Brushed metallic tabletop
  p.rect(x0, y0, x1 - x0, y1 - y0, "#99a7b7");
  // Subtle surface grain
  p.hline(x0 + 3, Math.min(y1 - 4, y0 + 5), Math.max(0, x1 - x0 - 6), "#a6b4c4");
  p.hline(x0 + 4, Math.min(y1 - 3, y0 + 11), Math.max(0, x1 - x0 - 9), "#8f9dad");

  // Outer borders & specular bevels on unconnected edges
  if (!connN) {
    p.hline(x0, y0, x1 - x0, "#242c36");
    p.hline(connW ? 0 : x0 + 1, y0 + 1, (connE ? 32 : x1 - 1) - (connW ? 0 : x0 + 1), "#c4d0de");
  }
  if (!connW) {
    p.vline(x0, y0, y1 - y0, "#242c36");
    p.vline(x0 + 1, connN ? 0 : y0 + 1, (connS ? 32 : y1 - 1) - (connN ? 0 : y0 + 1), "#b5c2d1");
  }
  if (!connE) {
    p.vline(x1 - 1, y0, y1 - y0, "#242c36");
    p.vline(x1 - 2, connN ? 0 : y0 + 1, (connS ? 32 : y1 - 1) - (connN ? 0 : y0 + 1), "#758394");
  }
  if (!connS) {
    // Table front drop lip
    p.hline(x0 + (connW ? 0 : 1), y1 - 3, x1 - x0 - (connW ? 0 : 1) - (connE ? 0 : 1), "#728091");
    p.rect(x0, y1 - 2, x1 - x0, 2, "#596575");
    p.hline(x0, y1, x1 - x0, "#242c36");
    if (!connW) p.vline(x0, y1 - 2, 3, "#242c36");
    if (!connE) p.vline(x1 - 1, y1 - 2, 3, "#242c36");
  }
}

// --- Wall Fixtures (Lights, APC, Alarms) ---

function drawLight(ctx: CanvasRenderingContext2D, dir: number): void {
  const p = makePlotter(ctx, toCardinalDir(dir));
  // Subtle warm halo radiating from fluorescent bulb
  p.rect(6, 2, 20, 8, "rgba(255, 244, 184, 0.22)");
  p.rect(8, 3, 16, 5, "rgba(255, 248, 204, 0.34)");
  // Wall mounting bracket flush against top edge (y=0..4)
  p.rect(7, 0, 18, 5, "#252c36");
  p.rect(8, 0, 3, 4, "#677586");
  p.rect(21, 0, 3, 4, "#677586");
  // Glowing warm cream-yellow fluorescent tube
  p.rect(10, 1, 12, 3, "#fff4b8");
  p.hline(11, 2, 10, "#ffffff");
}

function drawApc(ctx: CanvasRenderingContext2D, dir: number): void {
  const p = makePlotter(ctx, toCardinalDir(dir));
  // Mounted flush toward wall edge (top edge in canonical dir=1)
  p.rect(7, 1, 18, 14, "#1d232c");
  p.rect(8, 2, 16, 12, "#808d9e");
  p.hline(8, 2, 16, "#a6b3c4");
  p.hline(8, 13, 16, "#576373");
  // Dark screen faceplate
  p.rect(10, 4, 12, 5, "#1d2733");
  // Glowing green, blue, yellow status LEDs
  p.rect(11, 5, 2, 2, "#3de678");
  p.rect(15, 5, 2, 2, "#4ab8ff");
  p.rect(19, 5, 2, 2, "#ffd24a");
  // Power toggle bar
  p.rect(10, 10, 8, 2, "#394452");
  p.rect(19, 10, 3, 2, "#3de678");
}

function drawAirAlarm(ctx: CanvasRenderingContext2D, dir: number): void {
  const p = makePlotter(ctx, toCardinalDir(dir));
  p.rect(9, 1, 14, 11, "#1d232c");
  p.rect(10, 2, 12, 9, "#9aa8b8");
  p.rect(11, 4, 10, 4, "#153242");
  p.hline(12, 5, 8, "#4cc9f0");
  p.px(12, 9, "#3de678");
  p.px(15, 9, "#4cc9f0");
}

function drawFireAlarm(ctx: CanvasRenderingContext2D, dir: number): void {
  const p = makePlotter(ctx, toCardinalDir(dir));
  p.rect(10, 1, 12, 11, "#261518");
  p.rect(11, 2, 10, 9, "#c4353c");
  p.rect(13, 4, 6, 5, "#e6eef5");
  p.hline(14, 6, 4, "#c4353c");
  p.px(18, 3, "#ffd24a");
}

// --- Closets, Crates, Vending, Beds, Power & Atmos Components ---

function drawCloset(ctx: CanvasRenderingContext2D, state: string): void {
  const p = makePlotter(ctx);
  let body = "#7b8899";
  let hi = "#9aa7b8";
  let lo = "#556170";
  let stripe = "#475261";
  let led = "#3de678";

  if (state === "closet_medical") {
    body = "#dce6ee"; hi = "#f2f7fa"; lo = "#adbcc9"; stripe = "#2ca6a4";
  } else if (state === "closet_command") {
    body = "#2f5da8"; hi = "#487ed1"; lo = "#1f3f75"; stripe = "#e0b84c";
  } else if (state === "closet_engineering") {
    body = "#c99224"; hi = "#e8b446"; lo = "#8c6211"; stripe = "#2f3540";
  } else if (state === "closet_security") {
    body = "#ad3036"; hi = "#d44a50"; lo = "#731c20"; stripe = "#2d333d"; led = "#ffaa33";
  }

  // Ground shadow
  p.rect(5, 27, 22, 3, "rgba(8, 12, 20, 0.42)");
  // Locker silhouette
  p.rect(6, 3, 20, 26, "#1b212a");
  p.rect(7, 4, 18, 24, body);
  p.hline(7, 4, 18, hi);
  p.vline(7, 4, 24, hi);
  p.hline(7, 27, 18, lo);
  p.vline(24, 4, 24, lo);

  // Top louver vents
  p.hline(10, 7, 12, lo);
  p.hline(10, 9, 12, lo);
  p.hline(10, 11, 12, lo);

  // Department horizontal accent band
  p.rect(7, 14, 18, 3, stripe);

  // Door seam & vertical chrome handle + lock LED
  p.vline(21, 5, 22, lo);
  p.rect(19, 18, 2, 5, "#dce6f2");
  p.px(19, 18, "#ffffff");
  p.rect(10, 19, 2, 2, led);
}

function drawCrate(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(4, 26, 24, 3, "rgba(8, 12, 20, 0.42)");
  p.rect(4, 6, 24, 22, "#1c222b");
  p.rect(5, 7, 22, 20, "#6d7a8a");
  p.hline(5, 7, 22, "#92a0b2");
  p.rect(7, 10, 18, 14, "#546070");
  p.hline(7, 14, 18, "#3e4856");
  p.hline(7, 19, 18, "#3e4856");
  p.rect(13, 12, 6, 3, "#d9a226");
}

function drawVending(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(4, 27, 24, 3, "rgba(8, 12, 20, 0.42)");
  p.rect(5, 2, 22, 27, "#1a2029");
  p.rect(6, 3, 20, 25, "#3b5678");
  p.hline(6, 3, 20, "#5e82ad");
  // Header sign bar
  p.rect(8, 5, 16, 3, "#4cc9f0");
  p.hline(9, 6, 14, "#d4f7ff");
  // Illuminated stocked glass window
  p.rect(7, 9, 13, 12, "#152536");
  p.box(7, 9, 13, 12, "#24364a");
  // Product shelves & colorful stocked items
  const shelfCols = [
    ["#ff5c66", "#ffd24a", "#4cc9f0", "#3de678"],
    ["#4cc9f0", "#ff9442", "#e8eef5", "#ff5c66"],
    ["#3de678", "#ffd24a", "#a66cff", "#4cc9f0"],
  ];
  for (let row = 0; row < 3; row++) {
    const sy = 10 + row * 4;
    p.hline(8, sy + 2, 11, "#4e6278");
    for (let col = 0; col < 4; col++) {
      p.rect(8 + col * 3, sy, 2, 2, shelfCols[row][col]);
    }
  }
  // Keypad & coin panel
  p.rect(21, 9, 4, 12, "#263447");
  p.px(22, 11, "#3de678");
  p.px(22, 13, "#ffd24a");
  p.rect(22, 16, 2, 3, "#8a99ad");
  // Bottom dispense chute
  p.rect(8, 23, 12, 4, "#1c2430");
  p.hline(9, 24, 10, "#4e5d70");
}

function drawBed(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(5, 27, 22, 3, "rgba(8, 12, 20, 0.36)");
  // Steel tubular frame
  p.rect(5, 3, 22, 25, "#1e252e");
  p.rect(6, 4, 20, 23, "#8a96a6");
  p.hline(6, 4, 20, "#aebbc9");
  // Crisp white sheet & pillow at head
  p.rect(7, 6, 18, 20, "#e6eef5");
  p.rect(9, 7, 14, 5, "#ffffff");
  p.hline(9, 11, 14, "#c0cedb");
  p.box(8, 6, 16, 6, "#c8d5e2");
  // Folded teal/blue medical blanket
  p.rect(7, 13, 18, 13, "#2f7e9c");
  p.hline(7, 13, 18, "#d4e2ec"); // crisp white turned-down sheet cuff
  p.hline(7, 14, 18, "#47a3c4");
  p.hline(7, 24, 18, "#215c73");
  p.vline(24, 14, 12, "#215c73");
  // Steel foot rail
  p.rect(6, 25, 20, 2, "#6c7888");
}

function drawSmes(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(3, 27, 26, 3, "rgba(8, 12, 20, 0.44)");
  p.rect(3, 3, 26, 25, "#1a2029");
  p.rect(4, 4, 24, 23, "#546070");
  p.hline(4, 4, 24, "#7a8899");
  // Copper coil fins
  for (let x = 6; x <= 14; x += 3) {
    p.rect(x, 7, 2, 16, "#c97a2b");
    p.vline(x, 7, 16, "#eb9d49");
  }
  // Charge meter bar
  p.rect(18, 7, 8, 16, "#1a222c");
  p.rect(20, 9, 4, 3, "#3de678");
  p.rect(20, 13, 4, 3, "#ffd24a");
  p.rect(20, 17, 4, 3, "#ff9442");
  p.rect(6, 24, 20, 2, "#d9a226");
}

function drawPowerTerminal(ctx: CanvasRenderingContext2D, dir: number): void {
  const p = makePlotter(ctx, toCardinalDir(dir));
  p.rect(9, 10, 14, 14, "#1c222b");
  p.rect(10, 11, 12, 12, "#6a7686");
  p.rect(12, 13, 8, 8, "#c97a2b");
  p.rect(14, 15, 4, 4, "#f2c94c");
  p.rect(14, 4, 4, 7, "#8a96a6");
}

function drawAtmosVent(ctx: CanvasRenderingContext2D, isScrubber: boolean): void {
  const p = makePlotter(ctx);
  const accent = isScrubber ? "#ef476f" : "#4cc9f0";
  const accentDark = isScrubber ? "#8c1d38" : "#1d6e8a";
  p.rect(7, 7, 18, 18, "#1e252e");
  p.rect(8, 8, 16, 16, "#788596");
  p.box(8, 8, 16, 16, accent);
  p.rect(10, 10, 12, 12, "#242c38");
  // Louver slots
  for (let y = 11; y <= 20; y += 3) {
    p.hline(11, y, 10, "#5e6b7c");
    p.hline(11, y + 1, 10, accentDark);
  }
  p.px(9, 9, "#e8f8ff");
}

function drawDisposalBin(ctx: CanvasRenderingContext2D): void {
  const p = makePlotter(ctx);
  p.rect(5, 26, 22, 3, "rgba(8, 12, 20, 0.4)");
  p.rect(6, 5, 20, 22, "#1c222b");
  p.rect(7, 6, 18, 20, "#687a8c");
  p.hline(7, 6, 18, "#8da2b8");
  // Top disposal chute slot
  p.rect(9, 9, 14, 7, "#1e2630");
  p.hline(10, 10, 12, "#3a4859");
  // Yellow hazard label + status dot
  p.rect(10, 19, 12, 4, "#d9a226");
  p.hline(11, 21, 10, "#242930");
  p.rect(20, 7, 2, 2, "#3de678");
}

// --- Smart Infrastructure: Cables, Atmos Pipes, Disposals ---

function drawCable(ctx: CanvasRenderingContext2D, segState: string, hexColor: string): void {
  const p = makePlotter(ctx);
  const parts = segState
    .split("-")
    .map((s) => Number(s.trim()))
    .filter((n) => Number.isInteger(n) && n >= 0 && n <= 10);

  const dirs = parts.length > 0 ? parts : [4, 8];
  const border = "#1b2029";
  const dark = shadeHex(hexColor, 0.68);
  const hi = tintWhiteHex(hexColor, 0.45);

  const drawArmPass = (thickness: number, col: string) => {
    const half = Math.floor(thickness / 2);
    const c = 15 - half;
    // Always cover center hub
    p.rect(c, c, thickness, thickness, col);

    for (let i = 0; i < dirs.length; i++) {
      const d = dirs[i];
      if (d === 0) {
        // Knot hub slightly wider
        p.rect(c - 1, c - 1, thickness + 2, thickness + 2, col);
      } else if (d === 1) {
        p.rect(c, 0, thickness, 15 + half + 1, col);
      } else if (d === 2) {
        p.rect(c, c, thickness, 32 - c, col);
      } else if (d === 4) {
        p.rect(c, c, 32 - c, thickness, col);
      } else if (d === 8) {
        p.rect(0, c, 15 + half + 1, thickness, col);
      } else {
        // Diagonal cable (5=NE, 6=SE, 9=NW, 10=SW)
        const sx = (d & 4) ? 1 : -1;
        const sy = (d & 2) ? 1 : -1;
        for (let step = 0; step <= 16; step++) {
          p.rect(15 + sx * step - half, 15 + sy * step - half, thickness, thickness, col);
        }
      }
    }
  };

  // Pass 1: Dark insulated outer sheath (5px)
  drawArmPass(5, border);
  // Pass 2: Shaded insulation base (3px)
  drawArmPass(3, dark);
  // Pass 3: Bright colored core (3px inset / 2px)
  drawArmPass(2, hexColor);
  // Pass 4: Specular centerline highlight (1px)
  drawArmPass(1, hi);
}

function pipeNetHex(net: string): string {
  if (net.startsWith("#")) return net;
  switch (net) {
    case "supply": return "#4cc9f0";
    case "scrubbers": return "#ef476f";
    case "orange": return "#f59e0b";
    case "yellow": return "#f2c94c";
    case "cyan": return "#38d9e8";
    case "blue": return "#4a9eff";
    case "red": return "#e85454";
    case "green": return "#4ad982";
    case "purple": return "#a66cff";
    case "general":
    default:
      return "#74b88a";
  }
}

function pipeArmMask(shape: string, dir: number): number {
  if (shape === "manifold4w") return 15;
  if (shape === "manifold") {
    const c = toCardinalDir(dir);
    return 15 & ~c;
  }
  if (dir === 5 || dir === 6 || dir === 9 || dir === 10) return dir;
  if (dir === 4 || dir === 8) return 4 | 8; // E-W
  return 1 | 2; // N-S
}

function drawAtmosPipe(ctx: CanvasRenderingContext2D, net: string, shape: string, pipingLayer: number, dir: number): void {
  const p = makePlotter(ctx);
  const hex = pipeNetHex(net);
  const outline = "#18202b";
  const dark = shadeHex(hex, 0.58);
  const hi = tintWhiteHex(hex, 0.48);

  // TGStation-style layer offset so layers 1..5 run cleanly side-by-side without colliding!
  const clampedLayer = Math.max(1, Math.min(5, pipingLayer));
  const offset = (clampedLayer - 3) * 6; // L1=3 (0..5), L2=9 (6..11), L3=15 (12..17), L4=21 (18..23), L5=27 (24..29)
  const cx = 15 + offset;
  const cy = 15 + offset;

  const mask = pipeArmMask(shape, dir);
  const hasN = (mask & 1) !== 0;
  const hasS = (mask & 2) !== 0;
  const hasE = (mask & 4) !== 0;
  const hasW = (mask & 8) !== 0;

  const drawLayer = (width: number, col: string, shift = 0) => {
    const startX = cx - Math.floor(width / 2) + shift;
    const startY = cy - Math.floor(width / 2) + shift;
    p.rect(startX, startY, width, width, col);
    if (hasN) p.rect(startX, 0, width, startY + width, col);
    if (hasS) p.rect(startX, startY, width, 32 - startY, col);
    if (hasW) p.rect(0, startY, startX + width, width, col);
    if (hasE) p.rect(startX, startY, 32 - startX, width, col);
  };

  // 4px cylindrical shaded pipe inside 6px dark casing
  drawLayer(6, outline);
  drawLayer(4, dark);
  drawLayer(3, hex);
  drawLayer(1, hi, 0);

  // Subtle flange collars near tile edges
  if (hasN && cy > 4) p.rect(cx - 3, 2, 6, 2, dark);
  if (hasS && cy < 27) p.rect(cx - 3, 28, 6, 2, dark);
  if (hasW && cx > 4) p.rect(2, cy - 3, 2, 6, dark);
  if (hasE && cx < 27) p.rect(28, cy - 3, 2, 6, dark);
}

function disposalArmMask(kind: string, dir: number): number {
  if (kind === "junction") {
    switch (toCardinalDir(dir)) {
      case 1: return 1 | 2 | 4; // N, S, E
      case 2: return 1 | 2 | 8; // N, S, W
      case 4: return 4 | 8 | 2; // E, W, S
      case 8: return 4 | 8 | 1; // E, W, N
    }
  }
  if (dir === 5 || dir === 6 || dir === 9 || dir === 10) return dir;
  if (dir === 4 || dir === 8) return 4 | 8;
  return 1 | 2;
}

function drawDisposalPipe(ctx: CanvasRenderingContext2D, kind: string, dir: number): void {
  const p = makePlotter(ctx);
  const mask = disposalArmMask(kind, dir);
  const hasN = (mask & 1) !== 0;
  const hasS = (mask & 2) !== 0;
  const hasE = (mask & 4) !== 0;
  const hasW = (mask & 8) !== 0;

  const drawPass = (w: number, col: string, shift = 0) => {
    const s = 16 - Math.floor(w / 2) + shift;
    p.rect(s, s, w, w, col);
    if (hasN) p.rect(s, 0, w, s + w, col);
    if (hasS) p.rect(s, s, w, 32 - s, col);
    if (hasW) p.rect(0, s, s + w, w, col);
    if (hasE) p.rect(s, s, 32 - s, w, col);
  };

  // Wide 7px industrial steel chute (9px with 1px dark border)
  drawPass(9, "#22272f");
  drawPass(7, "#505863");
  drawPass(5, "#6f7885");
  drawPass(2, "#929cab", -1);

  // Rust-steel bolted flange rings along arms
  const drawHFlange = (y: number) => {
    p.rect(11, y, 10, 3, "#252a33");
    p.rect(12, y + 1, 8, 1, "#9a7254");
    p.px(12, y + 1, "#c49c7c");
    p.px(19, y + 1, "#634834");
  };
  const drawVFlange = (x: number) => {
    p.rect(x, 11, 3, 10, "#252a33");
    p.rect(x + 1, 12, 1, 8, "#9a7254");
    p.px(x + 1, 12, "#c49c7c");
    p.px(x + 1, 19, "#634834");
  };

  if (hasN) drawHFlange(3);
  if (hasS) drawHFlange(26);
  if (hasW) drawVFlange(3);
  if (hasE) drawVFlange(26);

  if (kind === "trunk") {
    // Center bolted chute intake hub
    p.rect(10, 10, 12, 12, "#22272f");
    p.rect(11, 11, 10, 10, "#8a664b");
    p.rect(13, 13, 6, 6, "#363e4a");
    p.px(12, 12, "#c49c7c");
    p.px(19, 12, "#c49c7c");
    p.px(12, 19, "#c49c7c");
    p.px(19, 19, "#c49c7c");
  }
}

// --- Mobs (Spaceman Crewman, 4-dir) ---

function drawHuman(ctx: CanvasRenderingContext2D, state: string, dir: number): void {
  const p = makePlotter(ctx);
  const cdir = toCardinalDir(dir);

  let suit = "#7e8c9c";
  let suitHi = "#9aa8ba";
  let suitLo = "#566270";
  if (state === "human_command") {
    suit = "#2c5aa0"; suitHi = "#4478c9"; suitLo = "#1c3b6b";
  } else if (state === "human_medical") {
    suit = "#d8e4ed"; suitHi = "#f0f7fc"; suitLo = "#a8b8c7";
  } else if (state === "human_eng") {
    suit = "#d49b28"; suitHi = "#f0bc4d"; suitLo = "#8f6514";
  } else if (state === "human_sec") {
    suit = "#b33036"; suitHi = "#d94c52"; suitLo = "#751b1f";
  }

  const skin = "#f0c4a0";
  const skinLo = "#d4a17d";
  const hair = "#4a3222";
  const hairHi = "#694934";
  const outline = "#181d26";

  // Ground shadow under boots
  p.rect(10, 27, 12, 3, "rgba(8, 12, 20, 0.42)");

  // Head silhouette (centered x=12..19, y=4..11)
  p.rect(11, 3, 10, 9, outline);
  p.rect(12, 4, 8, 7, skin);
  p.hline(12, 10, 8, skinLo);

  // Hair + directional eyes
  if (cdir === 2) {
    // Facing SOUTH
    p.rect(12, 4, 8, 3, hair);
    p.hline(13, 4, 5, hairHi);
    p.px(12, 7, hair);
    p.px(19, 7, hair);
    p.px(14, 8, "#1b2430");
    p.px(17, 8, "#1b2430");
  } else if (cdir === 1) {
    // Facing NORTH (back of head)
    p.rect(12, 4, 8, 6, hair);
    p.hline(13, 4, 6, hairHi);
  } else if (cdir === 4) {
    // Facing EAST
    p.rect(12, 4, 8, 3, hair);
    p.rect(12, 6, 3, 4, hair);
    p.px(18, 8, "#1b2430");
  } else {
    // Facing WEST
    p.rect(12, 4, 8, 3, hair);
    p.rect(17, 6, 3, 4, hair);
    p.px(13, 8, "#1b2430");
  }

  // Torso & Jumpsuit (y=12..20)
  p.rect(10, 11, 12, 10, outline);
  p.rect(11, 12, 10, 8, suit);
  p.hline(11, 12, 10, suitHi);
  p.vline(11, 12, 8, suitHi);
  p.vline(20, 12, 8, suitLo);
  // Collar & chest badge
  p.rect(14, 12, 4, 2, "#dbe6f2");
  if (cdir === 2) {
    p.rect(17, 14, 2, 2, "#ffd24a");
  }

  // Arms & hands
  p.rect(8, 12, 3, 8, outline);
  p.rect(9, 13, 1, 5, suit);
  p.px(9, 18, skin);
  p.rect(21, 12, 3, 8, outline);
  p.rect(22, 13, 1, 5, suitLo);
  p.px(22, 18, skin);

  // Tactical belt + brass buckle
  p.rect(11, 19, 10, 2, "#2c333f");
  p.rect(15, 19, 2, 2, "#e0b84c");

  // Legs (y=21..25)
  p.rect(11, 21, 10, 5, outline);
  p.rect(12, 21, 3, 4, suit);
  p.rect(17, 21, 3, 4, suitLo);
  p.vline(15, 21, 5, outline);
  p.vline(16, 21, 5, outline);

  // Dark space boots (y=25..28)
  p.rect(11, 25, 5, 4, outline);
  p.rect(12, 26, 3, 2, "#2f3745");
  p.px(12, 26, "#546072");
  p.rect(16, 25, 5, 4, outline);
  p.rect(17, 26, 3, 2, "#2f3745");
  p.px(17, 26, "#546072");
}

// --- Decals & Landmarks ---

function drawDecal(ctx: CanvasRenderingContext2D, state: string, dir: number): void {
  const p = makePlotter(ctx, toCardinalDir(dir));
  if (state === "decal_hazard") {
    // Crisp yellow/black hazard caution strip along the tile edge
    for (let y = 1; y <= 5; y++) {
      for (let x = 0; x < 32; x++) {
        const band = ((x + y) >> 2) & 1;
        p.px(x, y, band === 0 ? "rgba(230, 179, 46, 0.90)" : "rgba(28, 32, 40, 0.85)");
      }
    }
    p.hline(0, 6, 32, "rgba(20, 24, 30, 0.72)");
    return;
  }

  let col = "rgba(230, 179, 46, 0.85)";
  if (state === "decal_blue") col = "rgba(64, 140, 232, 0.85)";
  else if (state === "decal_teal") col = "rgba(44, 178, 176, 0.85)";
  else if (state === "decal_red") col = "rgba(218, 66, 74, 0.85)";

  p.rect(0, 1, 32, 4, col);
  p.hline(0, 5, 32, "rgba(20, 26, 36, 0.45)");
}

function drawLandmark(ctx: CanvasRenderingContext2D, state: string): void {
  const p = makePlotter(ctx);
  const isStart = state === "landmark_start";
  const border = isStart ? "#3df288" : state === "spawner" ? "#c078ff" : "#4cc9f0";

  // Translucent badge backdrop
  p.rect(4, 4, 24, 24, "rgba(14, 24, 40, 0.74)");
  p.box(4, 4, 24, 24, border);
  // Crisp corner reticle ticks
  p.rect(2, 2, 4, 1, border); p.rect(2, 2, 1, 4, border);
  p.rect(26, 2, 4, 1, border); p.rect(29, 2, 1, 4, border);
  p.rect(2, 29, 4, 1, border); p.rect(2, 26, 1, 4, border);
  p.rect(26, 29, 4, 1, border); p.rect(29, 26, 1, 4, border);

  if (isStart) {
    // Crisp pixel-art 'S' glyph
    p.hline(12, 10, 8, "#e6fff0");
    p.rect(11, 11, 2, 4, "#e6fff0");
    p.hline(12, 15, 8, "#e6fff0");
    p.rect(19, 16, 2, 4, "#e6fff0");
    p.hline(12, 20, 8, "#e6fff0");
  } else {
    // Reticle crosshair + center beacon diamond
    p.hline(9, 16, 4, border);
    p.hline(19, 16, 4, border);
    p.vline(16, 9, 4, border);
    p.vline(16, 19, 4, border);
    p.rect(14, 14, 4, 4, "#eef6ff");
  }
}

// --- Sprite Dispatcher & Lazy Cache ---

function createSpriteCanvas(draw: (ctx: CanvasRenderingContext2D) => void): SpriteEntry | undefined {
  if (typeof document === "undefined" || typeof document.createElement !== "function") {
    return undefined;
  }
  const canvas = document.createElement("canvas");
  canvas.width = 32;
  canvas.height = 32;
  let ctx: CanvasRenderingContext2D | null = null;
  try {
    ctx = canvas.getContext("2d");
  } catch {
    return undefined;
  }
  if (!ctx) return undefined;
  ctx.imageSmoothingEnabled = false;
  draw(ctx);
  return {
    source: canvas,
    sx: 0,
    sy: 0,
    sw: 32,
    sh: 32,
    width: 32,
    height: 32,
    u0: 0,
    v0: 0,
    u1: 1,
    v1: 1,
  };
}

function renderBuiltinSprite(icon: string, state: string, dir: number): SpriteEntry | undefined {
  if (icon === BUILTIN_ICON_TURFS) {
    if (state === "space" || state.startsWith("space:")) {
      return createSpriteCanvas((ctx) => drawSpace(ctx, state));
    }
    if (state === "floor_iron") return createSpriteCanvas(drawFloorIron);
    if (state === "floor_dark") return createSpriteCanvas(drawFloorDark);
    if (state === "floor_white") return createSpriteCanvas(drawFloorWhite);
    if (state === "floor_plating") return createSpriteCanvas(drawFloorPlating);
    if (state === "floor_hazard") return createSpriteCanvas(drawFloorHazard);
    if (state === "floor_engine") return createSpriteCanvas(drawFloorEngine);
    if (state === "floor_catwalk") return createSpriteCanvas((ctx) => drawFloorCatwalk(ctx, false));

    const wallMatch = /^(r?wall)-(\d+)$/.exec(state);
    if (wallMatch) {
      const reinforced = wallMatch[1] === "rwall";
      const mask = Number(wallMatch[2]) & 15;
      return createSpriteCanvas((ctx) => drawWallBitmask(ctx, mask, reinforced));
    }
    return undefined;
  }

  if (icon === BUILTIN_ICON_OBJS) {
    if (state === "grille") return createSpriteCanvas(drawGrille);
    if (state === "lattice") return createSpriteCanvas(drawLattice);
    if (state === "catwalk") return createSpriteCanvas((ctx) => drawFloorCatwalk(ctx, true));
    if (state === "window") return createSpriteCanvas((ctx) => drawWindow(ctx, false, false));
    if (state === "window_reinforced") return createSpriteCanvas((ctx) => drawWindow(ctx, true, false));
    if (state === "window_spawner") return createSpriteCanvas((ctx) => drawWindow(ctx, true, true));
    if (state === "firedoor") return createSpriteCanvas((ctx) => drawFiredoor(ctx, dir));
    if (state.startsWith("airlock")) return createSpriteCanvas((ctx) => drawAirlock(ctx, state, dir));
    if (state.startsWith("computer")) return createSpriteCanvas((ctx) => drawComputer(ctx, state, dir));
    if (state === "chair" || state === "chair_office") {
      return createSpriteCanvas((ctx) => drawChair(ctx, state === "chair_office", dir));
    }
    const tableMatch = /^table-(\d+)$/.exec(state);
    if (tableMatch) {
      const mask = Number(tableMatch[1]) & 15;
      return createSpriteCanvas((ctx) => drawTableBitmask(ctx, mask));
    }
    if (state === "light") return createSpriteCanvas((ctx) => drawLight(ctx, dir));
    if (state === "apc") return createSpriteCanvas((ctx) => drawApc(ctx, dir));
    if (state === "airalarm") return createSpriteCanvas((ctx) => drawAirAlarm(ctx, dir));
    if (state === "firealarm") return createSpriteCanvas((ctx) => drawFireAlarm(ctx, dir));
    if (state === "crate") return createSpriteCanvas(drawCrate);
    if (state.startsWith("closet")) return createSpriteCanvas((ctx) => drawCloset(ctx, state));
    if (state === "vending") return createSpriteCanvas(drawVending);
    if (state === "bed") return createSpriteCanvas(drawBed);
    if (state === "smes") return createSpriteCanvas(drawSmes);
    if (state === "power_terminal") return createSpriteCanvas((ctx) => drawPowerTerminal(ctx, dir));
    if (state === "vent_pump") return createSpriteCanvas((ctx) => drawAtmosVent(ctx, false));
    if (state === "vent_scrubber") return createSpriteCanvas((ctx) => drawAtmosVent(ctx, true));
    if (state === "disposal_bin") return createSpriteCanvas(drawDisposalBin);
    if (state.startsWith("decal_")) return createSpriteCanvas((ctx) => drawDecal(ctx, state, dir));
    if (state === "landmark" || state === "landmark_start" || state === "spawner") {
      return createSpriteCanvas((ctx) => drawLandmark(ctx, state));
    }
    return undefined;
  }

  if (icon === BUILTIN_ICON_PIPES) {
    if (state.startsWith("cable:")) {
      const rest = state.slice(6);
      const colon = rest.lastIndexOf(":");
      const seg = colon >= 0 ? rest.slice(0, colon) : rest;
      const hex = colon >= 0 ? rest.slice(colon + 1) : "#f2c94c";
      return createSpriteCanvas((ctx) => drawCable(ctx, seg, hex));
    }
    if (state.startsWith("pipe:")) {
      const parts = state.split(":");
      const net = parts[1] || "general";
      const shape = parts[2] || "smart";
      const pLayer = Number(parts[3]) || 2;
      return createSpriteCanvas((ctx) => drawAtmosPipe(ctx, net, shape, pLayer, dir));
    }
    if (state.startsWith("disposal:")) {
      const kind = state.slice(9) || "segment";
      return createSpriteCanvas((ctx) => drawDisposalPipe(ctx, kind, dir));
    }
    return undefined;
  }

  if (icon === BUILTIN_ICON_MOBS) {
    if (state.startsWith("human")) {
      return createSpriteCanvas((ctx) => drawHuman(ctx, state, dir));
    }
    return undefined;
  }

  return undefined;
}

function isDirectionalBuiltin(icon: string, state: string): boolean {
  if (icon === BUILTIN_ICON_TURFS) return false;
  if (icon === BUILTIN_ICON_MOBS) return true;
  if (icon === BUILTIN_ICON_PIPES) return !state.startsWith("cable:");
  if (icon === BUILTIN_ICON_OBJS) {
    return (
      state.startsWith("airlock") ||
      state === "firedoor" ||
      state.startsWith("computer") ||
      state === "chair" ||
      state === "chair_office" ||
      state === "light" ||
      state === "apc" ||
      state === "airalarm" ||
      state === "firealarm" ||
      state === "power_terminal" ||
      state.startsWith("decal_")
    );
  }
  return false;
}

export function getBuiltinSprite(visual: ResolvedVisual): SpriteEntry | undefined {
  if (!isBuiltinIcon(visual.icon)) return undefined;

  const effectiveDir = isDirectionalBuiltin(visual.icon, visual.state) ? visual.dir : 2;
  const cacheKey = `${visual.icon}\0${visual.state}\0${effectiveDir}`;
  if (spriteCache.has(cacheKey)) {
    return spriteCache.get(cacheKey) ?? undefined;
  }

  const entry = renderBuiltinSprite(visual.icon, visual.state, effectiveDir);
  if (entry) {
    if (spriteCache.size >= MAX_BUILTIN_CACHE) {
      const oldest = spriteCache.keys().next().value;
      if (oldest !== undefined) spriteCache.delete(oldest);
    }
    spriteCache.set(cacheKey, entry);
  }
  return entry;
}
