import { isDmrbFrame } from './protocol.js';
const HEADER_BYTES = 18;
const MAX_DATAGRAM = 1150;
const MAX_DECODED = 48 * 1024;
const MAX_SHARDS = 4;
export const WINDOW = 8;
export const datagramTTL = (rtt: number) => Math.max(150, rtt + 80);

interface PartialRescue {
  readonly deadline: number;
  readonly count: number;
  readonly stride: number;
  readonly packedLength: number;
  readonly decodedLength: number;
  readonly shards: (Uint8Array<ArrayBuffer> | undefined)[];
  received: number;
  wireBytes: number;
}

export interface CompressedRescue {
  seq: number;
  packed: Uint8Array<ArrayBuffer>;
  decodedLength: number;
  wireBytes: number;
  deadline: number;
  recovered: boolean;
}

/** Reassemble bounded copies of exact ordered payloads for one side session.
 * Missing or rejected data leaves the ordinary reliable stream authoritative. */
export class RescueDatagrams {
  private readonly active = new Map<number, PartialRescue>();
  private readonly completed = new Map<number, number>();

  constructor(private readonly generation: number, private readonly getNext: () => number, private readonly rtt = () => 0) {}

  push(bytes: Uint8Array<ArrayBuffer>, now: number): CompressedRescue | undefined {
    const next = this.getNext();
    for (const [seq, partial] of this.active) {
      if (seq < next || now >= partial.deadline) {
        this.active.delete(seq);
        if (seq >= next) this.completed.set(seq, now + datagramTTL(this.rtt()));
      }
    }
    for (const [seq, deadline] of this.completed) {
      if (seq < next || now >= deadline) this.completed.delete(seq);
    }
    if (!this.generation || bytes.length <= HEADER_BYTES || bytes.length > MAX_DATAGRAM ||
      bytes[0] !== 0xd7 || bytes[1] !== 1) return;
    const header = new DataView(bytes.buffer, bytes.byteOffset, HEADER_BYTES);
    const generation = header.getUint32(2), seq = header.getUint32(6);
    if (generation !== this.generation || !seq || seq < next || seq >= next + WINDOW || this.completed.has(seq)) return;
    const index = bytes[10], count = bytes[11];
    const packedLength = header.getUint16(12), stride = header.getUint16(14), decodedLength = header.getUint16(16);
    const lastLength = packedLength - (count - 1) * stride;
    if (!count || count > MAX_SHARDS || index > count || !stride || stride > MAX_DATAGRAM - HEADER_BYTES ||
      !decodedLength || decodedLength > MAX_DECODED || lastLength <= 0 || lastLength > stride ||
      bytes.length - HEADER_BYTES !== (index === count - 1 ? lastLength : stride)) return;

    let record = this.active.get(seq);
    if (!record) {
      record = {
        deadline: now + datagramTTL(this.rtt()), count, stride, packedLength, decodedLength,
        shards: new Array(count + 1), received: 0, wireBytes: 0,
      };
      this.active.set(seq, record);
    }
    if (record.count !== count || record.packedLength !== packedLength || record.stride !== stride ||
      record.decodedLength !== decodedLength || record.shards[index]) return;
    record.shards[index] = bytes.slice(HEADER_BYTES);
    record.received++;
    record.wireBytes += bytes.length;
    if (record.received < count) return;

    // With at least count distinct shards there is at most one missing data
    // shard. If it is absent, the parity shard must be present.
    const missing = record.shards.slice(0, count).findIndex(shard => shard === undefined);
    if (missing >= 0) {
      const recovered = record.shards[count]!;
      for (const shard of record.shards.slice(0, count)) {
        if (shard) for (let i = 0; i < shard.length; i++) recovered[i] ^= shard[i];
      }
      record.shards[missing] = recovered.subarray(0, missing === count - 1 ? lastLength : stride);
    }
    const packed = new Uint8Array(packedLength);
    for (let i = 0; i < count; i++) packed.set(record.shards[i]!, i * stride);
    this.active.delete(seq);
    this.completed.set(seq, record.deadline);
    return { seq, packed, decodedLength, wireBytes: record.wireBytes, deadline: record.deadline, recovered: missing >= 0 };
  }
}

/** Enforce the decoded cap before accepting JSON or handing it to the game. */
export async function inflateRescueDatagram(packet: CompressedRescue): Promise<string | Uint8Array | undefined> {
  try {
    const stream = new Blob([packet.packed]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
    const reader = stream.getReader();
    const out = new Uint8Array(packet.decodedLength);
    let at = 0;
    while (true) {
      const next = await reader.read();
      if (next.done) break;
      if (at + next.value.length > out.length) {
        await reader.cancel();
        return;
      }
      out.set(next.value, at);
      at += next.value.length;
    }
    if (at === out.length) return isDmrbFrame(out) ? out : new TextDecoder('utf-8', { fatal: true }).decode(out);
  } catch { /* An invalid rescue copy must not poison the reliable decoder. */ }
}
