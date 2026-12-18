import { serverPath } from './server-path.js';
import type { IconMeta } from './sprites.js';

export interface MapCursorSpec {
  readonly icon: string;
  readonly state?: string;
  /** Hotspot overrides in source pixels, measured from the upper-left corner. */
  readonly hotspotX?: number;
  readonly hotspotY?: number;
}

type CursorSize = 32 | 64 | 128;

export interface CursorFrame {
  url: string;
  width: number;
  height: number;
  sourceWidth: number;
  sourceHeight: number;
  hotspotX?: number;
  hotspotY?: number;
}

export type CursorFrameLoader = (
  icon: string, state: string | undefined, maxSize: CursorSize, signal: AbortSignal,
) => Promise<CursorFrame>;

function finiteNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

/** Accept a game-relative resource path, a structured spec, or a reset. */
export function normalizeCursorSpec(value: unknown): MapCursorSpec | null {
  const spec = typeof value === 'string' ? { icon: value } : value as Partial<MapCursorSpec> | null;
  if (typeof spec?.icon !== 'string') return null;
  const icon = spec.icon.trim().replaceAll('\\', '/');
  if (!icon || /[\u0000-\u001f\u007f]/.test(icon) || icon.split('/').some(part => !part || part === '.' || part === '..')) {
    return null;
  }
  const hotspotX = finiteNumber(spec.hotspotX);
  const hotspotY = finiteNumber(spec.hotspotY);
  return {
    icon,
    ...(typeof spec.state === 'string' && { state: spec.state }),
    ...(hotspotX !== undefined && { hotspotX }),
    ...(hotspotY !== undefined && { hotspotY }),
  };
}

function cursorCss(frame: CursorFrame, spec: MapCursorSpec, maxSize: CursorSize): string {
  const { url, width, height, sourceWidth, sourceHeight } = frame;
  if (!url || ![width, height, sourceWidth, sourceHeight].every(size => Number.isSafeInteger(size) && size > 0) ||
      width > maxSize || height > maxSize) return 'auto';
  const hotspotX = spec.hotspotX ?? finiteNumber(frame.hotspotX) ?? 0;
  const hotspotY = spec.hotspotY ?? finiteNumber(frame.hotspotY) ?? 0;
  const x = Math.min(width - 1, Math.max(0, Math.round(hotspotX * (width / sourceWidth))));
  const y = Math.min(height - 1, Math.max(0, Math.round(hotspotY * (height / sourceHeight))));
  const escaped = url.replace(/["\\\u0000-\u001f\u007f]/g, char => `\\${char.charCodeAt(0).toString(16)} `);
  return `url("${escaped}") ${x} ${y}, auto`;
}

interface MapCursorOptions {
  maxSize?: CursorSize;
  cacheSize?: number;
  load?: CursorFrameLoader;
}

/** Cursor state, isolated per map and connection. */
export class MapCursor {
  private readonly cache = new Map<string, CursorFrame>();
  private readonly load: CursorFrameLoader;
  private readonly maxSize: CursorSize;
  private readonly cacheSize: number;
  private request?: { key: string; abort: AbortController; frame: Promise<CursorFrame> };
  private generation = 0;
  private active: MapCursorSpec | null = null;
  private lastAppliedCss: string | null = null;

  constructor(private readonly apply: (css: string) => void, options: MapCursorOptions = {}) {
    this.load = options.load ?? loadCursorFrame;
    this.maxSize = options.maxSize === 32 || options.maxSize === 64 ? options.maxSize : 128;
    this.cacheSize = Math.max(0, Math.floor(finiteNumber(options.cacheSize) ?? 32));
  }

  private applyIfChanged(css: string): void {
    if (this.lastAppliedCss === css) return;
    this.lastAppliedCss = css;
    this.apply(css);
  }

  get spec(): MapCursorSpec | null { return this.active; }

  async set(value: unknown): Promise<void> {
    const generation = ++this.generation;
    const spec = this.active = normalizeCursorSpec(value);
    const key = spec ? JSON.stringify([spec.icon, spec.state]) : null;
    if (this.request && this.request.key !== key) {
      const { abort } = this.request;
      this.request = undefined;
      abort.abort();
      if (generation !== this.generation) return;
    }
    if (key === null || !spec) {
      this.applyIfChanged('auto');
      return;
    }
    const cached = this.cache.get(key);
    if (cached) {
      this.cache.delete(key);
      this.cache.set(key, cached);
      this.applyIfChanged(cursorCss(cached, spec, this.maxSize));
      return;
    }
    let request = this.request;
    if (!request) {
      const abort = new AbortController();
      const frame = Promise.resolve().then(() => {
        abort.signal.throwIfAborted();
        return this.load(spec.icon, spec.state, this.maxSize, abort.signal);
      });
      request = this.request = { key, abort, frame };
    }
    this.applyIfChanged('auto');
    let frame: CursorFrame;
    try {
      frame = await request.frame;
    } catch {
      if (generation === this.generation) {
        this.request = undefined;
        this.active = null;
      }
      return;
    }
    if (generation !== this.generation) return;
    this.request = undefined;
    const css = cursorCss(frame, spec, this.maxSize);
    if (css === 'auto') {
      this.active = null;
    } else if (this.cacheSize) {
      if (this.cache.size === this.cacheSize) this.cache.delete(this.cache.keys().next().value!);
      this.cache.set(key, frame);
    }
    this.applyIfChanged(css);
  }
}

const descriptionLimit = 256 * 1024;
const pngText = new TextDecoder();

/** The icon endpoint preserves the original PNG, including DMI's Description chunk. */
async function dmiDescription(bytes: ArrayBuffer): Promise<string | undefined> {
  const data = new DataView(bytes);
  if (data.byteLength < 8 || data.getUint32(0) !== 0x89504e47 || data.getUint32(4) !== 0x0d0a1a0a) return;
  for (let offset = 8; offset + 12 <= data.byteLength;) {
    const length = data.getUint32(offset);
    const type = data.getUint32(offset + 4);
    const start = offset + 8;
    offset += length + 12;
    if (offset > data.byteLength || type === 0x49454e44) return; // IEND
    const compressed = type === 0x7a545874; // zTXt
    if ((!compressed && type !== 0x74455874) || length < 12 || length > descriptionLimit) continue; // tEXt
    if (pngText.decode(new Uint8Array(bytes, start, 12)) !== 'Description\0') continue;
    const text = new Uint8Array(bytes, start + 12, length - 12);
    if (!compressed) return pngText.decode(text);
    if (text[0] !== 0 || typeof DecompressionStream === 'undefined') return;
    const reader = new Blob([text.subarray(1)]).stream()
      .pipeThrough(new DecompressionStream('deflate')).getReader();
    let description = '';
    let size = 0;
    const decoder = new TextDecoder();
    for (;;) {
      const { value, done } = await reader.read();
      if (done) return description + decoder.decode();
      size += value.byteLength;
      if (size > descriptionLimit) { await reader.cancel(); return; }
      description += decoder.decode(value, { stream: true });
    }
  }
}

function dmiHotspot(description: string, state: string | undefined): [number, number] | [] {
  let selected = false;
  for (const line of description.split('\n')) {
    const name = line.match(/^\s*state\s*=\s*"(.*)"\s*$/);
    if (name) {
      if (selected) break;
      selected = state === undefined || name[1] === state;
    }
    if (!selected) continue;
    const hotspot = line.match(/^\s*hotspot\s*=\s*(-?\d+)\s*,\s*(-?\d+)\s*(?:,\s*1\s*)?$/);
    if (hotspot) return [Number(hotspot[1]), Number(hotspot[2])];
  }
  return [];
}

async function cursorAsset(path: string, signal: AbortSignal): Promise<Response> {
  const response = await fetch(path, { signal });
  if (!response.ok) throw new Error(`Cursor resource: ${response.status}`);
  return response;
}

const loadCursorFrame: CursorFrameLoader = async (icon, state, maxSize, signal) => {
  const path = icon.split('/').map(encodeURIComponent).join('/');
  const [meta, png] = await Promise.all([
    cursorAsset(serverPath(`/meta/${path}`), signal).then(r => r.json() as Promise<IconMeta>),
    cursorAsset(serverPath(`/rsc/${path}`), signal).then(r => r.blob()),
  ]);
  const { w, h, cols, states } = meta;
  if (![w, h, cols].every(size => Number.isSafeInteger(size) && size > 0) || !states) {
    throw new Error('Invalid cursor atlas');
  }
  // An unqualified map cursor uses the DMI's universal or inactive state.
  const name = state ?? (Object.hasOwn(states, 'all') ? 'all' : Object.hasOwn(states, '') ? '' : undefined);
  const offset = name !== undefined && Object.hasOwn(states, name) ? states[name].o : 0;
  if (!Number.isSafeInteger(offset) || offset < 0) throw new Error('Invalid cursor frame');
  const sx = (offset % cols) * w;
  const sy = Math.floor(offset / cols) * h;
  const description = await png.arrayBuffer().then(dmiDescription).catch(() => undefined);
  const hotspotState = name !== undefined && Object.hasOwn(states, name) ? name : undefined;
  const [hotspotX, hotspotY] = description ? dmiHotspot(description, hotspotState) : [];
  signal.throwIfAborted();
  const atlas = await createImageBitmap(png);
  try {
    if (sx + w > atlas.width || sy + h > atlas.height) throw new Error('Cursor frame outside atlas');
    signal.throwIfAborted();
    const scale = Math.min(1, maxSize / Math.max(w, h));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(w * scale));
    canvas.height = Math.max(1, Math.round(h * scale));
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Cursor canvas unavailable');
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(atlas, sx, sy, w, h, 0, 0, canvas.width, canvas.height);
    return {
      url: canvas.toDataURL('image/png'), width: canvas.width, height: canvas.height,
      sourceWidth: w, sourceHeight: h, hotspotX, hotspotY,
    };
  } finally {
    atlas.close();
  }
};
