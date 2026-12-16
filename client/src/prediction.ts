import { stepGlide, type StepGlide } from './movement-glide.js';
import { glideAt } from './view.js';
import type { Atom, ViewMsg } from './protocol.js';
import { MAX_GRID_CELLS, wallAt } from './sight-grid.js';
export { wallAt };

function dense([,,,rank, name, app]: Atom) {
  if (app.density !== undefined) return !!app.density;
  const state = app.s ?? '';
  if (!rank) return !/floor|plating|space|carpet/i.test(name) &&
    (/wall|rock|mineral/i.test(name) || /walls|rwall|shuttle_wall/i.test(app.i ?? '') || /wall/i.test(state));
  return rank === 1 && (app.l ?? 0) >= 2.5 && !/open|broken|poster|sign|light/i.test(state + ' ' + name) &&
    (/airlock|blast door|firelock|grille|girder|barricade|reinforced window|fulltile window|glass wall|wall|table|locker|closet|vending|crate|canister|chair|cart|computer|console|machine|rack|tank/i.test(name) ||
      /[箱柜桌椅门墙窗罐机台车架]|气闸/.test(name));
}

export class TileWalkability {
  private cells: Uint8Array;
  constructor(private view: ViewMsg) {
    const size = (2 * view.rx + 1) * (2 * view.ry + 1);
    this.cells = new Uint8Array(view.rx >= 0 && view.ry >= 0 && size <= MAX_GRID_CELLS ? size : 0);
    for (const row of view.atoms) {
      const id = row[7] ?? row[0];
      if (id === view.mobId || id === view.eyeId || row[0] === view.mobId || row[0] === view.eyeId) continue;
      if (dense(row)) this.cells[this.index(row[1], row[2])] = 1;
    }
  }
  private index(x: number, y: number) {
    const v = this.view;
    if (Math.abs(x - v.cx) > v.rx || Math.abs(y - v.cy) > v.ry) return -1;
    return (y - v.cy + v.ry) * (2 * v.rx + 1) + x - v.cx + v.rx;
  }
  isBlocked(x: number, y: number) {
    return !!this.cells[this.index(x, y)] || wallAt(this.view, x, y);
  }
  canStep(x: number, y: number, dx: number, dy: number) {
    if (Math.abs(dx) > 1 || Math.abs(dy) > 1 || (x + dx | 0) !== x + dx || (y + dy | 0) !== y + dy) return false;
    return !!(dx || dy) && !this.isBlocked(x + dx, y + dy) &&
      !(dx && dy && this.isBlocked(x + dx, y) && this.isBlocked(x, y + dy));
  }
}

export const predictionTimeout = (rtt: number) => Math.max(220, Math.min(1500, rtt * 2 + 180));

const directions: Record<string, number> = {
  w:1,s:2,d:4,a:8,north:1,south:2,east:4,west:8,northeast:5,northwest:9,southeast:6,southwest:10,
  up:1,down:2,right:4,left:8,
};
export function movementMacro(line: string) {
  const match = /^\.?(?:(?:move|keydown|walk)[-_ ]*)?["']?([a-z]+)["']?$/i.exec(line.trim());
  const name = match?.[1].toLowerCase();
  return name && Object.hasOwn(directions,name) ? directions[name] : undefined;
}

function position(v?: ViewMsg): [number, number] {
  const [x,y] = v?.eyeStepFrac ?? v?.eyeStep ?? [0,0];
  return [(v?.cx ?? 0) + x / 32, (v?.cy ?? 0) + y / 32];
}

/** Keep authoritative view rows immutable. Only the eye's presentation is speculative. */
export class MovementPrediction {
  private pending: { macro:boolean; seq: number; dx: number; dy: number; at: number; x: number; y: number }[] = [];
  private view?: ViewMsg;
  private grid?: TileWalkability;
  private x = 0;
  private y = 0;
  private z?: number;
  private nextSeq = 1;
  allocateSeq() {
    const seq = this.nextSeq;
    this.nextSeq = ((seq + 1) >>> 0) || 1;
    return seq;
  }

  private allowed(x: number, y: number, dx: number, dy: number) {
    const a = Math.round(x), b = Math.round(y);
    const u = Math.round(x + dx) - a, v = Math.round(y + dy) - b;
    return !!(dx || dy) && ((!u && !v) || (this.grid ??= new TileWalkability(this.view!)).canStep(a,b,u,v));
  }

  private lastAck?: number;
  private pixelStride?: number;
  private lastGlideSize = 8;
  private blockedBump?: { x: number; y: number; dir: number; until: number };
  constructor(public bumpSuppressionMs = 0) {}
  private velX = 0;
  private velY = 0;
  private offsetX = 0;
  private offsetY = 0;
  private last = 0;
  private active = false;
  private glide?: StepGlide;
  timeout = 350;
  get pendingCount() { return this.pending.length; }
  get predictedTile() { return [this.x, this.y]; }
  get reconcileOffsetPx() { return [this.offsetX, this.offsetY]; }
  get stepGlide() { return this.glide; }
  get lastInputSeq() { return this.pending.at(-1)?.seq; }

  private snap() {
    this.pending.length = 0;
    this.active = false;
    this.glide = undefined;
    this.blockedBump = undefined;
    this.velX = this.velY = this.offsetX = this.offsetY = 0;
    [this.x,this.y] = position(this.view);
  }

  reconcile(v: ViewMsg | undefined, now: number, ackSeq?: number) {
    const prev = this.view;
    const reset = !v || !prev || prev.eyeId !== v.eyeId || prev.mobId !== v.mobId;
    if (reset) { this.lastAck = undefined; this.z = undefined; }
    // Serial arithmetic permits wrapping u32 sequences and repeated acks with server motion.
    if (ackSeq !== undefined) {
      if (this.lastAck !== undefined && ((ackSeq - this.lastAck) >>> 0) >= 0x80000000) return;
      this.lastAck = ackSeq;
    }
    this.view = v;
    if (reset || prev?.atoms !== v?.atoms || prev?.cx !== v?.cx || prev?.cy !== v?.cy ||
        prev?.rx !== v?.rx || prev?.ry !== v?.ry || prev?.sightTurfOpaque !== v?.sightTurfOpaque ||
        prev?.sightSolidOpaque !== v?.sightSolidOpaque || prev?.sightOpaque !== v?.sightOpaque) this.grid = undefined;
    const changedZ = this.z !== undefined && v?.cz !== undefined && v.cz !== this.z;
    this.z = v?.cz ?? this.z;
    if (reset || changedZ) { this.pixelStride=undefined; this.snap(); return; }

    const [vx,vy] = position(v);
    let [expectedX,expectedY] = position(prev);
    const [prevVx, prevVy] = [expectedX, expectedY];
    if (v.eyeGlide && v.eyeGlide > 0) this.lastGlideSize = v.eyeGlide;
    if (vx !== prevVx || vy !== prevVy) this.blockedBump = undefined;
    const firstPending = this.pending[0];
    // Learn pixel movement even on servers which only expose step_x/y.
    // Preserve it through a step wrap back to zero at the tile boundary.
    const travel = Math.max(Math.abs(vx-expectedX),Math.abs(vy-expectedY))*32;
    if (travel>0 && travel<32 && (v.eyeStepFrac || v.eyeStep)) this.pixelStride=travel;
    else if (travel===32 && !(v.eyeStepFrac ?? v.eyeStep)?.some(Boolean)) this.pixelStride=undefined;
    if (ackSeq !== undefined) {
      // The server acknowledges move packets. A DMF KeyDown is instead
      // retired when its predicted destination appears in the view.
      const reached = this.pending.findIndex(p=>p.macro && p.x===vx && p.y===vy);
      if (reached >= 0) {
        this.pending.splice(0,reached+1);
        expectedX=vx;
        expectedY=vy;
      }
      while (ackSeq && this.pending.length && ((ackSeq - this.pending[0].seq) >>> 0) < 0x80000000) {
        const move = this.pending.shift()!;
        expectedX = move.x;
        expectedY = move.y;
      }
    } else {
      const ack = this.pending.findIndex(p => p.x === vx && p.y === vy);
      if (ack >= 0) {
        this.pending.splice(0, ack + 1);
        expectedX = vx;
        expectedY = vy;
      } else if (expectedX !== vx || expectedY !== vy) {
        this.pending.length = 0;
      } else {
        this.pending = this.pending.filter(p => now - p.at <= this.timeout);
      }
    }
    if (Math.hypot(vx - expectedX, vy - expectedY) > 3) { this.snap(); return; }

    const oldX = this.x, oldY = this.y;
    this.x = vx;
    this.y = vy;
    let n = 0;
    for (const p of this.pending) {
      if (now - p.at > this.timeout || !this.allowed(this.x, this.y, p.dx, p.dy)) continue;
      this.pending[n++] = p;
      this.x += p.dx;
      this.y += p.dy;
      p.x = this.x;
      p.y = this.y;
    }
    this.pending.length = n;
    const dx = oldX - this.x, dy = oldY - this.y;
    if (!dx && !dy) return;
    // Server kept us on the same tile after an acknowledged move (e.g. Bump()
    // pushing a crate or hitting a closed door): suppress repeat shake in this direction.
    if (this.bumpSuppressionMs > 0 && ackSeq !== undefined && vx === prevVx && vy === prevVy && firstPending) {
      const bdir = (firstPending.dx > 0 ? 4 : firstPending.dx < 0 ? 8 : 0) |
        (firstPending.dy > 0 ? 1 : firstPending.dy < 0 ? 2 : 0);
      if (bdir) this.blockedBump = { x: vx, y: vy, dir: bdir, until: now + this.bumpSuppressionMs };
    }
    if (Math.hypot(dx, dy) > 3) {
      this.glide = undefined;
      this.velX = this.velY = this.offsetX = this.offsetY = 0;
    } else {
      // Keep the sampled glide and correction velocity continuous.
      this.offsetX += dx * 32;
      this.offsetY += dy * 32;
    }
  }

  predict(dir: number, now: number, glideSize = this.view?.eyeGlide ?? 0, tickMs = (this.view?.tl ?? .5) * 100, seq?: number, macro=false) {
    const v = this.view;
    if (!v || !Number.isFinite(now)) return false;
    const [vx, vy] = position(v);
    if (this.blockedBump && this.blockedBump.x === vx && this.blockedBump.y === vy &&
        this.blockedBump.dir === dir && now < this.blockedBump.until) {
      return false;
    }
    const stride = Math.min(32, v.stepSize || this.pixelStride || ((v.eyeStepFrac ?? v.eyeStep)?.some(Boolean) && glideSize > 0 ? glideSize : 32)) / 32;
    const dx = (Number(!!(dir & 4)) - Number(!!(dir & 8))) * stride;
    const dy = (Number(!!(dir & 1)) - Number(!!(dir & 2))) * stride;
    if (!(stride > 0) || !this.allowed(this.x, this.y, dx, dy)) return false;
    if (!this.active) this.last = now;
    this.active = true;
    this.x += dx;
    this.y += dy;
    const effGlide = glideSize > 0 ? glideSize : this.lastGlideSize;
    this.glide = glideSize < 0 ? undefined : stepGlide(this.glide, -dx, -dy, 32 / effGlide * tickMs, tickMs, now);
    if (this.pending.length === 64) this.pending.shift();
    this.pending.push({ macro, seq: seq ?? this.allocateSeq(), dx, dy, at: now, x: this.x, y: this.y });
    return true;
  }

  tickSmoothing(seconds: number) {
    if (!Number.isFinite(seconds) || seconds <= 0) return;
    // Analytic critically damped spring x(t) = (x0 + (v0 + w*x0)t) exp(-wt),
    // matching crates/dmrun-client-core/src/prediction.rs.
    const dt = Math.min(.25, seconds);
    const w = 16;
    const decay = Math.exp(-w * dt);
    const cx = (this.velX + w * this.offsetX) * dt;
    this.offsetX = (this.offsetX + cx) * decay;
    this.velX = (this.velX - w * cx) * decay;
    if (Math.abs(this.offsetX) < .001 && Math.abs(this.velX) < .02) this.offsetX = this.velX = 0;
    const cy = (this.velY + w * this.offsetY) * dt;
    this.offsetY = (this.offsetY + cy) * decay;
    this.velY = (this.velY - w * cy) * decay;
    if (Math.abs(this.offsetY) < .001 && Math.abs(this.velY) < .02) this.offsetY = this.velY = 0;
  }

  sample(now: number, authority?: StepGlide): [number, number] | undefined {
    if (!this.view) return;
    if (!this.active) {
      // Server-driven movement has its own renderer glide.
      this.velX = this.velY = this.offsetX = this.offsetY = 0;
      return;
    }
    if (this.pending.length && now - this.pending[0].at > this.timeout) this.reconcile(this.view, now);
    this.tickSmoothing((now - this.last) / 1000);
    this.last = Math.max(now, this.last);
    const [gx, gy] = glideAt(this.glide, now);
    const [vx,vy] = position(this.view);
    // Convert the predicted absolute pose to a delta against the sampled server pose.
    const [ax,ay] = glideAt(authority, now);
    const x = this.x - vx + (this.offsetX + gx - ax) / 32;
    const y = this.y - vy + (this.offsetY + gy - ay) / 32;
    if (!this.pending.length && !x && !y) {
      this.active = false;
      return;
    }
    return [x, y];
  }
}
