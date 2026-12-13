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
  const turned = authorityTime !== undefined && previous && previous.dx * dy !== previous.dy * dx;
  // Do not interpolate a diagonal shortcut across two confirmed legs of a turn.
  // The previous authoritative position is the starting point of the new leg.
  const ox = offset(dx, turned ? 0 : previous?.ox ?? 0);
  const oy = offset(dy, turned ? 0 : previous?.oy ?? 0);
  const priorDist = turned ? 0 : Math.max(Math.abs(previous?.ox ?? 0), Math.abs(previous?.oy ?? 0)) * remaining;
  const totalDist = Math.max(Math.abs(ox), Math.abs(oy));
  const nominalSpeed = TILE / Math.max(1, tileMs);
  const sameAxisDir = (a: number, b: number) => (a === 0 && b === 0) || (a !== 0 && b !== 0 && Math.sign(a) === Math.sign(b));
  const prevDist = previous ? Math.max(Math.abs(previous.dx), Math.abs(previous.dy)) * TILE : 0;
  const sameDirection = !!previous && sameAxisDir(dx, previous.dx) && sameAxisDir(dy, previous.dy)
    && prevDist > 0 && Math.abs(distance - prevDist) <= Math.max(2.5, prevDist * 0.35);
  const avgStepPx = sameDirection && previous?.avgStepPx !== undefined ? previous.avgStepPx * 0.8 + distance * 0.2 : distance;
  const continuous = sameDirection && Math.abs(elapsed - base) <= Math.min(base * .65, tickMs * 1.5);
  const interval = base;
  // Server steps land on ticks. Cover the next tick boundary even on the
  // first fractional-tick step, then hold a constant linear velocity so
  // arrival jitter never causes speed-up / slow-down micro-jitter.
  const cushion = Math.min(tickMs, base / 3);
  const tickBoundary = Math.ceil(base / tickMs) * tickMs;
  // For multi-tick full-tile walking steps, keep the second-step jitter reserve
  // aligned with the steady-state 0.25-tick reserve so step 2 does not slow down
  // by 33% and cause a speed surge on step 3.
  const firstReserve = distance >= TILE && base >= tickMs * 2 ? Math.min(cushion, tickMs * 0.25) : cushion;
  const paced = priorDist < 0.5
    ? Math.min(base + firstReserve, Math.max(tickBoundary, base + firstReserve))
    : Math.min(base + cushion, totalDist / nominalSpeed);
  const authorityInterval = authorityTime !== undefined && previous?.authorityTime !== undefined &&
    sameDirection
    ? authorityTime - previous.authorityTime : undefined;
  if (authorityTime !== undefined) {
    // Read cadence from successful world positions. Browser dispatch jitter
    // (including multiple messages drained on one turn) is not movement speed.
    // A single long gap can be a pause at a wall, so only trust a repeated
    // interval. Hold constant linear velocity once running so frame motion
    // stays at a fixed speed even when packets arrive early or late.
    const prior = previous?.authorityInterval;
    if (authorityInterval !== undefined && prior !== undefined &&
        authorityInterval >= tickMs - 1 && authorityInterval <= MAX_STEP_INTERVAL_MS &&
        Math.abs(authorityInterval - prior) <= Math.max(1, Math.min(tickMs, Math.max(authorityInterval, prior) * 0.35))) {
      const duration = Math.min(authorityInterval, prior) * 0.4 + Math.max(authorityInterval, prior) * 0.6;
      const confirmedSpeed = Math.max(1, avgStepPx) / duration;
      const pxPerMs = Math.abs(confirmedSpeed - nominalSpeed) <= nominalSpeed * 0.15 ? nominalSpeed : confirmedSpeed;
      const reserve = tickMs * (duration <= tickMs + 1 ? 0.35 : duration > base + cushion ? 0.125 : 0.25);
      const maxSpan = duration <= tickMs + 1 ? duration + tickMs * 0.65 : duration + reserve;
      const linearMs = totalDist / pxPerMs;
      const ms = priorDist < 0.5 ? Math.min(maxSpan, linearMs + reserve) : Math.min(maxSpan, linearMs);
      let phaseMin: number | undefined;
      let phaseMax: number | undefined;
      if (duration <= tickMs + 1 && previous?.authorityTime !== undefined) {
        const phase = now - authorityTime;
        const last = previous.t0 - previous.authorityTime;
        const shift = Math.abs(phase - last) > 2 * tickMs;
        const decay = tickMs / 32;
        phaseMin = Math.min(phase, (shift ? phase : previous.phaseMin ?? last) + decay);
        phaseMax = Math.max(phase, (shift ? phase : previous.phaseMax ?? last) - decay);
      }
      return { ox, oy, ms: Math.max(1, ms), t0: now, dx, dy, interval: duration, avgStepPx, authorityTime, authorityInterval: duration, phaseMin, phaseMax };
    }
  }
  const ms = continuous ? paced : Math.min(base + cushion, Math.max(tickBoundary, base) * totalDist / Math.max(1, distance));
  return { ox, oy, ms: Math.max(1, Math.min(base + cushion, ms)), t0: now, dx, dy, interval, avgStepPx, authorityTime, authorityInterval };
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
