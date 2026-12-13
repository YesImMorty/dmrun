use crate::protocol::{App, DecodedView, WireColor};
use crate::scene::color::parse_hex_color;
use crate::scene::{CameraFollow, PLANE_MASTER, TILE_LOGICAL};
use bytemuck::{Pod, Zeroable};

/// Resolution of the scene emissive + opacity grid (`128 × 128`).
pub const RC_SCENE_SIZE: u32 = 128;
/// Resolution of the multi-level Radiance Cascades atlas (`256 × 256`).
/// - Cascade 0: 128×128 probes × 4 rays (2×2 angular)
/// - Cascade 1: 64×64 probes × 16 rays (4×4 angular)
/// - Cascade 2: 32×32 probes × 64 rays (8×8 angular)
/// - Cascade 3: 16×16 probes × 256 rays (16×16 angular)
pub const RC_CASCADE_ATLAS_SIZE: u32 = 256;
/// Number of hierarchical spatial-angular cascades merged top-down (`3 -> 2 -> 1 -> 0`).
pub const RC_CASCADE_LEVELS: u32 = 4;

/// 2D point/area light injected into the Radiance Cascades emissive grid.
#[derive(Debug, Clone, Copy)]
pub struct PointLight2D {
    /// Normalized viewport position `[0..1, 0..1]` (`+Y` up).
    pub uv: [f32; 2],
    /// Normalized light radius (`0.01..0.15`).
    pub radius_uv: f32,
    /// Linear HDR RGB emission color.
    pub color: [f32; 3],
    /// Emission intensity multiplier.
    pub intensity: f32,
}

/// 2D opaque wall/bulkhead rectangle in normalized viewport space `[0..1, 0..1]` (`+Y` up).
#[derive(Debug, Clone, Copy)]
pub struct OccluderRect2D {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// CPU-prepared scene emissive + opacity grid ready for GPU upload (`RC_SCENE_SIZE × RC_SCENE_SIZE`).
#[derive(Debug, Clone)]
pub struct RadianceSceneGrid {
    pub width: u32,
    pub height: u32,
    /// RGBA8 unorm texels (`RGB` = emissive light scaled by 0.5 HDR encoding, `A` = 255 for opaque wall).
    pub rgba: Vec<u8>,
    pub light_count: usize,
    pub occluder_cells: usize,
}

/// Uniform buffer for `cs_radiance_cascade` (one slot per cascade level so all 4 levels
/// can be encoded inside a single `CommandEncoder` without overwriting uniforms!).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct RadianceCascadeUniform {
    pub cascade_index: u32,
    pub cascade_count: u32,
    pub atlas_size: u32,
    pub scene_size: u32,
    pub t_start: f32,
    pub t_end: f32,
    pub base_interval: f32,
    pub gi_boost: f32,
}

/// Uniform buffer for `cs_extract_rc_scene` (GPU world/lighting/emissive radiance extraction).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct RadianceExtractUniform {
    pub has_lighting: u32,
    pub has_emissive: u32,
    pub use_scene_bounce: u32,
    pub bounce_strength: f32,
}

/// Uniform buffer for `fs_radiance_composite`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct RadianceCompositeUniform {
    pub logical_size: [f32; 2],
    pub atlas_size: f32,
    pub gi_intensity: f32,
    pub ambient_floor: f32,
    pub exposure: f32,
    pub _pad: [f32; 2],
}

/// Build the `128 × 128` scene emissive & opacity grid directly from a live `DecodedView`
/// plus optional explicit lights and occluders.
pub fn build_radiance_scene_grid(
    view: Option<&DecodedView>,
    camera: &CameraFollow,
    extra_lights: &[PointLight2D],
    extra_occluders: &[OccluderRect2D],
    now_ms: f64,
) -> RadianceSceneGrid {
    let w = RC_SCENE_SIZE as usize;
    let h = RC_SCENE_SIZE as usize;
    let mut accum = vec![[0.0f32; 4]; w * h];
    let mut light_count = 0usize;

    // 1. Extract walls and (for bare worlds without authored lighting planes) emissive fixtures.
    if let Some(v) = view {
        let cols = (2 * v.rx + 1).max(1) as f32;
        let rows = (2 * v.ry + 1).max(1) as f32;
        let logical = camera.logical_view_size();
        let lw = logical.x.get().max(1.0);
        let lh = logical.y.get().max(1.0);
        let cam = camera.camera_offset(now_ms);
        let tile = TILE_LOGICAL.get();

        // Detect whether this world has an authored SS13 lighting / emissive plane pipeline
        // (tg, NovaSector, Goonstation). When true, real GPU lighting & emissive planes supply
        // physically grounded bounce light via `cs_extract_rc_scene`, so we NEVER inject fake
        // name-heuristic neon bulbs or a tile-snapped fake player lantern!
        let has_authored_lighting = v.screen.iter().any(|scr| {
            let is_pm = (scr.app.f.unwrap_or(0) & PLANE_MASTER) != 0;
            if !is_pm {
                return false;
            }
            if scr.app.b == Some(4) {
                return true;
            }
            scr.app.rt.as_deref().is_some_and(|rt| {
                contains_ascii_ci(rt, "lighting")
                    || contains_ascii_ci(rt, "emissive")
                    || contains_ascii_ci(rt, "Game rendering plate")
            })
        }) || v.atoms.iter().any(|atom| {
            let icon_str = atom.app.i.as_deref().unwrap_or("");
            contains_ascii_ci(icon_str, "lighting_overlay")
                || contains_ascii_ci(icon_str, "lighting_object")
        });

        // 1a. Sub-pixel smooth opaque walls from BYOND `sight_turf_opaque` bitmask
        //     (falling back to legacy `sight_opaque` so smoke plumes don't block GI like walls).
        let cols_u = cols as usize;
        let rows_u = rows as usize;
        let total = cols_u * rows_u;
        let expected_hex = total.div_ceil(4);
        let turf_opaque = v
            .sight_turf_opaque
            .as_deref()
            .filter(|h| h.len() == expected_hex)
            .or(v.sight_opaque.as_deref());
        if let Some(opaque) = turf_opaque {
            if opaque.len() == expected_hex {
                let bytes = opaque.as_bytes();
                for i in 0..total {
                    let nib = hex_nibble(bytes[i >> 2]);
                    if (nib & (1u8 << (i & 3))) != 0 {
                        let gx = (i % cols_u) as f32;
                        let gy = (i / cols_u) as f32;
                        let x0 = (gx * tile - cam.x.get()) / lw;
                        let y0 = (gy * tile - cam.y.get()) / lh;
                        let x1 = ((gx + 1.0) * tile - cam.x.get()) / lw;
                        let y1 = ((gy + 1.0) * tile - cam.y.get()) / lh;
                        paint_occluder_rect(&mut accum, w, h, x0, y0, x1, y1);
                    }
                }
            }
        }

        // 1b. Scan visible atoms for solid walls & real particle emitters (plus heuristic fixtures
        //     ONLY on bare worlds without an authored lighting pipeline).
        let mut live_lights_found = 0usize;
        for atom in &v.atoms {
            let [gx, gy] = camera.atom_offset(atom.id, now_ms);
            let px = ((atom.x - (camera.cx - camera.rx)) as f32) * tile + gx - cam.x.get();
            let py = ((atom.y - (camera.cy - camera.ry)) as f32) * tile + gy - cam.y.get();
            let u0 = px / lw;
            let v0 = py / lh;
            let u1 = (px + tile) / lw;
            let v1 = (py + tile) / lh;
            let uc = (u0 + u1) * 0.5;
            let vc = (v0 + v1) * 0.5;

            let is_wall_atom = (atom.rank == 0 || atom.app.p == Some(-105))
                && (contains_ascii_ci(&atom.name, "wall")
                    || contains_ascii_ci(&atom.name, "bulkhead")
                    || atom.name.contains('墙')
                    || atom
                        .app
                        .i
                        .as_deref()
                        .is_some_and(|i| contains_ascii_ci(i, "wall")));
            if is_wall_atom {
                paint_occluder_rect(&mut accum, w, h, u0, v0, u1, v1);
                continue;
            }

            if atom.app.particles.is_some() {
                paint_point_light(
                    &mut accum,
                    w,
                    h,
                    &mut light_count,
                    PointLight2D {
                        uv: [uc, vc],
                        radius_uv: 0.026,
                        color: [1.0, 0.72, 0.35],
                        intensity: if has_authored_lighting { 0.75 } else { 1.35 },
                    },
                );
                live_lights_found += 1;
                continue;
            }

            // On worlds with authored SS13 lighting/emissive planes, GPU `cs_extract_rc_scene`
            // samples the actual lighting & emissive textures at sub-pixel precision — skip
            // crude atom-name / overlay heuristics that caused plants & props to glow weirdly!
            if has_authored_lighting {
                continue;
            }

            let state_str = atom.app.s.as_deref().unwrap_or("");
            let bright_overlay_color = extract_bright_overlay_light(&atom.app);
            let has_additive = atom.app.b == Some(2)
                || atom
                    .app
                    .o
                    .as_ref()
                    .is_some_and(|ov| ov.iter().any(|o| o.b == Some(2) && !is_dark_color_matrix(o)));

            if let Some(rgb) = bright_overlay_color {
                let (radius_uv, intensity) = if atom.rank == 0 {
                    (0.014, 0.14)
                } else {
                    (0.026, 0.95)
                };
                paint_point_light_capped(
                    &mut accum,
                    w,
                    h,
                    &mut light_count,
                    PointLight2D {
                        uv: [uc, vc],
                        radius_uv,
                        color: rgb,
                        intensity,
                    },
                    if atom.rank == 0 { 0.35 } else { 1.6 },
                );
                if atom.rank > 0 {
                    live_lights_found += 1;
                }
            } else if has_additive
                || contains_ascii_ci(&atom.name, "lamp")
                || contains_ascii_ci(state_str, "tube")
                || contains_ascii_ci(state_str, "bulb")
            {
                paint_point_light(
                    &mut accum,
                    w,
                    h,
                    &mut light_count,
                    PointLight2D {
                        uv: [uc, vc],
                        radius_uv: 0.026,
                        color: [1.0, 0.94, 0.80],
                        intensity: 1.15,
                    },
                );
                live_lights_found += 1;
            } else if has_ai_word(&atom.name) || has_ai_word(state_str) {
                paint_point_light(
                    &mut accum,
                    w,
                    h,
                    &mut light_count,
                    PointLight2D {
                        uv: [uc, vc],
                        radius_uv: 0.030,
                        color: [0.32, 0.86, 1.0],
                        intensity: 1.25,
                    },
                );
                live_lights_found += 1;
            } else if contains_ascii_ci(&atom.name, "nuke")
                || contains_ascii_ci(&atom.name, "nuclear")
            {
                paint_point_light(
                    &mut accum,
                    w,
                    h,
                    &mut light_count,
                    PointLight2D {
                        uv: [uc, vc],
                        radius_uv: 0.030,
                        color: [1.0, 0.32, 0.22],
                        intensity: 1.25,
                    },
                );
                live_lights_found += 1;
            }
        }

        // Bare worlds with ZERO authored lighting and ZERO detected light fixtures (e.g. Hello Station):
        // inject one subtle warm lantern locked to the player's smoothly-interpolated viewport UV
        // (NEVER subtracting `cam_off`, which caused tile-by-tile jumping!).
        if !has_authored_lighting && live_lights_found == 0 {
            let eye_uv = camera.eye_viewport_uv(Some(v), now_ms);
            paint_point_light(
                &mut accum,
                w,
                h,
                &mut light_count,
                PointLight2D {
                    uv: eye_uv,
                    radius_uv: 0.036,
                    color: [1.0, 0.88, 0.68],
                    intensity: 0.95,
                },
            );
        }
    }

    // 2. Inject explicit occluders & lights (synthetic scenes / custom fixtures).
    for occ in extra_occluders {
        paint_occluder_rect(&mut accum, w, h, occ.x0, occ.y0, occ.x1, occ.y1);
    }
    for &light in extra_lights {
        paint_point_light(&mut accum, w, h, &mut light_count, light);
    }

    // Encode linear HDR radiance into RGBA8 (RGB / 2.0 -> [0, 1], decoded * 2.0 in shader)
    // and sub-pixel wall occluder coverage into alpha (`0..=255`).
    let mut rgba = vec![0u8; w * h * 4];
    let mut occluder_cells = 0usize;
    for (i, cell) in accum.iter().enumerate() {
        let off = i * 4;
        rgba[off] = ((cell[0] * 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        rgba[off + 1] = ((cell[1] * 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        rgba[off + 2] = ((cell[2] * 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let cov = cell[3].clamp(0.0, 1.0);
        if cov > 0.5 {
            occluder_cells += 1;
        }
        rgba[off + 3] = (cov * 255.0 + 0.5) as u8;
    }

    RadianceSceneGrid {
        width: RC_SCENE_SIZE,
        height: RC_SCENE_SIZE,
        rgba,
        light_count,
        occluder_cells,
    }
}

/// Compute the 4 geometric cascade ray intervals `[t_start, t_end]` for `RC_CASCADE_LEVELS`.
pub fn cascade_interval(level: u32, base_interval: f32) -> (f32, f32) {
    let t_start = if level == 0 {
        0.0
    } else {
        base_interval * (4u32.pow(level - 1) as f32)
    };
    let t_end = base_interval * (4u32.pow(level) as f32);
    (t_start, t_end)
}

#[inline]
fn paint_occluder_rect(
    accum: &mut [[f32; 4]],
    w: usize,
    h: usize,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) {
    let fx0 = (x0 * w as f32).clamp(0.0, w as f32);
    let fy0 = (y0 * h as f32).clamp(0.0, h as f32);
    let fx1 = (x1 * w as f32).clamp(0.0, w as f32);
    let fy1 = (y1 * h as f32).clamp(0.0, h as f32);
    if fx1 <= fx0 || fy1 <= fy0 {
        return;
    }
    let ix0 = (fx0.floor() as usize).min(w - 1);
    let iy0 = (fy0.floor() as usize).min(h - 1);
    let ix1 = (fx1.ceil() as usize).min(w);
    let iy1 = (fy1.ceil() as usize).min(h);
    for y in iy0..iy1 {
        let cy0 = (y as f32).max(fy0);
        let cy1 = ((y + 1) as f32).min(fy1);
        let cov_y = (cy1 - cy0).max(0.0);
        for x in ix0..ix1 {
            let cx0 = (x as f32).max(fx0);
            let cx1 = ((x + 1) as f32).min(fx1);
            let cov = ((cx1 - cx0).max(0.0) * cov_y).clamp(0.0, 1.0);
            let cell = &mut accum[y * w + x];
            cell[3] = cell[3].max(cov);
        }
    }
}

#[inline]
fn paint_point_light_capped(
    accum: &mut [[f32; 4]],
    w: usize,
    h: usize,
    light_count: &mut usize,
    light: PointLight2D,
    max_channel: f32,
) {
    *light_count += 1;
    let cx = light.uv[0] * w as f32;
    let cy = light.uv[1] * h as f32;
    let rad = (light.radius_uv * w as f32).max(1.25);
    let min_x = (cx - rad).floor().max(0.0) as usize;
    let max_x = (cx + rad).ceil().min((w - 1) as f32) as usize;
    let min_y = (cy - rad).floor().max(0.0) as usize;
    let max_y = (cy + rad).ceil().min((h - 1) as f32) as usize;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f32 + 0.5) - cx;
            let dy = (y as f32 + 0.5) - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= rad {
                let falloff = (1.0 - dist / rad).powf(0.75) * light.intensity;
                let cell = &mut accum[y * w + x];
                cell[0] = (cell[0] + light.color[0] * falloff).min(max_channel);
                cell[1] = (cell[1] + light.color[1] * falloff).min(max_channel);
                cell[2] = (cell[2] + light.color[2] * falloff).min(max_channel);
            }
        }
    }
}

#[inline]
fn paint_point_light(
    accum: &mut [[f32; 4]],
    w: usize,
    h: usize,
    light_count: &mut usize,
    light: PointLight2D,
) {
    *light_count += 1;
    let cx = light.uv[0] * w as f32;
    let cy = light.uv[1] * h as f32;
    let rad = (light.radius_uv * w as f32).max(1.25);
    let min_x = (cx - rad).floor().max(0.0) as usize;
    let max_x = (cx + rad).ceil().min((w - 1) as f32) as usize;
    let min_y = (cy - rad).floor().max(0.0) as usize;
    let max_y = (cy + rad).ceil().min((h - 1) as f32) as usize;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f32 + 0.5) - cx;
            let dy = (y as f32 + 0.5) - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= rad {
                let falloff = (1.0 - dist / rad).powf(0.75) * light.intensity;
                let cell = &mut accum[y * w + x];
                cell[0] += light.color[0] * falloff;
                cell[1] += light.color[1] * falloff;
                cell[2] += light.color[2] * falloff;
            }
        }
    }
}

/// Match standalone word `"ai"` (e.g. `"AI"`, `"AI core"`, `"ai_holo"`),
/// avoiding false positives on SS13 `"chair"`, `"airlock"`, `"air alarm"`, `"stairs"`, `"paint"`.
#[inline]
fn has_ai_word(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok.eq_ignore_ascii_case("ai"))
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if nb.len() > hb.len() {
        return false;
    }
    hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

#[inline]
fn is_dark_color_matrix(app: &App) -> bool {
    match &app.c {
        Some(WireColor::Matrix(_)) => extract_bright_color(app).is_none(),
        Some(WireColor::Hex(h)) => parse_hex_color(h)
            .is_some_and(|v| v.first().copied().unwrap_or(0.0).max(v.get(1).copied().unwrap_or(0.0)).max(v.get(2).copied().unwrap_or(0.0)) < 0.12),
        None => false,
    }
}

fn extract_bright_color(app: &App) -> Option<[f32; 3]> {
    match app.c.as_ref()? {
        WireColor::Hex(h) => {
            let v = parse_hex_color(h)?;
            let rgb = [
                v.first().copied().unwrap_or(0.0),
                v.get(1).copied().unwrap_or(0.0),
                v.get(2).copied().unwrap_or(0.0),
            ];
            if rgb[0].max(rgb[1]).max(rgb[2]) > 0.18 {
                Some(rgb)
            } else {
                None
            }
        }
        WireColor::Matrix(entries) => {
            // Check constant offset row (indices 16..19) or diagonal (0, 5, 10) for non-black emission.
            let num = |idx: usize| -> f32 {
                match entries.get(idx) {
                    Some(crate::protocol::WireColorEntry::Num(v)) => *v,
                    _ => 0.0,
                }
            };
            let rgb = [
                (num(0) + num(16)).clamp(0.0, 1.5),
                (num(5) + num(17)).clamp(0.0, 1.5),
                (num(10) + num(18)).clamp(0.0, 1.5),
            ];
            if rgb[0].max(rgb[1]).max(rgb[2]) > 0.18 {
                Some(rgb)
            } else {
                None
            }
        }
    }
}

fn extract_bright_overlay_light(app: &App) -> Option<[f32; 3]> {
    fn walk(a: &App, depth: u8) -> Option<[f32; 3]> {
        if depth > 4 {
            return None;
        }
        if a.b == Some(2) {
            if let Some(rgb) = extract_bright_color(a) {
                return Some(rgb);
            }
        }
        if let Some(ov) = &a.o {
            for child in ov {
                if let Some(rgb) = walk(child, depth + 1) {
                    return Some(rgb);
                }
            }
        }
        None
    }
    walk(app, 0)
}

#[inline]
fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

/// Real-Time 2D Radiance Cascades Global Illumination GPU Pipeline.
///
/// Pipeline stages per frame when enabled:
/// 1. Upload `128×128` sub-pixel smooth wall occluder + explicit light grid.
/// 2. Compute pass `cs_extract_rc_scene`: extract smooth linear HDR radiance directly from
///    the GPU world plate + authoritative SS13 lighting & emissive planes (zero tile-snapping!).
/// 3. Compute pass `cs_build_sdf`: build bounded exact 2D distance field to nearest wall/emitter.
/// 4. 4× Compute pass `cs_radiance_cascade` (`c = 3 -> 2 -> 1 -> 0`): Beer-Lambert sphere-traced
///    interval raymarching + top-down bilinear spatial & angular cascade merging (`Rgba16Float`).
/// 5. Render pass `fs_radiance_composite`: energy-preserving indirect bounce GI + wall-corner AO
///    onto the world plate (strictly before HUD!).
pub struct RadianceCascadesPass {
    extract_pipeline: wgpu::ComputePipeline,
    sdf_pipeline: wgpu::ComputePipeline,
    cascade_pipeline: wgpu::ComputePipeline,
    composite_pipeline: wgpu::RenderPipeline,

    extract_bgl: wgpu::BindGroupLayout,
    composite_bgl: wgpu::BindGroupLayout,

    scene_tex: wgpu::Texture,
    scene_view: wgpu::TextureView,
    _extract_tex: wgpu::Texture,
    extract_view: wgpu::TextureView,
    _dummy_black_tex: wgpu::Texture,
    dummy_black_view: wgpu::TextureView,
    _sdf_tex: wgpu::Texture,
    _cascade_a: wgpu::Texture,
    _cascade_b: wgpu::Texture,
    cascade_a_view: wgpu::TextureView,
    cascade_b_view: wgpu::TextureView,
    linear_sampler: wgpu::Sampler,

    sdf_bg: wgpu::BindGroup,
    cascade_bgs: [wgpu::BindGroup; RC_CASCADE_LEVELS as usize],
    extract_uniform_buf: wgpu::Buffer,
    _cascade_uniform_bufs: [wgpu::Buffer; RC_CASCADE_LEVELS as usize],
    composite_uniform_buf: wgpu::Buffer,
}

impl RadianceCascadesPass {
    pub fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rc_linear_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let scene_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rc_scene_emissive_opacity"),
            size: wgpu::Extent3d {
                width: RC_SCENE_SIZE,
                height: RC_SCENE_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let scene_view = scene_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let extract_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rc_extracted_hdr_scene"),
            size: wgpu::Extent3d {
                width: RC_SCENE_SIZE,
                height: RC_SCENE_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let extract_view = extract_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let dummy_black_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rc_dummy_black"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let dummy_black_view = dummy_black_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let sdf_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rc_sdf_tex"),
            size: wgpu::Extent3d {
                width: RC_SCENE_SIZE,
                height: RC_SCENE_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let sdf_view = sdf_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let make_cascade_tex = |label: &str| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: RC_CASCADE_ATLAS_SIZE,
                    height: RC_CASCADE_ATLAS_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };
        let (cascade_a, cascade_a_view) = make_cascade_tex("rc_cascade_a");
        let (cascade_b, cascade_b_view) = make_cascade_tex("rc_cascade_b");

        // ── 0. GPU Scene / Lighting / Emissive Radiance Extraction Compute Pipeline ──
        let extract_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rc_extract_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let extract_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rc_extract_layout"),
            bind_group_layouts: &[&extract_bgl],
            push_constant_ranges: &[],
        });
        let extract_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("rc_extract_pipeline"),
            layout: Some(&extract_layout),
            module: shader,
            entry_point: Some("cs_extract_rc_scene"),
            compilation_options: Default::default(),
            cache: None,
        });

        // ── 1. SDF Compute Pipeline ──
        let sdf_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rc_sdf_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let sdf_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rc_sdf_layout"),
            bind_group_layouts: &[&sdf_bgl],
            push_constant_ranges: &[],
        });
        let sdf_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("rc_sdf_pipeline"),
            layout: Some(&sdf_layout),
            module: shader,
            entry_point: Some("cs_build_sdf"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sdf_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rc_sdf_bg"),
            layout: &sdf_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&extract_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&sdf_view),
                },
            ],
        });

        // ── 2. Radiance Cascade Compute Pipeline ──
        let cascade_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rc_cascade_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let cascade_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rc_cascade_layout"),
            bind_group_layouts: &[&cascade_bgl],
            push_constant_ranges: &[],
        });
        let cascade_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("rc_cascade_pipeline"),
            layout: Some(&cascade_layout),
            module: shader,
            entry_point: Some("cs_radiance_cascade"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pre-create one uniform buffer + ping-pong bind group per cascade level (3 -> 2 -> 1 -> 0).
        // Level 3 writes A (reads B dummy), Level 2 reads A writes B, Level 1 reads B writes A,
        // Level 0 reads A writes B! So final Cascade 0 ALWAYS resides in `cascade_b_view`!
        use wgpu::util::DeviceExt;
        let extract_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rc_extract_uniform"),
            contents: bytemuck::bytes_of(&RadianceExtractUniform {
                has_lighting: 0,
                has_emissive: 0,
                use_scene_bounce: 1,
                bounce_strength: 1.0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let base_interval = 0.022f32;
        let cascade_uniform_bufs: [wgpu::Buffer; RC_CASCADE_LEVELS as usize] =
            std::array::from_fn(|level_usize| {
                let level = level_usize as u32;
                let (t_start, t_end) = cascade_interval(level, base_interval);
                let u = RadianceCascadeUniform {
                    cascade_index: level,
                    cascade_count: RC_CASCADE_LEVELS,
                    atlas_size: RC_CASCADE_ATLAS_SIZE,
                    scene_size: RC_SCENE_SIZE,
                    t_start,
                    t_end,
                    base_interval,
                    gi_boost: 1.0,
                };
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(&format!("rc_cascade_u_{level}")),
                    contents: bytemuck::bytes_of(&u),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                })
            });

        let cascade_bgs: [wgpu::BindGroup; RC_CASCADE_LEVELS as usize] =
            std::array::from_fn(|level_usize| {
                let (read_view, write_view) = if level_usize % 2 == 1 {
                    (&cascade_b_view, &cascade_a_view)
                } else {
                    (&cascade_a_view, &cascade_b_view)
                };
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&format!("rc_cascade_bg_{level_usize}")),
                    layout: &cascade_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: cascade_uniform_bufs[level_usize].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&extract_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&sdf_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(read_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(write_view),
                        },
                    ],
                })
            });

        // ── 3. Final Composite Render Pipeline ──
        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rc_composite_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rc_composite_layout"),
            bind_group_layouts: &[&composite_bgl],
            push_constant_ranges: &[],
        });
        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rc_composite_pipeline"),
            layout: Some(&composite_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_quad"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_radiance_composite"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let composite_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rc_composite_uniform"),
            contents: bytemuck::bytes_of(&RadianceCompositeUniform {
                logical_size: [480.0, 480.0],
                atlas_size: RC_CASCADE_ATLAS_SIZE as f32,
                gi_intensity: 1.0,
                ambient_floor: 1.0,
                exposure: 1.0,
                _pad: [0.0; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            extract_pipeline,
            sdf_pipeline,
            cascade_pipeline,
            composite_pipeline,
            extract_bgl,
            composite_bgl,
            scene_tex,
            scene_view,
            _extract_tex: extract_tex,
            extract_view,
            _dummy_black_tex: dummy_black_tex,
            dummy_black_view,
            _sdf_tex: sdf_tex,
            _cascade_a: cascade_a,
            _cascade_b: cascade_b,
            cascade_a_view,
            cascade_b_view,
            linear_sampler,
            sdf_bg,
            cascade_bgs,
            extract_uniform_buf,
            _cascade_uniform_bufs: cascade_uniform_bufs,
            composite_uniform_buf,
        }
    }

    /// Execute the complete 2D Radiance Cascades pipeline (standalone / benchmark signature).
    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        grid: &RadianceSceneGrid,
        src_scene_view: &wgpu::TextureView,
        dst_view: &wgpu::TextureView,
        logical_size: [f32; 2],
        gi_intensity: f32,
    ) {
        self.execute_with_scene(
            device,
            queue,
            encoder,
            grid,
            src_scene_view,
            dst_view,
            None,
            None,
            true,
            logical_size,
            gi_intensity,
        );
    }

    /// Execute the complete 2D Radiance Cascades pipeline with optional authoritative GPU
    /// lighting & emissive planes so real station lights and colored diffuse bounce glide at
    /// sub-pixel precision with zero artificial item self-glow!
    #[allow(clippy::too_many_arguments)]
    pub fn execute_with_scene(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        grid: &RadianceSceneGrid,
        src_scene_view: &wgpu::TextureView,
        dst_view: &wgpu::TextureView,
        lighting_view: Option<&wgpu::TextureView>,
        emissive_view: Option<&wgpu::TextureView>,
        use_scene_bounce: bool,
        logical_size: [f32; 2],
        gi_intensity: f32,
    ) {
        // 1. Upload sub-pixel wall occluder + explicit light grid.
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.scene_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &grid.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(grid.width * 4),
                rows_per_image: Some(grid.height),
            },
            wgpu::Extent3d {
                width: grid.width,
                height: grid.height,
                depth_or_array_layers: 1,
            },
        );

        // 1b. Compute pass: combine wall occluders with GPU lighting/emissive/bounce radiance.
        let ext_u = RadianceExtractUniform {
            has_lighting: u32::from(lighting_view.is_some()),
            has_emissive: u32::from(emissive_view.is_some()),
            use_scene_bounce: u32::from(use_scene_bounce),
            bounce_strength: 1.0,
        };
        queue.write_buffer(&self.extract_uniform_buf, 0, bytemuck::bytes_of(&ext_u));

        let extract_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rc_extract_bg"),
            layout: &self.extract_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.extract_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(src_scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        lighting_view.unwrap_or(&self.dummy_black_view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        emissive_view.unwrap_or(&self.dummy_black_view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&self.extract_view),
                },
            ],
        });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_extract_scene_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.extract_pipeline);
            cpass.set_bind_group(0, &extract_bg, &[]);
            let groups = RC_SCENE_SIZE.div_ceil(8);
            cpass.dispatch_workgroups(groups, groups, 1);
        }

        // 2. Compute pass: build bounded exact 2D distance field from opacity/emissive grid.
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_sdf_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.sdf_pipeline);
            cpass.set_bind_group(0, &self.sdf_bg, &[]);
            let groups = RC_SCENE_SIZE.div_ceil(8);
            cpass.dispatch_workgroups(groups, groups, 1);
        }

        // 3. Compute passes: top-down Radiance Cascades raymarching + bilinear merge (3 -> 2 -> 1 -> 0).
        let cascade_groups = RC_CASCADE_ATLAS_SIZE.div_ceil(8);
        for level in (0..RC_CASCADE_LEVELS as usize).rev() {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_cascade_level_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.cascade_pipeline);
            cpass.set_bind_group(0, &self.cascade_bgs[level], &[]);
            cpass.dispatch_workgroups(cascade_groups, cascade_groups, 1);
        }

        // 4. Final Radiance Resolve & GI Composite onto destination world plate.
        let comp_u = RadianceCompositeUniform {
            logical_size,
            atlas_size: RC_CASCADE_ATLAS_SIZE as f32,
            gi_intensity: gi_intensity.clamp(0.0, 2.5),
            ambient_floor: 1.0,
            exposure: 1.0,
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.composite_uniform_buf, 0, bytemuck::bytes_of(&comp_u));

        // Cascade 0 always outputs into `cascade_b_view` (level 0 is even).
        let comp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rc_composite_bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src_scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.cascade_b_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.composite_uniform_buf.as_entire_binding(),
                },
            ],
        });

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dmrun_radiance_cascades_composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        rpass.set_pipeline(&self.composite_pipeline);
        rpass.set_bind_group(0, &comp_bg, &[]);
        rpass.draw(0..4, 0..1);

        let _ = &self.cascade_a_view;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radiance_scene_grid_ignores_smoke_and_occludes_solid_turf_walls() {
        // 3x3 grid centered at (10,10):
        // bit 5 -> gx=2, gy=1 (right-center) = smoke (sight_opaque=1, sight_turf_opaque=0)
        // bit 3 -> gx=0, gy=1 (left-center)  = solid wall (sight_opaque=1, sight_turf_opaque=1)
        let mut view = DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: Some("820".into()),
            sight_turf_opaque: Some("800".into()),
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 1,
            ry: 1,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        };
        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);

        let sample_alpha = |grid: &RadianceSceneGrid, u: f32, v: f32| -> u8 {
            let x = ((u * grid.width as f32) as usize).min(grid.width as usize - 1);
            let y = ((v * grid.height as f32) as usize).min(grid.height as usize - 1);
            grid.rgba[(y * grid.width as usize + x) * 4 + 3]
        };

        let grid = build_radiance_scene_grid(Some(&view), &cam, &[], &[], 0.0);
        // Solid wall cell (gx=0, gy=1 -> u ≈ 1/6, v ≈ 0.5) must be opaque in GI grid.
        assert_eq!(sample_alpha(&grid, 1.0 / 6.0, 0.5), 255);
        // Smoke cell (gx=2, gy=1 -> u ≈ 5/6, v ≈ 0.5) must NOT be a hard GI wall.
        assert_eq!(sample_alpha(&grid, 5.0 / 6.0, 0.5), 0);

        // Legacy fallback when sight_turf_opaque is absent uses sight_opaque.
        view.sight_turf_opaque = None;
        let legacy_grid = build_radiance_scene_grid(Some(&view), &cam, &[], &[], 0.0);
        assert_eq!(sample_alpha(&legacy_grid, 1.0 / 6.0, 0.5), 255);
        assert_eq!(sample_alpha(&legacy_grid, 5.0 / 6.0, 0.5), 255);
    }
}
