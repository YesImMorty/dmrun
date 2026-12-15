import { cacheKey } from './render-cache.js';
import { bandCanvas, cropCanvas } from './tile-atlas.js';
import { trySurfaceUploadPixels, type SurfacePixels } from './sight-shade.js';
import { colorMatrix, type Color } from './color.js';
import { icon, rawPixels, invalidateSpriteFrame } from './sprites.js';
import type { GPUBackend, GPUSprite, GPUSurface, GPUTextureRegion } from './gpu-types.js';

export type GLSurface = GPUSurface;
export type GLSprite = GPUSprite;

export interface GLRawPixels { width: number; height: number; data: Uint8Array }
export type GLTextureRegion = GPUTextureRegion;

const UPLOAD_PIXEL_BUDGET = 512 * 512;

interface TextureEntry {
  key: string;
  surface: GPUSurface;
  bytes: number;
  epoch: number;
  cells?: Map<number, CachedCell>;
  cell?: number;
}
interface CachedCell { owner: TextureEntry; region: GLTextureRegion }

function binaryAlpha(pixels: ArrayLike<number>): boolean {
  for (let i = 3; i < pixels.length; i += 4) if (pixels[i] !== 0 && pixels[i] !== 255) return false;
  return true;
}

/** GPU atlas and transformed-frame cache. References returned in a frame stay
 * valid until endFrame; old textures are evicted only after that frame. */
export class GLTextures {
  private ids = new WeakMap<object, number>();
  private nextId = 0;
  private decoded = new WeakMap<object, {
    rawId: number; iw: number; ih: number; width: number; height: number;
    cropped: boolean; cells: Map<number, CachedCell>;
  }>();
  private epoch = 0;
  private bytes = 0;
  private entries = new Map<string, TextureEntry>();
  private bySurface = new WeakMap<GPUSurface, TextureEntry>();
  private surfaceTiles = new WeakMap<GPUSurface, Map<number, number>>();
  // A single cold atlas must also fit the budget on the CPU upload fallback.
  static wholeAtlasPixels = UPLOAD_PIXEL_BUDGET;
  private alphaCanvas?: HTMLCanvasElement;
  private uploadedPixels = 0;
  private uploads = 0;
  private burstUploads = false;
  private readonly deferred = new Set<string>();
  /** Planes whose contents did not change skip their sprites, so the atlases a
   * view needs are not all touched in every frame. The limit must hold the
   * atlases of a whole view, or every changed frame re-uploads them. */
  constructor(private gpu: GPUBackend, private limit = 256 * 1024 * 1024) {}

  private id(value: object): number {
    let id = this.ids.get(value);
    if (id === undefined) { id = ++this.nextId; this.ids.set(value, id); }
    return id;
  }
  beginFrame(burstUploads = false): void {
    this.burstUploads = burstUploads;
    this.epoch++;
    this.uploadedPixels = 0;
    this.uploads = 0;
  }
  endFrame(): void {
    // Incomplete planes and their dependent relays must be retried even if the
    // next frame has exactly the same view and animation state.
    for (const path of this.deferred) invalidateSpriteFrame(path);
    this.deferred.clear();
    if (this.bytes <= this.limit) return;
    for (const [key, entry] of this.entries) {
      if (this.bytes <= this.limit) break;
      if (entry.epoch === this.epoch) break;
      if (entry.cell === undefined) entry.cells?.clear();
      else entry.cells?.delete(entry.cell);
      this.entries.delete(key); this.bySurface.delete(entry.surface);
      this.bytes -= entry.bytes; this.gpu.destroy(entry.surface);
    }
  }
  dispose(): void {
    for (const entry of this.entries.values()) this.gpu.destroy(entry.surface);
    this.decoded = new WeakMap();
    this.entries.clear(); this.bySurface = new WeakMap(); this.surfaceTiles = new WeakMap(); this.bytes = 0;
  }
  private touch(entry: TextureEntry) {
    this.entries.delete(entry.key);
    this.entries.set(entry.key, entry);
    entry.epoch = this.epoch;
  }
  pin(surface: GPUSurface): boolean {
    const entry = this.bySurface.get(surface);
    if (!entry) return false;
    this.touch(entry);
    return true;
  }

  private get(key: string): GPUSurface | undefined {
    const entry = this.entries.get(key);
    if (!entry) return undefined;
    this.touch(entry);
    return entry.surface;
  }
  private put(key: string, surface: GPUSurface): void {
    const bytes = surface.width * surface.height * 4;
    const entry = { key, surface, bytes, epoch: this.epoch };
    this.entries.set(key, entry);
    this.bySurface.set(surface, entry);
    this.bytes += bytes;
  }

  /** Rasterize a single-sprite render target once per distinct appearance. */
  slate(region: GLTextureRegion, width: number, height: number, alpha: number, transform?: GPUSprite['transform']): GPUSurface {
    const key = cacheKey(['slate', this.id(region.image), region.uv, width, height, alpha, transform]);
    let surface = this.get(key);
    if (surface) return surface;
    const premultiplied = this.gpu.create(width, height);
    try {
      surface = this.gpu.create(width, height);
      try {
        this.gpu.sprites(premultiplied, [{ ...region, x:0, y:0, width, height, alpha, blend:0, transform }]);
        this.gpu.unpremultiply(surface, premultiplied);
      } catch (error) { this.gpu.destroy(surface); throw error; }
    } finally { this.gpu.destroy(premultiplied); }
    this.put(key, surface);
    return surface;
  }

  /** Filter icons use the first physical DMI cell, like the Canvas icon mask.
   * frame() pins the atlas (or large-atlas crop) and keys straight RGBA
   * replacements separately from the initial browser decode. */
  filterIcon(path: string): GLTextureRegion | null {
    const loaded = icon(path);
    if (!loaded) return null;
    return this.frame(loaded.img, rawPixels.get(loaded.img), 0, 0, loaded.meta.w, loaded.meta.h, [], path);
  }

  /** Cache each supersampled raster by canvas identity. */
  maptext(canvas: HTMLCanvasElement, pixelated = false): GLTextureRegion {
    const w = Math.max(1, canvas.width), h = Math.max(1, canvas.height);
    const key = `canvas:${this.id(canvas)}:${w}x${h}`;
    let surface = this.get(key);
    if (!surface) {
      surface = this.gpu.create(w, h);
      try { this.gpu.uploadImage(surface, canvas, true); }
      catch (error) { this.gpu.destroy(surface); throw error; }
      surface.smooth = !pixelated;
      this.put(key, surface);
    }
    return { image: surface, uv: [0, 0, 1, 1] };
  }

  /** Reuse a page across view changes, writing only newly captured tile slots. */
  surfaceTile(page: object, slot: number, tilesPerSide: number, tile: SurfacePixels): GLTextureRegion {
    const edge = tile.image.width, size = edge * tilesPerSide;
    const key = `surface-memory:${this.id(page)}`;
    let surface = this.get(key);
    if (!surface) {
      surface = this.gpu.create(size, size);
      surface.smooth = false;
      this.put(key, surface);
    }
    let slots = this.surfaceTiles.get(surface);
    if (!slots) this.surfaceTiles.set(surface, slots = new Map());
    const x = slot % tilesPerSide * edge, y = Math.floor(slot / tilesPerSide) * edge;
    const tileId = this.id(tile.image);
    if (slots.get(slot) !== tileId) {
      if (this.gpu.kind === 'webgpu') {
        tile.pixels ??= trySurfaceUploadPixels(tile.image);
        if (tile.pixels) {
          this.gpu.upload(surface, tile.pixels, [x, y, edge, edge]);
          // Frozen tiles are fully opaque, so the prepared RGBA is premultiplied too.
          surface.premultiplied = true;
        }
      } else this.gpu.uploadImage(surface, tile.image, true, [x, y]);
      slots.set(slot, tileId);
    }
    return { image: surface, uv: [x / size, y / size, (x + edge) / size, (y + edge) / size] };
  }

  /** Cache colors applied to a completed render target, after its alpha and transform. */
  tintSurface(source: GPUSurface, matrices: readonly (readonly number[])[]): GPUSurface {
    if (!matrices.length) return source;
    const key = cacheKey(['target-colors', this.id(source), matrices]);
    let surface = this.get(key);
    if (surface) return surface;
    let input = source;
    try {
      for (let i = 0; i < matrices.length; i++) {
        const output = this.gpu.create(source.width, source.height);
        try { this.gpu.color(output, input, matrices[i], [0,0,1,1], i < matrices.length - 1); }
        catch (error) { this.gpu.destroy(output); throw error; }
        if (input !== source) this.gpu.destroy(input);
        input = output;
      }
    } catch (error) { if (input !== source) this.gpu.destroy(input); throw error; }
    surface = input; this.put(key, surface); return surface;
  }

  frame(image: HTMLImageElement | HTMLCanvasElement, raw: GLRawPixels | null | undefined,
        sx: number, sy: number, width: number, height: number, colors: readonly Color[], path: string): GLTextureRegion | null {
    const iw = image instanceof HTMLImageElement ? image.naturalWidth : image.width;
    const ih = image instanceof HTMLImageElement ? image.naturalHeight : image.height;
    if (raw && (raw.width !== iw || raw.height !== ih || raw.data.length !== iw * ih * 4)) throw new Error('Invalid raw atlas');
    if (sx < 0 || sy < 0 || width <= 0 || height <= 0 || sx + width > iw || sy + height > ih) throw new Error('Invalid atlas frame');
    // Large atlases (tg has DMIs up to 6144x6144) are uploaded one frame at a
    // time: a view uses few of their frames, and whole uploads would crowd
    // every other atlas out of the cache.
    const region = iw * ih > GLTextures.wholeAtlasPixels;
    let decoded = this.decoded.get(image);
    // A DMI normally has one cell size. Only aligned integer cells use the
    // numeric index so arbitrary frame rectangles keep their complete key.
    const aligned = !colors.length && Number.isInteger(width) && Number.isInteger(height)
      && sx % width === 0 && sy % height === 0;
    const cell = sy * iw + sx;
    const rawId = raw ? this.id(raw) : 0;
    if (aligned) {
      if (!decoded || decoded.rawId !== rawId || decoded.iw !== iw || decoded.ih !== ih ||
          decoded.width !== width || decoded.height !== height || decoded.cropped !== region) {
        decoded?.cells.clear();
        decoded = { rawId, iw, ih, width, height, cropped: region, cells: new Map() };
        this.decoded.set(image, decoded);
      }
      const hit = decoded.cells.get(cell);
      if (hit) {
        this.touch(hit.owner);
        return hit.region;
      }
    }
    const uv: GLTextureRegion['uv'] = region ? [0, 0, 1, 1]
      : [sx / iw, 1 - (sy + height) / ih, (sx + width) / iw, 1 - sy / ih];
    const key = `${this.id(image)}:${rawId}:${iw}x${ih}` + (region ? `:${sx},${sy},${width},${height}` : '');
    const [ax, ay, aw, ah] = region ? [sx, sy, width, height] : [0, 0, iw, ih];
    let atlas = this.get(key);
    if (!atlas) {
      const pixels = aw * ah;
      if (!this.burstUploads && this.uploads > 0 && (this.uploadedPixels + pixels > UPLOAD_PIXEL_BUDGET || this.uploads >= 32)) {
        this.deferred.add(path);
        return null;
      }
      this.uploads++;
      this.uploadedPixels += pixels;
      atlas = this.gpu.create(aw, ah);
      try {
        if (raw) {
          const flipped = new Uint8Array(aw * ah * 4), stride = iw * 4, row = aw * 4;
          for (let y = 0; y < ah; y++) {
            const from = (ay + y) * stride + ax * 4;
            flipped.set(raw.data.subarray(from, from + row), (ah - y - 1) * row);
          }
          this.gpu.upload(atlas, flipped);
          atlas.binaryAlpha = binaryAlpha(flipped);
        } else if (region) {
          let crop = bandCanvas(image, ax, ay, aw, ah);
          if (!crop) {
            crop = cropCanvas(aw, ah);
            // A GPU-backed temporary would synchronously drain the render queue.
            crop.getContext('2d', { willReadFrequently: true })!.drawImage(image, ax, ay, aw, ah, 0, 0, aw, ah);
          }
          this.gpu.uploadImage(atlas, crop);
        } else this.gpu.uploadImage(atlas, image);
        // Only inspect an ordinary decoded atlas if it could bypass a plane.
        // Read its source image once, independently of the GPU render target.
        if (!raw && pixels <= UPLOAD_PIXEL_BUDGET) Object.defineProperty(atlas, 'binaryAlpha', {
          configurable: true,
          get: () => {
            let binary = false;
            try {
              const canvas = this.alphaCanvas ??= document.createElement('canvas');
              canvas.width = aw; canvas.height = ah;
              const ctx = canvas.getContext('2d', { willReadFrequently: true });
              if (ctx) {
                const crop = region && bandCanvas(image, ax, ay, aw, ah);
                if (crop) ctx.drawImage(crop, 0, 0);
                else ctx.drawImage(image, ax, ay, aw, ah, 0, 0, aw, ah);
                binary = binaryAlpha(ctx.getImageData(0, 0, aw, ah).data);
              }
            } catch { /* Pixel inspection can be unavailable for external images. */ }
            Object.defineProperty(atlas, 'binaryAlpha', { value: binary });
            return binary;
          },
        });
      } catch (error) { this.gpu.destroy(atlas); throw error; }
      this.put(key, atlas);
    }
    if (!colors.length) {
      const result = { image: atlas, uv };
      if (aligned && decoded) {
        const owner = this.entries.get(key)!;
        owner.cells = decoded.cells;
        owner.cell = region ? cell : undefined;
        decoded.cells.set(cell, { owner, region: result });
      }
      return result;
    }
    const matrices: number[][] = [];
    for (let i = 0; i < colors.length; i++) {
      const m = colorMatrix(colors[i]);
      if (m) matrices.push(m);
    }
    if (!matrices.length) return { image: atlas, uv };
    const frameKey = cacheKey([key, sx, sy, width, height, matrices]);
    let frame = this.get(frameKey);
    if (!frame) {
      let input = atlas;
      try {
        for (let i = 0; i < matrices.length; i++) {
          const output = this.gpu.create(width, height);
          try { this.gpu.color(output, input, matrices[i], i === 0 ? uv : [0, 0, 1, 1], i < matrices.length - 1); }
          catch (error) { this.gpu.destroy(output); throw error; }
          if (input !== atlas) this.gpu.destroy(input);
          input = output;
        }
      } catch (error) { if (input !== atlas) this.gpu.destroy(input); throw error; }
      frame = input; this.put(frameKey, frame);
    }
    return { image: frame, uv: [0, 0, 1, 1] };
  }
}
