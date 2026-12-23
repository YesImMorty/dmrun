// IEC 61966-2-1. BYOND targets store gamma-encoded bytes.
fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}
fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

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
    // snap cleanly to texel centers to keep walking/gliding pixel art razor-sharp!
    // Branching on the dynamically uniform `vp_atlas.aa_params.x > 0.5` skips `textureDimensions`,
    // `fwidth`, and sharp-bilinear math completely when AA is OFF.
    let bounds_min = min(in.uv_bounds.xy, in.uv_bounds.zw);
    let bounds_max = max(in.uv_bounds.xy, in.uv_bounds.zw);
    var sample_uv: vec2<f32>;
    if (vp_atlas.aa_params.x > 0.5) {
        let tex_dims = max(vec2<f32>(textureDimensions(mega_atlas_tex, 0)), vec2<f32>(1.0));
        let p = in.uv * tex_dims;
        let fw = max(fwidth(p), vec2<f32>(1e-4));
        let fw_sharp = max(fw * 0.65, vec2<f32>(1e-4));
        let edge = floor(p + vec2<f32>(0.5));
        let aa_p = edge + clamp((p - edge) / fw_sharp, vec2<f32>(-0.5), vec2<f32>(0.5));
        let half_tex = vec2<f32>(0.5) / tex_dims;
        let uv_lo = bounds_min + half_tex;
        let uv_hi = bounds_max - half_tex;
        let aa_uv = clamp(aa_p / tex_dims, uv_lo, max(uv_lo, uv_hi));
        let center_uv = clamp((floor(p) + vec2<f32>(0.5)) / tex_dims, uv_lo, max(uv_lo, uv_hi));
        sample_uv = select(center_uv, aa_uv, max(fw.x, fw.y) < 0.85);
    } else {
        // Strictly clamp UV inside the DMI sub-frame with an epsilon inset (`0.01 / page_size`)
        // so boundary rasterization ULP drift NEVER samples an adjacent frame in the same sheet.
        let nearest_eps = vec2<f32>(select(4.8828125e-6, vp_atlas.aa_params.y, vp_atlas.aa_params.y > 0.0));
        let near_lo = bounds_min + nearest_eps;
        let near_hi = bounds_max - nearest_eps;
        sample_uv = clamp(in.uv, near_lo, max(near_lo, near_hi));
    }

    // Sample unconditionally first to satisfy WGSL uniform control-flow rules.
    var c = textureSample(mega_atlas_tex, mega_atlas_samp, sample_uv, i32(in.atlas_layer));

    if (in.clip_rect.z > in.clip_rect.x && in.clip_rect.w > in.clip_rect.y) {
        if (in.world_pos.x < in.clip_rect.x || in.world_pos.x > in.clip_rect.z ||
            in.world_pos.y < in.clip_rect.y || in.world_pos.y > in.clip_rect.w) {
            discard;
        }
    }

    if (in.cm_index > 0u) {
        let start = (in.cm_index & 0xfffffu) - 1u;
        // Each BYOND stage writes a clamped straight RGBA8 value.
        for (var k = 0u; k <= (in.cm_index >> 20u); k++) {
            let cm = color_matrices[start + k];
            let mat = mat4x4<f32>(cm.cm0, cm.cm1, cm.cm2, cm.cm3);
            let mapped = clamp(mat * c + cm.cm_offset, vec4<f32>(0.0), vec4<f32>(1.0));
            c = floor(mapped * 255.0 + 0.5) / 255.0;
        }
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
fn fs_clear_transparent(in: QuadOut) -> @location(0) vec4<f32> {
    let _uv = in.uv;
    return vec4<f32>(0.0);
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
@group(0) @binding(2) var<uniform> cm_u: ColorFilterUniform;

@fragment
fn fs_plane_color(in: QuadOut) -> @location(0) vec4<f32> {
    let raw = textureSample(cm_src_tex, cm_samp, in.uv);
    let c = select(unpremul(raw),raw,cm_u.params.y > 0.5);
    let mat = mat4x4<f32>(cm_u.cm0, cm_u.cm1, cm_u.cm2, cm_u.cm3);
    let mapped = clamp(mat * c + cm_u.cm_offset, vec4<f32>(0.0), vec4<f32>(1.0));
    if (cm_u.params.z > 0.5) {return mapped;}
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
    let c = select(unpremul(raw),raw,cf_u.params.y > 0.5);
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
    if (cf_u.params.z > 0.5) { return mapped; }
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

fn sample_shadow_alpha_linear(u: f32, v: f32, dv: f32) -> f32 {
    if (u < 0.0 || u > 1.0) {
        return 0.0;
    }
    if (dv > 0.0) {
        let a0 = textureSampleLevel(src_tex, post_samp, vec2<f32>(u, clamp(v - dv, 0.0, 1.0)), 0.0).a;
        let a1 = textureSampleLevel(src_tex, post_samp, vec2<f32>(u, clamp(v + dv, 0.0, 1.0)), 0.0).a;
        return 0.5 * (a0 + a1);
    }
    return textureSampleLevel(src_tex, post_samp, vec2<f32>(u, v), 0.0).a;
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
        // Circular alpha dilation prepass with early-exit once fully opaque.
        // Clamped to <= 6 px per pass (<= 113 taps vs 625+ taps) so full-plane dilation
        // can never exceed Windows' 2s GPU TDR timeout even on integrated/mid-range GPUs.
        let dilate_r = clamp(radius, 0, 6);
        let r2 = dilate_r * dilate_r;
        var a = load_alpha_clamped(src_tex, pos, dims);
        if (a >= 0.999) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        for (var dy: i32 = -dilate_r; dy <= dilate_r; dy = dy + 1) {
            for (var dx: i32 = -dilate_r; dx <= dilate_r; dx = dx + 1) {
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

    if (mode == 3) {
        // Half-res linear downsample + horizontal alpha Gaussian blur (`src_tex` full-res -> `half[0]`).
        // `post.p1.y = 1.0 / half_w`, `post.p1.z = vertical prefilter offset (0.25 / half_h when >2x downscale)`.
        let step_u = post.p1.y;
        let dv = post.p1.z;
        var sum = sample_shadow_alpha_linear(in.uv.x, in.uv.y, dv);
        var ratio = ratio_init;
        let step_ratio = ratio * ratio;
        var weight = 1.0;
        for (var i: i32 = 1; i <= radius; i = i + 1) {
            weight = weight * ratio;
            ratio = ratio * step_ratio;
            let du = step_u * f32(i);
            sum = sum + weight * (
                sample_shadow_alpha_linear(in.uv.x + du, in.uv.y, dv)
                + sample_shadow_alpha_linear(in.uv.x - du, in.uv.y, dv)
            );
        }
        return vec4<f32>(0.0, 0.0, 0.0, clamp(sum / total_weight, 0.0, 1.0));
    }

    if (mode == 4) {
        // Full-res bilinear shadow composite (`src_tex` = blurred half-res alpha, `aux_tex` = original full-res).
        let f_log = max(post.logical_size, vec2<f32>(1.0));
        let shadow_uv = in.uv - vec2<f32>(post.offset_xy.x / f_log.x, -post.offset_xy.y / f_log.y);
        let in_bounds = shadow_uv.x >= 0.0 && shadow_uv.x <= 1.0 && shadow_uv.y >= 0.0 && shadow_uv.y <= 1.0;
        let blurred = select(
            0.0,
            textureSampleLevel(src_tex, post_samp, clamp(shadow_uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).a,
            in_bounds,
        );
        let shadow_a = blurred * post.color.a;
        let shadow_premul = vec4<f32>(post.color.rgb * shadow_a, shadow_a);
        let shadow_only = post.p1.x > 0.5;
        if (shadow_only) {
            return shadow_premul;
        }
        let aux_dims = vec2<i32>(textureDimensions(aux_tex, 0));
        let dst_p = load_premul_clamped(aux_tex, pos, aux_dims);
        return vec4<f32>(
            dst_p.rgb + shadow_premul.rgb * (1.0 - dst_p.a),
            dst_p.a + shadow_premul.a * (1.0 - dst_p.a),
        );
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
            let s = round(unpremul(raw).rgb * 255.0);
            if (any(s > round(thresh * 255.0))) {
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

// A hardware sRGB view decodes each texel before filtering and edge detection.
fn present_load(p: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(src_tex, p, 0);
    if (post.p0.w > 0.5) { return vec4<f32>(srgb_to_linear(c.rgb), c.a); }
    return c;
}

fn present_sample(uv: vec2<f32>) -> vec4<f32> {
    if (post.p0.w < 0.5 || post.p1.y < 0.5) {
        let c = textureSampleLevel(src_tex, post_samp, uv, 0.);
        if (post.p0.w > 0.5) { return vec4<f32>(srgb_to_linear(c.rgb), c.a); }
        return c;
    }
    let dims = vec2<i32>(textureDimensions(src_tex));
    let p = clamp(uv * vec2<f32>(dims) - 0.5, vec2<f32>(0.), vec2<f32>(dims - 1));
    let lo = vec2<i32>(p);
    let hi = min(lo + 1, dims - 1);
    let f = fract(p);
    return mix(mix(present_load(lo), present_load(vec2<i32>(hi.x, lo.y)), f.x),
               mix(present_load(vec2<i32>(lo.x, hi.y)), present_load(hi), f.x), f.y);
}

fn upscale(in: QuadOut) -> vec4<f32> {
    let mode = i32(post.p0.z + 0.5);
    if (mode <= 0) {
        return present_sample(in.uv);
    }
    let idims = vec2<i32>(textureDimensions(src_tex, 0));
    let dims = max(vec2<f32>(idims), vec2<f32>(1.0));
    let scale = max(post.p0.xy, vec2<f32>(1.0));
    let p = in.uv * dims;
    let edge = floor(p + vec2<f32>(0.5));
    let coverage = clamp((p - edge) * scale, vec2<f32>(-0.5), vec2<f32>(0.5));
    let suv = (edge + coverage) / dims;
    let sharp = present_sample(suv);
    if (mode != 2 || min(scale.x, scale.y) <= 1.05) {
        return sharp;
    }

    // Pixel-art diagonal anti-aliasing: smoothly bevels supported 45-degree silhouettes
    // while keeping flat fills, 1px outlines, thin wires, and maptext strokes razor-sharp.
    let hi = max(idims - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let cell = clamp(vec2<i32>(floor(p)), vec2<i32>(0, 0), hi);
    let local = fract(p) - vec2<f32>(0.5, 0.5);
    let sx = select(-1, 1, local.x >= 0.0);
    let sy = select(-1, 1, local.y >= 0.0);

    let center = present_load(cell);
    let nx = present_load(clamp(cell + vec2<i32>(sx, 0), vec2<i32>(0, 0), hi));
    let ny = present_load(clamp(cell + vec2<i32>(0, sy), vec2<i32>(0, 0), hi));
    let diag = present_load(clamp(cell + vec2<i32>(sx, sy), vec2<i32>(0, 0), hi));
    let ox = present_load(clamp(cell + vec2<i32>(-sx, 0), vec2<i32>(0, 0), hi));
    let oy = present_load(clamp(cell + vec2<i32>(0, -sy), vec2<i32>(0, 0), hi));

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

@fragment
fn fs_present_stage(in: QuadOut) -> @location(0) vec4<f32> {
    var c = upscale(in);
    let strength = post.p1.x;
    if (post.p0.z > 2.5 || strength > 0.0) {
        let d = 1.0 / vec2<f32>(textureDimensions(src_tex));
        let dx = vec2<f32>(d.x,0.);
        let dy = vec2<f32>(0.,d.y);
        let n = present_sample(in.uv-dy);
        let s = present_sample(in.uv+dy);
        let e = present_sample(in.uv+dx);
        let w = present_sample(in.uv-dx);
        if (post.p0.z > 2.5) {
            // SMAA-lite: reject isolated strokes and blend across supported staircase edges.
            let edges = vec4<f32>(pixel_color_dist(c,n),pixel_color_dist(c,s),pixel_color_dist(c,w),pixel_color_dist(c,e));
            let a = smoothstep(vec4<f32>(0.05),vec4<f32>(0.25),edges);
            let one = a * (1.0 - a.yxwz);
            let corner = max(one.x,one.y) * max(one.z,one.w);
            c = mix(c, (n*one.x+s*one.y+w*one.z+e*one.w)/max(dot(one,vec4<f32>(1.)),0.001),0.32*corner);
        }
        // CAS with local headroom and a bounded negative cross kernel.
        let lo = min(c.rgb,min(min(n.rgb,s.rgb),min(w.rgb,e.rgb)));
        let hi = max(c.rgb,max(max(n.rgb,s.rgb),max(w.rgb,e.rgb)));
        let gain = sqrt(saturate(min(lo,1.0-hi)/max(hi,vec3<f32>(0.001))));
        let weight = -0.18 * strength * gain;
        c = vec4<f32>(clamp((c.rgb+weight*(n+s+e+w).rgb)/(1.0+4.0*weight),lo,hi),c.a);
    }
    return vec4<f32>(c.rgb, 1.0);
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
    var t_max = vec2<f32>(
        select(1e6, abs((next_edge.x - orig.x) * inv_d.x), abs(d.x) > 1e-5),
        select(1e6, abs((next_edge.y - orig.y) * inv_d.y), abs(d.y) > 1e-5),
    );
    var blocked = false;
    var t_cur = 0.0;
    var has_mov_hit = false;
    var mov_exit_t = 0.0;

    // Runtime-bounded DDA step cap (`W + H` strictly exceeds max grid crossings `(W-1)+(H-1)`)
    // so DX12 FXC SM 5.1 never attempts to unroll the 64-step ray marcher.
    let max_steps = min(64, max(fog_dims.x + fog_dims.y, 1));
    for (var s: i32 = 0; s < max_steps; s = s + 1) {
        if (cell.x == stop_cell.x && cell.y == stop_cell.y) {
            break;
        }
        if (cell.x < 0 || cell.y < 0 || cell.x >= fog_dims.x || cell.y >= fog_dims.y) {
            break;
        }
        if (s > 0) {
            let cell_tex = textureLoad(aux_tex, cell, 0);
            if (cell_tex.g > 0.5) {
                blocked = true;
                break;
            }
            if (!turf_only) {
                if (has_mov_hit && (t_cur - mov_exit_t) * ray_len >= 0.95) {
                    blocked = true;
                    break;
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
    var out_vis = 1.0;
    if (blocked) {
        out_vis = 0.0;
    } else if (has_mov_hit) {
        let dist_behind = max(0.0, (1.0 - mov_exit_t) * ray_len);
        out_vis = 1.0 - smoothstep(0.0, 0.95, dist_behind);
    }
    return out_vis;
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
    var p = clamp(eye_center + offset, box_min, box_max);
    let c = clamp(vec2<i32>(floor(p)), vec2<i32>(0), fog_dims - vec2<i32>(1));
    let cell_min = min(eye_center, vec2<f32>(eye_cell) + vec2<f32>(0.02, 0.02));
    let cell_max = max(eye_center, vec2<f32>(eye_cell) + vec2<f32>(0.98, 0.98));
    var block_x = false;
    var block_y = false;
    if (c.x != eye_cell.x) {
        let cx_val = textureLoad(aux_tex, vec2<i32>(c.x, eye_cell.y), 0);
        if (select(cx_val.r, cx_val.g, turf_only) > 0.5) {
            p.x = clamp(p.x, cell_min.x, cell_max.x);
            block_x = true;
        }
    }
    if (c.y != eye_cell.y) {
        let cy_val = textureLoad(aux_tex, vec2<i32>(eye_cell.x, c.y), 0);
        if (select(cy_val.r, cy_val.g, turf_only) > 0.5) {
            p.y = clamp(p.y, cell_min.y, cell_max.y);
            block_y = true;
        }
    }
    let c2 = clamp(vec2<i32>(floor(p)), vec2<i32>(0), fog_dims - vec2<i32>(1));
    if (c2.x != eye_cell.x || c2.y != eye_cell.y) {
        let c_val = textureLoad(aux_tex, c2, 0);
        if (select(c_val.r, c_val.g, turf_only) > 0.5) {
            p = select(eye_center, clamp(p, cell_min, cell_max), !block_x && !block_y);
        }
    }
    return p;
}

/// Exact CDF of C1 parabolic bell kernel W(u) = 0.75 * (1 - u^2) on u in [-1, +1].
fn fog_bell_cdf(u: f32) -> f32 {
    let t = clamp(0.5 * u + 0.5, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

/// Deterministic, noise-free, zero-array 1D transverse aperture quadrature with analytical-CDF binary edge refinement.
/// Unified single-call-site state machine (`trace_fog_ray` and `eye_aperture_origin` each appear ONCE)
/// so DX12 FXC SM 5.1 compiles `fs_fog_vis_mask` / `fs_fog_of_war` in milliseconds instead of exploding
/// into 100+ inlined copies of the 64-step DDA loop.
/// 3 rays in open/dark (~90% of screen), 9 rays on shadow edges — zero register spills and sub-8-bit smooth penumbras.
fn sample_soft_fog_vis(
    eye_center: vec2<f32>,
    eye_cell: vec2<i32>,
    dest: vec2<f32>,
    fog_dims: vec2<i32>,
    refine_steps: i32,
    turf_only: bool,
) -> f32 {
    let to_dest = dest - eye_center;
    let dist = length(to_dest);
    var result = 1.0;
    if (dist >= 1e-4) {
        let perp = vec2<f32>(-to_dest.y, to_dest.x) * (0.34 / dist);

        var v0 = 0.0;
        var v1 = 0.0;
        var v2 = 0.0;
        var v3 = 0.0;
        var v4 = 0.0;

        // Unified state machine (single syntactic `trace_fog_ray` call site, single exit):
        //   phase == 0: base probes step 0..4 (-0.96, 0.0, +0.96, -0.48, +0.48) with 3-ray & 5-ray early-outs
        //   phase == 1: adaptive binary edge refinement across the 4 spans [-1,-0.48], [-0.48,0], [0,0.48], [0.48,1]
        var phase: i32 = 0;
        var step: i32 = 0;
        var span_idx: i32 = 0;
        var span_step: i32 = -1;
        var a = 0.0;
        var b = 0.0;
        var va = 0.0;
        var vb = 0.0;
        var fa = 0.0;
        var fb = 0.0;
        var vis_sum = 0.0;

        // Runtime-bounded iteration cap (5 base probes + 4 span transitions + 4 * refine_steps + 1 exit)
        // guarded by a uniform term so FXC SM 5.1 emits a real hardware loop instead of unrolling.
        let max_iters = 10 + 4 * max(refine_steps, 0) + select(0, 1, post.p1.w < 0.0);
        for (var ray_iter: i32 = 0; ray_iter < max_iters; ray_iter = ray_iter + 1) {
            var sample_u = 0.0;
            var use_center_origin = false;

            if (phase == 0) {
                let u01 = select(-0.96, 0.0, step == 1);
                let u23 = select(0.96, -0.48, step == 3);
                sample_u = select(select(u01, u23, step >= 2), 0.48, step >= 4);
                use_center_origin = step == 1;
            } else {
                if (span_step < 0) {
                    if (span_idx >= 4) {
                        result = clamp(vis_sum, 0.0, 1.0);
                        break;
                    }
                    let s_lo = select(
                        vec4<f32>(-1.0, -0.48, v0, v1),
                        vec4<f32>(-0.48, 0.0, v1, v2),
                        span_idx == 1,
                    );
                    let s_hi = select(
                        vec4<f32>(0.0, 0.48, v2, v3),
                        vec4<f32>(0.48, 1.0, v3, v4),
                        span_idx >= 3,
                    );
                    let sp = select(s_lo, s_hi, span_idx >= 2);
                    a = sp.x;
                    b = sp.y;
                    va = sp.z;
                    vb = sp.w;
                    fa = fog_bell_cdf(a);
                    fb = fog_bell_cdf(b);
                    if (abs(va - vb) <= 0.03 || refine_steps <= 0) {
                        vis_sum = vis_sum + (fb - fa) * 0.5 * (va + vb);
                        span_idx = span_idx + 1;
                        continue;
                    }
                    span_step = 0;
                }
                sample_u = 0.5 * (a + b);
            }

            // Single syntactic `eye_aperture_origin` + `trace_fog_ray` call site for the entire FoW shader.
            var orig = eye_center;
            if (!use_center_origin) {
                orig = eye_aperture_origin(eye_center, eye_cell, fog_dims, perp * sample_u, turf_only);
            }
            let vr = trace_fog_ray(orig, dest, fog_dims, turf_only);

            if (phase == 0) {
                v0 = select(v0, vr, step == 0);
                v2 = select(v2, vr, step == 1);
                v4 = select(v4, vr, step == 2);
                v1 = select(v1, vr, step == 3);
                v3 = select(v3, vr, step == 4);
                if (step == 2) {
                    if (v0 >= 0.999 && v2 >= 0.999 && v4 >= 0.999) {
                        result = 1.0;
                        break;
                    }
                    if (v0 <= 0.001 && v2 <= 0.001 && v4 <= 0.001) {
                        result = 0.0;
                        break;
                    }
                } else if (step == 4) {
                    let max_dev = max(max(abs(v0 - v2), abs(v4 - v2)), max(abs(v1 - v2), abs(v3 - v2)));
                    if (max_dev <= 0.025) {
                        result = 0.06 * (v0 + v4) + 0.28 * (v1 + v3) + 0.32 * v2;
                        break;
                    }
                    phase = 1;
                    span_idx = 0;
                    span_step = -1;
                }
                step = step + 1;
            } else {
                let fm = fog_bell_cdf(sample_u);
                let go_left = abs(vr - va) <= abs(vb - vr);
                vis_sum = vis_sum + select(
                    (fb - fm) * 0.5 * (vr + vb),
                    (fm - fa) * 0.5 * (va + vr),
                    go_left,
                );
                a = select(a, sample_u, go_left);
                fa = select(fa, fm, go_left);
                va = select(va, vr, go_left);
                b = select(sample_u, b, go_left);
                fb = select(fm, fb, go_left);
                vb = select(vr, vb, go_left);
                span_step = span_step + 1;
                if (span_step >= refine_steps) {
                    vis_sum = vis_sum + (fb - fa) * 0.5 * (va + vb);
                    span_idx = span_idx + 1;
                    span_step = -1;
                }
            }
        }
    }
    return result;
}

fn eval_fog_soft_visibility(in_uv: vec2<f32>, open_refine: i32, wall_refine: i32) -> f32 {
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

    var raw_vis = 0.0;
    var point_count: i32 = 0;
    var pt0 = grid_pos;
    var pt1 = grid_pos;
    var pt2 = grid_pos;
    var refine_steps = open_refine;
    var turf_only = false;

    if (target_cell.x == eye_cell.x && target_cell.y == eye_cell.y) {
        raw_vis = 1.0;
    } else if (target_movable_opaque) {
        // Movable-opaque cells (smoke, closed airlocks, shutters): trace LOS against
        // solid turf walls only (`G > 0.5`) so spreading smoke cloud interiors are never
        // blackened by their own front tiles, while smoke behind solid walls stays hidden.
        point_count = 1;
        pt0 = grid_pos;
        refine_steps = open_refine;
        turf_only = true;
    } else if (target_turf_opaque) {
        refine_steps = wall_refine;
        turf_only = false;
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
        let has_clear_face = (open_x && nx_data.r <= 0.5) || (open_y && ny_data.r <= 0.5);
        var traced_grid_pos = false;
        if (open_x) {
            var cand_x = grid_pos;
            if (nx_data.r > 0.5) {
                traced_grid_pos = true;
            } else {
                let fx = f32(target_cell.x) + select(1.02, -0.02, sx < 0);
                let fy = clamp(grid_pos.y, f32(target_cell.y) + 0.05, f32(target_cell.y) + 0.95);
                cand_x = vec2<f32>(fx, fy);
            }
            pt0 = cand_x;
            point_count = 1;
        }
        if (open_y) {
            var add_y = true;
            var cand_y = grid_pos;
            if (ny_data.r > 0.5) {
                if (traced_grid_pos) {
                    add_y = false;
                }
            } else {
                let fx = clamp(grid_pos.x, f32(target_cell.x) + 0.05, f32(target_cell.x) + 0.95);
                let fy = f32(target_cell.y) + select(1.02, -0.02, sy < 0);
                cand_y = vec2<f32>(fx, fy);
            }
            if (add_y) {
                if (point_count == 0) {
                    pt0 = cand_y;
                } else {
                    pt1 = cand_y;
                }
                point_count = point_count + 1;
            }
        }
        if (!has_clear_face && sx != 0 && sy != 0) {
            let d_cell = target_cell + vec2<i32>(sx, sy);
            if (d_cell.x >= 0 && d_cell.x < fog_dims.x && d_cell.y >= 0 && d_cell.y < fog_dims.y) {
                let d_data = textureLoad(aux_tex, d_cell, 0);
                if (d_data.r <= 0.5 && d_data.g <= 0.5) {
                    let fx = f32(target_cell.x) + select(1.02, -0.02, sx < 0);
                    let fy = f32(target_cell.y) + select(1.02, -0.02, sy < 0);
                    let cand_d = vec2<f32>(fx, fy);
                    if (point_count == 0) {
                        pt0 = cand_d;
                    } else if (point_count == 1) {
                        pt1 = cand_d;
                    } else {
                        pt2 = cand_d;
                    }
                    point_count = point_count + 1;
                }
            }
        }
    } else {
        point_count = 1;
        pt0 = grid_pos;
        refine_steps = open_refine;
        turf_only = false;
    }

    // Single syntactic `sample_soft_fog_vis` call site; runtime `point_count` prevents FXC unrolling.
    for (var p: i32 = 0; p < point_count; p = p + 1) {
        if (raw_vis >= 0.999) {
            break;
        }
        let dest = select(select(pt0, pt1, p == 1), pt2, p == 2);
        let vis = sample_soft_fog_vis(
            eye_center,
            eye_cell,
            dest,
            fog_dims,
            refine_steps,
            turf_only,
        );
        raw_vis = max(raw_vis, vis);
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

/// Pass 2A: Compact tiered-res noise-free deterministic soft-ray visibility mask.
@fragment
fn fs_fog_vis_mask(in: QuadOut) -> @location(0) vec4<f32> {
    let soft_vis = eval_fog_soft_visibility(in.uv, 4, 3);
    return vec4<f32>(soft_vis, soft_vis, soft_vis, 1.0);
}

/// Pass 2B: Full-resolution fog composite reading bit-exact scene texels via `textureLoad` and
/// smoothstep-UV bilinearly upsampled visibility from `aux_tex` (`FogVis`) in <0.05 ms.
@fragment
fn fs_fog_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex, 0));
    let pos = clamp(vec2<i32>(floor(in.pos.xy)), vec2<i32>(0), max(dims - vec2<i32>(1), vec2<i32>(0)));
    let base = textureLoad(src_tex, pos, 0);
    let vis_dims = vec2<f32>(textureDimensions(aux_tex, 0));
    let vis_p = in.uv * vis_dims - 0.5;
    let vis_f = fract(vis_p);
    let vis_sf = vis_f * vis_f * (3.0 - 2.0 * vis_f);
    let vis_uv = (floor(vis_p) + vis_sf + 0.5) / vis_dims;
    let soft_vis = clamp(textureSample(aux_tex, post_samp, vis_uv).r, 0.0, 1.0);
    let fog_mode = i32(post.p1.x + 0.5);
    return shade_fog_pixel(base, soft_vis, fog_mode);
}

/// Single-pass DDA fog-of-war entry point (preserved for compatibility & shader verification).
@fragment
fn fs_fog_of_war(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(src_tex, post_samp, in.uv);
    let fog_mode = i32(post.p1.x + 0.5);
    let soft_vis = eval_fog_soft_visibility(in.uv, 4, 3);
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
    reproj: vec4<f32>,
}

@group(0) @binding(0) var<uniform> rc_ext_u: RadianceExtractUniform;
@group(0) @binding(1) var rc_ext_cpu: texture_2d<f32>;
@group(0) @binding(2) var rc_ext_world: texture_2d<f32>;
@group(0) @binding(3) var rc_ext_light: texture_2d<f32>;
@group(0) @binding(4) var rc_ext_emissive: texture_2d<f32>;
@group(0) @binding(5) var rc_ext_samp: sampler;
@group(0) @binding(7) var rc_history: texture_2d<f32>;
@group(0) @binding(6) var rc_ext_out: texture_storage_2d<rgba16float, write>;

fn rc_light_at(uv: vec2<f32>) -> vec3<f32> {
    let l = unpremul(textureSampleLevel(rc_ext_light, rc_ext_samp, uv, 0.0));
    return srgb_to_linear(l.rgb) * l.a;
}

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

        // Integrate mask and albedo at the same locations. Mask RGB is meaningless.
        var surface = vec3<f32>(0.0);
        var direct = vec3<f32>(0.0);
        for (var i = 0; i < 4; i++) {
            let sign_xy = vec2<f32>(select(-1., 1., (i & 1) != 0), select(-1., 1., i >= 2));
            let q = screen_uv + sign_xy * duv;
            let world = unpremul(textureSampleLevel(rc_ext_world, rc_ext_samp, q, 0.0));
            let lin = srgb_to_linear(world.rgb) * world.a * 0.25;
            surface += lin;
            if (rc_ext_u.has_emissive != 0u) {
                direct += lin * textureSampleLevel(rc_ext_emissive, rc_ext_samp, q, 0.0).a;
            }
        }
        var light = vec3<f32>(1.0);
        if (rc_ext_u.has_lighting != 0u) {
            light = rc_light_at(screen_uv);
            let dx = vec2<f32>(3.0 / fdims.x, 0.0);
            let dy = vec2<f32>(0.0, 3.0 / fdims.y);
            let avg = (rc_light_at(screen_uv + dx) + rc_light_at(screen_uv - dx)
                     + rc_light_at(screen_uv + dy) + rc_light_at(screen_uv - dy)) * 0.25;
            let peak = max(light.r, max(light.g, light.b));
            let chroma = peak - min(light.r, min(light.g, light.b));
            let colored = smoothstep(0.10, 0.35, chroma) * smoothstep(0.45, 1.0, peak);
            let contrast = max(light - avg - 0.08, vec3<f32>(0.0));
            direct += max(contrast, light * colored * 0.7);
        }
        let bleed = (surface - min(surface.r, min(surface.g, surface.b))) * light * 0.06;
        // Resolved C0 holds the previous frame's angularly averaged irradiance until C0 resolves below.
        let prev_uv = world_uv + rc_ext_u.reproj.xy;
        if (rc_ext_u.reproj.z > 0. && occ <= 0.35 && all(prev_uv>=vec2<f32>(0.)) && all(prev_uv<vec2<f32>(1.))) {
            let n = i32(textureDimensions(rc_history).x);
            let pos = clamp(vec2<i32>(prev_uv*f32(n)), vec2<i32>(0), vec2<i32>(n - 1));
            let irradiance = textureLoad(rc_history, pos, 0).rgb;
            emit += saturate(irradiance) * surface * 0.40;
        }
        emit += (direct + bleed) * rc_ext_u.bounce_strength;
    }
    emit = saturate(emit) * (1.0 - smoothstep(0.4, 0.9, occ));
    textureStore(rc_ext_out, cell_i, vec4<f32>(emit, occ));
}

// JFA ping-pong. The first jump seeds directly from occupancy. Subsequent
// jumps propagate exact integer site coordinates, never rounded distances.
@group(0) @binding(0) var rc_sdf_scene_tex: texture_2d<f32>;
@group(0) @binding(1) var rc_sdf_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> jump: u32;

@compute @workgroup_size(8,8)
fn cs_build_sdf(@builtin(global_invocation_id) gid:vec3<u32>){
    let n=i32(textureDimensions(rc_sdf_scene_tex).x);
    let p=vec2<i32>(gid.xy);
    var best=vec2<f32>(-1.);
    var d2=1e8;
    for(var j=-1;j<=1;j++){
        for(var i=-1;i<=1;i++){
            let q=p+vec2<i32>(i,j)*i32(jump);
            if(any(q<vec2<i32>(0))||any(q>=vec2<i32>(n))){continue;}
            let v=textureLoad(rc_sdf_scene_tex,q,0);
            if(v.a<=0.35){continue;}
            let site=select(v.gb,vec2<f32>(q),i32(jump)*2==n);
            let r=site-vec2<f32>(p);
            if(dot(r,r)<d2){best=site;d2=dot(r,r);}
        }
    }
    textureStore(rc_sdf_out,p,vec4<f32>(min(2.,sqrt(d2)/f32(n)),best,select(0.,1.,best.x>=0.)));
}

struct Bulb { geometry:vec4<f32>, color:vec4<f32>, beam:vec4<f32> }
struct Sources { info:vec4<f32>, lights:array<Bulb,64> }
@group(0) @binding(0) var<uniform> sources:Sources;
@group(0) @binding(1) var peaks_light:texture_2d<f32>;
@group(0) @binding(2) var peaks_mask:texture_2d<f32>;
@group(0) @binding(3) var peaks_sampler:sampler;
@group(0) @binding(4) var<storage,read_write> peaks:array<Bulb,64>;

fn peak_luma(uv:vec2<f32>)->f32{
    return dot(textureSampleLevel(peaks_light,peaks_sampler,uv,0.).rgb,vec3<f32>(0.2126,0.7152,0.0722));
}
// One work item per region. Average positive residuals and masked
// emissive samples to keep legacy light positions stable under scrolling.
@compute @workgroup_size(8,8)
fn cs_light_peaks(@builtin(global_invocation_id) gid:vec3<u32>){
    var center=vec2<f32>(0.);
    var weight=0.;
    // Runtime-bounded iteration count prevents DX12 FXC SM 5.1 from statically unrolling 64 iterations.
    let peak_iters=select(64,0,sources.info.x<-1.0);
    for(var i=0;i<peak_iters;i++){
        let uv=(vec2<f32>(gid.xy)*8.+vec2<f32>(f32(i%8),f32(i/8))+0.5)/64.;
        let q=vec2<f32>(uv.x,1.-uv.y);
        let dx=vec2<f32>(48./sources.info.x,0.);
        let dy=vec2<f32>(0.,48./sources.info.y);
        let wide=(peak_luma(q+dx)+peak_luma(q-dx)+peak_luma(q+dy)+peak_luma(q-dy))*0.25;
        let w=max(peak_luma(q)-wide-0.12,0.)+textureSampleLevel(peaks_mask,peaks_sampler,q,0.).a;
        center+=w*uv;
        weight+=w;
    }
    let xy=center/max(weight,0.001)*sources.info.xy;
    peaks[gid.y*8u+gid.x]=Bulb(vec4<f32>(xy,select(0.,192.,weight>0.65),7.),vec4<f32>(saturate(weight*0.25)),vec4<f32>(0.));
}

@group(0) @binding(1) var shadow_field:texture_2d<f32>;
@group(0) @binding(2) var<storage,read> legacy_lights:array<Bulb,64>;
@group(0) @binding(3) var shadows:texture_storage_2d<rgba16float,write>;

fn distance_px(p:vec2<i32>)->f32{
    return textureLoad(shadow_field,clamp(p,vec2<i32>(0),vec2<i32>(255)),0).r*256.;
}
fn trace_bulb(p:vec2<i32>,end:vec2<f32>,bulb_r:f32)->f32{
    let start=vec2<f32>(p)+0.5;
    let delta=end-start;
    let len=length(delta);
    if(len<1.){return 1.;}
    let dir=delta/len;
    var t=0.5;
    if(distance_px(p)==0.){
        let dx=vec2<i32>(1,0);
        let dy=vec2<i32>(0,1);
        let normal=vec2<f32>(distance_px(p+dx)-distance_px(p-dx),distance_px(p+dy)-distance_px(p-dy));
        if(dot(normal,dir)<=0.){return 0.;}
        t=1.5;
    }
    var vis=1.;
    // Runtime-bounded step cap (`t` advances >=0.65/step) prevents DX12 FXC SM 5.1 unroll explosions.
    let max_bulb_steps=min(64,max(i32(ceil(len*2.0)),1));
    for(var i=0;i<max_bulb_steps;i++){
        if(t>=len-0.5){break;}
        let pos=start+t*dir;
        if(any(pos<vec2<f32>(0.))||any(pos>=vec2<f32>(256.))){break;}
        let d=distance_px(vec2<i32>(pos));
        if(d<0.5){return 0.;}
        vis=min(vis,saturate(len*max(0.,d-0.65)/(t*max(0.1,bulb_r))));
        t+=max(0.65,d-1.25);
    }
    return vis;
}
@compute @workgroup_size(8,8)
fn cs_raytraced_shadows(@builtin(global_invocation_id) gid:vec3<u32>){
    let size=sources.info.xy;
    let px=(vec2<f32>(gid.xy)+0.5)*size/256.;
    var beam_rgb=vec3<f32>(0.);
    // Purely additive raytraced volumetric beams: SS13's lighting plane already
    // owns room-level darkness and wall occlusion, so never carve subtractive black
    // circles around wall-mounted APCs, directional lamps, or neighbor-room lights.
    for(var i=0;i<i32(sources.info.z);i++){
        var light=sources.lights[i];
        if(sources.info.w>0.){light=legacy_lights[i];}
        if(light.beam.w<=0.){continue;}
        let light_cell=vec2<i32>(light.geometry.xy*256./size);
        if(distance_px(light_cell)<0.5){continue;}
        let v=px-light.geometry.xy;
        let r=light.geometry.z;
        if(r<=0. || dot(v,v)>=r*r){continue;}
        let cone=select(1.,smoothstep(light.beam.z,mix(light.beam.z,1.0,0.45),dot(normalize(v),light.beam.xy)),length(v)>0.1);
        if(cone<=0.){continue;}
        let radial=pow(1.-length(v)/r,2.);
        let ray_vis=trace_bulb(vec2<i32>(gid.xy),light.geometry.xy*256./size,light.geometry.w*256./min(size.x,size.y));
        beam_rgb+=light.color.rgb*(cone*radial*ray_vis*0.18);
    }
    // Largest binary16 below 0.35. Keep visibility neutral (1.0) so authored lighting & APCs stay intact.
    textureStore(shadows,vec2<i32>(gid.xy),vec4<f32>(1.,min(beam_rgb,vec3<f32>(0.349853515625))));
}

fn gate(tex:texture_2d<f32>,a:vec2<f32>,b:vec2<f32>)->f32{
    let dim=vec2<f32>(textureDimensions(tex));
    if(textureLoad(tex,vec2<i32>(b*dim),0).a>0.35 ||
       textureLoad(tex,vec2<i32>((a+b)*0.5*dim),0).a>0.35){return 0.;}
    return 1.;
}
fn gated_weights(tex:texture_2d<f32>,uv:vec2<f32>,n:f32,p0:vec2<i32>,p1:vec2<i32>,f:vec2<f32>)->vec4<f32>{
    let lo=(vec2<f32>(p0)+0.5)/n;
    let hi=(vec2<f32>(p1)+0.5)/n;
    let w=vec4<f32>((1.-f.x)*(1.-f.y),f.x*(1.-f.y),(1.-f.x)*f.y,f.x*f.y)
        *vec4<f32>(gate(tex,uv,lo),gate(tex,uv,vec2<f32>(hi.x,lo.y)),gate(tex,uv,vec2<f32>(lo.x,hi.y)),gate(tex,uv,hi));
    return w/max(dot(w,vec4<f32>(1.)),0.00001);
}

struct RadianceCascadeUniform {
    cascade_index: u32,
    cascade_count: u32,
    atlas_size: u32,
    scene_size: u32,
    t_start: f32,
    t_end: f32,
    tile_uv: vec2<f32>,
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
    // ang_dim = 4 << c, probe_dim = atlas_sz / ang_dim
    let c = rc_u.cascade_index;
    let ang_dim = 4u << c;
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
    // Distances are in tiles. Correct for non-square viewports.
    let ray_uv = ray_dir * rc_u.tile_uv;
    let uv_per_tile = length(ray_uv);
    let cells_per_tile = scene_sz_f * uv_per_tile;
    var radiance = vec3<f32>(0.0);
    var transmittance = 1.0;
    var wall_vis = 1.0;
    var t = rc_u.t_start;
    // Runtime-bounded step cap prevents DX12 FXC SM 5.1 from statically unrolling 96 ray-march steps.
    let max_rc_steps = select(96, 0, rc_u.scene_size == 0u);
    for (var step = 0; step < max_rc_steps; step++) {
        if (t >= rc_u.t_end || transmittance <= 0.001) { break; }
        let uv = probe_uv + ray_uv * t;
        if (any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) {
            transmittance = 0.0;
            break;
        }
        let texel = clamp(vec2<i32>(uv * scene_sz_f), vec2<i32>(0), scene_max);
        let cell = textureLoad(rc_scene_tex, texel, 0);
        let sdf = textureLoad(rc_sdf_tex, texel, 0).r;
        // Bound empty-space steps so small lights are still sampled.
        let step_cells = clamp(sdf * scene_sz_f - 1.0, 0.75, select(2.0, 1.0, c == 0u));
        let adv = min(step_cells / cells_per_tile, rc_u.t_end - t);
        let wall = select(0.,1.,cell.a>0.35);
        if (wall > 0.0) {
            if (c == 0u) {
                wall_vis *= 1.0 - wall * (1.0 - smoothstep(0.0, 1.35, t));
            }
            transmittance *= 1.0 - wall;
        }
        let emissive = cell.rgb;
        let density = max(emissive.r, max(emissive.g, emissive.b));
        let seg_alpha = 1.0 - exp(-density * adv * 4.0);
        let attenuation = 1.0 / (1.0 + t * 0.28 + t * t * 0.06);
        radiance += transmittance * emissive * seg_alpha * attenuation;
        transmittance *= 1.0 - seg_alpha;
        t += adv;
    }

    // Top-down bilinear cascade merge with cascade `c + 1` (4 child angular rays per parent ray).
    if (c + 1u < rc_u.cascade_count && transmittance > 0.005) {
        let up_ang_dim = ang_dim * 2u;
        let up_probe_dim = max(probe_dim / 2u, 1u);
        let up_max = vec2<i32>(i32(up_probe_dim) - 1, i32(up_probe_dim) - 1);

        let up_pos = probe_uv * f32(up_probe_dim) - vec2<f32>(0.5, 0.5);
        let p0 = clamp(vec2<i32>(floor(up_pos)), vec2<i32>(0), up_max);
        let p1 = clamp(vec2<i32>(floor(up_pos)) + 1, vec2<i32>(0), up_max);
        let frac = clamp(up_pos - floor(up_pos), vec2<f32>(0.0), vec2<f32>(1.0));

        let weights=gated_weights(rc_scene_tex,probe_uv,f32(up_probe_dim),p0,p1,frac);
        var far_accum = vec4<f32>(0.0);
        for (var sub: u32 = 0u; sub < 4u; sub = sub + 1u) {
            let child_ray = ray_idx * 4u + sub;
            let child_tile = vec2<i32>(i32(child_ray % up_ang_dim), i32(child_ray / up_ang_dim));
            let origin = child_tile * i32(up_probe_dim);

            let s00 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p0.x, p0.y), 0);
            let s10 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p1.x, p0.y), 0);
            let s01 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p0.x, p1.y), 0);
            let s11 = textureLoad(rc_prev_cascade, origin + vec2<i32>(p1.x, p1.y), 0);

            far_accum += (weights.x*s00+weights.y*s10+weights.z*s01+weights.w*s11)*0.25;
        }

        radiance = radiance + transmittance * far_accum.rgb;
        transmittance = transmittance * far_accum.a;
    }

    textureStore(rc_out_cascade, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(radiance, select(transmittance, wall_vis, c == 0u)));
}

// Collapse Cascade 0's 4x4 angular direction tiles into one 128x128 irradiance+AO probe map
// once per frame (262K loads total), reducing `fs_radiance_composite` from 64+ loads/px to 4!
@group(0) @binding(0) var rc_resolve_c0: texture_2d<f32>;
@group(0) @binding(1) var rc_resolve_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_resolve_cascade0(@builtin(global_invocation_id) gid: vec3<u32>) {
    let probe_dim = i32(textureDimensions(rc_resolve_out).x);
    let p = vec2<i32>(gid.xy);
    if (p.x >= probe_dim || p.y >= probe_dim) {
        return;
    }
    var accum = vec4<f32>(0.0);
    for (var dy: i32 = 0; dy < 4; dy = dy + 1) {
        for (var dx: i32 = 0; dx < 4; dx = dx + 1) {
            accum += textureLoad(rc_resolve_c0, vec2<i32>(dx * probe_dim + p.x, dy * probe_dim + p.y), 0);
        }
    }
    textureStore(rc_resolve_out, p, accum * (1.0 / 16.0));
}

struct RadianceCompositeUniform {
    logical_size: vec2<f32>,
    atlas_size: f32,
    gi_intensity: f32,
    ambient_floor: f32,
    dust_density: f32,
    camera_px: vec2<f32>,
    time_s: f32,
    beams: u32,
    gi_uv_offset: vec2<f32>,
}

@group(0) @binding(0) var rc_comp_scene: texture_2d<f32>;
@group(0) @binding(1) var rc_comp_c0: texture_2d<f32>;
@group(0) @binding(2) var rc_comp_samp: sampler;
@group(0) @binding(3) var<uniform> rc_comp_u: RadianceCompositeUniform;

@group(0) @binding(4) var rc_occupancy:texture_2d<f32>;
@group(0) @binding(5) var shadow_tex:texture_2d<f32>;
@group(0) @binding(6) var emissive_tex:texture_2d<f32>;

fn sample_cascade0_gi_ao(world_uv: vec2<f32>) -> vec4<f32> {
    let probe_dim = max(i32(textureDimensions(rc_comp_c0).x), 1);
    let p_max = vec2<i32>(probe_dim - 1, probe_dim - 1);
    let pos = world_uv * f32(probe_dim) - vec2<f32>(0.5, 0.5);
    let p0 = clamp(vec2<i32>(floor(pos)), vec2<i32>(0), p_max);
    let p1 = clamp(vec2<i32>(floor(pos)) + 1, vec2<i32>(0), p_max);
    let frac = clamp(pos - floor(pos), vec2<f32>(0.0), vec2<f32>(1.0));

    let weights = gated_weights(rc_occupancy, world_uv, f32(probe_dim), p0, p1, frac);
    let s00 = textureLoad(rc_comp_c0, vec2<i32>(p0.x, p0.y), 0);
    let s10 = textureLoad(rc_comp_c0, vec2<i32>(p1.x, p0.y), 0);
    let s01 = textureLoad(rc_comp_c0, vec2<i32>(p0.x, p1.y), 0);
    let s11 = textureLoad(rc_comp_c0, vec2<i32>(p1.x, p1.y), 0);
    return weights.x * s00 + weights.y * s10 + weights.z * s01 + weights.w * s11;
}

// One drifting, softly edged mote per world-space cell.
fn dust_octave(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let h = fract(vec3<f32>(cell.xyx) * vec3<f32>(0.1031,0.1030,0.0973));
    let q = h + dot(h,h.yzx + 33.33);
    let center = 0.16 + 0.68 * fract((q.xx+q.yz)*q.zy);
    let d = fract(p) - center;
    return 1. - smoothstep(0.001,0.024,dot(d,d));
}

@fragment
fn fs_radiance_composite(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSample(rc_comp_scene, rc_comp_samp, in.uv);
    let straight = unpremul(base);
    let base_lin = srgb_to_linear(straight.rgb);
    let uv = vec2<f32>(in.uv.x, 1.0 - in.uv.y);
    let gi_uv = clamp(uv + rc_comp_u.gi_uv_offset, vec2<f32>(0.0), vec2<f32>(1.0));
    let gi_ao = sample_cascade0_gi_ao(gi_uv);
    let intensity = clamp(rc_comp_u.gi_intensity, 0., 1.5);
    let ao_strength = saturate(intensity);
    let local_ao = mix(1.0, mix(0.84, 1.0, smoothstep(0.15, 0.85, gi_ao.a)), ao_strength);
    let headroom = saturate(vec3<f32>(1.0) - base_lin);
    let bounce = base_lin * max(gi_ao.rgb, vec3<f32>(0.)) * intensity * (0.25 + 0.75 * headroom);
    let emissive_alpha=textureSampleLevel(emissive_tex,rc_comp_samp,in.uv,0.).a;
    let ao=mix(local_ao,1.,emissive_alpha);
    var lit=base_lin*ao+min(bounce,headroom)*(1.-emissive_alpha);
    if (rc_comp_u.beams != 0u) {
        // Nearest load prevents penumbra filtering from leaking into a blocked cell.
        let sdims = textureDimensions(shadow_tex);
        let cell = clamp(vec2<i32>(gi_uv * vec2<f32>(sdims)), vec2<i32>(0), max(vec2<i32>(sdims) - vec2<i32>(1), vec2<i32>(0)));
        let beam_rgb = textureLoad(shadow_tex,cell,0).gba;
        if (any(beam_rgb > vec3<f32>(0.))) {
            let world = rc_comp_u.camera_px + (uv - 0.5) * rc_comp_u.logical_size;
            let t = rc_comp_u.time_s;
            let dust = saturate(dust_octave((world - t*vec2<f32>(2.1,1.2))/12.)
                + 0.65*dust_octave((world - t*vec2<f32>(-1.3,0.8))/6.));
            let volumetric = beam_rgb * (0.28 + 0.72 * dust * rc_comp_u.dust_density);
            lit += min(volumetric*headroom, saturate(1.-lit));
        }
    }
    return vec4<f32>(linear_to_srgb(lit) * base.a, base.a);
}

// Tap only within the same open region. A diagonal may not cut a wall corner.
fn wall_at(uv: vec2<f32>) -> bool {
    let xy = (vec2<f32>(uv.x,1.0-uv.y)*post.logical_size+post.offset_xy)/32.0;
    let hi = vec2<i32>(textureDimensions(aux_tex))-1;
    return textureLoad(aux_tex,clamp(vec2<i32>(floor(xy)),vec2<i32>(0),hi),0).g > 0.5;
}

@fragment
fn fs_smooth_light(in: QuadOut) -> @location(0) vec4<f32> {
    // Round the radius once in physical pixels. A fractional bilinear tap
    // would otherwise include a wall texel even when its center is open.
    let dims = vec2<f32>(textureDimensions(src_tex));
    let radius = max(round(5. * dims / post.logical_size), vec2<f32>(1.)) / dims;
    let c = textureSampleLevel(src_tex,post_samp,in.uv,0.);
    let check_walls = post.p0.x > 0.5;
    if (check_walls && wall_at(in.uv)) { return c; }
    let wall_l = check_walls && wall_at(in.uv - vec2<f32>(radius.x, 0.0));
    let wall_r = check_walls && wall_at(in.uv + vec2<f32>(radius.x, 0.0));
    let wall_d = check_walls && wall_at(in.uv - vec2<f32>(0.0, radius.y));
    let wall_u = check_walls && wall_at(in.uv + vec2<f32>(0.0, radius.y));
    var total = c * 4.;
    var weight = 4.;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            if (x == 0 && y == 0) {continue;}
            let q = in.uv + vec2<f32>(f32(x),f32(y))*radius;
            if (check_walls) {
                if (x == 0) {
                    if (select(wall_d, wall_u, y > 0)) { continue; }
                } else if (y == 0) {
                    if (select(wall_l, wall_r, x > 0)) { continue; }
                } else {
                    if (select(wall_l, wall_r, x > 0) || select(wall_d, wall_u, y > 0) || wall_at(q)) {
                        continue;
                    }
                }
            }
            let tap = textureSampleLevel(src_tex,post_samp,q,0.);
            let delta = tap - c;
            let w = select(1.,2.,x*y==0)/(1.+12.*dot(delta,delta));
            total += w*tap;
            weight += w;
        }
    }
    return total / weight;
}

fn emission_at(uv: vec2<f32>) -> vec3<f32> {
    let world = unpremul(textureSampleLevel(src_tex,post_samp,uv,0.));
    let c = srgb_to_linear(world.rgb);
    let peak = max(c.r,max(c.g,c.b));
    let chroma = peak-min(c.r,min(c.g,c.b));
    let mask = textureSampleLevel(aux_tex,post_samp,uv,0.).a*post.p0.y;
    return c*world.a*max(mask,smoothstep(0.92,1.,peak)*smoothstep(0.1,0.35,chroma));
}

// Dual Kawase downsample and eight-tap upsample operate on linear emission alone.
@fragment
fn fs_down_emission(in: QuadOut) -> @location(0) vec4<f32> {
    let d = 0.75/vec2<f32>(textureDimensions(src_tex));
    let v = vec2<f32>(d.x,-d.y);
    let p = in.uv;
    return vec4<f32>((4.*emission_at(p)+emission_at(p+d)+emission_at(p-d)+emission_at(p+v)+emission_at(p-v))/8.,1.);
}

@fragment
fn fs_up_resolve(in: QuadOut) -> @location(0) vec4<f32> {
    let base = textureSampleLevel(src_tex,post_samp,in.uv,0.);
    var c = srgb_to_linear(unpremul(base).rgb);
    if (post.p0.x > 0.) {
        let d = 1./vec2<f32>(textureDimensions(aux_tex));
        var glow = vec3<f32>(0.);
        for(var i=0; i<4; i++) {
            let sign_xy = vec2<f32>(select(-1.,1.,(i&1)!=0),select(-1.,1.,i>=2));
            let axis = select(vec2<f32>(sign_xy.x,0.),vec2<f32>(0.,sign_xy.x),i>=2);
            glow += 2.*textureSampleLevel(aux_tex,post_samp,in.uv+d*sign_xy,0.).rgb;
            glow += textureSampleLevel(aux_tex,post_samp,in.uv+2.*d*axis,0.).rgb;
        }
        // A bounce needs a reflecting surface. Keep black channels black even
        // at the edge of a bright mask and retain headroom for the shoulder.
        c += c * (1. - c) * glow * (post.p0.x / 12.);
    }
    if (post.p0.z > 0.5) {
        let over = max(c-0.85,vec3<f32>(0.));
        c = min(c,vec3<f32>(0.85)) + over / (1. + over/0.15);
    }
    return vec4<f32>(linear_to_srgb(saturate(c))*base.a,base.a);
}
