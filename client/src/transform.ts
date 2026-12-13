/** BYOND affine matrix: x' = ax + by + c, y' = dx + ey + f. */
export type Transform = [number, number, number, number, number, number];

/** Apply child, then parent. */
export function compose(child: Transform, parent: Transform): Transform {
  const [a, b, c, d, e, f] = child;
  const [g, h, i, j, k, l] = parent;
  return [g*a+h*d, g*b+h*e, g*c+h*f+i, j*a+k*d, j*b+k*e, j*c+k*f+l];
}

/** Map a canvas point back into an icon, in BYOND's upward Y coordinates. */
export function inversePoint(m: Transform, x: number, y: number): [number, number] | null {
  const [a, b, c, d, e, f] = m;
  const determinant = a*e-b*d;
  if (Math.abs(determinant) < 1e-10) return null;
  x -= c; y -= f;
  return [(e*x-b*y)/determinant, (a*y-d*x)/determinant];
}

/** Draw around the center of a sprite, converting BYOND's upward Y to canvas. */
export function withTransform(ctx: CanvasRenderingContext2D, m: Transform | undefined, x: number, y: number, w: number, h: number, draw: (x: number, y: number) => void): void {
  if (!m) { draw(x, y); return; }
  const [a, b, c, d, e, f] = m;
  ctx.save();
  ctx.translate(x+w/2, y+h/2);
  ctx.transform(a, -d, -b, e, c, -f);
  draw(-w/2, -h/2);
  ctx.restore();
}
