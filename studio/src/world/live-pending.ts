import { canonicalStackKey, clonePrefab, type MapDocument, type SaveTileEdit } from "./map-doc";
import type { PrefabDto } from "./project-types";

export const SENT_LIMIT = 2000;
// What a server takes in one request
const PART_TILES = 4096, PART_LENGTH = 3_000_000;
export interface PendingNote {
  base: [number, string][];
  sent: [number, string][];
}
type Rect = { x: number; y: number; z: number; width: number; height: number };

const known = new WeakMap<readonly PrefabDto[], string>();

/** Which edited tiles of one map the running game does not have yet, also after a save or an undo */
export class LivePending {
  /** Tiles of each level that the game does not have */
  readonly tiles = new Map<number, Set<number>>();
  /** What the game had before the first edit of a tile, and what it got since */
  private base = new Map<number, string>();
  private sent = new Map<number, string>();
  private checkpoints = new Map<string, Map<number, string>>();

  constructor(private doc: MapDocument, note?: PendingNote) {
    for (const [key, hash] of note?.base ?? []) this.base.set(key, hash);
    for (const [key, hash] of note?.sent ?? []) this.sent.set(key, hash);
    this.update();
  }

  get count(): number {
    let sum = 0;
    for (const tiles of this.tiles.values()) sum += tiles.size;
    return sum;
  }

  update(): void {
    const { doc } = this;
    for (const { x, y, z } of doc.changedTiles()) {
      const key = this.key(x, y, z);
      if (!this.base.has(key)) this.base.set(key, hashOf(doc.getOriginalStack(x, y, z)));
    }
    this.tiles.clear();
    for (const [key, before] of this.base) {
      const { x, y, z } = this.at(key), stack = doc.getStack(x, y, z);
      if (!stack || hashOf(stack) === (this.sent.get(key) ?? before)) continue;
      const level = this.tiles.get(z);
      if (level) level.add(doc.tileIndex(x, y));
      else this.tiles.set(z, new Set([doc.tileIndex(x, y)]));
    }
  }

  edits(): SaveTileEdit[] {
    const found: SaveTileEdit[] = [];
    for (const [z, tiles] of this.tiles) {
      for (const index of tiles) {
        const x = index % this.doc.width + 1, y = Math.floor(index / this.doc.width) + 1;
        found.push({ x, y, z, stack: this.doc.getStack(x, y, z)!.map(clonePrefab) });
      }
    }
    return found;
  }

  /** The content that was sent counts, the tile may have been edited since */
  pushed(edits: SaveTileEdit[]): void {
    for (const { x, y, z, stack } of edits) this.gameHas(x, y, z, stack);
    this.update();
  }

  pulled({ x, y, z, width, height }: Rect): void {
    for (let dy = 0; dy < height; dy++) {
      for (let dx = 0; dx < width; dx++) {
        const stack = this.doc.getStack(x + dx, y + dy, z);
        if (stack) this.gameHas(x + dx, y + dy, z, stack);
      }
    }
    this.update();
  }

  save(checkpoint: string): void {
    this.checkpoints.set(checkpoint, new Map(this.sent));
  }

  /** The game is back at the checkpoint. One from before a reload is not known, so everything counts as missing again */
  rewind(checkpoint: string): void {
    this.sent = new Map(this.checkpoints.get(checkpoint));
    this.update();
  }

  note(): PendingNote | undefined {
    if (!this.base.size || this.base.size > SENT_LIMIT || this.sent.size > SENT_LIMIT) return;
    return { base: [...this.base], sent: [...this.sent] };
  }

  private gameHas(x: number, y: number, z: number, stack: readonly PrefabDto[]): void {
    const key = this.key(x, y, z);
    if (!this.base.has(key)) {
      const original = hashOf(this.doc.getOriginalStack(x, y, z));
      if (original === hashOf(stack)) return;
      this.base.set(key, original);
    }
    this.sent.set(key, hashOf(stack));
  }

  private key(x: number, y: number, z: number): number {
    return (z - 1) * this.doc.width * this.doc.height + this.doc.tileIndex(x, y);
  }

  private at(key: number): { x: number; y: number; z: number } {
    const { width, height } = this.doc, layer = width * height, index = key % layer;
    return { x: index % width + 1, y: Math.floor(index / width) + 1, z: Math.floor(key / layer) + 1 };
  }
}

/** Edits in pieces that a server takes */
export function pushParts(edits: SaveTileEdit[], tiles = PART_TILES, length = PART_LENGTH): SaveTileEdit[][] {
  const parts: SaveTileEdit[][] = [];
  let size = Infinity;
  for (const edit of edits) {
    const own = JSON.stringify(edit).length;
    if (size + own > length || parts.at(-1)!.length >= tiles) {
      parts.push([]);
      size = 0;
    }
    parts.at(-1)!.push(edit);
    size += own;
  }
  return parts;
}

function hashOf(stack: readonly PrefabDto[] | null): string {
  if (!stack) return "";
  let hash = known.get(stack);
  if (hash === undefined) known.set(stack, hash = textHash(canonicalStackKey(stack)));
  return hash;
}

// 53 bits, so two different tiles do not look the same by accident
export function textHash(text: string): string {
  let a = 0xdeadbeef, b = 0x41c6ce57;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    a = Math.imul(a ^ code, 2654435761);
    b = Math.imul(b ^ code, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return (4294967296 * (2097151 & b) + (a >>> 0)).toString(36);
}
