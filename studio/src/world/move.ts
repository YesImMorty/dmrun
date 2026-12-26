import { isPrefabLocked, isPrefabVisible } from "./layers";
import { clonePrefab, type MapDocument, makePrefab, parseNumericVar, setPrefabVar } from "./map-doc";
import type { LayerFilterState, PrefabDto, ProjectIndexV2 } from "./project-types";
import type { SelectionRect } from "./sessions";

export interface ObjectPlace {
  x: number;
  y: number;
  z: number;
  index: number;
}
export interface Shift {
  x: number;
  y: number;
}

/** Puts one object on top of another tile and returns its new place */
export function moveObject(doc: MapDocument, from: ObjectPlace, to: Shift): ObjectPlace | undefined {
  const source = doc.getStack(from.x, from.y, from.z), target = doc.getStack(to.x, to.y, from.z);
  const item = source?.[from.index];
  if (!source || !target || !item || item.kind === "area") return undefined;
  if (to.x === from.x && to.y === from.y) return from;
  const left = source.filter((_, i) => i !== from.index);
  if (item.kind === "turf" && !left.some(isTurf)) left.splice(groundAt(left), 0, emptyTurf());
  const next = item.kind === "turf" ? target.filter((other) => !isTurf(other)) : [...target];
  const index = groundAt(next);
  next.splice(index, 0, item);
  doc.setTileStack(from.x, from.y, left, from.z);
  doc.setTileStack(to.x, to.y, next, from.z);
  return { ...to, z: from.z, index };
}

export function nudgeObject(doc: MapDocument, at: ObjectPlace, by: Shift, index?: ProjectIndexV2): boolean {
  const stack = doc.getStack(at.x, at.y, at.z), item = stack?.[at.index];
  if (!stack || !item) return false;
  const next = stack.map(clonePrefab);
  next[at.index] = offset(offset(item, "pixel_x", by.x, index), "pixel_y", by.y, index);
  return doc.setTileStack(at.x, at.y, next, at.z);
}

/** Keeps the whole area on the map */
export function clampShift(doc: MapDocument, area: SelectionRect, by: Shift): Shift {
  const clamp = (value: number, start: number, size: number, limit: number) => Math.max(1 - start, Math.min(limit - size - start + 1, value));
  return { x: clamp(by.x, area.x, area.width, doc.width), y: clamp(by.y, area.y, area.height, doc.height) };
}

/** What layers hide or lock stays, on the tiles the area leaves and on those it lands on */
export function moveArea(
  doc: MapDocument, area: SelectionRect, by: Shift, z: number, filter: LayerFilterState, index?: ProjectIndexV2,
): boolean {
  if (!by.x && !by.y) return false;
  const free = (item: PrefabDto) => {
    const meta = index?.types[item.path];
    return isPrefabVisible(item, filter, meta) && !isPrefabLocked(item, filter, meta);
  };
  const lifted: { x: number; y: number; items: PrefabDto[]; kept: PrefabDto[]; destProtected: Set<PrefabDto["kind"]> }[] = [];
  for (let y = area.y; y < area.y + area.height; y++) {
    for (let x = area.x; x < area.x + area.width; x++) {
      const stack = doc.getStack(x, y, z), dest = doc.getStack(x + by.x, y + by.y, z);
      if (!stack || !dest) continue;
      const destProtected = new Set(dest.filter((item) => isGround(item) && !free(item)).map((item) => item.kind));
      const canMove = (item: PrefabDto) => free(item) && !destProtected.has(item.kind);
      lifted.push({
        x, y,
        items: stack.filter(canMove),
        kept: stack.filter((item) => !canMove(item)),
        destProtected,
      });
    }
  }
  let moved = false;
  for (const { x, y, kept } of lifted) {
    moved = doc.setTileStack(x, y, grounded(kept), z) || moved;
  }
  for (const { x, y, items, destProtected } of lifted) {
    const target = doc.getStack(x + by.x, y + by.y, z);
    if (!target) continue;
    const has = (kind: PrefabDto["kind"]) => items.some((item) => item.kind === kind);
    const stays = target.filter((item) => isGround(item) ? destProtected.has(item.kind) || !has(item.kind) : !free(item));
    const all = [...stays, ...items];
    const next = [...all.filter((item) => !isGround(item)), ...all.filter(isTurf), ...all.filter((item) => item.kind === "area")];
    moved = doc.setTileStack(x + by.x, y + by.y, next, z) || moved;
  }
  return moved;
}

const isTurf = (item: PrefabDto): boolean => item.kind === "turf";
const isGround = (item: PrefabDto): boolean => item.kind === "turf" || item.kind === "area";
const emptyTurf = (): PrefabDto => makePrefab("/turf/open/space");

function groundAt(stack: readonly PrefabDto[]): number {
  const at = stack.findIndex(isGround);
  return at < 0 ? stack.length : at;
}

function grounded(stack: PrefabDto[]): PrefabDto[] {
  const next = [...stack];
  if (!next.some(isTurf)) next.splice(groundAt(next), 0, emptyTurf());
  if (!next.some((item) => item.kind === "area")) next.push(makePrefab("/area/space"));
  return next;
}

function offset(item: PrefabDto, key: "pixel_x" | "pixel_y", by: number, index?: ProjectIndexV2): PrefabDto {
  const type = index?.types[item.path], own = item.vars.some((entry) => entry.key === key);
  const now = own ? parseNumericVar(item, key) : type?.[key] ?? 0;
  if (!by || now === undefined) return item;
  const value = now + by, original = value === (type?.[key] ?? 0) && Boolean(type || !own);
  return setPrefabVar(item, key, original ? null : String(value));
}
