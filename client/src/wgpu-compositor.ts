import { cacheKey } from './render-cache.js';
import { spatialDamage, type SurfaceWrite } from './plane-damage.js';
import { sharpScale, type MapSize } from './graphics-quality.js';
import { colorMatrix } from './color.js';
import { classifyGpuTier, WebGPUUnavailable, type GpuInfo } from './gpu-info.js';
import {
  blurKernel, gaussianRatio, postEncoding, PostPass, ultraEntry,
  IDENTITY_COLOR,

  hardwareAdapter,
  displacementRegion,
  type GPUTextureRegion,
  packSpriteInstance,
  sameSpriteClip,
  spriteScissor,
  type GPUColorStage,
  type GPUBackend,
  type GPUPlaneFilter,
  type GPUSprite,
  type GPUSurface,
} from './gpu-types.js';
import { WebGPULocalFilters, type LocalFilterEntry } from './wgpu-local-filters.js';
import { CASCADE_WGSL, postModuleWGSL } from './ultra-wgsl.js';
import { buildFogPolarMap, FOG_POLAR_BINS, FOG_POLAR_H, FOG_POLAR_W } from './sight-shade.js';
import { buildSpriteWGSL, COMPOSITE_WGSL, COMPUTE_WGSL, SPRITE_WGSL } from './wgpu-shaders.js';
import {
  expandSpriteBounds, finishSpriteBounds, isEmptyBounds, relayBoundsClip, relayContentBounds, scaledRelayContentBounds,
  type SurfaceBounds,
} from './gpu-sprite-bounds.js';

const INSTANCE_FLOATS = 20;
const INITIAL_VERTEX_CAPACITY = 16384;
const ZERO_RGBA: [number, number, number, number] = [0, 0, 0, 0];
const ZERO_WRITE: SurfaceWrite = { revision: 0, previous: 0 };
interface SpriteBindings { next?: WeakMap<GPUTextureView, SpriteBindings>; group?: GPUBindGroup }

export interface WGPUSurface extends GPUSurface {
  tex: GPUTexture;
  view: GPUTextureView;
  hdr?: boolean;
  contentBounds?: SurfaceBounds;
  pendingClear?: [number, number, number, number] | null;
}

interface WorldShadow {
  signature: string;
  origin: readonly [number, number, number?];
  input: GPUBuffer;
  output: GPUBuffer;
  dirty: GPUBuffer;
  group: GPUBindGroup;
}

const FILTER_UNIFORM_STRIDE = 256; // Min uniform buffer offset alignment in WebGPU
// WebGPU flag values are stable spec constants. Avoid reading the browser's
// GPUTextureUsage global at module load: browsers without WebGPU must still
// reach the login screen and select the WebGL/Canvas fallback.
const TEX_USAGE = 0x1f;

export class WebGPUCompositor implements GPUBackend {
  readonly kind = 'webgpu' as const;
  readonly canvas: HTMLCanvasElement;
  lastGpuMs?: number;
  private trackPresentations = false;
  private pendingPresentations = 0;

  deviceLost = false;
  lossReason?: string;
  private device: GPUDevice;
  private ctx: GPUCanvasContext;
  private format: GPUTextureFormat;
  private nearestSampler: GPUSampler;
  private linearSampler: GPUSampler;
  private dummyTex: GPUTexture;
  private dummyView: GPUTextureView;

  regionLighting = false;
  worldShadowReuse = false;
  get supportsWorldShadow(): boolean {
    return this.hardware;
  }
  efficientPostFX = true;
  private shadowCompareOrigin: [number, number] = [0, 0];
  private readonly writes = new WeakMap<GPUSurface, SurfaceWrite>();
  private nextContentRevision = 0;
  private regionClearPipeline?: GPURenderPipeline;

  surfaceWrite(surface: GPUSurface): SurfaceWrite {
    return this.writes.get(surface) ?? ZERO_WRITE;
  }

  surfaceBounds(surface: GPUSurface): SurfaceBounds | undefined {
    return (surface as WGPUSurface).contentBounds;
  }

  private markWritten(surface: GPUSurface, region?: SurfaceBounds): void {
    if (!this.regionLighting) return;
    const rev = ++this.nextContentRevision;
    const entry = this.writes.get(surface);
    if (entry) {
      entry.previous = entry.revision;
      entry.revision = rev;
      entry.region = region;
    } else {
      this.writes.set(surface, { revision: rev, previous: 0, region });
    }
  }

  private spritePipelines = new Map<number, GPURenderPipeline>();
  private ultraPipelines = new Map<string, GPURenderPipeline>();
  private ultraModule?: GPUShaderModule;
  private compLayout: GPUPipelineLayout;
  private postPipeline: GPURenderPipeline;
  private hdrPipeline: GPURenderPipeline;
  private offscreenPipeline: GPURenderPipeline;
  private presentPipeline: GPURenderPipeline;
  private computePipelines = new Map<string, GPUComputePipeline>();
  private computeModule?: GPUShaderModule;
  private computeLayout: GPUPipelineLayout;
  private worldShadowBinding?: GPUBindGroupLayout;
  private worldShadowLayout?: GPUPipelineLayout;
  private readonly worldShadows = new Map<string, WorldShadow>();
  private localFilters?: WebGPULocalFilters;
  private localLayout?: GPUPipelineLayout;
  private recordLayout?: GPUPipelineLayout;
  private filterRegions?: SurfaceBounds[];
  private regionBloomGlow?: WGPUSurface;
  private fogVisSurface?: WGPUSurface;
  private fogVisKey = '';
  private fogPolarSurface?: WGPUSurface;
  private fogPolarBuf = new Uint8Array(FOG_POLAR_BINS * 4);
  private fogPolarKey = '';
  private activeFilter?: LocalFilterEntry;
  private spriteBgl: GPUBindGroupLayout;
  private compBgl: GPUBindGroupLayout;
  private computeBgl: GPUBindGroupLayout;
  private spriteSlots = 16;
  private spriteGroups: SpriteBindings[] = [{}, {}];
  private readonly slots: GPUTextureView[] = [];
  private viewIds = new WeakMap<GPUTextureView, number>();
  private nextViewId = 1;
  private slotIdsScratch?: Int32Array;
  private slotOrderScratch?: Int32Array;
  private slotRemapScratch?: Int32Array;
  private slotsSortedScratch?: GPUTextureView[];
  private relayBoundsScratch?: (SurfaceBounds | undefined)[];
  private paintedBoundsScratch?: SurfaceBounds;
  private static readonly MAX_PERSISTENT_MATRIX_FLOATS = 4096 * 20;
  private recordBuffer: GPUBuffer;
  private records = new Float32Array(8192 * 40);
  private recordFloats = 0;
  private persistentRecordFloats = 0;
  private clipRecordFloats = WebGPUCompositor.MAX_PERSISTENT_MATRIX_FLOATS;
  private uploadedRecordFloats = 0;
  private matrixIds = new Map<readonly number[], number>();
  private transientMatrixIds?: Map<readonly number[], number>;
  private compBgCache = new WeakMap<GPUTextureView, WeakMap<GPUTextureView, GPUBindGroup>>();
  private computeBgCache = new WeakMap<GPUTextureView, WeakMap<GPUTextureView, WeakMap<GPUTextureView, GPUBindGroup>>>();
  private encoderSurfaces = new Set<WGPUSurface>();
  private lastTimestampAt = 0;

  private encoder: GPUCommandEncoder | null = null;
  private batchCompute = false;
  private computeBatchPass?: GPUComputePassEncoder;
  private pendingDestroy: (GPUTexture | GPUBuffer)[] = [];
  private disposed = false;

  private vertexBuffer: GPUBuffer;
  private readonly scissor: [number, number, number, number] = [0, 0, 0, 0];
  private vertexBytes = 0;
  private vertexStaging = new Float32Array(INITIAL_VERTEX_CAPACITY * INSTANCE_FLOATS);

  private uniformBuffer: GPUBuffer;
  private uniformOffset = 0;
  private uniformCapacity = 1024 * FILTER_UNIFORM_STRIDE;
  private uniformStaging = new Float32Array(this.uniformCapacity >> 2);
  private paramFloats = new Float32Array(64);
  private paramInts = new Int32Array(this.paramFloats.buffer);

  private scratchPool: WGPUSurface[] = [];
  private outlineScratchPool: WGPUSurface[] = [];
  private uploadCanvases = new Map<string, { canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D }>();
  private uploadCanvas: HTMLCanvasElement | null = null;
  private uploadCtx: CanvasRenderingContext2D | null = null;
  private timestampQuery: GPUQuerySet | null = null;
  private timestampResolve: GPUBuffer | null = null;
  private timestampRead: GPUBuffer | null = null;
  private timestampBusy = false;
  private timestampOpen = false;
  private configuredSize = '';

  private constructor(device: GPUDevice, format: GPUTextureFormat, public hardware: boolean, readonly gpuInfo: GpuInfo) {
    this.device = device;
    void device.lost.then(info => { this.deviceLost = true; this.hardware = false; this.lossReason ??= info.message || info.reason; });
    device.onuncapturederror = event => {
      if (!this.deviceLost && !this.disposed) console.warn('WebGPU rendering failed', event.error.message);
      this.lossReason = event.error.message;
      this.deviceLost = true;
    };
    this.format = format;
    this.canvas = document.createElement('canvas');
    const ctx = this.canvas.getContext('webgpu') as unknown as GPUCanvasContext | null;
    if (!ctx) throw new Error('WebGPU canvas context unavailable');
    this.ctx = ctx;

    this.nearestSampler = device.createSampler({ magFilter: 'nearest', minFilter: 'nearest', addressModeU: 'clamp-to-edge', addressModeV: 'clamp-to-edge' });
    this.linearSampler = device.createSampler({ magFilter: 'linear', minFilter: 'linear', addressModeU: 'clamp-to-edge', addressModeV: 'clamp-to-edge' });

    this.dummyTex = device.createTexture({ size: [1, 1, 1], format: 'rgba8unorm', usage: TEX_USAGE });
    this.dummyView = this.dummyTex.createView();

    this.vertexBuffer = device.createBuffer({
      size: INITIAL_VERTEX_CAPACITY * INSTANCE_FLOATS * 4,
      usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST,
    });
    this.recordBuffer = device.createBuffer({size:this.records.byteLength, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST});
    this.uniformBuffer = device.createBuffer({
      size: this.uniformCapacity,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    });

    this.spriteSlots = Math.min(16, Math.max(8, device.limits?.maxSampledTexturesPerShaderStage ?? 16));
    const spriteMod = device.createShaderModule({ code: this.spriteSlots === 16 ? SPRITE_WGSL : buildSpriteWGSL(this.spriteSlots) });
    const spriteBgl = device.createBindGroupLayout({
      entries: [
        { binding: 0, visibility: 1, buffer: { type:'read-only-storage' } },
        { binding: 1, visibility: 2, buffer: { type:'read-only-storage' } },
        { binding: 2, visibility: 2, sampler: { type:'filtering' } },
        ...Array.from({length:this.spriteSlots}, (_,i) => ({binding:3+i, visibility:2, texture:{sampleType:'float'}})),
      ],
    });
    this.spriteBgl = spriteBgl;
    const spriteLayout = device.createPipelineLayout({ bindGroupLayouts: [spriteBgl] });
    const blendStateFor = (mode: number) => {
      if (mode === 2) {
        return {
          color: { operation: 'add', srcFactor: 'one', dstFactor: 'one' },
          alpha: { operation: 'add', srcFactor: 'one', dstFactor: 'one' },
        };
      }
      if (mode === 3) {
        return {
          color: { operation: 'reverse-subtract', srcFactor: 'one', dstFactor: 'one' },
          alpha: { operation: 'add', srcFactor: 'zero', dstFactor: 'one' },
        };
      }
      if (mode === 4) {
        return {
          color: { operation: 'add', srcFactor: 'dst', dstFactor: 'one-minus-src-alpha' },
          alpha: { operation: 'add', srcFactor: 'zero', dstFactor: 'one' },
        };
      }
      if (mode === 5) {
        return {
          color: { operation: 'add', srcFactor: 'dst-alpha', dstFactor: 'one-minus-src-alpha' },
          alpha: { operation: 'add', srcFactor: 'zero', dstFactor: 'one' },
        };
      }
      return {
        color: { operation: 'add', srcFactor: 'one', dstFactor: 'one-minus-src-alpha' },
        alpha: { operation: 'add', srcFactor: 'one', dstFactor: 'one-minus-src-alpha' },
      };
    };
    for (const mode of [0, 2, 3, 4, 5]) {
      this.spritePipelines.set(mode, device.createRenderPipeline({
        layout: spriteLayout,
        vertex: {
          module: spriteMod,
          entryPoint: 'vs_main',

        },
        fragment: {
          module: spriteMod,
          entryPoint: 'fs_main',
          targets: [{ format: 'rgba8unorm', blend: blendStateFor(mode) }],
        },
        primitive: { topology: 'triangle-list', cullMode: 'none' },
      }));
    }

    const compMod = device.createShaderModule({ code: COMPOSITE_WGSL });
    const compBgl = device.createBindGroupLayout({
      entries: [
        { binding: 0, visibility: 2, texture: { sampleType: 'float' } },
        { binding: 1, visibility: 2, texture: { sampleType: 'float' } },
        { binding: 2, visibility: 2, sampler: { type: 'filtering' } },
        { binding: 3, visibility: 2, sampler: { type: 'filtering' } },
        { binding: 4, visibility: 2, buffer: { type: 'uniform', hasDynamicOffset: true } },
      ],
    });
    this.compBgl = compBgl;
    const compLayout = device.createPipelineLayout({ bindGroupLayouts: [compBgl] });
    this.compLayout = compLayout;
    this.offscreenPipeline = device.createRenderPipeline({
      layout: compLayout,
      vertex: { module: compMod, entryPoint: 'vs_offscreen' },
      fragment: { module: compMod, entryPoint: 'fs_main', targets: [{ format: 'rgba8unorm' }] },
      primitive: { topology: 'triangle-strip', cullMode: 'none' },
    });
    this.postPipeline = device.createRenderPipeline({
      layout: compLayout,
      vertex: { module: compMod, entryPoint: 'vs_offscreen' },
      fragment: { module: compMod, entryPoint: 'fs_post', targets: [{ format: 'rgba8unorm' }] },
      primitive: { topology: 'triangle-strip', cullMode: 'none' },
    });
    this.hdrPipeline = device.createRenderPipeline({
      layout: compLayout,
      vertex: { module: compMod, entryPoint: 'vs_offscreen' },
      fragment: { module: compMod, entryPoint: 'fs_post', targets: [{ format: 'rgba16float' }] },
      primitive: { topology: 'triangle-strip', cullMode: 'none' },
    });
    this.presentPipeline = device.createRenderPipeline({
      layout: compLayout,
      vertex: { module: compMod, entryPoint: 'vs_present' },
      fragment: { module: compMod, entryPoint: 'fs_post', targets: [{ format }] },
      primitive: { topology: 'triangle-strip', cullMode: 'none' },
    });

    const computeBgl = device.createBindGroupLayout({
      entries: [
        { binding: 0, visibility: 4, texture: { sampleType: 'float' } },
        { binding: 1, visibility: 4, texture: { sampleType: 'float' } },
        { binding: 2, visibility: 4, storageTexture: { access: 'write-only', format: 'rgba8unorm' } },
        { binding: 3, visibility: 4, buffer: { type: 'uniform', hasDynamicOffset: true } },
        { binding: 4, visibility: 4, sampler: { type: 'filtering' } },
      ],
    });
    this.computeBgl = computeBgl;
    this.computeLayout = device.createPipelineLayout({ bindGroupLayouts: [computeBgl] });

    if (device.features.has('timestamp-query') && device.createQuerySet) {
      try {
        this.timestampQuery = device.createQuerySet({ type: 'timestamp', count: 2 });
        this.timestampResolve = device.createBuffer({ size: 16, usage: GPUBufferUsage.COPY_SRC | GPUBufferUsage.QUERY_RESOLVE });
        this.timestampRead = device.createBuffer({ size: 16, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });
      } catch {
        this.timestampQuery = null;
      }
    }
  }

  static async create(allowSoftware = true, isCurrent?: () => boolean): Promise<WebGPUCompositor> {
    if (!navigator.gpu) throw new Error('WebGPU unavailable');
    const gpu = navigator.gpu;
    let adapter: GPUAdapter | null = null;
    try {
      adapter = await gpu.requestAdapter({ powerPreference: 'high-performance' });
    } catch {
      // Some implementations cannot honor the preference. Retry with their default.
    }
    if (isCurrent && !isCurrent()) throw new Error('WebGPU selection cancelled');
    if (!adapter || WebGPUCompositor.describeAdapter(adapter).hardware === false) {
      try { adapter = await gpu.requestAdapter() ?? adapter; }
      catch (error) { if (!adapter) throw error; }
    }
    if (!adapter) throw new WebGPUUnavailable('noAdapter', 'No WebGPU adapter available');
    const { hardware, gpuInfo } = WebGPUCompositor.describeAdapter(adapter);
    if (!allowSoftware && hardware === false) throw new WebGPUUnavailable('software', 'Only software WebGPU adapter available');
    if (isCurrent && !isCurrent()) throw new Error('WebGPU selection cancelled');
    const device = await WebGPUCompositor.requestDevice(adapter, isCurrent);
    if (isCurrent && !isCurrent()) {
      device.destroy();
      throw new Error('WebGPU selection cancelled');
    }
    // Non-software redacted adapters (e.g. Brave privacy masking) remain hardware-capable.
    return WebGPUCompositor.fromDevice(gpu, device, hardware !== false, gpuInfo);
  }

  private static isFallback(adapter: GPUAdapter): boolean | undefined {
    return adapter.info?.isFallbackAdapter ?? adapter.isFallbackAdapter;
  }

  private static describeAdapter(adapter: GPUAdapter): { hardware: boolean | undefined; gpuInfo: GpuInfo } {
    const info = adapter.info;
    const renderer = info?.description || [info?.vendor, info?.architecture, info?.device].filter(Boolean).join(' ');
    const identity = [info?.vendor, info?.architecture, info?.device, info?.description].join(' ');
    const fallback = WebGPUCompositor.isFallback(adapter);
    return {
      hardware: hardwareAdapter(identity, fallback),
      gpuInfo: { backend: 'webgpu', renderer, tier: classifyGpuTier(identity, fallback) },
    };
  }

  private static async requestDevice(adapter: GPUAdapter, isCurrent?: () => boolean): Promise<GPUDevice> {
    if (adapter.features.has('timestamp-query')) {
      try {
        return await adapter.requestDevice({ requiredFeatures: ['timestamp-query'] });
      } catch (error) {
        if (isCurrent && !isCurrent()) throw error;
      }
    }
    return adapter.requestDevice();
  }

  private static fromDevice(gpu: GPU, device: GPUDevice, hardware: boolean, info: GpuInfo): WebGPUCompositor {
    try {
      return new WebGPUCompositor(device, gpu.getPreferredCanvasFormat(), hardware, info);
    } catch (error) {
      device.destroy();
      throw error;
    }
  }

  private measureFrame?: boolean;

  beginFrame(): void {
    this.timestampOpen = false;
    this.measureFrame = !!this.timestampQuery && !this.timestampBusy && performance.now() - this.lastTimestampAt >= 250;
  }

  // A frame can span multiple command buffers. Mark its first actual GPU pass
  // and the end of presentation, even if staging buffers flushed in between.
  private timestampWrites(present = false) {
    if (this.measureFrame === undefined) this.beginFrame();
    if (!this.measureFrame || !this.timestampQuery) return undefined;
    const begin = !this.timestampOpen;
    this.timestampOpen = true;
    if (!begin && !present) return undefined;
    return { querySet: this.timestampQuery, beginningOfPassWriteIndex: begin ? 0 : undefined,
      endOfPassWriteIndex: present ? 1 : undefined };
  }

  private getEncoder(): GPUCommandEncoder {
    if (!this.encoder) {
      this.encoder = this.device.createCommandEncoder();
    }
    return this.encoder;
  }

  private flush(): void {
    if (!this.encoder) return;
    this.endComputeBatchPass();
    const uploaded = this.uploadedRecordFloats ?? 0;
    const persistent = this.persistentRecordFloats ?? this.recordFloats;
    const clipBase = WebGPUCompositor.MAX_PERSISTENT_MATRIX_FLOATS;
    const clipEnd = this.clipRecordFloats ?? clipBase;
    if (persistent > uploaded) {
      this.device.queue.writeBuffer(
        this.recordBuffer,
        uploaded * 4,
        this.records,
        uploaded,
        persistent - uploaded,
      );
      this.uploadedRecordFloats = persistent;
    }
    if (clipEnd > clipBase) {
      this.device.queue.writeBuffer(
        this.recordBuffer,
        clipBase * 4,
        this.records,
        clipBase,
        clipEnd - clipBase,
      );
    }
    if (this.vertexBytes > 0) {
      this.device.queue.writeBuffer(this.vertexBuffer, 0, this.vertexStaging, 0, this.vertexBytes >> 2);
    }
    if (this.uniformOffset > 0) {
      this.device.queue.writeBuffer(this.uniformBuffer, 0, this.uniformStaging, 0, this.uniformOffset >> 2);
    }
    const cmd = this.encoder.finish();
    this.encoder = null;
    this.device.queue.submit([cmd]);
    this.vertexBytes = 0;
    this.uniformOffset = 0;
    this.encoderSurfaces.clear();
    this.transientMatrixIds?.clear();
    this.clipRecordFloats = clipBase;
    if (persistent >= clipBase) {
      this.matrixIds.clear();
      this.persistentRecordFloats = 0;
      this.uploadedRecordFloats = 0;
      this.recordFloats = 0;
    } else {
      this.recordFloats = persistent;
    }
    while (this.pendingDestroy.length) {
      this.pendingDestroy.pop()!.destroy();
    }
  }

  private viewId(view: GPUTextureView): number {
    let map = this.viewIds;
    if (!map) map = this.viewIds = new WeakMap();
    let id = map.get(view);
    if (id === undefined) {
      id = this.nextViewId ?? 1;
      this.nextViewId = id + 1;
      map.set(view, id);
    }
    return id;
  }

  private getSpriteBindGroup(smooth: boolean): GPUBindGroup {
    let node = this.spriteGroups[Number(smooth)];
    for (const view of this.slots) {
      const next = node.next ??= new WeakMap<GPUTextureView, SpriteBindings>();
      let child = next.get(view);
      if (!child) next.set(view, child = {});
      node = child;
    }
    return node.group ??= this.device.createBindGroup({
      layout: this.spriteBgl,
      entries: [
        {binding:0, resource:{buffer:this.vertexBuffer}},
        {binding:1, resource:{buffer:this.recordBuffer}},
        {binding:2, resource:smooth ? this.linearSampler : this.nearestSampler},
        ...Array.from({length:this.spriteSlots ?? 16}, (_,i) => ({binding:3+i, resource:this.slots[i] ?? this.dummyView})),
      ],
    });
  }

  private ensureRecordCapacity(needed: number): void {
    if (needed <= this.records.length) return;
    let nextLen = this.records.length;
    while (nextLen < needed) nextLen *= 2;
    const grown = new Float32Array(nextLen);
    grown.set(this.records);
    this.records = grown;
    if (this.recordBuffer && this.records.byteLength > this.recordBuffer.size) {
      const oldBuf = this.recordBuffer;
      const uploaded = this.uploadedRecordFloats ?? 0;
      const persistent = this.persistentRecordFloats ?? this.recordFloats;
      const clipBase = WebGPUCompositor.MAX_PERSISTENT_MATRIX_FLOATS;
      const clipEnd = this.clipRecordFloats ?? clipBase;
      if (this.encoder) {
        const capFloats = oldBuf.size >> 2;
        const stagedPersistent = Math.min(persistent, capFloats);
        if (stagedPersistent > uploaded) {
          this.device.queue.writeBuffer(oldBuf, uploaded * 4, this.records, uploaded, stagedPersistent - uploaded);
        }
        const stagedClip = Math.min(clipEnd, capFloats);
        if (stagedClip > clipBase) {
          this.device.queue.writeBuffer(oldBuf, clipBase * 4, this.records, clipBase, stagedClip - clipBase);
        }
        this.pendingDestroy.push(oldBuf);
      } else {
        oldBuf.destroy();
      }
      this.recordBuffer = this.device.createBuffer({
        size: this.records.byteLength,
        usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST,
      });
      this.uploadedRecordFloats = 0;
      this.spriteGroups = [{}, {}];
    }
  }

  private matrixRecord(matrix: readonly number[]): number {
    let index = this.matrixIds.get(matrix);
    if (index !== undefined) return index;
    const transient = this.transientMatrixIds;
    if (transient) {
      index = transient.get(matrix);
      if (index !== undefined) return index;
    }
    const persistent = this.persistentRecordFloats ?? this.recordFloats;
    const clipBase = WebGPUCompositor.MAX_PERSISTENT_MATRIX_FLOATS;
    if (persistent + 20 <= clipBase) {
      this.ensureRecordCapacity(persistent + 20);
      index = persistent / 20;
      this.records.set(matrix, persistent);
      this.persistentRecordFloats = persistent + 20;
      if (this.recordFloats < this.persistentRecordFloats) this.recordFloats = this.persistentRecordFloats;
      this.matrixIds.set(matrix, index);
      return index;
    }
    const offset = this.clipRecordFloats ?? clipBase;
    this.ensureRecordCapacity(offset + 20);
    index = offset / 20;
    this.records.set(matrix, offset);
    this.clipRecordFloats = offset + 20;
    if (this.recordFloats < this.clipRecordFloats) this.recordFloats = this.clipRecordFloats;
    (this.transientMatrixIds ??= new Map()).set(matrix, index);
    return index;
  }

  private clipRecord(clip: NonNullable<GPUSprite['clip']>, sx:number, sy:number): number {
    if (clip.length !== 10) return -1;
    const offset = this.clipRecordFloats ?? WebGPUCompositor.MAX_PERSISTENT_MATRIX_FLOATS;
    this.ensureRecordCapacity(offset + 20);
    this.clipRecordFloats = offset + 20;
    if (this.recordFloats < this.clipRecordFloats) this.recordFloats = this.clipRecordFloats;
    const ux = clip[6]*sx, uy = clip[7]*sy, vx = clip[8]*sx, vy = clip[9]*sy;
    const det = ux*vy-uy*vx;
    this.records[offset] = (clip[0]+clip[4])*sx;
    this.records[offset+1] = (clip[1]+clip[5])*sy;
    this.records[offset+4] = vy/det; this.records[offset+5] = -vx/det;
    this.records[offset+6] = -uy/det; this.records[offset+7] = ux/det;
    return offset / 20;
  }

  private getCompBindGroup(srcView: GPUTextureView, dstView: GPUTextureView): GPUBindGroup {
    let byDst = this.compBgCache.get(srcView);
    if (!byDst) {
      byDst = new WeakMap();
      this.compBgCache.set(srcView, byDst);
    }
    let bg = byDst.get(dstView);
    if (!bg) {
      bg = this.device.createBindGroup({
        layout: this.compBgl,
        entries: [
          { binding: 0, resource: srcView },
          { binding: 1, resource: dstView },
          { binding: 2, resource: this.nearestSampler },
          { binding: 3, resource: this.linearSampler },
          { binding: 4, resource: { buffer: this.uniformBuffer, offset: 0, size: 256 } },
        ],
      });
      byDst.set(dstView, bg);
    }
    return bg;
  }

  private getComputeBindGroup(srcView: GPUTextureView, auxView: GPUTextureView, dstView: GPUTextureView): GPUBindGroup {
    let byAux = this.computeBgCache.get(srcView);
    if (!byAux) {
      byAux = new WeakMap();
      this.computeBgCache.set(srcView, byAux);
    }
    let byDst = byAux.get(auxView);
    if (!byDst) {
      byDst = new WeakMap();
      byAux.set(auxView, byDst);
    }
    let bg = byDst.get(dstView);
    if (!bg) {
      bg = this.device.createBindGroup({
        layout: this.computeBgl,
        entries: [
          { binding: 0, resource: srcView },
          { binding: 1, resource: auxView },
          { binding: 2, resource: dstView },
          { binding: 3, resource: { buffer: this.uniformBuffer, offset: 0, size: 96 } },
          { binding: 4, resource: this.linearSampler },
        ],
      });
      byDst.set(dstView, bg);
    }
    return bg;
  }

  private flushClear(ws: WGPUSurface): void {
    const rgba = ws.pendingClear;
    if (!rgba) return;
    this.endComputeBatchPass();
    ws.pendingClear = null;
    const enc = this.getEncoder();
    const pass = enc.beginRenderPass({
      timestampWrites: this.timestampWrites(),
      colorAttachments: [{ view: ws.view, clearValue: { r: rgba[0], g: rgba[1], b: rgba[2], a: rgba[3] }, loadOp: 'clear', storeOp: 'store' }],
    });
    pass.end();
    this.encoderSurfaces.add(ws);
  }

  private allocUniform(floats = 44): number {
    if (this.uniformOffset + FILTER_UNIFORM_STRIDE > this.uniformCapacity) {
      this.flush();
    }
    const offset = this.uniformOffset;
    this.uniformOffset += FILTER_UNIFORM_STRIDE;
    this.uniformStaging.set(this.paramFloats.subarray(0, floats), offset >> 2);
    return offset;
  }

  private takeScratch(w: number, h: number): WGPUSurface {
    const idx = this.scratchPool.findIndex(s => s.width === w && s.height === h);
    if (idx >= 0) return this.scratchPool.splice(idx, 1)[0];
    return this.create(w, h);
  }

  private releaseScratch(s: WGPUSurface): void {
    if (this.scratchPool.length >= 16) this.destroy(s);
    else this.scratchPool.push(s);
  }

  private takeOutlineScratch(w: number, h: number): WGPUSurface {
    const idx = this.outlineScratchPool.findIndex(s => s.width === w && s.height === h);
    if (idx >= 0) return this.outlineScratchPool.splice(idx, 1)[0];
    return this.create(w, h);
  }

  private releaseOutlineScratch(s: WGPUSurface): void {
    if (this.outlineScratchPool.length >= 4) this.destroy(s);
    else this.outlineScratchPool.push(s);
  }

  create(width: number, height: number, hdr = false): WGPUSurface {
    if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
      throw new Error('Invalid surface size');
    }
    const tex = this.device.createTexture({ size: [width, height, 1], format: hdr ? 'rgba16float' : 'rgba8unorm', usage: TEX_USAGE });
    return { tex, view: tex.createView(), width, height, hdr, premultiplied: false };
  }

  destroy(surface: GPUSurface): void {
    const ws = surface as WGPUSurface;
    if (this.encoder) this.pendingDestroy.push(ws.tex);
    else ws.tex.destroy();
  }

  clear(surface: GPUSurface, rgba: [number, number, number, number] = ZERO_RGBA): void {
    const ws = surface as WGPUSurface;
    this.markWritten(ws);
    ws.pendingClear = rgba;
    ws.contentBounds = rgba[0] === 0 && rgba[1] === 0 && rgba[2] === 0 && rgba[3] === 0 ? [0, 0, 0, 0] : undefined;
    ws.premultiplied = false;
    ws.opaque = rgba[3] >= 1;
  }

  upload(surface: GPUSurface, pixels: Uint8Array, region?: readonly [number, number, number, number]): void {
    const [x, y, width, height] = region ?? [0, 0, surface.width, surface.height];
    if (x < 0 || y < 0 || width <= 0 || height <= 0 || x + width > surface.width || y + height > surface.height
      || pixels.length !== width * height * 4) throw new Error('Invalid surface size');
    const ws = surface as WGPUSurface;
    if (this.encoderSurfaces.has(ws)) this.flush();
    this.markWritten(ws);
    ws.pendingClear = null;
    ws.contentBounds = undefined;
    this.device.queue.writeTexture(
      { texture: ws.tex, origin: [x, y, 0] },
      pixels,
      { bytesPerRow: width * 4, rowsPerImage: height },
      [width, height, 1],
    );
    ws.premultiplied = false;
    ws.opaque = false;
  }

  private getUploadCanvas(width: number, height: number): { canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D } {
    if (width <= 256 && height <= 256) {
      const pool = (this.uploadCanvases ??= new Map());
      const key = `${width}x${height}`;
      const hit = pool.get(key);
      if (hit) return hit;
      if (pool.size < 8) {
        const canvas = document.createElement('canvas');
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx) throw new Error('2D canvas unavailable for WebGPU upload');
        const entry = { canvas, ctx };
        pool.set(key, entry);
        return entry;
      }
    }
    if (!this.uploadCanvas || !this.uploadCtx) {
      this.uploadCanvas = document.createElement('canvas');
      this.uploadCtx = this.uploadCanvas.getContext('2d', { willReadFrequently: true });
    }
    if (!this.uploadCtx) throw new Error('2D canvas unavailable for WebGPU upload');
    if (this.uploadCanvas.width !== width) this.uploadCanvas.width = width;
    if (this.uploadCanvas.height !== height) this.uploadCanvas.height = height;
    return { canvas: this.uploadCanvas, ctx: this.uploadCtx };
  }

  uploadImage(surface: GPUSurface, image: HTMLCanvasElement | HTMLImageElement, premultiply = false, origin?: readonly [number, number]): void {
    const width = image instanceof HTMLImageElement ? image.naturalWidth : image.width;
    const height = image instanceof HTMLImageElement ? image.naturalHeight : image.height;
    const [x, y] = origin ?? [0, 0];
    if (origin ? x < 0 || y < 0 || x + width > surface.width || y + height > surface.height
      : width !== surface.width || height !== surface.height) throw new Error('Invalid image size');
    const ws = surface as WGPUSurface;
    if (this.encoderSurfaces.has(ws)) this.flush();
    this.markWritten(ws);
    ws.pendingClear = null;
    ws.contentBounds = undefined;
    const destOrigin: [number, number, number] | undefined = origin ? [x, y, 0] : undefined;
    try {
      this.device.queue.copyExternalImageToTexture(
        { source: image, flipY: true },
        destOrigin ? { texture: ws.tex, origin: destOrigin, premultipliedAlpha: premultiply } : { texture: ws.tex, premultipliedAlpha: premultiply },
        [width, height, 1],
      );
      ws.premultiplied = premultiply;
      ws.opaque = false;
      return;
    } catch {}
    const uploadTarget = this.getUploadCanvas(width, height);
    uploadTarget.ctx.globalCompositeOperation = 'copy';
    uploadTarget.ctx.drawImage(image, 0, 0);
    uploadTarget.ctx.globalCompositeOperation = 'source-over';
    try {
      this.device.queue.copyExternalImageToTexture(
        { source: uploadTarget.canvas, flipY: true },
        destOrigin ? { texture: ws.tex, origin: destOrigin, premultipliedAlpha: premultiply } : { texture: ws.tex, premultipliedAlpha: premultiply },
        [width, height, 1],
      );
      ws.premultiplied = premultiply;
      ws.opaque = false;
      return;
    } catch {}
    const rgba = uploadTarget.ctx.getImageData(0, 0, width, height).data;
    const flipped = new Uint8Array(width * height * 4);
    const row = width * 4;
    for (let ry = 0; ry < height; ry++) {
      const from = (height - 1 - ry) * row;
      flipped.set(rgba.subarray(from, from + row), ry * row);
    }
    if (premultiply) {
      for (let i = 0; i < flipped.length; i += 4) {
        const alpha = flipped[i + 3] / 255;
        for (let c = 0; c < 3; c++) flipped[i + c] = Math.round(flipped[i + c] * alpha);
      }
    }
    this.upload(ws, flipped, origin ? [x, y, width, height] : undefined);
    ws.premultiplied = premultiply;
  }

  uploadImageRegion(
    surface: GPUSurface,
    image: HTMLCanvasElement | HTMLImageElement,
    sourceRect: readonly [number, number, number, number],
    premultiply = false,
    origin?: readonly [number, number],
  ): void {
    const imgW = image instanceof HTMLImageElement ? image.naturalWidth : image.width;
    const imgH = image instanceof HTMLImageElement ? image.naturalHeight : image.height;
    const [sx, sy, width, height] = sourceRect;
    if (sx < 0 || sy < 0 || width <= 0 || height <= 0 || sx + width > imgW || sy + height > imgH) {
      throw new Error('Invalid image region');
    }
    const [x, y] = origin ?? [0, 0];
    if (origin ? x < 0 || y < 0 || x + width > surface.width || y + height > surface.height
      : width !== surface.width || height !== surface.height) throw new Error('Invalid image size');
    const ws = surface as WGPUSurface;
    if (this.encoderSurfaces.has(ws)) this.flush();
    this.markWritten(ws);
    ws.pendingClear = null;
    ws.contentBounds = undefined;
    const destOrigin: [number, number, number] | undefined = origin ? [x, y, 0] : undefined;
    // Chromium/Dawn stages the entire HTMLImageElement on copyExternalImageToTexture even when
    // copying a small sub-rect (e.g. 32x32 out of a 1024x1024 DMI sheet). Only copy directly from
    // the full HTMLImageElement when the crop covers a substantial portion of it; otherwise crop
    // into the tiny reusable CPU-backed uploadCanvas first (zero getImageData readback, 4 KB upload).
    const directImageCrop = !(image instanceof HTMLImageElement && imgW * imgH > width * height * 4);
    if (directImageCrop) {
      try {
        this.device.queue.copyExternalImageToTexture(
          { source: image, origin: [sx, sy], flipY: true },
          destOrigin ? { texture: ws.tex, origin: destOrigin, premultipliedAlpha: premultiply } : { texture: ws.tex, premultipliedAlpha: premultiply },
          [width, height, 1],
        );
        ws.premultiplied = premultiply;
        ws.opaque = false;
        return;
      } catch {}
    }
    const uploadTarget = this.getUploadCanvas(width, height);
    uploadTarget.ctx.globalCompositeOperation = 'copy';
    uploadTarget.ctx.drawImage(image, sx, sy, width, height, 0, 0, width, height);
    uploadTarget.ctx.globalCompositeOperation = 'source-over';
    try {
      this.device.queue.copyExternalImageToTexture(
        { source: uploadTarget.canvas, flipY: true },
        destOrigin ? { texture: ws.tex, origin: destOrigin, premultipliedAlpha: premultiply } : { texture: ws.tex, premultipliedAlpha: premultiply },
        [width, height, 1],
      );
      ws.premultiplied = premultiply;
      ws.opaque = false;
      return;
    } catch {}
    const rgba = uploadTarget.ctx.getImageData(0, 0, width, height).data;
    const flipped = new Uint8Array(width * height * 4);
    const row = width * 4;
    for (let ry = 0; ry < height; ry++) {
      const from = (height - 1 - ry) * row;
      flipped.set(rgba.subarray(from, from + row), ry * row);
    }
    if (premultiply) {
      for (let i = 0; i < flipped.length; i += 4) {
        const alpha = flipped[i + 3] / 255;
        for (let c = 0; c < 3; c++) flipped[i + c] = Math.round(flipped[i + c] * alpha);
      }
    }
    this.upload(ws, flipped, origin ? [x, y, width, height] : undefined);
    ws.premultiplied = premultiply;
  }

  sprites(target: GPUSurface, sprites: readonly GPUSprite[], clear = true, sx = 1, sy = 1, damage?: SurfaceBounds): void {
    const wt = target as WGPUSurface;
    if (!clear && !wt.premultiplied) throw new Error('Sprite destination must be premultiplied');

    const count = sprites.length;
    if (!count && !damage) {
      if (clear) this.clear(target, ZERO_RGBA);
      wt.premultiplied = true;
      return;
    }

    const totalFloats = count * INSTANCE_FLOATS;
    const totalBytes = totalFloats * 4;
    const needsGrow = totalBytes > this.vertexBuffer.size;
    const needsFlush = needsGrow || this.vertexBytes + totalBytes > this.vertexBuffer.size;
    if (needsFlush) {
      let prevSim: WGPUSurface | undefined;
      for (let i = 0; i < count; i++) {
        const sim = sprites[i].image as WGPUSurface;
        if (sim === prevSim) continue;
        prevSim = sim;
        if (sim.tex === wt.tex) throw new Error('Cannot sample the render target');
      }
      if (needsGrow) {
        this.flush();
        this.vertexBuffer.destroy();
        const newBytes = Math.max(totalBytes, this.vertexBuffer.size * 2);
        this.vertexBuffer = this.device.createBuffer({
          size: newBytes,
          usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST,
        });
        this.vertexStaging = new Float32Array(newBytes >> 2);
        if ((newBytes >> 1) > this.records.length) {
          const grown = new Float32Array(newBytes >> 1);
          const persistent = this.persistentRecordFloats ?? 0;
          if (persistent > 0) grown.set(this.records.subarray(0, persistent));
          this.records = grown;
          this.recordBuffer.destroy();
          this.recordBuffer = this.device.createBuffer({size:this.records.byteLength, usage:GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST});
          this.uploadedRecordFloats = 0;
        }
        this.spriteGroups = [{}, {}];
      } else {
        this.flush();
      }
    }

    // Inspect only small full-plane relay batches. Their source bounds also
    // describe empty margins in higher-density HUD targets.
    const native = sx === 1 && sy === 1;
    const cropRelays = count <= 12 && wt.width >= 480 && wt.height >= 480 && sx >= 1 && sy >= 1;
    let relayBounds: (SurfaceBounds | undefined)[] | undefined;
    if (cropRelays) {
      relayBounds = (this.relayBoundsScratch ??= []);
      relayBounds.length = count;
      for (let i = 0; i < count; i++) {
        const sprite = sprites[i];
        const bounds = (sprite.image as WGPUSurface).contentBounds;
        relayBounds[i] = native ? relayContentBounds(sprite, bounds)
          : scaledRelayContentBounds(sprite, bounds, sx, sy, wt.width, wt.height);
      }
    }
    let lastSim: WGPUSurface | undefined;
    let hasPendingClear = false;
    for (let index = 0; index < count; index++) {
      const sim = sprites[index].image as WGPUSurface;
      if (sim === lastSim) continue;
      if (!needsFlush && sim.tex === wt.tex) throw new Error('Cannot sample the render target');
      if (relayBounds) {
        const bound = relayBounds[index];
        if (bound && isEmptyBounds(bound)) continue;
      }
      lastSim = sim;
      if (sim.pendingClear) hasPendingClear = true;
      this.encoderSurfaces.add(sim);
    }
    if (hasPendingClear) {
      for (let index = 0; index < count; index++) {
        const bound = relayBounds ? relayBounds[index] : undefined;
        if (bound && isEmptyBounds(bound)) continue;
        const sim = sprites[index].image as WGPUSurface;
        if (sim.pendingClear) this.flushClear(sim);
      }
    }
    this.markWritten(wt, damage);
    const clearRgba = clear && !damage ? ZERO_RGBA : wt.pendingClear;
    let canTrackBounds = !damage && !!clearRgba && clearRgba[0] === 0 && clearRgba[1] === 0 && clearRgba[2] === 0 && clearRgba[3] === 0;
    let boundsSaturated = false;
    const targetW = wt.width, targetH = wt.height;
    const paintedBounds = (this.paintedBoundsScratch ??= [0, 0, 0, 0]);
    paintedBounds[0] = targetW; paintedBounds[1] = targetH; paintedBounds[2] = 0; paintedBounds[3] = 0;
    wt.contentBounds = undefined;

    wt.pendingClear = null;
    this.encoderSurfaces.add(wt);

    const vdata = this.vertexStaging;
    const enc = this.getEncoder();
    const pass = enc.beginRenderPass({
      timestampWrites: this.timestampWrites(),
      colorAttachments: [{
        view: wt.view,
        clearValue: clearRgba ? { r: clearRgba[0], g: clearRgba[1], b: clearRgba[2], a: clearRgba[3] } : { r: 0, g: 0, b: 0, a: 0 },
        loadOp: clearRgba ? 'clear' : 'load',
        storeOp: 'store',
      }],
    });

    const setClip = (clip?: GPUSprite['clip']) => {
      let x = 0, y = 0, w = targetW, h = targetH;
      if (clip) {
        const sc = spriteScissor(clip, targetW, targetH, sx, sy, this.scissor);
        x = sc[0]; y = sc[1]; w = sc[2]; h = sc[3];
      }
      if (!damage) {
        pass.setScissorRect(x, y, w, h);
        return;
      }
      // Offscreen render targets use y-up coordinates, including their scissors.
      const left = Math.max(x, damage[0]), bottom = Math.max(y, damage[1]);
      const rw = Math.max(0, Math.min(x + w, damage[2]) - left);
      const rh = Math.max(0, Math.min(y + h, damage[3]) - bottom);
      pass.setScissorRect(rw && rh ? left : 0, rw && rh ? bottom : 0, rw, rh);
    };
    if (damage) {
      if (!this.regionClearPipeline) {
        const module = this.device.createShaderModule({ code: `
          @vertex fn wholeTarget(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
            return vec4f(f32(i & 1u) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0, 0, 1);
          }
          @fragment fn clearPixel() -> @location(0) vec4f { return vec4f(0); }
        ` });
        this.regionClearPipeline = this.device.createRenderPipeline({
          layout: this.device.createPipelineLayout({ bindGroupLayouts: [] }),
          vertex: { module, entryPoint: 'wholeTarget' },
          fragment: { module, entryPoint: 'clearPixel', targets: [{ format: 'rgba8unorm' }] },
          primitive: { topology: 'triangle-strip' },
        });
      }
      setClip();
      pass.setPipeline(this.regionClearPipeline);
      pass.draw(4);
    }
    const slots = this.slots;
    const maxSlots = this.spriteSlots ?? 16;
    slots.length = 0;
    const invW2 = 2 / targetW, invH2 = 2 / targetH;
    let floatPos = this.vertexBytes >> 2;
    let runStart = floatPos;

    let curBlend = -1;
    let boundBlend = -1;
    let smooth = false;
    let curClip: GPUSprite['clip'];
    let hasClip = false;
    let lastView: GPUTextureView | undefined;
    let lastSlot = -1;
    let lastMatrix: readonly number[] | undefined;
    let lastMatIdx = -1;

    const emitBatch = () => {
      const verts = floatPos - runStart;
      if (verts <= 0) return;
      const slen = slots.length;
      if (slen > 1) {
        const ids = (this.slotIdsScratch ??= new Int32Array(16));
        let prevId = ids[0] = this.viewId(slots[0]);
        let sorted = true;
        for (let k = 1; k < slen; k++) {
          const id = ids[k] = this.viewId(slots[k]);
          if (id < prevId) sorted = false;
          prevId = id;
        }
        if (!sorted) {
          const order = (this.slotOrderScratch ??= new Int32Array(16));
          const remap = (this.slotRemapScratch ??= new Int32Array(16));
          const tmp = (this.slotsSortedScratch ??= []);
          for (let k = 0; k < slen; k++) order[k] = k;
          for (let k = 1; k < slen; k++) {
            const cur = order[k];
            const curId = ids[cur];
            let j = k - 1;
            while (j >= 0 && ids[order[j]] > curId) {
              order[j + 1] = order[j];
              j--;
            }
            order[j + 1] = cur;
          }
          for (let k = 0; k < slen; k++) {
            const oldIdx = order[k];
            remap[oldIdx] = k;
            tmp[k] = slots[oldIdx];
          }
          for (let k = 0; k < slen; k++) slots[k] = tmp[k];
          tmp.length = 0;
          for (let p = runStart + 17; p < floatPos; p += INSTANCE_FLOATS) {
            const flags = vdata[p];
            vdata[p] = (remap[flags >> 2] << 2) | (flags & 3);
          }
        }
      }
      if (curBlend !== boundBlend) {
        pass.setPipeline(this.spritePipelines.get(curBlend)!);
        boundBlend = curBlend;
      }
      pass.setBindGroup(0, this.getSpriteBindGroup(smooth));
      pass.draw(6, verts / INSTANCE_FLOATS, 0, runStart / INSTANCE_FLOATS);
      slots.length = 0;
      lastView = undefined;
      lastSlot = -1;
      runStart = floatPos;
    };

    for (let i = 0; i < count; i++) {
      const sprite = sprites[i];
      const simg = sprite.image as WGPUSurface;
      const bound = relayBounds ? relayBounds[i] : undefined;
      if (bound && isEmptyBounds(bound)) continue;
      const nextClip = bound ? relayBoundsClip(bound, sprite, sx, sy) : sprite.clip;
      if (nextClip && (nextClip[2] <= 0 || nextClip[3] <= 0)) continue;
      if (canTrackBounds) {
        canTrackBounds = expandSpriteBounds(paintedBounds, sprite, sx, sy, bound, targetW, targetH);
        if (canTrackBounds && paintedBounds[0] <= 0 && paintedBounds[1] <= 0 &&
            paintedBounds[2] >= targetW && paintedBounds[3] >= targetH) {
          canTrackBounds = false;
          boundsSaturated = true;
        }
      }
      if (damage && !sprite.transform && !sprite.corners && sprite.width >= 0 && sprite.height >= 0) {
        const c0 = bound ? bound[0] : Math.floor(sprite.x * sx) - 1;
        const c1 = bound ? bound[1] : Math.floor(sprite.y * sy) - 1;
        const c2 = bound ? bound[2] : Math.ceil((sprite.x + sprite.width) * sx) + 1;
        const c3 = bound ? bound[3] : Math.ceil((sprite.y + sprite.height) * sy) + 1;
        if (c2 <= damage[0] || c3 <= damage[1] || c0 >= damage[2] || c1 >= damage[3]) continue;
      }
      const clipChanged = (hasClip || !!nextClip) && !sameSpriteClip(curClip, nextClip);
      const mode = sprite.blend === 2 || sprite.blend === 3 || sprite.blend === 4 || sprite.blend === 5 ? sprite.blend : 0;
      const view = simg.view;
      let slot: number;
      if (view === lastView) {
        slot = lastSlot;
      } else {
        slot = -1;
        const slen = slots.length;
        for (let k = 0; k < slen; k++) {
          if (slots[k] === view) { slot = k; break; }
        }
      }
      const simgSmooth = !!simg.smooth;
      if (curBlend !== mode || smooth !== simgSmooth || clipChanged || (slot < 0 && slots.length === maxSlots)) {
        emitBatch();
        slot = -1;
      }
      if (slot < 0) slot = slots.push(view) - 1;
      lastView = view;
      lastSlot = slot;
      if (clipChanged) {
        if (nextClip) {
          setClip(nextClip);
          hasClip = true;
        } else {
          setClip();
          hasClip = false;
        }
        curClip = nextClip;
      }

      smooth = simgSmooth;
      curBlend = mode;

      const mat = sprite.matrix;
      let matIdx = -1;
      if (mat !== undefined) {
        if (mat === lastMatrix) matIdx = lastMatIdx;
        else { lastMatrix = mat; lastMatIdx = matIdx = this.matrixRecord(mat); }
      }
      const coloredFlag = (mat !== undefined ? 1 : 0) + (simg.premultiplied ? 2 : 0);
      const clipIdx = sprite.clip && sprite.clip.length === 10 ? this.clipRecord(sprite.clip, sx, sy) : -1;
      floatPos = packSpriteInstance(vdata, floatPos, sprite, coloredFlag, invW2, invH2, slot, sx, sy, matIdx, clipIdx);
    }
    emitBatch();
    pass.end();
    if (relayBounds) relayBounds.length = 0;
    this.vertexBytes = floatPos * 4;
    if (boundsSaturated) wt.contentBounds = [0, 0, targetW, targetH];
    else if (canTrackBounds) {
      const finished = finishSpriteBounds(paintedBounds, targetW, targetH);
      wt.contentBounds = finished === paintedBounds
        ? [finished[0], finished[1], finished[2], finished[3]]
        : finished;
    }
    if (clear) wt.opaque = false;
    wt.premultiplied = true;
  }

  private ultraPipeline(op: PostPass, format: GPUTextureFormat, present: boolean): GPURenderPipeline {
    const key = op + '/' + format + '/' + present;
    let pipeline = this.ultraPipelines.get(key);
    if (!pipeline) {
      if (!this.ultraModule) {
        this.ultraModule = this.device.createShaderModule({ code: postModuleWGSL() });
      }
      pipeline = this.device.createRenderPipeline({
        layout: this.compLayout,
        vertex: { module: this.ultraModule, entryPoint: present ? 'vs_present' : 'vs_offscreen' },
        fragment: { module: this.ultraModule, entryPoint: 'fs_' + ultraEntry[op], targets: [{ format }] },
        primitive: { topology: 'triangle-strip', cullMode: 'none' },
      });
      this.ultraPipelines.set(key, pipeline);
    }
    return pipeline;
  }

  private runFilter(
    target: WGPUSurface,
    source: WGPUSurface,
    destination: WGPUSurface,
    op: number,
    mode: number,
    preserveTransparent = 0,
    space = 0,
    flags = 0,
    isPlane = 0,
    damage?: SurfaceBounds,
  ): void {
    if (target.tex === source.tex || target.tex === destination.tex) {
      throw new Error('Cannot sample the render target');
    }
    this.paramInts[28] = op;
    this.paramInts[29] = mode;
    this.paramInts[30] = postEncoding(source);
    this.paramInts[31] = postEncoding(destination);
    this.paramInts[32] = preserveTransparent;
    this.paramInts[33] = space;
    this.paramInts[34] = flags;
    this.paramInts[35] = isPlane;

    this.flushClear(source);
    this.flushClear(destination);
    this.markWritten(target, damage);
    target.pendingClear = null;
    target.contentBounds = undefined;
    const uOff = this.allocUniform(op === 0 && mode !== 0 ? 64 : 44);
    this.encoderSurfaces.add(source);
    this.encoderSurfaces.add(destination);
    this.encoderSurfaces.add(target);
    const enc = this.getEncoder();
    const pass = enc.beginRenderPass({
      timestampWrites: this.timestampWrites(),
      colorAttachments: [{ view: target.view, loadOp: damage ? 'load' : 'clear', clearValue: { r: 0, g: 0, b: 0, a: 0 }, storeOp: 'store' }],
    });
    pass.setPipeline(op >= PostPass.Plate ? this.ultraPipeline(op, target.hdr ? 'rgba16float' : 'rgba8unorm', false)
      : target.hdr ? this.hdrPipeline : op >= PostPass.Extract ? this.postPipeline : this.offscreenPipeline);
    pass.setBindGroup(0, this.getCompBindGroup(source.view, destination.view), [uOff]);
    if (damage) pass.setScissorRect(damage[0], damage[1], damage[2] - damage[0], damage[3] - damage[1]);
    pass.draw(4);
    pass.end();
    target.premultiplied = op === 4;
    target.opaque = op === 1 && !!destination.opaque && mode !== 6;
  }

  private setMatrix(values: readonly number[]): void {
    for (let i = 0; i < 20; i++) this.paramFloats[i] = values[i];
  }

  color(
    target: GPUSurface,
    source: GPUSurface,
    values: readonly number[],
    bounds: [number, number, number, number] = [0, 0, 1, 1],
    preserveTransparent = false,
    space = 0,
    damage?: SurfaceBounds,
  ): void {
    if (values.length !== 20) throw new Error('Invalid color matrix');
    this.paramFloats.fill(0, 0, 44);
    this.setMatrix(values);
    this.paramFloats[20] = bounds[0];
    this.paramFloats[21] = bounds[1];
    this.paramFloats[22] = bounds[2] - bounds[0];
    this.paramFloats[23] = bounds[3] - bounds[1];
    this.runFilter(target as WGPUSurface, source as WGPUSurface, source as WGPUSurface, 0, 0, preserveTransparent ? 1 : 0, space, 0, 0, damage);
  }

  colorPair(
    target: GPUSurface,
    source: GPUSurface,
    first: GPUColorStage,
    second: GPUColorStage,
    bounds: [number, number, number, number] = [0, 0, 1, 1],
    damage?: SurfaceBounds,
  ): void {
    if (first.values.length !== 20 || second.values.length !== 20) throw new Error('Invalid color matrix');
    this.paramFloats.fill(0);
    this.setMatrix(first.values);
    this.paramFloats[20] = bounds[0];
    this.paramFloats[21] = bounds[1];
    this.paramFloats[22] = bounds[2] - bounds[0];
    this.paramFloats[23] = bounds[3] - bounds[1];
    for (let i = 0; i < 20; i++) this.paramFloats[44 + i] = second.values[i];
    this.runFilter(
      target as WGPUSurface,
      source as WGPUSurface,
      source as WGPUSurface,
      0,
      1,
      second.preserveTransparent ? 1 : 0,
      first.space ?? 0,
      first.preserveTransparent ? 1 : 0,
      second.space ?? 0,
      damage,
    );
  }

  blend(target: GPUSurface, source: GPUSurface, destination: GPUSurface, mode: number, alpha = 1): void {
    this.paramFloats.fill(0, 0, 44);
    this.paramFloats[36] = alpha;
    this.runFilter(target as WGPUSurface, source as WGPUSurface, destination as WGPUSurface, 1, mode);
  }

  blendOpaque(target: GPUSurface, source: GPUSurface, mode: number): void {
    // The output is already opaque. Fixed-function blending can load it as
    // the destination and avoids a second full-screen texture and sample.
    target.premultiplied = true;
    this.sprites(target, [{ image: source, x: 0, y: 0, width: target.width, height: target.height, alpha: 1, blend: mode }], false);
    target.premultiplied = false;
  }

  blendOpaqueBatch(target: GPUSurface, sprites: readonly GPUSprite[]): void {
    if (!sprites.length) return;
    target.premultiplied = true;
    this.sprites(target, sprites, false);
    target.premultiplied = false;
  }

  unpremultiply(target: GPUSurface, source: GPUSurface): void {
    this.paramFloats.fill(0);
    this.runFilter(target as WGPUSurface, source as WGPUSurface, source as WGPUSurface, 3, 0);
  }

  premultiply(target: GPUSurface, source: GPUSurface): void {
    this.paramFloats.fill(0);
    this.runFilter(target as WGPUSurface, source as WGPUSurface, source as WGPUSurface, 4, 0);
  }

  mask(target: GPUSurface, mask: GPUSurface, destination: GPUSurface, x = 0, y = 0, inverse = false, swap = false, damage?: SurfaceBounds): void {
    this.paramFloats.fill(0);
    this.paramFloats[20] = ((target.width - mask.width) / 2 + x) / target.width;
    this.paramFloats[21] = ((target.height - mask.height) / 2 + y) / target.height;
    this.paramFloats[22] = mask.width / target.width;
    this.paramFloats[23] = mask.height / target.height;
    const flags = (inverse ? 1 : 0) | (swap ? 2 : 0);
    this.runFilter(target as WGPUSurface, mask as WGPUSurface, destination as WGPUSurface, 2, inverse ? 1 : 0, 0, 0, flags, 0, damage);
  }

  displace(target: GPUSurface, map: GPUSurface, destination: GPUSurface, x: number, y: number, size: number, flags = 0, mapUV?: GPUTextureRegion['uv']): void {
    const [sx, sy, w, h] = displacementRegion(map, mapUV);
    this.paramFloats.fill(0);
    this.paramFloats[20] = (target.width - w) / 2 + x;
    this.paramFloats[21] = (target.height - h) / 2 + y;
    this.paramFloats[22] = w;
    this.paramFloats[23] = h;
    this.paramFloats[40] = sx;
    this.paramFloats[41] = sy;
    this.paramFloats[36] = size;
    this.runFilter(target as WGPUSurface, map as WGPUSurface, destination as WGPUSurface, 11, 0, 0, 0, flags);
  }

  private dispatchCompute(entry: string, src: WGPUSurface, aux: WGPUSurface, dst: WGPUSurface, history?: GPUBindGroup): void {
    this.flushClear(src);
    this.flushClear(aux);
    const region = this.filterRegions?.shift();
    if (region && isEmptyBounds(region)) return;
    const groupSize = entry === 'bloom_extract_cross_small' ? 8 : 16;
    let groupsX = Math.ceil(dst.width / groupSize), groupsY = Math.ceil(dst.height / groupSize);
    if (region) {
      this.paramFloats[17] = Math.floor(region[0] / groupSize);
      this.paramFloats[18] = Math.floor(region[1] / groupSize);
      groupsX = Math.ceil(region[2] / groupSize) - this.paramFloats[17];
      groupsY = Math.ceil(region[3] / groupSize) - this.paramFloats[18];
    } else {
      this.paramFloats[17] = 0;
      this.paramFloats[18] = 0;
    }
    if (entry === 'shadow_compare') {
      groupsX++;
      groupsY++;
      this.paramFloats[17] = this.shadowCompareOrigin[0];
      this.paramFloats[18] = this.shadowCompareOrigin[1];
    }
    if (entry === 'shadow_classify') {
      groupsX = Math.ceil(groupsX * groupsY / 64);
      groupsY = 1;
    }
    this.markWritten(dst, region);
    dst.pendingClear = null;
    dst.contentBounds = undefined;
    const uOff = this.allocUniform(24); // ComputeParams is 6 vec4 = 96 bytes
    this.encoderSurfaces.add(src);
    this.encoderSurfaces.add(aux);
    this.encoderSurfaces.add(dst);
    const local = this.activeFilter;
    const recording = local && (entry === 'bloom_extract_cross' || entry === 'shadow_alpha_grow_h');
    const partial = local && (entry === 'bloom_blur_h' || entry === 'bloom_blur_v');
    if (recording) entry += '_record';
    else if (partial) entry += '_checked';
    let pipeline = this.computePipelines.get(entry);
    if (!pipeline) {
      this.computeModule ??= this.device.createShaderModule({ code: COMPUTE_WGSL });
      const constants = history && (entry === 'shadow_horizontal_changed' || entry === 'shadow_vertical_changed') ? { shadowRadius: 6, shadowRatio: gaussianRatio(2) } : undefined;
      pipeline = this.device.createComputePipeline({
        layout: history ? this.worldShadowLayout! : recording ? this.recordLayout! : partial ? this.localLayout! : this.computeLayout,
        compute: { module: this.computeModule, entryPoint: entry, constants },
      });
      this.computePipelines.set(entry, pipeline);
    }
    const enc = this.getEncoder();
    const pass = this.computeBatchPass ?? enc.beginComputePass({ timestampWrites: this.timestampWrites() });
    if (this.batchCompute) this.computeBatchPass = pass;
    pass.setPipeline(pipeline);
    pass.setBindGroup(0, this.getComputeBindGroup(src.view, aux.view, dst.view), [uOff]);
    if (history) pass.setBindGroup(1, history);
    if (recording) pass.setBindGroup(2, local.recordGroup);
    if (partial) pass.setBindGroup(1, local.directGroup);
    pass.dispatchWorkgroups(groupsX, groupsY);
    if (!this.batchCompute) pass.end();
    dst.premultiplied = false;
  }

  private computeSequence(encode: () => void): void {
    if (this.batchCompute) {
      encode();
      return;
    }
    this.batchCompute = true;
    try { encode(); }
    finally {
      this.endComputeBatchPass();
      this.batchCompute = false;
    }
  }

  private endComputeBatchPass(): void {
    this.computeBatchPass?.end();
    this.computeBatchPass = undefined;
  }

  regionSpatial(surfaces: readonly GPUSurface[], source: GPUSurface,
    filter: Extract<GPUPlaneFilter, { type: 'shadow' | 'bloom' | 'blur' }>,
    damage?: SurfaceBounds, fieldOnly = false): void {
    if (damage && isEmptyBounds(damage)) return;
    const [target, first, second, glow] = surfaces;
    if (damage) this.filterRegions = spatialDamage(damage, source.width, source.height, filter);
    try {
      if (filter.type === 'shadow') {
        this.shadow(target, first, source, filter.blur, filter.x, filter.y, filter.color, filter.offset, second, fieldOnly);
      } else if (filter.type === 'bloom') {
        this.regionBloomGlow = glow as WGPUSurface;
        this.bloom(target, source, first, second, filter.threshold, filter.size, filter.offset, filter.alpha, fieldOnly);
      } else {
        this.blur(target, first, source, filter.size);
      }
    } finally {
      this.regionBloomGlow = undefined;
      this.filterRegions = undefined;
    }
  }

  worldShadow(target: GPUSurface, scratch: GPUSurface, source: GPUSurface,
    filter: Extract<GPUPlaneFilter, { type: 'shadow' }>, key: string, origin: readonly [number, number, number?],
    fieldOnly: boolean): boolean {
    const src = source as WGPUSurface;
    const { width, height } = src;
    // Paired hardware taps can round differently after a viewport shift.
    if (src.hdr || src.smooth ||
        !this.supportsWorldShadow || fieldOnly ||
        (filter.offset ?? 0) !== 0 || filter.blur !== 4 || filter.x !== 0 || filter.y !== -2 ||
        ![4, 8, 15, 170].every((channel, i) => filter.color[i] === channel / 255)) return false;
    if (!this.worldShadowBinding) {
      this.worldShadowBinding = this.device.createBindGroupLayout({
        entries: [2, 3, 4].map(binding => ({ binding, visibility: 4, buffer: { type: 'storage' } })),
      });
      this.worldShadowLayout = this.device.createPipelineLayout({ bindGroupLayouts: [this.computeBgl, this.worldShadowBinding] });
    }
    const signature = cacheKey([width, height, source.premultiplied, fieldOnly, filter]);
    let history = this.worldShadows.get(key);
    if (history && history.signature !== signature) {
      this.releaseWorldShadow(history);
      this.worldShadows.delete(key);
      history = undefined;
    }
    if (!history) {
      // Limit retained histories even when plane definitions are user-authored.
      if (this.worldShadows.size >= 4) return false;
      const allocate = (size: number) => this.device.createBuffer({ size, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });
      const input = allocate((Math.floor(width / 2) + 1) * (Math.floor(height / 2) + 1) * 4);
      const output = allocate(width * height * 4);
      const columns = Math.ceil(width / 16), rows = Math.ceil(height / 16);
      const dirty = allocate(((columns + 1) * (rows + 1) + 2 * columns * rows) * 4);
      const group = this.device.createBindGroup({
        layout: this.worldShadowBinding,
        entries: [input, output, dirty].map((buffer, i) => ({ binding: 2 + i, resource: { buffer } })),
      });
      history = { signature, origin: [origin[0] - width, origin[1], origin[2]], input, output, dirty, group };
      this.worldShadows.set(key, history);
    }
    this.paramFloats.fill(0);
    this.paramFloats.set(filter.color, 0);
    this.paramFloats[8] = filter.x;
    this.paramFloats[9] = filter.y;
    this.paramFloats[11] = gaussianRatio(filter.blur / 2);
    this.paramInts[12] = Math.min(Math.ceil(filter.blur * 1.5), Math.max(width, height));
    this.paramInts[13] = 1;
    this.paramInts[14] = Number(source.premultiplied);
    this.paramInts[15] = Number(fieldOnly);
    this.paramInts[20] = (origin[0] % width + width) % width;
    this.paramInts[21] = (origin[1] % height + height) % height;
    const zChanged = origin[2] !== history.origin[2];
    this.paramInts[22] = zChanged ? width : Math.max(-width, Math.min(width, origin[0] - history.origin[0]));
    this.paramInts[23] = zChanged ? height : Math.max(-height, Math.min(height, origin[1] - history.origin[1]));
    history.origin = [origin[0], origin[1], origin[2]];
    const columns = Math.floor(width / 2) + 1, rows = Math.floor(height / 2) + 1;
    this.shadowCompareOrigin[0] = ((Math.floor(origin[0] / 2) % columns) + columns) % columns;
    this.shadowCompareOrigin[1] = ((Math.floor(origin[1] / 2) % rows) + rows) % rows;
    const intermediate = scratch as WGPUSurface, dst = target as WGPUSurface;
    this.computeSequence(() => {
      this.dispatchCompute('shadow_compare', src, src, intermediate, history.group);
      this.dispatchCompute('shadow_classify', src, src, intermediate, history.group);
      this.dispatchCompute('shadow_horizontal_changed', src, src, intermediate, history.group);
      this.paramInts[13] = 1;
      this.dispatchCompute('shadow_vertical_changed', intermediate, src, dst, history.group);
    });
    return true;
  }

  private releaseWorldShadow(history: WorldShadow): void {
    for (const buffer of [history.input, history.output, history.dirty]) {
      if (this.encoder) this.pendingDestroy.push(buffer);
      else buffer.destroy();
    }
  }

  localFilter?: GPUBackend['localFilter'];

  get localLightingBytes(): number { return this.localFilters?.allocatedBytes ?? 0; }

  enableLocalLighting(): void {
    this.localFilter = this.renderLocalFilter;
  }

  private renderLocalFilter(target: GPUSurface, source: GPUSurface, filter: Extract<GPUPlaneFilter, { type: 'shadow' | 'bloom' }>,
    key: string, fieldOnly = false): boolean {
    const src = source as WGPUSurface, dst = target as WGPUSurface;
    if (src.hdr || dst.hdr || src.width !== dst.width || src.height !== dst.height) return false;
    let radius: number;
    if (filter.type === 'shadow') {
      if ((filter.offset ?? 0) !== 0 || filter.blur <= 0 || filter.blur > 32 ||
          Math.abs(filter.x) > 32 || Math.abs(filter.y) > 32) return false;
      radius = Math.ceil(filter.blur * 1.5);
    } else {
      radius = blurKernel(filter.size, src.width, src.height).radius;
      if (Math.ceil(filter.offset) !== 1 || filter.size <= 0 || radius > 8) return false;
    }
    if (!this.localFilters) {
      const tileLayout = this.device.createBindGroupLayout({ entries: [
        { binding: 0, visibility: 4, buffer: { type: 'read-only-storage' } },
        { binding: 1, visibility: 4, buffer: { type: 'uniform' } },
      ] });
      this.localLayout = this.device.createPipelineLayout({ bindGroupLayouts: [this.computeBgl, tileLayout] });
      const record = this.device.createBindGroupLayout({ entries: [0, 1].map(binding => ({ binding, visibility: 4, buffer: { type: 'storage' } })) });
      this.recordLayout = this.device.createPipelineLayout({ bindGroupLayouts: [
        this.computeBgl, this.device.createBindGroupLayout({ entries: [] }), record,
      ] });
      this.localFilters = new WebGPULocalFilters(this.device, tileLayout, record, (w, h) => this.create(w, h),
        resource => { if (this.encoder) this.pendingDestroy.push(resource); else resource.destroy(); });
    }
    this.flushClear(src);
    const signature = cacheKey([src.width, src.height, src.premultiplied, fieldOnly, filter]);
    const state = this.localFilters.prepare(key, signature, src.width, src.height, radius, filter.type === 'shadow');
    if (!state) return false;
    const [first, second] = state.intermediates;
    this.activeFilter = state;
    try {
      if (filter.type === 'shadow') {
        this.shadow(dst, first, src, filter.blur, filter.x, filter.y, filter.color, 0, undefined, fieldOnly);
      } else {
        this.bloom(dst, src, first, second, filter.threshold, filter.size, filter.offset, filter.alpha, fieldOnly);
      }
    } finally { this.activeFilter = undefined; }
    return true;
  }

  clearLocalFilters(): void {
    this.localFilters?.dispose();
    for (const history of this.worldShadows.values()) this.releaseWorldShadow(history);
    this.worldShadows.clear();
  }

  outline(target: GPUSurface, source: GPUSurface, radius: number, square: boolean, color: readonly number[], sharp = false, intermediate?: GPUSurface): void {
    if (!Number.isInteger(radius) || radius < 1 || radius > 16 || color.length !== 4 || target.width !== source.width || target.height !== source.height) {
      throw new Error('Invalid outline');
    }
    const ws = source as WGPUSurface, wt = target as WGPUSurface;
    if (wt.tex === ws.tex) throw new Error('Cannot sample the render target');
    this.paramFloats.fill(0);
    this.paramFloats[0] = color[0]; this.paramFloats[1] = color[1]; this.paramFloats[2] = color[2]; this.paramFloats[3] = color[3];
    this.paramInts[12] = radius;
    this.paramInts[13] = square ? 1 : 0;
    this.paramInts[14] = ws.premultiplied ? 1 : 0;
    this.paramInts[15] = sharp ? 1 : 0;
    if (square && radius >= 2) {
      // Always use a dedicated outline-only scratch texture for mode 2/3 packed coverage bytes
      // so compute-written storage textures never re-enter GLPlaneGraph's shared render pool
      // (avoiding pool leaks and Intel ANV CCS fast-clear desync on reused render targets).
      const ownScratch = typeof this.takeOutlineScratch === 'function';
      const scratch = ownScratch ? this.takeOutlineScratch(ws.width, ws.height) : (intermediate as WGPUSurface);
      const encode = () => {
        this.paramInts[13] = 2;
        this.dispatchCompute('outline_main', ws, ws, scratch);
        this.paramInts[13] = 3;
        this.dispatchCompute('outline_main', ws, scratch, wt);
      };
      try {
        if (this.computeSequence) this.computeSequence(encode);
        else encode();
      } finally { if (ownScratch) this.releaseOutlineScratch(scratch); }
      return;
    }
    this.dispatchCompute('outline_main', ws, ws, wt);
  }

  shadow(
    target: GPUSurface,
    scratch: GPUSurface,
    source: GPUSurface,
    blur: number,
    x: number,
    y: number,
    color: readonly number[],
    offset = 0,
    scratch2?: GPUSurface,
    fieldOnly = false,
  ): void {
    const wt = target as WGPUSurface, w1 = scratch as WGPUSurface, ws = source as WGPUSurface;
    if (!Number.isFinite(blur) || blur < 0 || blur > 32 || color.length !== 4 ||
        wt.width !== ws.width || wt.height !== ws.height || w1.width !== ws.width || w1.height !== ws.height) {
      throw new Error('Invalid shadow');
    }
    const sigma = blur / 2;
    const growOffset = Math.max(0, Math.min(16, Math.ceil(offset)));
    const useHalfRes = !this.activeFilter && !this.filterRegions && (
      (blur >= 3 && growOffset === 0 && !fieldOnly && ws.width >= 480 && ws.height >= 360)
      || (growOffset > 0 && ws.width >= 32 && ws.height >= 32 && (ws.width * ws.height >= 262_144 || growOffset > 2))
    );
    if (useHalfRes) {
      const hw = Math.max(1, Math.ceil(ws.width / 2)), hh = Math.max(1, Math.ceil(ws.height / 2));
      const halfA = this.takeScratch(hw, hh), halfB = this.takeScratch(hw, hh);
      const halfSigma = sigma / 2;
      const halfRadius = halfSigma > 0 ? Math.min(Math.ceil(halfSigma * 3), Math.max(hw, hh)) : 0;
      const hx = x / 2, hy = y / 2;
      const integerOffset = Number.isInteger(hx) && Number.isInteger(hy);
      const encode = () => {
        this.paramFloats.fill(0);
        this.dispatchCompute('shadow_downsample_half', ws, ws, halfA);
        let alphaHalf = halfA;
        let blurH = halfB;
        if (growOffset > 0) {
          this.paramFloats.fill(0);
          this.paramInts[13] = Math.max(1, Math.min(8, Math.ceil(growOffset / 2)));
          this.dispatchCompute('shadow_grow_alpha', halfA, halfA, halfB);
          alphaHalf = halfB;
          blurH = halfA;
        }
        this.paramFloats.fill(0);
        this.paramFloats[0] = color[0]; this.paramFloats[1] = color[1]; this.paramFloats[2] = color[2]; this.paramFloats[3] = color[3];
        this.paramFloats[8] = hx; this.paramFloats[9] = hy; this.paramFloats[11] = gaussianRatio(halfSigma);
        this.paramInts[12] = halfRadius;
        this.paramInts[13] = 1;
        this.paramInts[14] = 0;
        this.paramInts[15] = 1;
        this.dispatchCompute('shadow_alpha_grow_h', alphaHalf, ws, blurH);
        this.paramInts[13] = Number(integerOffset);
        this.dispatchCompute('shadow_comp_v', blurH, ws, alphaHalf);
        this.paramInts[14] = ws.premultiplied ? 1 : 0;
        this.paramInts[15] = Number(fieldOnly);
        this.dispatchCompute('shadow_upsample_comp', alphaHalf, ws, wt);
      };
      try {
        if (this.computeSequence) this.computeSequence(encode);
        else encode();
      } finally {
        this.releaseScratch(halfB);
        this.releaseScratch(halfA);
      }
      return;
    }
    const radius = sigma > 0 ? Math.min(Math.ceil(sigma * 3), Math.max(ws.width, ws.height)) : 0;
    let alphaSrc = ws;
    let temp: WGPUSurface | null = null;
    if (growOffset > 0) {
      temp = (scratch2 as WGPUSurface | undefined) ?? this.takeScratch(ws.width, ws.height);
      alphaSrc = temp;
    }
    const encodeFull = () => {
      if (temp) {
        this.paramFloats.fill(0);
        this.paramInts[13] = growOffset;
        this.dispatchCompute('shadow_grow_alpha', ws, ws, temp);
      }
      this.paramFloats.fill(0);
      this.paramFloats[0] = color[0]; this.paramFloats[1] = color[1]; this.paramFloats[2] = color[2]; this.paramFloats[3] = color[3];
      this.paramFloats[8] = x; this.paramFloats[9] = y; this.paramFloats[11] = gaussianRatio(sigma);
      this.paramInts[12] = radius;
      this.paramInts[14] = ws.premultiplied ? 1 : 0;
      this.paramInts[13] = 1; // Horizontal taps always land on texel centers.
      this.dispatchCompute('shadow_alpha_grow_h', alphaSrc, ws, w1);
      this.paramInts[15] = Number(fieldOnly);
      this.paramInts[13] = Number(Number.isInteger(x) && Number.isInteger(y));
      this.dispatchCompute('shadow_comp_v', w1, ws, wt);
    };
    try {
      if (this.computeSequence) this.computeSequence(encodeFull);
      else encodeFull();
    } finally {
      if (temp && temp !== scratch2) this.releaseScratch(temp);
    }
  }

  blur(target: GPUSurface, scratch: GPUSurface, source: GPUSurface, size: number): void {
    const wt = target as WGPUSurface, w1 = scratch as WGPUSurface, ws = source as WGPUSurface;
    const { radius, ratio, total } = blurKernel(size, ws.width, ws.height);
    if (size <= 0) {
      this.color(target, source, IDENTITY_COLOR);
      return;
    }
    this.paramFloats.fill(0);
    this.paramFloats[11] = ratio;
    this.paramFloats[16] = total;
    this.paramInts[12] = radius;
    this.paramInts[14] = ws.premultiplied ? 1 : 0;
    const specialized = this.efficientPostFX && radius === 1;
    const encode = () => {
      this.dispatchCompute(specialized ? 'blur_rgba_h_radius_one' : 'blur_rgba_h', ws, ws, w1);
      this.paramInts[14] = 0; // w1 is straight
      this.dispatchCompute(specialized ? 'blur_rgba_v_radius_one' : 'blur_rgba_v', w1, w1, wt);
    };
    if (this.computeSequence) this.computeSequence(encode);
    else encode();
  }

  bloom(
    target: GPUSurface,
    source: GPUSurface,
    scratchA: GPUSurface,
    scratchB: GPUSurface,
    threshold: readonly [number, number, number],
    size: number,
    offset: number,
    alpha: number,
    fieldOnly = false,
  ): void {
    const wt = target as WGPUSurface, ws = source as WGPUSurface, wA = scratchA as WGPUSurface, wB = scratchB as WGPUSurface;
    const grow = Math.min(32, Math.max(0, Math.ceil(offset)));
    if (size >= 2 && !this.activeFilter && !this.filterRegions && !this.regionBloomGlow && ws.width >= 480 && ws.height >= 360) {
      const hw = Math.max(1, Math.ceil(ws.width / 2)), hh = Math.max(1, Math.ceil(ws.height / 2));
      const halfA = this.takeScratch(hw, hh), halfB = this.takeScratch(hw, hh);
      const { radius, ratio, total } = blurKernel(size / 2, hw, hh);
      const encode = () => {
        this.paramFloats.fill(0);
        this.paramFloats[4] = threshold[0];
        this.paramFloats[5] = threshold[1];
        this.paramFloats[6] = threshold[2];
        this.paramInts[12] = grow;
        this.paramInts[14] = ws.premultiplied ? 1 : 0;
        this.dispatchCompute('bloom_extract_half', ws, ws, halfA);

        this.paramFloats.fill(0);
        this.paramFloats[11] = ratio;
        this.paramFloats[16] = total;
        this.paramInts[12] = radius;
        this.paramInts[14] = 0;
        const sparse = radius <= 8;
        this.dispatchCompute(sparse ? 'bloom_blur_h' : 'blur_rgba_h', halfA, halfA, halfB);
        this.dispatchCompute(sparse ? 'bloom_blur_v' : 'blur_rgba_v', halfB, halfB, halfA);

        this.paramFloats.fill(0);
        this.paramFloats[10] = Math.max(0, Math.min(255, alpha)) / 255;
        this.paramInts[14] = ws.premultiplied ? 1 : 0;
        this.paramInts[15] = Number(fieldOnly);
        this.dispatchCompute('bloom_add_half', ws, halfA, wt);
      };
      try {
        if (this.computeSequence) this.computeSequence(encode);
        else encode();
      } finally {
        this.releaseScratch(halfB);
        this.releaseScratch(halfA);
      }
      return;
    }
    const specialized = this.efficientPostFX && !this.activeFilter && !this.filterRegions && grow === 1 &&
      threshold.every(value => value === 0);
    const encode = () => {
      this.paramFloats.fill(0);
      this.paramFloats[4] = threshold[0];
      this.paramFloats[5] = threshold[1];
      this.paramFloats[6] = threshold[2];
      this.paramInts[12] = grow;
      this.paramInts[14] = ws.premultiplied ? 1 : 0;
      this.dispatchCompute(specialized ? 'bloom_extract_cross_small' : grow === 1 ? 'bloom_extract_cross' : 'bloom_extract_grow', ws, ws, wA);

      let glow = wA;
      const { radius, ratio, total } = blurKernel(size, ws.width, ws.height);
      if (size > 0) {
        this.paramFloats.fill(0);
        this.paramFloats[11] = ratio;
        this.paramFloats[16] = total;
        this.paramInts[12] = radius;
        this.paramInts[14] = 0;
        const sparse = grow === 1 && radius <= 8;
        this.dispatchCompute(sparse ? 'bloom_blur_h' : 'blur_rgba_h', wA, wA, wB);
        glow = this.regionBloomGlow ?? this.activeFilter?.intermediates.at(-1) ?? wA;
        this.dispatchCompute(sparse ? 'bloom_blur_v' : 'blur_rgba_v', wB, wB, glow);
      }

      this.paramFloats.fill(0);
      this.paramFloats[10] = Math.max(0, Math.min(255, alpha)) / 255;
      this.paramInts[14] = ws.premultiplied ? 1 : 0;
      this.paramInts[15] = Number(fieldOnly);
      this.dispatchCompute('bloom_add_main', ws, glow, wt);
    };
    if (this.computeSequence) this.computeSequence(encode);
    else encode();
  }

  effect(target: GPUSurface, source: GPUSurface, filter: GPUPlaneFilter, isPlane = true): void {
    const wt = target as WGPUSurface, ws = source as WGPUSurface;
    this.paramFloats.fill(0);
    let op = 5;
    if (filter.type === 'wave') {
      op = 5;
      this.paramFloats[36] = filter.x;
      this.paramFloats[37] = filter.y;
      this.paramFloats[38] = filter.size;
      this.paramFloats[39] = filter.offset;
      this.runFilter(wt, ws, ws, op, 0, 0, 0, filter.flags, isPlane ? 1 : 0);
    } else if (filter.type === 'ripple') {
      op = 6;
      this.paramFloats[36] = filter.x;
      this.paramFloats[37] = filter.y;
      this.paramFloats[38] = filter.size;
      this.paramFloats[39] = filter.repeat;
      this.paramFloats[40] = filter.radius;
      this.paramFloats[41] = filter.falloff;
      this.runFilter(wt, ws, ws, op, 0, 0, 0, filter.flags, isPlane ? 1 : 0);
    } else if (filter.type === 'rays') {
      op = 7;
      this.paramFloats[24] = filter.color[0];
      this.paramFloats[25] = filter.color[1];
      this.paramFloats[26] = filter.color[2];
      this.paramFloats[27] = filter.color[3];
      this.paramFloats[36] = filter.x;
      this.paramFloats[37] = filter.y;
      this.paramFloats[38] = filter.size;
      this.paramFloats[39] = filter.offset;
      this.paramFloats[40] = filter.density;
      this.paramFloats[41] = filter.threshold;
      this.paramFloats[42] = filter.factor;
      this.runFilter(wt, ws, ws, op, 0, 0, 0, filter.flags, isPlane ? 1 : 0);
    } else if (filter.type === 'angular_blur' || filter.type === 'radial_blur' || filter.type === 'motion_blur') {
      op = filter.type === 'angular_blur' ? 8 : filter.type === 'radial_blur' ? 9 : 10;
      this.paramFloats[36] = filter.x;
      this.paramFloats[37] = filter.y;
      this.paramFloats[38] = 'size' in filter ? filter.size : 1;
      this.runFilter(wt, ws, ws, op, 0, 0, 0, 0, isPlane ? 1 : 0);
    }
  }

  private cascadePipeline?: GPUComputePipeline;
  private cascadeBgl?: GPUBindGroupLayout;
  private cascadeGroups: SpriteBindings = {};
  private getCascadeBindGroup(views: readonly GPUTextureView[]): GPUBindGroup {
    let node = this.cascadeGroups;
    for (const view of views) {
      const next = node.next ??= new WeakMap<GPUTextureView, SpriteBindings>();
      let child = next.get(view);
      if (!child) next.set(view, child = {});
      node = child;
    }
    return node.group ??= this.device.createBindGroup({
      layout: this.cascadeBgl!,
      entries: [
        ...views.map((resource, binding) => ({ binding, resource })),
        { binding: 6, resource: { buffer: this.uniformBuffer, offset: 0, size: 16 } },
      ],
    });
  }
  cascades(target: GPUSurface, far: GPUSurface, plate: GPUSurface, distance: GPUSurface,
    history: GPUSurface, world: GPUSurface, tile: number, shift?: readonly number[]) {
    if (!this.cascadePipeline) {
      this.cascadeBgl = this.device.createBindGroupLayout({
        entries: [
          { binding: 0, visibility: 4, texture: { sampleType: 'float' } },
          { binding: 1, visibility: 4, texture: { sampleType: 'float' } },
          { binding: 2, visibility: 4, texture: { sampleType: 'float' } },
          { binding: 3, visibility: 4, texture: { sampleType: 'float' } },
          { binding: 4, visibility: 4, texture: { sampleType: 'float' } },
          { binding: 5, visibility: 4, storageTexture: { access: 'write-only', format: 'rgba16float' } },
          { binding: 6, visibility: 4, buffer: { type: 'uniform', hasDynamicOffset: true } },
        ],
      });
      this.cascadePipeline = this.device.createComputePipeline({
        layout: this.device.createPipelineLayout({ bindGroupLayouts: [this.cascadeBgl] }),
        compute: { module: this.device.createShaderModule({ code: CASCADE_WGSL }), entryPoint: 'cascade' },
      });
    }
    const pipeline = this.cascadePipeline;
    const wsPlate = plate as WGPUSurface;
    const wsDist = distance as WGPUSurface;
    const wsFar = far as WGPUSurface;
    const wsHist = history as WGPUSurface;
    const wsWorld = world as WGPUSurface;
    const wsTarget = target as WGPUSurface;
    this.flushClear(wsPlate);
    this.flushClear(wsDist);
    this.flushClear(wsHist);
    this.flushClear(wsWorld);
    this.encoderSurfaces.add(wsPlate);
    this.encoderSurfaces.add(wsDist);
    this.encoderSurfaces.add(wsHist);
    this.encoderSurfaces.add(wsWorld);
    this.encoderSurfaces.add(wsFar);
    this.encoderSurfaces.add(wsTarget);
    const sxShift = shift?.[0] ?? 2, syShift = shift?.[1] ?? 2;
    this.paramFloats[0] = tile; this.paramFloats[1] = 1; this.paramFloats[2] = sxShift; this.paramFloats[3] = syShift;
    const offsetCoarse = this.allocUniform(4);
    this.paramFloats[0] = tile; this.paramFloats[1] = 0; this.paramFloats[2] = sxShift; this.paramFloats[3] = syShift;
    const offsetFine = this.allocUniform(4);
    const groupCoarse = this.getCascadeBindGroup([wsPlate.view, wsDist.view, wsPlate.view, wsHist.view, wsWorld.view, wsFar.view]);
    const groupFine = this.getCascadeBindGroup([wsPlate.view, wsDist.view, wsFar.view, wsHist.view, wsWorld.view, wsTarget.view]);
    this.markWritten(wsFar);
    wsFar.pendingClear = null; wsFar.contentBounds = undefined; wsFar.premultiplied = false; wsFar.opaque = false;
    this.markWritten(wsTarget);
    wsTarget.pendingClear = null; wsTarget.contentBounds = undefined; wsTarget.premultiplied = false; wsTarget.opaque = false;
    this.endComputeBatchPass();
    const pass = this.getEncoder().beginComputePass({ timestampWrites: this.timestampWrites() });
    pass.setPipeline(pipeline);
    pass.setBindGroup(0, groupCoarse, [offsetCoarse]);
    pass.dispatchWorkgroups(Math.ceil(wsFar.width / 8), Math.ceil(wsFar.height / 8));
    pass.setBindGroup(0, groupFine, [offsetFine]);
    pass.dispatchWorkgroups(Math.ceil(wsTarget.width / 8), Math.ceil(wsTarget.height / 8));
    pass.end();
  }

  post(target: GPUSurface, source: GPUSurface, auxiliary: GPUSurface, pass: PostPass, flags = 0, giScale?: number, walls?: import('./gpu-types.js').WallTransform, elapsedSeconds?: number): void {
    this.paramFloats.fill(0);
    if (walls) this.paramFloats.set(walls, 40);
    if (giScale !== undefined || pass === PostPass.Transport || pass === PostPass.Plate) {
      this.paramFloats[36] = giScale ?? (pass === PostPass.Transport ? (flags & 4 ? .5 : 1) : (flags & 2 ? 2 : 1));
    }
    if (elapsedSeconds !== undefined) this.paramFloats[37] = elapsedSeconds;
    if (pass === PostPass.Upscale) {
      this.paramFloats[36] = sharpScale(source.width, target.width);
      this.paramFloats[37] = sharpScale(source.height, target.height);
    }
    this.runFilter(target as WGPUSurface, source as WGPUSurface, auxiliary as WGPUSurface, pass, flags);
  }

  fogOfWar(target: GPUSurface, source: GPUSurface, fog: import('./gpu-types.js').GPUFogSpec): void {
    const logicalW = fog.logicalWidth ?? source.width;
    const logicalH = fog.logicalHeight ?? source.height;
    const maskScale = Math.min(1.0, 1024 / Math.max(1, logicalW, logicalH));
    const maskW = Math.max(1, Math.round(logicalW * maskScale));
    const maskH = Math.max(1, Math.round(logicalH * maskScale));
    if (!this.fogVisSurface || this.fogVisSurface.width !== maskW || this.fogVisSurface.height !== maskH) {
      if (this.fogVisSurface) this.destroy(this.fogVisSurface);
      this.fogVisSurface = this.create(maskW, maskH);
      this.fogVisKey = '';
    }
    if (!this.fogPolarSurface) {
      this.fogPolarSurface = this.create(FOG_POLAR_W, FOG_POLAR_H);
      this.fogPolarBuf.fill(255);
      this.upload(this.fogPolarSurface, this.fogPolarBuf);
      this.fogPolarKey = '';
    }
    const padY = fog.padY ?? fog.padPx;
    const nextPolarKey = fog.gridVersion
      ? `${fog.gridVersion}|${fog.cols}x${fog.rows}|${fog.eyeX.toFixed(4)},${fog.eyeY.toFixed(4)}`
      : '';
    const nextVisKey = fog.gridVersion
      ? `${nextPolarKey}|${maskW}x${maskH}|${logicalW}x${logicalH}|${fog.mode}|${fog.padPx.toFixed(2)},${padY.toFixed(2)}`
      : '';
    this.paramFloats.fill(0);
    this.paramFloats[20] = logicalW;
    this.paramFloats[21] = logicalH;
    this.paramFloats[36] = fog.eyeX;
    this.paramFloats[37] = fog.eyeY;
    this.paramFloats[38] = fog.padPx;
    this.paramFloats[39] = padY;
    this.paramFloats[40] = fog.cols;
    this.paramFloats[41] = fog.rows;
    this.paramFloats[42] = fog.mode;
    this.paramFloats[43] = 0;
    // Pass 1: evaluate analytic 1D polar visibility mask (skipped when grid & camera are unchanged).
    if (!nextVisKey || this.fogVisKey !== nextVisKey) {
      if (fog.gridPixels && (!nextPolarKey || this.fogPolarKey !== nextPolarKey)) {
        buildFogPolarMap(fog.gridPixels, fog.cols, fog.rows, fog.eyeX, fog.eyeY, this.fogPolarBuf);
        this.upload(this.fogPolarSurface, this.fogPolarBuf);
        this.fogPolarKey = nextPolarKey;
      }
      this.runFilter(this.fogVisSurface, fog.grid as WGPUSurface, this.fogPolarSurface, 12, 0, 1);
      this.fogVisKey = nextVisKey;
    }
    // Pass 2: smoothstep-UV bilinear upsample of the visibility mask over the full-res world plate.
    this.runFilter(target as WGPUSurface, source as WGPUSurface, this.fogVisSurface, 12, 1, 1);
  }

  // Sliding window of up to 3 in-flight frames avoids both queue pileup and drain-to-zero stalls.
  canPresentFrame(): boolean {
    this.trackPresentations = true;
    return this.pendingPresentations < 3;
  }

  present(source: GPUSurface, size: MapSize = source, sharp = false, operation?: PostPass, flags = 0, auxiliary?: GPUSurface): void {
    const ws = source as WGPUSurface;
    const aux = auxiliary as WGPUSurface | undefined;
    const sizeKey = `${size.width}:${size.height}`;
    if (this.canvas.width !== size.width || this.canvas.height !== size.height || this.configuredSize !== sizeKey) {
      this.flush();
      this.canvas.width = size.width;
      this.canvas.height = size.height;
      this.ctx.configure({
        device: this.device,
        format: this.format,
        alphaMode: 'opaque',
        usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC,
      });
      this.configuredSize = sizeKey;
    }

    this.paramFloats.fill(0);
    this.setMatrix(IDENTITY_COLOR);
    this.paramFloats[22] = 1;
    this.paramFloats[23] = 1;
    this.paramFloats[36] = sharpScale(source.width, size.width);
    this.paramFloats[37] = sharpScale(source.height, size.height);
    this.paramInts[28] = operation ?? (sharp ? 20 : 0);
    this.paramInts[29] = flags;
    this.paramInts[30] = postEncoding(ws);
    this.paramInts[31] = postEncoding(aux ?? ws);
    const uOff = this.allocUniform(44);

    this.flushClear(ws);
    this.encoderSurfaces.add(ws);
    if (aux) { this.flushClear(aux); this.encoderSurfaces.add(aux); }
    const nowMs = performance.now();
    const enc = this.getEncoder();
    const targetView = this.ctx.getCurrentTexture().createView();
    const passDesc: Parameters<GPUCommandEncoder['beginRenderPass']>[0] = {
      colorAttachments: [{ view: targetView, loadOp: 'clear', clearValue: { r: 0, g: 0, b: 0, a: 1 }, storeOp: 'store' }],
    };
    passDesc.timestampWrites = this.timestampWrites(true);
    const pass = enc.beginRenderPass(passDesc);
    pass.setPipeline(operation ? this.ultraPipeline(operation, this.format, true) : this.presentPipeline);
    pass.setBindGroup(0, this.getCompBindGroup(ws.view, aux?.view ?? this.dummyView), [uOff]);
    pass.draw(4);
    pass.end();

    if (this.measureFrame && this.timestampQuery && this.timestampResolve && this.timestampRead && enc.resolveQuerySet) {
      this.measureFrame = false;
      this.timestampBusy = true;
      this.lastTimestampAt = nowMs;
      enc.resolveQuerySet(this.timestampQuery, 0, 2, this.timestampResolve, 0);
      enc.copyBufferToBuffer(this.timestampResolve, 0, this.timestampRead, 0, 16);
      this.flush();
      this.timestampRead.mapAsync(GPUMapMode.READ).then(() => {
        if (!this.disposed && this.timestampRead) {
          const times = new BigUint64Array(this.timestampRead.getMappedRange());
          const deltaNs = Number(times[1] - times[0]);
          if (Number.isFinite(deltaNs) && deltaNs >= 0) this.lastGpuMs = deltaNs / 1e6;
          this.timestampRead.unmap();
        }
        this.timestampBusy = false;
      }).catch(() => { this.timestampBusy = false; });
    } else {
      this.flush();
    }
    if (this.trackPresentations) {
      this.pendingPresentations++;
      const completed = () => {
        if (this.pendingPresentations > 0) this.pendingPresentations--;
      };
      void this.device.queue.onSubmittedWorkDone().then(completed, completed);
    }
    if (this.localFilters) this.localFilters.frame++;
    this.measureFrame = undefined;
  }

  async readAsync(surface: GPUSurface): Promise<Uint8Array> {
    const ws = surface as WGPUSurface;
    this.flushClear(ws);
    this.flush();
    const w = ws.width, h = ws.height;
    const bytesPerRow = Math.ceil((w * 4) / 256) * 256;
    const readBuf = this.device.createBuffer({
      size: bytesPerRow * h,
      usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST,
    });
    const enc = this.device.createCommandEncoder();
    enc.copyTextureToBuffer({ texture: ws.tex }, { buffer: readBuf, bytesPerRow, rowsPerImage: h }, [w, h, 1]);
    this.device.queue.submit([enc.finish()]);
    await readBuf.mapAsync(GPUMapMode.READ);
    const mapped = new Uint8Array(readBuf.getMappedRange());
    const out = new Uint8Array(w * h * 4);
    const rowBytes = w * 4;
    if (bytesPerRow === rowBytes) {
      out.set(mapped.subarray(0, out.length));
    } else {
      for (let y = 0; y < h; y++) {
        out.set(mapped.subarray(y * bytesPerRow, y * bytesPerRow + rowBytes), y * rowBytes);
      }
    }
    readBuf.unmap();
    readBuf.destroy();
    return out;
  }

  dispose(): void {
    this.disposed = true;
    this.clearLocalFilters();
    this.flush();
    for (const s of this.scratchPool) s.tex.destroy();
    this.scratchPool = [];
    for (const s of this.outlineScratchPool) s.tex.destroy();
    this.outlineScratchPool = [];
    if (this.fogVisSurface) {
      this.fogVisSurface.tex.destroy();
      this.fogVisSurface = undefined;
      this.fogVisKey = '';
    }
    if (this.fogPolarSurface) {
      this.fogPolarSurface.tex.destroy();
      this.fogPolarSurface = undefined;
      this.fogPolarKey = '';
    }
    this.uploadCanvases?.clear();
    this.dummyTex.destroy();
    this.vertexBuffer.destroy();
    this.recordBuffer.destroy();
    this.uniformBuffer.destroy();
    this.timestampQuery?.destroy();
    this.timestampResolve?.destroy();
    this.timestampRead?.destroy();
    this.device.destroy();
  }
}

export { colorMatrix };
