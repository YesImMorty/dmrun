export const POST_SAMPLE_GLSL = `// Retained pixel-art planes use the same rounded straight texels as an
// explicit RGBA8 conversion. Smooth text interpolates premultiplied coverage.
vec3 srgbToLinear(vec3 c) {
  return mix(pow(max((c + 0.055) / 1.055, vec3(0.0)), vec3(2.4)), c / 12.92, lessThanEqual(c, vec3(0.04045)));
}
vec3 linearToSrgb(vec3 c) {
  return mix(1.055 * pow(max(c, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, c * 12.92, lessThanEqual(c, vec3(0.0031308)));
}
float wallAt(vec2 q) {
  ivec2 cell = ivec2(floor((q * wallTransform.xy - wallTransform.zw) / 32.0));
  return texelFetch(dst, clamp(cell, ivec2(0), ivec2(textureSize(dst,0))-1), 0).g;
}
vec4 straightTexel(vec4 c, int encoding) {
  if (encoding == 0) return c;
  c.rgb = c.a > 0.0 ? clamp(c.rgb / c.a, 0.0, 1.0) : vec3(0.0);
  if (encoding == 2) c.rgb = floor(c.rgb * 255.0 + 0.5) / 255.0;
  return c;
}
vec4 sampleStraight(sampler2D tex, vec2 q, int encoding) {
  if (encoding != 2) return straightTexel(textureLod(tex, q, 0.0), encoding);
  ivec2 dims = textureSize(tex, 0), hi = dims - 1;
  vec2 p = q * vec2(dims) - 0.5;
  ivec2 lo = ivec2(floor(p));
  vec2 f = fract(p);
  vec4 a = straightTexel(texelFetch(tex, clamp(lo, ivec2(0), hi), 0), 2);
  vec4 b = straightTexel(texelFetch(tex, clamp(lo + ivec2(1,0), ivec2(0), hi), 0), 2);
  vec4 c = straightTexel(texelFetch(tex, clamp(lo + ivec2(0,1), ivec2(0), hi), 0), 2);
  vec4 d = straightTexel(texelFetch(tex, clamp(lo + ivec2(1,1), ivec2(0), hi), 0), 2);
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}`;

/** Specialized entry points let the driver eliminate unrelated loops from each pass. */
export const ULTRA_GLSL = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
in vec2 uv;
out vec4 result;
uniform sampler2D src, dst;
uniform vec2 pixelScale;
uniform vec4 wallTransform;
uniform int mode;
uniform int premultiplied, auxPremultiplied;
${POST_SAMPLE_GLSL}
vec2 srcSize() { return vec2(textureSize(src,0)); }
vec2 pixelRatio() { return pixelScale; }
vec4 sampleSrc(vec2 q) { return sampleStraight(src,q,premultiplied); }
vec4 sampleAux(vec2 q) { return sampleStraight(dst,q,auxPremultiplied); }
vec4 loadSrc(ivec2 p) { return straightTexel(texelFetch(src,clamp(p,ivec2(0),textureSize(src,0)-1),0),premultiplied); }
vec4 loadAux(ivec2 p) { return straightTexel(texelFetch(dst,clamp(p,ivec2(0),textureSize(dst,0)-1),0),auxPremultiplied); }
float luminance(vec3 rgb) { return dot(rgb, vec3(0.2126, 0.7152, 0.0722)); }
float peak(vec3 rgb) { return max(rgb.r, max(rgb.g, rgb.b)); }
float noise(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }

// RGB is the authored light before inverse alpha. Alpha carries coverage only.
vec4 packLight(vec2 uv, int flags) {
  vec4 lamp = sampleSrc(uv);
  return vec4(srgbToLinear(lamp.rgb) * lamp.a, sampleAux(uv).a);
}
vec4 occlude(vec2 uv, int flags) {
  if (wallAt(uv) > 0.35) { return vec4(0.0, 0.0, 0.0, 1.0); }
  return vec4(sampleSrc(uv).rgb, 0.0);
}
vec3 lampAt(vec2 q, int flags) {
  vec4 lamp = sampleAux(q);
  if ((flags & 2) != 0) { return lamp.rgb; }
  return srgbToLinear(lamp.rgb) * lamp.a;
}
float chromaOf(vec3 c) { return peak(c) - min(c.r, min(c.g, c.b)); }
vec4 plate(vec2 uv, int flags) {
  if ((flags & 1) == 0) { return vec4(0.0); }
  vec2 stepUV = pixelScale.x / srcSize();
  vec3 emission = vec3(0.0);
  vec3 lamp = lampAt(uv, flags);
  vec3 localAvg = vec3(0.0);
  for (int i = 0; i < 4; i++) {
    vec2 delta = vec2(float(i & 1) - 0.5, float(i >> 1) - 0.5) * stepUV * 1.4;
    vec2 q = uv + delta;
    vec4 c = sampleSrc(q);
    vec3 surface = srgbToLinear(c.rgb) * c.a;
    if ((flags & 2) != 0) { emission += surface * sampleAux(q).a * 0.25; }
    emission += (surface - min(surface.r,min(surface.g,surface.b))) * lamp * 0.015;
    vec2 axis = i >= 2 ? vec2(0.0,delta.x) : vec2(delta.x,0.0);
    localAvg += (lampAt(uv + axis * (6.0 / 0.7), flags) +
      lampAt(uv + axis * (18.0 / 0.7), flags)) * 0.125;
  }
  float colored = smoothstep(0.10, 0.35, chromaOf(lamp)) * smoothstep(0.45, 1.0, peak(lamp));
  emission += max(max(lamp - localAvg - 0.08, vec3(0.0)), lamp * colored * 0.7);
  return vec4(min(emission, vec3(1.0)), 0.0);
}

// Base-256 encoding also preserves exact integer coordinates on WebGL2 RGBA8-only devices.
vec4 seed(vec2 uv, int flags) {
  if (sampleSrc(uv).a <= 0.35) { return vec4(0.0); }
  vec2 xy = floor(uv * srcSize()) + 1.0;
  vec2 hi = floor(xy / 256.0);
  return vec4(xy - hi * 256.0, hi) / 255.0;
}
vec2 unpackSeed(vec4 value) {
  vec4 bytes = floor(value * 255.0 + 0.5);
  return bytes.xy + bytes.zw * 256.0 - 1.0;
}
vec4 flood(vec2 uv, int stride) {
  ivec2 p = ivec2(uv * srcSize());
  float best = 1.0e20;
  vec4 result = vec4(0.0);
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      vec4 candidate = loadSrc(p + ivec2(x, y) * stride);
      vec2 site = unpackSeed(candidate);
      vec2 offset = site - vec2(p);
      float d = dot(offset, offset);
      if (site.x >= 0.0 && d < best) { best = d; result = candidate; }
    }
  }
  return result;
}

// Bin local maxima and emissive coverage into energy-weighted centroids.
vec4 peaks(vec2 uv, int flags) {
  vec2 sum = vec2(0.0);
  float weight = 0.0;
  float power = 0.0;
  for (int j = 0; j < 8; j++) {
    for (int i = 0; i < 8; i++) {
      vec2 q = uv + (vec2(float(i), float(j)) - 3.5) / 64.0;
      float energy = peak(sampleSrc(q).rgb);
      float w = energy * energy;
      sum += q * w;
      weight += w;
      power = max(power, energy);
    }
  }
  return vec4(sum / max(weight,0.00001), power, 1.0);
}
float sdf(vec2 p) {
  vec2 site = unpackSeed(loadSrc(ivec2(p)));
  if (site.x < 0.0) { return 1e4; }
  return length(p - site - 0.5) - 0.707107;
}
float coneTrace(vec2 start, vec2 dir, float dist, float bulb, float tile) {
  float t = 0.75;
  float vis = 1.0;
  if (sdf(start) <= 0.0) {
    vec2 normal = vec2(sdf(start + vec2(1.0,0.0)) - sdf(start - vec2(1.0,0.0)),
                       sdf(start + vec2(0.0,1.0)) - sdf(start - vec2(0.0,1.0)));
    if (dot(normal, dir) <= 0.0) { return 0.0; }
    t = 1.5;
  }
  for (int j = 0; j < 36; j++) {
    if (t >= dist - 0.5) { break; }
    vec2 p = start + t * dir;
    if (any(lessThan(p,vec2(0.0))) || any(greaterThanEqual(p,srcSize()))) { break; }
    float d = sdf(p);
    if (d <= 0.0) { return 0.0; }
    vis = min(vis, clamp(dist * d / (t * max(0.05,bulb)), 0.0, 1.0));
    t += clamp(d, 0.5, tile * 0.85);
  }
  return vis;
}
vec4 directLight(vec2 uv, int count) {
  vec2 start = uv * srcSize();
  float tile = max(pixelScale.x,1.0);
  vec3 beamRgb = vec3(0.0);
  // Purely additive raytraced volumetric cones; never carve subtractive black
  // circles around wall-mounted APCs, lamps, or neighbor-room lights.
  for (int i = 0; i < 64; i++) {
    if (count == 0 || i >= count) { break; }
    vec4 a = loadAux(ivec2(0,i)) * 255.0;
    vec4 b = loadAux(ivec2(1,i)) * 255.0;
    vec4 c = loadAux(ivec2(2,i));
    if (c.a <= 0.001 || c.a > 65.5 / 180.0) { continue; }
    vec2 pos = ((a.xz + a.yw * 256.0 - 8192.0) / 16.0) * srcSize() / wallTransform.xy;
    if (sdf(pos) <= 0.0) { continue; }
    float radius = (b.x + b.y * 256.0) * tile / 512.0;
    float dist = length(pos - start);
    if (radius <= 0.0 || dist >= radius) { continue; }
    float angle = b.w * (6.2831853 / 255.0);
    float edge = cos(c.a * 3.14159265);
    float facing = dist > 0.1 ? dot(start - pos, vec2(cos(angle), sin(angle))) / dist : 1.0;
    if (facing < edge) { continue; }
    float bulb = b.z * tile / 128.0;
    float radial = 1.0 - smoothstep(0.45, 1.0, dist / radius);
    float rayVis = dist > 0.75 ? coneTrace(start, (pos - start) / dist, dist, bulb, tile) : 1.0;
    vec3 scatter = srgbToLinear(c.rgb) * (0.15 * smoothstep(edge, mix(edge, 1.0, 0.45), facing));
    beamRgb += scatter * (radial * rayVis);
  }
  // 89/255 stays below 0.35 even after storage quantization. Keep R = 1.0 (no black carving).
  return vec4(1.0, min(beamRgb, vec3(89.0 / 255.0)));
}
vec4 carve(vec2 uv, int flags) {
  vec4 field = sampleSrc(uv);
  float localAO = mix(1.0, 0.84 + 0.16 * smoothstep(0.15, 0.85, field.a), clamp(pixelScale.x, 0.0, 1.0));
  return vec4(field.rgb, localAO);
}
vec4 protect(vec2 uv, int flags) {
  return mix(sampleSrc(uv),vec4(0.0,0.0,0.0,1.0),sampleAux(uv).a);
}
vec4 reproject(vec2 uv, int flags) {
  vec2 q = uv + wallTransform.xy;
  vec4 current = sampleSrc(uv);
  if (any(lessThan(q,vec2(0.0))) || any(greaterThanEqual(q,vec2(1.0)))) { return current; }
  vec4 old = sampleAux(q);
  float confidence = 0.7 * (1.0 - smoothstep(0.03,0.18,length(old-current)));
  return mix(current,old,confidence);
}

// Distances in field texels. Each ray may redistribute at most its incident energy.
vec4 transport(vec2 uv, int flags) {
  vec2 dims = srcSize();
  vec2 origin = uv * dims;
  if ((flags & 1) == 0 || sampleSrc(uv).a > 0.35) { return vec4(0.0,0.0,0.0,1.0); }
  bool fast = (flags & 4) != 0;
  int rayCount = fast ? 8 : 16;
  int maxSteps = fast ? 16 : 24;
  float rayWeight = fast ? 0.125 : 0.0625;
  float rotC = fast ? 0.70710678 : 0.92387953;
  float rotS = fast ? 0.70710678 : 0.38268343;
  float tile = max(pixelScale.x, 1.0);
  float maxRange = (fast ? 8.0 : 9.0) * tile;
  vec3 flux = vec3(0.0);
  float contact = 0.0;
  float angle = noise(floor(uv * wallTransform.xy + wallTransform.zw)) * (fast ? 0.78539816 : 0.39269908);
  vec2 dir = vec2(cos(angle),sin(angle));
  for (int ray = 0; ray < 16; ray++) {
    if (ray >= rayCount) { break; }
    float travel = 0.75;
    float transmittance = 1.0;
    for (int j = 0; j < 24; j++) {
      if (j >= maxSteps) { break; }
      vec2 pos = origin + dir * travel;
      if (travel > maxRange || pos.x < 0.0 || pos.y < 0.0 || pos.x >= dims.x || pos.y >= dims.y) { break; }
      vec2 site = unpackSeed(loadAux(ivec2(pos)));
      float distanceToWall = tile;
      if (site.x >= 0.0) { distanceToWall = length(pos - site - 0.5) - 0.707107; }
      vec4 tap = loadSrc(ivec2(pos));
      if (distanceToWall <= 0.0 || tap.a > 0.35) {
        contact += (1.0 - smoothstep(0.0, 1.35, travel / tile)) * rayWeight;
        break;
      }
      float stride = min(clamp(distanceToWall, 0.55, tile * (fast ? 0.65 : 0.5)), maxRange - travel);
      float alpha = 1.0 - exp(-peak(tap.rgb) * (stride / tile) * 4.0);
      float t = travel / tile;
      flux += tap.rgb * (transmittance * alpha * rayWeight / (1.0 + t * 0.28 + t * t * 0.06));
      transmittance *= (1.0 - alpha);
      if (stride <= 0.0 || transmittance < 0.03) { break; }
      travel += stride;
    }
    dir = dir * rotC + vec2(-dir.y,dir.x) * rotS;
  }
  return vec4(flux, 1.0 - contact);
}

vec4 bilateral(vec2 uv, int flags) {
  ivec2 p = ivec2(uv * srcSize());
  if (loadAux(p).a > 0.35) { return loadSrc(p); }
  vec4 total = vec4(0.0);
  float weights = 0.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      ivec2 q = p + ivec2(x,y)*max(flags,1);
      bool closed = false;
      for (int k = 1; k <= flags; k++) {
        if (loadAux(p + ivec2(x,y)*k).a > 0.35 || loadAux(p + ivec2(x,0)*k).a > 0.35 ||
            loadAux(p + ivec2(0,y)*k).a > 0.35) { closed = true; break; }
      }
      if (closed) { continue; }
      float weight = float((2 - abs(x)) * (2 - abs(y)));
      total += loadSrc(q) * weight;
      weights += weight;
    }
  }
  return total / weights;
}
float dustLayer(vec2 p) {
  vec2 cell = floor(p);
  vec2 d = fract(p) - 0.5;
  return noise(cell) * (1.0 - smoothstep(0.0,0.24,dot(d,d)));
}
vec4 material(vec2 uv, int flags) {
  vec4 base = sampleSrc(uv);
  // Dynamic material variant reads the retained direct visibility texture.
  if ((flags & 4) != 0) {
    if (base.a == 0.0 || peak(base.rgb) == 0.0) { return base; }
    vec3 beam = loadAux(ivec2(uv * vec2(textureSize(dst,0)))).gba;
    if (peak(beam) == 0.0) { return base; }
    vec2 p = uv * wallTransform.xy + wallTransform.zw;
    float t = pixelScale.y;
    float dust = 0.6 * dustLayer(p * 0.18 + t * vec2(0.16,-0.21))
               + 0.4 * dustLayer(p * 0.36 + t * vec2(-0.23,-0.32));
    vec3 linear = srgbToLinear(base.rgb);
    vec3 air = beam * (0.28 + 0.72 * dust * pixelScale.x);
    return vec4(linearToSrgb(linear + air * (1.0 - linear)),base.a);
  }
  vec4 field = sampleAux(uv);
  vec3 baseLin = srgbToLinear(base.rgb);
  float localAO = mix(1.0, 0.84 + 0.16 * smoothstep(0.15, 0.85, field.a), clamp(pixelScale.x, 0.0, 1.0));
  vec3 authored = baseLin * ((flags & 1) != 0 ? field.a : localAO);
  // Redistribute the available contrast without adding energy to black or white.
  vec3 tint = max(vec3(0.0),vec3(peak(field.rgb)) - field.rgb);
  vec3 lit = authored * (1.0 - clamp(tint * pixelScale.x * 2.5,vec3(0.0),vec3(0.35)));
  return vec4(min(base.rgb,linearToSrgb(lit)),base.a);
}

vec4 coverage(vec2 uv, int flags) {
  float prev = sampleSrc(uv).a;
  float alpha = sampleAux(uv).a;
  if (flags == 1) { return vec4(max(alpha, prev)); }
  return vec4(prev * (1.0 - alpha));
}
vec4 guard(vec2 uv, int flags) {
  float alpha = 0.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      alpha = max(alpha, loadSrc(ivec2(uv * srcSize()) + ivec2(x,y)).a);
    }
  }
  return vec4(alpha);
}

float colorDistance(vec4 a, vec4 b) {
  return luminance(abs(a.rgb * a.a - b.rgb * b.a)) + abs(a.a-b.a);
}
vec4 upscale(vec2 uv, int flags) {
  vec2 dims = srcSize();
  vec2 p = uv * dims;
  ivec2 cell = ivec2(p);
  vec4 center = loadSrc(cell);
  if ((flags & 3) == 0 || ((flags & 4) != 0 && sampleAux(uv).a > 0.001)) { return center; }
  vec2 edge = floor(p + 0.5);
  vec2 scale = pixelRatio();
  vec2 sharpUV = (edge + clamp((p-edge)*scale, vec2(-0.5), vec2(0.5))) / dims;
  vec4 sharp = sampleSrc(sharpUV);
  if ((flags & 3) != 2 || min(scale.x,scale.y) <= 1.0) { return sharp; }
  // Reconstruct only a supported diagonal corner. Opposite-side agreement rejects
  // isolated pixels, thin lines and straight stair treads that should stay crisp.
  vec2 local = fract(p) - 0.5;
  ivec2 side = ivec2(sign(local));
  vec4 x = loadSrc(cell + ivec2(side.x,0));
  vec4 y = loadSrc(cell + ivec2(0,side.y));
  vec4 diagonal = loadSrc(cell + side);
  vec4 ox = loadSrc(cell - ivec2(side.x,0));
  vec4 oy = loadSrc(cell - ivec2(0,side.y));
  float delta = min(colorDistance(center,x), colorDistance(center,y));
  float coherence = max(colorDistance(x,y), min(colorDistance(x,diagonal),colorDistance(y,diagonal)));
  float bodySupport = min(colorDistance(center, ox), colorDistance(center, oy));
  float notThin = 1.0 - smoothstep(0.06, 0.22, bodySupport);
  float support = smoothstep(0.022, 0.13, delta - coherence * 2.0) * notThin;
  float aaHalf = clamp(0.65 / max(min(scale.x, scale.y), 1.0), 0.08, 0.45);
  float amount = smoothstep(0.5 - aaHalf, 0.5 + aaHalf, abs(local.x) + abs(local.y));
  return mix(sharp, (x+y)*0.5, support * amount);
}

vec4 finishPixel(vec2 uv, int flags) {
  ivec2 p = ivec2(uv * srcSize());
  vec4 c = loadSrc(p);
  if ((flags & 4) != 0 && sampleAux(uv).a > 0.001) { return c; }
  vec3 rgb = c.rgb;
  if ((flags & 1) != 0) {
    // FidelityFX CAS, no-scaling five-tap path. Convert display RGB to linear
    // for the adaptive negative lobe, then limit the result to local extrema.
    vec3 a = loadSrc(p+ivec2(0,1)).rgb;
    vec3 b = loadSrc(p+ivec2(-1,0)).rgb;
    vec3 d = loadSrc(p+ivec2(1,0)).rgb;
    vec3 e = loadSrc(p+ivec2(0,-1)).rgb;
    vec3 lo = min(rgb, min(min(a,b),min(d,e)));
    vec3 hi = max(rgb, max(max(a,b),max(d,e)));
    float low = srgbToLinear(lo).g;
    float high = srgbToLinear(hi).g;
    float amplitude = sqrt(clamp(min(low, 1.0-high)/max(high,0.00001), 0.0, 1.0));
    float w = -amplitude / (8.0 - (2.25 / 255.0) * float(flags >> 3));
    vec3 linear = (srgbToLinear(rgb) + (srgbToLinear(a) + srgbToLinear(b) + srgbToLinear(d) + srgbToLinear(e))*w) / (1.0 + 4.0*w);
    rgb = clamp(linearToSrgb(max(linear,vec3(0.0))),lo,hi);
  }
  if ((flags & 2) != 0) {
    vec2 r = uv * 2.0 - 1.0;
    rgb *= 1.0 - 0.075 * smoothstep(0.22, 1.75, dot(r,r));
    rgb += vec3((noise(vec2(p))-0.5) / 255.0);
  }
  return vec4(rgb,c.a);
}
// SMAA 1x, bounded orthogonal search. Integer texel walks give exact distances;
// integrate crossing-pattern areas locally instead of sampling an area/search LUT.
float smaaDelta(ivec2 a, ivec2 b) {
  vec4 x = loadSrc(a), y = loadSrc(b);
  return max(abs(x.a - y.a), peak(abs(x.rgb*x.a - y.rgb*y.a)));
}
vec4 smaaEdges(vec2 uv, int flags) {
  ivec2 p = ivec2(uv * srcSize()), x = ivec2(1,0), y = ivec2(0,1);
  vec2 delta = vec2(smaaDelta(p,p-x), smaaDelta(p,p-y));
  float contrast = max(max(delta.x,delta.y), max(smaaDelta(p,p+x),smaaDelta(p,p+y)));
  contrast = max(contrast, max(smaaDelta(p-x,p-2*x),smaaDelta(p-y,p-2*y)));
  return vec4(step(vec2(max(0.08, 0.5*contrast)),delta), 0.0, 0.0);
}

// Integrate positive and negative coverage separately for a line crossing
// the pixel. A crossing inside the pixel contributes two triangular areas.
vec2 smaaArea(float a, float b) {
  if (a*b < 0.0) {
    vec2 h = vec2(max(a,b), -min(a,b));
    return 0.5*h*h / abs(a-b);
  }
  float h = 0.5*(a+b);
  return vec2(max(h,0.0), max(-h,0.0));
}

vec2 smaaSpan(ivec2 p, ivec2 along, ivec2 normal, int edge) {
  if (loadSrc(p)[edge] == 0.0) { return vec2(0.0); }
  ivec2 lo = p, hi = p;
  for (int i=0; i<8; i++) {
    if (loadSrc(lo-along)[edge] == 0.0 ||
        max(loadSrc(lo)[1-edge],loadSrc(lo-normal)[1-edge]) > 0.0) { break; }
    lo -= along;
  }
  for (int i=0; i<8; i++) {
    if (loadSrc(hi+along)[edge] == 0.0 ||
        max(loadSrc(hi+along)[1-edge],loadSrc(hi+along-normal)[1-edge]) > 0.0) { break; }
    hi += along;
  }
  float left = float(dot(vec2(p-lo),vec2(along)));
  float span = float(dot(vec2(hi-lo),vec2(along))) + 1.0;
  float a = 0.5*(loadSrc(lo)[1-edge] - loadSrc(lo-normal)[1-edge]);
  float b = 0.5*(loadSrc(hi+along)[1-edge] - loadSrc(hi+along-normal)[1-edge]);
  if (a*b < 0.0) {
    return smaaArea(mix(a,b,left/span),mix(a,b,(left+1.0)/span));
  }
  // L and U patterns meet the straight edge at the middle of the run.
  float mid = span*0.5;
  float t = clamp(mid-left,0.0,1.0);
  float h0 = a*max(0.0,1.0-left/mid);
  float h1 = b*max(0.0,(left+1.0-mid)/mid);
  return t*smaaArea(h0,a*max(0.0,1.0-(left+t)/mid)) +
    (1.0-t)*smaaArea(b*max(0.0,(left+t-mid)/mid),h1);
}
vec4 smaaWeights(vec2 uv, int flags) {
  ivec2 p = ivec2(uv*srcSize()), x = ivec2(1,0), y = ivec2(0,1);
  return vec4(smaaSpan(p,x,y,1), smaaSpan(p,y,x,0));
}
vec4 smaaBlend(vec2 uv, int flags) {
  ivec2 p = ivec2(uv*srcSize()), x = ivec2(1,0), y = ivec2(0,1);
  vec4 w = loadAux(p);
  vec2 wh = vec2(w.z,loadAux(p+x).w), wv = vec2(w.x,loadAux(p+y).y);
  ivec2 axis = y;
  vec2 weights = wv;
  if (max(wh.x,wh.y) > max(wv.x,wv.y)) { axis = x; weights = wh; }
  vec4 center = loadSrc(p);
  float sum = weights.x+weights.y;
  if (sum == 0.0) { return center; }
  // Resolve in premultiplied space so transparent sprite edges retain hue.
  vec2 coverage = weights*weights/sum;
  vec4 l = loadSrc(p-axis), r = loadSrc(p+axis);
  vec3 rgb = center.rgb*center.a*(1.0-coverage.x-coverage.y)
    + l.rgb*l.a*coverage.x + r.rgb*r.a*coverage.y;
  float alpha = center.a*(1.0-coverage.x-coverage.y) + l.a*coverage.x + r.a*coverage.y;
  return vec4(rgb/max(alpha,0.00001),alpha);
}
`;

export function postFragmentGLSL(entry: string): string {
  return ULTRA_GLSL + `\nvoid main() { result = ${entry}(uv, mode); }`;
}
