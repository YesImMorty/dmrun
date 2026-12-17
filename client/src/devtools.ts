import type { ViewQuicStatus } from './view-rescue.js';
import { MovementTelemetry } from './movement-telemetry.js';
import type { WebGPUStatus } from './gpu-info.js';
import { $ } from './dom.js';
import { serverPath } from './server-path.js';
import type { App, InspectReplyMsg, ServerMsg, ServerStatsMsg } from './protocol.js';
import type { DrawOp } from './sprites.js';
import { onLocaleChange, playerSettings, rendererName, setPlayerMetrics, store, text, webgpuStatusText, type RendererPreference, type CanvasFallbackReason } from './shell.js';

export interface PlaneNodeSummary {
  plane: number;
  sprites: number;
  target?: string;
  blend: number;
  filters: string[];
  sources: string[];
}

export interface TelemetrySnapshot {
  backend: string;
  fps: number;
  drawnFps: number;
  frameMs: number;
  kbps: number;
  deltaSavedPct: number;
  sprites: number;
  emitters: number;
  maptexts: number;
  server: ServerStatsMsg | null;
}

const BLEND_NAMES = ['inspBlendDefault', 'inspBlendIcon', 'inspBlendUnderlay', 'inspBlendAdd', 'inspBlendMultiply', 'inspBlendSubtract'] as const;

/** Summarize active planes, sprite counts, render-target dependencies, and filters. */
export function summarizePlaneGraph(ops: readonly DrawOp[], masters: ReadonlyMap<number, App>): PlaneNodeSummary[] {
  const byPlane = new Map<number, PlaneNodeSummary>();
  const ensure = (plane: number): PlaneNodeSummary => {
    let row = byPlane.get(plane);
    if (!row) {
      row = { plane, sprites: 0, blend: 0, filters: [], sources: [] };
      byPlane.set(plane, row);
    }
    return row;
  };
  for (const [plane, master] of masters) {
    const row = ensure(plane);
    row.target = master.rt || undefined;
    row.blend = master.b ?? 0;
    if (master.rs && !row.sources.includes(master.rs)) row.sources.push(master.rs);
    for (const f of master.filters ?? []) {
      const name = f.type || 'filter';
      if (!row.filters.includes(name)) row.filters.push(name);
      if (f.render_source && !row.sources.includes(f.render_source)) row.sources.push(f.render_source);
    }
  }
  for (const op of ops) {
    const row = ensure(op.plane);
    row.sprites++;
    for (const f of op.filters ?? []) {
      if (f.render_source && !row.sources.includes(f.render_source)) row.sources.push(f.render_source);
    }
  }
  return [...byPlane.values()].sort((a, b) => a.plane - b.plane);
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string, content?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (content !== undefined) node.textContent = content;
  return node;
}

function kvRow(grid: HTMLElement, key: string, value: string) {
  grid.append(el('span', 'k', key), el('span', 'v', value));
}

function buildAppearanceTree(container: HTMLElement, app: App, label: string, depth = 0) {
  const details = document.createElement('details');
  if (depth < 1) details.open = true;
  const parts = [label];
  if (app.i) parts.push(`${app.i}:${app.s ?? ''}`);
  else if (app.s) parts.push(text('inspectorState', { state: app.s }));
  if (app.p !== undefined && app.p !== 0) parts.push(`p=${app.p}`);
  if (app.l !== undefined) parts.push(`l=${app.l}`);
  if (app.rt) parts.push(`rt=${app.rt}`);
  if (app.rs) parts.push(`rs=${app.rs}`);
  details.append(el('summary', undefined, parts.join(' ')));
  const summaryFields: Record<string, unknown> = { ...app };
  delete summaryFields.o;
  delete summaryFields.u;
  if (Object.keys(summaryFields).length) {
    details.append(el('pre', 'insp-pre', JSON.stringify(summaryFields, null, 2)));
  }
  app.u?.forEach((u, i) => buildAppearanceTree(details, u, text('inspUnderlay', { index: i }), depth + 1));
  app.o?.forEach((o, i) => buildAppearanceTree(details, o, text('inspOverlay', { index: i }), depth + 1));
  container.append(details);
}

const localTime = new Intl.DateTimeFormat('sv-SE', {
  year: 'numeric', month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23',
  timeZoneName: 'shortOffset',
});

function formatTraceTime(at: number) {
  return localTime.format(performance.timeOrigin + at);
}

function formatTraceOffset(ms: number) {
  const seconds = Math.floor(ms / 1000);
  const minutes = String(Math.floor(seconds / 60)).padStart(2, '0');
  const remainder = String(seconds % 60).padStart(2, '0');
  const fraction = String(Math.floor(ms % 1000)).padStart(3, '0');
  return `+${minutes}:${remainder}.${fraction}`;
}

/** Client-side performance telemetry HUD (F3) and live atom/pipeline inspector (F4). */
class TimestampRing {
  private buf: Float64Array;
  private head = 0;
  private count = 0;
  constructor(capacity = 512) { this.buf = new Float64Array(capacity); }
  get length(): number { return this.count; }
  push(value: number): void {
    const cap = this.buf.length;
    if (this.count === cap) {
      const next = new Float64Array(cap * 2);
      const first = cap - this.head;
      next.set(this.buf.subarray(this.head), 0);
      next.set(this.buf.subarray(0, this.head), first);
      this.buf = next;
      this.head = 0;
    }
    this.buf[(this.head + this.count) % this.buf.length] = value;
    this.count++;
  }
  pruneBefore(cutoff: number): void {
    const cap = this.buf.length;
    while (this.count > 0 && this.buf[this.head] < cutoff) {
      this.head = (this.head + 1) % cap;
      this.count--;
    }
  }
  intervals(): number[] {
    if (this.count <= 1) return [];
    const cap = this.buf.length;
    const out = new Array<number>(this.count - 1);
    let prev = this.buf[this.head];
    for (let i = 1; i < this.count; i++) {
      const cur = this.buf[(this.head + i) % cap];
      out[i - 1] = cur - prev;
      prev = cur;
    }
    return out;
  }
}

export class DevTools {
  private hud = $('telemetry');
  private telemetryBody = el('div', 'tel-body');
  private traceDownload = el('button', 'tel-download');
  private traceDownloadFailed = false;
  private traceShareControl = el('label', 'tel-share');
  private traceShare = el('input');
  private movementUploadAvailable?: boolean;
  private traceShareLabel = el('span');
  private traceShareHint = el('div', 'tel-share-hint');
  private traceStatus = el('div', 'tel-share-status');
  private traceReceipt = el('div', 'tel-share-receipt');
  private traceIdLabel = el('div', 'tel-k');
  private traceId = el('code', 'tel-share-id');
  private traceStart = el('div');
  private traceAck = el('div', 'tel-share-ack');
  private traceProgress = el('div', 'tel-share-progress');
  private drawer = $('inspector');
  private btnTel = $<HTMLButtonElement>('btn-telemetry');
  private btnInsp = $<HTMLButtonElement>('btn-inspector');

  private telemetryOpen = false;
  movement?: MovementTelemetry;
  private inspectorOpen = false;
  private developerMode = false;
  private pickMode = false;
  private tab: 'atom' | 'vars' | 'graph' = 'atom';
  private varsQuery = '';

  private packetSamples: { at: number; bytes: number }[] = [];
  private firstPacket = 0;
  private deltaChangedRows = 0;
  private deltaTotalRows = 0;
  private rafTimes = new TimestampRing();
  private drawTimes = new TimestampRing();
  private lastDrawMs = 0;
  private lastHudPaint = 0;
  private lastBadgePaint = -Infinity;
  private lastGraphPaint = 0;

  private backend = 'canvas';
  private sprites = 0;
  private emitters = 0;
  private maptexts = 0;
  private server: ServerStatsMsg | null = null;
  private inspected: InspectReplyMsg | null = null;
  private pendingId: number | null = null;

  constructor(
    private send: (msg: object) => void,
    private graphSource: () => { ops: readonly DrawOp[]; masters: ReadonlyMap<number, App>; map: HTMLCanvasElement; output: HTMLCanvasElement; preference?: RendererPreference; webgpu?: WebGPUStatus; gpuMs?: number; localLightingBytes?: number },
    private readonly quicStatus?: () => ViewQuicStatus,
    private readonly native = false,
  ) {
    const q = new URLSearchParams(location.search);
    this.traceDownload.type = 'button';
    this.traceDownload.addEventListener('click', () => void this.downloadMovementTrace());
    this.traceShare.type = 'checkbox';
    this.traceShareHint.id = 'tel-share-hint';
    this.traceShare.setAttribute('aria-describedby', this.traceShareHint.id);
    this.traceShare.addEventListener('change', () => {
      this.movement?.setUpload(this.traceShare.checked);
      this.renderTelemetry(true);
    });
    window.addEventListener('pagehide', event => {
      this.traceShare.checked = false;
      this.movement?.setUpload(false);
      if (!event.persisted) this.movement?.trace.close();
    });
    this.traceShareControl.hidden = true;
    this.traceShareHint.hidden = true;
    this.traceShareControl.append(this.traceShare, this.traceShareLabel);
    this.traceReceipt.hidden = true;
    this.traceReceipt.append(this.traceIdLabel, this.traceId, this.traceStart, this.traceProgress, this.traceAck);
    this.hud.append(this.telemetryBody, this.traceReceipt, this.traceDownload, this.traceShareControl, this.traceShareHint, this.traceStatus);
    this.btnTel.addEventListener('click', () => this.toggleTelemetry());
    this.btnInsp.addEventListener('click', () => this.toggleInspector());
    onLocaleChange(() => this.refreshLocale());
    this.developerMode = playerSettings().display.developerMode;
    if (!native && (q.get('telemetry') === '1' || (this.developerMode && store.get('telemetry') === '1'))) this.setTelemetry(true);
    if (!native && q.get('inspector') === '1') this.setInspector(true);
    this.syncToolbarVisibility();
  }

  setDeveloperMode(enabled: boolean) {
    const wasEnabled = this.developerMode;
    this.developerMode = enabled;
    if (wasEnabled && !enabled) {
      if (this.telemetryOpen) this.setTelemetry(false);
      if (this.inspectorOpen) this.setInspector(false);
    }
    this.syncToolbarVisibility();
  }

  private syncToolbarVisibility() {
    this.btnTel.hidden = !(this.developerMode || this.telemetryOpen);
    this.btnInsp.hidden = !(this.developerMode || this.inspectorOpen);
  }

  get isTelemetryOpen(): boolean { return this.telemetryOpen; }

  get isInspectorOpen(): boolean {
    return this.inspectorOpen;
  }

  shouldInterceptClick(ev: MouseEvent): boolean {
    return this.inspectorOpen && (this.pickMode || ev.altKey);
  }

  toggleTelemetry(force?: boolean) {
    this.setTelemetry(force ?? !this.telemetryOpen);
  }

  private setTelemetry(open: boolean) {
    this.telemetryOpen = open;
    if (open && !this.movement) {
      this.movement = new MovementTelemetry(performance.now(), () => this.graphSource().map.dataset.renderer);
      this.send({ t: 'movement_trace', enabled: true, transportCapture: this.movement.transportCapture });
      void this.probeMovementUpload(this.movement);
    } else if (!open) {
      this.movementUploadAvailable = undefined;
      this.traceShare.checked = false;
      this.traceDownloadFailed = false;
      if (this.movement) this.send({ t: 'movement_trace', enabled: false });
      this.movement?.trace.close();
      this.movement = undefined;
    }
    this.hud.hidden = !open;
    this.btnTel.classList.toggle('on', open);
    this.btnTel.setAttribute('aria-pressed', String(open));
    this.syncToolbarVisibility();
    store.set('telemetry', open ? '1' : '0');
    if (open) {
      this.send({ t: 'telemetry' });
      this.renderTelemetry(true);
    }
  }

  private async probeMovementUpload(movement: MovementTelemetry) {
    // The mounted endpoint is write-only and returns 405 to a probe. Older
    // runtimes return 404. Probe again on each new F3 session after a reboot.
    const available = await fetch(serverPath('/api/diagnostics/movement'), {
      method: 'HEAD', credentials: 'omit', referrerPolicy: 'no-referrer',
      cache: 'no-store', redirect: 'error', signal: AbortSignal.timeout(4000),
    }).then(response => response.status === 405, () => false);
    if (this.movement !== movement) return;
    this.movementUploadAvailable = available;
    this.renderTelemetry(true);
  }

  toggleInspector(force?: boolean) {
    this.setInspector(force ?? !this.inspectorOpen);
  }

  private nativeGraph?: PlaneNodeSummary[];
  private atomInput = '';
  private refreshId?: number;
  private nativeSelection = 0;

  recordPlanes(msg: import('./native-bridge.js').InspectPlanesMsg) {
    if (!this.inspectorOpen) return;
    this.nativeSelection = msg.id;
    this.nativeGraph = msg.graph.map(row => {
      const sources = new Set<string>();
      if (row.source) sources.add(row.source);
      for (const f of row.filters ?? []) if (f.render_source) sources.add(f.render_source);
      return { plane: row.plane, sprites: 0, target: row.target ?? undefined, blend: row.blend,
        filters: (row.filters ?? []).map(f => f.type ?? 'filter'), sources: [...sources] };
    });
    if (this.tab === 'graph') this.renderInspector();
  }

  private refreshInspector() {
    if (!this.native) this.send({ t: 'telemetry' });
    else this.send({ t: 'inspect', id: this.nativeSelection });
  }

  private setInspector(open: boolean) {
    if (this.refreshId !== undefined) window.clearInterval(this.refreshId);
    this.refreshId = undefined;
    if (this.native && open) this.refreshId = window.setInterval(() => this.refreshInspector(), 1500);
    if (!open && this.native) {
      this.inspected = this.server = null;
      this.nativeSelection = 0;
      this.atomInput = '';
      this.nativeGraph = undefined;
    }
    this.inspectorOpen = open;
    this.drawer.hidden = !open;
    this.btnInsp.classList.toggle('on', open);
    this.btnInsp.setAttribute('aria-pressed', String(open));
    this.syncToolbarVisibility();
    if (!open) {
      this.pickMode = false;
      if (this.drawer.contains(document.activeElement)) {
        if (!this.btnInsp.hidden) this.btnInsp.focus();
        else document.getElementById('view')?.focus({ preventScroll: true });
      }
    } else {
      this.refreshInspector();
      this.renderInspector();
    }
  }

  inspectId(id: number) {
    if (!id) return;
    if (!this.inspectorOpen) this.setInspector(true);
    if (this.native) this.nativeSelection = id;
    this.pendingId = id;
    this.tab = 'atom';
    this.send({ t: 'inspect', id });
    this.renderInspector();
  }

  recordPacket(byteLength: number, msg: ServerMsg) {
    const now = performance.now();
    this.expirePackets(now);
    this.packetSamples.push({ at: now, bytes: byteLength });
    if (msg.t === 'view_delta') {
      const total = msg.atom_order.length + msg.screen_order.length;
      const changed = msg.atoms.length + msg.screen.length;
      if (total > 0) {
        this.deltaTotalRows = this.deltaTotalRows * 0.8 + total;
        this.deltaChangedRows = this.deltaChangedRows * 0.8 + changed;
      }
    } else if (msg.t === 'view') {
      const total = msg.atoms.length + msg.screen.length;
      if (total > 0) {
        this.deltaTotalRows = this.deltaTotalRows * 0.8 + total;
        this.deltaChangedRows = this.deltaChangedRows * 0.8 + total;
      }
    }
  }

  private expirePackets(now: number) {
    const cutoff = now - 2000;
    while (this.firstPacket < this.packetSamples.length && this.packetSamples[this.firstPacket].at < cutoff) this.firstPacket++;
    // Compact in batches so the receive path stays amortized O(1), even with the HUD closed.
    if (this.firstPacket >= 64 && this.firstPacket * 2 >= this.packetSamples.length) {
      this.packetSamples = this.packetSamples.slice(this.firstPacket);
      this.firstPacket = 0;
    }
  }

  recordServerStats(stats: ServerStatsMsg) {
    this.server = stats;
    if (this.telemetryOpen) this.renderTelemetry(true);
    if (this.inspectorOpen && this.tab === 'graph') this.renderInspector();
  }

  recordInspectReply(reply: InspectReplyMsg) {
    if (this.native && (!this.inspectorOpen || (this.nativeSelection && reply.id !== this.nativeSelection))) return;
    this.pendingId = null;
    this.inspected = reply;
    if (!this.inspectorOpen) this.setInspector(true);
    else this.renderInspector();
  }

  recordFrame(now: number, elapsedMs: number, drawn: boolean, backend: string, sprites: number, emitters: number, maptexts: number) {
    const backendChanged = this.backend !== backend;
    this.backend = backend;
    this.sprites = sprites;
    this.emitters = emitters;
    this.maptexts = maptexts;
    this.rafTimes.push(now);
    const cutoff = now - 1000;
    this.rafTimes.pruneBefore(cutoff);
    if (drawn) {
      this.lastDrawMs = elapsedMs;
      this.drawTimes.push(now);
      if (this.inspectorOpen && this.tab === 'graph' && now - this.lastGraphPaint >= 500) {
        this.lastGraphPaint = now;
        this.renderInspector();
      }
    }
    this.drawTimes.pruneBefore(cutoff);
    if (backendChanged || now - this.lastBadgePaint >= 250) {
      this.lastBadgePaint = now;
      setPlayerMetrics({ backend, fps: this.rafTimes.length, drawnFps: this.drawTimes.length });
    }
    if (this.telemetryOpen && now - this.lastHudPaint >= 250) {
      this.renderTelemetry(false);
    }
  }

  setNetworkRtt(rttMs: number | null) {
    setPlayerMetrics({ rttMs });
  }

  setCanvasFallback(reason: CanvasFallbackReason | undefined) {
    setPlayerMetrics({ canvasFallback: reason });
  }

  refreshLocale() {
    if (this.telemetryOpen) this.renderTelemetry(true);
    if (this.inspectorOpen) this.renderInspector();
  }

  telemetryState(): TelemetrySnapshot {
    this.expirePackets(performance.now());
    let bytes = 0;
    for (let i = this.firstPacket; i < this.packetSamples.length; i++) bytes += this.packetSamples[i].bytes;
    const saved = this.deltaTotalRows > 0
      ? Math.max(0, Math.min(this.deltaChangedRows > 0 ? 99.9 : 100, (1 - this.deltaChangedRows / this.deltaTotalRows) * 100))
      : 0;
    return {
      backend: this.backend,
      fps: this.rafTimes.length,
      drawnFps: this.drawTimes.length,
      frameMs: Math.round(this.lastDrawMs * 100) / 100,
      kbps: Math.round(((bytes * 8) / 2 / 1000) * 10) / 10,
      deltaSavedPct: Math.round(saved * 10) / 10,
      sprites: this.sprites,
      emitters: this.emitters,
      maptexts: this.maptexts,
      server: this.server,
    };
  }

  private async downloadMovementTrace() {
    const movement = this.movement;
    if (!movement || this.traceDownload.disabled) return;
    this.traceDownload.disabled = true;
    let trace: Blob;
    try {
      trace = await movement.exportTrace(performance.now());
    } catch {
      if (this.movement === movement) {
        this.traceDownloadFailed = true;
        this.renderTelemetry(true);
      }
      return;
    } finally {
      this.traceDownload.disabled = false;
    }
    this.traceDownloadFailed = false;
    const url = URL.createObjectURL(trace);
    const link = el('a');
    link.href = url;
    link.download = 'dmrun-movement-trace.json';
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 0);
  }

  private renderTelemetry(force: boolean) {
    const now = performance.now();
    if (!force && now - this.lastHudPaint < 250) return;
    this.lastHudPaint = now;
    const snap = this.telemetryState();
    this.telemetryBody.replaceChildren();
    this.traceDownload.textContent = text('telDownloadMovement');
    this.traceDownload.title = text('telDownloadMovementHint');
    this.traceShareLabel.textContent = text('telShareMovement');
    this.traceShareControl.hidden = this.movementUploadAvailable !== true;
    this.traceShare.disabled = this.movementUploadAvailable !== true;
    this.traceShareHint.hidden = this.movementUploadAvailable === undefined;
    this.traceShareHint.textContent = text(this.movementUploadAvailable
      ? 'telShareMovementHint' : 'telShareMovementUnavailable');
    const trace = this.movement?.trace;
    const status = [];
    if (this.traceDownloadFailed) status.push(text('telTraceDownloadFailed'));
    const receipt = trace?.uploadReceipt;
    this.traceReceipt.hidden = !receipt;
    if (receipt && this.movement) {
      const rows: [HTMLElement, string][] = [
        [this.traceIdLabel, text('telTraceUploadId')],
        [this.traceId, receipt.sessionId],
        [this.traceStart, text('telTraceUploadStart', { time: formatTraceTime(receipt.startAt) })],
        [this.traceProgress, text('telTraceUploadProgress', { time: formatTraceOffset(this.movement.elapsed(now)) })],
        [this.traceAck, receipt.acknowledgedAt === undefined ? text('telTraceUploadNoAck')
          : text('telTraceUploadAck', { time: formatTraceTime(receipt.acknowledgedAt), offset:
              receipt.acknowledgedEventMs === undefined ? '—' : formatTraceOffset(receipt.acknowledgedEventMs) })],
      ];
      for (const [row, label] of rows) {
        if (row.textContent !== label) row.textContent = label;
      }
    } else {
      this.traceId.textContent = '';
      this.traceStart.textContent = '';
      this.traceAck.textContent = '';
      this.traceProgress.textContent = '';
    }
    if (receipt && trace?.uploadState === 'off') status.push(text('telShareMovementStopped'));
    else if (trace?.uploadState === 'retrying' || (trace?.uploadState === 'sending' && !navigator.onLine)) {
      status.push(text('telShareMovementRetry'));
    }
    else if (trace?.uploadState === 'capacity') status.push(text('telShareMovementCapacity'));
    else if (trace?.uploadState === 'failed') status.push(text('telShareMovementFailed'));
    if (trace?.storageFailed) status.push(text('telTraceStorageFailed'));
    if (receipt?.skipped) status.push(text('telShareMovementSkipped'));
    if (trace?.evicted) status.push(text('telTraceMovementEvicted', { count: trace.evicted }));
    if (trace && trace.dropped > trace.evicted) {
      status.push(text('telTraceMovementDropped', { count: trace.dropped - trace.evicted }));
    }
    const statusText = status.join(' ');
    if (this.traceStatus.textContent !== statusText) this.traceStatus.textContent = statusText;
    this.traceStatus.hidden = !statusText;

    const head = el('div', 'tel-head');
    head.append(el('span', undefined, text('telHeading')));
    head.append(el('span', `tel-badge ${snap.backend}`, rendererName(snap.backend)));
    this.telemetryBody.append(head);

    const grid = el('div', 'tel-grid');
    const row = (k: string, v: string, hint?: string) => {
      const key = el('span', 'tel-k', k);
      if (hint) key.title = hint;
      grid.append(key, el('span', 'tel-v', v));
    };
    const { map, output, preference, webgpu, gpuMs, localLightingBytes } = this.graphSource();
    const reported = map.dataset.gpuRenderer;
    const gpu = !reported ? text('telGpuUnknown') : /^(?:Brave|WebKit WebGL|WebGL Renderer)$/i.test(reported)
      ? text('telGpuGeneric', { renderer: reported }) : reported;
    if (preference) row(text('telRequest'), preference === 'auto' ? text('rendererAuto') : rendererName(preference));
    if (webgpu && (webgpu.state !== 'ready' || snap.backend !== 'webgpu')) row(text('telWebGPU'), webgpuStatusText(webgpu));
    row(text('telGpu'), gpu);
    if (snap.backend !== 'canvas') row(text('telGpuTime'), gpuMs === undefined ? text('telGpuTimeUnknown') : text('msDecimal', { value: gpuMs.toFixed(2) }));
    if (localLightingBytes !== undefined) row(text('telLocalLighting'), snap.backend === 'webgpu' && localLightingBytes
      ? text('telLocalLightingBytes', { value: (localLightingBytes / 1048576).toFixed(1) }) : text('telLocalLightingIdle'));
    row(text('telPixels'), `${map.width}×${map.height} → ${output.width}×${output.height}`);
    row(text('telFps'), `${snap.fps} / ${snap.drawnFps}`);
    if (this.rafTimes.length > 1) {
      const intervals = this.rafTimes.intervals().sort((a, b) => a - b);
      row(text('telFrame95'), text('msDecimal', { value: intervals[Math.ceil(intervals.length * .95) - 1].toFixed(2) }));
    }
    const quic = this.quicStatus?.();
    if (quic) {
      row(text('telQuicChannel'), text(quic.state === 'paired' ? 'telQuicPaired'
        : quic.state === 'connecting' ? 'telQuicConnecting' : 'telQuicPrimary'));
      row(text('telQuicEarly'), String(quic.repairedViews));
      row(text('telQuicDatagrams'), text('telQuicDatagramCounts', { packets: quic.datagrams, recovered: quic.parityRepairs }));
    }
    const movement = this.movement?.sample(now);
    if (movement) {
      const ms = (n?: number) => n === undefined ? '—' : text('msDecimal', { value: String(Math.round(n)) });
      row(text('telHold'), text(movement.active ? 'telHoldActive' : 'telHoldLast'));
      row(text('telHoldNetwork'), text('telHoldNetworkValues', { view: ms(movement.viewGap), position: ms(movement.positionGap), world: ms(movement.positionWorldGap) }), text('telHoldNetworkHint'));
      row(text('telHoldCamera'), text('telHoldCameraValues', { camera: ms(movement.cameraGap), pending: ms(movement.pending), coalesced: movement.coalesced }), text('telHoldCameraHint'));
      row(text('telHoldDraws'), text('telHoldDrawValues', { callbacks: movement.callbacks, paced: movement.paced, submitted: movement.submissions }), text('telHoldCameraHint'));
    }
    row(text('telDraw'), text('msDecimal', { value: snap.frameMs.toFixed(2) }));
    row(text('telScene'), text('telSceneValues', { sprites: snap.sprites, emitters: snap.emitters, maptexts: snap.maptexts }));
    row(text('telTraffic'), text('telTrafficValues', { kbps: snap.kbps.toFixed(1), saved: snap.deltaSavedPct.toFixed(1) }));
    if (snap.server) {
      const s = snap.server;
      row(text('telTick'), text('telTickValues', { average: s.avg_tick_ms.toFixed(2), budget: s.budget_ms.toFixed(0) }));
      row(text('telWorld'), text('telWorldValues', { objs: s.objs, tasks: s.tasks, spawns: s.spawns }));
      const fic = s.vm.field_ic_hits + s.vm.field_ic_misses;
      const callsStr = s.vm.calls >= 1e6 ? `${(s.vm.calls / 1e6).toFixed(1)}M` : s.vm.calls >= 1e3 ? `${(s.vm.calls / 1e3).toFixed(1)}k` : String(s.vm.calls);
      const vmSummary = !s.vm.enabled ? text('telInterpreter')
        : fic > 0 ? text('telVmHit', { compiled: s.vm.compiled, hit: Math.round(s.vm.field_ic_hits / fic * 100) })
          : text('telVmCalls', { compiled: s.vm.compiled, calls: callsStr });
      row(text('telVm'), vmSummary);
    }
    this.telemetryBody.append(grid);

    if (snap.server && snap.server.budget_ms > 0) {
      const pct = Math.min(100, Math.max(2, (snap.server.avg_tick_ms / snap.server.budget_ms) * 100));
      const bar = el('div', 'tel-bar');
      const fill = document.createElement('i');
      fill.style.width = `${pct.toFixed(1)}%`;
      if (pct > 80) fill.className = 'warn';
      bar.append(fill);
      this.telemetryBody.append(bar);
    }
  }

  private renderInspector() {
    const active = document.activeElement as HTMLElement | null;
    const focused = active && this.drawer.contains(active) ? active.dataset.inspectorFocus : undefined;
    const selection = active instanceof HTMLInputElement ? [active.selectionStart, active.selectionEnd] as const : null;
    this.drawer.replaceChildren();
    const head = el('div', 'insp-head');
    const title = this.inspected && !this.inspected.error
      ? `#${this.inspected.id} ${this.inspected.name || this.inspected.type || ''}`
      : text('inspHeading');
    head.append(el('span', 'insp-title', title), el('span', 'spacer'));
    const pickBtn = el('button', `insp-btn${this.pickMode ? ' on' : ''}`, text('inspPick'));
    pickBtn.type = 'button';
    pickBtn.dataset.inspectorFocus = 'pick';
    pickBtn.setAttribute('aria-pressed', String(this.pickMode));
    pickBtn.onclick = () => { this.pickMode = !this.pickMode; this.renderInspector(); };
    const closeBtn = el('button', 'insp-btn', '×');
    closeBtn.type = 'button';
    closeBtn.dataset.inspectorFocus = 'close';
    closeBtn.title = text('inspClose');
    closeBtn.setAttribute('aria-label', closeBtn.title);
    closeBtn.onclick = () => this.setInspector(false);
    if (this.native) {
      const input = el('input', 'insp-id');
      input.inputMode = 'numeric';
      input.placeholder = 'Atom ID';
      input.setAttribute('aria-label', 'Atom ID');
      input.dataset.inspectorFocus = 'id';
      input.value = this.atomInput;
      input.oninput = () => { this.atomInput = input.value; };
      input.onkeydown = e => {
        if (e.key !== 'Enter') return;
        e.preventDefault();
        const id = Number(input.value);
        if (Number.isSafeInteger(id) && id > 0) this.inspectId(id);
      };
      pickBtn.onclick = () => {
        this.atomInput = '';
        this.nativeSelection = 0;
        this.refreshInspector();
      };
      head.append(input);
    }
    head.append(pickBtn, closeBtn);
    this.drawer.append(head);

    const tabs = el('div', 'insp-tabs');
    for (const [id, key] of [['atom', 'inspTabAtom'], ['vars', 'inspTabVars'], ['graph', 'inspTabGraph']] as const) {
      const b = el('button', this.tab === id ? 'on' : undefined, text(key));
      b.type = 'button';
      b.dataset.inspectorFocus = id;
      b.setAttribute('aria-pressed', String(this.tab === id));
      b.onclick = () => {
        this.tab = id;
        if (id === 'graph') this.refreshInspector();
        this.renderInspector();
      };
      tabs.append(b);
    }
    this.drawer.append(tabs);

    const body = el('div', 'insp-body');
    if (this.tab === 'atom') this.renderAtomTab(body);
    else if (this.tab === 'vars') this.renderVarsTab(body);
    else this.renderGraphTab(body);
    this.drawer.append(body);
    if (focused) {
      const next = this.drawer.querySelector<HTMLElement>(`[data-inspector-focus="${focused}"]`);
      next?.focus({ preventScroll: true });
      if (next instanceof HTMLInputElement && selection) next.setSelectionRange(...selection);
    }
  }

  private renderAtomTab(body: HTMLElement) {
    if (this.pendingId !== null) {
      body.append(el('div', 'insp-card muted', `${text('inspLoading')} #${this.pendingId}`));
      return;
    }
    if (!this.inspected) {
      body.append(el('div', 'insp-card muted', text('inspHint')));
      return;
    }
    const r = this.inspected;
    if (r.error) {
      const msgKey = r.error === 'forbidden'
        ? 'inspForbidden'
        : r.error === 'not_found'
          ? 'inspNotFound'
          : 'inspNotVisible';
      body.append(el('div', 'insp-card muted', `${text(msgKey)} (#${r.id})`));
      return;
    }
    const card = el('div', 'insp-card');
    const kv = el('div', 'insp-kv');
    kvRow(kv, text('inspId'), `#${r.id} (${r.kind ?? ''})`);
    kvRow(kv, text('inspType'), r.type ?? '');
    kvRow(kv, text('inspName'), r.name ?? '');
    if (r.coords) kvRow(kv, text('inspCoords'), r.coords.join(', '));
    kvRow(kv, text('inspLoc'), r.loc ? `#${r.loc}` : text('inspNull'));
    kvRow(kv, text('inspIcon'), r.icon ? (r.state ? `${r.icon} (${r.state})` : r.icon) : r.state ?? '');
    kvRow(kv, text('inspDirection'), `${r.dir ?? 2} / ${Number((r.layer ?? 2).toFixed(4))} / ${r.plane ?? 0}`);
    kvRow(kv, text('inspAlpha'), String(r.alpha ?? 255));
    kvRow(kv, text('inspContents'), `${r.contents ?? 0} / +${r.overlays ?? 0} -${r.underlays ?? 0}`);
    if (r.refcount !== null && r.refcount !== undefined) kvRow(kv, text('inspRefs'), String(r.refcount));
    card.append(kv);
    body.append(card);

    if (r.appearance) {
      const treeCard = el('div', 'insp-card insp-tree');
      buildAppearanceTree(treeCard, r.appearance, text('inspAppearance'));
      body.append(treeCard);
    }
  }

  private renderVarsTab(body: HTMLElement) {
    const vars = this.inspected?.vars ?? [];
    const input = el('input', 'insp-filter');
    input.value = this.varsQuery;
    input.dataset.inspectorFocus = 'filter';
    input.placeholder = text('inspVarsFilter');
    input.setAttribute('aria-label', input.placeholder);
    input.addEventListener('input', () => {
      this.varsQuery = input.value;
      fillRows();
    });
    body.append(input);
    const card = el('div', 'insp-card');
    const kv = el('div', 'insp-kv');
    card.append(kv);
    body.append(card);

    const fillRows = () => {
      kv.replaceChildren();
      const q = this.varsQuery.trim().toLowerCase();
      for (const [k, v] of vars) {
        if (q && !k.toLowerCase().includes(q) && !v.toLowerCase().includes(q)) continue;
        kvRow(kv, k, v);
      }
      if (!kv.childElementCount) kv.append(el('span', 'k', text(this.inspected ? 'inspectorNoVars' : 'inspHint')));
    };
    fillRows();
  }

  private renderGraphTab(body: HTMLElement) {
    if (this.server) {
      const s = this.server;
      const vmCard = el('div', 'insp-card');
      const kv = el('div', 'insp-kv');
      kvRow(kv, text('inspTicks'), `${s.ticks} / ${s.wt.toFixed(1)}`);
      kvRow(kv, text('inspTickMs'), text('inspTickValues', { ms: s.tick_ms.toFixed(2), average: s.avg_tick_ms.toFixed(2), budget: s.budget_ms.toFixed(0) }));
      kvRow(kv, text('inspTasks'), text('inspTaskValues', { objs: s.objs, tasks: s.tasks, spawns: s.spawns }));
      kvRow(kv, text('inspCaches'), text('inspCacheValues', { appearances: s.appearances, icons: s.icons }));
      kvRow(kv, text('inspVM'), s.vm.enabled ? text('inspVMValues', { compiled: s.vm.compiled, fallback: s.vm.fallback }) : text('inspDisabled'));
      const fic = s.vm.field_ic_hits + s.vm.field_ic_misses;
      const cic = s.vm.call_ic_hits + s.vm.call_ic_misses;
      const callsStr = s.vm.calls >= 1e6 ? `${(s.vm.calls / 1e6).toFixed(2)}M` : String(s.vm.calls);
      kvRow(kv, text(fic || cic ? 'inspIC' : 'inspCalls'), fic || cic
        ? `${fic ? `${Math.round((s.vm.field_ic_hits / fic) * 100)}%` : '-'} / ${cic ? `${Math.round((s.vm.call_ic_hits / cic) * 100)}%` : '-'}`
        : callsStr);
      vmCard.append(kv);
      body.append(vmCard);
    }

    const { ops, masters } = this.graphSource();
    const planes = this.nativeGraph ?? summarizePlaneGraph(ops, masters);
    const gCard = el('div', 'insp-card');
    for (const p of planes) {
      const row = el('div', 'insp-edge');
      const left = el('span', undefined, text('inspPlane', { plane: p.plane }));
      const tags = [...(this.native ? [] : [text('inspSprites', { count: p.sprites })]), text(BLEND_NAMES[p.blend] ?? 'inspBlendUnknown', { blend: p.blend })];
      if (p.target) tags.push(text('inspectorTargets', { target: p.target }));
      if (p.filters.length) tags.push(text('inspectorFilters', { filters: p.filters.join(' + ') }));
      if (p.sources.length) tags.push(text('inspectorSources', { source: p.sources.join(', ') }));
      row.append(left, el('span', 'muted', tags.join(' · ')));
      gCard.append(row);
    }
    if (!planes.length) gCard.append(el('span', 'muted', text('inspNoPlanes')));
    body.append(gCard);
  }
}
