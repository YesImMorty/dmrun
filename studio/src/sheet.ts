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
// States retain their order. New directions, frames and appended states start transparent.
export function repack(
  sheet: Sheet,
  pixels: Cell,
  states: State[],
  removedFrame?: { state: number; frame: number },
) {
  let count = 0;
  const ordered = states.map((s) => {
    const first_slot = count;
    count += s.dirs * s.frames;
    return { ...s, first_slot };
  });
  const cols = Math.min(Math.max(1, sheet.cols), count), rows = Math.ceil(count / cols);
  const next = {
    ...sheet,
    states: ordered,
    cols,
    rows,
    sheet_width: cols * sheet.width,
    sheet_height: rows * sheet.height,
  };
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
