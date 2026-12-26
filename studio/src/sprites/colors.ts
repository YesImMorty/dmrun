import type { Pixels, SpriteState } from "./states.ts";

const counted = new WeakMap<Pixels, Map<number, number>>();

/** The colors of a state, the most used ones first in line and then put next to similar ones */
export function colorsOf(state: SpriteState, limit: number): { colors: string[]; total: number } {
  const sum = new Map<number, number>();
  for (const cell of new Set(state.cells)) for (const [color, n] of count(cell)) sum.set(color, (sum.get(color) ?? 0) + n);
  const top = [...sum].sort((a, b) => b[1] - a[1]).slice(0, limit).map(([color]) => ({ color, ...tone(color) }));
  top.sort((a, b) => a.hue - b.hue || a.light - b.light);
  return { colors: top.map(({ color }) => "#" + color.toString(16).padStart(6, "0")), total: sum.size };
}

function count(cell: Pixels) {
  let known = counted.get(cell);
  if (!known) {
    counted.set(cell, known = new Map());
    let last = -1, run = 0;
    for (let i = 0; i < cell.length; i += 4) {
      const color = cell[i + 3] ? cell[i] << 16 | cell[i + 1] << 8 | cell[i + 2] : -1;
      if (color === last) {
        run++;
        continue;
      }
      if (last >= 0) known.set(last, (known.get(last) ?? 0) + run);
      last = color;
      run = 1;
    }
    if (last >= 0) known.set(last, (known.get(last) ?? 0) + run);
  }
  return known;
}

/** Greys come before all hues */
function tone(color: number) {
  const [r, g, b] = [color >> 16 & 255, color >> 8 & 255, color & 255].map((part) => part / 255);
  const high = Math.max(r, g, b), low = Math.min(r, g, b), spread = high - low, light = (high + low) / 2;
  if (spread < .08) return { hue: -1, light };
  const turn = high === r ? (g - b) / spread + 6 : high === g ? (b - r) / spread + 2 : (r - g) / spread + 4;
  return { hue: Math.round(turn % 6 * 2), light };
}
