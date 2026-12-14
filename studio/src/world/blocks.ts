import { index, type Item, type Plan, type Tile } from "./model";
import type { Cell, Pos } from "./scene";

// Never let a source key escape its own DMM dictionary. Tiles and rendered
// cells are immutable snapshots, including when a paste overlaps its source.
type Entry = Pos & { tile: Tile; cell: Cell };
export type Block = {
  readonly plan: Plan;
  readonly width: number;
  readonly height: number;
  readonly from: Pos;
  readonly entries: readonly Entry[];
  // The shelf holds the untouched snapshot so four turns restore exact DMM keys.
  readonly source?: Block;
  readonly turns?: number;
};
// Only a turn that began with an inherited direction can return to inheritance.
// Remember that initial direction even if the project index changes mid-turn.
// Like history, this metadata belongs to the edited item, never to a draft.
const inheritedTurns = new WeakMap<Item, { item: Item; dir: number }>();

// A clipboard takes the current value. A pasted explicit direction must not
// turn back into an inherited one because of an earlier turn at the source.
export function copyTile(tile: Tile): Tile {
  if (!tile.objects?.some(item => inheritedTurns.has(item))) return tile;
  return { ...tile, objects: tile.objects.map(item => inheritedTurns.has(item) ? { ...item } : item) };
}

export function capture(plan: Plan, a: Pos, b: Pos): Block {
  if (!plan.contains(a) || !plan.contains(b)) throw Error("blockBounds");
  const from = { x: Math.min(a.x, b.x), y: Math.max(a.y, b.y) };
  const width = Math.abs(a.x - b.x) + 1, height = Math.abs(a.y - b.y) + 1;
  const entries: Entry[] = [];
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = index({ x: from.x + x, y: from.y - y }, plan.width);
      const tile = plan.tiles[i];
      if (tile) entries.push({ x, y, tile: copyTile(tile), cell: plan.cells[i] });
    }
  }
  if (!entries.length) throw Error("hole");
  return { plan, width, height, from, entries };
}
// Directions in DM are bitmasks. Only literal object directions can be
// changed without guessing defaults supplied by a type or a project script.
const clockwise = new Map([[1, 4], [4, 2], [2, 8], [8, 1], [5, 6], [6, 10], [10, 9], [9, 5]]);
export function rotateObject(plan: Plan, tile: Tile, item: Item, indexedDir?: number): Item | undefined {
  const literal = plan.object(tile, item).vars.find((v) => v.key === "dir")?.value.trim();
  const original = literal === undefined
    ? indexedDir
    : /^(1|2|4|5|6|8|9|10)$/.test(literal)
    ? Number(literal)
    : undefined;
  const current = item.dir ?? original;
  if (current === undefined) return;
  const dir = clockwise.get(current);
  if (!dir) return;
  if (literal !== undefined && "source_index" in item && dir === original) {
    return { source_index: item.source_index };
  }
  const start = item.dir === undefined && literal === undefined
    ? { item, dir: current }
    : inheritedTurns.get(item);
  if (start?.dir === dir) return start.item;
  const next = plan.oriented(item, dir);
  if (start) inheritedTurns.set(next, start);
  return next;
}
function turnTile(plan: Plan, tile: Tile) {
  let rotated = false;
  const objects = plan.objects(tile).map((item) => {
    const next = rotateObject(plan, tile, item);
    if (!next) return item;
    rotated = true;
    return next;
  });
  return rotated ? plan.withObjects(tile, objects) : tile;
}

/** Turn the preview, never the plan. Block coordinates start at the top left. */
export function rotateBlock(block: Block): Block {
  const source = block.source ?? block;
  const turns = ((block.turns ?? 0) + 1) % 4;
  if (!turns) return source;
  const plan = block.plan;
  const entries = block.entries.map((entry) => {
    const tile = turnTile(plan, entry.tile);
    const cell = tile === entry.tile ? entry.cell : plan.view(tile);
    return { x: block.height - 1 - entry.y, y: entry.x, tile, cell };
  });
  return { plan, width: block.height, height: block.width, entries, from: block.from, source, turns };
}

export function fits(block: Block, p: Pos) {
  const { width, height, entries, plan } = block;
  if (!plan.contains(p) || p.x + width - 1 > plan.width || p.y - height + 1 < 1) return false;
  const corner = index(p, plan.width);
  return !plan.source || entries.every(({ x, y }) => !!plan.tiles[corner + x - y * plan.width]);
}
export function paste(plan: Plan, block: Block, p: Pos) {
  if (plan !== block.plan || !fits(block, p)) throw Error("blockBounds");
  const corner = index(p, plan.width);
  const edits = new Map<number, Tile>();
  for (const { x, y, tile } of block.entries) edits.set(corner + x - y * plan.width, tile);
  return plan.edit(edits.keys(), (_, i) => edits.get(i)!);
}

// A bounded in-memory shelf stays with the draft across language changes,
// never across different maps, workspace connections or page reloads.
const recent = new WeakMap<Plan, Block[]>();
export const blocksFor = (plan: Plan) => recent.get(plan) ?? [];
export function remember(block: Block) {
  const blocks = [block, ...blocksFor(block.plan).filter((b) => b !== block)].slice(0, 4);
  recent.set(block.plan, blocks);
  return blocks;
}
