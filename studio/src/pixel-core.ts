export const BYOND_DIRS_1 = [2] as const;
export const BYOND_DIRS_4 = [2, 1, 4, 8] as const;
export const BYOND_DIRS_8 = [2, 1, 4, 8, 6, 10, 5, 9] as const;
export function dirOrderForCount(dirs: number): readonly number[] {
  return dirs === 8 ? BYOND_DIRS_8 : dirs === 4 ? BYOND_DIRS_4 : BYOND_DIRS_1;
}
export function dmiSlotIndex(firstSlot: number, dirs: number, dirIdx: number, frameIdx: number) {
  return firstSlot + frameIdx * dirs + dirIdx;
}
export function dmiSlotRect(slot: number, cols: number, cellW: number, cellH: number) {
  return {
    x: (slot % cols) * cellW,
    y: Math.floor(slot / cols) * cellH,
    width: cellW,
    height: cellH,
  };
}
export function dmiAnimationSequence(frames: number, delays: number[], rewind: boolean) {
  const order = Array.from({ length: frames }, (_, i) => i);
  if (rewind) order.push(...order.slice(1, -1).reverse());
  return order.map((frame) => ({ frame, ms: (delays[frame] > 0 ? delays[frame] : 1) * 100 }));
}
export type RGBA = readonly [number, number, number, number];
export function floodFillRGBA(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  startX: number,
  startY: number,
  rgba: RGBA,
) {
  if (startX < 0 || startX >= width || startY < 0 || startY >= height) return 0;
  const start = startY * width + startX;
  const target = data.slice(start * 4, start * 4 + 4);
  if (target.every((value, i) => value === rgba[i])) return 0;
  const pending = [start];
  data.set(rgba, start * 4);
  let count = 0;
  function visit(pixel: number) {
    if (target.every((value, i) => value === data[pixel * 4 + i])) {
      data.set(rgba, pixel * 4);
      pending.push(pixel);
    }
  }
  while (pending.length) {
    const pixel = pending.pop()!;
    count++;
    if (pixel % width) visit(pixel - 1);
    if (pixel % width < width - 1) visit(pixel + 1);
    if (pixel >= width) visit(pixel - width);
    if (pixel < width * (height - 1)) visit(pixel + width);
  }
  return count;
}
export function bresenhamLine(x0: number, y0: number, x1: number, y1: number) {
  const points: [number, number][] = [];
  const dx = Math.abs(x1 - x0), dy = -Math.abs(y1 - y0);
  const sx = Math.sign(x1 - x0), sy = Math.sign(y1 - y0);
  let err = dx + dy;
  for (;;) {
    points.push([x0, y0]);
    if (x0 === x1 && y0 === y1) return points;
    const twice = err * 2;
    if (twice >= dy) {
      err += dy;
      x0 += sx;
    }
    if (twice <= dx) {
      err += dx;
      y0 += sy;
    }
  }
}
// Call push with the pre-edit state. Undo and redo exchange the current state for a snapshot.
export class UndoStack<T> {
  private past: T[] = [];
  private future: T[] = [];
  limit = 30;
  get undoTarget() {
    return this.past.at(-1);
  }
  get redoTarget() {
    return this.future.at(-1);
  }
  push(value: T) {
    this.past.push(value);
    if (this.past.length > this.limit) this.past.shift();
    this.future = [];
  }
  undo(current: T): T | undefined {
    if (!this.past.length) return;
    this.future.push(current);
    return this.past.pop();
  }
  redo(current: T): T | undefined {
    if (!this.future.length) return;
    this.past.push(current);
    return this.future.pop();
  }
}
export function dmmPixelToTile(u: number, v: number, width: number, height: number) {
  const cell = (p: number, size: number) => Math.max(0, Math.min(size - 1, Math.floor(p * size)));
  return { x: 1 + cell(u, width), y: height - cell(v, height) };
}
export function dmmTileToPercent(x: number, y: number, width: number, height: number) {
  return { left: 100 * (x - .5) / width, top: 100 * (height - y + .5) / height };
}
export interface DiffLine {
  kind: "same" | "add" | "remove";
  text: string;
}
export function computeLineDiff(before: string, after: string): DiffLine[] {
  const a = before ? before.split("\n") : [], b = after ? after.split("\n") : [];
  const lines: DiffLine[] = [];
  let i = 0, j = 0, endA = a.length, endB = b.length;
  while (i < endA && j < endB && a[i] === b[j]) {
    lines.push({ kind: "same", text: a[i++] });
    j++;
  }
  while (endA > i && endB > j && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  // Bound memory for unrelated, very large config files.
  const rows = endA - i, cols = endB - j, stride = cols + 1, offsetA = i, offsetB = j;
  const lcs = rows * cols <= 1_000_000 ? new Uint32Array((rows + 1) * stride) : null;
  if (lcs) {
    for (let r = rows - 1; r >= 0; r--) {
      for (let c = cols - 1; c >= 0; c--) {
        const k = r * stride + c;
        lcs[k] = a[offsetA + r] === b[offsetB + c]
          ? 1 + lcs[k + stride + 1]
          : Math.max(lcs[k + 1], lcs[k + stride]);
      }
    }
  }
  while (i < endA || j < endB) {
    const k = (i - offsetA) * stride + j - offsetB;
    if (i < endA && j < endB && a[i] === b[j]) {
      lines.push({ kind: "same", text: a[i++] });
      j++;
    } else if (i < endA && (j === endB || !lcs || lcs[k + stride] >= lcs[k + 1])) {
      lines.push({ kind: "remove", text: a[i++] });
    } else lines.push({ kind: "add", text: b[j++] });
  }
  for (; i < a.length; i++) lines.push({ kind: "same", text: a[i] });
  return lines;
}
