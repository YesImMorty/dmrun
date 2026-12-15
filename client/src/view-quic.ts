import { isDmrbFrame } from './protocol.js';
// WebTransport exposes an ordered application control stream and independent
// incoming payload streams. The rescue sequencer still decides what can apply.
export interface ViewQuicOffer {
  url: URL;
  pin?: Uint8Array<ArrayBuffer>;
}

const MAX_CONTROL = 512;
const MAX_PACKET = 48 * 1024;

export function viewQuicOffer(url: string, pin: unknown): ViewQuicOffer | undefined {
  try {
    const endpoint = new URL(url);
    if (endpoint.protocol !== 'https:' || endpoint.hostname !== location.hostname ||
        endpoint.pathname !== '/dmrun-view-quic' || endpoint.search || endpoint.hash ||
        endpoint.username || endpoint.password) return;
    if (pin !== undefined && pin !== null && (typeof pin !== 'string' || !/^[0-9a-f]{64}$/i.test(pin))) return;
    return { url: endpoint, pin: typeof pin === 'string'
      ? Uint8Array.from(pin.match(/../g)!, hex => parseInt(hex, 16)) : undefined };
  } catch { return; }
}

export class ViewQuicSocket {
  readyState: number = WebSocket.CONNECTING;
  onopen: ((event: Event) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string | ArrayBuffer>) => void) | null = null;
  ondatagram: ((bytes: Uint8Array<ArrayBuffer>) => void) | null = null;
  readonly stats = { payloadStreams: 0, datagrams: 0 };
  private transport?: WebTransport;
  private writer?: WritableStreamDefaultWriter<Uint8Array>;
  private readonly decoder = new TextDecoder('utf-8', { fatal: true });
  private readonly encoder = new TextEncoder();
  private attempts = 0;

  constructor(offer: ViewQuicOffer) {
    void this.open(offer).catch(() => this.fail());
  }

  send(text: string) {
    const writer = this.writer;
    if (!writer || this.readyState !== WebSocket.OPEN) return;
    const bytes = this.encoder.encode(text);
    if (!bytes.length || bytes.length > MAX_CONTROL || ++this.attempts > 8) {
      this.fail();
      return;
    }
    const frame = new Uint8Array(bytes.length + 2);
    new DataView(frame.buffer).setUint16(0, bytes.length);
    frame.set(bytes, 2);
    void writer.write(frame).catch(() => this.fail()).finally(() => this.attempts--);
  }

  close() {
    if (this.readyState === WebSocket.CLOSED) return;
    this.readyState = WebSocket.CLOSED;
    this.transport?.close();
    this.onclose?.(new CloseEvent('close'));
  }

  private fail() {
    if (this.readyState === WebSocket.CLOSED) return;
    this.onerror?.(new Event('error'));
    this.close();
  }

  private emit(bytes: Uint8Array<ArrayBuffer>) {
    if (this.readyState === WebSocket.OPEN)
      this.onmessage?.(new MessageEvent('message', { data: isDmrbFrame(bytes) ? bytes.slice().buffer : this.decoder.decode(bytes) }));
  }

  private async open(offer: ViewQuicOffer) {
    const transport = this.transport = new WebTransport(offer.url.href, {
      // This lane should be independently congestion-controlled and use UDP.
      allowPooling: false,
      requireUnreliable: true,
      ...(offer.pin ? { serverCertificateHashes: [{ algorithm: 'sha-256', value: offer.pin }] } : {}),
    });
    void transport.closed.then(() => this.close(), () => this.fail());
    const timer = setTimeout(() => this.fail(), 3000);
    try {
      await transport.ready;
      const control = await transport.createBidirectionalStream();
      if (this.readyState === WebSocket.CLOSED) return;
      this.writer = control.writable.getWriter();
      this.readyState = WebSocket.OPEN;
      this.onopen?.(new Event('open'));
      void this.controls(control.readable).catch(() => this.fail());
      void this.streams(transport.incomingUnidirectionalStreams).catch(() => this.fail());
      void this.datagrams(transport.datagrams.readable).catch(() => this.fail());
    } finally {
      clearTimeout(timer);
    }
  }

  private async controls(stream: ReadableStream<Uint8Array<ArrayBuffer>>) {
    const reader = stream.getReader();
    const pending = new Uint8Array(MAX_CONTROL + 2);
    let filled = 0;
    let target = 2;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) { this.close(); return; }
      let offset = 0;
      while (offset < value.length) {
        const count = Math.min(value.length - offset, target - filled);
        pending.set(value.subarray(offset, offset + count), filled);
        filled += count;
        offset += count;
        if (filled !== target) continue;
        if (target === 2) {
          target = 2 + new DataView(pending.buffer).getUint16(0);
          if (target > pending.length || target === 2) throw new Error('Invalid QUIC control');
        } else {
          this.emit(pending.subarray(2, filled));
          filled = 0;
          target = 2;
        }
      }
    }
  }

  private async streams(streams: ReadableStream<ReadableStream<Uint8Array<ArrayBuffer>>>) {
    const reader = streams.getReader();
    let active = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      if (active >= 8) { void value.cancel().catch(() => {}); continue; }
      active++;
      // Streams are read concurrently. A lost packet on one stream must not
      // stop a newer stream from becoming visible to the application.
      void this.packet(value).catch(() => {}).finally(() => active--);
    }
  }

  private async packet(stream: ReadableStream<Uint8Array<ArrayBuffer>>) {
    const reader = stream.getReader();
    const bytes = new Uint8Array(MAX_PACKET);
    let length = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (length + value.length > bytes.length) { await reader.cancel(); return; }
      bytes.set(value, length);
      length += value.length;
    }
    if (length) {
      this.stats.payloadStreams++;
      this.emit(bytes.subarray(0, length));
    }
  }

  private async datagrams(stream: ReadableStream<Uint8Array<ArrayBuffer>>) {
    const reader = stream.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      this.stats.datagrams++;
      if (this.readyState === WebSocket.OPEN) this.ondatagram?.(value);
    }
  }
}
