export const POST_SAMPLE_GLSL = `// Retained pixel-art planes use the same rounded straight texels as an
// explicit RGBA8 conversion. Smooth text interpolates premultiplied coverage.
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

// Emit reflected light in linear space. Alpha zero marks a structural silhouette.
// Smooth dark floors remain receivers unless the authored light plate or a local edge blocks them.
vec4 plate(vec2 uv, int flags) {
  vec2 texel = 1.0 / srcSize();
  vec3 emission = vec3(0.0);
  vec3 avgLin = vec3(0.0);
  float darkest = 1.0;
  float brightest = 0.0;
  float energy = 0.0;
  for (int i = 0; i < 4; i++) {
    vec2 q = uv + vec2(float(i & 1) - 0.5, float(i >> 1) - 0.5) * texel * pixelScale.x;
    vec4 c = sampleSrc(q);
    float y = luminance(c.rgb) * c.a;
    darkest = min(darkest, y);
    brightest = max(brightest, y);
    float pk = peak(c.rgb);
    float chroma = pk - min(c.r, min(c.g, c.b));
    vec3 cLin = c.rgb * c.rgb;
    avgLin += cLin * c.a * 0.25;
    // Require genuinely bright & saturated highlights so ordinary diffuse props
    // (plants, vending machines, uniforms) never falsely glow like neon lamps.
    float strength = smoothstep(0.86, 0.99, pk) * smoothstep(0.16, 0.44, chroma) * c.a;
    emission += cLin * strength * 0.25;
    energy += y * 0.25;
  }
  vec4 lamp = sampleAux(uv);
  float direct = energy;
  if ((flags & 1) != 0) {
    direct = mix(1.0, luminance(lamp.rgb), lamp.a);
    vec3 lampLin = lamp.rgb * lamp.rgb;
    float lampHot = smoothstep(0.45, 0.95, luminance(lamp.rgb)) * lamp.a;
    vec3 diffuseBounce = avgLin * lampLin * (0.28 * lamp.a);
    vec3 lampBounce = lampLin * (0.22 * lampHot);
    emission = emission * (0.55 + 0.45 * direct) + diffuseBounce + lampBounce;
  }
  float edge = max(luminance(sampleSrc(uv + vec2(2.0, 0.0) * texel).rgb),
                   luminance(sampleSrc(uv - vec2(2.0, 0.0) * texel).rgb));
  edge = max(edge, max(luminance(sampleSrc(uv + vec2(0.0, 2.0) * texel).rgb),
                       luminance(sampleSrc(uv - vec2(0.0, 2.0) * texel).rgb)));
  bool wall = (darkest < 0.10 && max(edge, brightest) - darkest > 0.09) ||
              ((flags & 1) != 0 && direct < 0.055);
  float guide = 0.08 + 0.92 * (direct * 0.7 + energy * 0.3);
  if (wall) { guide = 0.0; }
  return vec4(emission, guide);
}

// Base-256 encoding also preserves exact integer coordinates on WebGL2 RGBA8-only devices.
vec4 seed(vec2 uv, int flags) {
  if (sampleSrc(uv).a > 0.001) { return vec4(0.0); }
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

// Eight stratified directions, bounded sphere steps and angular visibility for area emitters.
// The maximum stride limits how far a ray can skip over a small light in open space.
vec4 transport(vec2 uv, int flags) {
  vec2 dims = srcSize();
  vec2 origin = uv * dims;
  vec4 center = sampleSrc(uv);
  vec3 flux = vec3(0.0);
  float scale = pixelScale.x;
  float contact = 0.0;
  if ((flags & 1) != 0 && center.a > 0.001) {
    float rotation = noise(floor(origin)) * 0.78539816;
    vec2 dir = vec2(cos(rotation), sin(rotation));
    for (int ray = 0; ray < 8; ray++) {
      float travel = 1.0;
      float visibility = 1.0;
      for (int stepIndex = 0; stepIndex < 10; stepIndex++) {
        vec2 pos = origin + dir * (travel * scale);
        if (pos.x < 0.0 || pos.y < 0.0 || pos.x >= dims.x || pos.y >= dims.y) { break; }
        vec2 site = unpackSeed(loadAux(ivec2(pos)));
        float distanceToWall = 64.0;
        if (site.x >= 0.0) { distanceToWall = max(0.0, length(pos - site - 0.5) - 0.7071) / scale; }
        if (distanceToWall < 0.12) {
          contact += max(0.0, 1.0 - travel / 4.0) * 0.125;
          break;
        }
        visibility = min(visibility, clamp(3.5 * distanceToWall / travel, 0.0, 1.0));
        float stride = clamp(distanceToWall, 0.75, 3.75);
        flux += sampleSrc(pos / dims).rgb * (visibility * stride / (5.0 + travel * travel * 0.12));
        travel += stride;
        if (travel > 30.0) { break; }
      }
      dir = vec2(dir.x - dir.y, dir.x + dir.y) * 0.70710678;
    }
    flux *= 0.125;
  }
  if ((flags & 2) != 0 && center.a > 0.001) {
    vec3 scatter = vec3(0.0);
    // Gather a radial halo over three distance bands, attenuated by intervening darkness.
    for (int ray = 0; ray < 8; ray++) {
      float angle = float(ray) * 0.78539816;
      vec2 dir = vec2(cos(angle), sin(angle)) / dims;
      float transmission = 1.0;
      for (int band = 1; band <= 3; band++) {
        vec2 q = uv + dir * (float(band * band) * scale);
        vec4 haze = sampleSrc(q);
        transmission *= smoothstep(0.005, 0.08, haze.a);
        scatter += haze.rgb * (0.018 * transmission / float(band));
      }
    }
    flux += min(scatter, vec3(0.24));
  }
  return vec4(flux + vec3(0.04 - contact * 0.032), center.a);
}

vec4 bilateral(vec2 uv, int flags) {
  vec2 texel = 1.0 / srcSize();
  float guide = sampleAux(uv).a;
  vec4 total = vec4(0.0);
  float weights = 0.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) {
      vec4 tap = sampleSrc(uv + vec2(float(x), float(y)) * texel);
      float spatial = float((2 - abs(x)) * (2 - abs(y)));
      float weight = spatial / (1.0 + 36.0 * abs(tap.a - guide));
      total += tap * weight;
      weights += weight;
    }
  }
  return total / weights;
}
float heightAt(vec2 uv) { return luminance(sampleSrc(uv).rgb); }
vec4 material(vec2 uv, int flags) {
  vec4 base = sampleSrc(uv);
  // Reconstruct quarter-resolution light using the full-resolution receiver as the range guide.
  vec4 field = sampleAux(uv);
  if ((flags & 2) != 0) {
    vec2 dims = vec2(textureSize(dst, 0));
    vec2 coord = uv * dims - 0.5;
    vec2 f = fract(coord);
    vec4 sum = vec4(0.0);
    float total = 0.0;
    for (int i = 0; i < 4; i++) {
      vec2 corner = vec2(i & 1, i >> 1);
      vec2 p = floor(coord) + corner;
      vec4 neighbor = sampleSrc((p + 0.5) / dims);
      vec2 spatial = mix(1.0 - f, f, corner);
      float difference = abs(luminance(base.rgb) * base.a - luminance(neighbor.rgb) * neighbor.a);
      float weight = spatial.x * spatial.y / (1.0 + 36.0 * difference);
      sum += loadAux(ivec2(p)) * weight;
      total += weight;
    }
    field = sum / total;
  }
  vec3 indirect = field.rgb - vec3(0.04);
  // Protect bright lit sprites (characters, plants, machines) from neon self-blowout
  // while keeping soft bounce in shadows and subtle contact AO near walls.
  float highlightProtect = 1.0 - smoothstep(0.32, 0.88, luminance(base.rgb)) * 0.72;
  vec3 bounceAdd = max(indirect, vec3(0.0)) * highlightProtect;
  vec3 contactSub = min(indirect, vec3(0.0));
  vec3 rgb = base.rgb + clamp(bounceAdd + contactSub, vec3(-0.04), vec3(1.0)) * (vec3(0.025) + 0.065 * base.rgb);
  if ((flags & 1) != 0) {
    vec2 dx = vec2(1.0 / srcSize().x, 0.0);
    vec2 dy = vec2(0.0, 1.0 / srcSize().y);
    float a = heightAt(uv-dx+dy);
    float b = heightAt(uv+dy);
    float c = heightAt(uv+dx+dy);
    float d = heightAt(uv-dx);
    float f = heightAt(uv+dx);
    float g = heightAt(uv-dx-dy);
    float h = heightAt(uv-dy);
    float i = heightAt(uv+dx-dy);
    vec3 n = normalize(vec3((a+2.0*d+g-c-2.0*f-i)*0.7, (g+2.0*h+i-a-2.0*b-c)*0.7, 1.0));
    vec4 lx = sampleAux(uv+dx*4.0) - sampleAux(uv-dx*4.0);
    vec4 ly = sampleAux(uv+dy*4.0) - sampleAux(uv-dy*4.0);
    vec2 slope = vec2(lx.a + luminance(lx.rgb), ly.a + luminance(ly.rgb));
    vec3 light = normalize(vec3(slope * 4.0, 0.38));
    vec3 halfway = normalize(light + vec3(0.0, 0.0, 1.0));
    float gloss = pow(max(0.0, dot(n, halfway)), 22.0) * smoothstep(0.015, 0.19, length(slope));
    rgb += base.rgb * (dot(n, light) - light.z) * 0.06 +
           (vec3(0.016) + clamp(indirect, vec3(0.0), vec3(1.0)) * 0.018) * gloss * smoothstep(0.02, 0.25, peak(base.rgb));
  }
  return vec4(max(rgb, vec3(0.0)), base.a);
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
    float low = lo.g*lo.g;
    float high = hi.g*hi.g;
    float amplitude = sqrt(clamp(min(low, 1.0-high)/max(high,0.00001), 0.0, 1.0));
    float w = -amplitude / (8.0 - 0.75 * float(flags >> 3));
    vec3 linear = (rgb*rgb + (a*a + b*b + d*d + e*e)*w) / (1.0 + 4.0*w);
    rgb = clamp(sqrt(max(linear,vec3(0.0))),lo,hi);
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
