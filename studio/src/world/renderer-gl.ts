import { transformPixels } from "./color-matrix";
import { type AtlasManager, type ResolvedVisual, type SpriteEntry, resolveTypeMeta } from "./atlas";
import { isBuiltinIcon } from "./builtin-sprites";
import {
  areaHueRgba,
  categoryPlaceholderRgba,
  classifyPrefabCategory,
  isPrefabVisible,
} from "./layers";
import type {
  GhostPreview,
  HoverHighlight,
  LayerCategory,
  LayerFilterState,
  MapCamera,
  MapRenderSource,
  PrefabDto,
} from "./project-types";
import { resolveSmoothing } from "./smoothing";

export interface RenderOptions {
  camera: MapCamera;
  filter: LayerFilterState;
  grid: boolean;
  lightTheme?: boolean;
  neutral?: boolean;
  multiZPreview?: boolean;
  selection?: { x: number; y: number; width: number; height: number } | null;
  hover?: HoverHighlight | null;
  ghost?: GhostPreview | null;
  /** Tiles that wait for something, the changed ones step back then */
  marks?: ReadonlySet<number>;
}

type ImageSource = HTMLCanvasElement | HTMLImageElement | ImageBitmap;
type RGBA = readonly [number, number, number, number];

interface DrawItem {
  zOffset: number;
  plane: number;
  layer: number;
  y: number;
  stackIndex: number;
  x: number;
  widthPx: number;
  heightPx: number;
  pixelOffX: number;
  pixelOffY: number;
  sprite?: SpriteEntry;
  matrix?: readonly number[];
  color: RGBA;
}

interface TexRecord {
  tex: WebGLTexture;
  width: number;
  height: number;
  filterLinear: boolean;
}

interface AreaLabelEntry {
  canvas: HTMLCanvasElement;
  width: number;
  height: number;
}

const MAX_TEX_SLOTS = 8;
const INSTANCE_FLOATS = 16;
const CHUNK_INSTANCES = 8192;
const RE_BITMASK_STATE = /^(.+)-(\d+)$/;

const VERTEX_SHADER_SRC = `#version 300 es
precision highp float;

layout(location = 0) in vec2 a_quad;
layout(location = 1) in vec4 a_worldSize;   // worldX, worldY, widthPx, heightPx
layout(location = 2) in vec4 a_offsetSlot;  // pixelOffX, pixelOffY, texSlot, flags
layout(location = 3) in vec4 a_uv;          // u0, v0, u1, v1
layout(location = 4) in vec4 a_color;       // r, g, b, a

uniform vec4 u_camera;    // camX, camY, tilePx, iconScale (tilePx / 32.0)
uniform vec2 u_viewport;  // backingW, backingH

out vec2 v_uv;
out vec4 v_color;
flat out int v_texSlot;

void main() {
  float tilePx = u_camera.z;
  float iconScale = u_camera.w;

  float tileLeft = u_viewport.x * 0.5 + (a_worldSize.x - u_camera.x - 0.5) * tilePx;
  float tileBottom = u_viewport.y * 0.5 + (u_camera.y - a_worldSize.y + 0.5) * tilePx;

  float drawW = a_worldSize.z * iconScale;
  float drawH = a_worldSize.w * iconScale;

  float left = tileLeft + a_offsetSlot.x * iconScale;
  float bottom = tileBottom - a_offsetSlot.y * iconScale;
  float top = bottom - drawH;

  float px = left + a_quad.x * drawW;
  float py = top + a_quad.y * drawH;

  float ndcX = (px / u_viewport.x) * 2.0 - 1.0;
  float ndcY = 1.0 - (py / u_viewport.y) * 2.0;

  gl_Position = vec4(ndcX, ndcY, 0.0, 1.0);
  v_uv = vec2(mix(a_uv.x, a_uv.z, a_quad.x), mix(a_uv.y, a_uv.w, a_quad.y));
  v_color = a_color;
  v_texSlot = int(floor(a_offsetSlot.z + 0.5));
}
`;

const FRAGMENT_SHADER_SRC = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${MAX_TEX_SLOTS}];

out vec4 outColor;

vec4 sampleSlot(int slot, vec2 uv) {
  switch (slot) {
    case 0: return texture(u_tex[0], uv);
    case 1: return texture(u_tex[1], uv);
    case 2: return texture(u_tex[2], uv);
    case 3: return texture(u_tex[3], uv);
    case 4: return texture(u_tex[4], uv);
    case 5: return texture(u_tex[5], uv);
    case 6: return texture(u_tex[6], uv);
    case 7: return texture(u_tex[7], uv);
    default: return vec4(1.0);
  }
}

void main() {
  if (v_texSlot < 0) {
    outColor = v_color;
    return;
  }
  vec4 tex = sampleSlot(v_texSlot, v_uv);
  if (tex.a <= 0.002) discard;
  outColor = tex * v_color;
}
`;

function rgbaToCss(c: RGBA): string {
  const r = Math.round(Math.max(0, Math.min(1, c[0])) * 255);
  const g = Math.round(Math.max(0, Math.min(1, c[1])) * 255);
  const b = Math.round(Math.max(0, Math.min(1, c[2])) * 255);
  const a = Math.max(0, Math.min(1, c[3]));
  return `rgba(${r},${g},${b},${a})`;
}

function sourceDims(src: ImageSource): { w: number; h: number } {
  if (typeof HTMLImageElement !== "undefined" && src instanceof HTMLImageElement) {
    return { w: src.naturalWidth || src.width || 1, h: src.naturalHeight || src.height || 1 };
  }
  return { w: src.width || 1, h: src.height || 1 };
}

function shortAreaLabel(path: string): string {
  const trimmed = path.replace(/^\/area\/?/, "");
  if (!trimmed) return "area";
  const parts = trimmed.split("/");
  if (parts.length <= 2) return parts.join("/");
  return parts.slice(-2).join("/");
}

function isSpaceArea(path: string): boolean {
  return path === "/area/space" || path.startsWith("/area/space/") || path === "/area/template_noop";
}

function isOpenspaceTurf(path: string): boolean {
  return path === "/turf/open/openspace" || path.startsWith("/turf/open/openspace/");
}

function stackHasOpenspaceTurf(stack: readonly PrefabDto[] | null): boolean {
  if (!stack) return false;
  for (let i = 0; i < stack.length; i++) {
    const p = stack[i];
    if ((p.kind === "turf" || p.path.startsWith("/turf")) && isOpenspaceTurf(p.path)) {
      return true;
    }
  }
  return false;
}

function multiplyTint(color: RGBA, tint: readonly [number, number, number]): RGBA {
  return [color[0] * tint[0], color[1] * tint[1], color[2] * tint[2], color[3]];
}

// Depth dim + subtle cool blue-slate tint for lower Z-levels visible through /turf/open/openspace
const DEPTH_TINT_Z1: readonly [number, number, number] = [0.68, 0.72, 0.80];
const DEPTH_TINT_Z2: readonly [number, number, number] = [0.48, 0.52, 0.62];

function defaultLayerForCategory(cat: LayerCategory): number {
  switch (cat) {
    case "area": return 1;
    case "turf": return 2;
    case "decals": return 2.04;
    case "disposals": return 2.35;
    case "pipes": return 2.4;
    case "cables": return 2.44;
    case "objects": return 3;
    case "mobs": return 4;
    case "helpers": return 10;
  }
}

function placeholderLayout(cat: LayerCategory): { w: number; h: number; ox: number; oy: number } {
  switch (cat) {
    case "turf":
      return { w: 32, h: 32, ox: 0, oy: 0 };
    case "decals":
      return { w: 28, h: 28, ox: 2, oy: 2 };
    case "cables":
      return { w: 12, h: 12, ox: 4, oy: 10 };
    case "pipes":
      return { w: 12, h: 12, ox: 16, oy: 10 };
    case "disposals":
      return { w: 14, h: 14, ox: 9, oy: 9 };
    case "helpers":
      return { w: 12, h: 12, ox: 18, oy: 18 };
    case "mobs":
      return { w: 20, h: 24, ox: 6, oy: 4 };
    case "objects":
    default:
      return { w: 22, h: 22, ox: 5, oy: 5 };
  }
}

function hoverBorderRgba(color: HoverHighlight["color"]): RGBA {
  switch (color) {
    case "pick": return [0.24, 0.96, 0.52, 0.96];
    case "delete": return [1.0, 0.30, 0.36, 0.96];
    case "select": return [1.0, 0.78, 0.26, 0.96];
    case "hover":
    default:
      return [1.0, 1.0, 1.0, 0.62];
  }
}

function lintRgba(sev: "error" | "warning" | "info"): RGBA {
  switch (sev) {
    case "error": return [0.96, 0.24, 0.30, 0.95];
    case "warning": return [0.98, 0.72, 0.16, 0.95];
    case "info": return [0.24, 0.84, 0.98, 0.92];
  }
}

const MINIMAP_COLORS = {
  strongWall: [182, 198, 216], wall: [142, 162, 186], door: [222, 172, 74], window: [88, 192, 236], lava: [228, 78, 34], water: [34, 82, 138],
  space: [10, 18, 34], plating: [44, 52, 64], mob: [96, 220, 140], object: [84, 108, 134], floor: [52, 66, 86],
};
const MINIMAP_NEUTRAL: typeof MINIMAP_COLORS = {
  strongWall: [206, 206, 206], wall: [164, 164, 164], door: [150, 132, 98], window: [116, 130, 142], lava: [140, 76, 52], water: [58, 76, 96],
  space: [20, 20, 20], plating: [46, 46, 46], mob: [132, 150, 132], object: [94, 94, 94], floor: [68, 68, 68],
};

function minimapTileRgba(stack: readonly PrefabDto[] | null, neutral: boolean): [number, number, number, number] {
  if (!stack || stack.length === 0) return neutral ? [14, 14, 14, 255] : [8, 15, 28, 255];

  let areaPath = "";
  let turfPath = "";
  let hasWall = false;
  let hasRWall = false;
  let hasWindow = false;
  let hasDoor = false;
  let hasObject = false;
  let hasMob = false;
  let isSpace = false;
  let isLava = false;
  let isWater = false;
  let isPlating = false;

  for (let i = 0; i < stack.length; i++) {
    const p = stack[i];
    const path = p.path || "";
    const lower = path.toLowerCase();
    if (p.kind === "area" || lower.startsWith("/area")) {
      areaPath = path;
      continue;
    }
    if (p.kind === "turf" || lower.startsWith("/turf")) {
      turfPath = lower;
      if (lower.includes("space") || lower.includes("openspace") || lower.includes("open_space")) {
        isSpace = true;
      } else if (lower.includes("r_wall") || lower.includes("reinforced")) {
        hasRWall = true;
        hasWall = true;
      } else if (lower.includes("wall") || lower.includes("/closed/")) {
        hasWall = true;
      } else if (lower.includes("lava")) {
        isLava = true;
      } else if (lower.includes("water") || lower.includes("chasm")) {
        isWater = true;
      } else if (lower.includes("plating")) {
        isPlating = true;
      }
      continue;
    }
    if (p.kind === "mob") {
      hasMob = true;
      continue;
    }
    if (lower.includes("window") || lower.includes("grille")) {
      hasWindow = true;
    } else if (lower.includes("door") || lower.includes("airlock")) {
      hasDoor = true;
    } else if (!lower.includes("effect/") && !lower.includes("cable") && !lower.includes("pipe")) {
      hasObject = true;
    }
  }

  const kind = hasRWall ? "strongWall" : hasWall ? "wall" : hasDoor ? "door" : hasWindow ? "window" : isLava ? "lava" : isWater ? "water"
    : isSpace || !turfPath ? "space" : isPlating ? "plating" : hasMob ? "mob" : hasObject ? "object" : "floor";
  let [r, g, b] = (neutral ? MINIMAP_NEUTRAL : MINIMAP_COLORS)[kind];

  // Subtle department tint on walkable interior floors so rooms stand out on minimap
  if (!neutral && areaPath && !isSpace && !hasWall && !hasDoor && !hasWindow && !isSpaceArea(areaPath)) {
    const tint = areaHueRgba(areaPath, 1);
    const mix = 0.24;
    r = Math.round(r * (1 - mix) + tint[0] * 255 * mix);
    g = Math.round(g * (1 - mix) + tint[1] * 255 * mix);
    b = Math.round(b * (1 - mix) + tint[2] * 255 * mix);
  }

  return [r, g, b, 255];
}

export class WebGLMapRenderer {
  readonly backend: "webgl2" | "canvas2d";

  private gl: WebGL2RenderingContext | null = null;
  private ctx2d: CanvasRenderingContext2D | null = null;

  // WebGL2 resources
  private program: WebGLProgram | null = null;
  private vao: WebGLVertexArrayObject | null = null;
  private quadVbo: WebGLBuffer | null = null;
  private instanceVbo: WebGLBuffer | null = null;
  private uCamera: WebGLUniformLocation | null = null;
  private uViewport: WebGLUniformLocation | null = null;
  private uTex: WebGLUniformLocation | null = null;
  private whiteTex: WebGLTexture | null = null;
  private textures = new Map<ImageSource, TexRecord>();
  private instanceData = new Float32Array(CHUNK_INSTANCES * INSTANCE_FLOATS);
  private instanceCount = 0;
  private batchTextures: WebGLTexture[] = [];
  private currentLinearFilter = false;
  private contextLost = false;

  // Reusable draw list & caches
  private drawList: DrawItem[] = [];
  private areaLabels = new Map<string, AreaLabelEntry>();
  private spriteIds = new WeakMap<SpriteEntry, number>();
  private nextSpriteId = 0;
  private lastTint?: { sprite: SpriteEntry; r: number; g: number; b: number; result: SpriteEntry };
  private variants = new Map<string, SpriteEntry>();
  private variantPixels = 0;
  private sceneCache?: Pick<OverlayDrawContext, "source" | "areaGrid" | "areaCentroids"> & { key: string };
  private unwatch?: () => void;
  private lastMinimap?: { target: HTMLCanvasElement; key: string };

  // Cached minimap surface
  private minimapCache: {
    source: MapRenderSource;
    canvas: HTMLCanvasElement;
    width: number;
    height: number;
    z: number;
    revision: number;
    neutral: boolean;
  } | null = null;

  private disposed = false;
  private unsubscribeEvict: (() => void) | undefined;
  private onContextLostBound?: (e: Event) => void;
  private onContextRestoredBound?: () => void;

  constructor(private _canvas: HTMLCanvasElement, private _atlas: AtlasManager) {
    if (this.initWebGL2()) {
      this.backend = "webgl2";
    } else {
      this.backend = "canvas2d";
      this.ctx2d = this._canvas.getContext("2d");
    }

    this.unwatch = _atlas.watch?.(() => { this.sceneCache = undefined; });
    if (typeof _atlas?.onEvict === "function") {
      this.unsubscribeEvict = _atlas.onEvict((src) => {
        this.sceneCache = undefined;
        this.deleteTextureForSource(src);
      });
    }

    if (this.backend === "webgl2" && typeof _canvas.addEventListener === "function") {
      this.onContextLostBound = (e: Event) => {
        e.preventDefault();
        this.contextLost = true;
      };
      this.onContextRestoredBound = () => {
        this.contextLost = false;
        this.textures.clear();
        this.initWebGL2();
      };
      _canvas.addEventListener("webglcontextlost", this.onContextLostBound);
      _canvas.addEventListener("webglcontextrestored", this.onContextRestoredBound);
    }
  }

  private initWebGL2(): boolean {
    let gl: WebGL2RenderingContext | null = null;
    try {
      gl = this._canvas.getContext("webgl2", {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        powerPreference: "high-performance",
        preserveDrawingBuffer: false,
      });
    } catch {
      gl = null;
    }
    if (!gl) return false;

    const compile = (type: number, source: string): WebGLShader | null => {
      const sh = gl!.createShader(type);
      if (!sh) return null;
      gl!.shaderSource(sh, source);
      gl!.compileShader(sh);
      if (!gl!.getShaderParameter(sh, gl!.COMPILE_STATUS)) {
        gl!.deleteShader(sh);
        return null;
      }
      return sh;
    };

    const vs = compile(gl.VERTEX_SHADER, VERTEX_SHADER_SRC);
    const fs = compile(gl.FRAGMENT_SHADER, FRAGMENT_SHADER_SRC);
    if (!vs || !fs) {
      if (vs) gl.deleteShader(vs);
      if (fs) gl.deleteShader(fs);
      return false;
    }

    const prog = gl.createProgram();
    if (!prog) {
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      return false;
    }
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      gl.deleteProgram(prog);
      return false;
    }

    const vao = gl.createVertexArray();
    const quadVbo = gl.createBuffer();
    const instanceVbo = gl.createBuffer();
    if (!vao || !quadVbo || !instanceVbo) {
      if (vao) gl.deleteVertexArray(vao);
      if (quadVbo) gl.deleteBuffer(quadVbo);
      if (instanceVbo) gl.deleteBuffer(instanceVbo);
      gl.deleteProgram(prog);
      return false;
    }

    gl.bindVertexArray(vao);

    // Static unit quad (TRIANGLE_STRIP): (0,0), (1,0), (0,1), (1,1)
    gl.bindBuffer(gl.ARRAY_BUFFER, quadVbo);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.vertexAttribDivisor(0, 0);

    // Per-instance streaming buffer
    gl.bindBuffer(gl.ARRAY_BUFFER, instanceVbo);
    gl.bufferData(gl.ARRAY_BUFFER, this.instanceData.byteLength, gl.STREAM_DRAW);
    const stride = INSTANCE_FLOATS * 4;
    for (let loc = 1; loc <= 4; loc++) {
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc, 4, gl.FLOAT, false, stride, (loc - 1) * 16);
      gl.vertexAttribDivisor(loc, 1);
    }

    gl.bindVertexArray(null);
    gl.bindBuffer(gl.ARRAY_BUFFER, null);

    gl.useProgram(prog);
    this.uCamera = gl.getUniformLocation(prog, "u_camera");
    this.uViewport = gl.getUniformLocation(prog, "u_viewport");
    this.uTex = gl.getUniformLocation(prog, "u_tex[0]");
    const units = new Int32Array(MAX_TEX_SLOTS);
    for (let i = 0; i < MAX_TEX_SLOTS; i++) units[i] = i;
    gl.uniform1iv(this.uTex, units);

    const whiteTex = gl.createTexture();
    if (whiteTex) {
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, whiteTex);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      gl.texImage2D(
        gl.TEXTURE_2D,
        0,
        gl.RGBA,
        1,
        1,
        0,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        new Uint8Array([255, 255, 255, 255]),
      );
    }
    this.whiteTex = whiteTex;

    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);
    gl.enable(gl.BLEND);
    gl.blendEquation(gl.FUNC_ADD);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

    this.gl = gl;
    this.program = prog;
    this.vao = vao;
    this.quadVbo = quadVbo;
    this.instanceVbo = instanceVbo;
    return true;
  }

  private cssSize(): { left: number; top: number; width: number; height: number } {
    if (typeof this._canvas.getBoundingClientRect === "function") {
      const r = this._canvas.getBoundingClientRect();
      if (r && r.width > 0 && r.height > 0) {
        return { left: r.left, top: r.top, width: r.width, height: r.height };
      }
    }
    const w = this._canvas.clientWidth || this._canvas.width || 1;
    const h = this._canvas.clientHeight || this._canvas.height || 1;
    return { left: 0, top: 0, width: w, height: h };
  }

  private sizeCanvas(): { cssW: number; cssH: number; backingW: number; backingH: number; dpr: number } {
    const css = this.cssSize();
    const rawDpr =
      this._canvas.ownerDocument?.defaultView?.devicePixelRatio ||
      (typeof window !== "undefined" ? window.devicePixelRatio : 0) ||
      1;
    const clampedDpr = Math.min(
      Math.max(1, rawDpr),
      8192 / Math.max(1, css.width, css.height),
      Math.sqrt(16_000_000 / Math.max(1, css.width * css.height)),
    );
    const backingW = Math.max(1, Math.round(css.width * clampedDpr));
    const backingH = Math.max(1, Math.round(css.height * clampedDpr));
    if (this._canvas.width !== backingW) this._canvas.width = backingW;
    if (this._canvas.height !== backingH) this._canvas.height = backingH;
    return {
      cssW: css.width,
      cssH: css.height,
      backingW,
      backingH,
      dpr: backingW / Math.max(1, css.width),
    };
  }

  screenToTile(clientX: number, clientY: number, camera: MapCamera): { x: number; y: number } {
    const { left, top, width, height } = this.cssSize();
    const size = Math.max(1, camera.zoom);
    const localX = clientX - left;
    const localY = clientY - top;
    const worldX = camera.x + (localX - width * 0.5) / size;
    const worldY = camera.y - (localY - height * 0.5) / size;
    return {
      x: Math.floor(worldX + 0.5) || 0,
      y: Math.ceil(worldY - 0.5) || 0,
    };
  }

  tileToScreen(x: number, y: number, camera: MapCamera): { left: number; top: number; size: number } {
    const { width, height } = this.cssSize();
    const size = Math.max(1, camera.zoom);
    const left = width * 0.5 + (x - camera.x - 0.5) * size;
    const top = height * 0.5 + (camera.y - y - 0.5) * size;
    return { left, top, size };
  }

  invalidateAll(): void {
    this.sceneCache = undefined;
    this._atlas.beginViewport?.("");
    this.drawList.length = 0;
    this.lastMinimap = undefined;
    this.minimapCache = null;
  }

  private deleteTextureForSource(src: ImageSource): void {
    const rec = this.textures.get(src);
    if (!rec) return;
    if (this.instanceCount && this.batchTextures.includes(rec.tex)) this.flushGLBatch();
    this.textures.delete(src);
    if (this.gl && !this.gl.isContextLost()) {
      this.gl.deleteTexture(rec.tex);
    }
  }

  private getOrUploadTexture(src: ImageSource, wantLinear: boolean): TexRecord | null {
    const gl = this.gl;
    if (!gl || this.contextLost) return null;

    let rec = this.textures.get(src);
    if (!rec) {
      if (this.textures.size >= 2048) {
        this.deleteTextureForSource(this.textures.keys().next().value!);
      }
      const tex = gl.createTexture();
      if (!tex) return null;
      const dims = sourceDims(src);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
      const filterMode = wantLinear ? gl.LINEAR : gl.NEAREST;
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filterMode);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filterMode);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, src);
      rec = { tex, width: dims.w, height: dims.h, filterLinear: wantLinear };
      this.textures.set(src, rec);
    } else if (rec.filterLinear !== wantLinear) {
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, rec.tex);
      const filterMode = wantLinear ? gl.LINEAR : gl.NEAREST;
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filterMode);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filterMode);
      rec.filterLinear = wantLinear;
    }
    return rec;
  }

  private flushGLBatch(): void {
    const gl = this.gl;
    if (!gl || this.instanceCount === 0) return;

    for (let i = 0; i < MAX_TEX_SLOTS; i++) {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, i < this.batchTextures.length ? this.batchTextures[i] : this.whiteTex);
    }

    gl.bindBuffer(gl.ARRAY_BUFFER, this.instanceVbo);
    // Orphan buffer to prevent GPU pipeline stalls across multiple chunks in one frame
    gl.bufferData(gl.ARRAY_BUFFER, this.instanceData.byteLength, gl.STREAM_DRAW);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.instanceData, 0, this.instanceCount * INSTANCE_FLOATS);

    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, this.instanceCount);

    this.instanceCount = 0;
    this.batchTextures.length = 0;
  }

  private pushGLSolid(
    worldX: number,
    worldY: number,
    widthPx: number,
    heightPx: number,
    pixelOffX: number,
    pixelOffY: number,
    color: RGBA,
  ): void {
    if (this.instanceCount >= CHUNK_INSTANCES) {
      this.flushGLBatch();
    }
    const base = this.instanceCount * INSTANCE_FLOATS;
    const d = this.instanceData;
    d[base] = worldX;
    d[base + 1] = worldY;
    d[base + 2] = widthPx;
    d[base + 3] = heightPx;
    d[base + 4] = pixelOffX;
    d[base + 5] = pixelOffY;
    d[base + 6] = -1;
    d[base + 7] = 0;
    d[base + 8] = 0;
    d[base + 9] = 0;
    d[base + 10] = 1;
    d[base + 11] = 1;
    d[base + 12] = color[0];
    d[base + 13] = color[1];
    d[base + 14] = color[2];
    d[base + 15] = color[3];
    this.instanceCount++;
  }

  private pushGLSprite(
    worldX: number,
    worldY: number,
    widthPx: number,
    heightPx: number,
    pixelOffX: number,
    pixelOffY: number,
    sprite: SpriteEntry,
    color: RGBA,
  ): void {
    const rec = this.getOrUploadTexture(sprite.source, this.currentLinearFilter);
    if (!rec) return;

    let slot = this.batchTextures.indexOf(rec.tex);
    if (slot < 0) {
      if (this.batchTextures.length >= MAX_TEX_SLOTS) {
        this.flushGLBatch();
      }
      slot = this.batchTextures.length;
      this.batchTextures.push(rec.tex);
    }

    if (this.instanceCount >= CHUNK_INSTANCES) {
      this.flushGLBatch();
      slot = 0;
      this.batchTextures.push(rec.tex);
    }

    let u0 = sprite.u0 ?? sprite.sx / rec.width;
    let v0 = sprite.v0 ?? sprite.sy / rec.height;
    let u1 = sprite.u1 ?? (sprite.sx + sprite.sw) / rec.width;
    let v1 = sprite.v1 ?? (sprite.sy + sprite.sh) / rec.height;

    // Prevent half-texel bleed between adjacent cells in a DMI sheet during linear downscaling
    if (this.currentLinearFilter && (sprite.sw < rec.width || sprite.sh < rec.height)) {
      const epsU = Math.min(0.5 / rec.width, (u1 - u0) * 0.25);
      const epsV = Math.min(0.5 / rec.height, (v1 - v0) * 0.25);
      u0 += epsU;
      u1 -= epsU;
      v0 += epsV;
      v1 -= epsV;
    }

    const base = this.instanceCount * INSTANCE_FLOATS;
    const d = this.instanceData;
    d[base] = worldX;
    d[base + 1] = worldY;
    d[base + 2] = widthPx;
    d[base + 3] = heightPx;
    d[base + 4] = pixelOffX;
    d[base + 5] = pixelOffY;
    d[base + 6] = slot;
    d[base + 7] = 0;
    d[base + 8] = u0;
    d[base + 9] = v0;
    d[base + 10] = u1;
    d[base + 11] = v1;
    d[base + 12] = color[0];
    d[base + 13] = color[1];
    d[base + 14] = color[2];
    d[base + 15] = color[3];
    this.instanceCount++;
  }

  private resolveSmoothedSprites(
    source: MapRenderSource,
    x: number,
    y: number,
    prefab: PrefabDto,
    visual: ResolvedVisual,
  ): Array<{ sprite: SpriteEntry | undefined; dx: number; dy: number }> {
    const index = isBuiltinIcon(visual.icon) ? undefined : this._atlas.getIndex();
    if (!visual.gagsConfig && visual.icon) {
      const overlays = resolveSmoothing(source, x, y, prefab, index);
      if (overlays && overlays.length > 0) {
        if (overlays.length === 1) {
          const ov = overlays[0];
          const hasExact = this._atlas.hasSheetState(visual.icon, ov.state);
          if (hasExact === true) {
            const sp = this._atlas.getSprite({ ...visual, state: ov.state, dir: ov.dir });
            return [{ sprite: sp, dx: ov.dx ?? 0, dy: ov.dy ?? 0 }];
          }
          if (hasExact === false) {
            // Try cardinal-only bitmask fallback if sheet lacks diagonal bitmask states
            const m = RE_BITMASK_STATE.exec(ov.state);
            if (m) {
              const mask = Number(m[2]);
              const cardinal = mask & 15;
              if (cardinal !== mask) {
                const cardState = `${m[1]}-${cardinal}`;
                if (this._atlas.hasSheetState(visual.icon, cardState) === true) {
                  const sp = this._atlas.getSprite({ ...visual, state: cardState, dir: ov.dir });
                  return [{ sprite: sp, dx: ov.dx ?? 0, dy: ov.dy ?? 0 }];
                }
              }
            }
          }
          // Fall through to default visual.state (also triggers lazy sheet fetch if hasExact === undefined)
        } else {
          // 4-quadrant SMOOTH_CORNERS overlays
          const hasCorner = this._atlas.hasSheetState(visual.icon, overlays[0].state);
          if (hasCorner === true) {
            return overlays.map((ov) => ({
              sprite: this._atlas.getSprite({ ...visual, state: ov.state, dir: ov.dir }),
              dx: ov.dx ?? 0,
              dy: ov.dy ?? 0,
            }));
          }
        }
      }
    }
    return [{ sprite: this._atlas.getSprite(visual), dx: 0, dy: 0 }];
  }

  private getAreaLabelTexture(path: string): AreaLabelEntry | null {
    const existing = this.areaLabels.get(path);
    if (existing) return existing;
    const doc = this._canvas.ownerDocument;
    if (!doc || typeof doc.createElement !== "function") return null;
    const c = doc.createElement("canvas");
    const ctx = c.getContext("2d");
    if (!ctx) return null;

    const label = shortAreaLabel(path);
    ctx.font = "600 11px ui-monospace, SFMono-Regular, Menlo, monospace";
    const textW = Math.ceil(ctx.measureText(label).width);
    const w = Math.min(220, Math.max(36, textW + 14));
    const h = 18;
    c.width = w;
    c.height = h;

    ctx.fillStyle = "rgba(8, 16, 28, 0.78)";
    ctx.fillRect(0, 0, w, h);
    ctx.strokeStyle = rgbaToCss(areaHueRgba(path, 0.85));
    ctx.lineWidth = 1;
    ctx.strokeRect(0.5, 0.5, w - 1, h - 1);

    ctx.font = "600 11px ui-monospace, SFMono-Regular, Menlo, monospace";
    ctx.fillStyle = "#eef6ff";
    ctx.textBaseline = "middle";
    ctx.textAlign = "center";
    ctx.fillText(label, w * 0.5, h * 0.5 + 0.5, w - 8);

    if (this.areaLabels.size >= 256) {
      const oldest = this.areaLabels.keys().next().value!;
      this.deleteTextureForSource(this.areaLabels.get(oldest)!.canvas);
      this.areaLabels.delete(oldest);
    }
    const entry = { canvas: c, width: w, height: h };
    this.areaLabels.set(path, entry);
    return entry;
  }

  render(source: MapRenderSource, opts: RenderOptions) {
    if (this.disposed || this.contextLost) return;
    const dirty = source.consumeDirty?.();

    const { camera } = opts;
    if (!(camera.zoom > 0)) return;

    const viewport = this.sizeCanvas();
    const { cssW, cssH, backingW, backingH, dpr } = viewport;
    const tileCss = Math.max(1, camera.zoom);
    const tilePx = tileCss * dpr;
    const iconScale = tilePx / 32;

    // Frustum culling bounds (+2 tile margin for tall/offset 64x64 sprites)
    const halfTilesX = (cssW / tileCss) * 0.5;
    const halfTilesY = (cssH / tileCss) * 0.5;
    const minX = Math.max(1, Math.floor(camera.x - halfTilesX) - 2);
    const maxX = Math.min(source.width, Math.ceil(camera.x + halfTilesX) + 2);
    const minY = Math.max(1, Math.floor(camera.y - halfTilesY) - 2);
    const maxY = Math.min(source.height, Math.ceil(camera.y + halfTilesY) + 2);

    // Only the world-space draw list depends on tile content. Camera
    // uniforms, hover, selection, live markers and other overlays stay live.
    const key = JSON.stringify([source.revision, source.width, source.height, source.z,
      minX, maxX, minY, maxY, opts.multiZPreview, camera.zoom >= 10, opts.filter]);
    if (dirty === "all" || dirty?.size || this.sceneCache?.source !== source || this.sceneCache.key !== key) {
      this._atlas.beginViewport?.(key);
      const areas = this.buildDrawList(source, opts, minX, maxX, minY, maxY);
      this.sceneCache = { source, key, ...areas };
    }
    const { areaGrid, areaCentroids } = this.sceneCache;
    const items = this.drawList;
    const drawContext: OverlayDrawContext = {
      source,
      opts,
      minX,
      maxX,
      minY,
      maxY,
      tilePx,
      iconScale,
      dpr,
      backingW,
      backingH,
      areaGrid,
      areaCentroids,
    };

    if (this.backend === "webgl2" && this.gl && this.program && this.vao) {
      this.renderWebGL2(items, drawContext);
    } else if (this.ctx2d) {
      this.renderCanvas2D(items, drawContext);
    }
    return viewport;
  }

  private buildDrawList(
    source: MapRenderSource, opts: RenderOptions,
    minX: number, maxX: number, minY: number, maxY: number,
  ) {
    const { filter, camera } = opts;
    const index = this._atlas.getIndex();
    const items = this.drawList;
    const visuals = new Map<PrefabDto, ResolvedVisual | undefined>();
    items.length = 0;

    // Track visible area map when areaTint or areaLabels are enabled
    const trackAreas = (filter.areaTint || filter.areaLabels) && filter.visible.area;
    const areaGrid = trackAreas ? new Map<number, string>() : null;
    const areaCentroids = filter.areaLabels && filter.visible.area && camera.zoom >= 10
      ? new Map<string, { sx: number; sy: number; count: number }>()
      : null;

    const pushStackItems = (
      layerSource: MapRenderSource,
      x: number,
      y: number,
      stack: readonly PrefabDto[],
      zOffset: number,
      tint: readonly [number, number, number] | null,
      skipOpenspaceTurf: boolean,
      trackAreaForTile: boolean,
    ) => {
      for (let si = 0; si < stack.length; si++) {
        const prefab = stack[si];
        const meta = resolveTypeMeta(index, prefab.path);
        const cat = classifyPrefabCategory(prefab, meta);

        if (cat === "area") {
          if (trackAreaForTile && trackAreas && isPrefabVisible(prefab, filter, meta)) {
            const key = (y - 1) * source.width + (x - 1);
            areaGrid!.set(key, prefab.path);
            if (areaCentroids && !isSpaceArea(prefab.path)) {
              let acc = areaCentroids.get(prefab.path);
              if (!acc) {
                acc = { sx: 0, sy: 0, count: 0 };
                areaCentroids.set(prefab.path, acc);
              }
              acc.sx += x;
              acc.sy += y;
              acc.count++;
            }
          }
          continue;
        }

        if (skipOpenspaceTurf && cat === "turf" && isOpenspaceTurf(prefab.path)) {
          continue;
        }

        if (!isPrefabVisible(prefab, filter, meta)) continue;

        // DMM dictionary stacks are immutable and shared across cells.
        if (!visuals.has(prefab)) visuals.set(prefab, this._atlas.resolveVisual(prefab));
        const visual = visuals.get(prefab);
        if (visual) {
          if (visual.color[3] <= 0.002) continue;
          const resolved = this.resolveSmoothedSprites(layerSource, x, y, prefab, visual);
          const baseColor = tint ? multiplyTint(visual.color, tint) : visual.color;
          let drewAny = false;
          for (let oi = 0; oi < resolved.length; oi++) {
            const r = resolved[oi];
            if (r.sprite) {
              drewAny = true;
              items.push({
                zOffset,
                plane: visual.plane,
                layer: visual.layer,
                y,
                stackIndex: si,
                x,
                widthPx: r.sprite.width,
                heightPx: r.sprite.height,
                pixelOffX: visual.pixelX + r.dx,
                pixelOffY: visual.pixelY + r.dy,
                sprite: r.sprite,
                matrix: visual.matrix,
                color: baseColor,
              });
            }
          }
          if (!drewAny) {
            const lay = placeholderLayout(cat);
            const phCol = categoryPlaceholderRgba(cat, prefab.path);
            items.push({
              zOffset,
              plane: visual.plane,
              layer: visual.layer,
              y,
              stackIndex: si,
              x,
              widthPx: lay.w,
              heightPx: lay.h,
              pixelOffX: lay.ox,
              pixelOffY: lay.oy,
              color: tint ? multiplyTint(phCol, tint) : phCol,
            });
          }
        } else {
          const lay = placeholderLayout(cat);
          const phCol = categoryPlaceholderRgba(cat, prefab.path);
          items.push({
            zOffset,
            plane: meta?.plane ?? 0,
            layer: meta?.layer ?? defaultLayerForCategory(cat),
            y,
            stackIndex: si,
            x,
            widthPx: lay.w,
            heightPx: lay.h,
            pixelOffX: lay.ox,
            pixelOffY: lay.oy,
            color: tint ? multiplyTint(phCol, tint) : phCol,
          });
        }
      }
    };

    const canMultiZ = Boolean(
      opts.multiZPreview && source.z > 1 && typeof source.hasZLoaded === "function",
    );
    const z1 = source.z - 1;
    const z2 = source.z - 2;
    const hasZ1 = canMultiZ && source.hasZLoaded!(z1);
    const hasZ2 = canMultiZ && z2 >= 1 && source.hasZLoaded!(z2);
    const z1View: MapRenderSource | null = hasZ1
      ? {
        width: source.width,
        height: source.height,
        z: z1,
        revision: source.revision,
        getStack: (tx, ty) => source.getStack(tx, ty, z1),
      }
      : null;
    const z2View: MapRenderSource | null = hasZ2
      ? {
        width: source.width,
        height: source.height,
        z: z2,
        revision: source.revision,
        getStack: (tx, ty) => source.getStack(tx, ty, z2),
      }
      : null;

    for (let y = minY; y <= maxY; y++) {
      for (let x = minX; x <= maxX; x++) {
        const stack = source.getStack(x, y);
        if (!stack || stack.length === 0) continue;

        let skipCurOpenspace = false;
        if (hasZ1 && stackHasOpenspaceTurf(stack)) {
          const lower1 = source.getStack(x, y, z1);
          if (lower1 && lower1.length > 0) {
            skipCurOpenspace = true;
            let skipLower1Openspace = false;
            if (hasZ2 && stackHasOpenspaceTurf(lower1)) {
              const lower2 = source.getStack(x, y, z2);
              if (lower2 && lower2.length > 0) {
                skipLower1Openspace = true;
                pushStackItems(z2View!, x, y, lower2, -2, DEPTH_TINT_Z2, false, false);
              }
            }
            pushStackItems(z1View!, x, y, lower1, -1, DEPTH_TINT_Z1, skipLower1Openspace, false);
          }
        }

        pushStackItems(source, x, y, stack, 0, null, skipCurOpenspace, true);
      }
    }

    // Exact BYOND draw order with lower Z-levels strictly behind active Z:
    // (zOffset ASC, plane ASC, layer ASC, y DESC (north behind south), stackIndex ASC)
    items.sort(
      (a, b) =>
        a.zOffset - b.zOffset ||
        a.plane - b.plane ||
        a.layer - b.layer ||
        b.y - a.y ||
        a.stackIndex - b.stackIndex,
    );

    return { areaGrid, areaCentroids };
  }

  private renderWebGL2(items: readonly DrawItem[], dc: OverlayDrawContext): void {
    const gl = this.gl!;
    const { opts, tilePx, iconScale, backingW, backingH } = dc;
    const { camera } = opts;

    gl.viewport(0, 0, backingW, backingH);
    if (opts.neutral) {
      gl.clearColor(0.063, 0.063, 0.063, 1);
    } else if (opts.lightTheme) {
      gl.clearColor(0.84, 0.88, 0.93, 1);
    } else {
      gl.clearColor(0.03, 0.06, 0.11, 1);
    }
    gl.clear(gl.COLOR_BUFFER_BIT);

    gl.useProgram(this.program);
    gl.bindVertexArray(this.vao);
    gl.uniform4f(this.uCamera, camera.x, camera.y, tilePx, iconScale);
    gl.uniform2f(this.uViewport, backingW, backingH);

    this.currentLinearFilter = tilePx < 12;
    this.instanceCount = 0;
    this.batchTextures.length = 0;

    // 1. Map sprites & placeholders in exact BYOND order
    for (let i = 0; i < items.length; i++) {
      const it = items[i];
      if (it.sprite) {
        const sprite = it.matrix ? this.variant(it.sprite, it.matrix) : it.sprite;
        this.pushGLSprite(it.x, it.y, it.widthPx, it.heightPx, it.pixelOffX, it.pixelOffY, sprite, it.color);
      } else {
        this.pushGLSolid(it.x, it.y, it.widthPx, it.heightPx, it.pixelOffX, it.pixelOffY, it.color);
      }
    }

    // 2. Overlays via unified WebGL2 instanced batch
    this.emitOverlays(dc, {
      solid: (wx, wy, w, h, ox, oy, col) => this.pushGLSolid(wx, wy, w, h, ox, oy, col),
      sprite: (wx, wy, w, h, ox, oy, sp, col) => this.pushGLSprite(wx, wy, w, h, ox, oy, sp, col),
    });

    this.flushGLBatch();
    gl.bindVertexArray(null);
  }

  // Transform straight RGBA once per sprite and matrix. Canvas multiply
  // compositing would mix the tint into semi-transparent edge pixels.
  private variant(sprite: SpriteEntry, matrix: readonly number[]): SpriteEntry {
    let id = this.spriteIds.get(sprite);
    if (id === undefined) this.spriteIds.set(sprite, id = ++this.nextSpriteId);
    const key = id + ":" + matrix.join(",");
    const hit = this.variants.get(key);
    if (hit) return hit;

    const { sw, sh } = sprite;
    const pixels = sw * sh;
    const budget = 4 * 1024 * 1024;
    if (pixels <= 0 || pixels > budget) return sprite;
    const canvas = this._canvas.ownerDocument?.createElement("canvas");
    if (!canvas) return sprite;
    canvas.width = sw;
    canvas.height = sh;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return sprite;
    ctx.drawImage(sprite.source, sprite.sx, sprite.sy, sw, sh, 0, 0, sw, sh);
    const image = ctx.getImageData(0, 0, sw, sh);
    transformPixels(image.data, matrix);
    ctx.putImageData(image, 0, 0);
    while (this.variants.size >= 512 || this.variantPixels + pixels > budget) {
      const oldest = this.variants.keys().next().value!;
      const entry = this.variants.get(oldest)!;
      this.deleteTextureForSource(entry.source);
      this.variants.delete(oldest);
      this.variantPixels -= entry.sw * entry.sh;
    }
    const result = { source: canvas, sx: 0, sy: 0, sw, sh, width: sprite.width, height: sprite.height };
    this.variants.set(key, result);
    this.variantPixels += pixels;
    return result;
  }

  private drawTintedCanvas2D(
    ctx: CanvasRenderingContext2D, sprite: SpriteEntry, color: RGBA,
    left: number, top: number, drawW: number, drawH: number,
  ): void {
    const [r, g, b, a] = color;
    if (a <= 0.002) return;
    if (r !== 1 || g !== 1 || b !== 1) {
      const prev = this.lastTint;
      if (prev?.sprite === sprite && prev.r === r && prev.g === g && prev.b === b) {
        sprite = prev.result;
      } else {
        const result = this.variant(sprite, [r, 0, 0, 0, 0, g, 0, 0, 0, 0, b, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        this.lastTint = { sprite, r, g, b, result };
        sprite = result;
      }
    }
    const prevAlpha = ctx.globalAlpha;
    ctx.globalAlpha = a;
    ctx.drawImage(sprite.source, sprite.sx, sprite.sy, sprite.sw, sprite.sh, left, top, drawW, drawH);
    ctx.globalAlpha = prevAlpha;
  }

  private renderCanvas2D(items: readonly DrawItem[], dc: OverlayDrawContext): void {
    const ctx = this.ctx2d!;
    const { opts, tilePx, iconScale, backingW, backingH } = dc;
    const { camera } = opts;

    ctx.save();
    ctx.imageSmoothingEnabled = tilePx < 12;
    ctx.fillStyle = opts.neutral ? "#101010" : opts.lightTheme ? "#d6e0ed" : "#08101c";
    ctx.fillRect(0, 0, backingW, backingH);

    const drawSolid = (
      wx: number,
      wy: number,
      wPx: number,
      hPx: number,
      ox: number,
      oy: number,
      color: RGBA,
    ) => {
      if (color[3] <= 0.002) return;
      const tileLeft = backingW * 0.5 + (wx - camera.x - 0.5) * tilePx;
      const tileBottom = backingH * 0.5 + (camera.y - wy + 0.5) * tilePx;
      const drawW = wPx * iconScale;
      const drawH = hPx * iconScale;
      const left = tileLeft + ox * iconScale;
      const top = tileBottom - oy * iconScale - drawH;
      ctx.fillStyle = rgbaToCss(color);
      ctx.fillRect(left, top, drawW, drawH);
    };

    const drawSprite = (
      wx: number,
      wy: number,
      wPx: number,
      hPx: number,
      ox: number,
      oy: number,
      sprite: SpriteEntry,
      color: RGBA,
    ) => {
      const tileLeft = backingW * 0.5 + (wx - camera.x - 0.5) * tilePx;
      const tileBottom = backingH * 0.5 + (camera.y - wy + 0.5) * tilePx;
      const drawW = wPx * iconScale;
      const drawH = hPx * iconScale;
      const left = tileLeft + ox * iconScale;
      const top = tileBottom - oy * iconScale - drawH;
      const x = Math.round(left), y = Math.round(top);
      this.drawTintedCanvas2D(ctx, sprite, color, x, y, Math.round(left + drawW) - x, Math.round(top + drawH) - y);
    };

    // 1. Map sprites & placeholders
    for (let i = 0; i < items.length; i++) {
      const it = items[i];
      if (it.sprite) {
        const sprite = it.matrix ? this.variant(it.sprite, it.matrix) : it.sprite;
        drawSprite(it.x, it.y, it.widthPx, it.heightPx, it.pixelOffX, it.pixelOffY, sprite, it.color);
      } else {
        drawSolid(it.x, it.y, it.widthPx, it.heightPx, it.pixelOffX, it.pixelOffY, it.color);
      }
    }

    // 2. Overlays
    this.emitOverlays(dc, { solid: drawSolid, sprite: drawSprite });
    ctx.restore();
  }

  private emitOverlays(
    dc: OverlayDrawContext,
    sink: {
      solid: (wx: number, wy: number, wPx: number, hPx: number, ox: number, oy: number, color: RGBA) => void;
      sprite: (wx: number, wy: number, wPx: number, hPx: number, ox: number, oy: number, sp: SpriteEntry, color: RGBA) => void;
    },
  ): void {
    const { source, opts, minX, maxX, minY, maxY, iconScale, dpr, areaGrid, areaCentroids } = dc;
    const { camera, filter } = opts;
    const pxInIcon = dpr / Math.max(0.01, iconScale); // 1 CSS pixel expressed in icon-px units
    const backingPxInIcon = 1 / Math.max(0.01, iconScale); // 1 backing pixel in icon-px units

    const strokeBox = (
      x: number,
      y: number,
      wTiles: number,
      hTiles: number,
      thicknessIconPx: number,
      color: RGBA,
    ) => {
      const bw = wTiles * 32;
      const bh = hTiles * 32;
      const t = thicknessIconPx;
      // Bottom, Top, Left, Right edges anchored at bottom-left of tile (x, y)
      sink.solid(x, y, bw, t, 0, 0, color);
      sink.solid(x, y, bw, t, 0, bh - t, color);
      sink.solid(x, y, t, bh, 0, 0, color);
      sink.solid(x, y, t, bh, bw - t, 0, color);
    };
    const strokeCorners = (x: number, y: number, t: number, color: RGBA) => {
      const reach = Math.min(12, 8 * pxInIcon + t);
      for (const [cx, cy] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
        sink.solid(x, y, reach, t, cx * (32 - reach), cy * (32 - t), color);
        sink.solid(x, y, t, reach, cx * (32 - t), cy * (32 - reach), color);
      }
    };

    const strokeDashedBox = (
      x: number,
      y: number,
      wTiles: number,
      hTiles: number,
      thicknessIconPx: number,
      dashIconPx: number,
      color: RGBA,
    ) => {
      const bw = wTiles * 32;
      const bh = hTiles * 32;
      const t = thicknessIconPx;
      const step = dashIconPx * 2;
      for (let ox = 0; ox < bw; ox += step) {
        const len = Math.min(dashIconPx, bw - ox);
        sink.solid(x, y, len, t, ox, 0, color);
        sink.solid(x, y, len, t, ox, bh - t, color);
      }
      for (let oy = 0; oy < bh; oy += step) {
        const len = Math.min(dashIconPx, bh - oy);
        sink.solid(x, y, t, len, 0, oy, color);
        sink.solid(x, y, t, len, bw - t, oy, color);
      }
    };

    // 1. Area color tint & borders
    if (filter.areaTint && areaGrid && areaGrid.size > 0) {
      const borderT = Math.max(1.5 * pxInIcon, 1.5);
      for (const [tileIdx, areaPath] of areaGrid) {
        const x = (tileIdx % source.width) + 1;
        const y = Math.floor(tileIdx / source.width) + 1;
        const space = isSpaceArea(areaPath);
        sink.solid(x, y, 32, 32, 0, 0, areaHueRgba(areaPath, space ? 0.08 : 0.26));
        if (!space) {
          const edgeCol = areaHueRgba(areaPath, 0.85);
          const nSame = y < source.height && areaGrid.get(tileIdx + source.width) === areaPath;
          const sSame = y > 1 && areaGrid.get(tileIdx - source.width) === areaPath;
          const eSame = x < source.width && areaGrid.get(tileIdx + 1) === areaPath;
          const wSame = x > 1 && areaGrid.get(tileIdx - 1) === areaPath;
          if (!nSame) sink.solid(x, y, 32, borderT, 0, 32 - borderT, edgeCol);
          if (!sSame) sink.solid(x, y, 32, borderT, 0, 0, edgeCol);
          if (!eSame) sink.solid(x, y, borderT, 32, 32 - borderT, 0, edgeCol);
          if (!wSame) sink.solid(x, y, borderT, 32, 0, 0, edgeCol);
        }
      }
    }

    // 2. Grid lines & map border
    if (opts.grid && camera.zoom >= 8 && minX <= maxX && minY <= maxY) {
      const gridCol: RGBA = opts.neutral
        ? [0, 0, 0, 0.34]
        : opts.lightTheme
        ? [0.12, 0.18, 0.28, 0.18]
        : [0.62, 0.90, 1.0, 0.16];
      const lineW = backingPxInIcon;
      const spanW = (maxX - minX + 1) * 32;
      const spanH = (maxY - minY + 1) * 32;
      for (let gx = minX; gx <= maxX + 1; gx++) {
        sink.solid(gx, minY, lineW, spanH, 0, 0, gridCol);
      }
      for (let gy = minY; gy <= maxY + 1; gy++) {
        sink.solid(minX, gy, spanW, lineW, 0, 0, gridCol);
      }
    }
    if (source.width > 0 && source.height > 0) {
      strokeBox(1, 1, source.width, source.height, Math.max(1.5 * pxInIcon, 1), opts.neutral ? [0.45, 0.45, 0.45, 1] : [0.36, 0.74, 0.94, 0.56]);
    }

    // 3. Diff tile highlights (teal)
    if (source.diffTiles && source.diffTiles.size > 0) {
      const t = Math.max(1.5 * pxInIcon, 1.5);
      for (const idx of source.diffTiles) {
        const x = (idx % source.width) + 1;
        const y = Math.floor(idx / source.width) + 1;
        if (x < minX || x > maxX || y < minY || y > maxY) continue;
        if (opts.neutral) {
          if (!opts.marks) strokeBox(x, y, 1, 1, t, [0.94, 0.70, 0.29, 0.95]);
          else if (!opts.marks.has(idx)) strokeBox(x, y, 1, 1, t / 2, [1, 1, 1, 0.5]);
          continue;
        }
        sink.solid(x, y, 32, 32, 0, 0, [0.14, 0.88, 0.78, 0.26]);
        strokeBox(x, y, 1, 1, t, [0.32, 0.98, 0.88, 0.88]);
      }
    }

    if (opts.marks) {
      for (const idx of opts.marks) {
        const x = (idx % source.width) + 1, y = Math.floor(idx / source.width) + 1;
        if (x < minX || x > maxX || y < minY || y > maxY) continue;
        strokeBox(x, y, 1, 1, Math.max(1.5 * pxInIcon, 1.5), [0.94, 0.70, 0.29, 0.95]);
      }
    }

    // 4. Search result highlights (bright magenta/gold)
    if (source.searchHighlights && source.searchHighlights.size > 0) {
      const t = Math.max(2 * pxInIcon, 2);
      for (const idx of source.searchHighlights) {
        const x = (idx % source.width) + 1;
        const y = Math.floor(idx / source.width) + 1;
        if (x < minX || x > maxX || y < minY || y > maxY) continue;
        if (opts.neutral) {
          strokeBox(x, y, 1, 1, t, [1.0, 0.45, 0.92, 1]);
          continue;
        }
        sink.solid(x, y, 32, 32, 0, 0, [0.96, 0.28, 0.86, 0.28]);
        strokeBox(x, y, 1, 1, t, [1.0, 0.84, 0.24, 0.96]);
      }
    }

    // 5. Lint issue badges (error=red, warning=amber, info=cyan)
    if (source.lintHighlights && source.lintHighlights.size > 0) {
      const t = Math.max(1.5 * pxInIcon, 1.5);
      for (const [idx, sev] of source.lintHighlights) {
        const x = (idx % source.width) + 1;
        const y = Math.floor(idx / source.width) + 1;
        if (x < minX || x > maxX || y < minY || y > maxY) continue;
        const c = lintRgba(sev);
        sink.solid(x, y, 32, 32, 0, 0, [c[0], c[1], c[2], 0.20]);
        strokeBox(x, y, 1, 1, t, c);
        // Top-right severity badge
        sink.solid(x, y, 9, 9, 22, 22, [0.04, 0.07, 0.12, 0.9]);
        sink.solid(x, y, 7, 7, 23, 23, c);
      }
    }

    // 6. Area labels (floating pill at area centroid)
    if (areaCentroids && areaCentroids.size > 0) {
      for (const [areaPath, acc] of areaCentroids) {
        if (acc.count === 0) continue;
        const labelTex = this.getAreaLabelTexture(areaPath);
        if (!labelTex) continue;
        const cx = acc.sx / acc.count;
        const cy = acc.sy / acc.count;
        const wIcon = labelTex.width * pxInIcon;
        const hIcon = labelTex.height * pxInIcon;
        const entry: SpriteEntry = {
          source: labelTex.canvas,
          sx: 0,
          sy: 0,
          sw: labelTex.width,
          sh: labelTex.height,
          width: labelTex.width,
          height: labelTex.height,
          u0: 0,
          v0: 0,
          u1: 1,
          v1: 1,
        };
        sink.sprite(cx, cy, wIcon, hIcon, 16 - wIcon * 0.5, 16 - hIcon * 0.5, entry, [1, 1, 1, 0.96]);
      }
    }

    // 7. SS14-style Ghost Preview
    if (opts.ghost && opts.ghost.points.length > 0) {
      this.emitGhostPreview(opts.ghost, dc, sink, strokeBox);
    }

    // 8. Selection rectangle marquee
    if (opts.neutral && opts.selection && opts.selection.width > 0 && opts.selection.height > 0) {
      const sel = opts.selection;
      if (sel.width * sel.height > 1) sink.solid(sel.x, sel.y, sel.width * 32, sel.height * 32, 0, 0, [0.25, 0.51, 1, 0.12]);
      strokeBox(sel.x, sel.y, sel.width, sel.height, 4 * pxInIcon, [0.04, 0.10, 0.22, 1]);
      strokeBox(sel.x, sel.y, sel.width, sel.height, 3 * pxInIcon, [0.25, 0.51, 1, 1]);
    } else if (opts.selection && opts.selection.width > 0 && opts.selection.height > 0) {
      const sel = opts.selection;
      sink.solid(sel.x, sel.y, sel.width * 32, sel.height * 32, 0, 0, [0.34, 0.80, 1.0, 0.14]);
      const outerT = Math.max(3 * pxInIcon, 2.5);
      const innerT = Math.max(1.5 * pxInIcon, 1.5);
      strokeBox(sel.x, sel.y, sel.width, sel.height, outerT, [0.03, 0.08, 0.14, 0.85]);
      strokeDashedBox(sel.x, sel.y, sel.width, sel.height, innerT, Math.max(6 * pxInIcon, 4), [0.46, 0.94, 1.0, 0.98]);
    }

    // 9. Hover highlight
    if (opts.hover) {
      const h = opts.hover;
      if (h.x >= minX && h.x <= maxX && h.y >= minY && h.y <= maxY) {
        const col = hoverBorderRgba(h.color);
        if (opts.neutral) {
          strokeCorners(h.x, h.y, 4 * pxInIcon, [0, 0, 0, 0.8]);
          strokeCorners(h.x, h.y, 2 * pxInIcon, h.color === "pick" || h.color === "delete" ? col : [1, 1, 1, 1]);
        } else {
          const outerT = Math.max(3 * pxInIcon, 2.5);
          const innerT = Math.max(1.5 * pxInIcon, 1.5);
          strokeBox(h.x, h.y, 1, 1, outerT, [0.03, 0.08, 0.14, 0.85]);
          strokeBox(h.x, h.y, 1, 1, innerT, col);
          const tick = Math.max(4 * pxInIcon, 4);
          sink.solid(h.x, h.y, tick, tick, -tick * 0.25, -tick * 0.25, col);
          sink.solid(h.x, h.y, tick, tick, 32 - tick * 0.75, -tick * 0.25, col);
          sink.solid(h.x, h.y, tick, tick, -tick * 0.25, 32 - tick * 0.75, col);
          sink.solid(h.x, h.y, tick, tick, 32 - tick * 0.75, 32 - tick * 0.75, col);
        }
      }
    }

    // 10. Optional live player marker arrow
    if (source.player) {
      this.emitPlayerMarker(source.player, sink);
    }
  }

  private emitGhostPreview(
    ghost: GhostPreview,
    dc: OverlayDrawContext,
    sink: {
      solid: (wx: number, wy: number, wPx: number, hPx: number, ox: number, oy: number, color: RGBA) => void;
      sprite: (wx: number, wy: number, wPx: number, hPx: number, ox: number, oy: number, sp: SpriteEntry, color: RGBA) => void;
    },
    strokeBox: (x: number, y: number, wTiles: number, hTiles: number, t: number, color: RGBA) => void,
  ): void {
    const { minX, maxX, minY, maxY, iconScale, dpr } = dc;
    const pxInIcon = dpr / Math.max(0.01, iconScale);
    const borderT = Math.max(1.5 * pxInIcon, 1.5);
    const tintSprite: RGBA = ghost.valid ? [0.58, 1.0, 0.72, 0.72] : [1.0, 0.44, 0.46, 0.72];
    const tintFill: RGBA = ghost.valid ? [0.24, 0.94, 0.56, 0.20] : [0.96, 0.24, 0.30, 0.26];
    const tintBorder: RGBA = ghost.valid ? [0.40, 1.0, 0.66, 0.94] : [1.0, 0.44, 0.48, 0.96];

    const drawGhostStack = (tx: number, ty: number, prefabs: readonly PrefabDto[]) => {
      if (tx < minX || tx > maxX || ty < minY || ty > maxY) return;
      const ghostItems: DrawItem[] = [];
      for (let i = 0; i < prefabs.length; i++) {
        const p = prefabs[i];
        if (p.kind === "area") continue;
        const visual = this._atlas.resolveVisual(p);
        if (visual) {
          const sp = this._atlas.getSprite(visual);
          if (sp) {
            ghostItems.push({
              zOffset: 0,
              plane: visual.plane,
              layer: visual.layer,
              y: ty,
              stackIndex: i,
              x: tx,
              widthPx: sp.width,
              heightPx: sp.height,
              pixelOffX: visual.pixelX,
              pixelOffY: visual.pixelY,
              sprite: sp,
              matrix: visual.matrix,
              color: [
                visual.color[0] * tintSprite[0],
                visual.color[1] * tintSprite[1],
                visual.color[2] * tintSprite[2],
                visual.color[3] * tintSprite[3],
              ],
            });
            continue;
          }
        }
        const cat = classifyPrefabCategory(p);
        const lay = placeholderLayout(cat);
        const base = categoryPlaceholderRgba(cat, p.path);
        ghostItems.push({
          zOffset: 0,
          plane: visual?.plane ?? 0,
          layer: visual?.layer ?? defaultLayerForCategory(cat),
          y: ty,
          stackIndex: i,
          x: tx,
          widthPx: lay.w,
          heightPx: lay.h,
          pixelOffX: lay.ox,
          pixelOffY: lay.oy,
          color: [base[0] * tintSprite[0], base[1] * tintSprite[1], base[2] * tintSprite[2], 0.65],
        });
      }
      ghostItems.sort((a, b) => a.plane - b.plane || a.layer - b.layer || a.stackIndex - b.stackIndex);
      for (let i = 0; i < ghostItems.length; i++) {
        const it = ghostItems[i];
        if (it.sprite) {
          const sprite = it.matrix ? this.variant(it.sprite, it.matrix) : it.sprite;
          sink.sprite(it.x, it.y, it.widthPx, it.heightPx, it.pixelOffX, it.pixelOffY, sprite, it.color);
        } else {
          sink.solid(it.x, it.y, it.widthPx, it.heightPx, it.pixelOffX, it.pixelOffY, it.color);
        }
      }
    };

    if (ghost.block && ghost.block.width > 0 && ghost.block.height > 0) {
      const { width: bw, height: bh, tiles } = ghost.block;
      for (const anchor of ghost.points) {
        for (let row = 0; row < bh; row++) {
          for (let col = 0; col < bw; col++) {
            const stack = tiles[row * bw + col];
            const tx = anchor.x + col;
            const ty = anchor.y + row;
            if (tx < minX || tx > maxX || ty < minY || ty > maxY) continue;
            if (stack && stack.length > 0) {
              drawGhostStack(tx, ty, stack);
            }
            sink.solid(tx, ty, 32, 32, 0, 0, tintFill);
          }
        }
        strokeBox(anchor.x, anchor.y, bw, bh, borderT * 1.4, tintBorder);
      }
      return;
    }

    for (const pt of ghost.points) {
      if (pt.x < minX || pt.x > maxX || pt.y < minY || pt.y > maxY) continue;
      if (ghost.mode === "erase") {
        sink.solid(pt.x, pt.y, 32, 32, 0, 0, [0.95, 0.24, 0.34, 0.34]);
        // Crisp X mark inside tile
        for (let step = 0; step < 6; step++) {
          const p = 6 + step * 3.2;
          sink.solid(pt.x, pt.y, 4, 4, p, p, [1.0, 0.78, 0.74, 0.92]);
          sink.solid(pt.x, pt.y, 4, 4, 28 - p, p, [1.0, 0.78, 0.74, 0.92]);
        }
        strokeBox(pt.x, pt.y, 1, 1, borderT, [1.0, 0.45, 0.52, 0.95]);
        continue;
      }

      if (ghost.prefabs && ghost.prefabs.length > 0) {
        drawGhostStack(pt.x, pt.y, ghost.prefabs);
      }
      sink.solid(pt.x, pt.y, 32, 32, 0, 0, tintFill);
      strokeBox(pt.x, pt.y, 1, 1, borderT, tintBorder);
    }
  }

  private emitPlayerMarker(
    player: { x: number; y: number; dir: number },
    sink: {
      solid: (wx: number, wy: number, wPx: number, hPx: number, ox: number, oy: number, color: RGBA) => void;
    },
  ): void {
    const { x, y, dir } = player;
    // Outer dark diamond-like badge + bright cyan/gold core + directional nose
    sink.solid(x, y, 18, 18, 7, 7, [0.03, 0.09, 0.16, 0.92]);
    sink.solid(x, y, 12, 12, 10, 10, [0.24, 0.95, 0.88, 0.98]);
    sink.solid(x, y, 6, 6, 13, 13, [1.0, 0.90, 0.42, 1.0]);

    let dx = 0;
    let dy = 0;
    if (dir & 1) dy += 1; // NORTH
    if (dir & 2) dy -= 1; // SOUTH
    if (dir & 4) dx += 1; // EAST
    if (dir & 8) dx -= 1; // WEST
    if (dx === 0 && dy === 0) dy = -1;

    sink.solid(x, y, 8, 8, 12 + dx * 10, 12 + dy * 10, [0.03, 0.09, 0.16, 0.95]);
    sink.solid(x, y, 6, 6, 13 + dx * 10, 13 + dy * 10, [1.0, 0.86, 0.30, 1.0]);
  }

  renderMinimap(
    target: HTMLCanvasElement,
    source: MapRenderSource,
    camera: MapCamera,
    viewportW: number,
    viewportH: number,
    neutral = false,
  ): void {
    if (this.disposed || source.width <= 0 || source.height <= 0) return;
    const ctx = target.getContext("2d");
    if (!ctx) return;

    const tw = target.width || target.clientWidth || 180;
    const th = target.height || target.clientHeight || 180;
    if (target.width !== tw) target.width = tw;
    if (target.height !== th) target.height = th;

    // Rebuild cached 1px-per-tile bitmap only when map revision / dimensions / z change
    const needsRebuild =
      !this.minimapCache ||
      this.minimapCache.source !== source ||
      this.minimapCache.width !== source.width ||
      this.minimapCache.height !== source.height ||
      this.minimapCache.z !== source.z ||
      this.minimapCache.revision !== source.revision ||
      this.minimapCache.neutral !== neutral;

    const key = [tw, th, viewportW, viewportH, camera.x, camera.y, camera.zoom, source.player?.x, source.player?.y].join(":");
    if (!needsRebuild && this.lastMinimap?.target === target && this.lastMinimap.key === key) return;
    this.lastMinimap = { target, key };
    if (needsRebuild) {
      const doc = target.ownerDocument ?? this._canvas.ownerDocument;
      let cacheCanvas = this.minimapCache?.canvas;
      if (!cacheCanvas && doc && typeof doc.createElement === "function") {
        cacheCanvas = doc.createElement("canvas");
      }
      if (cacheCanvas) {
        cacheCanvas.width = source.width;
        cacheCanvas.height = source.height;
        const cctx = cacheCanvas.getContext("2d");
        if (cctx && typeof cctx.createImageData === "function") {
          const img = cctx.createImageData(source.width, source.height);
          const data = img.data;
          for (let y = 1; y <= source.height; y++) {
            const py = source.height - y;
            const rowOff = py * source.width;
            for (let x = 1; x <= source.width; x++) {
              const rgba = minimapTileRgba(source.getStack(x, y), neutral);
              const p = (rowOff + (x - 1)) * 4;
              data[p] = rgba[0];
              data[p + 1] = rgba[1];
              data[p + 2] = rgba[2];
              data[p + 3] = rgba[3];
            }
          }
          cctx.putImageData(img, 0, 0);
          this.minimapCache = {
            source,
            canvas: cacheCanvas,
            width: source.width,
            height: source.height,
            z: source.z,
            revision: source.revision,
            neutral,
          };
        }
      }
    }

    ctx.save();
    ctx.fillStyle = neutral ? "#0e0e0e" : "#050b14";
    ctx.fillRect(0, 0, tw, th);

    const scale = Math.min(tw / source.width, th / source.height);
    const mapW = source.width * scale;
    const mapH = source.height * scale;
    const ox = (tw - mapW) * 0.5;
    const oy = (th - mapH) * 0.5;

    ctx.imageSmoothingEnabled = false;
    if (this.minimapCache) {
      ctx.drawImage(this.minimapCache.canvas, ox, oy, mapW, mapH);
    } else {
      // Fallback for headless mock canvases without document.createElement
      for (let y = 1; y <= source.height; y++) {
        const py = source.height - y;
        for (let x = 1; x <= source.width; x++) {
          const rgba = minimapTileRgba(source.getStack(x, y), neutral);
          ctx.fillStyle = `rgb(${rgba[0]},${rgba[1]},${rgba[2]})`;
          ctx.fillRect(ox + (x - 1) * scale, oy + py * scale, Math.ceil(scale), Math.ceil(scale));
        }
      }
    }

    // Subtle map boundary frame
    ctx.strokeStyle = neutral ? "transparent" : "rgba(110, 199, 232, 0.35)";
    ctx.lineWidth = 1;
    ctx.strokeRect(ox + 0.5, oy + 0.5, mapW - 1, mapH - 1);

    // Optional player dot
    if (source.player) {
      const px = ox + (source.player.x - 0.5) * scale;
      const py = oy + (source.height - source.player.y + 0.5) * scale;
      ctx.fillStyle = "#ffe066";
      ctx.fillRect(px - 2, py - 2, 4, 4);
    }

    // Live camera viewport rectangle
    const zoom = Math.max(1, camera.zoom);
    const visTilesW = Math.max(1, viewportW / zoom);
    const visTilesH = Math.max(1, viewportH / zoom);
    const rx = ox + (camera.x - 0.5 - visTilesW * 0.5) * scale;
    const ry = oy + (source.height - camera.y + 0.5 - visTilesH * 0.5) * scale;
    const rw = visTilesW * scale;
    const rh = visTilesH * scale;

    ctx.fillStyle = neutral ? "transparent" : "rgba(92, 242, 255, 0.14)";
    ctx.fillRect(rx, ry, rw, rh);
    ctx.strokeStyle = neutral ? "#5c94ff" : "#5cf2ff";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(rx, ry, rw, rh);

    ctx.restore();
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;

    if (this.unsubscribeEvict) {
      this.unsubscribeEvict();
      this.unsubscribeEvict = undefined;
    }

    if (this.onContextLostBound && typeof this._canvas.removeEventListener === "function") {
      this._canvas.removeEventListener("webglcontextlost", this.onContextLostBound);
    }
    if (this.onContextRestoredBound && typeof this._canvas.removeEventListener === "function") {
      this._canvas.removeEventListener("webglcontextrestored", this.onContextRestoredBound);
    }

    const gl = this.gl;
    if (gl && !gl.isContextLost()) {
      for (const rec of this.textures.values()) {
        gl.deleteTexture(rec.tex);
      }
      if (this.whiteTex) gl.deleteTexture(this.whiteTex);
      if (this.quadVbo) gl.deleteBuffer(this.quadVbo);
      if (this.instanceVbo) gl.deleteBuffer(this.instanceVbo);
      if (this.vao) gl.deleteVertexArray(this.vao);
      if (this.program) gl.deleteProgram(this.program);
    }

    this.textures.clear();
    this.batchTextures.length = 0;
    this.drawList.length = 0;
    this.areaLabels.clear();
    this.minimapCache = null;
    this.lastMinimap = undefined;
    this.unwatch?.();
    this.sceneCache = undefined;
    this.variants.clear();
    this.lastTint = undefined;
    this.gl = null;
    this.ctx2d = null;
    this.program = null;
    this.vao = null;
    this.quadVbo = null;
    this.instanceVbo = null;
    this.whiteTex = null;
  }
}

interface OverlayDrawContext {
  source: MapRenderSource;
  opts: RenderOptions;
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
  tilePx: number;
  iconScale: number;
  dpr: number;
  backingW: number;
  backingH: number;
  areaGrid: Map<number, string> | null;
  areaCentroids: Map<string, { sx: number; sy: number; count: number }> | null;
}
