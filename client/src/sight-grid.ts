import type { ViewMsg } from './protocol.js';

export const MAX_GRID_CELLS = 1 << 20;

/** The wire grid is bottom-up with the first cell in the low bit. */
export function wallAt(view: ViewMsg, x: number, y: number): boolean {
  return maskAt(view, x, y, view.sightSolidOpaque, view.sightTurfOpaque ?? view.sightOpaque);
}

export function maskAt(view: ViewMsg, x: number, y: number, primary?: string, fallback?: string): boolean {
  const w = 2 * view.rx + 1, h = 2 * view.ry + 1;
  const col = x - view.cx + view.rx, row = y - view.cy + view.ry;
  if (w * h > MAX_GRID_CELLS || col < 0 || row < 0 || col >= w || row >= h) return false;
  const length = Math.ceil(w * h / 4);
  const bits = primary?.length === length ? primary : fallback;
  const i = row * w + col;
  return bits?.length === length && !!(parseInt(bits[i >> 2], 16) & (1 << (i & 3)));
}

