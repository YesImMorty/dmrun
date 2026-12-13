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

// Emit reflected light in linear space. Alpha zero marks a structural silhouette.
// Smooth dark floors remain receivers unless the authored light plate or a local edge blocks them.
fn plate(uv: vec2f, flags: i32) -> vec4f {
  let texel: vec2f = 1.0 / srcSize();
  var emission: vec3f = vec3f(0.0);
  var avgLin: vec3f = vec3f(0.0);
  var darkest: f32 = 1.0;
  var brightest: f32 = 0.0;
  var energy: f32 = 0.0;
  for (var i: i32 = 0; i < 4; i++) {
    let q: vec2f = uv + vec2f(f32(i & 1) - 0.5, f32(i >> 1) - 0.5) * texel * u.f0.x;
    let c: vec4f = sampleSrc(q);
    var y: f32 = luminance(c.rgb) * c.a;
    darkest = min(darkest, y);
    brightest = max(brightest, y);
    let pk: f32 = peak(c.rgb);
    let chroma: f32 = pk - min(c.r, min(c.g, c.b));
    let cLin: vec3f = c.rgb * c.rgb;
    avgLin += cLin * c.a * 0.25;
    // Require genuinely bright & saturated highlights so ordinary diffuse props
    // (plants, vending machines, uniforms) never falsely glow like neon lamps.
    let strength: f32 = smoothstep(0.86, 0.99, pk) * smoothstep(0.16, 0.44, chroma) * c.a;
    emission += cLin * strength * 0.25;
    energy += y * 0.25;
  }
  let lamp: vec4f = sampleAux(uv);
  var direct: f32 = energy;
  if ((flags & 1) != 0) {
    direct = mix(1.0, luminance(lamp.rgb), lamp.a);
    let lampLin: vec3f = lamp.rgb * lamp.rgb;
    let lampHot: f32 = smoothstep(0.45, 0.95, luminance(lamp.rgb)) * lamp.a;
    let diffuseBounce: vec3f = avgLin * lampLin * (0.28 * lamp.a);
    let lampBounce: vec3f = lampLin * (0.22 * lampHot);
    emission = emission * (0.55 + 0.45 * direct) + diffuseBounce + lampBounce;
  }
  var edge: f32 = max(luminance(sampleSrc(uv + vec2f(2.0, 0.0) * texel).rgb),
                   luminance(sampleSrc(uv - vec2f(2.0, 0.0) * texel).rgb));
  edge = max(edge, max(luminance(sampleSrc(uv + vec2f(0.0, 2.0) * texel).rgb),
                       luminance(sampleSrc(uv - vec2f(0.0, 2.0) * texel).rgb)));
  let wall: bool = (darkest < 0.10 && max(edge, brightest) - darkest > 0.09) ||
              ((flags & 1) != 0 && direct < 0.055);
  var guide: f32 = 0.08 + 0.92 * (direct * 0.7 + energy * 0.3);
  if (wall) { guide = 0.0; }
  return vec4f(emission, guide);
}

// Base-256 encoding also preserves exact integer coordinates on WebGL2 RGBA8-only devices.
fn seed(uv: vec2f, flags: i32) -> vec4f {
  if (sampleSrc(uv).a > 0.001) { return vec4f(0.0); }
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

// Eight stratified directions, bounded sphere steps and angular visibility for area emitters.
// The maximum stride limits how far a ray can skip over a small light in open space.
fn transport(uv: vec2f, flags: i32) -> vec4f {
  let dims: vec2f = srcSize();
  let origin: vec2f = uv * dims;
  let center: vec4f = sampleSrc(uv);
  var flux: vec3f = vec3f(0.0);
  let scale = u.f0.x;
  var contact: f32 = 0.0;
  if ((flags & 1) != 0 && center.a > 0.001) {
    let rotation: f32 = noise(floor(origin)) * 0.78539816;
    var dir: vec2f = vec2f(cos(rotation), sin(rotation));
    for (var ray: i32 = 0; ray < 8; ray++) {
      var travel: f32 = 1.0;
      var visibility: f32 = 1.0;
      for (var stepIndex: i32 = 0; stepIndex < 10; stepIndex++) {
        let pos: vec2f = origin + dir * (travel * scale);
        if (pos.x < 0.0 || pos.y < 0.0 || pos.x >= dims.x || pos.y >= dims.y) { break; }
        let site: vec2f = unpackSeed(loadAux(vec2i(pos)));
        var distanceToWall: f32 = 64.0;
        if (site.x >= 0.0) { distanceToWall = max(0.0, length(pos - site - 0.5) - 0.7071) / scale; }
        if (distanceToWall < 0.12) {
          contact += max(0.0, 1.0 - travel / 4.0) * 0.125;
          break;
        }
        visibility = min(visibility, clamp(3.5 * distanceToWall / travel, 0.0, 1.0));
        let stride: f32 = clamp(distanceToWall, 0.75, 3.75);
        flux += sampleSrc(pos / dims).rgb * (visibility * stride / (5.0 + travel * travel * 0.12));
        travel += stride;
        if (travel > 30.0) { break; }
      }
      dir = vec2f(dir.x - dir.y, dir.x + dir.y) * 0.70710678;
    }
    flux *= 0.125;
  }
  if ((flags & 2) != 0 && center.a > 0.001) {
    var scatter = vec3f(0.0);
    // Gather a radial halo over three distance bands, attenuated by intervening darkness.
    for (var ray: i32 = 0; ray < 8; ray++) {
      let angle: f32 = f32(ray) * 0.78539816;
      var dir: vec2f = vec2f(cos(angle), sin(angle)) / dims;
      var transmission: f32 = 1.0;
      for (var band: i32 = 1; band <= 3; band++) {
        let q: vec2f = uv + dir * (f32(band * band) * scale);
        let haze: vec4f = sampleSrc(q);
        transmission *= smoothstep(0.005, 0.08, haze.a);
        scatter += haze.rgb * (0.018 * transmission / f32(band));
      }
    }
    flux += min(scatter, vec3f(0.24));
  }
  return vec4f(flux + vec3f(0.04 - contact * 0.032), center.a);
}

fn bilateral(uv: vec2f, flags: i32) -> vec4f {
  let texel: vec2f = 1.0 / srcSize();
  var guide: f32 = sampleAux(uv).a;
  var total: vec4f = vec4f(0.0);
  var weights: f32 = 0.0;
  for (var y: i32 = -1; y <= 1; y++) {
    for (var x: i32 = -1; x <= 1; x++) {
      let tap: vec4f = sampleSrc(uv + vec2f(f32(x), f32(y)) * texel);
      let spatial: f32 = f32((2 - abs(x)) * (2 - abs(y)));
      let weight: f32 = spatial / (1.0 + 36.0 * abs(tap.a - guide));
      total += tap * weight;
      weights += weight;
    }
  }
  return total / weights;
}
fn heightAt(uv: vec2f) -> f32 { return luminance(sampleSrc(uv).rgb); }
fn material(uv: vec2f, flags: i32) -> vec4f {
  let base: vec4f = sampleSrc(uv);
  // Reconstruct quarter-resolution light using the full-resolution receiver as the range guide.
  var field = sampleAux(uv);
  if ((flags & 2) != 0) {
    let dims = vec2f(textureDimensions(dstTex));
    let coord = uv * dims - 0.5;
    let frac = fract(coord);
    var sum = vec4f(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
      let corner = vec2f(f32(i & 1), f32(i >> 1));
      let p = floor(coord) + corner;
      let neighbor = sampleSrc((p + 0.5) / dims);
      let spatial = mix(vec2f(1.0) - frac, frac, corner);
      let difference = abs(luminance(base.rgb) * base.a - luminance(neighbor.rgb) * neighbor.a);
      let weight = spatial.x * spatial.y / (1.0 + 36.0 * difference);
      sum += loadAux(vec2i(p)) * weight;
      total += weight;
    }
    field = sum / total;
  }
  let indirect: vec3f = field.rgb - vec3f(0.04);
  // Protect bright lit sprites (characters, plants, machines) from neon self-blowout
  // while keeping soft bounce in shadows and subtle contact AO near walls.
  let highlightProtect: f32 = 1.0 - smoothstep(0.32, 0.88, luminance(base.rgb)) * 0.72;
  let bounceAdd: vec3f = max(indirect, vec3f(0.0)) * highlightProtect;
  let contactSub: vec3f = min(indirect, vec3f(0.0));
  var rgb: vec3f = base.rgb + clamp(bounceAdd + contactSub, vec3f(-0.04), vec3f(1.0)) * (vec3f(0.025) + 0.065 * base.rgb);
  if ((flags & 1) != 0) {
    let dx: vec2f = vec2f(1.0 / srcSize().x, 0.0);
    let dy: vec2f = vec2f(0.0, 1.0 / srcSize().y);
    let a: f32 = heightAt(uv-dx+dy);
    let b: f32 = heightAt(uv+dy);
    let c: f32 = heightAt(uv+dx+dy);
    let d: f32 = heightAt(uv-dx);
    let f: f32 = heightAt(uv+dx);
    let g: f32 = heightAt(uv-dx-dy);
    let h: f32 = heightAt(uv-dy);
    var i: f32 = heightAt(uv+dx-dy);
    let n: vec3f = normalize(vec3f((a+2.0*d+g-c-2.0*f-i)*0.7, (g+2.0*h+i-a-2.0*b-c)*0.7, 1.0));
    let lx: vec4f = sampleAux(uv+dx*4.0) - sampleAux(uv-dx*4.0);
    let ly: vec4f = sampleAux(uv+dy*4.0) - sampleAux(uv-dy*4.0);
    let slope: vec2f = vec2f(lx.a + luminance(lx.rgb), ly.a + luminance(ly.rgb));
    let light: vec3f = normalize(vec3f(slope * 4.0, 0.38));
    let halfway: vec3f = normalize(light + vec3f(0.0, 0.0, 1.0));
    let gloss: f32 = pow(max(0.0, dot(n, halfway)), 22.0) * smoothstep(0.015, 0.19, length(slope));
    rgb += base.rgb * (dot(n, light) - light.z) * 0.06 +
           (vec3f(0.016) + clamp(indirect, vec3f(0.0), vec3f(1.0)) * 0.018) * gloss * smoothstep(0.02, 0.25, peak(base.rgb));
  }
  return vec4f(max(rgb, vec3f(0.0)), base.a);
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
    let low: f32 = lo.g*lo.g;
    let high: f32 = hi.g*hi.g;
    let amplitude: f32 = sqrt(clamp(min(low, 1.0-high)/max(high,0.00001), 0.0, 1.0));
    let w: f32 = -amplitude / (8.0 - 0.75 * f32(flags >> 3));
    let linear: vec3f = (rgb*rgb + (a*a + b*b + d*d + e*e)*w) / (1.0 + 4.0*w);
    rgb = clamp(sqrt(max(linear,vec3f(0.0))),lo,hi);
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
