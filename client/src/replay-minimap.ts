import type { Atom } from './protocol.js';
import type {
  ReplayArchiveHeader,
  ReplayAreaMeta,
  ReplayMarker,
  ReplayMob,
  ReplayZLevelMeta,
} from './replay-format.js';
import type { Locale } from './i18n-locales.js';

/** Terrain class byte codes shared with native Rust replay minimap grids:
 * 0=empty/space, 1=floor, 2=plating, 3=basalt/ash, 4=wall, 5=r_wall,
 * 6=rock/mineral, 7=door/airlock, 8=window/grille, 9=lava, 10=water/chasm,
 * 11=structure/dense. */
export const TERRAIN_EMPTY = 0;
export const TERRAIN_FLOOR = 1;
export const TERRAIN_PLATING = 2;
export const TERRAIN_BASALT = 3;
export const TERRAIN_WALL = 4;
export const TERRAIN_RWALL = 5;
export const TERRAIN_ROCK = 6;
export const TERRAIN_DOOR = 7;
export const TERRAIN_WINDOW = 8;
export const TERRAIN_LAVA = 9;
export const TERRAIN_WATER = 10;
export const TERRAIN_STRUCTURE = 11;

/** World-Builder ("建造世界") dark-radar RGBA palette matching studio renderer-gl minimapTileRgba. */
export const TERRAIN_PALETTE: readonly (readonly [number, number, number, number])[] = [
  [10, 18, 34, 255],    // 0: #0a1222 empty/space
  [52, 66, 86, 255],    // 1: #344256 floor
  [44, 52, 64, 255],    // 2: #2c3440 plating
  [68, 52, 46, 255],    // 3: #44342e basalt/ash
  [142, 162, 186, 255], // 4: #8ea2ba wall
  [182, 198, 216, 255], // 5: #b6c6d8 r_wall
  [108, 86, 74, 255],   // 6: #6c564a rock/mineral
  [222, 172, 74, 255],  // 7: #deac4a door/airlock
  [88, 192, 236, 255],  // 8: #58c0ec window/grille
  [228, 78, 34, 255],   // 9: #e44e22 lava
  [34, 82, 138, 255],   // 10: #22528a water/chasm
  [84, 108, 134, 255],  // 11: #546c86 structure/dense
];

const TERRAIN_PRIORITY: readonly number[] = [
  0,  // 0: empty/space
  2,  // 1: floor
  1,  // 2: plating
  2,  // 3: basalt/ash
  9,  // 4: wall
  10, // 5: r_wall
  8,  // 6: rock/mineral
  7,  // 7: door/airlock
  6,  // 8: window/grille
  5,  // 9: lava
  4,  // 10: water/chasm
  3,  // 11: structure/dense
];

export function encodeGridToBase64(grid: Uint8Array): string {
  if (typeof btoa === 'function') {
    const CHUNK = 8192;
    let binary = '';
    for (let i = 0; i < grid.length; i += CHUNK) {
      const slice = grid.subarray(i, Math.min(grid.length, i + CHUNK));
      let part = '';
      for (let j = 0; j < slice.length; j++) part += String.fromCharCode(slice[j]);
      binary += part;
    }
    return btoa(binary);
  }
  const Buf = (globalThis as { Buffer?: { from(b: Uint8Array): { toString(enc: string): string } } }).Buffer;
  return Buf ? Buf.from(grid).toString('base64') : '';
}

export function decodeBase64Grid(b64: string, expectedLen?: number): Uint8Array {
  if (!b64) return expectedLen && expectedLen > 0 ? new Uint8Array(expectedLen) : new Uint8Array(0);
  let out: Uint8Array;
  if (typeof atob === 'function') {
    const bin = atob(b64);
    out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  } else {
    const Buf = (globalThis as { Buffer?: { from(s: string, enc: string): Uint8Array } }).Buffer;
    out = Buf ? new Uint8Array(Buf.from(b64, 'base64')) : new Uint8Array(0);
  }
  if (expectedLen !== undefined && expectedLen > 0 && out.length !== expectedLen) {
    const resized = new Uint8Array(expectedLen);
    resized.set(out.subarray(0, expectedLen));
    return resized;
  }
  return out;
}

function classifyAtomTerrain(row: Atom): number {
  const rank = row[3];
  const name = (row[4] ?? '').toLowerCase();
  const app = row[5];
  if (!app || typeof app !== 'object') {
    return rank === 0 ? TERRAIN_FLOOR : TERRAIN_EMPTY;
  }
  const icon = (app.i ?? '').toLowerCase();
  const state = (app.s ?? '').toLowerCase();
  const dense = !!app.density;

  // Ignore pure visual effects, lighting overlays, emissive masks, cables/pipes, and decals.
  if (
    icon.includes('lighting_')
    || icon.includes('light_overlays')
    || icon.includes('overlay_light')
    || icon.includes('alphacolors')
    || icon.includes('lava_mask')
    || icon.includes('starlight')
    || (typeof app.p === 'number' && app.p <= -40 && app.p >= -55)
  ) {
    return TERRAIN_EMPTY;
  }

  if (rank === 0) {
    // Space / open space
    if (
      icon.includes('/space.')
      || icon.includes('parallax')
      || icon.includes('openspace')
      || icon.includes('open_space')
      || state === 'space'
      || state === 'openspace'
      || state === 'open_space'
      || state.startsWith('space_')
      || name === 'space'
      || name === 'open space'
      || name === '太空'
      || name === '虚空'
      || name === '宇宙空间'
    ) {
      return TERRAIN_EMPTY;
    }
    // Reinforced walls
    if (
      icon.includes('reinforced')
      || icon.includes('r_wall')
      || icon.includes('rwall')
      || icon.includes('plastitanium')
      || icon.includes('clockwork_wall')
      || icon.includes('indestructible')
      || state.includes('r_wall')
      || state.includes('rwall')
      || state.includes('reinforced')
      || name.includes('reinforced wall')
      || name.includes('plastitanium')
      || name.includes('加固墙')
      || name.includes('强化墙')
      || name.includes('装甲墙')
    ) {
      return TERRAIN_RWALL;
    }
    // Lava
    if (
      icon.includes('lava')
      || icon.includes('magma')
      || state.includes('lava')
      || state.includes('magma')
      || name.includes('lava')
      || name.includes('岩浆')
      || name.includes('熔岩')
    ) {
      return TERRAIN_LAVA;
    }
    // Water / chasm / pit
    if (
      icon.includes('chasm')
      || icon.includes('water')
      || icon.includes('ocean')
      || icon.includes('river')
      || state.includes('chasm')
      || state.includes('water')
      || state.includes('abyss')
      || name.includes('chasm')
      || name.includes('water')
      || name.includes('裂谷')
      || name.includes('深渊')
    ) {
      return TERRAIN_WATER;
    }
    // Rock / mineral walls (dense or mineral turf) vs basalt/ash floor
    const isBasaltLike =
      icon.includes('basalt')
      || icon.includes('ash')
      || icon.includes('lavaland')
      || icon.includes('wasteland')
      || icon.includes('snow')
      || icon.includes('ice')
      || icon.includes('grass')
      || icon.includes('sand')
      || icon.includes('dirt')
      || state.includes('basalt')
      || state.includes('ash')
      || state.includes('snow')
      || state.includes('sand')
      || state.includes('asteroid')
      || name.includes('basalt')
      || name.includes('ash')
      || name.includes('玄武岩')
      || name.includes('火山灰')
      || name.includes('雪地')
      || name.includes('沙地');

    const isRockLike =
      icon.includes('mining')
      || icon.includes('mineral')
      || icon.includes('/rock')
      || state.includes('rock')
      || state.includes('ore')
      || state.includes('gibtonite')
      || name.includes('rock')
      || name.includes('mineral')
      || name.includes('asteroid')
      || name.includes('岩石')
      || name.includes('矿石')
      || name.includes('陨石');

    if (isRockLike && (dense || icon.includes('wall') || state.includes('rock') || name.includes('rock') || name.includes('矿') || name.includes('岩'))) {
      if (!state.includes('floor') && !name.includes('floor') && !name.includes('地板')) {
        return TERRAIN_ROCK;
      }
    }
    // Normal walls
    if (
      icon.includes('/walls/')
      || icon.includes('wall.')
      || icon.includes('/closed/')
      || state.includes('wall')
      || name.includes('wall')
      || name.includes('墙')
      || (dense && !isBasaltLike)
    ) {
      return TERRAIN_WALL;
    }
    if (isBasaltLike) return TERRAIN_BASALT;
    // Plating / catwalk
    if (
      icon.includes('plating')
      || state.includes('plating')
      || state.includes('catwalk')
      || state.includes('lattice')
      || name.includes('plating')
      || name.includes('catwalk')
      || name.includes('铁板')
      || name.includes('甲板')
    ) {
      return TERRAIN_PLATING;
    }
    return TERRAIN_FLOOR;
  }

  if (rank === 1) {
    if (
      icon.includes('effects/')
      || icon.includes('cable')
      || icon.includes('pipe')
      || icon.includes('disposal')
      || icon.includes('blood')
      || icon.includes('decal')
      || icon.includes('turf/decals')
    ) {
      return TERRAIN_EMPTY;
    }
    // Doors & airlocks
    if (
      icon.includes('/doors/')
      || icon.includes('airlock')
      || icon.includes('door')
      || state.includes('door')
      || name.includes('airlock')
      || name.includes('door')
      || name.includes('firelock')
      || name.includes('气闸')
      || name.includes('闸门')
    ) {
      return TERRAIN_DOOR;
    }
    // Windows & grilles
    if (
      icon.includes('window')
      || icon.includes('grille')
      || state.includes('window')
      || state.includes('grille')
      || name.includes('window')
      || name.includes('grille')
      || name.includes('窗')
    ) {
      return TERRAIN_WINDOW;
    }
    // Catwalk / lattice objects over space or lava
    if (icon.includes('lattice') || icon.includes('catwalk') || name.includes('catwalk') || name.includes('lattice')) {
      return TERRAIN_PLATING;
    }
    // Dense machinery / structures
    if (
      dense
      || icon.includes('/machines/')
      || icon.includes('/machinery/')
      || icon.includes('/computer')
      || icon.includes('/structures/')
      || icon.includes('smooth_structures')
      || icon.includes('vending')
      || icon.includes('closet')
      || icon.includes('table')
    ) {
      return TERRAIN_STRUCTURE;
    }
  }
  return TERRAIN_EMPTY;
}

export interface ReplayChunkGridResult {
  grid: Uint8Array;
  recorded: boolean;
  nonSpaceTiles: number;
  lavaTiles: number;
  basaltRockTiles: number;
  stationTiles: number;
  cx: number;
  cy: number;
}

/** Fast 1-byte-per-tile terrain classifier from Web ReplayWorld chunks for a given Z-level.
 * Row-major layout: index = (y - 1) * maxX + (x - 1) for 1 <= x <= maxX, 1 <= y <= maxY. */
export function classifyReplayChunksToGrid(
  chunks: ReadonlyMap<string, readonly Atom[]>,
  z: number,
  maxX: number,
  maxY: number,
): ReplayChunkGridResult {
  const w = Math.max(1, Math.trunc(maxX));
  const h = Math.max(1, Math.trunc(maxY));
  const grid = new Uint8Array(w * h);
  const prefix = `${Math.trunc(z)}/`;
  let recorded = false;

  for (const [key, rows] of chunks) {
    if (!key.startsWith(prefix)) continue;
    if (rows.length > 0) recorded = true;
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      const tx = Math.trunc(row[1]);
      const ty = Math.trunc(row[2]);
      if (tx < 1 || tx > w || ty < 1 || ty > h) continue;
      const cls = classifyAtomTerrain(row);
      if (cls === TERRAIN_EMPTY) continue;
      const idx = (ty - 1) * w + (tx - 1);
      const prev = grid[idx];
      if (TERRAIN_PRIORITY[cls] >= TERRAIN_PRIORITY[prev]) {
        grid[idx] = cls;
      }
    }
  }

  let nonSpaceTiles = 0;
  let lavaTiles = 0;
  let basaltRockTiles = 0;
  let stationTiles = 0;
  let sumX = 0;
  let sumY = 0;

  for (let y = 1; y <= h; y++) {
    const rowOff = (y - 1) * w;
    for (let x = 1; x <= w; x++) {
      const cls = grid[rowOff + (x - 1)];
      if (cls === TERRAIN_EMPTY) continue;
      nonSpaceTiles++;
      sumX += x;
      sumY += y;
      if (cls === TERRAIN_LAVA) lavaTiles++;
      else if (cls === TERRAIN_BASALT || cls === TERRAIN_ROCK) basaltRockTiles++;
      else if (cls === TERRAIN_FLOOR || cls === TERRAIN_WALL || cls === TERRAIN_RWALL || cls === TERRAIN_DOOR || cls === TERRAIN_WINDOW) {
        stationTiles++;
      }
    }
  }

  return {
    grid,
    recorded,
    nonSpaceTiles,
    lavaTiles,
    basaltRockTiles,
    stationTiles,
    cx: nonSpaceTiles > 0 ? Math.round(sumX / nonSpaceTiles) : Math.ceil(w / 2),
    cy: nonSpaceTiles > 0 ? Math.round(sumY / nonSpaceTiles) : Math.ceil(h / 2),
  };
}

const DEFAULT_SPACE_AREA_RE = /^(?:space|deep space|open space|void|太空|深空|宇宙空间|虚空)$/i;
const RUIN_AREA_RE = /(?:ruin|hierophant|arena|colossus|drake|ash\s*walker|megafauna|necropolis|tendril|syndicate|pirate|derelict|wreck|abandoned|shelter|bunker|temple|outpost|cult|vault|pod|shuttle|listening\s*post|遗迹|神殿|竞技场|废墟|哨站|辛迪加|海盗|前哨)/i;
const CENTCOM_RE = /(?:centcom|central\s*command|admin|中央司令部|司令部|行政中心)/i;
const LAVALAND_RE = /(?:lavaland|necropolis|hierophant|ash\s*walker|mining\s*outpost|basalt|wasteland|tendril|colossus|drake|熔岩星|熔岩|荒原)/i;
const ICEMOON_RE = /(?:ice\s*moon|icebox|glacier|tundra|frozen|冰月|冰原)/i;
const SYNDICATE_RE = /(?:syndicate|nukie|infiltrat|listening\s*post|gorlex|辛迪加)/i;
const DONK_TRADE_RE = /(?:donk|trading|trade\s*outpost|market|贸易|前哨)/i;
const TRANSIT_RE = /(?:transit|hyperspace|bluespace|跃迁|中转)/i;
const STATION_DEPT_RE = /(?:bridge|medbay|security|engineering|cargo|science|atmos|arrivals|escape|bar|kitchen|chapel|hallway|maintenance|brig|virology|chemistry|robotics|genetics|research|dorm|comms|telecomm|ai\s*upload|captain|hop|hos|cmo|ce|rd|qm|舰桥|医疗|安保|工程|货运|科研|走廊|维护|酒吧|厨房|教堂)/i;
const GENERIC_Z_NAME_RE = /^(?:z\s*\d+|level\s*\d+|z-?level\s*\d+|unknown|unnamed|)$/i;

export function isSpaceAreaName(name: string | undefined): boolean {
  const trimmed = (name ?? '').trim();
  return !trimmed || DEFAULT_SPACE_AREA_RE.test(trimmed);
}

export function isRuinAreaName(name: string | undefined): boolean {
  const trimmed = (name ?? '').trim();
  return !!trimmed && RUIN_AREA_RE.test(trimmed);
}

function classifyMobIsPlayer(m: ReplayMob, nameCounts: ReadonlyMap<string, number>, hasExplicit: boolean): boolean {
  if (m.player === true || !!(m.key && m.key.trim())) return true;
  if (hasExplicit) return false;
  const trimmed = (m.name ?? '').trim();
  const count = nameCounts.get(trimmed.toLowerCase()) ?? 1;
  const isBotPrefix = /[\uE000-\uF8FF]/.test(trimmed);
  if (trimmed.length > 0 && !isBotPrefix && count < 3) {
    const hasNonAscii = /[^\x00-\x7F]/.test(trimmed);
    const multiWordProper = /\s/.test(trimmed) && /[A-Z]/.test(trimmed);
    const uniqueCapitalized = /^[A-Z]/.test(trimmed) && count === 1;
    return hasNonAscii || multiWordProper || uniqueCapitalized;
  }
  return false;
}

export function countPlayersByZ(mobs: readonly ReplayMob[]): Map<number, number> {
  const nameCounts = new Map<string, number>();
  let hasExplicit = false;
  for (const m of mobs) {
    const k = (m.name ?? '').trim().toLowerCase();
    if (k) nameCounts.set(k, (nameCounts.get(k) ?? 0) + 1);
    if (m.player === true || !!(m.key && m.key.trim())) hasExplicit = true;
  }
  const byZ = new Map<number, number>();
  for (const m of mobs) {
    if (!Number.isFinite(m.z)) continue;
    if (!classifyMobIsPlayer(m, nameCounts, hasExplicit)) continue;
    const z = Math.trunc(m.z);
    byZ.set(z, (byZ.get(z) ?? 0) + 1);
  }
  return byZ;
}

export interface ReplayZChunkStats {
  chunks: number;
  nonSpace: number;
  lava: number;
  basaltRock: number;
  station: number;
}

/** Collect lightweight per-Z terrain statistics once per structural map/chunk
 * change instead of rescanning every chunk on every live replay tick. Skips
 * turf classification for Z-levels whose authoritative metadata already supplies
 * a non-generic name. */
export function computeReplayChunkStatsByZ(
  chunks: ReadonlyMap<string, readonly Atom[]>,
  maxZ: number,
  provided?: ReadonlyMap<number, ReplayZLevelMeta>,
): Map<number, ReplayZChunkStats> {
  const chunkStatsByZ = new Map<number, ReplayZChunkStats>();
  for (const [key, rows] of chunks) {
    const slash = key.indexOf('/');
    if (slash <= 0) continue;
    const z = Number.parseInt(key.slice(0, slash), 10);
    if (!Number.isFinite(z) || z < 1 || z > maxZ) continue;
    let st = chunkStatsByZ.get(z);
    if (!st) chunkStatsByZ.set(z, st = { chunks: 0, nonSpace: 0, lava: 0, basaltRock: 0, station: 0 });
    if (rows.length > 0) st.chunks++;
    const auth = provided?.get(z);
    const authName = (auth?.name ?? '').trim();
    if (authName && !GENERIC_Z_NAME_RE.test(authName)) continue;
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      if (row[3] !== 0) continue; // turf stats suffice for fast Z classification
      const cls = classifyAtomTerrain(row);
      if (cls === TERRAIN_EMPTY) continue;
      st.nonSpace++;
      if (cls === TERRAIN_LAVA) st.lava++;
      else if (cls === TERRAIN_BASALT || cls === TERRAIN_ROCK) st.basaltRock++;
      else st.station++;
    }
  }
  return chunkStatsByZ;
}

/** Merge authoritative header/index `z_levels` with live mob counts and smart auto-decoding
 * for legacy `.dmrec` files that lack explicit `z_levels` metadata. */
export function inferReplayZLevels(
  header: Pick<ReplayArchiveHeader, 'map_name' | 'max_x' | 'max_y' | 'max_z' | 'z_levels'>,
  indexMobs: readonly ReplayMob[],
  liveMobs: readonly ReplayMob[],
  chunks: ReadonlyMap<string, readonly Atom[]>,
  existingZLevels?: readonly ReplayZLevelMeta[],
  precomputedChunkStats?: ReadonlyMap<number, ReplayZChunkStats>,
): ReplayZLevelMeta[] {
  const maxZ = Math.max(1, Math.min(256, Math.trunc(header.max_z || 1)));
  const maxX = Math.max(1, Math.trunc(header.max_x || 255));
  const maxY = Math.max(1, Math.trunc(header.max_y || 255));
  const provided = new Map<number, ReplayZLevelMeta>();
  for (const zl of existingZLevels ?? header.z_levels ?? []) {
    if (Number.isFinite(zl.z) && zl.z >= 1) provided.set(Math.trunc(zl.z), zl);
  }

  // Merge indexMobs + liveMobs (live overrides position) grouped by Z.
  const mobById = new Map<number, ReplayMob>();
  for (const m of indexMobs) mobById.set(m.id, m);
  for (const m of liveMobs) mobById.set(m.id, m);

  const mobsByZ = new Map<number, ReplayMob[]>();
  for (const m of mobById.values()) {
    if (!Number.isFinite(m.z)) continue;
    const z = Math.trunc(m.z);
    let list = mobsByZ.get(z);
    if (!list) mobsByZ.set(z, list = []);
    list.push(m);
  }

  const chunkStatsByZ = precomputedChunkStats ?? computeReplayChunkStatsByZ(chunks, maxZ, provided);

  const mapName = (header.map_name ?? '').trim();
  const result: ReplayZLevelMeta[] = [];
  let stationAssigned = [...provided.values()].some(z => z.is_station);

  for (let z = 1; z <= maxZ; z++) {
    const auth = provided.get(z);
    const zMobs = mobsByZ.get(z) ?? [];
    const st = chunkStatsByZ.get(z);
    const recorded = auth?.recorded ?? ((st?.chunks ?? 0) > 0);

    // Infer area boxes from mobs on this Z-level when authoritative areas are missing,
    // or merge any mob areas missing from authoritative areas.
    const authAreas = auth?.areas ? auth.areas.map(a => ({ ...a })) : [];
    const areaMap = new Map<string, ReplayAreaMeta>();
    for (const a of authAreas) {
      areaMap.set(a.name.trim().toLowerCase(), a);
    }
    const mobAreaAcc = new Map<string, {
      name: string;
      minX: number;
      minY: number;
      maxX: number;
      maxY: number;
      sx: number;
      sy: number;
      count: number;
    }>();
    for (const m of zMobs) {
      const area = m.area?.trim();
      if (!area || isSpaceAreaName(area) || !Number.isFinite(m.x) || !Number.isFinite(m.y)) continue;
      const mx = Math.max(1, Math.min(maxX, Math.trunc(m.x)));
      const my = Math.max(1, Math.min(maxY, Math.trunc(m.y)));
      const k = area.toLowerCase();
      if (areaMap.has(k)) continue;
      const acc = mobAreaAcc.get(k);
      if (acc) {
        if (mx < acc.minX) acc.minX = mx;
        if (mx > acc.maxX) acc.maxX = mx;
        if (my < acc.minY) acc.minY = my;
        if (my > acc.maxY) acc.maxY = my;
        acc.sx += mx;
        acc.sy += my;
        acc.count++;
      } else {
        mobAreaAcc.set(k, { name: area, minX: mx, minY: my, maxX: mx, maxY: my, sx: mx, sy: my, count: 1 });
      }
    }
    for (const acc of mobAreaAcc.values()) {
      const pad = acc.count === 1 ? 4 : 2;
      const min_x = Math.max(1, acc.minX - pad);
      const min_y = Math.max(1, acc.minY - pad);
      const max_x = Math.min(maxX, acc.maxX + pad);
      const max_y = Math.min(maxY, acc.maxY + pad);
      areaMap.set(acc.name.toLowerCase(), {
        name: acc.name,
        min_x,
        min_y,
        max_x,
        max_y,
        cx: Math.round(acc.sx / acc.count),
        cy: Math.round(acc.sy / acc.count),
        tiles: Math.max(acc.count, (max_x - min_x + 1) * (max_y - min_y + 1)),
        is_ruin: isRuinAreaName(acc.name),
      });
    }
    const areas = [...areaMap.values()].sort((a, b) => b.tiles - a.tiles || a.name.localeCompare(b.name));

    const areaNames = areas.map(a => a.name);
    const joinedAreas = areaNames.join(' ');
    const traits = auth?.traits ? [...auth.traits] : [];
    let isStation = auth?.is_station === true || traits.some(t => /station/i.test(t));
    let name = (auth?.name ?? '').trim();

    if (!name || GENERIC_Z_NAME_RE.test(name)) {
      const lavaBasaltRatio = st && st.nonSpace > 0 ? (st.lava + st.basaltRock) / st.nonSpace : 0;
      const deptHits = areaNames.filter(n => STATION_DEPT_RE.test(n)).length;

      if (CENTCOM_RE.test(joinedAreas)) {
        name = 'Central Command';
      } else if (LAVALAND_RE.test(joinedAreas) || (lavaBasaltRatio >= 0.35 && (st?.lava ?? 0) > 0)) {
        name = 'Lavaland';
      } else if (ICEMOON_RE.test(joinedAreas)) {
        name = 'Ice Moon';
      } else if (isStation || deptHits >= 2 || (deptHits >= 1 && !stationAssigned && z === 2)) {
        isStation = true;
        stationAssigned = true;
        name = mapName && !GENERIC_Z_NAME_RE.test(mapName) ? mapName : 'Station';
      } else if (DONK_TRADE_RE.test(joinedAreas)) {
        const match = areaNames.find(n => DONK_TRADE_RE.test(n));
        name = match || 'Trade Outpost';
      } else if (SYNDICATE_RE.test(joinedAreas)) {
        name = 'Syndicate Base';
      } else if (TRANSIT_RE.test(joinedAreas)) {
        name = 'Transit';
      } else if (areaNames.length > 0) {
        // Pick the most prominent non-space area name
        name = areaNames[0];
      } else if (!stationAssigned && recorded && (st?.station ?? 0) > 0 && ((z === 2 && maxZ >= 2) || maxZ === 1)) {
        isStation = true;
        stationAssigned = true;
        name = mapName && !GENERIC_Z_NAME_RE.test(mapName) ? mapName : 'Station';
      } else if (recorded && st && st.nonSpace === 0) {
        name = 'Deep Space';
      } else if (recorded && lavaBasaltRatio >= 0.45) {
        name = 'Lavaland';
      } else {
        name = '';
      }
    }

    result.push({
      z,
      name,
      ...(traits.length ? { traits } : {}),
      ...(isStation ? { is_station: true } : {}),
      recorded,
      ...(areas.length ? { areas } : {}),
    });
  }

  return result;
}

/** Smart non-space landing point for jumping to a Z-level without explicit (x, y). */
export function pickInitialStationZ(
  zLevels: readonly ReplayZLevelMeta[] | undefined,
  liveMobs: readonly ReplayMob[],
  chunks: ReadonlyMap<string, readonly Atom[]>,
  fallbackZ = 1,
): number {
  const levels = zLevels ?? [];
  const stationRecorded = levels.find(zl => zl.is_station && zl.recorded);
  if (stationRecorded) return stationRecorded.z;
  const stationAny = levels.find(zl => zl.is_station);
  if (stationAny) return stationAny.z;

  const nonStationTraits = new Set(['Centcom', 'Transit', 'Space', 'Mining', 'Away']);
  const playersByZ = countPlayersByZ(liveMobs);
  let bestZ: number | undefined;
  let bestScore = 0;
  for (const zl of levels) {
    if (!zl.recorded) continue;
    if ((zl.traits ?? []).some(t => nonStationTraits.has(t))) continue;
    const prefix = `${zl.z}/`;
    let interior = 0;
    for (const [key, rows] of chunks) {
      if (!key.startsWith(prefix)) continue;
      for (let i = 0; i < rows.length; i++) {
        const cls = classifyAtomTerrain(rows[i]);
        if (
          cls === TERRAIN_FLOOR || cls === TERRAIN_PLATING || cls === TERRAIN_WALL
          || cls === TERRAIN_RWALL || cls === TERRAIN_DOOR || cls === TERRAIN_WINDOW
          || cls === TERRAIN_STRUCTURE
        ) {
          interior++;
        }
      }
    }
    const score = interior + (playersByZ.get(zl.z) ?? 0) * 500 + (zl.areas?.length ?? 0) * 25;
    if (score > bestScore) {
      bestScore = score;
      bestZ = zl.z;
    }
  }
  if (bestZ !== undefined) return bestZ;
  const firstRecorded = levels.find(zl => zl.recorded);
  if (firstRecorded) return firstRecorded.z;
  return fallbackZ;
}

/** Find the geometric center of station interior tiles on `z` for first-frame landing,
 * preferring the station centroid when non-space or the closest dense interior chunk to it. */
export function getStationCenterLandingPoint(
  z: number,
  zLevels: readonly ReplayZLevelMeta[] | undefined,
  liveMobs: readonly ReplayMob[],
  chunks: ReadonlyMap<string, readonly Atom[]>,
  maxX: number,
  maxY: number,
): { x: number; y: number } | undefined {
  const tz = Math.trunc(z);
  const w = Math.max(1, Math.trunc(maxX));
  const h = Math.max(1, Math.trunc(maxY));
  const classified = classifyReplayChunksToGrid(chunks, tz, w, h);
  if (classified.recorded) {
    const grid = classified.grid;
    let sumX = 0, sumY = 0, weightSum = 0;
    for (let y = 1; y <= h; y++) {
      const rowOff = (y - 1) * w;
      for (let x = 1; x <= w; x++) {
        const cls = grid[rowOff + (x - 1)];
        if (
          cls === TERRAIN_FLOOR || cls === TERRAIN_PLATING || cls === TERRAIN_WALL
          || cls === TERRAIN_RWALL || cls === TERRAIN_DOOR || cls === TERRAIN_WINDOW
          || cls === TERRAIN_STRUCTURE
        ) {
          sumX += x;
          sumY += y;
          weightSum++;
        }
      }
    }
    if (weightSum > 0) {
      const cx = Math.max(1, Math.min(w, Math.round(sumX / weightSum)));
      const cy = Math.max(1, Math.min(h, Math.round(sumY / weightSum)));
      let nearInterior = 0;
      const x0 = Math.max(1, cx - 3), x1 = Math.min(w, cx + 3);
      const y0 = Math.max(1, cy - 3), y1 = Math.min(h, cy + 3);
      for (let ty = y0; ty <= y1; ty++) {
        const rowOff = (ty - 1) * w;
        for (let tx = x0; tx <= x1; tx++) {
          if (grid[rowOff + (tx - 1)] !== TERRAIN_EMPTY) nearInterior++;
        }
      }
      if (nearInterior >= 4) return { x: cx, y: cy };

      const chunksX = Math.ceil(w / 16);
      const chunksY = Math.ceil(h / 16);
      let bestRank = -Infinity;
      let bestXY: { x: number; y: number } | undefined;
      for (let cgy = 0; cgy < chunksY; cgy++) {
        const by0 = cgy * 16 + 1, by1 = Math.min(h, by0 + 15);
        for (let cgx = 0; cgx < chunksX; cgx++) {
          const bx0 = cgx * 16 + 1, bx1 = Math.min(w, bx0 + 15);
          let sx = 0, sy = 0, cnt = 0;
          for (let y = by0; y <= by1; y++) {
            const rowOff = (y - 1) * w;
            for (let x = bx0; x <= bx1; x++) {
              const cls = grid[rowOff + (x - 1)];
              if (
                cls === TERRAIN_FLOOR || cls === TERRAIN_PLATING || cls === TERRAIN_WALL
                || cls === TERRAIN_RWALL || cls === TERRAIN_DOOR || cls === TERRAIN_WINDOW
                || cls === TERRAIN_STRUCTURE
              ) {
                sx += x;
                sy += y;
                cnt++;
              }
            }
          }
          if (cnt >= 12) {
            const mx = Math.round(sx / cnt);
            const my = Math.round(sy / cnt);
            const dist = Math.hypot(mx - cx, my - cy);
            const rank = cnt / (1 + dist * 0.12);
            if (rank > bestRank) {
              bestRank = rank;
              bestXY = { x: mx, y: my };
            }
          }
        }
      }
      if (bestXY) return bestXY;
    }
  }
  return getZLevelLandingPoint(tz, zLevels, liveMobs, chunks, w, h);
}

export function getZLevelLandingPoint(
  z: number,
  zLevels: readonly ReplayZLevelMeta[] | undefined,
  liveMobs: readonly ReplayMob[],
  chunks: ReadonlyMap<string, readonly Atom[]>,
  maxX: number,
  maxY: number,
): { x: number; y: number } | undefined {
  const tz = Math.trunc(z);
  const nameCounts = new Map<string, number>();
  let hasExplicit = false;
  for (const m of liveMobs) {
    const k = (m.name ?? '').trim().toLowerCase();
    if (k) nameCounts.set(k, (nameCounts.get(k) ?? 0) + 1);
    if (m.player === true || !!(m.key && m.key.trim())) hasExplicit = true;
  }

  // 1. First live player on this Z-level
  for (const m of liveMobs) {
    if (Math.trunc(m.z) !== tz || !Number.isFinite(m.x) || !Number.isFinite(m.y)) continue;
    if (classifyMobIsPlayer(m, nameCounts, hasExplicit)) {
      return {
        x: Math.max(1, Math.min(maxX, Math.round(m.x))),
        y: Math.max(1, Math.min(maxY, Math.round(m.y))),
      };
    }
  }

  // 2. Most central / largest named non-space area centroid
  const zl = zLevels?.find(item => item.z === tz);
  const namedAreas = (zl?.areas ?? []).filter(a => !isSpaceAreaName(a.name));
  if (namedAreas.length > 0) {
    const best = namedAreas[0];
    return {
      x: Math.max(1, Math.min(maxX, Math.round(best.cx))),
      y: Math.max(1, Math.min(maxY, Math.round(best.cy))),
    };
  }

  // 3. Densest non-space chunk centroid on this Z-level
  const prefix = `${tz}/`;
  let bestCount = 0;
  let bestSx = 0;
  let bestSy = 0;
  for (const [key, rows] of chunks) {
    if (!key.startsWith(prefix) || !rows.length) continue;
    let count = 0;
    let sx = 0;
    let sy = 0;
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      if (row[3] !== 0) continue;
      if (classifyAtomTerrain(row) === TERRAIN_EMPTY) continue;
      count++;
      sx += row[1];
      sy += row[2];
    }
    if (count > bestCount) {
      bestCount = count;
      bestSx = sx;
      bestSy = sy;
    }
  }
  if (bestCount > 0) {
    return {
      x: Math.max(1, Math.min(maxX, Math.round(bestSx / bestCount))),
      y: Math.max(1, Math.min(maxY, Math.round(bestSy / bestCount))),
    };
  }

  // 4. Any mob on this Z-level
  for (const m of liveMobs) {
    if (Math.trunc(m.z) === tz && Number.isFinite(m.x) && Number.isFinite(m.y)) {
      return {
        x: Math.max(1, Math.min(maxX, Math.round(m.x))),
        y: Math.max(1, Math.min(maxY, Math.round(m.y))),
      };
    }
  }

  return undefined;
}

/** Check whether a tile (or immediate 3x3 neighborhood) has any non-space recorded terrain on Z. */
export function hasNonSpaceAt(
  chunks: ReadonlyMap<string, readonly Atom[]>,
  z: number,
  x: number,
  y: number,
): boolean {
  const tz = Math.trunc(z);
  const cx = Math.floor((Math.trunc(x) - 1) / 16);
  const cy = Math.floor((Math.trunc(y) - 1) / 16);
  for (let dy = -1; dy <= 1; dy++) {
    for (let dx = -1; dx <= 1; dx++) {
      const rows = chunks.get(`${tz}/${cx + dx}/${cy + dy}`);
      if (!rows) continue;
      for (let i = 0; i < rows.length; i++) {
        const row = rows[i];
        if (Math.abs(row[1] - x) <= 4 && Math.abs(row[2] - y) <= 4 && classifyAtomTerrain(row) !== TERRAIN_EMPTY) {
          return true;
        }
      }
    }
  }
  return false;
}

function localizedZBaseName(zl: ReplayZLevelMeta, locale: Locale): string {
  const raw = (zl.name ?? '').trim();
  const isZhHans = locale === 'zh-Hans';
  const isZhHant = locale === 'zh-Hant';
  const isZh = isZhHans || isZhHant;
  const isJa = locale === 'ja';
  const isKo = locale === 'ko';
  const isRu = locale === 'ru';
  const isEs = locale === 'es';

  const unrecorded = isZhHans ? '未录制' : isZhHant ? '未錄製' : isJa ? '未記録' : isKo ? '미녹화' : isRu ? 'Не записано' : isEs ? 'Sin grabar' : 'Unrecorded';
  const stationWord = isZhHans ? '空间站' : isZhHant ? '太空站' : isJa ? 'ステーション' : isKo ? '우주정거장' : isRu ? 'Станция' : isEs ? 'Estación' : 'Station';

  if (zl.recorded === false && (!raw || GENERIC_Z_NAME_RE.test(raw))) {
    return unrecorded;
  }

  if (CENTCOM_RE.test(raw)) {
    return isZh ? '中央司令部' : isJa ? '中央司令部' : isKo ? '중앙 사령부' : isRu ? 'ЦентКом' : isEs ? 'Comando Central' : 'Central Command';
  }
  if (/^lavaland$/i.test(raw)) {
    return isZhHans ? '熔岩星 · Lavaland' : isZhHant ? '熔岩星 · Lavaland' : isJa ? '溶岩星 · Lavaland' : isKo ? '용암행성 · Lavaland' : 'Lavaland';
  }
  if (/^ice\s*moon$/i.test(raw)) {
    return isZh ? '冰月 · Ice Moon' : 'Ice Moon';
  }
  if (/^syndicate\s*base$/i.test(raw)) {
    return isZh ? '辛迪加基地' : isJa ? 'シンジケート基地' : isKo ? '신디케이트 기지' : 'Syndicate Base';
  }
  if (/^deep\s*space$/i.test(raw)) {
    return isZh ? '深空' : isJa ? '深宇宙' : isKo ? '심우주' : isRu ? 'Космос' : isEs ? 'Espacio profundo' : 'Deep Space';
  }
  if (/^transit$/i.test(raw)) {
    return isZhHans ? '跃迁空间' : isZhHant ? '躍遷空間' : 'Transit';
  }

  if (zl.is_station) {
    if (!raw || /^station$/i.test(raw) || raw === stationWord) return stationWord;
    if (raw.toLowerCase().includes(stationWord.toLowerCase())) return raw;
    return `${stationWord} · ${raw}`;
  }

  if (raw && !GENERIC_Z_NAME_RE.test(raw)) {
    return zl.recorded === false ? `${raw} (${unrecorded})` : raw;
  }
  return zl.recorded === false ? unrecorded : '';
}

/** Crisp single-line Z-level label for `<select>` dropdowns and minimap corner badges. */
export function formatZLevelLabel(
  zl: ReplayZLevelMeta,
  locale: Locale,
  playerCount?: number,
): string {
  const base = localizedZBaseName(zl, locale);
  const head = base ? `Z${zl.z} · ${base}` : `Z${zl.z}`;
  if (playerCount && playerCount > 0) {
    const suffix = (locale === 'zh-Hans' || locale === 'zh-Hant' || locale === 'ja')
      ? ` (${playerCount}人)`
      : locale === 'ko'
        ? ` (${playerCount}명)`
        : ` (${playerCount}p)`;
    return head + suffix;
  }
  return head;
}

export interface ReplayMinimapHighlight {
  x: number;
  y: number;
  z: number;
  areaName?: string;
  label?: string;
}

export interface ReplayMinimapRenderState {
  z: number;
  maxX: number;
  maxY: number;
  rev: number;
  recorded: boolean;
  grid?: Uint8Array | null;
  zLevel?: ReplayZLevelMeta;
  locale: Locale;
  mobs: readonly ReplayMob[];
  follow?: number;
  markers: readonly ReplayMarker[];
  cameraX?: number;
  cameraY?: number;
  cameraZ?: number;
  viewRx?: number;
  viewRy?: number;
  hoveredAreaName?: string | null;
  hoveredPlayerId?: number | null;
  highlight?: ReplayMinimapHighlight | null;
}

export interface ReplayMinimapLayout {
  ox: number;
  oy: number;
  mapW: number;
  mapH: number;
  scale: number;
  maxX: number;
  maxY: number;
}

export function computeMinimapLayout(
  canvasW: number,
  canvasH: number,
  maxX: number,
  maxY: number,
): ReplayMinimapLayout {
  const w = Math.max(1, maxX);
  const h = Math.max(1, maxY);
  const scale = Math.min(canvasW / w, canvasH / h);
  const mapW = w * scale;
  const mapH = h * scale;
  const ox = (canvasW - mapW) * 0.5;
  const oy = (canvasH - mapH) * 0.5;
  return { ox, oy, mapW, mapH, scale, maxX: w, maxY: h };
}

export interface ReplayMinimapHit {
  x: number;
  y: number;
  inBounds: boolean;
  area?: ReplayAreaMeta;
  player?: ReplayMob;
  marker?: ReplayMarker;
}

/** Hit-test a canvas pixel position (in canvas backing coordinates) against world tile,
 * smallest enclosing non-space area, nearest player dot (~8px), and nearest event marker (~8px). */
export function hitTestReplayMinimap(
  canvasX: number,
  canvasY: number,
  canvasW: number,
  canvasH: number,
  state: Pick<ReplayMinimapRenderState, 'z' | 'maxX' | 'maxY' | 'zLevel' | 'mobs' | 'markers'>,
): ReplayMinimapHit {
  const layout = computeMinimapLayout(canvasW, canvasH, state.maxX, state.maxY);
  const { ox, oy, mapW, mapH, scale, maxX, maxY } = layout;
  const inBounds = canvasX >= ox && canvasX <= ox + mapW && canvasY >= oy && canvasY <= oy + mapH;
  const fx = 1 + ((canvasX - ox) / Math.max(1e-6, mapW)) * maxX;
  const fy = maxY - ((canvasY - oy) / Math.max(1e-6, mapH)) * maxY;
  const x = Math.max(1, Math.min(maxX, Math.round(fx)));
  const y = Math.max(1, Math.min(maxY, Math.round(fy)));

  // Smallest enclosing non-space area (matching World Builder live-mode.ts)
  let bestArea: ReplayAreaMeta | undefined;
  let bestSpan = Infinity;
  for (const a of state.zLevel?.areas ?? []) {
    if (isSpaceAreaName(a.name)) continue;
    if (fx >= a.min_x - 2 && fx <= a.max_x + 2 && fy >= a.min_y - 2 && fy <= a.max_y + 2) {
      const span = Math.max(1, (a.max_x - a.min_x + 1) * (a.max_y - a.min_y + 1));
      if (span < bestSpan) {
        bestArea = a;
        bestSpan = span;
      }
    }
  }

  // Nearest player dot within 8px radius
  const nameCounts = new Map<string, number>();
  let hasExplicit = false;
  for (const m of state.mobs) {
    const k = (m.name ?? '').trim().toLowerCase();
    if (k) nameCounts.set(k, (nameCounts.get(k) ?? 0) + 1);
    if (m.player === true || !!(m.key && m.key.trim())) hasExplicit = true;
  }
  const hitR2 = 8.5 * 8.5;
  let bestPlayer: ReplayMob | undefined;
  let bestPlayerD2 = hitR2;
  for (const m of state.mobs) {
    if (Math.trunc(m.z) !== Math.trunc(state.z)) continue;
    if (!classifyMobIsPlayer(m, nameCounts, hasExplicit)) continue;
    const px = ox + (m.x - 0.5) * scale;
    const py = oy + (maxY - m.y + 0.5) * scale;
    const d2 = (canvasX - px) * (canvasX - px) + (canvasY - py) * (canvasY - py);
    if (d2 <= bestPlayerD2) {
      bestPlayerD2 = d2;
      bestPlayer = m;
    }
  }

  // Nearest event marker within 8px radius
  let bestMarker: ReplayMarker | undefined;
  let bestMarkerD2 = hitR2;
  for (const mk of state.markers) {
    if (typeof mk.x !== 'number' || typeof mk.y !== 'number') continue;
    const mz = typeof mk.z === 'number' && Number.isFinite(mk.z) ? Math.trunc(mk.z) : 1;
    if (mz !== Math.trunc(state.z)) continue;
    const px = ox + (mk.x - 0.5) * scale;
    const py = oy + (maxY - mk.y + 0.5) * scale;
    const d2 = (canvasX - px) * (canvasX - px) + (canvasY - py) * (canvasY - py);
    if (d2 <= bestMarkerD2) {
      bestMarkerD2 = d2;
      bestMarker = mk;
    }
  }

  return { x, y, inBounds, area: bestArea, player: bestPlayer, marker: bestMarker };
}

interface MinimapBitmapCache {
  canvas: HTMLCanvasElement;
  z: number;
  rev: number;
  maxX: number;
  maxY: number;
  gridRef: Uint8Array | null;
}

const bitmapCacheByCanvas = new WeakMap<HTMLCanvasElement, MinimapBitmapCache>();

function ensureTerrainBitmap(
  target: HTMLCanvasElement,
  z: number,
  rev: number,
  maxX: number,
  maxY: number,
  grid: Uint8Array | null | undefined,
): HTMLCanvasElement | null {
  if (!grid || grid.length < maxX * maxY) return null;
  const cached = bitmapCacheByCanvas.get(target);
  if (
    cached
    && cached.z === z
    && cached.rev === rev
    && cached.maxX === maxX
    && cached.maxY === maxY
    && cached.gridRef === grid
  ) {
    return cached.canvas;
  }
  const doc = target.ownerDocument;
  if (!doc || typeof doc.createElement !== 'function') return null;
  const off = cached?.canvas ?? doc.createElement('canvas');
  if (off.width !== maxX) off.width = maxX;
  if (off.height !== maxY) off.height = maxY;
  const octx = off.getContext('2d');
  if (!octx || typeof octx.createImageData !== 'function') return null;
  const img = octx.createImageData(maxX, maxY);
  const data = img.data;
  for (let y = 1; y <= maxY; y++) {
    const srcRow = (y - 1) * maxX;
    const dstRow = (maxY - y) * maxX;
    for (let x = 0; x < maxX; x++) {
      const cls = grid[srcRow + x];
      const rgba = TERRAIN_PALETTE[cls] ?? TERRAIN_PALETTE[0];
      const p = (dstRow + x) * 4;
      data[p] = rgba[0];
      data[p + 1] = rgba[1];
      data[p + 2] = rgba[2];
      data[p + 3] = rgba[3];
    }
  }
  octx.putImageData(img, 0, 0);
  bitmapCacheByCanvas.set(target, { canvas: off, z, rev, maxX, maxY, gridRef: grid });
  return off;
}

/** Render the World-Builder-style dark radar minimap onto a 2D canvas. */
export function renderReplayMinimap(
  canvas: HTMLCanvasElement,
  state: ReplayMinimapRenderState,
): void {
  const ctx = canvas.getContext?.('2d');
  if (!ctx) return;

  const cw = canvas.width || 280;
  const ch = canvas.height || 280;
  const layout = computeMinimapLayout(cw, ch, state.maxX, state.maxY);
  const { ox, oy, mapW, mapH, scale, maxX, maxY } = layout;
  const toCx = (tx: number) => ox + (tx - 1) * scale;
  const toCy = (ty: number) => oy + (maxY - ty) * scale;

  ctx.save();
  ctx.fillStyle = '#070d18';
  ctx.fillRect(0, 0, cw, ch);

  // Terrain bitmap (cached 1px-per-tile offscreen canvas)
  const bmp = ensureTerrainBitmap(canvas, state.z, state.rev, maxX, maxY, state.grid);
  ctx.imageSmoothingEnabled = false;
  if (bmp) {
    ctx.drawImage(bmp, ox, oy, mapW, mapH);
  } else {
    ctx.fillStyle = '#0a1222';
    ctx.fillRect(ox, oy, mapW, mapH);
  }

  // Subtle 32-tile radar grid
  ctx.strokeStyle = 'rgba(148, 163, 184, 0.11)';
  ctx.lineWidth = 1;
  for (let gx = 32; gx < maxX; gx += 32) {
    const px = Math.round(toCx(gx)) + 0.5;
    ctx.beginPath();
    ctx.moveTo(px, oy);
    ctx.lineTo(px, oy + mapH);
    ctx.stroke();
  }
  for (let gy = 32; gy < maxY; gy += 32) {
    const py = Math.round(toCy(gy)) + 0.5;
    ctx.beginPath();
    ctx.moveTo(ox, py);
    ctx.lineTo(ox + mapW, py);
    ctx.stroke();
  }

  // Color-coded area bounding boxes (teal normal, amber ruins, bright sky hover/highlight)
  const nonSpaceAreas = (state.zLevel?.areas ?? []).filter(a => !isSpaceAreaName(a.name));
  const hoveredLower = state.hoveredAreaName?.trim().toLowerCase() ?? '';
  const highlightAreaLower = state.highlight && Math.trunc(state.highlight.z) === Math.trunc(state.z)
    ? (state.highlight.areaName?.trim().toLowerCase() ?? '')
    : '';
  for (const a of nonSpaceAreas) {
    const rx = toCx(a.min_x);
    const ry = toCy(a.max_y);
    const rw = Math.max(2, (a.max_x - a.min_x + 1) * scale);
    const rh = Math.max(2, (a.max_y - a.min_y + 1) * scale);
    const lower = a.name.trim().toLowerCase();
    const isHov = (hoveredLower && lower === hoveredLower) || (highlightAreaLower && lower === highlightAreaLower);
    if (isHov) {
      ctx.fillStyle = a.is_ruin ? 'rgba(251, 191, 36, 0.42)' : 'rgba(56, 189, 248, 0.36)';
      ctx.strokeStyle = a.is_ruin ? '#fde68a' : '#7dd3fc';
      ctx.lineWidth = 1.5;
    } else if (a.is_ruin) {
      ctx.fillStyle = 'rgba(245, 158, 11, 0.22)';
      ctx.strokeStyle = 'rgba(251, 191, 36, 0.72)';
      ctx.lineWidth = 1;
    } else {
      ctx.fillStyle = 'rgba(45, 212, 191, 0.14)';
      ctx.strokeStyle = 'rgba(45, 212, 191, 0.5)';
      ctx.lineWidth = 1;
    }
    ctx.fillRect(rx, ry, rw, rh);
    ctx.strokeRect(rx + 0.5, ry + 0.5, Math.max(1, rw - 1), Math.max(1, rh - 1));
  }

  // Non-overlapping top area labels
  if (nonSpaceAreas.length > 0) {
    const labelCandidates = [...nonSpaceAreas]
      .sort((a, b) => Number(!!b.is_ruin) - Number(!!a.is_ruin) || b.tiles - a.tiles)
      .slice(0, 18);
    const placed: [number, number, number, number][] = [];
    ctx.font = '9.5px system-ui, -apple-system, sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    for (const a of labelCandidates) {
      const lx = ox + (a.cx - 0.5) * scale;
      const ly = oy + (maxY - a.cy + 0.5) * scale;
      if (ly < oy + 22 || ly > oy + mapH - 8) continue;
      const text = a.name.length > 16 ? a.name.slice(0, 15) + '…' : a.name;
      const estW = Math.max(24, text.length * 5.8);
      const box: [number, number, number, number] = [lx - estW * 0.5 - 3, ly - 7, lx + estW * 0.5 + 3, ly + 7];
      if (placed.some(p => !(box[2] < p[0] || box[0] > p[2] || box[3] < p[1] || box[1] > p[3]))) continue;
      placed.push(box);
      ctx.fillStyle = 'rgba(7, 13, 24, 0.72)';
      ctx.fillRect(box[0] + 1, box[1] + 1, box[2] - box[0] - 2, box[3] - box[1] - 2);
      ctx.fillStyle = a.is_ruin ? '#fde68a' : 'rgba(226, 232, 240, 0.88)';
      ctx.fillText(text, lx, ly);
      if (placed.length >= 10) break;
    }
    ctx.textAlign = 'start';
    ctx.textBaseline = 'alphabetic';
  }

  // Classify mobs on this Z-level into NPCs and Players
  const nameCounts = new Map<string, number>();
  let hasExplicit = false;
  for (const m of state.mobs) {
    const k = (m.name ?? '').trim().toLowerCase();
    if (k) nameCounts.set(k, (nameCounts.get(k) ?? 0) + 1);
    if (m.player === true || !!(m.key && m.key.trim())) hasExplicit = true;
  }

  // Subtle NPC dots
  ctx.fillStyle = 'rgba(148, 163, 184, 0.52)';
  for (const m of state.mobs) {
    if (Math.trunc(m.z) !== Math.trunc(state.z)) continue;
    if (classifyMobIsPlayer(m, nameCounts, hasExplicit)) continue;
    const px = ox + (m.x - 0.5) * scale;
    const py = oy + (maxY - m.y + 0.5) * scale;
    ctx.fillRect(px - 1, py - 1, 2, 2);
  }

  // Event markers (death #ff667d, explosion #ffb943, bookmark #5de5c7)
  for (const mk of state.markers) {
    if (typeof mk.x !== 'number' || typeof mk.y !== 'number') continue;
    const mz = typeof mk.z === 'number' && Number.isFinite(mk.z) ? Math.trunc(mk.z) : 1;
    if (mz !== Math.trunc(state.z)) continue;
    const px = ox + (mk.x - 0.5) * scale;
    const py = oy + (maxY - mk.y + 0.5) * scale;
    ctx.fillStyle = mk.kind === 'death' ? '#ff667d' : mk.kind === 'explosion' ? '#ffb943' : '#5de5c7';
    ctx.beginPath();
    ctx.moveTo(px, py - 3.5);
    ctx.lineTo(px + 3.5, py);
    ctx.lineTo(px, py + 3.5);
    ctx.lineTo(px - 3.5, py);
    ctx.closePath();
    ctx.fill();
    ctx.strokeStyle = '#090f19';
    ctx.lineWidth = 0.8;
    ctx.stroke();
  }

  // Live player dots (#22c55e, gold ring on followed mob)
  for (const m of state.mobs) {
    if (Math.trunc(m.z) !== Math.trunc(state.z)) continue;
    if (!classifyMobIsPlayer(m, nameCounts, hasExplicit)) continue;
    const px = ox + (m.x - 0.5) * scale;
    const py = oy + (maxY - m.y + 0.5) * scale;
    const isFollowed = state.follow != null && m.id === state.follow;
    const isHov = state.hoveredPlayerId != null && m.id === state.hoveredPlayerId;
    if (isFollowed || isHov) {
      ctx.strokeStyle = isFollowed ? '#fbbf24' : '#7dd3fc';
      ctx.lineWidth = 1.6;
      ctx.beginPath();
      ctx.arc(px, py, 6, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.fillStyle = '#22c55e';
    ctx.beginPath();
    ctx.arc(px, py, 3.3, 0, Math.PI * 2);
    ctx.fill();
    ctx.strokeStyle = '#052e16';
    ctx.lineWidth = 1;
    ctx.stroke();
  }

  // Highlighted list-hover target reticle
  if (state.highlight && Math.trunc(state.highlight.z) === Math.trunc(state.z)) {
    const hx = ox + (state.highlight.x - 0.5) * scale;
    const hy = oy + (maxY - state.highlight.y + 0.5) * scale;
    ctx.strokeStyle = '#fbbf24';
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(hx, hy, 7.5, 0, Math.PI * 2);
    ctx.stroke();
  }

  // Current camera viewport dashed cyan box (#5cf2ff)
  if (
    state.cameraZ !== undefined
    && Math.trunc(state.cameraZ) === Math.trunc(state.z)
    && typeof state.cameraX === 'number'
    && typeof state.cameraY === 'number'
  ) {
    const rxTiles = state.viewRx ?? 8;
    const ryTiles = state.viewRy ?? 7;
    const visW = rxTiles * 2 + 1;
    const visH = ryTiles * 2 + 1;
    const vx = ox + (state.cameraX - 0.5 - visW * 0.5) * scale;
    const vy = oy + (maxY - state.cameraY + 0.5 - visH * 0.5) * scale;
    const vw = Math.max(4, visW * scale);
    const vh = Math.max(4, visH * scale);
    ctx.save();
    ctx.fillStyle = 'rgba(92, 242, 255, 0.14)';
    ctx.fillRect(vx, vy, vw, vh);
    ctx.strokeStyle = '#5cf2ff';
    ctx.lineWidth = 1.5;
    ctx.setLineDash([4, 3]);
    ctx.strokeRect(vx + 0.5, vy + 0.5, Math.max(2, vw - 1), Math.max(2, vh - 1));
    ctx.restore();
  }

  // Subtle map boundary frame
  ctx.strokeStyle = 'rgba(110, 199, 232, 0.32)';
  ctx.lineWidth = 1;
  ctx.strokeRect(ox + 0.5, oy + 0.5, Math.max(1, mapW - 1), Math.max(1, mapH - 1));

  // Unrecorded notice when no terrain & no named areas exist
  if (!state.recorded && nonSpaceAreas.length === 0) {
    const isZh = state.locale === 'zh-Hans' || state.locale === 'zh-Hant';
    const msg = state.locale === 'zh-Hans' ? '该 Z 层未录制地形'
      : state.locale === 'zh-Hant' ? '該 Z 層未錄製地形'
      : state.locale === 'ja' ? 'この Z 階層は未記録です'
      : state.locale === 'ko' ? '이 Z 층은 녹화되지 않았습니다'
      : state.locale === 'ru' ? 'Уровень Z не записан'
      : state.locale === 'es' ? 'Nivel Z sin grabar'
      : 'Z-level not recorded';
    ctx.fillStyle = 'rgba(15, 23, 42, 0.72)';
    ctx.fillRect(ox + 16, oy + mapH * 0.5 - 14, Math.max(10, mapW - 32), 28);
    ctx.fillStyle = 'rgba(148, 163, 184, 0.9)';
    ctx.font = isZh ? '11.5px system-ui, sans-serif' : '11px system-ui, sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(msg, ox + mapW * 0.5, oy + mapH * 0.5);
    ctx.textAlign = 'start';
    ctx.textBaseline = 'alphabetic';
  }

  // Top-left corner badge: Z{z} · {name}
  const badgeText = state.zLevel
    ? formatZLevelLabel(state.zLevel, state.locale)
    : `Z${state.z}`;
  ctx.font = '600 10.5px ui-monospace, SFMono-Regular, system-ui, monospace';
  const badgeW = Math.min(mapW - 8, Math.max(38, ctx.measureText(badgeText).width + 12));
  ctx.fillStyle = 'rgba(11, 17, 27, 0.84)';
  ctx.fillRect(ox + 4, oy + 4, badgeW, 18);
  ctx.strokeStyle = 'rgba(234, 183, 120, 0.35)';
  ctx.lineWidth = 1;
  ctx.strokeRect(ox + 4.5, oy + 4.5, Math.max(1, badgeW - 1), 17);
  ctx.fillStyle = '#e2e8f0';
  ctx.fillText(badgeText, ox + 10, oy + 16, Math.max(10, badgeW - 12));

  ctx.restore();
}
