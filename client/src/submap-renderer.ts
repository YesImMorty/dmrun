import type { SurfaceClip } from './gpu-types.js';
import { blendMode, tint, type ClipAnchor, type DrawOp, type LoadedIcon } from './sprites.js';

interface ParticleClip extends ClipAnchor {
  /** Origin within the AABB, then the two full edges, in upward-Y pixels. */
  edges?: [number, number, number, number, number, number];
}

/** Keep a stationary AABB for submap fitting and exact edges for drawing.
 * Only the owner transforms the emitter surface. The particle-set transform
 * moves particles inside it. */
export function particleSurfaceClip(base: DrawOp, cx: number, cy: number, width: number, height: number): ParticleClip {
  const [a, b, c, d, e, f] = base.transform ?? [1, 0, 0, 0, 1, 0];
  const ux = a * width, uy = d * width, vx = b * height, vy = e * height;
  const w = Math.abs(ux) + Math.abs(vx), h = Math.abs(uy) + Math.abs(vy);
  const clip: ParticleClip = { id: base.id, tx: base.tx, ty: base.ty, abs: base.abs,
    px: cx + c - w / 2, py: cy + f - h / 2, w, h };
  if (!(width > 0 && height > 0) || !Number.isFinite(w + h) || a * e === b * d) {
    clip.w = clip.h = 0;
  } else if (!((uy === 0 && vx === 0) || (ux === 0 && vy === 0))) {
    clip.edges = [(w - ux - vx) / 2, (h - uy - vy) / 2, ux, uy, vx, vy];
  }
  return clip;
}

/** x/y locate the AABB in the destination's coordinates. Canvas callers pass
 * its top-left and yDown=true. GPU callers pass its bottom-left. */
export function placeParticleClip(clip: ParticleClip, x: number, y: number, yDown = false): SurfaceClip {
  if (!clip.edges) return [x, y, clip.w, clip.h];
  const [dx, dy, ux, uy, vx, vy] = clip.edges;
  return [x, y, clip.w, clip.h, dx, yDown ? clip.h - dy : dy, ux, yDown ? -uy : uy, vx, yDown ? -vy : vy];
}

/** Move a view-space GPU clip into a group/relay target. */
export function shiftSurfaceClip(clip: SurfaceClip | undefined, ox: number, oy: number): SurfaceClip | undefined {
  if (!clip) return undefined;
  const local: SurfaceClip = [...clip];
  local[0] -= ox;
  local[1] -= oy;
  return local;
}

export function canvasSurfaceClip(clip: SurfaceClip | undefined, height: number, ox = 0, oy = 0): SurfaceClip | undefined {
  if (!clip) return undefined;
  const [x, y, w, h] = clip;
  const left = x - ox, top = height - y - h - oy;
  if (clip.length === 4) return [left, top, w, h];
  const [, , , , dx, dy, ux, uy, vx, vy] = clip;
  return [left, top, w, h, dx, h - dy, ux, -uy, vx, -vy];
}

export function submapClip(op: DrawOp, left: number, top: number): SurfaceClip | undefined {
  const c = op.clip;
  if (!c) return undefined;
  return placeParticleClip(c, (c.abs?.[0] ?? 0) + c.px - left, top - (c.abs?.[1] ?? 0) - c.py - c.h, true);
}

function surfaceClipPath(ctx: CanvasRenderingContext2D, clip: SurfaceClip): void {
  const [x, y, w, h] = clip;
  ctx.beginPath();
  if (clip.length === 4) ctx.rect(x, y, w, h);
  else {
    const [, , , , dx, dy, ux, uy, vx, vy] = clip;
    ctx.moveTo(x + dx, y + dy);
    ctx.lineTo(x + dx + ux, y + dy + uy);
    ctx.lineTo(x + dx + ux + vx, y + dy + uy + vy);
    ctx.lineTo(x + dx + vx, y + dy + vy);
    ctx.closePath();
  }
}

export function withSurfaceClip(ctx: CanvasRenderingContext2D, clip: SurfaceClip | undefined, draw: () => void): void {
  if (!clip) { draw(); return; }
  if (clip[2] <= 0 || clip[3] <= 0) return;
  ctx.save();
  try {
    surfaceClipPath(ctx, clip);
    ctx.clip();
    draw();
  } finally { ctx.restore(); }
}

/** Trim the completed filter output as well as its input. Pixel filters using
 * putImageData bypass a Canvas drawing clip, and blur can grow past it. */
export function clipFilteredSurface(ctx: CanvasRenderingContext2D, clip: SurfaceClip | undefined): void {
  if (!clip) return;
  if (clip[2] <= 0 || clip[3] <= 0) { ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height); return; }
  ctx.save();
  try {
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = 'destination-in';
    ctx.fillStyle = '#000';
    surfaceClipPath(ctx, clip);
    ctx.fill();
  } finally { ctx.restore(); }
}

interface SubmapFrame { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number }
type ClipFor = (op: DrawOp, originX: number, originY: number) => SurfaceClip | undefined;
type FilterFrame = (op: DrawOp, image: CanvasImageSource, w: number, h: number, x: number, y: number, clip: ClipFor) =>
  { canvas: HTMLCanvasElement; x: number; y: number } | null;

/** Draw a leaf under one saved state, including both the filter-success and
 * filter-unavailable paths. The caller has already applied the submap zoom. */
export function drawSubmapFrame(ctx: CanvasRenderingContext2D, frame: SubmapFrame, left: number, top: number, filterFrame: FilterFrame): void {
  const { op, ic, sx, sy } = frame, { w, h } = ic.meta;
  const clip = submapClip(op, left, top);
  if (clip && (clip[2] <= 0 || clip[3] <= 0)) return;
  const x = frame.x - left, y = top - frame.y - h;
  ctx.save();
  try {
    if (clip) { surfaceClipPath(ctx, clip); ctx.clip(); }
    ctx.globalCompositeOperation = blendMode(op.blend);
    if (op.filters?.length) {
      const image = tint(ic.img, sx, sy, w, h, op.colors);
      const filtered = filterFrame(op, image, w, h, x, y, (member, ox, oy) => submapClip(member, left + ox, top - oy));
      if (filtered) {
        ctx.globalAlpha = 1;
        ctx.drawImage(filtered.canvas, filtered.x, filtered.y);
        return;
      }
    }
    ctx.globalAlpha = op.alpha;
    let dx = x, dy = y;
    if (op.transform) {
      const [a, b, c, d, e, f] = op.transform;
      ctx.translate(x + w / 2, y + h / 2);
      ctx.transform(a, -d, -b, e, c, -f);
      dx = -w / 2; dy = -h / 2;
    }
    if (op.colors.length) ctx.drawImage(tint(ic.img, sx, sy, w, h, op.colors), dx, dy);
    else ctx.drawImage(ic.img, sx, sy, w, h, dx, dy, w, h);
  } finally { ctx.restore(); }
}
