import type { GraphicsQuality } from './graphics-quality.js';
import { TILE } from './sprites.js';

const CAMERA_TRANSITION_RATE = 105; // inverse seconds
const MAX_CAMERA_JUMP = 4 * TILE;
const PULSE_MS = 180;

export function reducedMotion(): boolean {
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** The eye glide controls walking. A discrete center change eases monotonically,
 * so its transition cannot carry velocity through a stop or reversal. */
export class CameraFollow {
  private x = 0;
  private y = 0;
  private centerX = NaN;
  private centerY = 0;
  private lastSample: number | undefined;

  /** Set the authoritative center in pixels. A discontinuity forgets prior momentum. */
  setCenter(x: number, y: number, discontinuity = false): boolean {
    const snap = discontinuity || !Number.isFinite(this.centerX) ||
      Math.max(Math.abs(x - this.centerX), Math.abs(y - this.centerY)) > MAX_CAMERA_JUMP;
    this.centerX = x;
    this.centerY = y;
    if (snap) this.lastSample = undefined;
    return snap;
  }

  /** Screen translation relative to the authoritative view, in continuous map pixels. */
  sample(now: number, glideX: number, glideY: number, smooth: boolean, walking = false): [number, number] {
    const targetX = this.centerX - glideX, targetY = this.centerY - glideY;
    const elapsed = this.lastSample === undefined ? Infinity : Math.max(0, now - this.lastSample);
    this.lastSample = now;
    if (walking || !smooth || elapsed >= 250) {
      this.x = targetX;
      this.y = targetY;
    } else {
      const weight = -Math.expm1(-CAMERA_TRANSITION_RATE * elapsed / 1000);
      this.x += (targetX - this.x) * weight;
      this.y += (targetY - this.y) * weight;
      if (Math.abs(this.x - targetX) < .02) this.x = targetX;
      if (Math.abs(this.y - targetY) < .02) this.y = targetY;
    }
    return walking ? [glideX, glideY] : [this.centerX - this.x, this.centerY - this.y];
  }
}

export function clickPulseFrame(ageMs: number, reduce: boolean): { scale: number; opacity: number } | null {
  if (reduce || ageMs >= PULSE_MS) return null;
  const remaining = 1 - Math.max(0, ageMs) / PULSE_MS;
  return { scale: 1.4 - .85 * remaining ** 3, opacity: .75 * remaining ** 2 };
}

interface Pulse {
  node: HTMLSpanElement;
  started: number;
  position: () => [number, number];
}

export class MapFeedback {
  private pulses: Pulse[] = [];

  constructor(private layer: HTMLElement) {}

  /** position returns percentages of the view so the ring follows scaling and camera changes. */
  pulse(now: number, position: Pulse['position']) {
    if (reducedMotion()) return;
    if (this.pulses.length >= 6) this.pulses.shift()?.node.remove();
    const node = this.layer.ownerDocument.createElement('span');
    node.className = 'click-pulse';
    const pulse = { node, started: now, position };
    this.paintPulse(pulse, now, false);
    this.layer.append(node);
    this.pulses.push(pulse);
  }

  clearPulses() {
    for (const { node } of this.pulses) node.remove();
    this.pulses.length = 0;
  }

  private paintPulse(pulse: Pulse, now: number, reduce: boolean): boolean {
    const frame = clickPulseFrame(now - pulse.started, reduce);
    if (!frame) { pulse.node.remove(); return false; }
    const [left, top] = pulse.position();
    pulse.node.style.transform = `translate3d(${left}cqw, ${top}cqh, 0) translate(-50%, -50%) scale(${frame.scale})`;
    pulse.node.style.opacity = String(frame.opacity);
    return true;
  }

  update(now: number) {
    if (this.pulses.length) {
      const reduce = reducedMotion();
      this.pulses = this.pulses.filter(pulse => this.paintPulse(pulse, now, reduce));
    }
  }
}

export function wireBytes(data: string | ArrayBuffer): number {
  if (typeof data !== 'string') return data.byteLength;
  let bytes = 0;
  for (let i = 0; i < data.length; i++) {
    const code = data.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff && i + 1 < data.length) {
      const next = data.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) { bytes += 4; i++; }
      else bytes += 3;
    } else bytes += 3;
  }
  return bytes;
}

/** Follow the rAF timeline with a bounded phase/period filter. A real
 * missed refresh or a monitor change must still advance by elapsed time.
 * Never substitute callback execution time (it includes main-thread work). */
export class FrameClock {
  private previous = NaN;
  private sample = 0;
  private intervals = 0;
  private period = 0;

  at(stamp: number): number {
    const elapsed = stamp - this.previous;
    if (elapsed === 0) return this.sample;
    this.previous = stamp;
    const error = stamp - (this.sample + this.period);
    if (!(elapsed > 0 && elapsed <= 40) || !this.period ||
        Math.abs(error) > Math.min(5, this.period * 0.65)) {
      this.period = !this.period && elapsed > 0 && elapsed <= 40 ? elapsed : 0;
      this.intervals = 1;
      return this.sample = stamp;
    }
    // The mean of adjacent intervals cancels quantization at all interior
    // endpoints. Limit its memory and steer phase separately to avoid drift.
    this.intervals = Math.min(24, this.intervals + 1);
    this.period += (elapsed - this.period) / this.intervals;
    this.sample += this.period;
    this.sample += (stamp - this.sample) * 0.16;
    return this.sample;
  }
}

/** Advance on the original deadline grid. Late callbacks drop missed slots
 * instead of shifting the next deadline or doing catch-up renders. */
export class FramePacer {
  private deadline = 0;
  private period = 0;

  allows(now: number, limit: GraphicsQuality['fpsLimit']): boolean {
    const period = limit === 'vsync' || limit === 'uncapped' ? 0 : 1000 / Number(limit);
    if (this.period !== period || now - this.deadline > 250) this.deadline = now;
    this.period = period;
    if (!period) return true;
    // A rounded 16 ms callback on a 16.667 ms grid still owns this slot.
    const ahead = now + Math.min(3.5, period * 0.45) - this.deadline;
    if (ahead < 0) return false;
    this.deadline += (1 + Math.floor(ahead / period)) * period;
    return true;
  }
}

export interface PerformanceSample {
  fps: number;
  drawnFps: number;
  frameMs: number;
  drawMs: number;
  downlinkKB: number;
}

function smoothInterval(old: number, next: number, elapsed: number): number {
  return old > 0 ? old + (next - old) * -Math.expm1(-elapsed / 500) : next;
}

export class PerformanceMeter {
  private since?: number;
  private previousFrame?: number;
  private previousDraw?: number;
  private cadence = 0;
  private cost = 0;
  private draws = 0;
  private bytes = 0;

  reset(now?: number) {
    this.since = this.previousFrame = now;
    this.previousDraw = undefined;
    this.cadence = this.cost = this.draws = this.bytes = 0;
  }

  receive(bytes: number) { this.bytes += bytes; }

  frame(now: number, drawMs?: number): PerformanceSample | undefined {
    this.since ??= now;
    if (this.previousFrame !== undefined) {
      const dt = now - this.previousFrame;
      if (dt > 0) this.cadence = smoothInterval(this.cadence, dt, dt);
    }
    this.previousFrame = now;
    if (drawMs !== undefined) {
      this.draws++;
      const dt = now - (this.previousDraw ?? now);
      this.cost = smoothInterval(this.cost, drawMs, dt);
      this.previousDraw = now;
    }
    const elapsed = now - this.since;
    if (elapsed < 1000) return;
    const fps = this.cadence > 0 ? 1000 / this.cadence : 0;
    const sample = { fps, drawnFps: this.draws * 1000 / elapsed, frameMs: this.cadence, drawMs: this.draws ? this.cost : 0, downlinkKB: this.bytes / elapsed };
    this.bytes = this.draws = 0;
    this.since = now;
    return sample;
  }
}
