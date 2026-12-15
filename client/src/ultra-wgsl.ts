import { ultraEntry } from './gpu-types.js';
import { POST_BINDINGS_WGSL, POST_SAMPLE_WGSL } from './wgpu-shaders.js';

export const ULTRA_WGSL = /* wgsl */ `
${POST_SAMPLE_WGSL}
fn srcSize() -> vec2f { return vec2f(textureDimensions(srcTex)); }
fn pixelRatio() -> vec2f { return u.f0.xy; }
fn sampleSrc(q: vec2f) -> vec4f { return sampleStraight(srcTex,q,u.i0.z); }
fn sampleAux(q: vec2f) -> vec4f { return sampleStraight(dstTex,q,u.i0.w); }
fn loadSrc(p: vec2i) -> vec4f { return straightTexel(textureLoad(srcTex,clamp(p,vec2i(0),vec2i(textureDimensions(srcTex))-1),0),u.i0.z); }
fn loadAux(p: vec2i) -> vec4f { return straightTexel(textureLoad(dstTex,clamp(p,vec2i(0),vec2i(textureDimensions(dstTex))-1),0),u.i0.w); }
fn luminance(rgb: vec3f) -> f32 { return dot(rgb, vec3f(0.2126, 0.7152, 0.0722)); }
fn peak(rgb: vec3f) -> f32 { return max(rgb.r, max(rgb.g, rgb.b)); }
fn noise(p: vec2f) -> f32 { return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715)))); }

// RGB is the authored light before inverse alpha. Alpha carries coverage only.
fn packLight(uv: vec2f, flags: i32) -> vec4f {
  let lamp: vec4f = sampleSrc(uv);
  return vec4f(srgbToLinear(lamp.rgb) * lamp.a, sampleAux(uv).a);
}
fn occlude(uv: vec2f, flags: i32) -> vec4f {
  if (wallAt(uv) > 0.35) { return vec4f(0.0, 0.0, 0.0, 1.0); }
  return vec4f(sampleSrc(uv).rgb, 0.0);
}
fn lampAt(q: vec2f, flags: i32) -> vec3f {
  let lamp: vec4f = sampleAux(q);
  if ((flags & 2) != 0) { return lamp.rgb; }
  return srgbToLinear(lamp.rgb) * lamp.a;
}
fn chromaOf(c: vec3f) -> f32 { return peak(c) - min(c.r, min(c.g, c.b)); }
fn plate(uv: vec2f, flags: i32) -> vec4f {
  if ((flags & 1) == 0) { return vec4f(0.0); }
  let stepUV: vec2f = u.f0.x / srcSize();
  var emission: vec3f = vec3f(0.0);
  let lamp: vec3f = lampAt(uv, flags);
  var localAvg: vec3f = vec3f(0.0);
  for (var i: i32 = 0; i < 4; i++) {
    let delta: vec2f = vec2f(f32(i & 1) - 0.5, f32(i >> 1) - 0.5) * stepUV * 1.4;
    let q: vec2f = uv + delta;
    let c: vec4f = sampleSrc(q);
    let surface: vec3f = srgbToLinear(c.rgb) * c.a;
    if ((flags & 2) != 0) { emission += surface * sampleAux(q).a * 0.25; }
    emission += (surface - min(surface.r,min(surface.g,surface.b))) * lamp * 0.015;
    let axis = select(vec2f(delta.x,0.0),vec2f(0.0,delta.x),i >= 2);
    localAvg += (lampAt(uv + axis * (6.0 / 0.7), flags) +
      lampAt(uv + axis * (18.0 / 0.7), flags)) * 0.125;
  }
  let colored: f32 = smoothstep(0.10, 0.35, chromaOf(lamp)) * smoothstep(0.45, 1.0, peak(lamp));
  emission += max(max(lamp - localAvg - 0.08, vec3f(0.0)), lamp * colored * 0.7);
  return vec4f(min(emission, vec3f(1.0)), 0.0);
}

fn seed(uv: vec2f, flags: i32) -> vec4f {
  if (sampleSrc(uv).a <= 0.35) { return vec4f(0.0); }
  let xy: vec2f = floor(uv * srcSize()) + 1.0;
  let hi: vec2f = floor(xy / 256.0);
  return vec4f(xy - hi * 256.0, hi) / 255.0;
}
fn unpackSeed(value: vec4f) -> vec2f {
  let bytes: vec4f = floor(value * 255.0 + 0.5);
  return bytes.xy + bytes.zw * 256.0 - 1.0;
}
fn flood(uv: vec2f, stride: i32) -> vec4f {
  let p: vec2i = vec2i(uv * srcSize());
  var best: f32 = 1.0e20;
  var result: vec4f = vec4f(0.0);
  for (var y: i32 = -1; y <= 1; y++) {
    for (var x: i32 = -1; x <= 1; x++) {
      let candidate: vec4f = loadSrc(p + vec2i(x, y) * stride);
      let site: vec2f = unpackSeed(candidate);
      let offset: vec2f = site - vec2f(p);
      let d: f32 = dot(offset, offset);
      if (site.x >= 0.0 && d < best) { best = d; result = candidate; }
    }
  }
  return result;
}

// Bin local maxima and emissive coverage into energy-weighted centroids.
fn peaks(uv: vec2f, flags: i32) -> vec4f {
  var sum = vec2f(0.0);
  var weight = 0.0;
  var power = 0.0;
  for (var j = 0; j < 8; j++) {
    for (var i = 0; i < 8; i++) {
      let q = uv + (vec2f(f32(i), f32(j)) - 3.5) / 64.0;
      let energy = peak(sampleSrc(q).rgb);
      let w = energy * energy;
      sum += q * w;
      weight += w;
      power = max(power, energy);
    }
  }
  return vec4f(sum / max(weight,0.00001), power, 1.0);
}
fn sdf(p: vec2f) -> f32 {
  let site = unpackSeed(loadSrc(vec2i(p)));
  if (site.x < 0.0) { return 1e4; }
  return length(p - site - 0.5) - 0.707107;
}
fn coneTrace(start: vec2f, dir: vec2f, dist: f32, bulb: f32, tile: f32) -> f32 {
  var t = 0.75;
  var vis = 1.0;
  if (sdf(start) <= 0.0) {
    let normal = vec2f(sdf(start + vec2f(1.0,0.0)) - sdf(start - vec2f(1.0,0.0)),
                       sdf(start + vec2f(0.0,1.0)) - sdf(start - vec2f(0.0,1.0)));
    if (dot(normal, dir) <= 0.0) { return 0.0; }
    t = 1.5;
  }
  for (var j = 0; j < 64; j++) {
    if (t >= dist - 0.5) { break; }
    let p = start + t * dir;
    if (any(p < vec2f(0.0)) || any(p >= srcSize())) { break; }
    let d = sdf(p);
    if (d <= 0.0) { return 0.0; }
    vis = min(vis, clamp(dist * d / (t * max(0.05,bulb)), 0.0, 1.0));
    t += clamp(d,0.45,tile * 0.75);
  }
  return vis;
}
fn directLight(uv: vec2f, count: i32) -> vec4f {
  let start = uv * srcSize();
  let tile = max(u.f0.x,1.0);
  var beamRgb = vec3f(0.0);
  var blocked = 0.0;
  var total = 0.0;
  for (var i = 0; i < 64; i++) {
    var pos = vec2f(0.0);
    var weight = 0.0;
    var radius = 7.0 * tile;
    var bulb = 0.16 * tile;
    var scatter = vec3f(0.0);
    if (count == 0) {
      let lamp = loadAux(vec2i(i % 8,i / 8));
      if (lamp.z < 0.035) { continue; }
      pos = lamp.xy * srcSize();
      weight = lamp.z;
    } else {
      if (i >= count) { break; }
      let a = loadAux(vec2i(0,i)) * 255.0;
      let b = loadAux(vec2i(1,i)) * 255.0;
      let c = loadAux(vec2i(2,i));
      pos = ((a.xz + a.yw * 256.0 - 8192.0) / 16.0) * srcSize() / u.f1.xy;
      radius = (b.x + b.y * 256.0) * tile / 512.0;
      bulb = b.z * tile / 128.0;
      let angle = b.w * (6.2831853 / 255.0);
      if (c.a < 0.999 && dot(start-pos,vec2f(cos(angle),sin(angle))) < length(start-pos)*cos(c.a*3.14159265)) { continue; }
      weight = peak(c.rgb);
      if (c.a < 0.999) {
        let edge = cos(c.a * 3.14159265);
        let facing = dot(start-pos,vec2f(cos(angle),sin(angle))) / max(length(start-pos),0.001);
        scatter = srgbToLinear(c.rgb) * (0.24 * smoothstep(edge, mix(edge,1.0,0.35), facing));
      }
    }
    let dist = length(pos - start);
    if (dist >= radius) { continue; }
    let radial = 1.0 - smoothstep(0.45,1.0,dist / radius);
    weight *= radial;
    total += weight;
    var rayVis = 1.0;
    if (dist > 0.75) {
      rayVis = coneTrace(start,(pos-start)/dist,dist,bulb,tile);
      blocked += weight * (1.0 - rayVis);
    }
    beamRgb += scatter * (radial * rayVis);
  }
  // 89/255 stays below 0.35 even after storage quantization.
  return vec4f(1.0 - blocked / max(1.0,total), min(beamRgb,vec3f(89.0 / 255.0)));
}
fn carve(uv: vec2f, flags: i32) -> vec4f {
  let field = sampleSrc(uv);
  let shadowVis = sampleAux(uv).r;
  let localAO = mix(1.0, 0.76 + 0.24 * smoothstep(0.15,0.85,field.a), clamp(u.f0.x,0.0,1.0));
  return vec4f(field.rgb, mix(0.18 * localAO,localAO,shadowVis));
}
fn protect(uv: vec2f, flags: i32) -> vec4f {
  return mix(sampleSrc(uv),vec4f(0.0,0.0,0.0,1.0),sampleAux(uv).a);
}
fn reproject(uv: vec2f, flags: i32) -> vec4f {
  let q = uv + u.f1.xy;
  let current = sampleSrc(uv);
  if (any(q < vec2f(0.0)) || any(q >= vec2f(1.0))) { return current; }
  let old = sampleAux(q);
  let confidence = 0.7 * (1.0 - smoothstep(0.03,0.18,length(old-current)));
  return mix(current,old,confidence);
}

// Distances in field texels. Each ray may redistribute at most its incident energy.
fn transport(uv: vec2f, flags: i32) -> vec4f {
  let dims: vec2f = srcSize();
  let origin: vec2f = uv * dims;
  if ((flags & 1) == 0 || sampleSrc(uv).a > 0.35) { return vec4f(0.0,0.0,0.0,1.0); }
  let tile: f32 = max(u.f0.x, 1.0);
  var flux: vec3f = vec3f(0.0);
  var contact: f32 = 0.0;
  var dir: vec2f = vec2f(1.0, 0.0);
  for (var ray: i32 = 0; ray < 16; ray++) {
    var travel: f32 = 0.75;
    var transmittance: f32 = 1.0;
    for (var j: i32 = 0; j < 32; j++) {
      let pos: vec2f = origin + dir * travel;
      if (travel > 9.0 * tile || pos.x < 0.0 || pos.y < 0.0 || pos.x >= dims.x || pos.y >= dims.y) { break; }
      let site: vec2f = unpackSeed(loadAux(vec2i(pos)));
      var distanceToWall: f32 = tile;
      if (site.x >= 0.0) { distanceToWall = length(pos - site - 0.5) - 0.707107; }
      let tap: vec4f = loadSrc(vec2i(pos));
      if (distanceToWall <= 0.0 || tap.a > 0.35) {
        contact += (1.0 - smoothstep(0.0, 1.35, travel / tile)) * 0.0625;
        break;
      }
      let stride: f32 = min(clamp(distanceToWall, 0.5, tile * 0.5), 9.0 * tile - travel);
      let alpha: f32 = 1.0 - exp(-peak(tap.rgb) * (stride / tile) * 4.0);
      let t = travel / tile;
      flux += tap.rgb * (transmittance * alpha * 0.0625 / (1.0 + t * 0.28 + t * t * 0.06));
      transmittance *= (1.0 - alpha);
      if (stride <= 0.0) { break; }
      travel += stride;
    }
    dir = dir * 0.92387953 + vec2f(-dir.y,dir.x) * 0.38268343;
  }
  return vec4f(flux, 1.0 - contact);
}

fn bilateral(uv: vec2f, flags: i32) -> vec4f {
  let p: vec2i = vec2i(uv * srcSize());
  if (loadAux(p).a > 0.35) { return loadSrc(p); }
  var total: vec4f = vec4f(0.0);
  var weights: f32 = 0.0;
  for (var y: i32 = -1; y <= 1; y++) {
    for (var x: i32 = -1; x <= 1; x++) {
      let q: vec2i = p + vec2i(x,y)*max(flags,1);
      var closed = false;
      for (var k = 1; k <= flags; k++) {
        if (loadAux(p + vec2i(x,y)*k).a > 0.35 || loadAux(p + vec2i(x,0)*k).a > 0.35 ||
            loadAux(p + vec2i(0,y)*k).a > 0.35) { closed = true; break; }
      }
      if (closed) { continue; }
      let weight: f32 = f32((2 - abs(x)) * (2 - abs(y)));
      total += loadSrc(q) * weight;
      weights += weight;
    }
  }
  return total / weights;
}
fn dustLayer(p: vec2f) -> f32 {
  let cell = floor(p);
  let d = fract(p) - 0.5;
  return noise(cell) * (1.0 - smoothstep(0.0,0.24,dot(d,d)));
}
fn material(uv: vec2f, flags: i32) -> vec4f {
  let base: vec4f = sampleSrc(uv);
  // Dynamic material variant reads the retained direct visibility texture.
  if ((flags & 4) != 0) {
    if (base.a == 0.0 || peak(base.rgb) == 0.0) { return base; }
    let beam = loadAux(vec2i(uv * vec2f(textureDimensions(dstTex)))).gba;
    if (peak(beam) == 0.0) { return base; }
    let p = uv * u.f1.xy + u.f1.zw;
    let t = u.f0.y;
    let dust = 0.6 * dustLayer(p * 0.18 + t * vec2f(0.16,-0.21))
               + 0.4 * dustLayer(p * 0.36 + t * vec2f(-0.23,-0.32));
    let linear = srgbToLinear(base.rgb);
    let air = beam * (0.28 + 0.72 * dust * u.f0.x);
    return vec4f(linearToSrgb(linear + air * (1.0 - linear)),base.a);
  }
  let field: vec4f = sampleAux(uv);
  let baseLin: vec3f = srgbToLinear(base.rgb);
  let localAO = mix(1.0, 0.76 + 0.24 * smoothstep(0.15,0.85,field.a), clamp(u.f0.x,0.0,1.0));
  let authored = baseLin * select(localAO,field.a,(flags & 1) != 0);
  // Redistribute the available contrast without adding energy to black or white.
  let tint = max(vec3f(0.0),vec3f(peak(field.rgb)) - field.rgb);
  let lit = authored * (1.0 - clamp(tint * u.f0.x * 2.5,vec3f(0.0),vec3f(0.35)));
  return vec4f(min(base.rgb,linearToSrgb(lit)),base.a);
}

fn coverage(uv: vec2f, flags: i32) -> vec4f {
  let prev: f32 = sampleSrc(uv).a;
  var alpha: f32 = sampleAux(uv).a;
  if (flags == 1) { return vec4f(max(alpha, prev)); }
  return vec4f(prev * (1.0 - alpha));
}
fn guard(uv: vec2f, flags: i32) -> vec4f {
  var alpha: f32 = 0.0;
  for (var y: i32 = -1; y <= 1; y++) {
    for (var x: i32 = -1; x <= 1; x++) {
      alpha = max(alpha, loadSrc(vec2i(uv * srcSize()) + vec2i(x,y)).a);
    }
  }
  return vec4f(alpha);
}

fn colorDistance(a: vec4f, b: vec4f) -> f32 {
  return luminance(abs(a.rgb * a.a - b.rgb * b.a)) + abs(a.a-b.a);
}
fn upscale(uv: vec2f, flags: i32) -> vec4f {
  let dims: vec2f = srcSize();
  let p: vec2f = uv * dims;
  let cell: vec2i = vec2i(p);
  let center: vec4f = loadSrc(cell);
  if ((flags & 3) == 0 || ((flags & 4) != 0 && sampleAux(uv).a > 0.001)) { return center; }
  var edge: vec2f = floor(p + 0.5);
  let scale: vec2f = pixelRatio();
  let sharpUV: vec2f = (edge + clamp((p-edge)*scale, vec2f(-0.5), vec2f(0.5))) / dims;
  let sharp: vec4f = sampleSrc(sharpUV);
  if ((flags & 3) != 2 || min(scale.x,scale.y) <= 1.0) { return sharp; }
  // Reconstruct only a supported diagonal corner. Opposite-side agreement rejects
  // isolated pixels, thin lines and straight stair treads that should stay crisp.
  let local: vec2f = fract(p) - 0.5;
  let side: vec2i = vec2i(sign(local));
  let x: vec4f = loadSrc(cell + vec2i(side.x,0));
  let y: vec4f = loadSrc(cell + vec2i(0,side.y));
  let diagonal: vec4f = loadSrc(cell + side);
  let ox: vec4f = loadSrc(cell - vec2i(side.x,0));
  let oy: vec4f = loadSrc(cell - vec2i(0,side.y));
  let delta: f32 = min(colorDistance(center,x), colorDistance(center,y));
  let coherence: f32 = max(colorDistance(x,y), min(colorDistance(x,diagonal),colorDistance(y,diagonal)));
  let bodySupport: f32 = min(colorDistance(center, ox), colorDistance(center, oy));
  let notThin: f32 = 1.0 - smoothstep(0.06, 0.22, bodySupport);
  let support: f32 = smoothstep(0.022, 0.13, delta - coherence * 2.0) * notThin;
  let aaHalf: f32 = clamp(0.65 / max(min(scale.x, scale.y), 1.0), 0.08, 0.45);
  let amount: f32 = smoothstep(0.5 - aaHalf, 0.5 + aaHalf, abs(local.x) + abs(local.y));
  return mix(sharp, (x+y)*0.5, support * amount);
}

fn finishPixel(uv: vec2f, flags: i32) -> vec4f {
  let p: vec2i = vec2i(uv * srcSize());
  let c: vec4f = loadSrc(p);
  if ((flags & 4) != 0 && sampleAux(uv).a > 0.001) { return c; }
  var rgb: vec3f = c.rgb;
  if ((flags & 1) != 0) {
    // FidelityFX CAS, no-scaling five-tap path. Convert display RGB to linear
    // for the adaptive negative lobe, then limit the result to local extrema.
    let a: vec3f = loadSrc(p+vec2i(0,1)).rgb;
    let b: vec3f = loadSrc(p+vec2i(-1,0)).rgb;
    let d: vec3f = loadSrc(p+vec2i(1,0)).rgb;
    let e: vec3f = loadSrc(p+vec2i(0,-1)).rgb;
    let lo: vec3f = min(rgb, min(min(a,b),min(d,e)));
    let hi: vec3f = max(rgb, max(max(a,b),max(d,e)));
    let low: f32 = srgbToLinear(lo).g;
    let high: f32 = srgbToLinear(hi).g;
    let amplitude: f32 = sqrt(clamp(min(low, 1.0-high)/max(high,0.00001), 0.0, 1.0));
    let w: f32 = -amplitude / (8.0 - (2.25 / 255.0) * f32(flags >> 3));
    let linear: vec3f = (srgbToLinear(rgb) + (srgbToLinear(a) + srgbToLinear(b) + srgbToLinear(d) + srgbToLinear(e))*w) / (1.0 + 4.0*w);
    rgb = clamp(linearToSrgb(max(linear,vec3f(0.0))),lo,hi);
  }
  if ((flags & 2) != 0) {
    let r: vec2f = uv * 2.0 - 1.0;
    rgb *= 1.0 - 0.075 * smoothstep(0.22, 1.75, dot(r,r));
    rgb += vec3f((noise(vec2f(p))-0.5) / 255.0);
  }
  return vec4f(rgb,c.a);
}
// SMAA 1x, bounded orthogonal search. Integer texel walks give exact distances;
// integrate crossing-pattern areas locally instead of sampling an area/search LUT.
fn smaaDelta(a: vec2i, b: vec2i) -> f32 {
  let x: vec4f = loadSrc(a);
  let y: vec4f = loadSrc(b);
  return max(abs(x.a - y.a), peak(abs(x.rgb*x.a - y.rgb*y.a)));
}
fn smaaEdges(uv: vec2f, flags: i32) -> vec4f {
  let p: vec2i = vec2i(uv * srcSize());
  let x: vec2i = vec2i(1,0);
  let y: vec2i = vec2i(0,1);
  let delta: vec2f = vec2f(smaaDelta(p,p-x), smaaDelta(p,p-y));
  var contrast: f32 = max(max(delta.x,delta.y), max(smaaDelta(p,p+x),smaaDelta(p,p+y)));
  contrast = max(contrast, max(smaaDelta(p-x,p-2*x),smaaDelta(p-y,p-2*y)));
  return vec4f(step(vec2f(max(0.08, 0.5*contrast)),delta), 0.0, 0.0);
}

// Integrate positive and negative coverage separately for a line crossing
// the pixel. A crossing inside the pixel contributes two triangular areas.
fn smaaArea(a: f32, b: f32) -> vec2f {
  if (a*b < 0.0) {
    let h: vec2f = vec2f(max(a,b), -min(a,b));
    return 0.5*h*h / abs(a-b);
  }
  let h: f32 = 0.5*(a+b);
  return vec2f(max(h,0.0), max(-h,0.0));
}

fn smaaSpan(p: vec2i, along: vec2i, normal: vec2i, edge: i32) -> vec2f {
  if (loadSrc(p)[edge] == 0.0) { return vec2f(0.0); }
  var lo: vec2i = p;
  var hi: vec2i = p;
  for (var i: i32 = 0; i<8; i++) {
    if (loadSrc(lo-along)[edge] == 0.0 ||
        max(loadSrc(lo)[1-edge],loadSrc(lo-normal)[1-edge]) > 0.0) { break; }
    lo -= along;
  }
  for (var i: i32 = 0; i<8; i++) {
    if (loadSrc(hi+along)[edge] == 0.0 ||
        max(loadSrc(hi+along)[1-edge],loadSrc(hi+along-normal)[1-edge]) > 0.0) { break; }
    hi += along;
  }
  let left: f32 = f32(dot(vec2f(p-lo),vec2f(along)));
  let span: f32 = f32(dot(vec2f(hi-lo),vec2f(along))) + 1.0;
  let a: f32 = 0.5*(loadSrc(lo)[1-edge] - loadSrc(lo-normal)[1-edge]);
  let b: f32 = 0.5*(loadSrc(hi+along)[1-edge] - loadSrc(hi+along-normal)[1-edge]);
  if (a*b < 0.0) {
    return smaaArea(mix(a,b,left/span),mix(a,b,(left+1.0)/span));
  }
  // L and U patterns meet the straight edge at the middle of the run.
  let mid: f32 = span*0.5;
  let t: f32 = clamp(mid-left,0.0,1.0);
  let h0: f32 = a*max(0.0,1.0-left/mid);
  let h1: f32 = b*max(0.0,(left+1.0-mid)/mid);
  return t*smaaArea(h0,a*max(0.0,1.0-(left+t)/mid)) +
    (1.0-t)*smaaArea(b*max(0.0,(left+t-mid)/mid),h1);
}
fn smaaWeights(uv: vec2f, flags: i32) -> vec4f {
  let p: vec2i = vec2i(uv*srcSize());
  let x: vec2i = vec2i(1,0);
  let y: vec2i = vec2i(0,1);
  return vec4f(smaaSpan(p,x,y,1), smaaSpan(p,y,x,0));
}
fn smaaBlend(uv: vec2f, flags: i32) -> vec4f {
  let p: vec2i = vec2i(uv*srcSize());
  let x: vec2i = vec2i(1,0);
  let y: vec2i = vec2i(0,1);
  let w: vec4f = loadAux(p);
  let wh: vec2f = vec2f(w.z,loadAux(p+x).w);
  let wv: vec2f = vec2f(w.x,loadAux(p+y).y);
  var axis: vec2i = y;
  var weights: vec2f = wv;
  if (max(wh.x,wh.y) > max(wv.x,wv.y)) { axis = x; weights = wh; }
  let center: vec4f = loadSrc(p);
  let sum: f32 = weights.x+weights.y;
  if (sum == 0.0) { return center; }
  // Resolve in premultiplied space so transparent sprite edges retain hue.
  let coverage: vec2f = weights*weights/sum;
  let l: vec4f = loadSrc(p-axis);
  let r: vec4f = loadSrc(p+axis);
  let rgb: vec3f = center.rgb*center.a*(1.0-coverage.x-coverage.y)
    + l.rgb*l.a*coverage.x + r.rgb*r.a*coverage.y;
  let alpha: f32 = center.a*(1.0-coverage.x-coverage.y) + l.a*coverage.x + r.a*coverage.y;
  return vec4f(rgb/max(alpha,0.00001),alpha);
}
`;

export function postModuleWGSL(): string {
  const entries = Object.values(ultraEntry).map(name =>
    `@fragment fn fs_${name}(in: VsOut) -> @location(0) vec4f { return ${name}(in.uv,u.i0.y); }`);
  return POST_BINDINGS_WGSL + ULTRA_WGSL + entries.join('\n');
}

// The coarse atlas stores 32 directional intervals per 4x4 probe. Cascade 0
// integrates 16 near intervals, each merging the corresponding pair above it.
export const CASCADE_WGSL = /* wgsl */ `
@group(0) @binding(0) var plate: texture_2d<f32>;
@group(0) @binding(1) var seeds: texture_2d<f32>;
@group(0) @binding(2) var upper: texture_2d<f32>;
@group(0) @binding(3) var previous: texture_2d<f32>;
@group(0) @binding(4) var surface: texture_2d<f32>;
@group(0) @binding(5) var outputTex: texture_storage_2d<rgba16float,write>;
@group(0) @binding(6) var<uniform> params: vec4f; // tile, cascade, reprojection delta

fn blocked(p: vec2i) -> bool {
  return any(p < vec2i(0)) || any(p >= vec2i(textureDimensions(plate))) || textureLoad(plate,p,0).a > 0.35;
}
fn incoming(p: vec2i) -> vec3f {
  let base = textureLoad(plate,p,0).rgb;
  let q = (vec2f(p)+0.5)/vec2f(textureDimensions(plate));
  let old = q + params.zw;
  if (any(old < vec2f(0)) || any(old >= vec2f(1))) { return base; }
  let albedo = textureLoad(surface,vec2i(q*vec2f(textureDimensions(surface))),0).rgb;
  let gi = textureLoad(previous,vec2i(old*vec2f(textureDimensions(previous))),0).rgb;
  return min(vec3f(1),base + gi * albedo * 0.40);
}
fn mergeFar(p: vec2f, ray: i32) -> vec3f {
  let loc = p/4.0-0.5;
  let f = fract(loc);
  var sum = vec3f(0);
  var mass = 0.0;
  for (var i = 0; i < 4; i++) {
    let d = vec2i(i&1,i>>1);
    let probe = vec2i(floor(loc))+d;
    let center = probe*4+2;
    // Reject taps across an edge, including diagonal corner shortcuts.
    if (blocked(center) || blocked(vec2i(center.x,i32(p.y))) || blocked(vec2i(i32(p.x),center.y)) ||
        blocked((center+vec2i(p))/2)) { continue; }
    let w = mix(1.0-f,f,vec2f(d));
    let addr = probe * vec2i(8,4) + vec2i((ray%4)*2,ray/4);
    sum += (textureLoad(upper,addr,0).rgb + textureLoad(upper,addr+vec2i(1,0),0).rgb)*0.5*w.x*w.y;
    mass += w.x*w.y;
  }
  return sum/max(0.0001,mass);
}
@compute @workgroup_size(8,8)
fn cascade(@builtin(global_invocation_id) gid: vec3u) {
  if (any(gid.xy >= textureDimensions(outputTex))) { return; }
  let far = params.y > 0.5;
  let id = vec2i(gid.xy);
  let tile = max(params.x,1.0);
  let origin = vec2f(select(id,id/vec2i(8,4)*4+2,far))+0.5;
  var flux = vec3f(0);
  var ao = 0.0;
  let count = select(16,1,far);
  if (!blocked(vec2i(origin))) {
    for (var i = 0; i < count; i++) {
      let angle = select(f32(i)*2.0+1.0,f32(id.x%8+8*(id.y%4))+0.5,far)*0.19634954;
      let dir = vec2f(cos(angle),sin(angle));
      let boundary = 1.5*tile;
      let limit = select(boundary,9.0*tile,far);
      var t = select(0.75,boundary,far);
      var trans = 1.0;
      for (var j = 0; j < 48; j++) {
        if (t >= limit) { break; }
        let q = origin + dir*t;
        let cell = vec2i(floor(q));
        if (blocked(cell)) {
          if (all(cell >= vec2i(0)) && all(cell < vec2i(textureDimensions(plate)))) {
            ao += 1.0-smoothstep(0.0,1.35,t/tile);
          }
          trans = 0.0; break;
        }
        let bytes = floor(textureLoad(seeds,cell,0)*255.0+0.5);
        let nearest = bytes.xy+bytes.zw*256.0;
        let sdf = select(tile,length(q-nearest+0.5)-0.707107,nearest.x>0.0);
        let stepSize = min(clamp(sdf,0.5,0.5*tile),limit-t);
        let c = incoming(cell);
        let a = 1.0-exp(-max(c.r,max(c.g,c.b))*stepSize*4.0/tile);
        let r = t/tile;
        flux += c*(trans*a/(1.0+r*0.28+r*r*0.06));
        trans *= 1.0-a;
        t += stepSize;
      }
      if (!far && t >= limit && trans > 0.001) { flux += trans*mergeFar(origin,i); }
    }
  }
  textureStore(outputTex,id,vec4f(flux/f32(count),1.0-ao/f32(count)));
}
`;
