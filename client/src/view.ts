import { compareLayers } from './layer.js';
import { flatten, FLOAT_PLANE, TILE, type DrawOp } from './sprites.js';
import { atomRowMap } from './view-delta.js';
import type { App, Atom, ScreenObj, ViewMsg } from './protocol.js';

/** A slide toward an atom's tile: drawn at `o` pixels (x, y) from it at t0, reaching it after ms.
 * When `curved` is true, evaluates a C1-continuous Cubic Hermite trajectory using `(mx, my)` tangent. */
export interface Glide {
  ox: number;
  oy: number;
  t0: number;
  ms: number;
  mx?: number;
  my?: number;
  curved?: boolean;
  /** One previous linear segment, expressed relative to this target. No linked history. */
  before?: { t0: number; ms: number; ox: number; oy: number; dx: number; dy: number };
}

export function glideAt(g: Glide | undefined, now: number): [number, number] {
  if (!g || g.ms <= 0) return [0, 0];
  // A WS callback may precede the rAF callback but follow its timestamp.
  // Sample the old leg at that timestamp instead of showing the retarget early.
  if (now < g.t0 && g.before) {
    const b = g.before;
    const remaining = Math.max(0, Math.min(1, 1 - (now - b.t0) / b.ms));
    return [b.dx + b.ox * remaining, b.dy + b.oy * remaining];
  }
  const f = (now - g.t0) / g.ms;
  if (f <= 0) return [g.ox, g.oy];
  if (f >= 1) return [0, 0];
  if (g.curved) {
    const inv = 1 - f;
    const inv2 = inv * inv;
    const h00 = inv2 * (1 + 2 * f);
    const h10 = f * inv2;
    return [g.ox * h00 + (g.mx ?? 0) * h10, g.oy * h00 + (g.my ?? 0) * h10];
  }
  return [g.ox * (1 - f), g.oy * (1 - f)];
}

/** Only the strip still inside the moving camera can use the previous view.
 * Rows dropped inside the new rectangle (occluded, deleted, etc.) do not linger. */
export function departingViewEdge(previous: ViewMsg, next: ViewMsg, ox: number, oy: number): Atom[] | null;
export function departingViewEdge(
  previous: ViewMsg,
  next: ViewMsg,
  leftPx: number,
  rightPx: number,
  bottomPx: number,
  topPx: number,
): Atom[] | null;
export function departingViewEdge(
  previous: ViewMsg,
  next: ViewMsg,
  a: number,
  b: number,
  c?: number,
  d?: number,
): Atom[] | null {
  const current = atomRowMap(next.atoms);
  // A z change can look like a short step in x/y. Require a shared turf.
  if (!previous.atoms.some(row => row[3] === 0 && row[7] === undefined && current.has(row[0]))) return null;
  const left = next.cx - next.rx, right = next.cx + next.rx;
  const bottom = next.cy - next.ry, top = next.cy + next.ry;
  const asymmetric = c !== undefined || d !== undefined;
  const leftPx = Math.max(0, a);
  const rightPx = Math.max(0, asymmetric ? b : -a);
  const bottomPx = Math.max(0, asymmetric ? (c ?? 0) : b);
  const topPx = Math.max(0, asymmetric ? (d ?? 0) : -b);
  const oldLeft = left - Math.ceil(leftPx / TILE), oldRight = right + Math.ceil(rightPx / TILE);
  const oldBottom = bottom - Math.ceil(bottomPx / TILE), oldTop = top + Math.ceil(topPx / TILE);
  const revoked = next.edgeForget && new Set(next.edgeForget.map(([x, y]) => `${x},${y}`));
  return previous.atoms.filter(([id, x, y]) =>
    !current.has(id) && !revoked?.has(`${x},${y}`) && (x < left || x > right || y < bottom || y > top)
    && x >= oldLeft && x <= oldRight && y >= oldBottom && y <= oldTop);
}

/** Parse one or more chained signed numeric terms ("+-1", "--1", "-2-1", "-2+0.5", "3").
 * Mirrors `crates/dmrun-client-core/src/screen_loc.rs::parse_signed_sum`. */
function parseSignedSum(input: string, requireLeadingSign: boolean): number | null {
  const len = input.length;
  let i = 0;
  while (i < len && input.charCodeAt(i) <= 32) i++;
  if (i === len) return null;

  let total = 0;
  let termIdx = 0;
  while (i < len) {
    let sign = 1;
    let signCount = 0;
    while (i < len && (input[i] === '+' || input[i] === '-')) {
      if (input[i] === '-') sign = -sign;
      signCount++;
      if (signCount > 2) return null;
      i++;
      while (i < len && input.charCodeAt(i) <= 32) i++;
    }
    if ((termIdx === 0 && requireLeadingSign && signCount === 0) || (termIdx > 0 && signCount === 0)) {
      return null;
    }

    const numStart = i;
    let digits = 0;
    let sawDot = false;
    while (i < len) {
      const ch = input.charCodeAt(i);
      if (ch >= 48 && ch <= 57) {
        digits++;
        i++;
      } else if (ch === 46 && !sawDot) {
        sawDot = true;
        i++;
      } else {
        break;
      }
    }
    if (digits === 0) return null;
    const num = Number(input.slice(numStart, i));
    if (!Number.isFinite(num)) return null;
    total += sign * num;
    termIdx++;

    while (i < len && input.charCodeAt(i) <= 32) i++;
  }
  return termIdx > 0 ? total : null;
}

const SCREEN_KEYWORDS = ['CENTER', 'WEST', 'EAST', 'NORTH', 'SOUTH', 'LEFT', 'RIGHT', 'TOP', 'BOTTOM'] as const;

function startsWithWord(upper: string, words: readonly string[]): boolean {
  return words.some((w) => {
    if (!upper.startsWith(w)) return false;
    const next = upper.charCodeAt(w.length);
    return Number.isNaN(next) || next < 65 || next > 90;
  });
}

function classifyMapPrefix(piece: string): { kind: 'none' } | { kind: 'primary'; rest: string } | { kind: 'secondary' } {
  const colon = piece.indexOf(':');
  if (colon < 0) return { kind: 'none' };
  const p = piece.slice(0, colon).trim();
  const rest = piece.slice(colon + 1).trim();
  if (!p || !rest) return { kind: 'none' };
  if (!/^[a-z_][a-z0-9_.\[\]]*$/i.test(p)) return { kind: 'none' };
  const up = p.toUpperCase();
  if (SCREEN_KEYWORDS.some((kw) => up === kw || (up.startsWith(kw) && /^[+\- ]/.test(up.slice(kw.length))))) {
    return { kind: 'none' };
  }
  if (up === 'MAP' || up.endsWith('.MAP')) return { kind: 'primary', rest };
  return { kind: 'secondary' };
}

/** One coordinate of a screen_loc ("CENTER+-1:16", "NORTH-2-1:20", "WEST", "3:-4") as pixels
 * from the left/bottom edge of a view `tiles` wide. */
export function screenCoord(part: string, tiles: number, horizontal: boolean): number | null {
  const colon = part.indexOf(':');
  let tileExpr: string;
  let px = 0;
  if (colon >= 0) {
    const pxExpr = part.slice(colon + 1);
    if (pxExpr.includes(':')) return null;
    const parsedPx = parseSignedSum(pxExpr, false);
    if (parsedPx === null) return null;
    px = parsedPx;
    tileExpr = part.slice(0, colon).trim();
  } else {
    tileExpr = part.trim();
  }
  if (!tileExpr) return null;

  const upper = tileExpr.toUpperCase();
  let anchor: [number, string] | null = null;
  if (startsWithWord(upper, ['CENTER'])) anchor = [(tiles + 1) / 2, tileExpr.slice(6)];
  else if (horizontal && startsWithWord(upper, ['WEST'])) anchor = [1, tileExpr.slice(4)];
  else if (horizontal && startsWithWord(upper, ['LEFT'])) anchor = [1, tileExpr.slice(4)];
  else if (horizontal && startsWithWord(upper, ['EAST'])) anchor = [tiles, tileExpr.slice(4)];
  else if (horizontal && startsWithWord(upper, ['RIGHT'])) anchor = [tiles, tileExpr.slice(5)];
  else if (!horizontal && startsWithWord(upper, ['SOUTH'])) anchor = [1, tileExpr.slice(5)];
  else if (!horizontal && startsWithWord(upper, ['BOTTOM'])) anchor = [1, tileExpr.slice(6)];
  else if (!horizontal && startsWithWord(upper, ['NORTH'])) anchor = [tiles, tileExpr.slice(5)];
  else if (!horizontal && startsWithWord(upper, ['TOP'])) anchor = [tiles, tileExpr.slice(3)];

  let tile: number;
  if (anchor !== null) {
    const [baseTile, rest] = anchor;
    const restTrimmed = rest.trim();
    if (!restTrimmed) {
      tile = baseTile;
    } else {
      const offset = parseSignedSum(restTrimmed, true);
      if (offset === null) return null;
      tile = baseTile + offset;
    }
  } else {
    const parsed = parseSignedSum(tileExpr, false);
    if (parsed === null) return null;
    tile = parsed;
  }
  const rounded = Math.round((tile - 1) * TILE + px);
  return rounded === 0 ? 0 : rounded;
}

/** Every bottom-left pixel position a screen_loc puts its object at
 * ("x,y", "x1,y1 to x2,y2" fills the range; "map:x,y" targets the main map; other "id:x,y" is skipped). */
export function screenPositions(loc: string, w: number, h: number): [number, number][] {
  const out: [number, number][] = [];
  for (const rawPiece of loc.split(/\s*(?:;|\s{2,})\s*/)) {
    const piece = rawPiece.trim();
    if (!piece) continue;
    const pref = classifyMapPrefix(piece);
    if (pref.kind === 'secondary') continue;
    const effective = pref.kind === 'primary' ? pref.rest : piece;
    const [a, b] = effective.split(/\s+to\s+/i);
    const xy = (p: string) => {
      const trimmed = p.trim();
      if (!trimmed) return null;
      const comma = trimmed.indexOf(',');
      let x: string;
      let y: string;
      if (comma < 0) {
        if (startsWithWord(trimmed.toUpperCase(), ['CENTER'])) [x, y] = [trimmed, 'CENTER'];
        else return null;
      } else {
        x = trimmed.slice(0, comma).trim();
        y = trimmed.slice(comma + 1).trim();
      }
      // BYOND reads the axes from their keywords: "SOUTH:6,CENTER-3" is y, x.
      if (startsWithWord(x.toUpperCase(), ['NORTH', 'SOUTH', 'TOP', 'BOTTOM'])
          || startsWithWord(y.toUpperCase(), ['EAST', 'WEST', 'LEFT', 'RIGHT'])) {
        [x, y] = [y, x];
      }
      const px = screenCoord(x, w, true);
      const py = screenCoord(y, h, false);
      return px === null || py === null ? null : ([px, py] as [number, number]);
    };
    const p1 = xy(a);
    if (!p1) continue;
    const p2 = b ? xy(b) : null;
    if (!p2) {
      out.push(p1);
      continue;
    }
    const MAX_SCREEN_POSITIONS = 4096;
    for (let y = Math.min(p1[1], p2[1]); y <= Math.max(p1[1], p2[1]) && out.length < MAX_SCREEN_POSITIONS; y += TILE) {
      for (let x = Math.min(p1[0], p2[0]); x <= Math.max(p1[0], p2[0]) && out.length < MAX_SCREEN_POSITIONS; x += TILE) out.push([x, y]);
    }
  }
  return out;
}

/** Sprites of screen objects on secondary maps ("id:x,y" screen_locs), by
 * lowercased map id. Secondary maps are drawn without the plane pipeline, but
 * a plane is only drawn if it reaches the screen: a plane master that renders
 * to a `*` target shows only through plain relays (render_source objects) on
 * planes that are themselves shown; lighting-only planes (tg's emissive) stay hidden. */
export function subMapOps(screen: ScreenObj[], append = flatten): Map<string, DrawOp[]> {
  type MapParts = { objs: ScreenObj[]; targets: Map<number, string>; relays: { source: string; plane: number }[] };
  const maps = new Map<string, MapParts>();
  for (const obj of screen) {
    // tg's map ids carry refs: "character_preview_[0x2001234]:1,1".
    const m = /^([a-z_][^:,\s]*):(.*)$/i.exec(obj[1].trim());
    if (!m || /^(CENTER|WEST|EAST|NORTH|SOUTH|LEFT|RIGHT|TOP|BOTTOM)([+-]|$)/i.test(m[1])) continue;
    const id = m[1].toLowerCase();
    const parts: MapParts = maps.get(id) ?? { objs: [], targets: new Map(), relays: [] };
    maps.set(id, parts);
    const app = obj[3];
    if ((app.f ?? 0) & 128) { parts.targets.set(app.p ?? 0, app.rt ?? ''); continue; }
    if (app.rs) {
      // Only plain relays carry a plane's content to the screen; colored or
      // blended ones are lighting effects (emissives, bloom, masks).
      if ((app.b ?? 0) <= 1 && !app.c) parts.relays.push({ source: app.rs, plane: app.p ?? 0 });
      continue;
    }
    parts.objs.push([obj[0], m[2], obj[2], app] as ScreenObj);
  }
  const out = new Map<string, DrawOp[]>();
  for (const [id, { objs, targets, relays }] of maps) {
    const shown = new Map<number, boolean>();
    const visible = (plane: number): boolean => {
      const known = shown.get(plane);
      if (known !== undefined) return known;
      const target = targets.get(plane);
      if (target === undefined || !target.startsWith('*')) return true;
      shown.set(plane, false);
      const result = relays.some((r) => r.source === target && visible(r.plane));
      shown.set(plane, result);
      return result;
    };
    const ops: DrawOp[] = [];
    const seq = { n: 0 };
    for (const [oid, loc, name, app] of objs) {
      // A top-level FLOAT_PLANE is the lowest plane (Nova's preview background).
      const top = app.p === undefined || app.p <= FLOAT_PLANE ? { ...app, p: FLOAT_PLANE + 1 } : app;
      for (const pos of screenPositions(loc, 15, 15)) append([oid, 0, 0, 3, name, top], ops, seq, pos, ops, true);
    }
    const kept = ops.filter((op) => !op.source && !op.target?.startsWith('*') && visible(op.plane));
    // Preserve camera grids, including a single screen_loc range. Only an
    // isolated screen atom can define the canvas with its actual DMI size.
    const first = kept[0];
    if (kept.some(op => op.id !== first.id || op.abs?.[0] !== first.abs?.[0] || op.abs?.[1] !== first.abs?.[1])) {
      for (const op of kept) delete op.submapRoot;
    }
    kept.sort((a, b) => a.plane - b.plane || compareLayers(a.layer, b.layer, a.screen, b.screen) || ((a.stackSeq ?? 0) - (b.stackSeq ?? 0)) || a.sub - b.sub || a.seq - b.seq);
    out.set(id, kept);
  }
  return out;
}

export type PlaneHitMode = 'transparent' | 'opaque-box-only' | 'clickable';

export function isSecondaryMapScreenLoc(loc: string): boolean {
  const piece = loc.trim();
  if (!piece) return false;
  return classifyMapPrefix(piece).kind === 'secondary';
}

/**
 * Determine clickability of each plane in the current view, matching BYOND and
 * native-client (`compute_plane_hit_modes`):
 * - `transparent`: plane master has `mouse_opacity == 0`, OR renders to a `*`
 *   offscreen `render_target` with no non-`m===0` `render_source` relay chain
 *   reaching a directly displayed clickable plane (covers TG/Nova lighting,
 *   emissive, and mask planes).
 * - `opaque-box-only`: reaches viewport with `mouse_opacity > 0`, but effective
 *   alpha is `<= 0` along every reachable path (only `mouse_opacity == 2` hits).
 * - `clickable`: no plane master, or directly displayed / relayed to display
 *   with `mouse_opacity > 0` and `alpha > 0`.
 */
export function computePlaneHitModes(
  masters: ReadonlyMap<number, App>,
  screen: readonly ScreenObj[] | undefined,
  atoms: readonly Atom[],
): Map<number, PlaneHitMode> {
  const relays = new Map<string, { plane: number; mo: number; alpha: number }[]>();
  const addRelay = (rs: string, plane: number, mo: number, alpha: number) => {
    let list = relays.get(rs);
    if (!list) {
      list = [];
      relays.set(rs, list);
    }
    list.push({ plane, mo, alpha });
  };
  for (const scr of screen ?? []) {
    if (isSecondaryMapScreenLoc(scr[1])) continue;
    const app = scr[3];
    if (((app.f ?? 0) & 128) !== 0) continue;
    if (app.rs) addRelay(app.rs, app.p ?? 40, app.m ?? 1, app.a ?? 255);
  }
  for (const atom of atoms) {
    const app = atom[5];
    if (app.rs) {
      const plane = app.p !== undefined && app.p > FLOAT_PLANE ? app.p : (atom[11] ?? 0);
      const mo = app.m === 0 ? 0 : (atom[10] ?? app.m ?? 1);
      addRelay(app.rs, plane, mo, app.a ?? 255);
    }
  }
  const rank = (m: PlaneHitMode): number => (m === 'clickable' ? 2 : m === 'opaque-box-only' ? 1 : 0);
  const memo = new Map<number, PlaneHitMode>();
  const visiting = new Set<number>();
  const resolvePlane = (plane: number): PlaneHitMode => {
    const known = memo.get(plane);
    if (known !== undefined) return known;
    const pm = masters.get(plane);
    if (!pm) return 'clickable';
    if ((pm.m ?? 1) === 0) {
      memo.set(plane, 'transparent');
      return 'transparent';
    }
    if (visiting.has(plane)) return 'transparent';
    visiting.add(plane);
    const ownMode: PlaneHitMode = (pm.a ?? 255) <= 0 ? 'opaque-box-only' : 'clickable';
    let result: PlaneHitMode;
    if (pm.rt?.startsWith('*')) {
      let best: PlaneHitMode = 'transparent';
      for (const relay of relays.get(pm.rt) ?? []) {
        if (relay.mo === 0) continue;
        const dstMode = resolvePlane(relay.plane);
        if (dstMode === 'transparent') continue;
        const pathMode: PlaneHitMode =
          ownMode === 'opaque-box-only' || dstMode === 'opaque-box-only' || relay.alpha <= 0
            ? 'opaque-box-only'
            : 'clickable';
        if (rank(pathMode) > rank(best)) best = pathMode;
        if (best === 'clickable') break;
      }
      result = best;
    } else {
      result = ownMode;
    }
    visiting.delete(plane);
    memo.set(plane, result);
    return result;
  };
  for (const plane of masters.keys()) resolvePlane(plane);
  return memo;
}

/** Fit to the screen_loc grid, an isolated root canvas or a fixed emitter surface.
 * Child offsets and oversized overlay overhang never determine the viewport. */
export function subMapFitBox(op: DrawOp, w = 0, h = 0, tile = TILE): [number, number, number, number] | null {
  if (op.groupAnchor || (op.clip && !op.particleSurface)) return null;
  if (op.clip) {
    const place = op.clip;
    if (!(place.w > 0 && place.h > 0)) return null;
    return [(place.abs?.[0] ?? 0) + place.px, (place.abs?.[1] ?? 0) + place.py, place.w, place.h];
  }
  if (!(w > 0 && h > 0)) return null;
  if (op.abs) {
    // A 64/96 px root may carry a 32 px actor centered at +16/+32.
    // Keep a fixed bottom-left origin regardless of child transforms,
    // offsets, filters or animations. Offset machinery still fits its tile.
    if (op.submapRoot && !op.px && !op.py) {
      return [op.abs[0], op.abs[1], Math.max(tile, w), Math.max(tile, h)];
    }
    return [op.abs[0], op.abs[1], tile, tile];
  }
  if (Number.isFinite(op.tx) && Number.isFinite(op.ty) && (op.tx !== 0 || op.ty !== 0)) {
    return [op.tx * tile, op.ty * tile, tile, tile];
  }
  return [op.px, op.py, w, h];
}
