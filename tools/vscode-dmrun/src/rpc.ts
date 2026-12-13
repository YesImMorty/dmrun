/**
 * Native Node.js `Content-Length` framed JSON-RPC 2.0 codec.
 * Wire-compatible with `tools/dm-lsp/src/rpc.rs` (LSP 3.17 / DAP stdio framing).
 */

export const MAX_MESSAGE_BYTES = 64 * 1024 * 1024; // 64 MiB (matches dmrun-lsp)

const CRLF_SEP = Buffer.from("\r\n\r\n", "ascii");
const LF_SEP = Buffer.from("\n\n", "ascii");

export interface JsonRpcRequest {
  jsonrpc: "2.0";
  id: number | string;
  method: string;
  params?: unknown;
}

export interface JsonRpcNotification {
  jsonrpc: "2.0";
  method: string;
  params?: unknown;
}

export interface JsonRpcError {
  code: number;
  message: string;
  data?: unknown;
}

export interface JsonRpcResponse {
  jsonrpc: "2.0";
  id: number | string | null;
  result?: unknown;
  error?: JsonRpcError;
}

export type JsonRpcMessage = JsonRpcRequest | JsonRpcNotification | JsonRpcResponse;

/**
 * Encode any JSON-serializable payload with a UTF-8 byte-accurate `Content-Length` header.
 */
export function encodeMessage(payload: unknown): Buffer {
  const body = Buffer.from(JSON.stringify(payload), "utf8");
  const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "ascii");
  return Buffer.concat([header, body]);
}

export interface MessageReaderOptions {
  maxMessageBytes?: number;
  onMessage?: (msg: unknown) => void;
  onError?: (err: Error) => void;
}

/**
 * Incremental byte-stream reader for `Content-Length`-framed JSON-RPC 2.0 messages.
 *
 * Safely handles:
 * - Multi-byte UTF-8 sequences (e.g. Chinese text, emoji) split across chunk boundaries
 * - Arbitrary chunk fragmentation (including 1-byte chunks)
 * - Multiple complete frames arriving in a single chunk
 * - Additional headers such as `Content-Type` and case-insensitive `Content-Length`
 * - Both `\r\n\r\n` and `\n\n` header terminators and stray blank lines between frames
 */
export class MessageReader {
  private buffer: Buffer = Buffer.alloc(0);
  private expectedBodyLength: number | null = null;
  private readonly maxBytes: number;
  private readonly onMessage?: (msg: unknown) => void;
  private readonly onError?: (err: Error) => void;

  constructor(options: MessageReaderOptions = {}) {
    this.maxBytes = options.maxMessageBytes ?? MAX_MESSAGE_BYTES;
    this.onMessage = options.onMessage;
    this.onError = options.onError;
  }

  /**
   * Feed an incoming raw chunk into the frame parser.
   * Returns all complete JSON messages decoded from this chunk (also invokes `onMessage`).
   */
  push(chunk: Buffer | Uint8Array | string): unknown[] {
    const incoming =
      typeof chunk === "string"
        ? Buffer.from(chunk, "utf8")
        : Buffer.isBuffer(chunk)
          ? chunk
          : Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);

    if (incoming.length > 0) {
      this.buffer = this.buffer.length === 0 ? incoming : Buffer.concat([this.buffer, incoming]);
    }

    const decoded: unknown[] = [];

    while (true) {
      if (this.expectedBodyLength === null) {
        // Skip stray leading blank lines (\r or \n) between frames.
        let leading = 0;
        while (
          leading < this.buffer.length &&
          (this.buffer[leading] === 0x0d || this.buffer[leading] === 0x0a)
        ) {
          leading += 1;
        }
        if (leading > 0) {
          this.buffer = this.buffer.subarray(leading);
        }
        if (this.buffer.length === 0) {
          break;
        }

        const crlfIdx = this.buffer.indexOf(CRLF_SEP);
        const lfIdx = this.buffer.indexOf(LF_SEP);
        let sepIdx = -1;
        let sepLen = 0;
        if (crlfIdx !== -1 && (lfIdx === -1 || crlfIdx < lfIdx)) {
          sepIdx = crlfIdx;
          sepLen = 4;
        } else if (lfIdx !== -1) {
          sepIdx = lfIdx;
          sepLen = 2;
        }

        if (sepIdx === -1) {
          // Wait for remaining header bytes.
          if (this.buffer.length > 64 * 1024) {
            this.fail(new Error("JSON-RPC header block exceeded 64 KiB without terminator"));
          }
          break;
        }

        const headerText = this.buffer.subarray(0, sepIdx).toString("ascii");
        this.buffer = this.buffer.subarray(sepIdx + sepLen);

        const contentLength = parseContentLength(headerText);
        if (contentLength === null) {
          this.fail(new Error(`Missing or invalid Content-Length header: ${JSON.stringify(headerText)}`));
          break;
        }
        if (contentLength > this.maxBytes) {
          this.fail(
            new Error(
              `JSON-RPC message length ${contentLength} exceeds maximum allowed (${this.maxBytes} bytes)`
            )
          );
          break;
        }
        this.expectedBodyLength = contentLength;
      }

      if (this.buffer.length < this.expectedBodyLength) {
        break;
      }

      const bodySlice = this.buffer.subarray(0, this.expectedBodyLength);
      this.buffer = this.buffer.subarray(this.expectedBodyLength);
      this.expectedBodyLength = null;

      try {
        const parsed: unknown = JSON.parse(bodySlice.toString("utf8"));
        decoded.push(parsed);
        this.onMessage?.(parsed);
      } catch (err) {
        const error = err instanceof Error ? err : new Error(String(err));
        this.fail(new Error(`Invalid JSON-RPC payload: ${error.message}`));
        break;
      }
    }

    return decoded;
  }

  /** Number of buffered bytes waiting for completion. */
  get pendingBytes(): number {
    return this.buffer.length;
  }

  /** Reset parser state and discard buffered bytes. */
  reset(): void {
    this.buffer = Buffer.alloc(0);
    this.expectedBodyLength = null;
  }

  private fail(err: Error): void {
    this.reset();
    if (this.onError) {
      this.onError(err);
    } else {
      throw err;
    }
  }
}

function parseContentLength(headerBlock: string): number | null {
  let contentLength: number | null = null;
  const lines = headerBlock.split(/\r?\n/);
  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line) {
      continue;
    }
    const colon = line.indexOf(":");
    if (colon === -1) {
      continue;
    }
    const name = line.slice(0, colon).trim().toLowerCase();
    const value = line.slice(colon + 1).trim();
    if (name === "content-length") {
      if (!/^\d+$/.test(value)) {
        return null;
      }
      const parsed = Number.parseInt(value, 10);
      if (!Number.isSafeInteger(parsed) || parsed < 0) {
        return null;
      }
      contentLength = parsed;
    }
  }
  return contentLength;
}
