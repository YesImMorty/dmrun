// animate() playback. The server sends each object's running timelines with
// its appearance (`an`): tracks of steps, each step moving some appearance
// keys from a value to another over `t` deciseconds with an easing curve.
// Times are world.time; the client follows the server clock ('clock' messages).

import type { App, AppearanceFilter } from './protocol.js';
import { compose, type Transform } from './transform.js';

export interface AnimStep { t: number; e: number; f?: number; v: [key: string, from: unknown, to: unknown][] }
export interface AnimTrack { s: number; l: number; st: AnimStep[]; parallel?: boolean; mode?: 'base' | 'parallel' | 'replace' }
export interface AnimSlice { start: number; phase: number; duration: number; loops: number }

// Older DMRun servers could publish explicit DM loop=0 unchanged.
const loopCount = (loops: number) => loops === 0 ? 1 : loops;

/** BYOND's easing curves (from the DM reference's own implementation). */
export function easing(t: number, ease: number, doubled = false): number {
  let _in = ease & 64, _out = ease & 128;
  ease &= 63;
  t = Math.max(0, Math.min(1, t));
  if (!ease) return t;
  if (!_in && !_out) {
    if (ease === 4 || ease === 5 || ease === 8) _out = 128; // bounce, elastic, jump
    else { _in = 64; _out = 128; }
  }
  if (_in && _out) {
    if (ease === 8) return t <= 0.5 ? 0 : 1;
    return ((t <= 0.5) ? easing(t * 2, ease | 64, true) : easing(t * 2 - 1, ease | 128, true) + 1) / 2;
  }
  if (_in) return 1 - easing(1 - t, ease | 128, doubled);
  let b: number;
  switch (ease) {
    case 1: return Math.sin(t * Math.PI / 2);
    case 2: t = 1 - t; return Math.sqrt(1 - t * t);
    case 3: t = 1 - t; return 1 - t * t * t;
    case 4:
      b = t * 2.75;
      if (b < 1) return b * b;
      if (b < 2) { b -= 1.5; return b * b + 0.75; }
      if (b < 2.5) { b -= 2.25; return b * b + 0.9375; }
      b -= 2.625; return b * b + 0.984375;
    case 5: return 1 - Math.pow(2, -10 * t) * Math.cos(t * Math.PI / 0.15);
    case 6: b = doubled ? 2.59491 : 1.70158; t = 1 - t; return 1 - t * t * ((b + 1) * t - b);
    case 7: t = 1 - t; return 1 - t * t;
    case 8: return t < 1 ? 0 : 1;
    default: return t;
  }
}

function hex(c: unknown): [number, number, number, number] | null {
  if (typeof c !== 'string' || c[0] !== '#') return null;
  const h = c.slice(1);
  const full = h.length <= 4 ? [...h].map((x) => x + x).join('') : h;
  const n = (i: number) => parseInt(full.slice(i, i + 2), 16);
  return [n(0), n(2), n(4), full.length >= 8 ? n(6) : 255];
}

const discrete = new Set(['d', 'i', 's', 'mt']);
const interpolate = (a: number, b: number, f: number) => a + (b - a) * f;

function transformLerp(a: Transform, b: Transform, f: number): Transform {
  // Polar rotation for nonsingular, orientation-preserving matrices. Strip
  // each rotation, interpolate the remaining linear map, and put the rotation back.
  const angle = (m: Transform) => Math.atan2(m[3] - m[1], m[0] + m[4]);
  const rotation = (x: number): Transform => [Math.cos(x), -Math.sin(x), 0, Math.sin(x), Math.cos(x), 0];
  const aa = angle(a), ba = angle(b);
  const diff = Math.atan2(Math.sin(ba - aa), Math.cos(ba - aa));
  const aa0 = compose(a, rotation(-aa)), ba0 = compose(b, rotation(-ba));
  const result = compose(aa0.map((v, i) => interpolate(v, ba0[i], f)) as Transform, rotation(aa + diff * f));
  result[2] = interpolate(a[2], b[2], f);
  result[5] = interpolate(a[5], b[5], f);
  return result;
}

function lerp(key: string, from: unknown, to: unknown, f: number, flags = 2): unknown {
  if (typeof from === 'number' && typeof to === 'number') return from + (to - from) * f;
  if (Array.isArray(from) && Array.isArray(to) && from.length === to.length) {
    if (key === 'tr' && !(flags & 2) &&
        [from, to].every(m => m.length === 6 && m[0] * m[4] - m[1] * m[3] > 1e-10)) {
      return transformLerp(from as Transform, to as Transform, f);
    }
    return from.map((a, i) => (a as number) + ((to[i] as number) - (a as number)) * f);
  }
  if (key === 'c') {
    const a = hex(from ?? '#ffffff'), b = hex(to ?? '#ffffff');
    if (a && b) {
      const c = a.map((x, i) => Math.max(0, Math.min(255, Math.round(x + (b[i] - x) * f))));
      return '#' + c.slice(0, 3).map((x) => x.toString(16).padStart(2, '0')).join('') + (c[3] < 255 ? c[3].toString(16).padStart(2, '0') : '');
    }
  }
  return f < 1 ? from : to;
}

function relative(key: string, base: unknown, from: unknown, to: unknown): unknown {
  if (typeof base === 'number' && typeof from === 'number' && typeof to === 'number') {
    return base + (to - from);
  }
  if (key === 'tr' && Array.isArray(base) && Array.isArray(from) && Array.isArray(to)) {
    const [a, b, c, d, e, f] = from as Transform;
    const det = a * e - b * d;
    if (Math.abs(det) > 1e-10) {
      const inverse: Transform = [e / det, -b / det, (b * f - e * c) / det, -d / det, a / det, (d * c - a * f) / det];
      return compose(base as Transform, compose(inverse, to as Transform));
    }
  }
  if (key === 'c') {
    const c = hex(base), a = hex(from), b = hex(to);
    if (c && a && b) {
      return '#' + c.slice(0, 3).map((n, i) => Math.max(0, Math.min(255,
        Math.round(a[i] ? n * b[i] / a[i] : n + b[i]))).toString(16).padStart(2, '0')).join('');
    }
  }
  return to;
}

function sampleNative(tracks: AnimTrack[], wt: number): Record<string, unknown> {
  const replaced = new Map<number, Record<string, unknown>>();
  function through(time: number, count: number): Record<string, unknown> {
    let out: Record<string, unknown> = {};
    for (let n = 0; n < count; n++) {
      const track = tracks[n];
      if (track.mode !== 'base' && time < track.s) continue;
      if (track.mode === 'replace') {
        let atStart = replaced.get(n);
        if (atStart === undefined) {
          atStart = through(track.s, n);
          replaced.set(n, atStart);
        }
        out = { ...atStart };
      }
      const duration = track.st.reduce((sum, step) => sum + step.t, 0);
      const elapsed = time - track.s;
      const loops = loopCount(track.l);
      const end = loops > 0 && elapsed >= loops * duration;
      const at = end ? duration : elapsed >= duration && duration > 0 ? elapsed % duration : elapsed;
      const first: Record<string, unknown> = {};
      const values: Record<string, unknown> = {};
      let start = 0;
      for (const step of track.st) {
        const started = at >= start;
        const f = step.t === 0 ? 1 : easing((at - start) / step.t, step.e);
        for (const [key, original, to] of step.v) {
          const unseen = !(key in first);
          const from = unseen && track.mode === 'replace' && key in out ? out[key] : original;
          if (unseen) first[key] = from;
          if (started) values[key] = discrete.has(key) || at >= start + step.t ? to : lerp(key, from, to, f, step.f ?? 0);
          else if (unseen) values[key] = from;
        }
        start += step.t;
      }
      for (const [key, value] of Object.entries(values)) {
        out[key] = track.mode === 'parallel' && !discrete.has(key)
          ? relative(key, out[key] ?? first[key], first[key], value) : value;
      }
    }
    return out;
  }
  return through(wt, tracks.length);
}

/** The animated keys' values at world time `wt`, or null when nothing runs. */
export function sample(tracks: AnimTrack[], wt: number, slice?: AnimSlice, app?: App): Record<string, unknown> | null {
  if (tracks[0]?.mode) {
    if (slice && slice.duration > 0) {
      const elapsed = Math.max(0, wt - slice.start);
      const loops = loopCount(slice.loops);
      const phase = loops > 0 && elapsed >= slice.duration * loops
        ? slice.duration : elapsed % slice.duration;
      wt = slice.phase + phase;
    }
    return sampleNative(tracks, wt);
  }
  let out: Record<string, unknown> | null = null;
  // A tile step can rebase pixel offsets between parallel calls to animate().
  // The row already contains the final offsets. Subtract each unfinished
  // displacement from that common endpoint, including the base track's.
  const additive = app && tracks.some(track => track.parallel);
  const remaining = additive ? new Map<string, number>() : undefined;
  const parallelKeys = additive ? new Set<'x' | 'y' | 'w' | 'z'>() : undefined;
  for (const tr of tracks) {
    const total = tr.st.reduce((n, s) => n + s.t, 0);
    const rawEl = wt - tr.s;
    let el = rawEl;
    const loops = loopCount(tr.l);
    const finished = loops > 0 && el >= total * loops;
    if (finished && !(parallelKeys && tr.parallel)) continue;
    const beforeStart = rawEl < 0;
    if (el < 0) el = 0;
    if (el >= total && total > 0) el %= total;
    const values: Record<string, unknown> = {};
    let at = 0;
    for (const st of tr.st) {
      const f = beforeStart ? 0 : (st.t > 0 ? (el - at) / st.t : (el >= at ? 1 : 0));
      for (const [k, from, to] of st.v) {
        if (f >= 1) values[k] = to;
        else if (f > 0) values[k] = lerp(k, from, to, easing(f, st.e), st.f ?? 0);
        else if (!(k in values)) values[k] = from;
      }
      at += st.t;
    }
    if (remaining && parallelKeys) {
      const ends = new Map<string, number>();
      for (const step of tr.st) for (const [key, , end] of step.v) {
        if ((key === 'x' || key === 'y' || key === 'w' || key === 'z') && typeof end === 'number') {
          ends.set(key, end);
          if (tr.parallel) parallelKeys.add(key);
        }
      }
      if (finished) continue;
      for (const [key, end] of ends) {
        const current = values[key];
        if (typeof current === 'number') remaining.set(key, (remaining.get(key) ?? 0) + current - end);
      }
    }
    if (beforeStart && out) {
      for (const [k, v] of Object.entries(values)) {
        if (!(k in out)) out[k] = v;
      }
    } else {
      out = { ...(out ?? {}), ...values };
    }
  }
  if (out && app && remaining && parallelKeys) for (const key of parallelKeys) out[key] = (app[key] ?? 0) + (remaining.get(key) ?? 0);
  return out;
}

/** When the last of these tracks ends (Infinity if one loops forever). */
export function endTime(tracks: AnimTrack[], slice?: AnimSlice): number {
  if (slice) {
    const loops = loopCount(slice.loops);
    return loops > 0 ? slice.start + slice.duration * loops : Infinity;
  }
  if (tracks[0]?.mode) {
    // Only the most recent replacement and its following parallel tracks
    // keep running after the replacement starts.
    let replacement = 0;
    for (let i = 1; i < tracks.length; i++) if (tracks[i].mode === 'replace') replacement = i;
    if (replacement > 0) tracks = tracks.slice(replacement);
  }
  let end = -Infinity;
  for (const tr of tracks) {
    const total = tr.st.reduce((n, s) => n + s.t, 0);
    const loops = loopCount(tr.l);
    end = Math.max(end, loops > 0 ? tr.s + total * loops : Infinity);
  }
  return end;
}

export function appearanceEnd(app: App): number {
  let end = app.an ? endTime(app.an, app.as) : -Infinity;
  for (const filter of app.filters ?? []) {
    if (filter.an?.length) end = Math.max(end, endTime(filter.an));
  }
  for (const child of app.o ?? []) end = Math.max(end, appearanceEnd(child));
  for (const child of app.u ?? []) end = Math.max(end, appearanceEnd(child));
  return end;
}

/** Effective root alpha in `[0, 1]` for an appearance at world time `time` (or final value when null). */
export function appEffectiveAlpha(app: App, time: number | null): number {
  let a = app.a ?? 255;
  if (time !== null && app.an?.length) {
    const values = sample(app.an, time, app.as, app);
    if (values && typeof values.a === 'number') a = values.a;
  }
  return Math.max(0, Math.min(255, a)) / 255;
}

/** When any root `alpha` animation track on `app` finishes (`-Infinity` if none). */
export function appAlphaAnimationEnd(app: App): number {
  if (!app.an?.length) return -Infinity;
  const alphaTracks = app.an.filter(track =>
    track.st.some(step => step.v.some(([key]) => key === 'a')),
  );
  if (!alphaTracks.length) return -Infinity;
  return app.an[0]?.mode ? endTime(app.an, app.as) : endTime(alphaTracks, app.as);
}

/** Sample active `animate(filter, ...)` tracks for one appearance filter at `wt` (deciseconds). */
export function sampleFilter(filter: AppearanceFilter, wt: number): AppearanceFilter {
  if (!filter.an?.length) return filter;
  const values = sample(filter.an, wt);
  if (!values) return filter;
  const out: AppearanceFilter = { ...filter };
  if (typeof values.x === 'number') out.x = values.x;
  if (typeof values.y === 'number') out.y = values.y;
  if (typeof values.size === 'number') out.size = values.size;
  if (typeof values.offset === 'number') out.offset = values.offset;
  if (typeof values.radius === 'number') out.radius = values.radius;
  if (typeof values.falloff === 'number') out.falloff = values.falloff;
  if (typeof values.factor === 'number') out.factor = values.factor;
  if (typeof values.density === 'number') out.density = values.density;
  if (typeof values.repeat === 'number') out.repeat = values.repeat;
  if (values.threshold !== undefined) out.threshold = values.threshold as AppearanceFilter['threshold'];
  if (values.c !== undefined) out.color = values.c as AppearanceFilter['color'];
  if (Array.isArray(values.tr) && values.tr.length === 6) out.transform = values.tr as Transform;
  if (typeof values.a === 'number') {
    const aByte = Math.max(0, Math.min(255, Math.round(values.a)));
    out.alpha = aByte;
    if (out.type === 'outline' || out.type === 'drop_shadow') {
      const base = hex(typeof out.color === 'string' ? out.color : '#000000') ?? [0, 0, 0, 255];
      out.color = '#'
        + base[0].toString(16).padStart(2, '0')
        + base[1].toString(16).padStart(2, '0')
        + base[2].toString(16).padStart(2, '0')
        + aByte.toString(16).padStart(2, '0');
    }
  }
  return out;
}

/** Numeric tracks keep the same draw, hit, and layer slots throughout their lifetime. */
export function animatesOnly(tracks: readonly AnimTrack[] | undefined, keys: readonly string[]): boolean {
  return !tracks || tracks.every(track => track.st.every(step => step.v.every(([key]) => keys.includes(key))));
}
