// DM color lists store the contribution of each input channel in sequence,
// followed by optional constant offsets, all in normalized color space.
export function parseColorMatrix(raw?: string | null): number[] | undefined {
  if (!raw || raw.length > 1024) return;
  const list = /^list\s*\(([^()]*)\)$/i.exec(raw.trim());
  if (!list) return;
  const parts = list[1].split(",");
  if (![9, 12, 16, 20].includes(parts.length) || parts.some(p => !p.trim())) return;
  const m = parts.map(Number);
  if (!m.every(Number.isFinite)) return;
  if (m.length <= 12) {
    return [m[0], m[1], m[2], 0, m[3], m[4], m[5], 0, m[6], m[7], m[8], 0,
      0, 0, 0, 1, m[9] ?? 0, m[10] ?? 0, m[11] ?? 0, 0];
  }
  if (m.length === 16) m.push(0, 0, 0, 0);
  return m;
}

export function transformPixels(data: Uint8ClampedArray, m: readonly number[]): void {
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i], g = data[i + 1], b = data[i + 2], a = data[i + 3];
    for (let c = 0; c < 4; c++) {
      data[i + c] = r * m[c] + g * m[c + 4] + b * m[c + 8] + a * m[c + 12] + 255 * m[c + 16];
    }
  }
}
