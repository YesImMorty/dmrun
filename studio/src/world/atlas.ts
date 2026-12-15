import { parseColorMatrix } from "./color-matrix";
import { BYOND_DIRS_4, BYOND_DIRS_8, dmiSlotIndex, dmiSlotRect } from "../pixel-core";
import type { WorkbenchScript } from "../load-tools";
import type { Sheet, State } from "../types";
import {
  getBuiltinSheetStates,
  getBuiltinSprite,
  hasBuiltinState,
  isBuiltinIcon,
  resolveBuiltinVisual,
} from "./builtin-sprites";
import type { PrefabDto, ProjectIndexV2, TypeMeta } from "./project-types";

export interface SpriteEntry {
  source: HTMLCanvasElement | HTMLImageElement | ImageBitmap;
  sx: number;
  sy: number;
  sw: number;
  sh: number;
  width: number;
  height: number;
  atlasPage?: number;
  u0?: number;
  v0?: number;
  u1?: number;
  v1?: number;
}

export interface ResolvedVisual {
  icon: string;
  state: string;
  dir: number;
  color: [number, number, number, number];
  matrix?: number[];
  layer: number;
  plane: number;
  pixelX: number;
  pixelY: number;
  invisibility: number;
  gagsConfig?: string | null;
  gagsColors?: string | null;
}

export interface AtlasApiClient {
  token: string;
  bridgeToken: string;
  onUnauthorized: () => void;
  request<T>(
    path: string,
    options?: {
      method?: string;
      query?: Record<string, string | number | undefined>;
      body?: object;
      signal?: AbortSignal;
      wrap?: string;
      allowFailure?: boolean;
    },
  ): Promise<T>;
}

const HOST_API: AtlasApiClient | undefined =
  typeof document !== "undefined"
    ? (document.currentScript as WorkbenchScript | null)?.services?.api
    : undefined;

const MAX_SHEETS = 512;
const MAX_SHEET_PIXELS = 48 * 1024 * 1024;
const MAX_GAGS_PIXELS = 8 * 1024 * 1024;
const MAX_SPRITES_PER_SHEET = 2048;
const MAX_GAGS_CACHE = 2048;
const MAX_CONCURRENT_SHEETS = 6;
const MAX_SHEET_DIMENSION = 16384;
const MAX_SPRITE_DIMENSION = 1024;
const GAGS_DEBOUNCE_MS = 25;
const GAGS_BATCH_SIZE = 32;

const NAMED_COLORS: Record<string, readonly [number, number, number]> = {
  black: [0x00, 0x00, 0x00],
  white: [0xff, 0xff, 0xff],
  red: [0xff, 0x00, 0x00],
  green: [0x00, 0x80, 0x00],
  blue: [0x00, 0x00, 0xff],
  cyan: [0x00, 0xff, 0xff],
  aqua: [0x00, 0xff, 0xff],
  yellow: [0xff, 0xff, 0x00],
  orange: [0xff, 0xa5, 0x00],
  purple: [0x80, 0x00, 0x80],
  pink: [0xff, 0xc0, 0xcb],
  gray: [0x80, 0x80, 0x80],
  grey: [0x80, 0x80, 0x80],
  silver: [0xc0, 0xc0, 0xc0],
  gold: [0xff, 0xd7, 0x00],
  teal: [0x00, 0x80, 0x80],
  lime: [0x00, 0xff, 0x00],
  maroon: [0x80, 0x00, 0x00],
  navy: [0x00, 0x00, 0x80],
  olive: [0x80, 0x80, 0x00],
  fuchsia: [0xff, 0x00, 0xff],
  magenta: [0xff, 0x00, 0xff],
  brown: [0xa5, 0x2a, 0x2a],
  darkred: [0x8b, 0x00, 0x00],
  darkgreen: [0x00, 0x64, 0x00],
  darkblue: [0x00, 0x00, 0x8b],
  darkgray: [0xa9, 0xa9, 0xa9],
  darkgrey: [0xa9, 0xa9, 0xa9],
  lightgray: [0xd3, 0xd3, 0xd3],
  lightgrey: [0xd3, 0xd3, 0xd3],
  lightblue: [0xad, 0xd8, 0xe6],
  lightgreen: [0x90, 0xee, 0x90],
  indigo: [0x4b, 0x00, 0x82],
  violet: [0xee, 0x82, 0xee],
  coral: [0xff, 0x7f, 0x50],
  crimson: [0xdc, 0x14, 0x3c],
  turquoise: [0x40, 0xe0, 0xd0],
  tan: [0xd2, 0xb4, 0x8c],
  beige: [0xf5, 0xf5, 0xdc],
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

const VALID_DIRS = new Set<number>(BYOND_DIRS_8);

function clamp01(n: number): number {
  return n < 0 ? 0 : n > 1 ? 1 : n;
}

function unquoteDmString(raw: string): string | null {
  const s = raw.trim();
  if (!s || s === "null") return null;
  if (s.length >= 2 && ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'")))) {
    return s.slice(1, -1).replace(/\\(["'\\])/g, "$1");
  }
  return s;
}

function normalizeIconPath(raw: string | null | undefined): string {
  if (!raw) return "";
  let s = unquoteDmString(raw) ?? "";
  s = s.trim().replace(/\\/g, "/").replace(/^\.\//, "").replace(/^\/+/, "");
  if (!s || s.length > 512) return "";
  if (/[\0-\x1f\x7f:%?#]/.test(s)) return "";
  const parts = s.split("/");
  if (parts.some((p) => !p || p === "." || p === "..")) return "";
  return s;
}

function parseDmNumber(raw: string): number | undefined {
  const s = raw.trim();
  if (!s || s === "null") return undefined;
  const n = Number(s);
  return Number.isFinite(n) ? n : undefined;
}

function parseDmDir(raw: string): number | undefined {
  const s = raw.trim();
  if (!s) return undefined;
  const upper = s.toUpperCase();
  if (upper in NAMED_DIRS) return NAMED_DIRS[upper];
  const n = Number(s);
  if (Number.isInteger(n) && VALID_DIRS.has(n)) return n;
  return undefined;
}

function defaultLayerForPrefab(prefab: PrefabDto): number {
  const path = prefab.path || "";
  if (prefab.kind === "area" || path.startsWith("/area")) return 1;
  if (prefab.kind === "turf" || path.startsWith("/turf")) return 2;
  if (prefab.kind === "mob" || path.startsWith("/mob")) return 4;
  if (/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(path)) return 2.04;
  if (/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(path)) return 2.35;
  if (/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(path)) return 2.4;
  if (/\/(cable|wire|wiring)(\/|$)/i.test(path)) return 2.44;
  if (/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(path)) {
    return 10;
  }
  return 3;
}

export function parseDmColor(
  raw: string | null | undefined,
  alpha?: number,
): [number, number, number, number] {
  const alphaMul =
    alpha !== undefined && Number.isFinite(alpha)
      ? clamp01(alpha / 255)
      : 1;

  if (raw == null) return [1, 1, 1, alphaMul];
  const unquoted = unquoteDmString(String(raw));
  if (!unquoted) return [1, 1, 1, alphaMul];
  const s = unquoted.trim().toLowerCase();
  if (!s || s === "null" || s === "none") return [1, 1, 1, alphaMul];

  if (s.startsWith("#")) {
    const hex = s.slice(1);
    if (hex.length === 3 && /^[0-9a-f]{3}$/.test(hex)) {
      const r = parseInt(hex[0], 16) / 15;
      const g = parseInt(hex[1], 16) / 15;
      const b = parseInt(hex[2], 16) / 15;
      return [r, g, b, alphaMul];
    }
    if (hex.length === 4 && /^[0-9a-f]{4}$/.test(hex)) {
      const r = parseInt(hex[0], 16) / 15;
      const g = parseInt(hex[1], 16) / 15;
      const b = parseInt(hex[2], 16) / 15;
      const a = parseInt(hex[3], 16) / 15;
      return [r, g, b, clamp01(a * alphaMul)];
    }
    if (hex.length === 6 && /^[0-9a-f]{6}$/.test(hex)) {
      const r = parseInt(hex.slice(0, 2), 16) / 255;
      const g = parseInt(hex.slice(2, 4), 16) / 255;
      const b = parseInt(hex.slice(4, 6), 16) / 255;
      return [r, g, b, alphaMul];
    }
    if (hex.length === 8 && /^[0-9a-f]{8}$/.test(hex)) {
      const r = parseInt(hex.slice(0, 2), 16) / 255;
      const g = parseInt(hex.slice(2, 4), 16) / 255;
      const b = parseInt(hex.slice(4, 6), 16) / 255;
      const a = parseInt(hex.slice(6, 8), 16) / 255;
      return [r, g, b, clamp01(a * alphaMul)];
    }
    return [1, 1, 1, alphaMul];
  }

  const named = NAMED_COLORS[s];
  if (named) {
    return [named[0] / 255, named[1] / 255, named[2] / 255, alphaMul];
  }

  const rgbMatch = /^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(s);
  if (rgbMatch) {
    const r = clamp01(Number(rgbMatch[1]) / 255);
    const g = clamp01(Number(rgbMatch[2]) / 255);
    const b = clamp01(Number(rgbMatch[3]) / 255);
    let a = 1;
    if (rgbMatch[4] !== undefined) {
      const rawA = Number(rgbMatch[4]);
      a = rawA > 1 ? clamp01(rawA / 255) : clamp01(rawA);
    }
    return [r, g, b, clamp01(a * alphaMul)];
  }

  return [1, 1, 1, alphaMul];
}

export function resolveTypeMeta(
  index: ProjectIndexV2 | undefined,
  path: string,
): TypeMeta | undefined {
  if (!index || !path) return undefined;
  const types = index.types;
  if (!types) return undefined;

  let cur = path.trim();
  if (!cur) return undefined;
  const direct = types[cur];
  if (direct) return direct;

  while (true) {
    const slash = cur.lastIndexOf("/");
    if (slash <= 0) break;
    cur = cur.slice(0, slash);
    const found = types[cur];
    if (found) return found;
  }
  return undefined;
}

interface LoadedSheet {
  path: string;
  meta: Sheet;
  image: HTMLImageElement | ImageBitmap;
  stateMap: Map<string, State>;
  stateNames: string[];
  sprites: Map<string, SpriteEntry | null>;
}

interface GagsPendingItem {
  key: string;
  config: string;
  colors: string;
  icon: string;
  state: string;
  dir: number;
}

interface DmiBundlePayload {
  meta?: Sheet;
  path?: string;
  width?: number;
  height?: number;
  sheet_width?: number;
  sheet_height?: number;
  cols?: number;
  rows?: number;
  states?: State[];
  png_base64?: string;
  image_base64?: string;
  data_url?: string;
}

interface SpriteResolveItemResult {
  id?: string;
  key?: string;
  png_base64?: string;
  image_base64?: string;
  data_url?: string;
  width?: number;
  height?: number;
  error?: string;
}

function isImageBitmapObject(src: unknown): src is ImageBitmap {
  return typeof ImageBitmap !== "undefined" && src instanceof ImageBitmap;
}

function closeSource(src: HTMLCanvasElement | HTMLImageElement | ImageBitmap): void {
  if (isImageBitmapObject(src)) {
    try {
      src.close();
    } catch {
      // ignore already-closed bitmap
    }
  } else if (typeof HTMLImageElement !== "undefined" && src instanceof HTMLImageElement) {
    src.removeAttribute("src");
  }
}

function base64ToBlob(b64: string, mime = "image/png"): Blob {
  const clean = b64.includes(",") ? b64.slice(b64.indexOf(",") + 1) : b64;
  const binary = atob(clean);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: mime });
}

async function decodeImageBlob(
  blob: Blob,
  signal: AbortSignal,
): Promise<HTMLImageElement | ImageBitmap> {
  signal.throwIfAborted();
  if (typeof createImageBitmap === "function") {
    const bmp = await createImageBitmap(blob);
    if (signal.aborted) {
      bmp.close();
      signal.throwIfAborted();
    }
    return bmp;
  }
  const url = URL.createObjectURL(blob);
  const image = new Image();
  try {
    image.src = url;
    await image.decode();
    signal.throwIfAborted();
    return image;
  } finally {
    URL.revokeObjectURL(url);
  }
}

function sourceDimensions(src: HTMLCanvasElement | HTMLImageElement | ImageBitmap): { w: number; h: number } {
  if (typeof HTMLImageElement !== "undefined" && src instanceof HTMLImageElement) {
    return { w: src.naturalWidth || src.width, h: src.naturalHeight || src.height };
  }
  return { w: src.width, h: src.height };
}

function dirIndexForState(dirs: number, dir: number): number {
  if (dirs === 1) return 0;
  if (dirs === 4) {
    const direct = BYOND_DIRS_4.indexOf(dir as 1 | 2 | 4 | 8);
    if (direct >= 0) return direct;
    // Map diagonals to cardinal direction matching BYOND 4-dir priority
    if (dir & 2) return 0; // SOUTH
    if (dir & 1) return 1; // NORTH
    if (dir & 4) return 2; // EAST
    if (dir & 8) return 3; // WEST
    return 0;
  }
  if (dirs === 8) {
    const idx = BYOND_DIRS_8.indexOf(dir as 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10);
    return idx >= 0 ? idx : 0;
  }
  return 0;
}

function validateSheetMeta(meta: Sheet | undefined): meta is Sheet {
  if (!meta || !Array.isArray(meta.states)) return false;
  const { width, height, cols, rows, sheet_width: sw, sheet_height: sh } = meta;
  if (![width, height, cols, rows, sw, sh].every((n) => Number.isSafeInteger(n) && n > 0)) {
    return false;
  }
  if (width > MAX_SPRITE_DIMENSION || height > MAX_SPRITE_DIMENSION) return false;
  if (sw > MAX_SHEET_DIMENSION || sh > MAX_SHEET_DIMENSION || sw * sh > MAX_SHEET_PIXELS) return false;
  if (cols * width > sw || rows * height > sh) return false;
  return true;
}

function buildStateMap(states: State[]): { map: Map<string, State>; names: string[] } {
  const map = new Map<string, State>();
  const names: string[] = [];
  const seenNames = new Set<string>();
  for (const s of states) {
    if (!seenNames.has(s.name)) {
      seenNames.add(s.name);
      names.push(s.name);
    }
    const existing = map.get(s.name);
    if (!existing || (existing.movement && !s.movement)) {
      map.set(s.name, s);
    }
  }
  return { map, names };
}

export class AtlasManager {
  private index: ProjectIndexV2 | undefined;
  private controller = new AbortController();
  private readonly apiClient: AtlasApiClient | undefined;

  // LRU map of iconPath -> LoadedSheet (most-recently-used at end)
  private spritesCached = 0;
  private gagsCached = 0;
  private sheetPixels = 0;
  private gagsPixels = 0;
  private lastSheet?: LoadedSheet;
  private sheets = new Map<string, LoadedSheet>();
  private failedSheets = new Set<string>();
  private queuedSheets = new Set<string>();
  // If the visible working set exceeds the decoded-pixel budget, loading
  // each victim on the next atlas notification would never reach idle.
  private viewportKey = "";
  private evictedSheets = new Set<string>();
  private evictedGags = new Set<string>();
  private sheetQueue: string[] = [];
  private activeSheetLoads = 0;
  private bundleEndpointUnsupported = false;

  // LRU map of gagsKey -> SpriteEntry | null (null = known failure)
  private gagsCache = new Map<string, SpriteEntry | null>();
  private gagsQueued = new Map<string, GagsPendingItem>();
  private gagsInFlight = new Set<string>();
  private gagsFlushTimer: ReturnType<typeof setTimeout> | undefined;
  private spriteResolveUnsupported = false;

  private watchers = new Set<() => void>();
  private evictionListeners = new Set<(source: HTMLCanvasElement | HTMLImageElement | ImageBitmap) => void>();
  private notifyScheduled = false;

  constructor(private _onInvalidate: () => void, apiClient?: AtlasApiClient) {
    this.apiClient = apiClient ?? HOST_API;
  }

  setIndex(index: ProjectIndexV2 | undefined): void {
    this.index = index;
    this.evictedSheets.clear();
    this.evictedGags.clear();
    this.scheduleNotify();
  }

  beginViewport(key: string): void {
    if (this.viewportKey === key) return;
    this.viewportKey = key;
    this.evictedSheets.clear();
    this.evictedGags.clear();
  }

  getIndex(): ProjectIndexV2 | undefined {
    return this.index;
  }

  resolveVisual(prefab: PrefabDto): ResolvedVisual | undefined {
    const meta = resolveTypeMeta(this.index, prefab.path);

    let icon = normalizeIconPath(meta?.icon);
    let state: string = meta?.icon_state ?? "";
    let stateExplicit = meta?.icon_state !== undefined && meta?.icon_state !== null;
    let dir: number = meta?.dir && VALID_DIRS.has(meta.dir) ? meta.dir : 2;
    let colorRaw: string | null | undefined = meta?.color;
    let alpha: number | undefined = meta?.alpha;
    let layer: number = meta?.layer ?? defaultLayerForPrefab(prefab);
    let plane: number = meta?.plane ?? 0;
    let pixelX = meta?.pixel_x ?? 0;
    let pixelY = meta?.pixel_y ?? 0;
    let pixelW = meta?.pixel_w ?? 0;
    let pixelZ = meta?.pixel_z ?? 0;
    let invisibility = meta?.invisibility ?? 0;
    let gagsConfig: string | null | undefined = meta?.greyscale_config;
    let gagsColors: string | null | undefined = meta?.greyscale_colors;

    if (prefab.vars && prefab.vars.length > 0) {
      for (const entry of prefab.vars) {
        const key = entry.key;
        const val = entry.value;
        switch (key) {
          case "icon":
            icon = normalizeIconPath(val);
            break;
          case "icon_state": {
            const parsed = unquoteDmString(val);
            state = parsed ?? "";
            stateExplicit = true;
            break;
          }
          case "dir": {
            const d = parseDmDir(val);
            if (d !== undefined) dir = d;
            break;
          }
          case "color":
            colorRaw = val.trim() === "null" ? null : val;
            break;
          case "alpha": {
            const a = parseDmNumber(val);
            if (a !== undefined) alpha = a;
            break;
          }
          case "layer": {
            const l = parseDmNumber(val);
            if (l !== undefined) layer = l;
            break;
          }
          case "plane": {
            const p = parseDmNumber(val);
            if (p !== undefined) plane = p;
            break;
          }
          case "pixel_x": {
            const n = parseDmNumber(val);
            if (n !== undefined) pixelX = n;
            break;
          }
          case "pixel_y": {
            const n = parseDmNumber(val);
            if (n !== undefined) pixelY = n;
            break;
          }
          case "pixel_w": {
            const n = parseDmNumber(val);
            if (n !== undefined) pixelW = n;
            break;
          }
          case "pixel_z": {
            const n = parseDmNumber(val);
            if (n !== undefined) pixelZ = n;
            break;
          }
          case "invisibility": {
            const n = parseDmNumber(val);
            if (n !== undefined) invisibility = n;
            break;
          }
          case "greyscale_config":
            gagsConfig = unquoteDmString(val);
            break;
          case "greyscale_colors":
            gagsColors = unquoteDmString(val);
            break;
          default:
            break;
        }
      }
    }

    if (!stateExplicit && meta?.base_icon_state) {
      state = meta.base_icon_state;
    }

    const cleanGagsConfig = gagsConfig && gagsConfig.trim() && gagsConfig.trim() !== "null" ? gagsConfig.trim() : null;
    const cleanGagsColors = gagsColors && gagsColors.trim() && gagsColors.trim() !== "null" ? gagsColors.trim() : null;

    const matrix = parseColorMatrix(colorRaw);
    const sheetFailed = Boolean(icon && !isBuiltinIcon(icon) && this.failedSheets.has(icon));
    if ((!icon || sheetFailed) && !cleanGagsConfig) {
      const fallback = resolveBuiltinVisual(prefab);
      if (!fallback) return;
      // Retain project defaults while a missing sheet uses procedural art.
      fallback.plane = plane;
      if (meta?.layer != null) fallback.layer = layer;
      fallback.pixelX = pixelX + pixelW;
      fallback.pixelY = pixelY + pixelZ;
      fallback.matrix = matrix;
      const rgba = parseDmColor(colorRaw, alpha);
      if (meta?.color && !prefab.vars?.some(v => v.key === "color")) fallback.color = rgba;
      else fallback.color[3] = rgba[3];
      return fallback;
    }

    return {
      icon,
      state,
      dir,
      color: parseDmColor(colorRaw, alpha),
      matrix,
      layer,
      plane,
      pixelX: pixelX + pixelW,
      pixelY: pixelY + pixelZ,
      invisibility,
      gagsConfig: cleanGagsConfig,
      gagsColors: cleanGagsColors,
    };
  }

  getSprite(visual: ResolvedVisual): SpriteEntry | undefined {
    if (this.controller.signal.aborted) return undefined;

    // 0. Built-in procedural 32x32 pixel-art sprites (synchronous)
    if (isBuiltinIcon(visual.icon)) {
      return getBuiltinSprite(visual);
    }

    // 1. GAGS live sprite path when greyscale_config is configured
    if (visual.gagsConfig) {
      const gagsKey = `${visual.icon}\0${visual.gagsConfig}\0${visual.gagsColors ?? ""}\0${visual.state}\0${visual.dir}`;
      if (this.gagsCache.has(gagsKey)) {
        const hit = this.gagsCache.get(gagsKey);
        if (hit) {
          this.touchGagsLru(gagsKey, hit);
          return hit;
        }
        // null => failed; fall through to standard DMI icon if available
      } else {
        this.enqueueGags({
          key: gagsKey,
          config: visual.gagsConfig,
          colors: visual.gagsColors ?? "",
          icon: visual.icon,
          state: visual.state,
          dir: visual.dir,
        });
      }
    }

    // 2. Standard DMI sheet lookup
    const iconPath = visual.icon;
    if (!iconPath) return undefined;

    const sheet = this.sheets.get(iconPath);
    if (!sheet) {
      this.enqueueSheet(iconPath);
      return undefined;
    }

    if (sheet !== this.lastSheet) {
      this.sheets.delete(iconPath);
      this.sheets.set(iconPath, sheet);
      this.lastSheet = sheet;
    }

    return this.extractSpriteFromSheet(sheet, visual.state, visual.dir);
  }

  /**
   * Returns true if the DMI sheet is loaded and contains `stateName`,
   * false if loaded and missing `stateName`, or undefined if sheet is not loaded yet.
   */
  hasSheetState(iconPath: string, stateName: string): boolean | undefined {
    if (isBuiltinIcon(iconPath)) {
      return hasBuiltinState(iconPath, stateName);
    }
    const clean = normalizeIconPath(iconPath);
    if (!clean) return false;
    const sheet = this.sheets.get(clean);
    if (!sheet) {
      this.enqueueSheet(clean);
      return undefined;
    }
    return sheet.stateMap.has(stateName);
  }

  getTypeThumbnail(path: string, dir = 2): SpriteEntry | undefined {
    const meta = resolveTypeMeta(this.index, path);
    const kind =
      meta?.kind ??
      (path.startsWith("/turf")
        ? "turf"
        : path.startsWith("/area")
          ? "area"
          : path.startsWith("/mob")
            ? "mob"
            : "obj");
    const prefab: PrefabDto = {
      kind,
      path,
      vars: dir !== 2 ? [{ key: "dir", value: String(dir) }] : [],
    };
    const visual = this.resolveVisual(prefab);
    if (!visual) return undefined;
    return this.getSprite(visual);
  }

  getSheetStates(iconPath: string): string[] | undefined {
    if (isBuiltinIcon(iconPath)) {
      return getBuiltinSheetStates(iconPath);
    }
    const clean = normalizeIconPath(iconPath);
    if (!clean) return undefined;
    const sheet = this.sheets.get(clean);
    if (!sheet) {
      this.enqueueSheet(clean);
      return undefined;
    }
    return sheet.stateNames;
  }

  getStats(): { sheetsLoaded: number; spritesCached: number; gagsCached: number; pending: number } {
    return {
      sheetsLoaded: this.sheets.size,
      spritesCached: this.spritesCached,
      gagsCached: this.gagsCached,
      pending: this.activeSheetLoads + this.sheetQueue.length + this.gagsQueued.size + this.gagsInFlight.size,
    };
  }

  watch(fn: () => void): () => void {
    this.watchers.add(fn);
    return () => {
      this.watchers.delete(fn);
    };
  }

  onEvict(fn: (source: HTMLCanvasElement | HTMLImageElement | ImageBitmap) => void): () => void {
    this.evictionListeners.add(fn);
    return () => {
      this.evictionListeners.delete(fn);
    };
  }

  dispose(): void {
    this.controller.abort();
    if (this.gagsFlushTimer !== undefined) {
      clearTimeout(this.gagsFlushTimer);
      this.gagsFlushTimer = undefined;
    }
    this.sheetQueue.length = 0;
    this.queuedSheets.clear();
    this.evictedSheets.clear();
    this.evictedGags.clear();
    this.failedSheets.clear();
    this.gagsQueued.clear();
    this.gagsInFlight.clear();

    for (const sheet of this.sheets.values()) {
      this.notifyEvict(sheet.image);
      closeSource(sheet.image);
    }
    this.sheets.clear();
    this.lastSheet = undefined;
    this.sheetPixels = this.gagsPixels = this.spritesCached = this.gagsCached = 0;

    for (const entry of this.gagsCache.values()) {
      if (entry) {
        this.notifyEvict(entry.source);
        closeSource(entry.source);
      }
    }
    this.gagsCache.clear();
    this.watchers.clear();
    this.evictionListeners.clear();
  }

  private notifyEvict(source: HTMLCanvasElement | HTMLImageElement | ImageBitmap): void {
    for (const fn of this.evictionListeners) {
      try {
        fn(source);
      } catch {
        // ignore listener failure during eviction
      }
    }
  }

  private scheduleNotify(): void {
    if (this.notifyScheduled || this.controller.signal.aborted) return;
    this.notifyScheduled = true;
    queueMicrotask(() => {
      this.notifyScheduled = false;
      if (this.controller.signal.aborted) return;
      this._onInvalidate();
      for (const fn of this.watchers) {
        try {
          fn();
        } catch {
          // ignore watcher errors
        }
      }
    });
  }

  private extractSpriteFromSheet(
    sheet: LoadedSheet,
    requestedState: string,
    dir: number,
  ): SpriteEntry | undefined {
    const cacheKey = `${requestedState}\0${dir}`;
    if (sheet.sprites.has(cacheKey)) {
      return sheet.sprites.get(cacheKey) ?? undefined;
    }

    if (sheet.sprites.size >= MAX_SPRITES_PER_SHEET) {
      sheet.sprites.delete(sheet.sprites.keys().next().value!);
      this.spritesCached--;
    }
    this.spritesCached++;
    let state = sheet.stateMap.get(requestedState);
    if (!state && requestedState) {
      // Fallback 1: TG smoothed base state -> `${state}-0`
      state = sheet.stateMap.get(`${requestedState}-0`);
    }
    if (!state && requestedState) {
      // Fallback 2: case-insensitive match
      const lower = requestedState.toLowerCase();
      for (const [k, v] of sheet.stateMap) {
        if (k.toLowerCase() === lower) {
          state = v;
          break;
        }
      }
    }
    if (!state && requestedState === "" && sheet.meta.states.length === 1) {
      state = sheet.meta.states[0];
    }

    if (!state || state.frames < 1) {
      sheet.sprites.set(cacheKey, null);
      return undefined;
    }

    const dirs = state.dirs === 8 || state.dirs === 4 ? state.dirs : 1;
    const dirIdx = dirIndexForState(dirs, dir);
    const slot = dmiSlotIndex(state.first_slot, dirs, dirIdx, 0);
    const maxSlots = sheet.meta.cols * sheet.meta.rows;
    if (!Number.isSafeInteger(slot) || slot < 0 || slot >= maxSlots) {
      sheet.sprites.set(cacheKey, null);
      return undefined;
    }

    const rect = dmiSlotRect(slot, sheet.meta.cols, sheet.meta.width, sheet.meta.height);
    const sw = sheet.meta.sheet_width;
    const sh = sheet.meta.sheet_height;
    const entry: SpriteEntry = {
      source: sheet.image,
      sx: rect.x,
      sy: rect.y,
      sw: rect.width,
      sh: rect.height,
      width: sheet.meta.width,
      height: sheet.meta.height,
      u0: rect.x / sw,
      v0: rect.y / sh,
      u1: (rect.x + rect.width) / sw,
      v1: (rect.y + rect.height) / sh,
    };
    sheet.sprites.set(cacheKey, entry);
    return entry;
  }

  private enqueueSheet(iconPath: string): void {
    if (this.controller.signal.aborted) return;
    if (this.sheets.has(iconPath) || this.failedSheets.has(iconPath) || this.queuedSheets.has(iconPath)) {
      return;
    }
    if (this.queuedSheets.size >= MAX_SHEETS || this.evictedSheets.size >= MAX_SHEETS ||
        this.evictedSheets.has(iconPath)) return;
    this.queuedSheets.add(iconPath);
    if (this.activeSheetLoads < MAX_CONCURRENT_SHEETS) {
      void this.loadSheet(iconPath);
    } else {
      this.sheetQueue.push(iconPath);
    }
  }

  private async loadSheet(iconPath: string): Promise<void> {
    this.activeSheetLoads++;
    const { signal } = this.controller;
    try {
      const loaded = await this.fetchSheetMetaAndImage(iconPath, signal);
      signal.throwIfAborted();
      if (!loaded) {
        this.failedSheets.add(iconPath);
        this.scheduleNotify();
        return;
      }
      this.insertSheetLru(loaded);
      this.scheduleNotify();
    } catch {
      if (!signal.aborted) {
        this.failedSheets.add(iconPath);
        this.scheduleNotify();
      }
    } finally {
      this.queuedSheets.delete(iconPath);
      this.activeSheetLoads--;
      if (!signal.aborted && this.sheetQueue.length > 0 && this.activeSheetLoads < MAX_CONCURRENT_SHEETS) {
        const next = this.sheetQueue.shift()!;
        void this.loadSheet(next);
      }
    }
  }

  private insertSheetLru(sheet: LoadedSheet): void {
    this.lastSheet = sheet;
    const pixels = sheet.meta.sheet_width * sheet.meta.sheet_height;
    const existing = this.sheets.get(sheet.path);
    if (existing) {
      this.sheets.delete(sheet.path);
      this.spritesCached -= existing.sprites.size;
      this.sheetPixels -= existing.meta.sheet_width * existing.meta.sheet_height;
      this.notifyEvict(existing.image);
      closeSource(existing.image);
    }
    while (this.sheets.size >= MAX_SHEETS || this.sheetPixels + pixels > MAX_SHEET_PIXELS) {
      const oldestKey = this.sheets.keys().next().value;
      if (oldestKey === undefined) break;
      const oldest = this.sheets.get(oldestKey);
      this.sheets.delete(oldestKey);
      this.evictedSheets.add(oldestKey);
      if (oldest) {
        this.spritesCached -= oldest.sprites.size;
        this.sheetPixels -= oldest.meta.sheet_width * oldest.meta.sheet_height;
        this.notifyEvict(oldest.image);
        closeSource(oldest.image);
      }
    }
    this.sheetPixels += pixels;
    this.sheets.set(sheet.path, sheet);
  }

  private async fetchSheetMetaAndImage(
    iconPath: string,
    signal: AbortSignal,
  ): Promise<LoadedSheet | undefined> {
    // Prefer single-roundtrip dmi/bundle when supported by backend
    if (!this.bundleEndpointUnsupported) {
      try {
        const bundle = await this.apiRequest<DmiBundlePayload>("atelier/dmi/bundle", {
          query: { path: iconPath },
          signal,
        });
        signal.throwIfAborted();
        const meta: Sheet | undefined = bundle.meta ?? (bundle.states
          ? {
              path: bundle.path ?? iconPath,
              width: bundle.width ?? 32,
              height: bundle.height ?? 32,
              sheet_width: bundle.sheet_width ?? 32,
              sheet_height: bundle.sheet_height ?? 32,
              cols: bundle.cols ?? 1,
              rows: bundle.rows ?? 1,
              states: bundle.states,
            }
          : undefined);
        const b64 = bundle.png_base64 ?? bundle.image_base64 ?? bundle.data_url;
        if (validateSheetMeta(meta) && typeof b64 === "string" && b64.length > 0) {
          const blob = base64ToBlob(b64, "image/png");
          const image = await decodeImageBlob(blob, signal);
          const dims = sourceDimensions(image);
          if (dims.w === meta.sheet_width && dims.h === meta.sheet_height) {
            const { map, names } = buildStateMap(meta.states);
            return { path: iconPath, meta, image, stateMap: map, stateNames: names, sprites: new Map() };
          }
          closeSource(image);
        }
      } catch (err) {
        if (signal.aborted) throw err;
        const status = (err as { status?: number })?.status;
        if (status === 404 || status === 405 || status === 501) {
          this.bundleEndpointUnsupported = true;
        }
      }
    }

    // Fallback: parallel dmi/meta + dmi/image
    const [meta, blob] = await Promise.all([
      this.apiRequest<Sheet>("atelier/dmi/meta", {
        query: { path: iconPath },
        signal,
        wrap: "meta",
      }),
      this.fetchImageBlob(iconPath, signal),
    ]);
    signal.throwIfAborted();
    if (!validateSheetMeta(meta)) return undefined;

    const image = await decodeImageBlob(blob, signal);
    const dims = sourceDimensions(image);
    if (dims.w !== meta.sheet_width || dims.h !== meta.sheet_height) {
      closeSource(image);
      return undefined;
    }
    const { map, names } = buildStateMap(meta.states);
    return { path: iconPath, meta, image, stateMap: map, stateNames: names, sprites: new Map() };
  }

  private async apiRequest<T>(
    path: string,
    options: {
      method?: string;
      query?: Record<string, string | number | undefined>;
      body?: object;
      signal?: AbortSignal;
      wrap?: string;
    } = {},
  ): Promise<T> {
    if (this.apiClient) {
      return this.apiClient.request<T>(path, options);
    }
    const params = new URLSearchParams();
    if (options.query) {
      for (const [k, v] of Object.entries(options.query)) {
        if (v !== undefined) params.set(k, String(v));
      }
    }
    const base = path.startsWith("/api/v1/") ? path : `/api/v1/${path.replace(/^\/+/, "")}`;
    const url = params.toString() ? `${base}?${params.toString()}` : base;
    const response = await fetch(url, {
      method: options.method ?? "GET",
      signal: options.signal,
      cache: "no-store",
      credentials: "same-origin",
      headers: {
        Accept: "application/json",
        ...(options.body ? { "Content-Type": "application/json" } : {}),
      },
      body: options.body ? JSON.stringify(options.body) : undefined,
    });
    if (!response.ok) {
      const err = new Error(`HTTP ${response.status}`) as Error & { status?: number };
      err.status = response.status;
      throw err;
    }
    const payload = await response.json();
    const data = payload?.data ?? payload;
    return (options.wrap && data && typeof data === "object" && options.wrap in data
      ? data[options.wrap]
      : data) as T;
  }

  private async fetchImageBlob(iconPath: string, signal: AbortSignal): Promise<Blob> {
    const token = this.apiClient?.token ?? "";
    const bridgeToken = this.apiClient?.bridgeToken ?? "";
    const response = await fetch("/api/v1/atelier/dmi/image?path=" + encodeURIComponent(iconPath), {
      signal,
      cache: "no-store",
      redirect: "error",
      credentials: "same-origin",
      headers: {
        Accept: "image/png",
        ...(token ? { Authorization: "Bearer " + token } : {}),
        ...(bridgeToken ? { "X-DMRun-Token": bridgeToken } : {}),
      },
    });
    signal.throwIfAborted();
    if (response.status === 401) this.apiClient?.onUnauthorized();
    if (!response.ok) {
      const err = new Error(`HTTP ${response.status}`) as Error & { status?: number };
      err.status = response.status;
      throw err;
    }
    const contentType = response.headers.get("content-type") ?? "";
    if (contentType && !contentType.startsWith("image/png")) {
      throw new Error("unexpected content-type for dmi/image");
    }
    return response.blob();
  }

  private touchGagsLru(key: string, value: SpriteEntry | null): void {
    this.gagsCache.delete(key);
    this.gagsCache.set(key, value);
  }

  private insertGagsLru(key: string, value: SpriteEntry | null): void {
    if (this.controller.signal.aborted) {
      if (value) closeSource(value.source);
      return;
    }
    if (value && (value.sw > MAX_SPRITE_DIMENSION || value.sh > MAX_SPRITE_DIMENSION)) {
      closeSource(value.source);
      value = null;
    }
    const pixels = value ? value.sw * value.sh : 0;
    const existing = this.gagsCache.get(key);
    if (existing) {
      this.gagsCache.delete(key);
      this.gagsCached--;
      this.gagsPixels -= existing.sw * existing.sh;
      this.notifyEvict(existing.source);
      closeSource(existing.source);
    }
    while (this.gagsCache.size >= MAX_GAGS_CACHE || this.gagsPixels + pixels > MAX_GAGS_PIXELS) {
      const oldestKey = this.gagsCache.keys().next().value;
      if (oldestKey === undefined) break;
      const oldest = this.gagsCache.get(oldestKey);
      this.gagsCache.delete(oldestKey);
      this.evictedGags.add(oldestKey);
      if (oldest) {
        this.gagsCached--;
        this.gagsPixels -= oldest.sw * oldest.sh;
        this.notifyEvict(oldest.source);
        closeSource(oldest.source);
      }
    }
    if (value) this.gagsCached++;
    this.gagsPixels += pixels;
    this.gagsCache.set(key, value);
  }

  private enqueueGags(item: GagsPendingItem): void {
    if (this.controller.signal.aborted) return;
    if (this.spriteResolveUnsupported) return;
    if (this.gagsCache.has(item.key) || this.gagsQueued.has(item.key) || this.gagsInFlight.has(item.key)) {
      return;
    }
    if (this.gagsQueued.size >= MAX_GAGS_CACHE || this.evictedGags.size >= MAX_GAGS_CACHE ||
        this.evictedGags.has(item.key)) return;
    this.gagsQueued.set(item.key, item);
    this.scheduleGags();
  }

  private scheduleGags() {
    if (!this.controller.signal.aborted && this.gagsQueued.size && !this.gagsInFlight.size && this.gagsFlushTimer === undefined) {
      this.gagsFlushTimer = setTimeout(() => {
        this.gagsFlushTimer = undefined;
        void this.flushGagsQueue();
      }, GAGS_DEBOUNCE_MS);
    }
  }

  private async flushGagsQueue(): Promise<void> {
    if (this.controller.signal.aborted || this.gagsQueued.size === 0) return;

    const batch: GagsPendingItem[] = [];
    for (const [key, item] of this.gagsQueued) {
      batch.push(item);
      this.gagsQueued.delete(key);
      this.gagsInFlight.add(key);
      if (batch.length >= GAGS_BATCH_SIZE) break;
    }

    const { signal } = this.controller;
    try {
      const payload = await this.apiRequest<
        | { results?: SpriteResolveItemResult[]; items?: SpriteResolveItemResult[]; sprites?: SpriteResolveItemResult[] }
        | SpriteResolveItemResult[]
      >("atelier/sprite/resolve", {
        method: "POST",
        body: {
          items: batch.map((it) => ({
            id: it.key,
            greyscale_config: it.config,
            greyscale_colors: it.colors || undefined,
            icon: it.icon || undefined,
            icon_state: it.state,
            dir: it.dir,
          })),
        },
        signal,
      });
      signal.throwIfAborted();

      const results: SpriteResolveItemResult[] = Array.isArray(payload)
        ? payload
        : payload.results ?? payload.items ?? payload.sprites ?? [];

      const byId = new Map<string, SpriteResolveItemResult>();
      for (let i = 0; i < results.length; i++) {
        const r = results[i];
        const id = r.id ?? r.key ?? batch[i]?.key;
        if (id) byId.set(id, r);
      }

      let anyDecoded = false;
      await Promise.all(
        batch.map(async (item) => {
          const res = byId.get(item.key);
          const b64 = res?.png_base64 ?? res?.image_base64 ?? res?.data_url;
          if (!b64) {
            this.insertGagsLru(item.key, null);
            return;
          }
          try {
            const blob = base64ToBlob(b64, "image/png");
            const img = await decodeImageBlob(blob, signal);
            const dims = sourceDimensions(img);
            const w = res?.width || dims.w;
            const h = res?.height || dims.h;
            const entry: SpriteEntry = {
              source: img,
              sx: 0,
              sy: 0,
              sw: dims.w,
              sh: dims.h,
              width: w,
              height: h,
              u0: 0,
              v0: 0,
              u1: 1,
              v1: 1,
            };
            this.insertGagsLru(item.key, entry);
            anyDecoded = true;
          } catch {
            this.insertGagsLru(item.key, null);
          }
        }),
      );

      if (anyDecoded) this.scheduleNotify();
    } catch (err) {
      if (!signal.aborted) {
        const status = (err as { status?: number })?.status;
        if (status === 404 || status === 405 || status === 501) {
          this.spriteResolveUnsupported = true;
          this.gagsQueued.clear();
          // Graceful fallback to single-item /api/v1/atelier/gags/render for .json configs
          let anyFallback = false;
          for (const item of batch) {
            if (signal.aborted) break;
            if (!item.config.toLowerCase().endsWith(".json")) {
              this.insertGagsLru(item.key, null);
              continue;
            }
            try {
              const colors = item.colors.match(/#[0-9a-fA-F]{3,8}/g) ?? [];
              const res = await this.apiRequest<{ png_base64?: string; width?: number; height?: number }>(
                "atelier/gags/render",
                {
                  method: "POST",
                  body: {
                    config_path: item.config,
                    icon_state: item.state || undefined,
                    icon_path: item.icon || undefined,
                    colors,
                    dir: item.dir,
                    frame: 0,
                  },
                  signal,
                },
              );
              if (res?.png_base64) {
                const blob = base64ToBlob(res.png_base64, "image/png");
                const img = await decodeImageBlob(blob, signal);
                const dims = sourceDimensions(img);
                this.insertGagsLru(item.key, {
                  source: img,
                  sx: 0,
                  sy: 0,
                  sw: dims.w,
                  sh: dims.h,
                  width: res.width || dims.w,
                  height: res.height || dims.h,
                  u0: 0,
                  v0: 0,
                  u1: 1,
                  v1: 1,
                });
                anyFallback = true;
                continue;
              }
            } catch {
              // fall through to mark failed
            }
            this.insertGagsLru(item.key, null);
          }
          if (anyFallback) this.scheduleNotify();
        } else {
          for (const item of batch) {
            this.insertGagsLru(item.key, null);
          }
        }
      }
    } finally {
      for (const item of batch) {
        this.gagsInFlight.delete(item.key);
      }
      this.scheduleGags();
    }
  }
}
