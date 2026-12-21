import { isDmrbFrame } from './protocol.js';
import type { ServerMsg, ViewMsg } from './protocol.js';
import { WINDOW, RescueDatagrams, inflateRescueDatagram } from './view-rescue-datagram.js';

type BinaryView = { t: 'binary'; data: Uint8Array };
function binaryPacket(data: Uint8Array): WrappedView {
  if (!isDmrbFrame(data) || data.length < 38 || data[4] !== 1) throw new Error('Invalid binary rescue');
  return { t: 'rescue_packet', seq: new DataView(data.buffer, data.byteOffset).getUint32(6,true), packet: { t:'binary', data } };
}
interface WrappedView {
  t: 'rescue_packet';
  seq: number;
  packet: ServerMsg | BinaryView;
}

export type RescueWire = ServerMsg | WrappedView | { t: 'rescue_offer'; ticket: string } | { t: 'rescue_capable'; quic?: { url: string; pin?: string } };
type Deliver = (packet: ServerMsg | BinaryView, wireBytes: number) => void;

export interface RescueAuxiliarySocket {
  readonly readyState: number;
  onopen: ((event: Event) => void) | null;
  onclose: ((event: CloseEvent) => void) | null;
  onerror: ((event: Event) => void) | null;
  onmessage: ((event: MessageEvent<string | ArrayBuffer>) => void) | null;
  ondatagram?: ((bytes: Uint8Array<ArrayBuffer>) => void) | null;
  send(text: string): void;
  close(): void;
}

export interface ViewQuicStatus {
  state: 'primary' | 'connecting' | 'paired';
  repairedViews: number;
  parityRepairs: number;
  datagrams: number;
}

interface ViewRescueOptions {
  getIntentRevision?: () => number;
  openAuxiliary?: (url: URL) => RescueAuxiliarySocket;
  failDelivery?: () => void;
  retryDelay?: () => number;
}

interface RequestLease {
  from: number;
  direction: number;
  revision: number;
  expires: number;
  pending: boolean;
}

const MAX_BYTES = 128 * 1024;
const REQUEST_INTERVAL = 42;
export const requestTimeout = (rtt: number) => Math.max(160, rtt * 1.5 + 80);
const RECENT_RESCUE = 1600;
const RECENT_STEP = 320;
const MAX_SEQUENCE = 0xffffffff;

function safeSequence(seq: number) {
  return Number.isInteger(seq) && seq > 0 && seq <= MAX_SEQUENCE;
}

function safePacket(packet: ServerMsg) {
  return packet && (packet.t === 'view' || packet.t === 'view_delta' || packet.t === 'clock' || packet.t === 'stats');
}

export class ViewRescue {
  readonly stats = { primary: 0, auxiliary: 0, repairedViews: 0, duplicate: 0, misses: 0,
    barriers: 0, timeouts: 0, requests: 0, rejected: 0, auxiliaryBytes: 0, datagramBytes: 0, datagrams: 0, parityRepairs: 0 };
  private socket?: RescueAuxiliarySocket;
  rtt = 0;
  pairOnJoin() {
    const delay = Math.floor(Math.random() * 2001);
    this.retryAt = performance.now() + delay;
    setTimeout(() => this.connectNow(), delay);
  }
  capable = false;
  proactive = false;
  private lastOffer = -Infinity;
  private retryAt = -Infinity;
  private warmUntil = -Infinity;
  private next = 1;
  private ready = false;
  private active = true;
  private lastPrimary = -Infinity;
  private lastLookup = -Infinity;
  private lastKeepalive = -Infinity;
  private lastStep = -Infinity;
  private lastDirection = 0;
  private cadence = 0;
  private lease?: RequestLease;
  private readonly waiting = new Map<number, { packet: ServerMsg | BinaryView; bytes: number; parity: boolean }>();

  constructor(private readonly auxiliaryUrl: URL, private readonly getDirection: () => number,
    private readonly requestOffer: () => void, private readonly options: ViewRescueOptions = {}) {}

  quicStatus(): ViewQuicStatus {
    const { repairedViews, parityRepairs, datagrams } = this.stats;
    return {
      state: this.ready ? 'paired' : this.socket ? 'connecting' : 'primary',
      repairedViews, parityRepairs, datagrams,
    };
  }

  private sameIntent(lease: RequestLease, now: number): boolean {
    return now < lease.expires && !document.hidden && this.getDirection() === lease.direction &&
      (this.options.getIntentRevision?.() ?? 0) === lease.revision;
  }

  offer(ticket: string, session: string, deliver: Deliver) {
    if (!this.active || this.socket || typeof ticket !== 'string' ||
        !/^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/.test(ticket)) return;
    let socket: RescueAuxiliarySocket;
    try { socket = this.options.openAuxiliary?.(this.auxiliaryUrl) ?? new WebSocket(this.auxiliaryUrl.href); }
    catch {
      this.scheduleRetry();
      return;
    }
    if ('binaryType' in socket) socket.binaryType = 'arraybuffer';
    this.socket = socket;
    socket.onopen = () => socket.send(JSON.stringify({ t: 'rescue_pair', ticket, session }));
    const close = () => { if (this.socket === socket) this.stopAuxiliary(); };
    socket.onclose = close;
    socket.onerror = close;
    const utf8 = new TextEncoder();
    let datagrams: RescueDatagrams | undefined;
    const accept = (text: string | Uint8Array, bytes: number, seq?: number, parity = false, lease?: RequestLease) => {
      if (!this.active || this.socket !== socket) return;
      if (lease && this.lease !== lease) return;
      let message;
      try { message = typeof text === "string" ? JSON.parse(text) : binaryPacket(text); } catch {
        this.stats.rejected++;
        if (seq === undefined) this.stopAuxiliary();
        return;
      }
      if (seq === undefined && message?.t === 'rescue_ready') {
        if (this.ready) return;
        this.ready = true;
        if (socket.ondatagram !== undefined && safeSequence(message.generation)) {
          datagrams = new RescueDatagrams(message.generation, () => this.next, () => this.rtt);
        }
        return;
      }
      if (seq === undefined && message?.t === 'rescue_miss') {
        if (message.from === this.lease?.from) {
          this.clearRequest();
          this.stats.misses++;
          if (message.barrier === true) this.stats.barriers++;
        }
        return;
      }
      // The WS/QUIC bridge can put exact DMRB bytes in a JSON envelope.
      if (message?.t === 'rescue_packet' && message.packet?.t === 'dmrb') {
        try {
          const packet = binaryPacket(Uint8Array.from(atob(message.packet.dmrb_b64), c=>c.charCodeAt(0)));
          if (packet.seq !== message.seq) throw Error('Inconsistent binary sequence');
          message = packet;
          text = packet.packet.t === 'binary' ? packet.packet.data : text;
        } catch {this.stats.rejected++;return;}
      }
      if (!this.ready || message?.t !== 'rescue_packet' || !safeSequence(message.seq) ||
          (seq !== undefined && seq !== message.seq) || (typeof text === 'string' && !safePacket(message.packet))) {
        this.stats.rejected++;
        if (seq === undefined) this.stopAuxiliary();
        return;
      }
      this.queueCopy(message, bytes, parity, deliver);
    };
    socket.onmessage = event => {
      if (!this.active || this.socket !== socket) return;
      const bytes = typeof event.data === 'string' ? utf8.encode(event.data).byteLength : event.data.byteLength;
      if (bytes > MAX_BYTES) { this.stats.rejected++; this.stopAuxiliary(); return; }
      this.stats.auxiliaryBytes += bytes;
      accept(typeof event.data === 'string' ? event.data : new Uint8Array(event.data), bytes);
    };
    if (socket.ondatagram !== undefined) socket.ondatagram = bytes => {
      this.stats.datagrams++;
      this.stats.datagramBytes += bytes.length;
      const lease = this.lease;
      const now = performance.now();
      const acceptProactive = this.proactive && this.ready && !document.hidden;
      if (!datagrams || (!acceptProactive && (!lease || !this.sameIntent(lease, now)))) return;
      const assembled = datagrams.push(bytes, now);
      const base = lease && this.sameIntent(lease, now) ? lease.from : this.next;
      const windowSize = WINDOW;
      if (!assembled || assembled.seq < base || assembled.seq >= base + windowSize) return;
      void inflateRescueDatagram(assembled).then(text => {
        if (text !== undefined && performance.now() < assembled.deadline) {
          accept(text, assembled.wireBytes, assembled.seq, assembled.recovered, lease);
        }
      });
    };
  }

  private queueCopy(message: WrappedView, bytes: number, parity: boolean, deliver: Deliver) {
    const lease = this.lease;
    const now = performance.now();
    const leaseActive = !!lease && this.sameIntent(lease, now);
    const acceptProactive = this.proactive && this.ready && !document.hidden;
    if (message.seq < this.next) { this.stats.duplicate++; return; }
    if (leaseActive) {
      if (message.seq < lease.from || message.seq >= lease.from + WINDOW) return;
    } else if (!acceptProactive || message.seq >= this.next + WINDOW) {
      return;
    }
    if (this.waiting.has(message.seq)) { this.stats.duplicate++; return; }
    this.waiting.set(message.seq, {packet: message.packet, bytes, parity});
    while ((lease && this.sameIntent(lease, performance.now())) || acceptProactive) {
      const ready = this.waiting.get(this.next);
      if (!ready) break;
      try { deliver(ready.packet, ready.bytes); } catch {
        // The ordinary decoder may have populated appearance slots before
        // discovering invalid data. Close the affected game connection.
        this.close();
        this.options.failDelivery?.();
        return;
      }
      this.waiting.delete(this.next++);
      if (lease) lease.pending = false;
      this.stats.auxiliary++;
      if (ready.parity) this.stats.parityRepairs++;
      if (ready.packet.t === 'binary' || ready.packet.t === 'view' || ready.packet.t === 'view_delta') {
        this.stats.repairedViews++;
        if (lease) this.warmUntil = performance.now() + RECENT_RESCUE;
      }
    }
  }

  // Accept in wire order, before appearance caches or game side effects see
  // the packet. The caller still decodes every primary compressed envelope.
  primaryBinary(data: Uint8Array, now: number) {
    if (!this.capable) return true;
    const wrapped = binaryPacket(data);
    // A primary FULL DMRB frame (FLAG_FULL=1, FLAG_DELTA=0) is self-contained
    // and resets client appearance/order state. If the server reset its binary
    // sequence (e.g. after mob transfer / admin spawn on older servers -> seq=1)
    // or skipped dropped stale views before a full resync (seq > next), resync
    // our sequence cursor instead of freezing or dropping the connection.
    const flags = data[5];
    const isFull = (flags & 1) !== 0 && (flags & 2) === 0;
    if (isFull && safeSequence(wrapped.seq) &&
        (wrapped.seq > this.next || (wrapped.seq === 1 && this.stats.primary > 0 && this.next > 1))) {
      if (this.lease) this.cancel();
      this.waiting.clear();
      this.next = wrapped.seq + 1;
      this.lastPrimary = now;
      this.stats.primary++;
      return true;
    }
    return !!this.primary(wrapped, now);
  }

  primary(message: WrappedView, now: number): ServerMsg | BinaryView | undefined {
    if (!safeSequence(message.seq) || !message.packet || typeof message.packet.t !== 'string' ||
        message.seq > this.next) throw new Error('Invalid primary view sequence');
    this.lastPrimary = now;
    if (message.seq < this.next) { this.stats.duplicate++; return; }
    if (this.lease && message.seq >= this.lease.from) this.cancel();
    this.waiting.delete(message.seq);
    this.next++;
    for (const key of this.waiting.keys()) if (key < this.next) this.waiting.delete(key);
    this.stats.primary++;
    return message.packet;
  }

  noteView(now: number, previous: ViewMsg | null | undefined, view: ViewMsg) {
    const direction = this.getDirection();
    if (!direction || !previous || previous.eyeId !== view.eyeId || previous.cz !== view.cz ||
        Math.abs(previous.cx - view.cx) > 1 || Math.abs(previous.cy - view.cy) > 1) {
      this.lastStep = -Infinity;
      this.cadence = 0;
      return;
    }
    if (previous.cx === view.cx && previous.cy === view.cy &&
        (previous.eyeStep?.[0] ?? 0) === (view.eyeStep?.[0] ?? 0) &&
        (previous.eyeStep?.[1] ?? 0) === (view.eyeStep?.[1] ?? 0)) return;
    const gap = now - this.lastStep;
    if (this.lastDirection !== direction || gap > RECENT_STEP) this.cadence = 0;
    else if (gap >= 35 && gap <= 70) this.cadence = this.cadence ? 0.8 * this.cadence + 0.2 * gap : gap;
    this.lastDirection = direction;
    this.lastStep = now;
  }

  private clearRequest() {
    this.lease = undefined;
    this.waiting.clear();
  }

  private cancel() {
    const socket = this.socket;
    if (this.lease && socket?.readyState === WebSocket.OPEN) {
      socket.send(JSON.stringify({ t: 'rescue_cancel', through: this.lease.from }));
    }
    this.clearRequest();
  }

  connectNow(now = performance.now()) {
    if (!this.active || !this.capable || this.socket || document.hidden) return;
    if (now >= this.retryAt && now - this.lastOffer >= 4200) {
      this.lastOffer = now;
      this.requestOffer();
    }
  }

  poll(now: number) {
    if (!this.active || !this.capable) return;
    const lease = this.lease;
    if (lease && !this.sameIntent(lease, now)) {
      if (lease.pending && now >= lease.expires) this.stats.timeouts++;
      this.cancel();
    }
    const direction = this.getDirection();
    if (document.hidden) return;
    const socket = this.socket;
    if (!socket) {
      if ((direction || this.proactive) && now >= this.retryAt && now - this.lastOffer >= 4200) {
        this.lastOffer = now;
        this.requestOffer();
      }
      return;
    }
    if (!this.ready || socket.readyState !== WebSocket.OPEN) return;
    if (now - this.lastKeepalive >= 20_000 && (direction || this.proactive)) {
      this.lastKeepalive = now;
      socket.send('{"t":"rescue_keepalive"}');
    }
    if (!direction) return;
    if (this.lease?.pending) return;
    if (!this.cadence || !Number.isFinite(this.lastPrimary) || direction !== this.lastDirection ||
        now - this.lastStep > RECENT_STEP || now - this.lastLookup < REQUEST_INTERVAL) return;
    // Normal traffic sends nothing at its expected cadence. After a repair,
    // arm one request early for a short period and cancel on primary arrival.
    const warm = now < this.warmUntil;
    const threshold = warm ? Math.max(27, this.cadence * 0.65) : Math.max(57, Math.min(71, this.cadence * 1.21));
    if (now - this.lastPrimary < threshold || now - this.lastStep < threshold) return;
    this.lastLookup = now;
    this.clearRequest();
    this.lease = { from: this.next, direction, revision: this.options.getIntentRevision?.() ?? 0,
      expires: now + requestTimeout(this.rtt), pending: true };
    this.stats.requests++;
    socket.send(JSON.stringify({ t: 'rescue_get', from: this.next, grace: warm ? 45 : 0 }));
  }

  private scheduleRetry() {
    const delay = this.options.retryDelay?.() ?? 0;
    if (delay > 0) this.retryAt = performance.now() + delay;
  }

  private stopAuxiliary() {
    this.ready = false;
    this.clearRequest();
    this.warmUntil = -Infinity;
    const socket = this.socket;
    this.socket = undefined;
    if (socket) {
      this.scheduleRetry();
      if (socket.readyState < WebSocket.CLOSING) socket.close();
    }
  }

  close() {
    this.active = false;
    this.stopAuxiliary();
  }
}
