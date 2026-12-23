import type { ViewMsg } from './protocol.js';
import { glideAt, type Glide } from './view.js';

export function snapTexel(value:number,scale:number) {
  const round = (n:number)=>Math.sign(n)*Math.round(Math.abs(n));
  return round(round(value*scale)/scale*1024)/1024;
}
const steps = new WeakMap<ViewMsg,Map<number,[number,number]>>();
export function viewStepMap(view:ViewMsg): ReadonlyMap<number,[number,number]> {
  let map=steps.get(view);
  if (!map) {
    steps.set(view,map=new Map());
    for (const row of view.atoms ?? []) if (row[5]?.step && row[7]===undefined) map.set(row[0],row[5].step);
  }
  return map;
}
export function spriteStep(view:ViewMsg,id:number) {
  return viewStepMap(view).get(id);
}

export function relativeTexel(view:ViewMsg,id:number,g:number,camera:number,axis:number,scale:number) {
  const eye = id===(view.eyeId ?? view.mobId) || id===view.eyeMount;
  const baked = spriteStep(view,id)?.[axis] ?? (eye ? view.eyeStep?.[axis] : 0) ?? 0;
  const step = (eye ? view.eyeStepFrac?.[axis] : undefined) ?? baked;
  return snapTexel(g+step+camera,scale)-baked;
}

/** Compare the sampled sprite-space projection with the last submitted frame.
 * rAF's time can advance even while the server positions are unchanged. */
export class MapFrameMotion {
  private painted: number[] = [];
  private sampled: number[] = [];

  sample(view: ViewMsg, camera: readonly [number, number], glides: ReadonlyMap<number, Glide>, now: number, phase: readonly [number, number],
    scale: readonly number[] = [1,1], predicted: readonly number[] = [0,0]): boolean {
    const [x, y] = camera, worldX = snapTexel(x,scale[0]), worldY = snapTexel(y,scale[1]);
    const next = this.sampled;
    next.length = 0;
    next.push(view.cx, view.cy, view.cz ?? 0, view.rx, view.ry, view.eyeId ?? 0, worldX, worldY, ...phase, ...scale, Math.round(predicted[0]*scale[0]), Math.round(predicted[1]*scale[1]));
    for (const [id, glide] of glides) {
      const [gx, gy] = glideAt(glide, now);
      const eye = id === (view.eyeId ?? view.mobId);
      const actorX = relativeTexel(view,id,gx+(eye?predicted[0]:0),x,0,scale[0]);
      const actorY = relativeTexel(view,id,gy+(eye?predicted[1]:0),y,1,scale[1]);
      if (actorX !== worldX || actorY !== worldY) next.push(id, actorX, actorY);
    }
    const previous = this.painted;
    return next.length !== previous.length || next.some((value, i) => value !== previous[i]);
  }

  submitted() {
    [this.painted, this.sampled] = [this.sampled, this.painted];
  }
}
