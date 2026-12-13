import type { ViewMsg } from './protocol.js';
import { glideAt, type Glide } from './view.js';

/** Compare the sampled sprite-space projection with the last submitted frame.
 * rAF's time can advance even while the server positions are unchanged. */
export class MapFrameMotion {
  private painted: number[] = [];
  private sampled: number[] = [];

  sample(view: ViewMsg, camera: readonly [number, number], glides: ReadonlyMap<number, Glide>, now: number, phase: readonly [number, number]): boolean {
    const [x, y] = camera, worldX = Math.round(x), worldY = Math.round(y);
    const next = this.sampled;
    next.length = 0;
    next.push(view.cx, view.cy, view.cz ?? 0, view.rx, view.ry, view.eyeId ?? 0, worldX, worldY, ...phase);
    for (const [id, glide] of glides) {
      const [gx, gy] = glideAt(glide, now);
      const actorX = Math.round(gx + x), actorY = Math.round(gy + y);
      if (actorX !== worldX || actorY !== worldY) next.push(id, actorX, actorY);
    }
    const previous = this.painted;
    return next.length !== previous.length || next.some((value, i) => value !== previous[i]);
  }

  submitted() {
    [this.painted, this.sampled] = [this.sampled, this.painted];
  }
}
