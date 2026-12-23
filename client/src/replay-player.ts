import { DmrbDecoder, type App, type AppearanceFilter, type ViewMsg, type ServerMsg, type Atom, type ScreenObj } from './protocol.js';
import { inflateFrame } from './socket.js';
import { applyRows, applyPoses, ViewAppearances } from './view-delta.js';
import {
  FLAG_POV_SINGLE_VIEW,
  type ReplayArchive,
  type ReplayChatItem,
  type ReplayTick,
  type ReplayMob,
  type ReplayMarker,
  type ReplayMinimapData,
  type ReplayStatSnapshot,
  type ReplayZLevelMeta,
} from './replay-format.js';
import {
  classifyReplayChunksToGrid,
  computeReplayChunkStatsByZ,
  encodeGridToBase64,
  getStationCenterLandingPoint,
  getZLevelLandingPoint,
  hasNonSpaceAt,
  inferReplayZLevels,
  isSpaceAreaName,
  pickInitialStationZ,
  type ReplayZChunkStats,
} from './replay-minimap.js';
import { isRawTguiIpcPayload } from './replay-recorder.js';

export type { ReplayChatItem, ReplayMinimapData, ReplayZLevelMeta };
export type ReplayLightingMode = 'standard' | 'nightvision' | 'fullbright';
export const REPLAY_LIGHTING_MODES: readonly ReplayLightingMode[] = ['standard', 'nightvision', 'fullbright'];
export type ReplayChatCategory = 'all' | 'say' | 'radio' | 'combat' | 'system' | 'ooc';
export const REPLAY_CHAT_CATEGORIES: readonly ReplayChatCategory[] = ['all', 'say', 'radio', 'combat', 'system', 'ooc'];
export const speeds = [.25,.5,1,2,4,8];
export type ReplayAction = 'play'|'pause'|'seek'|'jump'|'step'|'speed'|'pan'|'z'|'follow'|'lighting'|'minimap'|'minimap_close'|'close';

export function classifyReplayChatCategory(item: ReplayChatItem): Exclude<ReplayChatCategory, 'all'> {
  const rawCat = item.cat?.trim().toLowerCase();
  if (rawCat === 'say' || rawCat === 'radio' || rawCat === 'combat' || rawCat === 'system' || rawCat === 'ooc') {
    return rawCat;
  }
  const raw = item.text ?? '';
  const lower = raw.toLowerCase();
  if (
    lower.includes('class="ooc') || lower.includes("class='ooc")
    || lower.includes('class="looc') || lower.includes("class='looc")
    || lower.includes('class="deadsay') || lower.includes("class='deadsay")
  ) return 'ooc';
  if (
    lower.includes('radio"') || lower.includes("radio'")
    || lower.includes('class="radio') || lower.includes("class='radio")
    || lower.includes('class="deptradio') || lower.includes('class="comradio')
    || lower.includes('class="secradio') || lower.includes('class="medradio')
    || lower.includes('class="engradio') || lower.includes('class="sciradio')
    || lower.includes('class="supradio') || lower.includes('class="srvradio')
    || lower.includes('class="syndradio')
  ) return 'radio';
  if (
    lower.includes('class="danger') || lower.includes("class='danger")
    || lower.includes('class="userdanger') || lower.includes("class='userdanger")
    || lower.includes('class="combat') || lower.includes("class='combat")
    || lower.includes('class="bolddanger') || lower.includes('class="warning')
  ) return 'combat';
  if (
    lower.includes('class="say') || lower.includes("class='say")
    || lower.includes('class="game say') || lower.includes("class='game say")
    || lower.includes('class="emote') || lower.includes("class='emote")
    || lower.includes('class="whisper') || lower.includes("class='whisper")
  ) return 'say';
  if (
    lower.includes('class="notice') || lower.includes("class='notice")
    || lower.includes('class="boldnotice') || lower.includes('class="info')
    || lower.includes('class="announce') || lower.includes('class="boldannounce')
  ) return 'system';

  const plain = raw.replace(/<[^>]+>/g, '').trim();
  const pLower = plain.toLowerCase();
  if (/^(?:\[?(?:ooc|looc|dead|dsay|ghost)\]?\s*[:：]|ooc\s*:|looc\s*:)/i.test(plain)) return 'ooc';
  if (/^\[(?:common|command|security|medical|engineering|science|supply|service|syndicate|centcom|binary|ai private|公共|通用|指挥|安全|安保|医疗|工程|科研|后勤|服务|辛迪加|中央司令部|频道)[^\]]*\]/i.test(plain)) {
    return 'radio';
  }
  if (/(?:\bhits\b|\bslashes\b|\bstabs\b|\bshoots\b|\bpunches\b|\bstrikes\b|\battacks\b|\bexplodes\b|\bshot by\b|击中|攻击|斩击|刺伤|射击|爆炸|受到.*伤害|重伤|死亡)/.test(pLower)) {
    return 'combat';
  }
  if (/(?:\bsays\b|\bwhispers\b|\bshouts\b|\byells\b|\basks\b|\bexclaims\b|\bmutters\b|说道|说[，,：:]|喊道|低语|大喊|问道)/.test(pLower)) {
    return 'say';
  }
  return 'system';
}
export type ReplayCommand = {
  action: ReplayAction;
  tick?: number;
  delta?: number;
  speed?: number;
  x?: number;
  y?: number;
  dx?: number;
  dy?: number;
  z?: number;
  mob_id?: number;
  mode?: ReplayLightingMode;
};
export interface ReplayState {
  tick: number;
  first: number;
  last: number;
  playing: boolean;
  speed: number;
  x?: number;
  y?: number;
  z: number;
  max_x?: number;
  max_y?: number;
  max_z: number;
  camera?: number[];
  mobs: ReplayMob[];
  follow?: number;
  pov: boolean;
  markers: ReplayMarker[];
  chat: ReplayChatItem[];
  statpanels?: ReplayStatSnapshot;
  lighting_mode?: ReplayLightingMode;
  z_levels?: ReplayZLevelMeta[];
  minimap?: ReplayMinimapData;
}
export interface ReplayLocation {
  kind: 'area' | 'marker';
  name: string;
  x: number;
  y: number;
  z: number;
  count?: number;
  tick?: number;
  markerKind?: string;
  mob_id?: number;
}

export function parseReplayCoordQuery(
  query: string,
  defaultZ: number,
  maxX?: number,
  maxY?: number,
  maxZ?: number,
): { x: number; y: number; z: number } | null {
  const m = /^\s*\(?\s*(\d+)\s*[,\s]+\s*(\d+)(?:\s*[,\s]+\s*z?\s*(\d+))?\s*\)?\s*$/i.exec(query);
  if (!m) return null;
  let x = Number.parseInt(m[1], 10);
  let y = Number.parseInt(m[2], 10);
  let z = m[3] !== undefined ? Number.parseInt(m[3], 10) : defaultZ;
  if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z)) return null;
  if (x < 1 || y < 1 || z < 1) return null;
  if (maxX !== undefined && maxX >= 1) x = Math.min(maxX, x);
  if (maxY !== undefined && maxY >= 1) y = Math.min(maxY, y);
  if (maxZ !== undefined && maxZ >= 1) z = Math.min(maxZ, z);
  return { x, y, z };
}

export function classifyReplayMobs(mobs: readonly ReplayMob[]): { players: ReplayMob[]; npcs: ReplayMob[] } {
  const counts = new Map<string, number>();
  let hasExplicitPlayers = false;
  for (const m of mobs) {
    const key = (m.name ?? '').trim().toLowerCase();
    if (key) counts.set(key, (counts.get(key) ?? 0) + 1);
    if (m.player === true || !!(m.key && m.key.trim())) hasExplicitPlayers = true;
  }
  const players: ReplayMob[] = [];
  const npcs: ReplayMob[] = [];
  for (const m of mobs) {
    const explicit = m.player === true || !!(m.key && m.key.trim());
    const trimmed = (m.name ?? '').trim();
    const count = counts.get(trimmed.toLowerCase()) ?? 1;
    const isBotPrefix = /[\uE000-\uF8FF]/.test(trimmed);
    let isPlayer = explicit;
    if (!isPlayer && !hasExplicitPlayers && trimmed.length > 0 && !isBotPrefix && count < 3) {
      const hasNonAscii = /[^\x00-\x7F]/.test(trimmed);
      const multiWordProper = /\s/.test(trimmed) && /[A-Z]/.test(trimmed);
      const uniqueCapitalized = /^[A-Z]/.test(trimmed) && count === 1;
      isPlayer = hasNonAscii || multiWordProper || uniqueCapitalized;
    }
    if (isPlayer) players.push(m);
    else npcs.push(m);
  }
  const byName = (a: ReplayMob, b: ReplayMob) => {
    const ap = a.player === true || !!(a.key && a.key.trim()) ? 0 : 1;
    const bp = b.player === true || !!(b.key && b.key.trim()) ? 0 : 1;
    if (ap !== bp) return ap - bp;
    return (a.name || '').localeCompare(b.name || '') || a.id - b.id;
  };
  players.sort(byName);
  npcs.sort(byName);
  return { players, npcs };
}

export function deriveReplayLocations(
  mobs: readonly ReplayMob[],
  markers: readonly ReplayMarker[],
  defaultZ: number,
  formatMarker?: (kind: string, label?: string) => string,
  zLevels?: readonly ReplayZLevelMeta[],
): ReplayLocation[] {
  const areas = new Map<string, { name: string; z: number; sx: number; sy: number; count: number; cx?: number; cy?: number }>();
  for (const m of mobs) {
    const area = m.area?.trim();
    if (!area || !Number.isFinite(m.x) || !Number.isFinite(m.y) || !Number.isFinite(m.z)) continue;
    const z = Math.trunc(m.z);
    const key = `${z}\0${area.toLowerCase()}`;
    const entry = areas.get(key);
    if (entry) {
      entry.sx += m.x;
      entry.sy += m.y;
      entry.count += 1;
    } else {
      areas.set(key, { name: area, z, sx: m.x, sy: m.y, count: 1 });
    }
  }
  for (const zl of zLevels ?? []) {
    if (!Number.isFinite(zl.z)) continue;
    const z = Math.trunc(zl.z);
    for (const a of zl.areas ?? []) {
      const areaName = a.name?.trim();
      if (!areaName || isSpaceAreaName(areaName)) continue;
      const key = `${z}\0${areaName.toLowerCase()}`;
      if (!areas.has(key)) {
        areas.set(key, { name: areaName, z, sx: a.cx, sy: a.cy, count: 0, cx: a.cx, cy: a.cy });
      }
    }
  }
  const locations: ReplayLocation[] = [];
  for (const m of markers) {
    if (typeof m.x !== 'number' || !Number.isFinite(m.x) || typeof m.y !== 'number' || !Number.isFinite(m.y)) continue;
    const z = typeof m.z === 'number' && Number.isFinite(m.z) ? Math.trunc(m.z) : defaultZ;
    locations.push({
      kind: 'marker',
      name: formatMarker ? formatMarker(m.kind, m.label) : (m.label?.trim() || m.kind),
      markerKind: m.kind,
      tick: m.tick,
      x: Math.trunc(m.x),
      y: Math.trunc(m.y),
      z,
      mob_id: m.mob_id,
    });
  }
  const areaList: ReplayLocation[] = [...areas.values()]
    .map(a => ({
      kind: 'area' as const,
      name: a.name,
      x: a.count > 0 ? Math.round(a.sx / a.count) : Math.round(a.cx ?? a.sx),
      y: a.count > 0 ? Math.round(a.sy / a.count) : Math.round(a.cy ?? a.sy),
      z: a.z,
      ...(a.count > 0 ? { count: a.count } : {}),
    }))
    .sort((a, b) => a.z - b.z || a.name.localeCompare(b.name));
  return [...locations, ...areaList];
}

export function resolveChatMobCoords(
  plainText: string,
  mobs: readonly ReplayMob[],
): { x: number; y: number; z: number } | undefined {
  const stripped = plainText.trim().replace(/^(?:\[[^\]]+\]\s*|\([^)]+\)\s*)+/, '').trim();
  if (!stripped) return undefined;
  const lower = stripped.toLowerCase();
  let best: ReplayMob | undefined;
  let bestLen = 0;
  let bestPlayer = false;
  for (const m of mobs) {
    if (!Number.isFinite(m.x) || !Number.isFinite(m.y) || !Number.isFinite(m.z)) continue;
    const name = (m.name ?? '').trim();
    if (name.length < 2) continue;
    const nLower = name.toLowerCase();
    if (!lower.startsWith(nLower)) continue;
    const next = stripped.slice(name.length, name.length + 1);
    if (next && !/[\s,:：'"（(\[说喊问低]/.test(next)) continue;
    const isPlayer = m.player === true || !!(m.key && m.key.trim());
    if (!best || (isPlayer && !bestPlayer) || (isPlayer === bestPlayer && name.length > bestLen)) {
      best = m;
      bestLen = name.length;
      bestPlayer = isPlayer;
    }
  }
  if (!best) return undefined;
  return { x: Math.trunc(best.x), y: Math.trunc(best.y), z: Math.trunc(best.z) };
}

function visible(value:unknown) {
  const v = value as {vis?:string | number; admin?:boolean};
  return !v.admin && (v.vis == null || v.vis === 0 || String(v.vis).toLowerCase()==='public');
}

/** Identifies hidden underfloor pipes/cables serialized by older server replays before
 * invisibility filtering (`invisibility = INVISIBILITY_MAXIMUM (100)`, `alpha = 128`,
 * `plane <= -5`). Exposed pipes/vents use full alpha (255 / omitted) and stay visible. */
export function isHiddenUnderfloorReplayRow(row: Atom): boolean {
  if (row[3] !== 1) return false;
  const app = row[5];
  if (!app || typeof app !== 'object' || app.a !== 128) return false;
  const plane = typeof app.p === 'number' && Number.isFinite(app.p) ? Math.trunc(app.p) : undefined;
  if (plane === undefined || plane > -5) return false;
  const icon = typeof app.i === 'string' ? app.i.toLowerCase().replace(/\\/g, '/') : '';
  if (!icon) return false;
  return icon.includes('pipes_n_cables/')
    || icon.includes('/pipes/')
    || icon.includes('/cables/')
    || icon.includes('subfloor')
    || icon.includes('disposal');
}

function stripReplayRowStep(app: App): App {
  if (!app || typeof app !== 'object' || !app.step) return app;
  const copy = { ...app };
  delete copy.step;
  return copy;
}

function relocateReplayAtom(row: Atom, x: number, y: number): Atom {
  if (row[1] === x && row[2] === y) return row;
  const copy = row.slice() as Atom;
  copy[1] = x;
  copy[2] = y;
  copy[5] = stripReplayRowStep(row[5]);
  return copy;
}

const chunk = (v:number)=>Math.floor((v-1)/16);
const PLANE_MASTER_FLAG = 128;
const BLEND_DEFAULT = 1;
const BLEND_ADD = 2;
const BLEND_MULTIPLY = 4;
const REPLAY_LIGHT_MASTER_ID_BASE = 0x7FFF_0000;
const REPLAY_OLIGHT_MASTER_ID_BASE = 0x7FFF_1000;
const REPLAY_PLATE_MASTER_ID_BASE = 0x7FFF_2000;
const REPLAY_RELAY_ID_BASE = 0x7FFF_3000;
const REPLAY_MASK_MASTER_ID_BASE = 0x7FFF_4000;
const REPLAY_EMISSIVE_MASTER_ID_BASE = 0x7FFF_5000;
const REPLAY_EMISSIVE_MASK_ID_BASE = 0x7FFF_6000;
const REPLAY_EMISSIVE_RELAY_ID_BASE = 0x7FFF_7000;

/** TGStation emissive mask matrix: converts RGB emissive intensity into alpha coverage while setting RGB=1. */
export const EM_MASK_MATRIX: readonly number[] = [
  0, 0, 0, 1 / 3,
  0, 0, 0, 1 / 3,
  0, 0, 0, 1 / 3,
  0, 0, 0, 0,
  1, 1, 1, 0,
];

/** TGStation emissive relay color matrix: merges R and G emissive channels into white while black blockers stay 0. */
export const EMISSIVE_RELAY_COLOR: readonly number[] = [
  1, 1, 1, 0,
  1, 1, 1, 0,
  0, 0, 0, 0,
  0, 0, 0, 1,
  0, 0, 0, 0,
];

const STANDARD_AMBIENT_FLOOR = 0.28;
const NIGHTVISION_AMBIENT_FLOOR = 0.48;

function ambientCutoffFilters(floor: number): AppearanceFilter[] {
  if (floor <= 0) return [];
  return [
    { type: 'color', color: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -floor, -floor, -floor, 0] },
    { type: 'color', color: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, floor, floor, floor, 0] },
  ];
}

function isBaseWorldPlane(plane: number): boolean {
  return plane >= -25 && plane <= 0;
}

function isLightingOverlayIcon(iconPath: string | undefined): boolean {
  if (!iconPath) return false;
  const lower = iconPath.toLowerCase().replace(/\\/g, '/');
  if (lower.includes('icons/obj/') || lower.includes('/obj/lighting_overlay')) return false;
  return lower.includes('lighting_object') || lower.includes('effects/lighting_overlay');
}

function isAuxiliaryLightingIcon(iconPath: string | undefined): boolean {
  if (!iconPath) return false;
  const lower = iconPath.toLowerCase();
  return lower.includes('alphacolors') || lower.includes('lava_mask') || lower.includes('starlight');
}

function isOverlayLightingIcon(iconPath: string | undefined): boolean {
  if (!iconPath) return false;
  const lower = iconPath.toLowerCase();
  return lower.includes('light_overlays') || lower.includes('overlay_light');
}

function isEmissivePlaneNumber(plane: number): boolean {
  return plane === -46 || (plane < -46 && ((-46 - plane) % 107 === 0));
}

function isEmissiveColorMatrix(c: App['c']): boolean {
  if (!Array.isArray(c) || c.length !== 20) return false;
  for (let i = 0; i < 20; i++) {
    if (typeof c[i] !== 'number') return false;
  }
  const nums = c as number[];
  // TG EMISSIVE_COLOR: zeros all RGB inputs (0..14 === 0), preserves alpha (15 >= 0.5),
  // sets constant R/G/B offset (>= 0.5 in 16..18) with constant alpha offset 0.
  for (let i = 0; i < 15; i++) {
    if (Math.abs(nums[i]) > 1e-4) return false;
  }
  if (nums[15] < 0.5 || Math.abs(nums[19]) > 1e-4) return false;
  return nums[16] >= 0.5 || nums[17] >= 0.5 || nums[18] >= 0.5;
}

function isMaskOnlyIcon(iconPath: string | undefined): boolean {
  if (!iconPath) return false;
  const lower = iconPath.toLowerCase();
  return lower.includes('gravity_pulse')
    || lower.includes('displace')
    || lower.includes('shadow_mask')
    || lower.includes('weather_mask')
    || lower.includes('specular_mask');
}

function scanAppearancePlanes(
  app: App | undefined,
  lightingPlanes: Set<number>,
  overlayLightingPlanes: Set<number>,
  emissivePlanes: Set<number>,
  maskPlanes: Set<number>,
  additivePlanes: Set<number>,
  usedPlanes: Set<number>,
  inheritedPlane?: number,
  depth = 0,
): void {
  if (!app || typeof app !== 'object' || depth > 8) return;
  const ownPlane = typeof app.p === 'number' && Number.isFinite(app.p) && Math.trunc(app.p) !== -32767
    ? Math.trunc(app.p)
    : undefined;
  const plane = ownPlane ?? inheritedPlane;
  if (plane !== undefined && plane !== -32767) {
    if (usedPlanes.size < 256) usedPlanes.add(plane);
    if (app.b === 2 && additivePlanes.size < 64) additivePlanes.add(plane);
    if (
      isEmissivePlaneNumber(plane)
      || (plane <= -20 && isEmissiveColorMatrix(app.c))
    ) {
      if (emissivePlanes.size < 32) emissivePlanes.add(plane);
    } else if (
      ownPlane !== undefined
      && !isBaseWorldPlane(plane)
      && (
        isLightingOverlayIcon(app.i)
        || (plane > 0 && app.b === 2 && isAuxiliaryLightingIcon(app.i))
      )
    ) {
      if (lightingPlanes.size < 32) lightingPlanes.add(plane);
    } else if (isOverlayLightingIcon(app.i)) {
      if (overlayLightingPlanes.size < 32) overlayLightingPlanes.add(plane);
    } else if (
      (plane <= -40 && plane >= -55)
      || (plane < -55 && (((-45 - plane) % 107 === 0) || isMaskOnlyIcon(app.i)))
    ) {
      // Offscreen mask/displacement planes (e.g. TGStation GRAVITY_PULSE_PLANE = -45) stay hidden
      // offscreen without catching multi-Z offset world planes such as -113, -112, -111.
      if (maskPlanes.size < 32) maskPlanes.add(plane);
    }
  }
  if (Array.isArray(app.o)) {
    for (const child of app.o) {
      scanAppearancePlanes(child, lightingPlanes, overlayLightingPlanes, emissivePlanes, maskPlanes, additivePlanes, usedPlanes, plane, depth + 1);
    }
  }
  if (Array.isArray(app.u)) {
    for (const child of app.u) {
      scanAppearancePlanes(child, lightingPlanes, overlayLightingPlanes, emissivePlanes, maskPlanes, additivePlanes, usedPlanes, plane, depth + 1);
    }
  }
}

function scanAtomRowPlanes(
  row: Atom,
  lightingPlanes: Set<number>,
  overlayLightingPlanes: Set<number>,
  emissivePlanes: Set<number>,
  maskPlanes: Set<number>,
  additivePlanes: Set<number>,
  usedPlanes: Set<number>,
): void {
  const rawLocPlane = row[11];
  const locPlane = typeof rawLocPlane === 'number' && Number.isFinite(rawLocPlane) && Math.trunc(rawLocPlane) !== -32767
    ? Math.trunc(rawLocPlane)
    : undefined;
  const app = row[5];
  if (app && typeof app === 'object') {
    scanAppearancePlanes(app, lightingPlanes, overlayLightingPlanes, emissivePlanes, maskPlanes, additivePlanes, usedPlanes, locPlane, 0);
  }
}

/** Synthesize PLANE_MASTER screen entries for full-world replays that lack recorded screen plane
 * masters, wiring real TG emissive cutout (`*RENDER_PLANE_EMISSIVE`), two-step ambient cutoff
 * filters (`standard` / `nightvision` / `fullbright`), and preserving multi-Z world planes. */
export function synthesizeReplayPlaneMasters(
  atoms: readonly Atom[],
  knownLightingPlanesOrMode?: ReadonlySet<number> | ReplayLightingMode,
  knownMaskPlanes?: ReadonlySet<number>,
  knownOverlayLightingPlanes?: ReadonlySet<number>,
  knownAdditivePlanes?: ReadonlySet<number>,
  knownUsedPlanes?: ReadonlySet<number>,
  knownEmissivePlanes?: ReadonlySet<number>,
  lightingModeArg?: ReplayLightingMode,
): ScreenObj[] {
  const lightingMode: ReplayLightingMode = typeof knownLightingPlanesOrMode === 'string'
    ? knownLightingPlanesOrMode
    : (lightingModeArg ?? 'standard');
  const knownLightingPlanes = typeof knownLightingPlanesOrMode === 'string'
    ? undefined
    : knownLightingPlanesOrMode;

  const lightingPlanes = new Set<number>(knownLightingPlanes ?? []);
  const overlayLightingPlanes = new Set<number>(knownOverlayLightingPlanes ?? []);
  const emissivePlanes = new Set<number>(knownEmissivePlanes ?? []);
  const maskPlanes = new Set<number>(knownMaskPlanes ?? []);
  const additivePlanes = new Set<number>(knownAdditivePlanes ?? []);
  const usedPlanes = new Set<number>(knownUsedPlanes ?? []);
  for (const row of atoms) {
    scanAtomRowPlanes(row, lightingPlanes, overlayLightingPlanes, emissivePlanes, maskPlanes, additivePlanes, usedPlanes);
  }
  for (const lp of [...lightingPlanes]) {
    const candidate = lp + 1;
    if (
      !isBaseWorldPlane(candidate)
      && !lightingPlanes.has(candidate)
      && additivePlanes.has(candidate)
      && overlayLightingPlanes.size < 32
    ) {
      overlayLightingPlanes.add(candidate);
    }
  }
  for (const lp of lightingPlanes) {
    overlayLightingPlanes.delete(lp);
    emissivePlanes.delete(lp);
    maskPlanes.delete(lp);
  }
  for (const op of overlayLightingPlanes) {
    emissivePlanes.delete(op);
    maskPlanes.delete(op);
  }
  for (const ep of emissivePlanes) {
    maskPlanes.delete(ep);
  }

  const occupied = new Set<number>([
    ...usedPlanes,
    ...lightingPlanes,
    ...overlayLightingPlanes,
    ...emissivePlanes,
    ...maskPlanes,
  ]);
  const sortedLighting = [...lightingPlanes].sort((a, b) => a - b);
  const sortedOverlay = [...overlayLightingPlanes].sort((a, b) => a - b);
  const sortedEmissive = [...emissivePlanes].sort((a, b) => a - b);
  const sortedMasks = [...maskPlanes].sort((a, b) => a - b);

  const paired = new Map<number, number[]>();
  const unpairedOverlays: number[] = [];
  if (sortedLighting.length > 0) {
    for (const op of sortedOverlay) {
      let targetLp: number;
      if (lightingPlanes.has(op - 1)) {
        targetLp = op - 1;
      } else {
        const lower = sortedLighting.filter(lp => lp < op);
        targetLp = lower.length > 0 ? lower[lower.length - 1] : sortedLighting[0];
      }
      const list = paired.get(targetLp);
      if (list) list.push(op);
      else paired.set(targetLp, [op]);
    }
  } else {
    unpairedOverlays.push(...sortedOverlay);
  }

  const screen: ScreenObj[] = [];
  let lightSeq = 0;
  let olightSeq = 0;
  let plateSeq = 0;
  let relaySeq = 0;
  let maskSeq = 0;
  let emissiveSeq = 0;
  let emMaskSeq = 0;
  let emRelaySeq = 0;

  const isFullbright = lightingMode === 'fullbright';
  const ambientFloor = lightingMode === 'nightvision'
    ? NIGHTVISION_AMBIENT_FLOOR
    : lightingMode === 'standard'
      ? STANDARD_AMBIENT_FLOOR
      : 0;

  // Wire emissive capture planes + `*RENDER_PLANE_EMISSIVE` inverse-cutout mask when lighting is active.
  let emissiveMaskRt: string | undefined;
  if (sortedEmissive.length > 0) {
    const emissiveRts: string[] = [];
    for (const ep of sortedEmissive) {
      const emRt = `*replay_emissive_${ep}`;
      screen.push([
        REPLAY_EMISSIVE_MASTER_ID_BASE + (++emissiveSeq),
        'CENTER,CENTER',
        'replay_emissive_master',
        { p: ep, f: PLANE_MASTER_FLAG, m: 0, l: 0, rt: emRt },
      ]);
      emissiveRts.push(emRt);
    }
    if (!isFullbright && sortedLighting.length > 0) {
      let emMaskPlane = Math.min(...sortedEmissive) - 1;
      while (occupied.has(emMaskPlane)) emMaskPlane--;
      occupied.add(emMaskPlane);
      emissiveMaskRt = '*RENDER_PLANE_EMISSIVE';
      screen.push([
        REPLAY_EMISSIVE_MASK_ID_BASE + (++emMaskSeq),
        'CENTER,CENTER',
        'replay_emissive_mask',
        {
          p: emMaskPlane,
          f: PLANE_MASTER_FLAG,
          m: 0,
          l: 0,
          rt: emissiveMaskRt,
          c: [...EM_MASK_MATRIX],
        },
      ]);
      for (let i = 0; i < emissiveRts.length; i++) {
        screen.push([
          REPLAY_EMISSIVE_RELAY_ID_BASE + (++emRelaySeq),
          '1,1',
          'replay_emissive_relay',
          {
            p: emMaskPlane,
            rs: emissiveRts[i],
            b: BLEND_DEFAULT,
            l: 1 + i,
            m: 0,
            c: [...EMISSIVE_RELAY_COLOR],
          },
        ]);
      }
    }
  }

  const buildLightingFilters = (): AppearanceFilter[] | undefined => {
    if (isFullbright) return undefined;
    const filters: AppearanceFilter[] = [...ambientCutoffFilters(ambientFloor)];
    if (emissiveMaskRt) {
      filters.push({ type: 'alpha', render_source: emissiveMaskRt, flags: 1 });
    }
    return filters.length ? filters : undefined;
  };

  for (const lp of sortedLighting) {
    const ops = paired.get(lp);
    const filters = buildLightingFilters();
    if (ops && ops.length > 0) {
      let platePlane = Math.max(lp, ...ops) + 1;
      while (occupied.has(platePlane)) platePlane++;
      occupied.add(platePlane);

      const lightRt = `*replay_light_${lp}`;
      screen.push([
        REPLAY_LIGHT_MASTER_ID_BASE + (++lightSeq),
        'CENTER,CENTER',
        'replay_lighting_master',
        { p: lp, f: PLANE_MASTER_FLAG, m: 0, l: 0, rt: lightRt },
      ]);

      const olightRts: string[] = [];
      for (const op of ops) {
        const olightRt = `*replay_olight_${op}`;
        screen.push([
          REPLAY_OLIGHT_MASTER_ID_BASE + (++olightSeq),
          'CENTER,CENTER',
          'replay_olight_master',
          { p: op, f: PLANE_MASTER_FLAG, m: 0, l: 0, rt: olightRt },
        ]);
        olightRts.push(olightRt);
      }

      screen.push([
        REPLAY_PLATE_MASTER_ID_BASE + (++plateSeq),
        'CENTER,CENTER',
        'replay_lighting_plate',
        {
          p: platePlane,
          f: PLANE_MASTER_FLAG,
          b: BLEND_MULTIPLY,
          m: 0,
          l: 0,
          ...(isFullbright ? { a: 0 } : {}),
          ...(filters ? { filters } : {}),
        },
      ]);

      screen.push([
        REPLAY_RELAY_ID_BASE + (++relaySeq),
        '1,1',
        'replay_light_relay',
        { p: platePlane, rs: lightRt, b: BLEND_DEFAULT, l: 1, m: 0 },
      ]);

      for (let i = 0; i < olightRts.length; i++) {
        screen.push([
          REPLAY_RELAY_ID_BASE + (++relaySeq),
          '1,1',
          'replay_olight_relay',
          { p: platePlane, rs: olightRts[i], b: BLEND_ADD, l: 2 + i, m: 0 },
        ]);
      }
    } else {
      screen.push([
        REPLAY_LIGHT_MASTER_ID_BASE + (++lightSeq),
        'CENTER,CENTER',
        'replay_lighting_master',
        {
          p: lp,
          f: PLANE_MASTER_FLAG,
          b: BLEND_MULTIPLY,
          m: 0,
          l: 0,
          ...(isFullbright ? { a: 0 } : {}),
          ...(filters ? { filters } : {}),
        },
      ]);
    }
  }

  for (const op of unpairedOverlays) {
    screen.push([
      REPLAY_OLIGHT_MASTER_ID_BASE + (++olightSeq),
      'CENTER,CENTER',
      'replay_hidden_olight_master',
      { p: op, f: PLANE_MASTER_FLAG, m: 0, l: 0, rt: `*replay_hidden_olight_${op}` },
    ]);
  }

  for (const plane of sortedMasks) {
    screen.push([
      REPLAY_MASK_MASTER_ID_BASE + (++maskSeq),
      'CENTER,CENTER',
      'replay_mask_master',
      { p: plane, f: PLANE_MASTER_FLAG, m: 0, l: 0, rt: `*replay_hidden_${plane}` },
    ]);
  }
  return screen;
}

function applyLightingModeToRecordedMasters(
  masters: readonly ScreenObj[],
  mode: ReplayLightingMode,
): ScreenObj[] {
  if (mode === 'standard') return masters.slice();
  return masters.map(([id, loc, name, app]) => {
    const isPlaneMaster = ((app.f ?? 0) & PLANE_MASTER_FLAG) !== 0;
    const isLightPlate = isPlaneMaster && (
      app.b === BLEND_MULTIPLY
      || app.rt === 'lighting_plane'
      || !!app.filters?.some(f => f.type === 'alpha' && f.render_source?.includes('RENDER_PLANE_EMISSIVE'))
    );
    if (!isLightPlate) return [id, loc, name, app] as ScreenObj;
    if (mode === 'fullbright') {
      return [id, loc, name, { ...app, a: 0 }] as ScreenObj;
    }
    const existing = app.filters ?? [];
    const alphaIdx = existing.findIndex(f => f.type === 'alpha');
    const cutoff = ambientCutoffFilters(NIGHTVISION_AMBIENT_FLOOR);
    const nextFilters = alphaIdx >= 0
      ? [...existing.slice(0, alphaIdx), ...cutoff, ...existing.slice(alphaIdx)]
      : [...existing, ...cutoff];
    return [id, loc, name, { ...app, filters: nextFilters }] as ScreenObj;
  });
}

export class ReplayWorld {
  private chunks = new Map<string,Atom[]>();
  private backfillChunks?: ReadonlyMap<string, Atom[]>;
  private mobRows = new Map<number, Map<string, Atom>>();
  private recentlyDeletedMobs = new Map<number, { fromKey: string; row: Atom }>();
  private zRevs = new Map<number, number>();
  private worldRev = 0;
  private baseSeedRev = 0;
  private chunkCountByZ = new Map<number, number>();
  private recordedZKey = '';
  private recordedZDirty = false;
  private binary = new DmrbDecoder();
  private appearances = new ViewAppearances();
  private pov?:ViewMsg;
  private screenMasters: ScreenObj[] = [];
  private lightingPlanes = new Set<number>();
  private overlayLightingPlanes = new Set<number>();
  private emissivePlanes = new Set<number>();
  private maskPlanes = new Set<number>();
  private additivePlanes = new Set<number>();
  private usedPlanes = new Set<number>();
  mobs:ReplayMob[] = [];
  wt = 0;
  constructor(private locked=false) {}
  private removeMobFromChunk(id: number, key: string) {
    const byChunk = this.mobRows.get(id);
    if (!byChunk) return;
    const prev = byChunk.get(key);
    if (!prev) return;
    byChunk.delete(key);
    if (byChunk.size === 0) {
      this.mobRows.delete(id);
      this.recentlyDeletedMobs.set(id, { fromKey: key, row: prev });
    }
  }
  private putMobInChunk(key: string, row: Atom) {
    if (row[3] !== 2) return;
    const id = row[0];
    let byChunk = this.mobRows.get(id);
    if (!byChunk) {
      byChunk = new Map<string, Atom>();
      this.mobRows.set(id, byChunk);
    }
    byChunk.set(key, row);
    this.recentlyDeletedMobs.delete(id);
  }
  private replaceChunkMobs(key: string, prevRows: Atom[] | undefined, nextRows: Atom[] | undefined) {
    if (prevRows) {
      for (const r of prevRows) {
        if (r[3] === 2) this.removeMobFromChunk(r[0], key);
      }
    }
    if (nextRows) {
      for (const r of nextRows) {
        if (r[3] === 2) this.putMobInChunk(key, r);
      }
    }
  }
  private bumpZ(z: number) {
    const tz = Math.trunc(z);
    this.zRevs.set(tz, (this.zRevs.get(tz) ?? 0) + 1);
    this.worldRev++;
  }
  getChunkRev(z: number): number {
    return this.zRevs.get(Math.trunc(z)) ?? 0;
  }
  getWorldRev(): number {
    return this.worldRev;
  }
  getBaseSeedRev(): number {
    return this.baseSeedRev;
  }
  getRecordedZKey(): string {
    if (this.recordedZDirty) {
      const zs: number[] = [];
      for (const [z, count] of this.chunkCountByZ) {
        if (count > 0) zs.push(z);
      }
      zs.sort((a, b) => a - b);
      this.recordedZKey = zs.join(',');
      this.recordedZDirty = false;
    }
    return this.recordedZKey;
  }
  private adjustChunkCount(z: number, delta: number) {
    const tz = Math.trunc(z);
    const prev = this.chunkCountByZ.get(tz) ?? 0;
    const next = Math.max(0, prev + delta);
    if (next === 0) this.chunkCountByZ.delete(tz);
    else this.chunkCountByZ.set(tz, next);
    if ((prev === 0) !== (next === 0)) this.recordedZDirty = true;
  }
  getChunks(): ReadonlyMap<string, Atom[]> {
    return this.chunks;
  }
  setBackfillChunks(backfill: ReadonlyMap<string, Atom[]> | undefined) {
    this.backfillChunks = backfill;
    if (backfill && !this.screenMasters.length) {
      for (const rows of backfill.values()) {
        for (const row of rows) {
          scanAtomRowPlanes(
            row,
            this.lightingPlanes,
            this.overlayLightingPlanes,
            this.emissivePlanes,
            this.maskPlanes,
            this.additivePlanes,
            this.usedPlanes,
          );
        }
      }
    }
  }
  seedBase(base: Map<string, Atom[]>) {
    this.chunks.clear();
    this.mobRows.clear();
    this.recentlyDeletedMobs.clear();
    this.zRevs.clear();
    this.chunkCountByZ.clear();
    this.recordedZDirty = true;
    this.baseSeedRev++;
    const touchedZ = new Set<number>();
    for (const [key, rows] of base) {
      this.chunks.set(key, rows);
      for (const r of rows) {
        if (r[3] === 2) this.putMobInChunk(key, r);
      }
      const slash = key.indexOf('/');
      if (slash > 0) {
        const z = Number.parseInt(key.slice(0, slash), 10);
        if (Number.isFinite(z)) {
          touchedZ.add(z);
          if (rows.length > 0) this.adjustChunkCount(z, 1);
        }
      }
      if (!this.screenMasters.length) {
        for (const row of rows) {
          scanAtomRowPlanes(
            row,
            this.lightingPlanes,
            this.overlayLightingPlanes,
            this.emissivePlanes,
            this.maskPlanes,
            this.additivePlanes,
            this.usedPlanes,
          );
        }
      }
    }
    for (const z of touchedZ) this.bumpZ(z);
  }
  snapshotChunks(): Map<string, Atom[]> {
    const out = new Map<string, Atom[]>();
    for (const [k, rows] of this.chunks) out.set(k, rows.slice());
    return out;
  }
  snapshotScreenMasters(): ScreenObj[] {
    return this.screenMasters.slice();
  }
  apply(t:ReplayTick) {
    this.wt = t.wt;
    if (t.mobs) this.mobs = t.mobs.filter(visible);
    if (Array.isArray(t.screen_masters) && t.screen_masters.length) {
      this.screenMasters = t.screen_masters;
    }
    if (this.locked) {
      const v = t.pov_dmrb_b64 ? this.binary.decode(Uint8Array.from(atob(t.pov_dmrb_b64),c=>c.charCodeAt(0)),inflateFrame)
        : t.pov_view && structuredClone(t.pov_view);
      if (!v) return;
      if (![v.rx,v.ry].every(n=>Number.isInteger(n) && n>=0 && n<=128)) throw Error('Invalid replay viewport');
      v.screen ??= [];
      this.appearances.decode(v);
      if (v.t==='view_delta') {
        if (!this.pov) throw Error('Missing POV keyframe');
        this.pov = {...v,t:'view',atoms:applyPoses(applyRows(this.pov.atoms,v.atoms,v.atom_order),v.poses),
          screen:applyRows(this.pov.screen,v.screen,v.screen_order)};
      } else this.pov={...v,t:'view'};
      return;
    }
    const touchedZ = new Set<number>();
    for (const c of t.chunks ?? []) {
      const key = `${c.z}/${c.cx}/${c.cy}`;
      const prevRows = this.chunks.get(key);
      let nextRows: Atom[] | undefined;
      if (Array.isArray(c.rows)) {
        nextRows = c.rows;
        this.replaceChunkMobs(key, prevRows, nextRows);
      } else if (c.put?.length || c.del?.length) {
        const prev = prevRows ?? [];
        const delSet = c.del?.length ? new Set(c.del) : undefined;
        const putMap = new Map<number, Atom>();
        for (const r of c.put ?? []) putMap.set(r[0], r);
        const merged: Atom[] = [];
        for (const r of prev) {
          const id = r[0];
          if (delSet?.has(id)) continue;
          const rep = putMap.get(id);
          if (rep !== undefined) {
            merged.push(rep);
            putMap.delete(id);
          } else {
            merged.push(r);
          }
        }
        for (const r of putMap.values()) merged.push(r);
        nextRows = merged;
        if (c.del?.length) {
          for (const id of c.del) this.removeMobFromChunk(id, key);
        }
        if (c.put?.length) {
          for (const r of c.put) {
            if (r[3] === 2) this.putMobInChunk(key, r);
          }
        }
      }
      if (nextRows === undefined) continue;
      touchedZ.add(c.z);
      const hadRows = !!(prevRows && prevRows.length > 0);
      if (nextRows.length) {
        this.chunks.set(key, nextRows);
        if (!hadRows) this.adjustChunkCount(c.z, 1);
        if (!this.screenMasters.length) {
          const toScan = Array.isArray(c.rows) ? nextRows : (c.put ?? []);
          for (const row of toScan) {
            scanAtomRowPlanes(
              row,
              this.lightingPlanes,
              this.overlayLightingPlanes,
              this.emissivePlanes,
              this.maskPlanes,
              this.additivePlanes,
              this.usedPlanes,
            );
          }
        }
      } else {
        this.chunks.delete(key);
        if (hadRows) this.adjustChunkCount(c.z, -1);
      }
    }
    for (const z of touchedZ) this.bumpZ(z);
  }
  slice(
    cx:number,
    cy:number,
    cz:number,
    rx=8,
    ry=7,
    follow?:number,
    lightingMode:ReplayLightingMode='standard',
    padX=0,
    padY=0,
  ):ViewMsg | undefined {
    if (this.locked) return this.pov && {...this.pov,wt:this.wt};
    const mob = this.mobs.find(m=>m.id===follow);
    if (mob) { cx=mob.x; cy=mob.y; cz=mob.z; }
    const spanX = rx + Math.max(0, padX);
    const spanY = ry + Math.max(0, padY);
    const trackedMobs = new Map<number, ReplayMob>();
    for (const m of this.mobs) {
      if (m.player === true || !!(m.key && m.key.trim()) || m.id === follow) {
        trackedMobs.set(m.id, m);
      }
    }
    const placedTracked = new Map<number, { idx: number; exact: boolean }>();
    const atoms:Atom[] = [];
    for (let y=chunk(cy-spanY); y<=chunk(cy+spanY); y++) for (let x=chunk(cx-spanX); x<=chunk(cx+spanX); x++) {
      const ck = [cz,x,y].join('/');
      const rows = this.chunks.get(ck) ?? this.backfillChunks?.get(ck);
      if (rows) for (const row of rows) {
        if (Math.abs(row[1]-cx)>spanX || Math.abs(row[2]-cy)>spanY || !visible(row)) continue;
        if (isHiddenUnderfloorReplayRow(row)) continue;
        const tm = row[3] === 2 ? trackedMobs.get(row[0]) : undefined;
        if (tm) {
          // Reconcile stale/duplicated player mob rows from older budget-starved replays with
          // authoritative per-tick `mobs` coordinates so characters never freeze or double up.
          if (tm.z !== cz || Math.abs(tm.x - cx) > spanX || Math.abs(tm.y - cy) > spanY) {
            continue;
          }
          const exact = row[1] === tm.x && row[2] === tm.y;
          const prev = placedTracked.get(tm.id);
          if (prev) {
            if (exact && !prev.exact) {
              atoms[prev.idx] = row;
              prev.exact = true;
            }
            continue;
          }
          placedTracked.set(tm.id, { idx: atoms.length, exact });
          atoms.push(exact ? row : relocateReplayAtom(row, tm.x, tm.y));
          continue;
        }
        atoms.push(row);
      }
    }
    for (const tm of trackedMobs.values()) {
      if (tm.z !== cz || Math.abs(tm.x - cx) > spanX || Math.abs(tm.y - cy) > spanY) continue;
      if (placedTracked.has(tm.id)) continue;
      let fallback: Atom | undefined;
      const byChunk = this.mobRows.get(tm.id);
      if (byChunk && byChunk.size > 0) {
        const zPrefix = `${cz}/`;
        for (const [ck, row] of byChunk) {
          if (ck.startsWith(zPrefix)) {
            fallback = row;
            break;
          }
        }
        if (!fallback) fallback = byChunk.values().next().value;
      } else {
        const deleted = this.recentlyDeletedMobs.get(tm.id);
        const targetKey = `${tm.z}/${chunk(tm.x)}/${chunk(tm.y)}`;
        if (deleted && deleted.fromKey !== targetKey) {
          fallback = deleted.row;
        }
      }
      if (fallback && visible(fallback)) {
        atoms.push(relocateReplayAtom(fallback, tm.x, tm.y));
      }
    }
    const screen = this.screenMasters.length
      ? applyLightingModeToRecordedMasters(this.screenMasters, lightingMode)
      : synthesizeReplayPlaneMasters(
          atoms,
          this.lightingPlanes,
          this.maskPlanes,
          this.overlayLightingPlanes,
          this.additivePlanes,
          this.usedPlanes,
          this.emissivePlanes,
          lightingMode,
        );
    return {t:'view',wt:this.wt,eyeId:mob?.id,cx,cy,cz,rx,ry,atoms,screen,pipeline:true};
  }
}

const EMPTY_CHUNK_MAP: ReadonlyMap<string, readonly Atom[]> = new Map();

export class ReplayPlayer {
  readonly state:ReplayState;
  private world:ReplayWorld;
  private x:number;
  private y:number;
  private cursor = -1;
  private generation = 0;
  private fraction = 0;
  private busy = false;
  private readonly tickRate:number;
  private lightingMode: ReplayLightingMode = 'standard';
  private initialCameraPlaced: boolean;
  private minimapZ = 1;
  private minimapRequested = false;
  private baseChunksAll?: Map<string, Atom[]>;
  private baseStaticChunks?: Map<string, Atom[]>;
  private baseChunksPromise?: Promise<void>;
  private baseChunksRev = 0;
  private zChunkStats?: ReadonlyMap<number, ReplayZChunkStats>;
  private zChunkStatsKey = '';
  private lastZLevelMobs?: readonly ReplayMob[];
  private zLevelsCacheKey = '';
  private minimapCache = new Map<number, ReplayMinimapData>();
  constructor(readonly archive:ReplayArchive, private emit:(message:ServerMsg)=>void,
    private changed:(state:ReplayState)=>void=()=>{}, private reset:()=>void=()=>{}) {
    const {header,index,flags} = archive;
    const first = index.segments[0].start_tick;
    this.x = Math.ceil(header.max_x/2);
    this.y = Math.ceil(header.max_y/2);
    const pov = !!(flags&FLAG_POV_SINGLE_VIEW);
    this.initialCameraPlaced = pov;
    // Full-world samples retain VM tick numbers, even at a lower capture Hz.
    // Local POV frames use a fixed recorder timeline independent of VM pauses.
    this.tickRate=pov ? header.record_hz : Math.min(1000,10/header.tick_lag);
    this.world = new ReplayWorld(pov);
    const initialZLevels = pov
      ? undefined
      : inferReplayZLevels(header, index.mobs, [], this.world.getChunks(), index.z_levels ?? header.z_levels);
    this.state = {
      first,
      last: index.segments.at(-1)!.end_tick,
      tick: first,
      playing: false,
      speed: 1,
      x: this.x,
      y: this.y,
      z: 1,
      max_x: header.max_x,
      max_y: header.max_y,
      max_z: header.max_z,
      camera: [this.x, this.y, 1],
      mobs: [],
      pov,
      markers: index.markers.filter(visible),
      chat: [],
      lighting_mode: this.lightingMode,
      ...(initialZLevels ? { z_levels: initialZLevels } : {}),
    };
  }
  get rate(): number {
    return this.tickRate;
  }
  private getMergedChunks(): ReadonlyMap<string, Atom[]> {
    const live = this.world.getChunks();
    if (!this.baseChunksAll || this.baseChunksAll.size === 0) return live;
    const merged = new Map<string, Atom[]>(this.baseChunksAll);
    for (const [k, rows] of live) merged.set(k, rows);
    return merged;
  }
  private async ensureAllBaseChunks(): Promise<void> {
    if (this.state.pov || this.baseChunksAll) return;
    if (this.baseChunksPromise) return this.baseChunksPromise;
    this.baseChunksPromise = (async () => {
      try {
        const base = await this.archive.baseChunks(Number.MAX_SAFE_INTEGER);
        this.baseChunksAll = base;
        if (base.size > 0) {
          const staticOnly = new Map<string, Atom[]>();
          for (const [k, rows] of base) {
            const filtered = rows.filter(r => r[3] !== 2);
            if (filtered.length) staticOnly.set(k, filtered);
          }
          this.baseStaticChunks = staticOnly;
          this.world.setBackfillChunks(staticOnly);
          this.baseChunksRev++;
          this.zChunkStatsKey = '';
          this.zLevelsCacheKey = '';
          this.minimapCache.clear();
        }
      } catch {
        // Ignore transient range read errors for optional minimap baseline preview.
      } finally {
        this.baseChunksPromise = undefined;
      }
    })();
    return this.baseChunksPromise;
  }
  private refreshZLevels() {
    if (this.state.pov) return;
    const statsKey = `${this.baseChunksRev}:${this.world.getBaseSeedRev()}:${this.world.getRecordedZKey()}`;
    const liveMobs = this.world.mobs;
    if (statsKey === this.zLevelsCacheKey && liveMobs === this.lastZLevelMobs && this.state.z_levels) return;
    const { header, index } = this.archive;
    const existing = index.z_levels ?? header.z_levels;
    if (statsKey !== this.zChunkStatsKey || !this.zChunkStats) {
      const maxZ = Math.max(1, Math.min(256, Math.trunc(header.max_z || 1)));
      const provided = new Map<number, ReplayZLevelMeta>();
      for (const zl of existing ?? []) {
        if (Number.isFinite(zl.z) && zl.z >= 1) provided.set(Math.trunc(zl.z), zl);
      }
      this.zChunkStats = computeReplayChunkStatsByZ(this.getMergedChunks(), maxZ, provided);
      this.zChunkStatsKey = statsKey;
    }
    this.zLevelsCacheKey = statsKey;
    this.lastZLevelMobs = liveMobs;
    this.state.z_levels = inferReplayZLevels(
      header,
      index.mobs,
      liveMobs,
      EMPTY_CHUNK_MAP,
      existing,
      this.zChunkStats,
    );
  }
  getMinimapData(z: number): ReplayMinimapData {
    const h = this.archive.header;
    const tz = Math.max(1, Math.min(Math.max(1, h.max_z), Math.round(z)));
    const rev = this.world.getChunkRev(tz) + this.baseChunksRev * 100_000;
    const cached = this.minimapCache.get(tz);
    if (cached && cached.rev === rev) return cached;
    const classified = classifyReplayChunksToGrid(this.getMergedChunks(), tz, h.max_x, h.max_y);
    const data: ReplayMinimapData = {
      z: tz,
      max_x: h.max_x,
      max_y: h.max_y,
      rev,
      recorded: classified.recorded,
      grid_b64: encodeGridToBase64(classified.grid),
    };
    this.minimapCache.set(tz, data);
    return data;
  }
  private draw() {
    const s = this.state;
    const h = this.archive.header;
    s.mobs = this.world.mobs;
    s.lighting_mode = this.lightingMode;
    this.refreshZLevels();
    const tileX = Math.max(1, Math.min(h.max_x, Math.round(this.x)));
    const tileY = Math.max(1, Math.min(h.max_y, Math.round(this.y)));
    const freeCam = s.follow === undefined && !s.pov;
    const subX = freeCam ? Math.round((this.x - tileX) * 32) : 0;
    const subY = freeCam ? Math.round((this.y - tileY) * 32) : 0;
    const view = this.world.slice(
      tileX,
      tileY,
      s.z,
      8,
      7,
      s.follow,
      this.lightingMode,
      subX !== 0 ? 1 : 0,
      subY !== 0 ? 1 : 0,
    );
    if (view) {
      s.z = view.cz ?? s.z;
      if (s.follow !== undefined) {
        this.x = view.cx;
        this.y = view.cy;
      }
      const outX = s.follow !== undefined ? view.cx : tileX;
      const outY = s.follow !== undefined ? view.cy : tileY;
      s.x = outX;
      s.y = outY;
      s.camera = [outX, outY, s.z];
      const msg: ViewMsg = { ...view, tl: view.tl ?? h.tick_lag };
      if (freeCam && (subX !== 0 || subY !== 0)) {
        msg.eyeStep = [subX, subY];
      }
      this.emit(msg);
    } else {
      s.x = tileX;
      s.y = tileY;
      s.camera = [tileX, tileY, s.z];
    }
    if (!s.pov && this.minimapRequested) {
      s.minimap = this.getMinimapData(this.minimapZ);
    }
    this.changed(s);
  }
  private applyCameraCoords(c: ReplayCommand): boolean {
    const s = this.state, h = this.archive.header;
    if (s.pov) return false;
    let moved = false;
    if (typeof c.x === 'number' && Number.isFinite(c.x)) {
      this.x = Math.max(1, Math.min(h.max_x, Math.round(c.x)));
      moved = true;
    }
    if (typeof c.y === 'number' && Number.isFinite(c.y)) {
      this.y = Math.max(1, Math.min(h.max_y, Math.round(c.y)));
      moved = true;
    }
    if (typeof c.z === 'number' && Number.isFinite(c.z)) {
      s.z = Math.max(1, Math.min(h.max_z, Math.round(c.z)));
      this.minimapZ = s.z;
      moved = true;
    }
    if (moved) {
      s.follow = undefined;
      this.initialCameraPlaced = true;
    }
    return moved;
  }
  async seek(request:number, advance=false) {
    const s=this.state, generation=++this.generation;
    const tick = Math.max(s.first,Math.min(s.last,Math.round(request)));
    const key = this.archive.keyframe(tick);
    const rebuild = !advance || this.cursor<0 || tick<s.tick;
    if (rebuild) this.fraction=0;
    let dirty=rebuild;
    let world = rebuild ? new ReplayWorld(s.pov) : this.world;
    const chat: ReplayChatItem[] = rebuild ? [] : [...s.chat];
    let statpanels = rebuild ? undefined : s.statpanels;
    let statDirty = false;
    const events:ServerMsg[]=[];
    this.busy=true;
    try {
      let cursor = rebuild ? key : this.cursor;
      const segments=this.archive.index.segments;
      for (let i=cursor;i<segments.length && segments[i].start_tick<=tick;i++) {
        const body = await this.archive.segment(i,tick);
        if (generation!==this.generation) return;
        if (body.keyframe && (i!==cursor || rebuild)) {
          world=new ReplayWorld(s.pov);
          if (body.from_base && !s.pov) {
            const base = await this.archive.baseChunks(i);
            if (generation!==this.generation) return;
            world.seedBase(base);
          }
        }
        cursor=i;
        for (const t of body.ticks) {
          if (t.tick>tick) break;
          if (!rebuild && t.tick<=s.tick) continue;
          world.apply(t);
          dirty=true;
          if (t.statpanels?.panels?.length) {
            statpanels = t.statpanels;
            statDirty = true;
          }
          for (const m of t.chat ?? []) if (visible(m)) {
            const text = String(typeof m==='string'?m:m.text ?? '');
            if (isRawTguiIpcPayload(text)) continue;
            const entry: ReplayChatItem = { text, tick: t.tick };
            if (typeof m === 'object' && m !== null) {
              if (typeof m.cat === 'string' && m.cat) entry.cat = m.cat;
              if (typeof m.x === 'number' && Number.isFinite(m.x)) entry.x = Math.trunc(m.x);
              if (typeof m.y === 'number' && Number.isFinite(m.y)) entry.y = Math.trunc(m.y);
              if (typeof m.z === 'number' && Number.isFinite(m.z)) entry.z = Math.trunc(m.z);
            }
            chat.push(entry);
            if (!rebuild || t.tick===tick) events.push({t:'output',control:'',text});
          }
          if (!rebuild || t.tick===tick) {
            for (const sound of t.sounds ?? []) if (visible(sound)) events.push({...sound,t:'sound'});
            for (const flick of t.flicks ?? []) if (visible(flick)) events.push({...flick,t:'flick'});
          }
        }
      }
      if (rebuild) {
        this.fraction = 0;
        this.reset();
        this.minimapCache.clear();
        this.zLevelsCacheKey = '';
      }
      this.cursor=cursor;
      this.world=world;
      if (this.baseStaticChunks) this.world.setBackfillChunks(this.baseStaticChunks);
      s.chat=chat.slice(-500);
      s.statpanels=statpanels;
      s.tick=tick;
      if (tick===s.last) s.playing=false;
      if (!this.initialCameraPlaced && !s.pov && s.follow === undefined) {
        this.initialCameraPlaced = true;
        this.refreshZLevels();
        const chunks = this.getMergedChunks();
        const stationZ = pickInitialStationZ(s.z_levels, this.world.mobs, chunks, s.z);
        s.z = this.minimapZ = stationZ;
        const landing = getStationCenterLandingPoint(
          stationZ,
          s.z_levels,
          this.world.mobs,
          chunks,
          this.archive.header.max_x,
          this.archive.header.max_y,
        );
        if (landing) {
          this.x = landing.x;
          this.y = landing.y;
        }
        dirty = true;
        // Hydrate late station base chunks in the background so early-round 16x16 black
        // holes fill in seamlessly without blocking initial open.
        if (
          !this.baseChunksAll
          && !this.baseChunksPromise
          && this.archive.index.segments.some(seg => seg.has_base)
        ) {
          const gen = this.generation;
          void this.ensureAllBaseChunks().then(() => {
            if (this.generation !== gen || !this.baseStaticChunks?.size) return;
            this.draw();
          });
        }
      }
      if (dirty) this.draw();
      else this.changed(s);
      if (statDirty && statpanels) {
        events.unshift({t:'statpanels',active:statpanels.active ?? null,panels:statpanels.panels});
      }
      for (const event of events) this.emit(event);
    } finally { if (generation===this.generation) this.busy=false; }
  }
  async advance(ms:number) {
    const s=this.state;
    if (!s.playing) return;
    this.fraction += Math.max(0,ms)*s.speed*this.tickRate/1000;
    if (this.busy || this.fraction<1) return;
    const n=Math.floor(this.fraction);
    this.fraction-=n;
    await this.seek(s.tick+n,true);
  }
  async control(c:ReplayCommand) {
    const s=this.state, h=this.archive.header;
    switch (c.action) {
      case 'play': if (s.tick===s.last) await this.seek(s.first); s.playing=true; break;
      case 'pause': s.playing=false; break;
      case 'speed': if (c.speed && speeds.includes(c.speed)) s.speed=c.speed; break;
      case 'step': s.playing=false; return this.seek(s.tick+(c.delta ?? 1),true);
      case 'seek':
        this.applyCameraCoords(c);
        return this.seek(c.tick ?? s.first);
      case 'jump':
        this.applyCameraCoords(c);
        if (typeof c.tick === 'number' && Number.isFinite(c.tick)) return this.seek(c.tick);
        return this.draw();
      case 'close': ++this.generation; s.playing=false; return;
      case 'follow':
        this.initialCameraPlaced = true;
        s.follow=c.mob_id;
        if (typeof c.x === 'number' && Number.isFinite(c.x)) this.x = Math.max(1, Math.min(h.max_x, Math.round(c.x)));
        if (typeof c.y === 'number' && Number.isFinite(c.y)) this.y = Math.max(1, Math.min(h.max_y, Math.round(c.y)));
        if (typeof c.z === 'number' && Number.isFinite(c.z)) {
          s.z = Math.max(1, Math.min(h.max_z, Math.round(c.z)));
          this.minimapZ = s.z;
        }
        return this.draw();
      case 'lighting':
        if (c.mode && REPLAY_LIGHTING_MODES.includes(c.mode)) {
          this.lightingMode = c.mode;
          s.lighting_mode = c.mode;
          return this.draw();
        }
        break;
      case 'minimap': {
        if (s.pov) break;
        const targetZ = Math.max(1, Math.min(Math.max(1, h.max_z), Math.round(c.z ?? s.z)));
        this.minimapZ = targetZ;
        this.minimapRequested = true;
        this.refreshZLevels();
        s.minimap = this.getMinimapData(targetZ);
        this.changed(s);
        const knownUnrecorded = s.z_levels?.find(zl => zl.z === targetZ)?.recorded === false;
        if (!s.minimap.recorded && !knownUnrecorded && !this.baseChunksAll && !this.baseChunksPromise) {
          const gen = this.generation;
          void this.ensureAllBaseChunks().then(() => {
            if (this.generation !== gen || !this.minimapRequested) return;
            this.refreshZLevels();
            s.minimap = this.getMinimapData(this.minimapZ);
            this.changed(s);
          });
        }
        return;
      }
      case 'minimap_close':
        this.minimapRequested = false;
        return;
      case 'z': {
        this.initialCameraPlaced = true;
        s.follow=undefined;
        const targetZ = Math.max(1,Math.min(h.max_z,Math.round(c.z ?? 1)));
        s.z = targetZ;
        this.minimapZ = targetZ;
        if (!s.pov) {
          this.refreshZLevels();
          const chunks = this.getMergedChunks();
          if (!hasNonSpaceAt(chunks, targetZ, Math.round(this.x), Math.round(this.y))) {
            const landing = getZLevelLandingPoint(targetZ, s.z_levels, this.world.mobs, chunks, h.max_x, h.max_y);
            if (landing) {
              this.x = landing.x;
              this.y = landing.y;
            }
          } else {
            this.x = Math.round(this.x);
            this.y = Math.round(this.y);
          }
        }
        return this.draw();
      }
      case 'pan': {
        this.initialCameraPlaced = true;
        s.follow=undefined;
        const dx = typeof c.dx === 'number' && Number.isFinite(c.dx) ? c.dx : 0;
        const dy = typeof c.dy === 'number' && Number.isFinite(c.dy) ? c.dy : 0;
        this.x=Math.max(1,Math.min(h.max_x,this.x+dx));
        this.y=Math.max(1,Math.min(h.max_y,this.y+dy));
        return this.draw();
      }
    }
    this.changed(s);
  }
}
