import { TILE } from './sprites.js';
import { glideAt, type Glide } from './view.js';

export const MAX_STEP_INTERVAL_MS = 1000;

export interface StepGlide extends Glide {
  dx: number;
  dy: number;
  interval: number;
  avgStepPx?: number;
  authorityTime?: number;
  authorityInterval?: number;
  phaseMin?: number;
  phaseMax?: number;
  cadenceMs?: number;
  /** True when originated solely from within-tile `pixel_x`/`pixel_y` changes (not tile/step motion). */
  pixelOnly?: boolean;
}

export const MAX_THROW_GLIDE_TILES = 8;

/** Smoothly glide a thrown atom across multiple tiles when DM `glide_size > 0`. */
export function throwGlide(
  previous: StepGlide | undefined,
  dx: number,
  dy: number,
  tileMs: number,
  tickMs: number,
  now: number,
  authorityTime?: number,
): StepGlide {
  const maxSpan = MAX_THROW_GLIDE_TILES * TILE;
  const elapsed = previous ? Math.max(0, now - previous.t0) : Infinity;
  const remaining = previous ? Math.max(0, 1 - elapsed / previous.ms) : 0;
  const clamp = (v: number) => Math.max(-maxSpan, Math.min(maxSpan, v));
  const ox = clamp(dx * TILE + (previous?.ox ?? 0) * remaining);
  const oy = clamp(dy * TILE + (previous?.oy ?? 0) * remaining);
  const dist = Math.max(Math.abs(ox), Math.abs(oy)) / TILE;
  const ms = Math.max(tickMs * 0.85, Math.min(tickMs * 2.5, dist * tileMs));
  return { ox, oy, ms, t0: now, dx, dy, interval: ms, authorityTime };
}

/** Retarget an adjacent step without predicting motion beyond its confirmed position.
 * dx and dy are in tile units, including fractional steps authored by DM. */
export function stepGlide(previous: StepGlide | undefined, dx: number, dy: number,
  tileMs: number, tickMs: number, now: number, authorityTime?: number): StepGlide {
  const distance = Math.max(Math.abs(dx), Math.abs(dy)) * TILE;
  const base = Math.min(MAX_STEP_INTERVAL_MS, Math.max(distance < TILE ? tickMs : 1, tileMs * distance / TILE));
  const elapsed = previous ? Math.max(0, now - previous.t0) : Infinity;
  const remaining = previous ? Math.max(0, 1 - elapsed / previous.ms) : 0;
  // A burst after a suspended tab must not accumulate tiles of visual lag.
  const offset = (delta: number, prior: number) => Math.max(-1.5 * TILE, Math.min(1.5 * TILE, delta * TILE + prior * remaining));
  // Integer pixel steps can alternate 8/9 on one diagonal axis without a
  // turn. Only a change of heading should discard the old residual.
  const sameHeading = !!previous && Math.sign(previous.dx) === Math.sign(dx) && Math.sign(previous.dy) === Math.sign(dy);
  const turned = authorityTime !== undefined && previous && !sameHeading && previous.dx * dy !== previous.dy * dx;
  // Do not interpolate a diagonal shortcut across two confirmed legs of a turn.
  // The previous authoritative position is the starting point of the new leg.
  const ox = offset(dx, turned ? 0 : previous?.ox ?? 0);
  const oy = offset(dy, turned ? 0 : previous?.oy ?? 0);
  const priorDist = turned ? 0 : Math.max(Math.abs(previous?.ox ?? 0), Math.abs(previous?.oy ?? 0)) * remaining;
  const totalDist = Math.max(Math.abs(ox), Math.abs(oy));
  const nominalSpeed = TILE / Math.max(1, tileMs);
  const prevDist = previous ? Math.max(Math.abs(previous.dx), Math.abs(previous.dy)) * TILE : 0;
  const sameDirection = sameHeading
    && prevDist > 0 && Math.abs(distance - prevDist) <= Math.max(2.5, prevDist * 0.35);
  const avgStepPx = sameDirection && previous?.avgStepPx !== undefined ? previous.avgStepPx * 0.8 + distance * 0.2 : distance;
  const continuous = sameDirection && Math.abs(elapsed - base) <= Math.min(base * .65, tickMs * 1.5);
  // Keep only the immediately preceding leg. The callback can be several
  // milliseconds newer than the display timestamp, especially after decoding.
  const before = previous && !previous.curved && sameDirection && previous.ms > 0 && elapsed < previous.ms + tickMs
    ? { t0: previous.t0, ms: previous.ms, ox: previous.ox, oy: previous.oy,
      dx: ox - previous.ox * remaining, dy: oy - previous.oy * remaining }
    : undefined;
  // Server steps land on ticks. Cover the next tick boundary even on the
  // first fractional-tick step, then hold a constant linear velocity so
  // arrival jitter never causes speed-up / slow-down micro-jitter.
  const cushion = Math.min(tickMs, base / 3);
  const tickBoundary = Math.ceil(base / tickMs - 1e-6) * tickMs;
  // For multi-tick full-tile walking steps, keep the second-step jitter reserve
  // aligned with the steady-state 0.25-tick reserve so step 2 does not slow down
  // by 33% and cause a speed surge on step 3.
  const firstReserve = distance >= TILE && base >= tickMs * 2 ? Math.min(cushion, tickMs * 0.25) : cushion;
  const paced = priorDist < 0.5 ? base + firstReserve : Math.min(base + cushion, totalDist / nominalSpeed);
  const delta = authorityTime !== undefined && previous?.authorityTime !== undefined && sameDirection
    ? authorityTime - previous.authorityTime : undefined;
  const authorityInterval = delta !== undefined && delta >= tickMs - 1 && delta <= MAX_STEP_INTERVAL_MS
    ? delta : undefined;
  let phaseMin: number | undefined, phaseMax: number | undefined;
  let early = 0;
  if (authorityInterval !== undefined && authorityTime !== undefined && previous?.authorityTime !== undefined) {
    const phase = now - authorityTime;
    const last = previous.t0 - previous.authorityTime;
    const shift = Math.abs(phase - last) > 2 * tickMs;
    const decay = tickMs / 32;
    phaseMin = Math.min(phase, (shift ? phase : previous.phaseMin ?? last) + decay);
    phaseMax = Math.max(phase, (shift ? phase : previous.phaseMax ?? last) - decay);
    early = phaseMax - phase;
  }
  // Trust two compatible server intervals. Arrival jitter only changes the
  // room allowed for carrying residual distance, never the learned velocity.
  const prior = previous?.authorityInterval;
  let interval = base;
  let ms = continuous ? paced : Math.min(base + cushion, tickBoundary * totalDist / Math.max(1, distance));
  let learned = authorityInterval;
  if (authorityInterval !== undefined && prior !== undefined &&
      Math.abs(authorityInterval - prior) <= Math.max(1, Math.min(tickMs, Math.max(authorityInterval, prior) * 0.35))) {
    interval = learned = prior + (authorityInterval - prior) * 0.5;
    const confirmedSpeed = avgStepPx / interval;
    // Whole tiles have no pixel-stride rounding. Even a small persistent
    // speed mismatch drains the reserve and causes a stop every few steps.
    const stableTiles = distance === TILE && prevDist === TILE && Math.abs(authorityInterval - prior) <= 1;
    const pxPerMs = stableTiles || Math.abs(confirmedSpeed - nominalSpeed) > nominalSpeed * 0.15 ? confirmedSpeed : nominalSpeed;
    const everyTick = interval <= tickMs + 1;
    const reserve = tickMs * (everyTick ? 0.35 : interval > base + cushion ? 0.125 : 0.25);
    const extra = everyTick ? tickMs * 0.65
      : Math.abs(interval - base) > cushion ? reserve : Math.min(tickMs, interval * 0.5, reserve + early);
    ms = Math.min(interval + extra, priorDist < 0.5 ? interval + reserve : totalDist / pxPerMs);
  }
  return { ox, oy, ms: Math.max(1, Math.min(MAX_STEP_INTERVAL_MS, ms)), t0: now,
    dx, dy, interval, avgStepPx, authorityTime, authorityInterval: learned, phaseMin, phaseMax, before };
}

/** Instantaneous visual velocity `[vx, vy]` in pixels per millisecond at `now`. */
export function glideVelocity(g: Glide | undefined, now: number): [number, number] {
  if (!g || g.ms <= 0 || now < g.t0 || now >= g.t0 + g.ms) return [0, 0];
  const invD = 1 / g.ms;
  if (g.curved) {
    const u = Math.max(0, Math.min(1, (now - g.t0) / g.ms));
    const dh00 = 6 * u * (u - 1);
    const dh10 = (1 - u) * (1 - 3 * u);
    return [(g.ox * dh00 + (g.mx ?? 0) * dh10) * invD, (g.oy * dh00 + (g.my ?? 0) * dh10) * invD];
  }
  return [-g.ox * invD, -g.oy * invD];
}

/**
 * SS14-style continuous simulated trajectory interpolation for moving items & movables.
 * Mirrors `crates/dmrun-client-core/src/glide.rs::compute_trajectory_glide` 1:1 so
 * Native and Web render identical fluid curves without grid-corner snapping or overshoot.
 */
export function trajectoryGlide(
  previous: StepGlide | undefined,
  dx: number,
  dy: number,
  glideSize: number,
  tickMs: number,
  now: number,
  authorityTime?: number,
  pixelOnly = false,
): StepGlide | undefined {
  if (
    !Number.isFinite(dx) || !Number.isFinite(dy) || !Number.isFinite(glideSize)
    || !Number.isFinite(tickMs) || tickMs <= 0 || !Number.isFinite(now)
  ) return undefined;
  if (glideSize < 0) return undefined;
  const distTiles = Math.max(Math.abs(dx), Math.abs(dy));
  if (distTiles < 1e-4 || distTiles > MAX_THROW_GLIDE_TILES) return undefined;

  const active = previous && previous.ms > 0 && now - previous.t0 < previous.ms ? previous : undefined;
  // Snap rapid back-and-forth sub-tile pixel oscillations cleanly instead of compounding Hermite lag.
  if (distTiles < 0.5 && active) {
    const prevDist = Math.max(Math.abs(active.dx), Math.abs(active.dy));
    if (prevDist < 0.5 && dx * active.dx + dy * active.dy < 0) return undefined;
  }
  const [prevRemX, prevRemY] = active ? glideAt(active, now) : [0, 0];
  const [prevVx, prevVy] = active ? glideVelocity(active, now) : [0, 0];

  const maxSpan = distTiles > 1.5 ? MAX_THROW_GLIDE_TILES * TILE : 2.5 * TILE;
  const clamp = (v: number, lim: number) => Math.max(-lim, Math.min(lim, v));
  const ox = clamp(dx * TILE + prevRemX, maxSpan);
  const oy = clamp(dy * TILE + prevRemY, maxSpan);
  const spanPx = Math.hypot(ox, oy);
  if (spanPx < 1e-3) return undefined;

  const observedDt = previous ? now - previous.t0 : NaN;
  const recent = Number.isFinite(observedDt) && observedDt >= 0 && observedDt <= 550;
  const validDt = recent && observedDt >= tickMs * 0.6 ? observedDt : undefined;
  const prevCadence = recent && previous?.cadenceMs && previous.cadenceMs > 0 ? previous.cadenceMs : undefined;
  const cadenceMs = prevCadence !== undefined && validDt !== undefined
    ? prevCadence * 0.6 + validDt * 0.4
    : (validDt ?? prevCadence ?? 0);

  let ms: number;
  if (distTiles > 1.5) {
    const speed = glideSize > 0 ? glideSize : 12;
    const tileMs = (TILE / speed) * tickMs;
    const spanTiles = Math.max(Math.abs(ox), Math.abs(oy)) / TILE;
    const minMs = glideSize > 0 ? tickMs * 0.9 : tickMs * 1.1;
    const maxMs = glideSize > 0 ? tickMs * 3.0 : tickMs * 3.5;
    ms = Math.max(minMs, Math.min(maxMs, spanTiles * tileMs));
  } else if (distTiles < 0.95 && glideSize === 0) {
    ms = Math.max(tickMs * 1.1, Math.min(180, (spanPx / TILE) * 180));
  } else if (glideSize > 0) {
    const tileMs = (TILE / glideSize) * tickMs;
    const base = Math.max(tickMs, Math.min(MAX_STEP_INTERVAL_MS, tileMs * distTiles));
    const cushion = Math.min(tickMs, base / 3);
    ms = Math.max(tickMs, Math.min(MAX_STEP_INTERVAL_MS, base + cushion * 0.5));
  } else {
    const defaultTileMs = Math.max(tickMs * 1.2, Math.min(280, (TILE / 6.4) * tickMs));
    const target = cadenceMs > 0 ? Math.max(tickMs * 1.05, Math.min(340, cadenceMs * 1.12)) : defaultTileMs;
    const lagRatio = Math.max(0.85, Math.min(1.25, spanPx / TILE));
    ms = Math.max(tickMs, Math.min(380, target * lagRatio));
  }
  const durationMs = Math.max(1, ms);

  const restMx = -1.25 * ox;
  const restMy = -1.25 * oy;
  let mx = restMx;
  let my = restMy;

  if (Math.abs(prevVx) + Math.abs(prevVy) > 1e-4) {
    const pmx = prevVx * durationMs;
    const pmy = prevVy * durationMs;
    const pmLen = Math.hypot(pmx, pmy);
    const tx = -ox / spanPx;
    const ty = -oy / spanPx;
    const cosTheta = pmLen > 1e-4 ? (pmx * tx + pmy * ty) / pmLen : -1;
    if (cosTheta >= 0) {
      const scale = pmLen > 1.5 * spanPx ? (1.5 * spanPx) / pmLen : 1;
      const bx = 0.75 * pmx * scale + 0.25 * restMx;
      const by = 0.75 * pmy * scale + 0.25 * restMy;
      const along = Math.max(0.55 * spanPx, Math.min(1.85 * spanPx, bx * tx + by * ty));
      const pxVec = -ty;
      const pyVec = tx;
      const perp = clamp(bx * pxVec + by * pyVec, 0.65 * spanPx);
      mx = tx * along + pxVec * perp;
      my = ty * along + pyVec * perp;
    }
  }

  return {
    ox,
    oy,
    mx,
    my,
    curved: true,
    ms: durationMs,
    t0: now,
    dx,
    dy,
    interval: durationMs,
    authorityTime,
    cadenceMs,
    pixelOnly,
  };
}
