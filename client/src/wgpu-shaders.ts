import { BLOOM_COVERAGE_WGSL } from './wgpu-local-filters.js';
// WGSL render and compute shaders for WebGPUCompositor.
// Offscreen textures store row 0 at the bottom (+Y up, matching BYOND & WebGL).

export const SPRITE_WGSL = /* wgsl */ `
struct Instance {
  corners: array<f32,12>,
  uv: vec4f,
  params: vec4f,
}
struct Record { matrix: mat4x4f, offset: vec4f }
struct VertexOut {
  @builtin(position) position: vec4f,
  @location(0) uv: vec2f,
  @location(1) @interpolate(flat) params: vec4f,
}
@group(0) @binding(0) var<storage,read> instances: array<Instance>;
@group(0) @binding(1) var<storage,read> records: array<Record>;
@group(0) @binding(2) var spriteSamp: sampler;
${Array.from({length:8}, (_,i) => `@group(0) @binding(${3+i}) var tex${i}: texture_2d<f32>;`).join('\n')}

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, @builtin(instance_index) idx: u32) -> VertexOut {
  let corner = array<u32,6>(0,1,2,2,1,3)[vertex];
  let i = corner*3u;
  let p = instances[idx];
  let rect = p.uv;
  var out: VertexOut;
  out.position = vec4f(p.corners[i], -p.corners[i+1u], 0.0, p.corners[i+2u]);
  out.uv = vec2f(select(rect.x,rect.z,(corner & 1u)!=0u),select(rect.y,rect.w,corner>=2u));
  out.params = p.params;
  return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4f {
  if (in.params.w >= 0.0) {
    let clip = records[u32(in.params.w)].matrix;
    let point = in.position.xy - clip[0].xy;
    let q = vec2f(dot(point,clip[1].xy),dot(point,clip[1].zw));
    if (any(q < vec2f(0)) || any(q > vec2f(1))) { discard; }
  }
  let flags = u32(in.params.y);
  var c: vec4f;
  switch (flags >> 2u) {
    ${Array.from({length:8}, (_,i) => `case ${i}u: { c = textureSampleLevel(tex${i}, spriteSamp, in.uv, 0.0); }`).join('\n')}
    default: { discard; }
  }
  let premul = (flags & 2u) != 0u;
  let hasMatrix = in.params.z >= 0.0;
  if (premul && !hasMatrix) {
    return vec4<f32>(c.rgb * in.params.x, c.a * in.params.x);
  }
  if (premul) {
    let rgb = select(vec3<f32>(0.0), floor(clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.5) / 255.0, c.a > 0.0);
    c = vec4<f32>(rgb, c.a);
  }
  if (hasMatrix) {
    let rec = records[u32(in.params.z)];
    c = floor(clamp(rec.matrix * c + rec.offset, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0 + 0.5) / 255.0;
  }
  let a = c.a * in.params.x;
  return vec4<f32>(c.rgb * a, a);
}
`;

export const POST_BINDINGS_WGSL = /* wgsl */ `
struct FilterParams {
  m0: vec4<f32>,
  m1: vec4<f32>,
  m2: vec4<f32>,
  m3: vec4<f32>,
  mo: vec4<f32>,
  bounds: vec4<f32>,      // sourceBounds or maskBounds
  effectColor: vec4<f32>,
  // i0 = [op, mode, srcPremul, dstPremul]
  i0: vec4<i32>,
  // i1 = [preserveTransparent, space, flags, isPlane]
  i1: vec4<i32>,
  // f0 = [p0, p1, p2, p3], f1 = [p4, p5, p6, p7]
  f0: vec4<f32>,
  f1: vec4<f32>,
}

@group(0) @binding(0) var srcTex: texture_2d<f32>;
@group(0) @binding(1) var dstTex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var linSamp: sampler;
@group(0) @binding(4) var<uniform> u: FilterParams;

struct VsOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
}

@vertex
fn vs_offscreen(@builtin(vertex_index) idx: u32) -> VsOut {
  var coords = array<vec2<f32>, 4>(
    vec2<f32>(-1.0, -1.0),
    vec2<f32>( 1.0, -1.0),
    vec2<f32>(-1.0,  1.0),
    vec2<f32>( 1.0,  1.0)
  );
  let p = coords[idx];
  var out: VsOut;
  // Invert Y for offscreen targets so uv.y = 0 maps to bottom row texel 0.
  out.pos = vec4<f32>(p.x, -p.y, 0.0, 1.0);
  out.uv = (p + 1.0) * 0.5;
  return out;
}

@vertex
fn vs_present(@builtin(vertex_index) idx: u32) -> VsOut {
  var coords = array<vec2<f32>, 4>(
    vec2<f32>(-1.0, -1.0),
    vec2<f32>( 1.0, -1.0),
    vec2<f32>(-1.0,  1.0),
    vec2<f32>( 1.0,  1.0)
  );
  let p = coords[idx];
  var out: VsOut;
  // Present writes directly to the top-down browser swapchain.
  out.pos = vec4<f32>(p.x, p.y, 0.0, 1.0);
  out.uv = (p + 1.0) * 0.5;
  return out;
}

`;

export const POST_SAMPLE_WGSL = /* wgsl */ `
fn srgbToLinear(c: vec3f) -> vec3f {
  return select(pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}
fn linearToSrgb(c: vec3f) -> vec3f {
  return select(1.055 * pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}
fn wallAt(q: vec2f) -> f32 {
  let cell: vec2i = vec2i(floor((q * u.f1.xy - u.f1.zw) / 32.0));
  return textureLoad(dstTex, clamp(cell, vec2i(0), vec2i(textureDimensions(dstTex))-1), 0).g;
}
fn straightTexel(c: vec4f, encoding: i32) -> vec4f {
  if (encoding == 0) { return c; }
  var rgb = select(vec3f(0), clamp(c.rgb / c.a, vec3f(0), vec3f(1)), c.a > 0.0);
  if (encoding == 2) { rgb = floor(rgb * 255.0 + 0.5) / 255.0; }
  return vec4f(rgb, c.a);
}
fn sampleStraight(tex: texture_2d<f32>, q: vec2f, encoding: i32) -> vec4f {
  if (encoding != 2) { return straightTexel(textureSampleLevel(tex, linSamp, q, 0.0), encoding); }
  let dims = vec2i(textureDimensions(tex));
  let hi = dims - vec2i(1);
  let p = q * vec2f(dims) - 0.5;
  let lo = vec2i(floor(p));
  let f = fract(p);
  let a = straightTexel(textureLoad(tex, clamp(lo, vec2i(0), hi), 0), 2);
  let b = straightTexel(textureLoad(tex, clamp(lo + vec2i(1,0), vec2i(0), hi), 0), 2);
  let c = straightTexel(textureLoad(tex, clamp(lo + vec2i(0,1), vec2i(0), hi), 0), 2);
  let d = straightTexel(textureLoad(tex, clamp(lo + vec2i(1,1), vec2i(0), hi), 0), 2);
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}
`;

export const COMPOSITE_WGSL = POST_BINDINGS_WGSL + POST_SAMPLE_WGSL + /* wgsl */ `
fn unpremul(c: vec4<f32>, isPremul: bool) -> vec4<f32> {
  if (!isPremul) { return c; }
  let rgb = select(vec3<f32>(0.0), floor(clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.5) / 255.0, c.a > 0.0);
  return vec4<f32>(rgb, c.a);
}

fn hueToRgb(hNorm: f32) -> vec3<f32> {
  let h = (hNorm - floor(hNorm)) * 6.0;
  return vec3<f32>(
    clamp(abs(h - 3.0) - 1.0, 0.0, 1.0),
    clamp(2.0 - abs(h - 2.0), 0.0, 1.0),
    clamp(2.0 - abs(h - 4.0), 0.0, 1.0)
  );
}

fn rgbToSpace(rgb: vec3<f32>, space: i32) -> vec3<f32> {
  let mx = max(rgb.r, max(rgb.g, rgb.b));
  let mn = min(rgb.r, min(rgb.g, rgb.b));
  let ch = mx - mn;
  var h: f32 = 0.0;
  if (ch > 1e-6) {
    if (mx == rgb.r) {
      var seg = (rgb.g - rgb.b) / ch;
      seg = seg - 6.0 * floor(seg / 6.0);
      h = seg / 6.0;
    } else if (mx == rgb.g) {
      h = ((rgb.b - rgb.r) / ch + 2.0) / 6.0;
    } else {
      h = ((rgb.r - rgb.g) / ch + 4.0) / 6.0;
    }
  }
  if (space == 1) {
    return vec3<f32>(h, select(0.0, ch / mx, mx > 1e-6), mx);
  }
  if (space == 2) {
    let l = 0.5 * (mx + mn);
    let d = 1.0 - abs(2.0 * l - 1.0);
    return vec3<f32>(h, select(0.0, ch / d, ch > 1e-6 && d > 1e-6), l);
  }
  let luma = vec3<f32>(0.299, 0.587, 0.114);
  let pure = hueToRgb(h);
  let y = dot(rgb, luma);
  let py = dot(pure, luma);
  var c: f32 = 0.0;
  if (ch > 1e-6) {
    if (y < py && py > 1e-6) { c = select(0.0, ch * py / y, y > 1e-6); }
    else if (1.0 - y > 1e-6 && 1.0 - py > 1e-6) { c = ch * (1.0 - py) / (1.0 - y); }
  }
  return vec3<f32>(h, c, y);
}

fn spaceToRgb(hsv: vec3<f32>, space: i32) -> vec3<f32> {
  let h = hsv.x - floor(hsv.x);
  let s = clamp(hsv.y, 0.0, 1.0);
  let v = clamp(hsv.z, 0.0, 1.0);
  let hue = hueToRgb(h);
  if (space == 1) {
    return ((hue - 1.0) * s + 1.0) * v;
  }
  if (space == 2) {
    let c = (1.0 - abs(2.0 * v - 1.0)) * s;
    return (hue - 0.5) * c + v;
  }
  let luma = vec3<f32>(0.299, 0.587, 0.114);
  let py = dot(hue, luma);
  var c = s;
  if (v < py && py > 1e-6) { c = s * v / py; }
  else if (1.0 - py > 1e-6) { c = s * (1.0 - v) / (1.0 - py); }
  return (hue - py) * c + v;
}

fn sampleBilinearTexel(px: vec2<f32>, lo: vec2<i32>, hi: vec2<i32>, premul: bool) -> vec4<f32> {
  let p0 = vec2<i32>(floor(px));
  let f = px - vec2<f32>(p0);
  let c00 = unpremul(textureLoad(srcTex, clamp(p0, lo, hi), 0), premul);
  let c10 = unpremul(textureLoad(srcTex, clamp(p0 + vec2<i32>(1, 0), lo, hi), 0), premul);
  let c01 = unpremul(textureLoad(srcTex, clamp(p0 + vec2<i32>(0, 1), lo, hi), 0), premul);
  let c11 = unpremul(textureLoad(srcTex, clamp(p0 + vec2<i32>(1, 1), lo, hi), 0), premul);
  let pm00 = vec4<f32>(c00.rgb * c00.a, c00.a);
  let pm10 = vec4<f32>(c10.rgb * c10.a, c10.a);
  let pm01 = vec4<f32>(c01.rgb * c01.a, c01.a);
  let pm11 = vec4<f32>(c11.rgb * c11.a, c11.a);
  let pm = mix(mix(pm00, pm10, f.x), mix(pm01, pm11, f.x), f.y);
  return vec4<f32>(select(vec3<f32>(0.0), pm.rgb / pm.a, pm.a > 0.0), pm.a);
}

fn sampleBilinearUnprem(uv: vec2<f32>, idims: vec2<i32>, premul: bool) -> vec4<f32> {
  return sampleBilinearTexel(uv * vec2<f32>(idims) - 0.5, vec2<i32>(0), idims - vec2<i32>(1), premul);
}

fn sampleDstBilinearUnprem(uv: vec2<f32>, idims: vec2<i32>, premul: bool) -> vec4<f32> {
  let px = uv * vec2<f32>(idims) - 0.5;
  let p0 = vec2<i32>(floor(px));
  let f = px - vec2<f32>(p0);
  let mx = idims - vec2<i32>(1);
  let c00 = unpremul(textureLoad(dstTex, clamp(p0, vec2<i32>(0), mx), 0), premul);
  let c10 = unpremul(textureLoad(dstTex, clamp(p0 + vec2<i32>(1, 0), vec2<i32>(0), mx), 0), premul);
  let c01 = unpremul(textureLoad(dstTex, clamp(p0 + vec2<i32>(0, 1), vec2<i32>(0), mx), 0), premul);
  let c11 = unpremul(textureLoad(dstTex, clamp(p0 + vec2<i32>(1, 1), vec2<i32>(0), mx), 0), premul);
  let pm00 = vec4<f32>(c00.rgb * c00.a, c00.a);
  let pm10 = vec4<f32>(c10.rgb * c10.a, c10.a);
  let pm01 = vec4<f32>(c01.rgb * c01.a, c01.a);
  let pm11 = vec4<f32>(c11.rgb * c11.a, c11.a);
  let pm = mix(mix(pm00, pm10, f.x), mix(pm01, pm11, f.x), f.y);
  return vec4<f32>(select(vec3<f32>(0.0), pm.rgb / pm.a, pm.a > 0.0), pm.a);
}

fn hash12(p: vec2<f32>) -> f32 {
  let p3 = fract(vec3<f32>(p.xyx) * 0.1031);
  let q = p3 + dot(p3, p3.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}

@fragment
fn fs_post(in: VsOut) -> @location(0) vec4<f32> {
  let op = u.i0.x;
  let mode = u.i0.y;
  if (op >= 21) {
    if (op == 21 || op == 22 || op == 24) {
      let stepUV = 1.0 / vec2<f32>(textureDimensions(srcTex));
      var sum = vec4f(0.0);
      if (op == 24) {
        var weight = 0.0;
        let wall = wallAt(in.uv);
        for (var y=-1; y<=1; y++) {
          for (var x=-1; x<=1; x++) {
            let q = in.uv + vec2f(f32(x),f32(y))*stepUV*2.0;
            if (mode != 0 && (wallAt(q) != wall || wallAt(vec2f(q.x,in.uv.y)) != wall || wallAt(vec2f(in.uv.x,q.y)) != wall)) { continue; }
            let c = sampleStraight(srcTex,q,u.i0.z);
            let w = f32((2-abs(x))*(2-abs(y)));
            sum += vec4f(srgbToLinear(c.rgb)*c.a,c.a)*w;
            weight += w;
          }
        }
        return vec4f(linearToSrgb(sum.rgb/max(sum.a,0.00001)),sum.a/weight);
      }
      for (var i=0; i<4; i++) {
        let q = in.uv + (vec2f(f32(i & 1),f32(i >> 1))-0.5)*stepUV;
        var c = sampleStraight(srcTex,q,u.i0.z);
        if (op == 21) {
          let lin = srgbToLinear(c.rgb);
          let peak = max(lin.r,max(lin.g,lin.b));
          let chroma = peak-min(lin.r,min(lin.g,lin.b));
          let mask = select(0.0,textureSampleLevel(dstTex,linSamp,q,0.0).a,mode != 0);
          let hot = max(mask,smoothstep(0.92,1.0,peak)*smoothstep(0.1,0.35,chroma));
          c = vec4f(lin*hot*c.a,0.0);
        }
        sum += c*0.25;
      }
      return sum;
    }
    let base = straightTexel(textureSampleLevel(srcTex, samp, in.uv, 0.0), u.i0.z);
    let gain = select(0.12, 0.25, (mode & 4) != 0) * select(1.0, 0.15, (mode & 8) != 0);
    var glow = vec3f(0.0);
    if ((mode & 1) != 0) { glow = textureSampleLevel(dstTex, linSamp, in.uv, 0.0).rgb * gain; }
    var rgb = srgbToLinear(base.rgb) + glow;
    if ((mode & 2) != 0) {
      let over = max(rgb - 0.85, vec3f(0.0));
      rgb = min(rgb, vec3f(0.85)) + over / (1.0 + over / 0.15);
    }
    return vec4f(linearToSrgb(rgb), base.a);
  }
  if (op == 20) {
    let dims = vec2<f32>(textureDimensions(srcTex));
    let p = in.uv * dims;
    let edge = floor(p + 0.5);
    let coverage = clamp((p - edge) * u.f0.xy, vec2<f32>(-0.5), vec2<f32>(0.5));
    return sampleStraight(srcTex, (edge + coverage) / dims, u.i0.z);
  }
  return unpremul(textureSample(srcTex, samp, in.uv), u.i0.z != 0);
}

fn trace_fog_ray(eyeCenter: vec2<f32>, dest: vec2<f32>, fogDims: vec2<i32>, turfOnly: bool, softMovable: bool) -> f32 {
  let boxMin = vec2<f32>(0.001);
  let boxMax = vec2<f32>(fogDims) - vec2<f32>(0.001);
  let orig = clamp(eyeCenter, boxMin, boxMax);
  let seg = dest - orig;
  let tx = select(1.0, select((boxMin.x - orig.x) / seg.x, (boxMax.x - orig.x) / seg.x, seg.x > 0.0), abs(seg.x) > 1e-5);
  let ty = select(1.0, select((boxMin.y - orig.y) / seg.y, (boxMax.y - orig.y) / seg.y, seg.y > 0.0), abs(seg.y) > 1e-5);
  let tExit = clamp(min(1.0, min(tx, ty)), 0.0, 1.0);
  let clippedDest = clamp(orig + seg * tExit, boxMin, boxMax);
  let stopCell = clamp(vec2<i32>(floor(clippedDest)), vec2<i32>(0), fogDims - vec2<i32>(1));
  var c = vec2<i32>(floor(orig));
  let d = clippedDest - orig;
  let stepDir = vec2<i32>(select(-1, 1, d.x >= 0.0), select(-1, 1, d.y >= 0.0));
  let invD = vec2<f32>(
    select(1e6, 1.0 / d.x, abs(d.x) > 1e-5),
    select(1e6, 1.0 / d.y, abs(d.y) > 1e-5)
  );
  let tDelta = abs(invD);
  let nextEdge = vec2<f32>(
    select(f32(c.x), f32(c.x + 1), d.x >= 0.0),
    select(f32(c.y), f32(c.y + 1), d.y >= 0.0)
  );
  var tMax = vec2<f32>(
    select(1e6, abs((nextEdge.x - orig.x) * invD.x), abs(d.x) > 1e-5),
    select(1e6, abs((nextEdge.y - orig.y) * invD.y), abs(d.y) > 1e-5)
  );
  var movableState: i32 = 0;
  var movableExitT: f32 = 0.0;
  for (var s = 0; s < 64; s++) {
    if (c.x == stopCell.x && c.y == stopCell.y) { break; }
    if (c.x < 0 || c.y < 0 || c.x >= fogDims.x || c.y >= fogDims.y) { break; }
    if (s > 0) {
      let cell = textureLoad(dstTex, c, 0);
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
    if (tMax.x >= 1.0 && tMax.y >= 1.0) { break; }
    if (tMax.x < tMax.y) { tMax.x += tDelta.x; c.x += stepDir.x; }
    else { tMax.y += tDelta.y; c.y += stepDir.y; }
  }
  if (movableState > 0) {
    let hitPos = orig + d * movableExitT;
    let distBehind = length(dest - hitPos);
    return 1.0 - smoothstep(0.0, 0.95, distBehind);
  }
  return 1.0;
}

fn eye_aperture_origin(eyeCenter: vec2<f32>, eyeCell: vec2<i32>, fogDims: vec2<i32>, offset: vec2<f32>, turfOnly: bool) -> vec2<f32> {
  let boxMin = vec2<f32>(0.001);
  let boxMax = vec2<f32>(fogDims) - vec2<f32>(0.001);
  var p = clamp(eyeCenter + offset, boxMin, boxMax);
  let c = clamp(vec2<i32>(floor(p)), vec2<i32>(0), fogDims - vec2<i32>(1));
  let cellMin = min(eyeCenter, vec2<f32>(eyeCell) + vec2<f32>(0.02));
  let cellMax = max(eyeCenter, vec2<f32>(eyeCell) + vec2<f32>(0.98));
  var blockX = false;
  var blockY = false;
  if (c.x != eyeCell.x) {
    let cxData = textureLoad(dstTex, vec2<i32>(c.x, eyeCell.y), 0);
    if (select(cxData.r, cxData.g, turfOnly) > 0.5) {
      p.x = clamp(p.x, cellMin.x, cellMax.x);
      blockX = true;
    }
  }
  if (c.y != eyeCell.y) {
    let cyData = textureLoad(dstTex, vec2<i32>(eyeCell.x, c.y), 0);
    if (select(cyData.r, cyData.g, turfOnly) > 0.5) {
      p.y = clamp(p.y, cellMin.y, cellMax.y);
      blockY = true;
    }
  }
  let c2 = clamp(vec2<i32>(floor(p)), vec2<i32>(0), fogDims - vec2<i32>(1));
  if (c2.x != eyeCell.x || c2.y != eyeCell.y) {
    let cData = textureLoad(dstTex, c2, 0);
    if (select(cData.r, cData.g, turfOnly) > 0.5) {
      p = select(eyeCenter, clamp(p, cellMin, cellMax), !blockX && !blockY);
    }
  }
  return p;
}

// Exact CDF of C1 parabolic bell kernel W(u) = 0.75 * (1 - u^2) on u in [-1, +1].
fn fog_bell_cdf(u: f32) -> f32 {
  let t = clamp(0.5 * u + 0.5, 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}

fn fog_integrate_span(
  eyeCenter: vec2<f32>,
  eyeCell: vec2<i32>,
  dest: vec2<f32>,
  fogDims: vec2<i32>,
  perp: vec2<f32>,
  turfOnly: bool,
  softMovable: bool,
  aIn: f32,
  bIn: f32,
  vaIn: f32,
  vbIn: f32,
  refineSteps: i32,
) -> f32 {
  var a = aIn;
  var b = bIn;
  var va = vaIn;
  var vb = vbIn;
  var fa = fog_bell_cdf(a);
  var fb = fog_bell_cdf(b);
  if (abs(va - vb) <= 0.03) {
    return (fb - fa) * 0.5 * (va + vb);
  }
  var acc = 0.0;
  for (var r: i32 = 0; r < refineSteps; r++) {
    let mid = 0.5 * (a + b);
    let fm = fog_bell_cdf(mid);
    let vm = trace_fog_ray(eye_aperture_origin(eyeCenter, eyeCell, fogDims, perp * mid, turfOnly), dest, fogDims, turfOnly, softMovable);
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
fn sample_soft_fog_vis(
  eyeCenter: vec2<f32>,
  eyeCell: vec2<i32>,
  dest: vec2<f32>,
  fogDims: vec2<i32>,
  refineSteps: i32,
  turfOnly: bool,
  softMovable: bool,
) -> f32 {
  let toDest = dest - eyeCenter;
  let dist = length(toDest);
  if (dist < 1e-4) { return 1.0; }
  let perp = vec2<f32>(-toDest.y, toDest.x) * (0.34 / dist);

  let v0 = trace_fog_ray(eye_aperture_origin(eyeCenter, eyeCell, fogDims, perp * -0.96, turfOnly), dest, fogDims, turfOnly, softMovable);
  let v2 = trace_fog_ray(eyeCenter, dest, fogDims, turfOnly, softMovable);
  let v4 = trace_fog_ray(eye_aperture_origin(eyeCenter, eyeCell, fogDims, perp *  0.96, turfOnly), dest, fogDims, turfOnly, softMovable);
  if (v0 >= 0.999 && v2 >= 0.999 && v4 >= 0.999) { return 1.0; }
  if (v0 <= 0.001 && v2 <= 0.001 && v4 <= 0.001) { return 0.0; }

  let v1 = trace_fog_ray(eye_aperture_origin(eyeCenter, eyeCell, fogDims, perp * -0.48, turfOnly), dest, fogDims, turfOnly, softMovable);
  let v3 = trace_fog_ray(eye_aperture_origin(eyeCenter, eyeCell, fogDims, perp *  0.48, turfOnly), dest, fogDims, turfOnly, softMovable);
  let maxDev = max(max(abs(v0 - v2), abs(v4 - v2)), max(abs(v1 - v2), abs(v3 - v2)));
  if (maxDev <= 0.025) {
    return 0.06 * (v0 + v4) + 0.28 * (v1 + v3) + 0.32 * v2;
  }

  let visSum =
    fog_integrate_span(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable, -1.0,  -0.48, v0, v1, refineSteps) +
    fog_integrate_span(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable, -0.48,  0.0,  v1, v2, refineSteps) +
    fog_integrate_span(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable,  0.0,   0.48, v2, v3, refineSteps) +
    fog_integrate_span(eyeCenter, eyeCell, dest, fogDims, perp, turfOnly, softMovable,  0.48,  1.0,  v3, v4, refineSteps);
  return clamp(visSum, 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
  let op = u.i0.x;
  let mode = u.i0.y;
  let srcPremul = u.i0.z != 0;
  let dstPremul = u.i0.w != 0;
  var out = vec4<f32>(0.0);
  let idims = vec2<i32>(textureDimensions(srcTex, 0));
  let dims = vec2<f32>(idims);

  if (op == 0) {
    let s = unpremul(textureSampleLevel(srcTex, samp, u.bounds.xy + in.uv * u.bounds.zw, 0.0), srcPremul);
    let mat = mat4x4<f32>(u.m0, u.m1, u.m2, u.m3);
    let space = u.i1.y;
    if (space == 0) {
      out = clamp(mat * s + u.mo, vec4<f32>(0.0), vec4<f32>(1.0));
    } else {
      let cvec = vec4<f32>(rgbToSpace(s.rgb, space), s.a);
      let res = mat * cvec + u.mo;
      out = vec4<f32>(clamp(spaceToRgb(res.rgb, space), vec3<f32>(0.0), vec3<f32>(1.0)), clamp(res.a, 0.0, 1.0));
    }
  } else if (op == 1) {
    let s = unpremul(textureSampleLevel(srcTex, samp, in.uv, 0.0), srcPremul);
    let d = unpremul(textureSampleLevel(dstTex, samp, in.uv, 0.0), dstPremul);
    let sEff = vec4<f32>(s.rgb, s.a * u.f0.x);
    var a: f32 = 0.0;
    var p: vec3<f32> = vec3<f32>(0.0);
    if (mode == 2) {
      a = min(1.0, sEff.a + d.a);
      p = min(vec3<f32>(1.0), sEff.rgb * sEff.a + d.rgb * d.a);
    } else if (mode == 3) {
      a = d.a;
      p = max(vec3<f32>(0.0), d.rgb * d.a - sEff.rgb * sEff.a);
    } else if (mode == 4) {
      a = d.a;
      p = d.rgb * d.a * (vec3<f32>(1.0 - sEff.a) + sEff.rgb * sEff.a);
    } else if (mode == 5) {
      a = d.a;
      p = d.a * (sEff.rgb * sEff.a + d.rgb * (1.0 - sEff.a));
    } else {
      a = sEff.a + d.a * (1.0 - sEff.a);
      p = sEff.rgb * sEff.a + d.rgb * d.a * (1.0 - sEff.a);
    }
    out = vec4<f32>(select(vec3<f32>(0.0), clamp(p / a, vec3<f32>(0.0), vec3<f32>(1.0)), a > 0.0), a);
  } else if (op == 2) {
    let m = (in.uv - u.bounds.xy) / u.bounds.zw;
    let mSample = textureSampleLevel(srcTex, samp, clamp(m, vec2f(0), vec2f(1)), 0.0);
    let d = unpremul(textureSampleLevel(dstTex, samp, in.uv, 0.0), dstPremul);
    let inside = m.x >= 0.0 && m.y >= 0.0 && m.x <= 1.0 && m.y <= 1.0;
    var a = select(0.0, mSample.a, inside);
    if ((u.i1.z & 1) != 0) { a = 1.0 - a; }
    if ((u.i1.z & 2) != 0) {
      let col = unpremul(mSample, srcPremul);
      out = vec4<f32>(col.rgb, d.a * a);
    } else {
      out = vec4<f32>(d.rgb, d.a * a);
    }
  } else if (op == 3) {
    let sRaw = textureSampleLevel(srcTex, samp, in.uv, 0.0);
    out = vec4<f32>(select(vec3<f32>(0.0), sRaw.rgb / sRaw.a, sRaw.a > 0.0), sRaw.a);
  } else if (op == 4) {
    let sRaw = textureSampleLevel(srcTex, samp, in.uv, 0.0);
    out = select(vec4<f32>(sRaw.rgb * sRaw.a, sRaw.a), sRaw, srcPremul);
  } else if (op == 5) {
    // Wave distortion filter
    let vecP = u.f0.xy;
    let size = u.f0.z;
    let phase = u.f0.w;
    let len2 = dot(vecP, vecP);
    var disp = vec2<f32>(0.0);
    if (len2 > 1e-6) {
      let center = dims * 0.5;
      let pos = in.uv * dims - center;
      let dist = dot(pos, vecP) / len2;
      let shift = size * sin(6.2831853 * (dist - phase));
      let dir = select(vecP / sqrt(len2), vec2<f32>(-vecP.y, vecP.x) / sqrt(len2), (u.i1.z & 1) != 0);
      disp = dir * shift;
    }
    let uv2 = in.uv - disp / dims;
    let bounded = (u.i1.z & 2) != 0;
    let oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
    let sc = sampleBilinearUnprem(clamp(uv2, vec2<f32>(0.0), vec2<f32>(1.0)), idims, srcPremul);
    out = select(sc, vec4<f32>(0.0), !bounded && oob);
  } else if (op == 6) {
    // Ripple distortion filter
    let center = dims * 0.5 + u.f0.xy;
    let size = u.f0.z;
    let rep = max(1e-4, u.f0.w);
    let rad = u.f1.x;
    let falloff = u.f1.y;
    let pos = in.uv * dims - center;
    let dlen = length(pos);
    var disp = vec2<f32>(0.0);
    if (dlen > 1e-4) {
      let rp = (rad - dlen) / rep;
      let amp = size * sin(6.2831853 * rp) / (2.5 * falloff * rp * rp + 1.0);
      disp = (pos / dlen) * amp;
    }
    let uv2 = in.uv - disp / dims;
    let bounded = (u.i1.z & 2) != 0;
    let oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
    let sc = sampleBilinearUnprem(clamp(uv2, vec2<f32>(0.0), vec2<f32>(1.0)), idims, srcPremul);
    out = select(sc, vec4<f32>(0.0), !bounded && oob);
  } else if (op == 7) {
    // Rays filter
    let center = dims * 0.5 + u.f0.xy;
    let size = max(1.0, u.f0.z);
    let offset = u.f0.w;
    let density = max(1.0, u.f1.x);
    let thresh = clamp(u.f1.y, 0.0, 0.9999);
    let factor = u.f1.z;
    let pos = in.uv * dims - center;
    let dist = length(pos);
    let ang = (atan2(pos.y, pos.x) / 6.2831853 + 0.5) * density;
    let seg0 = floor(ang);
    let frac = ang - seg0;
    let seed = floor(offset);
    let t = offset - seed;
    let r0a = hash12(vec2<f32>(seg0, seed));
    let r0b = hash12(vec2<f32>(seg0, seed + 1.0));
    let r1a = hash12(vec2<f32>(seg0 + 1.0, seed));
    let r1b = hash12(vec2<f32>(seg0 + 1.0, seed + 1.0));
    let s0 = mix(r0a, r0b, t);
    let s1 = mix(r1a, r1b, t);
    let strengthRaw = mix(s0, s1, smoothstep(0.0, 1.0, frac));
    let strength = max(0.0, (strengthRaw - thresh) / (1.0 - thresh));
    let maxLen = size * mix(1.0, strength, factor);
    let rayA = clamp(1.0 - dist / max(1.0, maxLen), 0.0, 1.0) * strength * u.effectColor.a;
    let rayPremul = u.effectColor.rgb * rayA;
    let flags = u.i1.z;
    let drawMode = select(flags & 3, select(2, 1, u.i1.w != 0), (flags & 3) == 3);
    if (drawMode == 0) {
      out = vec4<f32>(u.effectColor.rgb, rayA);
    } else if (drawMode == 2) {
      let s = unpremul(textureSampleLevel(srcTex, samp, in.uv, 0.0), srcPremul);
      let a = s.a + rayA * (1.0 - s.a);
      let p = s.rgb * s.a + rayPremul * (1.0 - s.a);
      out = vec4<f32>(select(vec3<f32>(0.0), p / a, a > 0.0), a);
    } else {
      let s = unpremul(textureSampleLevel(srcTex, samp, in.uv, 0.0), srcPremul);
      let a = rayA + s.a * (1.0 - rayA);
      let p = rayPremul + s.rgb * s.a * (1.0 - rayA);
      out = vec4<f32>(select(vec3<f32>(0.0), p / a, a > 0.0), a);
    }
  } else if (op == 11) {
    // Displacement map filter (srcTex = map, dstTex = image)
    let local = in.pos.xy - u.bounds.xy;
    var pull = vec2<f32>(0.0);
    if (local.x >= 0.0 && local.x < u.bounds.z && local.y > 0.0 && local.y <= u.bounds.w) {
      let first = vec2<i32>(u.f1.xy);
      let last = first + vec2<i32>(u.bounds.zw) - vec2<i32>(1);
      let ms = sampleBilinearTexel(u.f1.xy + local - 0.5, first, last, srcPremul);
      let scale = (255.0 / 128.0) * u.f0.x * ms.a;
      pull = vec2<f32>((ms.r - (128.0 / 255.0)) * scale, -(ms.g - (128.0 / 255.0)) * scale);
    }
    let dIdims = vec2<i32>(textureDimensions(dstTex, 0));
    let uv2 = in.uv + pull / vec2<f32>(dIdims);
    let oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
    let sc = sampleDstBilinearUnprem(clamp(uv2, vec2<f32>(0.0), vec2<f32>(1.0)), dIdims, dstPremul);
    let disp = select(sc, vec4<f32>(0.0), oob);
    if ((u.i1.z & 1) != 0) {
      let d = unpremul(textureSampleLevel(dstTex, samp, in.uv, 0.0), dstPremul);
      let a = disp.a + d.a * (1.0 - disp.a);
      let p = disp.rgb * disp.a + d.rgb * d.a * (1.0 - disp.a);
      out = vec4<f32>(select(vec3<f32>(0.0), p / a, a > 0.0), a);
    } else {
      out = disp;
    }
  } else if (op == 12) {
    // 2-pass noise-free deterministic 1D-transverse + binary-refined 2D DDA Fog of War:
    //   mode == 0: compute full-logical-res (capped <=1024px) visibility mask (dstTex = fogGrid -> fogVisSurface)
    //   mode == 1: smoothstep-UV bilinear upsample of visibility mask (dstTex = fogVisSurface) over world plate (srcTex)
    let fogMode = i32(u.f1.z);
    if (mode == 1) {
      let col = unpremul(textureSampleLevel(srcTex, samp, in.uv, 0.0), srcPremul);
      let visDims = vec2<f32>(textureDimensions(dstTex, 0));
      let visP = in.uv * visDims - 0.5;
      let visF = fract(visP);
      let visSf = visF * visF * (3.0 - 2.0 * visF);
      let visUv = (floor(visP) + visSf + 0.5) / visDims;
      let vis = clamp(textureSampleLevel(dstTex, linSamp, visUv, 0.0).r, 0.0, 1.0);
      if (fogMode == 1) {
        let luma = dot(col.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let cool = mix(col.rgb, vec3<f32>(luma * 0.56, luma * 0.70, luma * 0.90), 0.74);
        let arch = mix(vec3<f32>(0.022, 0.048, 0.078), cool * 0.62, 0.72);
        let lit = mix(arch, col.rgb, mix(0.28, 1.0, vis));
        out = vec4<f32>(lit, mix(max(col.a, 0.72), col.a, vis));
      } else {
        let penumbraTint = mix(vec3<f32>(0.78, 0.86, 1.0), vec3<f32>(1.0), vis);
        out = vec4<f32>(col.rgb * penumbraTint * vis, mix(1.0, col.a, vis));
      }
    } else {
      let fogDims = vec2<i32>(i32(u.f1.x), i32(u.f1.y));
      let refineSteps = clamp(i32(u.f1.w), 2, 4);
      let wallRefineSteps = min(refineSteps, 3);
      let logicalDims = select(dims, u.bounds.xy, u.bounds.x > 0.0 && u.bounds.y > 0.0);
      let gridPos = (in.uv * logicalDims - u.f0.zw) / 32.0;
      let targetCell = clamp(vec2<i32>(floor(gridPos)), vec2<i32>(0), fogDims - vec2<i32>(1));
      let eyeCenter = u.f0.xy;
      let tCellData = textureLoad(dstTex, targetCell, 0);
      let targetOpaque = tCellData.r > 0.5;
      let targetTurfOpaque = tCellData.g > 0.5;

      var rawVis = 1.0;
      let eyeCell = clamp(vec2<i32>(floor(eyeCenter)), vec2<i32>(0), fogDims - vec2<i32>(1));
      if (targetCell.x == eyeCell.x && targetCell.y == eyeCell.y) {
        rawVis = 1.0;
      } else if (targetTurfOpaque) {
        // Trace exposed front face(s) & inner diagonal wall corners so solid walls show cleanly
        // while soft penumbras wrap organically around corners.
        let sx = select(select(0, 1, eyeCenter.x >= f32(targetCell.x + 1)), -1, eyeCenter.x <= f32(targetCell.x));
        let sy = select(select(0, 1, eyeCenter.y >= f32(targetCell.y + 1)), -1, eyeCenter.y <= f32(targetCell.y));
        let nxCell = targetCell + vec2<i32>(sx, 0);
        let nyCell = targetCell + vec2<i32>(0, sy);
        let nxInBounds = sx != 0 && nxCell.x >= 0 && nxCell.x < fogDims.x;
        let nyInBounds = sy != 0 && nyCell.y >= 0 && nyCell.y < fogDims.y;
        var nxData = vec4<f32>(1.0);
        if (nxInBounds) { nxData = textureLoad(dstTex, nxCell, 0); }
        var nyData = vec4<f32>(1.0);
        if (nyInBounds) { nyData = textureLoad(dstTex, nyCell, 0); }
        let openX = nxInBounds && nxData.g <= 0.5;
        let openY = nyInBounds && nyData.g <= 0.5;
        let hasClearFace = (openX && nxData.r <= 0.5) || (openY && nyData.r <= 0.5);
        var wVis = 0.0;
        var tracedGridPos = false;
        if (openX) {
          if (nxData.r > 0.5) {
            tracedGridPos = true;
            wVis = sample_soft_fog_vis(eyeCenter, eyeCell, gridPos, fogDims, wallRefineSteps, false, false);
          } else {
            let fx = f32(targetCell.x) + select(1.02, -0.02, sx < 0);
            let fy = clamp(gridPos.y, f32(targetCell.y) + 0.05, f32(targetCell.y) + 0.95);
            wVis = sample_soft_fog_vis(eyeCenter, eyeCell, vec2<f32>(fx, fy), fogDims, wallRefineSteps, false, false);
          }
        }
        if (openY && wVis < 0.999) {
          if (nyData.r > 0.5) {
            if (!tracedGridPos) {
              wVis = max(wVis, sample_soft_fog_vis(eyeCenter, eyeCell, gridPos, fogDims, wallRefineSteps, false, false));
            }
          } else {
            let fx = clamp(gridPos.x, f32(targetCell.x) + 0.05, f32(targetCell.x) + 0.95);
            let fy = f32(targetCell.y) + select(1.02, -0.02, sy < 0);
            wVis = max(wVis, sample_soft_fog_vis(eyeCenter, eyeCell, vec2<f32>(fx, fy), fogDims, wallRefineSteps, false, false));
          }
        }
        if (!hasClearFace && sx != 0 && sy != 0 && wVis < 0.999) {
          let dCell = targetCell + vec2<i32>(sx, sy);
          if (dCell.x >= 0 && dCell.x < fogDims.x && dCell.y >= 0 && dCell.y < fogDims.y) {
            let dData = textureLoad(dstTex, dCell, 0);
            if (dData.r <= 0.5 && dData.g <= 0.5) {
              let fx = f32(targetCell.x) + select(1.02, -0.02, sx < 0);
              let fy = f32(targetCell.y) + select(1.02, -0.02, sy < 0);
              let diagVis = sample_soft_fog_vis(eyeCenter, eyeCell, vec2<f32>(fx, fy), fogDims, wallRefineSteps, false, false);
              wVis = max(wVis, diagVis);
            }
          }
        }
        rawVis = wVis;
      } else if (targetOpaque) {
        // Movable-opaque cell (smoke, closed airlocks, shutters): trace LOS against solid walls (G)
        // so spreading smoke clouds stay full and billowing while staying dark behind solid walls.
        rawVis = sample_soft_fog_vis(eyeCenter, eyeCell, gridPos, fogDims, refineSteps, true, false);
      } else {
        rawVis = sample_soft_fog_vis(eyeCenter, eyeCell, gridPos, fogDims, refineSteps, false, true);
      }
      let vis = mix(rawVis, smoothstep(0.0, 1.0, rawVis), 0.35);
      out = vec4<f32>(vis, vis, vis, 1.0);
    }
  } else {
    // Angular / radial / motion directional blurs (op 8, 9, 10)
    var acc = vec4<f32>(0.0);
    let count: i32 = 16;
    let center = dims * 0.5 + u.f0.xy;
    let pos = in.uv * dims - center;
    for (var i: i32 = 0; i < count; i++) {
      let t = (f32(i) / f32(count - 1)) - 0.5;
      var sampUv = in.uv;
      if (op == 8) {
        let ang = t * radians(u.f0.z);
        let cs = cos(ang); let sn = sin(ang);
        let rot = vec2<f32>(pos.x * cs - pos.y * sn, pos.x * sn + pos.y * cs) + center;
        sampUv = rot / dims;
      } else if (op == 9) {
        let scale = 1.0 + t * (u.f0.z / max(1.0, min(dims.x, dims.y)));
        sampUv = (pos * scale + center) / dims;
      } else {
        sampUv = in.uv + (t * u.f0.xy) / dims;
      }
      let sc = sampleBilinearUnprem(clamp(sampUv, vec2<f32>(0.0), vec2<f32>(1.0)), idims, srcPremul);
      if (sampUv.x >= 0.0 && sampUv.y >= 0.0 && sampUv.x <= 1.0 && sampUv.y <= 1.0) {
        acc += vec4<f32>(sc.rgb * sc.a, sc.a);
      }
    }
    acc /= f32(count);
    out = vec4<f32>(select(vec3<f32>(0.0), acc.rgb / acc.a, acc.a > 0.0), acc.a);
  }

  if (out.a < (0.5 / 255.0) && u.i1.x == 0) {
    out = vec4<f32>(0.0);
  }
  return out;
}
`;

function filterTileEntries(name: string): string {
  const args = '@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_id) local:vec3u,@builtin(local_invocation_index) lane:u32';
  const original = `@compute @workgroup_size(16,16)
fn ${name}(${args}) { ${name}_tile(group + vec3u(vec2u(u.f0.yz),0),local,lane); }`;
  if (name !== 'bloom_blur_h' && name !== 'bloom_blur_v') return original;
  const support = name === 'bloom_blur_h' ? 'vec2u(localParams.z,0)' : 'localParams.zw';
  const axis = name === 'bloom_blur_h' ? 'vec2i(1,0)' : 'vec2i(0,1)';
  return original + `
@compute @workgroup_size(16,16)
fn ${name}_checked(${args}) {
  if (lane == 0u) { packedGroup = bloomCoverage(group.xy, ${support}); }
  let coverage = workgroupUniformLoad(&packedGroup);
  if ((coverage & 1u) == 0u) { return; }
  let pos = vec2i(group.xy*16u+local.xy);
  if (any(pos >= vec2i(textureDimensions(srcTex)))) { return; }
  if ((coverage & 2u) == 0u) { textureStore(dstTex,pos,vec4f(0)); }
  else { blurAxis(pos,${axis}); }
}`;
}

export const COMPUTE_WGSL = /* wgsl */ `
struct ComputeParams {
  effectColor: vec4<f32>,
  threshold: vec4<f32>,   // [tr, tg, tb, alpha]
  offset: vec4<f32>,      // [shadowX, shadowY, bloomAlpha, gaussianRatio]
  i0: vec4<i32>,          // [radius, mode, srcPremul, fullRadius]
  f0: vec4<f32>,          // [totalWeight, 0, 0, 0]
  shadowHistory: vec4i,   // ring origin and previous viewport delta
}

@group(0) @binding(0) var srcTex: texture_2d<f32>;
@group(0) @binding(1) var auxTex: texture_2d<f32>;
@group(0) @binding(2) var dstTex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<uniform> u: ComputeParams;
@group(0) @binding(4) var linearAlpha: sampler;
@group(1) @binding(0) var<storage,read> dirtyTiles: array<u32>;
@group(1) @binding(1) var<uniform> localParams:vec4u;
var<workgroup> packedGroup:u32;
@group(2) @binding(0) var<storage,read_write> previousExtract:array<u32>;
@group(2) @binding(1) var<storage,read_write> extractChanges:array<u32>;
var<workgroup> extractMask:atomic<u32>;
${BLOOM_COVERAGE_WGSL}

fn unpremul(c: vec4<f32>, isPremul: bool) -> vec4<f32> {
  if (!isPremul) { return c; }
  let rgb = select(vec3<f32>(0.0), floor(clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0 + 0.5) / 255.0, c.a > 0.0);
  return vec4<f32>(rgb, c.a);
}

fn loadSrc(p: vec2<i32>, dims: vec2<i32>, premul: bool) -> vec4<f32> {
  if (p.x < 0 || p.y < 0 || p.x >= dims.x || p.y >= dims.y) { return vec4<f32>(0.0); }
  return unpremul(textureLoad(srcTex, p, 0), premul);
}

fn finishStraight(p: vec3<f32>, a: f32) -> vec4<f32> {
  if (a < (0.5 / 255.0)) { return vec4<f32>(0.0); }
  return vec4<f32>(clamp(p / a, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(a, 0.0, 1.0));
}

@compute @workgroup_size(16, 16)
fn outline_main(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dims = vec2<i32>(textureDimensions(srcTex, 0));
  let pos = vec2<i32>(gid.xy);
  if (pos.x >= dims.x || pos.y >= dims.y) { return; }
  let radius = u.i0.x;
  let square = u.i0.y != 0;
  let sharp = u.i0.w != 0;
  let premul = u.i0.z != 0;
  let s = loadSrc(pos, dims, premul);
  var remaining: f32 = 1.0;
  var maxA: f32 = 0.0;
  if (u.i0.y == 2) {
    for (var x = -radius; x <= radius; x++) {
      let a = loadSrc(pos + vec2i(x, 0), dims, false).a;
      remaining *= select(1.0 - a, select(0.0, 1.0, a <= 0.002), sharp);
    }
    // Store horizontal coverage (1 - remaining) so transparent pixels encode 0x00000000
    // (RGBA 0,0,0,0) instead of 0x3f800000 (translucent blue 0,0,128/255,63/255).
    textureStore(dstTex, pos, unpack4x8unorm(bitcast<u32>(1.0 - remaining)));
    return;
  }
  if (u.i0.y == 3) {
    for (var y = -radius; y <= radius; y++) {
      let py = pos.y + y;
      if (py >= 0 && py < dims.y) {
        remaining *= 1.0 - bitcast<f32>(pack4x8unorm(textureLoad(auxTex, vec2i(pos.x, py), 0)));
      }
    }
    maxA = 1.0 - remaining;
  } else {
    for (var y: i32 = -radius; y <= radius; y++) {
      for (var x: i32 = -radius; x <= radius; x++) {
        if (!square && x * x + y * y > radius * radius) { continue; }
        let a = loadSrc(pos + vec2<i32>(-x, y), dims, premul).a;
        maxA = max(maxA, a);
        remaining *= 1.0 - a;
      }
    }
  }
  let coverage = select(1.0 - remaining, select(0.0, 1.0, maxA > 0.002), sharp);
  let outlineAlpha = u.effectColor.a * coverage;
  let a = s.a + outlineAlpha * (1.0 - s.a);
  let p = s.rgb * s.a + u.effectColor.rgb * outlineAlpha * (1.0 - s.a);
  textureStore(dstTex, pos, finishStraight(p, a));
}

// Radius one is a five-texel cross. Share thresholded texels with the four
// neighbors so unpremultiplication and thresholding run once per source texel.
var<workgroup> bloomTile: array<vec4f, 18 * 18>;

fn bloomCross(group:vec3u,lane:u32) -> vec4f {
  let dims = vec2i(textureDimensions(srcTex));
  let origin = vec2i(group.xy * 16u);
  for (var i = lane; i < 324u; i += 256u) {
    let p = origin + vec2i(vec2u(i % 18u, i / 18u)) - vec2i(1);
    let c = loadSrc(p, dims, u.i0.z != 0);
    bloomTile[i] = select(vec4f(0), c, any(floor(c.rgb * 255.0 + 0.5) > u.threshold.rgb));
  }
  workgroupBarrier();
  let local = vec2u(lane % 16u, lane / 16u);
  let pos = origin + vec2i(local);
  if (any(pos >= dims)) { return vec4f(0); }
  let center = (local.y + 1u) * 18u + local.x + 1u;
  let horizontal = max(bloomTile[center - 1u], bloomTile[center + 1u]);
  let vertical = max(bloomTile[center - 18u], bloomTile[center + 18u]);
  return max(bloomTile[center], max(horizontal, vertical));
}

fn bloom_extract_cross_tile(group:vec3u,local:vec3u,lane:u32) {
  let value=bloomCross(group,lane);
  let p=group.xy*16u+local.xy;
  if(all(p<textureDimensions(srcTex))){textureStore(dstTex,vec2i(p),value);}
}

// A smaller group keeps the tile and halo in shared memory with fewer
// inactive lanes in a sparse emissive plate.
var<workgroup> compactBloomTile: array<u32, 100>;

@compute @workgroup_size(8,8)
fn bloom_extract_cross_small(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
                             @builtin(local_invocation_index) lane: u32) {
  let dims = vec2i(textureDimensions(srcTex));
  let origin = vec2i(group.xy + vec2u(u.f0.yz)) * 8;
  let premul = u.i0.z != 0;
  let zeroThreshold = all(u.threshold.rgb == vec3f(0));
  for (var i = lane; i < 100u; i += 64u) {
    let p = origin + vec2i(vec2u(i % 10u, i / 10u)) - 1;
    var packed = 0u;
    if (all(p >= vec2i(0)) && all(p < dims)) {
      let texel = textureLoad(srcTex, p, 0);
      if ((!premul || texel.a > 0.0) && (!zeroThreshold || any(texel.rgb > vec3f(0)))) {
        let c = unpremul(texel, premul);
        if (zeroThreshold || any(floor(c.rgb * 255.0 + 0.5) > u.threshold.rgb)) {
          packed = pack4x8unorm(c);
        }
      }
    }
    compactBloomTile[i] = packed;
  }
  workgroupBarrier();
  let pos = origin + vec2i(local.xy);
  if (any(pos >= dims)) { return; }
  let center = (local.y + 1u) * 10u + local.x + 1u;
  let horizontal = max(unpack4x8unorm(compactBloomTile[center - 1u]), unpack4x8unorm(compactBloomTile[center + 1u]));
  let vertical = max(unpack4x8unorm(compactBloomTile[center - 10u]), unpack4x8unorm(compactBloomTile[center + 10u]));
  textureStore(dstTex, pos, max(unpack4x8unorm(compactBloomTile[center]), max(horizontal, vertical)));
}

@compute @workgroup_size(16,16)
fn bloom_extract_cross_record(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_id) local:vec3u,
                        @builtin(local_invocation_index) lane:u32) {
  let value=bloomCross(group,lane);
  let p=group.xy*16u+local.xy;
  let dims=textureDimensions(srcTex);
  if(all(p<dims)) {
    let i=p.y*dims.x+p.x;
    let packed = select(0u, pack4x8unorm(value), value.a > 0.0);
    let bit = 1u << ((local.y/4u)*4u + local.x/4u);
    var mask = select(0u,bit<<16u,value.a>0.0);
    if (previousExtract[i] != packed) {
      previousExtract[i] = packed;
      textureStore(dstTex,vec2i(p),value);
      mask |= bit;
    }
    if (mask != 0u) { atomicOr(&extractMask,mask); }
  }
  workgroupBarrier();
  if(lane==0u){extractChanges[group.y*((dims.x+15u)/16u)+group.x]=atomicLoad(&extractMask);}
}

@compute @workgroup_size(16, 16)
fn bloom_extract_grow(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dims = vec2<i32>(textureDimensions(srcTex, 0));
  let pos = vec2<i32>(gid.xy) + vec2i(u.f0.yz)*16;
  if (pos.x >= dims.x || pos.y >= dims.y) { return; }
  let offset = u.i0.x;
  let premul = u.i0.z != 0;
  var best = vec4<f32>(0.0);
  for (var dy: i32 = -offset; dy <= offset; dy++) {
    for (var dx: i32 = -offset; dx <= offset; dx++) {
      if (dx * dx + dy * dy > offset * offset) { continue; }
      let c = loadSrc(pos + vec2<i32>(dx, dy), dims, premul);
      if (any(floor(c.rgb * 255.0 + 0.5) > u.threshold.rgb)) {
        best = max(best, c);
      }
    }
  }
  textureStore(dstTex, pos, best);
}

fn blurTexel(p: vec2i, dims: vec2i) -> vec4f {
  let c = loadSrc(p, dims, u.i0.z != 0);
  return vec4f(c.rgb * c.a, c.a);
}

fn blurAxis(pos: vec2i, axis: vec2i) {
  let dims = vec2i(textureDimensions(srcTex));
  if (any(pos >= dims)) { return; }
  var ratio = u.offset.w;
  let stepRatio = ratio * ratio;
  var weight = 1.0;
  var acc = blurTexel(pos, dims);
  for (var i = 1; i <= u.i0.x; i++) {
    weight *= ratio;
    ratio *= stepRatio;
    let delta = i * axis;
    acc += weight * (blurTexel(pos + delta, dims) + blurTexel(pos - delta, dims));
  }
  acc /= u.f0.x;
  textureStore(dstTex, pos, finishStraight(acc.rgb, acc.a));
}

// Emissive plates often occupy only a few tiles. Check the complete Gaussian
// footprint, including its halo; a zero-alpha footprint has exactly zero output.
var<workgroup> bloomHasAlpha: atomic<u32>;

fn blurBloomTile(group: vec2u, local: vec2u, lane: u32, vertical: bool) {
  let dims = vec2i(textureDimensions(srcTex));
  let origin = vec2i(group * 16u);
  let radius = u32(u.i0.x);
  let stride = 16u + 2u * radius;
  let pos = origin + vec2i(local);
  let axis = select(vec2i(1, 0), vec2i(0, 1), vertical);
  // Dense tiles can take the usual kernel without scanning their neighborhood.
  if (textureLoad(srcTex, origin, 0).a > 0.0) { blurAxis(pos, axis); return; }
  // Workgroup atomics start at zero for every group.
  var occupied = false;
  for (var i = lane; i < 16u * stride; i += 256u) {
    let delta = vec2i(vec2u(i % stride, i / stride)) - vec2i(i32(radius), 0);
    let p = origin + select(delta, delta.yx, vertical);
    if (all(p >= vec2i(0)) && all(p < dims) && textureLoad(srcTex, p, 0).a > 0.0) { occupied = true; }
  }
  if (occupied) { atomicStore(&bloomHasAlpha, 1u); }
  workgroupBarrier();
  if (any(pos >= dims)) { return; }
  if (atomicLoad(&bloomHasAlpha) == 0u) {
    textureStore(dstTex, pos, vec4f(0));
  } else {
    blurAxis(pos, axis);
  }
}

fn bloom_blur_h_tile(group:vec3u,localId:vec3u,lane:u32) {
  let local=localId;
  blurBloomTile(group.xy, local.xy, lane, false);
}

fn bloom_blur_v_tile(group:vec3u,localId:vec3u,lane:u32) {
  let local=localId;
  blurBloomTile(group.xy, local.xy, lane, true);
}

@compute @workgroup_size(16, 16)
fn blur_rgba_h(@builtin(global_invocation_id) gid: vec3<u32>) {
  blurAxis(vec2i(gid.xy) + vec2i(u.f0.yz)*16, vec2i(1,0));
}

@compute @workgroup_size(16, 16)
fn blur_rgba_v(@builtin(global_invocation_id) gid: vec3<u32>) {
  blurAxis(vec2i(gid.xy) + vec2i(u.f0.yz)*16, vec2i(0,1));
}

fn blurRadiusOne(pos: vec2i, axis: vec2i) {
  let dims = vec2i(textureDimensions(srcTex));
  if (any(pos >= dims)) { return; }
  var acc = blurTexel(pos, dims);
  acc += u.offset.w * (blurTexel(pos + axis, dims) + blurTexel(pos - axis, dims));
  acc /= u.f0.x;
  textureStore(dstTex, pos, finishStraight(acc.rgb, acc.a));
}

@compute @workgroup_size(16, 16)
fn blur_rgba_h_radius_one(@builtin(global_invocation_id) gid: vec3u) {
  blurRadiusOne(vec2i(gid.xy) + vec2i(u.f0.yz) * 16, vec2i(1, 0));
}

@compute @workgroup_size(16, 16)
fn blur_rgba_v_radius_one(@builtin(global_invocation_id) gid: vec3u) {
  blurRadiusOne(vec2i(gid.xy) + vec2i(u.f0.yz) * 16, vec2i(0, 1));
}

fn bloom_add_main_tile(group:vec3u,localId:vec3u,lane:u32) {
  let gid=group*16u+localId;
  let dims = vec2<i32>(textureDimensions(srcTex, 0));
  let pos = vec2<i32>(gid.xy);
  if (pos.x >= dims.x || pos.y >= dims.y) { return; }
  let premul = u.i0.z != 0;
  var d = vec4f(0);
  if (u.i0.w == 0) { d = loadSrc(pos, dims, premul); }
  let s = textureLoad(auxTex, pos, 0);
  let ga = u.offset.z;
  let outA = min(1.0, d.a + s.a * ga);
  let outP = min(vec3<f32>(1.0), d.rgb * d.a + s.rgb * s.a * ga);
  textureStore(dstTex, pos, finishStraight(outP, outA));
}

@compute @workgroup_size(16, 16)
fn bloom_extract_half(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dstDims = vec2<i32>(textureDimensions(dstTex));
  let pos = vec2<i32>(gid.xy);
  if (pos.x >= dstDims.x || pos.y >= dstDims.y) { return; }
  let srcDims = vec2<i32>(textureDimensions(srcTex, 0));
  let base = pos * 2;
  let grow = u.i0.x;
  let r2 = grow * grow;
  let premul = u.i0.z != 0;
  let zeroThreshold = all(u.threshold.rgb == vec3<f32>(0.0));
  var best = vec4<f32>(0.0);
  for (var dy: i32 = -grow; dy <= grow + 1; dy++) {
    let py = base.y + dy;
    if (py < 0 || py >= srcDims.y) { continue; }
    let ey = select(max(0, dy - 1), dy, dy < 0);
    let ey2 = ey * ey;
    for (var dx: i32 = -grow; dx <= grow + 1; dx++) {
      let ex = select(max(0, dx - 1), dx, dx < 0);
      if (ex * ex + ey2 > r2) { continue; }
      let px = base.x + dx;
      if (px < 0 || px >= srcDims.x) { continue; }
      let texel = textureLoad(srcTex, vec2<i32>(px, py), 0);
      if (premul && texel.a <= 0.0) { continue; }
      if (zeroThreshold && all(texel.rgb <= vec3<f32>(0.0))) { continue; }
      let c = unpremul(texel, premul);
      if (zeroThreshold || any(floor(c.rgb * 255.0 + 0.5) > u.threshold.rgb)) {
        best = max(best, c);
      }
    }
  }
  textureStore(dstTex, pos, best);
}

@compute @workgroup_size(16, 16)
fn bloom_add_half(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dims = vec2<i32>(textureDimensions(dstTex));
  let pos = vec2<i32>(gid.xy);
  if (pos.x >= dims.x || pos.y >= dims.y) { return; }
  let premul = u.i0.z != 0;
  var d = vec4<f32>(0.0);
  if (u.i0.w == 0) { d = loadSrc(pos, dims, premul); }
  let uv = (vec2<f32>(pos) + 0.5) / vec2<f32>(dims);
  let s = textureSampleLevel(auxTex, linearAlpha, uv, 0.0);
  let ga = u.offset.z;
  let outA = min(1.0, d.a + s.a * ga);
  let outP = min(vec3<f32>(1.0), d.rgb * d.a + s.rgb * s.a * ga);
  textureStore(dstTex, pos, finishStraight(outP, outA));
}

@compute @workgroup_size(16, 16)
fn shadow_downsample_half(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dstDims = vec2<i32>(textureDimensions(dstTex));
  let pos = vec2<i32>(gid.xy);
  if (pos.x >= dstDims.x || pos.y >= dstDims.y) { return; }
  let uv = (vec2<f32>(pos) + 0.5) / vec2<f32>(dstDims);
  let a = textureSampleLevel(srcTex, linearAlpha, uv, 0.0).a;
  textureStore(dstTex, pos, vec4<f32>(0.0, 0.0, 0.0, a));
}

@compute @workgroup_size(16, 16)
fn shadow_grow_alpha(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dims = vec2<i32>(textureDimensions(srcTex, 0));
  let pos = vec2<i32>(gid.xy) + vec2i(u.f0.yz)*16;
  if (pos.x >= dims.x || pos.y >= dims.y) { return; }
  let offset = u.i0.y;
  var a: f32 = textureLoad(srcTex, pos, 0).a;
  if (a < 1.0) {
    let r2 = offset * offset;
    for (var dy: i32 = -offset; dy <= offset; dy++) {
      let py = pos.y + dy;
      if (py < 0 || py >= dims.y) { continue; }
      let dy2 = dy * dy;
      for (var dx: i32 = -offset; dx <= offset; dx++) {
        if (dx * dx + dy2 > r2) { continue; }
        let px = pos.x + dx;
        if (px >= 0 && px < dims.x) {
          a = max(a, textureLoad(srcTex, vec2<i32>(px, py), 0).a);
          if (a >= 1.0) { break; }
        }
      }
      if (a >= 1.0) { break; }
    }
  }
  textureStore(dstTex, pos, vec4<f32>(0.0, 0.0, 0.0, a));
}

fn alphaTexel(p: vec2i, dims: vec2i) -> f32 {
  if (any(p < vec2i(0)) || any(p >= dims)) { return 0.0; }
  return textureLoad(srcTex, p, 0).a;
}

override shadowRadius: i32 = -1;
override shadowRatio: f32 = 0;

fn shadowTap(p: vec2i, dims: vec2i, f: vec2f) -> f32 {
  let a = alphaTexel(p, dims);
  if (shadowRadius >= 0 || u.i0.y != 0) { return a; }
  return mix(mix(a, alphaTexel(p + vec2i(1,0), dims), f.x),
    mix(alphaTexel(p + vec2i(0,1), dims), alphaTexel(p + vec2i(1,1), dims), f.x), f.y);
}

// Combine neighboring Gaussian taps on the same axis. Outside the input
// preserve the transparent border instead of the sampler's clamped edge.
fn shadowPair(a: vec2i, b: vec2i, dims: vec2i, wa: f32, wb: f32) -> f32 {
  if (any(a < vec2i(0)) || any(b < vec2i(0)) || any(a >= dims) || any(b >= dims)) {
    return wa * alphaTexel(a, dims) + wb * alphaTexel(b, dims);
  }
  let weight = wa + wb;
  if (weight == 0.0) { return 0.0; }
  let uv = (mix(vec2f(a), vec2f(b), wb / weight) + 0.5) / vec2f(dims);
  return weight * textureSampleLevel(srcTex, linearAlpha, uv, 0.0).a;
}

fn shadowAxis(base: vec2f, axis: vec2i, dims: vec2i) -> f32 {
  let p = vec2i(floor(base));
  let f = fract(base);
  let radius = select(u.i0.x, shadowRadius, shadowRadius >= 0);
  var ratio = select(u.offset.w, shadowRatio, shadowRadius >= 0);
  let stepRatio = ratio * ratio;
  var weight = 1.0;
  var sum = shadowTap(p, dims, f);
  var total = 1.0;
  var i = 1;
  if (shadowRadius >= 0 || u.i0.y != 0) {
    for (; i < radius; i += 2) {
      let wa = weight * ratio;
      ratio *= stepRatio;
      weight = wa * ratio;
      ratio *= stepRatio;
      let a = axis * i;
      let b = a + axis;
      sum += shadowPair(p + a, p + b, dims, wa, weight) + shadowPair(p - a, p - b, dims, wa, weight);
      total += 2.0 * (wa + weight);
    }
  }
  for (; i <= radius; i++) {
    weight *= ratio;
    ratio *= stepRatio;
    let delta = i * axis;
    sum += weight * (shadowTap(p + delta, dims, f) + shadowTap(p - delta, dims, f));
    total += 2.0 * weight;
  }
  return sum / total;
}

fn shadow_alpha_grow_h_tile(group:vec3u,localId:vec3u,lane:u32) {
  let gid=group*16u+localId;
  let pos = vec2i(gid.xy);
  let dims = vec2i(textureDimensions(srcTex));
  if (any(pos >= dims)) { return; }
  textureStore(dstTex, pos, vec4f(0, 0, 0, shadowAxis(vec2f(pos), vec2i(1,0), dims)));
}

// Each workgroup owns its previous samples, including its halo. A moving edge
// cannot overwrite the history used by an adjacent workgroup.
@compute @workgroup_size(16,16)
fn shadow_alpha_grow_h_record(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_id) local:vec3u,
                         @builtin(local_invocation_index) lane:u32) {
  let dims = textureDimensions(srcTex);
  let halo = u32(u.i0.x) + 1u;
  let columns = 8u + halo;
  let words = columns * 9u;
  let tile = group.y * ((dims.x+15u)/16u) + group.x;
  let start = vec2i(group.xy*16u) - vec2i(i32(halo),1);
  for (var i = lane; i < words; i += 256u) {
    let xy = start + 2*vec2i(vec2u(i%columns,i/columns));
    let uv = (vec2f(xy)+1.0)/vec2f(dims);
    let alpha = pack4x8unorm(textureGather(3,srcTex,linearAlpha,uv));
    let address = tile*words+i;
    if (previousExtract[address]!=alpha) {
      previousExtract[address]=alpha;
      atomicStore(&extractMask,1u);
    }
  }
  workgroupBarrier();
  let changed = atomicLoad(&extractMask);
  if (lane==0u) { extractChanges[tile] = select(0u,65535u,changed!=0u); }
  if (changed!=0u) { shadow_alpha_grow_h_tile(group,local,lane); }
}

fn shadowForeground(pos: vec2i) -> vec4f {
  if (u.i0.w != 0) { return vec4f(0); }
  return unpremul(textureLoad(auxTex, pos, 0), u.i0.z != 0);
}

fn shadowBlend(d: vec4f, blurred: f32) -> vec4f {
  let shadowAlpha = blurred * u.effectColor.a;
  let a = d.a + shadowAlpha * (1.0 - d.a);
  let p = d.rgb * d.a + u.effectColor.rgb * shadowAlpha * (1.0 - d.a);
  return finishStraight(p, a);
}

fn shadow_comp_v_tile(group:vec3u,localId:vec3u,lane:u32) {
  let pos = vec2i(group.xy * 16u + localId.xy);
  let dims = vec2i(textureDimensions(srcTex));
  if (any(pos >= dims)) { return; }
  let d = shadowForeground(pos);
  if (d.a == 1.0) { textureStore(dstTex, pos, d); return; }
  textureStore(dstTex, pos, shadowBlend(d, shadowAxis(vec2f(pos) - u.offset.xy, vec2i(0,1), dims)));
}

@compute @workgroup_size(16, 16)
fn shadow_upsample_comp(@builtin(global_invocation_id) gid: vec3<u32>) {
  let dstDims = vec2<i32>(textureDimensions(dstTex));
  let pos = vec2<i32>(gid.xy);
  if (pos.x >= dstDims.x || pos.y >= dstDims.y) { return; }
  let d = shadowForeground(pos);
  if (d.a == 1.0) { textureStore(dstTex, pos, d); return; }
  let uv = (vec2<f32>(pos) + 0.5) / vec2<f32>(dstDims);
  let shadowAlpha = textureSampleLevel(srcTex, linearAlpha, uv, 0.0).a;
  let a = d.a + shadowAlpha * (1.0 - d.a);
  let p = d.rgb * d.a + u.effectColor.rgb * shadowAlpha * (1.0 - d.a);
  textureStore(dstTex, pos, finishStraight(p, a));
}

// One viewport-sized ring per history. Any viewport maps one-to-one to the
// ring, so each invocation owns its old and new sample without a copy.
@group(1) @binding(2) var<storage,read_write> shadowInput: array<u32>;
@group(1) @binding(3) var<storage,read_write> shadowOutput: array<u32>;
@group(1) @binding(4) var<storage,read_write> shadowDirty: array<u32>;
var<workgroup> shadowChanged: atomic<u32>;

fn shadowAddress(p: vec2i, dims: vec2i) -> u32 {
  let unwrapped = p + u.shadowHistory.xy;
  let ring = select(unwrapped, unwrapped - dims, unwrapped >= dims);
  return u32(ring.y * dims.x + ring.x);
}

// Texture gather compares four exact alpha bytes on a 2×2 world grid, even
// when the viewport begins halfway through a quad. The partial quads along
// each edge are compared too, including after the camera comes to a stop.
@compute @workgroup_size(8,8)
fn shadow_compare(@builtin(global_invocation_id) gid: vec3u, @builtin(workgroup_id) group: vec3u,
                  @builtin(local_invocation_index) lane: u32) {
  let dims = vec2i(textureDimensions(srcTex));
  let parity = u.shadowHistory.xy & vec2i(1);
  let p = vec2i(gid.xy) * 2 - parity;
  if (all(p < dims)) {
    let prior = p + u.shadowHistory.zw;
    let quadDims = dims / 2 + 1;
    let quadUnwrapped = vec2i(gid.xy) + vec2i(u.f0.yz);
    let quad = select(quadUnwrapped, quadUnwrapped - quadDims, quadUnwrapped >= quadDims);
    let address = u32(quad.y * quadDims.x + quad.x);
    // The gather returns the four texels around the integer corner. Clamp
    // supplies the repeated edge texel for the half-visible quads.
    let uv = (vec2f(p) + 1.0) / vec2f(dims);
    let pixel = pack4x8unorm(textureGather(3, srcTex, linearAlpha, uv));
    if (any(prior + 1 < vec2i(0)) || any(prior >= dims) || shadowInput[address] != pixel) {
      atomicStore(&shadowChanged, 1u);
      shadowInput[address] = pixel;
    }
  }
  workgroupBarrier();
  if (lane == 0u) {
    shadowDirty[group.y * u32((dims.x + 15) / 16 + 1) + group.x] = atomicLoad(&shadowChanged);
  }
}

fn needsShadow(group: vec2i, dims: vec2i, halo: vec2i) -> bool {
  let first = group * 16 - halo;
  let last = min(group * 16 + 15, dims - 1) + halo;
  let delta = u.shadowHistory.zw;
  // A texel inside one viewport can be transparent outside the other.
  if ((delta.x != 0 && (min(first.x, first.x + delta.x) < 0 || max(last.x, last.x + delta.x) >= dims.x)) ||
      (delta.y != 0 && (min(first.y, first.y + delta.y) < 0 || max(last.y, last.y + delta.y) >= dims.y))) { return true; }
  let parity = u.shadowHistory.xy & vec2i(1);
  let low = (max(first, vec2i(0)) + parity) / 16;
  let high = (min(last, dims - 1) + parity) / 16;
  let columns = (dims.x + 15) / 16 + 1;
  for (var y = low.y; y <= high.y; y++) {
    for (var x = low.x; x <= high.x; x++) {
      if (shadowDirty[y * columns + x] != 0u) { return true; }
    }
  }
  return false;
}

fn shadowTileIndex(group: vec2u, dims: vec2i, layer: u32) -> u32 {
  let grid = (vec2u(dims) + 15u) / 16u;
  let compareCount = (grid.x + 1u) * (grid.y + 1u);
  return compareCount + ((layer - 1u) * grid.y + group.y) * grid.x + group.x;
}

fn shadowHalo() -> vec2i {
  return vec2i(u.i0.x, u.i0.x) + vec2i(ceil(abs(u.offset.xy))) + 1;
}

// Classify cheaply with one invocation per output tile. The convolution
// dispatches can branch immediately with no tile-local synchronization.
@compute @workgroup_size(64)
fn shadow_classify(@builtin(global_invocation_id) gid: vec3u) {
  let dims = vec2i(textureDimensions(srcTex));
  let grid = (vec2u(dims) + 15u) / 16u;
  if (gid.x >= grid.x * grid.y) { return; }
  let group = vec2u(gid.x % grid.x, gid.x / grid.x);
  let extra = vec2i(0, abs(i32(u.offset.y)) + u.i0.x + 15);
  shadowDirty[shadowTileIndex(group, dims, 1u)] = u32(needsShadow(vec2i(group), dims, shadowHalo() + extra));
  shadowDirty[shadowTileIndex(group, dims, 2u)] = u32(needsShadow(vec2i(group), dims, shadowHalo()));
}

@compute @workgroup_size(16,16)
fn shadow_horizontal_changed(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
                            @builtin(local_invocation_index) lane: u32) {
  let dims = vec2i(textureDimensions(srcTex));
  if (shadowDirty[shadowTileIndex(group.xy, dims, 1u)] != 0u) {
    shadow_alpha_grow_h_tile(group, local, lane);
  }
}

@compute @workgroup_size(16,16)
fn shadow_vertical_changed(@builtin(global_invocation_id) gid: vec3u, @builtin(workgroup_id) group: vec3u) {
  let pos = vec2i(gid.xy);
  let dims = vec2i(textureDimensions(srcTex));
  let changed = shadowDirty[shadowTileIndex(group.xy, dims, 2u)] != 0u;
  if (any(pos >= dims)) { return; }
  let d = shadowForeground(pos);
  if (d.a == 1.0) { textureStore(dstTex, pos, d); return; }
  let address = shadowAddress(pos, dims);
  var blurred: f32;
  if (changed) {
    blurred = shadowAxis(vec2f(pos) - u.offset.xy, vec2i(0,1), dims);
    shadowOutput[address] = bitcast<u32>(blurred);
  } else {
    blurred = bitcast<f32>(shadowOutput[address]);
  }
  textureStore(dstTex, pos, shadowBlend(d, blurred));
}
${['bloom_extract_cross','bloom_blur_h','bloom_blur_v','bloom_add_main','shadow_alpha_grow_h','shadow_comp_v'].map(filterTileEntries).join('\n')}
`;
