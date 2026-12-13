import { inflateSync } from 'fflate';

// Every band starts with a fresh dictionary and ends at a byte-aligned
// SYNC_FLUSH boundary, leaving it open for the following PNG IDAT.
export function inflateBand(encoded: Uint8Array, expected: number): Uint8Array {
  const stream = new Uint8Array(encoded.length + 2);
  stream.set(encoded);
  stream[encoded.length] = 3; // Empty final DEFLATE block.
  const out = inflateSync(stream, {out: new Uint8Array(expected)});
  if (out.byteLength !== expected) throw new Error('Invalid DMI band length');
  return out;
}
