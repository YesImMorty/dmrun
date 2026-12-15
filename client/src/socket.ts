import { inflateSync } from 'fflate';
import { isDmrbFrame } from './protocol.js';

// Each upgraded connection has its own raw DEFLATE context. Message lengths
// are outside the compressed stream, since Web Streams choose their own chunks.
export function socketUrl(page: string, port: string | null, params: URLSearchParams): URL {
  const url = new URL('.', page);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  if (port) url.port = port;
  url.search = params.toString();
  return url;
}

export function rawInflater(): DecompressionStream | undefined {
  try { return new DecompressionStream('deflate-raw'); }
  catch { return undefined; }
}

// Include a sentinel byte: fflate truncates output to the provided buffer.
export function inflateFrame(compressed: Uint8Array, expectedLen: number): Uint8Array {
  if (!Number.isInteger(expectedLen) || expectedLen < 0 || expectedLen > 16 * 1024 * 1024)
    throw new Error(`Invalid inflated length ${expectedLen}`);
  const data = inflateSync(compressed, { out: new Uint8Array(expectedLen + 1) });
  if (data.length > expectedLen) throw new Error(`Inflated payload exceeded expected ${expectedLen} bytes`);
  if (data.length !== expectedLen) throw new Error(`Inflated payload length mismatch: expected ${expectedLen}, got ${data.length}`);
  return data;
}

export async function inflateRawBytes(compressed: Uint8Array, expectedLen: number) {
  return inflateFrame(compressed, expectedLen);
}

// Never persist authentication parameters. Reconnect reloads the page.
export function binaryFallback(endpoint: URL, mark = false): boolean {
  const key = 'dmrun.delta:' + endpoint.origin + endpoint.pathname;
  try {
    if (mark) sessionStorage.setItem(key, '1');
    return sessionStorage.getItem(key) === '1';
  } catch { return false; }
}

export class SocketDecoder<T = never> {
  private readonly writer: WritableStreamDefaultWriter<BufferSource>;
  private readonly drained: Promise<void>;
  private frames: { length: number; wire: number; receipt?: T }[] = [];
  private parts: Uint8Array[] = [];
  private received = 0;
  private readonly utf8 = new TextDecoder('utf-8', { fatal: true });

  constructor(
    stream: DecompressionStream,
    receive: (text: string, bytes: number, receipt?: T) => void,
    fail: (error: unknown) => void,
    receiveBinary?: (data: Uint8Array, bytes: number, receipt?: T) => void,
  ) {
    this.writer = stream.writable.getWriter();
    this.drained = stream.readable.pipeTo(new WritableStream({
      write: chunk => {
        let offset = 0;
        while (offset < chunk.length) {
          const frame = this.frames[0];
          if (!frame) throw new Error('Unexpected inflated WebSocket data');
          const size = Math.min(chunk.length - offset, frame.length - this.received);
          const part = chunk.subarray(offset, offset + size);
          this.received += size;
          offset += size;
          if (this.received < frame.length) {
            this.parts.push(part);
            continue;
          }
          let data = part;
          if (this.parts.length) {
            data = new Uint8Array(frame.length);
            let pos = 0;
            for (const piece of this.parts) { data.set(piece, pos); pos += piece.length; }
            data.set(part, pos);
            this.parts = [];
          }
          this.received = 0;
          this.frames.shift();
          if (receiveBinary && isDmrbFrame(data)) {
            receiveBinary(data, frame.wire, frame.receipt);
          } else {
            receive(this.utf8.decode(data), frame.wire, frame.receipt);
          }
        }
      },
    }));
    void this.drained.catch(fail);
  }

  write(frame: ArrayBuffer, receipt?: T): Promise<void> {
    const length = new DataView(frame).getUint32(0);
    if (!length || length > 64 * 1024 * 1024) throw new Error('Invalid WebSocket JSON length');
    this.frames.push({ length, wire: frame.byteLength, receipt });
    return this.writer.write(new Uint8Array(frame, 4));
  }

  async finish(): Promise<void> {
    // Sync-flushed sessions end at a byte boundary. Terminate the raw stream
    // locally after the last queued write and deliver any remaining messages.
    await this.writer.write(Uint8Array.of(3, 0));
    await this.writer.close();
    await this.drained;
    if (this.frames.length) throw new Error('Incomplete WebSocket JSON');
  }
}
