import type { GraphicsQuality, MapSize } from './graphics-quality.js';
import { PostPass, type GPUBackend, type GPUSurface } from './gpu-types.js';

export function upscalerMode(upscaler: GraphicsQuality['antiAliasing']): number {
  return upscaler === 'xbr-lite' ? 2 : Number(upscaler === 'sharp-bilinear');
}

/** Each jump reaches one more bit of either texel coordinate, including on rectangular maps. */
export function floodSteps(width: number, height: number): number[] {
  const steps = [];
  for (let step = 2 ** (Math.ceil(Math.log2(Math.max(width, height))) - 1); step >= 1; step /= 2) steps.push(step);
  return steps;
}

interface MaterialCache {
  key: string;
  frame: number;
  surface: GPUSurface;
  shadows?: GPUSurface;
}

export function hasBeams(q: GraphicsQuality, lights?: import('./protocol.js').VisibleLight[]): boolean {
  return q.volumetric && !!lights?.some(l => l[8] > 0 && l[8] <= 65);
}

/** Scratch belongs to the graph and can be reused across different world plates in submission order. */
export class UltraWorld {
  walls?: import('./gpu-types.js').WallGrid;
  packedLight = false;
  adaptiveFast = false;
  lighting?: import('./gpu-types.js').LightingFrame;
  plane?: number;
  private prior?: { x:number; y:number; key:string; frame:number; field:GPUSurface };
  private lamps?: GPUSurface;

  // Three RGBA8 texels per emitter. Coordinates are signed Q4 map pixels.
  private emitters(plate: GPUSurface, transform: readonly number[]) {
    const lights = this.lighting?.lights?.slice(0,64).filter(l => l.length === 9 && l.every(Number.isFinite) && l[2] > 0);
    if (!lights?.length) {
      const peaks = this.buffer('peaks',8,8);
      this.gpu.post(peaks,plate,plate,PostPass.Peaks);
      return { table:peaks, count:0 };
    }
    const table = this.lamps ??= this.gpu.create(3,64);
    const bytes = new Uint8Array(3*64*4);
    const data = new DataView(bytes.buffer);
    lights.forEach(([x,y,r,b,red,green,blue,dir,cone], i) => {
      const o = 12*i;
      for (const [j,value] of [x-this.lighting!.origin[0]+transform[2],y-this.lighting!.origin[1]+transform[3]].entries())
        data.setUint16(o+2*j, Math.max(0,Math.min(65535, Math.round(value*16)+8192)), true);
      data.setUint16(o+4,Math.min(65535,Math.round(r*16)),true);
      bytes[o+6] = Math.min(255,Math.max(0,Math.round(b*4)));
      bytes[o+7] = Math.round(((dir%360+360)%360)*255/360);
      bytes.set([red,green,blue,Math.min(255,Math.round((cone || 180)*255/180))],o+8);
    });
    this.gpu.upload(table,bytes);
    return {table,count:lights.length};
  }
  private buffers = new Map<string, GPUSurface>();
  private frame = 0;
  private elapsedSeconds = 0;
  private cachedPixels = 0;
  private shaded: MaterialCache[] = [];
  constructor(private gpu: GPUBackend) {}

  private buffer(name: string, width: number, height: number): GPUSurface {
    const key = `${name}:${width}x${height}`;
    let value = this.buffers.get(key);
    if (value) {
      this.buffers.delete(key);
      this.buffers.set(key, value);
      return value;
    }
    while (this.buffers.size >= 48) {
      const oldest = this.buffers.entries().next().value;
      if (!oldest) break;
      this.buffers.delete(oldest[0]);
      this.gpu.destroy(oldest[1]);
    }
    value = this.gpu.create(width, height, true);
    this.buffers.set(key, value);
    return value;
  }

  beginFrame(elapsedSeconds = performance.now() / 1000): void {
    this.elapsedSeconds = elapsedSeconds;
    this.frame++;
    // Keep last frame's materials and one generation of spare targets for a moving world.
    for (let i = this.shaded.length - 1; i >= 0; i--) {
      if (this.shaded[i].frame < this.frame - 2) {
        const surface = this.shaded[i].surface;
        this.cachedPixels -= surface.width * surface.height;
        const shadows = this.shaded[i].shadows;
        if (shadows) this.gpu.destroy(shadows);
        this.gpu.destroy(surface);
        this.shaded.splice(i, 1);
      }
    }
  }

  /** Return the finished GI texture, including its full-resolution edge-aware
   * reconstruction. Pin every returned plate until all relays have submitted. */
  cachedShade(world: GPUSurface, light: GPUSurface | undefined, quality: GraphicsQuality, worldRevision: string, take?: () => GPUSurface): GPUSurface | undefined {
    const beams = hasBeams(quality, this.lighting?.lights);
    const resolve = (entry: MaterialCache) => {
      if (!entry.shadows) return entry.surface;
      const output = take?.() ?? this.buffer('air', world.width, world.height);
      this.scatter(output, entry.surface, entry.shadows, quality);
      return output;
    };
    const l = this.lighting;
    const lightingKey = l
      ? `${l.origin[0]},${l.origin[1]}|${l.z ?? ''}|${l.solid ?? ''}|${l.transform[0]},${l.transform[1]},${l.transform[2]},${l.transform[3]}|${l.lightsKey ?? (l.lights?.length ? l.lights.map(e => e.join(',')).join(';') : '')}`
      : '';
    const key = [worldRevision, quality.gi2d, beams, world.width, world.height, !!light, quality.giQuality, quality.giIntensity, this.adaptiveFast, this.walls?.version, lightingKey, this.packedLight].join('|');
    const hit = this.shaded.find(entry => entry.key === key);
    if (hit) {
      hit.frame = this.frame;
      return resolve(hit);
    }
    const pixels = world.width * world.height;
    // Cap retained RGBA8 plates at 64 MiB. Excess uses the graph scratch pool.
    const atLimit = this.cachedPixels + pixels > 16 * 1024 * 1024 || this.shaded.length >= 8;
    const reusableBefore = atLimit ? this.frame : this.frame - 1;
    const spare = this.shaded.find(entry => entry.frame < reusableBefore &&
      entry.surface.width === world.width && entry.surface.height === world.height);
    if (!spare && atLimit) return undefined;
    const surface = spare?.surface ?? this.gpu.create(world.width, world.height);
    const entry: MaterialCache = spare ?? { key, frame: this.frame, surface };
    try {
      this.shade(surface, world, light, quality, entry);
    } catch (error) {
      if (spare) spare.key = '';
      else { this.gpu.destroy(surface); if (entry.shadows) this.gpu.destroy(entry.shadows); }
      throw error;
    }
    if (spare) { spare.key = key; spare.frame = this.frame; }
    else { this.shaded.push(entry); this.cachedPixels += pixels; }
    return resolve(entry);
  }

  private scatter(target: GPUSurface, base: GPUSurface, shadows: GPUSurface, quality: GraphicsQuality) {
    const { transform: [w,h,dx,dy], origin: [x,y] } = this.lighting!;
    this.gpu.post(target, base, shadows, PostPass.Material, 4, quality.dustDensity ?? .35,
      [w,h,x-dx,y-dy], this.elapsedSeconds);
  }

  shade(target: GPUSurface, world: GPUSurface, light: GPUSurface | undefined, quality: GraphicsQuality, cache?: MaterialCache): void {
    const beams = hasBeams(quality, this.lighting?.lights);
    const webgl = this.gpu.kind === 'webgl' && !this.gpu.cascades;
    const fast = quality.gi2d && (quality.giQuality === 'fast' || (webgl && this.adaptiveFast));
    const maxFastEdge = webgl ? (this.adaptiveFast ? 192 : 256) : 384;
    const divisor = fast
      ? Math.max(4, world.width / maxFastEdge, world.height / maxFastEdge)
      : webgl
        ? Math.max(2, world.width / 384, world.height / 384)
        : 2;
    const width = Math.ceil(world.width / divisor), height = Math.ceil(world.height / divisor);
    const flags = Number(quality.gi2d) | (Number(fast) << 2);
    let plate = this.buffer('plate', width, height);
    this.gpu.post(plate, world, light ?? world, PostPass.Plate, Number(!!light) | (Number(this.packedLight) << 1), divisor / 2);
    if (this.walls) {
      const blocked = this.buffer('occluded', width, height);
      this.gpu.post(blocked, plate, this.walls.grid, PostPass.Occlude, 0, undefined, this.walls.transform);
      plate = blocked;
    }
    let distance = plate;
    if (quality.gi2d || beams) {
      let front = this.buffer('seeds', width, height), back = this.buffer('jumps', width, height);
      this.gpu.post(front, plate, plate, PostPass.Seed);
      for (const stride of floodSteps(width, height)) {
        this.gpu.post(back, front, front, PostPass.Flood, stride);
        const swap = front; front = back; back = swap;
      }
      distance = front;
    }
    const transform = this.lighting?.transform ?? this.walls?.transform ?? [world.width,world.height,0,0] as const;
    const tile = 32 * width / transform[0];
    const x = (this.lighting?.origin[0] ?? 0) - transform[2], y = (this.lighting?.origin[1] ?? 0) - transform[3];
    const key = [this.plane,width,height,this.lighting?.z,this.lighting?.solid ?? this.walls?.version,transform[0],transform[1]].join('|');
    const prior = this.prior;
    const shift = prior && prior.key === key && prior.frame < this.frame && Math.hypot(x-prior.x,y-prior.y) < 96
      ? [(x-prior.x)/transform[0],(y-prior.y)/transform[1]] : undefined;
    if (cache?.shadows && (!beams || cache.shadows.width !== width || cache.shadows.height !== height)) {
      this.gpu.destroy(cache.shadows);
      cache.shadows = undefined;
    }
    let visibility: GPUSurface | undefined;
    if (beams) {
      const {table,count} = this.emitters(plate,transform);
      visibility = cache ? (cache.shadows ??= this.gpu.create(width,height,true)) : this.buffer('visibility',width,height);
      this.gpu.post(visibility,distance,table,PostPass.Direct,count,tile,transform);
    }
    if (!quality.gi2d && beams && visibility) {
      if (cache) this.gpu.post(target, world, world, PostPass.Upscale);
      else this.scatter(target, world, visibility, quality);
      return;
    }
    const field = this.buffer('field', width, height);
    const smooth = this.buffer('smooth', width, height);
    if (this.gpu.cascades && quality.gi2d) {
      const far = this.buffer('far',Math.ceil(width/4)*8,Math.ceil(height/4)*4);
      this.gpu.cascades(field,far,plate,distance,shift && prior ? prior.field : plate,world,tile,shift);
    } else this.gpu.post(field,plate,distance,PostPass.Transport,flags,tile,[transform[0],transform[1],x,y]);

    let current = field;
    if (quality.gi2d && shift && prior) {
      current = this.buffer('temporal',width,height);
      this.gpu.post(current,field,prior.field,PostPass.Reproject,0,1,[shift[0],shift[1],0,0]);
    }
    // The reconstruction is stride 1. Two additional à-trous passes work
    // on the sparse stochastic transport, before applying crisp visibility.
    this.gpu.post(smooth, current, plate, PostPass.Bilateral,1);
    let denoised = smooth;
    if (quality.gi2d && (light || this.walls)) {
      if (!this.gpu.cascades) {
        if (!fast) {
          this.gpu.post(field,smooth,plate,PostPass.Bilateral,2);
          this.gpu.post(smooth,field,plate,PostPass.Bilateral,4);
        } else if (!this.adaptiveFast) {
          this.gpu.post(field,smooth,plate,PostPass.Bilateral,2);
          denoised = field;
        }
      }
      this.prior = {x,y,key,frame:this.frame,field:denoised};
    } else this.prior = undefined;
    let shaded = denoised;
    if (quality.gi2d && this.walls) {
      const carved = denoised === field ? smooth : field;
      this.gpu.post(carved,denoised,denoised,PostPass.Carve,0,quality.giIntensity);
      shaded = carved;
    }
    if (this.packedLight && light) {
      const protectedField = this.buffer('protected',width,height);
      this.gpu.post(protectedField,shaded,light,PostPass.Protect);
      shaded = protectedField;
    }
    const base = beams && !cache ? this.buffer('material',world.width,world.height) : target;
    this.gpu.post(base, world, shaded, PostPass.Material, Number(quality.gi2d && !!this.walls) | (Number(fast) << 1), quality.giIntensity);
    if (base !== target && visibility) this.scatter(target,base,visibility,quality);
  }

  present(frame: GPUSurface, size: MapSize, quality: GraphicsQuality, mask?: GPUSurface): void {
    const scale = upscalerMode(quality.antiAliasing);
    const guard = mask ? 4 : 0;
    if (quality.sharpening === 0 && !quality.atmosphere) {
      if (frame.width === size.width && frame.height === size.height) {
        this.gpu.present(frame, size, false);
        return;
      }
      this.gpu.present(frame, size, false, PostPass.Upscale, scale | guard, mask);
      return;
    }
    const flags = Number(quality.sharpening > 0) | (Math.round(quality.sharpening * 255) << 3) | (Number(quality.atmosphere) << 1) | guard;
    if (frame.width === size.width && frame.height === size.height) {
      this.gpu.present(frame, size, false, PostPass.Finish, flags, mask);
      return;
    }
    const physical = this.buffer('physical', size.width, size.height);
    this.gpu.post(physical, frame, mask ?? frame, PostPass.Upscale, scale | guard);
    this.gpu.present(physical, size, false, PostPass.Finish, flags, mask);
  }

  dispose(): void {
    for (const value of this.buffers.values()) this.gpu.destroy(value);
    this.buffers.clear();
    if (this.lamps) this.gpu.destroy(this.lamps);
    this.lamps = this.prior = undefined;
    for (const entry of this.shaded) {
      this.gpu.destroy(entry.surface);
      if (entry.shadows) this.gpu.destroy(entry.shadows);
    }
    this.shaded.length = 0;
    this.cachedPixels = 0;
  }
}
