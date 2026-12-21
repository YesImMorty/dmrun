import type { AppearanceFilter } from './protocol.js';

/** Record the effective input of each filter. Named render sources take
 * precedence over icon files. A decoder revision covers both metadata/image
 * readiness and replacement by straight RGBA pixels. */
export function filterSources(
  filters: readonly AppearanceFilter[] | undefined, nodes: Map<string, RenderNode>,
  sourceId: (name: string) => string, iconRevision: (path: string) => number,
): string[] {
  const sources: string[] = [];
  for (const filter of filters ?? []) {
    if (filter.render_source) sources.push(sourceId(filter.render_source));
    else if ((filter.type === 'displace' || filter.type === 'alpha' || filter.type === 'layer') && filter.icon) {
      const id = `icon:${filter.icon}`;
      nodes.set(id, { local: String(iconRevision(filter.icon)), sources: [] });
      sources.push(id);
    }
  }
  return sources;
}

/** A rendering node changes when its own input or any source changes. */
export interface RenderNode {
  local: string;
  sources: string[];
}

/** Compare flattened inputs without serializing unchanged appearance data. */
export function sameItems<T>(items: readonly T[], previous?: readonly T[]): boolean {
  if (!previous) return items.length === 0;
  if (items.length !== previous.length) return false;
  for (let i = 0; i < items.length; i++) if (items[i] !== previous[i]) return false;
  return true;
}

function sameStructValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (a === null || b === null || a === undefined || b === undefined) return false;
  const ta = typeof a;
  if (ta !== typeof b) return false;
  if (ta === 'number') return !Number.isFinite(a as number) && !Number.isFinite(b as number);
  if (ta !== 'object') return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!sameStructValue(a[i], b[i])) return false;
    return true;
  }
  if (Array.isArray(b)) return false;
  const oa = a as Record<string, unknown>;
  const ob = b as Record<string, unknown>;
  let countA = 0;
  for (const k in oa) {
    if (!Object.prototype.hasOwnProperty.call(oa, k) || k === 'seq' || k === 'stackSeq') continue;
    const va = oa[k];
    if (va === undefined || typeof va === 'function' || typeof va === 'symbol') continue;
    countA++;
    const vb = ob[k];
    if (vb === undefined || typeof vb === 'function' || typeof vb === 'symbol') return false;
    if (!sameStructValue(va, vb)) return false;
  }
  let countB = 0;
  for (const k in ob) {
    if (!Object.prototype.hasOwnProperty.call(ob, k) || k === 'seq' || k === 'stackSeq') continue;
    const vb = ob[k];
    if (vb === undefined || typeof vb === 'function' || typeof vb === 'symbol') continue;
    countB++;
  }
  return countA === countB;
}

/** Zero-allocation structural comparator for DrawOps, matching `drawOpKey`
 * semantics (ignoring layout-local `seq` and `stackSeq`). */
export function sameDrawOp(a: Record<string, unknown>, b: Record<string, unknown>): boolean {
  if (a === b) return true;
  if (a.id !== b.id || a.tx !== b.tx || a.ty !== b.ty || a.px !== b.px || a.py !== b.py
      || a.icon !== b.icon || a.state !== b.state || a.dir !== b.dir
      || a.plane !== b.plane || a.layer !== b.layer || a.sub !== b.sub
      || a.alpha !== b.alpha || a.blend !== b.blend
      || a.source !== b.source || a.target !== b.target
      || a.mo !== b.mo || a.hitId !== b.hitId || a.screen !== b.screen
      || a.group !== b.group || a.parentGroup !== b.parentGroup || a.groupAnchor !== b.groupAnchor
      || a.sideY !== b.sideY || a.sidePhysY !== b.sidePhysY || a.sideRow !== b.sideRow
      || a.oneShot !== b.oneShot || a.particleSurface !== b.particleSurface || a.submapRoot !== b.submapRoot) {
    return false;
  }
  if (a.colors !== b.colors && !sameStructValue(a.colors, b.colors)) return false;
  if (a.transform !== b.transform && !sameStructValue(a.transform, b.transform)) return false;
  if (a.abs !== b.abs && !sameStructValue(a.abs, b.abs)) return false;
  if (a.filters !== b.filters && !sameStructValue(a.filters, b.filters)) return false;
  if (a.hitOrigin !== b.hitOrigin && !sameStructValue(a.hitOrigin, b.hitOrigin)) return false;
  if (a.playback !== b.playback && !sameStructValue(a.playback, b.playback)) return false;
  if (a.clip !== b.clip && !sameStructValue(a.clip, b.clip)) return false;
  if (a.grid !== b.grid && !sameStructValue(a.grid, b.grid)) return false;
  if (a.pOrigin !== b.pOrigin && !sameStructValue(a.pOrigin, b.pOrigin)) return false;
  if (a.pCorners !== b.pCorners && !sameStructValue(a.pCorners, b.pCorners)) return false;
  return true;
}

const OP_KEY_SYM = Symbol('opKey');

/** Numeric timeline slots retain their identity between samples. */
export function invalidateOpKey(op: object): void {
  delete (op as Record<symbol, string | undefined>)[OP_KEY_SYM];
}

/** The cache walks each DrawOp shape once. Sequence is reflected in
 * the ordered plane slots and is independent of the appearance itself. */
export function drawOpKey(op: object): string {
  const holder = op as Record<symbol, string | undefined>;
  let key = holder[OP_KEY_SYM];
  if (key === undefined) {
    const out: string[] = [];
    appendObjectKey(op as Record<string,unknown>, out);
    key = out.join('');
    Object.defineProperty(holder, OP_KEY_SYM, { value: key, configurable: true, writable: true, enumerable: false });
  }
  return key;
}

const escapes: Record<string, string> = {
  '"': '\\"', '\\': '\\\\', '\b': '\\b', '\f': '\\f', '\n': '\\n', '\r': '\\r', '\t': '\\t',
};
function escapeChar(ch: string): string {
  return escapes[ch] ?? '\\u' + ch.charCodeAt(0).toString(16).padStart(4, '0');
}

function encodePrimitiveString(s: string): string {
  // Unicode mode leaves valid pairs intact and escapes lone surrogates.
  if (/["\\\x00-\x1f\ud800-\udfff]/u.test(s)) {
    s = s.replace(/["\\\x00-\x1f\ud800-\udfff]/gu, escapeChar);
  }
  return '"' + s + '"';
}

function appendKey(value: unknown, out: string[]): void {
  if (value === null || value === undefined) {
    out.push('null');
    return;
  }
  const t = typeof value;
  if (t === 'number') {
    out.push(Number.isFinite(value as number) ? String(value) : 'null');
    return;
  }
  if (t === 'boolean') {
    out.push(value ? 'true' : 'false');
    return;
  }
  if (t === 'string') {
    out.push(encodePrimitiveString(value as string));
    return;
  }
  if (Array.isArray(value)) {
    out.push('[');
    for (let i = 0; i < value.length; i++) {
      if (i > 0) out.push(',');
      const el = value[i];
      if (el === undefined || typeof el === 'function' || typeof el === 'symbol') out.push('null');
      else appendKey(el, out);
    }
    out.push(']');
    return;
  }
  if (t === 'object') {
    const obj = value as Record<string, unknown>;
    // Reuse the seq-less encoding until an animation changes the slot.
    if ('seq' in obj && 'plane' in obj) {
      out.push(drawOpKey(obj));
      return;
    }
    appendObjectKey(obj, out);
    return;
  }
  out.push('null');
}

function appendObjectKey(obj: Record<string, unknown>, out: string[]): void {
  out.push('{');
  let first = true;
  for (const key in obj) {
    if (!Object.prototype.hasOwnProperty.call(obj, key) || key === 'seq' || key === 'stackSeq') continue;
    const part = obj[key];
    if (part === undefined || typeof part === 'function' || typeof part === 'symbol') continue;
    if (!first) out.push(',');
    first = false;
    out.push(encodePrimitiveString(key));
    out.push(':');
    appendKey(part, out);
  }
  out.push('}');
}

/** Fast structural cache key matching JSON.stringify with `seq` fields omitted. */
export function cacheKey(value: unknown): string {
  const out: string[] = [];
  appendKey(value, out);
  return out.join('');
}

/** A sprite batch is positioned in view coordinates and depends on its
 * appearances, current animation frames and the loaded resource revision. */
export function spriteBatchKey(view: readonly number[], assets: number, ops: readonly unknown[], frames: readonly (number | null)[]): string {
  return cacheKey([view, assets, ops, frames]);
}

const EMPTY_REV_SOURCES: readonly string[] = [];
const EMPTY_REV_NUMS: readonly number[] = [];

/** Assign stable revisions to an acyclic render graph. Missing sources have
 * revision zero. Cycles are reported so callers can bypass cached output. */
export class RenderRevisions {
  private entries = new Map<string, {
    local: string;
    isStr: boolean;
    sourceIds: readonly string[];
    sourceRevs: readonly number[];
    revision: number;
  }>();
  private nextRevision = 0;

  update(nodes: ReadonlyMap<string, RenderNode>): { revisions: Map<string, number>; cyclic: boolean; cycleNode?: string } {
    const revisions = new Map<string, number>();
    const active = new Set<string>();
    let cycleNode: string | undefined;
    const visit = (id: string): number => {
      const known = revisions.get(id);
      if (known !== undefined) return known;
      const node = nodes.get(id);
      if (!node) return 0;
      if (active.has(id)) { cycleNode ??= id; return 0; }
      active.add(id);
      const srcLen = node.sources.length;
      const srcRevs = srcLen ? new Array<number>(srcLen) : EMPTY_REV_NUMS;
      for (let i = 0; i < srcLen; i++) (srcRevs as number[])[i] = visit(node.sources[i]);
      active.delete(id);
      const isStr = typeof node.local === 'string';
      const local = isStr ? (node.local as string) : cacheKey(node.local);
      let entry = this.entries.get(id);
      let same = !!entry && entry.isStr === isStr && entry.local === local && entry.sourceIds.length === srcLen;
      if (same && entry) {
        for (let i = 0; i < srcLen; i++) {
          if (entry.sourceIds[i] !== node.sources[i] || entry.sourceRevs[i] !== srcRevs[i]) {
            same = false;
            break;
          }
        }
      }
      if (!same || !entry) {
        entry = {
          local,
          isStr,
          sourceIds: srcLen ? node.sources.slice() : EMPTY_REV_SOURCES,
          sourceRevs: srcRevs,
          revision: ++this.nextRevision,
        };
        this.entries.set(id, entry);
      }
      revisions.set(id, entry.revision);
      return entry.revision;
    };
    for (const id of nodes.keys()) visit(id);
    for (const id of this.entries.keys()) if (!nodes.has(id)) this.entries.delete(id);
    return { revisions, cyclic: cycleNode !== undefined, cycleNode };
  }
}

/** Bounded LRU for expensive intermediate images. Oversized images are used
 * by the caller but not retained. Keys must include every rendering input. */
export class RenderSurfaceCache<T> {
  private entries = new Map<string, { value: T; bytes: number }>();
  private bytes = 0;

  constructor(private limit: number) {}

  get(key: string): T | undefined {
    const entry = this.entries.get(key);
    if (!entry) return undefined;
    this.entries.delete(key);
    this.entries.set(key, entry);
    return entry.value;
  }

  set(key: string, value: T, bytes: number): void {
    const old = this.entries.get(key);
    if (old) { this.bytes -= old.bytes; this.entries.delete(key); }
    if (bytes > this.limit) return;
    while (this.bytes + bytes > this.limit) {
      const oldest = this.entries.entries().next().value;
      if (!oldest) break;
      this.bytes -= oldest[1].bytes;
      this.entries.delete(oldest[0]);
    }
    this.entries.set(key, { value, bytes });
    this.bytes += bytes;
  }
}

/** Classify the complete input graph, including layer filters and cached relays.
 * Empty planes are neutral. A HUD input disqualifies the entire composite. */
export function planeContents(nodes: ReadonlyMap<string, RenderNode>, contents: ReadonlyMap<string, number>): Map<string, number> {
  const resolved = new Map<string, number>();
  function classify(id: string): number {
    const cached = resolved.get(id);
    if (cached !== undefined) return cached;
    resolved.set(id, 2);
    let flags = contents.get(id) ?? 0;
    for (const dep of nodes.get(id)?.sources ?? []) flags |= classify(dep);
    resolved.set(id, flags);
    return flags;
  }
  for (const id of nodes.keys()) classify(id);
  return resolved;
}

/** tg exposes a paired, post-lighting world target and HUD target per map.
 * Match both targets so arbitrary user-defined names keep normal provenance. */
export function isGameColorPlate(target: string | undefined, targets: Pick<ReadonlyMap<string, number>, 'has'>): boolean {
  return !!target && /^\*Game rendering plate(?: #\d+)?: AUTOGENERATED RENDER TGT(?: #\d+)?$/.test(target)
    && targets.has(target.replace('*Game ', '*Non-Game '));
}

export interface PlateMasterInfo {
  rt?: string;
  a?: number;
  tr?: readonly number[];
  filters?: readonly AppearanceFilter[];
}

export interface PlateRelayOp {
  plane: number;
  source?: string;
  alpha: number;
  px: number;
  py: number;
  transform?: readonly number[];
  filters?: readonly AppearanceFilter[];
  clip?: unknown;
  grid?: unknown;
  target?: string;
  group?: number;
  blend: number;
}

/** Pick the active Z-level's game rendering plate on multi-Z maps.
 *
 * Lower floors' Master plates relay up into the Transparent plate above them
 * (`rt` starts with `*`), whereas the active floor's Master and any unused
 * upper Master (`#0`) draw directly to screen. The active floor always has
 * the lowest visible Master plane (highest Z-offset). */
export function selectActiveGameColorPlate(
  targets: ReadonlyMap<string, number>,
  checks: readonly Pick<PlateRelayOp, 'plane' | 'source' | 'alpha'>[],
  masters: ReadonlyMap<number, Pick<PlateMasterInfo, 'rt' | 'a'>>,
): number | undefined {
  let bestPlate: number | undefined;
  let bestConsumerPlane = Infinity;
  let fallbackPlate: number | undefined;
  for (const [target, plateId] of targets) {
    if (!isGameColorPlate(target, targets)) continue;
    fallbackPlate ??= plateId;
    const nonGame = target.replace('*Game ', '*Non-Game ');
    for (const op of checks) {
      if (!op.source || op.alpha === 0) continue;
      if (op.source !== target && op.source !== nonGame) continue;
      const master = masters.get(op.plane);
      if (master?.rt?.startsWith('*') || (master?.a ?? 255) === 0) continue;
      if (op.plane < bestConsumerPlane) {
        bestConsumerPlane = op.plane;
        bestPlate = plateId;
      }
    }
  }
  return bestPlate ?? fallbackPlate;
}

/** Compute the set of planes that can safely render with camera overscan.
 *
 * Only live (reachable, non-zero-alpha) consumers restrict whether a dependency
 * can enter overscan, so disabled multi-Z planes (such as upper-floor Lighting
 * with `alpha = 0`) cannot split a lower floor's filter pair. A final fixed-point
 * pass ensures every overscanned plane's filter `render_source` planes are also
 * overscanned so mask/displace/layer filters never mix overscanned and
 * non-overscanned coordinates. */
export function computeOverscanPlanes(
  targets: ReadonlyMap<string, number>,
  planeOps: ReadonlyMap<number, readonly PlateRelayOp[]>,
  checks: readonly PlateRelayOp[],
  masters: ReadonlyMap<number, PlateMasterInfo>,
  activeGamePlateId: number | undefined,
  textPlane: (id: number) => boolean,
  hasScreenAnchoredArt: (id: number) => boolean,
): Set<number> {
  const overscanPlanes = new Set<number>();
  if (activeGamePlateId === undefined) return overscanPlanes;

  const isPlainRelay = (op: PlateRelayOp) =>
    !op.px && !op.py && !op.transform && !op.filters?.length && !op.clip &&
    !op.grid && !op.target && op.group === undefined && op.blend <= 1;

  // Traverse live planes from visible non-zero-alpha roots.
  const livePlanes = new Set<number>();
  const liveQueue: number[] = [];
  const seedVisible = (id: number) => {
    if (livePlanes.has(id)) return;
    const master = masters.get(id);
    if (master?.rt?.startsWith('*') || (master?.a ?? 255) === 0) return;
    livePlanes.add(id);
    liveQueue.push(id);
  };
  for (const id of masters.keys()) seedVisible(id);
  for (const id of planeOps.keys()) seedVisible(id);
  while (liveQueue.length) {
    const id = liveQueue.shift()!;
    for (const op of planeOps.get(id) ?? []) {
      if (!op.source || op.alpha === 0) continue;
      const sid = targets.get(op.source);
      if (sid !== undefined && !livePlanes.has(sid) && (masters.get(sid)?.a ?? 255) !== 0) {
        livePlanes.add(sid);
        liveQueue.push(sid);
      }
    }
    for (const f of masters.get(id)?.filters ?? []) {
      const sid = 'render_source' in f && f.render_source ? targets.get(f.render_source) : undefined;
      if (sid !== undefined && !livePlanes.has(sid) && (masters.get(sid)?.a ?? 255) !== 0) {
        livePlanes.add(sid);
        liveQueue.push(sid);
      }
    }
  }

  const liveConsumers = new Map<number, Set<number>>();
  const addConsumer = (srcId: number | undefined, dstId: number) => {
    if (srcId === undefined || !livePlanes.has(dstId)) return;
    let set = liveConsumers.get(srcId);
    if (!set) liveConsumers.set(srcId, set = new Set());
    set.add(dstId);
  };
  for (const op of checks) {
    if (op.source && op.alpha !== 0) addConsumer(targets.get(op.source), op.plane);
  }
  for (const [id, master] of masters) {
    for (const f of master.filters ?? []) {
      if ('render_source' in f && f.render_source) addConsumer(targets.get(f.render_source), id);
    }
  }

  const plateMaster = masters.get(activeGamePlateId);
  if (plateMaster?.tr || textPlane(activeGamePlateId) || hasScreenAnchoredArt(activeGamePlateId)) {
    return overscanPlanes;
  }
  const plateConsumers = liveConsumers.get(activeGamePlateId);
  if (!plateConsumers?.size) return overscanPlanes;
  const okPlateConsumers = [...plateConsumers].every(cid => {
    const cMaster = masters.get(cid);
    if (cMaster?.tr) return false;
    if ((cMaster?.filters ?? []).some(f => 'render_source' in f && f.render_source && targets.get(f.render_source) === activeGamePlateId)) {
      return false;
    }
    return checks.every(op =>
      op.plane !== cid || !op.source || op.alpha === 0 || targets.get(op.source) !== activeGamePlateId || isPlainRelay(op));
  });
  if (!okPlateConsumers) return overscanPlanes;

  overscanPlanes.add(activeGamePlateId);
  const queue = [activeGamePlateId];
  while (queue.length) {
    const id = queue.shift()!;
    const deps: number[] = [];
    for (const op of planeOps.get(id) ?? []) {
      if (op.alpha === 0) continue;
      const sid = op.source ? targets.get(op.source) : undefined;
      if (sid !== undefined) deps.push(sid);
    }
    for (const f of masters.get(id)?.filters ?? []) {
      const sid = 'render_source' in f && f.render_source ? targets.get(f.render_source) : undefined;
      if (sid !== undefined) deps.push(sid);
    }
    for (const dep of deps) {
      if (overscanPlanes.has(dep) || masters.get(dep)?.tr || textPlane(dep) || hasScreenAnchoredArt(dep)) continue;
      const cons = liveConsumers.get(dep);
      if (cons && cons.size > 0 && [...cons].every(c => overscanPlanes.has(c))) {
        overscanPlanes.add(dep);
        queue.push(dep);
      }
    }
  }

  // Enforce filter-overscan consistency: a plane filter cannot safely combine an
  // overscanned destination with a non-overscanned render_source (or vice versa).
  let changed = true;
  while (changed && overscanPlanes.size) {
    changed = false;
    for (const id of [...overscanPlanes]) {
      const hasMismatchedFilter = (masters.get(id)?.filters ?? []).some(f => {
        const sid = 'render_source' in f && f.render_source ? targets.get(f.render_source) : undefined;
        return sid !== undefined && !overscanPlanes.has(sid);
      });
      const hasOutsideConsumer = id !== activeGamePlateId
        && [...(liveConsumers.get(id) ?? [])].some(c => !overscanPlanes.has(c));
      if (hasMismatchedFilter || hasOutsideConsumer) {
        if (id === activeGamePlateId) {
          overscanPlanes.clear();
          break;
        }
        overscanPlanes.delete(id);
        changed = true;
      }
    }
  }
  return overscanPlanes;
}
