import { TileAtlas } from './tile-atlas.js';
const ATLAS_BATCH_TYPE = 'application/vnd.dmrun.atlas-batch';
export const TILE_BATCH_TYPE = 'application/vnd.dmrun.tile-atlas-batch';
export const TILE_SINGLE = Symbol('negotiated single atlas');
const MAX_BATCH_PAYLOAD = 8 * 1024 * 1024;

/** Release each original PNG as soon as its bounded wire member is complete. */
export async function readAtlasBatch(response: Response, members: number,
  publish: (index: number, blob: Blob | TileAtlas | typeof TILE_SINGLE) => void) {
  const mime = response.headers.get('Content-Type');
  const tiles = mime === TILE_BATCH_TYPE;
  if (!tiles && mime !== ATLAS_BATCH_TYPE) return;
  const header = new Uint8Array(4);
  const length = new DataView(header.buffer);
  // Older servers reserve lengths while writing members. Allow the bounded
  // number of trailing length words as well as the original payload budget.
  let remaining = MAX_BATCH_PAYLOAD + members * header.length;
  const singles: number[] = [];
  let index = 0;
  let used = 0;
  let data: Uint8Array<ArrayBuffer> | undefined;

  const consume = (chunk: Uint8Array) => {
    if (chunk.byteLength > remaining) throw new Error('oversized atlas batch');
    remaining -= chunk.byteLength;
    for (let offset = 0; offset < chunk.length;) {
      if (index === members) throw new Error('trailing atlas batch bytes');
      const target = data ?? header;
      const amount = Math.min(target.length - used, chunk.length - offset);
      target.set(chunk.subarray(offset, offset + amount), used);
      used += amount;
      offset += amount;
      if (used !== target.length) continue;
      used = 0;
      if (data) {
        if (tiles && data.length === 4 && data[0] === 0x53 && data[1] === 0x49 && data[2] === 0x4e && data[3] === 0x47) singles.push(index++);
        else if (tiles && data[0] === 0x44) publish(index++, TileAtlas.parse(data));
        else {
          const isWebp = data.length >= 12
            && data[0] === 0x52 && data[1] === 0x49 && data[2] === 0x46 && data[3] === 0x46
            && data[8] === 0x57 && data[9] === 0x45 && data[10] === 0x42 && data[11] === 0x50;
          publish(index++, new Blob([data], { type: isWebp ? 'image/webp' : 'image/png' }));
        }
        data = undefined;
      } else {
        const size = length.getUint32(0, true);
        if (size > MAX_BATCH_PAYLOAD) throw new Error('oversized atlas member');
        if (size) data = new Uint8Array(size);
        // Let the caller fall back for empty slots after the batch ends,
        // so a large individual request cannot delay later small members.
        else index++;
      }
    }
  };

  const reader = response.body?.getReader?.();
  if (reader) {
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        consume(value);
      }
    } catch (error) {
      void reader.cancel().catch(() => {});
      throw error;
    } finally {
      reader.releaseLock();
    }
  } else {
    consume(new Uint8Array(await response.arrayBuffer()));
  }
  if (index !== members || used !== 0 || data) throw new Error('truncated atlas batch');
  for (const i of singles) publish(i, TILE_SINGLE);
}
