import { bresenhamLine, floodFillRGBA, type RGBA } from "../pixel-core.ts";
import type { Cell } from "../sheet.ts";

export interface Brush {
  tool: string;
  color: RGBA;
  mirror: boolean;
}
export interface Spot {
  x: number;
  y: number;
}

export function paint({ data, width, height }: Cell, { tool, color, mirror }: Brush, from: Spot, to: Spot) {
  const tint: RGBA = tool === "eraser" ? [0, 0, 0, 0] : color;
  if (tool === "fill") {
    floodFillRGBA(data, width, height, to.x, to.y, tint);
    if (mirror) floodFillRGBA(data, width, height, width - 1 - to.x, to.y, tint);
    return;
  }
  for (const [x, y] of bresenhamLine(from.x, from.y, to.x, to.y)) {
    data.set(tint, (y * width + x) * 4);
    if (mirror) data.set(tint, (y * width + width - 1 - x) * 4);
  }
}

export function spotAt(canvas: HTMLElement, { clientX, clientY }: PointerEvent, width: number, height: number): Spot {
  const box = canvas.getBoundingClientRect();
  return {
    x: Math.min(width - 1, Math.max(0, Math.floor((clientX - box.left) * width / box.width))),
    y: Math.min(height - 1, Math.max(0, Math.floor((clientY - box.top) * height / box.height))),
  };
}

export function rgba(hex: string): RGBA {
  const byte = (i: number) => parseInt(hex.slice(i, i + 2), 16);
  return [byte(1), byte(3), byte(5), 255];
}

export function hex(data: ArrayLike<number>, at: number, n = 3) {
  return "#" + Array.from({ length: n }, (_, i) => data[at + i].toString(16).padStart(2, "0")).join("");
}
