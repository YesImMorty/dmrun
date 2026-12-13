import type { TransportSample, ViewDelta, ViewMoveTrace, ViewMsg } from './protocol.js';
import { MovementTrace } from './movement-trace.js';
import { TILE } from './sprites.js';

type MotionView = Pick<ViewMsg | ViewDelta, 'cx' | 'cy' | 'cz' | 'eyeId' | 'mobId' | 'eyeStep' | 'wt' | 'moveTrace' | 'transportCapture' | 'transportSeq'>;

function pose(view: MotionView | undefined | null) {
  if (!view) return;
  const sx = view.eyeStep?.[0] ?? 0, sy = view.eyeStep?.[1] ?? 0;
  return { cx: view.cx, cy: view.cy, cz: view.cz, mobId: view.mobId, eyeId: view.eyeId, sx, sy,
    x: view.cx * TILE + sx, y: view.cy * TILE + sy };
}

function directionMask(dx: number, dy: number): number {
  return (dx > 0 ? 4 : dx < 0 ? 8 : 0) | (dy > 0 ? 1 : dy < 0 ? 2 : 0);
}

export type MovementFrameDecision = 'paced' | 'initializing' | 'backpressure' | 'stationary'
  | 'awaiting-step' | 'between-pixels' | 'motion' | 'scene';

function displacement(after: number, before: number | undefined) {
  if (before === undefined) return undefined;
  const delta = after - before;
  return Math.abs(delta) <= 128 ? delta : undefined;
}

export interface SlowFrameStages {
  beforeCameraMs: number;
  assetsMs: number;
  hoverMs: number;
  gpuPipelineMs: number;
  gpuGraphMs: number;
  gpuPresentMs: number;
  canvasMs: number;
  maptextMs: number;
}

// These flags describe a discontinuity without serializing either side's identity or position.
const enum ViewReset {
  Initial = 1,
  Eye = 2,
  Mob = 4,
  Layer = 8,
  Teleport = 16,
}

const MOVE_PATHS: readonly ViewMoveTrace['path'][] = ['pixel-in-cell', 'pixel-cross', 'grid', 'other'];

interface ViewDetail {
  sample: number;
  tile?: [number, number];
  step?: [number, number];
  worldGapMs?: number;
  reset?: number;
  path?: ViewMoveTrace['path'];
  moveSeq?: number;
}

export type CameraGlideSample = 'none' | 'prior' | 'anchor' | 'slide' | 'settled';

interface CameraDetail {
  sample: number;
  rafFromViewMs: number;
  previousRafFromViewMs?: number;
  glideActive: boolean;
  glideSample?: CameraGlideSample;
  path: 'phase-relay' | 'rounded';
  phase?: [number, number];
}

export interface SocketReceipt {
  owner: MovementTelemetry;
  seq: number;
  socketMs: number;
  compressed: boolean;
}

function validSequence(seq: number | undefined): seq is number {
  return seq !== undefined && Number.isInteger(seq) && seq > 0 && seq <= 0xffffffff;
}

let nextCapture = 0;

interface ViewDelivery {
  seq: number;
  socketMs: number;
  textReadyMs: number;
  transportSeq?: number;
}

type TraceEvent =
  | { type: 'hold'; direction: number }
  | { type: 'ws-callback'; compressed: boolean; socketSeq: number }
  | { type: 'transport-flush'; transport: TransportSample }
  | { type: 'view-applied'; rescued?: true; transportSeq?: number; delivery?: ViewDelivery; dx?: number; dy?: number; positionGapMs?: number; worldGapMs?: number; viewDetail?: ViewDetail }
  | { type: 'callback'; frame: number; paced: boolean }
  | { type: 'camera-sample'; frame: number; dx?: number; dy?: number; pendingMs: number; cameraDetail?: CameraDetail }
  | { type: 'client-submit'; frame: number; dx?: number; dy?: number; pendingMs: number }
  | ({ type: 'slow-frame'; frame: number; backend: 'canvas' | 'webgl' | 'webgpu'; totalMs: number; afterCameraMs: number } & SlowFrameStages)
  | { type: 'no-submit'; frame: number; reason: MovementFrameDecision };

type TraceEntry = TraceEvent & { msFromStart: number; segment: number; direction: number };

export class MovementTelemetry {
  readonly transportCapture = ++nextCapture;
  private lastFlushSeq = 0;
  private direction = 0;
  private socketSeq = 0;
  private readonly deliveries = new WeakMap<MotionView, ViewDelivery>();
  private readonly rescuedViews = new WeakSet<MotionView>();
  private previous: ReturnType<typeof pose>;
  private start = 0;
  private end = 0;
  private lastView = 0;
  private lastPosition = 0;
  private lastPositionWt: number | undefined;
  private lastCamera = 0;
  private cameraX: number | undefined;
  private cameraY: number | undefined;
  private pending = 0;
  private longestViewGap = 0;
  private longestPositionGap = 0;
  private positionWorldGap: number | undefined;
  private longestCameraGap = 0;
  private longestPending = 0;
  private coalesced = 0;
  private watchCallbacks = 0;
  private pacedCallbacks = 0;
  private submissions = 0;

  readonly trace = new MovementTrace<TraceEntry>();
  private segment = 0;
  private frame = 0;
  private sampledX: number | undefined;
  private sampledY: number | undefined;
  private lastRaf: number | undefined;
  private lastDetailedViewWt: number | undefined;
  private detailSerial = 0;
  private pendingDetail?: { sample: number; applyAt: number; precedingRaf?: number; remaining: number };

  get samplingViewDetail(): boolean { return !!this.pendingDetail && this.direction !== 0; }

  private noteViewDetail(now: number, detail: Omit<ViewDetail, 'sample'>): ViewDetail {
    const sample = ++this.detailSerial;
    this.pendingDetail = { sample, applyAt: now, precedingRaf: this.lastRaf, remaining: 2 };
    return { sample, ...detail };
  }

  constructor(private readonly openedAt = 0, private readonly actualRenderer?: () => string | undefined) {}

  get timingFrame(): boolean { return this.direction !== 0; }

  slowFrame(now: number, backend: 'canvas' | 'webgl' | 'webgpu', totalMs: number,
    afterCameraMs: number, stages: SlowFrameStages) {
    if (!this.direction || totalMs < 24) return;
    this.record(now, {
      type: 'slow-frame', frame: this.frame, backend, totalMs, afterCameraMs,
      beforeCameraMs: stages.beforeCameraMs, assetsMs: stages.assetsMs, hoverMs: stages.hoverMs,
      gpuPipelineMs: stages.gpuPipelineMs, gpuGraphMs: stages.gpuGraphMs, gpuPresentMs: stages.gpuPresentMs,
      canvasMs: stages.canvasMs, maptextMs: stages.maptextMs,
    });
  }

  private record(now: number, event: TraceEvent) {
    this.trace.append({ direction: this.direction, ...event,
      msFromStart: this.elapsed(now), segment: this.direction ? this.segment : 0 });
  }

  elapsed(now: number) {
    return Math.round(Math.max(0, now - this.openedAt) * 100) / 100;
  }

  setUpload(enabled: boolean) {
    this.trace.setUpload(enabled, this.openedAt);
  }

  exportTrace(now: number) {
    const renderer = this.actualRenderer?.();
    return this.trace.download(this.elapsed(now),
      renderer === 'canvas' || renderer === 'webgl' || renderer === 'webgpu' ? renderer : undefined);
  }

  socketCallback(now: number, compressed: boolean) {
    const seq = ++this.socketSeq;
    this.record(now, { type: 'ws-callback', compressed, socketSeq: seq });
    return { owner: this, seq, socketMs: this.elapsed(now), compressed };
  }

  viewTextReady(view: MotionView, receipt: SocketReceipt, readyAt: number) {
    // A queued record can outlive a closed panel. Never join two F3 sessions.
    if (receipt.owner !== this) return;
    this.deliveries.set(view, { seq: receipt.seq, socketMs: receipt.socketMs,
      textReadyMs: receipt.compressed ? this.elapsed(readyAt) : receipt.socketMs,
      transportSeq: view.transportCapture === this.transportCapture && validSequence(view.transportSeq)
        ? view.transportSeq : undefined });
  }

  viewRescued(view: MotionView) {
    this.rescuedViews.add(view);
  }

  transportFlushed(now: number, capture: number, samples: TransportSample[]) {
    if (capture !== this.transportCapture || !Array.isArray(samples) || samples.length > 128) return;
    for (const sample of samples) {
      if (!sample || typeof sample !== 'object') continue;
      const { seq, generatedMs, enqueuedMs, writeStartMs, encodedMs, flushedMs } = sample;
      if (!validSequence(seq) || seq <= this.lastFlushSeq ||
          ![generatedMs, enqueuedMs, writeStartMs, encodedMs, flushedMs].every(Number.isFinite) ||
          !(0 <= generatedMs && generatedMs <= enqueuedMs && enqueuedMs <= writeStartMs &&
            writeStartMs <= encodedMs && encodedMs <= flushedMs && flushedMs <= 86_400_000)) continue;
      this.lastFlushSeq = seq;
      this.record(now, { type: 'transport-flush', transport: { seq, generatedMs, enqueuedMs, writeStartMs, encodedMs, flushedMs } });
    }
  }

  sampleCamera(now: number, x: number, y: number, rafAt?: number, glideActive = false,
    phase?: [number, number], glideSample?: CameraGlideSample) {
    if (!this.direction) return;
    const dx = displacement(x, this.sampledX);
    const dy = displacement(y, this.sampledY);
    this.sampledX = x;
    this.sampledY = y;
    const detail = this.pendingDetail;
    let cameraDetail: CameraDetail | undefined;
    if (detail && rafAt !== undefined && now - detail.applyAt <= 250) {
      const offset = (at: number) => Math.round((at - detail.applyAt) * 10) / 10;
      const preceding = detail.precedingRaf;
      cameraDetail = { sample: detail.sample, rafFromViewMs: offset(rafAt),
        previousRafFromViewMs: preceding !== undefined && preceding <= detail.applyAt && detail.applyAt - preceding <= 1000
          ? offset(preceding) : undefined,
        glideActive, glideSample, path: phase ? 'phase-relay' : 'rounded', phase };
      if (--detail.remaining === 0) this.pendingDetail = undefined;
    } else this.pendingDetail = undefined;
    this.record(now, { type: 'camera-sample', frame: this.frame, dx, dy,
      pendingMs: this.pending ? now - this.pending : 0, cameraDetail });
  }

  skipSubmit(now: number, reason: MovementFrameDecision) {
    if (this.direction) this.record(now, { type: 'no-submit', frame: this.frame, reason });
  }

  hold(now: number, direction: number, view?: MotionView | null) {
    if (direction === this.direction) return;
    if (!direction) this.record(now, { type: 'hold', direction: 0 });
    this.direction = direction;
    if (!direction) {
      if (!this.start) return;
      this.end = now;
      if (this.pending) this.longestPending = Math.max(this.longestPending, now - this.pending);
      this.pending = 0;
      this.pendingDetail = undefined;
      return;
    }
    this.segment++;
    this.record(now, { type: 'hold', direction });
    this.sampledX = this.sampledY = undefined;
    this.previous = pose(view);
    this.lastDetailedViewWt = view?.wt;
    this.pendingDetail = undefined;
    this.start = this.lastView = this.lastPosition = this.lastCamera = now;
    this.end = this.pending = this.coalesced = this.submissions = 0;
    this.watchCallbacks = this.pacedCallbacks = 0;
    this.longestViewGap = this.longestPositionGap = this.longestCameraGap = this.longestPending = 0;
    this.cameraX = this.cameraY = this.lastPositionWt = this.positionWorldGap = undefined;
  }

  callback(now: number, paced: boolean, rafAt = now) {
    this.lastRaf = rafAt;
    this.record(now, { type: 'callback', frame: ++this.frame, paced });
    if (!this.direction) return;
    this.watchCallbacks++;
    if (paced) this.pacedCallbacks++;
  }

  receive(now: number, view: MotionView, wireView: MotionView = view) {
    const receipt = this.deliveries.get(wireView);
    const delivery = receipt && { seq: receipt.seq, socketMs: receipt.socketMs, textReadyMs: receipt.textReadyMs };
    const transportSeq = receipt?.transportSeq;
    const rescued = this.rescuedViews.has(wireView) ? true : undefined;
    if (!this.direction) {
      this.record(now, { type: 'view-applied', delivery, transportSeq, rescued });
      return;
    }
    const before = this.previous;
    const after = pose(view)!;
    const reset = !before ? ViewReset.Initial :
      (before.eyeId !== view.eyeId ? ViewReset.Eye : 0)
      | (before.mobId !== view.mobId ? ViewReset.Mob : 0)
      | (before.cz !== view.cz ? ViewReset.Layer : 0)
      | (Math.max(Math.abs(view.cx - before.cx), Math.abs(view.cy - before.cy)) > 1 ? ViewReset.Teleport : 0);
    if (!before || reset) {
      const direction = this.direction;
      this.hold(now, 0);
      this.hold(now, direction, view);
      this.record(now, { type: 'view-applied', delivery, transportSeq, rescued, viewDetail: this.noteViewDetail(now, { reset }) });
      return;
    }
    this.previous = after;
    this.longestViewGap = Math.max(this.longestViewGap, now - this.lastView);
    this.lastView = now;
    const dx = displacement(after.x, before.x), dy = displacement(after.y, before.y);
    let viewDetail: ViewDetail | undefined;
    const tileX = (after.cx - before.cx) * TILE, tileY = (after.cy - before.cy) * TILE;
    const stepX = displacement(after.sx, before.sx), stepY = displacement(after.sy, before.sy);
    if (stepX !== undefined && stepY !== undefined && (tileX || tileY || stepX || stepY)) {
      const prev = this.lastDetailedViewWt;
      const worldGapMs = view.wt !== undefined && prev !== undefined ? (view.wt - prev) * 100 : undefined;
      const move = view.moveTrace;
      const matched = move && Number.isInteger(move.seq) && move.seq > 0 && move.seq <= 0xffffffff
        && MOVE_PATHS.includes(move.path)
        && dx !== undefined && dy !== undefined
        && Math.abs(move.dx - dx) < .001 && Math.abs(move.dy - dy) < .001 ? move : undefined;
      viewDetail = this.noteViewDetail(now, { tile: [tileX, tileY], step: [stepX, stepY], worldGapMs,
        path: matched?.path, moveSeq: matched?.seq });
      this.lastDetailedViewWt = view.wt;
    }
    if (!(directionMask(after.x - before.x, after.y - before.y) & this.direction)) {
      this.record(now, { type: 'view-applied', delivery, transportSeq, rescued, dx, dy, viewDetail });
      return;
    }
    const gap = now - this.lastPosition;
    const worldGap = view.wt !== undefined && this.lastPositionWt !== undefined ? (view.wt - this.lastPositionWt) * 100 : undefined;
    this.record(now, { type: 'view-applied', delivery, transportSeq, rescued, dx, dy, positionGapMs: gap, worldGapMs: worldGap, viewDetail });
    this.lastPositionWt = view.wt;
    this.lastPosition = now;
    if (gap > this.longestPositionGap) {
      this.longestPositionGap = gap;
      this.positionWorldGap = worldGap;
    }
    if (this.pending) this.coalesced++;
    else this.pending = now;
  }

  submit(now: number, x: number, y: number) {
    if (!this.direction) return;
    this.submissions++;
    const beforeX = this.cameraX, beforeY = this.cameraY;
    this.cameraX = x;
    this.cameraY = y;
    this.record(now, { type: 'client-submit', frame: this.frame,
      dx: displacement(x, beforeX), dy: displacement(y, beforeY),
      pendingMs: this.pending ? now - this.pending : 0 });
    if (beforeX === undefined || beforeY === undefined || !(directionMask(x - beforeX, y - beforeY) & this.direction)) return;
    this.longestCameraGap = Math.max(this.longestCameraGap, now - this.lastCamera);
    this.lastCamera = now;
    if (this.pending) {
      this.longestPending = Math.max(this.longestPending, now - this.pending);
      this.pending = 0;
    }
  }

  sample(now: number) {
    if (!this.start || now - (this.end || now) > 6_000) return;
    const until = this.end || now;
    const positionAge = until - this.lastPosition, viewAge = until - this.lastView;
    const positionGap = Math.max(this.longestPositionGap, positionAge);
    return {
      active: !this.end,
      viewGap: Math.max(this.longestViewGap, viewAge),
      positionGap,
      positionWorldGap: positionAge > this.longestPositionGap ? undefined : this.positionWorldGap,
      cameraGap: Math.max(this.longestCameraGap, until - this.lastCamera),
      pending: Math.max(this.longestPending, this.pending ? until - this.pending : 0),
      coalesced: this.coalesced,
      callbacks: this.watchCallbacks,
      paced: this.pacedCallbacks,
      submissions: this.submissions,
    };
  }
}
