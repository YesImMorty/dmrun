import { spatialDamage, type SurfaceWrite } from './plane-damage.js';
import {
  expandSpriteBounds, finishSpriteBounds, isEmptyBounds, relayContentBounds, relayBoundsClip, scaledRelayContentBounds,
  type SurfaceBounds,
} from './gpu-sprite-bounds.js';
import { postFragmentGLSL, POST_SAMPLE_GLSL } from './ultra-glsl.js';
import { sharpScale, type MapSize } from './graphics-quality.js';
import { classifyGpuTier, type GpuInfo } from './gpu-info.js';
import {
  blurKernel, gaussianRatio, postEncoding, PostPass, ultraEntry, IDENTITY_COLOR, hardwareAdapter,
  displacementRegion, type GPUTextureRegion, packSpriteInstance, sameSpriteClip, spriteScissor, type GPUBackend,
  type GPUPlaneFilter, type GPUSprite, type GPUSurface,
} from './gpu-types.js';

/** A GPU surface records whether its RGB channels are premultiplied by alpha.
 * Every operation writes a different target; framebuffer feedback is invalid. */
export interface GLSurface extends GPUSurface {
  texture: WebGLTexture;
  framebuffer: WebGLFramebuffer | null;
  contentBounds?: SurfaceBounds;
}

export type GLSprite = GPUSprite;

const GL_INSTANCE_FLOATS = 20;
const GL_INSTANCE_BYTES = GL_INSTANCE_FLOATS * Float32Array.BYTES_PER_ELEMENT;
const RECORD_FLOATS = 20;
const RECORD_ROW_RECORDS = 64;
const RECORD_TEX_WIDTH = RECORD_ROW_RECORDS * 5;

type Uniform = WebGLUniformLocation | null;

// Auto mode can use Canvas without compiling the entire shader set on the CPU.
export class SoftwareWebGL extends Error {}

export class GLCompositor implements GPUBackend {
  readonly kind = 'webgl' as const;
  private readonly hardwareDevice: boolean;
  get deviceLost(): boolean { return this.gl.isContextLost(); }
  get hardware(): boolean { return this.hardwareDevice && !this.gl.isContextLost(); }
  readonly canvas: HTMLCanvasElement;
  readonly gpuInfo: GpuInfo;
  lastGpuMs?: number;
  private timer?: { TIME_ELAPSED_EXT: number; GPU_DISJOINT_EXT: number } | null;
  private timerQuery?: WebGLQuery;
  private timerActive = false;
  private lastTimerAt = -Infinity;
  private presentFences: { sync: WebGLSync; at: number }[] = [];
  private trackPresentations = false;
  private gl: WebGL2RenderingContext;
  private scratchPool: GLSurface[] = [];
  private smallScratchPool: GLSurface[] = [];
  private fogVisSurface?: GLSurface;
  private fogVisKey = '';
  private programs = new Map<number,{program:WebGLProgram; uniforms:Record<string,Uniform>}>();
  private useComposite: (kind:number) => void;
  private runs: { start:number; count:number; blend:number; clip:GPUSprite['clip'];
    textures:WebGLTexture[]; smoothing:boolean[] }[] = [];
  private damageBounds: [number,number,number,number] = [0,0,0,0];
  private readonly floatTargets: boolean;
  private qualityProgram: WebGLProgram;
  private ultraPrograms = new Map<number, { program: WebGLProgram; uniforms: Record<string, Uniform> }>();
  private postVertex: WebGLShader;
  private makeUltraProgram: (entry: string) => WebGLProgram;
  private qualityUniforms: Record<string, Uniform> = {};
  private linearSampler: WebGLSampler;
  private buffer: WebGLBuffer;
  private quadVao: WebGLVertexArrayObject;
  private spriteProgram: WebGLProgram;
  private spriteVao: WebGLVertexArrayObject;
  private fboChecked = false;
  private spriteBuffer: WebGLBuffer;
  private recordTexture: WebGLTexture;
  private recordRing: { texture: WebGLTexture; allocatedCap: number }[] = [];
  private recordRingIndex = 0;
  private recordCap = 256;
  private recordCount = 0;
  private recordUploadedRows = 0;
  private inFrame = false;
  private recordTexAllocated = false;
  private clipResetCount = -1;
  private records = new Float32Array(256 * RECORD_FLOATS);
  private matrixIds = new Map<readonly number[], number>();
  private boundSpriteBase = -1;
  private readonly textureSlots: number;
  private readonly samplerUnits: WebGLUniformLocation | null;
  private readonly samplerMaps: Int32Array[];
  private activeSlots = 0;
  private readonly batchTextures: WebGLTexture[] = [];
  private readonly batchSmooth: boolean[] = [];
  private readonly scissor: [number, number, number, number] = [0, 0, 0, 0];
  private spriteCap = 8192;
  private spriteOffset = 0;
  private spriteVertices = new Float32Array(8192 * GL_INSTANCE_FLOATS);
  private uniforms: Record<string, Uniform> = {};
  private readonly tmpMat4 = new Float32Array(16);
  private readonly tmpVec4 = new Float32Array(4);

  constructor({ preserveDrawingBuffer = false, skipSoftware = false }: {
    preserveDrawingBuffer?: boolean; skipSoftware?: boolean;
  } = {}) {
    this.canvas = document.createElement('canvas');
    const attributes: WebGLContextAttributes = {
      alpha: false, antialias: false, depth: false, stencil: false,
      premultipliedAlpha: true, preserveDrawingBuffer,
    };
    const preferred: WebGLContextAttributes = { ...attributes, powerPreference: 'high-performance', desynchronized: false };
    let gl = this.canvas.getContext('webgl2', preferred);
    if (!gl) gl = this.canvas.getContext('webgl2', attributes);
    if (!gl) throw new Error('WebGL2 unavailable');
    this.gl = gl;
    this.floatTargets = !!gl.getExtension('EXT_color_buffer_float');
    const info = gl.getExtension('WEBGL_debug_renderer_info');
    const renderer = (info && gl.getParameter(info.UNMASKED_RENDERER_WEBGL)) || gl.getParameter(gl.RENDERER) || '';
    this.gpuInfo = { backend: this.kind, renderer, tier: classifyGpuTier(renderer) };
    if (skipSoftware && this.gpuInfo.tier === 'software') {
      gl.getExtension('WEBGL_lose_context')?.loseContext();
      throw new SoftwareWebGL('WebGL2 is running in software');
    }
    // Non-software redacted adapters (e.g. Brave / WebKit privacy masking) remain hardware-capable.
    this.hardwareDevice = hardwareAdapter(renderer) !== false;
    const compile = (type: number, source: string) => {
      const shader = gl.createShader(type);
      if (!shader) throw new Error('Cannot allocate shader');
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader) ?? 'Shader compilation failed');
      return shader;
    };
    const vertex = compile(gl.VERTEX_SHADER, `#version 300 es
      in vec2 position;
      out vec2 uv;
      void main() { uv = (position + 1.0) * 0.5; gl_Position = vec4(position, 0.0, 1.0); }
    `);
    const header = `#version 300 es
      precision highp float;
      precision highp sampler2D;
      precision highp int;
      in vec2 uv;
      uniform sampler2D src;
      uniform sampler2D dst;
      uniform int operation;
      uniform int mode;
      uniform mat4 matrix;
      uniform vec4 offset;
      uniform vec4 maskBounds;
      uniform vec4 sourceBounds;
      uniform int preserveTransparent;
      uniform int space;
      uniform int flags;
      uniform int isPlane;
      uniform vec4 effectColor;
      uniform vec4 filterParams0;
      uniform vec4 filterParams1;
      uniform int radius;
      uniform float gaussianRatio;
      uniform float totalWeight;
      uniform vec2 shadowOffset;
      uniform bool srcPremultiplied;
      uniform bool dstPremultiplied;
      out vec4 result;

      vec4 unprem(vec4 c, bool p) {
        if (!p) return c;
        return vec4(c.a > 0.0 ? floor(clamp(c.rgb / c.a, 0.0, 1.0) * 255.0 + 0.5) / 255.0 : vec3(0.0), c.a);
      }

`;
    const programs = [
      `      vec3 hueToRgb(float hNorm) {
        float h = (hNorm - floor(hNorm)) * 6.0;
        return vec3(
          clamp(abs(h - 3.0) - 1.0, 0.0, 1.0),
          clamp(2.0 - abs(h - 2.0), 0.0, 1.0),
          clamp(2.0 - abs(h - 4.0), 0.0, 1.0)
        );
      }

      vec3 rgbToSpace(vec3 rgb, int sp) {
        float mx = max(rgb.r, max(rgb.g, rgb.b));
        float mn = min(rgb.r, min(rgb.g, rgb.b));
        float ch = mx - mn;
        float h = 0.0;
        if (ch > 1e-6) {
          if (mx == rgb.r) {
            float seg = mod((rgb.g - rgb.b) / ch, 6.0);
            if (seg < 0.0) seg += 6.0;
            h = seg / 6.0;
          } else if (mx == rgb.g) {
            h = ((rgb.b - rgb.r) / ch + 2.0) / 6.0;
          } else {
            h = ((rgb.r - rgb.g) / ch + 4.0) / 6.0;
          }
        }
        if (sp == 1) return vec3(h, mx > 1e-6 ? ch / mx : 0.0, mx);
        if (sp == 2) {
          float l = 0.5 * (mx + mn);
          float d = 1.0 - abs(2.0 * l - 1.0);
          return vec3(h, (ch > 1e-6 && d > 1e-6) ? ch / d : 0.0, l);
        }
        vec3 luma = vec3(0.299, 0.587, 0.114);
        vec3 pure = hueToRgb(h);
        float y = dot(rgb, luma);
        float py = dot(pure, luma);
        float c = 0.0;
        if (ch > 1e-6) {
          if (y < py && py > 1e-6) c = y > 1e-6 ? ch * py / y : 0.0;
          else if (1.0 - y > 1e-6 && 1.0 - py > 1e-6) c = ch * (1.0 - py) / (1.0 - y);
        }
        return vec3(h, c, y);
      }

      vec3 spaceToRgb(vec3 hsv, int sp) {
        float h = hsv.x - floor(hsv.x);
        float s = clamp(hsv.y, 0.0, 1.0);
        float v = clamp(hsv.z, 0.0, 1.0);
        vec3 hue = hueToRgb(h);
        if (sp == 1) return ((hue - 1.0) * s + 1.0) * v;
        if (sp == 2) {
          float c = (1.0 - abs(2.0 * v - 1.0)) * s;
          return (hue - 0.5) * c + v;
        }
        vec3 luma = vec3(0.299, 0.587, 0.114);
        float py = dot(hue, luma);
        float c = s;
        if (v < py && py > 1e-6) c = s * v / py;
        else if (1.0 - py > 1e-6) c = s * (1.0 - v) / (1.0 - py);
        return (hue - py) * c + v;
      }

      void main() {
        if (operation == 0) {
          vec4 s = unprem(texture(src, sourceBounds.xy + uv * sourceBounds.zw), srcPremultiplied);
          if (space == 0) {
            result = clamp(matrix * s + offset, 0.0, 1.0);
          } else {
            vec4 cv = vec4(rgbToSpace(s.rgb, space), s.a);
            vec4 res = matrix * cv + offset;
            result = vec4(clamp(spaceToRgb(res.rgb, space), 0.0, 1.0), clamp(res.a, 0.0, 1.0));
          }
        } else if (operation == 1) {
          vec4 s = unprem(texture(src, uv), srcPremultiplied);
          vec4 d = unprem(texture(dst, uv), dstPremultiplied);
          float sa = s.a * filterParams0.x;
          float a;
          vec3 p;
          if (mode == 2) {
            a = min(1.0, sa + d.a);
            p = min(vec3(1.0), s.rgb * sa + d.rgb * d.a);
          } else if (mode == 3) {
            a = d.a;
            p = max(vec3(0.0), d.rgb * d.a - s.rgb * sa);
          } else if (mode == 4) {
            a = d.a;
            p = d.rgb * d.a * (vec3(1.0 - sa) + s.rgb * sa);
          } else if (mode == 5) {
            a = d.a;
            p = d.a * (s.rgb * sa + d.rgb * (1.0 - sa));
          } else {
            a = sa + d.a * (1.0 - sa);
            p = s.rgb * sa + d.rgb * d.a * (1.0 - sa);
          }
          result = vec4(a > 0.0 ? clamp(p / a, 0.0, 1.0) : vec3(0.0), a);
        } else if (operation == 2) {
          vec4 d = unprem(texture(dst, uv), dstPremultiplied);
          vec2 m = (uv - maskBounds.xy) / maskBounds.zw;
          bool inside = m.x >= 0.0 && m.y >= 0.0 && m.x <= 1.0 && m.y <= 1.0;
          vec4 ms = inside ? unprem(texture(src, m), srcPremultiplied) : vec4(0.0);
          float a = ms.a;
          if ((flags & 1) != 0 || mode == 1) a = 1.0 - a;
          result = vec4((flags & 2) != 0 ? ms.rgb : d.rgb, d.a * a);
        } else if (operation == 3) {
          vec4 s = texture(src, uv);
          result = vec4(s.a > 0.0 ? s.rgb / s.a : vec3(0.0), s.a);
        } else if (operation == 7) {
          vec4 s = texture(src, uv);
          result = srcPremultiplied ? s : vec4(s.rgb * s.a, s.a);
        }
        if (result.a < (0.5 / 255.0) && preserveTransparent == 0) result = vec4(0.0);
      }`,
      `      vec4 sampleBilinearTexel(sampler2D tex, vec2 fc, ivec2 lo, ivec2 hi, bool premul) {
        ivec2 p0 = ivec2(floor(fc));
        vec2 f = fc - vec2(p0);
        vec4 c00 = unprem(texelFetch(tex, clamp(p0, lo, hi), 0), premul);
        vec4 c10 = unprem(texelFetch(tex, clamp(p0 + ivec2(1, 0), lo, hi), 0), premul);
        vec4 c01 = unprem(texelFetch(tex, clamp(p0 + ivec2(0, 1), lo, hi), 0), premul);
        vec4 c11 = unprem(texelFetch(tex, clamp(p0 + ivec2(1, 1), lo, hi), 0), premul);
        vec4 pm00 = vec4(c00.rgb * c00.a, c00.a);
        vec4 pm10 = vec4(c10.rgb * c10.a, c10.a);
        vec4 pm01 = vec4(c01.rgb * c01.a, c01.a);
        vec4 pm11 = vec4(c11.rgb * c11.a, c11.a);
        vec4 pm = mix(mix(pm00, pm10, f.x), mix(pm01, pm11, f.x), f.y);
        return vec4(pm.a > 0.0 ? pm.rgb / pm.a : vec3(0.0), pm.a);
      }

      vec4 sampleBilinearUnprem(sampler2D tex, vec2 coord, ivec2 dims, bool premul) {
        return sampleBilinearTexel(tex, coord * vec2(dims) - 0.5, ivec2(0), dims - 1, premul);
      }

      float hash12(vec2 p) {
        vec3 p3 = fract(vec3(p.xyx) * 0.1031);
        p3 += dot(p3, p3.yzx + 33.33);
        return fract((p3.x + p3.y) * p3.z);
      }

      vec4 blurTexel(ivec2 p, ivec2 dims) {
        if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, dims))) return vec4(0);
        vec4 c = unprem(texelFetch(src, p, 0), srcPremultiplied);
        return vec4(c.rgb * c.a, c.a);
      }
      vec4 blurPair(ivec2 a, ivec2 b, ivec2 dims, float wa, float wb) {
        if (any(lessThan(a, ivec2(0))) || any(greaterThanEqual(a, dims)) ||
            any(lessThan(b, ivec2(0))) || any(greaterThanEqual(b, dims))) {
          vec4 ca = any(lessThan(a, ivec2(0))) || any(greaterThanEqual(a, dims)) ? vec4(0.0) : texelFetch(src, a, 0);
          vec4 cb = any(lessThan(b, ivec2(0))) || any(greaterThanEqual(b, dims)) ? vec4(0.0) : texelFetch(src, b, 0);
          return ca * wa + cb * wb;
        }
        float weight = wa + wb;
        vec2 point = mix(vec2(a), vec2(b), wb / weight) + 0.5;
        return textureLod(src, point / vec2(dims), 0.0) * weight;
      }
      float alphaTexel(ivec2 p, ivec2 dims) {
        if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, dims))) return 0.0;
        return texelFetch(src, p, 0).a;
      }
      float shadowTap(ivec2 p, ivec2 dims, vec2 f) {
        float a = alphaTexel(p, dims);
        if (operation == 5 || flags != 0) return a;
        return mix(mix(a, alphaTexel(p + ivec2(1,0), dims), f.x),
          mix(alphaTexel(p + ivec2(0,1), dims), alphaTexel(p + ivec2(1,1), dims), f.x), f.y);
      }
      float shadowPair(ivec2 a, ivec2 b, ivec2 dims, float wa, float wb) {
        // Two neighboring alpha taps equal one linearly sampled tap. Keep
        // zero padding at image edges, where hardware clamp would extend them.
        if (any(lessThan(a, ivec2(0))) || any(greaterThanEqual(a, dims)) ||
            any(lessThan(b, ivec2(0))) || any(greaterThanEqual(b, dims))) {
          return alphaTexel(a, dims) * wa + alphaTexel(b, dims) * wb;
        }
        float weight = wa + wb;
        vec2 point = mix(vec2(a), vec2(b), wb / weight) + 0.5;
        return textureLod(src, point / vec2(dims), 0.0).a * weight;
      }
      void main() {
        if (operation == 4) {
          ivec2 pos = ivec2(gl_FragCoord.xy), dimensions = textureSize(src, 0);
          float remaining = 1.0;
          float maxA = 0.0;
          if (mode == 2) {
            // Store horizontal coverage (1 - remaining) losslessly in an RGBA8 scratch texel
            // so transparent pixels encode 0x00000000 (RGBA 0,0,0,0) instead of translucent blue.
            for (int x = -radius; x <= radius; x++) {
              int px = pos.x + x;
              if (px < 0 || px >= dimensions.x) continue;
              float a = texelFetch(src, ivec2(px, pos.y), 0).a;
              remaining *= (flags & 1) != 0 ? float(a <= 0.002) : 1.0 - a;
            }
            uint bits = floatBitsToUint(1.0 - remaining);
            result = vec4(uvec4(bits, bits >> 8, bits >> 16, bits >> 24) & 255u) / 255.0;
            return;
          } else if (mode == 3) {
            for (int y = -radius; y <= radius; y++) {
              int py = pos.y + y;
              if (py < 0 || py >= dimensions.y) continue;
              uvec4 bytes = uvec4(round(texelFetch(dst, ivec2(pos.x, py), 0) * 255.0));
              remaining *= 1.0 - uintBitsToFloat(bytes.x | (bytes.y << 8) | (bytes.z << 16) | (bytes.w << 24));
            }
            maxA = 1.0 - remaining;
          } else for (int y = -radius; y <= radius; y++) for (int x = -radius; x <= radius; x++) {
            if (mode == 0 && x*x + y*y > radius*radius) continue;
            ivec2 p = pos + ivec2(-x,y);
            if (p.x >= 0 && p.y >= 0 && p.x < dimensions.x && p.y < dimensions.y) {
              float pa = texelFetch(src, p, 0).a;
              maxA = max(maxA, pa);
              remaining *= 1.0 - pa;
            }
          }
          float coverage = (flags & 1) != 0 ? (maxA > 0.002 ? 1.0 : 0.0) : (1.0 - remaining);
          float outlineAlpha = effectColor.a * coverage;
          vec4 s = unprem(texture(src, uv), srcPremultiplied);
          float a = s.a + outlineAlpha * (1.0 - s.a);
          vec3 premultiplied = s.rgb * s.a + effectColor.rgb * outlineAlpha * (1.0 - s.a);
          result = vec4(a > 0.0 ? premultiplied / a : vec3(0.0), a);
        } else if (operation == 8) {
          // Bloom extract + circular offset grow (mode == 1 outputs premultiplied RGBA;
          // mode == 2 downsamples 2x2 full-res into half-res premultiplied RGBA without dropping 1px highlights)
          ivec2 pos = ivec2(gl_FragCoord.xy), dims = textureSize(src, 0);
          vec4 best = vec4(0.0);
          if (mode == 2) {
            ivec2 base = pos * 2;
            int r2 = radius * radius;
            for (int dy = -radius; dy <= radius + 1; dy++) {
              int ey = dy < 0 ? dy : max(0, dy - 1);
              int py = base.y + dy;
              if (py < 0 || py >= dims.y) continue;
              for (int dx = -radius; dx <= radius + 1; dx++) {
                int ex = dx < 0 ? dx : max(0, dx - 1);
                if (ex * ex + ey * ey > r2) continue;
                int px = base.x + dx;
                if (px < 0 || px >= dims.x) continue;
                vec4 c = unprem(texelFetch(src, ivec2(px, py), 0), srcPremultiplied);
                if (any(greaterThan(floor(c.rgb * 255.0 + 0.5), filterParams0.rgb))) best = max(best, c);
              }
            }
            result = vec4(best.rgb * best.a, best.a);
          } else {
            for (int dy = -radius; dy <= radius; dy++) for (int dx = -radius; dx <= radius; dx++) {
              if (dx*dx + dy*dy > radius*radius) continue;
              ivec2 p = pos + ivec2(dx, dy);
              if (p.x >= 0 && p.y >= 0 && p.x < dims.x && p.y < dims.y) {
                vec4 c = unprem(texelFetch(src, p, 0), srcPremultiplied);
                if (any(greaterThan(floor(c.rgb * 255.0 + 0.5), filterParams0.rgb))) best = max(best, c);
              }
            }
            result = mode == 1 ? vec4(best.rgb * best.a, best.a) : best;
          }
        } else if (operation == 9) {
          // Separable premultiplied RGBA Gaussian blur (mode 0 = H, mode 1 = V)
          // flags & 1: premultiplied input with linear sampler bound (paired taps)
          // flags & 2: output premultiplied RGBA
          ivec2 pos = ivec2(gl_FragCoord.xy), dims = textureSize(src, 0);
          bool fastPair = (flags & 1) != 0;
          vec4 acc = fastPair ? texelFetch(src, pos, 0) : blurTexel(pos, dims);
          float ratio = gaussianRatio, stepRatio = ratio * ratio, weight = 1.0;
          ivec2 axis = mode == 0 ? ivec2(1,0) : ivec2(0,1);
          int i = 1;
          if (fastPair) {
            for (; i < radius; i += 2) {
              float wa = weight * ratio;
              ratio *= stepRatio;
              weight = wa * ratio;
              ratio *= stepRatio;
              ivec2 a = axis * i, b = a + axis;
              acc += blurPair(pos + a, pos + b, dims, wa, weight);
              acc += blurPair(pos - a, pos - b, dims, wa, weight);
            }
          }
          for (; i <= radius; i++) {
            weight *= ratio;
            ratio *= stepRatio;
            ivec2 delta = axis * i;
            if (fastPair) {
              vec4 cp = any(lessThan(pos + delta, ivec2(0))) || any(greaterThanEqual(pos + delta, dims)) ? vec4(0.0) : texelFetch(src, pos + delta, 0);
              vec4 cm = any(lessThan(pos - delta, ivec2(0))) || any(greaterThanEqual(pos - delta, dims)) ? vec4(0.0) : texelFetch(src, pos - delta, 0);
              acc += weight * (cp + cm);
            } else {
              acc += weight * (blurTexel(pos + delta, dims) + blurTexel(pos - delta, dims));
            }
          }
          acc /= totalWeight;
          result = (flags & 2) != 0 ? acc : vec4(acc.a > 0.0 ? acc.rgb / acc.a : vec3(0.0), acc.a);
        } else if (operation == 10) {
          // Bloom additive composite over destination (unpremultiplied straight RGBA)
          vec4 s = unprem(texture(src, uv), srcPremultiplied);
          vec4 d = mode == 1 ? vec4(0) : unprem(texture(dst, uv), dstPremultiplied);
          float ga = filterParams0.a;
          float outA = min(1.0, d.a + s.a * ga);
          vec3 outP = min(vec3(1.0), d.rgb * d.a + s.rgb * s.a * ga);
          result = vec4(outA > 0.0 ? outP / outA : vec3(0.0), outA);
        } else if (operation == 11) {
          if (mode == 1) {
            // Linear 2x2 alpha downsample for half-res large-plane drop shadows.
            result = vec4(0.0, 0.0, 0.0, textureLod(src, uv, 0.0).a);
          } else {
            // Shadow circular alpha dilation prepass
            ivec2 pos = ivec2(gl_FragCoord.xy), dims = textureSize(src, 0);
            float a = texelFetch(src, pos, 0).a;
            if (a < 1.0) {
              int r2 = radius * radius;
              for (int dy = -radius; dy <= radius; dy++) {
                int py = pos.y + dy;
                if (py < 0 || py >= dims.y) continue;
                int dy2 = dy * dy;
                for (int dx = -radius; dx <= radius; dx++) {
                  if (dx * dx + dy2 > r2) continue;
                  int px = pos.x + dx;
                  if (px >= 0 && px < dims.x) {
                    a = max(a, texelFetch(src, ivec2(px, py), 0).a);
                    if (a >= 1.0) break;
                  }
                }
                if (a >= 1.0) break;
              }
            }
            result = vec4(0.0, 0.0, 0.0, a);
          }
        } else if (operation == 12) {
          // Wave distortion filter
          ivec2 dims = textureSize(src, 0);
          vec2 fdims = vec2(dims);
          vec2 vecP = filterParams0.xy;
          float size = filterParams0.z, phase = filterParams0.w;
          float len2 = dot(vecP, vecP);
          vec2 disp = vec2(0.0);
          if (len2 > 1e-6) {
            vec2 pos = uv * fdims - fdims * 0.5;
            float dist = dot(pos, vecP) / len2;
            float shift = size * sin(6.2831853 * (dist - phase));
            vec2 dir = ((flags & 1) != 0) ? vec2(-vecP.y, vecP.x) / sqrt(len2) : vecP / sqrt(len2);
            disp = dir * shift;
          }
          vec2 uv2 = uv - disp / fdims;
          bool bounded = (flags & 2) != 0;
          bool oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
          result = (!bounded && oob) ? vec4(0.0) : sampleBilinearUnprem(src, clamp(uv2, 0.0, 1.0), dims, srcPremultiplied);
        } else if (operation == 13) {
          // Ripple distortion filter
          ivec2 dims = textureSize(src, 0);
          vec2 fdims = vec2(dims);
          vec2 center = fdims * 0.5 + filterParams0.xy;
          vec2 pos = uv * fdims - center;
          float dlen = length(pos);
          vec2 disp = vec2(0.0);
          if (dlen > 1e-4) {
            float rp = (filterParams1.x - dlen) / max(1e-4, filterParams0.w);
            float amp = filterParams0.z * sin(6.2831853 * rp) / (2.5 * filterParams1.y * rp * rp + 1.0);
            disp = (pos / dlen) * amp;
          }
          vec2 uv2 = uv - disp / fdims;
          bool bounded = (flags & 2) != 0;
          bool oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
          result = (!bounded && oob) ? vec4(0.0) : sampleBilinearUnprem(src, clamp(uv2, 0.0, 1.0), dims, srcPremultiplied);
        } else if (operation == 14) {
          // Rays filter
          ivec2 dims = textureSize(src, 0);
          vec2 fdims = vec2(dims);
          vec2 pos = uv * fdims - (fdims * 0.5 + filterParams0.xy);
          float dist = length(pos);
          float ang = (atan(pos.y, pos.x) / 6.2831853 + 0.5) * max(1.0, filterParams1.x);
          float seg0 = floor(ang), frac = ang - seg0;
          float seed = floor(filterParams0.w), t = filterParams0.w - seed;
          float s0 = mix(hash12(vec2(seg0, seed)), hash12(vec2(seg0, seed + 1.0)), t);
          float s1 = mix(hash12(vec2(seg0 + 1.0, seed)), hash12(vec2(seg0 + 1.0, seed + 1.0)), t);
          float thresh = clamp(filterParams1.y, 0.0, 0.9999);
          float strength = max(0.0, (mix(s0, s1, smoothstep(0.0, 1.0, frac)) - thresh) / (1.0 - thresh));
          float maxLen = max(1.0, filterParams0.z) * mix(1.0, strength, filterParams1.z);
          float rayA = clamp(1.0 - dist / max(1.0, maxLen), 0.0, 1.0) * strength * effectColor.a;
          vec3 rayPremul = effectColor.rgb * rayA;
          int drawMode = ((flags & 3) == 3) ? (isPlane != 0 ? 1 : 2) : (flags & 3);
          if (drawMode == 0) result = vec4(effectColor.rgb, rayA);
          else if (drawMode == 2) {
            vec4 s = unprem(texture(src, uv), srcPremultiplied);
            float a = s.a + rayA * (1.0 - s.a);
            vec3 p = s.rgb * s.a + rayPremul * (1.0 - s.a);
            result = vec4(a > 0.0 ? p / a : vec3(0.0), a);
          } else {
            vec4 s = unprem(texture(src, uv), srcPremultiplied);
            float a = rayA + s.a * (1.0 - rayA);
            vec3 p = rayPremul + s.rgb * s.a * (1.0 - rayA);
            result = vec4(a > 0.0 ? p / a : vec3(0.0), a);
          }
        } else if (operation >= 15 && operation <= 17) {
          ivec2 dims = textureSize(src, 0);
          vec2 fdims = vec2(dims);
          vec2 center = fdims * 0.5 + filterParams0.xy;
          vec2 pos = uv * fdims - center;
          vec4 acc = vec4(0.0);
          for (int i = 0; i < 16; i++) {
            float t = (float(i) / 15.0) - 0.5;
            vec2 su = uv;
            if (operation == 15) {
              float ang = t * radians(filterParams0.z);
              float cs = cos(ang), sn = sin(ang);
              su = (vec2(pos.x * cs - pos.y * sn, pos.x * sn + pos.y * cs) + center) / fdims;
            } else if (operation == 16) {
              su = (pos * (1.0 + t * (filterParams0.z / max(1.0, min(fdims.x, fdims.y)))) + center) / fdims;
            } else {
              su = uv + (t * filterParams0.xy) / fdims;
            }
            if (su.x >= 0.0 && su.y >= 0.0 && su.x <= 1.0 && su.y <= 1.0) {
              vec4 sc = sampleBilinearUnprem(src, su, dims, srcPremultiplied);
              acc += vec4(sc.rgb * sc.a, sc.a);
            }
          }
          acc /= 16.0;
          result = vec4(acc.a > 0.0 ? acc.rgb / acc.a : vec3(0.0), acc.a);
        } else if (operation == 18) {
          vec2 local = gl_FragCoord.xy - maskBounds.xy;
          vec2 pull = vec2(0.0);
          // Canvas includes the top/left edges of its image rectangle.
          if (local.x >= 0.0 && local.x < maskBounds.z && local.y > 0.0 && local.y <= maskBounds.w) {
            ivec2 first = ivec2(filterParams1.xy);
            ivec2 last = first + ivec2(maskBounds.zw) - 1;
            vec4 ms = sampleBilinearTexel(src, filterParams1.xy + local - 0.5, first, last, srcPremultiplied);
            float scale = (255.0 / 128.0) * filterParams0.x * ms.a;
            pull = vec2((ms.r - (128.0 / 255.0)) * scale, -(ms.g - (128.0 / 255.0)) * scale);
          }
          ivec2 ddims = textureSize(dst, 0);
          vec2 uv2 = uv + pull / vec2(ddims);
          bool oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
          vec4 disp = oob ? vec4(0.0) : sampleBilinearUnprem(dst, clamp(uv2, 0.0, 1.0), ddims, dstPremultiplied);
          if ((flags & 1) != 0) {
            vec4 d = unprem(texture(dst, uv), dstPremultiplied);
            float a = disp.a + d.a * (1.0 - disp.a);
            vec3 p = disp.rgb * disp.a + d.rgb * d.a * (1.0 - disp.a);
            result = vec4(a > 0.0 ? p / a : vec3(0.0), a);
          } else {
            result = disp;
          }
        } else if (operation == 6 && mode == 2) {
          // Composite linearly upsampled half-res shadow field under crisp full-res source.
          vec4 d = (flags & 1) != 0 ? vec4(0.0) : unprem(texture(dst, uv), dstPremultiplied);
          float shadowAlpha = textureLod(src, uv, 0.0).a;
          float a = d.a + shadowAlpha * (1.0 - d.a);
          vec3 premultiplied = d.rgb * d.a + effectColor.rgb * shadowAlpha * (1.0 - d.a);
          result = vec4(a > 0.0 ? premultiplied / a : vec3(0.0), a);
        } else {
          ivec2 dimensions = textureSize(src, 0);
          vec2 basePos = gl_FragCoord.xy - (operation == 6 ? shadowOffset : vec2(0.0)) - 0.5;
          ivec2 p0 = ivec2(floor(basePos));
          vec2 f = operation == 6 ? basePos - vec2(p0) : vec2(0.0);
          float sum = shadowTap(p0, dimensions, f), weightSum = 1.0;
          float ratio = gaussianRatio;
          float stepRatio = ratio * ratio, weight = 1.0;
          ivec2 axis = operation == 5 ? ivec2(1,0) : ivec2(0,1);
          int i = 1;
          if (flags != 0) {
            for (; i < radius; i += 2) {
              float wa = weight * ratio;
              ratio *= stepRatio;
              weight = wa * ratio;
              ratio *= stepRatio;
              ivec2 a = axis * i, b = a + axis;
              sum += shadowPair(p0 + a, p0 + b, dimensions, wa, weight);
              sum += shadowPair(p0 - a, p0 - b, dimensions, wa, weight);
              weightSum += 2.0 * (wa + weight);
            }
          }
          for (; i <= radius; i++) {
            weight *= ratio;
            ratio *= stepRatio;
            ivec2 delta = axis * i;
            sum += weight * (shadowTap(p0 + delta, dimensions, f) + shadowTap(p0 - delta, dimensions, f));
            weightSum += 2.0 * weight;
          }
          float blurred = sum / max(1e-6, weightSum);
          if (operation == 5) result = vec4(0.0, 0.0, 0.0, blurred);
          else {
            vec4 d = mode == 1 ? vec4(0) : unprem(texture(dst, uv), dstPremultiplied);
            float shadowAlpha = blurred * effectColor.a;
            float a = d.a + shadowAlpha * (1.0 - d.a);
            vec3 premultiplied = d.rgb * d.a + effectColor.rgb * shadowAlpha * (1.0 - d.a);
            result = vec4(a > 0.0 ? premultiplied / a : vec3(0.0), a);
          }
        }

        if (result.a < (0.5 / 255.0) && preserveTransparent == 0) result = vec4(0.0);
      }`,
      `      float traceFogRay(vec2 eyeCenter, vec2 dest, ivec2 fogDims, bool turfOnly, bool softMovable) {
        vec2 boxMin = vec2(0.001);
        vec2 boxMax = vec2(fogDims) - vec2(0.001);
        vec2 orig = clamp(eyeCenter, boxMin, boxMax);
        vec2 seg = dest - orig;
        float tx = abs(seg.x) > 1e-5 ? (seg.x > 0.0 ? (boxMax.x - orig.x) / seg.x : (boxMin.x - orig.x) / seg.x) : 1.0;
        float ty = abs(seg.y) > 1e-5 ? (seg.y > 0.0 ? (boxMax.y - orig.y) / seg.y : (boxMin.y - orig.y) / seg.y) : 1.0;
        float tExit = clamp(min(1.0, min(tx, ty)), 0.0, 1.0);
        vec2 clippedDest = clamp(orig + seg * tExit, boxMin, boxMax);
        ivec2 stopCell = clamp(ivec2(floor(clippedDest)), ivec2(0), fogDims - ivec2(1));
        ivec2 c = ivec2(floor(orig));
        vec2 d = clippedDest - orig;
        ivec2 stepDir = ivec2(d.x >= 0.0 ? 1 : -1, d.y >= 0.0 ? 1 : -1);
        vec2 invD = vec2(abs(d.x) > 1e-5 ? 1.0 / d.x : 1e6, abs(d.y) > 1e-5 ? 1.0 / d.y : 1e6);
        vec2 tDelta = abs(invD);
        vec2 nextEdge = vec2(d.x >= 0.0 ? float(c.x + 1) : float(c.x), d.y >= 0.0 ? float(c.y + 1) : float(c.y));
        vec2 tMax = vec2(
          abs(d.x) > 1e-5 ? abs((nextEdge.x - orig.x) * invD.x) : 1e6,
          abs(d.y) > 1e-5 ? abs((nextEdge.y - orig.y) * invD.y) : 1e6
        );
        int movableState = 0;
        float movableExitT = 0.0;
        for (int s = 0; s < 64; s++) {
          if (c.x == stopCell.x && c.y == stopCell.y) break;
          if (c.x < 0 || c.y < 0 || c.x >= fogDims.x || c.y >= fogDims.y) break;
          if (s > 0) {
            vec4 cell = texelFetch(dst, c, 0);
            if (cell.g > 0.5) {
              return 0.0;
            }
            if (!turfOnly) {
              if (cell.r > 0.5) {
                if (!softMovable) {
                  return 0.0;
                }
                if (movableState < 2) {
                  movableState = 1;
                  movableExitT = min(1.0, min(tMax.x, tMax.y));
                }
              } else if (movableState == 1) {
                movableState = 2;
              }
            }
          }
          if (tMax.x >= 1.0 && tMax.y >= 1.0) break;
          if (tMax.x < tMax.y) { tMax.x += tDelta.x; c.x += stepDir.x; }
          else { tMax.y += tDelta.y; c.y += stepDir.y; }
        }
        if (movableState > 0) {
          vec2 hitPos = orig + d * movableExitT;
          float distBehind = length(dest - hitPos);
          return 1.0 - smoothstep(0.0, 0.95, distBehind);
        }
        return 1.0;
      }
      vec2 eyeApertureOrigin(vec2 eyeCenter, ivec2 eyeCell, ivec2 fogDims, vec2 offset, bool turfOnly) {
        vec2 boxMin = vec2(0.001);
        vec2 boxMax = vec2(fogDims) - vec2(0.001);
        vec2 p = clamp(eyeCenter + offset, boxMin, boxMax);
        ivec2 c = clamp(ivec2(floor(p)), ivec2(0), fogDims - ivec2(1));
        vec2 cellMin = min(eyeCenter, vec2(eyeCell) + vec2(0.02));
        vec2 cellMax = max(eyeCenter, vec2(eyeCell) + vec2(0.98));
        bool blockX = false;
        bool blockY = false;
        if (c.x != eyeCell.x) {
          vec4 cxData = texelFetch(dst, ivec2(c.x, eyeCell.y), 0);
          if ((turfOnly ? cxData.g : cxData.r) > 0.5) {
            p.x = clamp(p.x, cellMin.x, cellMax.x);
            blockX = true;
          }
        }
        if (c.y != eyeCell.y) {
          vec4 cyData = texelFetch(dst, ivec2(eyeCell.x, c.y), 0);
          if ((turfOnly ? cyData.g : cyData.r) > 0.5) {
            p.y = clamp(p.y, cellMin.y, cellMax.y);
            blockY = true;
          }
        }
        ivec2 c2 = clamp(ivec2(floor(p)), ivec2(0), fogDims - ivec2(1));
        if (c2.x != eyeCell.x || c2.y != eyeCell.y) {
          vec4 cData = texelFetch(dst, c2, 0);
          if ((turfOnly ? cData.g : cData.r) > 0.5) {
            p = (!blockX && !blockY) ? clamp(p, cellMin, cellMax) : eyeCenter;
          }
        }
        return p;
      }
      // Exact CDF of C1 parabolic bell kernel W(u) = 0.75 * (1 - u^2) on u in [-1, +1].
      float fogBellCdf(float u) {
        float t = clamp(0.5 * u + 0.5, 0.0, 1.0);
        return t * t * (3.0 - 2.0 * t);
      }
      float fogIntegrateSpan(vec2 eyeCenter, ivec2 eyeCell, vec2 dest, ivec2 fogDims, vec2 perp, bool turfOnly, bool softMovable, float a, float b, float va, float vb, int refineSteps) {
        float fa = fogBellCdf(a);
        float fb = fogBellCdf(b);
        if (abs(va - vb) <= 0.03) {
          return (fb - fa) * 0.5 * (va + vb);
        }
        float acc = 0.0;
        for (int r = 0; r < 4; r++) {
          if (r >= refineSteps) break;
          float mid = 0.5 * (a + b);
          float fm = fogBellCdf(mid);
          float vm = traceFogRay(eyeApertureOrigin(eyeCenter, eyeCell, fogDims, perp * mid, turfOnly), dest, fogDims, turfOnly, softMovable);
          if (abs(vm - va) <= abs(vb - vm)) {
            acc += (fm - fa) * 0.5 * (va + vm);
            a = mid; fa = fm; va = vm;
          } else {
            acc += (fb - fm) * 0.5 * (vm + vb);
            b = mid; fb = fm; vb = vm;
          }
        }
        return acc + (fb - fa) * 0.5 * (va + vb);
      }
      // Deterministic, noise-free, zero-array 1D transverse aperture quadrature with analytical-CDF binary edge refinement.
      // 3 rays in open/dark (~90% of screen), 9 rays on shadow edges — zero register spills and sub-8-bit smooth penumbras.
      float sampleSoftFogVis(vec2 eyeCenter, ivec2 eyeCell, vec2 dest, ivec2 fogDims, int refineSteps, bool turfOnly, bool softMovable) {
        vec2 toDest = dest - eyeCenter;
        float dist = length(toDest);
        if (dist < 1e-4) return 1.0;
        vec2 perp = vec2(-toDest.y, toDest.x) * (0.34 / dist);

        float v0 = traceFogRay(eyeApertureOrigin(eyeCenter, eyeCell, fogDims, perp * -0.96, turfOnly), dest, fogDims, turfOnly, softMovable);
        float v2 = traceFogRay(eyeCenter, dest, fogDims, turfOnly, softMovable);
        float v4 = traceFogRay(eyeApertureOrigin(eyeCenter, eyeCell, fogDims, perp *  0.96, turfOnly), dest, fogDims, turfOnly, softMovable);
        if (v0 >= 0.999 && v2 >= 0.999 && v4 >= 0.999) return 1.0;
        if (v0 <= 0.001 && v2 <= 0.001 && v4 <= 0.001) return 0.0;

        float v1 = traceFogRay(eyeApertureOrigin(eyeCenter, eyeCell, fogDims, perp * -0.48, turfOnly), dest, fogDims, turfOnly, softMovable);
        float v3 = traceFogRay(eyeApertureOrigin(eyeCenter, eyeCell, fogDims, perp *  0.48, turfOnly), dest, fogDims, turfOnly, softMovable);
        float maxDev = max(max(abs(v0 - v2), abs(v4 - v2)), max(abs(v1 - v2), abs(v3 - v2)));
        if (maxDev <= 0.025) {
          return 0.06 * (v0 + v4) + 0.28 * (v1 + v3) + 0.32 * v2;
        }

        float visSum =
          fogIntegrateSpan(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable, -1.0,  -0.48, v0, v1, refineSteps) +
          fogIntegrateSpan(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable, -0.48,  0.0,  v1, v2, refineSteps) +
          fogIntegrateSpan(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable,  0.0,   0.48, v2, v3, refineSteps) +
          fogIntegrateSpan(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable,  0.48,  1.0,  v3, v4, refineSteps);
        return clamp(visSum, 0.0, 1.0);
      }
      void main() {
          int fogMode = int(filterParams1.z);
          if (mode == 1) {
            vec4 col = unprem(texture(src, uv), srcPremultiplied);
            vec2 visDims = vec2(textureSize(dst, 0));
            vec2 visP = uv * visDims - 0.5;
            vec2 visF = fract(visP);
            vec2 visSf = visF * visF * (3.0 - 2.0 * visF);
            vec2 visUv = (floor(visP) + visSf + 0.5) / visDims;
            float vis = clamp(texture(dst, visUv).r, 0.0, 1.0);
            if (fogMode == 1) {
              float luma = dot(col.rgb, vec3(0.2126, 0.7152, 0.0722));
              vec3 cool = mix(col.rgb, vec3(luma * 0.56, luma * 0.70, luma * 0.90), 0.74);
              vec3 arch = mix(vec3(0.022, 0.048, 0.078), cool * 0.62, 0.72);
              vec3 lit = mix(arch, col.rgb, mix(0.28, 1.0, vis));
              result = vec4(lit, mix(max(col.a, 0.72), col.a, vis));
            } else {
              vec3 penumbraTint = mix(vec3(0.78, 0.86, 1.0), vec3(1.0), vis);
              result = vec4(col.rgb * penumbraTint * vis, mix(1.0, col.a, vis));
            }
          } else {
            ivec2 fogDims = ivec2(int(filterParams1.x), int(filterParams1.y));
            int refineSteps = clamp(int(filterParams1.w), 2, 4);
            int wallRefineSteps = min(refineSteps, 3);
            vec2 fdims = sourceBounds.x > 0.0 && sourceBounds.y > 0.0 ? sourceBounds.xy : vec2(textureSize(src, 0));
            vec2 gridPos = (uv * fdims - filterParams0.zw) / 32.0;
            ivec2 targetCell = clamp(ivec2(floor(gridPos)), ivec2(0), fogDims - ivec2(1));
            vec2 eyeCenter = filterParams0.xy;
            vec4 tCellData = texelFetch(dst, targetCell, 0);
            bool targetOpaque = tCellData.r > 0.5;
            bool targetTurfOpaque = tCellData.g > 0.5;

            float rawVis = 1.0;
            ivec2 eyeCell = clamp(ivec2(floor(eyeCenter)), ivec2(0), fogDims - ivec2(1));
            if (targetCell.x == eyeCell.x && targetCell.y == eyeCell.y) {
              rawVis = 1.0;
            } else if (targetTurfOpaque) {
              int sx = eyeCenter.x <= float(targetCell.x) ? -1 : (eyeCenter.x >= float(targetCell.x + 1) ? 1 : 0);
              int sy = eyeCenter.y <= float(targetCell.y) ? -1 : (eyeCenter.y >= float(targetCell.y + 1) ? 1 : 0);
              ivec2 nxCell = targetCell + ivec2(sx, 0);
              ivec2 nyCell = targetCell + ivec2(0, sy);
              bool nxInBounds = sx != 0 && nxCell.x >= 0 && nxCell.x < fogDims.x;
              bool nyInBounds = sy != 0 && nyCell.y >= 0 && nyCell.y < fogDims.y;
              vec4 nxData = nxInBounds ? texelFetch(dst, nxCell, 0) : vec4(1.0);
              vec4 nyData = nyInBounds ? texelFetch(dst, nyCell, 0) : vec4(1.0);
              bool openX = nxInBounds && nxData.g <= 0.5;
              bool openY = nyInBounds && nyData.g <= 0.5;
              bool hasClearFace = (openX && nxData.r <= 0.5) || (openY && nyData.r <= 0.5);
              float wVis = 0.0;
              bool tracedGridPos = false;
              if (openX) {
                if (nxData.r > 0.5) {
                  tracedGridPos = true;
                  wVis = sampleSoftFogVis(eyeCenter, eyeCell, gridPos, fogDims, wallRefineSteps, false, false);
                } else {
                  float fx = float(targetCell.x) + (sx < 0 ? -0.02 : 1.02);
                  float fy = clamp(gridPos.y, float(targetCell.y) + 0.05, float(targetCell.y) + 0.95);
                  wVis = sampleSoftFogVis(eyeCenter, eyeCell, vec2(fx, fy), fogDims, wallRefineSteps, false, false);
                }
              }
              if (openY && wVis < 0.999) {
                if (nyData.r > 0.5) {
                  if (!tracedGridPos) {
                    wVis = max(wVis, sampleSoftFogVis(eyeCenter, eyeCell, gridPos, fogDims, wallRefineSteps, false, false));
                  }
                } else {
                  float fx = clamp(gridPos.x, float(targetCell.x) + 0.05, float(targetCell.x) + 0.95);
                  float fy = float(targetCell.y) + (sy < 0 ? -0.02 : 1.02);
                  wVis = max(wVis, sampleSoftFogVis(eyeCenter, eyeCell, vec2(fx, fy), fogDims, wallRefineSteps, false, false));
                }
              }
              if (!hasClearFace && sx != 0 && sy != 0 && wVis < 0.999) {
                ivec2 dCell = targetCell + ivec2(sx, sy);
                if (dCell.x >= 0 && dCell.x < fogDims.x && dCell.y >= 0 && dCell.y < fogDims.y) {
                  vec4 dData = texelFetch(dst, dCell, 0);
                  if (dData.r <= 0.5 && dData.g <= 0.5) {
                    float fx = float(targetCell.x) + (sx < 0 ? -0.02 : 1.02);
                    float fy = float(targetCell.y) + (sy < 0 ? -0.02 : 1.02);
                    float diagVis = sampleSoftFogVis(eyeCenter, eyeCell, vec2(fx, fy), fogDims, wallRefineSteps, false, false);
                    wVis = max(wVis, diagVis);
                  }
                }
              }
              rawVis = wVis;
            } else if (targetOpaque) {
              rawVis = sampleSoftFogVis(eyeCenter, eyeCell, gridPos, fogDims, refineSteps, true, false);
            } else {
              rawVis = sampleSoftFogVis(eyeCenter, eyeCell, gridPos, fogDims, refineSteps, false, true);
            }
            float vis = mix(rawVis, smoothstep(0.0, 1.0, rawVis), 0.35);
            result = vec4(vis, vis, vis, 1.0);
          }

        if (result.a < (0.5 / 255.0) && preserveTransparent == 0) result = vec4(0.0);
      }`,

    ];
    this.useComposite = kind => {
      let pass = this.programs.get(kind);
      if (!pass) {
        const fragment = compile(gl.FRAGMENT_SHADER, header + programs[kind]);
        const program = gl.createProgram()!;
        gl.attachShader(program, vertex);
        gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position');
        gl.linkProgram(program);
        gl.deleteShader(fragment);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program) ?? 'Shader link failed');
        const uniforms: Record<string,Uniform> = {};
        for (const name of ['src', 'dst', 'operation', 'mode', 'matrix', 'offset', 'maskBounds', 'sourceBounds', 'preserveTransparent', 'space', 'flags', 'isPlane', 'effectColor', 'filterParams0', 'filterParams1', 'radius', 'gaussianRatio', 'totalWeight', 'shadowOffset', 'srcPremultiplied', 'dstPremultiplied']) uniforms[name] = gl.getUniformLocation(program,name);
        gl.useProgram(program);
        gl.uniform1i(uniforms.src,0);
        gl.uniform1i(uniforms.dst,1);
        this.programs.set(kind, pass = {program, uniforms});
      }
      this.uniforms = pass.uniforms;
      gl.useProgram(pass.program);
    };
    this.useComposite(0);
    const program = this.programs.get(0)!.program;
    const buffer = gl.createBuffer();
    if (!buffer) throw new Error('Cannot allocate buffer');
    this.buffer = buffer;
    const quadVao = gl.createVertexArray();
    if (!quadVao) throw new Error('Cannot allocate quad VAO');
    this.quadVao = quadVao;
    gl.bindVertexArray(quadVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 1,-1, -1,1, 1,1]), gl.STATIC_DRAW);
    const position = gl.getAttribLocation(program, 'position');
    const qualityFragment = compile(gl.FRAGMENT_SHADER, `#version 300 es
      precision highp float;
      precision highp sampler2D;
      in vec2 uv;
      uniform sampler2D src, dst;
      uniform int operation, mode;
      uniform int premultiplied;
      uniform vec2 pixelScale;
      uniform vec4 wallTransform;
      out vec4 result;
      ${POST_SAMPLE_GLSL}
      void main() {
        if (operation >= 21) {
          vec2 stepUV = 1.0 / vec2(textureSize(src, 0));
          if (operation == 21 || operation == 22 || operation == 24) {
            vec4 sum = vec4(0);
            float weight = 0.0;
            if (operation == 24) {
              // Wall-aware 5-tap cardinal smoothing kernel (+-2px) in fast gamma-2.0 space:
              // early-outs uniform/dark pixels and avoids diagonal wall checks and 30 pow() calls/px
              // while keeping exact wall boundaries.
              ivec2 dims = textureSize(src, 0);
              ivec2 hi = dims - 1;
              ivec2 base = ivec2(gl_FragCoord.xy);
              vec4 c0 = straightTexel(texelFetch(src, clamp(base, ivec2(0), hi), 0), premultiplied);
              vec4 l = straightTexel(texelFetch(src, clamp(base + ivec2(-2, 0), ivec2(0), hi), 0), premultiplied);
              vec4 r = straightTexel(texelFetch(src, clamp(base + ivec2(2, 0), ivec2(0), hi), 0), premultiplied);
              vec4 d = straightTexel(texelFetch(src, clamp(base + ivec2(0, -2), ivec2(0), hi), 0), premultiplied);
              vec4 u = straightTexel(texelFetch(src, clamp(base + ivec2(0, 2), ivec2(0), hi), 0), premultiplied);
              if (c0 == l && c0 == r && c0 == d && c0 == u) {
                result = c0;
                return;
              }
              bool checkWall = mode != 0;
              float wall = checkWall ? wallAt(uv) : 0.0;
              vec2 step2 = stepUV * 2.0;
              sum = vec4(c0.rgb * c0.rgb * c0.a, c0.a) * 4.0;
              weight = 4.0;
              if (!checkWall || wallAt(vec2(uv.x - step2.x, uv.y)) == wall) { sum += vec4(l.rgb * l.rgb * l.a, l.a); weight += 1.0; }
              if (!checkWall || wallAt(vec2(uv.x + step2.x, uv.y)) == wall) { sum += vec4(r.rgb * r.rgb * r.a, r.a); weight += 1.0; }
              if (!checkWall || wallAt(vec2(uv.x, uv.y - step2.y)) == wall) { sum += vec4(d.rgb * d.rgb * d.a, d.a); weight += 1.0; }
              if (!checkWall || wallAt(vec2(uv.x, uv.y + step2.y)) == wall) { sum += vec4(u.rgb * u.rgb * u.a, u.a); weight += 1.0; }
              result = vec4(sqrt(sum.rgb / max(sum.a, 0.00001)), sum.a / weight);
              return;
            }
            for (int i = 0; i < 4; i++) {
              vec2 q = uv + (vec2(i & 1,i >> 1)-0.5) * stepUV;
              vec4 c = sampleStraight(src,q,premultiplied);
              if (operation == 21) {
                vec3 lin = srgbToLinear(c.rgb);
                float peak = max(lin.r,max(lin.g,lin.b));
                float chroma = peak-min(lin.r,min(lin.g,lin.b));
                float mask = mode != 0 ? texture(dst,q).a : 0.0;
                float hot = max(mask,smoothstep(0.92,1.0,peak)*smoothstep(0.1,0.35,chroma));
                c = vec4(lin*hot*c.a,0.0);
              }
              sum += c * 0.25;
            }
            result = sum;
          } else {
            vec4 base = sampleStraight(src, uv, premultiplied);
            float gain = ((mode & 4) != 0 ? 0.25 : 0.12) * ((mode & 8) != 0 ? 0.15 : 1.0);
            vec3 glow = (mode & 1) != 0 ? texture(dst, uv).rgb * gain : vec3(0);
            vec3 rgb = srgbToLinear(base.rgb) + glow;
            if ((mode & 2) != 0) {
              vec3 over = max(rgb - 0.85, vec3(0.0));
              rgb = min(rgb, vec3(0.85)) + over / (1.0 + over / 0.15);
            }
            result = vec4(linearToSrgb(rgb), base.a);
          }
          return;
        }
        if (operation == 20) {
          vec2 dims = vec2(textureSize(src, 0)), p = uv * dims;
          vec2 edge = floor(p + 0.5);
          vec2 coverage = clamp((p - edge) * pixelScale, -0.5, 0.5);
          result = sampleStraight(src, (edge + coverage) / dims, premultiplied);
          return;
        }
        result = texture(src, uv);
        if (premultiplied != 0) result.rgb = result.a > 0.0 ? floor(clamp(result.rgb / result.a, 0.0, 1.0) * 255.0 + 0.5) / 255.0 : vec3(0);
      }
    `);
    const qualityProgram = gl.createProgram()!;
    gl.attachShader(qualityProgram, vertex);
    gl.attachShader(qualityProgram, qualityFragment);
    gl.bindAttribLocation(qualityProgram, position, 'position');
    gl.linkProgram(qualityProgram);
    // The common vertex shader remains attached to the Modern program during lazy linking.
    this.makeUltraProgram = (entry) => {
      const shader = compile(gl.FRAGMENT_SHADER, postFragmentGLSL(entry));
      const program = gl.createProgram()!;
      gl.attachShader(program, vertex);
      gl.attachShader(program, shader);
      gl.bindAttribLocation(program, position, 'position');
      gl.linkProgram(program);
      gl.deleteShader(shader);
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
        const message = gl.getProgramInfoLog(program);
        gl.deleteProgram(program);
        throw new Error(message ?? 'Ultra shader link failed');
      }
      return program;
    };
    this.postVertex = vertex; gl.deleteShader(qualityFragment);
    if (!gl.getProgramParameter(qualityProgram, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(qualityProgram) ?? 'Post shader link failed');
    this.qualityProgram = qualityProgram;
    gl.useProgram(qualityProgram);
    for (const name of ['src', 'dst', 'mode', 'operation', 'premultiplied', 'pixelScale', 'wallTransform']) this.qualityUniforms[name] = gl.getUniformLocation(qualityProgram, name);
    gl.uniform1i(this.qualityUniforms.src, 0);
    gl.uniform1i(this.qualityUniforms.dst, 1);
    gl.useProgram(program);

    gl.enableVertexAttribArray(position); gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);
    const maxTexUnits = Number(gl.getParameter(gl.MAX_TEXTURE_IMAGE_UNITS)) || 16;
    this.textureSlots = Math.max(1, Math.min(16, maxTexUnits - 1));
    const spriteVertex = compile(gl.VERTEX_SHADER, `#version 300 es
      layout(location = 0) in vec3 a_c0;
      layout(location = 1) in vec3 a_c1;
      layout(location = 2) in vec3 a_c2;
      layout(location = 3) in vec3 a_c3;
      layout(location = 4) in vec4 a_uv;
      layout(location = 5) in vec4 a_params;
      out vec2 uv;
      flat out vec4 v_params;
      void main() {
        vec3 pos = gl_VertexID == 0 ? a_c0 : (gl_VertexID == 1 ? a_c1 : (gl_VertexID == 2 ? a_c2 : a_c3));
        uv = vec2((gl_VertexID & 1) != 0 ? a_uv.z : a_uv.x, gl_VertexID >= 2 ? a_uv.w : a_uv.y);
        v_params = a_params;
        gl_Position = vec4(pos.xy, 0.0, pos.z);
      }
    `);
    const spriteFragment = compile(gl.FRAGMENT_SHADER, `#version 300 es
      precision highp float;
      precision highp sampler2D;
      in vec2 uv;
      flat in vec4 v_params;
      uniform sampler2D u_tex[${this.textureSlots}];
      uniform sampler2D u_records;
      out vec4 result;
      vec4 fetchRec(int idx, int col) {
        return texelFetch(u_records, ivec2((idx & 63) * 5 + col, idx >> 6), 0);
      }
      vec4 sampleSprite(int slot) {
        switch (slot) {
          ${Array.from({ length: this.textureSlots }, (_, i) => `case ${i}: return textureLod(u_tex[${i}], uv, 0.0);`).join('\n          ')}
        }
        return vec4(0.0);
      }
      void main() {
        int clipIdx = int(v_params.w);
        if (clipIdx >= 0) {
          vec4 c0 = fetchRec(clipIdx, 0);
          vec4 c1 = fetchRec(clipIdx, 1);
          vec2 pt = gl_FragCoord.xy - c0.xy;
          vec2 q = vec2(dot(pt, c1.xy), dot(pt, c1.zw));
          if (any(lessThan(q, vec2(0.0))) || any(greaterThan(q, vec2(1.0)))) discard;
        }
        int flags = int(v_params.y);
        vec4 c = sampleSprite(flags >> 2);
        bool premultiplied = (flags & 2) != 0;
        int matIdx = int(v_params.z);
        float alpha = v_params.x;
        if (premultiplied && matIdx < 0) { result = vec4(c.rgb * alpha, c.a * alpha); return; }
        if (premultiplied) c.rgb = c.a > 0.0 ? floor(clamp(c.rgb / c.a, 0.0, 1.0) * 255.0 + 0.5) / 255.0 : vec3(0.0);
        if (matIdx >= 0) {
          mat4 m = mat4(fetchRec(matIdx, 0), fetchRec(matIdx, 1), fetchRec(matIdx, 2), fetchRec(matIdx, 3));
          vec4 mo = fetchRec(matIdx, 4);
          c = floor(clamp(m * c + mo, 0.0, 1.0) * 255.0 + 0.5) / 255.0;
        }
        c.a *= alpha;
        result = vec4(c.rgb * c.a, c.a);
      }
    `);
    const spriteProgram = gl.createProgram();
    if (!spriteProgram) throw new Error('Cannot allocate sprite program');
    gl.attachShader(spriteProgram, spriteVertex); gl.attachShader(spriteProgram, spriteFragment); gl.linkProgram(spriteProgram);
    gl.deleteShader(spriteVertex); gl.deleteShader(spriteFragment);
    if (!gl.getProgramParameter(spriteProgram, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(spriteProgram) ?? 'Sprite shader link failed');
    this.spriteProgram = spriteProgram;
    const spriteBuffer = gl.createBuffer();
    if (!spriteBuffer) throw new Error('Cannot allocate sprite buffers');
    this.spriteBuffer = spriteBuffer;
    const spriteVao = gl.createVertexArray();
    if (!spriteVao) throw new Error('Cannot allocate sprite VAO');
    this.spriteVao = spriteVao;
    gl.bindVertexArray(spriteVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, spriteBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, this.spriteVertices.byteLength, gl.STREAM_DRAW);
    for (let loc = 0; loc < 6; loc++) {
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribDivisor(loc, 1);
    }
    this.bindSpriteInstanceBase(0);
    gl.bindVertexArray(null);
    this.recordRing = [];
    for (let i = 0; i < 3; i++) {
      const tex = gl.createTexture();
      if (!tex) throw new Error('Cannot allocate sprite record texture');
      gl.activeTexture(gl.TEXTURE0 + this.textureSlots);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      if (i === 0) {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, RECORD_TEX_WIDTH, this.recordCap / RECORD_ROW_RECORDS, 0, gl.RGBA, gl.FLOAT, null);
      }
      this.recordRing.push({ texture: tex, allocatedCap: i === 0 ? this.recordCap : 0 });
    }
    this.recordRingIndex = 0;
    this.recordTexture = this.recordRing[0].texture;
    gl.bindTexture(gl.TEXTURE_2D, this.recordTexture);
    this.recordTexAllocated = true;
    gl.activeTexture(gl.TEXTURE0);
    gl.useProgram(spriteProgram);
    gl.uniform1i(gl.getUniformLocation(spriteProgram, 'u_records'), this.textureSlots);
    this.samplerUnits = gl.getUniformLocation(spriteProgram, 'u_tex[0]');
    // Unused sampler elements must never alias an attachment left bound by a previous pass.
    this.samplerMaps = Array.from({length: this.textureSlots + 1}, (_, count) =>
      Int32Array.from({length: this.textureSlots}, (_, i) => i < count ? i : 0));
    this.linearSampler = gl.createSampler()!;
    gl.samplerParameteri(this.linearSampler, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.samplerParameteri(this.linearSampler, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.samplerParameteri(this.linearSampler, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.samplerParameteri(this.linearSampler, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.disable(gl.BLEND); gl.disable(gl.DITHER);
  }

  regionLighting = false;
  private readonly writes = new WeakMap<GPUSurface, SurfaceWrite>();
  private nextContentRevision = 0;
  private filterRegions?: SurfaceBounds[];
  private regionBloomGlow?: GLSurface;

  surfaceWrite(surface: GPUSurface): SurfaceWrite {
    return this.writes.get(surface) ?? { revision: 0, previous: 0 };
  }

  surfaceBounds(surface: GPUSurface): SurfaceBounds | undefined {
    return (surface as GLSurface).contentBounds;
  }

  private markWritten(surface: GPUSurface, region?: SurfaceBounds): void {
    if (!this.regionLighting) return;
    this.writes.set(surface, { revision: ++this.nextContentRevision, previous: this.surfaceWrite(surface).revision, region });
  }

  create(width: number, height: number, hdr = false): GLSurface {
    if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) throw new Error('Invalid surface size');
    const gl = this.gl, texture = gl.createTexture();
    if (!texture) throw new Error('Cannot allocate surface');
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const floating = hdr && this.floatTargets;
    gl.texImage2D(gl.TEXTURE_2D, 0, floating ? gl.RGBA16F : gl.RGBA8, width, height, 0, gl.RGBA,
      floating ? gl.HALF_FLOAT : gl.UNSIGNED_BYTE, null);
    return { texture, framebuffer: null, width, height, premultiplied: false };
  }

  private fbo(surface: GLSurface): WebGLFramebuffer {
    if (surface.framebuffer !== null) return surface.framebuffer;
    const gl = this.gl;
    const framebuffer = gl.createFramebuffer();
    if (!framebuffer) throw new Error('Cannot allocate framebuffer');
    gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, surface.texture, 0);
    if (!this.fboChecked) {
      if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
        gl.deleteFramebuffer(framebuffer);
        throw new Error('Incomplete framebuffer');
      }
      this.fboChecked = true;
    }
    surface.framebuffer = framebuffer;
    return framebuffer;
  }

  destroy(surface: GLSurface): void {
    if (surface.framebuffer) {
      this.gl.deleteFramebuffer(surface.framebuffer);
      surface.framebuffer = null;
    }
    this.gl.deleteTexture(surface.texture);
  }

  clear(surface: GLSurface, rgba: [number, number, number, number] = [0, 0, 0, 0]): void {
    const gl = this.gl;
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo(surface));
    gl.clearColor(...rgba); gl.clear(gl.COLOR_BUFFER_BIT);
    surface.premultiplied = false;
    surface.opaque = rgba[3] >= 1;
    this.markWritten(surface);
    surface.contentBounds = rgba.every(v => v === 0) ? [0, 0, 0, 0] : undefined;
  }

  beginFrame(timing: boolean): void {
    this.inFrame = true;
    // Keep color-matrix rows persistent in recordTexture across frames (up to 64 rows = 320 KB)
    // so dense scenes (e.g. Lavaland + Persistence Ship lighting_objects) do not wipe & re-upload
    // every 1-2s.
    const rotateRecordTexture = () => {
      if (!this.recordRing?.length) return;
      this.recordRingIndex = (this.recordRingIndex + 1) % this.recordRing.length;
      const slot = this.recordRing[this.recordRingIndex];
      this.recordTexture = slot.texture;
      this.recordTexAllocated = slot.allocatedCap === this.recordCap;
      this.recordUploadedRows = 0;
    };
    if (this.recordCount >= 4096) {
      rotateRecordTexture();
      this.recordCount = 0;
      this.recordUploadedRows = 0;
      this.clipResetCount = -1;
      this.matrixIds?.clear();
    } else if (this.clipResetCount >= 0) {
      const keep = this.clipResetCount;
      rotateRecordTexture();
      this.recordCount = keep;
      this.clipResetCount = -1;
      if (this.matrixIds) {
        for (const [m, idx] of this.matrixIds) {
          if (idx >= keep) this.matrixIds.delete(m);
        }
      }
    }
    if (!timing) return;
    const gl = this.gl;
    if (this.timer === undefined) this.timer = gl.getExtension('EXT_disjoint_timer_query_webgl2');
    if (!this.timer) return;
    const now = performance.now();
    if (now - this.lastTimerAt < 500) return;
    this.lastTimerAt = now;
    if (this.timerQuery) {
      if (!gl.getQueryParameter(this.timerQuery, gl.QUERY_RESULT_AVAILABLE)) return;
      this.lastGpuMs = gl.getParameter(this.timer.GPU_DISJOINT_EXT) ? undefined
        : gl.getQueryParameter(this.timerQuery, gl.QUERY_RESULT) / 1e6;
      gl.deleteQuery(this.timerQuery);
      this.timerQuery = undefined;
    }
    if (gl.getQuery(this.timer.TIME_ELAPSED_EXT, gl.CURRENT_QUERY)) return;
    const query = gl.createQuery();
    if (!query) return;
    this.timerQuery = query;
    gl.beginQuery(this.timer.TIME_ELAPSED_EXT, query);
    this.timerActive = true;
  }

  endFrame(): void {
    this.inFrame = false;
    if (!this.timerActive) return;
    this.gl.endQuery(this.timer!.TIME_ELAPSED_EXT);
    this.timerActive = false;
  }

  dispose(): void {
    this.endFrame();
    if (this.timerQuery) this.gl.deleteQuery(this.timerQuery);
    for (const fence of this.presentFences) this.gl.deleteSync?.(fence.sync);
    this.presentFences = [];
    for (const s of this.scratchPool) this.destroy(s);
    this.scratchPool = [];
    if (this.smallScratchPool) {
      for (const s of this.smallScratchPool) this.destroy(s);
      this.smallScratchPool = [];
    }
    if (this.fogVisSurface) {
      this.destroy(this.fogVisSurface);
      this.fogVisSurface = undefined;
      this.fogVisKey = '';
    }
    for (const post of this.ultraPrograms.values()) this.gl.deleteProgram(post.program);
    this.gl.deleteShader(this.postVertex);
    this.gl.deleteProgram(this.qualityProgram);
    this.gl.deleteSampler(this.linearSampler);
    this.gl.deleteVertexArray(this.quadVao); this.gl.deleteBuffer(this.buffer); for (const pass of this.programs.values()) this.gl.deleteProgram(pass.program);
    this.gl.deleteVertexArray(this.spriteVao);
    this.gl.deleteBuffer(this.spriteBuffer);
    if (this.recordRing?.length) {
      for (const slot of this.recordRing) this.gl.deleteTexture(slot.texture);
      this.recordRing = [];
    } else {
      this.gl.deleteTexture(this.recordTexture);
    }
    this.gl.deleteProgram(this.spriteProgram);
    this.gl.getExtension('WEBGL_lose_context')?.loseContext();
  }

  /** Upload straight bytes, with rows ordered bottom to top as in WebGL. */
  upload(surface: GLSurface, pixels: Uint8Array, region?: readonly [number, number, number, number]): void {
    const [x, y, width, height] = region ?? [0, 0, surface.width, surface.height];
    if (x < 0 || y < 0 || width <= 0 || height <= 0 || x + width > surface.width || y + height > surface.height
      || pixels.length !== width * height * 4) throw new Error('Invalid surface size');
    this.markWritten(surface);
    surface.contentBounds = undefined;
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, surface.texture);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, x, y, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    surface.premultiplied = false;
    surface.opaque = false;
  }

  /** Upload an image once when its decoded frame changes. */
  uploadImage(surface: GLSurface, image: HTMLCanvasElement | HTMLImageElement, premultiply = false, origin?: readonly [number, number]): void {
    const width = image instanceof HTMLImageElement ? image.naturalWidth : image.width;
    const height = image instanceof HTMLImageElement ? image.naturalHeight : image.height;
    const [x, y] = origin ?? [0, 0];
    if (origin ? x < 0 || y < 0 || x + width > surface.width || y + height > surface.height
      : width !== surface.width || height !== surface.height) throw new Error('Invalid image size');
    this.markWritten(surface);
    surface.contentBounds = undefined;
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, surface.texture);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, premultiply);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, x, y, gl.RGBA, gl.UNSIGNED_BYTE, image);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    surface.premultiplied = premultiply;
    surface.opaque = false;
  }

  private bindSpriteInstanceBase(baseInstance: number): void {
    const gl = this.gl;
    const byteOffset = baseInstance * GL_INSTANCE_BYTES;
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, GL_INSTANCE_BYTES, byteOffset);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, GL_INSTANCE_BYTES, byteOffset + 12);
    gl.vertexAttribPointer(2, 3, gl.FLOAT, false, GL_INSTANCE_BYTES, byteOffset + 24);
    gl.vertexAttribPointer(3, 3, gl.FLOAT, false, GL_INSTANCE_BYTES, byteOffset + 36);
    gl.vertexAttribPointer(4, 4, gl.FLOAT, false, GL_INSTANCE_BYTES, byteOffset + 48);
    gl.vertexAttribPointer(5, 4, gl.FLOAT, false, GL_INSTANCE_BYTES, byteOffset + 64);
    this.boundSpriteBase = baseInstance;
  }

  private allocRecord(): number {
    const index = this.recordCount++;
    if (this.recordCount > this.recordCap) {
      let nextCap = this.recordCap;
      while (nextCap < this.recordCount) nextCap *= 2;
      const grown = new Float32Array(nextCap * RECORD_FLOATS);
      grown.set(this.records);
      this.records = grown;
      this.recordCap = nextCap;
      this.recordTexAllocated = false;
    }
    return index;
  }

  private matrixRecord(matrix: readonly number[]): number {
    let index = this.matrixIds.get(matrix);
    if (index === undefined) {
      index = this.allocRecord();
      this.records.set(matrix, index * RECORD_FLOATS);
      this.matrixIds.set(matrix, index);
    }
    return index;
  }

  private clipRecord(clip: NonNullable<GPUSprite['clip']>, sx: number, sy: number): number {
    if (clip.length !== 10) return -1;
    if (this.inFrame && this.clipResetCount < 0) {
      // Align clip tail to the next disjoint row so persistent matrix rows stay intact.
      const nextRow = (this.recordCount + RECORD_ROW_RECORDS - 1) >> 6;
      this.recordCount = nextRow * RECORD_ROW_RECORDS;
      this.clipResetCount = this.recordCount;
    }
    const index = this.allocRecord();
    const offset = index * RECORD_FLOATS;
    const ux = clip[6] * sx, uy = clip[7] * sy, vx = clip[8] * sx, vy = clip[9] * sy;
    const det = ux * vy - uy * vx;
    this.records[offset] = (clip[0] + clip[4]) * sx;
    this.records[offset + 1] = (clip[1] + clip[5]) * sy;
    this.records[offset + 4] = vy / det;
    this.records[offset + 5] = -vx / det;
    this.records[offset + 6] = -uy / det;
    this.records[offset + 7] = ux / det;
    return index;
  }

  /** Draw ordered sprites into a transparent premultiplied surface. */
  sprites(target: GPUSurface, sprites: readonly GPUSprite[], clear = true, sx = 1, sy = 1, damage?: SurfaceBounds): void {
    const gt = target as GLSurface;
    const gl = this.gl;
    if (gl.isContextLost()) throw new Error('WebGL context lost');
    let lastCheckedImg: GPUSurface | undefined;
    for (let i = 0; i < sprites.length; i++) {
      const img = sprites[i].image;
      if (img === lastCheckedImg) continue;
      lastCheckedImg = img;
      if ((img as GLSurface).texture === gt.texture) throw new Error('Cannot sample the render target');
    }
    if (!clear && !gt.premultiplied) throw new Error('Sprite destination must be premultiplied');
    // Nearest, 1:1 relays can narrow their geometry to known source content
    // without splitting texture runs. Scaled or linear-sampled full-plane relays
    // (such as HiDPI maptext/HUD plates) keep their original geometry and sampler
    // and scissor-clip to padded source bounds when empty margins are significant.
    const native = sx === 1 && sy === 1;
    const limitRelays = sprites.length <= 12 && gt.width >= 480 && gt.height >= 480 && sx >= 1 && sy >= 1;
    const bounded = limitRelays ? sprites.map(sprite => {
      const simg = sprite.image as GLSurface;
      const srcBounds = simg.contentBounds;
      if (native && !simg.smooth) {
        return { sprite, bounds: relayContentBounds(sprite, srcBounds), scissorOnly: false };
      }
      return { sprite, bounds: scaledRelayContentBounds(sprite, srcBounds, sx, sy, gt.width, gt.height), scissorOnly: true };
    }).filter(({ bounds }) => !bounds || !isEmptyBounds(bounds)) : undefined;
    // Share a single union scissor across scissor-only relays so scaled/HiDPI
    // batches skip empty margins without splitting instanced texture runs.
    let sharedRelayClip: GPUSprite['clip'];
    if (bounded?.length && bounded.every(entry => entry.scissorOnly && entry.bounds && !entry.sprite.clip)) {
      const union: SurfaceBounds = [gt.width, gt.height, 0, 0];
      for (const entry of bounded) {
        const b = entry.bounds!;
        if (b[0] < union[0]) union[0] = b[0];
        if (b[1] < union[1]) union[1] = b[1];
        if (b[2] > union[2]) union[2] = b[2];
        if (b[3] > union[3]) union[3] = b[3];
      }
      if ((union[2] - union[0]) * (union[3] - union[1]) < gt.width * gt.height * 0.75) {
        sharedRelayClip = relayBoundsClip(union, bounded[0].sprite, sx, sy);
      }
    }
    const needed = bounded?.length ?? sprites.length;
    if (!needed && !damage) {
      if (clear) this.clear(gt, [0, 0, 0, 0]);
      gt.premultiplied = true;
      return;
    }
    gl.useProgram(this.spriteProgram);
    gl.bindVertexArray(this.spriteVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.spriteBuffer);
    if (needed > this.spriteCap) {
      this.spriteCap = Math.max(needed, this.spriteCap * 2);
      this.spriteVertices = new Float32Array(this.spriteCap * GL_INSTANCE_FLOATS);
      gl.bufferData(gl.ARRAY_BUFFER, this.spriteVertices.byteLength, gl.STREAM_DRAW);
      this.spriteOffset = 0;
      this.boundSpriteBase = -1;
    } else if (this.spriteOffset + needed > this.spriteCap) {
      gl.bufferData(gl.ARRAY_BUFFER, this.spriteCap * GL_INSTANCE_BYTES, gl.STREAM_DRAW);
      this.spriteOffset = 0;
      this.boundSpriteBase = -1;
    }
    if (!this.inFrame) {
      this.recordCount = 0;
      this.recordUploadedRows = 0;
      this.clipResetCount = -1;
      this.matrixIds.clear();
    }
    const recordStart = this.recordCount;
    let floatPos = 0;
    const invW2 = 2 / gt.width, invH2 = 2 / gt.height;
    const baseOffset = this.spriteOffset;
    this.spriteOffset += needed;

    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo(gt)); gl.viewport(0, 0, gt.width, gt.height);
    this.markWritten(gt, damage);
    const setClip = (clip?: GPUSprite['clip']) => {
      const [x, y, w, h] = clip ? spriteScissor(clip, gt.width, gt.height, sx, sy, this.scissor)
        : [0, 0, gt.width, gt.height];
      if (damage) {
        const left = Math.max(x, damage[0]), bottom = Math.max(y, damage[1]);
        const rw = Math.max(0, Math.min(x + w, damage[2]) - left);
        const rh = Math.max(0, Math.min(y + h, damage[3]) - bottom);
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(rw && rh ? left : 0, rw && rh ? bottom : 0, rw, rh);
      } else if (clip) {
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(x, y, w, h);
      } else gl.disable(gl.SCISSOR_TEST);
    };
    setClip();
    if (clear) { gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT); }
    gl.enable(gl.BLEND); gl.blendEquation(gl.FUNC_ADD);
    const targetW = gt.width, targetH = gt.height;
    const content: SurfaceBounds = [targetW, targetH, 0, 0];
    let trackBounds = clear;
    let boundsSaturated = false;
    gt.contentBounds = undefined;
    let runStart = 0;
    const textures = this.batchTextures, smoothing = this.batchSmooth;
    let slots = 0, usedSlots = 0;
    let blend = -1;
    let emittedBlend = -1;
    let curClip: GPUSprite['clip'];
    let hasClip = false;
    let runCount = 0;
    let lastTex: WebGLTexture | null = null;
    let lastSmooth = false;
    let lastSlot = -1;
    let lastMatrix: readonly number[] | undefined;
    let lastMatIdx = -1;
    const flush = (end: number) => {
      if (end === runStart) return;
      const run = this.runs[runCount++] ??= {start:0,count:0,blend,clip:curClip,textures:[],smoothing:[]};
      run.start = runStart; run.count = end - runStart; run.blend = blend; run.clip = curClip;
      for (let i=0; i<slots; i++) {
        run.textures[i] = textures[i];
        run.smoothing[i] = smoothing[i];
      }
      runStart = end;
      slots = 0;
      lastTex = null;
      lastSlot = -1;
    };
    let drawn = 0;
    for (let i = 0; i < needed; i++) {
      const original = bounded ? bounded[i].sprite : sprites[i];
      if (original.clip && (original.clip[2] <= 0 || original.clip[3] <= 0)) continue;
      const simg = original.image as GLSurface;
      const bounds = bounded ? bounded[i].bounds : undefined;
      const scissorOnly = bounded ? bounded[i].scissorOnly : false;
      if (trackBounds) {
        trackBounds = expandSpriteBounds(content, original, sx, sy, bounds, targetW, targetH);
        if (trackBounds && content[0] <= 0 && content[1] <= 0 &&
            content[2] >= targetW && content[3] >= targetH) {
          trackBounds = false;
          boundsSaturated = true;
        }
      }
      if (damage && !original.transform && !original.corners && original.width >= 0 && original.height >= 0) {
        const coverage = bounds ?? this.damageBounds;
        if (!bounds) {
          this.damageBounds[0] = Math.floor(original.x*sx)-1;
          this.damageBounds[1] = Math.floor(original.y*sy)-1;
          this.damageBounds[2] = Math.ceil((original.x+original.width)*sx)+1;
          this.damageBounds[3] = Math.ceil((original.y+original.height)*sy)+1;
        }
        if (coverage[2] <= damage[0] || coverage[3] <= damage[1] ||
            coverage[0] >= damage[2] || coverage[1] >= damage[3]) continue;
      }
      let sprite = original;
      let nextClip = original.clip;
      if (bounds) {
        if (!scissorOnly) {
          if (relayBoundsClip(bounds, original)) {
            const [x, y, right, top] = bounds;
            sprite = { ...original, x, y, width: right - x, height: top - y,
              uv: [x / simg.width, y / simg.height, right / simg.width, top / simg.height] };
          }
        } else if (sharedRelayClip) {
          nextClip = sharedRelayClip;
        }
      }
      const clipChanged = (hasClip || !!nextClip) && !sameSpriteClip(curClip, nextClip);
      const mode = sprite.blend === 2 || sprite.blend === 3 || sprite.blend === 4 || sprite.blend === 5 ? sprite.blend : 0;
      if (blend !== mode || clipChanged) flush(drawn);
      const smooth = !!simg.smooth;
      const tex = simg.texture;
      let slot: number;
      if (tex === lastTex && smooth === lastSmooth) {
        slot = lastSlot;
      } else {
        slot = 0;
        while (slot < slots && (textures[slot] !== tex || smoothing[slot] !== smooth)) slot++;
      }
      if (slot === this.textureSlots) { flush(drawn); slot = 0; }
      if (slot === slots) {
        textures[slot] = tex;
        smoothing[slot] = smooth;
        usedSlots = Math.max(usedSlots, ++slots);
      }
      lastTex = tex;
      lastSmooth = smooth;
      lastSlot = slot;
      const mat = sprite.matrix;
      let matIdx = -1;
      if (mat !== undefined) {
        if (mat === lastMatrix) matIdx = lastMatIdx;
        else { lastMatrix = mat; lastMatIdx = matIdx = this.matrixRecord(mat); }
      }
      const coloredFlag = (mat !== undefined ? 1 : 0) + (simg.premultiplied ? 2 : 0);
      const clipIdx = sprite.clip && sprite.clip.length === 10 ? this.clipRecord(sprite.clip, sx, sy) : -1;
      floatPos = packSpriteInstance(this.spriteVertices, floatPos, sprite, coloredFlag, invW2, invH2, slot, sx, sy, matIdx, clipIdx);
      curClip = nextClip;
      hasClip = !!nextClip;
      blend = mode;
      drawn++;
    }
    flush(drawn);
    if (floatPos) gl.bufferSubData(gl.ARRAY_BUFFER, baseOffset * GL_INSTANCE_BYTES, this.spriteVertices, 0, floatPos);
    gl.activeTexture(gl.TEXTURE0 + this.textureSlots);
    gl.bindTexture(gl.TEXTURE_2D, this.recordTexture);
    gl.bindSampler(this.textureSlots, null);
    const endRows = (this.recordCount + RECORD_ROW_RECORDS - 1) >> 6;
    if (this.recordCount > 0 && (this.recordCount > recordStart || !this.recordTexAllocated || endRows > this.recordUploadedRows)) {
      if (endRows > 0) {
        if (!this.recordTexAllocated) {
          gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, RECORD_TEX_WIDTH, this.recordCap / RECORD_ROW_RECORDS, 0, gl.RGBA, gl.FLOAT, null);
          this.recordTexAllocated = true;
          if (this.recordRing?.length) this.recordRing[this.recordRingIndex].allocatedCap = this.recordCap;
          this.recordUploadedRows = 0;
        }
        const startRow = this.recordUploadedRows;
        if (endRows > startRow) {
          gl.texSubImage2D(
            gl.TEXTURE_2D, 0, 0, startRow, RECORD_TEX_WIDTH, endRows - startRow,
            gl.RGBA, gl.FLOAT, this.records, startRow * RECORD_ROW_RECORDS * RECORD_FLOATS,
          );
          this.recordUploadedRows = endRows;
        }
        // Advance to the next full row boundary so later sprites() calls in this
        // frame write disjoint rows and never stall earlier draws on row 0.
        if (this.inFrame) this.recordCount = endRows * RECORD_ROW_RECORDS;
      }
    }
    let dirtySamplers = 0;
    for (let i=0; i<runCount; i++) {
      const run = this.runs[i];
      const slots = run.textures.length;
      if (this.activeSlots !== slots) {
        gl.uniform1iv(this.samplerUnits, this.samplerMaps[slots]);
        this.activeSlots = slots;
      }
      for (let slot = 0; slot < slots; slot++) {
        gl.activeTexture(gl.TEXTURE0 + slot);
        gl.bindTexture(gl.TEXTURE_2D, run.textures[slot]);
        const wantLinear = run.smoothing[slot];
        const bit = 1 << slot;
        if (wantLinear !== ((dirtySamplers & bit) !== 0)) {
          gl.bindSampler(slot, wantLinear ? this.linearSampler : null);
          dirtySamplers ^= bit;
        }
      }
      run.textures.length = 0;
      setClip(run.clip);
      blend = run.blend;
      if (blend !== emittedBlend) {
        emittedBlend = blend;
        if (blend === 2) {
          gl.blendEquation(gl.FUNC_ADD);
          gl.blendFuncSeparate(gl.ONE, gl.ONE, gl.ONE, gl.ONE);
        } else if (blend === 3) {
          gl.blendEquationSeparate(gl.FUNC_REVERSE_SUBTRACT, gl.FUNC_ADD);
          gl.blendFuncSeparate(gl.ONE, gl.ONE, gl.ZERO, gl.ONE);
        } else if (blend === 4) {
          gl.blendEquation(gl.FUNC_ADD);
          gl.blendFuncSeparate(gl.DST_COLOR, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
        } else if (blend === 5) {
          gl.blendEquation(gl.FUNC_ADD);
          gl.blendFuncSeparate(gl.DST_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
        } else {
          gl.blendEquation(gl.FUNC_ADD);
          gl.blendFuncSeparate(gl.ONE, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        }
      }
      const runBase = baseOffset + run.start;
      if (this.boundSpriteBase !== runBase) this.bindSpriteInstanceBase(runBase);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, run.count);
    }
    gl.activeTexture(gl.TEXTURE0);
    if (dirtySamplers) {
      for (let slot = 0; slot < usedSlots; slot++) {
        if (dirtySamplers & (1 << slot)) gl.bindSampler(slot, null);
      }
    }
    textures.length = 0;
    gl.blendEquation(gl.FUNC_ADD);
    gl.disable(gl.SCISSOR_TEST);
    gl.disable(gl.BLEND);
    if (boundsSaturated) gt.contentBounds = [0, 0, targetW, targetH];
    else if (trackBounds) gt.contentBounds = finishSpriteBounds(content, targetW, targetH);
    if (clear) target.opaque = false;
    target.premultiplied = true;
  }

  private takeScratch(width: number, height: number): GLSurface {
    const pool = width * height < 65536 ? (this.smallScratchPool ??= []) : this.scratchPool;
    const idx = pool.findIndex(s => s.width === width && s.height === height);
    if (idx >= 0) return pool.splice(idx, 1)[0];
    return this.create(width, height);
  }

  private releaseScratch(surface: GLSurface): void {
    const pool = surface.width * surface.height < 65536 ? (this.smallScratchPool ??= []) : this.scratchPool;
    pool.push(surface);
    if (pool.length > 20) this.destroy(pool.shift()!);
  }

  private draw(target: GLSurface, source: GLSurface, destination: GLSurface, operation: number, mode: number, space = 0, flags = 0, isPlane = 0, damage = this.filterRegions?.shift()): void {
    if (target.texture === source.texture || target.texture === destination.texture) throw new Error('Cannot sample the render target');
    const gl = this.gl;
    if (gl.isContextLost()) throw new Error('WebGL context lost');
    gl.disable(gl.BLEND); this.useComposite(operation <= 3 || operation === 7 ? 0 : operation === 19 ? 2 : 1); gl.bindVertexArray(this.quadVao);
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo(target)); gl.viewport(0, 0, target.width, target.height);
    gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, source.texture);
    gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, destination.texture);
    gl.uniform1i(this.uniforms.operation, operation); gl.uniform1i(this.uniforms.mode, mode);
    gl.uniform1i(this.uniforms.space, space); gl.uniform1i(this.uniforms.flags, flags); gl.uniform1i(this.uniforms.isPlane, isPlane);
    gl.uniform1i(this.uniforms.srcPremultiplied, source.premultiplied ? 1 : 0);
    gl.uniform1i(this.uniforms.dstPremultiplied, destination.premultiplied ? 1 : 0);
    if (operation !== 0 && operation !== 19) gl.uniform1i(this.uniforms.preserveTransparent, 0);
    if (damage) {
      gl.enable(gl.SCISSOR_TEST);
      gl.scissor(damage[0], damage[1], damage[2] - damage[0], damage[3] - damage[1]);
    }
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    if (damage) gl.disable(gl.SCISSOR_TEST);
    this.markWritten(target, damage);
    target.contentBounds = undefined;
    target.premultiplied = operation === 7 || (operation === 8 && mode >= 1) || (operation === 9 && (flags & 2) !== 0);
    target.opaque = operation === 1 && !!destination.opaque && mode !== 6;
  }

  /** Crop and transform straight source pixels. Preserve transparent RGB only
   * between consecutive color stages; clear it at the final Canvas boundary. */
  color(target: GPUSurface, source: GPUSurface, values: readonly number[], bounds: [number, number, number, number] = [0, 0, 1, 1], preserveTransparent = false, space = 0, damage?: SurfaceBounds): void {
    if (values.length !== 20) throw new Error('Invalid color matrix');
    const gl = this.gl;
    this.useComposite(0);
    for (let i = 0; i < 16; i++) this.tmpMat4[i] = values[i];
    for (let i = 0; i < 4; i++) this.tmpVec4[i] = values[16 + i];
    gl.uniformMatrix4fv(this.uniforms.matrix, false, this.tmpMat4);
    gl.uniform4fv(this.uniforms.offset, this.tmpVec4);
    gl.uniform4f(this.uniforms.sourceBounds, bounds[0], bounds[1], bounds[2] - bounds[0], bounds[3] - bounds[1]);
    gl.uniform1i(this.uniforms.preserveTransparent, preserveTransparent ? 1 : 0);
    this.draw(target as GLSurface, source as GLSurface, source as GLSurface, 0, 0, space, 0, 0, damage);
  }

  blend(target: GPUSurface, source: GPUSurface, destination: GPUSurface, mode: number, alpha = 1): void {
    const gl = this.gl;
    this.useComposite(0);
    gl.uniform4f(this.uniforms.filterParams0, alpha, 0, 0, 0);
    this.draw(target as GLSurface, source as GLSurface, destination as GLSurface, 1, mode);
  }

  blendOpaque(target: GPUSurface, source: GPUSurface, mode: number): void {
    // Straight and premultiplied RGB are identical at alpha=1. Fixed-function
    // blending can keep this target bound without sampling it as a texture.
    target.premultiplied = true;
    this.sprites(target, [{ image: source, x: 0, y: 0, width: target.width, height: target.height, alpha: 1, blend: mode }], false);
    target.premultiplied = false;
  }

  /** Convert the sprite batch's premultiplied channels to straight RGBA. */
  unpremultiply(target: GPUSurface, source: GPUSurface): void {
    this.draw(target as GLSurface, source as GLSurface, source as GLSurface, 3, 0);
  }

  /** Prepare an existing straight-alpha plane for hardware sprite blending. */
  premultiply(target: GPUSurface, source: GPUSurface): void {
    const gt = target as GLSurface, gs = source as GLSurface;
    const bounds = !this.filterRegions && gs.width === gt.width && gs.height === gt.height ? gs.contentBounds : undefined;
    if (bounds) {
      if (isEmptyBounds(bounds)) {
        this.clear(gt);
        gt.premultiplied = true;
        return;
      }
      if ((bounds[2] - bounds[0]) * (bounds[3] - bounds[1]) < gs.width * gs.height * 0.75) {
        this.clear(gt);
        this.draw(gt, gs, gs, 7, 0, 0, 0, 0, bounds);
        gt.contentBounds = [bounds[0], bounds[1], bounds[2], bounds[3]];
        return;
      }
    }
    this.draw(gt, gs, gs, 7, 0);
  }

  /** Tint the expanded silhouette once, even where neighboring samples overlap. */
  outline(target: GPUSurface, source: GPUSurface, radius: number, square: boolean, color: readonly number[], sharp = false, intermediate?: GPUSurface): void {
    if (!Number.isInteger(radius) || radius < 1 || radius > 16 || color.length !== 4 || target.width !== source.width || target.height !== source.height) throw new Error('Invalid outline');
    const gt = target as GLSurface, gs = source as GLSurface;
    const srcBounds = !this.filterRegions ? gs.contentBounds : undefined;
    if (srcBounds && isEmptyBounds(srcBounds)) {
      this.clear(gt);
      return;
    }
    let scissorBounds: SurfaceBounds | undefined;
    if (srcBounds) {
      const expanded = finishSpriteBounds(
        [srcBounds[0] - radius, srcBounds[1] - radius, srcBounds[2] + radius, srcBounds[3] + radius],
        gs.width, gs.height,
      );
      if ((expanded[2] - expanded[0]) * (expanded[3] - expanded[1]) < gs.width * gs.height * 0.75) {
        scissorBounds = expanded;
      }
    }
    const gl = this.gl;
    if (scissorBounds) this.clear(gt);
    this.useComposite(1);
    gl.uniform4f(this.uniforms.effectColor, color[0], color[1], color[2], color[3]);
    gl.uniform1i(this.uniforms.radius, radius);
    if (square && radius >= 2) {
      // Always use a compositor-private scratch texture for mode 2/3 IEEE-754 float-packed
      // coverage bytes so outline intermediates never leak into GLPlaneGraph's shared pool.
      const ownScratch = typeof this.takeScratch === 'function';
      const scratch = ownScratch ? this.takeScratch(source.width, source.height) : (intermediate as GLSurface);
      try {
        if (scissorBounds && srcBounds) {
          // Mode 2 encodes horizontal coverage 0.0 (transparent) as IEEE-754 0x00000000 -> RGBA (0, 0, 0, 0).
          this.clear(scratch, [0, 0, 0, 0]);
          const horizBox = finishSpriteBounds(
            [scissorBounds[0], srcBounds[1], scissorBounds[2], srcBounds[3]],
            gs.width, gs.height,
          );
          this.draw(scratch, gs, gs, 4, 2, 0, Number(sharp), 0, horizBox);
          this.draw(gt, gs, scratch, 4, 3, 0, Number(sharp), 0, scissorBounds);
          gt.contentBounds = scissorBounds;
        } else {
          this.draw(scratch, gs, gs, 4, 2, 0, Number(sharp));
          this.draw(gt, gs, scratch, 4, 3, 0, Number(sharp));
        }
      } finally { if (ownScratch) this.releaseScratch(scratch); }
      return;
    }
    this.draw(gt, gs, gs, 4, square ? 1 : 0, 0, sharp ? 1 : 0, 0, scissorBounds);
    if (scissorBounds) gt.contentBounds = scissorBounds;
  }

  /** Gaussian shadow approximation, with offsets in BYOND's upward Y axis. */
  shadow(target: GPUSurface, scratch: GPUSurface, source: GPUSurface, blur: number, x: number, y: number, color: readonly number[], offset = 0, scratch2?: GPUSurface, fieldOnly = false): void {
    const gt = target as GLSurface, g1 = scratch as GLSurface, gs = source as GLSurface;
    if (!Number.isFinite(blur) || blur < 0 || blur > 32 || !Number.isFinite(x) || !Number.isFinite(y) || color.length !== 4 ||
        [gt, g1].some(s => s.width !== gs.width || s.height !== gs.height)) throw new Error('Invalid shadow');
    const gl = this.gl, sigma = blur / 2;
    const growOffset = Math.max(0, Math.min(16, Math.ceil(offset)));
    const useHalfRes = !this.filterRegions && (
      (blur >= 3 && growOffset === 0 && !fieldOnly && gs.width >= 480 && gs.height >= 360)
      || (growOffset > 0 && gs.width >= 32 && gs.height >= 32 && (gs.width * gs.height >= 262_144 || growOffset > 2))
    );
    if (useHalfRes) {
      const hw = Math.max(1, Math.ceil(gs.width / 2)), hh = Math.max(1, Math.ceil(gs.height / 2));
      const halfA = this.takeScratch(hw, hh), halfB = this.takeScratch(hw, hh);
      const halfSigma = sigma / 2;
      const hx = x / 2, hy = y / 2;
      const integerOffset = Number.isInteger(hx) && Number.isInteger(hy);
      gl.bindSampler(0, this.linearSampler);
      try {
        this.useComposite(1);
        this.draw(halfA, gs, gs, 11, 1);
        let alphaHalf = halfA;
        let blurH = halfB;
        if (growOffset > 0) {
          gl.uniform1i(this.uniforms.radius, Math.max(1, Math.min(8, Math.ceil(growOffset / 2))));
          this.draw(halfB, halfA, gs, 11, 0);
          alphaHalf = halfB;
          blurH = halfA;
        }
        gl.uniform1f(this.uniforms.gaussianRatio, gaussianRatio(halfSigma));
        gl.uniform1i(this.uniforms.radius, halfSigma > 0 ? Math.min(Math.ceil(halfSigma * 3), Math.max(hw, hh)) : 0);
        gl.uniform2f(this.uniforms.shadowOffset, hx, hy);
        gl.uniform4f(this.uniforms.effectColor, color[0], color[1], color[2], color[3]);
        this.draw(blurH, alphaHalf, gs, 5, 0, 0, 1);
        this.draw(alphaHalf, blurH, gs, 6, 1, 0, Number(integerOffset));
        this.draw(gt, alphaHalf, gs, 6, 2, 0, Number(fieldOnly));
      } finally {
        gl.bindSampler(0, null);
        this.releaseScratch(halfB);
        this.releaseScratch(halfA);
      }
      return;
    }
    let alphaSrc = gs;
    let temp: GLSurface | null = null;
    if (growOffset > 0) {
      temp = (scratch2 as GLSurface | undefined) ?? this.takeScratch(gs.width, gs.height);
      this.useComposite(1);
      gl.uniform1i(this.uniforms.radius, growOffset);
      this.draw(temp, gs, gs, 11, 0);
      alphaSrc = temp;
    }
    this.useComposite(1); gl.uniform1f(this.uniforms.gaussianRatio, gaussianRatio(sigma)); gl.uniform1i(this.uniforms.radius, sigma > 0 ? Math.min(Math.ceil(sigma * 3), Math.max(gs.width, gs.height)) : 0);
    gl.uniform2f(this.uniforms.shadowOffset, x, y); gl.uniform4f(this.uniforms.effectColor, color[0], color[1], color[2], color[3]);
    const integerOffset = Number.isInteger(x) && Number.isInteger(y);
    gl.bindSampler(0, this.linearSampler);
    try {
      this.draw(g1, alphaSrc, gs, 5, 0, 0, 1);
      this.draw(gt, g1, gs, 6, Number(fieldOnly), 0, Number(integerOffset));
    } finally {
      gl.bindSampler(0, null);
    }
    if (temp && temp !== scratch2) this.releaseScratch(temp);
  }

  blur(target: GPUSurface, scratch: GPUSurface, source: GPUSurface, size: number): void {
    const gt = target as GLSurface, g1 = scratch as GLSurface, gs = source as GLSurface;
    const { radius, ratio, total } = blurKernel(size, gs.width, gs.height);
    if (size <= 0) {
      this.color(gt, gs, IDENTITY_COLOR);
      return;
    }
    const gl = this.gl;
    this.useComposite(1);
    gl.uniform1f(this.uniforms.gaussianRatio, ratio);
    gl.uniform1f(this.uniforms.totalWeight, total);
    gl.uniform1i(this.uniforms.radius, radius);
    this.draw(g1, gs, gs, 9, 0);
    this.draw(gt, g1, gs, 9, 1);
  }

  bloom(target: GPUSurface, source: GPUSurface, scratchA: GPUSurface, scratchB: GPUSurface, threshold: readonly [number, number, number], size: number, offset: number, alpha: number, fieldOnly = false): void {
    const gt = target as GLSurface, gs = source as GLSurface, gA = scratchA as GLSurface, gB = scratchB as GLSurface;
    const gl = this.gl;
    const grow = Math.min(32, Math.max(0, Math.ceil(offset)));
    if (size >= 2 && !this.filterRegions && gs.width >= 480 && gs.height >= 360) {
      const hw = Math.max(1, Math.ceil(gs.width / 2)), hh = Math.max(1, Math.ceil(gs.height / 2));
      const halfA = this.takeScratch(hw, hh), halfB = this.takeScratch(hw, hh);
      const { radius, ratio, total } = blurKernel(size / 2, hw, hh);
      try {
        this.useComposite(1);
        gl.uniform4f(this.uniforms.filterParams0, threshold[0], threshold[1], threshold[2], 0);
        gl.uniform1i(this.uniforms.radius, grow);
        this.draw(halfA, gs, gs, 8, 2);

        this.useComposite(1);
        gl.uniform1f(this.uniforms.gaussianRatio, ratio);
        gl.uniform1f(this.uniforms.totalWeight, total);
        gl.uniform1i(this.uniforms.radius, radius);
        gl.bindSampler(0, this.linearSampler);
        try {
          this.draw(halfB, halfA, halfA, 9, 0, 0, 3);
          this.draw(halfA, halfB, halfB, 9, 1, 0, 3);
          this.useComposite(1);
          gl.uniform4f(this.uniforms.filterParams0, 0, 0, 0, Math.max(0, Math.min(255, alpha)) / 255);
          this.draw(gt, halfA, gs, 10, Number(fieldOnly));
        } finally {
          gl.bindSampler(0, null);
        }
      } finally {
        this.releaseScratch(halfB);
        this.releaseScratch(halfA);
      }
      return;
    }
    this.useComposite(1);
    gl.uniform4f(this.uniforms.filterParams0, threshold[0], threshold[1], threshold[2], 0);
    gl.uniform1i(this.uniforms.radius, grow);
    this.draw(gA, gs, gs, 8, size > 0 ? 1 : 0);

    const { radius, ratio, total } = blurKernel(size, gs.width, gs.height);
    let glow = gA;
    if (size > 0) {
      glow = this.regionBloomGlow ?? gA;
      this.useComposite(1);
      gl.uniform1f(this.uniforms.gaussianRatio, ratio);
      gl.uniform1f(this.uniforms.totalWeight, total);
      gl.uniform1i(this.uniforms.radius, radius);
      gl.bindSampler(0, this.linearSampler);
      try {
        this.draw(gB, gA, gA, 9, 0, 0, 3);
        this.draw(glow, gB, gB, 9, 1, 0, 1);
      } finally {
        gl.bindSampler(0, null);
      }
    }

    this.useComposite(1);
    gl.uniform4f(this.uniforms.filterParams0, 0, 0, 0, Math.max(0, Math.min(255, alpha)) / 255);
    this.draw(gt, glow, gs, 10, Number(fieldOnly));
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
        this.regionBloomGlow = glow as GLSurface;
        this.bloom(target, source, first, second, filter.threshold, filter.size, filter.offset, filter.alpha, fieldOnly);
      } else {
        this.blur(target, first, source, filter.size);
      }
    } finally {
      this.regionBloomGlow = undefined;
      this.filterRegions = undefined;
    }
  }

  effect(target: GPUSurface, source: GPUSurface, filter: GPUPlaneFilter, isPlane = true): void {
    const gt = target as GLSurface, gs = source as GLSurface;
    const gl = this.gl;
    this.useComposite(1);
    if (filter.type === 'wave') {
      gl.uniform4f(this.uniforms.filterParams0, filter.x, filter.y, filter.size, filter.offset);
      this.draw(gt, gs, gs, 12, 0, 0, filter.flags, isPlane ? 1 : 0);
    } else if (filter.type === 'ripple') {
      gl.uniform4f(this.uniforms.filterParams0, filter.x, filter.y, filter.size, filter.repeat);
      gl.uniform4f(this.uniforms.filterParams1, filter.radius, filter.falloff, 0, 0);
      this.draw(gt, gs, gs, 13, 0, 0, filter.flags, isPlane ? 1 : 0);
    } else if (filter.type === 'rays') {
      gl.uniform4f(this.uniforms.effectColor, filter.color[0], filter.color[1], filter.color[2], filter.color[3]);
      gl.uniform4f(this.uniforms.filterParams0, filter.x, filter.y, filter.size, filter.offset);
      gl.uniform4f(this.uniforms.filterParams1, filter.density, filter.threshold, filter.factor, 0);
      this.draw(gt, gs, gs, 14, 0, 0, filter.flags, isPlane ? 1 : 0);
    } else if (filter.type === 'angular_blur' || filter.type === 'radial_blur' || filter.type === 'motion_blur') {
      const op = filter.type === 'angular_blur' ? 15 : filter.type === 'radial_blur' ? 16 : 17;
      gl.uniform4f(this.uniforms.filterParams0, filter.x, filter.y, 'size' in filter ? filter.size : 1, 0);
      this.draw(gt, gs, gs, op, 0, 0, 0, isPlane ? 1 : 0);
    }
  }

  private drawPost(target: WebGLFramebuffer | null, size: MapSize, source: GLSurface, auxiliary: GLSurface, operation: number, flags: number, giScale?: number, walls?: import('./gpu-types.js').WallTransform, elapsedSeconds?: number): void {
    const gl = this.gl;
    if (gl.isContextLost()) throw new Error('WebGL context lost');
    gl.disable(gl.BLEND);
    let program = this.qualityProgram, uniforms = this.qualityUniforms;
    const entry = ultraEntry[operation as PostPass];
    if (entry) {
      let post = this.ultraPrograms.get(operation);
      if (!post) {
        program = this.makeUltraProgram(entry);
        uniforms = {};
        for (const name of ['src', 'dst', 'mode', 'operation', 'premultiplied', 'auxPremultiplied', 'pixelScale', 'wallTransform']) uniforms[name] = gl.getUniformLocation(program, name);
        gl.useProgram(program);
        gl.uniform1i(uniforms.src, 0);
        gl.uniform1i(uniforms.dst, 1);
        post = { program, uniforms };
        this.ultraPrograms.set(operation, post);
      }
      ({ program, uniforms } = post);
    }
    gl.useProgram(program);
    gl.bindVertexArray(this.quadVao);
    gl.bindFramebuffer(gl.FRAMEBUFFER, target);
    gl.viewport(0, 0, size.width, size.height);
    gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, source.texture);
    gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, auxiliary.texture);
    gl.uniform1i(uniforms.operation, operation);
    gl.uniform1i(uniforms.mode, flags);
    gl.uniform1i(uniforms.premultiplied, postEncoding(source));
    if (entry) gl.uniform1i(uniforms.auxPremultiplied, postEncoding(auxiliary));
    if (giScale !== undefined || operation === PostPass.Transport || operation === PostPass.Plate) {
      const scale = giScale ?? (operation === PostPass.Transport ? (flags & 4 ? .5 : 1) : (flags & 2 ? 2 : 1));
      gl.uniform2f(uniforms.pixelScale, scale, elapsedSeconds ?? scale);
    }
    if (walls) gl.uniform4f(uniforms.wallTransform, ...walls);
    if (operation === 20 || operation === PostPass.Upscale) gl.uniform2f(uniforms.pixelScale,
      sharpScale(source.width, size.width), sharpScale(source.height, size.height));
    gl.bindSampler(0, operation ? this.linearSampler : null);
    gl.bindSampler(1, this.linearSampler);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    gl.bindSampler(0, null); gl.bindSampler(1, null);
  }

  post(target: GPUSurface, source: GPUSurface, auxiliary: GPUSurface, pass: PostPass, flags = 0, giScale?: number, walls?: import('./gpu-types.js').WallTransform, elapsedSeconds?: number): void {
    const surface = target as GLSurface;
    this.drawPost(this.fbo(surface), target, source as GLSurface, auxiliary as GLSurface, pass, flags, giScale, walls, elapsedSeconds);
    this.markWritten(surface);
    surface.contentBounds = undefined;
    target.premultiplied = false;
    target.opaque = false;
  }

  fogOfWar(target: GPUSurface, source: GPUSurface, fog: import('./gpu-types.js').GPUFogSpec): void {
    const gl = this.gl;
    const logicalW = fog.logicalWidth ?? source.width;
    const logicalH = fog.logicalHeight ?? source.height;
    const isDiscrete = this.gpuInfo.tier === 'discrete';
    const baseScale = isDiscrete ? 0.625 : 0.5;
    const maxDim = isDiscrete ? 640 : 512;
    const maskScale = Math.min(baseScale, maxDim / Math.max(1, logicalW, logicalH));
    const maskW = Math.max(1, Math.round(logicalW * maskScale));
    const maskH = Math.max(1, Math.round(logicalH * maskScale));
    if (!this.fogVisSurface || this.fogVisSurface.width !== maskW || this.fogVisSurface.height !== maskH) {
      if (this.fogVisSurface) this.destroy(this.fogVisSurface);
      this.fogVisSurface = this.create(maskW, maskH);
      this.fogVisKey = '';
    }
    const padY = fog.padY ?? fog.padPx;
    const nextVisKey = fog.gridVersion
      ? `${fog.gridVersion}|${maskW}x${maskH}|${logicalW}x${logicalH}|${fog.cols}x${fog.rows}|${fog.mode}|${fog.eyeX.toFixed(4)},${fog.eyeY.toFixed(4)}|${fog.padPx.toFixed(2)},${padY.toFixed(2)}`
      : '';
    this.useComposite(2);
    gl.uniform4f(this.uniforms.sourceBounds, logicalW, logicalH, 0, 0);
    gl.uniform4f(this.uniforms.filterParams0, fog.eyeX, fog.eyeY, fog.padPx, padY);
    gl.uniform4f(this.uniforms.filterParams1, fog.cols, fog.rows, fog.mode, 4);
    gl.uniform1i(this.uniforms.preserveTransparent, 1);
    // Pass 1: trace deterministic noise-free visibility mask (skipped when grid & camera are unchanged).
    if (!nextVisKey || this.fogVisKey !== nextVisKey) {
      this.draw(this.fogVisSurface, source as GLSurface, fog.grid as GLSurface, 19, 0, 0, 0, 1, undefined);
      this.fogVisKey = nextVisKey;
    }
    // Pass 2: smoothstep-UV bilinear upsample of the visibility mask over the full-res world plate.
    gl.bindSampler(1, this.linearSampler);
    try {
      this.draw(target as GLSurface, source as GLSurface, this.fogVisSurface, 19, 1, 0, 0, 1, undefined);
    } finally {
      gl.bindSampler(1, null);
    }
  }

  /** Sliding GPU fence window prevents Chromium/ANGLE from queueing 4+ frames
   * ahead on integrated GPUs and stalling SwapBuffers for 100-150ms. */
  canPresentFrame(): boolean {
    const gl = this.gl;
    if (gl.isContextLost() || typeof gl.fenceSync !== 'function' || typeof gl.getSyncParameter !== 'function') return true;
    this.trackPresentations = true;
    const now = performance.now();
    while (this.presentFences.length) {
      const head = this.presentFences[0];
      const status = gl.getSyncParameter(head.sync, gl.SYNC_STATUS);
      if (status === gl.SIGNALED || status === null || now - head.at > 250) {
        gl.deleteSync(head.sync);
        this.presentFences.shift();
      } else {
        break;
      }
    }
    const maxInFlight = this.gpuInfo.tier === 'discrete' ? 4 : 3;
    return this.presentFences.length < maxInFlight;
  }

  /** Present directly to the physical backbuffer. Maptext planes can already be physical. */
  present(source: GPUSurface, size: MapSize = source, sharp = false, pass?: PostPass, flags = 0, auxiliary = source): void {
    if (this.canvas.width !== size.width) this.canvas.width = size.width;
    if (this.canvas.height !== size.height) this.canvas.height = size.height;
    this.drawPost(null, size, source as GLSurface, auxiliary as GLSurface, pass ?? (sharp ? 20 : 0), flags);
    if (this.trackPresentations && typeof this.gl.fenceSync === 'function') {
      const sync = this.gl.fenceSync(this.gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
      if (sync) {
        this.presentFences.push({ sync, at: performance.now() });
        this.gl.flush();
      }
    }
  }

  /** x/y are BYOND offsets from the centered mask, in pixels. */
  mask(target: GPUSurface, mask: GPUSurface, destination: GPUSurface, x = 0, y = 0, inverse = false, swap = false, damage?: SurfaceBounds): void {
    const gl = this.gl;
    this.useComposite(0);
    gl.uniform4f(this.uniforms.maskBounds, ((target.width - mask.width) / 2 + x) / target.width,
      ((target.height - mask.height) / 2 + y) / target.height, mask.width / target.width, mask.height / target.height);
    const flags = (inverse ? 1 : 0) | (swap ? 2 : 0);
    this.draw(target as GLSurface, mask as GLSurface, destination as GLSurface, 2, inverse ? 1 : 0, 0, flags, 0, damage);
  }

  /** x/y are BYOND offsets from the centered displacement map, in pixels. */
  displace(target: GPUSurface, map: GPUSurface, destination: GPUSurface, x: number, y: number, size: number, flags = 0, mapUV?: GPUTextureRegion['uv']): void {
    const gl = this.gl;
    const [sx, sy, w, h] = displacementRegion(map, mapUV);
    this.useComposite(1);
    gl.uniform4f(this.uniforms.maskBounds, (target.width - w) / 2 + x, (target.height - h) / 2 + y, w, h);
    gl.uniform4f(this.uniforms.filterParams1, sx, sy, 0, 0);
    gl.uniform4f(this.uniforms.filterParams0, size, 0, 0, 0);
    this.draw(target as GLSurface, map as GLSurface, destination as GLSurface, 18, 0, 0, flags);
  }

  /** Readback is intended for verification, not the rendering loop. */
  read(surface: GPUSurface): Uint8Array {
    const gs = surface as GLSurface;
    const gl = this.gl, pixels = new Uint8Array(gs.width * gs.height * 4);
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo(gs));
    gl.readPixels(0, 0, gs.width, gs.height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    return pixels;
  }

  readAsync(surface: GPUSurface): Promise<Uint8Array> {
    return Promise.resolve(this.read(surface));
  }
}

/** Sample straight-alpha Canvas pixels in pixel-center coordinates. Accumulate
 * premultiplied channels so invisible RGB cannot pull color across an edge. */
function sampleCanvas(data: ImageData, x: number, y: number, out: Float64Array): void {
  const { width, height } = data;
  x = Math.min(width - 1, Math.max(0, x - 0.5));
  y = Math.min(height - 1, Math.max(0, y - 0.5));
  const ix = Math.floor(x), iy = Math.floor(y);
  const fx = x - ix, fy = y - iy;
  out.fill(0);
  for (let row = 0; row < 2; row++) {
    for (let col = 0; col < 2; col++) {
      const i = (Math.min(iy + row, height - 1) * width + Math.min(ix + col, width - 1)) * 4;
      const a = (col ? fx : 1 - fx) * (row ? fy : 1 - fy) * data.data[i + 3] / 255;
      for (let c = 0; c < 3; c++) out[c] += a * data.data[i + c];
      out[3] += a;
    }
  }
}

/** Canvas counterpart of the displacement shader. map contains just the
 * selected icon cell or render source. Positive BYOND y moves the map up. */
export function displaceCanvas(ctx: CanvasRenderingContext2D, map: ImageData | HTMLCanvasElement, x = 0, y = 0, size = 32, flags = 0): void {
  const { width, height } = ctx.canvas;
  if (!width || !height || !map.width || !map.height || ![x, y, size].every(Number.isFinite)) return;
  const overlay = !!(flags & 1);
  if (size === 0 && !overlay) return;
  if ('getContext' in map) {
    const source = map.getContext('2d');
    if (!source) return;
    map = source.getImageData(0, 0, map.width, map.height);
  }
  const src = ctx.getImageData(0, 0, width, height), out = ctx.createImageData(width, height);
  const left = (width - map.width) / 2 + x, top = (height - map.height) / 2 - y;
  const pixel = new Float64Array(4);
  // A small icon only affects its rectangle. FILTER_OVERLAY also composites
  // unchanged pixels over their originals, which matters for translucent art.
  let x0 = 0, y0 = 0, x1 = width, y1 = height;
  if (!overlay) {
    x0 = Math.max(0, Math.ceil(left - 0.5)); x1 = Math.min(width, Math.ceil(left + map.width - 0.5));
    y0 = Math.max(0, Math.ceil(top - 0.5)); y1 = Math.min(height, Math.ceil(top + map.height - 0.5));
    if (x0 >= x1 || y0 >= y1) return;
    out.data.set(src.data);
  }
  for (let row = y0; row < y1; row++) {
    for (let col = x0; col < x1; col++) {
      let sx = col + 0.5, sy = row + 0.5;
      const mx = sx - left, my = sy - top;
      const i = (row * width + col) * 4;
      if (mx >= 0 && mx < map.width && my >= 0 && my < map.height) {
        sampleCanvas(map, mx, my, pixel);
        sx += (pixel[0] - 128 * pixel[3]) * size / 128;
        sy += (pixel[1] - 128 * pixel[3]) * size / 128;
      }
      if (sx < 0 || sy < 0 || sx > width || sy > height) pixel.fill(0);
      else sampleCanvas(src, sx, sy, pixel);
      const background = overlay ? src.data[i + 3] / 255 * (1 - pixel[3]) : 0;
      const alpha = pixel[3] + background;
      for (let c = 0; c < 3; c++) out.data[i + c] = alpha ? (pixel[c] + src.data[i + c] * background) / alpha : 0;
      out.data[i + 3] = alpha * 255;
    }
  }
  ctx.putImageData(out, 0, 0);
}
