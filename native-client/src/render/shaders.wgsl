// DMRun Native Rust Client — 3A WGSL GPU Compositor, Compute Particles & Radiance Cascades GI
//
// Invariants baked into shader uniforms:
// 1. All viewport coordinates use explicit `logical_size: vec2<f32>` (NEVER raw physical
//    texture dimensions) so HiDPI / Retina scaling never skews DDA Fog-of-War or offsets.
// 2. Sprites carry full 4x5 BYOND color matrices + 2D centered affine transforms and output
//    premultiplied RGBA for artifact-free blending.
// 3. 1-Draw-Call Mega-Atlas instancing expands quads directly from an 80-byte GPU storage
//    buffer (`SpriteInstanceCompact`) sampling a 2048x2048x16 `texture_2d_array<f32>`.
// 4. GPU Compute Particles (`@compute @workgroup_size(64)`) simulate spawning, gravity, drag,
//    spin, lifetime, 3-stop color ramp & owner transform propagation entirely on the GPU.
// 5. Optional 2D Radiance Cascades GI performs SDF-accelerated hierarchical raymarching and
//    top-down bilinear spatial/angular cascade merging (`c = 3 -> 2 -> 1 -> 0`).

// ============================================================================
// Pass 1: Legacy Batched Instanced Sprite Pipeline (kept for compatibility)
// ============================================================================

struct ViewportUniform {
    // Explicit logical world viewport dimensions (Bug 1 invariant).
    logical_size: vec2<f32>,
    camera_offset: vec2<f32>,
    // [pixel_art_aa_enabled (0.0 | 1.0), 0.0, 0.0, 0.0]
    aa_params: vec4<f32>,
}

@group(0) @binding(0) var<uniform> vp: ViewportUniform;
@group(1) @binding(0) var sprite_tex: texture_2d<f32>;
@group(1) @binding(1) var sprite_samp: sampler;

struct SpriteInstance {
    // [x, y, w, h] in logical pixels (bottom-left origin, +Y up)
    @location(0) pos_size: vec4<f32>,
    // [u0, v0, u1, v1] in normalized top-down PNG UV coordinates
    @location(1) uv_rect: vec4<f32>,
    // 2D affine linear part [a, b, d, e]
    @location(2) affine_abcd: vec4<f32>,
    // [c, f, alpha, has_color_matrix]
    @location(3) affine_cf_alpha: vec4<f32>,
    // BYOND 4x5 color matrix columns (r_in, g_in, b_in, a_in, constant_offset)
    @location(4) cm0: vec4<f32>,
    @location(5) cm1: vec4<f32>,
    @location(6) cm2: vec4<f32>,
    @location(7) cm3: vec4<f32>,
    @location(8) cm_offset: vec4<f32>,
}

struct SpriteVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) @interpolate(flat) has_matrix: f32,
    @location(3) @interpolate(flat) cm0: vec4<f32>,
    @location(4) @interpolate(flat) cm1: vec4<f32>,
    @location(5) @interpolate(flat) cm2: vec4<f32>,
    @location(6) @interpolate(flat) cm3: vec4<f32>,
    @location(7) @interpolate(flat) cm_offset: vec4<f32>,
}

@vertex
fn vs_sprite(
    @builtin(vertex_index) vid: u32,
    inst: SpriteInstance,
) -> SpriteVertOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vid];
    let size = inst.pos_size.zw;
    let center = inst.pos_size.xy + size * 0.5;
    let local = (corner - vec2<f32>(0.5, 0.5)) * size;

    let a = inst.affine_abcd.x;
    let b = inst.affine_abcd.y;
    let d = inst.affine_abcd.z;
    let e = inst.affine_abcd.w;
    let c = inst.affine_cf_alpha.x;
    let f = inst.affine_cf_alpha.y;

    let world = center + vec2<f32>(
        a * local.x + b * local.y + c,
        d * local.x + e * local.y + f,
    );

    let ndc_x = (world.x / max(vp.logical_size.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = (world.y / max(vp.logical_size.y, 1.0)) * 2.0 - 1.0;

    let u = mix(inst.uv_rect.x, inst.uv_rect.z, corner.x);
    let v = mix(inst.uv_rect.w, inst.uv_rect.y, corner.y);

    var out: SpriteVertOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = vec2<f32>(u, v);
    out.alpha = inst.affine_cf_alpha.z;
    out.has_matrix = inst.affine_cf_alpha.w;
    out.cm0 = inst.cm0;
    out.cm1 = inst.cm1;
    out.cm2 = inst.cm2;
    out.cm3 = inst.cm3;
    out.cm_offset = inst.cm_offset;
    return out;
}

@fragment
fn fs_sprite(in: SpriteVertOut) -> @location(0) vec4<f32> {
    var c = textureSample(sprite_tex, sprite_samp, in.uv);
    if (in.has_matrix > 0.5) {
        let mat = mat4x4<f32>(in.cm0, in.cm1, in.cm2, in.cm3);
        let mapped = clamp(mat * c + in.cm_offset, vec4<f32>(0.0), vec4<f32>(1.0));
        c = floor(mapped * 255.0 + 0.5) / 255.0;
    }
    let a = clamp(c.a * in.alpha, 0.0, 1.0);
    return vec4<f32>(c.rgb * a, a);
}

// ============================================================================
// Pass 1B: 1-Draw-Call Mega-Atlas Instanced Sprite Pipeline (80-byte storage!)
// ============================================================================

struct SpriteInstanceCompact {
    pos_size: vec4<f32>,
    uv_rect: vec4<f32>,
    affine_abcd: vec4<f32>,
    clip_rect: vec4<f32>,
    tint_rgba: u32,
    atlas_layer: u32,
    cm_index: u32,
    alpha_bits: u32,
}

struct ColorMatrixGpu {
    cm0: vec4<f32>,
    cm1: vec4<f32>,
    cm2: vec4<f32>,
    cm3: vec4<f32>,
    cm_offset: vec4<f32>,
}

@group(0) @binding(0) var<uniform> vp_atlas: ViewportUniform;
@group(0) @binding(1) var<storage, read> sprite_instances: array<SpriteInstanceCompact>;
@group(0) @binding(2) var<storage, read> color_matrices: array<ColorMatrixGpu>;

@group(1) @binding(0) var mega_atlas_tex: texture_2d_array<f32>;
@group(1) @binding(1) var mega_atlas_samp: sampler;

struct AtlasSpriteVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world_pos: vec2<f32>,
    @location(2) @interpolate(flat) clip_rect: vec4<f32>,
    @location(3) @interpolate(flat) tint_rgba: u32,
    @location(4) @interpolate(flat) atlas_layer: u32,
    @location(5) @interpolate(flat) cm_index: u32,
    @location(6) @interpolate(flat) alpha: f32,
    @location(7) @interpolate(flat) uv_bounds: vec4<f32>,
}

@vertex
fn vs_sprite_atlas(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> AtlasSpriteVertOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vid];
    let inst = sprite_instances[iid];

    let size = inst.pos_size.zw;
    let center = inst.pos_size.xy + size * 0.5;
    let local = (corner - vec2<f32>(0.5, 0.5)) * size;

    let a = inst.affine_abcd.x;
    let b = inst.affine_abcd.y;
    let d = inst.affine_abcd.z;
    let e = inst.affine_abcd.w;

    // For untransformed sprites (all floor tiles / standard atoms), compute corners directly
    // from `pos_size.xy + corner * size` so adjacent 32×32 tiles share bit-identical edges
    // with zero `center ± 0.5*size` float32 ULP cracks.
    let is_identity = (a == 1.0 && b == 0.0 && d == 0.0 && e == 1.0);
    let world = select(
        center + vec2<f32>(
            a * local.x + b * local.y,
            d * local.x + e * local.y,
        ),
        inst.pos_size.xy + corner * size,
        is_identity,
    );

    let ndc_x = (world.x / max(vp_atlas.logical_size.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = (world.y / max(vp_atlas.logical_size.y, 1.0)) * 2.0 - 1.0;

    let u = mix(inst.uv_rect.x, inst.uv_rect.z, corner.x);
    let v = mix(inst.uv_rect.w, inst.uv_rect.y, corner.y);

    var out: AtlasSpriteVertOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = vec2<f32>(u, v);
    out.world_pos = world;
    out.clip_rect = inst.clip_rect;
    out.tint_rgba = inst.tint_rgba;
    out.atlas_layer = inst.atlas_layer;
    out.cm_index = inst.cm_index;
    out.alpha = bitcast<f32>(inst.alpha_bits);
    out.uv_bounds = inst.uv_rect;
    return out;
}

@fragment
fn fs_sprite_atlas(in: AtlasSpriteVertOut) -> @location(0) vec4<f32> {
    // Analytical subpixel sharp-bilinear pixel-art anti-aliasing:
    // Preserves razor-sharp texel interiors while smoothly box-filtering sub-pixel texel edges
    // ONLY when upscaling (`fw < 0.85`). At 1:1 or downscaled target densities (`fw >= 0.85`),
    // standard sharp-bilinear degenerates to raw 50/50 bilinear blur during sub-pixel glides, so
    // snap cleanly to `nearest_uv` there to keep walking/gliding pixel art razor-sharp!
    let tex_dims = max(vec2<f32>(textureDimensions(mega_atlas_tex, 0)), vec2<f32>(1.0));
    let p = in.uv * tex_dims;
    let fw = max(fwidth(p), vec2<f32>(1e-4));
    let fw_sharp = max(fw * 0.65, vec2<f32>(1e-4));
    let edge = floor(p + vec2<f32>(0.5));
    let aa_p = edge + clamp((p - edge) / fw_sharp, vec2<f32>(-0.5), vec2<f32>(0.5));
    let bounds_min = min(in.uv_bounds.xy, in.uv_bounds.zw);
    let bounds_max = max(in.uv_bounds.xy, in.uv_bounds.zw);
    let half_tex = vec2<f32>(0.5) / tex_dims;
    let uv_lo = bounds_min + half_tex;
    let uv_hi = bounds_max - half_tex;
    let aa_uv = clamp(aa_p / tex_dims, uv_lo, max(uv_lo, uv_hi));
    // Even in Nearest mode (`aa_params.x <= 0.5`), strictly clamp UV inside the DMI sub-frame
    // with an epsilon inset (`0.01 / tex_dims`) so boundary rasterization ULP drift NEVER
    // samples a 1-pixel row/column from an adjacent frame in the same DMI sheet (e.g. green tile seam).
    let nearest_eps = vec2<f32>(0.01) / tex_dims;
    let near_lo = bounds_min + nearest_eps;
    let near_hi = bounds_max - nearest_eps;
    let nearest_uv = clamp(in.uv, near_lo, max(near_lo, near_hi));
    // When `mega_atlas_samp` uses Linear filtering (`aa_params.x > 0.5`) at 1:1 / downscaled
    // target density (`fw >= 0.85`), snapping UV to exact texel centers yields crisp 1-texel
    // nearest sampling with zero bilinear motion blur during sub-pixel glides.
    let center_uv = clamp((floor(p) + vec2<f32>(0.5)) / tex_dims, uv_lo, max(uv_lo, uv_hi));
    let upscaling = max(fw.x, fw.y) < 0.85;
    let sample_uv = select(
        nearest_uv,
        select(center_uv, aa_uv, upscaling),
        vp_atlas.aa_params.x > 0.5,
    );

    // Sample unconditionally first to satisfy WGSL uniform control-flow rules.
    var c = textureSample(mega_atlas_tex, mega_atlas_samp, sample_uv, i32(in.atlas_layer));

    if (in.clip_rect.z > in.clip_rect.x && in.clip_rect.w > in.clip_rect.y) {
        if (in.world_pos.x < in.clip_rect.x || in.world_pos.x > in.clip_rect.z ||
            in.world_pos.y < in.clip_rect.y || in.world_pos.y > in.clip_rect.w) {
            discard;
        }
    }

    if (in.cm_index > 0u) {
        let cm = color_matrices[in.cm_index - 1u];
        let mat = mat4x4<f32>(cm.cm0, cm.cm1, cm.cm2, cm.cm3);
        let mapped = clamp(mat * c + cm.cm_offset, vec4<f32>(0.0), vec4<f32>(1.0));
        c = floor(mapped * 255.0 + 0.5) / 255.0;
    } else {
        let tint = unpack4x8unorm(in.tint_rgba);
        c = c * tint;
    }

    let a = clamp(c.a * in.alpha, 0.0, 1.0);
    return vec4<f32>(c.rgb * a, a);
}

// ============================================================================
// Pass 2: Fullscreen Post-Process / Plane Composite / Filters / 2D DDA Fog
// ============================================================================

struct PostUniform {
    logical_size: vec2<f32>,
    offset_xy: vec2<f32>,
    p0: vec4<f32>,
    p1: vec4<f32>,
    color: vec4<f32>,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var aux_tex: texture_2d<f32>;
@group(0) @binding(2) var post_samp: sampler;
@group(0) @binding(3) var<uniform> post: PostUniform;

struct QuadOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_quad(@builtin(vertex_index) idx: u32) -> QuadOut {
    var coords = array<vec2<f32>, 4>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0,  1.0),
    );
    let p = coords[idx];
    var out: QuadOut;
    out.pos = vec4<f32>(p.x, p.y, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

fn unpremul(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 1e-5) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}

@fragment
fn fs_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let src_p = textureSample(src_tex, post_samp, in.uv);
    let mode = i32(post.p0.x + 0.5);
    if (mode < 0) {
        return src_p * clamp(post.p0.y, 0.0, 1.0);
    }
    let dst_p = textureSample(aux_tex, post_samp, in.uv);
    let opacity = clamp(post.p0.y, 0.0, 1.0);
    let tint = post.color;
    let src_a = clamp(src_p.a * tint.a * opacity, 0.0, 1.0);
    let src_rgb = clamp(src_p.rgb * tint.rgb * tint.a * opacity, vec3<f32>(0.0), vec3<f32>(1.0));
    let src = vec4<f32>(src_rgb, src_a);

    if (mode == 2) {
        let rgb = clamp(dst_p.rgb + src.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let a = clamp(dst_p.a + src.a, 0.0, 1.0);
        return vec4<f32>(rgb, a);
    }
    if (mode == 3) {
        let rgb = clamp(dst_p.rgb - src.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(rgb, dst_p.a);
    }
    if (mode == 4) {
        let s = unpremul(src);
        let d = unpremul(dst_p);
        let mult_rgb = mix(d.rgb, d.rgb * s.rgb, s.a);
        let out_a = d.a;
        return vec4<f32>(mult_rgb * out_a, out_a);
    }
    if (mode == 5) {
        let rgb = src.rgb * dst_p.a + dst_p.rgb * (1.0 - src.a);
        return vec4<f32>(rgb, dst_p.a);
    }
    let out_rgb = src.rgb + dst_p.rgb * (1.0 - src.a);
    let out_a = src.a + dst_p.a * (1.0 - src.a);
    return vec4<f32>(out_rgb, out_a);
}

@group(0) @binding(0) var cm_src_tex: texture_2d<f32>;
@group(0) @binding(1) var cm_samp: sampler;
@group(0) @binding(2) var<uniform> cm_u: ColorMatrixGpu;

@fragment
fn fs_plane_color(in: QuadOut) -> @location(0) vec4<f32> {
    let raw = textureSample(cm_src_tex, cm_samp, in.uv);
    let c = unpremul(raw);
    let mat = mat4x4<f32>(cm_u.cm0, cm_u.cm1, cm_u.cm2, cm_u.cm3);
    let mapped = clamp(mat * c + cm_u.cm_offset, vec4<f32>(0.0), vec4<f32>(1.0));
    return vec4<f32>(mapped.rgb * mapped.a, mapped.a);
}

struct ColorFilterUniform {
    cm0: vec4<f32>,
    cm1: vec4<f32>,
    cm2: vec4<f32>,
    cm3: vec4<f32>,
    cm_offset: vec4<f32>,
    params: vec4<f32>,
}

@group(0) @binding(2) var<uniform> cf_u: ColorFilterUniform;

fn hue_to_rgb(h_norm: f32) -> vec3<f32> {
    let h = (h_norm - floor(h_norm)) * 6.0;
    return vec3<f32>(
        clamp(abs(h - 3.0) - 1.0, 0.0, 1.0),
        clamp(2.0 - abs(h - 2.0), 0.0, 1.0),
        clamp(2.0 - abs(h - 4.0), 0.0, 1.0),
    );
}

fn rgb_to_color_space(rgb: vec3<f32>, sp: i32) -> vec3<f32> {
    let mx = max(rgb.r, max(rgb.g, rgb.b));
    let mn = min(rgb.r, min(rgb.g, rgb.b));
    let ch = mx - mn;
    var h = 0.0;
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
    if (sp == 1) {
        // HSV
        let s = select(0.0, ch / mx, mx > 1e-6);
        return vec3<f32>(h, s, mx);
    }
    if (sp == 2) {
        // HSL
        let l = 0.5 * (mx + mn);
        let d = 1.0 - abs(2.0 * l - 1.0);
        let s = select(0.0, ch / d, ch > 1e-6 && d > 1e-6);
        return vec3<f32>(h, s, l);
    }
    // HCY (sp == 3)
    let luma = vec3<f32>(0.299, 0.587, 0.114);
    let pure = hue_to_rgb(h);
    let y = dot(rgb, luma);
    let py = dot(pure, luma);
    var c = 0.0;
    if (ch > 1e-6) {
        if (y < py && py > 1e-6) {
            c = select(0.0, ch * py / y, y > 1e-6);
        } else if (1.0 - y > 1e-6 && 1.0 - py > 1e-6) {
            c = ch * (1.0 - py) / (1.0 - y);
        }
    }
    return vec3<f32>(h, c, y);
}

fn color_space_to_rgb(hsv: vec3<f32>, sp: i32) -> vec3<f32> {
    let h = hsv.x - floor(hsv.x);
    let s = clamp(hsv.y, 0.0, 1.0);
    let v = clamp(hsv.z, 0.0, 1.0);
    let hue = hue_to_rgb(h);
    if (sp == 1) {
        return ((hue - vec3<f32>(1.0)) * s + vec3<f32>(1.0)) * v;
    }
    if (sp == 2) {
        let c = (1.0 - abs(2.0 * v - 1.0)) * s;
        return (hue - vec3<f32>(0.5)) * c + vec3<f32>(v);
    }
    let luma = vec3<f32>(0.299, 0.587, 0.114);
    let py = dot(hue, luma);
    var c = s;
    if (v < py && py > 1e-6) {
        c = s * v / py;
    } else if (1.0 - py > 1e-6) {
        c = s * (1.0 - v) / (1.0 - py);
    }
    return (hue - vec3<f32>(py)) * c + vec3<f32>(v);
}

@fragment
fn fs_color_filter(in: QuadOut) -> @location(0) vec4<f32> {
    let raw = textureSample(cm_src_tex, cm_samp, in.uv);
    let c = unpremul(raw);
    let mat = mat4x4<f32>(cf_u.cm0, cf_u.cm1, cf_u.cm2, cf_u.cm3);
    let sp = i32(cf_u.params.x + 0.5);
    var mapped: vec4<f32>;
    if (sp <= 0) {
        mapped = clamp(mat * c + cf_u.cm_offset, vec4<f32>(0.0), vec4<f32>(1.0));
    } else {
        let cv = vec4<f32>(rgb_to_color_space(c.rgb, sp), c.a);
        let res = mat * cv + cf_u.cm_offset;
        mapped = vec4<f32>(
            clamp(color_space_to_rgb(res.rgb, sp), vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(res.a, 0.0, 1.0),
        );
    }
    return vec4<f32>(mapped.rgb * mapped.a, mapped.a);
}

@fragment
fn fs_alpha_mask(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(src_tex, post_samp, in.uv);
    let logical_px = vec2<f32>(in.uv.x * post.logical_size.x, (1.0 - in.uv.y) * post.logical_size.y);
    let mask_size = max(post.p0.zw, vec2<f32>(1.0));
    let center_shift = (post.logical_size - mask_size) * 0.5;
    let mask_px = logical_px - center_shift - post.offset_xy;
    let mask_uv = vec2<f32>(mask_px.x / mask_size.x, 1.0 - mask_px.y / mask_size.y);

    var mask_raw = vec4<f32>(0.0);
    if (mask_uv.x >= 0.0 && mask_uv.x <= 1.0 && mask_uv.y >= 0.0 && mask_uv.y <= 1.0) {
        mask_raw = textureSampleLevel(aux_tex, post_samp, mask_uv, 0.0);
    }
    let mask_a = mask_raw.a;

    let inverse = post.p0.x > 0.5;
    let swap_channels = post.p0.y > 0.5;
    let factor = select(mask_a, 1.0 - mask_a, inverse);
    if (swap_channels) {
        let s = unpremul(base);
        let m = unpremul(mask_raw);
        let a = factor * s.a;
        return vec4<f32>(m.rgb * a, a);
    }
    return base * factor;
}

fn filter_hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + vec3<f32>(dot(p3, p3.yzx + vec3<f32>(33.33)));
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_rays(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(src_tex, post_samp, in.uv);
    let logical_px = vec2<f32>(in.uv.x * post.logical_size.x, (1.0 - in.uv.y) * post.logical_size.y);
    let center = post.logical_size * 0.5 + post.offset_xy;
    let delta = logical_px - center;
    let dist = length(delta);

    let ray_size = max(post.p0.x, 1.0);
    let density = max(post.p0.y, 1.0);
    let thresh = clamp(post.p0.z, 0.0, 0.9999);
    let phase = post.p0.w;
    let flags = i32(post.p1.x + 0.5);
    let factor = post.p1.y;
    let is_plane = post.p1.z > 0.5;

    let ang = (atan2(delta.y, delta.x) / 6.2831853 + 0.5) * density;
    let seg0 = floor(ang);
    let frac = ang - seg0;
    let seed = floor(phase);
    let t = phase - seed;
    let s0 = mix(filter_hash12(vec2<f32>(seg0, seed)), filter_hash12(vec2<f32>(seg0, seed + 1.0)), t);
    let s1 = mix(filter_hash12(vec2<f32>(seg0 + 1.0, seed)), filter_hash12(vec2<f32>(seg0 + 1.0, seed + 1.0)), t);
    let strength = max(0.0, (mix(s0, s1, smoothstep(0.0, 1.0, frac)) - thresh) / (1.0 - thresh));
    let max_len = max(1.0, ray_size * mix(1.0, strength, factor));
    let ray_a = clamp(1.0 - dist / max_len, 0.0, 1.0) * strength * post.color.a;
    let ray_col = vec4<f32>(post.color.rgb * ray_a, ray_a);

    var draw_mode = flags & 3;
    if (draw_mode == 3) {
        draw_mode = select(2, 1, is_plane);
    }
    if (draw_mode == 0) {
        return ray_col;
    }
    if (draw_mode == 2) {
        // Underlay: rays behind base
        return vec4<f32>(base.rgb + ray_col.rgb * (1.0 - base.a), base.a + ray_col.a * (1.0 - base.a));
    }
    // Overlay: rays over base
    return vec4<f32>(ray_col.rgb + base.rgb * (1.0 - ray_col.a), ray_col.a + base.a * (1.0 - ray_col.a));
}

fn load_premul_clamped(tex: texture_2d<f32>, p: vec2<i32>, dims: vec2<i32>) -> vec4<f32> {
    if (p.x < 0 || p.y < 0 || p.x >= dims.x || p.y >= dims.y) {
        return vec4<f32>(0.0);
    }
    return textureLoad(tex, p, 0);
}

fn load_alpha_clamped(tex: texture_2d<f32>, p: vec2<i32>, dims: vec2<i32>) -> f32 {
    if (p.x < 0 || p.y < 0 || p.x >= dims.x || p.y >= dims.y) {
        return 0.0;
    }
    return textureLoad(tex, p, 0).a;
}

@fragment
fn fs_blur_separable(in: QuadOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex, 0));
    let pos = vec2<i32>(floor(in.pos.xy));
    let radius = clamp(i32(post.p0.x + 0.5), 0, 32);
    let ratio_init = post.p0.y;
    let total_weight = max(post.p0.z, 1e-6);
    let axis = select(vec2<i32>(1, 0), vec2<i32>(0, 1), post.p0.w > 0.5);

    var acc = load_premul_clamped(src_tex, pos, dims);
    var ratio = ratio_init;
    let step_ratio = ratio * ratio;
    var weight = 1.0;
    for (var i: i32 = 1; i <= radius; i = i + 1) {
        weight = weight * ratio;
        ratio = ratio * step_ratio;
        let delta = axis * i;
        acc = acc + weight * (
            load_premul_clamped(src_tex, pos + delta, dims)
            + load_premul_clamped(src_tex, pos - delta, dims)
        );
    }
    return clamp(acc / total_weight, vec4<f32>(0.0), vec4<f32>(1.0));
}

@fragment
fn fs_drop_shadow(in: QuadOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex, 0));
    let fdims = vec2<f32>(dims);
    let pos = vec2<i32>(floor(in.pos.xy));
    let radius = clamp(i32(post.p0.x + 0.5), 0, 32);
    let ratio_init = post.p0.y;
    let total_weight = max(post.p0.z, 1e-6);
    let mode = i32(post.p0.w + 0.5);

    if (mode == 0) {
        // Circular alpha dilation prepass with early-exit once fully opaque
        let r2 = radius * radius;
        var a = load_alpha_clamped(src_tex, pos, dims);
        if (a >= 0.999) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        for (var dy: i32 = -radius; dy <= radius; dy = dy + 1) {
            for (var dx: i32 = -radius; dx <= radius; dx = dx + 1) {
                if (dx * dx + dy * dy <= r2) {
                    a = max(a, load_alpha_clamped(src_tex, pos + vec2<i32>(dx, dy), dims));
                    if (a >= 0.999) {
                        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
                    }
                }
            }
        }
        return vec4<f32>(0.0, 0.0, 0.0, a);
    }

    // Offset is in BYOND logical px (+Y up); framebuffer Y points down, so negate Y.
    let px_per_logical = fdims / max(post.logical_size, vec2<f32>(1.0));
    let shift_px = select(
        vec2<i32>(0, 0),
        vec2<i32>(
            i32(round(post.offset_xy.x * px_per_logical.x)),
            i32(round(-post.offset_xy.y * px_per_logical.y)),
        ),
        mode == 2,
    );
    let base_p = pos - shift_px;
    let axis = select(vec2<i32>(1, 0), vec2<i32>(0, 1), mode == 2);

    var sum = load_alpha_clamped(src_tex, base_p, dims);
    var ratio = ratio_init;
    let step_ratio = ratio * ratio;
    var weight = 1.0;
    for (var i: i32 = 1; i <= radius; i = i + 1) {
        weight = weight * ratio;
        ratio = ratio * step_ratio;
        let delta = axis * i;
        sum = sum + weight * (
            load_alpha_clamped(src_tex, base_p + delta, dims)
            + load_alpha_clamped(src_tex, base_p - delta, dims)
        );
    }
    let blurred = clamp(sum / total_weight, 0.0, 1.0);
    if (mode == 1) {
        return vec4<f32>(0.0, 0.0, 0.0, blurred);
    }

    let shadow_a = blurred * post.color.a;
    let shadow_premul = vec4<f32>(post.color.rgb * shadow_a, shadow_a);
    let shadow_only = post.p1.x > 0.5;
    if (shadow_only) {
        return shadow_premul;
    }
    let dst_p = load_premul_clamped(aux_tex, pos, dims);
    return vec4<f32>(
        dst_p.rgb + shadow_premul.rgb * (1.0 - dst_p.a),
        dst_p.a + shadow_premul.a * (1.0 - dst_p.a),
    );
}

@fragment
fn fs_outline(in: QuadOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex, 0));
    let pos = vec2<i32>(floor(in.pos.xy));
    let src_p = load_premul_clamped(src_tex, pos, dims);
    // Opaque interior pixels are unchanged by an underlay outline (`1 - src_p.a == 0`).
    if (src_p.a >= 0.999) {
        return src_p;
    }
    let radius = clamp(i32(post.p0.x + 0.5), 1, 16);
    let flags = i32(post.p0.y + 0.5);
    let sharp = (flags & 1) != 0;
    let square = (flags & 2) != 0;
    let r2 = radius * radius;

    var remaining = 1.0;
    var max_a = src_p.a;
    var done = sharp && max_a > 0.002;
    for (var dy: i32 = -radius; dy <= radius && !done; dy = dy + 1) {
        for (var dx: i32 = -radius; dx <= radius; dx = dx + 1) {
            if (!square && dx * dx + dy * dy > r2) {
                continue;
            }
            let pa = load_alpha_clamped(src_tex, pos + vec2<i32>(dx, dy), dims);
            if (pa > 0.0) {
                max_a = max(max_a, pa);
                remaining = remaining * (1.0 - pa);
                if (sharp && max_a > 0.002) {
                    done = true;
                    break;
                }
            }
        }
    }
    let coverage = select(1.0 - remaining, select(0.0, 1.0, max_a > 0.002), sharp);
    let out_a = post.color.a * coverage;
    let a = src_p.a + out_a * (1.0 - src_p.a);
    let rgb = src_p.rgb + post.color.rgb * out_a * (1.0 - src_p.a);
    return vec4<f32>(rgb, a);
}

@fragment
fn fs_bloom_extract(in: QuadOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex, 0));
    let pos = clamp(
        vec2<i32>(floor(in.uv * vec2<f32>(dims))),
        vec2<i32>(0),
        max(dims - vec2<i32>(1), vec2<i32>(0)),
    );
    let thresh = post.p0.rgb;
    let radius = clamp(i32(post.p0.w + 0.5), 0, 12);
    let r2 = radius * radius;

    var best = vec4<f32>(0.0);
    for (var dy: i32 = -radius; dy <= radius; dy = dy + 1) {
        for (var dx: i32 = -radius; dx <= radius; dx = dx + 1) {
            if (dx * dx + dy * dy > r2) {
                continue;
            }
            let raw = load_premul_clamped(src_tex, pos + vec2<i32>(dx, dy), dims);
            if (raw.a <= 1e-5) {
                continue;
            }
            let s = unpremul(raw);
            if (s.r > thresh.r || s.g > thresh.g || s.b > thresh.b) {
                best = max(best, raw);
            }
        }
    }
    return best;
}

@fragment
fn fs_bloom_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let glow = textureSample(src_tex, post_samp, in.uv);
    let dst_p = textureSample(aux_tex, post_samp, in.uv);
    let ga = clamp(post.p0.x, 0.0, 1.0);
    let glow_only = post.p0.y > 0.5;
    if (glow_only) {
        return glow * ga;
    }
    let out_rgb = clamp(dst_p.rgb + glow.rgb * ga, vec3<f32>(0.0), vec3<f32>(1.0));
    let out_a = clamp(dst_p.a + glow.a * ga, 0.0, 1.0);
    return vec4<f32>(out_rgb, out_a);
}

@fragment
fn fs_displace(in: QuadOut) -> @location(0) vec4<f32> {
    let orig = textureSample(src_tex, post_samp, in.uv);
    let logical_px = vec2<f32>(in.uv.x * post.logical_size.x, (1.0 - in.uv.y) * post.logical_size.y);
    let size_px = post.p0.x;
    let flags = i32(post.p0.y + 0.5);
    let mask_size = max(post.p0.zw, vec2<f32>(1.0));
    let center_shift = (post.logical_size - mask_size) * 0.5;
    let mask_px = logical_px - center_shift - post.offset_xy;
    let mask_uv = vec2<f32>(mask_px.x / mask_size.x, 1.0 - mask_px.y / mask_size.y);

    var pull = vec2<f32>(0.0);
    if (mask_uv.x >= 0.0 && mask_uv.x <= 1.0 && mask_uv.y >= 0.0 && mask_uv.y <= 1.0) {
        let ms = unpremul(textureSampleLevel(aux_tex, post_samp, mask_uv, 0.0));
        let scale = (255.0 / 128.0) * size_px * ms.a;
        pull = vec2<f32>(
            (ms.r - 128.0 / 255.0) * scale,
            -(ms.g - 128.0 / 255.0) * scale,
        );
    }

    let uv2 = in.uv + vec2<f32>(pull.x / max(post.logical_size.x, 1.0), -pull.y / max(post.logical_size.y, 1.0));
    var disp = vec4<f32>(0.0);
    if (uv2.x >= 0.0 && uv2.x <= 1.0 && uv2.y >= 0.0 && uv2.y <= 1.0) {
        disp = textureSampleLevel(src_tex, post_samp, uv2, 0.0);
    }
    if ((flags & 1) != 0) {
        return vec4<f32>(disp.rgb + orig.rgb * (1.0 - disp.a), disp.a + orig.a * (1.0 - disp.a));
    }
    return disp;
}

@fragment
fn fs_wave(in: QuadOut) -> @location(0) vec4<f32> {
    let vec_p = post.p0.xy;
    let size = post.p0.z;
    let phase = post.p0.w;
    let flags = i32(post.p1.x + 0.5);
    let fdims = max(post.logical_size, vec2<f32>(1.0));
    let len2 = dot(vec_p, vec_p);
    var disp = vec2<f32>(0.0);
    if (len2 > 1e-6) {
        let center = fdims * 0.5 + post.offset_xy;
        let pos = vec2<f32>(in.uv.x * fdims.x, (1.0 - in.uv.y) * fdims.y) - center;
        let dist = dot(pos, vec_p) / len2;
        let shift = size * sin(6.2831853 * (dist - phase));
        let inv_len = 1.0 / sqrt(len2);
        let dir = select(vec_p * inv_len, vec2<f32>(-vec_p.y, vec_p.x) * inv_len, (flags & 1) != 0);
        disp = dir * shift;
    }
    let uv2 = in.uv - vec2<f32>(disp.x / fdims.x, -disp.y / fdims.y);
    let bounded = (flags & 2) != 0;
    let oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
    if (!bounded && oob) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(src_tex, post_samp, clamp(uv2, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
}

@fragment
fn fs_ripple(in: QuadOut) -> @location(0) vec4<f32> {
    let fdims = max(post.logical_size, vec2<f32>(1.0));
    let center = fdims * 0.5 + post.offset_xy;
    let pos = vec2<f32>(in.uv.x * fdims.x, (1.0 - in.uv.y) * fdims.y) - center;
    let dlen = length(pos);
    let size = post.p0.x;
    let repeat_len = max(1e-4, post.p0.y);
    let radius = post.p0.z;
    let falloff = post.p0.w;
    let flags = i32(post.p1.x + 0.5);

    var disp = vec2<f32>(0.0);
    if (dlen > 1e-4) {
        let rp = (radius - dlen) / repeat_len;
        let amp = size * sin(6.2831853 * rp) / (2.5 * falloff * rp * rp + 1.0);
        disp = (pos / dlen) * amp;
    }
    let uv2 = in.uv - vec2<f32>(disp.x / fdims.x, -disp.y / fdims.y);
    let bounded = (flags & 2) != 0;
    let oob = uv2.x < 0.0 || uv2.y < 0.0 || uv2.x > 1.0 || uv2.y > 1.0;
    if (!bounded && oob) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(src_tex, post_samp, clamp(uv2, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
}

@fragment
fn fs_directional_blur(in: QuadOut) -> @location(0) vec4<f32> {
    let fdims = max(post.logical_size, vec2<f32>(1.0));
    let size = post.p0.x;
    let mode = i32(post.p0.y + 0.5);
    let center = fdims * 0.5 + post.offset_xy;
    let pos = vec2<f32>(in.uv.x * fdims.x, (1.0 - in.uv.y) * fdims.y) - center;

    var acc = vec4<f32>(0.0);
    for (var i: i32 = 0; i < 16; i = i + 1) {
        let t = (f32(i) / 15.0) - 0.5;
        var su = in.uv;
        if (mode == 0) {
            // Angular blur
            let ang = t * radians(size);
            let cs = cos(ang);
            let sn = sin(ang);
            let rot = vec2<f32>(pos.x * cs - pos.y * sn, pos.x * sn + pos.y * cs) + center;
            su = vec2<f32>(rot.x / fdims.x, 1.0 - rot.y / fdims.y);
        } else if (mode == 1) {
            // Radial blur
            let scaled = pos * (1.0 + t * (size / max(1.0, min(fdims.x, fdims.y)))) + center;
            su = vec2<f32>(scaled.x / fdims.x, 1.0 - scaled.y / fdims.y);
        } else {
            // Motion blur (`offset_xy` holds velocity vector in logical pixels)
            let d = t * post.offset_xy;
            su = in.uv + vec2<f32>(d.x / fdims.x, -d.y / fdims.y);
        }
        if (su.x >= 0.0 && su.y >= 0.0 && su.x <= 1.0 && su.y <= 1.0) {
            acc = acc + textureSampleLevel(src_tex, post_samp, su, 0.0);
        }
    }
    return clamp(acc / 16.0, vec4<f32>(0.0), vec4<f32>(1.0));
}

@fragment
fn fs_layer_filter(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(src_tex, post_samp, in.uv);
    let logical_px = vec2<f32>(in.uv.x * post.logical_size.x, (1.0 - in.uv.y) * post.logical_size.y);
    let layer_size = max(post.p1.xy, vec2<f32>(1.0));
    let center = post.logical_size * 0.5 + post.offset_xy;
    let rel = logical_px - center;
    let local = vec2<f32>(
        post.p0.x * rel.x + post.p0.y * rel.y,
        post.p0.z * rel.x + post.p0.w * rel.y,
    ) + layer_size * 0.5;
    let luv = vec2<f32>(local.x / layer_size.x, 1.0 - local.y / layer_size.y);

    var lraw = vec4<f32>(0.0);
    if (luv.x >= 0.0 && luv.x <= 1.0 && luv.y >= 0.0 && luv.y <= 1.0) {
        lraw = textureSampleLevel(aux_tex, post_samp, luv, 0.0);
    }
    let layer_p = vec4<f32>(
        lraw.rgb * post.color.rgb * post.color.a,
        clamp(lraw.a * post.color.a, 0.0, 1.0),
    );
    let blend_mode = i32(post.p1.z + 0.5);
    let underlay = i32(post.p1.w + 0.5) != 0;

    if (underlay) {
        return vec4<f32>(base.rgb + layer_p.rgb * (1.0 - base.a), base.a + layer_p.a * (1.0 - base.a));
    }
    if (blend_mode == 2) {
        return vec4<f32>(clamp(base.rgb + layer_p.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(base.a + layer_p.a, 0.0, 1.0));
    }
    if (blend_mode == 3) {
        return vec4<f32>(clamp(base.rgb - layer_p.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), base.a);
    }
    if (blend_mode == 4) {
        let s = unpremul(layer_p);
        let d = unpremul(base);
        let mrgb = mix(d.rgb, d.rgb * s.rgb, s.a);
        return vec4<f32>(mrgb * d.a, d.a);
    }
    if (blend_mode == 5) {
        return vec4<f32>(layer_p.rgb * base.a + base.rgb * (1.0 - layer_p.a), base.a);
    }
    return vec4<f32>(layer_p.rgb + base.rgb * (1.0 - layer_p.a), layer_p.a + base.a * (1.0 - layer_p.a));
}

@fragment
fn fs_transformed_relay(in: QuadOut) -> @location(0) vec4<f32> {
    let fdims = max(post.logical_size, vec2<f32>(1.0));
    let logical_px = vec2<f32>(in.uv.x * fdims.x, (1.0 - in.uv.y) * fdims.y);
    let pivot = post.p1.xy;
    let rel = logical_px - pivot - post.offset_xy;
    let src_px = vec2<f32>(
        post.p0.x * rel.x + post.p0.y * rel.y,
        post.p0.z * rel.x + post.p0.w * rel.y,
    ) + pivot;
    let suv = vec2<f32>(src_px.x / fdims.x, 1.0 - src_px.y / fdims.y);
    let tex_dims = max(vec2<f32>(textureDimensions(src_tex, 0)), vec2<f32>(1.0));
    let sp = suv * tex_dims;
    let fw = max(fwidth(sp), vec2<f32>(1e-4));
    let edge = floor(sp + vec2<f32>(0.5));
    let sharp_suv = (edge + clamp((sp - edge) / fw, vec2<f32>(-0.5), vec2<f32>(0.5))) / tex_dims;
    if (suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    let final_uv = select(suv, clamp(sharp_suv, vec2<f32>(0.0), vec2<f32>(1.0)), post.p1.w > 0.5);
    let sampled = textureSampleLevel(src_tex, post_samp, final_uv, 0.0);
    return sampled * clamp(post.p1.z, 0.0, 1.0);
}

fn pixel_color_dist(a: vec4<f32>, b: vec4<f32>) -> f32 {
    let luma_w = vec3<f32>(0.2126, 0.7152, 0.0722);
    return dot(abs(a.rgb - b.rgb), luma_w) + abs(a.a - b.a);
}

@fragment
fn fs_present_stage(in: QuadOut) -> @location(0) vec4<f32> {
    let mode = i32(post.p0.z + 0.5);
    if (mode <= 0) {
        return textureSampleLevel(src_tex, post_samp, in.uv, 0.0);
    }
    let idims = vec2<i32>(textureDimensions(src_tex, 0));
    let dims = max(vec2<f32>(idims), vec2<f32>(1.0));
    let scale = max(post.p0.xy, vec2<f32>(1.0));
    let p = in.uv * dims;
    let edge = floor(p + vec2<f32>(0.5));
    let coverage = clamp((p - edge) * scale, vec2<f32>(-0.5), vec2<f32>(0.5));
    let suv = (edge + coverage) / dims;
    let sharp = textureSampleLevel(src_tex, post_samp, suv, 0.0);
    if (mode < 2 || min(scale.x, scale.y) <= 1.05) {
        return sharp;
    }

    // Pixel-art diagonal anti-aliasing: smoothly bevels supported 45-degree silhouettes
    // while keeping flat fills, 1px outlines, thin wires, and maptext strokes razor-sharp.
    let hi = max(idims - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let cell = clamp(vec2<i32>(floor(p)), vec2<i32>(0, 0), hi);
    let local = fract(p) - vec2<f32>(0.5, 0.5);
    let sx = select(-1, 1, local.x >= 0.0);
    let sy = select(-1, 1, local.y >= 0.0);

    let center = textureLoad(src_tex, cell, 0);
    let nx = textureLoad(src_tex, clamp(cell + vec2<i32>(sx, 0), vec2<i32>(0, 0), hi), 0);
    let ny = textureLoad(src_tex, clamp(cell + vec2<i32>(0, sy), vec2<i32>(0, 0), hi), 0);
    let diag = textureLoad(src_tex, clamp(cell + vec2<i32>(sx, sy), vec2<i32>(0, 0), hi), 0);
    let ox = textureLoad(src_tex, clamp(cell + vec2<i32>(-sx, 0), vec2<i32>(0, 0), hi), 0);
    let oy = textureLoad(src_tex, clamp(cell + vec2<i32>(0, -sy), vec2<i32>(0, 0), hi), 0);

    let delta = min(pixel_color_dist(center, nx), pixel_color_dist(center, ny));
    let coherence = max(
        pixel_color_dist(nx, ny),
        min(pixel_color_dist(nx, diag), pixel_color_dist(ny, diag)),
    );
    // Protect thin 1px diagonal strokes and isolated pixels from getting pinched.
    let body_support = min(pixel_color_dist(center, ox), pixel_color_dist(center, oy));
    let not_thin = 1.0 - smoothstep(0.06, 0.22, body_support);
    let support = smoothstep(0.025, 0.14, delta - coherence * 2.0) * not_thin;
    let corner_dist = abs(local.x) + abs(local.y);
    let aa_half = clamp(0.65 / max(min(scale.x, scale.y), 1.0), 0.08, 0.45);
    let amount = smoothstep(0.5 - aa_half, 0.5 + aa_half, corner_dist);
    return mix(sharp, (nx + ny) * 0.5, support * amount);
}

fn fog_ign_world(world_px: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(world_px, vec2<f32>(0.06711056, 0.00583715))));
}

fn trace_fog_ray(eye_center: vec2<f32>, dest: vec2<f32>, fog_dims: vec2<i32>, turf_only: bool) -> f32 {
    let box_min = vec2<f32>(0.001, 0.001);
    let box_max = vec2<f32>(fog_dims) - vec2<f32>(0.001, 0.001);
    let orig = clamp(eye_center, box_min, box_max);
    let seg = dest - orig;
    let tx = select(
        1.0,
        select((box_min.x - orig.x) / seg.x, (box_max.x - orig.x) / seg.x, seg.x > 0.0),
        abs(seg.x) > 1e-5,
    );
    let ty = select(
        1.0,
        select((box_min.y - orig.y) / seg.y, (box_max.y - orig.y) / seg.y, seg.y > 0.0),
        abs(seg.y) > 1e-5,
    );
    let t_exit = clamp(min(1.0, min(tx, ty)), 0.0, 1.0);
    let clipped_dest = clamp(orig + seg * t_exit, box_min, box_max);
    let stop_cell = clamp(vec2<i32>(floor(clipped_dest)), vec2<i32>(0), fog_dims - vec2<i32>(1));
    var cell = vec2<i32>(floor(orig));
    let d = clipped_dest - orig;
    let ray_len = length(d);
    let step_dir = vec2<i32>(select(-1, 1, d.x >= 0.0), select(-1, 1, d.y >= 0.0));
    let inv_d = vec2<f32>(
        select(1e6, 1.0 / d.x, abs(d.x) > 1e-5),
        select(1e6, 1.0 / d.y, abs(d.y) > 1e-5),
    );
    let t_delta = abs(inv_d);
    let next_edge = vec2<f32>(
        select(f32(cell.x), f32(cell.x + 1), d.x >= 0.0),
        select(f32(cell.y), f32(cell.y + 1), d.y >= 0.0),
    );
    var t_max = abs((next_edge - orig) * inv_d);
    var t_cur = 0.0;
    var has_mov_hit = false;
    var mov_exit_t = 0.0;

    for (var s: i32 = 0; s < 64; s = s + 1) {
        if (cell.x == stop_cell.x && cell.y == stop_cell.y) {
            break;
        }
        if (cell.x < 0 || cell.y < 0 || cell.x >= fog_dims.x || cell.y >= fog_dims.y) {
            break;
        }
        if (s > 0) {
            let cell_tex = textureLoad(aux_tex, cell, 0);
            if (cell_tex.g > 0.5) {
                return 0.0;
            }
            if (!turf_only) {
                if (has_mov_hit && (t_cur - mov_exit_t) * ray_len >= 0.95) {
                    return 0.0;
                }
                if (cell_tex.r > 0.5) {
                    has_mov_hit = true;
                    mov_exit_t = min(1.0, min(t_max.x, t_max.y));
                }
            }
        }
        if (t_max.x >= 1.0 && t_max.y >= 1.0) {
            break;
        }
        if (t_max.x < t_max.y) {
            t_cur = t_max.x;
            t_max.x = t_max.x + t_delta.x;
            cell.x = cell.x + step_dir.x;
        } else {
            t_cur = t_max.y;
            t_max.y = t_max.y + t_delta.y;
            cell.y = cell.y + step_dir.y;
        }
    }
    if (has_mov_hit) {
        let dist_behind = max(0.0, (1.0 - mov_exit_t) * ray_len);
        return 1.0 - smoothstep(0.0, 0.95, dist_behind);
    }
    return 1.0;
}

fn eye_aperture_origin(
    eye_center: vec2<f32>,
    eye_cell: vec2<i32>,
    fog_dims: vec2<i32>,
    offset: vec2<f32>,
    turf_only: bool,
) -> vec2<f32> {
    let box_min = vec2<f32>(0.001, 0.001);
    let box_max = vec2<f32>(fog_dims) - vec2<f32>(0.001, 0.001);
    let p = clamp(eye_center + offset, box_min, box_max);
    let c = clamp(vec2<i32>(floor(p)), vec2<i32>(0), fog_dims - vec2<i32>(1));
    let c_val = textureLoad(aux_tex, c, 0);
    if (select(c_val.r, c_val.g, turf_only) > 0.5) {
        return eye_center;
    }
    if (c.x != eye_cell.x) {
        let cx_val = textureLoad(aux_tex, vec2<i32>(c.x, eye_cell.y), 0);
        if (select(cx_val.r, cx_val.g, turf_only) > 0.5) {
            return eye_center;
        }
    }
    if (c.y != eye_cell.y) {
        let cy_val = textureLoad(aux_tex, vec2<i32>(eye_cell.x, c.y), 0);
        if (select(cy_val.r, cy_val.g, turf_only) > 0.5) {
            return eye_center;
        }
    }
    return p;
}

fn sample_soft_fog_vis(
    eye_center: vec2<f32>,
    eye_cell: vec2<i32>,
    dest: vec2<f32>,
    fog_dims: vec2<i32>,
    angle_offset: f32,
    samples: i32,
    turf_only: bool,
) -> f32 {
    let ap_r = 0.34;
    // Fast 4-ray aperture envelope early-out: >85% of pixels are either fully lit in open
    // rooms or fully occluded behind solid walls. Only penumbra boundaries trace all rays!
    if (samples >= 8) {
        let o0 = eye_aperture_origin(eye_center, eye_cell, fog_dims, vec2<f32>(ap_r, 0.0), turf_only);
        let o1 = eye_aperture_origin(eye_center, eye_cell, fog_dims, vec2<f32>(-ap_r, 0.0), turf_only);
        let o2 = eye_aperture_origin(eye_center, eye_cell, fog_dims, vec2<f32>(0.0, ap_r), turf_only);
        let o3 = eye_aperture_origin(eye_center, eye_cell, fog_dims, vec2<f32>(0.0, -ap_r), turf_only);
        let h0 = trace_fog_ray(o0, dest, fog_dims, turf_only);
        let h1 = trace_fog_ray(o1, dest, fog_dims, turf_only);
        let h2 = trace_fog_ray(o2, dest, fog_dims, turf_only);
        let h3 = trace_fog_ray(o3, dest, fog_dims, turf_only);
        let h_sum = h0 + h1 + h2 + h3;
        if (h_sum >= 3.99) {
            return 1.0;
        }
        if (h_sum <= 0.01 && trace_fog_ray(eye_center, dest, fog_dims, turf_only) <= 0.01) {
            return 0.0;
        }
    }
    var vis_sum = 0.0;
    var w_sum = 0.0;
    let f_samples = f32(samples);
    for (var i: i32 = 0; i < samples; i = i + 1) {
        let r_norm = sqrt((f32(i) + 0.5) / f_samples);
        let theta = f32(i) * 2.39996323 + angle_offset;
        let off = vec2<f32>(cos(theta), sin(theta)) * (ap_r * r_norm);
        let orig = eye_aperture_origin(eye_center, eye_cell, fog_dims, off, turf_only);
        let w = exp(-2.25 * r_norm * r_norm);
        vis_sum = vis_sum + trace_fog_ray(orig, dest, fog_dims, turf_only) * w;
        w_sum = w_sum + w;
    }
    return vis_sum / max(w_sum, 1e-4);
}

fn eval_fog_soft_visibility(in_uv: vec2<f32>, open_rays: i32, wall_rays: i32) -> f32 {
    let fog_dims = max(vec2<i32>(i32(post.p0.z + 0.5), i32(post.p0.w + 0.5)), vec2<i32>(1));
    let tile_px = max(post.p1.y, 1.0);

    let logical_pos = vec2<f32>(in_uv.x * post.logical_size.x, (1.0 - in_uv.y) * post.logical_size.y);
    let grid_pos = (logical_pos - post.offset_xy) / tile_px;
    let target_cell = clamp(vec2<i32>(floor(grid_pos)), vec2<i32>(0), fog_dims - vec2<i32>(1));
    let cell_data = textureLoad(aux_tex, target_cell, 0);
    let target_opaque = cell_data.r > 0.5;
    let target_turf_opaque = cell_data.g > 0.5;
    let target_movable_opaque = target_opaque && !target_turf_opaque;

    let eye_center = post.p0.xy;
    let eye_cell = clamp(vec2<i32>(floor(eye_center)), vec2<i32>(0), fog_dims - vec2<i32>(1));
    // World-locked IGN angle prevents shimmer/swimming while camera glides smoothly!
    let world_px = floor(grid_pos * tile_px);
    let angle_offset = fog_ign_world(world_px) * 6.28318530718;

    var raw_vis = 1.0;
    if (target_cell.x == eye_cell.x && target_cell.y == eye_cell.y) {
        raw_vis = 1.0;
    } else if (target_movable_opaque) {
        // Movable-opaque cells (smoke, closed airlocks, shutters): trace LOS against
        // solid turf walls only (`G > 0.5`) so spreading smoke cloud interiors are never
        // blackened by their own front tiles, while smoke behind solid walls stays hidden.
        raw_vis = sample_soft_fog_vis(
            eye_center,
            eye_cell,
            grid_pos,
            fog_dims,
            angle_offset,
            open_rays,
            true,
        );
    } else if (target_turf_opaque) {
        let sx = select(
            select(0, 1, eye_center.x >= f32(target_cell.x + 1)),
            -1,
            eye_center.x <= f32(target_cell.x),
        );
        let sy = select(
            select(0, 1, eye_center.y >= f32(target_cell.y + 1)),
            -1,
            eye_center.y <= f32(target_cell.y),
        );
        let nx_cell = target_cell + vec2<i32>(sx, 0);
        let ny_cell = target_cell + vec2<i32>(0, sy);
        let nx_in_bounds = sx != 0 && nx_cell.x >= 0 && nx_cell.x < fog_dims.x;
        let ny_in_bounds = sy != 0 && ny_cell.y >= 0 && ny_cell.y < fog_dims.y;
        var nx_data = vec4<f32>(1.0);
        if (nx_in_bounds) {
            nx_data = textureLoad(aux_tex, nx_cell, 0);
        }
        var ny_data = vec4<f32>(1.0);
        if (ny_in_bounds) {
            ny_data = textureLoad(aux_tex, ny_cell, 0);
        }
        let open_x = nx_in_bounds && nx_data.g <= 0.5;
        let open_y = ny_in_bounds && ny_data.g <= 0.5;
        var w_vis = 0.0;
        var traced_grid_pos = false;
        if (open_x) {
            if (nx_data.r > 0.5) {
                traced_grid_pos = true;
                w_vis = max(
                    w_vis,
                    sample_soft_fog_vis(eye_center, eye_cell, grid_pos, fog_dims, angle_offset, wall_rays, false),
                );
            } else {
                let fx = f32(target_cell.x) + select(1.02, -0.02, sx < 0);
                let fy = clamp(grid_pos.y, f32(target_cell.y) + 0.05, f32(target_cell.y) + 0.95);
                w_vis = max(
                    w_vis,
                    sample_soft_fog_vis(eye_center, eye_cell, vec2<f32>(fx, fy), fog_dims, angle_offset, wall_rays, false),
                );
            }
        }
        if (open_y) {
            if (ny_data.r > 0.5) {
                if (!traced_grid_pos) {
                    w_vis = max(
                        w_vis,
                        sample_soft_fog_vis(eye_center, eye_cell, grid_pos, fog_dims, angle_offset, wall_rays, false),
                    );
                }
            } else {
                let fx = clamp(grid_pos.x, f32(target_cell.x) + 0.05, f32(target_cell.x) + 0.95);
                let fy = f32(target_cell.y) + select(1.02, -0.02, sy < 0);
                w_vis = max(
                    w_vis,
                    sample_soft_fog_vis(eye_center, eye_cell, vec2<f32>(fx, fy), fog_dims, angle_offset, wall_rays, false),
                );
            }
        }
        if (!open_x && !open_y && sx != 0 && sy != 0) {
            let d_cell = target_cell + vec2<i32>(sx, sy);
            if (d_cell.x >= 0 && d_cell.x < fog_dims.x && d_cell.y >= 0 && d_cell.y < fog_dims.y) {
                let d_data = textureLoad(aux_tex, d_cell, 0);
                if (d_data.g <= 0.5) {
                    if (d_data.r > 0.5) {
                        w_vis = sample_soft_fog_vis(eye_center, eye_cell, grid_pos, fog_dims, angle_offset, wall_rays, false);
                    } else {
                        let fx = f32(target_cell.x) + select(1.02, -0.02, sx < 0);
                        let fy = f32(target_cell.y) + select(1.02, -0.02, sy < 0);
                        w_vis = sample_soft_fog_vis(eye_center, eye_cell, vec2<f32>(fx, fy), fog_dims, angle_offset, wall_rays, false);
                    }
                }
            }
        }
        raw_vis = w_vis;
    } else {
        raw_vis = sample_soft_fog_vis(
            eye_center,
            eye_cell,
            grid_pos,
            fog_dims,
            angle_offset,
            open_rays,
            false,
        );
    }

    return mix(raw_vis, smoothstep(0.0, 1.0, raw_vis), 0.35);
}

fn shade_fog_pixel(base: vec4<f32>, soft_vis: f32, fog_mode: i32) -> vec4<f32> {
    if (fog_mode == 1) {
        let col = unpremul(base);
        let luma = dot(col.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let cool = mix(col.rgb, vec3<f32>(luma * 0.56, luma * 0.70, luma * 0.90), 0.74);
        let arch = mix(vec3<f32>(0.022, 0.048, 0.078), cool * 0.62, 0.72);
        let lit = mix(arch, col.rgb, mix(0.28, 1.0, soft_vis));
        let out_a = mix(max(col.a, 0.72), col.a, soft_vis);
        return vec4<f32>(lit * out_a, out_a);
    }

    let penumbra_tint = mix(vec3<f32>(0.78, 0.86, 1.0), vec3<f32>(1.0), soft_vis);
    let shaded_rgb = base.rgb * penumbra_tint * soft_vis;
    let out_a = mix(1.0, base.a, soft_vis);
    return vec4<f32>(shaded_rgb, out_a);
}

/// Pass 2A: Compact half-logical-res soft-ray visibility mask (`~300x240` instead of 2.5K/4K HiDPI).
/// Cuts DDA raymarching pixel invocations by 40x–100x while hardware bilinear filtering in Pass 2B
/// smooths penumbra grain cleanly!
@fragment
fn fs_fog_vis_mask(in: QuadOut) -> @location(0) vec4<f32> {
    let soft_vis = eval_fog_soft_visibility(in.uv, 12, 8);
    return vec4<f32>(soft_vis, soft_vis, soft_vis, 1.0);
}

/// Pass 2B: Full-resolution fog composite reading bit-exact scene texels via `textureLoad` and
/// bilinearly upsampled visibility from `aux_tex` (`FogVis`) in <0.05 ms.
@fragment
fn fs_fog_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex, 0));
    let pos = clamp(vec2<i32>(floor(in.pos.xy)), vec2<i32>(0), max(dims - vec2<i32>(1), vec2<i32>(0)));
    let base = textureLoad(src_tex, pos, 0);
    let soft_vis = clamp(textureSample(aux_tex, post_samp, in.uv).r, 0.0, 1.0);
    let fog_mode = i32(post.p1.x + 0.5);
    return shade_fog_pixel(base, soft_vis, fog_mode);
}

/// Single-pass DDA fog-of-war entry point (preserved for compatibility & shader verification).
@fragment
fn fs_fog_of_war(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(src_tex, post_samp, in.uv);
    let fog_mode = i32(post.p1.x + 0.5);
    let soft_vis = eval_fog_soft_visibility(in.uv, 12, 8);
    return shade_fog_pixel(base, soft_vis, fog_mode);
}

// ============================================================================
// Pass 3: GPU Compute Shader Particle Simulation + 1-Draw-Call Instanced Render
// ============================================================================

struct ParticleSimUniform {
    dt: f32,
    time: f32,
    emitter_count: u32,
    active_particles: u32,
    logical_size: vec2<f32>,
    camera_offset: vec2<f32>,
    frame_seed: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

struct GpuParticleEmitter {
    origin_radius: vec4<f32>,
    vel_spread: vec4<f32>,
    accel_drag_spin: vec4<f32>,
    life_size_grow_rate: vec4<f32>,
    owner_transform: vec4<f32>,
    color_start: vec4<f32>,
    color_mid: vec4<f32>,
    color_end: vec4<f32>,
    slot_range: vec4<u32>,
}

struct GpuParticle {
    pos_vel: vec4<f32>,
    age_life_rot_spin: vec4<f32>,
    size_grow_drag_em: vec4<f32>,
    color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> p_sim: ParticleSimUniform;
@group(0) @binding(1) var<storage, read> p_emitters: array<GpuParticleEmitter>;
@group(0) @binding(2) var<storage, read_write> p_particles_rw: array<GpuParticle>;

fn pcg_hash(v_in: u32) -> u32 {
    let state = v_in * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand01(seed: u32) -> f32 {
    return f32(pcg_hash(seed) & 0x00FFFFFFu) / 16777216.0;
}

fn eval_particle_ramp(em: GpuParticleEmitter, t: f32) -> vec4<f32> {
    let tc = clamp(t, 0.0, 1.0);
    var c: vec4<f32>;
    if (tc < 0.5) {
        c = mix(em.color_start, em.color_mid, tc * 2.0);
    } else {
        c = mix(em.color_mid, em.color_end, (tc - 0.5) * 2.0);
    }
    let fade_in = smoothstep(0.0, 0.12, tc);
    let fade_out = 1.0 - smoothstep(0.72, 1.0, tc);
    c.a = clamp(c.a * fade_in * fade_out, 0.0, 1.0);
    return c;
}

@compute @workgroup_size(64)
fn cs_simulate_particles(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= p_sim.active_particles) {
        return;
    }

    // Locate the emitter owning particle slot `idx`.
    var found = false;
    var em_idx = 0u;
    var em: GpuParticleEmitter;
    for (var i: u32 = 0u; i < p_sim.emitter_count; i = i + 1u) {
        let cand = p_emitters[i];
        let start = cand.slot_range.x;
        let count = cand.slot_range.y;
        if (idx >= start && idx < start + count && cand.slot_range.z != 0u) {
            em = cand;
            em_idx = i;
            found = true;
            break;
        }
    }

    if (!found) {
        p_particles_rw[idx].age_life_rot_spin = vec4<f32>(1.0, 0.0, 0.0, 0.0);
        p_particles_rw[idx].color = vec4<f32>(0.0);
        return;
    }

    var p = p_particles_rw[idx];
    let age = p.age_life_rot_spin.x;
    let life = p.age_life_rot_spin.y;

    if (life <= 0.0 || age >= life) {
        // Respawn particle from owning emitter with owner 2x2 affine transform propagation.
        let s0 = idx * 1973u + p_sim.frame_seed * 9277u + em.slot_range.w;
        let r0 = rand01(s0) * 2.0 - 1.0;
        let r1 = rand01(s0 + 17u) * 2.0 - 1.0;
        let r2 = rand01(s0 + 53u) * 2.0 - 1.0;
        let r3 = rand01(s0 + 97u) * 2.0 - 1.0;
        let r4 = rand01(s0 + 131u);
        let r5 = rand01(s0 + 199u);

        let local_off = vec2<f32>(r0 * em.origin_radius.z, r1 * em.origin_radius.w);
        let local_vel = vec2<f32>(
            em.vel_spread.x + r2 * em.vel_spread.z,
            em.vel_spread.y + r3 * em.vel_spread.w,
        );

        let tr = em.owner_transform;
        let world_off = vec2<f32>(
            tr.x * local_off.x + tr.y * local_off.y,
            tr.z * local_off.x + tr.w * local_off.y,
        );
        let world_vel = vec2<f32>(
            tr.x * local_vel.x + tr.y * local_vel.y,
            tr.z * local_vel.x + tr.w * local_vel.y,
        );

        let new_life = em.life_size_grow_rate.x * (0.65 + 0.70 * r4);
        // Stagger initial age on first boot so emitters appear populated immediately!
        let init_age = select(0.0, new_life * r5, life <= 0.0);
        let spawn_pos = em.origin_radius.xy + world_off + world_vel * init_age;
        let init_size = max(1.0, em.life_size_grow_rate.y + em.life_size_grow_rate.z * init_age);

        p.pos_vel = vec4<f32>(spawn_pos, world_vel);
        p.age_life_rot_spin = vec4<f32>(init_age, new_life, r4 * 6.2831853, em.accel_drag_spin.w * (0.5 + r5));
        p.size_grow_drag_em = vec4<f32>(init_size, em.life_size_grow_rate.z, em.accel_drag_spin.z, f32(em_idx));
        p.color = eval_particle_ramp(em, init_age / max(new_life, 0.01));
        p_particles_rw[idx] = p;
        return;
    }

    let next_age = age + p_sim.dt;
    if (next_age >= life) {
        p.age_life_rot_spin.x = life;
        p.color.a = 0.0;
        p_particles_rw[idx] = p;
        return;
    }

    let drag_factor = max(0.0, 1.0 - p.size_grow_drag_em.z * p_sim.dt);
    let accel = em.accel_drag_spin.xy;
    let vel = (p.pos_vel.zw + accel * p_sim.dt) * drag_factor;
    let pos = p.pos_vel.xy + vel * p_sim.dt;
    let rot = p.age_life_rot_spin.z + p.age_life_rot_spin.w * p_sim.dt;
    let size = max(0.0, p.size_grow_drag_em.x + p.size_grow_drag_em.y * p_sim.dt);

    p.pos_vel = vec4<f32>(pos, vel);
    p.age_life_rot_spin = vec4<f32>(next_age, life, rot, p.age_life_rot_spin.w);
    p.size_grow_drag_em.x = size;
    p.color = eval_particle_ramp(em, next_age / max(life, 0.01));
    p_particles_rw[idx] = p;
}

@group(0) @binding(1) var<storage, read> p_particles_ro: array<GpuParticle>;

struct ParticleVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vs_particle(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> ParticleVertOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
    );
    let corner = corners[vid];
    let p = p_particles_ro[iid];

    var out: ParticleVertOut;
    let alive = p.age_life_rot_spin.y > 0.0 && p.age_life_rot_spin.x < p.age_life_rot_spin.y && p.color.a > 0.002 && p.size_grow_drag_em.x > 0.1;
    if (!alive) {
        out.clip_pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.local_uv = vec2<f32>(0.0);
        out.color = vec4<f32>(0.0);
        return out;
    }

    let half_sz = p.size_grow_drag_em.x * 0.5;
    let rot = p.age_life_rot_spin.z;
    let cs = cos(rot);
    let sn = sin(rot);
    let offset = vec2<f32>(
        (corner.x * cs - corner.y * sn) * half_sz,
        (corner.x * sn + corner.y * cs) * half_sz,
    );
    let world = p.pos_vel.xy + offset;
    let ndc_x = (world.x / max(p_sim.logical_size.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = (world.y / max(p_sim.logical_size.y, 1.0)) * 2.0 - 1.0;

    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_uv = corner;
    out.color = p.color;
    return out;
}

@fragment
fn fs_particle(in: ParticleVertOut) -> @location(0) vec4<f32> {
    let r2 = dot(in.local_uv, in.local_uv);
    if (r2 > 1.0) {
        discard;
    }
    let radial = exp(-r2 * 2.8) * (1.0 - r2);
    let core = smoothstep(0.45, 0.0, r2) * 0.35;
    let a = clamp(in.color.a * radial, 0.0, 1.0);
    let rgb = clamp(in.color.rgb + vec3<f32>(core), vec3<f32>(0.0), vec3<f32>(1.5));
    return vec4<f32>(rgb * a, a);
}

// ============================================================================
// Pass 4: Real-Time 2D Radiance Cascades Global Illumination
// ============================================================================

struct RadianceExtractUniform {
    has_lighting: u32,
    has_emissive: u32,
    use_scene_bounce: u32,
    bounce_strength: f32,
}

@group(0) @binding(0) var<uniform> rc_ext_u: RadianceExtractUniform;
@group(0) @binding(1) var rc_ext_cpu: texture_2d<f32>;
@group(0) @binding(2) var rc_ext_world: texture_2d<f32>;
@group(0) @binding(3) var rc_ext_light: texture_2d<f32>;
@group(0) @binding(4) var rc_ext_emissive: texture_2d<f32>;
@group(0) @binding(5) var rc_ext_samp: sampler;
@group(0) @binding(6) var rc_ext_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_extract_rc_scene(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(rc_ext_cpu);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let cell_i = vec2<i32>(i32(gid.x), i32(gid.y));
    let cpu = textureLoad(rc_ext_cpu, cell_i, 0);
    let occ = cpu.a;
    // Explicit lights / particle emitters / bare-world fallback from CPU grid (linear HDR).
    var emit = cpu.rgb * 2.0;

    if (rc_ext_u.use_scene_bounce != 0u) {
        let fdims = max(vec2<f32>(dims), vec2<f32>(1.0));
        let world_uv = (vec2<f32>(gid.xy) + vec2<f32>(0.5, 0.5)) / fdims;
        let screen_uv = vec2<f32>(world_uv.x, 1.0 - world_uv.y);
        let duv = vec2<f32>(0.35) / fdims;

        // 4-tap supersampled box filter over smoothly-gliding GPU world plate (zero tile-snapping!).
        var world_lin = vec3<f32>(0.0);
        for (var i: i32 = 0; i < 4; i = i + 1) {
            let d = vec2<f32>(
                select(-duv.x, duv.x, (i & 1) != 0),
                select(-duv.y, duv.y, (i >> 1) != 0),
            );
            let q = clamp(screen_uv + d, vec2<f32>(0.0), vec2<f32>(1.0));
            let ws = unpremul(textureSampleLevel(rc_ext_world, rc_ext_samp, q, 0.0));
            world_lin = world_lin + (ws.rgb * ws.rgb) * ws.a * 0.25;
        }

        // 1. Authoritative SS13 Emissive Plane (glowing consoles, sparks, fires, neon lamps ONLY!).
        if (rc_ext_u.has_emissive != 0u) {
            var em_lin = vec3<f32>(0.0);
            for (var i: i32 = 0; i < 4; i = i + 1) {
                let d = vec2<f32>(
                    select(-duv.x, duv.x, (i & 1) != 0),
                    select(-duv.y, duv.y, (i >> 1) != 0),
                );
                let q = clamp(screen_uv + d, vec2<f32>(0.0), vec2<f32>(1.0));
                let es = unpremul(textureSampleLevel(rc_ext_emissive, rc_ext_samp, q, 0.0));
                em_lin = em_lin + (es.rgb * es.rgb) * es.a * 0.25;
            }
            emit = emit + em_lin * 0.85 * rc_ext_u.bounce_strength;
        }

        // 2. Authoritative SS13 Lighting Plane (real colored lamps + 1-bounce diffuse surface bleed!).
        if (rc_ext_u.has_lighting != 0u) {
            var light_lin = vec3<f32>(0.0);
            for (var i: i32 = 0; i < 4; i = i + 1) {
                let d = vec2<f32>(
                    select(-duv.x, duv.x, (i & 1) != 0),
                    select(-duv.y, duv.y, (i >> 1) != 0),
                );
                let q = clamp(screen_uv + d, vec2<f32>(0.0), vec2<f32>(1.0));
                let ls = unpremul(textureSampleLevel(rc_ext_light, rc_ext_samp, q, 0.0));
                light_lin = light_lin + (ls.rgb * ls.rgb) * ls.a * 0.25;
            }
            let l_peak = max(light_lin.r, max(light_lin.g, light_lin.b));
            let l_min = min(light_lin.r, min(light_lin.g, light_lin.b));
            let l_chroma = l_peak - l_min;
            let lamp_weight = smoothstep(0.28, 0.95, l_peak) * (0.14 + 0.42 * smoothstep(0.04, 0.30, l_chroma));
            emit = emit + (light_lin * lamp_weight + world_lin * light_lin * 0.24) * rc_ext_u.bounce_strength;
        } else {
            // Simple worlds without a dedicated lighting plane: subtle diffuse color bounce only.
            emit = emit + world_lin * 0.10 * rc_ext_u.bounce_strength;
        }
    }

    // Suppress emission deep inside opaque walls so walls don't leak glow across rooms.
    emit = min(emit, vec3<f32>(2.5)) * (1.0 - smoothstep(0.60, 0.95, occ));
    textureStore(rc_ext_out, cell_i, vec4<f32>(emit, occ));
}

@group(0) @binding(0) var rc_sdf_scene_tex: texture_2d<f32>;
@group(0) @binding(1) var rc_sdf_out: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn cs_build_sdf(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(rc_sdf_scene_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let center = vec2<i32>(i32(gid.x), i32(gid.y));
    let max_r: i32 = 8;
    var best_d2: f32 = f32(max_r * max_r);

    for (var dy: i32 = -max_r; dy <= max_r; dy = dy + 1) {
        let ny = center.y + dy;
        if (ny < 0 || ny >= i32(dims.y)) {
            continue;
        }
        for (var dx: i32 = -max_r; dx <= max_r; dx = dx + 1) {
            let nx = center.x + dx;
            if (nx < 0 || nx >= i32(dims.x)) {
                continue;
            }
            let d2 = f32(dx * dx + dy * dy);
            if (d2 >= best_d2) {
                continue;
            }
            let cell = textureLoad(rc_sdf_scene_tex, vec2<i32>(nx, ny), 0);
            let lum = max(cell.r, max(cell.g, cell.b));
            if (cell.a > 0.35 || lum > 0.08) {
                best_d2 = d2;
            }
        }
    }

    let dist_uv = sqrt(best_d2) / f32(max(dims.x, dims.y));
    textureStore(rc_sdf_out, center, vec4<f32>(dist_uv, 0.0, 0.0, 1.0));
}

struct RadianceCascadeUniform {
    cascade_index: u32,
    cascade_count: u32,
    atlas_size: u32,
    scene_size: u32,
    t_start: f32,
    t_end: f32,
    base_interval: f32,
    gi_boost: f32,
}

@group(0) @binding(0) var<uniform> rc_u: RadianceCascadeUniform;
@group(0) @binding(1) var rc_scene_tex: texture_2d<f32>;
@group(0) @binding(2) var rc_sdf_tex: texture_2d<f32>;
@group(0) @binding(3) var rc_prev_cascade: texture_2d<f32>;
@group(0) @binding(4) var rc_out_cascade: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_radiance_cascade(@builtin(global_invocation_id) gid: vec3<u32>) {
    let atlas_sz = rc_u.atlas_size;
    if (gid.x >= atlas_sz || gid.y >= atlas_sz) {
        return;
    }

    // Direction-major cascade layout:
    // ang_dim = 2 << c, probe_dim = atlas_sz / ang_dim
    let c = rc_u.cascade_index;
    let ang_dim = 2u << c;
    let probe_dim = max(atlas_sz / ang_dim, 1u);
    let dir_tile = gid.xy / vec2<u32>(probe_dim, probe_dim);
    let probe_coord = gid.xy % vec2<u32>(probe_dim, probe_dim);

    let total_rays = ang_dim * ang_dim;
    let ray_idx = dir_tile.y * ang_dim + dir_tile.x;
    let angle = (f32(ray_idx) + 0.5) * (6.28318530718 / f32(total_rays));
    let ray_dir = vec2<f32>(cos(angle), sin(angle));
    let probe_uv = (vec2<f32>(probe_coord) + vec2<f32>(0.5, 0.5)) / f32(probe_dim);

    let scene_sz_f = f32(rc_u.scene_size);
    let scene_max = vec2<i32>(i32(rc_u.scene_size) - 1, i32(rc_u.scene_size) - 1);
    let min_step = 0.75 / scene_sz_f;

    var radiance = vec3<f32>(0.0);
    var transmittance = 1.0;
    // Start slightly outside self-probe on cascade 0 so light radiates outward onto
    // surrounding floors/walls rather than self-blowing-out the emitting object!
    var t = select(rc_u.t_start, min_step * 1.15, c == 0u);

    for (var step: i32 = 0; step < 32; step = step + 1) {
        if (t > rc_u.t_end || transmittance <= 0.01) {
            break;
        }
        let sample_uv = probe_uv + ray_dir * t;
        if (sample_uv.x < 0.0 || sample_uv.x >= 1.0 || sample_uv.y < 0.0 || sample_uv.y >= 1.0) {
            break;
        }
        let texel = clamp(vec2<i32>(floor(sample_uv * scene_sz_f)), vec2<i32>(0), scene_max);
        let cell = textureLoad(rc_scene_tex, texel, 0);
        let sdf = textureLoad(rc_sdf_tex, texel, 0).r;
        let adv = max(sdf * 0.88, min_step);

        // Step-length-invariant Beer-Lambert optical integration (linear HDR `rc_extract_out`).
        let emissive = cell.rgb * rc_u.gi_boost;
        let emit_lum = max(emissive.r, max(emissive.g, emissive.b));
        if (emit_lum > 0.008) {
            let step_cells = adv * scene_sz_f;
            let atten = 1.0 / (1.0 + t * 3.8 + t * t * 20.0);
            let seg_alpha = 1.0 - exp(-emit_lum * step_cells * 0.50);
            radiance = radiance + transmittance * (emissive / max(emit_lum, 1e-4)) * seg_alpha * atten;
            transmittance = transmittance * (1.0 - seg_alpha * 0.45);
        }

        // Sub-pixel smooth wall occlusion blocks light bleed cleanly across walls.
        if (cell.a > 0.25 && t > min_step * 1.2) {
            let wall_block = smoothstep(0.25, 0.80, cell.a);
            transmittance = transmittance * (1.0 - wall_block);
            if (transmittance <= 0.01) {
                transmittance = 0.0;
                break;
            }
        }

        t = t + adv;
    }

    // Top-down bilinear cascade merge with cascade `c + 1` (4 child angular rays per parent ray).
    if (c + 1u < rc_u.cascade_count && transmittance > 0.005) {
        let up_ang_dim = ang_dim * 2u;
        let up_probe_dim = max(probe_dim / 2u, 1u);
        let up_max = vec2<i32>(i32(up_probe_dim) - 1, i32(up_probe_dim) - 1);

        let up_pos = probe_uv * f32(up_probe_dim) - vec2<f32>(0.5, 0.5);
        let p0 = clamp(vec2<i32>(floor(up_pos)), vec2<i32>(0), up_max);
        let p1 = min(p0 + vec2<i32>(1, 1), up_max);
        let frac = clamp(up_pos - floor(up_pos), vec2<f32>(0.0), vec2<f32>(1.0));

        var far_accum = vec4<f32>(0.0);
        for (var sub: u32 = 0u; sub < 4u; sub = sub + 1u) {
            let child_ray = ray_idx * 4u + sub;
            let child_tile = vec2<i32>(i32(child_ray % up_ang_dim), i32(child_ray / up_ang_dim));
            let origin = child_tile * i32(up_probe_dim);

            let s00 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p0.x, p0.y), 0);
            let s10 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p1.x, p0.y), 0);
            let s01 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p0.x, p1.y), 0);
            let s11 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p1.x, p1.y), 0);

            let bx0 = mix(s00, s10, frac.x);
            let bx1 = mix(s01, s11, frac.x);
            far_accum = far_accum + mix(bx0, bx1, frac.y) * 0.25;
        }

        radiance = radiance + transmittance * far_accum.rgb;
        transmittance = transmittance * far_accum.a;
    }

    textureStore(rc_out_cascade, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(radiance, transmittance));
}

struct RadianceCompositeUniform {
    logical_size: vec2<f32>,
    atlas_size: f32,
    gi_intensity: f32,
    ambient_floor: f32,
    exposure: f32,
    pad0: f32,
    pad1: f32,
}

@group(0) @binding(0) var rc_comp_scene: texture_2d<f32>;
@group(0) @binding(1) var rc_comp_c0: texture_2d<f32>;
@group(0) @binding(2) var rc_comp_samp: sampler;
@group(0) @binding(3) var<uniform> rc_comp_u: RadianceCompositeUniform;

fn sample_cascade0_gi_ao(world_uv: vec2<f32>) -> vec4<f32> {
    let probe_dim = max(i32(rc_comp_u.atlas_size * 0.5), 1);
    let p_max = vec2<i32>(probe_dim - 1, probe_dim - 1);
    let pos = world_uv * f32(probe_dim) - vec2<f32>(0.5, 0.5);
    let p0 = clamp(vec2<i32>(floor(pos)), vec2<i32>(0), p_max);
    let p1 = min(p0 + vec2<i32>(1, 1), p_max);
    let frac = clamp(pos - floor(pos), vec2<f32>(0.0), vec2<f32>(1.0));

    var accum = vec4<f32>(0.0);
    for (var dy: i32 = 0; dy < 2; dy = dy + 1) {
        for (var dx: i32 = 0; dx < 2; dx = dx + 1) {
            let origin = vec2<i32>(dx * probe_dim, dy * probe_dim);
            let s00 = textureLoad(rc_comp_c0, origin + vec2<i32>(p0.x, p0.y), 0);
            let s10 = textureLoad(rc_comp_c0, origin + vec2<i32>(p1.x, p0.y), 0);
            let s01 = textureLoad(rc_comp_c0, origin + vec2<i32>(p0.x, p1.y), 0);
            let s11 = textureLoad(rc_comp_c0, origin + vec2<i32>(p1.x, p1.y), 0);
            let bx0 = mix(s00, s10, frac.x);
            let bx1 = mix(s01, s11, frac.x);
            accum = accum + mix(bx0, bx1, frac.y) * 0.25;
        }
    }
    return accum;
}

@fragment
fn fs_radiance_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(rc_comp_scene, rc_comp_samp, in.uv);
    let straight = unpremul(base);
    let base_lin = straight.rgb * straight.rgb;
    // Map top-down quad UV to bottom-up world UV matching BYOND +Y up.
    let world_uv = vec2<f32>(in.uv.x, 1.0 - in.uv.y);
    let gi_ao = sample_cascade0_gi_ao(world_uv);
    let gi = gi_ao.rgb * rc_comp_u.gi_intensity;
    let ao = clamp(gi_ao.a, 0.0, 1.0);

    // Energy-preserving, glare-free indirect bounce GI + subtle wall-corner Ambient Occlusion:
    // Preserves SS13's authored direct lighting (never crushes rooms dark or blows out items),
    // while bouncing soft colored light into shadows & grounding wall-floor junctions!
    let ao_strength = clamp(rc_comp_u.gi_intensity * 0.45, 0.0, 0.65);
    let ao_factor = mix(1.0, mix(0.84, 1.0, smoothstep(0.05, 0.72, ao)), ao_strength);

    let base_lum = dot(base_lin, vec3<f32>(0.2126, 0.7152, 0.0722));
    // Protect already-lit sprites (uniforms, plants, consoles, machines) from neon self-glow.
    let highlight_protect = 1.0 - smoothstep(0.16, 0.82, base_lum) * 0.82;
    let shadow_weight = 1.0 - smoothstep(0.04, 0.50, base_lum);

    let bounce_diffuse = base_lin * gi * 0.72 * highlight_protect;
    let shadow_fill = gi * 0.068 * shadow_weight;

    let lit_lin = base_lin * ao_factor + bounce_diffuse + shadow_fill;
    let exposed = lit_lin * rc_comp_u.exposure;
    // Soft highlight shoulder only above 0.78 linear so normal midtones stay 100% faithful.
    let mapped = exposed / (vec3<f32>(1.0) + max(exposed - vec3<f32>(0.78), vec3<f32>(0.0)) * 0.45);
    let out_srgb = sqrt(clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0)));
    return vec4<f32>(out_srgb * base.a, base.a);
}
