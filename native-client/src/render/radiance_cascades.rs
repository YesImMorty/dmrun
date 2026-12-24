use crate::protocol::{App, DecodedView, WireColor};
use crate::scene::color::parse_hex_color;
use crate::scene::{CameraFollow, PLANE_MASTER, TILE_LOGICAL};
use bytemuck::{Pod, Zeroable};

/// Full-viewport wall field and emission grid.
pub const RC_SCENE_SIZE: u32 = 256;
/// 128² probes with 16 directions, halving spatial resolution per level.
pub const RC_CASCADE_ATLAS_SIZE: u32 = 512;
/// Angularly resolved Cascade-0 probe map (`128 × 128`), reducing `fs_radiance_composite`
/// from 64+ Cascade-0 loads/px down to 4 loads/px.
pub const RC_RESOLVED_C0_SIZE: u32 = RC_CASCADE_ATLAS_SIZE / 4;
/// Number of hierarchical spatial-angular cascades merged top-down (`3 -> 2 -> 1 -> 0`).
pub const RC_CASCADE_LEVELS: u32 = 4;
/// Maximum light cone half-angle (degrees) that renders a volumetric directional beam
/// (excludes wide 85°/170° room wall light tubes).
pub const MAX_VOLUMETRIC_CONE_HALF_DEG: u16 = 65;

/// True when a `VisibleLight` has a narrow directional cone eligible for volumetric beams.
#[inline]
pub fn is_volumetric_beam_cone(cone_half_deg: u16) -> bool {
    (1..=MAX_VOLUMETRIC_CONE_HALF_DEG).contains(&cone_half_deg)
}

/// Convert sRGB 8-bit light RGB into linear HDR RGB for volumetric beam accumulation.
#[inline]
pub(super) fn encode_beam_color_linear(rgb: [u8; 3]) -> [f32; 4] {
    [
        dmrun_client_core::srgb_to_linear(rgb[0] as f32 / 255.0),
        dmrun_client_core::srgb_to_linear(rgb[1] as f32 / 255.0),
        dmrun_client_core::srgb_to_linear(rgb[2] as f32 / 255.0),
        1.0,
    ]
}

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
    pub lights: Option<Vec<crate::protocol::VisibleLight>>,
    pub time_ms: f64,
    pub volumetric_beams: bool,
    pub dust_density: f32,
    pub(super) reuse_static_gi: bool,
    /// Normalized UV shift `(cur_camera_px - cached_gi_camera_px) / logical_size` for
    /// world-anchored reuse of cached GI cascades during sub-pixel camera glides.
    pub(super) gi_uv_offset: [f32; 2],
    /// Optional content key for `rgba` (explicit lights + wall occluders); when unchanged
    /// across frames, GPU `scene_tex` upload is skipped.
    pub(super) scene_key: Option<u64>,
    /// Optional content key for wall occluders alone (`rgba.a`); when unchanged across frames,
    /// all 8 JFA `cs_build_sdf` compute dispatches are skipped.
    pub(super) sdf_key: Option<u64>,
    pub camera_px: [f32; 2],
    pub z: Option<i32>,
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
    pub tile_uv: [f32; 2],
}

/// Uniform buffer for `cs_extract_rc_scene` (GPU world/lighting/emissive radiance extraction).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct RadianceExtractUniform {
    pub has_lighting: u32,
    pub has_emissive: u32,
    pub use_scene_bounce: u32,
    pub bounce_strength: f32,
    pub reproj: [f32; 4],
}

/// Uniform buffer for `fs_radiance_composite`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct RadianceCompositeUniform {
    pub logical_size: [f32; 2],
    pub atlas_size: f32,
    pub gi_intensity: f32,
    pub ambient_floor: f32,
    pub dust_density: f32,
    pub camera_px: [f32; 2],
    pub time_s: f32,
    pub beams: u32,
    pub gi_uv_offset: [f32; 2],
}

/// Build the `256 × 256` scene emissive & opacity grid directly from a live `DecodedView`
/// plus optional explicit lights and occluders.
pub fn build_radiance_scene_grid(
    view: Option<&DecodedView>,
    camera: &CameraFollow,
    extra_lights: &[PointLight2D],
    extra_occluders: &[OccluderRect2D],
    now_ms: f64,
) -> RadianceSceneGrid {
    let fog = view.and_then(|v| {
        let solid = v.solid_mask();
        dmrun_client_core::build_fog_grid(
            None,
            v.sight_opaque.as_deref().or(solid.as_deref()),
            solid.as_deref(),
            v.rx,
            v.ry,
        )
    });
    SceneGridScratch::default().build(
        view,
        camera,
        extra_lights,
        extra_occluders,
        now_ms,
        fog.as_ref(),
        camera.camera_offset(now_ms).raw(),
    )
}

#[derive(Default)]
pub(super) struct SceneGridScratch {
    accum: Vec<[f32; 4]>,
    pub cached: Option<RadianceSceneGrid>,
    pub cached_cpu_key: Option<u64>,
    pub cached_gi_view_key: Option<u64>,
    pub cached_gi_glide_key: Option<u64>,
    pub cached_gi_tile: (i32, i32),
    pub cached_gi_lights_hash: u64,
    pub cached_gi_time_ms: f64,
    pub cached_gi_camera_px: [f32; 2],
}

impl SceneGridScratch {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        extra_lights: &[PointLight2D],
        extra_occluders: &[OccluderRect2D],
        now_ms: f64,
        fog: Option<&dmrun_client_core::FogGrid>,
        cam: [f32; 2],
    ) -> RadianceSceneGrid {
        let w = RC_SCENE_SIZE as usize;
        let h = RC_SCENE_SIZE as usize;
        self.accum.resize(w * h, [0.; 4]);
        self.accum.fill([0.; 4]);
        let mut accum = self.accum.as_mut_slice();
        let mut light_count = 0usize;

        let mut active_movers: Vec<([f32; 2], [f32; 2], bool)> = Vec::new();
        // 1. Extract walls and (for bare worlds without authored lighting planes) emissive fixtures.
        if let Some(v) = view {
            let logical = camera.logical_view_size();
            let lw = logical.x.get().max(1.0);
            let lh = logical.y.get().max(1.0);
            let tile = TILE_LOGICAL.get();

            // Collect currently gliding movable atoms once so carried/moving `visible_lights`
            // (flashlights, glowing mobs, bots) inherit sub-pixel glide motion in O(movers).
            if v.visible_lights.as_ref().is_some_and(|ls| !ls.is_empty())
                && camera.has_active_glides(now_ms)
            {
                let eye_id = v.eye_id.or(v.mob_id);
                for atom in &v.atoms {
                    if atom.rank == 0 || atom.loc.is_some() {
                        continue;
                    }
                    let off = camera.atom_offset(atom.id, now_ms);
                    if off[0].abs() <= 1e-3 && off[1].abs() <= 1e-3 {
                        continue;
                    }
                    let step = if eye_id == Some(atom.id) {
                        v.eye_step_frac.or(atom.app.step)
                    } else {
                        atom.app.step
                    }
                    .unwrap_or([0.0, 0.0]);
                    active_movers.push((
                        [
                            (atom.x - 1) as f32 * tile + 16.0 + step[0],
                            (atom.y - 1) as f32 * tile + 16.0 + step[1],
                        ],
                        off,
                        eye_id == Some(atom.id),
                    ));
                }
            }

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
                let is_obj_fixture = contains_ascii_ci(icon_str, "icons/obj/")
                    || contains_ascii_ci(icon_str, "icons\\obj\\")
                    || contains_ascii_ci(icon_str, "/obj/lighting_overlay")
                    || contains_ascii_ci(icon_str, "\\obj\\lighting_overlay");
                !is_obj_fixture
                    && (contains_ascii_ci(icon_str, "lighting_object")
                        || contains_ascii_ci(icon_str, "effects/lighting_overlay")
                        || contains_ascii_ci(icon_str, "effects\\lighting_overlay"))
            });

            // Use the exact turf channel sampled by smooth lighting. The
            // compositor already decoded it once for this view revision.
            if let Some(grid) = fog {
                for (i, cell) in grid.rgba.chunks_exact(4).enumerate() {
                    if cell[1] == 0 {
                        continue;
                    }
                    let x = (i % grid.cols as usize) as f32 * tile - cam[0];
                    let y = (i / grid.cols as usize) as f32 * tile - cam[1];
                    paint_occluder_rect(
                        &mut accum,
                        w,
                        h,
                        x / lw,
                        y / lh,
                        (x + tile) / lw,
                        (y + tile) / lh,
                    );
                }
            }

            // 1b. Scan visible atoms for solid walls & real particle emitters (plus heuristic fixtures
            //     ONLY on bare worlds without an authored lighting pipeline).
            let mut live_lights_found = 0usize;
            let skip_wall_scan = v.sight_solid_opaque.is_some();
            for atom in &v.atoms {
                if skip_wall_scan && has_authored_lighting && atom.app.particles.is_none() {
                    continue;
                }
                let [gx, gy] = camera.atom_offset(atom.id, now_ms);
                let px = ((atom.x - (camera.cx - camera.rx)) as f32) * tile + gx - cam[0];
                let py = ((atom.y - (camera.cy - camera.ry)) as f32) * tile + gy - cam[1];
                let u0 = px / lw;
                let v0 = py / lh;
                let u1 = (px + tile) / lw;
                let v1 = (py + tile) / lh;
                let uc = (u0 + u1) * 0.5;
                let vc = (v0 + v1) * 0.5;

                if !skip_wall_scan {
                    let is_wall_atom = (atom.rank == 0 || atom.app.p == Some(-105))
                        && (contains_ascii_ci(&atom.name, "wall")
                            || contains_ascii_ci(&atom.name, "bulkhead")
                            || atom.name.contains('墙')
                            || atom
                                .app
                                .i
                                .as_deref()
                                .is_some_and(|i| contains_ascii_ci(i, "wall")));
                    let movable = atom.rank == 1
                        && atom.loc.is_none()
                        && atom.app.density != Some(false)
                        && atom.app.opacity.unwrap_or_else(|| {
                            let state = atom.app.s.as_deref().unwrap_or_default();
                            !["open", "broken", "glass", "transparent"].iter().any(|k| {
                                contains_ascii_ci(state, k) || contains_ascii_ci(&atom.name, k)
                            }) && [
                                "airlock",
                                "firelock",
                                "blast door",
                                "shutter",
                                "pillar",
                                "bulkhead",
                                "气闸",
                                "防火门",
                                "卷帘门",
                                "柱",
                            ]
                            .iter()
                            .any(|k| {
                                contains_ascii_ci(&atom.name, k)
                                    || contains_ascii_ci(atom.app.i.as_deref().unwrap_or_default(), k)
                            })
                        });
                    if is_wall_atom || movable {
                        paint_occluder_rect(&mut accum, w, h, u0, v0, u1, v1);
                        continue;
                    }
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
                // Turf overlays include white additive floor decals, never infer
                // a point light from them, even without a lighting master.
                if has_authored_lighting || atom.rank == 0 {
                    continue;
                }

                let state_str = atom.app.s.as_deref().unwrap_or("");
                let bright_overlay_color = extract_bright_overlay_light(&atom.app);
                let has_additive = atom.app.b == Some(2)
                    || atom.app.o.as_ref().is_some_and(|ov| {
                        ov.iter()
                            .any(|o| o.b == Some(2) && !is_dark_color_matrix(o))
                    });

                if let Some(rgb) = bright_overlay_color {
                    paint_point_light(
                        &mut accum,
                        w,
                        h,
                        &mut light_count,
                        PointLight2D {
                            uv: [uc, vc],
                            radius_uv: 0.026,
                            color: rgb.map(dmrun_client_core::srgb_to_linear),
                            intensity: 0.95,
                        },
                    );
                    live_lights_found += 1;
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
            if let Some(lights) = &v.visible_lights {
                // Seed only chromatic irradiance at the physical bulb, not
                // its entire influence radius. Neutral light remains authored.
                for l in lights.iter().take(64) {
                    let min = *l.rgb.iter().min().unwrap();
                    if min == *l.rgb.iter().max().unwrap() {
                        continue;
                    }
                    let [lgx, lgy] = match_moving_light_glide(l, &active_movers);
                    let x = l.x_px + lgx - (camera.cx - camera.rx - 1) as f32 * tile - cam[0];
                    let y = l.y_px + lgy - (camera.cy - camera.ry - 1) as f32 * tile - cam[1];
                    paint_point_light(
                        &mut accum,
                        w,
                        h,
                        &mut light_count,
                        PointLight2D {
                            uv: [x / lw, y / lh],
                            radius_uv: l.bulb_r.clamp(2., 8.) / lw.max(lh),
                            color: l.rgb.map(|c| (c - min) as f32 / 255.),
                            intensity: 0.75,
                        },
                    );
                }
            }
            if !has_authored_lighting && live_lights_found == 0 && v.visible_lights.is_none() {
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
        let mut rgba = self.cached.take().map(|g| g.rgba).unwrap_or_default();
        rgba.resize(w * h * 4, 0);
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
            lights: view.and_then(|v| {
                v.visible_lights.clone().map(|mut lights| {
                    // EXT2 positions are absolute pixels, with tile (1,1) centered at (16,16).
                    // Add the live glide offset of any moving atom carrying this light so
                    // handheld flashlights and glowing mobs glide smoothly instead of snapping.
                    for l in &mut lights {
                        let [lgx, lgy] = match_moving_light_glide(l, &active_movers);
                        l.x_px += lgx - (camera.cx - camera.rx - 1) as f32 * 32. - cam[0];
                        l.y_px += lgy - (camera.cy - camera.ry - 1) as f32 * 32. - cam[1];
                    }
                    lights
                })
            }),
            time_ms: now_ms,
            volumetric_beams: false,
            dust_density: 1.,
            reuse_static_gi: false,
            gi_uv_offset: [0.0, 0.0],
            scene_key: None,
            sdf_key: None,
            camera_px: [
                camera.cx as f32 * 32. + cam[0],
                camera.cy as f32 * 32. + cam[1],
            ],
            z: camera.cz,
        }
    }
}

fn match_moving_light_glide(
    light: &crate::protocol::VisibleLight,
    movers: &[([f32; 2], [f32; 2], bool)],
) -> [f32; 2] {
    if movers.is_empty() {
        return [0.0, 0.0];
    }
    let mut best: Option<(f32, [f32; 2])> = None;
    for &(center, off, is_eye) in movers {
        let dx = (light.x_px - center[0]).abs();
        let dy = (light.y_px - center[1]).abs();
        if dx <= 16.0 && dy <= 16.0 {
            let d2 = dx * dx + dy * dy - if is_eye { 4.0 } else { 0.0 };
            if best.is_none_or(|(bd, _)| d2 < bd) {
                best = Some((d2, off));
            }
        }
    }
    best.map_or([0.0, 0.0], |(_, off)| off)
}

fn tile_interval(level: u32) -> (f32, f32) {
    const EDGES: [f32; 5] = [0., 1.35, 3., 5.5, 9.];
    (EDGES[level as usize], EDGES[level as usize + 1])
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
        Some(WireColor::Hex(h)) => parse_hex_color(h).is_some_and(|v| {
            v.first()
                .copied()
                .unwrap_or(0.0)
                .max(v.get(1).copied().unwrap_or(0.0))
                .max(v.get(2).copied().unwrap_or(0.0))
                < 0.12
        }),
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

/// Real-Time 2D Radiance Cascades Global Illumination GPU Pipeline.
///
/// Pipeline stages per frame when enabled:
/// 1. Upload `256×256` sub-pixel smooth wall occluder + explicit light grid.
/// 2. Compute pass `cs_extract_rc_scene`: extract smooth linear HDR radiance directly from
///    the GPU world plate + authoritative SS13 lighting & emissive planes (zero tile-snapping!).
/// 3. Compute pass `cs_build_sdf`: build full-viewport jump-flood distance field to nearest opaque wall.
/// 4. 4× Compute pass `cs_radiance_cascade` (`c = 3 -> 2 -> 1 -> 0`): Beer-Lambert sphere-traced
///    interval raymarching + top-down bilinear spatial & angular cascade merging (`Rgba16Float`).
/// 5. Render pass `fs_radiance_composite`: energy-preserving indirect bounce GI + wall-corner AO
///    onto the world plate (strictly before HUD!).
type CachedViews = (
    [wgpu::TextureView; 3],
    wgpu::BindGroup,
    wgpu::BindGroup,
    wgpu::BindGroup,
);

fn sampled(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            multisampled: false,
            view_dimension: wgpu::TextureViewDimension::D2,
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
        },
        count: None,
    }
}
fn bind<'a>(binding: u32, view: &'a wgpu::TextureView) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}
struct History {
    time: f64,
    cam: [f32; 2],
    size: [f32; 2],
    z: Option<i32>,
    walls: usize,
}

pub struct RadianceCascadesPass {
    cached_views: parking_lot::Mutex<Option<CachedViews>>,
    extract_pipeline: wgpu::ComputePipeline,
    sdf_pipeline: wgpu::ComputePipeline,
    cascade_pipeline: wgpu::ComputePipeline,
    resolve_c0_pipeline: wgpu::ComputePipeline,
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
    _resolved_c0_tex: wgpu::Texture,
    resolved_c0_view: wgpu::TextureView,
    linear_sampler: wgpu::Sampler,

    sdf_bg: [wgpu::BindGroup; 8],
    resolve_c0_bg: wgpu::BindGroup,
    shadow_pipeline: wgpu::ComputePipeline,
    peaks_pipeline: wgpu::ComputePipeline,
    sources: wgpu::Buffer,
    peaks: wgpu::Buffer,
    shadow_bg: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    history: parking_lot::Mutex<Option<History>>,
    cached_scene_key: parking_lot::Mutex<Option<u64>>,
    cached_sdf_key: parking_lot::Mutex<Option<u64>>,
    cached_cascade_logical: parking_lot::Mutex<Option<[u32; 2]>>,
    cascade_bgs: [wgpu::BindGroup; RC_CASCADE_LEVELS as usize],
    extract_uniform_buf: wgpu::Buffer,
    _cascade_uniform_bufs: [wgpu::Buffer; RC_CASCADE_LEVELS as usize],
    composite_uniform_buf: wgpu::Buffer,
}

impl RadianceCascadesPass {
    pub(super) fn reset_history(&self) {
        *self.history.lock() = None;
        *self.cached_scene_key.lock() = None;
        *self.cached_sdf_key.lock() = None;
    }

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

        let sdf_desc = wgpu::TextureDescriptor {
            label: Some("rc_sdf_tex"),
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
        };
        let sdf_tex = device.create_texture(&sdf_desc);
        let temp = device
            .create_texture(&sdf_desc)
            .create_view(&Default::default());
        let shadow_view = device
            .create_texture(&sdf_desc)
            .create_view(&Default::default());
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

        let resolved_c0_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rc_resolved_c0"),
            size: wgpu::Extent3d {
                width: RC_RESOLVED_C0_SIZE,
                height: RC_RESOLVED_C0_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let resolved_c0_view = resolved_c0_tex.create_view(&wgpu::TextureViewDescriptor::default());

        // ── 0. GPU Scene / Lighting / Emissive Radiance Extraction Compute Pipeline ──
        let extract_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rc_extract_bgl"),
            entries: &[
                sampled(7, wgpu::ShaderStages::COMPUTE),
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
        let compute = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let sdf_pipeline = compute("cs_build_sdf");
        let sdf_bg = std::array::from_fn(|i| {
            let jump = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("jump"),
                contents: bytemuck::bytes_of(&(128u32 >> i)),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let input = if i == 0 {
                &extract_view
            } else if i % 2 == 1 {
                &temp
            } else {
                &sdf_view
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("JFA"),
                layout: &sdf_pipeline.get_bind_group_layout(0),
                entries: &[
                    bind(0, input),
                    bind(1, if i % 2 == 0 { &temp } else { &sdf_view }),
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: jump.as_entire_binding(),
                    },
                ],
            })
        });
        let shadow_pipeline = compute("cs_raytraced_shadows");
        let peaks_pipeline = compute("cs_light_peaks");
        let resolve_c0_pipeline = compute("cs_resolve_cascade0");
        let resolve_c0_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rc_resolve_c0_bg"),
            layout: &resolve_c0_pipeline.get_bind_group_layout(0),
            entries: &[bind(0, &cascade_b_view), bind(1, &resolved_c0_view)],
        });
        let sources = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("visible lights"),
            size: 16 + 64 * 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let peaks = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light peaks"),
            size: 64 * 48,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow rays"),
            layout: &shadow_pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sources.as_entire_binding(),
                },
                bind(1, &sdf_view),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: peaks.as_entire_binding(),
                },
                bind(3, &shadow_view),
            ],
        });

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
                reproj: [0.; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let cascade_uniform_bufs: [wgpu::Buffer; RC_CASCADE_LEVELS as usize] =
            std::array::from_fn(|level_usize| {
                let level = level_usize as u32;
                let (t_start, t_end) = tile_interval(level);
                let u = RadianceCascadeUniform {
                    cascade_index: level,
                    cascade_count: RC_CASCADE_LEVELS,
                    atlas_size: RC_CASCADE_ATLAS_SIZE,
                    scene_size: RC_SCENE_SIZE,
                    t_start,
                    t_end,
                    tile_uv: [1. / 15.; 2],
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
                sampled(4, wgpu::ShaderStages::FRAGMENT),
                sampled(5, wgpu::ShaderStages::FRAGMENT),
                sampled(6, wgpu::ShaderStages::FRAGMENT),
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
                ambient_floor: 0.12,
                ..Zeroable::zeroed()
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            extract_pipeline,
            sdf_pipeline,
            cascade_pipeline,
            resolve_c0_pipeline,
            composite_pipeline,
            cached_views: Default::default(),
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
            _resolved_c0_tex: resolved_c0_tex,
            resolved_c0_view,
            linear_sampler,
            sdf_bg,
            resolve_c0_bg,
            shadow_pipeline,
            peaks_pipeline,
            shadow_bg,
            shadow_view,
            sources,
            peaks,
            history: Default::default(),
            cached_scene_key: Default::default(),
            cached_sdf_key: Default::default(),
            cached_cascade_logical: Default::default(),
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
    /// Returns true if only the resolve ran on previously computed GI.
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
    ) -> bool {
        self.execute_with_scene_counted(
            device,
            queue,
            encoder,
            grid,
            src_scene_view,
            dst_view,
            lighting_view,
            emissive_view,
            use_scene_bounce,
            logical_size,
            gi_intensity,
        )
        .0
    }

    /// Execute the complete 2D Radiance Cascades pipeline and return
    /// `(reused_static_gi, passes_encoded)`, counting every compute and render pass recorded
    /// into `encoder` so Metal's command-buffer budget tracks Radiance Cascades accurately.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_with_scene_counted(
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
    ) -> (bool, usize) {
        let views = [
            src_scene_view.clone(),
            lighting_view.unwrap_or(&self.dummy_black_view).clone(),
            emissive_view.unwrap_or(&self.dummy_black_view).clone(),
        ];
        let mut cache = self.cached_views.lock();
        if grid.reuse_static_gi {
            if let Some((_, _, comp_bg, _)) = cache.as_ref().filter(|entry| entry.0 == views) {
                self.resolve(
                    queue,
                    encoder,
                    dst_view,
                    comp_bg,
                    grid,
                    logical_size,
                    gi_intensity,
                );
                return (true, 1);
            }
        }
        // 1. Upload sub-pixel wall occluder + explicit light grid only when changed.
        let need_scene_upload = {
            let mut last = self.cached_scene_key.lock();
            let hit = grid.scene_key.is_some() && *last == grid.scene_key;
            if !hit {
                *last = grid.scene_key;
            }
            !hit
        };
        if need_scene_upload {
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
        }

        // 1b. Compute pass: combine wall occluders with GPU lighting/emissive/bounce radiance.
        let previous = self.history.lock().replace(History {
            time: grid.time_ms,
            cam: grid.camera_px,
            size: logical_size,
            z: grid.z,
            walls: grid.occluder_cells,
        });
        let mut reproj = [0.; 4];
        if let Some(h) = previous.filter(|h| {
            grid.time_ms > h.time
                && grid.time_ms - h.time < 500.
                && h.z == grid.z
                && h.size == logical_size
                && h.walls == grid.occluder_cells
        }) {
            for i in 0..2 {
                reproj[i] = (grid.camera_px[i] - h.cam[i]) / logical_size[i].max(1.);
            }
            if reproj[0].abs().max(reproj[1].abs()) < 0.25 {
                reproj[2] = 1.;
            }
        }
        let legacy = gi_intensity > 0.
            && grid.lights.is_none()
            && (lighting_view.is_some() || emissive_view.is_some());
        let lights = grid.lights.as_deref().unwrap_or_default();
        let has_active_beams = grid.volumetric_beams
            && lights
                .iter()
                .take(64)
                .any(|l| is_volumetric_beam_cone(l.cone_half_deg));
        if legacy || has_active_beams {
            let mut data = [[0f32; 4]; 1 + 3 * 64];
            data[0] = [
                logical_size[0],
                logical_size[1],
                if legacy {
                    64.
                } else {
                    lights.len().min(64) as f32
                },
                if legacy { 1. } else { 0. },
            ];
            for (i, l) in lights.iter().take(64).enumerate() {
                data[1 + i * 3] = [l.x_px, l.y_px, l.radius_px, l.bulb_r];
                data[2 + i * 3] = encode_beam_color_linear(l.rgb);
                let angle = (l.dir_deg as f32).to_radians();
                if is_volumetric_beam_cone(l.cone_half_deg) {
                    data[3 + i * 3] = [
                        angle.cos(),
                        angle.sin(),
                        (l.cone_half_deg as f32).to_radians().cos(),
                        1.,
                    ];
                }
            }
            queue.write_buffer(&self.sources, 0, bytemuck::cast_slice(&data));
        }
        let ext_u = RadianceExtractUniform {
            reproj,
            has_lighting: u32::from(lighting_view.is_some()),
            has_emissive: u32::from(emissive_view.is_some()),
            use_scene_bounce: u32::from(use_scene_bounce),
            bounce_strength: 1.0,
        };
        queue.write_buffer(&self.extract_uniform_buf, 0, bytemuck::bytes_of(&ext_u));

        if cache.as_ref().is_none_or(|entry| entry.0 != views) {
            let extract_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rc_extract_bg"),
                layout: &self.extract_bgl,
                entries: &[
                    bind(7, &self.resolved_c0_view),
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
            let comp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rc_composite_bg"),
                layout: &self.composite_bgl,
                entries: &[
                    bind(4, &self.extract_view),
                    bind(5, &self.shadow_view),
                    bind(6, &views[2]),
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(src_scene_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.resolved_c0_view),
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

            let peaks_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("peak extraction"),
                layout: &self.peaks_pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.sources.as_entire_binding(),
                    },
                    bind(1, &views[1]),
                    bind(2, &views[2]),
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.peaks.as_entire_binding(),
                    },
                ],
            });
            *cache = Some((views, extract_bg, comp_bg, peaks_bg));
        }
        let (_, extract_bg, comp_bg, peaks_bg) = cache.as_ref().unwrap();
        let mut passes = 0usize;
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_extract_scene_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.extract_pipeline);
            cpass.set_bind_group(0, extract_bg, &[]);
            let groups = RC_SCENE_SIZE.div_ceil(8);
            cpass.dispatch_workgroups(groups, groups, 1);
            passes += 1;
        }

        // 2. Compute pass: jump-flood full distance field from wall opacity alone
        //    (skipped completely when wall occluders & camera offset are unchanged!).
        let need_sdf = {
            let mut last = self.cached_sdf_key.lock();
            let hit = grid.sdf_key.is_some() && *last == grid.sdf_key;
            if !hit {
                *last = grid.sdf_key;
            }
            !hit
        };
        if need_sdf || legacy || has_active_beams {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_sdf_compute"),
                timestamp_writes: None,
            });
            let groups = RC_SCENE_SIZE.div_ceil(8);
            if need_sdf {
                cpass.set_pipeline(&self.sdf_pipeline);
                for bg in &self.sdf_bg {
                    cpass.set_bind_group(0, bg, &[]);
                    cpass.dispatch_workgroups(groups, groups, 1);
                }
            }
            if legacy {
                cpass.set_pipeline(&self.peaks_pipeline);
                cpass.set_bind_group(0, peaks_bg, &[]);
                cpass.dispatch_workgroups(1, 1, 1);
            }
            if has_active_beams {
                cpass.set_pipeline(&self.shadow_pipeline);
                cpass.set_bind_group(0, &self.shadow_bg, &[]);
                cpass.dispatch_workgroups(groups, groups, 1);
            }
            passes += 1;
        }

        // 3. Compute passes: top-down Radiance Cascades raymarching + bilinear merge (3 -> 2 -> 1 -> 0).
        let logical_bits = [logical_size[0].to_bits(), logical_size[1].to_bits()];
        let need_cascade_uniforms = {
            let mut last = self.cached_cascade_logical.lock();
            if *last == Some(logical_bits) {
                false
            } else {
                *last = Some(logical_bits);
                true
            }
        };
        if need_cascade_uniforms {
            let tile_uv = logical_size.map(|v| TILE_LOGICAL.get() / v.max(1.));
            for buf in &self._cascade_uniform_bufs {
                queue.write_buffer(buf, 24, bytemuck::bytes_of(&tile_uv));
            }
        }
        let cascade_groups = RC_CASCADE_ATLAS_SIZE.div_ceil(8);
        for level in (0..RC_CASCADE_LEVELS as usize).rev() {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_cascade_level_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.cascade_pipeline);
            cpass.set_bind_group(0, &self.cascade_bgs[level], &[]);
            cpass.dispatch_workgroups(cascade_groups, cascade_groups, 1);
            passes += 1;
        }

        // 3b. Angularly resolve Cascade 0's 4×4 direction tiles into 128×128 Rgba16Float
        //     once per frame so `fs_radiance_composite` only performs 4 textureLoads per pixel.
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("rc_resolve_cascade0_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.resolve_c0_pipeline);
            cpass.set_bind_group(0, &self.resolve_c0_bg, &[]);
            let resolve_groups = RC_RESOLVED_C0_SIZE.div_ceil(8);
            cpass.dispatch_workgroups(resolve_groups, resolve_groups, 1);
            passes += 1;
        }

        self.resolve(
            queue,
            encoder,
            dst_view,
            comp_bg,
            grid,
            logical_size,
            gi_intensity,
        );
        passes += 1;
        (false, passes)
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        dst_view: &wgpu::TextureView,
        comp_bg: &wgpu::BindGroup,
        grid: &RadianceSceneGrid,
        logical_size: [f32; 2],
        gi_intensity: f32,
    ) {
        // 4. Final Radiance Resolve & GI Composite onto destination world plate.
        let has_active_beams = grid.volumetric_beams
            && grid.lights.as_deref().is_some_and(|ls| {
                ls.iter()
                    .take(64)
                    .any(|l| is_volumetric_beam_cone(l.cone_half_deg))
            });
        let comp_u = RadianceCompositeUniform {
            logical_size,
            atlas_size: RC_CASCADE_ATLAS_SIZE as f32,
            gi_intensity: gi_intensity.clamp(0.0, 1.5),
            ambient_floor: 0.12,
            dust_density: grid.dust_density.clamp(0., 1.),
            camera_px: grid.camera_px,
            time_s: (grid.time_ms * 0.001) as f32,
            beams: u32::from(has_active_beams),
            gi_uv_offset: grid.gi_uv_offset,
        };
        queue.write_buffer(&self.composite_uniform_buf, 0, bytemuck::bytes_of(&comp_u));

        // Cascade 0 always outputs into `cascade_b_view` (level 0 is even).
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
        rpass.set_bind_group(0, comp_bg, &[]);
        rpass.draw(0..4, 0..1);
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
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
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

#[test]
fn cascade_energy_and_reflectance_bounds() {
    let mut t = 1.0_f64;
    let mut energy = 0.;
    let mut end = 0.;
    for level in 0..4 {
        let (start, stop) = tile_interval(level);
        assert_eq!(start, end);
        end = stop;
        for density in [0.0_f64, 0.02, 0.15, 1.] {
            let alpha = 1. - (-density * f64::from(stop - start)).exp();
            energy += t * alpha;
            t *= 1. - alpha;
            assert!((energy + t - 1.).abs() < 1e-12);
            assert!(energy <= 1.0);
        }
    }
    assert_eq!(end, 9.);
    let composite = |base: f64, gi: f64, ao: f64| {
        let headroom = 1. - base;
        base * ao + (base * gi * 0.7 * (0.25 + 0.75 * headroom)).min(headroom)
    };
    for ao in [0.76, 1.] {
        assert_eq!(composite(0., energy, ao), 0.);
        assert!(composite(0.216, energy, ao) < 0.35);
        assert!(composite(1., energy, ao) <= 1.);
    }
    assert_eq!(composite(0.216, 0., 1.), 0.216);
}

#[cfg(test)]
#[test]
fn full_viewport_jump_flood_gpu_time() {
    // Measure just the 8 production dispatches. Do not impose a timing
    // assertion on CI machines, fallback adapters, or cold GPUs.
    let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
        return;
    };
    if !gpu
        .adapter
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        return;
    }
    let (device, queue) = pollster::block_on(gpu.adapter.request_device(
        &wgpu::DeviceDescriptor {
            required_features: wgpu::Features::TIMESTAMP_QUERY,
            ..Default::default()
        },
        None,
    ))
    .unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(crate::render::SHADERS_WGSL.into()),
    });
    let rc = RadianceCascadesPass::new(&device, &shader, wgpu::TextureFormat::Rgba8Unorm);
    const SAMPLES: u32 = 128;
    let stamps = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: None,
        ty: wgpu::QueryType::Timestamp,
        count: SAMPLES * 2,
    });
    let buf = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: SAMPLES as u64 * 16,
            usage,
            mapped_at_creation: false,
        })
    };
    let result = buf(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let staging = buf(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let mut encoder = device.create_command_encoder(&Default::default());
    let grid = build_radiance_scene_grid(
        None,
        &CameraFollow::new(false),
        &[],
        &[
            OccluderRect2D {
                x0: 0.28,
                x1: 0.35,
                y0: 0.,
                y1: 0.8,
            },
            OccluderRect2D {
                x0: 0.61,
                x1: 0.68,
                y0: 0.25,
                y1: 1.,
            },
        ],
        0.,
    );
    let tex = || {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 256,
                    height: 256,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    rc.execute(
        &device,
        &queue,
        &mut encoder,
        &grid,
        &tex(),
        &tex(),
        [480.; 2],
        1.,
    );
    for i in 0..SAMPLES {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &stamps,
                beginning_of_pass_write_index: Some(2 * i),
                end_of_pass_write_index: Some(2 * i + 1),
            }),
        });
        pass.set_pipeline(&rc.sdf_pipeline);
        for bg in &rc.sdf_bg {
            pass.set_bind_group(0, bg, &[]);
            pass.dispatch_workgroups(32, 32, 1);
        }
    }
    encoder.resolve_query_set(&stamps, 0..2 * SAMPLES, &result, 0);
    encoder.copy_buffer_to_buffer(&result, 0, &staging, 0, SAMPLES as u64 * 16);
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    staging
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::Maintain::Wait);
    rx.recv().unwrap().unwrap();
    let bytes = staging.slice(..).get_mapped_range();
    let mut times: Vec<_> = bytemuck::cast_slice::<u8, u64>(&bytes)
        .chunks_exact(2)
        .map(|p| p[1].saturating_sub(p[0]))
        .collect();
    times.sort_unstable();
    let us = |idx: usize| times[idx] as f32 * queue.get_timestamp_period() / 1000.;
    eprintln!(
        "{} JFA 256², 8 jumps, 128 samples: p50 {:.2} µs, p95 {:.2} µs",
        gpu.info.adapter_name,
        us(64),
        us(121)
    );
}

#[cfg(test)]
#[test]
fn carried_visible_light_inherits_gliding_mob_offset() {
    let light = crate::protocol::VisibleLight {
        x_px: 10.0 * 32.0 + 16.0,
        y_px: 10.0 * 32.0 + 16.0,
        radius_px: 96.0,
        bulb_r: 2.0,
        rgb: [255, 220, 160],
        dir_deg: 0,
        cone_half_deg: 35,
    };
    let movers = vec![
        ([10.0 * 32.0 + 16.0, 10.0 * 32.0 + 16.0], [-12.5, 4.0], true),
        ([14.0 * 32.0 + 16.0, 10.0 * 32.0 + 16.0], [8.0, 0.0], false),
    ];
    assert_eq!(match_moving_light_glide(&light, &movers), [-12.5, 4.0]);

    let distant = crate::protocol::VisibleLight {
        x_px: 5.0 * 32.0 + 16.0,
        ..light
    };
    assert_eq!(match_moving_light_glide(&distant, &movers), [0.0, 0.0]);
}

#[cfg(test)]
#[test]
fn volumetric_beam_cone_threshold_excludes_wall_tubes_and_linearizes_srgb() {
    assert!(!is_volumetric_beam_cone(0), "omnidirectional lights have no cone");
    assert!(is_volumetric_beam_cone(25), "narrow flashlight cone renders beam");
    assert!(is_volumetric_beam_cone(65), "65 deg half-angle boundary renders beam");
    assert!(
        !is_volumetric_beam_cone(66),
        "cones wider than 65 deg half-angle must not render volumetric wash"
    );
    assert!(
        !is_volumetric_beam_cone(85),
        "85 deg (170 deg full) wall light tubes must NOT render volumetric beams"
    );
    assert!(!is_volumetric_beam_cone(180));

    let lin = encode_beam_color_linear([128, 64, 255]);
    assert!((lin[0] - 0.21586).abs() < 1e-3, "mid-sRGB red must linearize: {}", lin[0]);
    assert!((lin[1] - 0.05127).abs() < 1e-3, "dark-sRGB green must linearize: {}", lin[1]);
    assert!((lin[2] - 1.0).abs() < 1e-5);
    assert_eq!(lin[3], 1.0);
}

#[cfg(test)]
#[test]
fn radiance_cascades_resolved_c0_and_sdf_cache_keys_execute_cleanly() {
    let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
        return;
    };
    let shader = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(crate::render::SHADERS_WGSL.into()),
        });
    let rc = RadianceCascadesPass::new(&gpu.device, &shader, wgpu::TextureFormat::Rgba8Unorm);
    let make_tex = || {
        gpu.device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 128,
                    height: 128,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let src = make_tex();
    let dst = make_tex();

    let mut grid = build_radiance_scene_grid(
        None,
        &CameraFollow::new(false),
        &[PointLight2D {
            uv: [0.5, 0.5],
            radius_uv: 0.05,
            color: [1.0, 0.6, 0.2],
            intensity: 1.0,
        }],
        &[OccluderRect2D {
            x0: 0.2,
            x1: 0.3,
            y0: 0.2,
            y1: 0.8,
        }],
        0.0,
    );
    grid.scene_key = Some(42);
    grid.sdf_key = Some(99);

    let mut enc = gpu.device.create_command_encoder(&Default::default());
    // Frame 1 populates cached_scene_key=42, cached_sdf_key=99, cached_cascade_logical=[480, 480]
    // and encodes 8 passes: extract + sdf + 4 cascades + resolve_c0 + composite.
    assert_eq!(
        rc.execute_with_scene_counted(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &grid,
            &src,
            &dst,
            None,
            None,
            true,
            [480.0, 480.0],
            1.0,
        ),
        (false, 8)
    );
    assert_eq!(*rc.cached_scene_key.lock(), Some(42));
    assert_eq!(*rc.cached_sdf_key.lock(), Some(99));

    // Frame 2 with identical keys skips scene upload, 8-pass JFA SDF, and cascade uniform writes
    // -> 7 passes (extract + 4 cascades + resolve_c0 + composite).
    grid.time_ms = 100.0;
    assert_eq!(
        rc.execute_with_scene_counted(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &grid,
            &src,
            &dst,
            None,
            None,
            true,
            [480.0, 480.0],
            1.0,
        ),
        (false, 7)
    );

    // Frame 3 reusing static GI encodes strictly the single resolve render pass.
    grid.reuse_static_gi = true;
    assert_eq!(
        rc.execute_with_scene_counted(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &grid,
            &src,
            &dst,
            None,
            None,
            true,
            [480.0, 480.0],
            1.0,
        ),
        (true, 1)
    );
    gpu.queue.submit(Some(enc.finish()));
    gpu.device.poll(wgpu::Maintain::Wait);

    // reset_history must invalidate scene & SDF keys so new rounds always rebuild fresh.
    rc.reset_history();
    assert_eq!(*rc.cached_scene_key.lock(), None);
    assert_eq!(*rc.cached_sdf_key.lock(), None);
}
