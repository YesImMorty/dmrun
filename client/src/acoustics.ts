import { maskAt, wallAt } from './sight-grid.js';
import type { ViewMsg } from './protocol.js';

/** BYOND x and z are horizontal offsets. Test exact half-tile crossings by
 * cross multiplication, excluding the listener and emitter from wall hits. */
export function raycastOcclusion(v: ViewMsg, dx: number, dy: number) {
  if (!Number.isFinite(dx) || !Number.isFinite(dy)) return { walls: 0, vacuum: false };
  dx = Math.round(dx);
  dy = Math.round(dy);
  const sx = v.cx + dx, sy = v.cy + dy;
  const stepX = Math.sign(dx), stepY = Math.sign(dy);
  let x = v.cx, y = v.cy, walls = 0;
  let vacuum = maskAt(v, x, y, v.vacuum) || maskAt(v, sx, sy, v.vacuum);
  let tx = Math.abs(dy), ty = Math.abs(dx);
  for (let i = 0; i < 128 && (x !== sx || y !== sy); i++) {
    const crossX = tx <= ty, crossY = ty <= tx;
    if (crossX && crossY && wallAt(v, x + stepX, y) && wallAt(v, x, y + stepY)) walls++;
    if (crossX) { x += stepX; tx += 2 * Math.abs(dy); }
    if (crossY) { y += stepY; ty += 2 * Math.abs(dx); }
    if (x === sx && y === sy) break;
    if (wallAt(v, x, y)) walls++;
    vacuum ||= maskAt(v, x, y, v.vacuum);
  }
  return { walls, vacuum };
}

export function acousticDepth(v: ViewMsg, dx: number, dy: number): number {
  return raycastOcclusion(v, dx, dy).walls;
}

function enclosure(v: ViewMsg, dx: number, dy: number) {
  let samples = 0, walls = 0;
  for (const end of [0, 1]) {
    for (let i = -2; i <= 2; i++) for (let j = -2; j <= 2; j++) {
      const x = end * dx + i, y = end * dy + j;
      if ((!i && !j) || Math.abs(x) > v.rx || Math.abs(y) > v.ry) continue;
      samples++;
      if (wallAt(v, v.cx + x, v.cy + y)) walls++;
    }
  }
  return samples ? Math.min(1, walls / samples * 2.4) : .25;
}

const unit = (n: number) => Math.min(1, Math.max(0, n));

export function spatialAcoustics(v: ViewMsg, dx: number, dy: number, falloff = 1, strength = 1, reverb = .35, listenerInSpace = false) {
  dx = Math.round(dx);
  dy = Math.round(dy);
  strength = unit(strength);
  const { walls, vacuum: crossedSpace } = raycastOcclusion(v, dx, dy);
  const vacuum = listenerInSpace || crossedSpace;
  const dist = Math.hypot(dx, dy);
  const angle = (1 + dx / (dist + 1.5)) * Math.PI / 4;
  const target = [22000, 900, 480, 260][Math.min(3, walls)];
  let cutoff = !walls || strength === 1 ? target
    : Math.exp(Math.log(22000) * (1 - strength) + Math.log(target) * strength);
  const distanceGain = Math.max(.04, 1 / (1 + (dist / (3 * (falloff > 0 ? falloff : 1))) ** 1.35));
  let gain = distanceGain * Math.max(.05, 1 - strength * (1 - .42 ** Math.min(6, walls)));
  if (vacuum) {
    gain *= 1 - strength * (1 - (dist <= 1.5 ? .18 : .04));
    cutoff = Math.min(cutoff, 350);
  }
  const wet = vacuum ? 0 : unit(reverb) * (.08 + .34 * Math.min(1, dist / 10)) * (.45 + .55 * enclosure(v, dx, dy));
  return { cutoff, gain, wet, left: Math.cos(angle) * Math.SQRT2, right: Math.sin(angle) * Math.SQRT2, walls };
}
