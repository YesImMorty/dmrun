import { TemporaryTraceStorage } from './movement-trace-storage.js';
import { serverPath } from './server-path.js';

const CHUNK_EVENTS = 256;
const BUFFER_EVENTS = CHUNK_EVENTS * 4;
const MEMORY_ARCHIVE_BYTES = 8 * 1024 * 1024;
const EMERGENCY_MEMORY_BYTES = 96 * 1024 * 1024;
const BACKLOG_YIELD = 80;
const UPLOAD_INTERVAL = 750;
const UPLOAD_TIMEOUT = 8000;
const MAX_BACKOFF = 30_000;

interface StoredChunk {
  data: Blob;
  compressed?: boolean;
  slowFrames?: boolean;
  poseDetails?: boolean;
  deliveryDetails?: boolean;
  transportDetails?: boolean;
  rescueDetails?: boolean;
  lastEventMs?: number;
}

interface UploadEvent {
  type: string;
  msFromStart?: number;
  viewDetail?: unknown;
  cameraDetail?: unknown;
  socketSeq?: number;
  delivery?: unknown;
  transportSeq?: number;
  rescued?: true;
}

interface TraceChunk {
  count: number;
  stored?: StoredChunk;
}

function transform(data: Blob, stream: CompressionStream | DecompressionStream) {
  return new Response(data.stream().pipeThrough(stream)).blob();
}

function unpack(chunk: StoredChunk) {
  return chunk.compressed ? transform(chunk.data, new DecompressionStream('gzip')) : chunk.data;
}

function newSessionId() {
  // getRandomValues also works on a LAN HTTP origin.
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function latestEventTime(events: readonly { msFromStart?: number }[]) {
  let latest: number | undefined;
  for (const { msFromStart } of events) {
    if (msFromStart !== undefined && (latest === undefined || msFromStart > latest)) latest = msFromStart;
  }
  return latest;
}

export type TraceRenderer = 'canvas' | 'webgl' | 'webgpu';

export interface MovementTraceReceipt {
  sessionId: string;
  startAt: number;
  acknowledgedAt?: number;
  acknowledgedEventMs?: number;
  skipped: boolean;
}

export class MovementTrace<T extends UploadEvent> {
  private pending: T[] = [];
  private readonly chunks = new Map<number, TraceChunk>();
  private firstInMemory = 0;
  private next = 0;
  private bytes = 0;
  private nextToCompress = 0;
  private archiving = false;
  private storage?: TemporaryTraceStorage<StoredChunk>;
  storageFailed = false;
  private downloads = 0;
  private closed = false;
  private sealTimer?: ReturnType<typeof setTimeout>;
  private enabledBefore = false;
  private upload?: MovementTraceUpload;
  private stoppedUpload?: MovementTraceReceipt;
  dropped = 0;
  evicted = 0;

  constructor(private readonly memoryBudget = MEMORY_ARCHIVE_BYTES,
    private readonly emergencyBudget = EMERGENCY_MEMORY_BYTES) {}

  append(event: T) {
    if (this.closed) return;
    if (this.pending.length >= BUFFER_EVENTS) {
      this.dropped++;
      return;
    }
    this.pending.push(event);
    if (this.pending.length === CHUNK_EVENTS) {
      this.sealTimer = setTimeout(() => this.seal(), 0);
    }
  }

  private seal() {
    clearTimeout(this.sealTimer);
    this.sealTimer = undefined;
    const events = this.pending;
    this.pending = [];
    for (let i = 0; i < events.length; i += CHUNK_EVENTS) {
      const batch = events.slice(i, i + CHUNK_EVENTS);
      const json = JSON.stringify(batch);
      const data = new Blob([json.slice(1, -1)]);
      const slowFrames = batch.some(event => event.type === 'slow-frame');
      const lastEventMs = latestEventTime(batch);
      const poseDetails = batch.some(event => event.viewDetail !== undefined || event.cameraDetail !== undefined);
      const deliveryDetails = batch.some(event => event.socketSeq !== undefined || event.delivery !== undefined);
      const transportDetails = batch.some(event => event.type === 'transport-flush' || event.transportSeq !== undefined);
      const rescueDetails = batch.some(event => event.rescued);
      this.chunks.set(this.next++, { stored: { data, slowFrames, poseDetails, deliveryDetails, transportDetails, rescueDetails, lastEventMs }, count: batch.length });
      this.bytes += data.size;
    }
    this.trimEmergency();
    if (!this.archiving && this.nextToCompress < this.next) void this.archive();
  }

  private firstMemoryChunk() {
    while (this.firstInMemory < this.next) {
      const index = this.firstInMemory;
      const chunk = this.chunks.get(index);
      if (chunk?.stored) return { index, chunk, stored: chunk.stored };
      this.firstInMemory++;
    }
  }

  private trimEmergency() {
    while (this.bytes > this.emergencyBudget) {
      const first = this.firstMemoryChunk();
      if (!first) return;
      this.chunks.delete(first.index);
      this.dropped += first.chunk.count;
      this.evicted += first.chunk.count;
      this.bytes -= first.stored.data.size;
    }
  }

  private async archive() {
    this.archiving = true;
    try {
      while (this.nextToCompress < this.next && !this.closed) {
        const index = this.nextToCompress++;
        const chunk = this.chunks.get(index);
        const raw = chunk?.stored?.data;
        if (!chunk || !raw) continue;
        if (typeof CompressionStream !== 'undefined' && typeof DecompressionStream !== 'undefined') {
          try {
            const data = await transform(raw, new CompressionStream('gzip'));
            if (data.size < raw.size && this.chunks.get(index) === chunk) {
              this.bytes += data.size - raw.size;
              this.chunks.set(index, { count: chunk.count, stored: { ...chunk.stored, data, compressed: true } });
            }
          } catch {
            // Keep the original bytes if browser compression fails.
          }
        }
        if (this.bytes > this.memoryBudget && !this.storageFailed && !this.closed) await this.spill();
      }
    } finally {
      this.archiving = false;
    }
  }

  private async spill() {
    try {
      this.storage ??= new TemporaryTraceStorage<StoredChunk>();
      while (this.bytes > this.memoryBudget && !this.closed) {
        const first = this.firstMemoryChunk();
        if (!first) return;
        await this.storage.write(first.index, first.stored);
        if (this.chunks.get(first.index) !== first.chunk) continue;
        this.chunks.set(first.index, { count: first.chunk.count });
        this.bytes -= first.stored.data.size;
      }
    } catch {
      // Keep recording with the emergency memory budget on quota/access errors.
      this.storageFailed = true;
    }
  }

  async download(durationMs: number, renderer?: TraceRenderer) {
    this.seal();
    this.downloads++;
    try {
      const header = JSON.stringify({ version: 2, durationMs, renderer, droppedEvents: this.dropped,
        evictedEvents: this.evicted, uploadSessionId: this.upload?.sessionId });
      const chunks = [...this.chunks.entries()];
      const parts: BlobPart[] = [`${header.slice(0, -1)},"events":[`];
      for (let i = 0; i < chunks.length; i += 16) {
        const unpacked = await Promise.all(chunks.slice(i, i + 16).map(async ([index, chunk]) =>
          unpack(chunk.stored ?? await this.storage!.read(index))));
        for (const data of unpacked) {
          if (parts.length > 1) parts.push(',');
          parts.push(data);
        }
      }
      return new Blob([...parts, ']}'], { type: 'application/json' });
    } finally {
      this.downloads--;
      this.closeStorageWhenUnused();
    }
  }

  setUpload(enabled: boolean, openedAt = 0, now = performance.now()) {
    if (!enabled) {
      if (this.upload) this.stoppedUpload = this.upload.receipt;
      this.upload?.stop();
      this.upload = undefined;
      return;
    }
    if (this.upload) return;
    this.seal();
    const start = this.enabledBefore ? this.next : 0;
    const startAt = this.enabledBefore ? now : openedAt;
    this.stoppedUpload = undefined;
    this.enabledBefore = true;
    this.upload = new MovementTraceUpload(start, startAt, (index) => this.read(index), (index) => this.pending.length >= CHUNK_EVENTS || this.next > index);
  }

  private async read(index: number) {
    if (index >= this.next) this.seal();
    let chunk: TraceChunk | undefined;
    while (index < this.next) {
      chunk = this.chunks.get(index);
      if (chunk) break;
      index++;
    }
    return { index, chunk: chunk && (chunk.stored ?? await this.storage!.read(index)) };
  }

  get uploadReceipt(): MovementTraceReceipt | undefined {
    return this.upload?.receipt ?? this.stoppedUpload;
  }

  get uploadState() {
    return this.upload?.state ?? 'off';
  }

  close() {
    this.closed = true;
    this.setUpload(false);
    this.stoppedUpload = undefined;
    clearTimeout(this.sealTimer);
    this.pending = [];
    this.chunks.clear();
    this.nextToCompress = this.next;
    this.closeStorageWhenUnused();
  }

  private closeStorageWhenUnused() {
    if (!this.closed || this.downloads) return;
    this.storage?.close();
    this.storage = undefined;
  }
}

class MovementTraceUpload {
  readonly sessionId = newSessionId();
  private sequence = 0;
  private acknowledgedAt?: number;
  private acknowledgedEventMs?: number;
  private bodyEventMs?: number;
  private timer?: ReturnType<typeof setTimeout>;
  private controller?: AbortController;
  private body?: Blob;
  private stopped = false;
  private serverAcceptsSlowFrames = false;
  private serverAcceptsPoseDetails = false;
  private serverAcceptsDelivery = false;
  private serverAcceptsTransport = false;
  private backoff = UPLOAD_INTERVAL;
  private cooldownUntil = 0;
  state: 'sending' | 'retrying' | 'failed' | 'capacity' = 'sending';
  private skipped = false;

  constructor(
    private index: number,
    private readonly startAt: number,
    private read: (index: number) => Promise<{ index: number; chunk?: StoredChunk }>,
    private hasBacklog: (index: number) => boolean,
  ) {
    this.schedule(0);
  }

  get receipt(): MovementTraceReceipt {
    return { sessionId: this.sessionId, startAt: this.startAt, acknowledgedAt: this.acknowledgedAt,
      acknowledgedEventMs: this.acknowledgedEventMs, skipped: this.skipped };
  }

  stop() {
    this.stopped = true;
    clearTimeout(this.timer);
    this.controller?.abort();
    this.body = undefined;
  }

  private schedule(ms: number) {
    if (!this.stopped) this.timer = setTimeout(() => void this.send(), ms);
  }

  private async send() {
    if (this.stopped) return;
    if (!this.body) {
      try {
        const { index, chunk } = await this.read(this.index);
        if (this.stopped) return;
        if (!chunk) { this.schedule(UPLOAD_INTERVAL); return; }
        if (index !== this.index) {
          this.skipped = true;
          this.sequence += index - this.index;
        }
        this.index = index;
        const envelope = JSON.stringify({ version: 1, sessionId: this.sessionId, sequence: this.sequence });
        let data = await unpack(chunk);
        let lastEventMs = chunk.lastEventMs;
        const dropSlowFrames = chunk.slowFrames && !this.serverAcceptsSlowFrames;
        const dropPoseDetails = chunk.poseDetails && !this.serverAcceptsPoseDetails;
        const dropDelivery = chunk.deliveryDetails && !this.serverAcceptsDelivery;
        const dropTransport = chunk.transportDetails && !this.serverAcceptsTransport;
        if (dropSlowFrames || dropPoseDetails || dropDelivery || dropTransport || chunk.rescueDetails) {
          const events: UploadEvent[] = JSON.parse('[' + await data.text() + ']');
          const compatible = events.filter(event => !(dropSlowFrames && event.type === 'slow-frame') &&
            !(dropTransport && event.type === 'transport-flush'));
          if (!compatible.length) {
            this.index++;
            this.schedule(BACKLOG_YIELD);
            return;
          }
          if (dropPoseDetails) {
            for (const event of compatible) {
              delete event.viewDetail;
              delete event.cameraDetail;
            }
          }
          if (dropDelivery) {
            for (const event of compatible) {
              delete event.socketSeq;
              delete event.delivery;
            }
          }
          if (dropTransport) {
            for (const event of compatible) delete event.transportSeq;
          }
          if (chunk.rescueDetails) {
            for (const event of compatible) delete event.rescued;
          }
          data = new Blob([JSON.stringify(compatible).slice(1, -1)]);
          lastEventMs = latestEventTime(compatible);
        }
        if (this.stopped) return;
        this.bodyEventMs = lastEventMs;
        this.body = new Blob([`${envelope.slice(0, -1)},"events":[`, data, ']}'], { type: 'application/json' });
      } catch {
        this.state = 'failed';
        return;
      }
    }

    const controller = new AbortController();
    this.controller = controller;
    const timeout = setTimeout(() => controller.abort(), UPLOAD_TIMEOUT);
    try {
      const response = await fetch(serverPath('/api/diagnostics/movement'), {
        method: 'POST', body: this.body, signal: controller.signal,
        credentials: 'omit', referrerPolicy: 'no-referrer', cache: 'no-store', redirect: 'error',
        priority: 'low',
      });
      if (this.stopped) return;
      // The endpoint acknowledges batches with an empty response. Never read a larger error body.
      void response.body?.cancel().catch(() => {});
      if (response.status === 204) {
        this.acknowledgedAt = performance.now();
        if (this.bodyEventMs !== undefined) {
          this.acknowledgedEventMs = Math.max(this.acknowledgedEventMs ?? 0, this.bodyEventMs);
        }
        const features = (response.headers.get('X-DMRun-Movement-Features') ?? '').split(',').map(feature => feature.trim());
        this.serverAcceptsSlowFrames = features.includes('slow-frame-v1');
        this.serverAcceptsPoseDetails = features.includes('pose-detail-v1');
        this.serverAcceptsDelivery = features.includes('view-delivery-v1');
        this.serverAcceptsTransport = features.includes('view-transport-v1');
        this.body = undefined;
        this.index++;
        this.sequence++;
        this.backoff = UPLOAD_INTERVAL;
        this.cooldownUntil = 0;
        this.state = 'sending';
        this.schedule(this.hasBacklog(this.index) ? BACKLOG_YIELD : UPLOAD_INTERVAL);
        return;
      }
      if (response.status !== 408 && response.status !== 429 && response.status < 500) {
        this.body = undefined;
        this.state = response.status === 413 ? 'capacity' : 'failed';
        return;
      }
      const retryAfter = response.headers.get('Retry-After');
      if (retryAfter) {
        const seconds = Number(retryAfter);
        const until = Number.isFinite(seconds) ? Date.now() + seconds * 1000 : Date.parse(retryAfter);
        if (Number.isFinite(until)) this.cooldownUntil = until;
      }
    } catch {
      // If the server saved the body but the response was lost, retry identical bytes.
    } finally {
      clearTimeout(timeout);
      this.controller = undefined;
    }
    if (this.stopped) return;
    this.state = 'retrying';
    this.backoff = Math.min(MAX_BACKOFF, this.backoff * 2);
    const wait = Math.max(this.backoff * (1 + Math.random() / 4), this.cooldownUntil - Date.now());
    this.schedule(Math.min(wait, 2 ** 31 - 1));
  }
}
