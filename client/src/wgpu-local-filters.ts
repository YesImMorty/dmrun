import type { WGPUSurface } from './wgpu-compositor.js';

/** The low 16 bits mark changed 4x4 blocks. The high bits mark blocks which
 * contain alpha in the current extracted bloom image. */
export const BLOOM_COVERAGE_WGSL = /* wgsl */ `
fn bloomCoverage(tile: vec2u, support: vec2u) -> u32 {
  let lo = max(vec2i(0), vec2i(tile * 16u) - vec2i(support));
  let hi = min(vec2i(localParams.xy * 16u) - 1, vec2i(tile * 16u + 15u) + vec2i(support));
  var result = 0u;
  for (var y = lo.y/16; y <= hi.y/16; y++) {
    for (var x = lo.x/16; x <= hi.x/16; x++) {
      let bits = dirtyTiles[u32(y) * localParams.x + u32(x)];
      if (bits == 0u) { continue; }
      let origin = vec2i(x,y)*16;
      let first = clamp((lo-origin)/4,vec2i(0),vec2i(3));
      let last = clamp((hi-origin)/4,vec2i(0),vec2i(3));
      let columns = ((1u << u32(last.x-first.x+1)) - 1u) << u32(first.x);
      for (var row = first.y; row <= last.y; row++) {
        let relevant = columns << u32(row*4);
        result |= select(0u,1u,(bits & relevant) != 0u);
        result |= select(0u,2u,(bits & (relevant << 16u)) != 0u);
        if (result == 3u) { return result; }
      }
    }
  }
  return result;
}`;

export interface LocalFilterEntry {
  signature: string;
  intermediates: WGPUSurface[];
  previous: GPUBuffer;
  changed: GPUBuffer;
  params: GPUBuffer;
  directGroup: GPUBindGroup;
  recordGroup: GPUBindGroup;
  bytes: number;
  lastFrame: number;
}

/** Persistent intermediate texels are private to a filter. Graph outputs may be
 * recycled immediately. GPU command ordering serializes consecutive updates. */
export class WebGPULocalFilters {
  private readonly entries = new Map<string, LocalFilterEntry>();
  private bytes = 0;
  get allocatedBytes(): number { return this.bytes; }
  frame = 0;

  constructor(private readonly device: GPUDevice, private readonly tileLayout: GPUBindGroupLayout,
    private readonly recordLayout: GPUBindGroupLayout,
    private readonly create: (width: number, height: number) => WGPUSurface,
    private readonly retire: (resource: GPUBuffer | GPUTexture) => void) {}

  prepare(key: string, signature: string, width: number, height: number, radius: number,
    shadow: boolean): LocalFilterEntry | undefined {
    const columns = Math.ceil(width / 16), rows = Math.ceil(height / 16);
    const tileBytes = columns * rows * 4, imageBytes = width * height * 4;
    const previousBytes = shadow ? tileBytes * (9 + radius) * 9 : imageBytes;
    const surfaceCount = shadow ? 1 : 3;
    const bytes = imageBytes * surfaceCount + previousBytes + tileBytes + 16;
    const limit = 96 * 1024 * 1024;
    if (bytes > limit) return;
    const old = this.entries.get(key);
    if (old?.signature === signature) {
      old.lastFrame = this.frame;
      return old;
    }
    if (old) this.drop(key, old);
    for (const [otherKey, entry] of this.entries) {
      if (bytes + this.bytes <= limit) break;
      if (entry.lastFrame < this.frame - 1) this.drop(otherKey, entry);
    }
    if (bytes + this.bytes > limit) return;
    const device = this.device;
    const storage = (size: number) => device.createBuffer({ size, usage: GPUBufferUsage.STORAGE });
    const previous = storage(previousBytes);
    const changed = device.createBuffer({ size: tileBytes, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });
    const params = device.createBuffer({ size: 16, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
    device.queue.writeBuffer(params, 0, new Uint32Array([columns, rows, radius, radius]));
    const bind = (layout: GPUBindGroupLayout, buffers: GPUBuffer[]) => device.createBindGroup({
      layout, entries: buffers.map((buffer, binding) => ({ binding, resource: { buffer } })),
    });
    const entry = {
      signature, intermediates: Array.from({ length: surfaceCount }, () => this.create(width, height)),
      previous, changed, params, directGroup: bind(this.tileLayout, [changed, params]),
      recordGroup: bind(this.recordLayout, [previous, changed]), bytes, lastFrame: this.frame,
    };
    this.entries.set(key, entry);
    this.bytes += bytes;
    return entry;
  }

  private drop(key: string, entry: LocalFilterEntry): void {
    this.entries.delete(key);
    this.bytes -= entry.bytes;
    for (const buffer of [entry.previous, entry.changed, entry.params]) this.retire(buffer);
    for (const surface of entry.intermediates) this.retire(surface.tex);
  }

  dispose(): void {
    for (const [key, entry] of this.entries) this.drop(key, entry);
  }
}
