import { deflateSync, inflateSync } from 'fflate';
import type { Atom, ScreenObj, ServerMsg, ViewDelta, ViewMsg } from './protocol.js';

export const FLAG_FULL_WORLD = 1, FLAG_POV_SINGLE_VIEW = 2, FLAG_HAS_ADMIN_TRACK = 4;
export interface ReplayAreaMeta {
  name: string;
  min_x: number;
  min_y: number;
  max_x: number;
  max_y: number;
  cx: number;
  cy: number;
  tiles: number;
  is_ruin?: boolean;
}
export interface ReplayZLevelMeta {
  z: number;
  name: string;
  traits?: string[];
  is_station?: boolean;
  recorded?: boolean;
  areas?: ReplayAreaMeta[];
}
export interface ReplayMinimapData {
  z: number;
  max_x: number;
  max_y: number;
  rev: number;
  recorded: boolean;
  grid_b64: string;
}
export interface ReplayArchiveHeader {
  round_id: string | number;
  world_name: string;
  map_name: string;
  max_x: number;
  max_y: number;
  max_z: number;
  icon_size: number;
  tick_lag: number;
  record_hz: number;
  started_unix_ms: number;
  ended_unix_ms?: number;
  asset_base_url?: string;
  asset_hash?: string;
  z_levels?: ReplayZLevelMeta[];
}
export interface ReplayMob {
  id: number;
  name: string;
  key?: string;
  player?: boolean;
  area?: string;
  x: number;
  y: number;
  z: number;
}
export interface ReplayMarker {
  tick: number;
  kind: string;
  label?: string;
  admin?: boolean;
  x?: number;
  y?: number;
  z?: number;
  mob_id?: number;
}
export interface ReplayChatItem {
  tick: number;
  text: string;
  cat?: string;
  x?: number;
  y?: number;
  z?: number;
}
export interface ReplayChunk {
  z:number;
  cx:number;
  cy:number;
  rows?:Atom[];
  put?:Atom[];
  del?:number[];
  base?:boolean;
}
export interface ReplayStatPanel {
  name: string;
  lines: [string, string, number?][];
}
export interface ReplayStatSnapshot {
  active?: string | null;
  panels: ReplayStatPanel[];
}
export interface ReplayTick {
  tick:number; wt:number; chunks?:ReplayChunk[]; mobs?:ReplayMob[];
  screen_masters?:ScreenObj[];
  pov_view?:ViewMsg | ViewDelta; pov_dmrb_b64?:string;
  chat?:{text:string; cat?:string; control?:string; admin?:boolean; tick?:number; x?:number; y?:number; z?:number}[];
  statpanels?:ReplayStatSnapshot;
  sounds?:Extract<ServerMsg,{t:'sound'}>[];
  flicks?:Extract<ServerMsg,{t:'flick'}>[];
  markers?:ReplayMarker[];
}
export interface ReplayAssets {
  icons:[string,import('./sprites.js').IconMeta,string][];
  audio:[string,string][];
}
export interface ReplaySegmentBody { assets?:ReplayAssets; keyframe:boolean; from_base?:boolean; world_time_start:number; ticks:ReplayTick[] }
export interface ReplaySegmentIndex {
  id:number; start_tick:number; end_tick:number; start_wt:number; end_wt:number;
  offset:number; byte_len:number; keyframe:boolean; has_base?:boolean;
  /** Optional sorted list of Z-levels that contain `base: true` chunks in this segment. */
  base_zs?:number[];
}
export interface BaseChunkOptions {
  /** If set, retain and return only chunks on this Z-level, skipping segments known not to contain it. */
  z?: number;
  /** Only inspect base segments with id >= minSegmentId (default 0). */
  minSegmentId?: number;
  /** Optional cap on uncached base segments fetched/decoded in this call. */
  maxSegments?: number;
  /** Optional cap on cumulative byte_len of uncached base segments fetched/decoded in this call. */
  maxBytes?: number;
  /** Cooperatively yield to the event loop between decoded segments to prevent main-thread freezes. */
  yieldBetweenSegments?: boolean;
  /** Minimum elapsed ms before yielding when `yieldBetweenSegments` is enabled (default 6 ms). */
  yieldThresholdMs?: number;
  /** Optional cancellation predicate checked before each segment fetch/decode. */
  shouldContinue?: () => boolean;
  /** Optional incremental callback invoked when a segment yields matching base chunks. */
  onSegment?: (segId: number, chunks: Map<string, Atom[]>) => void;
}
export interface ReplaySeekIndex {
  segments:ReplaySegmentIndex[]; markers:ReplayMarker[]; mobs:ReplayMob[];
  total_ticks:number; duration_ms:number;
  z_levels?: ReplayZLevelMeta[];
}

const encoder = new TextEncoder(), decoder = new TextDecoder('utf-8',{fatal:true});
const json = (value:unknown) => encoder.encode(JSON.stringify(value));
const parse = (bytes:Uint8Array) => JSON.parse(decoder.decode(bytes));
const dv = (bytes:Uint8Array) => new DataView(bytes.buffer,bytes.byteOffset,bytes.length);
const MAX_HEADER = 1 << 20, MAX_META = 64 << 20, MAX_SEGMENT = 256 << 20;
function check(ok:unknown, reason:string): asserts ok {
  if (!ok) throw new Error('DMRREC1 ' + reason);
}
function words(...values:number[]) {
  const bytes = new Uint8Array(values.length*4);
  values.forEach((v,i)=>dv(bytes).setUint32(4*i,v,true));
  return bytes;
}
function join(parts:Uint8Array[]) {
  const out = new Uint8Array(parts.reduce((n,p)=>n+p.length,0));
  let at = 0;
  for (const p of parts) { out.set(p,at); at += p.length; }
  return out;
}
// LAN games can be served over plain HTTP where SubtleCrypto is unavailable.
// Process whole blocks in place so the fallback needs only the padded tail.
function localSha256(bytes:Uint8Array) {
  const k=new Uint32Array([
    0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
    0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
    0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
    0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
    0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
    0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
    0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
    0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2,
  ]);
  const state=new Uint32Array([0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19]);
  const rotate=(x:number,r:number)=>(x>>>r)|(x<<(32-r));
  const w=new Uint32Array(64);
  function block(v:DataView,offset:number) {
    for (let i=0;i<16;i++) w[i]=v.getUint32(offset+i*4);
    for (let i=16;i<64;i++) {
      const x=w[i-15],y=w[i-2];
      w[i]=w[i-16]+(rotate(x,7)^rotate(x,18)^(x>>>3))+w[i-7]+(rotate(y,17)^rotate(y,19)^(y>>>10));
    }
    let [a,b,c,d,e,f,g,h]=state;
    for (let i=0;i<64;i++) {
      const t=h+(rotate(e,6)^rotate(e,11)^rotate(e,25))+((e&f)^(~e&g))+k[i]+w[i];
      const u=(rotate(a,2)^rotate(a,13)^rotate(a,22))+((a&b)^(a&c)^(b&c));
      h=g; g=f; f=e; e=(d+t)|0; d=c; c=b; b=a; a=(t+u)|0;
    }
    state[0]+=a; state[1]+=b; state[2]+=c; state[3]+=d;
    state[4]+=e; state[5]+=f; state[6]+=g; state[7]+=h;
  }
  const data=dv(bytes), n=bytes.length%64, tail=new Uint8Array(n<56 ? 64 : 128);
  for (let i=0;i<bytes.length-n;i+=64) block(data,i);
  tail.set(bytes.subarray(bytes.length-n));
  tail[n]=128;
  dv(tail).setBigUint64(tail.length-8,8n*BigInt(bytes.length));
  for (let i=0;i<tail.length;i+=64) block(dv(tail),i);
  const result=new Uint8Array(32);
  state.forEach((word,i)=>dv(result).setUint32(i*4,word));
  return result;
}

async function digest(bytes:Uint8Array) {
  if (!globalThis.crypto?.subtle) return localSha256(bytes);
  return new Uint8Array(await crypto.subtle.digest('SHA-256',bytes as Uint8Array<ArrayBuffer>));
}

export async function encodeReplay(header:ReplayArchiveHeader, flags:number, bodies:Iterable<ReplaySegmentBody> | AsyncIterable<ReplaySegmentBody>,
  compress=true) {
  const meta = json(header);
  check(meta.length <= MAX_HEADER && [1,2].includes(flags&3),'invalid header');
  const parts = [encoder.encode('DMRREC1\0'),words(1,flags,meta.length),meta];
  const segments:ReplaySegmentIndex[] = [], markers:ReplayMarker[] = [];
  const mobs = new Map<number,ReplayMob>();
  let offset = 20 + meta.length;
  for await (const body of bodies) {
    const first = body.ticks[0], last = body.ticks.at(-1);
    check(first && last && (segments.length ? first.tick>=segments.at(-1)!.end_tick : body.keyframe),'invalid segment order');
    const raw = json(body);
    check(raw.length <= MAX_SEGMENT,'segment too large');
    const payload = compress ? deflateSync(raw,{level:6}) : raw;
    const id = segments.length, byte_len = payload.length + 24;
    parts.push(words(id,Number(compress),first.tick,last.tick,raw.length,payload.length),payload);
    const baseZSet = new Set<number>();
    let has_base = false;
    for (const t of body.ticks) {
      for (const c of t.chunks ?? []) {
        if (c.base === true) {
          has_base = true;
          if (Array.isArray(c.rows) && c.rows.length && Number.isFinite(c.z)) {
            baseZSet.add(Math.trunc(c.z));
          }
        }
      }
    }
    const base_zs = baseZSet.size ? [...baseZSet].sort((a, b) => a - b) : undefined;
    segments.push({
      id,
      offset,
      byte_len,
      keyframe: body.keyframe,
      ...(has_base ? { has_base: true } : {}),
      ...(base_zs ? { base_zs } : {}),
      start_tick: first.tick,
      end_tick: last.tick,
      start_wt: first.wt,
      end_wt: last.wt,
    });
    for (const t of body.ticks) {
      for (const m of t.markers ?? []) markers.push({...m,tick:t.tick});
      for (const m of t.mobs ?? []) mobs.set(m.id,m);
    }
    offset += byte_len;
  }
  check(segments.length,'missing keyframe');
  const total_ticks = segments.at(-1)!.end_tick - segments[0].start_tick + 1;
  const index = json({segments,markers,mobs:[...mobs.values()],total_ticks,duration_ms:Math.round(total_ticks*1000/header.record_hz)});
  check(index.length <= MAX_META,'index too large');
  const locator = words(0,0,index.length);
  dv(locator).setBigUint64(0,BigInt(offset),true);
  const bytes = join([...parts,index,locator,encoder.encode('DMRIDX1\0'),new Uint8Array(32)]);
  bytes.set(await digest(bytes.subarray(0,-32)),bytes.length-32);
  return bytes;
}

const INITIAL_PREFIX_BYTES = 65536;
const MAX_BASE_CACHE_ENTRIES = 32;
const MAX_BASE_CACHE_CHUNKS = 2048;

function nowMs(): number {
  return typeof performance !== 'undefined' && typeof performance.now === 'function'
    ? performance.now()
    : Date.now();
}

function yieldToEventLoop(): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, 0));
}

type Read = (offset:number,length:number)=>Promise<Uint8Array>;
export class ReplayArchive {
  private keys:number[] = [];
  private baseSegs:number[] = [];
  /** Lightweight per-segment Z-level index learned from `base_zs` metadata or first decode. */
  private baseSegZs = new Map<number, ReadonlySet<number>>();
  /** LRU-bounded cache of extracted base chunks, keyed by `${segId}:${z}` or `${segId}:*`. */
  private baseCache = new Map<string, { chunks: Map<string, Atom[]>; count: number }>();
  private baseCacheChunks = 0;
  private baseInflight = new Map<number, Promise<ReplaySegmentBody>>();
  private cache = new Map<number,Promise<ReplaySegmentBody>>();
  constructor(readonly header:ReplayArchiveHeader, readonly flags:number, readonly index:ReplaySeekIndex, private read:Read) {
    index.segments.forEach((s,i)=>{
      if (s.keyframe) this.keys.push(i);
      if (s.has_base) {
        this.baseSegs.push(i);
        if (Array.isArray(s.base_zs)) {
          this.baseSegZs.set(i, new Set(s.base_zs.map(z => Math.trunc(z))));
        }
      }
    });
  }
  get baseCacheStats(): { entries: number; chunks: number } {
    return { entries: this.baseCache.size, chunks: this.baseCacheChunks };
  }
  hasBaseSegments(minSegmentId = 0, z?: number): boolean {
    const tz = z !== undefined && Number.isFinite(z) ? Math.trunc(z) : undefined;
    for (const segId of this.baseSegs) {
      if (segId < minSegmentId) continue;
      if (tz !== undefined) {
        const zs = this.baseSegZs.get(segId);
        if (zs && !zs.has(tz)) continue;
      }
      return true;
    }
    return false;
  }
  private getBaseCache(key: string): Map<string, Atom[]> | undefined {
    const entry = this.baseCache.get(key);
    if (!entry) return undefined;
    // Touch LRU order.
    this.baseCache.delete(key);
    this.baseCache.set(key, entry);
    return entry.chunks;
  }
  private setBaseCache(key: string, chunks: Map<string, Atom[]>): void {
    const prev = this.baseCache.get(key);
    if (prev) {
      this.baseCacheChunks -= prev.count;
      this.baseCache.delete(key);
    }
    const count = chunks.size;
    this.baseCache.set(key, { chunks, count });
    this.baseCacheChunks += count;
    while (
      this.baseCache.size > MAX_BASE_CACHE_ENTRIES
      || (this.baseCacheChunks > MAX_BASE_CACHE_CHUNKS && this.baseCache.size > 1)
    ) {
      const oldestKey = this.baseCache.keys().next().value;
      if (oldestKey === undefined) break;
      const oldest = this.baseCache.get(oldestKey);
      if (oldest) this.baseCacheChunks -= oldest.count;
      this.baseCache.delete(oldestKey);
    }
  }
  private decodeSegmentRaw(i: number, through = -1): Promise<ReplaySegmentBody> {
    const s = this.index.segments[i];
    check(s,'segment out of bounds');
    return this.readSegment(i,through).then(bytes=>{
      const v = dv(bytes), word = (n:number)=>v.getUint32(n*4,true);
      const size = word(4);
      check(word(0)===s.id && word(1)<=1 && word(2)===s.start_tick && word(3)===s.end_tick &&
        size<=MAX_SEGMENT && word(5)===bytes.length-24,'bad segment header');
      const payload = bytes.subarray(24);
      const raw = word(1) ? inflateSync(payload,{out:new Uint8Array(size+1)}) : payload;
      check(raw.length===size,'wrong inflated length');
      const body:ReplaySegmentBody = parse(raw);
      check(body.keyframe===s.keyframe && Array.isArray(body.ticks) && body.ticks[0]?.tick===s.start_tick &&
        body.ticks.at(-1)?.tick===s.end_tick && body.ticks.every((t,j)=>
        Number.isInteger(t.tick) && t.tick>=s.start_tick && t.tick<=s.end_tick &&
        (!j || t.tick>=body.ticks[j-1].tick)),'invalid ticks');
      return body;
    });
  }
  private loadBaseSegment(segId: number, through: number): Promise<ReplaySegmentBody> {
    const cachedSeg = this.cache.get(segId);
    if (cachedSeg) return cachedSeg;
    const inflight = this.baseInflight.get(segId);
    if (inflight) return inflight;
    const task = this.decodeSegmentRaw(segId, through);
    this.baseInflight.set(segId, task);
    void task.finally(() => {
      if (this.baseInflight.get(segId) === task) this.baseInflight.delete(segId);
    });
    return task;
  }
  async baseChunks(beforeSegmentId:number, options?:BaseChunkOptions): Promise<Map<string,Atom[]>> {
    const zFilter = options?.z !== undefined && Number.isFinite(options.z)
      ? Math.trunc(options.z)
      : undefined;
    const minSegId = options?.minSegmentId ?? 0;
    const maxSegments = options?.maxSegments ?? Infinity;
    const maxBytes = options?.maxBytes ?? Infinity;
    const yieldBetween = options?.yieldBetweenSegments === true;
    const yieldThresh = options?.yieldThresholdMs ?? 6;
    const shouldContinue = options?.shouldContinue;
    const onSegment = options?.onSegment;

    const candidates: number[] = [];
    for (const segId of this.baseSegs) {
      if (segId < minSegId) continue;
      if (segId >= beforeSegmentId) break;
      if (zFilter !== undefined) {
        const knownZs = this.baseSegZs.get(segId);
        if (knownZs && !knownZs.has(zFilter)) continue;
      }
      candidates.push(segId);
    }

    const merged = new Map<string,Atom[]>();
    const suffix = zFilter !== undefined ? String(zFilter) : '*';
    const zPrefix = zFilter !== undefined ? `${zFilter}/` : '';
    let decodedSegs = 0;
    let decodedBytes = 0;
    let sliceStart = nowMs();

    for (let idx = 0; idx < candidates.length; idx++) {
      if (shouldContinue && !shouldContinue()) break;
      const segId = candidates[idx];
      const cacheKey = `${segId}:${suffix}`;
      let part = this.getBaseCache(cacheKey);
      if (!part && zFilter !== undefined) {
        const full = this.getBaseCache(`${segId}:*`);
        if (full) {
          part = new Map<string, Atom[]>();
          for (const [k, rows] of full) {
            if (k.startsWith(zPrefix)) part.set(k, rows);
          }
          this.setBaseCache(cacheKey, part);
        }
      }
      if (part) {
        for (const [k, rows] of part) merged.set(k, rows);
        if (part.size > 0) onSegment?.(segId, part);
        continue;
      }

      if (decodedSegs >= maxSegments) break;
      const segMeta = this.index.segments[segId];
      if (decodedSegs > 0 && decodedBytes + segMeta.byte_len > maxBytes) break;

      // Coalesce contiguous uncached base segments within the byte/segment budget
      // so adjacent has_base segments share a single HTTP Range request.
      let through = -1;
      let lookBytes = segMeta.byte_len;
      let lookSegs = 1;
      for (let j = idx + 1; j < candidates.length && lookSegs < 16; j++) {
        const nextId = candidates[j];
        if (nextId !== candidates[j - 1] + 1) break;
        if (this.baseCache.has(`${nextId}:${suffix}`) || (zFilter !== undefined && this.baseCache.has(`${nextId}:*`))) break;
        if (decodedSegs + lookSegs >= maxSegments) break;
        const nextMeta = this.index.segments[nextId];
        if (decodedBytes + lookBytes + nextMeta.byte_len > maxBytes) break;
        if (lookBytes + nextMeta.byte_len > (4 << 20)) break;
        lookBytes += nextMeta.byte_len;
        lookSegs++;
        through = nextMeta.start_tick;
      }

      const body = await this.loadBaseSegment(segId, through);
      if (shouldContinue && !shouldContinue()) break;

      const zs = new Set<number>();
      part = new Map<string, Atom[]>();
      for (const t of body.ticks) {
        for (const c of t.chunks ?? []) {
          if (c.base && Array.isArray(c.rows) && c.rows.length) {
            const cz = Math.trunc(c.z);
            zs.add(cz);
            if (zFilter === undefined || cz === zFilter) {
              part.set(`${cz}/${c.cx}/${c.cy}`, c.rows);
            }
          }
        }
      }
      this.baseSegZs.set(segId, zs);
      this.setBaseCache(cacheKey, part);
      for (const [k, rows] of part) merged.set(k, rows);
      if (part.size > 0) onSegment?.(segId, part);

      decodedSegs++;
      decodedBytes += segMeta.byte_len;

      if (yieldBetween && idx + 1 < candidates.length) {
        if (nowMs() - sliceStart >= yieldThresh) {
          await yieldToEventLoop();
          sliceStart = nowMs();
        }
      }
    }
    return merged;
  }
  keyframe(tick:number) {
    let lo=0, hi=this.keys.length;
    while (lo<hi) {
      const mid = (lo+hi)>>>1;
      if (this.index.segments[this.keys[mid]].start_tick <= tick) lo=mid+1;
      else hi=mid;
    }
    return this.keys[Math.max(0,lo-1)];
  }
  // Servers may emit one segment per sample. Coalesce adjacent ranges up
  // to the requested tick without retaining a whole round of decoded frames.
  private batch?: {offset:number; end:number; bytes:Promise<Uint8Array>};
  private readSegment(i:number, through:number) {
    const segments=this.index.segments;
    const {offset,byte_len}=segments[i];
    let end=offset+byte_len;
    const batch=this.batch;
    if (batch && offset>=batch.offset && end<=batch.end)
      return batch.bytes.then(bytes=>bytes.subarray(offset-batch.offset,end-batch.offset));
    for (let j=i+1;j<segments.length && j<=i+64;j++) {
      const next=segments[j];
      if (next.start_tick>through || next.offset!==end || end+next.byte_len-offset>4<<20) break;
      end+=next.byte_len;
    }
    if (end===offset+byte_len) return this.read(offset,byte_len);
    const bytes=this.read(offset,end-offset);
    this.batch={offset,end,bytes};
    void bytes.catch(()=>{if(this.batch?.bytes===bytes) this.batch=undefined;});
    return bytes.then(chunk=>chunk.subarray(0,byte_len));
  }
  segment(i:number, through=-1) {
    const hit = this.cache.get(i);
    if (hit) return hit;
    const task = this.decodeSegmentRaw(i, through);
    if (this.cache.size>=2) this.cache.delete(this.cache.keys().next().value!);
    this.cache.set(i,task);
    void task.catch(()=>{if(this.cache.get(i)===task) this.cache.delete(i);});
    return task;
  }
}

async function openArchive(tail:Uint8Array, length:number, read:Read, initialPrefix?:Uint8Array) {
  check(tail.length===52 && decoder.decode(tail.subarray(12,20))==='DMRIDX1\0','bad footer');
  const offset = Number(dv(tail).getBigUint64(0,true)), size = dv(tail).getUint32(8,true);
  check(Number.isSafeInteger(offset) && size<=MAX_META && offset+size+52===length,'bad index bounds');
  const readPrefixSlice = (o: number, n: number) =>
    initialPrefix && o + n <= initialPrefix.length
      ? Promise.resolve(initialPrefix.subarray(o, o + n))
      : read(o, n);
  const [indexBytes, prefix] = await Promise.all([read(offset, size), readPrefixSlice(0, 20)]);
  const index:ReplaySeekIndex = parse(indexBytes);
  const v = dv(prefix), flags = v.getUint32(12,true), n = v.getUint32(16,true);
  check(decoder.decode(prefix.subarray(0,8))==='DMRREC1\0' && v.getUint32(8,true)===1 &&
    [1,2].includes(flags & 3) && n<=MAX_HEADER && n+20<=offset,'bad header');
  const header:ReplayArchiveHeader = parse(await readPrefixSlice(20,n));
  check(header.record_hz>0 && header.record_hz<=1000 && header.tick_lag>0 && header.icon_size>0,'invalid timing');
  let end = n+20, tick = -1;
  check(Array.isArray(index.segments) && index.segments[0]?.keyframe,'missing keyframe');
  for (const s of index.segments) {
    check([s.offset,s.byte_len,s.start_tick,s.end_tick].every(Number.isSafeInteger) &&
      s.offset>=end && s.byte_len>=24 && s.byte_len<=MAX_SEGMENT+65536 && s.offset+s.byte_len<=offset &&
      s.start_tick>=tick && s.end_tick>=s.start_tick,'bad segment bounds');
    end=s.offset+s.byte_len;
    tick=s.end_tick;
  }
  index.markers ??= [];
  index.mobs ??= [];
  return new ReplayArchive(header,flags,index,read);
}

export async function decodeReplay(bytes:Uint8Array) {
  check(bytes.length>=72,'truncated');
  const hash = await digest(bytes.subarray(0,-32));
  check(hash.every((v,i)=>bytes[bytes.length-32+i]===v),'SHA-256 mismatch');
  return openArchive(bytes.subarray(-52),bytes.length,async (o,n)=>bytes.subarray(o,o+n));
}

/** A sparse read cannot authenticate a whole-file digest. Validate every
 * Content-Range and pin the entity when the server supplies a strong ETag. */
export async function streamReplay(url:string, request:typeof fetch=fetch) {
  const prefixAbort = typeof AbortController === 'function' ? new AbortController() : undefined;
  const footerReq = request(url,{headers:{Range:'bytes=-52'}});
  // Speculatively fetch the initial 64 KiB prefix in parallel with the footer
  // so header bytes (0..20+hlen) are already in hand when the footer arrives.
  const prefixReq = request(url,{
    headers:{Range:`bytes=0-${INITIAL_PREFIX_BYTES - 1}`},
    ...(prefixAbort ? { signal: prefixAbort.signal } : {}),
  }).catch(()=>null);
  let response: Response;
  try {
    response = await footerReq;
  } catch (err) {
    prefixAbort?.abort();
    throw err;
  }
  if (response.status===200) {
    prefixAbort?.abort();
    return decodeReplay(new Uint8Array(await response.arrayBuffer()));
  }
  const length = Number(response.headers.get('Content-Range')?.split('/')[1]);
  const etag = response.headers.get('ETag');
  const range = async (r:Response,o:number,n:number)=>{
    check(r.status===206 && r.headers.get('Content-Range')==='bytes '+o+'-'+(o+n-1)+'/'+length,'invalid HTTP range');
    const bytes = new Uint8Array(await r.arrayBuffer());
    check(bytes.length===n,'short range');
    return bytes;
  };
  const tail = await range(response,length-52,52);
  const prefixResp = await prefixReq;
  let initialPrefix: Uint8Array | undefined;
  if (prefixResp && prefixResp.status === 206 && Number.isSafeInteger(length) && length >= 72) {
    const prefixEtag = prefixResp.headers.get('ETag');
    const etagOk = !(etag && !etag.startsWith('W/')) || prefixEtag === etag;
    const expectedLen = Math.min(INITIAL_PREFIX_BYTES, length);
    const cr = prefixResp.headers.get('Content-Range');
    const crOk = cr === `bytes 0-${expectedLen - 1}/${length}`
      || (expectedLen === length && cr === `bytes 0-${INITIAL_PREFIX_BYTES - 1}/${length}`);
    if (etagOk && crOk) {
      const bytes = new Uint8Array(await prefixResp.arrayBuffer());
      if (bytes.length === expectedLen) initialPrefix = bytes;
    }
  }
  return openArchive(tail,length,async (o,n)=>{
    const headers = new Headers({Range:'bytes='+o+'-'+(o+n-1)});
    if (etag && !etag.startsWith('W/')) headers.set('If-Range',etag);
    return range(await request(url,{headers}),o,n);
  },initialPrefix);
}
