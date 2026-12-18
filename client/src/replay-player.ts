import { DmrbDecoder, type App, type ViewMsg, type ServerMsg, type Atom, type ScreenObj } from './protocol.js';
import { inflateFrame } from './socket.js';
import { applyRows, applyPoses, ViewAppearances } from './view-delta.js';
import {
  FLAG_POV_SINGLE_VIEW,
  type ReplayArchive,
  type ReplayChatItem,
  type ReplayTick,
  type ReplayMob,
  type ReplayMarker,
  type ReplayStatSnapshot,
} from './replay-format.js';
import { isRawTguiIpcPayload } from './replay-recorder.js';

export type { ReplayChatItem };
export const speeds = [.25,.5,1,2,4,8];
export type ReplayAction = 'play'|'pause'|'seek'|'jump'|'step'|'speed'|'pan'|'z'|'follow'|'close';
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
): ReplayLocation[] {
  const areas = new Map<string, { name: string; z: number; sx: number; sy: number; count: number }>();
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
      x: Math.round(a.sx / a.count),
      y: Math.round(a.sy / a.count),
      z: a.z,
      count: a.count,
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

function isLightingOverlayIcon(iconPath: string | undefined): boolean {
  if (!iconPath) return false;
  const lower = iconPath.toLowerCase();
  return lower.includes('lighting_object') || lower.includes('lighting_overlay');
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

function scanAppearancePlanes(
  app: App | undefined,
  lightingPlanes: Set<number>,
  overlayLightingPlanes: Set<number>,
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
      isLightingOverlayIcon(app.i)
      || (plane > 0 && app.b === 2 && isAuxiliaryLightingIcon(app.i))
    ) {
      if (lightingPlanes.size < 32) lightingPlanes.add(plane);
    } else if (isOverlayLightingIcon(app.i)) {
      if (overlayLightingPlanes.size < 32) overlayLightingPlanes.add(plane);
    } else if (plane <= -40) {
      // Negative emissive / blocker mask planes (e.g. TGStation EMISSIVE_PLANE = -46)
      // are normally rendered to an offscreen `*render_target` plane master and must not
      // draw raw black silhouettes onto the visible scene when screen masters are absent.
      if (maskPlanes.size < 32) maskPlanes.add(plane);
    }
  }
  if (Array.isArray(app.o)) {
    for (const child of app.o) {
      scanAppearancePlanes(child, lightingPlanes, overlayLightingPlanes, maskPlanes, additivePlanes, usedPlanes, plane, depth + 1);
    }
  }
  if (Array.isArray(app.u)) {
    for (const child of app.u) {
      scanAppearancePlanes(child, lightingPlanes, overlayLightingPlanes, maskPlanes, additivePlanes, usedPlanes, plane, depth + 1);
    }
  }
}

function scanAtomRowPlanes(
  row: Atom,
  lightingPlanes: Set<number>,
  overlayLightingPlanes: Set<number>,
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
    scanAppearancePlanes(app, lightingPlanes, overlayLightingPlanes, maskPlanes, additivePlanes, usedPlanes, locPlane, 0);
  }
}

/** Synthesize minimal PLANE_MASTER screen entries for full-world replays that lack recorded
 * screen plane masters, so turf lighting + overlay lighting composite with BLEND_MULTIPLY
 * instead of raw opaque/neon overlays and offscreen emissive/blocker planes stay hidden offscreen. */
export function synthesizeReplayPlaneMasters(
  atoms: readonly Atom[],
  knownLightingPlanes?: ReadonlySet<number>,
  knownMaskPlanes?: ReadonlySet<number>,
  knownOverlayLightingPlanes?: ReadonlySet<number>,
  knownAdditivePlanes?: ReadonlySet<number>,
  knownUsedPlanes?: ReadonlySet<number>,
): ScreenObj[] {
  const lightingPlanes = new Set<number>(knownLightingPlanes ?? []);
  const overlayLightingPlanes = new Set<number>(knownOverlayLightingPlanes ?? []);
  const maskPlanes = new Set<number>(knownMaskPlanes ?? []);
  const additivePlanes = new Set<number>(knownAdditivePlanes ?? []);
  const usedPlanes = new Set<number>(knownUsedPlanes ?? []);
  for (const row of atoms) {
    scanAtomRowPlanes(row, lightingPlanes, overlayLightingPlanes, maskPlanes, additivePlanes, usedPlanes);
  }
  for (const lp of [...lightingPlanes]) {
    const candidate = lp + 1;
    if (!lightingPlanes.has(candidate) && additivePlanes.has(candidate) && overlayLightingPlanes.size < 32) {
      overlayLightingPlanes.add(candidate);
    }
  }
  for (const lp of lightingPlanes) overlayLightingPlanes.delete(lp);
  for (const p of lightingPlanes) maskPlanes.delete(p);
  for (const p of overlayLightingPlanes) maskPlanes.delete(p);

  const occupied = new Set<number>([...usedPlanes, ...lightingPlanes, ...overlayLightingPlanes, ...maskPlanes]);
  const sortedLighting = [...lightingPlanes].sort((a, b) => a - b);
  const sortedOverlay = [...overlayLightingPlanes].sort((a, b) => a - b);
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

  for (const lp of sortedLighting) {
    const ops = paired.get(lp);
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
        { p: platePlane, f: PLANE_MASTER_FLAG, b: BLEND_MULTIPLY, m: 0, l: 0 },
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
        { p: lp, f: PLANE_MASTER_FLAG, b: BLEND_MULTIPLY, m: 0, l: 0 },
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

export class ReplayWorld {
  private chunks = new Map<string,Atom[]>();
  private binary = new DmrbDecoder();
  private appearances = new ViewAppearances();
  private pov?:ViewMsg;
  private screenMasters: ScreenObj[] = [];
  private lightingPlanes = new Set<number>();
  private overlayLightingPlanes = new Set<number>();
  private maskPlanes = new Set<number>();
  private additivePlanes = new Set<number>();
  private usedPlanes = new Set<number>();
  mobs:ReplayMob[] = [];
  wt = 0;
  constructor(private locked=false) {}
  seedBase(base: Map<string, Atom[]>) {
    this.chunks.clear();
    for (const [key, rows] of base) {
      this.chunks.set(key, rows);
      if (!this.screenMasters.length) {
        for (const row of rows) {
          scanAtomRowPlanes(
            row,
            this.lightingPlanes,
            this.overlayLightingPlanes,
            this.maskPlanes,
            this.additivePlanes,
            this.usedPlanes,
          );
        }
      }
    }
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
    for (const c of t.chunks ?? []) {
      const key = `${c.z}/${c.cx}/${c.cy}`;
      let nextRows: Atom[] | undefined;
      if (Array.isArray(c.rows)) {
        nextRows = c.rows;
      } else if (c.put?.length || c.del?.length) {
        const prev = this.chunks.get(key) ?? [];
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
      }
      if (nextRows === undefined) continue;
      if (nextRows.length) {
        this.chunks.set(key, nextRows);
        if (!this.screenMasters.length) {
          const toScan = Array.isArray(c.rows) ? nextRows : (c.put ?? []);
          for (const row of toScan) {
            scanAtomRowPlanes(
              row,
              this.lightingPlanes,
              this.overlayLightingPlanes,
              this.maskPlanes,
              this.additivePlanes,
              this.usedPlanes,
            );
          }
        }
      } else this.chunks.delete(key);
    }
  }
  slice(cx:number,cy:number,cz:number,rx=8,ry=7,follow?:number):ViewMsg | undefined {
    if (this.locked) return this.pov && {...this.pov,wt:this.wt};
    const mob = this.mobs.find(m=>m.id===follow);
    if (mob) { cx=mob.x; cy=mob.y; cz=mob.z; }
    const atoms:Atom[] = [];
    for (let y=chunk(cy-ry); y<=chunk(cy+ry); y++) for (let x=chunk(cx-rx); x<=chunk(cx+rx); x++) {
      const rows = this.chunks.get([cz,x,y].join('/'));
      if (rows) for (const row of rows) {
        if (Math.abs(row[1]-cx)<=rx && Math.abs(row[2]-cy)<=ry && visible(row)) atoms.push(row);
      }
    }
    const screen = this.screenMasters.length
      ? this.screenMasters
      : synthesizeReplayPlaneMasters(
          atoms,
          this.lightingPlanes,
          this.maskPlanes,
          this.overlayLightingPlanes,
          this.additivePlanes,
          this.usedPlanes,
        );
    return {t:'view',wt:this.wt,eyeId:mob?.id,cx,cy,cz,rx,ry,atoms,screen,pipeline:true};
  }
}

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
  constructor(readonly archive:ReplayArchive, private emit:(message:ServerMsg)=>void,
    private changed:(state:ReplayState)=>void=()=>{}, private reset:()=>void=()=>{}) {
    const {header,index,flags} = archive;
    const first = index.segments[0].start_tick;
    this.x = Math.ceil(header.max_x/2);
    this.y = Math.ceil(header.max_y/2);
    const pov = !!(flags&FLAG_POV_SINGLE_VIEW);
    // Full-world samples retain VM tick numbers, even at a lower capture Hz.
    // Local POV frames use a fixed recorder timeline independent of VM pauses.
    this.tickRate=pov ? header.record_hz : Math.min(1000,10/header.tick_lag);
    this.world = new ReplayWorld(pov);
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
    };
  }
  get rate(): number {
    return this.tickRate;
  }
  private draw() {
    const s = this.state;
    s.mobs = this.world.mobs;
    const view = this.world.slice(this.x,this.y,s.z,8,7,s.follow);
    if (view) {
      s.z = view.cz ?? s.z;
      if (s.follow!==undefined) {this.x=view.cx;this.y=view.cy;}
      s.x = this.x;
      s.y = this.y;
      s.camera = [this.x, this.y, s.z];
      this.emit({...view,tl:view.tl ?? this.archive.header.tick_lag});
    } else {
      s.x = this.x;
      s.y = this.y;
      s.camera = [this.x, this.y, s.z];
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
      moved = true;
    }
    if (moved) s.follow = undefined;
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
      if (rebuild) this.reset();
      this.cursor=cursor;
      this.world=world;
      s.chat=chat.slice(-500);
      s.statpanels=statpanels;
      s.tick=tick;
      if (tick===s.last) s.playing=false;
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
      case 'follow': s.follow=c.mob_id; return this.draw();
      case 'z': s.follow=undefined; s.z=Math.max(1,Math.min(h.max_z,c.z ?? 1)); return this.draw();
      case 'pan':
        s.follow=undefined;
        this.x=Math.max(1,Math.min(h.max_x,this.x+(c.dx ?? 0)));
        this.y=Math.max(1,Math.min(h.max_y,this.y+(c.dy ?? 0)));
        return this.draw();
    }
    this.changed(s);
  }
}
