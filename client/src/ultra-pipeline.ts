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

/** Scratch belongs to the graph and can be reused across different world plates in submission order. */
export class UltraWorld {
  private buffers = new Map<string, GPUSurface>();
  private frame = 0;
  private cachedPixels = 0;
  private shaded: { key: string; frame: number; surface: GPUSurface }[] = [];
  constructor(private gpu: GPUBackend) {}

  private buffer(name: string, width: number, height: number): GPUSurface {
    let value = this.buffers.get(name);
    if (value && (value.width !== width || value.height !== height)) {
      this.gpu.destroy(value);
      value = undefined;
    }
    if (!value) {
      value = this.gpu.create(width, height, true);
      this.buffers.set(name, value);
    }
    return value;
  }

  beginFrame(): void {
    this.frame++;
    // Keep last frame's materials and one generation of spare targets for a moving world.
    for (let i = this.shaded.length - 1; i >= 0; i--) {
      if (this.shaded[i].frame < this.frame - 2) {
        const surface = this.shaded[i].surface;
        this.cachedPixels -= surface.width * surface.height;
        this.gpu.destroy(surface);
        this.shaded.splice(i, 1);
      }
    }
  }

  /** Return the finished GI texture, including its full-resolution edge-aware
   * reconstruction. Pin every returned plate until all relays have submitted. */
  cachedShade(world: GPUSurface, light: GPUSurface | undefined, quality: GraphicsQuality, worldRevision: string): GPUSurface | undefined {
    const key = [worldRevision, world.width, world.height, !!light, quality.giQuality, quality.volumetric, quality.reliefSpecular].join('|');
    const hit = this.shaded.find(entry => entry.key === key);
    if (hit) {
      hit.frame = this.frame;
      return hit.surface;
    }
    const pixels = world.width * world.height;
    // Cap retained RGBA8 plates at 64 MiB. Excess uses the graph scratch pool.
    const atLimit = this.cachedPixels + pixels > 16 * 1024 * 1024 || this.shaded.length >= 8;
    const reusableBefore = atLimit ? this.frame : this.frame - 1;
    const spare = this.shaded.find(entry => entry.frame < reusableBefore &&
      entry.surface.width === world.width && entry.surface.height === world.height);
    if (!spare && atLimit) return undefined;
    const surface = spare?.surface ?? this.gpu.create(world.width, world.height);
    try {
      this.shade(surface, world, light, quality);
    } catch (error) {
      if (spare) spare.key = '';
      else this.gpu.destroy(surface);
      throw error;
    }
    if (spare) { spare.key = key; spare.frame = this.frame; }
    else { this.shaded.push({ key, frame: this.frame, surface }); this.cachedPixels += pixels; }
    return surface;
  }

  shade(target: GPUSurface, world: GPUSurface, light: GPUSurface | undefined, quality: GraphicsQuality): void {
    const fast = quality.gi2d && quality.giQuality === 'fast';
    const divisor = fast ? Math.max(4, world.width / 384, world.height / 384) : 2;
    const width = Math.ceil(world.width / divisor), height = Math.ceil(world.height / divisor);
    const flags = Number(quality.gi2d) | (Number(quality.volumetric) << 1) | (Number(fast) << 2);
    const smooth = this.buffer('smooth', width, height);
    const plate = this.buffer('plate', width, height);
    this.gpu.post(plate, world, light ?? world, PostPass.Plate, Number(!!light) | (Number(fast) << 1), divisor / 2);
    let distance = plate;
    if (quality.gi2d) {
      let front = this.buffer('seeds', width, height), back = this.buffer('jumps', width, height);
      this.gpu.post(front, plate, plate, PostPass.Seed);
      for (const stride of floodSteps(width, height)) {
        this.gpu.post(back, front, front, PostPass.Flood, stride);
        const swap = front; front = back; back = swap;
      }
      distance = front;
    }
    const field = this.buffer('field', width, height);
    this.gpu.post(field, plate, distance, PostPass.Transport, flags, 2 / divisor);
    this.gpu.post(smooth, field, plate, PostPass.Bilateral);
    this.gpu.post(target, world, smooth, PostPass.Material, Number(quality.reliefSpecular) | (Number(fast) << 1));
  }

  present(frame: GPUSurface, size: MapSize, quality: GraphicsQuality, mask?: GPUSurface): void {
    const scale = upscalerMode(quality.antiAliasing);
    const guard = mask ? 4 : 0;
    if (quality.sharpening === '0' && !quality.atmosphere) {
      this.gpu.present(frame, size, false, PostPass.Upscale, scale | guard, mask);
      return;
    }
    const physical = this.buffer('physical', size.width, size.height);
    this.gpu.post(physical, frame, mask ?? frame, PostPass.Upscale, scale | guard);
    const flags = Number(quality.sharpening !== '0') | (['0', 'low', 'medium', 'high'].indexOf(quality.sharpening) << 3) | (Number(quality.atmosphere) << 1) | guard;
    this.gpu.present(physical, size, false, PostPass.Finish, flags, mask);
  }

  dispose(): void {
    for (const value of this.buffers.values()) this.gpu.destroy(value);
    this.buffers.clear();
    for (const entry of this.shaded) this.gpu.destroy(entry.surface);
    this.shaded.length = 0;
    this.cachedPixels = 0;
  }
}
