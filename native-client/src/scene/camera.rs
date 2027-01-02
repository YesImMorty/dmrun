use crate::protocol::{App, AtomRow, DecodedView};
use crate::scene::animate_state::{
    AnimationState, app_has_any_tracks, protocol_tracks_to_core, sample_core_tracks_for_app,
};
use crate::scene::assets::{DecodedSpriteSheet, HitTestSpriteSheet};
use crate::scene::color::{apply_color_matrix_rgba, parse_color};
use crate::scene::dmi::{dir_to_slot, lookup_state, select_frame_index_with_loop};
use crate::scene::flatten::{
    DrawOp, FlattenAnimCtx, PLANE_MASTER, PlaneHitMode, compute_plane_hit_modes,
    flatten_atom_animated, flatten_atom_with_side_map, is_secondary_map_screen_loc,
    parse_screen_positions,
};
use crate::scene::layer::{
    BACKGROUND_LAYER, EFFECTS_LAYER, SIDE_MAP, compare_draw_ops, infer_side_map, order_grouped_ops,
};
use crate::scene::transform::inverse_point;
use crate::scene::units::{LogicalPx, LogicalVec2, TILE_LOGICAL};
use dmrun_client_core::animate::{CoreAnimTrack, tracks_end_time};
use dmrun_client_core::{parse_screen_positions_for_icon, screen_loc_uses_edge_alignment};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Re-exported from `dmrun-client-core` so Native and Web WASM share the exact same
/// step/throw/trajectory glide interpolation (including `NO_STEPS = -1.0` snap).
pub use dmrun_client_core::glide::{
    StepGlide, StepGlideBefore, compute_step_glide, compute_step_glide_with_authority,
    compute_trajectory_glide, compute_trajectory_glide_for_motion,
    compute_trajectory_glide_with_authority,
};

/// BYOND `map.zoom-mode` presentation filtering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ZoomMode {
    /// Crisp nearest-neighbor scaling (BYOND default `"normal"`).
    #[default]
    Normal,
    /// Fractional nearest-neighbor scaling (`"distort"`, honors `letterbox`).
    Distort,
    /// Bilinear smoothed scaling (`"blur"`).
    Blur,
}

impl ZoomMode {
    pub fn from_dmf(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "distort" => Self::Distort,
            "blur" => Self::Blur,
            _ => Self::Normal,
        }
    }

    pub fn as_dmf_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Distort => "distort",
            Self::Blur => "blur",
        }
    }
}

/// BYOND `MAP` viewport scaling configuration (`icon-size`, `zoom`, `zoom-mode`, `letterbox`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportConfig {
    /// Target pixels per tile (`0` = automatic fit to stage; otherwise explicit tile size, e.g. 32/64).
    pub icon_size: u32,
    /// Explicit zoom multiplier (`0.0` = automatic fit to stage; e.g. `1.0`, `2.0`).
    pub zoom: f32,
    pub zoom_mode: ZoomMode,
    /// Preserve aspect ratio with black letterbox bars (`true` = BYOND default).
    pub letterbox: bool,
    /// Snap automatic scale down to nearest integer (`1x`, `2x`, `3x`, ...) when crisp-pixel mode is active.
    pub integer_crisp: bool,
}

impl Default for ViewportConfig {
    fn default() -> Self {
        Self {
            icon_size: 0,
            zoom: 0.0,
            zoom_mode: ZoomMode::Normal,
            letterbox: true,
            integer_crisp: false,
        }
    }
}

/// Compute the physical presentation sub-rectangle `[x, y, width, height]` inside a `#stage`
/// bounding rect `[stage_x, stage_y, stage_w, stage_h]` honoring BYOND `icon-size`, `zoom`,
/// `zoom-mode`, `letterbox`, and optional crisp integer scaling.
pub fn compute_stage_present_rect(
    stage_px: [u32; 4],
    logical_size: [f32; 2],
    cfg: &ViewportConfig,
) -> [u32; 4] {
    let [sx, sy, sw, sh] = stage_px;
    let lw = logical_size[0].max(1.0);
    let lh = logical_size[1].max(1.0);
    if sw == 0 || sh == 0 {
        return [sx, sy, 0, 0];
    }

    // `letterbox == false` stretches to fill the stage rectangle completely.
    if !cfg.letterbox {
        return [sx, sy, sw, sh];
    }

    let sw_f = sw as f32;
    let sh_f = sh as f32;
    let fit_scale = (sw_f / lw).min(sh_f / lh);

    // Explicit `zoom > 0` or `icon_size > 0` takes precedence; otherwise auto-fit to stage.
    let raw_scale = if cfg.zoom > 0.0 && cfg.zoom.is_finite() {
        cfg.zoom.min(fit_scale.max(cfg.zoom))
    } else if cfg.icon_size > 0 {
        cfg.icon_size as f32 / TILE_LOGICAL.get()
    } else {
        fit_scale
    };

    let scale = if cfg.integer_crisp && raw_scale >= 1.0 && cfg.zoom <= 0.0 && cfg.icon_size == 0 {
        raw_scale.floor().max(1.0)
    } else {
        raw_scale.max(0.05)
    };

    let dst_w = (lw * scale).round().clamp(1.0, sw_f) as u32;
    let dst_h = (lh * scale).round().clamp(1.0, sh_f) as u32;
    let ox = sx + (sw.saturating_sub(dst_w)) / 2;
    let oy = sy + (sh.saturating_sub(dst_h)) / 2;
    [ox, oy, dst_w, dst_h]
}

/// Preserve the departing camera strip from the previous view while the camera glides smoothly,
/// matching `client/src/view.ts::departingViewEdge` 1:1.
///
/// Requires at least one shared turf between `prev_atoms` and `next.atoms` so z-level transitions
/// never leak stale tiles from the previous z-level.
pub fn departing_view_edge(
    prev_atoms: &[AtomRow],
    next: &DecodedView,
    ox: f32,
    oy: f32,
    edge_forget: &[(i32, i32)],
) -> Vec<AtomRow> {
    departing_view_edge_chained(prev_atoms, &[], next, ox, oy, edge_forget)
}

fn departing_view_edge_chained(
    prev_atoms: &[AtomRow],
    extra_prev: &[AtomRow],
    next: &DecodedView,
    ox: f32,
    oy: f32,
    edge_forget: &[(i32, i32)],
) -> Vec<AtomRow> {
    if (prev_atoms.is_empty() && extra_prev.is_empty()) || (ox.abs() < 1e-3 && oy.abs() < 1e-3) {
        return Vec::new();
    }
    let current: HashSet<u64> = next.atoms.iter().map(|a| a.id).collect();
    let has_shared_turf = prev_atoms
        .iter()
        .chain(extra_prev.iter())
        .any(|a| a.rank == 0 && a.loc.is_none() && current.contains(&a.id));
    if !has_shared_turf {
        return Vec::new();
    }

    let tile = TILE_LOGICAL.get();
    let left = next.cx - next.rx;
    let right = next.cx + next.rx;
    let bottom = next.cy - next.ry;
    let top = next.cy + next.ry;

    let old_left = left - (ox.max(0.0) / tile).ceil() as i32;
    let old_right = right + ((-ox).max(0.0) / tile).ceil() as i32;
    let old_bottom = bottom - (oy.max(0.0) / tile).ceil() as i32;
    let old_top = top + ((-oy).max(0.0) / tile).ceil() as i32;

    let revoked: HashSet<(i32, i32)> = edge_forget.iter().copied().collect();
    let mut seen: HashSet<u64> = HashSet::with_capacity((prev_atoms.len() + extra_prev.len()).min(128));
    prev_atoms
        .iter()
        .chain(extra_prev.iter())
        .filter(|a| {
            !current.contains(&a.id)
                && !revoked.contains(&(a.x, a.y))
                && (a.x < left || a.x > right || a.y < bottom || a.y > top)
                && a.x >= old_left
                && a.x <= old_right
                && a.y >= old_bottom
                && a.y <= old_top
                && seen.insert(a.id)
        })
        .cloned()
        .collect()
}

/// Tracks per-atom glides and smooth camera follow for the player's eye.
#[derive(Debug)]
pub struct CameraFollow {
    pub cx: i32,
    pub cy: i32,
    pub cz: Option<i32>,
    pub rx: i32,
    pub ry: i32,
    pub eye_step: [f32; 2],
    /// Static `client.pixel_x + pixel_w`, `client.pixel_y + pixel_z` camera offset (peering / camera shake).
    pub eye_pixel: [f32; 2],
    pub eye_glide: Option<StepGlide>,
    mount: Option<u64>,
    pub smooth_camera: bool,
    initialized: bool,
    eye_id: Option<u64>,
    mob_id: Option<u64>,
    /// Active `animate(client, pixel_x=..., pixel_y=..., ...)` tracks from the latest view frame.
    client_anim: Vec<CoreAnimTrack>,
    last_view_wt: Option<f64>,
    anchor_wt: Option<f64>,
    anchor_now_ms: f64,
    /// Tracked per-atom position `(x, y, step, vis_px, vis_py, has_anim)`.
    atom_positions: HashMap<u64, (i32, i32, [f32; 2], f32, f32, bool)>,
    /// Double-buffered scratch map swapped with `atom_positions` each view tick to avoid reallocs.
    next_atom_positions: HashMap<u64, (i32, i32, [f32; 2], f32, f32, bool)>,
    /// Sparse map of atoms currently having non-zero `(step_x, step_y)` (typically 0..2 entries).
    atom_steps: HashMap<u64, [f32; 2]>,
    /// O(1) register fast-path when exactly one atom has a non-zero `step` (solo walking).
    single_step: Option<(u64, [f32; 2])>,
    atom_glides: HashMap<u64, StepGlide>,
    /// O(1) register fast-path when exactly one atom has an active/recent glide.
    single_glide: Option<(u64, StepGlide)>,
    atom_moved_until_ms: HashMap<u64, f64>,
    prev_atoms: Vec<AtomRow>,
    departing_atoms: Vec<AtomRow>,
}

impl Default for CameraFollow {
    fn default() -> Self {
        Self::new(true)
    }
}

impl CameraFollow {
    pub fn new(smooth_camera: bool) -> Self {
        Self {
            cx: 0,
            cy: 0,
            cz: None,
            rx: 7,
            ry: 7,
            eye_step: [0.0, 0.0],
            eye_pixel: [0.0, 0.0],
            eye_glide: None,
            mount: None,
            smooth_camera,
            initialized: false,
            eye_id: None,
            mob_id: None,
            client_anim: Vec::new(),
            last_view_wt: None,
            anchor_wt: None,
            anchor_now_ms: 0.0,
            atom_positions: HashMap::new(),
            next_atom_positions: HashMap::new(),
            atom_steps: HashMap::new(),
            single_step: None,
            atom_glides: HashMap::new(),
            single_glide: None,
            atom_moved_until_ms: HashMap::new(),
            prev_atoms: Vec::new(),
            departing_atoms: Vec::new(),
        }
    }

    /// Lightweight snapshot for off-thread rendering (`WgpuCompositor`).
    ///
    /// Copies all camera, glide, step, and departing-edge state read during frame rendering
    /// while skipping the diff-tracking history (`atom_positions`, `next_atom_positions`,
    /// `prev_atoms`) that is only mutated by `on_view*` on the UI/network thread.
    pub fn clone_for_render(&self) -> Self {
        Self {
            cx: self.cx,
            cy: self.cy,
            cz: self.cz,
            rx: self.rx,
            ry: self.ry,
            eye_step: self.eye_step,
            eye_pixel: self.eye_pixel,
            eye_glide: self.eye_glide,
            mount: self.mount,
            smooth_camera: self.smooth_camera,
            initialized: self.initialized,
            eye_id: self.eye_id,
            mob_id: self.mob_id,
            client_anim: self.client_anim.clone(),
            last_view_wt: self.last_view_wt,
            anchor_wt: self.anchor_wt,
            anchor_now_ms: self.anchor_now_ms,
            atom_positions: HashMap::new(),
            next_atom_positions: HashMap::new(),
            atom_steps: self.atom_steps.clone(),
            single_step: self.single_step,
            atom_glides: self.atom_glides.clone(),
            single_glide: self.single_glide,
            atom_moved_until_ms: self.atom_moved_until_ms.clone(),
            prev_atoms: Vec::new(),
            departing_atoms: self.departing_atoms.clone(),
        }
    }

    /// Update camera & atom glide tracks from a newly arrived `DecodedView`.
    ///
    /// Matches `client/src/main.ts::startGlides`: when `eye_id` (or `mob_id`) is
    /// present in `view.atoms`, the camera adopts the exact same `StepGlide` as
    /// the eye atom so `gx - cam.x == 0` at every instant (zero backwards sliding
    /// on both gliding mobs and `NO_STEPS == -1` ghosts).
    pub fn on_view(&mut self, view: &DecodedView, now_ms: f64) {
        self.on_view_with_edge_forget(view, now_ms, &[]);
    }

    /// Extended [`on_view`] accepting optional `edge_forget` tile coordinates so
    /// [`departing_view_edge`] drops newly occluded border tiles cleanly.
    pub fn on_view_with_edge_forget(
        &mut self,
        view: &DecodedView,
        now_ms: f64,
        edge_forget: &[(i32, i32)],
    ) {
        let prev = std::mem::take(&mut self.prev_atoms);
        self.on_view_impl(&prev, view, now_ms, edge_forget);
        if self.smooth_camera {
            self.prev_atoms = view.atoms.clone();
        }
    }

    /// Zero-clone variant of [`on_view_with_edge_forget`] for callers that already retain the
    /// previous `DecodedView`: borrows `prev_atoms` directly and avoids deep-cloning `view.atoms`
    /// on every 20 Hz tick.
    pub fn on_view_with_edge_forget_and_prev(
        &mut self,
        prev_atoms: &[AtomRow],
        view: &DecodedView,
        now_ms: f64,
        edge_forget: &[(i32, i32)],
    ) {
        if !self.prev_atoms.is_empty() {
            self.prev_atoms.clear();
        }
        self.on_view_impl(prev_atoms, view, now_ms, edge_forget);
    }

    fn on_view_impl(
        &mut self,
        prev_atoms: &[AtomRow],
        view: &DecodedView,
        now_ms: f64,
        edge_forget: &[(i32, i32)],
    ) {
        let tick_ms = (view.tl * 100.0).clamp(16.0, 250.0);
        let authority_time_ms = view.wt.filter(|w| w.is_finite()).map(|w| w * 100.0);
        let tile = TILE_LOGICAL.get();
        let new_rx = view.rx.max(1);
        let new_ry = view.ry.max(1);
        let new_eye_step = view.eye_step_frac.or(view.eye_step).unwrap_or([0.0, 0.0]);

        let z_changed = self.cz.is_some() && view.cz.is_some() && self.cz != view.cz;
        let eye_changed =
            self.initialized && (self.eye_id != view.eye_id || self.mob_id != view.mob_id);
        let view_resized = self.initialized && (self.rx != new_rx || self.ry != new_ry);
        let target_eye_id_pre = view.eye_id.or(view.mob_id);
        let eye_fast_glide = view.eye_glide.is_some_and(|g| g >= 16.0)
            || target_eye_id_pre.is_some_and(|eid| {
                view.atoms
                    .iter()
                    .find(|a| a.id == eid && a.loc.is_none())
                    .and_then(|a| a.glide)
                    .is_some_and(|g| g >= 16.0)
            });
        // On high-RTT WAN links (~450 ms), TCP retransmit bursts frequently coalesce 2-3 walking
        // tiles (or up to 4 tiles during fast ghost movement) into a single delivered view delta on
        // the same Z-level and eye. Glide those bursts smoothly while keeping real teleports (>3/4
        // tiles, cross-Z, eye switch, or NO_STEPS = -1) snapping immediately.
        let same_eye_same_z =
            view.cz == self.cz && self.eye_id == view.eye_id && self.mob_id == view.mob_id;
        // Remote tile-stepped eyes (e.g. AI `/mob/camera/ai_eye`) snap immediately on any
        // multi-tile jump (double-click / camera jump) instead of gliding 2-4 tiles slowly.
        let is_remote_tile_eye = view.eye_id.is_some()
            && view.mob_id.is_some()
            && view.eye_id != view.mob_id
            && new_eye_step == [0.0, 0.0]
            && self.eye_step == [0.0, 0.0];
        // A separate eye may follow its mob on another z level. The mob is
        // then a movable projected through the center turf, not an atom row.
        // Keep its stride instead of applying the free camera speed floor.
        let projected_mob = view.mob_id.filter(|&id| {
            is_remote_tile_eye
                && view.atoms.iter().any(|row| {
                    row.loc.is_none() && row.x == view.cx && row.y == view.cy
                        && row.app.o.iter().chain(&row.app.u).flatten().any(|a| {
                            a.vi == Some(id) && a.gs.is_some_and(|g| g > 0.0)
                                && a.x.unwrap_or(0.0) == 0.0 && a.y.unwrap_or(0.0) == 0.0
                        })
                })
                && !view.atoms.iter().any(|row| row.loc.is_none() && row.id == id)
        });
        let camera_stride = |stride: f32| {
            if !is_remote_tile_eye {
                stride
            } else if stride <= 0.0 {
                -1.0
            } else if projected_mob.is_some() {
                stride
            } else {
                stride.max(16.0)
            }
        };
        let max_smooth_step = if is_remote_tile_eye {
            1
        } else if same_eye_same_z {
            if eye_fast_glide { 4 } else { 3 }
        } else if eye_fast_glide {
            2
        } else {
            1
        };
        let teleported = self.initialized
            && ((view.cx - self.cx).abs() > max_smooth_step
                || (view.cy - self.cy).abs() > max_smooth_step);
        let snap = !self.initialized
            || !self.smooth_camera
            || z_changed
            || eye_changed
            || view_resized
            || teleported
            || view.atoms.is_empty();

        let prev_cx = self.cx;
        let prev_cy = self.cy;
        let prev_eye_step = self.eye_step;

        if snap {
            self.eye_glide = None;
            self.atom_glides.clear();
            self.single_glide = None;
            self.atom_positions.clear();
            self.atom_steps.clear();
            self.single_step = None;
            self.atom_moved_until_ms.clear();
            self.departing_atoms.clear();
        }

        let target_eye_id = view.eye_id.or(view.mob_id);
        let mount_id = if view.eye_id.is_some() && view.eye_id == view.mob_id {
            view.eye_mount
        } else {
            None
        };

        self.mount = mount_id;
        let mut next_positions = std::mem::take(&mut self.next_atom_positions);
        next_positions.clear();
        if next_positions.capacity() < view.atoms.len() {
            next_positions.reserve(view.atoms.len() - next_positions.capacity());
        }
        let mut eye_atom_present = false;
        self.atom_steps.clear();
        for atom in &view.atoms {
            // Skip image-attached rows (their position follows their `loc` target).
            if atom.loc.is_some() {
                continue;
            }
            if target_eye_id == Some(atom.id) {
                eye_atom_present = true;
            }
            let step = if Some(atom.id) == target_eye_id {
                view.eye_step_frac.or_else(|| atom.effective_step())
            } else {
                atom.effective_step()
            }
            .unwrap_or_default();
            if step != [0.0; 2] {
                self.atom_steps.insert(atom.id, step);
            }
            // `app.x` / `app.y` already include `step`; subtract `step` to isolate pure visual pixel offset.
            let vis_px = atom.effective_px().unwrap_or(0.0) + atom.app.w.unwrap_or(0.0) - step[0];
            let vis_py = atom.effective_py().unwrap_or(0.0) + atom.app.z.unwrap_or(0.0) - step[1];
            let has_anim = atom.app.an.as_ref().is_some_and(|tracks| !tracks.is_empty());
            let is_eye = target_eye_id == Some(atom.id);
            if !snap && mount_id != Some(atom.id) {
                let raw_glide = atom.glide
                    .or(if is_eye { view.eye_glide } else { None })
                    .unwrap_or(0.0);
                let glide_size = if is_eye { camera_stride(raw_glide) } else { raw_glide };
                if glide_size < 0.0 {
                    // BYOND NO_STEPS (-1): snap immediately (ghosts, projectiles, etc.).
                    self.atom_glides.remove(&atom.id);
                } else if is_eye && !self.atom_positions.contains_key(&atom.id) {
                    // A private/omitted eye becoming visible again is the same
                    // camera. Transfer its in-flight glide even on a stationary tick.
                    let dx = (prev_cx - atom.x) as f32 + (prev_eye_step[0] - step[0]) / tile;
                    let dy = (prev_cy - atom.y) as f32 + (prev_eye_step[1] - step[1]) / tile;
                    let glide = if dx.abs() > 1e-4 || dy.abs() > 1e-4 {
                        compute_step_glide_with_authority(
                            self.eye_glide, dx, dy, glide_size, tick_ms, now_ms, authority_time_ms,
                        )
                    } else {
                        self.eye_glide
                    };
                    if let Some(g) = glide {
                        self.atom_glides.insert(atom.id, g);
                    }
                } else if let Some(&(old_x, old_y, old_step, old_vpx, old_vpy, old_anim)) =
                    self.atom_positions.get(&atom.id)
                {
                    let world_dx = (old_x - atom.x) as f32 + (old_step[0] - step[0]) / tile;
                    let world_dy = (old_y - atom.y) as f32 + (old_step[1] - step[1]) / tile;
                    let world_moved = world_dx.abs() > 1e-4 || world_dy.abs() > 1e-4;
                    let mut dx = world_dx;
                    let mut dy = world_dy;
                    // For non-eye movables (items, crates, furniture, other mobs) without an active
                    // DM `animate()` track, smoothly glide small within-tile `pixel_x`/`pixel_y`
                    // drops and nudges alongside tile movement.
                    let use_trajectory = !is_eye && atom.rank > 0;
                    let dpx = old_vpx - vis_px;
                    let dpy = old_vpy - vis_py;
                    let vis_changed = dpx.abs() > 1e-4 || dpy.abs() > 1e-4;
                    if use_trajectory && !old_anim && !has_anim {
                        if dpx.abs() <= tile && dpy.abs() <= tile {
                            dx += dpx / tile;
                            dy += dpy / tile;
                        } else if !world_moved {
                            // Large visual pixel snap (>1 tile) on a stationary atom: clear stale glide.
                            self.atom_glides.remove(&atom.id);
                        }
                    } else if !world_moved && vis_changed && has_anim {
                        // DM `animate()` took ownership of this stationary atom's visual offsets.
                        self.atom_glides.remove(&atom.id);
                    }
                    if world_moved {
                        self.atom_moved_until_ms
                            .insert(atom.id, now_ms + tick_ms * 1.6);
                    }
                    if dx.abs() > 1e-4 || dy.abs() > 1e-4 {
                        let prev = self.atom_glides.get(&atom.id).copied();
                        let next_glide = if use_trajectory {
                            compute_trajectory_glide_for_motion(
                                prev,
                                dx,
                                dy,
                                glide_size,
                                tick_ms,
                                now_ms,
                                authority_time_ms,
                                !world_moved,
                            )
                        } else {
                            compute_step_glide_with_authority(
                                prev,
                                dx,
                                dy,
                                glide_size,
                                tick_ms,
                                now_ms,
                                authority_time_ms,
                            )
                        };
                        if let Some(g) = next_glide {
                            self.atom_glides.insert(atom.id, g);
                        } else {
                            self.atom_glides.remove(&atom.id);
                        }
                    }
                }
            }
            next_positions.insert(atom.id, (atom.x, atom.y, step, vis_px, vis_py, has_anim));
        }

        if !snap {
            if let Some(eid) = target_eye_id.filter(|_| eye_atom_present) {
                // Lock camera glide directly to the eye atom's active glide (never copy expired state).
                self.eye_glide = self
                    .atom_glides
                    .get(&eid)
                    .copied()
                    .filter(|g| g.is_active(now_ms));
            } else {
                // Eye atom omitted from `view.atoms`: compute camera glide from view center delta.
                let dx = (prev_cx - view.cx) as f32 + (prev_eye_step[0] - new_eye_step[0]) / tile;
                let dy = (prev_cy - view.cy) as f32 + (prev_eye_step[1] - new_eye_step[1]) / tile;
                if dx.abs() > 1e-4 || dy.abs() > 1e-4 {
                    let glide_size = camera_stride(view.eye_glide.unwrap_or(0.0));
                    if glide_size < 0.0 {
                        // Remote tile-stepped camera eyes with unset/zero glide snap immediately
                        // rather than lagging ~450 ms on a fallback 4 px/tick synthetic glide.
                        self.eye_glide = None;
                    } else {
                        self.eye_glide = compute_step_glide_with_authority(
                            self.eye_glide,
                            dx,
                            dy,
                            glide_size,
                            tick_ms,
                            now_ms,
                            authority_time_ms,
                        );
                    }
                } else if self.eye_glide.is_some_and(|g| {
                    now_ms - g.t0_ms
                        > g.duration_ms + dmrun_client_core::glide::MAX_STEP_INTERVAL_MS
                }) {
                    self.eye_glide = None;
                }
            }

            // Both a mount and a centered projection must follow the resolved
            // camera glide, even when the server omits the eye row.
            if let Some(mid) = mount_id.filter(|id| next_positions.contains_key(id)).or(projected_mob) {
                if let Some(g) = self.eye_glide.filter(|g| g.is_active(now_ms)) {
                    self.atom_glides.insert(mid, g);
                } else {
                    self.atom_glides.remove(&mid);
                }
            }

            // Retain departing edge strip while the camera is actively gliding.
            //
            // Sign convention (matching `client/src/main.ts::updateGlides` + `view.ts::departingViewEdge`):
            // `cam_off = eye_glide + new_eye_step` is the camera's offset *from* the new center
            // toward the old center (e.g. stepping South `cy: 100 -> 99` gives `cam_y = +32`,
            // meaning the old TOP row `top + 1 = 107` is still visible). `departing_view_edge`
            // takes world-shift `(-cam_x, -cam_y)` so `old_top = top + ceil(max(0, +cam_y) / 32)`.
            // Also chain existing `self.departing_atoms` with `self.prev_atoms` so non-moving
            // server ticks arriving mid-glide (every 50ms) never wipe the departing strip early!
            let [gx, gy] = self.eye_glide.map_or([0.0, 0.0], |g| g.sample(now_ms));
            let cam_x = gx + new_eye_step[0];
            let cam_y = gy + new_eye_step[1];
            if cam_x.abs() > 1e-3 || cam_y.abs() > 1e-3 {
                self.departing_atoms = departing_view_edge_chained(
                    prev_atoms,
                    &self.departing_atoms,
                    view,
                    -cam_x,
                    -cam_y,
                    edge_forget,
                );
            } else {
                self.departing_atoms.clear();
            }
        }

        self.initialized = true;
        self.cx = view.cx;
        self.cy = view.cy;
        self.cz = view.cz;
        self.rx = new_rx;
        self.ry = new_ry;
        self.eye_id = view.eye_id;
        self.mob_id = view.mob_id;
        self.eye_step = new_eye_step;
        self.eye_pixel = view.eye_pixel;
        self.client_anim = view
            .client_anim
            .as_deref()
            .map(protocol_tracks_to_core)
            .unwrap_or_default();
        if let Some(wt) = view.wt.filter(|w| w.is_finite()) {
            if self.last_view_wt != Some(wt) {
                self.last_view_wt = Some(wt);
                self.anchor_wt = Some(wt);
                self.anchor_now_ms = now_ms;
            }
        }
        let old_positions = std::mem::replace(&mut self.atom_positions, next_positions);
        self.next_atom_positions = old_positions;
        // Retain recently finished glides for up to `MAX_STEP_INTERVAL_MS` so server
        // `authority_time_ms` cadence history survives minor WAN jitter & non-moving intermediate
        // ticks; all active-state queries (`is_active`, `has_active_glides`, `sample`) ignore
        // expired glides cleanly.
        let cadence_keep_ms = dmrun_client_core::glide::MAX_STEP_INTERVAL_MS;
        self.atom_glides.retain(|id, g| {
            (self.atom_positions.contains_key(id) || Some(*id) == projected_mob)
                && now_ms - g.t0_ms <= g.duration_ms + cadence_keep_ms
        });
        self.single_glide = if self.atom_glides.len() == 1 {
            self.atom_glides.iter().next().map(|(&id, &g)| (id, g))
        } else {
            None
        };
        self.single_step = if self.atom_steps.len() == 1 {
            self.atom_steps.iter().next().map(|(&id, &s)| (id, s))
        } else {
            None
        };
        self.atom_moved_until_ms
            .retain(|id, until| self.atom_positions.contains_key(id) && *until > now_ms);
    }

    /// Atoms retained along the departing viewport edge during smooth camera glides.
    pub fn departing_atoms(&self, now_ms: f64) -> &[AtomRow] {
        if self.smooth_camera && self.eye_glide.is_some_and(|g| g.is_active(now_ms)) {
            &self.departing_atoms
        } else {
            &[]
        }
    }

    /// Returns `true` while `id` is actively gliding due to world movement or moved within the
    /// recent tick window (drives BYOND DMI `movement = 1` sprite states). Pure within-tile
    /// `pixel_x`/`pixel_y` nudges (`pixel_only == true`) never trigger `movement = 1` flicker.
    #[inline]
    pub fn is_atom_moving(&self, id: u64, now_ms: f64) -> bool {
        if self.smooth_camera
            && self
                .atom_glides
                .get(&id)
                .is_some_and(|g| !g.pixel_only && g.is_active(now_ms))
        {
            return true;
        }
        self.atom_moved_until_ms
            .get(&id)
            .is_some_and(|&until| now_ms < until)
    }

    /// Logical view dimensions `(2*rx+1) * 32 × (2*ry+1) * 32`.
    pub fn logical_view_size(&self) -> LogicalVec2 {
        let tile = TILE_LOGICAL.get();
        LogicalVec2::new(
            (2 * self.rx + 1) as f32 * tile,
            (2 * self.ry + 1) as f32 * tile,
        )
    }

    /// Synchronize the camera's interpolated `world.time` clock anchor from a `clock` packet.
    pub fn sync_clock(&mut self, wt: f64, now_ms: f64) {
        if wt.is_finite() {
            self.last_view_wt = Some(wt);
            self.anchor_wt = Some(wt);
            self.anchor_now_ms = now_ms;
        }
    }

    /// Estimate the server `world.time` (deciseconds) corresponding to client monotonic `now_ms`.
    #[inline]
    pub fn estimated_world_time(&self, now_ms: f64) -> f64 {
        if let Some(wt) = self.anchor_wt {
            wt + (now_ms - self.anchor_now_ms).max(0.0) / 100.0
        } else {
            now_ms / 100.0
        }
    }

    /// Sample the current `client.pixel_x`/`pixel_y` peering offset at `time_ds` (deciseconds),
    /// smoothly evaluating any active `animate(client, ...)` tracks (e.g. `SINE_EASING` peering).
    pub fn sample_client_pixel(&self, time_ds: f64) -> [f32; 2] {
        if self.client_anim.is_empty() {
            return self.eye_pixel;
        }
        let mut has_x = false;
        let mut has_y = false;
        let mut has_w = false;
        let mut has_z = false;
        for tr in &self.client_anim {
            for step in &tr.st {
                for (key, _, _) in &step.v {
                    match key.as_str() {
                        "x" => has_x = true,
                        "y" => has_y = true,
                        "w" => has_w = true,
                        "z" => has_z = true,
                        _ => {}
                    }
                }
            }
        }
        let base_x = if has_w && !has_x { 0.0 } else { self.eye_pixel[0] };
        let base_y = if has_z && !has_y { 0.0 } else { self.eye_pixel[1] };
        let base_w = if has_w && !has_x { self.eye_pixel[0] } else { 0.0 };
        let base_z = if has_z && !has_y { self.eye_pixel[1] } else { 0.0 };
        let base_app = App {
            x: Some(base_x),
            y: Some(base_y),
            w: Some(base_w),
            z: Some(base_z),
            ..Default::default()
        };
        let Some(sampled) = sample_core_tracks_for_app(&self.client_anim, None, &base_app, time_ds)
        else {
            return self.eye_pixel;
        };
        let px = sampled.pixel_x.unwrap_or(base_x);
        let py = sampled.pixel_y.unwrap_or(base_y);
        let pw = sampled.pixel_w.unwrap_or(base_w);
        let pz = sampled.pixel_z.unwrap_or(base_z);
        [px + pw, py + pz]
    }

    /// Returns `true` while `client.pixel_x`/`pixel_y` has an active `animate(client, ...)` track.
    #[inline]
    pub fn has_active_client_anim(&self, time_ds: f64) -> bool {
        !self.client_anim.is_empty() && tracks_end_time(&self.client_anim, None) > time_ds
    }

    /// Eye movement glide + `eye_step` offset (excluding `client.pixel_x`/`pixel_y` peering shift).
    #[inline]
    pub fn eye_movement_offset(&self, now_ms: f64) -> LogicalVec2 {
        let [gx, gy] = self
            .eye_glide
            .filter(|_| self.smooth_camera)
            .map_or([0.; 2], |g| g.sample(now_ms));
        LogicalVec2::new(gx + self.eye_step[0], gy + self.eye_step[1])
    }

    /// Effective world camera offset in logical pixels at `(now_ms, time_ds)`:
    /// `eye_glide + eye_step + sample_client_pixel(time_ds)`. World sprites shift by `(-x, -y)`.
    pub fn camera_offset_at(&self, now_ms: f64, time_ds: f64) -> LogicalVec2 {
        let mov = self.eye_movement_offset(now_ms);
        let [cpx, cpy] = self.sample_client_pixel(time_ds);
        LogicalVec2::new(mov.x.get() + cpx, mov.y.get() + cpy)
    }

    /// Current camera sub-pixel glide + peering offset in logical pixels at `now_ms`.
    pub fn camera_offset(&self, now_ms: f64) -> LogicalVec2 {
        self.camera_offset_at(now_ms, self.estimated_world_time(now_ms))
    }

    /// Fast check whether any atom has per-atom glide or pixel-step motion on this frame.
    #[inline]
    pub(crate) fn has_dynamic_atom_motion(&self) -> bool {
        (self.smooth_camera && !self.atom_glides.is_empty()) || !self.atom_steps.is_empty()
    }

    /// Step pixels are already in the draw op. Include them in the relative
    /// motion before raster rounding, then remove them to avoid counting twice.
    #[inline]
    pub(crate) fn atom_step(&self, id: u64) -> [f32; 2] {
        if let Some((sid, step)) = self.single_step {
            return if id == sid { step } else { [0.0; 2] };
        }
        if self.atom_steps.is_empty() {
            return [0.0; 2];
        }
        self.atom_steps.get(&id).copied().unwrap_or([0.0; 2])
    }

    /// Current glide pixel offset for a given atom ID.
    #[inline]
    pub fn atom_offset(&self, id: u64, now_ms: f64) -> [f32; 2] {
        if !self.smooth_camera {
            return [0.0, 0.0];
        }
        if let Some((gid, g)) = self.single_glide {
            return if id == gid { g.sample(now_ms) } else { [0.0, 0.0] };
        }
        if self.atom_glides.is_empty() {
            return [0.0, 0.0];
        }
        self.atom_glides
            .get(&id)
            .map_or([0.0, 0.0], |g| g.sample(now_ms))
    }

    /// Returns `true` if `atom_glides` holds a vertical glide for `id`, meaning its
    /// BYOND `SIDE_MAP` row can shift away from its destination tile while gliding.
    #[inline]
    pub fn has_vertical_glide(&self, id: u64) -> bool {
        if !self.smooth_camera {
            return false;
        }
        self.atom_glides
            .get(&id)
            .is_some_and(|g| g.oy != 0.0 || g.dy != 0.0 || g.my != 0.0)
    }

    /// Returns `true` if either the camera eye or any visible atom is actively gliding at `now_ms`.
    #[inline]
    pub fn has_active_glides(&self, now_ms: f64) -> bool {
        if !self.smooth_camera {
            return false;
        }
        if self.eye_glide.is_some_and(|g| g.is_active(now_ms)) {
            return true;
        }
        self.atom_glides.values().any(|g| g.is_active(now_ms))
    }

    /// Convert a logical bottom-left canvas coordinate (`+Y` up) into BYOND world pixel position
    /// using an explicit `time_ds` for `client_anim` sampling. HUD (`op.abs`) remains pinned.
    pub fn sprite_logical_pos_at(&self, op: &DrawOp, now_ms: f64, time_ds: f64) -> [f32; 2] {
        if let Some([ax, ay]) = op.abs {
            return [ax + op.px, ay + op.py];
        }
        let tile = TILE_LOGICAL.get();
        let cam = self.camera_offset_at(now_ms, time_ds);
        let [gx, gy] = self.atom_offset(op.id, now_ms);
        let x = ((op.tx - (self.cx - self.rx)) as f32) * tile + op.px + gx - cam.x.get();
        let y = ((op.ty - (self.cy - self.ry)) as f32) * tile + op.py + gy - cam.y.get();
        [x, y]
    }

    /// Convert a logical bottom-left canvas coordinate (`+Y` up) into BYOND world pixel position.
    pub fn sprite_logical_pos(&self, op: &DrawOp, now_ms: f64) -> [f32; 2] {
        self.sprite_logical_pos_at(op, now_ms, self.estimated_world_time(now_ms))
    }

    /// Interpolated eye center in grid tile coordinates (`[0..2*rx+1, 0..2*ry+1]`).
    /// Tracks smooth eye & camera step glides at sub-pixel precision (never shifted by peering `client.pixel_x/y`).
    #[inline]
    pub fn eye_grid_pos(&self, now_ms: f64) -> [f32; 2] {
        let tile = TILE_LOGICAL.get();
        let mov = self.eye_movement_offset(now_ms);
        [
            (self.rx as f32) + 0.5 + mov.x.get() / tile,
            (self.ry as f32) + 0.5 + mov.y.get() / tile,
        ]
    }

    /// Interpolated eye center in normalized viewport UV `[0..1, 0..1]` (`+Y` up).
    /// Stays locked to the actual smoothly-gliding eye sprite position rather than snapping by `-cam_off`.
    #[inline]
    pub fn eye_viewport_uv(&self, view: Option<&DecodedView>, now_ms: f64) -> [f32; 2] {
        let logical = self.logical_view_size();
        let lw = logical.x.get().max(1.0);
        let lh = logical.y.get().max(1.0);
        let tile = TILE_LOGICAL.get();
        let cam = self.camera_offset(now_ms);
        if let Some(v) = view {
            if let Some(eid) = v.eye_id.or(v.mob_id) {
                if let Some(atom) = v.atoms.iter().find(|a| a.id == eid && a.loc.is_none()) {
                    let [gx, gy] = self.atom_offset(atom.id, now_ms);
                    let step = atom.effective_step().unwrap_or([0.0, 0.0]);
                    let px = ((atom.x - (self.cx - self.rx)) as f32) * tile
                        + step[0]
                        + gx
                        - cam.x.get()
                        + tile * 0.5;
                    let py = ((atom.y - (self.cy - self.ry)) as f32) * tile
                        + step[1]
                        + gy
                        - cam.y.get()
                        + tile * 0.5;
                    return [(px / lw).clamp(0.0, 1.0), (py / lh).clamp(0.0, 1.0)];
                }
            }
        }
        let [cpx, cpy] = self.sample_client_pixel(self.estimated_world_time(now_ms));
        [
            (((self.rx as f32 + 0.5) * tile - cpx) / lw).clamp(0.0, 1.0),
            (((self.ry as f32 + 0.5) * tile - cpy) / lh).clamp(0.0, 1.0),
        ]
    }
}

/// BYOND `mob.sight` vision bitmask flags matching `client/src/sight-shade.ts`.
pub const SEE_MOBS: u32 = 4;
pub const SEE_OBJS: u32 = 8;
pub const SEE_TURFS: u32 = 16;
pub const SEE_THRU: u32 = 512;

/// Returns `true` when the eye has full X-ray vision (all walls/turfs/mobs/objs visible).
#[inline]
pub fn is_full_xray(flags: u32) -> bool {
    (flags & SEE_THRU) != 0
        || (flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) == (SEE_MOBS | SEE_OBJS | SEE_TURFS)
}

pub use dmrun_client_core::scene_math::{
    FOG_POLAR_BINS, FOG_POLAR_H, FOG_POLAR_W, FogGrid, build_fog_grid, build_fog_polar_map,
};

/// Pixel-accurate hit-testing result.
#[derive(Debug, Clone, PartialEq)]
pub struct HitResult {
    pub id: u64,
    /// Icon-local X (`0..icon_w`, 0-based; add 1 for BYOND `icon-x`).
    pub ix: i32,
    /// Icon-local Y (`0..icon_h`, 0-based bottom-up; add 1 for BYOND `icon-y`).
    pub iy: i32,
    /// Visual-space X (`0..vis_w`, 0-based; add 1 for BYOND `vis-x`) when `transform` is applied.
    pub vx: Option<i32>,
    /// Visual-space Y (`0..vis_h`, 0-based bottom-up; add 1 for BYOND `vis-y`) when `transform` is applied.
    pub vy: Option<i32>,
    pub screen: bool,
    pub plane: i32,
    pub layer: f32,
}

/// Build depth-sorted `DrawOp`s covering BOTH world `view.atoms` AND HUD `view.screen`
/// elements (skipping `PLANE_MASTER` objects and secondary-map overlays; keeping omitted `p`
/// on BYOND default plane `0` so plane-0 screen objects & relays match server/Web semantics).
pub fn build_hit_test_ops(view: &DecodedView) -> Vec<DrawOp> {
    build_hit_test_ops_animated(view, None)
}

/// Convenience wrapper for [`build_hit_test_ops_animated`] taking an [`AnimationState`] directly
/// so animated transforms, pixel offsets, and active `flick()` overrides are always honored.
pub fn build_hit_test_ops_with_anim(
    view: &DecodedView,
    anim: &AnimationState,
    world_time: f64,
    now_sec: f64,
) -> Vec<DrawOp> {
    let ctx = FlattenAnimCtx {
        world_time,
        now_sec,
        anim,
    };
    build_hit_test_ops_animated(view, Some(ctx))
}

/// Animation-aware variant of [`build_hit_test_ops`] applying active `animate()` transforms/offsets
/// and `flick()` overrides so clicking moving HUD elements or orbiting ghosts stays pixel-accurate.
pub fn build_hit_test_ops_animated(
    view: &DecodedView,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
) -> Vec<DrawOp> {
    let mut ops = Vec::with_capacity(view.atoms.len().saturating_mul(2) + view.screen.len());
    let mut maptext = Vec::new();
    let mut seq = 1u64;

    let side_map = infer_side_map(view);
    for atom in &view.atoms {
        flatten_atom_with_side_map(atom, &mut ops, &mut maptext, &mut seq, None, anim_ctx, side_map);
    }

    let cols = 2 * view.rx.max(1) + 1;
    let rows = 2 * view.ry.max(1) + 1;
    for scr in &view.screen {
        if is_secondary_map_screen_loc(&scr.screen_loc) {
            continue;
        }
        let flags = scr.app.f.unwrap_or(0);
        if (flags & PLANE_MASTER) != 0 {
            continue;
        }
        let positions = parse_screen_positions(&scr.screen_loc, cols, rows);
        if positions.is_empty() {
            continue;
        }
        // Keep omitted `p` at BYOND default plane 0 (server omits `p` when plane == 0).
        let screen_app = Arc::clone(&scr.app);
        for abs in positions {
            let fake_atom = AtomRow {
                id: scr.id,
                x: 0,
                y: 0,
                rank: 2,
                name: scr.name.clone(),
                app: Arc::clone(&screen_app),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            };
            flatten_atom_animated(&fake_atom, &mut ops, &mut maptext, &mut seq, Some(abs), anim_ctx);
        }
    }

    // Apply BYOND plane-master mouse opacity / offscreen `*` render-target clickability rules.
    // A `PLANE_MASTER` with `mouse_opacity == 0` (e.g. `O_LIGHTING_VISUAL_PLANE`, `LIGHTING_PLANE`,
    // `EMISSIVE_PLANE`, `FULLSCREEN_PLANE`) or an un-relayed/transparent offscreen `*` plane makes
    // every sprite on that plane click-through, even when attached as an overlay/underlay on an
    // interactive mob or item.
    let plane_modes = compute_plane_hit_modes(view, anim_ctx);
    apply_plane_hit_modes(&mut ops, &plane_modes);

    order_grouped_ops(ops)
}

#[inline]
fn apply_plane_hit_modes(ops: &mut [DrawOp], plane_modes: &HashMap<i32, PlaneHitMode>) {
    if plane_modes.is_empty() {
        return;
    }
    for op in ops {
        if let Some(&mode) = plane_modes.get(&op.plane) {
            match mode {
                PlaneHitMode::Transparent => op.mouse_opacity = 0,
                PlaneHitMode::OpaqueBoxOnly => {
                    if op.mouse_opacity == 1 {
                        op.mouse_opacity = 0;
                    }
                }
                PlaneHitMode::Clickable => {}
            }
        }
    }
}

#[derive(Clone)]
struct DynamicHitEntry {
    atom: AtomRow,
    abs: Option<[f32; 2]>,
    base_seq: u64,
}

#[inline]
fn effective_mouse_opacity(
    op: &DrawOp,
    plane_modes: Option<&HashMap<i32, PlaneHitMode>>,
) -> u8 {
    let Some(pm) = plane_modes else {
        return op.mouse_opacity;
    };
    match pm.get(&op.plane) {
        Some(PlaneHitMode::Transparent) => 0,
        Some(PlaneHitMode::OpaqueBoxOnly) if op.mouse_opacity == 1 => 0,
        _ => op.mouse_opacity,
    }
}

/// Compute each op's top-level root sort-unit index for a slice produced by `order_grouped_ops`.
///
/// Ungrouped ops map to themselves; top-level `KEEP_TOGETHER` group anchors and all their
/// nested children map to the outermost anchor index so two disjoint pre-sorted partitions
/// (`static` and `dynamic`) can be hit-tested independently with zero static-op cloning and
/// merged identically to `order_grouped_ops(static ∪ dynamic)`.
fn compute_root_indices(ops: &[DrawOp]) -> Vec<usize> {
    let mut out = Vec::with_capacity(ops.len());
    let mut active_groups: HashSet<u64> = HashSet::new();
    let mut current_root = 0usize;
    for (i, op) in ops.iter().enumerate() {
        let Some(gid) = op.group else {
            active_groups.clear();
            out.push(i);
            continue;
        };
        if op.group_anchor {
            let nested = op.parent_group.is_some_and(|p| active_groups.contains(&p));
            if !nested {
                active_groups.clear();
                current_root = i;
            }
            active_groups.insert(gid);
            out.push(current_root);
        } else if active_groups.contains(&gid) {
            out.push(current_root);
        } else {
            active_groups.clear();
            out.push(i);
        }
    }
    out
}

/// Compare two top-level hit-test root ops (`a` vs `b`) in draw order (`Greater` = drawn in front).
///
/// Matches `order_grouped_ops` (baseline `compare_draw_ops` + BYOND 516 `SIDE_MAP` physical-Y
/// overlap resolution in `resolve_side_map_overlaps`) so partitioned `HitTestCache::hit_test`
/// agrees bit-for-bit with full `order_grouped_ops(static ∪ dynamic)`.
fn compare_hit_root_ops(a: &DrawOp, b: &DrawOp, side_map: bool) -> Ordering {
    if side_map {
        let eligible = |op: &DrawOp| {
            !op.screen
                && op.layer < BACKGROUND_LAYER
                && (op.layer / EFFECTS_LAYER).floor() as i64 <= 0
                && op.side_y.is_some()
        };
        if a.plane == b.plane && eligible(a) && eligible(b) {
            let band_a = (a.layer / EFFECTS_LAYER).floor() as i64;
            let band_b = (b.layer / EFFECTS_LAYER).floor() as i64;
            if band_a == band_b {
                let tile = TILE_LOGICAL.get();
                let vis_x_a = (a.tx as f32) * tile + a.px;
                let vis_x_b = (b.tx as f32) * tile + b.px;
                let vis_y_a = (a.ty as f32) * tile + a.py;
                let vis_y_b = (b.ty as f32) * tile + b.py;
                let pa = a.side_phys_y.or(a.side_y).unwrap_or(0.0);
                let pb = b.side_phys_y.or(b.side_y).unwrap_or(0.0);
                let overlaps = (vis_x_a - vis_x_b).abs() < tile
                    && ((vis_y_a - vis_y_b).abs() < tile * 2.0 || (pa - pb).abs() < tile * 2.0);
                if overlaps {
                    let dp = pa - pb;
                    if dp.abs() >= tile {
                        // Larger physical Y is farther north (drawn earlier = Less).
                        return if dp > 0.0 {
                            Ordering::Less
                        } else {
                            Ordering::Greater
                        };
                    }
                    if a.layer != b.layer {
                        return a.layer.total_cmp(&b.layer);
                    }
                    if pa != pb {
                        return if pa > pb {
                            Ordering::Less
                        } else {
                            Ordering::Greater
                        };
                    }
                    let sya = a.side_y.unwrap_or(0.0);
                    let syb = b.side_y.unwrap_or(0.0);
                    if sya != syb {
                        return if sya > syb {
                            Ordering::Less
                        } else {
                            Ordering::Greater
                        };
                    }
                }
            }
        }
    }
    compare_draw_ops(a, b)
}

/// Returns `true` when an appearance (or any nested overlay/underlay) has a transform,
/// animation tracks, or pixel offset exceeding ±1 tile (`> 32px`), so it must be placed
/// in `HitTestCache::wide_atom_indices` rather than a fixed local tile bucket.
fn app_needs_wide_hit_bucket(
    app: &App,
    acc_px: f32,
    acc_py: f32,
    pose: Option<crate::protocol::PoseOverride>,
) -> bool {
    if app.tr.is_some() || app.an.as_ref().is_some_and(|t| !t.is_empty()) {
        return true;
    }
    let own_x = match pose {
        Some(p) => p.pixel_x,
        None => app.x,
    };
    let own_y = match pose {
        Some(p) => p.pixel_y,
        None => app.y,
    };
    let px = acc_px + own_x.unwrap_or(0.0) + app.w.unwrap_or(0.0);
    let py = acc_py + own_y.unwrap_or(0.0) + app.z.unwrap_or(0.0);
    if px.abs() > 32.0 || py.abs() > 32.0 {
        return true;
    }
    if let Some(o) = &app.o {
        if o.iter().any(|c| app_needs_wide_hit_bucket(c, px, py, None)) {
            return true;
        }
    }
    if let Some(u) = &app.u {
        if u.iter().any(|c| app_needs_wide_hit_bucket(c, px, py, None)) {
            return true;
        }
    }
    false
}

/// Cached spatial tile-bucketed hit-test engine keyed by `(view_rev, anim.flick_rev())`.
///
/// Instead of flattening and sorting all 2,500–6,000 `view.atoms` on every 20 Hz server tick,
/// [`HitTestCache::hit_test`] indexes atoms into a flat O(N) tile grid (zero flattening) and
/// flattens/sorts ONLY the small local neighborhood around the cursor tile (plus HUD screen
/// elements and any wide/transformed/animated atoms), staying bit-identical to
/// `hit_test(&build_hit_test_ops_with_anim(...), ...)`.
#[derive(Default)]
pub struct HitTestCache {
    /// Revision key `(view_rev, flick_rev)` for the coarse spatial tile index + screen HUD cache.
    spatial_key: Option<(u64, u64)>,
    /// Edge-aligned screen icon paths that had not finished decoding during the last spatial rebuild.
    pending_edge_screen_icons: Vec<String>,
    grid_min_x: i32,
    grid_min_y: i32,
    grid_w: usize,
    grid_h: usize,
    bucket_heads: Vec<u32>,
    bucket_next: Vec<u32>,
    wide_atom_indices: Vec<usize>,
    screen_static_ops: Vec<DrawOp>,
    screen_dynamic_entries: Vec<DynamicHitEntry>,
    screen_base_seq: u64,
    /// Local tile neighborhood `(cursor_tx, cursor_ty)` currently materialized into `local_*`.
    local_tile_key: Option<(i32, i32)>,
    local_candidate_indices: Vec<usize>,
    local_static_ops: Vec<DrawOp>,
    local_static_root_indices: Vec<usize>,
    local_dynamic_entries: Vec<DynamicHitEntry>,
    local_ordered_dynamic_ops: Vec<DrawOp>,
    local_dynamic_root_indices: Vec<usize>,
    local_dynamic_group_anchors: HashMap<u64, usize>,
    local_dynamic_time_key: Option<(i64, i64)>,
    /// Precomputed `KEEP_TOGETHER` group anchor map for the active static op slice
    /// (populated for the active local tile window in `hit_test` and full scene in `get_ops`).
    static_group_anchors: HashMap<u64, usize>,
    /// Lazy full-viewport op cache built ONLY if a caller invokes `get_ops(...)`.
    full_cached_key: Option<(u64, u64)>,
    cached_dynamic_time_key: Option<(i64, i64)>,
    cached_combined_time_key: Option<(i64, i64)>,
    static_ops: Vec<DrawOp>,
    static_root_indices: Vec<usize>,
    dynamic_entries: Vec<DynamicHitEntry>,
    ordered_dynamic_ops: Vec<DrawOp>,
    dynamic_root_indices: Vec<usize>,
    dynamic_group_anchors: HashMap<u64, usize>,
    static_plane_modes: HashMap<i32, PlaneHitMode>,
    dynamic_plane_modes: bool,
    cached_dynamic_plane_modes: HashMap<i32, PlaneHitMode>,
    ordered_ops: Vec<DrawOp>,
    rebuild_count: u64,
    map_format: Option<i32>,
    cached_side_map: bool,
    /// Extra negative tile reach learned when oversized (`> 128px`) sprites are observed.
    extra_neg_reach_x: i32,
    extra_neg_reach_y: i32,
}

impl HitTestCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_map_format(&mut self, format: Option<i32>) {
        if self.map_format != format {
            self.map_format = format;
            self.spatial_key = None;
            self.local_tile_key = None;
            self.local_dynamic_time_key = None;
            self.full_cached_key = None;
            self.cached_dynamic_time_key = None;
            self.cached_combined_time_key = None;
        }
    }

    pub fn clear(&mut self) {
        self.spatial_key = None;
        self.pending_edge_screen_icons.clear();
        self.grid_w = 0;
        self.grid_h = 0;
        self.bucket_heads.clear();
        self.bucket_next.clear();
        self.wide_atom_indices.clear();
        self.screen_static_ops.clear();
        self.screen_dynamic_entries.clear();
        self.screen_base_seq = 1;
        self.local_tile_key = None;
        self.local_candidate_indices.clear();
        self.local_static_ops.clear();
        self.local_static_root_indices.clear();
        self.local_dynamic_entries.clear();
        self.local_ordered_dynamic_ops.clear();
        self.local_dynamic_root_indices.clear();
        self.local_dynamic_group_anchors.clear();
        self.local_dynamic_time_key = None;
        self.full_cached_key = None;
        self.cached_dynamic_time_key = None;
        self.cached_combined_time_key = None;
        self.map_format = None;
        self.cached_side_map = false;
        self.static_ops.clear();
        self.static_root_indices.clear();
        self.static_group_anchors.clear();
        self.dynamic_entries.clear();
        self.ordered_dynamic_ops.clear();
        self.dynamic_root_indices.clear();
        self.dynamic_group_anchors.clear();
        self.static_plane_modes.clear();
        self.dynamic_plane_modes = false;
        self.cached_dynamic_plane_modes.clear();
        self.ordered_ops.clear();
        self.extra_neg_reach_x = 0;
        self.extra_neg_reach_y = 0;
    }

    /// Number of spatial index rebuilds performed so far (useful for tests/diagnostics).
    #[inline]
    pub fn rebuild_count(&self) -> u64 {
        self.rebuild_count
    }

    /// Build the lightweight O(N) tile-bucket spatial index + HUD screen cache once per
    /// `(view_rev, flick_rev)` with ZERO flattening of `view.atoms`.
    fn ensure_spatial_index<F>(
        &mut self,
        view: &DecodedView,
        view_rev: u64,
        anim: &AnimationState,
        mut sheet_dims: F,
    ) where
        F: FnMut(&str) -> Option<(u32, u32)>,
    {
        let key = (view_rev, anim.flick_rev());
        let edge_ready = !self.pending_edge_screen_icons.is_empty()
            && self
                .pending_edge_screen_icons
                .iter()
                .any(|p| sheet_dims(p).is_some());
        if self.spatial_key == Some(key) && !edge_ready {
            return;
        }
        self.rebuild_count = self.rebuild_count.wrapping_add(1);
        self.spatial_key = Some(key);
        self.pending_edge_screen_icons.clear();
        self.local_tile_key = None;
        self.local_dynamic_time_key = None;
        self.full_cached_key = None;
        self.cached_dynamic_time_key = None;
        self.cached_combined_time_key = None;

        let side_map = self
            .map_format
            .map_or_else(|| infer_side_map(view), |mf| mf == SIDE_MAP);
        self.cached_side_map = side_map;

        // Build zero-allocation intrusive linked-list tile buckets sized to viewport + margin.
        let margin = 2i32;
        self.grid_min_x = view.cx.saturating_sub(view.rx).saturating_sub(margin);
        self.grid_min_y = view.cy.saturating_sub(view.ry).saturating_sub(margin);
        self.grid_w = (2 * view.rx.max(1) + 1 + 2 * margin).max(1) as usize;
        self.grid_h = (2 * view.ry.max(1) + 1 + 2 * margin).max(1) as usize;
        let total_cells = self.grid_w.saturating_mul(self.grid_h);
        self.bucket_heads.clear();
        self.bucket_heads.resize(total_cells, u32::MAX);
        self.bucket_next.clear();
        self.bucket_next.resize(view.atoms.len(), u32::MAX);
        self.wide_atom_indices.clear();

        for (idx, atom) in view.atoms.iter().enumerate() {
            let needs_wide = anim.has_standalone_for(atom.id)
                || app_needs_wide_hit_bucket(
                    &atom.app,
                    atom.anchor_x.unwrap_or(0.0),
                    atom.anchor_y.unwrap_or(0.0),
                    atom.pose,
                );
            if !needs_wide {
                let gx = atom.x - self.grid_min_x;
                let gy = atom.y - self.grid_min_y;
                if gx >= 0 && gy >= 0 && (gx as usize) < self.grid_w && (gy as usize) < self.grid_h {
                    let cell = (gy as usize) * self.grid_w + (gx as usize);
                    self.bucket_next[idx] = self.bucket_heads[cell];
                    self.bucket_heads[cell] = idx as u32;
                    continue;
                }
            }
            self.wide_atom_indices.push(idx);
        }

        // Flatten the tiny HUD `view.screen` list and compute plane hit modes once per view_rev.
        self.screen_static_ops.clear();
        self.screen_dynamic_entries.clear();
        self.static_plane_modes.clear();
        self.dynamic_plane_modes = false;
        self.cached_dynamic_plane_modes.clear();

        const ATOM_SEQ_STRIDE: u64 = 4096;
        let mut screen_seq = (view.atoms.len() as u64 + 2).saturating_mul(ATOM_SEQ_STRIDE);
        self.screen_base_seq = screen_seq;
        let mut maptext = Vec::new();
        let cols = 2 * view.rx.max(1) + 1;
        let rows = 2 * view.ry.max(1) + 1;
        for scr in &view.screen {
            if is_secondary_map_screen_loc(&scr.screen_loc) {
                continue;
            }
            let flags = scr.app.f.unwrap_or(0);
            if (flags & PLANE_MASTER) != 0 {
                if app_has_any_tracks(&scr.app) {
                    self.dynamic_plane_modes = true;
                }
                continue;
            }
            if scr.app.rs.as_deref().is_some_and(|s| !s.is_empty()) && app_has_any_tracks(&scr.app)
            {
                self.dynamic_plane_modes = true;
            }
            let (icon_w, icon_h) = if screen_loc_uses_edge_alignment(&scr.screen_loc) {
                let icon_path = anim.flick_icon_for(scr.id).or(scr.app.i.as_deref());
                if let Some(path) = icon_path {
                    if let Some((w, h)) = sheet_dims(path) {
                        (w.max(1), h.max(1))
                    } else {
                        if !self.pending_edge_screen_icons.iter().any(|p| p == path) {
                            self.pending_edge_screen_icons.push(path.to_string());
                        }
                        (32, 32)
                    }
                } else {
                    (32, 32)
                }
            } else {
                (32, 32)
            };
            let positions = parse_screen_positions_for_icon(
                &scr.screen_loc,
                cols,
                rows,
                icon_w as f32,
                icon_h as f32,
            );
            if positions.is_empty() {
                continue;
            }
            let is_dynamic = app_has_any_tracks(&scr.app)
                || anim.has_flick_for(scr.id)
                || anim.has_standalone_for(scr.id);
            let screen_app = Arc::clone(&scr.app);
            for abs in positions {
                let fake_atom = AtomRow {
                    id: scr.id,
                    x: 0,
                    y: 0,
                    rank: 2,
                    name: scr.name.clone(),
                    app: Arc::clone(&screen_app),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                    pose: None,
                };
                if is_dynamic {
                    self.screen_dynamic_entries.push(DynamicHitEntry {
                        atom: fake_atom,
                        abs: Some(abs),
                        base_seq: screen_seq,
                    });
                    screen_seq = screen_seq.saturating_add(ATOM_SEQ_STRIDE);
                } else {
                    flatten_atom_animated(
                        &fake_atom,
                        &mut self.screen_static_ops,
                        &mut maptext,
                        &mut screen_seq,
                        Some(abs),
                        None,
                    );
                }
            }
        }
        if !self.dynamic_plane_modes {
            self.static_plane_modes = compute_plane_hit_modes(view, None);
            apply_plane_hit_modes(&mut self.screen_static_ops, &self.static_plane_modes);
        }
    }

    /// Materialize flattened & sorted static ops ONLY for the local tile neighborhood around
    /// `(cursor_tx, cursor_ty)` + `wide_atom_indices` + cached `screen_static_ops`.
    fn ensure_local_window(
        &mut self,
        view: &DecodedView,
        anim: &AnimationState,
        cursor_tx: i32,
        cursor_ty: i32,
    ) {
        if self.local_tile_key == Some((cursor_tx, cursor_ty)) {
            return;
        }
        self.local_tile_key = Some((cursor_tx, cursor_ty));
        self.local_dynamic_time_key = None;

        // Default [-3..=2] covers 32x32/64x64 with ±32px offset + 1-tile glide and 128x128
        // sprites at px=0; automatically expands if a >128px sheet is ever observed.
        let neg_x = 3 + self.extra_neg_reach_x;
        let neg_y = 3 + self.extra_neg_reach_y;
        let pos_x = 2;
        let pos_y = 2;

        self.local_candidate_indices.clear();
        self.local_candidate_indices
            .extend_from_slice(&self.wide_atom_indices);
        if self.grid_w > 0 && self.grid_h > 0 {
            let min_gx = (cursor_tx - neg_x - self.grid_min_x).clamp(0, self.grid_w as i32) as usize;
            let max_gx =
                (cursor_tx + pos_x - self.grid_min_x + 1).clamp(0, self.grid_w as i32) as usize;
            let min_gy = (cursor_ty - neg_y - self.grid_min_y).clamp(0, self.grid_h as i32) as usize;
            let max_gy =
                (cursor_ty + pos_y - self.grid_min_y + 1).clamp(0, self.grid_h as i32) as usize;
            for gy in min_gy..max_gy {
                let row_base = gy * self.grid_w;
                for gx in min_gx..max_gx {
                    let mut cur = self.bucket_heads[row_base + gx];
                    while cur != u32::MAX {
                        let idx = cur as usize;
                        self.local_candidate_indices.push(idx);
                        cur = self.bucket_next[idx];
                    }
                }
            }
        }
        // Ascending atom index order preserves exact BYOND `seq` tie-breaking parity.
        self.local_candidate_indices.sort_unstable();

        self.local_static_ops.clear();
        self.local_static_root_indices.clear();
        self.local_dynamic_entries.clear();
        self.local_ordered_dynamic_ops.clear();
        self.local_dynamic_root_indices.clear();
        self.local_dynamic_group_anchors.clear();

        let side_map = self.cached_side_map;
        let mut maptext = Vec::new();
        const ATOM_SEQ_STRIDE: u64 = 4096;

        for &atom_idx in &self.local_candidate_indices {
            let atom = &view.atoms[atom_idx];
            let mut seq = (atom_idx as u64 + 1).saturating_mul(ATOM_SEQ_STRIDE);
            let is_dynamic = (side_map && atom.rank > 0)
                || app_has_any_tracks(&atom.app)
                || anim.has_flick_for(atom.id)
                || anim.has_standalone_for(atom.id);
            if is_dynamic {
                self.local_dynamic_entries.push(DynamicHitEntry {
                    atom: atom.clone(),
                    abs: None,
                    base_seq: seq,
                });
            } else {
                flatten_atom_with_side_map(
                    atom,
                    &mut self.local_static_ops,
                    &mut maptext,
                    &mut seq,
                    None,
                    None,
                    side_map,
                );
            }
        }

        if !self.dynamic_plane_modes {
            apply_plane_hit_modes(&mut self.local_static_ops, &self.static_plane_modes);
        }
        self.local_static_ops
            .extend(self.screen_static_ops.iter().cloned());
        self.local_dynamic_entries
            .extend(self.screen_dynamic_entries.iter().cloned());

        let raw_local = std::mem::take(&mut self.local_static_ops);
        self.local_static_ops = order_grouped_ops(raw_local);
        collect_group_anchors(&self.local_static_ops, &mut self.static_group_anchors);
        if !self.local_dynamic_entries.is_empty() || self.dynamic_plane_modes {
            self.local_static_root_indices = compute_root_indices(&self.local_static_ops);
        }
    }

    fn ensure_local_dynamic(
        &mut self,
        view: &DecodedView,
        anim: &AnimationState,
        world_time: f64,
        now_sec: f64,
        camera: Option<(&CameraFollow, f64)>,
    ) {
        let wt_milli = (world_time * 1000.0).round() as i64;
        let now_milli = (now_sec * 1000.0).round() as i64;
        let time_key = (
            wt_milli,
            camera.map_or(!now_milli, |(_, ms)| ms.round() as i64),
        );
        if self.local_dynamic_time_key == Some(time_key) {
            return;
        }

        let anim_ctx = FlattenAnimCtx {
            world_time,
            now_sec,
            anim,
        };
        let side_map = self.cached_side_map;
        let mut dyn_ops = Vec::with_capacity(self.local_dynamic_entries.len().saturating_mul(2));
        let mut maptext = Vec::new();
        for entry in &self.local_dynamic_entries {
            let mut seq = entry.base_seq;
            crate::scene::flatten::flatten_atom_with_side_map_glide(
                &entry.atom,
                &mut dyn_ops,
                &mut maptext,
                &mut seq,
                entry.abs,
                Some(anim_ctx),
                side_map,
                camera
                    .filter(|_| side_map && entry.abs.is_none())
                    .map_or(0., |(cam, t)| cam.atom_offset(entry.atom.id, t)[1]),
            );
        }
        if self.dynamic_plane_modes {
            self.cached_dynamic_plane_modes = compute_plane_hit_modes(view, Some(anim_ctx));
            apply_plane_hit_modes(&mut dyn_ops, &self.cached_dynamic_plane_modes);
        } else {
            self.cached_dynamic_plane_modes.clear();
            apply_plane_hit_modes(&mut dyn_ops, &self.static_plane_modes);
        }
        self.local_ordered_dynamic_ops = order_grouped_ops(dyn_ops);
        self.local_dynamic_root_indices = compute_root_indices(&self.local_ordered_dynamic_ops);
        collect_group_anchors(
            &self.local_ordered_dynamic_ops,
            &mut self.local_dynamic_group_anchors,
        );
        self.local_dynamic_time_key = Some(time_key);
    }

    fn ensure_full_static(&mut self, view: &DecodedView, view_rev: u64, anim: &AnimationState) {
        self.ensure_spatial_index(view, view_rev, anim, |_| None);
        let key = (view_rev, anim.flick_rev());
        if self.full_cached_key != Some(key) {
            self.rebuild_full_static(view, anim);
            self.full_cached_key = Some(key);
            self.cached_dynamic_time_key = None;
            self.cached_combined_time_key = None;
        }
    }

    fn ensure_dynamic(
        &mut self,
        view: &DecodedView,
        anim: &AnimationState,
        world_time: f64,
        now_sec: f64,
        camera: Option<(&CameraFollow, f64)>,
    ) -> (i64, i64) {
        let wt_milli = (world_time * 1000.0).round() as i64;
        let now_milli = (now_sec * 1000.0).round() as i64;
        let time_key = (
            wt_milli,
            camera.map_or(!now_milli, |(_, ms)| ms.round() as i64),
        );
        if self.cached_dynamic_time_key == Some(time_key) {
            return time_key;
        }

        let anim_ctx = FlattenAnimCtx {
            world_time,
            now_sec,
            anim,
        };
        let side_map = self.cached_side_map;
        let mut dyn_ops = Vec::with_capacity(self.dynamic_entries.len().saturating_mul(2));
        let mut maptext = Vec::new();
        for entry in &self.dynamic_entries {
            let mut seq = entry.base_seq;
            crate::scene::flatten::flatten_atom_with_side_map_glide(
                &entry.atom,
                &mut dyn_ops,
                &mut maptext,
                &mut seq,
                entry.abs,
                Some(anim_ctx),
                side_map,
                camera
                    .filter(|_| side_map && entry.abs.is_none())
                    .map_or(0., |(cam, t)| cam.atom_offset(entry.atom.id, t)[1]),
            );
        }
        if self.dynamic_plane_modes {
            self.cached_dynamic_plane_modes = compute_plane_hit_modes(view, Some(anim_ctx));
            apply_plane_hit_modes(&mut dyn_ops, &self.cached_dynamic_plane_modes);
        } else {
            self.cached_dynamic_plane_modes.clear();
            apply_plane_hit_modes(&mut dyn_ops, &self.static_plane_modes);
        }
        self.ordered_dynamic_ops = order_grouped_ops(dyn_ops);
        self.dynamic_root_indices = compute_root_indices(&self.ordered_dynamic_ops);
        collect_group_anchors(&self.ordered_dynamic_ops, &mut self.dynamic_group_anchors);
        self.cached_dynamic_time_key = Some(time_key);
        time_key
    }

    /// Spatial tile-bucketed hit-test matching `hit_test(&build_hit_test_ops_with_anim(...), ...)`.
    ///
    /// Indexes `view.atoms` into coarse tile buckets in O(N) with zero flattening, then flattens
    /// and depth-sorts ONLY the small tile neighborhood around `cursor_logical` (plus HUD screen
    /// elements and any wide/transformed/animated atoms).
    #[allow(clippy::too_many_arguments)]
    pub fn hit_test<F>(
        &mut self,
        view: &DecodedView,
        view_rev: u64,
        anim: &AnimationState,
        world_time: f64,
        now_sec: f64,
        camera: &CameraFollow,
        cursor_logical: LogicalVec2,
        now_ms: f64,
        time_ds: f64,
        sheet_lookup: F,
    ) -> Option<HitResult>
    where
        F: FnMut(&str) -> Option<Arc<DecodedSpriteSheet>>,
    {
        self.hit_test_with_sheet(
            view,
            view_rev,
            anim,
            world_time,
            now_sec,
            camera,
            cursor_logical,
            now_ms,
            time_ds,
            sheet_lookup,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn hit_test_with_sheet<S, F>(
        &mut self,
        view: &DecodedView,
        view_rev: u64,
        anim: &AnimationState,
        world_time: f64,
        now_sec: f64,
        camera: &CameraFollow,
        cursor_logical: LogicalVec2,
        now_ms: f64,
        time_ds: f64,
        mut sheet_lookup: F,
    ) -> Option<HitResult>
    where
        S: HitTestSpriteSheet,
        F: FnMut(&str) -> Option<S>,
    {
        self.ensure_spatial_index(view, view_rev, anim, |path| {
            sheet_lookup(path).map(|s| {
                let meta = s.meta();
                (meta.width.max(1), meta.height.max(1))
            })
        });

        let tile = TILE_LOGICAL.get();
        let cam_off = camera.camera_offset_at(now_ms, time_ds);
        let cursor_tx = ((cursor_logical.x.get() + cam_off.x.get()) / tile).floor() as i32
            + (camera.cx - camera.rx);
        let cursor_ty = ((cursor_logical.y.get() + cam_off.y.get()) / tile).floor() as i32
            + (camera.cy - camera.ry);
        self.ensure_local_window(view, anim, cursor_tx, cursor_ty);

        let mut observed_reach_x = self.extra_neg_reach_x;
        let mut observed_reach_y = self.extra_neg_reach_y;
        let mut tracked_lookup = |path: &str| -> Option<S> {
            let sheet = sheet_lookup(path);
            if let Some(ref s) = sheet {
                let meta = s.meta();
                let extra_x = ((meta.width.saturating_add(31) / 32) as i32)
                    .saturating_sub(4)
                    .max(0);
                let extra_y = ((meta.height.saturating_add(31) / 32) as i32)
                    .saturating_sub(4)
                    .max(0);
                observed_reach_x = observed_reach_x.max(extra_x);
                observed_reach_y = observed_reach_y.max(extra_y);
            }
            sheet
        };

        let result = if self.local_dynamic_entries.is_empty() && !self.dynamic_plane_modes {
            let mut sheet_cache: HashMap<&str, Option<S>> = HashMap::new();
            hit_test_slice_with_rank(
                &self.local_static_ops,
                None,
                Some(&self.static_group_anchors),
                None,
                None,
                self.cached_side_map,
                camera,
                cursor_logical,
                now_ms,
                time_ds,
                &mut sheet_cache,
                &mut tracked_lookup,
            )
            .map(|rh| rh.hit)
        } else {
            self.ensure_local_dynamic(view, anim, world_time, now_sec, Some((camera, now_ms)));
            let static_plane_override = self
                .dynamic_plane_modes
                .then_some(&self.cached_dynamic_plane_modes);

            let mut sheet_cache: HashMap<&str, Option<S>> = HashMap::new();
            let dyn_hit = if !self.local_ordered_dynamic_ops.is_empty() {
                hit_test_slice_with_rank(
                    &self.local_ordered_dynamic_ops,
                    Some(&self.local_dynamic_root_indices),
                    Some(&self.local_dynamic_group_anchors),
                    None,
                    None,
                    self.cached_side_map,
                    camera,
                    cursor_logical,
                    now_ms,
                    time_ds,
                    &mut sheet_cache,
                    &mut tracked_lookup,
                )
            } else {
                None
            };

            let dyn_root_op = dyn_hit
                .as_ref()
                .map(|dh| &self.local_ordered_dynamic_ops[dh.root_idx]);
            let static_hit = if !self.local_static_ops.is_empty() {
                hit_test_slice_with_rank(
                    &self.local_static_ops,
                    Some(&self.local_static_root_indices),
                    Some(&self.static_group_anchors),
                    static_plane_override,
                    dyn_root_op,
                    self.cached_side_map,
                    camera,
                    cursor_logical,
                    now_ms,
                    time_ds,
                    &mut sheet_cache,
                    &mut tracked_lookup,
                )
            } else {
                None
            };

            match (static_hit, dyn_hit) {
                (Some(sh), Some(dh)) => {
                    if compare_hit_root_ops(
                        &self.local_static_ops[sh.root_idx],
                        &self.local_ordered_dynamic_ops[dh.root_idx],
                        self.cached_side_map,
                    ) == Ordering::Greater
                    {
                        Some(sh.hit)
                    } else {
                        Some(dh.hit)
                    }
                }
                (Some(sh), None) => Some(sh.hit),
                (None, Some(dh)) => Some(dh.hit),
                (None, None) => None,
            }
        };

        if observed_reach_x > self.extra_neg_reach_x || observed_reach_y > self.extra_neg_reach_y {
            self.extra_neg_reach_x = observed_reach_x;
            self.extra_neg_reach_y = observed_reach_y;
            self.local_tile_key = None;
        }
        result
    }

    /// Return cached full-viewport depth-sorted hit-test `DrawOp`s matching
    /// `build_hit_test_ops_with_anim`. Built lazily only when explicitly requested.
    pub fn get_ops(
        &mut self,
        view: &DecodedView,
        view_rev: u64,
        anim: &AnimationState,
        world_time: f64,
        now_sec: f64,
    ) -> &[DrawOp] {
        self.ensure_full_static(view, view_rev, anim);

        if self.dynamic_entries.is_empty() && !self.dynamic_plane_modes {
            return &self.static_ops;
        }

        let time_key = self.ensure_dynamic(view, anim, world_time, now_sec, None);
        if self.cached_combined_time_key == Some(time_key) {
            return &self.ordered_ops;
        }

        let mut combined =
            Vec::with_capacity(self.static_ops.len() + self.ordered_dynamic_ops.len());
        combined.extend(self.static_ops.iter().cloned());
        let static_len = combined.len();
        if self.dynamic_plane_modes {
            apply_plane_hit_modes(&mut combined[..static_len], &self.cached_dynamic_plane_modes);
        }
        combined.extend(self.ordered_dynamic_ops.iter().cloned());
        self.ordered_ops = order_grouped_ops(combined);
        self.cached_combined_time_key = Some(time_key);
        &self.ordered_ops
    }

    fn rebuild_full_static(&mut self, view: &DecodedView, anim: &AnimationState) {
        self.static_ops.clear();
        self.static_root_indices.clear();
        self.static_group_anchors.clear();
        self.dynamic_entries.clear();
        self.ordered_dynamic_ops.clear();
        self.dynamic_root_indices.clear();
        self.dynamic_group_anchors.clear();
        self.ordered_ops.clear();

        let side_map = self.cached_side_map;
        let mut maptext = Vec::new();
        let mut seq = 1u64;
        const DYNAMIC_SEQ_STRIDE: u64 = 4096;

        for atom in &view.atoms {
            let is_dynamic = (side_map && atom.rank > 0)
                || app_has_any_tracks(&atom.app)
                || anim.has_flick_for(atom.id)
                || anim.has_standalone_for(atom.id);
            if is_dynamic {
                self.dynamic_entries.push(DynamicHitEntry {
                    atom: atom.clone(),
                    abs: None,
                    base_seq: seq,
                });
                seq = seq.saturating_add(DYNAMIC_SEQ_STRIDE);
            } else {
                flatten_atom_with_side_map(
                    atom,
                    &mut self.static_ops,
                    &mut maptext,
                    &mut seq,
                    None,
                    None,
                    side_map,
                );
            }
        }

        if !self.dynamic_plane_modes {
            apply_plane_hit_modes(&mut self.static_ops, &self.static_plane_modes);
        }
        self.static_ops
            .extend(self.screen_static_ops.iter().cloned());
        self.dynamic_entries
            .extend(self.screen_dynamic_entries.iter().cloned());

        let raw_static = std::mem::take(&mut self.static_ops);
        self.static_ops = order_grouped_ops(raw_static);
        if self.local_tile_key.is_none() {
            collect_group_anchors(&self.static_ops, &mut self.static_group_anchors);
        }
        if !self.dynamic_entries.is_empty() || self.dynamic_plane_modes {
            self.static_root_indices = compute_root_indices(&self.static_ops);
        }
    }
}

fn collect_group_anchors(ops: &[DrawOp], out: &mut HashMap<u64, usize>) {
    out.clear();
    for (idx, op) in ops.iter().enumerate() {
        if op.group_anchor {
            if let Some(gid) = op.group {
                out.insert(gid, idx);
            }
        }
    }
}

/// Pixel-accurate hit-test over depth-sorted `DrawOp`s (walking front-to-back).
///
/// Honors `mouse_opacity` (`0 = click-through`, `1 = icon pixel alpha > 0`, `2 = whole bounding box`),
/// `KEEP_TOGETHER` group anchor transforms/colors, inverse 2D affine transforms,
/// DMI `movement = 1` states & finite `loop` counts, and per-sprite color matrices affecting alpha.
/// Matches BYOND 516: an atom's own `alpha == 0` hides it visually without disabling
/// `mouse_opacity` (used by `/obj/structure/holosign` and `/obj/structure/plasticflaps`), while
/// hidden `PLANE_MASTER`s (`alpha == 0`) still suppress `mo == 1` via `PlaneHitMode::OpaqueBoxOnly`.
pub fn hit_test<F>(
    ops: &[DrawOp],
    camera: &CameraFollow,
    cursor_logical: LogicalVec2,
    now_ms: f64,
    time_ds: f64,
    sheet_lookup: F,
) -> Option<HitResult>
where
    F: FnMut(&str) -> Option<Arc<DecodedSpriteSheet>>,
{
    hit_test_with_sheet(ops, camera, cursor_logical, now_ms, time_ds, sheet_lookup)
}

/// Variant of `hit_test` accepting any `HitTestSpriteSheet` (full RGBA8 sheet or compact
/// eviction-retained 1-bit `SpriteHitMask`).
pub fn hit_test_with_sheet<S, F>(
    ops: &[DrawOp],
    camera: &CameraFollow,
    cursor_logical: LogicalVec2,
    now_ms: f64,
    time_ds: f64,
    mut sheet_lookup: F,
) -> Option<HitResult>
where
    S: HitTestSpriteSheet,
    F: FnMut(&str) -> Option<S>,
{
    let mut sheet_cache: HashMap<&str, Option<S>> = HashMap::new();
    hit_test_slice_with_rank(
        ops,
        None,
        None,
        None,
        None,
        false,
        camera,
        cursor_logical,
        now_ms,
        time_ds,
        &mut sheet_cache,
        &mut sheet_lookup,
    )
    .map(|rh| rh.hit)
}

#[derive(Debug, Clone)]
struct RankedHit {
    hit: HitResult,
    root_idx: usize,
}

#[inline]
fn collect_op_group_chain(
    ops: &[DrawOp],
    anchors: &HashMap<u64, usize>,
    op: &DrawOp,
    chain: &mut [usize; 16],
) -> usize {
    let mut chain_len = 0usize;
    if !anchors.is_empty() {
        if let Some(mut gid) = op.group {
            while let Some(&anchor_idx) = anchors.get(&gid) {
                chain[chain_len] = anchor_idx;
                chain_len += 1;
                if chain_len >= chain.len() {
                    break;
                }
                match ops[anchor_idx].parent_group {
                    Some(p) => gid = p,
                    None => break,
                }
            }
        }
    }
    chain_len
}

#[inline]
fn resolve_frame_cell<S: HitTestSpriteSheet>(
    sheet: &S,
    op: &DrawOp,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
) -> Option<(u32, u32, u32, u32)> {
    let meta = sheet.meta();
    let sheet_w = sheet.sheet_width();
    let moving = !op.screen && camera.is_atom_moving(op.id, now_ms);
    let frame_slot = if meta.states.is_empty() {
        0
    } else {
        let st = lookup_state(meta, &op.state, moving)?;
        let dir_slot = dir_to_slot(op.dir, st.dirs);
        let fidx = select_frame_index_with_loop(st, time_ds, op.flick_elapsed_ds);
        st.first_frame + fidx * usize::from(st.dirs.max(1)) + dir_slot
    };
    let cols = (sheet_w / meta.width.max(1)).max(1) as usize;
    let cell_x = (frame_slot % cols) as u32 * meta.width;
    let cell_y = (frame_slot / cols) as u32 * meta.height;
    Some((cell_x, cell_y, meta.width, meta.height))
}

fn frame_has_opaque_pixel<S: HitTestSpriteSheet>(
    sheet: &S,
    cell_x: u32,
    cell_y: u32,
    frame_w: u32,
    frame_h: u32,
    color_mats: &[[f32; 20]],
) -> bool {
    let max_x = cell_x.saturating_add(frame_w).min(sheet.sheet_width());
    let max_y = cell_y.saturating_add(frame_h).min(sheet.sheet_height());
    if cell_x >= max_x || cell_y >= max_y {
        return false;
    }
    let pixel_is_opaque = |px: u32, py: u32| -> bool {
        let Some(mut pixel) = sheet.sample_rgba(px, py) else {
            return false;
        };
        for mat in color_mats {
            apply_color_matrix_rgba(&mut pixel, mat);
        }
        pixel[3] > 0
    };
    // Probe frame center first so typical centered sprites exit on the first sample.
    let mid_x = cell_x + (max_x - cell_x) / 2;
    let mid_y = cell_y + (max_y - cell_y) / 2;
    if pixel_is_opaque(mid_x, mid_y) {
        return true;
    }
    for py in cell_y..max_y {
        for px in cell_x..max_x {
            if pixel_is_opaque(px, py) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` when `(target_id, screen)` already owns a resident clickable sprite in `ops`
/// (either an explicit `mouse_opacity == 2` box or a loaded `mouse_opacity == 1` sprite whose
/// active frame contains at least one opaque pixel).
///
/// Used ONLY on the unloaded-sprite (`sheet.is_none()`) path so a pending/evicted secondary
/// overlay (such as a lamp's unloaded overlay over a loaded 1-pixel base sprite, or an unloaded
/// hat over a loaded human body) never expands an already-resident atom into a 32×32 box, while
/// genuinely unloaded entities (including human mobs whose loaded base is an all-transparent
/// `blanks/32x32.dmi` `"nothing"` placeholder) stay clickable in proper front-to-back draw order.
#[allow(clippy::too_many_arguments)]
fn target_has_resident_clickable_sprite<'a, S, F>(
    ops: &'a [DrawOp],
    anchors: &HashMap<u64, usize>,
    plane_modes: Option<&HashMap<i32, PlaneHitMode>>,
    target_id: u64,
    screen: bool,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
    sheet_cache: &mut HashMap<&'a str, Option<S>>,
    sheet_lookup: &mut F,
) -> bool
where
    S: HitTestSpriteSheet,
    F: FnMut(&str) -> Option<S>,
{
    let mut color_mats: Vec<[f32; 20]> = Vec::new();
    for other in ops {
        if other.group_anchor
            || other.screen != screen
            || other.hit_id.unwrap_or(other.id) != target_id
            || other.target.as_deref().is_some_and(|rt| rt.starts_with('*'))
        {
            continue;
        }
        let other_mo = effective_mouse_opacity(other, plane_modes);
        if other_mo == 0 {
            continue;
        }
        if let Some(tr) = other.transform {
            if inverse_point(tr, 0.0, 0.0).is_none() {
                continue;
            }
        }
        let mut chain = [0usize; 16];
        let chain_len = collect_op_group_chain(ops, anchors, other, &mut chain);
        let mut anchor_tr_ok = true;
        for &anchor_idx in chain[..chain_len].iter().rev() {
            if let Some(gtr) = ops[anchor_idx].transform {
                if inverse_point(gtr, 0.0, 0.0).is_none() {
                    anchor_tr_ok = false;
                    break;
                }
            }
        }
        if !anchor_tr_ok {
            continue;
        }
        if other_mo == 2 {
            return true;
        }
        if other.icon.is_empty() {
            continue;
        }
        let Some(other_sheet) = sheet_cache
            .entry(other.icon.as_str())
            .or_insert_with(|| sheet_lookup(other.icon.as_str()))
            .as_ref()
        else {
            continue;
        };
        let Some((cell_x, cell_y, frame_w, frame_h)) =
            resolve_frame_cell(other_sheet, other, camera, now_ms, time_ds)
        else {
            continue;
        };
        color_mats.clear();
        for color in &other.colors {
            if let Some(mat) = parse_color(color) {
                color_mats.push(mat);
            }
        }
        for &anchor_idx in chain[..chain_len].iter().rev() {
            for color in &ops[anchor_idx].colors {
                if let Some(mat) = parse_color(color) {
                    color_mats.push(mat);
                }
            }
        }
        if frame_has_opaque_pixel(other_sheet, cell_x, cell_y, frame_w, frame_h, &color_mats) {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn hit_test_slice_with_rank<'a, S, F>(
    ops: &'a [DrawOp],
    root_indices: Option<&[usize]>,
    precomputed_anchors: Option<&HashMap<u64, usize>>,
    plane_modes: Option<&HashMap<i32, PlaneHitMode>>,
    early_stop_below: Option<&DrawOp>,
    side_map: bool,
    camera: &CameraFollow,
    cursor_logical: LogicalVec2,
    now_ms: f64,
    time_ds: f64,
    sheet_cache: &mut HashMap<&'a str, Option<S>>,
    sheet_lookup: &mut F,
) -> Option<RankedHit>
where
    S: HitTestSpriteSheet,
    F: FnMut(&str) -> Option<S>,
{
    let cx = cursor_logical.x.get();
    let cy = cursor_logical.y.get();

    // Use precomputed group anchor indices from `HitTestCache` (zero scan/alloc on hover),
    // falling back to a lightweight index table only for standalone `hit_test(ops, ...)` calls.
    let mut local_anchors: HashMap<u64, usize> = HashMap::new();
    let anchors: &HashMap<u64, usize> = match precomputed_anchors {
        Some(map) => map,
        None => {
            collect_group_anchors(ops, &mut local_anchors);
            &local_anchors
        }
    };

    // Lazily memoizes `(target_id, screen) -> has_resident_clickable_sprite` ONLY when an unloaded
    // `mouse_opacity == 1` op covers the cursor (zero allocations on the normal loaded path).
    let mut resident_target_cache: Vec<((u64, bool), bool)> = Vec::new();

    for (idx, op) in ops.iter().enumerate().rev() {
        let root_idx = root_indices.map_or(idx, |roots| roots[idx]);
        if let Some(floor_root) = early_stop_below {
            // Under `SIDE_MAP`, physical-Y interval overlaps can invert baseline `side_row`
            // order within the same plane; only early-stop once scanning drops to a lower plane.
            let stop = if side_map {
                ops[root_idx].plane < floor_root.plane
            } else {
                compare_draw_ops(&ops[root_idx], floor_root) == Ordering::Less
            };
            if stop {
                break;
            }
        }
        let mouse_opacity = effective_mouse_opacity(op, plane_modes);
        if op.group_anchor || mouse_opacity == 0 {
            continue;
        }
        // Offscreen `*`-prefixed render targets are not drawn directly to the viewport.
        if op.target.as_deref().is_some_and(|rt| rt.starts_with('*')) {
            continue;
        }
        // Icon-less atoms (including `render_source` plane relays and empty HUD containers)
        // have no opaque sprite pixels under `mouse_opacity == 1`; only `mouse_opacity == 2` hits.
        if op.icon.is_empty() && mouse_opacity != 2 {
            continue;
        }
        let target_id = op.hit_id.unwrap_or(op.id);
        if target_id == 0 {
            continue;
        }

        // Unwind any enclosing `KEEP_TOGETHER` group anchor transforms (outermost -> innermost)
        // using a stack array (zero heap allocs per op) and computing pivot position lazily.
        let (mut cur_x, mut cur_y) = (cx, cy);
        let mut chain = [0usize; 16];
        let chain_len = collect_op_group_chain(ops, anchors, op, &mut chain);
        if chain_len > 0 {
            let mut transform_ok = true;
            for &anchor_idx in chain[..chain_len].iter().rev() {
                let anchor = &ops[anchor_idx];
                if let Some(gtr) = anchor.transform {
                    let pivot_pos = camera.sprite_logical_pos_at(anchor, now_ms, time_ds);
                    let (aw, ah) = if !anchor.icon.is_empty() {
                        sheet_cache
                            .entry(anchor.icon.as_str())
                            .or_insert_with(|| sheet_lookup(anchor.icon.as_str()))
                            .as_ref()
                            .map_or((32.0, 32.0), |s| {
                                let m = s.meta();
                                (m.width as f32, m.height as f32)
                            })
                    } else {
                        (32.0, 32.0)
                    };
                    let px = pivot_pos[0] + aw * 0.5;
                    let py = pivot_pos[1] + ah * 0.5;
                    let Some([ix, iy]) = inverse_point(gtr, cur_x - px, cur_y - py) else {
                        transform_ok = false;
                        break;
                    };
                    cur_x = ix + px;
                    cur_y = iy + py;
                }
            }
            if !transform_ok {
                continue;
            }
        }

        let [sx, sy] = camera.sprite_logical_pos_at(op, now_ms, time_ds);
        // Fast exact pre-rejection for untransformed sprites before acquiring any sheet lookup:
        // sprite bottom-left is `(sx, sy)` with positive dimensions, so negative local coordinates
        // can never intersect regardless of icon dimensions.
        if op.transform.is_none() && (cur_x < sx || cur_y < sy) {
            continue;
        }

        let (icon_w, icon_h, has_sheet) = if !op.icon.is_empty() {
            sheet_cache
                .entry(op.icon.as_str())
                .or_insert_with(|| sheet_lookup(op.icon.as_str()))
                .as_ref()
                .map_or((32.0, 32.0, false), |s| {
                    let m = s.meta();
                    (m.width as f32, m.height as f32, true)
                })
        } else {
            (32.0, 32.0, false)
        };

        // Transform cursor into icon-local space (+Y up, origin at bottom-left of sprite).
        let (local_x, local_y, vx, vy) = if let Some(tr) = op.transform {
            let rel_x = cur_x - (sx + icon_w * 0.5);
            let rel_y = cur_y - (sy + icon_h * 0.5);
            let Some([inv_x, inv_y]) = inverse_point(tr, rel_x, rel_y) else {
                continue;
            };
            // The matrix has rows [a b tx] and [d e ty]. vis-x/y are relative
            // to the bottom left of the transformed bounding box.
            let [a, b, tx, d, e, ty] = tr;
            let vis_half_w = (a.abs() * icon_w + b.abs() * icon_h) * 0.5;
            let vis_half_h = (d.abs() * icon_w + e.abs() * icon_h) * 0.5;
            let vis_x = (rel_x - tx + vis_half_w).floor() as i32;
            let vis_y = (rel_y - ty + vis_half_h).floor() as i32;
            (inv_x + icon_w * 0.5, inv_y + icon_h * 0.5, Some(vis_x), Some(vis_y))
        } else {
            (cur_x - sx, cur_y - sy, None, None)
        };

        if local_x < 0.0 || local_y < 0.0 || local_x >= icon_w || local_y >= icon_h {
            continue;
        }

        let ix = local_x.floor() as i32;
        let iy = local_y.floor() as i32;

        if mouse_opacity == 2 {
            return Some(RankedHit {
                hit: HitResult {
                    id: target_id,
                    ix,
                    iy,
                    vx,
                    vy,
                    screen: op.screen,
                    plane: op.plane,
                    layer: op.layer,
                },
                root_idx,
            });
        }

        // Exact pixel hit-testing when the sprite sheet is resident.
        if has_sheet {
            let Some(sheet) = sheet_cache.get(op.icon.as_str()).and_then(Option::as_ref) else {
                continue;
            };
            let Some((cell_x, cell_y, _frame_w, frame_h)) =
                resolve_frame_cell(sheet, op, camera, now_ms, time_ds)
            else {
                continue;
            };
            let sheet_w = sheet.sheet_width();
            let sheet_h = sheet.sheet_height();
            // PNG rows are top-down while BYOND `iy` is bottom-up.
            let px_x = cell_x + ix as u32;
            let px_y = cell_y + (frame_h.saturating_sub(1)).saturating_sub(iy as u32);
            if px_x < sheet_w && px_y < sheet_h {
                if let Some(mut pixel) = sheet.sample_rgba(px_x, px_y) {
                    for color in &op.colors {
                        if let Some(mat) = parse_color(color) {
                            apply_color_matrix_rgba(&mut pixel, &mat);
                        }
                    }
                    for &anchor_idx in chain[..chain_len].iter().rev() {
                        for color in &ops[anchor_idx].colors {
                            if let Some(mat) = parse_color(color) {
                                apply_color_matrix_rgba(&mut pixel, &mat);
                            }
                        }
                    }
                    if pixel[3] > 0 {
                        return Some(RankedHit {
                            hit: HitResult {
                                id: target_id,
                                ix,
                                iy,
                                vx,
                                vy,
                                screen: op.screen,
                                plane: op.plane,
                                layer: op.layer,
                            },
                            root_idx,
                        });
                    }
                }
            }
        } else {
            // Unloaded/failed sprite (`mouse_opacity == 1`, `sheet.is_none()`):
            // 1. Honor explicit alpha-zeroing color matrices on the op or its enclosing group.
            if !op.colors.is_empty() || chain_len > 0 {
                let mut white = [255u8, 255, 255, 255];
                let mut black = [0u8, 0, 0, 255];
                for color in &op.colors {
                    if let Some(mat) = parse_color(color) {
                        apply_color_matrix_rgba(&mut white, &mat);
                        apply_color_matrix_rgba(&mut black, &mat);
                    }
                }
                for &anchor_idx in chain[..chain_len].iter().rev() {
                    for color in &ops[anchor_idx].colors {
                        if let Some(mat) = parse_color(color) {
                            apply_color_matrix_rgba(&mut white, &mat);
                            apply_color_matrix_rgba(&mut black, &mat);
                        }
                    }
                }
                if white[3] == 0 && black[3] == 0 {
                    continue;
                }
            }

            // 2. If the same `(target_id, op.screen)` already owns a resident clickable sprite
            //    (e.g., a wall fixture whose base sprite is loaded while a secondary overlay is
            //    still pending, or a mob with loaded bodyparts and an unloaded hat), do NOT expand
            //    it into a 32×32 box — let its resident sprite decide exact pixel hits!
            // 3. Otherwise the entity itself is genuinely unloaded (e.g., unloaded mob, dropped
            //    item, inventory item, or HUD button): return immediately in front-to-back draw
            //    order so loaded lower layers (floor turfs, tables, inventory slot backgrounds,
            //    or world tiles beneath HUD) never override and hide the foreground target!
            let key = (target_id, op.screen);
            let has_resident = match resident_target_cache.iter().find(|(k, _)| *k == key) {
                Some(&(_, cached)) => cached,
                None => {
                    let computed = target_has_resident_clickable_sprite(
                        ops,
                        anchors,
                        plane_modes,
                        target_id,
                        op.screen,
                        camera,
                        now_ms,
                        time_ds,
                        sheet_cache,
                        sheet_lookup,
                    );
                    resident_target_cache.push((key, computed));
                    computed
                }
            };
            if !has_resident {
                return Some(RankedHit {
                    hit: HitResult {
                        id: target_id,
                        ix,
                        iy,
                        vx,
                        vy,
                        screen: op.screen,
                        plane: op.plane,
                        layer: op.layer,
                    },
                    root_idx,
                });
            }
        }
    }
    None
}

/// Helper to format a BYOND screen-loc click parameter (`"tileX:pxX,tileY:pxY"`).
pub fn format_click_screen_loc(cursor_logical: LogicalVec2) -> String {
    let tile = TILE_LOGICAL.get();
    let tx = (cursor_logical.x.get() / tile).floor() as i32 + 1;
    let px = (cursor_logical.x.get().rem_euclid(tile)).floor() as i32 + 1;
    let ty = (cursor_logical.y.get() / tile).floor() as i32 + 1;
    let py = (cursor_logical.y.get().rem_euclid(tile)).floor() as i32 + 1;
    format!("{tx}:{px},{ty}:{py}")
}

/// Helper converting LogicalPx coordinates to tile coords.
pub fn logical_to_tile(p: LogicalPx) -> i32 {
    (p.get() / TILE_LOGICAL.get()).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{App, DecodedView, ScreenObjRow};
    use crate::scene::dmi::DmiMetadata;
    use std::sync::Arc;

    fn empty_view(cx: i32, cy: i32, rx: i32, ry: i32) -> DecodedView {
        DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: None,
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: None,
            sight_flags: 0,
            cx,
            cy,
            cz: Some(1),
            rx,
            ry,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        }
    }

    #[test]
    fn plane_zero_screen_objects_stay_on_plane_zero_in_hit_test() {
        let mut view = empty_view(10, 10, 7, 7);
        view.screen.push(ScreenObjRow {
            id: 700,
            screen_loc: "1,1".into(),
            name: "lobby_title".into(),
            app: Arc::new(App {
                i: Some("icons/title.png".into()),
                p: None, // Server omits `"p"` when plane == 0!
                ..Default::default()
            }),
        });
        let ops = build_hit_test_ops(&view);
        assert_eq!(ops.len(), 1);
        assert_eq!(
            ops[0].plane, 0,
            "omitted screen plane must remain 0, not HUD_PLANE=40"
        );
    }

    #[test]
    fn transformed_screen_hit_reports_visual_and_icon_coordinates() {
        // A 32px screen object at (2,2) starts out centered on (48,48).
        let check = |tr, x, y, visual: (i32, i32), icon| {
            let mut view = empty_view(10, 10, 2, 2);
            view.screen.push(ScreenObjRow {
                id: 701,
                screen_loc: "2,2".into(),
                name: "panel".into(),
                app: Arc::new(App {
                    i: Some("panel.dmi".into()),
                    m: Some(2),
                    tr: Some(tr),
                    ..Default::default()
                }),
            });
            let mut cam = CameraFollow::default();
            cam.on_view(&view, 0.0);
            let ops = build_hit_test_ops(&view);
            let hit = hit_test(&ops, &cam, LogicalVec2::new(x, y), 0.0, 0.0, |_| None)
                .expect("point inside the transformed screen object");
            assert_eq!((hit.ix, hit.iy), icon);
            assert_eq!((hit.vx, hit.vy), (Some(visual.0), Some(visual.1)));
        };

        // Horizontal scaling leaves the full vertical range available.
        let scale = [2.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        check(scale, 16.5, 32.5, (0, 0), (0, 0));
        check(scale, 79.5, 63.5, (63, 31), (31, 31));

        // A quarter turn, stretch and translation give bounds (37,13)..(69,77).
        let turn = [0.0, -1.0, 5.0, 2.0, 0.0, -3.0];
        check(turn, 37.5, 13.5, (0, 0), (0, 31));
        check(turn, 68.5, 76.5, (31, 63), (31, 0));
    }

    #[test]
    fn keep_together_rotated_group_hit_test_unwinds_anchor_transform() {
        // 90° CCW rotation `[0, -1, 0, 1, 0, 0]` around center (16, 16) maps offset overlay
        // at (+16, 0) to (0, +16) relative to anchor center!
        let atom = AtomRow {
            id: 88,
            x: 10,
            y: 10,
            rank: 2,
            name: "lying_mob".into(),
            app: Arc::new(App {
                i: Some("mob.dmi".into()),
                s: Some("base".into()),
                f: Some(32), // KEEP_TOGETHER
                tr: Some([0.0, -1.0, 0.0, 1.0, 0.0, 0.0]),
                m: Some(2),
                o: Some(vec![App {
                    i: Some("hat.dmi".into()),
                    x: Some(16.0),
                    m: Some(2),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        let mut view = empty_view(10, 10, 2, 2);
        view.atoms.push(atom);
        let mut cam = CameraFollow::default();
        cam.on_view(&view, 0.0);
        let ops = build_hit_test_ops(&view);
        let sheet = Arc::new(DecodedSpriteSheet {
            path: "hat.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });

        // Tile (10,10) with origin (8,8) sits at logical (64,64), center (80,80).
        // Unrotated hat spans x=[80..112], y=[64..96]; after 90° CCW around (80,80),
        // point (80, 104) maps back to local (104, 80) which is inside the hat!
        let hit = hit_test(&ops, &cam, LogicalVec2::new(80.0, 104.0), 0.0, 0.0, |_| {
            Some(Arc::clone(&sheet))
        })
        .expect("rotated KEEP_TOGETHER overlay should register click");
        assert_eq!(hit.id, 88);
    }

    #[test]
    fn compute_stage_present_rect_respects_zoom_letterbox_and_integer_crisp() {
        let cfg = ViewportConfig {
            icon_size: 0,
            zoom: 0.0,
            zoom_mode: ZoomMode::Normal,
            letterbox: true,
            integer_crisp: true,
        };
        // 480x480 logical inside 1000x1000 stage -> integer crisp zoom 2x -> 960x960 centered at (20,20)
        let r = compute_stage_present_rect([0, 0, 1000, 1000], [480.0, 480.0], &cfg);
        assert_eq!(r, [20, 20, 960, 960]);

        // Fixed zoom=1.5 -> 720x720 centered at (140, 140)
        let cfg_fixed = ViewportConfig {
            zoom: 1.5,
            integer_crisp: false,
            ..cfg
        };
        let r2 = compute_stage_present_rect([0, 0, 1000, 1000], [480.0, 480.0], &cfg_fixed);
        assert_eq!(r2, [140, 140, 720, 720]);

        // BYOND `zoom-mode=distort` means fractional nearest-neighbor filtering, NOT aspect-free
        // stretching: with `letterbox: true` it preserves aspect ratio (pillarbox/letterbox bars).
        let cfg_distort_letterbox = ViewportConfig {
            zoom_mode: ZoomMode::Distort,
            letterbox: true,
            integer_crisp: false,
            ..cfg
        };
        // 21:9 ultrawide (3440x1440) displaying a square 480x480 map -> centered 1440x1440 with 1000px pillarbox bars.
        let r_ultra = compute_stage_present_rect(
            [0, 0, 3440, 1440],
            [480.0, 480.0],
            &cfg_distort_letterbox,
        );
        assert_eq!(r_ultra, [1000, 0, 1440, 1440]);
        // Narrow tall stage (600x900) displaying a 608x480 (19x15) map -> letterbox bars top & bottom.
        let r_narrow = compute_stage_present_rect(
            [10, 20, 600, 900],
            [608.0, 480.0],
            &cfg_distort_letterbox,
        );
        assert_eq!(r_narrow, [10, 233, 600, 474]);

        // Only `letterbox: false` stretches to fill the full non-square stage.
        let cfg_stretch = ViewportConfig {
            zoom_mode: ZoomMode::Distort,
            letterbox: false,
            integer_crisp: false,
            ..cfg
        };
        let r3 = compute_stage_present_rect([10, 20, 1200, 800], [480.0, 480.0], &cfg_stretch);
        assert_eq!(r3, [10, 20, 1200, 800]);
    }

    #[test]
    fn departing_view_edge_preserves_exiting_strip_and_honors_edge_forget() {
        let mk_turf = |id: u64, x: i32, y: i32| AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("turf.dmi".into()),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        // Previous view centered at (10,10) rx=2 ry=2 -> x=[8..12].
        // Camera moves east to (11,10) -> x=[9..13], gliding from ox=-32 (Wait: ox=+32 means old_left = left - 1 = 8).
        let prev_atoms = vec![mk_turf(1, 8, 10), mk_turf(2, 9, 10), mk_turf(3, 8, 11)];
        let mut next = empty_view(11, 10, 2, 2);
        next.atoms = vec![mk_turf(2, 9, 10), mk_turf(4, 13, 10)];

        // Without edge_forget, both departing edge turfs at x=8 are preserved during glide.
        let dep = departing_view_edge(&prev_atoms, &next, 32.0, 0.0, &[]);
        let dep_ids: Vec<u64> = dep.iter().map(|a| a.id).collect();
        assert_eq!(dep_ids, vec![1, 3]);

        // Revoking (8, 11) via `edge_forget` drops tile 3 while preserving tile 1!
        let dep2 = departing_view_edge(&prev_atoms, &next, 32.0, 0.0, &[(8, 11)]);
        let dep_ids2: Vec<u64> = dep2.iter().map(|a| a.id).collect();
        assert_eq!(dep_ids2, vec![1]);
    }

    #[test]
    fn camera_follow_default_enables_smooth_camera_and_standard_radius() {
        let cam = CameraFollow::default();
        assert!(cam.smooth_camera);
        assert_eq!(cam.rx, 7);
        assert_eq!(cam.ry, 7);
        assert_eq!(cam.cx, 0);
        assert_eq!(cam.cy, 0);
    }

    #[test]
    fn camera_follow_retains_departing_edge_on_all_four_directions_and_mid_glide_ticks() {
        let mk_grid = |cx: i32, cy: i32, rx: i32, ry: i32| -> DecodedView {
            let mut v = empty_view(cx, cy, rx, ry);
            v.tl = 0.5;
            v.eye_glide = Some(8.0);
            for y in (cy - ry)..=(cy + ry) {
                for x in (cx - rx)..=(cx + rx) {
                    let id = ((y as u64) << 16) | (x as u64);
                    v.atoms.push(AtomRow {
                        id,
                        x,
                        y,
                        rank: 0,
                        name: "floor".into(),
                        app: Arc::new(App {
                            i: Some("turf.dmi".into()),
                            ..Default::default()
                        }),
                        glide: None,
                        loc: None,
                        anchor_x: None,
                        anchor_y: None,
                        loc_mouse: None,
                        loc_plane: None,
                        pose: None,
                    });
                }
            }
            v
        };

        // Check all 4 cardinal directions:
        // South (cy: 100->99) must retain TOP row y=102 (prev_top),
        // North (cy: 100->101) must retain BOTTOM row y=98 (prev_bottom),
        // West  (cx: 100->99) must retain RIGHT col x=102 (prev_right),
        // East  (cx: 100->101) must retain LEFT col x=98 (prev_left).
        for (label, dx, dy, expect_x, expect_y) in [
            ("south", 0, -1, 100, 102),
            ("north", 0, 1, 100, 98),
            ("west", -1, 0, 102, 100),
            ("east", 1, 0, 98, 100),
        ] {
            let mut cam = CameraFollow::new(true);
            let v0 = mk_grid(100, 100, 2, 2);
            cam.on_view(&v0, 0.0);

            let v1 = mk_grid(100 + dx, 100 + dy, 2, 2);
            cam.on_view(&v1, 50.0);
            let dep1 = cam.departing_atoms(60.0);
            assert!(
                dep1.iter().any(|a| a.x == expect_x && a.y == expect_y),
                "{label}: expected departing tile ({expect_x},{expect_y}) right after move, got {:?}",
                dep1.iter().map(|a| (a.x, a.y)).collect::<Vec<_>>()
            );

            // A non-moving server tick arriving mid-glide (100ms) MUST NOT wipe the departing strip!
            cam.on_view(&v1, 100.0);
            let dep2 = cam.departing_atoms(110.0);
            assert!(
                dep2.iter().any(|a| a.x == expect_x && a.y == expect_y),
                "{label}: mid-glide tick wiped departing tile ({expect_x},{expect_y})!"
            );
        }
    }

    #[test]
    fn camera_follow_applies_continuous_trajectory_to_items_including_throws_and_pixel_nudges() {
        let mk_view = |item_x: i32, item_y: i32, px: f32, py: f32| -> DecodedView {
            let mut v = empty_view(50, 50, 5, 5);
            v.tl = 0.5;
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.atoms.push(AtomRow {
                id: 1,
                x: 50,
                y: 50,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App::default()),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v.atoms.push(AtomRow {
                id: 99,
                x: item_x,
                y: item_y,
                rank: 1,
                name: "toolbox".into(),
                app: Arc::new(App {
                    x: Some(px),
                    y: Some(py),
                    ..Default::default()
                }),
                glide: Some(0.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        let mut cam = CameraFollow::new(true);
        cam.on_view(&mk_view(50, 50, 0.0, 0.0), 0.0);

        // 1. Multi-tile glide_size=0 throw glides smoothly (curved Hermite trajectory).
        cam.on_view(&mk_view(53, 50, 0.0, 0.0), 50.0);
        let off1 = cam.atom_offset(99, 50.0);
        assert!((off1[0] + 96.0).abs() < 1e-3, "expected -96px throw start, got {off1:?}");
        assert!(cam.has_active_glides(75.0));

        // 2. Mid-glide diagonal turn North preserves X residual instead of snapping onto grid corner.
        let before_turn = cam.atom_offset(99, 90.0);
        assert!(before_turn[0] < -10.0);
        cam.on_view(&mk_view(53, 51, 0.0, 0.0), 90.0);
        let after_turn = cam.atom_offset(99, 90.0);
        assert!(
            (after_turn[0] - before_turn[0]).abs() < 1e-3,
            "item snapped X at corner: before={before_turn:?} after={after_turn:?}"
        );
        assert!((after_turn[1] + 32.0).abs() < 1e-3);

        // 3. After settling, within-tile pixel_x/pixel_y drop/nudge glides smoothly too,
        //    without falsely toggling `is_atom_moving` (DMI `movement = 1`)!
        cam.on_view(&mk_view(53, 51, 8.0, -6.0), 600.0);
        let nudge_start = cam.atom_offset(99, 600.0);
        assert!((nudge_start[0] + 8.0).abs() < 1e-3);
        assert!((nudge_start[1] - 6.0).abs() < 1e-3);
        assert!(
            !cam.is_atom_moving(99, 600.0),
            "pure pixel nudge on stationary atom must not trigger DMI movement=1 state"
        );
        let nudge_mid = cam.atom_offset(99, 630.0);
        assert!(nudge_mid[0] > -8.0 && nudge_mid[0] < 0.0);
    }

    #[test]
    fn disabling_smooth_camera_mid_glide_immediately_zeroes_all_offsets_and_active_flags() {
        let mk_view = |eye_x: i32, item_x: i32| -> DecodedView {
            let mut v = empty_view(eye_x, 50, 3, 3);
            v.tl = 0.5;
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.atoms.push(AtomRow {
                id: 1,
                x: eye_x,
                y: 50,
                rank: 2,
                name: "observer".into(),
                app: Arc::new(App::default()),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v.atoms.push(AtomRow {
                id: 42,
                x: item_x,
                y: 50,
                rank: 1,
                name: "crate".into(),
                app: Arc::new(App::default()),
                glide: Some(0.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        let mut cam = CameraFollow::new(true);
        cam.on_view(&mk_view(50, 50), 0.0);
        cam.on_view(&mk_view(51, 52), 50.0);
        assert!(cam.has_active_glides(60.0));
        assert!(cam.atom_offset(42, 60.0)[0].abs() > 1.0);
        assert!(cam.camera_offset(60.0).x.get().abs() > 1.0);

        // Toggle `smooth_camera` off mid-glide (before next `on_view` arrives).
        cam.smooth_camera = false;
        assert!(!cam.has_active_glides(60.0));
        assert_eq!(cam.atom_offset(42, 60.0), [0.0, 0.0]);
        assert_eq!(cam.camera_offset(60.0), LogicalVec2::new(0.0, 0.0));
        assert!(cam.departing_atoms(60.0).is_empty());
    }

    #[test]
    fn stationary_pixel_oscillation_and_large_pixel_snaps_do_not_flicker_or_linger() {
        let mk_view = |px: f32, py: f32, has_anim: bool| -> DecodedView {
            let mut v = empty_view(142, 83, 7, 7);
            v.tl = 0.5;
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.atoms.push(AtomRow {
                id: 1,
                x: 142,
                y: 83,
                rank: 2,
                name: "observer".into(),
                app: Arc::new(App::default()),
                glide: Some(32.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v.atoms.push(AtomRow {
                id: 777,
                x: 144,
                y: 86,
                rank: 1,
                name: "vent".into(),
                app: Arc::new(App {
                    x: Some(px),
                    y: Some(py),
                    an: if has_anim {
                        Some(vec![crate::protocol::AnimTrack {
                            s: 0.0,
                            st: Vec::new(),
                            l: None,
                            parallel: None,
                            mode: None,
                        }])
                    } else {
                        None
                    },
                    ..Default::default()
                }),
                glide: Some(0.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        let mut cam = CameraFollow::new(true);
        cam.on_view(&mk_view(0.0, 0.0, false), 0.0);

        // 1. Rapid back-and-forth +/-2px oscillation snaps cleanly without compounding Hermite jitter.
        cam.on_view(&mk_view(2.0, 0.0, false), 50.0);
        assert!(!cam.is_atom_moving(777, 60.0));
        cam.on_view(&mk_view(-2.0, 0.0, false), 90.0);
        assert_eq!(cam.atom_offset(777, 90.0), [0.0, 0.0]);
        assert!(!cam.has_active_glides(90.0));

        // 2. Large (>32px) visual pixel snap clears any active pixel glide immediately.
        cam.on_view(&mk_view(4.0, 0.0, false), 300.0);
        assert!(cam.atom_offset(777, 310.0)[0].abs() > 0.5);
        cam.on_view(&mk_view(-64.0, 0.0, false), 330.0);
        assert_eq!(cam.atom_offset(777, 330.0), [0.0, 0.0]);

        // 3. Starting a DM `animate()` track clears any stale client pixel glide on that atom.
        cam.on_view(&mk_view(-60.0, 0.0, false), 500.0);
        assert!(cam.atom_offset(777, 510.0)[0].abs() > 0.5);
        cam.on_view(&mk_view(-56.0, 0.0, true), 520.0);
        assert_eq!(cam.atom_offset(777, 520.0), [0.0, 0.0]);
    }

    #[test]
    fn departing_view_edge_deduplicates_ids_and_excludes_interior_chamber_tiles() {
        let mk_atom = |id: u64, x: i32, y: i32, rank: u8| AtomRow {
            id,
            x,
            y,
            rank,
            name: "atom".into(),
            app: Arc::new(App::default()),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        // Next view centered at (143, 83) rx=5 ry=5 -> x=[138..148], y=[78..88].
        // Chamber tiles (143, 86) and (144, 86) are strictly interior; departing edge is x=137.
        let prev = vec![
            mk_atom(1, 137, 83, 0),
            mk_atom(1, 137, 83, 0), // duplicate ID from chained prev + departing
            mk_atom(2, 143, 86, 0), // interior space chamber tile (dropped from next)
            mk_atom(3, 140, 83, 0), // shared turf
        ];
        let mut next = empty_view(143, 83, 5, 5);
        next.atoms = vec![mk_atom(3, 140, 83, 0), mk_atom(4, 148, 83, 0)];

        let dep = departing_view_edge(&prev, &next, 32.0, 0.0, &[]);
        let ids: Vec<u64> = dep.iter().map(|a| a.id).collect();
        assert_eq!(ids, vec![1], "must deduplicate IDs and never retain interior tiles");
    }

    #[test]
    fn wall_fixture_picks_only_visible_pixels_214() {
        let mut view = empty_view(5, 5, 1, 1);
        let row = |id, y, app| AtomRow {
            id, x: 5, y, rank: 1, name: "fixture".into(), app: Arc::new(app),
            glide: None, loc: None, anchor_x: None, anchor_y: None, loc_mouse: None, loc_plane: None,
            pose: None,
        };
        let item = App { p: Some(-4), m: Some(2), ..Default::default() };
        view.atoms.push(row(601, 5, item.clone()));
        view.atoms.push(row(602, 6, item));
        view.screen.push(ScreenObjRow {
            id: 604, screen_loc: "CENTER".into(), name: "emissive".into(),
            app: Arc::new(App { f: Some(PLANE_MASTER), p: Some(-46), m: Some(0), ..Default::default() }),
        });
        // Synthetic four-direction atlas: only one wall pixel per frame.
        let marks = [(2, 16, 0), (1, 16, 31), (4, 31, 16), (8, 0, 16)];
        let mut rgba = vec![0; 128 * 32 * 4];
        for (n, &(_, x, y)) in marks.iter().enumerate() {
            rgba[((31 - y) * 128 + n * 32 + x) * 4 + 3] = 255;
        }
        let sheet = Arc::new(DecodedSpriteSheet {
            path: "fixture.dmi".into(), width: 128, height: 32, rgba,
            meta: crate::scene::dmi::parse_dmi_description("state = \"tube\"\ndirs = 4\nframes = 1"),
        });
        let glow = Arc::new(DecodedSpriteSheet {
            path: "spill.dmi".into(), width: 32, height: 32, rgba: vec![90; 32 * 32 * 4],
            meta: DmiMetadata::default(),
        });
        let mut camera = CameraFollow::default();
        camera.on_view(&view, 0.0);
        let pick = |app, x: f32, y: f32| {
            let mut scene = view.clone();
            scene.atoms.push(row(603, 5, app));
            let ops = build_hit_test_ops(&scene);
            let cursor = LogicalVec2::new(32.5 + x, 32.5 + y);
            hit_test(&ops, &camera, cursor, 0.0, 0.0, |path| match path {
                "fixture.dmi" => Some(Arc::clone(&sheet)),
                "spill.dmi" => Some(Arc::clone(&glow)),
                _ => None,
            }).map(|hit| hit.id)
        };
        let base = App {
            i: Some("fixture.dmi".into()), s: Some("tube".into()), p: Some(-4), l: Some(4.25),
            ..Default::default()
        };
        let spill = App { i: Some("spill.dmi".into()), ..Default::default() };
        for (dir, x, y) in marks {
            let (x, y) = (x as f32, y as f32);
            let offset = |v| if v == 16.0 { 0.0 } else if v < 16.0 { -24.0 } else { 24.0 };
            for (dx, dy) in [(0.0, 0.0), (offset(x), offset(y))] {
                let lamp = App {
                    d: Some(dir), x: Some(dx), y: Some(dy),
                    o: Some(vec![
                        App { p: Some(-46), f: Some(98), ..spill.clone() },
                        App { i: Some("pending.dmi".into()), ..Default::default() },
                    ]),
                    ..base.clone()
                };
                assert_eq!(pick(lamp.clone(), 16.0, 16.0), Some(601), "pending image is not a box");
                assert_eq!(pick(lamp, x + dx, y + dy), Some(603));
            }
        }
        let inset = App {
            d: Some(1), f: Some(32), o: Some(vec![App { b: Some(5), ..spill.clone() }]),
            ..base.clone()
        };
        assert_eq!(pick(inset.clone(), 16.0, 16.0), Some(601));
        assert_eq!(pick(inset, 16.0, 31.0), Some(603));
        let projection = App { p: Some(25), y: Some(32.0), s: Some("unres_1".into()), ..spill };
        let door = |overlay| App { o: Some(vec![overlay]), ..base.clone() };
        assert_eq!(pick(door(projection.clone()), 16.0, 33.0), Some(602));
        assert_eq!(pick(door(App { vi: Some(605), ..projection.clone() }), 16.0, 33.0), Some(605));
        assert_eq!(pick(door(App { s: Some("panel".into()), ..projection.clone() }), 16.0, 33.0), Some(603));
        assert_eq!(pick(door(App { m: Some(1), ..projection.clone() }), 16.0, 33.0), Some(603));
        let cone = App {
            i: Some("spill.dmi".into()), p: Some(11), z: Some(32.0), b: Some(2), f: Some(14),
            ..Default::default()
        };
        assert_eq!(pick(App { u: Some(vec![cone.clone()]), ..base.clone() }, 16.0, 33.0), Some(602));
        assert_eq!(pick(door(App { f: None, ..cone }), 16.0, 33.0), Some(603));
        let boxed = App { m: Some(2), ..door(projection) };
        assert_eq!(pick(boxed.clone(), 16.0, 16.0), Some(603));
        assert_eq!(pick(boxed, 16.0, 33.0), Some(602));
    }

    #[test]
    fn light_overlay_on_o_lighting_visual_plane_does_not_expand_mob_hitbox() {
        let pm = |id: u64, plane: i32, m: Option<u8>, rt: Option<&str>| ScreenObjRow {
            id,
            screen_loc: "CENTER".into(),
            name: format!("pm_{plane}").into(),
            app: Arc::new(App {
                f: Some(PLANE_MASTER),
                p: Some(plane),
                m,
                rt: rt.map(str::to_string),
                ..Default::default()
            }),
        };
        let relay = |id: u64, dst_plane: i32, rs: &str, m: Option<u8>| ScreenObjRow {
            id,
            screen_loc: "1,1".into(),
            name: format!("relay_{rs}").into(),
            app: Arc::new(App {
                f: Some(1024 | 32), // PASS_MOUSE | KEEP_TOGETHER
                p: Some(dst_plane),
                rs: Some(rs.to_string()),
                m,
                ..Default::default()
            }),
        };

        // 7×7 grid centered at (10, 10) -> tiles (7..=13, 7..=13), logical origin (7, 7).
        let mut view = empty_view(10, 10, 3, 3);
        view.mob_id = Some(500);
        view.eye_id = Some(500);

        // Floor tiles across the grid on FLOOR_PLANE (-6).
        for ty in 7..=13 {
            for tx in 7..=13 {
                view.atoms.push(AtomRow {
                    id: 1000 + (ty as u64) * 100 + (tx as u64),
                    x: tx,
                    y: ty,
                    rank: 0,
                    name: "floor".into(),
                    app: Arc::new(App {
                        i: Some("floor.dmi".into()),
                        s: Some("tile".into()),
                        p: Some(-6), // FLOOR_PLANE
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                    pose: None,
                });
            }
        }

        // Player mob at center (10, 10) on GAME_PLANE (-4), carrying a 256×256 light overlay
        // AND directional cone on O_LIGHTING_VISUAL_PLANE (11) just like TG/Nova light_overlay.dm!
        view.atoms.push(AtomRow {
            id: 500,
            x: 10,
            y: 10,
            rank: 2,
            name: "PlayerWithLantern".into(),
            app: Arc::new(App {
                i: Some("mob.dmi".into()),
                s: Some("human".into()),
                p: Some(-4), // GAME_PLANE
                m: Some(1),
                u: Some(vec![
                    App {
                        i: Some("icons/effects/light_overlays/light_256.dmi".into()),
                        s: Some("light".into()),
                        p: Some(11), // O_LIGHTING_VISUAL_PLANE
                        f: Some(2 | 4 | 8), // RESET_COLOR | RESET_ALPHA | RESET_TRANSFORM
                        a: Some(230.0),
                        b: Some(2), // BLEND_ADD
                        tr: Some([1.0, 0.0, -112.0, 0.0, 1.0, -112.0]),
                        ..Default::default()
                    },
                    App {
                        i: Some("icons/effects/light_overlays/light_cone.dmi".into()),
                        s: Some("light".into()),
                        p: Some(11), // O_LIGHTING_VISUAL_PLANE
                        f: Some(2 | 4 | 8),
                        a: Some(110.0),
                        b: Some(2),
                        tr: Some([1.0, 0.0, -32.0, 0.0, 1.0, -32.0]),
                        ..Default::default()
                    },
                ]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        // Adjacent enemy mob at (11, 10) on GAME_PLANE (-4) (inside the 256×256 light radius!).
        view.atoms.push(AtomRow {
            id: 600,
            x: 11,
            y: 10,
            rank: 2,
            name: "SyndicateAgent".into(),
            app: Arc::new(App {
                i: Some("mob.dmi".into()),
                s: Some("human".into()),
                p: Some(-4),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        // Dropped floor item 2 tiles away at (8, 10) on GAME_PLANE (-4) (also inside light radius!).
        view.atoms.push(AtomRow {
            id: 700,
            x: 8,
            y: 10,
            rank: 1,
            name: "Wrench".into(),
            app: Arc::new(App {
                i: Some("item.dmi".into()),
                s: Some("wrench".into()),
                p: Some(-4),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        // TG/Nova plane master graph + HUD button at top-left (1,1) on HUD_PLANE (40).
        view.screen = vec![
            pm(1, -6, None, Some("*floor")),
            relay(2, 20, "*floor", None),
            pm(3, -4, None, Some("*game")),
            relay(4, -1, "*game", None),
            pm(5, -1, None, Some("*game_world")),
            relay(6, 20, "*game_world", None),
            pm(7, 20, None, Some("*unlit_game")),
            relay(8, 50, "*unlit_game", None),
            pm(9, 50, None, Some("*game_plate")),
            relay(10, 57, "*game_plate", None),
            pm(11, 57, None, None),
            pm(12, 40, None, Some("*hud")),
            relay(13, 55, "*hud", None),
            pm(14, 55, None, Some("*non_game")),
            relay(15, 57, "*non_game", None),
            // O_LIGHTING_VISUAL_PLANE (11): mouse_opacity = 0!
            pm(20, 11, Some(0), Some("*o_light_visual")),
            relay(21, 21, "*o_light_visual", Some(0)),
            pm(22, 21, Some(0), Some("*o_light_plate")),
            relay(23, 22, "*o_light_plate", Some(0)),
            pm(24, 22, Some(0), Some("*lighting_plate")),
            relay(25, 50, "*lighting_plate", Some(0)),
            // Clickable HUD button at bottom-left tile (1,1) -> logical [0..32, 0..32]
            ScreenObjRow {
                id: 900,
                screen_loc: "1,1".into(),
                name: "IntentButton".into(),
                app: Arc::new(App {
                    i: Some("hud.dmi".into()),
                    s: Some("btn".into()),
                    p: Some(40),
                    ..Default::default()
                }),
            },
        ];

        let mut cam = CameraFollow::default();
        cam.on_view(&view, 0.0);
        let ops = build_hit_test_ops(&view);

        let mk_sheet = |path: &str, w: u32, h: u32| {
            Arc::new(DecodedSpriteSheet {
                path: path.into(),
                width: w,
                height: h,
                rgba: vec![255; (w * h * 4) as usize],
                meta: DmiMetadata {
                    version: "4.0".into(),
                    width: w,
                    height: h,
                    states: Default::default(),
                    total_frames: 1,
                },
            })
        };
        let sheet_32 = mk_sheet("32.dmi", 32, 32);
        let sheet_96 = mk_sheet("light_cone.dmi", 96, 96);
        let sheet_256 = mk_sheet("light_256.dmi", 256, 256);
        let lookup = |p: &str| {
            if p.contains("light_256") {
                Some(Arc::clone(&sheet_256))
            } else if p.contains("light_cone") {
                Some(Arc::clone(&sheet_96))
            } else {
                Some(Arc::clone(&sheet_32))
            }
        };

        // Helper: center of tile (tx, ty) in logical coords (origin = (7, 7)).
        let tile_center = |tx: i32, ty: i32| {
            LogicalVec2::new((tx - 7) as f32 * 32.0 + 16.0, (ty - 7) as f32 * 32.0 + 16.0)
        };

        // 1. Clicking player's own tile (10, 10) hits player (500).
        let hit_self = hit_test(&ops, &cam, tile_center(10, 10), 0.0, 0.0, lookup)
            .expect("clicking player tile must hit player");
        assert_eq!(hit_self.id, 500);
        assert_eq!(hit_self.plane, -4);

        // 2. Clicking adjacent enemy at (11, 10) hits enemy (600), NEVER self (#185)!
        let hit_enemy = hit_test(&ops, &cam, tile_center(11, 10), 0.0, 0.0, lookup)
            .expect("clicking adjacent enemy must hit enemy");
        assert_eq!(hit_enemy.id, 600);

        // 3. Clicking dropped floor item 2 tiles away at (8, 10) hits item (700), NEVER player (#177)!
        let hit_item = hit_test(&ops, &cam, tile_center(8, 10), 0.0, 0.0, lookup)
            .expect("clicking floor item inside light circle must hit item");
        assert_eq!(hit_item.id, 700);

        // 4. Clicking empty floor tiles 1, 2, and 3 tiles away inside the 256×256 light overlay
        //    MUST hit those floor turfs, NEVER the light-holding player (#179)!
        for (fx, fy) in [(10, 11), (10, 12), (12, 12), (7, 10), (13, 10), (10, 7)] {
            let expected_floor_id = 1000 + (fy as u64) * 100 + (fx as u64);
            let hit_floor = hit_test(&ops, &cam, tile_center(fx, fy), 0.0, 0.0, lookup)
                .expect("empty floor inside light overlay must be clickable");
            assert_eq!(
                hit_floor.id, expected_floor_id,
                "tile ({fx},{fy}) hit wrong atom {} (expected floor {expected_floor_id})",
                hit_floor.id
            );
        }

        // 5. HUD button at bottom-left (1,1) remains clickable on HUD_PLANE (40).
        let hit_hud = hit_test(&ops, &cam, LogicalVec2::new(16.0, 16.0), 0.0, 0.0, lookup)
            .expect("HUD button must remain clickable");
        assert_eq!(hit_hud.id, 900);
        assert!(hit_hud.screen);
    }

    #[test]
    fn pushed_movable_glides_smoothly_for_both_simultaneous_and_stationary_pushes() {
        let mk_view = |player_x: i32, crate_x: i32, crate_glide: Option<f32>| -> DecodedView {
            let mut v = empty_view(player_x, 50, 5, 5);
            v.tl = 0.5;
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.atoms.push(AtomRow {
                id: 1,
                x: player_x,
                y: 50,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App::default()),
                glide: Some(16.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v.atoms.push(AtomRow {
                id: 42,
                x: crate_x,
                y: 50,
                rank: 1,
                name: "crate".into(),
                app: Arc::new(App::default()),
                glide: crate_glide,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        // Case 1: PushAM (player walks East into crate: both player and crate move 1 tile East).
        for crate_glide in [None, Some(0.0), Some(8.0), Some(16.0)] {
            let mut cam = CameraFollow::new(true);
            cam.on_view(&mk_view(50, 51, crate_glide), 0.0);
            cam.on_view(&mk_view(51, 52, crate_glide), 50.0);
            assert!(
                cam.has_active_glides(60.0),
                "crate_glide={crate_glide:?}: expected active glide after push"
            );
            let crate_start = cam.atom_offset(42, 50.0);
            let crate_mid = cam.atom_offset(42, 85.0);
            assert!((crate_start[0] + 32.0).abs() < 1e-3);
            assert!(
                crate_mid[0] > -32.0 && crate_mid[0] < 0.0,
                "crate_glide={crate_glide:?}: crate snapped instead of gliding smoothly (mid={crate_mid:?})"
            );
        }

        // Case 2: Stationary push (Move_Pulled: player stays at x=50, crate pushed from 51 -> 52).
        let mut cam = CameraFollow::new(true);
        cam.on_view(&mk_view(50, 51, Some(16.0)), 0.0);
        cam.on_view(&mk_view(50, 52, Some(16.0)), 50.0);
        assert!(cam.has_active_glides(70.0));
        let mid = cam.atom_offset(42, 85.0);
        assert!(mid[0] > -32.0 && mid[0] < 0.0);
    }

    #[test]
    fn peering_eye_pixel_and_client_anim_shift_world_hit_test_while_keeping_hud_pinned() {
        use crate::protocol::{AnimStep, AnimTrack};

        let mut view = empty_view(10, 10, 3, 3);
        view.wt = Some(100.0);
        // Peer East by 64px (2 tiles) and North by 32px (1 tile) via SINE_EASING over 4 ds.
        view.eye_pixel = [64.0, 32.0];
        view.client_anim = Some(vec![AnimTrack {
            s: 100.0,
            st: vec![AnimStep {
                t: 4.0,
                e: 2, // SINE_EASING
                f: None,
                v: vec![
                    serde_json::json!(["x", 0.0, 64.0]),
                    serde_json::json!(["y", 0.0, 32.0]),
                ],
            }],
            l: Some(1),
            parallel: None,
            mode: None,
        }]);

        // World crate at (12, 11) -> unshifted relative to origin (7,7) is (5*32, 4*32) = (160, 128).
        // After peering [64, 32], it shifts to (96, 96) — right in the center of the viewport!
        view.atoms.push(AtomRow {
            id: 500,
            x: 12,
            y: 11,
            rank: 1,
            name: "distant_crate".into(),
            app: Arc::new(App {
                i: Some("crate.dmi".into()),
                m: Some(2),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        // HUD button at bottom-left "1,1" -> logical (0..32, 0..32), must stay 100% pinned!
        view.screen.push(ScreenObjRow {
            id: 901,
            screen_loc: "1,1".into(),
            name: "hud_btn".into(),
            app: Arc::new(App {
                i: Some("hud.dmi".into()),
                p: Some(40),
                m: Some(2),
                ..Default::default()
            }),
        });

        let mut cam = CameraFollow::new(true);
        cam.on_view(&view, 0.0);
        let ops = build_hit_test_ops(&view);
        let sheet = Arc::new(DecodedSpriteSheet {
            path: "crate.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });
        let lookup = |_: &str| Some(Arc::clone(&sheet));

        // 1. Mid-animation (now_ms = 200ms -> wt = 102.0ds, halfway through SINE_EASING):
        //    client_anim is active and offset is halfway [32, 16]!
        assert!(cam.has_active_client_anim(102.0));
        let mid_off = cam.camera_offset(200.0);
        assert!((mid_off.x.get() - 32.0).abs() < 1e-2, "mid x={}", mid_off.x.get());
        assert!((mid_off.y.get() - 16.0).abs() < 1e-2, "mid y={}", mid_off.y.get());
        // World crate center at mid-animation: (160 + 16 - 32, 128 + 16 - 16) = (144, 128).
        let mid_hit = hit_test(&ops, &cam, LogicalVec2::new(144.0, 128.0), 200.0, 102.0, lookup)
            .expect("world crate should hit at mid-peering position");
        assert_eq!(mid_hit.id, 500);
        // Physical eye_grid_pos stays anchored at (rx+0.5, ry+0.5) = (3.5, 3.5) for FoW rays!
        assert_eq!(cam.eye_grid_pos(200.0), [3.5, 3.5]);

        // 2. After animation finishes (now_ms = 500ms -> wt = 105.0ds):
        //    settled at eye_pixel = [64, 32], so crate is at (96..128, 96..128), center (112, 112).
        assert!(!cam.has_active_client_anim(105.0));
        let end_off = cam.camera_offset(500.0);
        assert!((end_off.x.get() - 64.0).abs() < 1e-3);
        assert!((end_off.y.get() - 32.0).abs() < 1e-3);
        let settled_hit =
            hit_test(&ops, &cam, LogicalVec2::new(112.0, 112.0), 500.0, 105.0, lookup)
                .expect("world crate should hit at settled peering position");
        assert_eq!(settled_hit.id, 500);
        // Old unshifted spot (176, 144) no longer hits the crate.
        assert!(
            hit_test(&ops, &cam, LogicalVec2::new(176.0, 144.0), 500.0, 105.0, lookup).is_none(),
            "old unshifted screen position must not hit peered crate"
        );

        // 3. HUD button at (16, 16) stays 100% pinned at both mid-animation and settled peering!
        let hud_mid = hit_test(&ops, &cam, LogicalVec2::new(16.0, 16.0), 200.0, 102.0, lookup)
            .expect("HUD must remain pinned mid-peering");
        assert_eq!(hud_mid.id, 901);
        assert!(hud_mid.screen);
        let hud_end = hit_test(&ops, &cam, LogicalVec2::new(16.0, 16.0), 500.0, 105.0, lookup)
            .expect("HUD must remain pinned after peering settles");
        assert_eq!(hud_end.id, 901);
        assert!(hud_end.screen);
    }

    #[test]
    fn lavaland_ash_storm_area_overlay_does_not_block_clicking_game_plane_mob() {
        let mut view = empty_view(10, 10, 2, 2);

        // Floor turf on FLOOR_PLANE (-2).
        view.atoms.push(AtomRow {
            id: 100,
            x: 10,
            y: 10,
            rank: 0,
            name: "asteroid_sand".into(),
            app: Arc::new(App {
                i: Some("turf.dmi".into()),
                p: Some(-2),
                l: Some(2.0),
                m: Some(1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        // Target mob on GAME_PLANE (-4).
        view.atoms.push(AtomRow {
            id: 200,
            x: 10,
            y: 10,
            rank: 2,
            name: "ash_walker".into(),
            app: Arc::new(App {
                i: Some("mob.dmi".into()),
                p: Some(-4),
                l: Some(4.0),
                m: Some(1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        // Lavaland `/area` carrying ash-storm & emberfall overlays with `m: Some(0)` on higher
        // planes `1`, `2`, and `26` (above GAME_PLANE = -4).
        view.atoms.push(AtomRow {
            id: 300,
            x: 10,
            y: 10,
            rank: 1,
            name: "lavaland_area".into(),
            app: Arc::new(App {
                i: None,
                p: Some(0),
                m: Some(1),
                o: Some(vec![
                    App {
                        i: Some("weather.dmi".into()),
                        s: Some("ash_storm".into()),
                        p: Some(1),
                        l: Some(10.0),
                        m: Some(0),
                        ..Default::default()
                    },
                    App {
                        i: Some("weather.dmi".into()),
                        s: Some("emberfall".into()),
                        p: Some(2),
                        l: Some(10.0),
                        m: Some(0),
                        ..Default::default()
                    },
                    App {
                        i: Some("weather.dmi".into()),
                        s: Some("ash_veil".into()),
                        p: Some(26),
                        l: Some(10.0),
                        m: Some(0),
                        ..Default::default()
                    },
                ]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        let mut cam = CameraFollow::default();
        cam.on_view(&view, 0.0);

        let opaque_sheet = Arc::new(DecodedSpriteSheet {
            path: "opaque.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });
        let lookup = |_: &str| Some(Arc::clone(&opaque_sheet));
        // Tile (10, 10) at center of rx=2, ry=2 is at logical pixel (64..96, 64..96), center (80, 80).
        let center = LogicalVec2::new(80.0, 80.0);

        // Both direct `build_hit_test_ops` and `HitTestCache` must click through planes 1/2/26
        // and hit the turf/mob properly without being blocked by the area weather overlays.
        let direct_ops = build_hit_test_ops(&view);
        for op in &direct_ops {
            if matches!(op.plane, 1 | 2 | 26) {
                assert_eq!(
                    op.mouse_opacity, 0,
                    "Lavaland weather overlay on plane {} must stay click-through",
                    op.plane
                );
            }
        }
        // Put the mob on plane -4 with turf on plane -2 transparent at center so mob is selected.
        let mut turf_transparent = vec![0u8; 32 * 32 * 4];
        turf_transparent[0..4].copy_from_slice(&[255, 255, 255, 255]);
        let turf_sheet = Arc::new(DecodedSpriteSheet {
            path: "turf.dmi".into(),
            width: 32,
            height: 32,
            rgba: turf_transparent,
            meta: opaque_sheet.meta.clone(),
        });
        let lookup_mob = |path: &str| {
            if path == "turf.dmi" {
                Some(Arc::clone(&turf_sheet))
            } else {
                Some(Arc::clone(&opaque_sheet))
            }
        };
        let hit_direct =
            hit_test(&direct_ops, &cam, center, 0.0, 0.0, lookup_mob).expect("should hit mob");
        assert_eq!(hit_direct.id, 200);
        assert_eq!(hit_direct.plane, -4);

        let anim = AnimationState::new();
        let mut cache = HitTestCache::new();
        let cached_ops = cache.get_ops(&view, 1, &anim, 0.0, 0.0);
        let hit_cached =
            hit_test(cached_ops, &cam, center, 0.0, 0.0, lookup_mob).expect("cached should hit mob");
        assert_eq!(hit_cached.id, 200);
        assert_eq!(hit_cached.plane, -4);
        assert_eq!(lookup("weather.dmi").unwrap().width, 32);
    }

    #[test]
    fn hit_test_cache_matches_build_hit_test_ops_and_reuses_static_partition() {
        use crate::protocol::{AnimStep, AnimTrack};

        let mut view = empty_view(10, 10, 2, 2);
        view.atoms.push(AtomRow {
            id: 10,
            x: 10,
            y: 10,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("floor.dmi".into()),
                p: Some(-4),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        view.atoms.push(AtomRow {
            id: 20,
            x: 10,
            y: 10,
            rank: 2,
            name: "animated_item".into(),
            app: Arc::new(App {
                i: Some("item.dmi".into()),
                p: Some(-4),
                l: Some(3.0),
                an: Some(vec![AnimTrack {
                    s: 0.0,
                    l: Some(1),
                    parallel: None,
                    mode: None,
                    st: vec![AnimStep {
                        t: 10.0,
                        e: 1,
                        f: None,
                        v: vec![serde_json::json!(["x", 16.0])],
                    }],
                }]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        view.screen.push(ScreenObjRow {
            id: 30,
            screen_loc: "1,1".into(),
            name: "hud_btn".into(),
            app: Arc::new(App {
                i: Some("hud.dmi".into()),
                p: Some(20),
                l: Some(5.0),
                ..Default::default()
            }),
        });

        let anim = AnimationState::new();
        let mut cache = HitTestCache::new();
        let expected = build_hit_test_ops_with_anim(&view, &anim, 5.0, 0.5);
        let actual = cache.get_ops(&view, 7, &anim, 5.0, 0.5);
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected.iter()) {
            assert_eq!(a.id, e.id);
            assert_eq!(a.plane, e.plane);
            assert_eq!(a.layer, e.layer);
            assert_eq!(a.mouse_opacity, e.mouse_opacity);
            assert!((a.px - e.px).abs() < 1e-4);
            assert!((a.py - e.py).abs() < 1e-4);
        }
        assert_eq!(cache.rebuild_count(), 1);

        // Subsequent mouse moves on the same `(view_rev, flick_rev)` reuse the static partition!
        let _ = cache.get_ops(&view, 7, &anim, 5.0, 0.5);
        let _ = cache.get_ops(&view, 7, &anim, 8.0, 0.8);
        assert_eq!(cache.rebuild_count(), 1);

        // Zero-clone partitioned `HitTestCache::hit_test` must match `hit_test(build_hit_test_ops_with_anim)`
        // across floor, animated item, and HUD coordinates while memoizing `sheet_lookup` per unique icon.
        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);
        for probe in [
            LogicalVec2::new(80.0, 80.0), // tile (10,10) center: animated item above floor
            LogicalVec2::new(16.0, 16.0), // HUD button at screen_loc 1,1
            LogicalVec2::new(5.0, 5.0),   // HUD button corner
            LogicalVec2::new(140.0, 140.0), // empty tile
        ] {
            let mut direct_calls = 0usize;
            let direct_ops = build_hit_test_ops_with_anim(&view, &anim, 5.0, 0.5);
            let expected_hit = hit_test(&direct_ops, &cam, probe, 0.0, 5.0, |_| {
                direct_calls += 1;
                None
            });
            let mut cached_calls = 0usize;
            let cached_hit =
                cache.hit_test(&view, 7, &anim, 5.0, 0.5, &cam, probe, 0.0, 5.0, |_| {
                    cached_calls += 1;
                    None
                });
            assert_eq!(cached_hit, expected_hit, "mismatch at probe {probe:?}");
            assert!(
                cached_calls <= 3,
                "memoized sheet_lookup must query at most once per unique icon, got {cached_calls}"
            );
            assert!(direct_calls <= 3);
        }
        assert_eq!(cache.rebuild_count(), 1);
    }

    #[test]
    fn tcp_burst_two_to_three_tiles_glides_smoothly_while_real_teleport_and_no_steps_snap() {
        let mk_view = |cx: i32, cz: i32, wt: f64, glide: Option<f32>| -> DecodedView {
            let mut v = empty_view(cx, 50, 5, 5);
            v.cz = Some(cz);
            v.tl = 0.5;
            v.wt = Some(wt);
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.eye_glide = glide;
            v.atoms.push(AtomRow {
                id: 1,
                x: cx,
                y: 50,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App::default()),
                glide,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        // 1. Same-Z 3-tile TCP retransmit burst with default `glide_size = 0.0` glides smoothly!
        let mut cam = CameraFollow::new(true);
        cam.on_view(&mk_view(50, 1, 10.0, Some(0.0)), 0.0);
        cam.on_view(&mk_view(53, 1, 13.0, Some(0.0)), 100.0);
        assert!(
            cam.has_active_glides(110.0),
            "3-tile same-Z TCP burst must glide smoothly instead of teleport-snapping"
        );
        let start = cam.camera_offset(100.0);
        assert!(
            (start.x.get() + 96.0).abs() < 1e-3,
            "expected -96px initial burst offset, got {}",
            start.x.get()
        );
        let mid = cam.camera_offset(150.0);
        assert!(
            mid.x.get() > -96.0 && mid.x.get() < 0.0,
            "burst must progress smoothly, got {}",
            mid.x.get()
        );

        // 2. Fast-glide (`glide_size = 32.0`) 4-tile burst also glides smoothly on same Z.
        let mut fast_cam = CameraFollow::new(true);
        fast_cam.on_view(&mk_view(50, 1, 10.0, Some(32.0)), 0.0);
        fast_cam.on_view(&mk_view(54, 1, 12.0, Some(32.0)), 100.0);
        assert!(
            fast_cam.has_active_glides(110.0),
            "4-tile same-Z fast-glide burst must glide smoothly"
        );

        // 3. Real teleport (>4 tiles, e.g. 5 tiles) snaps immediately even on same Z.
        let mut tp_cam = CameraFollow::new(true);
        tp_cam.on_view(&mk_view(50, 1, 10.0, Some(32.0)), 0.0);
        tp_cam.on_view(&mk_view(55, 1, 10.5, Some(32.0)), 50.0);
        assert!(
            !tp_cam.has_active_glides(50.0),
            "5-tile jump must snap immediately as a real teleport"
        );
        assert_eq!(tp_cam.camera_offset(50.0).x.get(), 0.0);

        // 4. Cross-Z 2-tile jump snaps immediately (never glides across z-levels).
        let mut z_cam = CameraFollow::new(true);
        z_cam.on_view(&mk_view(50, 1, 10.0, Some(8.0)), 0.0);
        z_cam.on_view(&mk_view(52, 2, 10.5, Some(8.0)), 50.0);
        assert!(!z_cam.has_active_glides(50.0));
        assert_eq!(z_cam.camera_offset(50.0).x.get(), 0.0);

        // 5. BYOND `NO_STEPS` (`glide_size = -1.0`) snaps immediately even for a 2-tile jump.
        let mut no_steps_cam = CameraFollow::new(true);
        no_steps_cam.on_view(&mk_view(50, 1, 10.0, Some(-1.0)), 0.0);
        no_steps_cam.on_view(&mk_view(52, 1, 10.5, Some(-1.0)), 50.0);
        assert!(!no_steps_cam.has_active_glides(50.0));
        assert_eq!(no_steps_cam.camera_offset(50.0).x.get(), 0.0);
    }

    #[test]
    fn eye_reappearing_mid_stride_inherits_camera_and_mount_motion() {
        let mut v = empty_view(10, 10, 4, 4);
        v.eye_id = Some(1);
        v.mob_id = Some(1);
        v.eye_mount = Some(2);
        v.eye_glide = Some(8.0);
        let row = |id| AtomRow {
            id,
            x: 11,
            y: 10,
            rank: 2,
            name: String::new().into(),
            app: Arc::new(App::default()),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        v.atoms.push(row(2));
        let mut camera = CameraFollow::new(true);
        camera.on_view(&v, 0.0);
        v.cx += 1;
        camera.on_view(&v, 50.0);
        let prior = camera.camera_offset(100.0).raw();
        assert!(prior[0] < -16.0);
        assert_eq!(camera.atom_offset(2, 100.0), prior);
        v.atoms.push(row(1));
        camera.on_view(&v, 100.0);
        assert_eq!(camera.camera_offset(100.0).raw(), prior);
        for t in [100.0, 116.67, 150.0, 200.0, 300.0] {
            let cam = camera.camera_offset(t).raw();
            assert_eq!(camera.atom_offset(1, t), cam);
            assert_eq!(camera.atom_offset(2, t), cam);
        }
    }

    #[test]
    fn camera_follow_passes_authority_time_and_buffers_sub_tile_pixel_movement() {
        let mk_subtile = |cx: i32, step_x: f32, wt: f64| -> DecodedView {
            let mut v = empty_view(cx, 50, 5, 5);
            v.cz = Some(1);
            v.tl = 0.5;
            v.wt = Some(wt);
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.eye_step = Some([step_x, 0.0]);
            v.atoms.push(AtomRow {
                id: 1,
                x: cx,
                y: 50,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App {
                    step: Some([step_x, 0.0]),
                    ..Default::default()
                }),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        let mut cam = CameraFollow::new(true);
        cam.on_view(&mk_subtile(50, 0.0, 10.0), 0.0);
        // Step 1: 8 px East (dx = -0.25) at wt = 10.5 (50 ms server tick).
        cam.on_view(&mk_subtile(50, 8.0, 10.5), 50.0);
        // 25 ms WAN arrival jitter (now = 125 ms = 75 ms after step 1): still smoothly gliding!
        assert!(
            cam.has_active_glides(125.0),
            "sub-tile camera glide must remain active across 25ms WAN arrival jitter"
        );
        // Step 2 arrives late at 125 ms (wt = 11.0), Step 3 at 195 ms (wt = 11.5):
        cam.on_view(&mk_subtile(50, 16.0, 11.0), 125.0);
        cam.on_view(&mk_subtile(50, 24.0, 11.5), 195.0);
        assert_eq!(
            cam.eye_glide.and_then(|g| g.authority_interval_ms),
            Some(50.0),
            "CameraFollow must track 50ms authoritative server cadence via view.wt"
        );
        assert!(cam.has_active_glides(195.0 + 75.0));
    }

    #[test]
    fn side_map_hit_test_prefers_southern_airlock_over_overhanging_northern_mob() {
        let mut view = empty_view(10, 10, 2, 2);
        // Northern mob at (10, 11), MOB_LAYER=4.0, with negative pixel_y=-16 overhanging into tile (10, 10).
        view.atoms.push(AtomRow {
            id: 701,
            x: 10,
            y: 11,
            rank: 2,
            name: "Naga".into(),
            app: Arc::new(App {
                i: Some("human.dmi".into()),
                p: Some(0),
                l: Some(4.0),
                f: Some(32), // KEEP_TOGETHER
                o: Some(vec![App {
                    i: Some("tail.dmi".into()),
                    l: Some(-170.0),
                    y: Some(-16.0),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        // Southern closed airlock at (10, 10), CLOSED_DOOR_LAYER=3.1.
        view.atoms.push(AtomRow {
            id: 702,
            x: 10,
            y: 10,
            rank: 1,
            name: "Glass Airlock".into(),
            app: Arc::new(App {
                i: Some("door.dmi".into()),
                p: Some(0),
                l: Some(3.1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        let mut cam = CameraFollow::default();
        cam.on_view(&view, 0.0);
        let sheet = Arc::new(DecodedSpriteSheet {
            path: "test.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255u8; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });

        // Origin is (8,8), so tile (10,10) spans [64..96, 64..96] and mob tail at (10,11) y=-16 spans [64..96, 80..112].
        // Overlap point (80, 88) hits BOTH the airlock and the mob's overhanging tail!
        let anim = AnimationState::default();
        let mut cache = HitTestCache::new();
        cache.set_map_format(Some(crate::scene::SIDE_MAP));
        let ops = cache.get_ops(&view, 1, &anim, 0.0, 0.0);
        let hit_side = hit_test(ops, &cam, LogicalVec2::new(80.0, 88.0), 0.0, 0.0, |_| {
            Some(Arc::clone(&sheet))
        })
        .expect("should hit airlock under SIDE_MAP");
        assert_eq!(
            hit_side.id, 702,
            "under SIDE_MAP, clicking the overlap must select the southern airlock drawn in front"
        );

        // Under explicit TOPDOWN_MAP (0), the higher-layer mob (4.0) wins the overlap click.
        cache.set_map_format(Some(0));
        let ops_top = cache.get_ops(&view, 2, &anim, 0.0, 0.0);
        let hit_top = hit_test(ops_top, &cam, LogicalVec2::new(80.0, 88.0), 0.0, 0.0, |_| {
            Some(Arc::clone(&sheet))
        })
        .expect("should hit mob under TOPDOWN_MAP");
        assert_eq!(hit_top.id, 701);

        // A northern mob stepped to the south edge of tile (10, 11) with step_y = -16 (plus breathing pixel_z = -2)
        // must also stay behind the southern airlock at (10, 10) under SIDE_MAP.
        let mut stepped_view = empty_view(10, 10, 2, 2);
        stepped_view.atoms.push(AtomRow {
            id: 703,
            x: 10,
            y: 11,
            rank: 2,
            name: "SteppedMob".into(),
            app: Arc::new(App {
                i: Some("human.dmi".into()),
                p: Some(0),
                l: Some(4.0),
                f: Some(32),
                y: Some(-16.0),
                z: Some(-2.0),
                step: Some([0.0, -16.0]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        stepped_view.atoms.push(view.atoms[1].clone());
        cache.set_map_format(Some(crate::scene::SIDE_MAP));
        let ops_stepped = cache.get_ops(&stepped_view, 3, &anim, 0.0, 0.0);
        let hit_stepped = hit_test(ops_stepped, &cam, LogicalVec2::new(80.0, 88.0), 0.0, 0.0, |_| {
            Some(Arc::clone(&sheet))
        })
        .expect("should hit airlock over south-stepped mob under SIDE_MAP");
        assert_eq!(
            hit_stepped.id, 702,
            "under SIDE_MAP, south-edge step_y=-16 mob must stay behind southern airlock for hit testing"
        );
    }

    #[test]
    fn camera_follow_non_eye_pixel_mob_and_walking_npc_stay_linear_with_authority_cadence() {
        let mk_view = |mob_x: i32, mob_step_x: f32, npc_x: i32, wt: f64| -> DecodedView {
            let mut v = empty_view(50, 50, 7, 7);
            v.cz = Some(1);
            v.tl = 0.5;
            v.wt = Some(wt);
            v.eye_id = Some(1);
            v.mob_id = Some(1);
            v.atoms.push(AtomRow {
                id: 1,
                x: 50,
                y: 50,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App::default()),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v.atoms.push(AtomRow {
                id: 50,
                x: mob_x,
                y: 50,
                rank: 2,
                name: "pixel_mob".into(),
                app: Arc::new(App {
                    x: Some(mob_step_x),
                    step: Some([mob_step_x, 0.0]),
                    ..Default::default()
                }),
                glide: Some(10.5),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v.atoms.push(AtomRow {
                id: 60,
                x: npc_x,
                y: 52,
                rank: 2,
                name: "lavaland_npc".into(),
                app: Arc::new(App::default()),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        let mut cam = CameraFollow::new(true);
        let mut mob_total_px = 0.0f32;
        let mut npc_x = 46i32;
        cam.on_view(&mk_view(46, 0.0, npc_x, 10.0), 0.0);

        let strides = [10.0f32, 11.0, 10.0, 11.0, 10.0, 11.0, 10.0, 11.0, 10.0, 11.0, 10.0, 11.0];
        for (i, &stride) in strides.iter().enumerate() {
            let tick_idx = i + 1;
            mob_total_px += stride;
            let mob_x = 46 + (mob_total_px / 32.0).floor() as i32;
            let mob_step_x = mob_total_px - ((mob_x - 46) as f32 * 32.0);
            if tick_idx % 4 == 0 {
                npc_x += 1;
            }
            let wt = 10.0 + tick_idx as f64 * 0.5;
            let now_ms = tick_idx as f64 * 50.0;
            cam.on_view(&mk_view(mob_x, mob_step_x, npc_x, wt), now_ms);

            let mob_g = cam.atom_glides.get(&50).copied().expect("pixel mob glide");
            assert!(!mob_g.curved, "tick {tick_idx}: pixel mob must not use stop-start Hermite");
            if tick_idx >= 3 {
                assert_eq!(mob_g.authority_interval_ms, Some(50.0));
                assert!(mob_g.before.is_some());
            }
            if tick_idx % 4 == 0 {
                let npc_g = cam.atom_glides.get(&60).copied().expect("npc glide");
                assert!(!npc_g.curved, "tick {tick_idx}: 1-tile walking NPC must stay linear");
                if tick_idx >= 8 {
                    assert_eq!(npc_g.authority_interval_ms, Some(200.0));
                    assert!(npc_g.before.is_some());
                }
            }
        }
    }

    #[test]
    fn hit_test_cache_side_map_resolves_static_vs_dynamic_overlap_parity() {
        let mut view = empty_view(10, 10, 3, 3);
        // Tile (10, 10): static table/turf (rank=0 -> static_ops) with dynamic item on top
        // shifted +20px (side_row=11 > table's side_row=10, but |side_phys_y delta| = 20 < 32
        // so higher layer 3.0 beats 2.8 under BYOND 516 SIDE_MAP overlap rules!).
        view.atoms.push(AtomRow {
            id: 801,
            x: 10,
            y: 10,
            rank: 0,
            name: "static_table".into(),
            app: Arc::new(App {
                i: Some("table.dmi".into()),
                p: Some(0),
                l: Some(2.8),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        view.atoms.push(AtomRow {
            id: 802,
            x: 10,
            y: 10,
            rank: 1,
            name: "table_cup".into(),
            app: Arc::new(App {
                i: Some("cup.dmi".into()),
                p: Some(0),
                l: Some(3.0),
                y: Some(20.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        // Tile (12, 10) vs (12, 11): static southern wall/door (rank=0 -> static_ops, layer=3.1)
        // must beat northern stepped mob (rank=2 -> dynamic_entries, layer=4.0, step_y=-16).
        view.atoms.push(AtomRow {
            id: 803,
            x: 12,
            y: 10,
            rank: 0,
            name: "south_door".into(),
            app: Arc::new(App {
                i: Some("door.dmi".into()),
                p: Some(0),
                l: Some(3.1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        view.atoms.push(AtomRow {
            id: 804,
            x: 12,
            y: 11,
            rank: 2,
            name: "north_mob".into(),
            app: Arc::new(App {
                i: Some("mob.dmi".into()),
                p: Some(0),
                l: Some(4.0),
                y: Some(-16.0),
                step: Some([0.0, -16.0]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);
        let sheet = Arc::new(DecodedSpriteSheet {
            path: "opaque.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255u8; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });

        let anim = AnimationState::default();
        let mut cache = HitTestCache::new();
        cache.set_map_format(Some(SIDE_MAP));

        // Origin is (7, 7), so tile (10, 10) spans [96..128, 96..128] and cup (+20y) spans
        // [96..128, 116..148]; overlap point (112, 122) hits both static_table and table_cup.
        let cup_probe = LogicalVec2::new(112.0, 122.0);
        let cached_cup = cache
            .hit_test(&view, 1, &anim, 0.0, 0.0, &cam, cup_probe, 0.0, 0.0, |_| {
                Some(Arc::clone(&sheet))
            })
            .expect("should hit cup on table");
        let full_ops = cache.get_ops(&view, 1, &anim, 0.0, 0.0);
        let full_cup = hit_test(full_ops, &cam, cup_probe, 0.0, 0.0, |_| Some(Arc::clone(&sheet)))
            .expect("full ops cup hit");
        assert_eq!(
            cached_cup.id, 802,
            "dynamic item on table must beat static table under SIDE_MAP"
        );
        assert_eq!(cached_cup, full_cup);

        // Tile (12, 10) spans [160..192, 96..128]; stepped north mob at (12, 11, y=-16) spans
        // [160..192, 112..144]; overlap point (176, 120) hits both south_door and north_mob.
        let door_probe = LogicalVec2::new(176.0, 120.0);
        let cached_door = cache
            .hit_test(&view, 1, &anim, 0.0, 0.0, &cam, door_probe, 0.0, 0.0, |_| {
                Some(Arc::clone(&sheet))
            })
            .expect("should hit southern door");
        let full_ops = cache.get_ops(&view, 1, &anim, 0.0, 0.0);
        let full_door = hit_test(full_ops, &cam, door_probe, 0.0, 0.0, |_| {
            Some(Arc::clone(&sheet))
        })
        .expect("full ops door hit");
        assert_eq!(
            cached_door.id, 803,
            "static southern door must beat northern overhanging mob under SIDE_MAP"
        );
        assert_eq!(cached_door, full_door);
    }

    #[test]
    fn on_view_with_edge_forget_and_prev_matches_departing_atoms_without_cloning_prev() {
        let mk_turf = |id: u64, x: i32, y: i32| AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: format!("turf_{x}_{y}").into(),
            app: Arc::new(App::default()),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        };
        let mut v1 = empty_view(10, 10, 1, 1);
        v1.atoms = vec![
            mk_turf(1, 9, 10),
            mk_turf(2, 10, 10),
            mk_turf(3, 11, 10),
            AtomRow {
                id: 100,
                x: 10,
                y: 10,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App::default()),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            },
        ];
        v1.eye_id = Some(100);
        v1.mob_id = Some(100);

        let mut v2 = empty_view(11, 10, 1, 1);
        v2.atoms = vec![
            mk_turf(2, 10, 10),
            mk_turf(3, 11, 10),
            mk_turf(4, 12, 10),
            AtomRow {
                id: 100,
                x: 11,
                y: 10,
                rank: 2,
                name: "player".into(),
                app: Arc::new(App::default()),
                glide: Some(8.0),
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            },
        ];
        v2.eye_id = Some(100);
        v2.mob_id = Some(100);

        let mut cam_clone = CameraFollow::new(true);
        cam_clone.on_view_with_edge_forget(&v1, 0.0, &[]);
        cam_clone.on_view_with_edge_forget(&v2, 50.0, &[]);

        let mut cam_zero_clone = CameraFollow::new(true);
        cam_zero_clone.on_view_with_edge_forget_and_prev(&[], &v1, 0.0, &[]);
        cam_zero_clone.on_view_with_edge_forget_and_prev(&v1.atoms, &v2, 50.0, &[]);

        assert!(
            cam_zero_clone.prev_atoms.is_empty(),
            "zero-clone path must never retain a cloned copy of view.atoms"
        );
        assert_eq!(
            cam_zero_clone.departing_atoms(60.0).len(),
            cam_clone.departing_atoms(60.0).len()
        );
        assert_eq!(cam_zero_clone.departing_atoms(60.0)[0].id, 1);
        assert_eq!(
            cam_zero_clone.camera_offset(60.0),
            cam_clone.camera_offset(60.0)
        );
    }

    #[test]
    fn hit_test_cache_precomputed_group_anchors_match_standalone_hit_test() {
        let mut view = empty_view(10, 10, 3, 3);
        // Rotated 90 deg CW KEEP_TOGETHER parent (`flags = 32`, `tr = [0, 1, 0, -1, 0, 0]`)
        // with a child overlay shifted +16px in local X -> rotates to -16px in world Y!
        view.atoms.push(AtomRow {
            id: 901,
            x: 10,
            y: 10,
            rank: 1,
            name: "rotated_group".into(),
            app: Arc::new(App {
                i: Some("grp.dmi".into()),
                p: Some(0),
                l: Some(3.0),
                f: Some(32),
                tr: Some([0.0, 1.0, 0.0, -1.0, 0.0, 0.0]),
                o: Some(vec![App {
                    i: Some("grp.dmi".into()),
                    x: Some(16.0),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);
        let sheet = Arc::new(DecodedSpriteSheet {
            path: "grp.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255u8; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });
        let anim = AnimationState::default();
        let mut cache = HitTestCache::new();

        // Tile (10,10) with rx=3,ry=3 has origin (7,7), so tile bottom-left is (96,96), pivot (112,112).
        // Probe multiple points around the rotated overlay and verify cached == standalone!
        for &(px, py) in &[
            (112.0, 92.0),  // hits rotated overlay
            (112.0, 112.0), // hits center
            (140.0, 112.0), // outside rotated overlay (would hit if unrotated!)
            (10.0, 10.0),   // miss
        ] {
            let probe = LogicalVec2::new(px, py);
            let cached = cache.hit_test(&view, 1, &anim, 0.0, 0.0, &cam, probe, 0.0, 0.0, |_| {
                Some(Arc::clone(&sheet))
            });
            let ops = cache.get_ops(&view, 1, &anim, 0.0, 0.0);
            let standalone = hit_test(ops, &cam, probe, 0.0, 0.0, |_| Some(Arc::clone(&sheet)));
            assert_eq!(cached, standalone, "mismatch at probe ({px}, {py})");
        }
        assert!(
            !cache.static_group_anchors.is_empty(),
            "static KEEP_TOGETHER group anchor index must be precomputed in HitTestCache"
        );
    }

    #[test]
    fn clone_for_render_preserves_motion_and_drops_diff_history() {
        let mut cam = CameraFollow::new(true);
        cam.cx = 42;
        cam.cy = 17;
        cam.cz = Some(2);
        cam.rx = 9;
        cam.ry = 7;
        cam.eye_step = [3.5, -2.0];
        cam.eye_pixel = [4.0, -1.0];
        cam.single_step = Some((99, [2.0, 1.0]));
        cam.atom_steps.insert(99, [2.0, 1.0]);
        cam.atom_positions
            .insert(99, (42, 17, [2.0, 1.0], 0.0, 0.0, false));
        let snap = cam.clone_for_render();
        assert_eq!((snap.cx, snap.cy, snap.cz, snap.rx, snap.ry), (42, 17, Some(2), 9, 7));
        assert_eq!(snap.eye_step, [3.5, -2.0]);
        assert_eq!(snap.eye_pixel, [4.0, -1.0]);
        assert_eq!(snap.atom_offset(99, 100.0), cam.atom_offset(99, 100.0));
        assert_eq!(snap.camera_offset(100.0), cam.camera_offset(100.0));
        assert!(snap.atom_positions.is_empty());
        assert!(snap.next_atom_positions.is_empty());
        assert!(snap.prev_atoms.is_empty());
    }

    #[test]
    fn hit_test_cache_tile_buckets_match_full_scene_and_skip_full_flatten() {
        let mut view = empty_view(50, 50, 10, 10);
        let mut next_id = 100u64;
        for ty in 40..=60 {
            for tx in 40..=60 {
                view.atoms.push(AtomRow {
                    id: next_id,
                    x: tx,
                    y: ty,
                    rank: 0,
                    name: format!("floor_{tx}_{ty}").into(),
                    app: Arc::new(App {
                        i: Some("turf.dmi".into()),
                        p: Some(-2),
                        l: Some(2.0),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                    pose: None,
                });
                next_id += 1;
            }
        }
        // Oversized 64x64 sprite at (50, 50) extending across neighbor tiles.
        view.atoms.push(AtomRow {
            id: 9001,
            x: 50,
            y: 50,
            rank: 1,
            name: "big_mech".into(),
            app: Arc::new(App {
                i: Some("mech64.dmi".into()),
                p: Some(0),
                l: Some(4.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        // Far-shifted pixel_x atom (wide bucket) anchored at (48, 50) shifted +128px onto (52, 50).
        view.atoms.push(AtomRow {
            id: 9002,
            x: 48,
            y: 50,
            rank: 1,
            name: "wide_beam".into(),
            app: Arc::new(App {
                i: Some("turf.dmi".into()),
                p: Some(0),
                l: Some(4.5),
                x: Some(128.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        // HUD screen element at bottom-left tile (1, 1).
        view.screen.push(ScreenObjRow {
            id: 9500,
            screen_loc: "1,1".into(),
            name: "hud_btn".into(),
            app: Arc::new(App {
                i: Some("turf.dmi".into()),
                p: Some(40),
                l: Some(20.0),
                ..Default::default()
            }),
        });

        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);
        let turf_sheet = Arc::new(DecodedSpriteSheet {
            path: "turf.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255u8; 32 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        });
        let mech_sheet = Arc::new(DecodedSpriteSheet {
            path: "mech64.dmi".into(),
            width: 64,
            height: 64,
            rgba: vec![255u8; 64 * 64 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 64,
                height: 64,
                states: Default::default(),
                total_frames: 1,
            },
        });
        let lookup = |icon: &str| {
            if icon == "mech64.dmi" {
                Some(Arc::clone(&mech_sheet))
            } else {
                Some(Arc::clone(&turf_sheet))
            }
        };

        let anim = AnimationState::default();
        let full_ops = build_hit_test_ops_with_anim(&view, &anim, 0.0, 0.0);
        let mut cache = HitTestCache::new();

        // Viewport origin is (40, 40) -> tile (tx, ty) starts at ((tx-40)*32, (ty-40)*32).
        for &(px, py) in &[
            (16.0, 16.0),   // HUD button at screen_loc 1,1 (beats floor 40,40)
            (336.0, 336.0), // tile (50,50) center -> hits big_mech
            (368.0, 368.0), // tile (51,51) corner -> still covered by 64x64 big_mech!
            (400.0, 336.0), // tile (52,50) center -> hits wide_beam from (48,50) +128px!
            (100.0, 100.0), // regular floor tile
            (600.0, 500.0), // far corner floor tile
        ] {
            let probe = LogicalVec2::new(px, py);
            let fast = cache.hit_test(&view, 7, &anim, 0.0, 0.0, &cam, probe, 0.0, 0.0, lookup);
            let exact = hit_test(&full_ops, &cam, probe, 0.0, 0.0, lookup);
            assert_eq!(fast, exact, "tile-bucketed hit_test mismatch at ({px}, {py})");
        }
        assert!(
            cache.static_ops.is_empty(),
            "hover hit_test must NEVER run full-viewport static flatten"
        );
        assert!(
            !cache.wide_atom_indices.is_empty(),
            "far pixel_x offset atom must be indexed in wide_atom_indices"
        );
    }

    #[test]
    fn remote_eye_and_projected_mob_share_glide_but_not_with_the_turf() {
        for visible_eye in [false, true] {
            let view = |cx: i32| {
                let mut v = empty_view(cx, 10, 7, 7);
                v.cz = Some(2);
                v.tl = 0.5;
                v.mob_id = Some(100);
                v.eye_id = Some(200);
                v.eye_glide = Some(8.0);
                let turf = AtomRow {
                    id: cx as u64,
                    x: cx, y: 10, rank: 1, name: "opening".into(),
                    app: Arc::new(App {
                        i: Some("floor.dmi".into()),
                        o: Some(vec![App {
                            vi: Some(100), gs: Some(8.0),
                            o: Some(vec![App { i: Some("suit.dmi".into()), ..Default::default() }]),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    }),
                    glide: None, loc: None, anchor_x: None, anchor_y: None,
                    loc_mouse: None, loc_plane: None,
                    pose: None,
                };
                if visible_eye {
                    v.atoms.push(AtomRow {
                        id: 200, app: Arc::new(App::default()), glide: Some(8.0),
                        ..turf.clone()
                    });
                }
                v.atoms.push(turf);
                v
            };
            let mut cam = CameraFollow::new(true);
            cam.on_view(&view(10), 0.0);
            let next = view(11);
            cam.on_view(&next, 400.0);
            let ops = build_hit_test_ops(&next);
            let suit = ops.iter().find(|op| op.icon == "suit.dmi").unwrap();
            let floor = ops.iter().find(|op| op.icon == "floor.dmi").unwrap();
            assert!(cam.camera_offset(550.0).x.get() < 0.0);
            for t in [400.0, 450.0, 550.0, 650.0] {
                assert_eq!(cam.sprite_logical_pos(suit, t), [224.0, 224.0]);
            }
            assert!(cam.sprite_logical_pos(floor, 450.0)[0] > 224.0);
            assert_eq!(cam.sprite_logical_pos(floor, 650.0)[0], 224.0);
        }
    }

    #[test]
    fn remote_ai_eye_snaps_jumps_and_clamps_slow_pixel_stride() {
        let mk_ai_view = |cx: i32, cy: i32, wt: f64, eye_glide: Option<f32>| -> DecodedView {
            let mut v = empty_view(cx, cy, 7, 7);
            v.cz = Some(1);
            v.tl = 0.5;
            v.wt = Some(wt);
            v.mob_id = Some(100);
            v.eye_id = Some(200);
            v.eye_glide = eye_glide;
            // Omitted AI eye (invisibility = 60): only world turfs appear in view.atoms.
            v.atoms.push(AtomRow {
                id: ((cy as u64) << 16) | (cx as u64),
                x: cx,
                y: cy,
                rank: 0,
                name: "floor".into(),
                app: Arc::new(App::default()),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            v
        };

        // 1. Multi-tile double-click jump (2 tiles) on remote tile eye must snap immediately.
        let mut jump_cam = CameraFollow::new(true);
        jump_cam.on_view(&mk_ai_view(50, 50, 10.0, Some(8.0)), 0.0);
        jump_cam.on_view(&mk_ai_view(52, 50, 10.5, Some(8.0)), 50.0);
        assert!(
            !jump_cam.has_active_glides(50.0),
            "2-tile jump on remote AI eye must snap immediately"
        );
        assert_eq!(jump_cam.camera_offset(50.0).x.get(), 0.0);

        // 2. 1-tile remote AI eye step with unset/zero glide snaps immediately (no 450ms synthetic lag).
        let mut zero_cam = CameraFollow::new(true);
        zero_cam.on_view(&mk_ai_view(50, 50, 10.0, None), 0.0);
        zero_cam.on_view(&mk_ai_view(51, 50, 10.5, Some(0.0)), 50.0);
        assert!(
            zero_cam.eye_glide.is_none() && !zero_cam.has_active_glides(50.0),
            "remote AI eye with zero/unset glide must not synthesize a slow 4px/tick glide"
        );
        assert_eq!(zero_cam.camera_offset(50.0).x.get(), 0.0);

        // 3. 1-tile remote AI follow step with copied pixel-movement stride (4 px/tick) clamps >= 16 px/tick.
        let mut follow_cam = CameraFollow::new(true);
        follow_cam.on_view(&mk_ai_view(50, 50, 10.0, Some(4.0)), 0.0);
        follow_cam.on_view(&mk_ai_view(51, 50, 10.5, Some(4.0)), 50.0);
        let g = follow_cam
            .eye_glide
            .expect("1-tile follow step with positive glide should still glide crisply");
        assert!(
            g.duration_ms <= 160.0,
            "clamped remote AI eye glide must finish crisply (~100-120ms), got {}ms",
            g.duration_ms
        );
    }

    #[test]
    fn zero_alpha_atom_with_vis_overlay_remains_clickable_by_icon_pixels() {
        // Mirrors `/obj/structure/holosign` and `/obj/structure/plasticflaps` (FB-287):
        // base atom sets `alpha = 0` with default `mouse_opacity = 1` (OBJ_LAYER = 3.0)
        // and renders a `mouse_opacity = 0` vis_contents overlay on `ABOVE_MOB_LAYER` (4.1).
        let mut view = empty_view(10, 10, 1, 1);
        view.atoms.push(AtomRow {
            id: 100,
            x: 10,
            y: 10,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("floor.dmi".into()),
                s: Some("".into()),
                l: Some(2.0),
                p: Some(-4),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        view.atoms.push(AtomRow {
            id: 200,
            x: 10,
            y: 10,
            rank: 1,
            name: "holofirelock".into(),
            app: Arc::new(App {
                i: Some("holo.dmi".into()),
                s: Some("".into()),
                a: Some(0.0),
                l: Some(3.0),
                p: Some(-4),
                m: Some(1),
                o: Some(vec![App {
                    i: Some("holo.dmi".into()),
                    s: Some("".into()),
                    a: Some(255.0),
                    l: Some(4.1),
                    p: Some(-4),
                    m: Some(0),
                    f: Some(64 | 4), // KEEP_APART | RESET_ALPHA
                    vi: Some(1),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });
        view.atoms.push(AtomRow {
            id: 300,
            x: 10,
            y: 10,
            rank: 2,
            name: "mob".into(),
            app: Arc::new(App {
                i: Some("mob.dmi".into()),
                s: Some("".into()),
                l: Some(4.0),
                p: Some(-4),
                m: Some(1),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
            pose: None,
        });

        let floor_sheet = Arc::new(DecodedSpriteSheet {
            path: "floor.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255; 32 * 32 * 4],
            meta: DmiMetadata { version: "4.0".into(), width: 32, height: 32, states: Default::default(), total_frames: 1 },
        });
        // Holosign icon has opaque pixels only in x in 4..28, y in 4..28 (transparent border).
        let mut holo_rgba = vec![0u8; 32 * 32 * 4];
        for py in 4..28 {
            for px in 4..28 {
                let i = (py * 32 + px) * 4;
                holo_rgba[i..i + 4].copy_from_slice(&[0, 180, 255, 255]);
            }
        }
        let holo_sheet = Arc::new(DecodedSpriteSheet {
            path: "holo.dmi".into(),
            width: 32,
            height: 32,
            rgba: holo_rgba,
            meta: DmiMetadata { version: "4.0".into(), width: 32, height: 32, states: Default::default(), total_frames: 1 },
        });
        // Mob icon only covers center 12..20 x 12..20.
        let mut mob_rgba = vec![0u8; 32 * 32 * 4];
        for py in 12..20 {
            for px in 12..20 {
                let i = (py * 32 + px) * 4;
                mob_rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let mob_sheet = Arc::new(DecodedSpriteSheet {
            path: "mob.dmi".into(),
            width: 32,
            height: 32,
            rgba: mob_rgba,
            meta: DmiMetadata { version: "4.0".into(), width: 32, height: 32, states: Default::default(), total_frames: 1 },
        });
        let lookup = |p: &str| match p {
            "floor.dmi" => Some(Arc::clone(&floor_sheet)),
            "holo.dmi" => Some(Arc::clone(&holo_sheet)),
            "mob.dmi" => Some(Arc::clone(&mob_sheet)),
            _ => None,
        };

        let mut cam = CameraFollow::default();
        cam.on_view(&view, 0.0);
        let ops = build_hit_test_ops(&view);
        // Tile (10,10) in rx=1, ry=1 view occupies logical [32..64, 32..64].
        // 1. Center pixel hits mob (300) above alpha=0 holofirelock despite ABOVE_MOB_LAYER vis overlay.
        assert_eq!(
            hit_test(&ops, &cam, LogicalVec2::new(48.0, 48.0), 0.0, 0.0, lookup).map(|h| h.id),
            Some(300)
        );
        // 2. Non-mob opaque holosign pixel hits alpha=0 holofirelock (200), NOT floor (100).
        assert_eq!(
            hit_test(&ops, &cam, LogicalVec2::new(38.0, 38.0), 0.0, 0.0, lookup).map(|h| h.id),
            Some(200)
        );
        // 3. Transparent border pixel of holosign icon falls through to floor (100).
        assert_eq!(
            hit_test(&ops, &cam, LogicalVec2::new(33.0, 33.0), 0.0, 0.0, lookup).map(|h| h.id),
            Some(100)
        );
        // 4. Setting mouse_opacity = 0 (clearview_transparency) lets clicks pass through to floor (100).
        Arc::make_mut(&mut view.atoms[1].app).m = Some(0);
        let ops_clear = build_hit_test_ops(&view);
        assert_eq!(
            hit_test(&ops_clear, &cam, LogicalVec2::new(38.0, 38.0), 0.0, 0.0, lookup).map(|h| h.id),
            Some(100)
        );
    }

    #[test]
    fn evicted_fullscreen_scope_hit_mask_hits_transformed_viewport() {
        use crate::scene::assets::SpriteHitMask;
        use crate::scene::dmi::DmiMetadata;

        // 480x480 fullscreen scope sprite with alpha=1 across the entire viewport (like screen_full.dmi).
        let mut rgba = vec![0u8; 480 * 480 * 4];
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 1;
        }
        let full = DecodedSpriteSheet {
            path: "icons/hud/screen_full.dmi".into(),
            width: 480,
            height: 480,
            rgba,
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 480,
                height: 480,
                states: Default::default(),
                total_frames: 1,
            },
        };
        let mask = Arc::new(SpriteHitMask::from_sheet(&full));

        let mut view = empty_view(10, 10, 9, 7);
        view.screen.push(ScreenObjRow {
            id: 9001,
            screen_loc: "CENTER-7,CENTER-7".into(),
            name: "scope".into(),
            app: Arc::new(App {
                i: Some("icons/hud/screen_full.dmi".into()),
                p: Some(20),
                l: Some(1.0),
                m: Some(1), // MOUSE_OPACITY_ICON
                tr: Some([1.4, 0.0, 0.0, 0.0, 1.0, 0.0]), // Widescreen 19x15 scale
                ..Default::default()
            }),
        });
        let mut cam = CameraFollow::default();
        cam.on_view(&view, 0.0);
        let ops = build_hit_test_ops(&view);

        // Probe near the upper-right of the 19x15 (608x480) logical viewport; previously an
        // evicted sheet fell back to 32x32 and clicked straight through to the world!
        let hit = hit_test_with_sheet(
            &ops,
            &cam,
            LogicalVec2::new(560.0, 420.0),
            0.0,
            0.0,
            |p| (p == "icons/hud/screen_full.dmi").then(|| Arc::clone(&mask)),
        )
        .expect("transformed fullscreen scope must hit via retained SpriteHitMask");
        assert_eq!(hit.id, 9001);
        assert!(hit.screen);
        assert!(hit.vy.is_some_and(|vy| vy >= 400 && vy < 480));
    }

    #[test]
    fn unloaded_foreground_sprites_win_in_draw_order_without_bloating_resident_atoms_fb405() {
        let mk_sheet = |path: &str, rgba: Vec<u8>| {
            Arc::new(DecodedSpriteSheet {
                path: path.into(),
                width: 32,
                height: 32,
                rgba,
                meta: DmiMetadata {
                    version: "4.0".into(),
                    width: 32,
                    height: 32,
                    states: Default::default(),
                    total_frames: 1,
                },
            })
        };
        let opaque_sheet = mk_sheet("loaded_opaque.dmi", vec![255; 32 * 32 * 4]);
        let blank_sheet = mk_sheet("icons/blanks/32x32.dmi", vec![0; 32 * 32 * 4]);
        // Loaded sprite opaque ONLY in center 12..20 x 12..20 (transparent border elsewhere).
        let mut center_rgba = vec![0u8; 32 * 32 * 4];
        for py in 12..20 {
            for px in 12..20 {
                let i = (py * 32 + px) * 4;
                center_rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let center_sheet = mk_sheet("loaded_center.dmi", center_rgba);

        let lookup = |p: &str| match p {
            "loaded_floor.dmi"
            | "loaded_table.dmi"
            | "loaded_slot.dmi"
            | "loaded_emissive.dmi" => Some(Arc::clone(&opaque_sheet)),
            "loaded_mob.dmi" | "loaded_overlay.dmi" => Some(Arc::clone(&center_sheet)),
            "icons/blanks/32x32.dmi" => Some(Arc::clone(&blank_sheet)),
            _ => None,
        };

        let mk_atom =
            |id: u64, x: i32, y: i32, rank: u8, icon: &str, plane: i32, layer: f32, mo: u8| {
                AtomRow {
                    id,
                    x,
                    y,
                    rank,
                    name: format!("atom_{id}").into(),
                    app: Arc::new(App {
                        i: Some(icon.into()),
                        p: Some(plane),
                        l: Some(layer),
                        m: Some(mo),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                    pose: None,
                }
            };

        let anim = crate::scene::animate_state::AnimationState::default();
        let mut cache = HitTestCache::default();
        let mut rev = 1u64;
        // Tile (10,10) in rx=1,ry=1 view occupies logical [32..64, 32..64], matching screen_loc "2,2".
        let center = LogicalVec2::new(48.0, 48.0);
        let corner = LogicalVec2::new(35.0, 35.0);

        let mut check_both = |view: &DecodedView, pt: LogicalVec2, expected: Option<u64>, msg: &str| {
            let mut cam = CameraFollow::default();
            cam.on_view(view, 0.0);
            let ops = build_hit_test_ops(view);
            let direct = hit_test(&ops, &cam, pt, 0.0, 0.0, lookup).map(|h| h.id);
            assert_eq!(direct, expected, "direct hit_test: {msg}");
            let cached = cache
                .hit_test(view, rev, &anim, 0.0, 0.0, &cam, pt, 0.0, 0.0, lookup)
                .map(|h| h.id);
            rev += 1;
            assert_eq!(cached, expected, "HitTestCache: {msg}");
        };

        // 1. Unloaded mob (GAME_PLANE=-4, layer=4.0, mo=1) standing on loaded floor (FLOOR_PLANE=-6, layer=2.0).
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.atoms.push(mk_atom(200, 10, 10, 2, "missing_mob.dmi", -4, 4.0, 1));
            check_both(&view, center, Some(200), "unloaded mob on loaded floor must hit mob");
            check_both(&view, corner, Some(200), "unloaded mob bbox corner on loaded floor must hit mob");

            // Also verify SIDE_MAP static-floor vs dynamic-mob partition parity!
            let mut side_cache = HitTestCache::default();
            side_cache.set_map_format(Some(SIDE_MAP));
            let mut cam = CameraFollow::default();
            cam.on_view(&view, 0.0);
            assert_eq!(
                side_cache
                    .hit_test(&view, 1, &anim, 0.0, 0.0, &cam, center, 0.0, 0.0, lookup)
                    .map(|h| h.id),
                Some(200),
                "SIDE_MAP dynamic unloaded mob must beat static loaded floor"
            );
        }

        // 1b. Unloaded human mob whose base is loaded all-transparent `blanks/32x32.dmi` + unloaded
        //     bodyparts overlay, plus a loaded click-through EMISSIVE_PLANE (-46) overlay.
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.screen.push(ScreenObjRow {
                id: 50,
                screen_loc: "CENTER".into(),
                name: "emissive_pm".into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(-46),
                    m: Some(0),
                    ..Default::default()
                }),
            });
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.atoms.push(AtomRow {
                id: 205,
                x: 10,
                y: 10,
                rank: 2,
                name: "unloaded_human".into(),
                app: Arc::new(App {
                    i: Some("icons/blanks/32x32.dmi".into()),
                    p: Some(-4),
                    l: Some(4.0),
                    m: Some(1),
                    o: Some(vec![
                        App {
                            i: Some("missing_bodyparts.dmi".into()),
                            ..Default::default()
                        },
                        App {
                            i: Some("loaded_emissive.dmi".into()),
                            p: Some(-46),
                            ..Default::default()
                        },
                    ]),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            check_both(
                &view,
                center,
                Some(205),
                "unloaded human with transparent blank base + click-through emissive must hit human",
            );
        }

        // 2. Unloaded dropped item (GAME_PLANE=-4, layer=3.0, mo=1) on loaded floor & loaded table.
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.atoms.push(mk_atom(150, 10, 10, 1, "loaded_table.dmi", -4, 2.8, 1));
            view.atoms.push(mk_atom(210, 10, 10, 1, "missing_item.dmi", -4, 3.0, 1));
            check_both(
                &view,
                center,
                Some(210),
                "unloaded dropped item on loaded floor/table must hit item",
            );
        }

        // 3. Unloaded inventory item (screen=true, HUD_PLANE=40, layer=20.0, mo=1) over loaded
        //    inventory slot (screen=true, HUD_PLANE=40, layer=19.0, mo=1) and loaded world.
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.screen.push(ScreenObjRow {
                id: 300,
                screen_loc: "2,2".into(),
                name: "inv_slot".into(),
                app: Arc::new(App {
                    i: Some("loaded_slot.dmi".into()),
                    p: Some(40),
                    l: Some(19.0),
                    m: Some(1),
                    ..Default::default()
                }),
            });
            view.screen.push(ScreenObjRow {
                id: 301,
                screen_loc: "2,2".into(),
                name: "inv_item".into(),
                app: Arc::new(App {
                    i: Some("missing_inv_item.dmi".into()),
                    p: Some(40),
                    l: Some(20.0),
                    m: Some(1),
                    ..Default::default()
                }),
            });
            check_both(
                &view,
                center,
                Some(301),
                "unloaded inventory item over loaded inventory slot must hit item",
            );

            // Also verify unloaded vis_contents item inside a loaded inventory slot hits child vi!
            view.screen.pop();
            Arc::make_mut(&mut view.screen[0].app).o = Some(vec![App {
                i: Some("missing_vis_item.dmi".into()),
                vi: Some(302),
                l: Some(20.0),
                m: Some(1),
                ..Default::default()
            }]);
            check_both(
                &view,
                center,
                Some(302),
                "unloaded vis_contents inventory item inside loaded slot must hit child item",
            );
        }

        // 4. Unloaded HUD button (screen=true, mo=1) over loaded game world (screen=false).
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.atoms.push(mk_atom(200, 10, 10, 2, "loaded_mob.dmi", -4, 4.0, 1));
            view.screen.push(ScreenObjRow {
                id: 310,
                screen_loc: "2,2".into(),
                name: "hud_btn".into(),
                app: Arc::new(App {
                    i: Some("missing_hud.dmi".into()),
                    p: Some(40),
                    l: Some(20.0),
                    m: Some(1),
                    ..Default::default()
                }),
            });
            check_both(
                &view,
                center,
                Some(310),
                "unloaded HUD button over loaded world must hit HUD button",
            );
        }

        // 5. Unloaded mouse_opacity=0 fullscreen overlay (`screen_full.dmi`) over loaded mob/floor
        //    must remain 100% click-through!
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.atoms.push(mk_atom(200, 10, 10, 2, "loaded_mob.dmi", -4, 4.0, 1));
            view.screen.push(ScreenObjRow {
                id: 399,
                screen_loc: "2,2".into(),
                name: "fullscreen_tint".into(),
                app: Arc::new(App {
                    i: Some("icons/hud/screen_full.dmi".into()),
                    p: Some(50),
                    l: Some(1.0),
                    m: Some(0),
                    ..Default::default()
                }),
            });
            check_both(
                &view,
                center,
                Some(200),
                "unloaded mouse_opacity=0 fullscreen overlay must click through to loaded mob",
            );
            check_both(
                &view,
                corner,
                Some(100),
                "unloaded mouse_opacity=0 fullscreen overlay must click through mob border to floor",
            );
        }

        // 6 & 7. Loaded mob (mo=1, opaque center / transparent corner) above unloaded floor (mo=1):
        //        - opaque center pixel hits loaded mob
        //        - transparent corner pixel falls through to unloaded floor!
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "missing_floor.dmi", -6, 2.0, 1));
            view.atoms.push(mk_atom(200, 10, 10, 2, "loaded_mob.dmi", -4, 4.0, 1));
            check_both(
                &view,
                center,
                Some(200),
                "loaded mob opaque center pixel above unloaded floor must hit mob",
            );
            check_both(
                &view,
                corner,
                Some(100),
                "loaded mob transparent corner pixel above unloaded floor must fall through to floor",
            );
        }

        // 8. Loaded foreground mob (250, opaque center only) in front of unloaded mob (200)
        //    standing on loaded floor (101):
        //    - opaque center hits loaded foreground mob (250)
        //    - transparent border falls through 250 to hit unloaded mob (200), NOT floor (101)!
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(101, 10, 10, 0, "loaded_floor.dmi", -6, 2.5, 1));
            view.atoms.push(mk_atom(200, 10, 10, 2, "missing_mob.dmi", -4, 4.0, 1));
            view.atoms.push(mk_atom(250, 10, 10, 2, "loaded_overlay.dmi", -4, 4.5, 1));
            check_both(
                &view,
                center,
                Some(250),
                "loaded opaque foreground pixel in front of unloaded mob must win",
            );
            check_both(
                &view,
                corner,
                Some(200),
                "transparent pixel on foreground mob must hit unloaded mob behind it, not floor",
            );
        }

        // 9. Partially loaded mob (loaded body opaque in center, transparent in border + unloaded
        //    hat overlay on the SAME atom) over loaded floor:
        //    - center hits mob via resident body
        //    - border passes through to loaded floor without unloaded hat turning mob into a box!
        {
            let mut view = empty_view(10, 10, 1, 1);
            view.atoms.push(mk_atom(100, 10, 10, 0, "loaded_floor.dmi", -6, 2.0, 1));
            view.atoms.push(AtomRow {
                id: 260,
                x: 10,
                y: 10,
                rank: 2,
                name: "mob_with_unloaded_hat".into(),
                app: Arc::new(App {
                    i: Some("loaded_mob.dmi".into()),
                    p: Some(-4),
                    l: Some(4.0),
                    m: Some(1),
                    o: Some(vec![App {
                        i: Some("missing_hat.dmi".into()),
                        ..Default::default()
                    }]),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            });
            check_both(
                &view,
                center,
                Some(260),
                "partially loaded mob center must still hit mob via resident body sprite",
            );
            check_both(
                &view,
                corner,
                Some(100),
                "unloaded overlay on already-resident mob must not bloat hitbox over floor",
            );
        }
    }
}
