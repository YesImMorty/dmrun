// Minimal WebGPU DOM type declarations so TypeScript compiles offline
// without external @webgpu/types packages.

interface Navigator {
  readonly gpu?: GPU;
}

interface GPU {
  requestAdapter(options?: { powerPreference?: 'low-power' | 'high-performance' }): Promise<GPUAdapter | null>;
  getPreferredCanvasFormat(): GPUTextureFormat;
}

interface GPUAdapter {
  readonly features: ReadonlySet<string>;
  readonly info?: GPUAdapterInfo;
  readonly isFallbackAdapter?: boolean;
  requestDevice(descriptor?: { requiredFeatures?: string[] }): Promise<GPUDevice>;
}

interface GPUAdapterInfo {
  readonly architecture?: string;
  readonly description?: string;
  readonly device?: string;
  readonly vendor?: string;
  readonly isFallbackAdapter?: boolean;
}

type GPUTextureFormat = 'rgba8unorm' | 'bgra8unorm' | 'rgba16float';

interface GPUDevice {
  readonly queue: GPUQueue;
  readonly features: ReadonlySet<string>;
  onuncapturederror: ((event: Event & { error: { message: string } }) => void) | null;
  readonly lost: Promise<{ reason: string; message: string }>;
  createBuffer(desc: { size: number; usage: number; mappedAtCreation?: boolean }): GPUBuffer;
  createTexture(desc: {
    size: [number, number, number?];
    format: GPUTextureFormat;
    usage: number;
  }): GPUTexture;
  createSampler(desc?: {
    magFilter?: 'nearest' | 'linear';
    minFilter?: 'nearest' | 'linear';
    addressModeU?: 'clamp-to-edge' | 'repeat';
    addressModeV?: 'clamp-to-edge' | 'repeat';
  }): GPUSampler;
  createShaderModule(desc: { code: string }): GPUShaderModule;
  createBindGroupLayout(desc: unknown): GPUBindGroupLayout;
  createPipelineLayout(desc: { bindGroupLayouts: GPUBindGroupLayout[] }): GPUPipelineLayout;
  createRenderPipeline(desc: unknown): GPURenderPipeline;
  createComputePipeline(desc: { layout: GPUPipelineLayout | 'auto'; compute: { module: GPUShaderModule; entryPoint: string; constants?: Record<string, number> } }): GPUComputePipeline;
  createBindGroup(desc: { layout: GPUBindGroupLayout; entries: unknown[] }): GPUBindGroup;
  createCommandEncoder(): GPUCommandEncoder;
  createQuerySet?(desc: { type: 'timestamp' | 'occlusion'; count: number }): GPUQuerySet;
  destroy(): void;
}

interface GPUQueue {
  onSubmittedWorkDone(): Promise<void>;
  submit(commandBuffers: GPUCommandBuffer[]): void;
  writeBuffer(buffer: GPUBuffer, bufferOffset: number, data: ArrayBufferView | ArrayBuffer, dataOffset?: number, size?: number): void;
  writeTexture(
    destination: { texture: GPUTexture; origin?: [number, number, number] },
    data: ArrayBufferView | ArrayBuffer,
    dataLayout: { offset?: number; bytesPerRow: number; rowsPerImage?: number },
    size: [number, number, number?],
  ): void;
  copyExternalImageToTexture(
    source: { source: CanvasImageSource; origin?: [number, number]; flipY?: boolean },
    destination: { texture: GPUTexture; origin?: [number, number, number]; premultipliedAlpha?: boolean },
    copySize: [number, number, number?],
  ): void;
}

interface GPUBuffer {
  readonly size: number;
  mapAsync(mode: number, offset?: number, size?: number): Promise<void>;
  getMappedRange(offset?: number, size?: number): ArrayBuffer;
  unmap(): void;
  destroy(): void;
}

interface GPUTexture {
  createView(): GPUTextureView;
  destroy(): void;
}

interface GPUTextureView {}
interface GPUSampler {}
interface GPUShaderModule {}
interface GPUBindGroupLayout {}
interface GPUPipelineLayout {}
interface GPUBindGroup {}
interface GPUCommandBuffer {}
interface GPUQuerySet { destroy(): void }

interface GPURenderPipeline {
  getBindGroupLayout(index: number): GPUBindGroupLayout;
}

interface GPUComputePipeline {
  getBindGroupLayout(index: number): GPUBindGroupLayout;
}

interface GPUCommandEncoder {
  beginRenderPass(desc: {
    colorAttachments: {
      view: GPUTextureView;
      clearValue?: { r: number; g: number; b: number; a: number };
      loadOp: 'load' | 'clear';
      storeOp: 'store' | 'discard';
    }[];
    timestampWrites?: {
      querySet: GPUQuerySet;
      beginningOfPassWriteIndex?: number;
      endOfPassWriteIndex?: number;
    };
  }): GPURenderPassEncoder;
  beginComputePass(desc?: {
    timestampWrites?: {
      querySet: GPUQuerySet;
      beginningOfPassWriteIndex?: number;
      endOfPassWriteIndex?: number;
    };
  }): GPUComputePassEncoder;
  copyTextureToBuffer(
    source: { texture: GPUTexture; origin?: [number, number, number] },
    destination: { buffer: GPUBuffer; bytesPerRow: number; rowsPerImage?: number },
    copySize: [number, number, number?],
  ): void;
  resolveQuerySet?(querySet: GPUQuerySet, firstQuery: number, queryCount: number, destination: GPUBuffer, destinationOffset: number): void;
  copyBufferToBuffer(source: GPUBuffer, sourceOffset: number, destination: GPUBuffer, destinationOffset: number, size: number): void;
  finish(): GPUCommandBuffer;
}

interface GPURenderPassEncoder {
  setPipeline(pipeline: GPURenderPipeline): void;
  setBindGroup(index: number, bindGroup: GPUBindGroup, dynamicOffsets?: number[]): void;
  setVertexBuffer(slot: number, buffer: GPUBuffer, offset?: number, size?: number): void;
  setScissorRect(x: number, y: number, width: number, height: number): void;
  draw(vertexCount: number, instanceCount?: number, firstVertex?: number, firstInstance?: number): void;
  end(): void;
}

interface GPUComputePassEncoder {
  setPipeline(pipeline: GPUComputePipeline): void;
  setBindGroup(index: number, bindGroup: GPUBindGroup, dynamicOffsets?: number[]): void;
  dispatchWorkgroups(workgroupCountX: number, workgroupCountY?: number, workgroupCountZ?: number): void;
  end(): void;
}

interface GPUCanvasContext {
  configure(desc: { device: GPUDevice; format: GPUTextureFormat; alphaMode?: 'opaque' | 'premultiplied'; usage?: number }): void;
  getCurrentTexture(): GPUTexture;
}

declare const GPUBufferUsage: {
  readonly MAP_READ: number;
  readonly COPY_SRC: number;
  readonly COPY_DST: number;
  readonly VERTEX: number;
  readonly UNIFORM: number;
  readonly STORAGE: number;
  readonly QUERY_RESOLVE: number;
};

declare const GPUTextureUsage: {
  readonly COPY_SRC: number;
  readonly COPY_DST: number;
  readonly TEXTURE_BINDING: number;
  readonly STORAGE_BINDING: number;
  readonly RENDER_ATTACHMENT: number;
};

declare const GPUMapMode: {
  readonly READ: number;
};
