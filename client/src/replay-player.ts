import { DmrbDecoder, type App, type ViewMsg, type ServerMsg, type Atom, type ScreenObj } from './protocol.js';
import { inflateFrame } from './socket.js';
import { applyRows, applyPoses, ViewAppearances } from './view-delta.js';
import { FLAG_POV_SINGLE_VIEW, type ReplayArchive, type ReplayTick, type ReplayMob, type ReplayMarker, type ReplayStatSnapshot } from './replay-format.js';
import { isRawTguiIpcPayload } from './replay-recorder.js';

export const speeds = [.25,.5,1,2,4,8];
export type ReplayAction = 'play'|'pause'|'seek'|'step'|'speed'|'pan'|'z'|'follow'|'close';
export type ReplayCommand = {action:ReplayAction; tick?:number; delta?:number; speed?:number; dx?:number; dy?:number; z?:number; mob_id?:number};
export interface ReplayState {
  tick:number; first:number; last:number; playing:boolean; speed:number; z:number; max_z:number;
  mobs:ReplayMob[]; follow?:number; pov:boolean; markers:ReplayMarker[]; chat:{tick:number;text:string}[];
  statpanels?:ReplayStatSnapshot;
}
function visible(value:unknown) {
  const v = value as {vis?:string | number; admin?:boolean};
  return !v.admin && (v.vis == null || v.vis === 0 || String(v.vis).toLowerCase()==='public');
}
const chunk = (v:number)=>Math.floor((v-1)/16);
const PLANE_MASTER_FLAG = 128;
const BLEND_MULTIPLY = 4;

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

function scanAppearancePlanes(
  app: App | undefined,
  lightingPlanes: Set<number>,
  maskPlanes: Set<number>,
  depth = 0,
): void {
  if (!app || typeof app !== 'object' || depth > 8) return;
  const plane = typeof app.p === 'number' && Number.isFinite(app.p) ? Math.trunc(app.p) : undefined;
  if (plane !== undefined && plane !== -32767) {
    if (
      isLightingOverlayIcon(app.i)
      || (plane > 0 && app.b === 2 && isAuxiliaryLightingIcon(app.i))
    ) {
      if (lightingPlanes.size < 32) lightingPlanes.add(plane);
    } else if (plane <= -40) {
      // Negative emissive / blocker mask planes (e.g. TGStation EMISSIVE_PLANE = -46)
      // are normally rendered to an offscreen `*render_target` plane master and must not
      // draw raw black silhouettes onto the visible scene when screen masters are absent.
      if (maskPlanes.size < 32) maskPlanes.add(plane);
    }
  }
  if (Array.isArray(app.o)) {
    for (const child of app.o) scanAppearancePlanes(child, lightingPlanes, maskPlanes, depth + 1);
  }
  if (Array.isArray(app.u)) {
    for (const child of app.u) scanAppearancePlanes(child, lightingPlanes, maskPlanes, depth + 1);
  }
}

/** Synthesize minimal PLANE_MASTER screen entries for full-world replays that lack recorded
 * screen plane masters, so lighting planes composite with BLEND_MULTIPLY instead of opaque
 * source-over and offscreen emissive/blocker planes stay hidden offscreen. */
export function synthesizeReplayPlaneMasters(
  atoms: readonly Atom[],
  knownLightingPlanes?: ReadonlySet<number>,
  knownMaskPlanes?: ReadonlySet<number>,
): ScreenObj[] {
  const lightingPlanes = new Set<number>(knownLightingPlanes ?? []);
  const maskPlanes = new Set<number>(knownMaskPlanes ?? []);
  for (const row of atoms) {
    const app = row[5];
    if (app && typeof app === 'object') {
      scanAppearancePlanes(app, lightingPlanes, maskPlanes);
    }
  }
  const screen: ScreenObj[] = [];
  let seq = 0;
  for (const plane of [...lightingPlanes].sort((a, b) => a - b)) {
    screen.push([
      -90000 - (++seq),
      'CENTER,CENTER',
      'replay_lighting_master',
      { p: plane, f: PLANE_MASTER_FLAG, b: BLEND_MULTIPLY, m: 0, l: 0 },
    ]);
  }
  for (const plane of [...maskPlanes].sort((a, b) => a - b)) {
    if (lightingPlanes.has(plane)) continue;
    screen.push([
      -91000 - (++seq),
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
  private maskPlanes = new Set<number>();
  mobs:ReplayMob[] = [];
  wt = 0;
  constructor(private locked=false) {}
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
      const key = [c.z,c.cx,c.cy].join('/');
      if (c.rows.length) {
        this.chunks.set(key,c.rows);
        if (!this.screenMasters.length) {
          for (const row of c.rows) {
            const app = row[5];
            if (app && typeof app === 'object') {
              scanAppearancePlanes(app, this.lightingPlanes, this.maskPlanes);
            }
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
      : synthesizeReplayPlaneMasters(atoms, this.lightingPlanes, this.maskPlanes);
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
    this.state = {first,last:index.segments.at(-1)!.end_tick,tick:first,playing:false,speed:1,z:1,
      max_z:header.max_z,mobs:[],pov,markers:index.markers.filter(visible),chat:[]};
  }
  private draw() {
    const s = this.state;
    s.mobs = this.world.mobs;
    const view = this.world.slice(this.x,this.y,s.z,8,7,s.follow);
    if (view) {
      s.z = view.cz ?? s.z;
      if (s.follow!==undefined) {this.x=view.cx;this.y=view.cy;}
      this.emit({...view,tl:view.tl ?? this.archive.header.tick_lag});
    }
    this.changed(s);
  }
  async seek(request:number, advance=false) {
    const s=this.state, generation=++this.generation;
    const tick = Math.max(s.first,Math.min(s.last,Math.round(request)));
    const key = this.archive.keyframe(tick);
    const rebuild = !advance || this.cursor<0 || tick<s.tick;
    if (rebuild) this.fraction=0;
    let dirty=rebuild;
    let world = rebuild ? new ReplayWorld(s.pov) : this.world;
    const chat = rebuild ? [] : [...s.chat];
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
        if (i!==cursor && body.keyframe) world=new ReplayWorld(s.pov);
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
            chat.push({text,tick:t.tick});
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
      case 'seek': return this.seek(c.tick ?? s.first);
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
