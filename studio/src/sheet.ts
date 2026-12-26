import type { Sheet, State } from "./types";
import { dmiSlotRect } from "./pixel-core.ts";
export interface Cell {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}
export function readCell(sheet: Sheet, pixels: Cell, slot: number): Cell {
  const { x, y, width, height } = dmiSlotRect(slot, sheet.cols, sheet.width, sheet.height),
    data = new Uint8ClampedArray(width * height * 4);
  for (let j = 0; j < height; j++) {
    const start = ((y + j) * pixels.width + x) * 4;
    data.set(pixels.data.subarray(start, start + width * 4), j * width * 4);
  }
  return { data, width, height };
}
export function writeCell(sheet: Sheet, pixels: Cell, slot: number, cell: Cell) {
  const { x, y, width, height } = dmiSlotRect(slot, sheet.cols, sheet.width, sheet.height);
  for (let j = 0; j < height; j++) {
    pixels.data.set(
      cell.data.subarray(j * width * 4, (j + 1) * width * 4),
      ((y + j) * pixels.width + x) * 4,
    );
  }
}
// The limits of the server for one file
const MAX_SIDE = 16_384, MAX_CELLS = 65_536;
export function layOut(sheet: Sheet, states: State[]): Sheet {
  let count = 0;
  const ordered = states.map((s) => {
    const first_slot = count;
    count += s.dirs * s.frames;
    return { ...s, first_slot };
  });
  const cols = sheetCols(sheet, count), rows = Math.ceil(count / cols);
  if (!cols) throw RangeError("Too many frames for one file");
  return {
    ...sheet,
    states: ordered,
    cols,
    rows,
    sheet_width: cols * sheet.width,
    sheet_height: rows * sheet.height,
  };
}
// Keeps the columns of the file as long as the rows fit. Zero means that no sheet holds this many frames
export function sheetCols(sheet: Sheet, count: number): number {
  const least = Math.ceil(count / Math.floor(MAX_SIDE / sheet.height)), cols = Math.max(least, Math.min(Math.max(1, sheet.cols), count));
  return count > MAX_CELLS || cols * sheet.width > MAX_SIDE ? 0 : cols;
}
// States retain their order. New directions, frames and appended states start transparent.
export function repack(
  sheet: Sheet,
  pixels: Cell,
  states: State[],
  removedFrame?: { state: number; frame: number },
) {
  const next = layOut(sheet, states);
  const fresh: Cell = {
    width: next.sheet_width,
    height: next.sheet_height,
    data: new Uint8ClampedArray(next.sheet_width * next.sheet_height * 4),
  };
  next.states.forEach((s, i) => {
    const old = sheet.states[i];
    if (!old) return;
    for (let f = 0; f < s.frames; f++) {
      for (let d = 0; d < Math.min(old.dirs, s.dirs); d++) {
        const source = f + Number(removedFrame?.state === i && f >= removedFrame.frame);
        if (source < old.frames) {
          writeCell(
            next,
            fresh,
            s.first_slot + f * s.dirs + d,
            readCell(sheet, pixels, old.first_slot + source * old.dirs + d),
          );
        }
      }
    }
  });
  return { sheet: next, pixels: fresh };
}
