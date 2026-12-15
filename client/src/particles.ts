import { interpolateColor, particleColorString, sampleParticleValue, type ParticleValue } from './particle-generator.js';

export interface ParticleChoices { choices: [string, number][] }
export interface ParticleSpec {
  id: number;
  width?: number; height?: number; count?: number; spawning?: number;
  transform?: number[];
  bound1?: ParticleValue; bound2?: ParticleValue; gravity?: ParticleValue;
  lifespan?: ParticleValue; fade?: ParticleValue; fadein?: ParticleValue;
  icon?: string | ParticleChoices; icon_state?: string | ParticleChoices;
  color?: ParticleValue; color_change?: ParticleValue; gradient?: (number | string)[] | { stops: (number | string)[]; space: number };
  position?: ParticleValue; velocity?: ParticleValue; scale?: ParticleValue; grow?: ParticleValue;
  rotation?: ParticleValue; spin?: ParticleValue; friction?: ParticleValue; drift?: ParticleValue;
}

export interface Particle {
  position: number[]; velocity: number[]; scale: number[]; grow: number[];
  age: number; lifespan: number; fade: number; fadein: number; friction: number;
  born: number;
  rotation: number; spin: number; color: string | number; colorChange: number;
  icon: string; state: string;
  /** Previous physics-tick snapshot for smooth sub-decisecond interpolation. */
  prevPosition?: number[];
  prevScale?: number[];
  prevRotation?: number;
  prevAlpha?: number;
  prevColor?: string | number;
  justSpawned?: boolean;
}

export interface InterpolatedParticle {
  position: [number, number, number];
  scale: [number, number];
  rotation: number;
  alpha: number;
  color: string | number;
  born: number;
  icon: string;
  state: string;
}

export interface ParticleRenderOp {
  position: [number, number, number];
  scale: [number, number];
  rotation: number;
  alpha: number;
  color: string | undefined;
  born: number;
  icon: string;
  state: string;
  transform?: [number, number, number, number, number, number];
  corners?: number[];
}

const NO_DRIFT = [0, 0, 0];

function clamp01(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 0;
  if (value >= 1) return 1;
  return value;
}

/** True only when a 4x4/4x5 matrix has non-zero homogeneous perspective terms. */
export function isPerspectiveMatrix(matrix?: readonly number[]): boolean {
  return (matrix?.length === 16 || matrix?.length === 20) &&
    (matrix[3] !== 0 || matrix[7] !== 0 || matrix[11] !== 0);
}

function particleHasMotion(p: Particle): boolean {
  if (p.justSpawned || !p.prevPosition || !p.prevScale) return false;
  if (p.prevPosition[0] !== p.position[0] || p.prevPosition[1] !== p.position[1] ||
      (p.prevPosition[2] ?? 0) !== (p.position[2] ?? 0)) return true;
  if (p.prevScale[0] !== p.scale[0] || p.prevScale[1] !== p.scale[1]) return true;
  if ((p.prevRotation ?? p.rotation) !== p.rotation) return true;
  if (p.prevAlpha !== undefined && p.prevAlpha !== particleAlpha(p)) return true;
  if (typeof p.color === 'number' && typeof p.prevColor === 'number' && p.prevColor !== p.color) return true;
  return false;
}

function number(value: ParticleValue | null | undefined, fallback: number, random: () => number): number {
  const v = sampleParticleValue(value, random);
  return typeof v === 'number' && Number.isFinite(v) ? v : fallback;
}

function vector(value: ParticleValue | null | undefined, fallback: number[], random: () => number, out: number[] = []): number[] {
  const v = sampleParticleValue(value, random);
  for (let i = 0; i < fallback.length; i++) {
    out[i] = typeof v === 'number' && Number.isFinite(v) ? v :
      Array.isArray(v) && Number.isFinite(v[i]) ? v[i] : fallback[i];
  }
  return out;
}

function choice(value: string | ParticleChoices | undefined, random: () => number): string {
  if (typeof value === 'string') return value;
  const choices = value?.choices ?? [];
  const total = choices.reduce((sum, [, weight]) => sum + Math.max(0, weight), 0);
  if (!total) return '';
  let target = random() * total;
  for (const [text, weight] of choices) {
    target -= Math.max(0, weight);
    if (target < 0) return text;
  }
  return choices[choices.length - 1]?.[0] ?? '';
}

/** Maximum per-frame world camera delta (in logical pixels) before treating the move as a teleport / z-jump. */
const MAX_WORLD_CAMERA_SHIFT_PX = 512;
/** Minimum wrap span on an axis before seamless toroidal recycling activates. */
const MIN_WORLD_WRAP_SPAN_PX = 64;

function extractValueBounds2D(value: ParticleValue | null | undefined): [number, number, number, number] | null {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? [value, value, value, value] : null;
  }
  if (Array.isArray(value)) {
    const x = value[0] ?? 0;
    const y = value[1] ?? 0;
    return Number.isFinite(x) && Number.isFinite(y) ? [x, y, x, y] : null;
  }
  if (value && typeof value === 'object' && 'gen' in value) {
    const kind = value.gen.toLowerCase();
    if (kind === 'box' || kind === 'vector' || kind === 'num') {
      const a = extractValueBounds2D(value.a);
      const b = extractValueBounds2D(value.b);
      if (!a || !b) return null;
      return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])];
    }
    if (kind === 'circle' || kind === 'sphere' || kind === 'square' || kind === 'cube') {
      const maxAbs = (v: ParticleValue | undefined): number => {
        if (typeof v === 'number' && Number.isFinite(v)) return Math.abs(v);
        if (Array.isArray(v)) return v.reduce((m, n) => (Number.isFinite(n) ? Math.max(m, Math.abs(n)) : m), 0);
        return 0;
      };
      const r = Math.max(maxAbs(value.a), maxAbs(value.b));
      return Number.isFinite(r) && r > 0 ? [-r, -r, r, r] : null;
    }
  }
  return null;
}

function wrapBox2D(spec: ParticleSpec): [number, number, number, number] {
  const halfW = Math.max(1, spec.width ?? 100) * 0.5;
  const halfH = Math.max(1, spec.height ?? 100) * 0.5;
  let minX = -halfW, maxX = halfW, minY = -halfH, maxY = halfH;
  const posBounds = extractValueBounds2D(spec.position);
  if (posBounds) {
    minX = Math.min(minX, posBounds[0]);
    minY = Math.min(minY, posBounds[1]);
    maxX = Math.max(maxX, posBounds[2]);
    maxY = Math.max(maxY, posBounds[3]);
  }
  const b1 = extractValueBounds2D(spec.bound1);
  if (b1) {
    minX = Math.max(minX, b1[0]);
    minY = Math.max(minY, b1[1]);
  }
  const b2 = extractValueBounds2D(spec.bound2);
  if (b2) {
    maxX = Math.min(maxX, b2[2]);
    maxY = Math.min(maxY, b2[3]);
  }
  return [minX, minY, maxX, maxY];
}

function invert2x2Delta(dx: number, dy: number, a: number, b: number, d: number, e: number): [number, number] {
  const det = a * e - b * d;
  if (Number.isFinite(det) && Math.abs(det) > 1e-5) {
    return [(e * dx - b * dy) / det, (-d * dx + a * dy) / det];
  }
  return [dx, dy];
}

function worldDeltaToEmitterLocal(
  dx: number,
  dy: number,
  specTransform?: readonly number[],
  ownerTransform?: readonly [number, number, number, number, number, number],
): [number, number] {
  let lx = dx, ly = dy;
  if (ownerTransform) {
    [lx, ly] = invert2x2Delta(lx, ly, ownerTransform[0], ownerTransform[1], ownerTransform[3], ownerTransform[4]);
  }
  if (specTransform) {
    if (specTransform.length === 6) {
      [lx, ly] = invert2x2Delta(lx, ly, specTransform[0], specTransform[1], specTransform[3], specTransform[4]);
    } else if ((specTransform.length === 16 || specTransform.length === 20) && !isPerspectiveMatrix(specTransform)) {
      [lx, ly] = invert2x2Delta(lx, ly, specTransform[0], specTransform[1], specTransform[4], specTransform[5]);
    }
  }
  return [lx, ly];
}

function wrapCoordinate(value: number, min: number, span: number): number {
  const offset = value - min;
  return min + ((offset % span) + span) % span;
}

/** A particle set is independent for every atom, even when its datum is shared. */
const MIN_BOUND = [-1000, -1000, -1000], MAX_BOUND = [1000, 1000, 1000];

export class ParticleEmitter {
  private vectors: number[][] = [[], [], [], []];
  private sampleScratch: InterpolatedParticle = {
      position: [0, 0, 0],
      scale: [1, 1],
      rotation: 0,
      alpha: 1,
      color: '#ffffff',
      born: 0,
      icon: '',
      state: '',
    };
  particles: Particle[] = [];
  private remainder = 0;
  private remainderError = 0;
  /** Ordinary spawns withheld by `.add-particles`'s negative count. */
  private absorb = 0;
  private lastTick: number;
  private _frac = 0;
  private lastWorldCam: { x: number; y: number; z: number | undefined } | null = null;
  /** True for `PLANE_MASTER`-hosted emitters (e.g. weather plates anchored at `CENTER,CENTER`). */
  public worldCameraLocked = false;
  /** Optional per-emitter live particle cap for massive weather sets (keeps density, bounds CPU/GPU). */
  public maxLive = Infinity;
  constructor(public spec: ParticleSpec, now: number, private random: () => number = Math.random) {
    this.lastTick = now;
  }

  /** Reset world-camera tracking when an emitter is no longer plane-master anchored. */
  clearWorldCamera(): void {
    this.lastWorldCam = null;
  }

  /**
   * Counter-shift live particles in a `PLANE_MASTER`-anchored emitter opposite to world camera
   * movement so screen-anchored weather (e.g. ash storms) stays grounded in world space instead
   * of moving glued to the player's viewport. Trailing-edge particles wrap seamlessly to the
   * leading edge with matching `prevPosition` offsets so sub-decisecond interpolation never streaks.
   * Returns true when any live particle moved.
   */
  syncWorldCamera(
    worldCamX: number,
    worldCamY: number,
    worldCamZ?: number,
    ownerTransform?: readonly [number, number, number, number, number, number],
  ): boolean {
    if (!Number.isFinite(worldCamX) || !Number.isFinite(worldCamY)) {
      this.lastWorldCam = null;
      return false;
    }
    const prev = this.lastWorldCam;
    let shifted = false;
    if (prev && prev.z === worldCamZ) {
      const dx = worldCamX - prev.x;
      const dy = worldCamY - prev.y;
      if ((dx !== 0 || dy !== 0)
        && Math.abs(dx) <= MAX_WORLD_CAMERA_SHIFT_PX
        && Math.abs(dy) <= MAX_WORLD_CAMERA_SHIFT_PX
        && this.particles.length > 0) {
        const [ldx, ldy] = worldDeltaToEmitterLocal(dx, dy, this.spec.transform, ownerTransform);
        const [minX, minY, maxX, maxY] = wrapBox2D(this.spec);
        const spanX = maxX - minX;
        const spanY = maxY - minY;
        const wrapX = spanX >= MIN_WORLD_WRAP_SPAN_PX;
        const wrapY = spanY >= MIN_WORLD_WRAP_SPAN_PX;
        for (const p of this.particles) {
          p.position[0] -= ldx;
          p.position[1] -= ldy;
          if (p.prevPosition) {
            p.prevPosition[0] -= ldx;
            p.prevPosition[1] -= ldy;
          }
          if (wrapX && ((ldx > 0 && p.position[0] < minX) || (ldx < 0 && p.position[0] > maxX))) {
            const wrapped = wrapCoordinate(p.position[0], minX, spanX);
            const wrapDelta = wrapped - p.position[0];
            p.position[0] = wrapped;
            if (p.prevPosition) p.prevPosition[0] += wrapDelta;
          }
          if (wrapY && ((ldy > 0 && p.position[1] < minY) || (ldy < 0 && p.position[1] > maxY))) {
            const wrapped = wrapCoordinate(p.position[1], minY, spanY);
            const wrapDelta = wrapped - p.position[1];
            p.position[1] = wrapped;
            if (p.prevPosition) p.prevPosition[1] += wrapDelta;
          }
        }
        shifted = true;
      }
    }
    this.lastWorldCam = { x: worldCamX, y: worldCamY, z: worldCamZ };
    return shifted;
  }

  /** Last computed sub-decisecond interpolation factor in [0, 1]. */
  get interpolationFrac(): number {
    return this._frac;
  }

  /** Sub-decisecond interpolation factor in [0, 1] at `now` (or the last `advance` timestamp). */
  frac(now?: number): number {
    return now === undefined ? this._frac : clamp01((now - this.lastTick) / 100);
  }

  /** True while at least one live particle exists in this emitter. */
  hasLiveParticles(): boolean {
    return this.particles.length > 0;
  }

  /** True while at least one live particle has visual motion/fade/scale/spin/color delta to interpolate. */
  hasInterpolatingParticles(): boolean {
    for (const p of this.particles) {
      if (particleHasMotion(p)) return true;
    }
    return false;
  }

  private spawn(now: number): Particle {
    const s = this.spec, rng = this.random;
    const color = sampleParticleValue(s.color, rng);
    const resolvedColor = typeof color === 'string' || typeof color === 'number' ? color : '#ffffff';
    const position = vector(s.position, [0, 0, 0], rng);
    const scale = vector(s.scale, [1, 1], rng);
    const rotation = number(s.rotation, 0, rng);
    const p: Particle = {
      position, velocity: vector(s.velocity, [0, 0, 0], rng),
      scale, grow: vector(s.grow, [0, 0], rng),
      age: 0, born: now, lifespan: number(s.lifespan, Infinity, rng), fade: number(s.fade, 0, rng), fadein: number(s.fadein, 0, rng),
      friction: Math.max(0, Math.min(1, number(s.friction, 0, rng))),
      rotation, spin: number(s.spin, 0, rng),
      color: resolvedColor,
      colorChange: number(s.color_change, 0, rng), icon: choice(s.icon, rng), state: choice(s.icon_state, rng),
      prevPosition: [position[0], position[1], position[2] ?? 0],
      prevScale: [scale[0], scale[1]],
      prevRotation: rotation,
      prevAlpha: 1,
      prevColor: resolvedColor,
      justSpawned: true,
    };
    p.prevAlpha = particleAlpha(p);
    return p;
  }

  private effectiveCount(): number {
    const declared = Math.floor(this.spec.count ?? 100);
    if (!Number.isFinite(declared) || declared <= 0) return 0;
    return Number.isFinite(this.maxLive) ? Math.min(declared, Math.max(1, Math.floor(this.maxLive))) : declared;
  }

  private available(): number {
    return Math.max(0, this.effectiveCount() - this.particles.length);
  }

  private add(count: number, now: number): boolean {
    const before = this.particles.length;
    for (let i = 0; i < count; i++) {
      const p = this.spawn(now);
      if (p.lifespan > 0) this.particles.push(p);
    }
    return this.particles.length > before;
  }

  /**
   * BYOND's `.add-particles` burst. A positive count spawns immediately, up to
   * the set's `count`; a negative count withholds that many ordinary spawns
   * instead of removing live particles. `now` is on the same millisecond clock
   * as `advance`, and only seeds the particles' `born` time.
   * Returns true when any live particle was added.
   */
  burst(count: number, now: number = this.lastTick): boolean {
    const n = Math.trunc(count);
    if (!Number.isFinite(n) || n === 0) return false;
    if (n < 0) {
      this.absorb -= n;
      return false;
    }
    return this.add(Math.min(n, this.available()), now);
  }

  /** Advance one BYOND decisecond physics step, snapshotting previous state for interpolation. */
  private step(tickTime: number): boolean {
    let changed = false;
    const gravity = vector(this.spec.gravity, NO_DRIFT, this.random, this.vectors[0]);
    const lo = vector(this.spec.bound1, MIN_BOUND, this.random, this.vectors[1]);
    const hi = vector(this.spec.bound2, MAX_BOUND, this.random, this.vectors[2]);
    const particles = this.particles;
    let alive = 0;
    for (const p of particles) {
      // A burst can arrive between frames, after some of these catch-up ticks.
      if (!p.age && tickTime + Number.EPSILON * Math.abs(tickTime) < p.born + 100) {
        particles[alive++] = p;
        continue;
      }
      const alphaBefore = (p.fade > 0 || p.fadein > 0) ? particleAlpha(p) : 1;
      if (p.prevPosition) {
        p.prevPosition[0] = p.position[0];
        p.prevPosition[1] = p.position[1];
        p.prevPosition[2] = p.position[2] ?? 0;
      } else {
        p.prevPosition = [p.position[0], p.position[1], p.position[2] ?? 0];
      }
      if (p.prevScale) {
        p.prevScale[0] = p.scale[0];
        p.prevScale[1] = p.scale[1];
      } else {
        p.prevScale = [p.scale[0], p.scale[1]];
      }
      p.prevRotation = p.rotation;
      p.prevAlpha = alphaBefore;
      p.prevColor = p.color;
      p.justSpawned = false;

      p.age++;
      if (p.age >= p.lifespan) { changed = true; continue; }
      const drift = this.spec.drift == null ? NO_DRIFT : vector(this.spec.drift, NO_DRIFT, this.random, this.vectors[3]);
      let inBounds = true;
      for (let i = 0; i < 3; i++) {
        p.velocity[i] = (p.velocity[i] + drift[i]) * (1 - p.friction) + gravity[i];
        const before = p.position[i];
        p.position[i] += p.velocity[i];
        changed ||= p.position[i] !== before;
        if (p.position[i] < lo[i] || p.position[i] > hi[i]) {
          inBounds = false;
          break;
        }
      }
      if (!inBounds) { changed = true; continue; }
      for (let i = 0; i < 2; i++) p.scale[i] += p.grow[i];
      // BYOND drops a particle once either scale axis reaches zero, so a
      // negative grow never flips the icon.
      if (p.scale[0] <= 0 || p.scale[1] <= 0) { changed = true; continue; }
      changed ||= !!(p.grow[0] || p.grow[1] || p.spin) ||
        (p.fade > 0 || p.fadein > 0) && alphaBefore !== particleAlpha(p);
      p.rotation += p.spin;
      if (typeof p.color === 'number' && p.colorChange) {
        const before = p.color;
        p.color += p.colorChange;
        changed ||= p.color !== before;
      }
      particles[alive++] = p;
    }
    particles.length = alive;
    const declared = Math.floor(this.spec.count ?? 100);
    const spawnScale = declared > 0 && Number.isFinite(this.maxLive) && declared > this.maxLive
      ? this.maxLive / declared : 1;
    const rate = (this.spec.spawning ?? 1) * spawnScale;
    // Compensated addition keeps ten tenths (and a hundred hundredths)
    // from falling a tick short. Whole spawns at capacity are discarded.
    const increment = (Number.isFinite(rate) ? Math.max(0, rate) : 0) - this.remainderError;
    let sum = this.remainder + increment;
    this.remainderError = (sum - this.remainder) - increment;
    const nearest = Math.round(sum);
    if (nearest > 0 && Math.abs(sum - nearest) <= Number.EPSILON * Math.max(1, sum) * 4) {
      sum = nearest;
      this.remainderError = 0;
    }
    const requested = Math.floor(sum);
    this.remainder = sum - requested;
    const ordinary = Math.min(requested, this.available());
    const absorbed = Math.min(this.absorb, ordinary);
    this.absorb -= absorbed;
    if (this.add(ordinary - absorbed, tickTime)) changed = true;
    return changed;
  }

  /** Advance BYOND deciseconds, update the sub-decisecond interpolation factor, and report physics changes. */
  advance(now: number): boolean {
    const elapsed = Math.floor((now - this.lastTick) / 100);
    if (!Number.isFinite(elapsed)) return false;
    if (elapsed <= 0) {
      this._frac = clamp01((now - this.lastTick) / 100);
      return false;
    }
    // Bound work after a long background-tab pause; begin a fresh interval.
    const steps = Math.min(elapsed, 100);
    this.lastTick = elapsed > steps ? now : this.lastTick + steps * 100;
    let changed = false;
    for (let step = 0; step < steps; step++) {
      const tickTime = this.lastTick - (steps - step - 1) * 100;
      if (this.step(tickTime)) changed = true;
    }
    this._frac = clamp01((now - this.lastTick) / 100);
    return changed;
  }

  /**
   * Zero-allocation fast-path iterator for direct per-frame rendering at display refresh rate
   * without rebuilding scene layouts. `scratch` passed to `visit` is reused across iterations.
   */
  forEachInterpolated(
    now: number | undefined,
    visit: (sample: InterpolatedParticle, raw: Particle, index: number) => void,
  ): void {
    const t = this.frac(now);
    const scratch = this.sampleScratch;
    const list = this.particles;
    for (let i = 0; i < list.length; i++) {
      const raw = list[i];
      interpolateParticle(raw, t, scratch);
      visit(scratch, raw, i);
    }
  }

  /** Build smoothly interpolated, projected render ops for all live particles at `now`. */
  renderOps(
    now?: number,
    ownerTransform?: readonly [number, number, number, number, number, number],
    sizeOf?: (icon: string) => readonly [number, number],
  ): ParticleRenderOp[] {
    const t = this.frac(now);
    const out: ParticleRenderOp[] = [];
    const scratch = this.sampleScratch;
    const specTransform = this.spec.transform;
    const is4x4 = specTransform?.length === 16;
    for (const p of this.particles) {
      interpolateParticle(p, t, scratch);
      const projected = projectParticle(scratch.position, specTransform, ownerTransform);
      if (!projected) continue;
      const [w, h] = sizeOf ? sizeOf(scratch.icon) : [1, 1];
      let local: [number, number, number, number, number, number] | undefined;
      if (scratch.rotation !== 0 || scratch.scale[0] !== 1 || scratch.scale[1] !== 1) {
        const angle = scratch.rotation * Math.PI / 180, c = Math.cos(angle), s = Math.sin(angle);
        local = [c * scratch.scale[0], s * scratch.scale[1], 0, -s * scratch.scale[0], c * scratch.scale[1], 0];
      }
      const [pa, pb, , pd, pe] = projected.axes;
      const hasAxes = pa !== 1 || pb !== 0 || pd !== 0 || pe !== 1;
      let transform: [number, number, number, number, number, number] | undefined;
      if (local && hasAxes) {
        transform = [
          pa * local[0] + pb * local[3], pa * local[1] + pb * local[4], 0,
          pd * local[0] + pe * local[3], pd * local[1] + pe * local[4], 0,
        ];
      } else if (hasAxes) {
        transform = projected.axes;
      } else {
        transform = local;
      }
      const corners = is4x4
        ? projectParticleCorners(p, w, h, specTransform, ownerTransform, t) ?? undefined
        : undefined;
      out.push({
        position: [projected.position[0], projected.position[1], projected.position[2]],
        scale: [scratch.scale[0], scratch.scale[1]],
        rotation: scratch.rotation,
        alpha: scratch.alpha,
        color: particleColor(scratch, this.spec),
        born: scratch.born,
        icon: scratch.icon,
        state: scratch.state,
        transform,
        corners,
      });
    }
    return out;
  }

  /** Alias for `renderOps(now, ownerTransform, sizeOf)`. */
  ops(
    now?: number,
    ownerTransform?: readonly [number, number, number, number, number, number],
    sizeOf?: (icon: string) => readonly [number, number],
  ): ParticleRenderOp[] {
    return this.renderOps(now, ownerTransform, sizeOf);
  }
}

export function particleAlpha(p: Particle, frac?: number): number {
  const fadeIn = p.fadein > 0 ? p.age / p.fadein : 1;
  const fadeOut = p.fade > 0 ? (p.lifespan - p.age) / p.fade : 1;
  const curr = Math.max(0, Math.min(1, fadeIn, fadeOut));
  if (frac === undefined || p.justSpawned || p.prevAlpha === undefined) return curr;
  const t = clamp01(frac);
  return p.prevAlpha + (curr - p.prevAlpha) * t;
}

/** Linearly interpolate a particle's render properties between its previous and current decisecond state. */
export function interpolateParticle(p: Particle, frac: number, out?: InterpolatedParticle): InterpolatedParticle {
  const target: InterpolatedParticle = out ?? {
    position: [0, 0, 0],
    scale: [1, 1],
    rotation: 0,
    alpha: 1,
    color: p.color,
    born: p.born,
    icon: p.icon,
    state: p.state,
  };
  const currAlpha = particleAlpha(p);
  if (p.justSpawned || !p.prevPosition || !p.prevScale) {
    target.position[0] = p.position[0];
    target.position[1] = p.position[1];
    target.position[2] = p.position[2] ?? 0;
    target.scale[0] = p.scale[0];
    target.scale[1] = p.scale[1];
    target.rotation = p.rotation;
    target.alpha = currAlpha;
    target.color = p.color;
  } else {
    const t = clamp01(frac);
    target.position[0] = p.prevPosition[0] + (p.position[0] - p.prevPosition[0]) * t;
    target.position[1] = p.prevPosition[1] + (p.position[1] - p.prevPosition[1]) * t;
    const pz0 = p.prevPosition[2] ?? 0;
    const pz1 = p.position[2] ?? 0;
    target.position[2] = pz0 + (pz1 - pz0) * t;
    target.scale[0] = p.prevScale[0] + (p.scale[0] - p.prevScale[0]) * t;
    target.scale[1] = p.prevScale[1] + (p.scale[1] - p.prevScale[1]) * t;
    const r0 = p.prevRotation ?? p.rotation;
    target.rotation = r0 + (p.rotation - r0) * t;
    const a0 = p.prevAlpha ?? currAlpha;
    target.alpha = a0 + (currAlpha - a0) * t;
    target.color = typeof p.color === 'number' && typeof p.prevColor === 'number'
      ? p.prevColor + (p.color - p.prevColor) * t
      : p.color;
  }
  target.born = p.born;
  target.icon = p.icon;
  target.state = p.state;
  return target;
}

/** Project a particle center and its local XY axes into its particle surface.
 * When `ownerTransform` is supplied, both the projected position and local axes
 * are further transformed into the owner's transformed space. */
export function projectParticle(
  position: readonly number[],
  matrix?: readonly number[],
  ownerTransform?: readonly [number, number, number, number, number, number],
): { position: number[]; axes: [number, number, number, number, number, number] } | null {
  const [x, y, z = 0] = position;
  let px = x, py = y, pz = z, a = 1, b = 0, d = 0, e = 1;
  const hasPerspective = isPerspectiveMatrix(matrix);
  if (matrix?.length === 6) {
    const [aa, bb, c, dd, ee, f] = matrix;
    px = aa * x + bb * y + c; py = dd * x + ee * y + f;
    [a, b, d, e] = [aa, bb, dd, ee];
  } else if (matrix?.length === 9 || matrix?.length === 12) {
    px = matrix[0] * x + matrix[3] * y + matrix[6] * z + (matrix[9] ?? 0);
    py = matrix[1] * x + matrix[4] * y + matrix[7] * z + (matrix[10] ?? 0);
    pz = matrix[2] * x + matrix[5] * y + matrix[8] * z + (matrix[11] ?? 0);
    [a, b, d, e] = [matrix[0], matrix[3], matrix[1], matrix[4]];
  } else if (matrix?.length === 16 || matrix?.length === 20) {
    const o = matrix.length === 20 ? 16 : 12;
    const nx = matrix[0] * x + matrix[4] * y + matrix[8] * z + matrix[o];
    const ny = matrix[1] * x + matrix[5] * y + matrix[9] * z + matrix[o + 1];
    const nz = matrix[2] * x + matrix[6] * y + matrix[10] * z + matrix[o + 2];
    const w = matrix[3] * x + matrix[7] * y + matrix[11] * z + (matrix.length === 20 ? (matrix[19] || 1) : matrix[15]);
    if (Math.abs(w) < 1e-9) return null;
    px = nx / w; py = ny / w; pz = nz / w;
    // Exact local Jacobian of the perspective divide. A sprite spanning a
    // large z range still uses this affine approximation over its extent.
    a = (matrix[0] * w - nx * matrix[3]) / (w * w);
    b = (matrix[4] * w - nx * matrix[7]) / (w * w);
    d = (matrix[1] * w - ny * matrix[3]) / (w * w);
    e = (matrix[5] * w - ny * matrix[7]) / (w * w);
  }
  if (![px, py, pz, a, b, d, e].every(Number.isFinite) || (hasPerspective && (pz < -100 || pz > 100))) return null;
  if (ownerTransform) {
    const [oa, ob, oc, od, oe, of] = ownerTransform;
    const tx = oa * px + ob * py + oc;
    const ty = od * px + oe * py + of;
    const na = oa * a + ob * d, nb = oa * b + ob * e;
    const nd = od * a + oe * d, ne = od * b + oe * e;
    if (![tx, ty, na, nb, nd, ne].every(Number.isFinite)) return null;
    return { position: [tx, ty, pz], axes: [na, nb, 0, nd, ne, 0] };
  }
  return { position: [px, py, pz], axes: [a, b, 0, d, e, 0] };
}

/** Exact homogeneous quad corners [(u=0,v=0), (1,0), (0,1), (1,1)] relative
 * to the emitter anchor center for hardware 1/w perspective rasterization. */
export function projectParticleCorners(
  p: Particle,
  width: number,
  height: number,
  matrix?: readonly number[],
  baseTransform?: readonly [number, number, number, number, number, number],
  frac?: number,
): number[] | null {
  if (matrix?.length !== 16) return null;
  let px: number, py: number, pz: number, rot: number, sx: number, sy: number;
  if (frac !== undefined && !p.justSpawned && p.prevPosition && p.prevScale) {
    const t = clamp01(frac);
    px = p.prevPosition[0] + (p.position[0] - p.prevPosition[0]) * t;
    py = p.prevPosition[1] + (p.position[1] - p.prevPosition[1]) * t;
    pz = (p.prevPosition[2] ?? 0) + ((p.position[2] ?? 0) - (p.prevPosition[2] ?? 0)) * t;
    const r0 = p.prevRotation ?? p.rotation;
    rot = r0 + (p.rotation - r0) * t;
    sx = p.prevScale[0] + (p.scale[0] - p.prevScale[0]) * t;
    sy = p.prevScale[1] + (p.scale[1] - p.prevScale[1]) * t;
  } else {
    [px, py, pz = 0] = p.position;
    rot = p.rotation;
    sx = p.scale[0];
    sy = p.scale[1];
  }
  const hasPerspective = isPerspectiveMatrix(matrix);
  const nx0 = matrix[0] * px + matrix[4] * py + matrix[8] * pz + matrix[12];
  const ny0 = matrix[1] * px + matrix[5] * py + matrix[9] * pz + matrix[13];
  const nz0 = matrix[2] * px + matrix[6] * py + matrix[10] * pz + matrix[14];
  const nw0 = matrix[3] * px + matrix[7] * py + matrix[11] * pz + matrix[15];
  if (!Number.isFinite(nw0) || Math.abs(nw0) < 1e-6) return null;
  const sign = nw0 < 0 ? -1 : 1;
  const cx = nx0 / nw0, cy = ny0 / nw0, cz = nz0 / nw0;
  if (![cx, cy, cz].every(Number.isFinite) || (hasPerspective && (cz < -100 || cz > 100))) return null;
  const angle = rot * Math.PI / 180, c = Math.cos(angle), s = Math.sin(angle);
  const l00 = c * sx, l01 = s * sy, l10 = -s * sx, l11 = c * sy;
  const out: number[] = [];
  for (const [u, v] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
    const ox = (u - 0.5) * width, oy = (v - 0.5) * height;
    const lx = px + l00 * ox + l01 * oy;
    const ly = py + l10 * ox + l11 * oy;
    const nx = (matrix[0] * lx + matrix[4] * ly + matrix[8] * pz + matrix[12]) * sign;
    const ny = (matrix[1] * lx + matrix[5] * ly + matrix[9] * pz + matrix[13]) * sign;
    const nw = (matrix[3] * lx + matrix[7] * ly + matrix[11] * pz + matrix[15]) * sign;
    if (!Number.isFinite(nx) || !Number.isFinite(ny) || !Number.isFinite(nw) || nw <= 1e-6) return null;
    if (baseTransform) {
      const [ba, bb, bc, bd, be, bf] = baseTransform;
      out.push(ba * nx + bb * ny + bc * nw, bd * nx + be * ny + bf * nw, nw);
    } else {
      out.push(nx, ny, nw);
    }
  }
  return out;
}

/** Resolve a particle's transformed position, local sprite matrix and optional
 * homogeneous corners under both the particle set transform and owner transform. */
export function transformParticleSprite(
  p: Particle,
  width: number,
  height: number,
  specTransform?: readonly number[],
  ownerTransform?: readonly [number, number, number, number, number, number],
  frac?: number,
): {
  position: [number, number, number];
  transform?: [number, number, number, number, number, number];
  corners?: number[];
} | null {
  const sample = frac !== undefined ? interpolateParticle(p, frac) : undefined;
  const pos = sample ? sample.position : p.position;
  const rot = sample ? sample.rotation : p.rotation;
  const sx = sample ? sample.scale[0] : p.scale[0];
  const sy = sample ? sample.scale[1] : p.scale[1];
  const projected = projectParticle(pos, specTransform, ownerTransform);
  if (!projected) return null;
  let local: [number, number, number, number, number, number] | undefined;
  if (rot !== 0 || sx !== 1 || sy !== 1) {
    const angle = rot * Math.PI / 180, c = Math.cos(angle), s = Math.sin(angle);
    local = [c * sx, s * sy, 0, -s * sx, c * sy, 0];
  }
  const [pa, pb, , pd, pe] = projected.axes;
  const hasAxes = pa !== 1 || pb !== 0 || pd !== 0 || pe !== 1;
  let transform: [number, number, number, number, number, number] | undefined;
  if (local && hasAxes) {
    transform = [
      pa * local[0] + pb * local[3], pa * local[1] + pb * local[4], 0,
      pd * local[0] + pe * local[3], pd * local[1] + pe * local[4], 0,
    ];
  } else if (hasAxes) {
    transform = projected.axes;
  } else {
    transform = local;
  }
  const corners = specTransform?.length === 16
    ? projectParticleCorners(p, width, height, specTransform, ownerTransform, frac) ?? undefined
    : undefined;
  return {
    position: [projected.position[0], projected.position[1], projected.position[2]],
    transform,
    corners,
  };
}

function parseGradient(values: (number | string)[]) {
  const stops: { at?: number; color: string }[] = [];
  let next: number | undefined, loop = false;
  // Leading positions repeat the first color, including in a loop.
  let previous = values.find((v): v is string => typeof v === 'string' && v !== 'loop');
  for (const value of values) {
    if (typeof value === 'number') {
      if (!Number.isFinite(value)) continue;
      // A skipped color holds the previous one up to this position.
      if (next !== undefined && previous !== undefined) stops.push({ at: next, color: previous });
      next = value;
    } else if (value === 'loop') loop = true;
    else if (typeof value === 'string') {
      stops.push({ at: next, color: value });
      previous = value;
      next = undefined;
    }
  }
  if (next !== undefined && previous !== undefined) stops.push({ at: next, color: previous });
  if (!stops.length) return undefined;
  stops[0].at ??= 0;
  if (stops.length > 1 && stops[stops.length - 1].at === undefined) {
    stops[stops.length - 1].at = stops.reduce((max, stop) => Math.max(max, stop.at ?? 0), 1);
  }
  for (let i = 1; i < stops.length - 1;) {
    if (stops[i].at !== undefined) { i++; continue; }
    let end = i + 1;
    while (end < stops.length && stops[end].at === undefined) end++;
    const a = stops[i - 1].at!, b = stops[end].at!;
    for (let j = i; j < end; j++) stops[j].at = a + (b - a) * (j - i + 1) / (end - i + 1);
    i = end;
  }
  const first = stops[0].at!, last = stops[stops.length - 1].at!;
  // Explicit intervals wrap at their endpoints. Coincident stops (BYOND's
  // alternating stripes example) still have a period over the default range.
  const lo = last > first ? first : Math.min(0, first);
  const period = last > first ? last - first : Math.max(1, last) - lo;
  return { stops, first, loop, lo, period };
}

const gradients = new WeakMap<(number | string)[], ReturnType<typeof parseGradient>>();

/** Resolve gradient stops. A number with no following color repeats the
 * previous color at that position; omitted positions are evenly interpolated. */
export function particleColor(
  p: Pick<Particle, 'color'> & { prevColor?: string | number; justSpawned?: boolean },
  spec: ParticleSpec,
  frac?: number,
): string | undefined {
  let rawColor = p.color;
  if (frac !== undefined && !p.justSpawned && typeof p.color === 'number' && typeof p.prevColor === 'number') {
    rawColor = p.prevColor + (p.color - p.prevColor) * clamp01(frac);
  }
  if (typeof rawColor === 'string') return particleColorString(rawColor);
  if (!Number.isFinite(rawColor)) return undefined;
  const gradient = spec.gradient;
  const values = Array.isArray(gradient) ? gradient : gradient?.stops;
  if (!values?.length) return undefined;
  const space = gradient && !Array.isArray(gradient) ? gradient.space : 0;
  let gradientStops = gradients.get(values);
  if (!gradientStops) {
    gradientStops = parseGradient(values);
    if (!gradientStops) return undefined;
    gradients.set(values, gradientStops);
  }
  const { stops, first, loop, lo, period } = gradientStops;
  const value = loop ? lo + ((rawColor - lo) % period + period) % period : rawColor;
  if (value <= first) return particleColorString(stops[0].color);
  for (let i = 1; i < stops.length; i++) if (value <= stops[i].at!) {
    const left = stops[i - 1], right = stops[i], span = right.at! - left.at!;
    const color = interpolateColor(left.color, right.color, span ? (value - left.at!) / span : 1, space);
    return typeof color === 'string' ? color : undefined;
  }
  return particleColorString(stops[stops.length - 1].color);
}
