import { cacheKey } from './render-cache.js';
import { bandPixelAt, TileAtlas } from './tile-atlas.js';
import { readAtlasBatch, TILE_BATCH_TYPE, TILE_SINGLE } from './atlas-batch.js';
import {
  ensurePersistentCache,
  evictCachedAssets,
  hasCachedAtlas,
  hasCachedMeta,
  isPersistentCacheReady,
  readCachedAtlas,
  readCachedMeta,
  writeCachedAtlas,
  writeCachedMeta,
} from './asset-cache.js';
import { resourceKey, serverPath } from './server-path.js';
import { applyAppearanceColors, type Color } from './color.js';
import { compose, type Transform } from './transform.js';
import { sample, sampleFilter } from './animate.js';
import { sideMapGlideRowDelta, sideMapOffsetRow, sideMapStepRow } from './layer.js';
import type { ParticleSpec } from './particles.js';
import type { App, AppearanceFilter, Atom, ViewMsg } from './protocol.js';

/** One sprite to draw, flattened from an atom's appearance tree. */
export interface DrawOp {
  id: number;
  icon: string;
  state: string;
  dir: number;
  plane: number;
  layer: number;
  /** Absolute-layer stack order: keeps an atom's float-layer underlays/overlays
   * grouped with that atom before subsequent same-layer atoms or vis_contents. */
  stackSeq?: number;
  /** Order among float layers drawn at the same layer (see flatten). */
  sub: number;
  seq: number;
  tx: number;
  ty: number;
  px: number;
  py: number;
  /** Physical ground Y in pixels (`ty * TILE + step_y + pixel_y`, excluding `pixel_z`) under BYOND SIDE_MAP. */
  sideY?: number;
  /** Physical Y interval origin (`sideMapStepRow(ty, step_y) * TILE + pixel_y + round(glideY)`) for BYOND SIDE_MAP overlap resolution. */
  sidePhysY?: number;
  /** Physical tile row under BYOND SIDE_MAP (symmetric half-tile `pixel_y` and `step_y` threshold). */
  sideRow?: number;
  alpha: number;
  colors: Color[];
  blend: number;
  source?: string;
  target?: string;
  transform?: Transform;
  /** HUD sprites: bottom-left canvas position in pixels (y up); map sprites use tx/ty. */
  abs?: [number, number];
  /** mouse_opacity of the atom this sprite belongs to. */
  mo: number;
  hitId?: number;
  /** Glide speed (px/tick) for movable visual contents inside secondary-map turfs. */
  glide?: number;
  /** Root position of `hitId` in secondary-map logical pixels (invariant to child overlay pixel_x/y). */
  glideAnchor?: [number, number];
  hitOrigin?: { dx: number; dy: number; icon: string; transform?: Transform; group?: number };
  screen: boolean;
  playback?: SpritePlayback;
  oneShot?: boolean;
  clip?: ClipAnchor;
  /** An emitter's fixed extent in a secondary map, without a sprite to paint. */
  particleSurface?: true;
  /** The single screen atom's own icon defines a secondary map's canvas. */
  submapRoot?: true;
  /** Repeated, non-interactive screen sprite, starting at abs. */
  grid?: [number, number];
  /** Filters for this appearance's own icon, or for a grouped composite. */
  filters?: AppearanceFilter[];
  /** KEEP_TOGETHER group this op belongs to (the anchor's seq). */
  group?: number;
  /** Enclosing group for a nested group anchor. */
  parentGroup?: number;
  /** Invisible ordering anchor that owns a filtered KEEP_TOGETHER composite. */
  groupAnchor?: boolean;
  /** Emitter center pixel offset + 12-float homogeneous corners for projective particles. */
  pOrigin?: [number, number];
  pCorners?: number[];
}

export interface ClipAnchor { id: number; tx: number; ty: number; px: number; py: number; abs?: [number, number]; w: number; h: number }

export const FLOAT_PLANE = -32767;

/** A maptext box found while flattening; positioned like a sprite.
 *
 * Maptext is grouped with the main icon: an appearance's filters apply to it,
 * and inside KEEP_TOGETHER it becomes part of the composite. `group` names that
 * filtered surface. Both compositors draw ungrouped maptext in plane order. */
export interface MaptextOp {
  id: number; tx: number; ty: number; abs?: [number, number]; px: number; py: number;
  sideY?: number;
  sideRow?: number;
  plane: number; layer: number; stackSeq?: number; sub: number; screen: boolean;
  alpha: number; html: string; w: number; h: number; mx: number; my: number;
  group?: number;
  /** Sprite seq to draw after (the owning appearance's main icon). */
  afterSeq?: number;
  /** When there is no main icon: draw before the first group member at or after this seq. */
  beforeSeq?: number;
  /** Own appearance color/transform when the maptext is not part of a
   * KEEP_TOGETHER composite (the group's own values are applied by its anchor). */
  colors?: Color[];
  transform?: Transform;
  /** The owning appearance's icon, for the transform origin. */
  icon?: string;
}
export const flattenState = {
  sprite: null as ((id: number, app: App, top: boolean) => SpriteSelection) | null,
  /** Where flatten() collects maptext (set while flattening a view). */
  maptext: null as MaptextOp[] | null,
  /** world.time to sample animations at while flattening (null: final values). */
  animTime: null as number | null,
  /** Collect particle sprites in the same plane and position as their owner. */
  particles: null as ((owner: number, spec: ParticleSpec, base: DrawOp, sequence: { n: number }, ops: DrawOp[]) => ClipAnchor) | null,
};

const hasTransformTrack = (tracks?: App['an']) =>
  !!tracks?.some(track => track.st.some(step => step.v.some(([key]) => key === 'tr')));

const LIGHT_RESET = 2 | 4 | 8; // RESET_COLOR | RESET_ALPHA | RESET_TRANSFORM

/** TG airlocks project direction markers a tile away, sometimes on a
 * clickable above-lighting plane. A normal panel can also occupy a separate
 * plane, so require both the light state and its matching relative offset. */
function isFloorLight(state: string, dx: number, dy: number): boolean {
  switch (state) {
    case 'unres_1': case 'unres_n': return dx === 0 && dy === TILE;
    case 'unres_2': case 'unres_s': return dx === 0 && dy === -TILE;
    case 'unres_4': case 'unres_e': return dx === TILE && dy === 0;
    case 'unres_8': case 'unres_w': return dx === -TILE && dy === 0;
    default: return false;
  }
}

/** Turn an atom's appearance tree into sprites, BYOND-style: underlays, the
 * atom, then overlays; float layers/planes take the parent's; offsets add up;
 * children inherit the nearest ancestor's direction unless they supply one.
 *
 * A negative (float) layer draws at the parent's absolute layer, ordered among
 * siblings at each tree level by ascending float layer (stable on ties). Walking
 * each level's float-layer underlays, self, and float-layer overlays in that
 * exact BYOND tree order and assigning a monotonically increasing `sub` counter
 * per absolute-layer stack guarantees nested float children (e.g. a `-1`
 * accessory overlay inside a `-14.2` `LOW_NECK_LAYER` tie) never overflow past
 * closely spaced fractional sibling layers (e.g. `-14` `SUIT_LAYER`). */
export function flatten(atom: Atom, ops: DrawOp[], seq: { n: number }, abs?: [number, number], hitBoxes?: DrawOp[], secondaryMap = false, sideMap = false, glideY = 0, inheritedAlpha = 1) {
  // An image in client.images draws, glides and is clicked as its loc (BYOND).
  const [, tx, ty, rank] = atom;
  const id = atom[7] ?? atom[0];
  const mo = atom[5].m === 0 ? 0 : (atom[10] ?? atom[5].m ?? 1);
  const baseLayer = rank === 0 ? 2 : rank === 1 ? 3 : 4;
  type StackRef = { seq: number; nextSub: number };
  type Ctx = { layer: number; stack: StackRef };
  type Hit = { id?: number; opacity: number; glide?: number; x: number; y: number; icon: string; transform?: Transform; group?: number };
  const childFloatLayer = (capp: App): number | undefined => {
    let l = capp.l;
    if (flattenState.animTime !== null && capp.an) {
      const values = sample(capp.an, flattenState.animTime, capp.as, capp);
      if (values && typeof values.l === 'number') l = values.l;
    }
    if (l !== undefined && l >= 0) return undefined;
    const f = l ?? -1;
    return Number.isFinite(f) ? f : -1;
  };
  const hasNonDefaultBlendChild = (parent: App, parentPlane: number): boolean => {
    const visit = (children: readonly App[] | undefined): boolean => {
      if (!children) return false;
      for (const child of children) {
        const flags = child.f ?? 0;
        if (flags & 64) continue;
        if (child.p !== undefined && child.p > FLOAT_PLANE && child.p !== parentPlane) continue;
        if ((child.b ?? 0) > 1) return true;
        if (flags & 32) continue;
        if (visit(child.u) || visit(child.o)) return true;
      }
      return false;
    };
    return visit(parent.u) || visit(parent.o);
  };
  const walk = (app: App, dir: number, ctx: Ctx, plane: number, px: number, py: number, sideY: number | undefined, baseStepRow: number, stepRowRaw: number, pixelAccum: number, sideRow: number | undefined, sidePhysY: number | undefined, lockedSideY: boolean, alpha: number, colors: Color[], blend: number, transform: Transform | undefined, top: boolean, groups: readonly number[], parentHit?: Hit) => {
    if (flattenState.animTime !== null && app.an) {
      const values = sample(app.an, flattenState.animTime, app.as, app);
      if (values) app = { ...app, ...values };
    }
    const sprite = flattenState.sprite?.(atom[0], app, top) ?? { icon: app.i ?? '', state: app.s ?? '' };
    const d = app.d ?? dir;
    const isAbsolute = top || (app.l !== undefined && app.l >= 0);
    const here: Ctx = isAbsolute
      // An absolute layer starts its own ordering and float-layer stack.
      ? { layer: top ? (app.l !== undefined && app.l >= 0 ? app.l : baseLayer) : app.l!, stack: { seq: -1, nextSub: 0 } }
      : { layer: ctx.layer, stack: ctx.stack };
    const opsStart = ops.length;
    const hitStart = hitBoxes?.length ?? 0;
    const mtStart = flattenState.maptext?.length ?? 0;
    const pl = app.p === undefined || app.p <= FLOAT_PLANE ? plane : app.p;
    const effY = app.y ?? 0;
    const x = px + (app.x ?? 0) + (app.w ?? 0);
    const y = py + effY + (app.z ?? 0);
    let sy: number | undefined;
    let sr: number | undefined;
    let sp: number | undefined;
    let nextBaseStepRow = baseStepRow;
    let nextStepRowRaw = stepRowRaw;
    let nextPixelAccum = pixelAccum;
    if (sideY !== undefined) {
      if (top) {
        const stepY = app.step?.[1] ?? 0;
        const pixelY = effY - stepY;
        nextStepRowRaw = sideMapStepRow(ty, stepY);
        nextBaseStepRow = nextStepRowRaw + glideRowDelta;
        nextPixelAccum = pixelAccum + pixelY;
        sy = sideY + effY;
        sr = sideMapOffsetRow(nextBaseStepRow, nextPixelAccum);
        sp = nextStepRowRaw * TILE + nextPixelAccum + rgy;
      } else if (lockedSideY) {
        sy = sideY;
        sr = sideRow;
        sp = sidePhysY;
      } else {
        nextPixelAccum = pixelAccum + effY;
        sy = sideY + effY;
        sr = sideMapOffsetRow(nextBaseStepRow, nextPixelAccum);
        sp = nextStepRowRaw * TILE + nextPixelAccum + rgy;
      }
    }
    const a = ((app.f ?? 0) & 4 ? 1 : alpha) * ((app.a ?? 255) / 255);
    const inherited = (app.f ?? 0) & 2 ? [] : colors;
    const c = app.c ? [app.c, ...inherited] : inherited;
    const b = app.b || blend;
    const inheritedTransform = (app.f ?? 0) & 8 ? undefined : transform;
    const tr = app.tr && inheritedTransform ? compose(app.tr, inheritedTransform) : app.tr ?? inheritedTransform;
    const filters = app.filters?.length
      ? (flattenState.animTime !== null && app.filters.some(f => f.an?.length)
          ? app.filters.map(f => sampleFilter(f, flattenState.animTime!))
          : app.filters)
      : undefined;
    // Reference: filters apply to the main icon plus its maptext and particles.
    // KEEP_TOGETHER adds the underlay/overlay composite. Either way the
    // filtered set renders to one surface before the filters run, and groups
    // nest so an inner filtered composite precedes the outer group's filters.
    const keepTogether = ((app.f ?? 0) & 32) !== 0;
    const hasChildren = (app.o?.length ?? 0) > 0 || (app.u?.length ?? 0) > 0 || !!app.mt || !!app.particles;
    const hasBlendChild = keepTogether && hasChildren && hasNonDefaultBlendChild(app, pl);
    const openGroup = !!filters || (keepTogether && hasChildren && (
      !!tr || hasTransformTrack(app.an) || a < 0.999 || b > 1 || !!app.rt || hasBlendChild
    ));
    const groupStack: readonly number[] = openGroup ? [seq.n++, ...groups] : groups;
    const groupId = groupStack[0];
    const groupAnchorIdx = openGroup ? ops.length : -1;
    if (openGroup) {
      ops.push({ id, ...sprite, dir: d, plane: pl, layer: here.layer, stackSeq: here.stack.seq, sub: 0, seq: groupId,
        tx, ty, px: x, py: y, sideY: sy, sidePhysY: sp, sideRow: sr,
        // KEEP_TOGETHER applies its own color/alpha/transform to the composite;
        // a plain filtered icon keeps per-sprite appearance values.
        alpha: keepTogether ? a : 1, colors: keepTogether ? c : [], blend: b, transform: keepTogether ? tr : undefined,
        abs, mo: 1, screen: !!abs,
        filters, group: groupId, groupAnchor: true, parentGroup: groups[0], target: app.rt });
    }
    const memberAlpha = openGroup && keepTogether ? 1 : a;
    const memberColors = openGroup && keepTogether ? [] : c;
    const memberTransform = openGroup && keepTogether ? undefined : tr;
    // A plain child joins the innermost KEEP_TOGETHER group with reset inherited
    // values; without KEEP_TOGETHER it stays outside the filtered icon group.
    // KEEP_APART escapes only that group; a plane change escapes every group.
    // Detached children inherit the parent normally (RESET_* applies again).
    const passMouseRelay = ((app.f ?? 0) & 1024) !== 0 && !!app.rs;
    // Source-atop in an isolated group cannot add to the silhouette. Let
    // the underlying pixels decide the target. Never mask an independent vi.
    const visualChild = !top && !abs && app.m === undefined && (
      (b === 5 && groups.length > 0) ||
      (pl > plane && (isFloorLight(sprite.state, x - px, y - py) ||
        (b === 2 && ((app.f ?? 0) & LIGHT_RESET) === LIGHT_RESET)))
    );
    const hit: Hit = passMouseRelay
      ? { id: app.vi, opacity: 0, glide: undefined, x, y, icon: sprite.icon, transform: memberTransform, group: groupId }
      : parentHit && app.vi === undefined
        ? (app.m === 0 || visualChild ? { ...parentHit, opacity: 0 } : parentHit)
        : {
            id: app.vi, opacity: app.vi === undefined ? mo : app.vi ? app.m ?? 1 : 0,
            glide: app.gs,
            x, y, icon: sprite.icon, transform: memberTransform, group: groupId,
          };
    const childStack = keepTogether ? groupStack : groups;
    const child = (capp: App) => {
      const planeChange = capp.p !== undefined && capp.p > FLOAT_PLANE && capp.p !== pl;
      const keepApart = ((capp.f ?? 0) & 64) !== 0;
      const detached = keepApart || planeChange;
      // Multi-tile KEEP_TOGETHER structures (e.g. TG tram subfloor with overlays at
      // pixel_y = +32..+128 and no offscreen composite group) sort each tile overlay
      // on its own row rather than locking northern rows to the southwest root row.
      const multiTileOffset = !openGroup && !lockedSideY && Math.abs(capp.y ?? 0) >= TILE;
      const childLockedSideY = !detached && !multiTileOffset && (lockedSideY || keepTogether);
      walk(capp, d, here, pl, x, y, sy, nextBaseStepRow, nextStepRowRaw, nextPixelAccum, sr, sp, childLockedSideY,
        detached ? a : memberAlpha,
        detached ? c : memberColors,
        detached || !keepTogether ? b : 0,
        detached ? tr : memberTransform,
        false,
        planeChange ? [] : keepApart ? childStack.slice(1) : childStack, hit);
    };
    const walkChildren = (list: readonly App[] | undefined) => {
      if (!list || list.length === 0) return;
      if (list.length === 1) {
        child(list[0]);
        return;
      }
      let prevFloat = -Infinity;
      let needsSort = false;
      for (let i = 0; i < list.length; i++) {
        const fl = childFloatLayer(list[i]);
        if (fl !== undefined) {
          if (fl < prevFloat) {
            needsSort = true;
            break;
          }
          prevFloat = fl;
        }
      }
      if (!needsSort) {
        for (let i = 0; i < list.length; i++) child(list[i]);
        return;
      }
      // Sort float-layer siblings stably by ascending layer while preserving absolute-layer slot positions.
      const floatEntries: { idx: number; layer: number }[] = [];
      const isFloat = new Uint8Array(list.length);
      for (let i = 0; i < list.length; i++) {
        const fl = childFloatLayer(list[i]);
        if (fl !== undefined) {
          isFloat[i] = 1;
          floatEntries.push({ idx: i, layer: fl });
        }
      }
      floatEntries.sort((a, b) => (a.layer - b.layer) || (a.idx - b.idx));
      let fi = 0;
      for (let i = 0; i < list.length; i++) {
        child(isFloat[i] ? list[floatEntries[fi++].idx] : list[i]);
      }
    };
    walkChildren(app.u);
    const selfSub = here.stack.nextSub++;
    if (groupAnchorIdx >= 0) ops[groupAnchorIdx].sub = selfSub;
    const opacity = hit?.opacity ?? mo;
    const sprites = sprite.icon || app.rs ? ops : (top || app.vi !== undefined) && opacity === 2 ? hitBoxes : undefined;
    if (isAbsolute) {
      const stackSeq = sprites ? seq.n : seq.n++;
      here.stack.seq = stackSeq;
      for (let i = opsStart; i < ops.length; i++) if (ops[i].stackSeq === -1) ops[i].stackSeq = stackSeq;
      if (hitBoxes) for (let i = hitStart; i < hitBoxes.length; i++) if (hitBoxes[i].stackSeq === -1) hitBoxes[i].stackSeq = stackSeq;
      if (flattenState.maptext) for (let i = mtStart; i < flattenState.maptext.length; i++) if (flattenState.maptext[i].stackSeq === -1) flattenState.maptext[i].stackSeq = stackSeq;
    }
    if (app.mt && flattenState.maptext) {
      const hasIcon = !!(sprite.icon || app.rs);
      // Filters on this appearance cover its maptext; inside KEEP_TOGETHER the
      // maptext is a composite member, and the anchor applies color/alpha/
      // transform. Otherwise the maptext carries its own inherited values.
      flattenState.maptext.push({
        id, tx, ty, abs, px: x, py: y, sideY: sy, sideRow: sr,
        plane: pl, layer: here.layer, stackSeq: here.stack.seq, sub: selfSub, screen: !!abs,
        alpha: openGroup && keepTogether ? 1 : a,
        html: app.mt, w: app.mw ?? 32, h: app.mh ?? 32, mx: app.mx ?? 0, my: app.my ?? 0,
        group: openGroup ? groupId : groups[0],
        colors: openGroup && keepTogether ? undefined : c,
        transform: openGroup && keepTogether ? undefined : tr,
        icon: sprite.icon || undefined,
        afterSeq: hasIcon ? seq.n : undefined,
        beforeSeq: seq.n,
      });
    }
    if (sprites) {
      sprites.push({ id, ...sprite, dir: d, plane: pl, layer: here.layer, stackSeq: here.stack.seq, sub: selfSub, seq: seq.n++, tx, ty, px: x, py: y, sideY: sy, sidePhysY: sp, sideRow: sr,
        alpha: memberAlpha, colors: memberColors, blend: openGroup ? 0 : b, source: app.rs, target: openGroup ? undefined : app.rt, transform: memberTransform,
        abs, mo: opacity, hitId: hit.id,
        ...(hit.glide !== undefined && { glide: hit.glide }),
        ...(hit.id !== undefined && abs && { glideAnchor: [abs[0] + hit.x, abs[1] + hit.y] as [number, number] }),
        hitOrigin: hit === parentHit ? { dx: x - hit.x, dy: y - hit.y, icon: hit.icon, transform: hit.transform, group: hit.group } : undefined,
        screen: !!abs, filters: openGroup ? undefined : filters, group: groupId });
      if (secondaryMap && top && abs) sprites[sprites.length - 1].submapRoot = true;
    }
    if (app.particles && flattenState.particles) {
      // A visual-contents child keeps its own particle-stream identity.
      const base: DrawOp = { id, icon: '', state: '', dir: d, plane: pl, layer: here.layer, stackSeq: here.stack.seq, sub: selfSub, seq: 0,
        tx, ty, px: x, py: y, sideY: sy, sidePhysY: sp, sideRow: sr, alpha: memberAlpha, colors: memberColors, blend: openGroup ? 0 : b,
        transform: memberTransform, abs, mo: 0, screen: !!abs, group: groupId };
      const clip = flattenState.particles(app.oid ?? atom[0], app.particles, base, seq, ops);
      if (secondaryMap) ops.push({ ...base, seq: seq.n++, clip, particleSurface: true });
    }
    walkChildren(app.o);
  };
  const anchorY = atom[9] ?? 0;
  const rgy = !abs && sideMap ? Math.round(glideY) : 0;
  const glideRowDelta = rgy === 0 ? 0 : sideMapGlideRowDelta(rgy);
  const rootSideY = !abs && sideMap ? ty * TILE + anchorY + rgy : undefined;
  walk(atom[5], 2, { layer: baseLayer, stack: { seq: 0, nextSub: 0 } }, atom[11] ?? 0, atom[8] ?? 0, anchorY, rootSideY, ty + glideRowDelta, ty, anchorY, undefined, rootSideY, false, inheritedAlpha, [], 0, undefined, true, []);
}

export function blendMode(blend: number): GlobalCompositeOperation {
  switch (blend) {
    case 2: return 'lighter';
    case 4: return 'multiply';
    case 5: return 'source-atop';
    default: return 'source-over';
  }
}

/** Read only the small atlas cell under the pointer, or use already decoded RGBA. */
const hitCells = new WeakMap<HTMLImageElement, Map<number, ImageData>>();
export function alphaAt(img: HTMLImageElement, x: number, y: number, colors: readonly Color[] = []): number {
  const width = img.naturalWidth, height = img.naturalHeight;
  if (x < 0 || y < 0 || x >= width || y >= height) return 0;
  const raw = rawPixels.get(img);
  const alpha = (data: Uint8Array | Uint8ClampedArray, offset: number) => {
    // RGB-only tints leave alpha unchanged. Other matrices can reveal or hide a pixel.
    if (!colors.some(c => typeof c !== 'string' || !/^#?(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(c))) return data[offset + 3];
    const pixel = new Uint8ClampedArray(data.subarray(offset, offset + 4));
    applyAppearanceColors(pixel, colors);
    return pixel[3];
  };
  if (raw) return alpha(raw.data, (y * width + x) * 4);
  const banded = bandPixelAt(img, x, y);
  if (banded) return alpha(banded, 0);
  const left = x - x % TILE, top = y - y % TILE;
  const key = top * width + left;
  let cells = hitCells.get(img);
  if (!cells) hitCells.set(img, cells = new Map());
  let cell = cells.get(key);
  if (!cell) {
    const canvas = document.createElement('canvas');
    canvas.width = Math.min(TILE, width - left);
    canvas.height = Math.min(TILE, height - top);
    const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
    ctx.drawImage(img, left, top, canvas.width, canvas.height, 0, 0, canvas.width, canvas.height);
    cell = ctx.getImageData(0, 0, canvas.width, canvas.height);
    if (cells.size >= 64) cells.delete(cells.keys().next().value!);
    cells.set(key, cell);
  }
  return alpha(cell.data, ((y - top) * cell.width + x - left) * 4);
}

const tinted = new Map<string, HTMLCanvasElement>();
const tintVersions = new WeakMap<HTMLImageElement, number>();
let nextTintVersion = 0;
let revision = 0;
let frameRevision = 0;
let deferredRev = 0;
const assetRevisions = new Map<string, number>();
const deferredHistory: Array<{ rev: number; path: string }> = [];
export function assetRevision(path?: string): number {
  return path === undefined ? revision : assetRevisions.get(path) ?? 0;
}
export function deferredUploadRevision(): number {
  return deferredRev;
}
export function recentDeferredPaths(sinceRev: number): string[] {
  const out: string[] = [];
  for (let i = deferredHistory.length - 1; i >= 0; i--) {
    const entry = deferredHistory[i];
    if (entry.rev <= sinceRev) break;
    out.push(entry.path);
  }
  return out;
}
export function invalidateSpriteFrame(path: string) {
  const next = Math.max(revision, frameRevision) + 1;
  revision = frameRevision = next;
  assetRevisions.set(path, next);
}
export function invalidateDeferredUpload(path: string) {
  const next = Math.max(revision, frameRevision) + 1;
  frameRevision = next;
  assetRevisions.set(path, next);
  deferredRev++;
  deferredHistory.push({ rev: deferredRev, path });
  if (deferredHistory.length > 512) deferredHistory.splice(0, deferredHistory.length - 256);
}
export type RawPixels = { width: number; height: number; data: Uint8Array };
let rawPixelsRev = 0;
export function rawPixelsRevision(): number { return rawPixelsRev; }
class TrackedRawPixelsMap extends Map<HTMLImageElement, RawPixels | null> {
  override set(key: HTMLImageElement, value: RawPixels | null): this {
    if (this.get(key) !== value) rawPixelsRev++;
    return super.set(key, value);
  }
  override delete(key: HTMLImageElement): boolean {
    const deleted = super.delete(key);
    if (deleted) rawPixelsRev++;
    return deleted;
  }
  override clear(): void {
    if (this.size) rawPixelsRev++;
    super.clear();
  }
}
export const rawPixels: Map<HTMLImageElement, RawPixels | null> = new TrackedRawPixelsMap();
// A station view can use more than 64 MiB across its colored atlases. Keep
// the whole working set so arrival of one atlas does not restart other
// downloads and invalidate all the visible planes again.
const RAW_PIXEL_LIMIT = 128 * 1024 * 1024;
let rawBytes = 0;
const atlasPaths = new WeakMap<HTMLImageElement, string>();
export function requestRawPixels(img: HTMLImageElement) {
  if (rawPixels.has(img)) return;
  rawPixels.set(img, null); // Also marks an in-flight request or a failed decode.
  const path = atlasPaths.get(img);
  let encoded: string;
  if (path) {
    encoded = encodeAtlasPath(path) + resourceQuery(path);
  } else {
    const url = new URL(img.src);
    const prefix = serverPath('/rsc/');
    if (!url.pathname.startsWith(prefix)) return;
    encoded = url.pathname.slice(prefix.length);
  }
  fetch(serverPath(`/rgba/${encoded}`)).then(r => {
    if (!r.ok) throw new Error(`raw pixels: ${r.status}`);
    return r.arrayBuffer();
  }).then(buffer => {
    if (!rawPixels.has(img)) return;
    if (buffer.byteLength < 8 || buffer.byteLength > 16 * 1024 * 1024) return;
    const header = new DataView(buffer, 0, 8);
    const width = header.getUint32(0, true), height = header.getUint32(4, true);
    if (width !== img.naturalWidth || height !== img.naturalHeight || buffer.byteLength !== 8 + width * height * 4) return;
    const data = new Uint8Array(buffer, 8);
    while (rawBytes + data.byteLength > RAW_PIXEL_LIMIT) {
      const oldest = [...rawPixels].find(([, value]) => value !== null);
      if (!oldest) break;
      rawBytes -= oldest[1]!.data.byteLength;
      rawPixels.delete(oldest[0]);
    }
    rawPixels.set(img, { width, height, data });
    rawBytes += data.byteLength;
    // Replace any frame cached while the straight pixels were being fetched.
    tintVersions.delete(img);
    if (path) invalidateSpriteFrame(path);
  }).catch(() => {});
}
export function tint(img: HTMLImageElement, sx: number, sy: number, w: number, h: number, colors: Color[]): HTMLCanvasElement {
  let version = tintVersions.get(img);
  if (!version) tintVersions.set(img, version = ++nextTintVersion);
  const key = `${version}|${sx}|${sy}|${w}|${h}|${cacheKey(colors)}`;
  let c = tinted.get(key);
  if (c) {
    tinted.delete(key);
    tinted.set(key, c);
    return c;
  }
  c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  const g = c.getContext('2d', { willReadFrequently: true })!;
  if (!colors.length) {
    g.drawImage(img, sx, sy, w, h, 0, 0, w, h);
  } else {
    colorFrame(g, img, sx, sy, w, h, colors);
  }
  if (tinted.size >= 4000) tinted.delete(tinted.keys().next().value!);
  tinted.set(key, c);
  return c;
}

function colorFrame(g: CanvasRenderingContext2D, img: HTMLImageElement, sx: number, sy: number, w: number, h: number, colors: Color[]) {
  if (colors.some(Array.isArray)) requestRawPixels(img);
  const raw = rawPixels.get(img);
  let pixels: ImageData;
  if (raw && sx >= 0 && sy >= 0 && sx + w <= raw.width && sy + h <= raw.height) {
    pixels = g.createImageData(w, h);
    for (let y = 0; y < h; y++) {
      const start = ((sy + y) * raw.width + sx) * 4;
      pixels.data.set(raw.data.subarray(start, start + w * 4), y * w * 4);
    }
  } else {
    g.drawImage(img, sx, sy, w, h, 0, 0, w, h);
    pixels = g.getImageData(0, 0, w, h);
  }
  applyAppearanceColors(pixels.data, colors);
  g.putImageData(pixels, 0, 0);
}

export interface StateMeta {
  o: number;
  d: number;
  f: number;
  delays: number[];
  loop?: number;
  rewind?: boolean;
  movement?: boolean;
}

export interface SpritePlayback { start?: number }
export interface SpriteSelection {
  icon: string;
  state: string;
  playback?: SpritePlayback;
  oneShot?: boolean;
}

/** A view can replace an appearance without changing the sprite that is playing. */
export class SpriteTimelines {
  private readonly active = new Map<string, SpritePlayback>();
  private readonly seen = new Set<string>();

  select(id: number, app: App, top: boolean, flick?: SpriteSelection): SpriteSelection {
    const icon = app.i ?? '', state = app.s ?? '';
    let playback: SpritePlayback | undefined;
    const meta = icons.get(icon)?.meta.states;
    const declared = meta?.[state] ?? meta?.[''];
    if (icon && (!meta || (declared && declared.f > 1 && (declared.loop || flick)))) {
      const key = `${id}/${+top}/${icon.length}:${icon}${state}`;
      this.seen.add(key);
      playback = this.active.get(key) ?? {};
      if (flick?.icon === icon && flick.state === state) playback.start = flick.playback?.start;
      this.active.set(key, playback);
    }
    return flick ?? { icon, state, playback };
  }

  finishLayout() {
    for (const key of this.active.keys()) if (!this.seen.has(key)) this.active.delete(key);
    this.seen.clear();
  }
}

export interface IconMeta {
  w: number;
  h: number;
  cols: number;
  states: Record<string, StateMeta>;
}

export interface LoadedIcon {
  img: HTMLImageElement;
  meta: IconMeta;
}

export const TILE = 32;
// DMI frame order of directions.
export const DIR_ORDER = [2, 1, 4, 8, 6, 10, 5, 9];

const encodeAtlasPath = (path: string) => path.split('/').map(encodeURIComponent).join('/');
const MAX_BATCH_QUERY = 7000;

class AssetRequestError extends Error {
  readonly retryAfterMs: number;
  constructor(resource: string, readonly response: Response) {
    super(`${resource}: ${response.status}`);
    const after = response.headers.get('Retry-After');
    this.retryAfterMs = !after ? 0 : /^\d+$/.test(after) ? Number(after) * 1000
      : Math.max(0, Date.parse(after) - Date.now()) || 0;
  }
}

function temporaryAssetStatus(status: number): boolean {
  return status === 408 || status === 429 || (status >= 500 && status !== 501);
}

function batchLoader<T>(
  endpoint: string,
  maxPaths: number,
  unpack: (response: Response, paths: string[], publish: (index: number, value: T | undefined) => void) => Promise<(T | undefined)[] | void>,
  maxInFlight = 3,
) {
  type Entry = { path: string; resolve: (value: T | undefined) => void; reject: (reason: unknown) => void };
  let pending: Entry[] = [];
  let unsupported = false;
  let inFlight = 0;
  const queued: { query: string; entries: Entry[] }[] = [];

  function drain() {
    while (inFlight < maxInFlight && queued.length) {
      const { query, entries } = queued.shift()!;
      if (unsupported) {
        entries.forEach(entry => entry.resolve(undefined));
        continue;
      }
      inFlight++;
      void fetchBatch(query, entries).finally(() => {
        inFlight--;
        drain();
      });
    }
  }

  const fetchBatch = async (query: string, entries: Entry[]) => {
    let response: Response;
    try {
      response = await fetch(serverPath(`/${endpoint}?${query}`), endpoint === 'rsc-batch' ? { headers: { Accept: `${TILE_BATCH_TYPE}, image/webp` } } : undefined);
      if (temporaryAssetStatus(response.status)) throw new AssetRequestError(endpoint, response);
    } catch (error) {
      // Falling back to one URL per atlas during an outage would amplify the burst.
      entries.forEach(({reject}) => reject(error));
      return;
    }
    if ([404, 405, 501].includes(response.status)) unsupported = true;
    let result: (T | undefined)[] = [];
    if (response.ok) {
      try {
        // Streaming readers may resolve complete members before the response ends.
        // Resolving again below leaves those promises intact if the tail is invalid.
        result = await unpack(response, entries.map(entry => entry.path),
          (index, value) => entries[index]?.resolve(value)) ?? [];
      } catch {
        // A proxy without batch support may return an HTML page or an invalid archive.
      }
    }
    entries.forEach(({resolve}, i) => resolve(result[i]));
  };

  function flush() {
    const batch = pending;
    pending = [];
    let query = '';
    let entries: Entry[] = [];
    const send = () => {
      if (entries.length) queued.push({ query, entries });
      query = '';
      entries = [];
    };
    for (const entry of batch) {
      const parameter = `path=${encodeAtlasPath(entry.path)}`;
      if (parameter.length > MAX_BATCH_QUERY) {
        entry.resolve(undefined);
        continue;
      }
      if (entries.length >= maxPaths || query.length + parameter.length + 1 > MAX_BATCH_QUERY) send();
      query += query ? `&${parameter}` : parameter;
      entries.push(entry);
    }
    send();
    drain();
  }

  return (path: string): Promise<T | undefined> => {
    if (unsupported) return Promise.resolve(undefined);
    return new Promise((resolve, reject) => {
      if (!pending.length) queueMicrotask(flush);
      pending.push({path, resolve, reject});
    });
  };
}

const batchMeta = batchLoader<IconMeta>('meta-batch', 256, async (response, paths) => {
  const entries = await response.json() as Record<string, IconMeta>;
  return paths.map(path => Object.hasOwn(entries, path) ? entries[path] : undefined);
});

const batchAtlas = batchLoader<Blob | TileAtlas | typeof TILE_SINGLE>('rsc-batch', 48, (response, paths, publish) =>
  readAtlasBatch(response, paths.length, publish));

const MAX_SINGLE_RETRY_REQUESTS = 4;
const singleRetryQueue: (() => void)[] = [];
let activeSingleRetryRequests = 0;

function retrySingleResource<T>(load: () => Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const start = () => {
      activeSingleRetryRequests++;
      void load().then(resolve, reject).finally(() => {
        activeSingleRetryRequests--;
        singleRetryQueue.shift()?.();
      });
    };
    if (activeSingleRetryRequests < MAX_SINGLE_RETRY_REQUESTS) start();
    else singleRetryQueue.push(start);
  });
}

async function loadIconMeta(path: string, enc: string, batch: boolean, retry: boolean): Promise<IconMeta> {
  if (!retry && hasCachedMeta(path, enc)) {
    const cached = await readCachedMeta<IconMeta>(path, enc);
    if (cached) return cached;
  }
  const meta = batch ? await batchMeta(path) : undefined;
  if (meta) {
    writeCachedMeta(path, enc, meta);
    return meta;
  }
  const single = async () => {
    const response = await fetch(serverPath(`/meta/${enc}`));
    if (!response.ok) throw new AssetRequestError('icon metadata', response);
    const data = await response.json() as IconMeta;
    writeCachedMeta(path, enc, data);
    return data;
  };
  return retry ? retrySingleResource(single) : single();
}

function loadImage(src: string, crossOrigin = false): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    if (crossOrigin) img.crossOrigin = 'anonymous';
    img.onload = () => {
      // Decode compressed PNG/WebP bitmaps on Chromium's background worker pool
      // before publishing the icon, avoiding 16-27ms synchronous main-thread decodes
      // when the first cropped frame is uploaded to WebGL2.
      if (typeof img.decode === 'function') {
        img.decode().then(() => resolve(img), () => resolve(img));
      } else {
        resolve(img);
      }
    };
    img.onerror = reject;
    img.src = src;
  });
}

async function decodeAtlasBlob(blob: Blob): Promise<HTMLImageElement> {
  const url = URL.createObjectURL(blob);
  try { return await loadImage(url); }
  finally { URL.revokeObjectURL(url); }
}

async function loadAtlas(path: string, enc: string, batch: boolean, cdn: boolean, retry: boolean): Promise<HTMLImageElement> {
  if (!retry && !cdn && hasCachedAtlas(path, enc)) {
    const cached = await readCachedAtlas(path, enc);
    if (cached?.kind === 'tile-atlas') {
      try { return await TileAtlas.parse(cached.bytes).image(); } catch { /* re-fetch */ }
    } else if (cached?.kind === 'blob') {
      try { return await decodeAtlasBlob(cached.blob); } catch { /* re-fetch */ }
    }
  }
  const blob = batch ? await batchAtlas(path) : undefined;
  if (blob instanceof TileAtlas) {
    try {
      const img = await blob.image();
      writeCachedAtlas(path, enc, { kind: 'tile-atlas', bytes: blob.wireBytes });
      return img;
    } catch { /* use the original URL */ }
  } else if (blob === TILE_SINGLE) {
    const response = await fetch(serverPath(`/rsc/${enc}`), { headers: { Accept: `${TILE_BATCH_TYPE}, image/webp` } });
    if (!response.ok) throw new AssetRequestError('icon atlas', response);
    if (response.headers.get('Content-Type') === TILE_BATCH_TYPE) {
      let atlas: TileAtlas | undefined;
      try { await readAtlasBatch(response, 1, (_, value) => { if (value instanceof TileAtlas) atlas = value; }); } catch { /* invalid private representation */ }
      if (atlas) {
        try {
          const img = await atlas.image();
          writeCachedAtlas(path, enc, { kind: 'tile-atlas', bytes: atlas.wireBytes });
          return img;
        } catch { /* use the original URL */ }
      }
    } else {
      try {
        const b = await response.blob();
        const img = await decodeAtlasBlob(b);
        writeCachedAtlas(path, enc, { kind: 'blob', blob: b });
        return img;
      } catch { /* use native URL fallback */ }
    }
  } else if (blob) {
    try {
      const img = await decodeAtlasBlob(blob);
      writeCachedAtlas(path, enc, { kind: 'blob', blob });
      return img;
    }
    catch { /* A malformed member or blocked blob URL can use the original URL. */ }
  }
  const url = serverPath(`/rsc/${enc}`);
  if (!retry) return loadImage(url, cdn);
  // An <img> error lacks HTTP status. Check it on retry so a definitive
  // missing file stops and a rate limit can supply Retry-After.
  return retrySingleResource(async () => {
    const response = await fetch(url, { headers: { Accept: 'image/webp, image/png, */*;q=0.8' } });
    if (!response.ok) throw new AssetRequestError('icon atlas', response);
    const image = await response.blob();
    try {
      const img = await decodeAtlasBlob(image);
      writeCachedAtlas(path, enc, { kind: 'blob', blob: image });
      return img;
    }
    catch { return loadImage(url, cdn); }
  });
}

export const icons = new Map<string, LoadedIcon | null>();
const resourceVersions = new Map<string, number>();
let atlasReloadRevision = 0;
export function resourceQuery(path: string): string {
  if (!resourceVersions.size) return '';
  const rev = resourceVersions.get(resourceKey(path));
  return rev === undefined ? '' : `?v=${rev}`;
}

export function invalidateSprites(paths: readonly string[], rev: number) {
  const changed = new Set<string>();
  for (const path of paths.map(resourceKey)) {
    if ((resourceVersions.get(path) ?? -1) >= rev) continue;
    resourceVersions.set(path, rev);
    changed.add(path);
  }
  if (!changed.size) return;
  ++atlasReloadRevision;
  evictCachedAssets(paths.map(encodeAtlasPath));
  for (const path of icons.keys()) {
    if (!changed.has(resourceKey(path))) continue;
    const img = icons.get(path)?.img;
    if (img) {
      rawBytes -= rawPixels.get(img)?.data.byteLength ?? 0;
      rawPixels.delete(img);
      tintVersions.delete(img);
    }
    invalidateSpriteFrame(path);
    icons.delete(path);
    failedIcons.delete(path);
    atlasRetries.delete(path);
  }
}

type AtlasRetry = {
  attempt: number;
  due: number;
  seen: number;
  meta?: IconMeta;
  image?: HTMLImageElement;
  parked?: boolean;
};
let currentSceneRetries: (() => Set<string>) | undefined;
const atlasRetries = new Map<string, AtlasRetry>();
const failedIcons = new Set<string>();
export const failedIcon = (path: string) => failedIcons.has(path);
const MAX_ATLAS_RETRIES = 6;
const MAX_ACTIVE_ATLAS_RETRIES = 48; // One normal atlas batch; individual fallbacks have their own limit.
const RETRY_QUANTUM_MS = 200;
let activeAtlasRetries = 0;
let retryTimer: ReturnType<typeof setTimeout> | undefined;
let retryAlarm = Infinity;

function scheduleAtlasRetries() {
  if (activeAtlasRetries >= MAX_ACTIVE_ATLAS_RETRIES) return;
  let due = Infinity;
  for (const retry of atlasRetries.values()) if (!retry.parked) due = Math.min(due, retry.due);
  if (due >= retryAlarm) return;
  clearTimeout(retryTimer);
  retryAlarm = due;
  retryTimer = setTimeout(retryAtlases, Math.max(0, due - performance.now()));
}

function retryAtlases() {
  retryAlarm = Infinity;
  const now = performance.now();
  const due = [...atlasRetries].filter(([, retry]) => retry.due <= now && !retry.parked);
  const visible = due.length ? currentSceneRetries?.() : undefined;
  if (visible) {
    for (const [path, retry] of due) {
      // World views are authoritative for stationary sprites. A recently
      // used atlas may also belong to a transient effects or UI surface.
      if (!visible.has(path) && now - retry.seen > 1200) retry.parked = true;
    }
  }
  // Prioritize assets in the current world, keeping due order within each group.
  due.sort(([pa, a], [pb, b]) => Number(!!visible?.has(pb)) - Number(!!visible?.has(pa)) || a.due - b.due);
  const ready = due.filter(([, retry]) => !retry.parked);
  for (const [path, retry] of ready.slice(0, MAX_ACTIVE_ATLAS_RETRIES - activeAtlasRetries)) {
    retry.due = Infinity;
    retry.attempt++;
    activeAtlasRetries++;
    void loadIcon(path, retry).finally(() => {
      activeAtlasRetries--;
      scheduleAtlasRetries();
    });
  }
  scheduleAtlasRetries();
}

async function loadIcon(path: string, retry?: AtlasRetry) {
  if (!isPersistentCacheReady()) {
    const init = ensurePersistentCache();
    if (init) await init;
  }
  const query = resourceQuery(path);
  const enc = encodeAtlasPath(path) + query;
  const batch = !query && /\.(?:dmi|png)$/i.test(path);
  const cdn = typeof document !== 'undefined' && !!document.querySelector('meta[name=dmrun-asset-cdn]');
  const [meta, image] = await Promise.allSettled([
    retry?.meta ?? loadIconMeta(path, enc, batch, !!retry),
    retry?.image ?? loadAtlas(path, enc, batch && !cdn, cdn, !!retry),
  ]);
  if (resourceQuery(path) !== query) return;
  if (meta.status === 'fulfilled' && image.status === 'fulfilled') {
    atlasRetries.delete(path);
    atlasPaths.set(image.value, path);
    icons.set(path, { img: image.value, meta: meta.value });
    invalidateSpriteFrame(path);
    return;
  }
  const errors = [meta, image].flatMap(result => result.status === 'rejected' ? [result.reason] : []);
  const permanent = errors.some(error => error instanceof AssetRequestError && !temporaryAssetStatus(error.response.status));
  if (permanent || (retry && retry.attempt >= MAX_ATLAS_RETRIES)) {
    atlasRetries.delete(path);
    failedIcons.add(path);
    console.warn('icon failed', path, errors[0]);
    return;
  }
  const now = performance.now();
  const pending = retry ?? { attempt: 0, due: Infinity, seen: now };
  if (meta.status === 'fulfilled') pending.meta = meta.value;
  if (image.status === 'fulfilled') pending.image = image.value;
  const retryAfter = Math.max(0, ...errors.map(error => error instanceof AssetRequestError ? error.retryAfterMs : 0));
  const backoff = 800 * (2 ** pending.attempt);
  const due = now + Math.max(Math.min(retryAfter, 120000), backoff);
  // Entries in the failed batch should retry together, without one HTTP request
  // each. Round up so Retry-After remains a lower bound.
  pending.due = Math.ceil(due / RETRY_QUANTUM_MS) * RETRY_QUANTUM_MS;
  atlasRetries.set(path, pending);
  scheduleAtlasRetries();
}

export const PARTICLE_DOT = '@dmrun-particle-dot';
export function icon(path: string): LoadedIcon | null {
  if (!path) return null;
  if (icons.has(path)) {
    const pending = atlasRetries.get(path);
    if (pending) {
      pending.seen = performance.now();
      if (pending.parked) {
        pending.parked = false;
        scheduleAtlasRetries();
      }
    }
    return icons.get(path) ?? null;
  }
  icons.set(path, null);
  if (path === PARTICLE_DOT) {
    const img = new Image();
    img.onload = () => { icons.set(path, { img, meta: { w: 1, h: 1, cols: 1, states: { '': { o: 0, d: 1, f: 1, delays: [] } } } }); invalidateSpriteFrame(path); };
    img.src = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1" fill="white"/></svg>')}`;
    return null;
  }
  void loadIcon(path);
  return null;
}

/** The wire appearance tree includes vis_contents alongside overlays and underlays. */
function appearanceIconPaths(appearance: App): readonly string[] {
  const paths = new Set<string>();
  const seen = new WeakSet<App>();
  const add = (path: unknown) => { if (typeof path === 'string' && path) paths.add(path); };
  const walk = (app: App) => {
    if (seen.has(app)) return;
    seen.add(app);
    add(app.i);
    for (const filter of app.filters ?? []) add(filter.icon);
    const particleIcon = app.particles?.icon;
    if (typeof particleIcon === 'string') add(particleIcon);
    else for (const [path, weight] of particleIcon?.choices ?? []) if (weight > 0) add(path);
    for (const track of app.an ?? []) {
      for (const step of track.st) {
        for (const [key, from, to] of step.v) {
          if (key === 'i') { add(from); add(to); }
        }
      }
    }
    app.u?.forEach(walk);
    app.o?.forEach(walk);
  };
  walk(appearance);
  return [...paths];
}

const COLD_SCENE_MS = 2000;
const COLD_SCENE_ICONS = 12;
const waitingForIcon = (path: string) => !icons.get(path) && !failedIcon(path);

/** Start fetching before the first plane draws, and keep the stationary upload
 * burst available through the frame in which the final atlas finishes decoding. */
export class SceneAtlasPrefetch {
  private firstView = true;
  private burstUntil = -Infinity;
  private pending = new Set<string>();
  // Delta rows keep their decoded appearance identity until the wire replaces it.
  private paths = new WeakMap<App, readonly string[]>();
  private ready = new WeakSet<App>();
  private readyRevision = -1;

  private missingIcons(view: ViewMsg): string[] {
    const revision = atlasReloadRevision;
    if (this.readyRevision !== revision) {
      this.readyRevision = revision;
      this.ready = new WeakSet();
    }
    // Fetch icons in visual priority order: HUD + player/eye + inner 7x7 first,
    // mid 13x13 second, outer viewport last so the player sees their immediate
    // surroundings and controls first during initial join.
    const tiers: [Set<string>, Set<string>, Set<string>, Set<string>] = [
      new Set(),
      new Set(),
      new Set(),
      new Set(),
    ];
    const seen = new Set<string>();
    const collect = (app: App, tier: number) => {
      if (this.ready.has(app)) return;
      let paths = this.paths.get(app);
      if (!paths) {
        paths = appearanceIconPaths(app);
        this.paths.set(app, paths);
      }
      let ready = true;
      for (const path of paths) {
        if (!waitingForIcon(path)) continue;
        ready = false;
        if (seen.has(path)) continue;
        seen.add(path);
        tiers[tier].add(path);
      }
      if (ready) this.ready.add(app);
    };
    const eyeId = view.eyeId ?? view.mobId;
    for (const row of view.screen) collect(row[3], 0);
    const cx = view.cx ?? 0, cy = view.cy ?? 0;
    for (const row of view.atoms) {
      if (eyeId !== undefined && row[0] === eyeId) {
        collect(row[5], 0);
        continue;
      }
      const dist = Math.max(Math.abs((row[1] ?? cx) - cx), Math.abs((row[2] ?? cy) - cy));
      collect(row[5], dist <= 3 ? 1 : dist <= 6 ? 2 : 3);
    }
    const ordered: string[] = [];
    for (const bucket of tiers) {
      const sorted = [...bucket].sort();
      for (const path of sorted) ordered.push(path);
    }
    return ordered;
  }

  hasPending(): boolean {
    for (const path of this.pending) if (!waitingForIcon(path)) this.pending.delete(path);
    return this.pending.size > 0;
  }

  update(view: ViewMsg, now: number, walking: boolean, warped = false) {
    currentSceneRetries = () => new Set(this.missingIcons(view));
    const first = this.firstView;
    this.firstView = false;
    const missing = this.missingIcons(view);
    if (walking && !first) {
      this.pending.clear();
      this.burstUntil = -Infinity;
      for (const path of missing) icon(path);
      return;
    }
    if (first || warped || missing.length > COLD_SCENE_ICONS) {
      this.burstUntil = now + COLD_SCENE_MS;
    } else if (now >= this.burstUntil && !this.pending.size) {
      return;
    }
    if (missing.length) this.pending = new Set(missing);
    for (const path of missing) icon(path);
  }

  burstUploads(now: number, walking: boolean): boolean {
    if (walking) {
      this.pending.clear();
      this.burstUntil = -Infinity;
      return false;
    }
    const burst = now < this.burstUntil || this.pending.size > 0;
    for (const path of this.pending) if (!waitingForIcon(path)) this.pending.delete(path);
    return burst;
  }
}

const frameTimings = new WeakMap<StateMeta, { frames: number[]; ends: number[]; duration: number }>();

function frameTiming(st: StateMeta) {
  let timing = frameTimings.get(st);
  if (!timing) {
    const frames = Array.from({ length: st.f }, (_, i) => i);
    if (st.rewind) for (let i = st.f - 2; i > 0; i--) frames.push(i);
    let duration = 0;
    const ends = frames.map(i => duration += (st.delays[i] ?? 1) * 100);
    timing = { frames, ends, duration };
    frameTimings.set(st, timing);
  }
  return timing;
}

export function flickDuration(st: StateMeta): number {
  return frameTiming(st).duration;
}

export function frameIndex(st: StateMeta, dir: number, elapsed: number, oneShot = false, moving = true): number {
  let dirIdx = 0;
  if (st.d > 1) {
    let resolvedDir = dir;
    // BYOND maps diagonal dirs onto cardinals for 4-dir and 2-dir states.
    if (st.d === 4 && (resolvedDir === 5 || resolvedDir === 6 || resolvedDir === 9 || resolvedDir === 10)) {
      resolvedDir = (resolvedDir & 4) ? 4 : 8;
    } else if (st.d === 2 && (resolvedDir === 5 || resolvedDir === 9)) {
      resolvedDir = 1;
    } else if (st.d === 2 && (resolvedDir === 6 || resolvedDir === 10)) {
      resolvedDir = 2;
    }
    dirIdx = Math.max(0, DIR_ORDER.indexOf(resolvedDir));
    if (dirIdx >= st.d) dirIdx = 0;
  }
  let frame = 0;
  if (st.f > 1 && (!st.movement || moving)) {
    const { frames, ends, duration } = frameTiming(st);
    const loops = oneShot ? 1 : st.loop ?? 0;
    if (loops > 0 && elapsed >= duration * loops) {
      frame = st.rewind ? 0 : st.f - 1;
    } else if (duration > 0) {
      const t = Math.max(0, elapsed) % duration;
      let low = 0, high = ends.length - 1;
      while (low < high) {
        const mid = (low + high) >>> 1;
        if (t < ends[mid]) high = mid;
        else low = mid + 1;
      }
      frame = frames[low];
    }
  }
  return st.o + frame * st.d + dirIdx;
}

export function opFrameIndex(st: StateMeta, op: DrawOp, now: number, startPlayback = true, moving = true): number {
  const playback = op.playback;
  if (playback && st.loop) {
    if (startPlayback) playback.start ??= now;
    return frameIndex(st, op.dir, now - (playback.start ?? now), op.oneShot, moving);
  }
  return frameIndex(st, op.dir, now - (playback?.start ?? 0), op.oneShot, moving);
}
