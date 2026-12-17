import type { GPUBackendKind } from './gpu-types.js';

export type GpuTier = 'discrete' | 'integrated' | 'software' | 'unknown';

export interface GpuInfo {
  backend: GPUBackendKind | 'canvas';
  renderer: string;
  tier: GpuTier;
}

export function classifyGpuTier(renderer: string, fallback = false): GpuTier {
  if (fallback || /swiftshader|llvm.?pipe|softpipe|lavapipe|basic render|\bwarp\b|software|canvas|swrast|openswr|gdi generic/i.test(renderer)) return 'software';
  if (/nvidia|geforce|\brtx|\bgtx|quadro|radeon rx|radeon pro|arc(?:\(tm\))? [ab]\d/i.test(renderer)) return 'discrete';
  if (/intel.*(uhd|iris|hd graphics|graphics)|mesa intel|radeon\(tm\) graphics|vega \d|apple/i.test(renderer)) return 'integrated';
  return 'unknown';
}

/** Non-software adapters (including redacted/unknown adapters on privacy browsers like Brave) are hardware-capable. */
export function isHardwareTier(tier: GpuTier | undefined): boolean {
  return tier !== undefined && tier !== 'software';
}

export const canvasGpuInfo: GpuInfo = { backend: 'canvas', renderer: '', tier: 'software' };

export type WebGPUState = 'pending' | 'ready' | 'insecure' | 'noApi' | 'noAdapter' | 'software' | 'setupFailed' | 'firstFrameFailed' | 'deviceLost' | 'renderFailed';
export interface WebGPUStatus { state: WebGPUState; detail?: string }

export class WebGPUUnavailable extends Error {
  constructor(readonly state: 'noAdapter' | 'software', message: string) { super(message); }
}
