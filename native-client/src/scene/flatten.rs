use crate::protocol::{App, AppearanceFilter, AtomRow, DecodedView, ScreenObjRow, WireColor};
use crate::scene::animate_state::{
    AnimationState, sample_app_at, sample_core_tracks_for_app, sampled_color_to_wire,
};
use crate::scene::layer::{
    order_grouped_ops, side_map_glide_row_delta, side_map_offset_row, side_map_step_row,
};
use crate::scene::transform::{Affine2D, compose_transform};
use dmrun_client_core::animate::SampledAnim;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// BYOND `FLOAT_PLANE` sentinel: any plane `<= FLOAT_PLANE` inherits the parent's plane.
pub const FLOAT_PLANE: i32 = -32767;
/// BYOND `PLANE_MASTER` appearance flag (`128`): marks a screen object as controlling its plane.
pub const PLANE_MASTER: u32 = 128;

const RESET_COLOR: u32 = 2;
/// BYOND `RESET_ALPHA` appearance flag (`4`): prevents inheriting alpha from parent/`loc`.
pub const RESET_ALPHA: u32 = 4;
const RESET_TRANSFORM: u32 = 8;
const KEEP_TOGETHER: u32 = 32;
const KEEP_APART: u32 = 64;
const PASS_MOUSE: u32 = 1024;

// TG airlocks project a direction marker one tile onto an adjacent floor,
// sometimes on a clickable plane. Do not suppress ordinary elevated panels.
fn is_floor_light(state: &str, dx: f32, dy: f32) -> bool {
    match state {
        "unres_1" | "unres_n" => dx == 0.0 && dy == 32.0,
        "unres_2" | "unres_s" => dx == 0.0 && dy == -32.0,
        "unres_4" | "unres_e" => dx == 32.0 && dy == 0.0,
        "unres_8" | "unres_w" => dx == -32.0 && dy == 0.0,
        _ => false,
    }
}

/// Effective mouse hit-test clickability of a BYOND plane derived from its `PLANE_MASTER`
/// and offscreen `*` render-target relay graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaneHitMode {
    /// Plane master has `mouse_opacity == 0` (e.g. `O_LIGHTING_VISUAL_PLANE`,
    /// `LIGHTING_PLANE`, `EMISSIVE_PLANE`, `FULLSCREEN_PLANE`, `HIGH_GAME_PLANE`,
    /// `SEETHROUGH_PLANE`) or renders solely to an un-relayed / mouse-transparent
    /// `*` offscreen target (e.g. `WEATHER_MASK_PLANE`, `TRANSPARENT_FLOOR_PLANE`).
    Transparent,
    /// Plane reaches the viewport with `mouse_opacity > 0`, but effective `alpha <= 0.0`
    /// along its display path: only `mouse_opacity == 2` bounding boxes can hit.
    OpaqueBoxOnly,
    /// Plane reaches the viewport with non-zero alpha and `mouse_opacity > 0`.
    Clickable,
}

#[derive(Debug, Clone)]
struct PlaneMasterHitMeta {
    mouse_opacity: u8,
    alpha: f32,
    render_target: Option<String>,
}

/// Inspect main-map `PLANE_MASTER` screen objects (`app.f & PLANE_MASTER != 0`) and
/// `render_source` relays in `view` to determine the effective [`PlaneHitMode`] of each
/// controlled plane.
///
/// Mirrors BYOND's plane-master hit-testing rules:
/// - Any plane whose `PLANE_MASTER` sets `mouse_opacity == 0` (`MOUSE_OPACITY_TRANSPARENT`)
///   makes all sprites on that plane click-through (including held light overlays on
///   `O_LIGHTING_VISUAL_PLANE`, emissives on `EMISSIVE_PLANE`, and turf lighting on
///   `LIGHTING_PLANE`).
/// - Any plane whose `PLANE_MASTER` writes to a `*`-prefixed offscreen `render_target`
///   is only clickable if at least one non-transparent `render_source` relay chain reaches
///   a directly displayed, clickable plane (so filter-only mask planes like
///   `WEATHER_MASK_PLANE` and `RENDER_PLANE_TURF_LIGHTING` never intercept clicks).
/// - Any plane master whose effective alpha is `<= 0.0` suppresses pixel-alpha (`mo == 1`)
///   hits while preserving explicit `mo == 2` hitboxes.
pub fn compute_plane_hit_modes(
    view: &DecodedView,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
) -> HashMap<i32, PlaneHitMode> {
    let mut masters: HashMap<i32, PlaneMasterHitMeta> = HashMap::new();
    let mut relays: HashMap<String, Vec<(i32, u8, f32)>> = HashMap::new();

    for scr in &view.screen {
        if is_secondary_map_screen_loc(&scr.screen_loc) {
            continue;
        }
        let flags = scr.app.f.unwrap_or(0);
        let sampled_alpha = anim_ctx.and_then(|ac| {
            sample_app_at(&scr.app, ac.world_time).and_then(|s| s.alpha)
        });
        let alpha = sampled_alpha.or(scr.app.a).unwrap_or(255.0);
        let mouse_opacity = scr.app.m.unwrap_or(1);
        let plane = scr.app.p.unwrap_or(0);

        if (flags & PLANE_MASTER) != 0 {
            masters.insert(
                plane,
                PlaneMasterHitMeta {
                    mouse_opacity,
                    alpha,
                    render_target: scr.app.rt.clone().filter(|s| !s.is_empty()),
                },
            );
        } else if let Some(rs) = scr.app.rs.as_deref().filter(|s| !s.is_empty()) {
            relays
                .entry(rs.to_string())
                .or_default()
                .push((plane, mouse_opacity, alpha));
        }
    }

    for atom in &view.atoms {
        if let Some(rs) = atom.app.rs.as_deref().filter(|s| !s.is_empty()) {
            let plane = atom
                .app
                .p
                .filter(|&p| p > FLOAT_PLANE)
                .or(atom.loc_plane)
                .unwrap_or(0);
            let mouse_opacity = if atom.app.m == Some(0) {
                0
            } else {
                atom.loc_mouse.or(atom.app.m).unwrap_or(1)
            };
            let alpha = atom.app.a.unwrap_or(255.0);
            relays
                .entry(rs.to_string())
                .or_default()
                .push((plane, mouse_opacity, alpha));
        }
    }

    fn resolve_plane(
        plane: i32,
        masters: &HashMap<i32, PlaneMasterHitMeta>,
        relays: &HashMap<String, Vec<(i32, u8, f32)>>,
        memo: &mut HashMap<i32, PlaneHitMode>,
        visiting: &mut HashSet<i32>,
    ) -> PlaneHitMode {
        if let Some(&known) = memo.get(&plane) {
            return known;
        }
        let Some(pm) = masters.get(&plane) else {
            return PlaneHitMode::Clickable;
        };
        if pm.mouse_opacity == 0 {
            memo.insert(plane, PlaneHitMode::Transparent);
            return PlaneHitMode::Transparent;
        }
        if !visiting.insert(plane) {
            // Break cycles in malformed relay graphs without falsely marking them clickable.
            return PlaneHitMode::Transparent;
        }

        let own_mode = if pm.alpha <= 0.0 {
            PlaneHitMode::OpaqueBoxOnly
        } else {
            PlaneHitMode::Clickable
        };

        let result = match pm.render_target.as_deref() {
            Some(rt) if rt.starts_with('*') => {
                let mut best = PlaneHitMode::Transparent;
                if let Some(dsts) = relays.get(rt) {
                    for &(dst_plane, relay_mo, relay_alpha) in dsts {
                        if relay_mo == 0 {
                            continue;
                        }
                        let dst_mode = resolve_plane(dst_plane, masters, relays, memo, visiting);
                        if dst_mode == PlaneHitMode::Transparent {
                            continue;
                        }
                        let path_mode = if own_mode == PlaneHitMode::OpaqueBoxOnly
                            || dst_mode == PlaneHitMode::OpaqueBoxOnly
                            || relay_alpha <= 0.0
                        {
                            PlaneHitMode::OpaqueBoxOnly
                        } else {
                            PlaneHitMode::Clickable
                        };
                        if path_mode > best {
                            best = path_mode;
                        }
                        if best == PlaneHitMode::Clickable {
                            break;
                        }
                    }
                }
                best
            }
            _ => own_mode,
        };

        visiting.remove(&plane);
        memo.insert(plane, result);
        result
    }

    let mut memo: HashMap<i32, PlaneHitMode> = HashMap::with_capacity(masters.len());
    let mut visiting: HashSet<i32> = HashSet::new();
    let planes: Vec<i32> = masters.keys().copied().collect();
    for plane in planes {
        resolve_plane(plane, &masters, &relays, &mut memo, &mut visiting);
    }
    memo
}

/// Flattened sprite draw operation ready for sorting and GPU batching.
#[derive(Debug, Clone)]
pub struct DrawOp {
    pub id: u64,
    pub icon: String,
    pub state: String,
    pub dir: u8,
    pub plane: i32,
    pub layer: f32,
    pub stack_seq: u64,
    pub sub: f64,
    pub seq: u64,
    pub tx: i32,
    pub ty: i32,
    pub px: f32,
    pub py: f32,
    /// Physical ground Y in pixels (`ty * 32 + step_y + pixel_y`, excluding `pixel_z`) under BYOND `SIDE_MAP`.
    pub side_y: Option<f32>,
    /// Physical Y interval origin (`side_map_step_row(ty, step_y) * 32 + pixel_y + round(glide_y)`) under BYOND `SIDE_MAP`.
    pub side_phys_y: Option<f32>,
    /// Physical tile row under BYOND `SIDE_MAP` (symmetric half-tile `pixel_y` and `step_y` threshold).
    pub side_row: Option<i32>,
    pub alpha: f32,
    pub colors: Vec<WireColor>,
    pub blend: u8,
    pub source: Option<String>,
    pub target: Option<String>,
    pub transform: Option<Affine2D>,
    /// HUD screen position in logical pixels (bottom-left, +Y up).
    pub abs: Option<[f32; 2]>,
    pub mouse_opacity: u8,
    pub hit_id: Option<u64>,
    pub glide: Option<f32>,
    pub glide_anchor: Option<[f32; 2]>,
    pub screen: bool,
    pub filters: Option<Vec<AppearanceFilter>>,
    pub group: Option<u64>,
    pub parent_group: Option<u64>,
    pub group_anchor: bool,
    /// True only for a screen atom's own icon, never its overlays or underlays.
    pub screen_root: bool,
    /// When driven by an active `flick()`, holds elapsed one-shot deciseconds since flick start.
    pub flick_elapsed_ds: Option<f64>,
    /// Pre-flick `(icon, state)` fallback so a nonexistent state flick received before DMI load
    /// never hides the underlying sprite.
    pub flick_fallback: Option<(String, String)>,
}

/// Optional animation & flick sampling context passed into [`flatten_atom_animated`].
#[derive(Clone, Copy)]
pub struct FlattenAnimCtx<'a> {
    pub world_time: f64,
    pub now_sec: f64,
    pub anim: &'a AnimationState,
}

/// Flattened maptext box emitted alongside its owning sprite/group.
#[derive(Debug, Clone)]
pub struct MaptextOp {
    pub id: u64,
    pub tx: i32,
    pub ty: i32,
    pub abs: Option<[f32; 2]>,
    pub px: f32,
    pub py: f32,
    pub side_y: Option<f32>,
    pub side_row: Option<i32>,
    pub plane: i32,
    pub layer: f32,
    pub stack_seq: u64,
    pub sub: f64,
    pub screen: bool,
    pub alpha: f32,
    pub html: String,
    pub w: f32,
    pub h: f32,
    pub mx: f32,
    pub my: f32,
    pub group: Option<u64>,
    pub after_seq: Option<u64>,
    pub before_seq: u64,
    pub colors: Vec<WireColor>,
    pub transform: Option<Affine2D>,
}

#[derive(Clone, Copy)]
struct LayerCtx {
    layer: f32,
    stack_seq: u64,
}

#[derive(Clone, Copy)]
struct HitCtx {
    id: Option<u64>,
    opacity: u8,
    glide: Option<f32>,
    anchor: Option<[f32; 2]>,
}

/// Returns `true` when any non-detached descendant overlay/underlay belonging to this
/// `KEEP_TOGETHER` group uses `BLEND_INSET_OVERLAY` (`blend_mode == 5`). Such children
/// require an isolated transparent group surface so `DstAlpha` masks strictly to the
/// parent atom's own rendered silhouette instead of the floor tile underneath.
fn has_non_default_blend_child(app: &App, parent_plane: i32) -> bool {
    fn visit(children: Option<&Vec<App>>, parent_plane: i32) -> bool {
        let Some(list) = children else {
            return false;
        };
        for child in list {
            let flags = child.f.unwrap_or(0);
            if (flags & KEEP_APART) != 0 {
                continue;
            }
            if child.p.is_some_and(|cp| cp > FLOAT_PLANE && cp != parent_plane) {
                continue;
            }
            if child.b.is_some_and(|b| b > 1) {
                return true;
            }
            if (flags & KEEP_TOGETHER) != 0 {
                continue;
            }
            if visit(child.u.as_ref(), parent_plane) || visit(child.o.as_ref(), parent_plane) {
                return true;
            }
        }
        false
    }
    visit(app.u.as_ref(), parent_plane) || visit(app.o.as_ref(), parent_plane)
}

/// Flatten an `AtomRow` (world atom or `client.images` row) into `DrawOp`s and `MaptextOp`s.
///
/// Architectural invariants enforced:
/// - Bug 8: `atom.loc_plane` (wire index 11) initializes the root plane so `FLOAT_PLANE`
///   images inherit their `loc`'s effective plane rather than defaulting to plane `0`!
/// - `KEEP_TOGETHER` / filtered appearances open a grouped anchor with nested group stack,
///   while `KEEP_APART` escapes one group and a plane change escapes all groups.
/// - `rays` filters without an explicit `flags` field normalize `flags` to `Some(3)`
///   matching BYOND defaults (`FILTER_OVERLAY | FILTER_UNDERLAY`).
pub fn flatten_atom(
    atom: &AtomRow,
    ops: &mut Vec<DrawOp>,
    maptext: &mut Vec<MaptextOp>,
    seq: &mut u64,
    abs: Option<[f32; 2]>,
) {
    flatten_atom_animated(atom, ops, maptext, seq, abs, None);
}

/// Flatten an `AtomRow` (world atom, `client.images`, or HUD screen object) while sampling
/// `app.an` timelines at `world_time` and applying active `flick()` overrides.
pub fn flatten_atom_animated(
    atom: &AtomRow,
    ops: &mut Vec<DrawOp>,
    maptext: &mut Vec<MaptextOp>,
    seq: &mut u64,
    abs: Option<[f32; 2]>,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
) {
    flatten_atom_with_side_map(atom, ops, maptext, seq, abs, anim_ctx, false);
}

/// Flatten an `AtomRow` with explicit BYOND `SIDE_MAP` physical-Y tracking.
pub fn flatten_atom_with_side_map(
    atom: &AtomRow,
    ops: &mut Vec<DrawOp>,
    maptext: &mut Vec<MaptextOp>,
    seq: &mut u64,
    abs: Option<[f32; 2]>,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
    side_map: bool,
) {
    flatten_atom_with_side_map_glide(atom, ops, maptext, seq, abs, anim_ctx, side_map, 0.0);
}

/// Sample a `loc` atom's live effective root alpha in `[0.0, 1.0]` at `anim_ctx`
/// (incorporating `loc_app.an`, standalone animate overrides, and static `loc_app.a`).
pub fn sample_loc_effective_alpha(
    loc_app: &App,
    loc_id: u64,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
) -> f32 {
    let sampled_a = anim_ctx.and_then(|ac| {
        sample_app_at(loc_app, ac.world_time)
            .and_then(|s| s.alpha)
            .or_else(|| {
                ac.anim
                    .standalone_tracks(loc_id)
                    .and_then(|tracks| {
                        sample_core_tracks_for_app(tracks, None, loc_app, ac.world_time)
                    })
                    .and_then(|s| s.alpha)
            })
    });
    let a = sampled_a.or(loc_app.a).unwrap_or(255.0);
    a.clamp(0.0, 255.0) / 255.0
}

/// Flatten an `AtomRow` with BYOND `SIDE_MAP` physical-Y tracking and a live vertical
/// glide pixel offset (`glide_y`), keeping gliding atoms on their nearer occupied turf row.
#[allow(clippy::too_many_arguments)]
pub fn flatten_atom_with_side_map_glide(
    atom: &AtomRow,
    ops: &mut Vec<DrawOp>,
    maptext: &mut Vec<MaptextOp>,
    seq: &mut u64,
    abs: Option<[f32; 2]>,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
    side_map: bool,
    glide_y: f32,
) {
    flatten_atom_with_side_map_glide_alpha(
        atom, ops, maptext, seq, abs, anim_ctx, side_map, glide_y, 1.0,
    );
}

/// Flatten an `AtomRow` with BYOND `SIDE_MAP` physical-Y tracking, live vertical glide
/// pixel offset (`glide_y`), and `inherited_alpha` (`[0.0, 1.0]`, from `loc` for
/// `client.images` without `RESET_ALPHA`).
#[allow(clippy::too_many_arguments)]
pub fn flatten_atom_with_side_map_glide_alpha(
    atom: &AtomRow,
    ops: &mut Vec<DrawOp>,
    maptext: &mut Vec<MaptextOp>,
    seq: &mut u64,
    abs: Option<[f32; 2]>,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
    side_map: bool,
    glide_y: f32,
    inherited_alpha: f32,
) {
    let tx = atom.x;
    let ty = atom.y;
    let atom_id = atom.id;
    let id = atom.loc.unwrap_or(atom.id);
    let mo = if atom.app.m == Some(0) {
        0
    } else {
        atom.loc_mouse.or(atom.app.m).unwrap_or(1)
    };
    let base_layer: f32 = match atom.rank {
        0 => 2.0,
        1 => 3.0,
        _ => 4.0,
    };
    let root_plane = atom.loc_plane.unwrap_or(0);
    let anchor_x = atom.anchor_x.unwrap_or(0.0);
    let anchor_y = atom.anchor_y.unwrap_or(0.0);

    #[allow(clippy::too_many_arguments)]
    fn walk(
        app: &App,
        atom_id: u64,
        id: u64,
        tx: i32,
        ty: i32,
        base_layer: f32,
        mo: u8,
        abs: Option<[f32; 2]>,
        dir: u8,
        ctx: LayerCtx,
        plane: i32,
        px: f32,
        py: f32,
        side_y: Option<f32>,
        base_step_row: i32,
        step_row_raw: i32,
        glide_y_round: f32,
        pixel_accum: f32,
        side_row: Option<i32>,
        side_phys_y: Option<f32>,
        locked_side_y: bool,
        alpha: f32,
        colors: &[WireColor],
        blend: u8,
        transform: Option<Affine2D>,
        top: bool,
        groups: &[u64],
        parent_hit: Option<HitCtx>,
        anim_ctx: Option<FlattenAnimCtx<'_>>,
        stack_sub: &mut u64,
        ops: &mut Vec<DrawOp>,
        maptext: &mut Vec<MaptextOp>,
        seq: &mut u64,
    ) {
        #[inline]
        fn child_float_layer(capp: &App, anim_ctx: Option<FlattenAnimCtx<'_>>) -> Option<f32> {
            let eff_l = anim_ctx
                .and_then(|ac| sample_app_at(capp, ac.world_time).and_then(|s| s.layer))
                .or(capp.l);
            match eff_l {
                Some(l) if l >= 0.0 => None,
                Some(l) if l.is_finite() => Some(l),
                _ => Some(-1.0),
            }
        }

        // Sample `app.an` (and standalone animate overrides on root) at `world_time`.
        let sampled: Option<SampledAnim> = anim_ctx.and_then(|ac| {
            let from_app = sample_app_at(app, ac.world_time);
            if from_app.is_some() {
                from_app
            } else if top {
                ac.anim
                    .standalone_tracks(atom_id)
                    .and_then(|tracks| sample_core_tracks_for_app(tracks, None, app, ac.world_time))
            } else {
                None
            }
        });

        let mut icon: &str = sampled
            .as_ref()
            .and_then(|s| s.icon.as_deref())
            .or(app.i.as_deref())
            .unwrap_or("");
        let mut state: &str = sampled
            .as_ref()
            .and_then(|s| s.icon_state.as_deref())
            .or(app.s.as_deref())
            .unwrap_or("");
        let mut flick_elapsed_ds: Option<f64> = None;
        let mut flick_fallback: Option<(String, String)> = None;

        if top {
            if let Some(ac) = anim_ctx {
                if let Some(flick) = ac.anim.active_flick(atom_id, ac.now_sec) {
                    flick_fallback = Some((icon.to_string(), state.to_string()));
                    if let Some(ficon) = flick.icon.as_deref() {
                        icon = ficon;
                    }
                    state = flick.state.as_str();
                    flick_elapsed_ds = Some(flick.elapsed_ds(ac.now_sec));
                }
            }
        }

        let d = sampled
            .as_ref()
            .and_then(|s| s.dir)
            .or(app.d)
            .unwrap_or(dir);
        let eff_layer = sampled.as_ref().and_then(|s| s.layer).or(app.l);

        const PENDING_STACK_SEQ: u64 = u64::MAX;
        let is_absolute = top || eff_layer.is_some_and(|l| l >= 0.0);
        let mut own_stack_sub = 0u64;
        let cur_stack_sub: &mut u64 = if is_absolute {
            &mut own_stack_sub
        } else {
            stack_sub
        };
        let mut here = if is_absolute {
            let l = if top {
                eff_layer.filter(|&l| l >= 0.0).unwrap_or(base_layer)
            } else {
                eff_layer.unwrap_or(base_layer)
            };
            LayerCtx {
                layer: l,
                stack_seq: PENDING_STACK_SEQ,
            }
        } else {
            LayerCtx {
                layer: ctx.layer,
                stack_seq: ctx.stack_seq,
            }
        };
        let ops_start = ops.len();
        let mt_start = maptext.len();

        let pl = match app.p {
            None => plane,
            Some(p) if p <= FLOAT_PLANE => plane,
            Some(p) => p,
        };

        let eff_x = sampled
            .as_ref()
            .and_then(|s| s.pixel_x)
            .or(app.x)
            .unwrap_or(0.0);
        let eff_w = sampled
            .as_ref()
            .and_then(|s| s.pixel_w)
            .or(app.w)
            .unwrap_or(0.0);
        let eff_y = sampled
            .as_ref()
            .and_then(|s| s.pixel_y)
            .or(app.y)
            .unwrap_or(0.0);
        let eff_z = sampled
            .as_ref()
            .and_then(|s| s.pixel_z)
            .or(app.z)
            .unwrap_or(0.0);
        let x = px + eff_x + eff_w;
        let y = py + eff_y + eff_z;
        let (sy, sr, sp, next_base_step_row, next_step_row_raw, next_pixel_accum) =
            if let Some(base) = side_y {
                if top {
                    let step_y = app.step.map_or(0.0, |s| s[1]);
                    let pixel_y = eff_y - step_y;
                    let srr = side_map_step_row(ty, step_y);
                    let bsr = srr + (base_step_row - ty);
                    let acc = pixel_accum + pixel_y;
                    (
                        Some(base + eff_y),
                        Some(side_map_offset_row(bsr, acc)),
                        Some((srr as f32) * 32.0 + acc + glide_y_round),
                        bsr,
                        srr,
                        acc,
                    )
                } else if locked_side_y {
                    (
                        Some(base),
                        side_row,
                        side_phys_y,
                        base_step_row,
                        step_row_raw,
                        pixel_accum,
                    )
                } else {
                    let acc = pixel_accum + eff_y;
                    (
                        Some(base + eff_y),
                        Some(side_map_offset_row(base_step_row, acc)),
                        Some((step_row_raw as f32) * 32.0 + acc + glide_y_round),
                        base_step_row,
                        step_row_raw,
                        acc,
                    )
                }
            } else {
                (None, None, None, base_step_row, step_row_raw, pixel_accum)
            };
        let flags = app.f.unwrap_or(0);
        let eff_alpha = sampled
            .as_ref()
            .and_then(|s| s.alpha)
            .or(app.a)
            .unwrap_or(255.0);
        let a = if (flags & RESET_ALPHA) != 0 {
            1.0
        } else {
            alpha
        } * (eff_alpha / 255.0);

        let mut c: Vec<WireColor> = if (flags & RESET_COLOR) != 0 {
            Vec::new()
        } else {
            colors.to_vec()
        };
        if let Some(sc) = sampled.as_ref().and_then(|s| s.color.as_ref()) {
            c.insert(0, sampled_color_to_wire(sc));
        } else if let Some(own_c) = &app.c {
            c.insert(0, own_c.clone());
        }

        let b = app.b.filter(|&b| b != 0).unwrap_or(blend);
        let inherited_tr = if (flags & RESET_TRANSFORM) != 0 {
            None
        } else {
            transform
        };
        let eff_tr = sampled.as_ref().and_then(|s| s.transform).or(app.tr);
        let tr = match (eff_tr, inherited_tr) {
            (Some(own), Some(par)) => Some(compose_transform(own, par)),
            (Some(own), None) => Some(own),
            (None, Some(par)) => Some(par),
            (None, None) => None,
        };

        let filters: Option<Vec<AppearanceFilter>> = app
            .filters
            .as_ref()
            .filter(|f| !f.is_empty())
            .map(|list| {
                list.iter()
                    .map(|f| {
                        let mut nf = if let Some(ctx) = anim_ctx {
                            if f.an.as_ref().is_some_and(|t| !t.is_empty()) {
                                crate::scene::sample_filter_at(f, ctx.world_time)
                            } else {
                                f.clone()
                            }
                        } else {
                            f.clone()
                        };
                        // Normalize BYOND rays filter flags default to 3.
                        if nf.filter_type.as_deref() == Some("rays") && nf.flags.is_none() {
                            nf.flags = Some(3);
                        }
                        nf
                    })
                    .collect()
            });

        let keep_together = (flags & KEEP_TOGETHER) != 0;
        let eff_mt = sampled
            .as_ref()
            .and_then(|s| s.maptext.as_deref())
            .or(app.mt.as_deref());
        let has_children = app.o.as_ref().is_some_and(|v| !v.is_empty())
            || app.u.as_ref().is_some_and(|v| !v.is_empty())
            || eff_mt.is_some()
            || app.particles.is_some();
        let has_tr_anim = app.an.as_ref().is_some_and(|tracks| {
            tracks.iter().any(|t| {
                t.st.iter().any(|st| {
                    st.v.iter().any(|entry| {
                        entry
                            .as_array()
                            .and_then(|arr| arr.first())
                            .and_then(|k| k.as_str())
                            == Some("tr")
                    })
                })
            })
        });

        let has_blend_child = keep_together && has_non_default_blend_child(app, pl);
        let open_group = filters.is_some()
            || (keep_together
                && has_children
                && (tr.is_some()
                    || has_tr_anim
                    || a < 0.999
                    || b > 1
                    || has_blend_child
                    || app.rt.is_some()));

        let mut next_groups = Vec::new();
        let group_anchor_idx = if open_group {
            next_groups.reserve(groups.len() + 1);
            let gid = *seq;
            *seq += 1;
            next_groups.push(gid);
            next_groups.extend_from_slice(groups);
            let idx = ops.len();
            ops.push(DrawOp {
                id,
                icon: icon.to_string(),
                state: state.to_string(),
                dir: d,
                plane: pl,
                layer: here.layer,
                stack_seq: here.stack_seq,
                sub: 0.0,
                seq: gid,
                tx,
                ty,
                px: x,
                py: y,
                side_y: sy,
                side_phys_y: sp,
                side_row: sr,
                alpha: if keep_together { a } else { 1.0 },
                colors: if keep_together { c.clone() } else { Vec::new() },
                blend: b,
                source: None,
                target: app.rt.clone(),
                transform: if keep_together { tr } else { None },
                abs,
                mouse_opacity: 1,
                hit_id: None,
                glide: None,
                glide_anchor: None,
                screen: abs.is_some(),
                filters: filters.clone(),
                group: Some(gid),
                parent_group: groups.first().copied(),
                group_anchor: true,
                screen_root: false,
                flick_elapsed_ds,
                flick_fallback: flick_fallback.clone(),
            });
            Some(idx)
        } else {
            None
        };
        let next_groups = if open_group {
            next_groups.as_slice()
        } else {
            groups
        };
        let group_id = next_groups.first().copied();
        let member_alpha = if open_group && keep_together { 1.0 } else { a };
        let member_colors: &[WireColor] = if open_group && keep_together { &[] } else { &c };
        let member_transform = if open_group && keep_together {
            None
        } else {
            tr
        };

        let pass_mouse_relay = (flags & PASS_MOUSE) != 0 && app.rs.is_some();
        let hit_anchor = abs.map(|[ax, ay]| [ax + x, ay + y]);
        let hit = if pass_mouse_relay {
            HitCtx {
                id: None,
                opacity: 0,
                glide: None,
                anchor: None,
            }
        } else {
            match (parent_hit, app.vi) {
                (Some(ph), None) => {
                    // Source-atop cannot extend the isolated group's silhouette.
                    // Let the group's underlying pixels decide the target.
                    const LIGHT_RESET: u32 = RESET_COLOR | RESET_ALPHA | RESET_TRANSFORM;
                    let visual_child = abs.is_none() && app.m.is_none()
                        && ((b == 5 && !groups.is_empty())
                            || (pl > plane
                                && (is_floor_light(state, x - px, y - py)
                                    || (b == 2 && flags & LIGHT_RESET == LIGHT_RESET))));
                    HitCtx {
                        id: ph.id,
                        opacity: if app.m == Some(0) || visual_child { 0 } else { ph.opacity },
                        glide: ph.glide,
                        anchor: ph.anchor,
                    }
                }
                (_, vi) => HitCtx {
                    id: vi,
                    opacity: match vi {
                        None => mo,
                        Some(0) => 0,
                        Some(_) => app.m.unwrap_or(1),
                    },
                    glide: app.gs,
                    anchor: vi.and(hit_anchor),
                },
            }
        };

        let child_stack: &[u64] = if keep_together { next_groups } else { groups };

        let run_child = |capp: &App,
                         parent_ctx: LayerCtx,
                         cur_stack_sub: &mut u64,
                         ops: &mut Vec<DrawOp>,
                         maptext: &mut Vec<MaptextOp>,
                         seq: &mut u64| {
            let plane_change = capp.p.is_some_and(|cp| cp > FLOAT_PLANE && cp != pl);
            let keep_apart = (capp.f.unwrap_or(0) & KEEP_APART) != 0;
            let detached = keep_apart || plane_change;
            let stack_for_child: &[u64] = if plane_change {
                &[]
            } else if keep_apart {
                if child_stack.len() > 1 {
                    &child_stack[1..]
                } else {
                    &[]
                }
            } else {
                child_stack
            };
            // Multi-tile KEEP_TOGETHER structures (e.g. TG tram subfloor with overlays at
            // pixel_y = +32..+128 and no offscreen composite group) sort each tile overlay
            // on its own row rather than locking northern rows to the southwest root row.
            let multi_tile_offset =
                !open_group && !locked_side_y && capp.y.unwrap_or(0.0).abs() >= 32.0;
            let child_locked_side_y =
                !detached && !multi_tile_offset && (locked_side_y || keep_together);
            walk(
                capp,
                atom_id,
                id,
                tx,
                ty,
                base_layer,
                mo,
                abs,
                d,
                parent_ctx,
                pl,
                x,
                y,
                sy,
                next_base_step_row,
                next_step_row_raw,
                glide_y_round,
                next_pixel_accum,
                sr,
                sp,
                child_locked_side_y,
                if detached { a } else { member_alpha },
                if detached { &c } else { member_colors },
                if detached || !keep_together { b } else { 0 },
                if detached { tr } else { member_transform },
                false,
                stack_for_child,
                Some(hit),
                anim_ctx,
                cur_stack_sub,
                ops,
                maptext,
                seq,
            );
        };

        let run_children_sorted = |children: &[App],
                                   parent_ctx: LayerCtx,
                                   cur_stack_sub: &mut u64,
                                   ops: &mut Vec<DrawOp>,
                                   maptext: &mut Vec<MaptextOp>,
                                   seq: &mut u64| {
            if children.len() <= 1 {
                for c in children {
                    run_child(c, parent_ctx, cur_stack_sub, ops, maptext, seq);
                }
                return;
            }
            let mut prev_float = f32::NEG_INFINITY;
            let mut needs_sort = false;
            for c in children {
                if let Some(fl) = child_float_layer(c, anim_ctx) {
                    if fl.total_cmp(&prev_float) == std::cmp::Ordering::Less {
                        needs_sort = true;
                        break;
                    }
                    prev_float = fl;
                }
            }
            if !needs_sort {
                for c in children {
                    run_child(c, parent_ctx, cur_stack_sub, ops, maptext, seq);
                }
                return;
            }
            // Sort float-layer siblings stably by ascending layer while preserving
            // absolute-layer slot positions (so nested float children such as a `-1`
            // accessory inside a `-14.2` LOW_NECK_LAYER tie never overflow past `-14` SUIT_LAYER).
            let mut is_float = vec![false; children.len()];
            let mut float_entries: Vec<(usize, f32)> = Vec::with_capacity(children.len());
            for (idx, c) in children.iter().enumerate() {
                if let Some(fl) = child_float_layer(c, anim_ctx) {
                    is_float[idx] = true;
                    float_entries.push((idx, fl));
                }
            }
            float_entries.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let mut fi = 0usize;
            for (idx, c) in children.iter().enumerate() {
                let target = if is_float[idx] {
                    let chosen = float_entries[fi].0;
                    fi += 1;
                    &children[chosen]
                } else {
                    c
                };
                run_child(target, parent_ctx, cur_stack_sub, ops, maptext, seq);
            }
        };

        if let Some(underlays) = &app.u {
            run_children_sorted(underlays, here, cur_stack_sub, ops, maptext, seq);
        }

        let self_sub = *cur_stack_sub as f64;
        *cur_stack_sub += 1;
        if let Some(idx) = group_anchor_idx {
            ops[idx].sub = self_sub;
        }

        let emits_sprite = !icon.is_empty() || app.rs.is_some() || hit.opacity == 2;
        if is_absolute {
            let my_stack_seq = if emits_sprite {
                *seq
            } else {
                let s = *seq;
                *seq += 1;
                s
            };
            here.stack_seq = my_stack_seq;
            for op in &mut ops[ops_start..] {
                if op.stack_seq == PENDING_STACK_SEQ {
                    op.stack_seq = my_stack_seq;
                }
            }
            for mt in &mut maptext[mt_start..] {
                if mt.stack_seq == PENDING_STACK_SEQ {
                    mt.stack_seq = my_stack_seq;
                }
            }
        }

        if let Some(html) = eff_mt {
            let has_icon = !icon.is_empty() || app.rs.is_some();
            maptext.push(MaptextOp {
                id,
                tx,
                ty,
                abs,
                px: x,
                py: y,
                side_y: sy,
                side_row: sr,
                plane: pl,
                layer: here.layer,
                stack_seq: here.stack_seq,
                sub: self_sub,
                screen: abs.is_some(),
                alpha: if open_group && keep_together { 1.0 } else { a },
                html: html.to_string(),
                w: sampled
                    .as_ref()
                    .and_then(|s| s.maptext_width)
                    .or(app.mw)
                    .unwrap_or(32.0),
                h: sampled
                    .as_ref()
                    .and_then(|s| s.maptext_height)
                    .or(app.mh)
                    .unwrap_or(32.0),
                mx: sampled
                    .as_ref()
                    .and_then(|s| s.maptext_x)
                    .or(app.mx)
                    .unwrap_or(0.0),
                my: sampled
                    .as_ref()
                    .and_then(|s| s.maptext_y)
                    .or(app.my)
                    .unwrap_or(0.0),
                group: if open_group { group_id } else { groups.first().copied() },
                after_seq: if has_icon { Some(*seq) } else { None },
                before_seq: *seq,
                colors: if open_group && keep_together {
                    Vec::new()
                } else {
                    c.clone()
                },
                transform: if open_group && keep_together {
                    None
                } else {
                    tr
                },
            });
        }

        if emits_sprite {
            let my_seq = *seq;
            *seq += 1;
            ops.push(DrawOp {
                id,
                icon: icon.to_string(),
                state: state.to_string(),
                dir: d,
                plane: pl,
                layer: here.layer,
                stack_seq: here.stack_seq,
                sub: self_sub,
                seq: my_seq,
                tx,
                ty,
                px: x,
                py: y,
                side_y: sy,
                side_phys_y: sp,
                side_row: sr,
                alpha: member_alpha,
                colors: member_colors.to_vec(),
                blend: if open_group { 0 } else { b },
                source: app.rs.clone(),
                target: if open_group { None } else { app.rt.clone() },
                transform: member_transform,
                abs,
                mouse_opacity: hit.opacity,
                hit_id: hit.id,
                glide: hit.glide,
                glide_anchor: hit.anchor,
                screen: abs.is_some(),
                filters: if open_group { None } else { filters },
                group: group_id,
                parent_group: None,
                group_anchor: false,
                screen_root: top && abs.is_some(),
                flick_elapsed_ds,
                flick_fallback,
            });
        }

        if let Some(overlays) = &app.o {
            run_children_sorted(overlays, here, cur_stack_sub, ops, maptext, seq);
        }
    }

    let rgy = if abs.is_none() && side_map {
        glide_y.round()
    } else {
        0.0
    };
    let glide_row_delta = if rgy == 0.0 {
        0
    } else {
        side_map_glide_row_delta(rgy)
    };
    let root_side_y = if abs.is_none() && side_map {
        Some((ty as f32) * 32.0 + anchor_y + rgy)
    } else {
        None
    };
    let mut root_stack_sub = 0u64;
    walk(
        &atom.app,
        atom_id,
        id,
        tx,
        ty,
        base_layer,
        mo,
        abs,
        2, // BYOND default SOUTH
        LayerCtx {
            layer: base_layer,
            stack_seq: 0,
        },
        root_plane,
        anchor_x,
        anchor_y,
        root_side_y,
        ty + glide_row_delta,
        ty,
        rgy,
        anchor_y,
        None,
        root_side_y,
        false,
        inherited_alpha,
        &[],
        0,
        None,
        true,
        &[],
        None,
        anim_ctx,
        &mut root_stack_sub,
        ops,
        maptext,
        seq,
    );
}

/// Parse a BYOND `screen_loc` string into ALL bottom-left logical pixel positions it occupies
/// on the primary map viewport (`view_cols × view_rows` tiles).
///
/// Re-exported from `dmrun-client-core` so Native and Web WASM share the exact same
/// BYOND `screen_loc` parser (ranges, swapped axis keywords, secondary-map filtering).
pub use dmrun_client_core::screen_loc::{parse_screen_loc, parse_screen_positions};

/// Borrowed zero-allocation core of [`split_secondary_map_screen_loc`].
#[inline]
fn split_secondary_map_screen_loc_borrowed(spec: &str) -> Option<(&str, &str)> {
    if !spec.as_bytes().contains(&b':') {
        return None;
    }
    let trimmed = spec.trim();
    let (prefix, rest) = trimmed.split_once(':')?;
    let p = prefix.trim();
    let rest = rest.trim();
    if p.is_empty() || rest.is_empty() {
        return None;
    }
    let pb = p.as_bytes();
    let first = pb[0];
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    // Match `client/src/view.ts:94` (`/^([a-z_][^:,\s]*):(.*)$/i`) so tg refs like
    // `"character_preview_[0x2001234]:1,1"` are accepted cleanly.
    if pb
        .iter()
        .any(|&b| b == b',' || b.is_ascii_whitespace() || b == b':')
    {
        return None;
    }
    if p.eq_ignore_ascii_case("MAP")
        || (pb.len() >= 4 && pb[pb.len() - 4..].eq_ignore_ascii_case(b".MAP"))
    {
        return None;
    }
    const KWS: [&[u8]; 9] = [
        b"CENTER", b"WEST", b"EAST", b"NORTH", b"SOUTH", b"LEFT", b"RIGHT", b"TOP", b"BOTTOM",
    ];
    if KWS.iter().any(|kw| {
        pb.len() >= kw.len()
            && pb[..kw.len()].eq_ignore_ascii_case(kw)
            && (pb.len() == kw.len() || matches!(pb[kw.len()], b'+' | b'-' | b' '))
    }) {
        return None;
    }
    Some((p, rest))
}

/// If `piece` targets a secondary BYOND `MAP` control (e.g. `"character_preview_map:CENTER"`
/// or `"character_preview_[0x2001234]:1,1"`), return `(lowercased_map_id, inner_screen_loc)`.
/// Primary map prefixes (`"map"`, `"*.map"`) and BYOND anchor keywords (`CENTER`, `NORTH`, ...)
/// return `None`.
pub fn split_secondary_map_screen_loc(spec: &str) -> Option<(String, String)> {
    split_secondary_map_screen_loc_borrowed(spec)
        .map(|(p, rest)| (p.to_ascii_lowercase(), rest.to_string()))
}

/// Returns `true` when every semicolon-separated piece of `spec` targets a secondary map control
/// (e.g. `"character_preview_map:CENTER"` or `"preview:1,1"`) rather than the main map.
pub fn is_secondary_map_screen_loc(spec: &str) -> bool {
    if !spec.as_bytes().contains(&b':') {
        return false;
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed
        .split(';')
        .all(|piece| split_secondary_map_screen_loc_borrowed(piece).is_some())
}

/// Serializable draw op matching `client/src/sprites.ts::DrawOp` 1:1 for `native_submap_ops`
/// (`<ByondUi type="map">` / `character_preview_map` rendering in the Unified Native UI Shell).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmapDrawOp {
    pub id: u64,
    pub icon: String,
    pub state: String,
    pub dir: u8,
    pub plane: i32,
    pub layer: f32,
    pub stack_seq: u64,
    pub sub: f64,
    pub seq: u64,
    pub tx: i32,
    pub ty: i32,
    pub px: f32,
    pub py: f32,
    /// Physical ground Y in pixels (`ty * 32 + step_y + pixel_y`, excluding `pixel_z`) under BYOND `SIDE_MAP`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side_y: Option<f32>,
    /// Physical tile row under BYOND `SIDE_MAP`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side_row: Option<i32>,
    pub alpha: f32,
    pub colors: Vec<WireColor>,
    pub blend: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<Affine2D>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abs: Option<[f32; 2]>,
    pub mo: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glide: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glide_anchor: Option<[f32; 2]>,
    pub screen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<AppearanceFilter>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_group: Option<u64>,
    #[serde(skip_serializing_if = "is_false")]
    pub group_anchor: bool,
    /// The shell has the loaded DMI dimensions needed to fit this canvas.
    #[serde(skip_serializing_if = "is_false")]
    pub submap_root: bool,
}

#[inline]
fn is_false(v: &bool) -> bool {
    !*v
}

impl From<&DrawOp> for SubmapDrawOp {
    fn from(op: &DrawOp) -> Self {
        Self {
            id: op.id,
            icon: op.icon.clone(),
            state: op.state.clone(),
            dir: op.dir,
            plane: op.plane,
            layer: op.layer,
            stack_seq: op.stack_seq,
            sub: op.sub,
            seq: op.seq,
            tx: op.tx,
            ty: op.ty,
            px: op.px,
            py: op.py,
            side_y: op.side_y,
            side_row: op.side_row,
            alpha: op.alpha,
            colors: op.colors.clone(),
            blend: op.blend,
            transform: op.transform,
            abs: op.abs,
            mo: op.mouse_opacity,
            hit_id: op.hit_id,
            glide: op.glide,
            glide_anchor: op.glide_anchor,
            screen: op.screen,
            filters: op.filters.clone(),
            group: op.group,
            parent_group: op.parent_group,
            group_anchor: op.group_anchor,
            submap_root: op.screen_root,
        }
    }
}

/// Resolved per-secondary-map draw batch sent to the UI shell (`native_submap_ops`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmapBatch {
    pub ops: Vec<SubmapDrawOp>,
    pub width: f32,
    pub height: f32,
    pub icon_size: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_time: Option<f64>,
}

struct SubmapParts<'a> {
    objs: Vec<(&'a ScreenObjRow, String)>,
    targets: HashMap<i32, String>,
    relays: Vec<(String, i32)>,
}

fn submap_plane_visible(
    plane: i32,
    targets: &HashMap<i32, String>,
    relays: &[(String, i32)],
    memo: &mut HashMap<i32, bool>,
) -> bool {
    if let Some(&known) = memo.get(&plane) {
        return known;
    }
    let Some(target) = targets.get(&plane) else {
        memo.insert(plane, true);
        return true;
    };
    if !target.starts_with('*') {
        memo.insert(plane, true);
        return true;
    }
    // Guard against cycles while walking relay chains.
    memo.insert(plane, false);
    let reached = relays
        .iter()
        .any(|(src, dst_plane)| src == target && submap_plane_visible(*dst_plane, targets, relays, memo));
    memo.insert(plane, reached);
    reached
}

/// Extract depth-sorted draw ops for every secondary BYOND map control (`character_preview_map`,
/// `<ByondUi type="map">`, etc.) matching `client/src/view.ts::subMapOps` 1:1.
pub fn extract_submap_batches(
    screen: &[ScreenObjRow],
    anim_ctx: Option<FlattenAnimCtx<'_>>,
) -> HashMap<String, SubmapBatch> {
    let mut by_map: HashMap<String, SubmapParts<'_>> = HashMap::new();

    for scr in screen {
        if !scr.screen_loc.as_bytes().contains(&b':') {
            continue;
        }
        for piece in scr.screen_loc.split(';') {
            let Some((map_id, inner_loc)) = split_secondary_map_screen_loc(piece) else {
                continue;
            };
            let parts = by_map.entry(map_id).or_insert_with(|| SubmapParts {
                objs: Vec::new(),
                targets: HashMap::new(),
                relays: Vec::new(),
            });
            let flags = scr.app.f.unwrap_or(0);
            if (flags & PLANE_MASTER) != 0 {
                parts
                    .targets
                    .insert(scr.app.p.unwrap_or(0), scr.app.rt.clone().unwrap_or_default());
                continue;
            }
            if let Some(rs) = scr.app.rs.as_deref().filter(|s| !s.is_empty()) {
                // Only plain relays (blend <= 1, no color tint) forward visible submap content;
                // colored/blended relays belong to lighting/emissive pipelines.
                if scr.app.b.unwrap_or(0) <= 1 && scr.app.c.is_none() {
                    parts.relays.push((rs.to_string(), scr.app.p.unwrap_or(0)));
                }
                continue;
            }
            parts.objs.push((scr, inner_loc));
        }
    }

    let mut out = HashMap::with_capacity(by_map.len());
    for (map_id, parts) in by_map {
        let mut memo = HashMap::new();
        let mut raw_ops = Vec::new();
        let mut maptext = Vec::new();
        let mut seq = 1u64;

        for (scr, inner_loc) in parts.objs {
            // Normalize top-level FLOAT_PLANE / omitted plane to `FLOAT_PLANE + 1` (lowest layer,
            // matching `client/src/view.ts:126` for Nova's character preview backdrop).
            let top_app = match scr.app.p {
                None => {
                    let mut cloned = (*scr.app).clone();
                    cloned.p = Some(FLOAT_PLANE + 1);
                    Arc::new(cloned)
                }
                Some(p) if p <= FLOAT_PLANE => {
                    let mut cloned = (*scr.app).clone();
                    cloned.p = Some(FLOAT_PLANE + 1);
                    Arc::new(cloned)
                }
                Some(_) => Arc::clone(&scr.app),
            };
            for pos in parse_screen_positions(&inner_loc, 15, 15) {
                let fake_atom = AtomRow {
                    id: scr.id,
                    x: 0,
                    y: 0,
                    rank: 3,
                    name: scr.name.clone(),
                    app: Arc::clone(&top_app),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                };
                flatten_atom_animated(
                    &fake_atom,
                    &mut raw_ops,
                    &mut maptext,
                    &mut seq,
                    Some(pos),
                    anim_ctx,
                );
            }
        }

        // Filter out `*`-targeted ops, relays, and unreachable planes.
        let filtered: Vec<DrawOp> = raw_ops
            .into_iter()
            .filter(|op| {
                op.source.is_none()
                    && !op.target.as_deref().is_some_and(|t| t.starts_with('*'))
                    && submap_plane_visible(op.plane, &parts.targets, &parts.relays, &mut memo)
            })
            .collect();

        // Hide members whose parent group anchor was removed (matching `client/src/main.ts:2150`).
        let anchors: HashMap<u64, Option<u64>> = filtered
            .iter()
            .filter(|op| op.group_anchor)
            .filter_map(|op| op.group.map(|g| (g, op.parent_group)))
            .collect();
        let group_visible = |mut gid: Option<u64>| -> bool {
            let mut visited = HashSet::new();
            while let Some(g) = gid {
                if !visited.insert(g) {
                    return false;
                }
                let Some(&parent) = anchors.get(&g) else {
                    return false;
                };
                gid = parent;
            }
            true
        };
        let visible_ops: Vec<DrawOp> = filtered
            .into_iter()
            .filter(|op| op.group.is_none() || group_visible(op.group))
            .filter(|op| op.group_anchor || !op.icon.is_empty() || op.mouse_opacity == 2)
            .collect();

        let ordered = order_grouped_ops(visible_ops);
        // A single screen atom can be a multi-tile canvas. A multi-position
        // camera must still fit its grid, ignoring oversized sprite overhang.
        let single_canvas = ordered.first().is_some_and(|first| {
            ordered
                .iter()
                .all(|op| op.id == first.id && op.abs == first.abs)
        });

        // Compute tight tile-grid / `screen_loc` base bounds strictly from each op's base tile
        // anchor (`op.abs`), ignoring child movable `pixel_x`/`pixel_y` and oversized sprite
        // overhang (so AI camera popups never shrink or bleed margins); fall back to full pixel
        // bounds only if no base tile/screen rect exists.
        let (mut base_min_x, mut base_min_y, mut base_max_x, mut base_max_y) =
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        let (mut full_min_x, mut full_min_y, mut full_max_x, mut full_max_y) =
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for op in &ordered {
            if op.group_anchor || op.icon.is_empty() {
                continue;
            }
            if let Some([ax, ay]) = op.abs {
                base_min_x = base_min_x.min((ax / 32.0).floor() * 32.0);
                base_min_y = base_min_y.min((ay / 32.0).floor() * 32.0);
                base_max_x = base_max_x.max(((ax + 32.0) / 32.0).ceil() * 32.0);
                base_max_y = base_max_y.max(((ay + 32.0) / 32.0).ceil() * 32.0);
            }
            let x = op.abs.map_or(0.0, |a| a[0]) + op.px;
            let y = op.abs.map_or(0.0, |a| a[1]) + op.py;
            full_min_x = full_min_x.min((x / 32.0).floor() * 32.0);
            full_min_y = full_min_y.min((y / 32.0).floor() * 32.0);
            full_max_x = full_max_x.max(((x + 32.0) / 32.0).ceil() * 32.0);
            full_max_y = full_max_y.max(((y + 32.0) / 32.0).ceil() * 32.0);
        }
        let (min_x, min_y, max_x, max_y) =
            if base_min_x.is_finite() && base_max_x > base_min_x && base_max_y > base_min_y {
                (base_min_x, base_min_y, base_max_x, base_max_y)
            } else {
                (full_min_x, full_min_y, full_max_x, full_max_y)
            };
        let (width, height) = if min_x.is_finite() && max_x > min_x && max_y > min_y {
            ((max_x - min_x).max(32.0), (max_y - min_y).max(32.0))
        } else {
            (32.0, 32.0)
        };

        out.insert(
            map_id,
            SubmapBatch {
                ops: ordered
                    .iter()
                    .map(|op| {
                        let mut wire = SubmapDrawOp::from(op);
                        wire.submap_root &= single_canvas;
                        wire
                    })
                    .collect(),
                width,
                height,
                icon_size: 32,
                tick_ms: None,
                world_time: None,
            },
        );
    }

    out
}

/// Convenience wrapper extracting secondary-map batches directly from a `DecodedView`.
pub fn extract_submap_batches_from_view(
    view: &DecodedView,
    anim_ctx: Option<FlattenAnimCtx<'_>>,
) -> HashMap<String, SubmapBatch> {
    let mut batches = extract_submap_batches(&view.screen, anim_ctx);
    let tick_ms = (view.tl * 100.0).clamp(16.0, 250.0) as f32;
    let world_time = view.wt.filter(|w| w.is_finite());
    for batch in batches.values_mut() {
        batch.tick_ms = Some(tick_ms);
        batch.world_time = world_time;
    }
    batches
}

// ---------------------------------------------------------------------------
// Drag-and-drop translucent sprite ghost preview (Native GPU stage parity with Web)

/// High overlay plane reserved for the cursor-following drag-and-drop ghost preview,
/// ensuring it composites cleanly above all world, lighting, and HUD planes.
pub const DRAG_GHOST_PLANE: i32 = 32_766;
/// Unified translucent alpha (~55%) for the composited drag-and-drop ghost sprite.
pub const DRAG_GHOST_ALPHA: f32 = 0.55;
/// Reserved synthetic group ID range (`DRAG_GHOST_GROUP_ID..u64::MAX`) so the ghost's
/// outer and nested `KEEP_TOGETHER` groups never collide with live scene group IDs.
pub const DRAG_GHOST_GROUP_ID: u64 = u64::MAX - 4096;
/// Cursor travel distance (CSS pixels) before a left-button press becomes an active drag.
pub const DRAG_START_THRESHOLD_PX: f64 = 5.0;

/// Returns `true` when clicking/dragging the hit target should show a translucent sprite ghost,
/// matching `client/src/main.ts::canPreviewDrag` 1:1 (HUD objects with `mouse_opacity > 0`,
/// the player's own mob, or any movable atom with `rank > 0`; never turfs).
pub fn can_preview_drag(
    view: &DecodedView,
    hit_id: u64,
    hit_screen: bool,
    hit_mouse_opacity: u8,
) -> bool {
    if hit_id == 0 {
        return false;
    }
    if hit_screen {
        return hit_mouse_opacity > 0;
    }
    if view.mob_id == Some(hit_id) {
        return true;
    }
    view.atoms.iter().any(|a| a.id == hit_id && a.rank > 0)
}

#[inline]
fn same_abs(a: Option<[f32; 2]>, b: Option<[f32; 2]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some([ax, ay]), Some([bx, by])) => (ax - bx).abs() <= 1e-3 && (ay - by).abs() <= 1e-3,
        _ => false,
    }
}

/// Snapshot of a dragged atom/HUD object's appearance layers and grab point for rendering a
/// translucent sprite ghost following the cursor on the native wgpu compositor stage.
#[derive(Debug, Clone)]
pub struct DragGhostState {
    source_id: u64,
    initial_mob_id: Option<u64>,
    /// Captured layers (including nested `group_anchor`s) with `(px, py)` normalized
    /// relative to the grabbed root op's logical origin.
    layers: Vec<DrawOp>,
    /// Offset from the grabbed root op's bottom-left logical origin to the initial cursor
    /// position (`cursor_logical - root_logical`), preserving the exact grab point.
    grab_offset: [f32; 2],
    /// Current cursor position in BYOND logical pixels (bottom-left origin, +Y up).
    cursor_logical: [f32; 2],
    /// Overall ghost translucency (default [`DRAG_GHOST_ALPHA`]).
    alpha: f32,
    /// Becomes `true` once pointer movement exceeds [`DRAG_START_THRESHOLD_PX`].
    active: bool,
}

impl DragGhostState {
    /// Snapshot the dragged target's layers from the depth-sorted hit-test `ops` captured at
    /// left-button `pointerdown`. Returns `None` if the target is not draggable (e.g. a turf)
    /// or has no visible sprite layers.
    ///
    /// `op_logical_pos` maps a `DrawOp` to its current bottom-left position in BYOND logical
    /// viewport pixels (bottom-left origin, +Y up), matching `WgpuCompositor::compute_pos`.
    #[allow(clippy::too_many_arguments)]
    pub fn capture_from_ops<F>(
        view: &DecodedView,
        ops: &[DrawOp],
        hit_id: u64,
        hit_screen: bool,
        hit_plane: i32,
        hit_layer: f32,
        cursor_logical: [f32; 2],
        op_logical_pos: F,
    ) -> Option<Self>
    where
        F: Fn(&DrawOp) -> [f32; 2],
    {
        if hit_id == 0 {
            return None;
        }

        let plane_modes = compute_plane_hit_modes(view, None);
        let is_transparent_plane =
            |plane: i32| plane_modes.get(&plane) == Some(&PlaneHitMode::Transparent);

        // Locate the topmost hit sprite matching `(hit_id, hit_screen, hit_plane, hit_layer)`,
        // falling back to any topmost non-anchor clickable sprite matching `(hit_id, hit_screen)`.
        let root = ops
            .iter()
            .rev()
            .find(|op| {
                !op.group_anchor
                    && op.source.is_none()
                    && op.mouse_opacity > 0
                    && !is_transparent_plane(op.plane)
                    && op.hit_id.unwrap_or(op.id) == hit_id
                    && op.screen == hit_screen
                    && op.plane == hit_plane
                    && (op.layer - hit_layer).abs() <= 1e-3
            })
            .or_else(|| {
                ops.iter().rev().find(|op| {
                    !op.group_anchor
                        && op.source.is_none()
                        && op.mouse_opacity > 0
                        && !is_transparent_plane(op.plane)
                        && op.hit_id.unwrap_or(op.id) == hit_id
                        && op.screen == hit_screen
                })
            })?;

        if !can_preview_drag(view, hit_id, hit_screen, root.mouse_opacity) {
            return None;
        }

        // Identify `*`-targeted internal groups (e.g. emissive/alpha masks) to exclude.
        let mut hidden_groups: HashSet<u64> = HashSet::new();
        for op in ops {
            if op.id == root.id
                && same_abs(op.abs, root.abs)
                && op.group_anchor
                && op.target.as_deref().is_some_and(|t| t.starts_with('*'))
            {
                if let Some(g) = op.group {
                    hidden_groups.insert(g);
                }
            }
        }
        // Propagate hidden status to child groups nested under a hidden `*`-target group.
        if !hidden_groups.is_empty() {
            let mut changed = true;
            while changed {
                changed = false;
                for op in ops {
                    if op.group_anchor
                        && op.parent_group.is_some_and(|p| hidden_groups.contains(&p))
                    {
                        if let Some(g) = op.group {
                            if hidden_groups.insert(g) {
                                changed = true;
                            }
                        }
                    }
                }
            }
        }

        // Collect candidate member ops (both group anchors and leaf sprites) belonging to root,
        // skipping mouse-transparent offscreen/lighting/emissive planes (e.g. `O_LIGHTING_VISUAL_PLANE`,
        // `EMISSIVE_PLANE`) so held lights never leak into the drag ghost silhouette.
        let mut candidates: Vec<&DrawOp> = Vec::new();
        for op in ops {
            if op.id != root.id || !same_abs(op.abs, root.abs) {
                continue;
            }
            if op.source.is_some() {
                continue;
            }
            if is_transparent_plane(op.plane) {
                continue;
            }
            if op.target.as_deref().is_some_and(|t| t.starts_with('*')) {
                continue;
            }
            if op.group.is_some_and(|g| hidden_groups.contains(&g)) {
                continue;
            }
            if op.alpha <= 0.0 {
                continue;
            }
            if op.group_anchor {
                candidates.push(op);
            } else if !op.icon.is_empty() && (hit_id == root.id || op.hit_id == Some(hit_id)) {
                candidates.push(op);
            }
        }

        // Retain only group anchors that actually own at least one visible leaf sprite.
        let anchor_parent: HashMap<u64, Option<u64>> = candidates
            .iter()
            .filter(|op| op.group_anchor)
            .filter_map(|op| op.group.map(|g| (g, op.parent_group)))
            .collect();
        let mut live_groups: HashSet<u64> = HashSet::new();
        let mut leaf_count = 0usize;
        for op in &candidates {
            if op.group_anchor {
                continue;
            }
            leaf_count += 1;
            let mut cur = op.group;
            let mut guard = 0usize;
            while let Some(g) = cur {
                if !live_groups.insert(g) || guard > 16 {
                    break;
                }
                guard += 1;
                cur = anchor_parent.get(&g).copied().flatten();
            }
        }
        if leaf_count == 0 {
            return None;
        }

        let root_pos = op_logical_pos(root);
        let grab_offset = [
            cursor_logical[0] - root_pos[0],
            cursor_logical[1] - root_pos[1],
        ];

        // Normalize every retained layer relative to `root_pos` and preserve depth order.
        let mut layers = Vec::with_capacity(candidates.len());
        for op in candidates {
            if op.group_anchor && !op.group.is_some_and(|g| live_groups.contains(&g)) {
                continue;
            }
            let pos = op_logical_pos(op);
            let mut cloned = op.clone();
            cloned.tx = 0;
            cloned.ty = 0;
            cloned.px = pos[0] - root_pos[0];
            cloned.py = pos[1] - root_pos[1];
            cloned.abs = None;
            cloned.screen = true;
            cloned.plane = DRAG_GHOST_PLANE;
            cloned.mouse_opacity = 0;
            cloned.target = None;
            cloned.source = None;
            // Drop dangling group links if an anchor was omitted.
            if let Some(g) = cloned.group {
                if !live_groups.contains(&g) {
                    cloned.group = None;
                }
            }
            if let Some(pg) = cloned.parent_group {
                if !live_groups.contains(&pg) {
                    cloned.parent_group = None;
                }
            }
            layers.push(cloned);
        }

        Some(Self {
            source_id: hit_id,
            initial_mob_id: view.mob_id,
            layers,
            grab_offset,
            cursor_logical,
            alpha: DRAG_GHOST_ALPHA,
            active: false,
        })
    }

    /// Mark the drag ghost visible once pointer movement passes the drag threshold.
    #[inline]
    pub fn activate(&mut self) {
        self.active = true;
    }

    /// Returns `true` when the ghost should be rendered on screen.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Update the ghost's cursor position in BYOND logical viewport coordinates (+Y up).
    #[inline]
    pub fn update_cursor(&mut self, cursor_logical: [f32; 2]) {
        self.cursor_logical = cursor_logical;
    }

    /// Override the ghost's composite opacity (clamped to `0.0..=1.0`).
    #[inline]
    pub fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
    }

    /// The atom or HUD object ID being dragged.
    #[inline]
    pub fn source_id(&self) -> u64 {
        self.source_id
    }

    /// The player's `mob_id` at the time the drag began.
    #[inline]
    pub fn initial_mob_id(&self) -> Option<u64> {
        self.initial_mob_id
    }

    /// Returns `true` when a view update switched the controlled mob and the drag must cancel,
    /// matching `client/src/main.ts`'s `mobId` change guard.
    #[inline]
    pub fn should_cancel_for_view(&self, view: &DecodedView) -> bool {
        view.mob_id != self.initial_mob_id
    }

    /// Captured normalized layers (anchors + leaf sprites).
    #[inline]
    pub fn layers(&self) -> &[DrawOp] {
        &self.layers
    }

    /// Grab point offset (`cursor_logical - root_logical`) captured at drag start.
    #[inline]
    pub fn grab_offset(&self) -> [f32; 2] {
        self.grab_offset
    }

    /// Bottom-left logical position where the dragged root sprite is currently anchored.
    #[inline]
    pub fn origin_logical(&self) -> [f32; 2] {
        [
            self.cursor_logical[0] - self.grab_offset[0],
            self.cursor_logical[1] - self.grab_offset[1],
        ]
    }

    /// Emit ready-to-render `DrawOp`s for the drag ghost at its current cursor position.
    ///
    /// - When `use_group_composite` is `true` (default multi-plane GPU pipeline `view.pipeline`),
    ///   all captured layers are wrapped inside one synthetic `KEEP_TOGETHER` outer group anchor
    ///   (`DRAG_GHOST_GROUP_ID`, `alpha = DRAG_GHOST_ALPHA`) on `DRAG_GHOST_PLANE`, preserving
    ///   nested `KEEP_TOGETHER` transforms/filters and compositing the entire multi-layer
    ///   character once at uniform translucency without double-alpha seams.
    /// - When `use_group_composite` is `false` (`DMRUN_RENDER_PIPELINE=0` flat pass), any
    ///   captured inner group anchors are folded directly onto their leaf sprites and each leaf's
    ///   alpha is scaled by `self.alpha`.
    pub fn build_draw_ops(&self, use_group_composite: bool) -> Vec<DrawOp> {
        if !self.active || self.layers.is_empty() || self.alpha <= 0.0 {
            return Vec::new();
        }
        let origin = self.origin_logical();

        if use_group_composite {
            let mut gid_map: HashMap<u64, u64> = HashMap::new();
            let mut next_gid = DRAG_GHOST_GROUP_ID + 1;
            for op in &self.layers {
                if let Some(old_g) = op.group {
                    gid_map.entry(old_g).or_insert_with(|| {
                        let mapped = next_gid;
                        next_gid = next_gid.saturating_add(1);
                        mapped
                    });
                }
            }

            let mut out = Vec::with_capacity(self.layers.len() + 1);
            // Outer composite anchor renders the entire dragged character at full internal
            // opacity into a transient surface, then blends it ONCE at `self.alpha`.
            out.push(DrawOp {
                id: self.source_id,
                icon: String::new(),
                state: String::new(),
                dir: 2,
                plane: DRAG_GHOST_PLANE,
                layer: 4.0,
                stack_seq: 0,
                sub: 0.0,
                seq: 1,
                tx: 0,
                ty: 0,
                px: 0.0,
                py: 0.0,
                side_y: None,
                side_phys_y: None,
                side_row: None,
                alpha: self.alpha,
                colors: Vec::new(),
                blend: 0,
                source: None,
                target: None,
                transform: None,
                abs: Some(origin),
                mouse_opacity: 0,
                hit_id: None,
                glide: None,
                glide_anchor: None,
                screen: true,
                filters: None,
                group: Some(DRAG_GHOST_GROUP_ID),
                parent_group: None,
                group_anchor: true,
                screen_root: false,
                flick_elapsed_ds: None,
                flick_fallback: None,
            });

            for (idx, layer_op) in self.layers.iter().enumerate() {
                let mut op = layer_op.clone();
                op.plane = DRAG_GHOST_PLANE;
                op.layer = 4.0;
                op.stack_seq = 0;
                op.sub = 0.0;
                op.seq = (idx as u64) + 2;
                op.abs = Some(origin);
                op.screen = true;
                op.mouse_opacity = 0;
                op.target = None;
                op.source = None;
                if op.group_anchor {
                    let mapped = op
                        .group
                        .and_then(|g| gid_map.get(&g).copied())
                        .unwrap_or(DRAG_GHOST_GROUP_ID);
                    let mapped_parent = op
                        .parent_group
                        .and_then(|pg| gid_map.get(&pg).copied())
                        .unwrap_or(DRAG_GHOST_GROUP_ID);
                    op.group = Some(mapped);
                    op.parent_group = Some(mapped_parent);
                } else {
                    let mapped = op
                        .group
                        .and_then(|g| gid_map.get(&g).copied())
                        .unwrap_or(DRAG_GHOST_GROUP_ID);
                    op.group = Some(mapped);
                    op.parent_group = None;
                }
                out.push(op);
            }
            out
        } else {
            // Flat-pass fallback (`view.pipeline == false`): fold captured anchor alpha/colors/
            // transform directly onto leaf sprites so lying/tinted mobs remain faithful.
            let anchors: HashMap<u64, &DrawOp> = self
                .layers
                .iter()
                .filter(|op| op.group_anchor)
                .filter_map(|op| op.group.map(|g| (g, op)))
                .collect();

            let mut out = Vec::with_capacity(self.layers.len());
            for (idx, layer_op) in self.layers.iter().enumerate() {
                if layer_op.group_anchor || layer_op.icon.is_empty() {
                    continue;
                }
                let mut op = layer_op.clone();
                let mut cur_group = op.group;
                let mut guard = 0usize;
                while let Some(gid) = cur_group {
                    if guard > 16 {
                        break;
                    }
                    guard += 1;
                    let Some(&anc) = anchors.get(&gid) else {
                        break;
                    };
                    op.alpha *= anc.alpha;
                    if !anc.colors.is_empty() {
                        op.colors.extend(anc.colors.iter().cloned());
                    }
                    if let Some(anc_tr) = anc.transform {
                        op.transform = Some(match op.transform {
                            Some(own) => compose_transform(own, anc_tr),
                            None => anc_tr,
                        });
                    }
                    cur_group = anc.parent_group;
                }
                op.alpha = (op.alpha * self.alpha).clamp(0.0, 1.0);
                if op.alpha <= 0.0 {
                    continue;
                }
                op.plane = DRAG_GHOST_PLANE;
                op.layer = 4.0;
                op.sub = 0.0;
                op.seq = (idx as u64) + 1;
                op.abs = Some(origin);
                op.screen = true;
                op.mouse_opacity = 0;
                op.group = None;
                op.parent_group = None;
                op.group_anchor = false;
                op.filters = None;
                op.target = None;
                op.source = None;
                out.push(op);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{App, ScreenObjRow};

    #[test]
    fn submap_marks_only_a_single_screen_roots_intrinsic_canvas() {
        let layer = |path: &str| App {
            i: Some(path.into()),
            ..Default::default()
        };
        let canvas = ScreenObjRow {
            id: 4,
            screen_loc: "portrait_[0x123]:1,1".into(),
            name: "canvas".into(),
            app: Arc::new(App {
                u: Some(vec![layer("shadow.dmi")]),
                o: Some(vec![layer("person.dmi")]),
                ..layer("backdrop.dmi")
            }),
        };
        let result = extract_submap_batches(std::slice::from_ref(&canvas), None);
        let batch = &result["portrait_[0x123]"];
        assert_eq!(batch.ops.len(), 3);
        for op in &batch.ops {
            let expected = op.icon == "backdrop.dmi";
            assert_eq!(op.submap_root, expected);
            let json = serde_json::to_value(op).unwrap();
            assert_eq!(json.get("submapRoot").is_some(), expected);
        }
        let mut adjacent = canvas.clone();
        adjacent.screen_loc = "portrait_[0x123]:2,1".into();
        let camera = extract_submap_batches(&[canvas, adjacent], None);
        let batch = &camera["portrait_[0x123]"];
        assert_eq!(batch.width, 64.0);
        assert!(batch.ops.iter().all(|op| !op.submap_root));
    }

    #[test]
    fn extract_submap_batches_handles_character_preview_map_and_star_planes() {
        let screen = vec![
            // Main map object (must be ignored by submap extractor)
            ScreenObjRow {
                id: 1,
                screen_loc: "1,1".into(),
                name: "main_hud".into(),
                app: Arc::new(App {
                    i: Some("icons/hud.dmi".into()),
                    ..Default::default()
                }),
            },
            // Secondary map visible backdrop with omitted plane -> normalized to FLOAT_PLANE + 1
            ScreenObjRow {
                id: 2,
                screen_loc: "character_preview_map:CENTER".into(),
                name: "preview_bg".into(),
                app: Arc::new(App {
                    i: Some("icons/bg.dmi".into()),
                    s: Some("bg".into()),
                    ..Default::default()
                }),
            },
            // Secondary map star plane master (`*hidden`) WITHOUT plain relay -> culled
            ScreenObjRow {
                id: 3,
                screen_loc: "character_preview_map:1,1".into(),
                name: "pm_hidden".into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(-5),
                    rt: Some("*hidden".into()),
                    ..Default::default()
                }),
            },
            ScreenObjRow {
                id: 4,
                screen_loc: "character_preview_map:CENTER".into(),
                name: "hidden_sprite".into(),
                app: Arc::new(App {
                    i: Some("icons/secret.dmi".into()),
                    p: Some(-5),
                    ..Default::default()
                }),
            },
            // Secondary map star plane master (`*char_plane`) WITH plain relay -> visible!
            ScreenObjRow {
                id: 5,
                screen_loc: "character_preview_map:1,1".into(),
                name: "pm_char".into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(-2),
                    rt: Some("*char_plane".into()),
                    ..Default::default()
                }),
            },
            ScreenObjRow {
                id: 6,
                screen_loc: "character_preview_map:1,1".into(),
                name: "relay_char".into(),
                app: Arc::new(App {
                    p: Some(0),
                    rs: Some("*char_plane".into()),
                    ..Default::default()
                }),
            },
            ScreenObjRow {
                id: 7,
                screen_loc: "character_preview_map:CENTER".into(),
                name: "preview_human".into(),
                app: Arc::new(App {
                    i: Some("icons/mob/human.dmi".into()),
                    s: Some("body".into()),
                    p: Some(-2),
                    ..Default::default()
                }),
            },
        ];

        let batches = extract_submap_batches(&screen, None);
        assert_eq!(batches.len(), 1);
        let batch = batches
            .get("character_preview_map")
            .expect("character_preview_map batch");
        assert_eq!(batch.icon_size, 32);
        let icons: Vec<&str> = batch.ops.iter().map(|o| o.icon.as_str()).collect();
        assert_eq!(icons, vec!["icons/bg.dmi", "icons/mob/human.dmi"]);
        assert_eq!(batch.ops[0].plane, FLOAT_PLANE + 1);
        assert_eq!(batch.ops[1].plane, -2);

        // Verify camelCase JSON shape matches `client/src/sprites.ts::DrawOp`.
        let json = serde_json::to_value(batch).expect("serialize SubmapBatch");
        assert_eq!(json["iconSize"], 32);
        assert!(json["ops"][0].get("mo").is_some());
    }

    #[test]
    fn extract_submap_batches_ignores_edge_pixel_offset_overhang_in_bounds() {
        let screen = vec![
            // 3x3 camera grid (`1,1 to 3,3`) = exact 96x96 logical area.
            ScreenObjRow {
                id: 10,
                screen_loc: "camera_1984:1,1 to 3,3".into(),
                name: "floor".into(),
                app: Arc::new(App {
                    i: Some("icons/turf/floors.dmi".into()),
                    ..Default::default()
                }),
            },
            // Edge movable on `3,3` with positive `pixel_x` & negative `pixel_y` overhang.
            ScreenObjRow {
                id: 11,
                screen_loc: "camera_1984:3,3".into(),
                name: "edge_machinery".into(),
                app: Arc::new(App {
                    i: Some("icons/obj/machines.dmi".into()),
                    x: Some(18.0),
                    y: Some(-14.0),
                    ..Default::default()
                }),
            },
        ];
        let batches = extract_submap_batches(&screen, None);
        let batch = batches.get("camera_1984").expect("camera_1984 batch");
        assert_eq!(
            (batch.width, batch.height),
            (96.0, 96.0),
            "submap fit bounds must track tile-grid base rects without edge pixel_x/pixel_y inflation"
        );
    }

    #[test]
    fn mouse_opacity_2_iconless_emits_hitbox_and_keep_together_rt_opens_group() {
        let hitbox_atom = AtomRow {
            id: 55,
            x: 1,
            y: 1,
            rank: 1,
            name: "click_catcher".into(),
            app: Arc::new(App {
                m: Some(2),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1;
        flatten_atom(&hitbox_atom, &mut ops, &mut mt, &mut seq, None);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].mouse_opacity, 2);
        assert!(ops[0].icon.is_empty());

        let parallax_atom = AtomRow {
            id: 56,
            x: 0,
            y: 0,
            rank: 1,
            name: "old_parallax".into(),
            app: Arc::new(App {
                i: Some("icons/effects/old_parallax.dmi".into()),
                s: Some("1".into()),
                f: Some(KEEP_TOGETHER),
                rt: Some("*old_space_parallax".into()),
                o: Some(vec![App {
                    i: Some("icons/effects/old_parallax.dmi".into()),
                    s: Some("19".into()),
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
        };
        ops.clear();
        flatten_atom(&parallax_atom, &mut ops, &mut mt, &mut seq, Some([0.0, 0.0]));
        let anchor = ops.iter().find(|o| o.group_anchor).expect("KEEP_TOGETHER rt must open group");
        assert_eq!(anchor.target.as_deref(), Some("*old_space_parallax"));
        assert!(ops.iter().filter(|o| !o.group_anchor).all(|o| o.group == anchor.group));
    }

    #[test]
    fn drag_ghost_eligibility_and_keep_together_group_composite() {
        let turf = AtomRow {
            id: 10,
            x: 5,
            y: 5,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("icons/turf/floors.dmi".into()),
                s: Some("plating".into()),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let lying_mob = AtomRow {
            id: 42,
            x: 5,
            y: 5,
            rank: 2,
            name: "Assistant".into(),
            app: Arc::new(App {
                i: Some("icons/mob/human.dmi".into()),
                s: Some("human_body".into()),
                d: Some(2),
                f: Some(KEEP_TOGETHER),
                x: Some(2.0),
                y: Some(-3.0),
                tr: Some([0.0, 1.0, 0.0, -1.0, 0.0, 0.0]),
                c: Some(WireColor::Hex("#ffddcc".into())),
                o: Some(vec![
                    App {
                        i: Some("icons/mob/clothing/uniform.dmi".into()),
                        s: Some("grey".into()),
                        x: Some(0.0),
                        y: Some(1.0),
                        ..Default::default()
                    },
                    // Hidden `*` render-target overlay must NOT leak into the drag ghost.
                    App {
                        i: Some("icons/effects/emissive.dmi".into()),
                        s: Some("mask".into()),
                        rt: Some("*emissive_mask".into()),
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
        };
        let view = DecodedView {
            is_delta: false,
            mob_id: Some(42),
            eye_id: Some(42),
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
            cx: 5,
            cy: 5,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(100.0),
            tl: 0.5,
            pipeline: true,
            atoms: vec![turf.clone(), lying_mob.clone()],
            screen: Vec::new(),
        };

        assert!(!can_preview_drag(&view, 0, false, 1));
        assert!(!can_preview_drag(&view, 10, false, 1)); // turf rejected
        assert!(can_preview_drag(&view, 42, false, 1)); // mob accepted
        assert!(can_preview_drag(&view, 99, true, 1)); // HUD clickable accepted
        assert!(!can_preview_drag(&view, 99, true, 0)); // HUD click-through rejected

        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        flatten_atom(&turf, &mut ops, &mut mt, &mut seq, None);
        flatten_atom(&lying_mob, &mut ops, &mut mt, &mut seq, None);
        let ops = order_grouped_ops(ops);

        // World-to-logical helper placing tile (5, 5) at (224, 224).
        let to_logical = |op: &DrawOp| -> [f32; 2] {
            if let Some([ax, ay]) = op.abs {
                [ax + op.px, ay + op.py]
            } else {
                [(op.tx as f32) * 32.0 + op.px, (op.ty as f32) * 32.0 + op.py]
            }
        };

        // Attempting to drag the floor turf returns None.
        assert!(DragGhostState::capture_from_ops(
            &view,
            &ops,
            10,
            false,
            0,
            2.0,
            [176.0, 176.0],
            to_logical,
        )
        .is_none());

        // Capture the lying human mob grabbed at cursor (175, 170).
        // Root body is at (5*32 + 2, 5*32 - 3) = (162, 157); uniform overlay is at (162, 158).
        let mut ghost = DragGhostState::capture_from_ops(
            &view,
            &ops,
            42,
            false,
            0,
            4.0,
            [175.0, 170.0],
            to_logical,
        )
        .expect("mob must capture drag ghost");

        // Inactive until threshold exceeded.
        assert!(!ghost.is_active());
        assert!(ghost.build_draw_ops(true).is_empty());
        assert_eq!(ghost.source_id(), 42);
        // Grab offset = cursor - root = (175 - 162, 170 - 157) = (13, 13) or (13, 12) depending on topmost hit op.
        let initial_origin = ghost.origin_logical();

        ghost.activate();
        ghost.update_cursor([275.0, 220.0]);
        let moved_origin = ghost.origin_logical();
        assert!((moved_origin[0] - (initial_origin[0] + 100.0)).abs() < 1e-3);
        assert!((moved_origin[1] - (initial_origin[1] + 50.0)).abs() < 1e-3);

        // Multi-plane composite path wraps everything in one outer translucent group anchor
        // AND preserves the nested lying-mob KEEP_TOGETHER group anchor (rotation + color).
        let grouped = order_grouped_ops(ghost.build_draw_ops(true));
        assert_eq!(grouped.len(), 4); // outer anchor + inner anchor + body + uniform (emissive excluded)
        assert!(grouped[0].group_anchor);
        assert_eq!(grouped[0].group, Some(DRAG_GHOST_GROUP_ID));
        assert_eq!(grouped[0].parent_group, None);
        assert_eq!(grouped[0].plane, DRAG_GHOST_PLANE);
        assert!((grouped[0].alpha - DRAG_GHOST_ALPHA).abs() < 1e-5);
        assert_eq!(grouped[0].abs, Some(moved_origin));

        assert!(grouped[1].group_anchor);
        assert_eq!(grouped[1].parent_group, Some(DRAG_GHOST_GROUP_ID));
        assert_eq!(grouped[1].transform, Some([0.0, 1.0, 0.0, -1.0, 0.0, 0.0]));
        assert_eq!(grouped[1].colors.len(), 1);
        assert!(grouped.iter().all(|o| o.mouse_opacity == 0 && o.target.is_none()));
        assert!(!grouped.iter().any(|o| o.icon.contains("emissive")));

        // Flat-pass fallback (`view.pipeline == false`) folds anchor transform/color/alpha
        // onto leaf sprites and emits no group anchors.
        let flat = ghost.build_draw_ops(false);
        assert_eq!(flat.len(), 2);
        assert!(flat.iter().all(|o| !o.group_anchor && o.group.is_none()));
        assert!(flat.iter().all(|o| (o.alpha - DRAG_GHOST_ALPHA).abs() < 1e-5));
        assert!(flat
            .iter()
            .all(|o| o.transform == Some([0.0, 1.0, 0.0, -1.0, 0.0, 0.0])));
        assert!(flat.iter().all(|o| o.colors.len() == 1));

        // Mob swap cancels the drag ghost.
        assert!(!ghost.should_cancel_for_view(&view));
        let mut swapped = view.clone();
        swapped.mob_id = Some(999);
        assert!(ghost.should_cancel_for_view(&swapped));
    }

    #[test]
    fn keep_together_with_inset_overlay_child_opens_isolated_group() {
        let make_atom = |child_flags: Option<u32>, child_plane: Option<i32>| AtomRow {
            id: 77,
            x: 2,
            y: 3,
            rank: 1,
            name: "bloodied_atom".into(),
            app: Arc::new(App {
                i: Some("body.dmi".into()),
                s: Some("base".into()),
                f: Some(KEEP_TOGETHER),
                p: Some(0),
                o: Some(vec![App {
                    i: Some("blood.dmi".into()),
                    s: Some("splatter".into()),
                    b: Some(5), // BLEND_INSET_OVERLAY
                    f: child_flags,
                    p: child_plane,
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
        };

        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1;
        flatten_atom(&make_atom(None, None), &mut ops, &mut mt, &mut seq, None);
        let anchor = ops.iter().find(|o| o.group_anchor).expect("must open KEEP_TOGETHER group for BLEND_INSET_OVERLAY child");
        let child = ops.iter().find(|o| o.state == "splatter").unwrap();
        assert_eq!(child.group, anchor.group);
        assert_eq!(child.blend, 5);

        // KEEP_APART or plane-changed inset child escapes KEEP_TOGETHER and must NOT force a group.
        ops.clear();
        flatten_atom(&make_atom(Some(KEEP_APART), None), &mut ops, &mut mt, &mut seq, None);
        assert!(!ops.iter().any(|o| o.group_anchor));

        ops.clear();
        flatten_atom(&make_atom(None, Some(10)), &mut ops, &mut mt, &mut seq, None);
        assert!(!ops.iter().any(|o| o.group_anchor));
    }

    #[test]
    fn child_overlay_with_explicit_mouse_opacity_zero_stays_click_through() {
        let mob = AtomRow {
            id: 501,
            x: 10,
            y: 10,
            rank: 2,
            name: "crewmember".into(),
            app: Arc::new(App {
                i: Some("icons/mob/human.dmi".into()),
                s: Some("body".into()),
                m: Some(1),
                o: Some(vec![
                    App {
                        i: Some("icons/effects/aura.dmi".into()),
                        s: Some("glow".into()),
                        m: Some(0), // explicit click-through without `vi`
                        ..Default::default()
                    },
                    App {
                        i: Some("icons/mob/hat.dmi".into()),
                        s: Some("cap".into()),
                        // inherits parent mouse_opacity = 1
                        ..Default::default()
                    },
                ]),
                u: Some(vec![App {
                    i: Some("icons/effects/shadow.dmi".into()),
                    s: Some("shadow".into()),
                    m: Some(0), // explicit click-through underlay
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
        };

        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        flatten_atom(&mob, &mut ops, &mut mt, &mut seq, None);

        let body = ops.iter().find(|o| o.state == "body").unwrap();
        let hat = ops.iter().find(|o| o.state == "cap").unwrap();
        let glow = ops.iter().find(|o| o.state == "glow").unwrap();
        let shadow = ops.iter().find(|o| o.state == "shadow").unwrap();
        assert_eq!(body.mouse_opacity, 1);
        assert_eq!(hat.mouse_opacity, 1);
        assert_eq!(glow.mouse_opacity, 0, "explicit m=0 overlay must be click-through");
        assert_eq!(shadow.mouse_opacity, 0, "explicit m=0 underlay must be click-through");
    }

    #[test]
    fn compute_plane_hit_modes_matches_tg_plane_masters_and_excludes_light_from_drag_ghost() {
        let pm =
            |id: u64, plane: i32, m: Option<u8>, a: Option<f32>, rt: Option<&str>| ScreenObjRow {
                id,
                screen_loc: "CENTER".into(),
                name: format!("pm_{plane}").into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(plane),
                    m,
                    a,
                    rt: rt.map(str::to_string),
                    ..Default::default()
                }),
            };
        let relay = |id: u64, dst_plane: i32, rs: &str, m: Option<u8>| ScreenObjRow {
            id,
            screen_loc: "1,1".into(),
            name: format!("relay_{rs}").into(),
            app: Arc::new(App {
                f: Some(PASS_MOUSE | KEEP_TOGETHER),
                p: Some(dst_plane),
                rs: Some(rs.to_string()),
                m,
                ..Default::default()
            }),
        };

        let mob = AtomRow {
            id: 500,
            x: 10,
            y: 10,
            rank: 2,
            name: "LanternHolder".into(),
            app: Arc::new(App {
                i: Some("icons/mob/human.dmi".into()),
                s: Some("body".into()),
                p: Some(-4), // GAME_PLANE
                u: Some(vec![App {
                    i: Some("icons/effects/light_overlays/light_256.dmi".into()),
                    s: Some("light".into()),
                    p: Some(11), // O_LIGHTING_VISUAL_PLANE
                    a: Some(230.0),
                    b: Some(2),
                    tr: Some([1.0, 0.0, -112.0, 0.0, 1.0, -112.0]),
                    ..Default::default()
                }]),
                o: Some(vec![App {
                    i: Some("icons/mob/eyes.dmi".into()),
                    s: Some("glow".into()),
                    p: Some(13), // EMISSIVE_PLANE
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
        };

        let view = DecodedView {
            is_delta: false,
            mob_id: Some(500),
            eye_id: Some(500),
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
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: true,
            atoms: vec![mob.clone()],
            screen: vec![
                // Playable game chain: FLOOR (-6) / GAME (-4) -> GAME_WORLD (-1) -> UNLIT (20) -> GAME_PLATE (50) -> MASTER (57)
                pm(1, -6, None, None, Some("*floor")),
                relay(2, 20, "*floor", None),
                relay(3, 23, "*floor", None),
                pm(4, -4, None, None, Some("*game")),
                relay(5, -1, "*game", None),
                pm(6, -1, None, None, Some("*game_world")),
                relay(7, 20, "*game_world", None),
                pm(8, 20, None, None, Some("*unlit_game")),
                relay(9, 50, "*unlit_game", None),
                pm(10, 50, None, None, Some("*game_plate")),
                relay(11, 57, "*game_plate", None),
                pm(12, 57, None, None, None),
                // HUD plane -> NON_GAME (55) -> MASTER (57)
                pm(13, 40, None, None, Some("*hud")),
                relay(14, 55, "*hud", None),
                pm(15, 55, None, None, Some("*non_game")),
                relay(16, 57, "*non_game", None),
                // Lighting / emissive / fullscreen / mask non-clickable planes
                pm(20, 11, Some(0), None, Some("*o_light")),
                relay(21, 21, "*o_light", Some(0)),
                pm(22, 10, Some(0), None, Some("*turf_light")),
                pm(23, 13, Some(0), None, Some("*emissive")),
                pm(24, 33, Some(0), None, Some("*fullscreen")),
                pm(25, 23, Some(0), None, Some("*light_mask")),
                pm(26, -10, None, None, Some("*transparent_floor")),
                relay(27, 23, "*transparent_floor", None),
                pm(28, -13, None, None, Some("*weather_mask")),
                // Hidden weather plane (alpha = 0)
                pm(29, 2, None, Some(0.0), Some("*weather")),
                relay(30, 20, "*weather", None),
            ],
        };

        let modes = compute_plane_hit_modes(&view, None);
        assert_eq!(modes.get(&-6), Some(&PlaneHitMode::Clickable));
        assert_eq!(modes.get(&-4), Some(&PlaneHitMode::Clickable));
        assert_eq!(modes.get(&40), Some(&PlaneHitMode::Clickable));
        assert_eq!(modes.get(&57), Some(&PlaneHitMode::Clickable));
        assert_eq!(modes.get(&11), Some(&PlaneHitMode::Transparent));
        assert_eq!(modes.get(&10), Some(&PlaneHitMode::Transparent));
        assert_eq!(modes.get(&13), Some(&PlaneHitMode::Transparent));
        assert_eq!(modes.get(&33), Some(&PlaneHitMode::Transparent));
        assert_eq!(modes.get(&-10), Some(&PlaneHitMode::Transparent));
        assert_eq!(modes.get(&-13), Some(&PlaneHitMode::Transparent));
        assert_eq!(modes.get(&2), Some(&PlaneHitMode::OpaqueBoxOnly));

        // DragGhostState must capture ONLY the mob body on GAME_PLANE, never light_256.dmi or emissive eyes!
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        flatten_atom(&mob, &mut ops, &mut mt, &mut seq, None);
        let ops = order_grouped_ops(ops);

        let ghost = DragGhostState::capture_from_ops(
            &view,
            &ops,
            500,
            false,
            -4,
            4.0,
            [336.0, 336.0],
            |op| [(op.tx as f32) * 32.0 + op.px, (op.ty as f32) * 32.0 + op.py],
        )
        .expect("mob should still be draggable");
        assert_eq!(ghost.layers().len(), 1);
        assert_eq!(ghost.layers()[0].icon, "icons/mob/human.dmi");
        assert!(!ghost.layers().iter().any(|o| o.icon.contains("light_256")));
        assert!(!ghost.layers().iter().any(|o| o.icon.contains("eyes")));
    }

    #[test]
    fn multi_tile_keep_together_tram_subfloor_and_hos_wood_table_ordering() {
        let atom = |id: u64, x: i32, y: i32, rank: u8, app: App| AtomRow {
            id,
            x,
            y,
            rank,
            name: format!("a_{id}").into(),
            app: Arc::new(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };

        // 1) Multi-tile KEEP_TOGETHER tram subfloor (f = PIXEL_SCALE | KEEP_TOGETHER = 544)
        //    has overlays at pixel_y = +32..+128; each upper tile must sort on its actual row
        //    behind floors (2.58), benches (3.0), doors (2.59), and mobs (4.0).
        let tram = atom(
            1301,
            65,
            130,
            1,
            App {
                i: Some("tram.dmi".into()),
                s: Some("subfloor_130".into()),
                p: Some(-4),
                l: Some(2.57),
                f: Some(544),
                o: Some(vec![
                    App { i: Some("tram.dmi".into()), s: Some("subfloor_131".into()), y: Some(32.0), ..Default::default() },
                    App { i: Some("tram.dmi".into()), s: Some("subfloor_132".into()), y: Some(64.0), ..Default::default() },
                    App { i: Some("tram.dmi".into()), s: Some("subfloor_134".into()), y: Some(128.0), ..Default::default() },
                ]),
                ..Default::default()
            },
        );
        let floor_131 = atom(1302, 65, 131, 1, App { i: Some("tram.dmi".into()), s: Some("floor_131".into()), p: Some(-4), l: Some(2.58), ..Default::default() });
        let bench_132 = atom(1303, 65, 132, 1, App { i: Some("tram.dmi".into()), s: Some("bench_132".into()), p: Some(-4), l: Some(3.0), ..Default::default() });
        let cat_132 = atom(1304, 65, 132, 2, App { i: Some("mob.dmi".into()), s: Some("cat_132".into()), p: Some(-4), l: Some(4.0), f: Some(KEEP_TOGETHER), ..Default::default() });
        let door_134 = atom(1305, 65, 134, 1, App { i: Some("tram.dmi".into()), s: Some("door_134".into()), p: Some(-4), l: Some(2.59), ..Default::default() });

        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        for row in [&tram, &floor_131, &bench_132, &cat_132, &door_134] {
            flatten_atom_with_side_map(row, &mut ops, &mut mt, &mut seq, None, None, true);
        }
        let ordered = order_grouped_ops(ops);
        let pos = |state: &str| ordered.iter().position(|o| !o.group_anchor && o.state == state).unwrap();
        assert!(pos("subfloor_131") < pos("floor_131"));
        assert!(pos("subfloor_132") < pos("bench_132"));
        assert!(pos("subfloor_132") < pos("cat_132"));
        assert!(pos("subfloor_134") < pos("door_134"));

        // 2) Single-tile KEEP_TOGETHER overhang (|y| < 32) remains locked to parent's row.
        let naga = atom(
            1306,
            10,
            11,
            2,
            App {
                i: Some("mob.dmi".into()),
                s: Some("naga_body".into()),
                p: Some(-4),
                l: Some(4.0),
                f: Some(KEEP_TOGETHER),
                o: Some(vec![App { i: Some("mob.dmi".into()), s: Some("naga_tail".into()), y: Some(-12.0), ..Default::default() }]),
                ..Default::default()
            },
        );
        let south_wall = atom(1307, 10, 10, 1, App { i: Some("wall.dmi".into()), s: Some("south_wall".into()), p: Some(-4), l: Some(3.1), ..Default::default() });
        let mut naga_ops = Vec::new();
        for row in [&naga, &south_wall] {
            flatten_atom_with_side_map(row, &mut naga_ops, &mut mt, &mut seq, None, None, true);
        }
        let naga_states: Vec<String> = order_grouped_ops(naga_ops).into_iter().filter(|o| !o.group_anchor).map(|o| o.state).collect();
        assert_eq!(naga_states, vec!["naga_body", "naga_tail", "south_wall"]);

        // 3) HoS wooden table: hourglass on north wood table (y = -12) draws above south wood table.
        let wood_n = atom(1401, 173, 138, 1, App { i: Some("t.dmi".into()), s: Some("wood_n".into()), p: Some(-4), l: Some(2.8), ..Default::default() });
        let wood_s = atom(1402, 173, 137, 1, App { i: Some("t.dmi".into()), s: Some("wood_s".into()), p: Some(-4), l: Some(2.8), ..Default::default() });
        let hourglass = atom(1403, 173, 138, 1, App { i: Some("i.dmi".into()), s: Some("hourglass".into()), p: Some(-4), l: Some(3.0), x: Some(-4.0), y: Some(-12.0), ..Default::default() });
        let mut wood_ops = Vec::new();
        for row in [&wood_n, &wood_s, &hourglass] {
            flatten_atom_with_side_map(row, &mut wood_ops, &mut mt, &mut seq, None, None, true);
        }
        let wood_ordered = order_grouped_ops(wood_ops);
        let wpos = |state: &str| wood_ordered.iter().position(|o| !o.group_anchor && o.state == state).unwrap();
        assert!(wpos("wood_n") < wpos("hourglass"));
        assert!(wpos("wood_s") < wpos("hourglass"));
    }

    #[test]
    fn extract_submap_batches_from_view_preserves_hit_id_glide_anchor_and_timing() {
        let popup_app = App {
            i: Some("cam.dmi".into()),
            o: Some(vec![
                // Turf in vis_contents with its own vi and no gs
                App {
                    i: Some("floor.dmi".into()),
                    s: Some("tile".into()),
                    vi: Some(1001),
                    x: Some(32.0),
                    y: Some(64.0),
                    ..Default::default()
                },
                // Human mob with iconless root + overlay clothing carrying gs=8.0
                App {
                    vi: Some(2002),
                    gs: Some(8.0),
                    x: Some(32.0),
                    y: Some(64.0),
                    o: Some(vec![App {
                        i: Some("mob.dmi".into()),
                        s: Some("jumpsuit".into()),
                        x: Some(2.0),
                        y: Some(4.0),
                        ..Default::default()
                    }]),
                    ..Default::default()
                },
                // Iconless mouse_opacity=2 clickable hitbox
                App {
                    vi: Some(3003),
                    m: Some(2),
                    x: Some(0.0),
                    y: Some(0.0),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        };
        let view = DecodedView {
            is_delta: false,
            mob_id: Some(100),
            eye_id: Some(200),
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
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(123.5),
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: vec![ScreenObjRow {
                id: 900,
                screen_loc: "camera-[0x2001]_map:1,1".into(),
                name: "cam".into(),
                app: Arc::new(popup_app),
            }],
        };
        let batches = extract_submap_batches_from_view(&view, None);
        let batch = batches
            .get("camera-[0x2001]_map")
            .expect("multicam batch extracted");
        assert_eq!(batch.tick_ms, Some(50.0));
        assert_eq!(batch.world_time, Some(123.5));

        let turf_op = batch.ops.iter().find(|o| o.hit_id == Some(1001)).expect("turf hit_id preserved");
        assert_eq!(turf_op.glide, None);
        assert_eq!(turf_op.glide_anchor, Some([32.0, 64.0]));

        let mob_op = batch.ops.iter().find(|o| o.hit_id == Some(2002)).expect("mob overlay hit_id preserved");
        assert_eq!(mob_op.glide, Some(8.0));
        assert_eq!(mob_op.glide_anchor, Some([32.0, 64.0]), "overlay inherits mob root anchor, not overlay px/py");

        let box_op = batch.ops.iter().find(|o| o.hit_id == Some(3003)).expect("iconless mo=2 hitbox preserved");
        assert_eq!(box_op.mo, 2);
    }

    #[test]
    fn nested_float_layer_under_fractional_low_neck_stays_below_suit_268() {
        // Regression #268: uniform accessory at FLOAT_LAYER (-1.0) nested inside a below-suit
        // tie at -LOW_NECK_LAYER (-14.2) must render above the tie and strictly below
        // -UNDER_SUIT_LAYER (-14.1) and -SUIT_LAYER (-14.0), never overflowing a fixed sub band.
        let human = AtomRow {
            id: 5001,
            x: 10,
            y: 10,
            rank: 2,
            name: "Crew".into(),
            app: Arc::new(App {
                i: Some("human.dmi".into()),
                s: Some("body".into()),
                p: Some(-4),
                l: Some(4.0),
                o: Some(vec![
                    App {
                        i: Some("suit.dmi".into()),
                        s: Some("labcoat".into()),
                        l: Some(-14.0),
                        ..Default::default()
                    },
                    App {
                        i: Some("neck.dmi".into()),
                        s: Some("tie_low".into()),
                        l: Some(-14.2),
                        o: Some(vec![App {
                            i: Some("acc.dmi".into()),
                            s: Some("waistcoat_on_tie".into()),
                            l: Some(-1.0),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    },
                    App {
                        i: Some("under.dmi".into()),
                        s: Some("undersuit_14_1".into()),
                        l: Some(-14.1),
                        ..Default::default()
                    },
                    App {
                        i: Some("under.dmi".into()),
                        s: Some("jumpsuit".into()),
                        l: Some(-26.0),
                        o: Some(vec![App {
                            i: Some("acc.dmi".into()),
                            s: Some("waistcoat_on_uniform".into()),
                            l: Some(-1.0),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    },
                    App {
                        i: Some("under.dmi".into()),
                        s: Some("bra_26_02".into()),
                        l: Some(-26.02),
                        o: Some(vec![App {
                            i: Some("under.dmi".into()),
                            s: Some("bra_trim".into()),
                            l: Some(-1.0),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    },
                    App {
                        i: Some("under.dmi".into()),
                        s: Some("undershirt_26_01".into()),
                        l: Some(-26.01),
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
        };
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        flatten_atom(&human, &mut ops, &mut mt, &mut seq, None);
        let ordered = order_grouped_ops(ops);
        let states: Vec<&str> = ordered.iter().map(|o| o.state.as_str()).collect();
        assert_eq!(
            states,
            vec![
                "body",
                "bra_26_02",
                "bra_trim",
                "undershirt_26_01",
                "jumpsuit",
                "waistcoat_on_uniform",
                "tie_low",
                "waistcoat_on_tie",
                "undersuit_14_1",
                "labcoat",
            ]
        );
    }

    #[test]
    fn keep_together_tie_group_with_nested_accessory_and_blood_stays_below_suit_268() {
        let human = AtomRow {
            id: 5002,
            x: 10,
            y: 10,
            rank: 2,
            name: "BloodyCrew".into(),
            app: Arc::new(App {
                i: Some("human.dmi".into()),
                s: Some("body".into()),
                p: Some(-4),
                l: Some(4.0),
                o: Some(vec![
                    App {
                        i: Some("suit.dmi".into()),
                        s: Some("suit".into()),
                        l: Some(-14.0),
                        ..Default::default()
                    },
                    App {
                        l: Some(-14.2),
                        f: Some(KEEP_TOGETHER),
                        u: Some(vec![App {
                            i: Some("fx.dmi".into()),
                            s: Some("tie_under_apart".into()),
                            l: Some(-1.0),
                            f: Some(KEEP_APART),
                            ..Default::default()
                        }]),
                        o: Some(vec![
                            App {
                                i: Some("neck.dmi".into()),
                                s: Some("tie_low".into()),
                                l: Some(-14.2),
                                o: Some(vec![App {
                                    i: Some("acc.dmi".into()),
                                    s: Some("pocket_protector".into()),
                                    l: Some(-1.0),
                                    ..Default::default()
                                }]),
                                ..Default::default()
                            },
                            App {
                                i: Some("blood.dmi".into()),
                                s: Some("blood_tie".into()),
                                l: Some(-1.0),
                                b: Some(5),
                                ..Default::default()
                            },
                        ]),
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
        };
        let mut ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        flatten_atom(&human, &mut ops, &mut mt, &mut seq, None);
        let ordered = order_grouped_ops(ops);
        let states: Vec<&str> = ordered
            .iter()
            .filter(|o| !o.group_anchor)
            .map(|o| o.state.as_str())
            .collect();
        assert_eq!(
            states,
            vec![
                "body",
                "tie_under_apart",
                "tie_low",
                "pocket_protector",
                "blood_tie",
                "suit",
            ]
        );
    }

    #[test]
    fn client_image_inherits_loc_static_and_animated_alpha_respecting_reset_alpha() {
        let loc_app = App {
            i: Some("human.dmi".into()),
            s: Some("human".into()),
            a: Some(20.0),
            an: Some(vec![crate::protocol::AnimTrack {
                s: 100.0,
                l: Some(1),
                st: vec![crate::protocol::AnimStep {
                    t: 15.0,
                    e: 0,
                    f: None,
                    v: vec![serde_json::json!(["a", 255.0, 20.0])],
                }],
                parallel: None,
                mode: None,
            }]),
            ..Default::default()
        };
        let sechud_row = AtomRow {
            id: 201,
            x: 5,
            y: 5,
            rank: 2,
            name: Arc::from(""),
            app: Arc::new(App {
                i: Some("hud.dmi".into()),
                s: Some("hudsec".into()),
                f: Some(RESET_COLOR | 16 | KEEP_APART),
                mt: Some("SEC".into()),
                ..Default::default()
            }),
            glide: None,
            loc: Some(100),
            anchor_x: Some(0.0),
            anchor_y: Some(0.0),
            loc_mouse: Some(1),
            loc_plane: Some(0),
        };
        let reset_row = AtomRow {
            id: 202,
            app: Arc::new(App {
                i: Some("hud.dmi".into()),
                s: Some("hudreset".into()),
                f: Some(RESET_COLOR | RESET_ALPHA | 16 | KEEP_APART),
                ..Default::default()
            }),
            ..sechud_row.clone()
        };
        let anim = AnimationState::new();

        let flatten_at = |row: &AtomRow, wt: f64| -> (f32, Option<f32>) {
            let ctx = FlattenAnimCtx {
                world_time: wt,
                now_sec: wt / 10.0,
                anim: &anim,
            };
            let inherited = sample_loc_effective_alpha(&loc_app, 100, Some(ctx));
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut seq = 1u64;
            flatten_atom_with_side_map_glide_alpha(
                row,
                &mut ops,
                &mut mt,
                &mut seq,
                None,
                Some(ctx),
                false,
                0.0,
                inherited,
            );
            (ops[0].alpha, mt.first().map(|m| m.alpha))
        };

        // Start of stealth animation (t=100): opaque.
        let (a0, mt0) = flatten_at(&sechud_row, 100.0);
        assert!((a0 - 1.0).abs() < 1e-5);
        assert!((mt0.unwrap() - 1.0).abs() < 1e-5);

        // Midpoint of 1.5s fade (t=107.5): ~137.5 / 255.
        let (a_mid, mt_mid) = flatten_at(&sechud_row, 107.5);
        let expected_mid = (255.0 + 20.0) * 0.5 / 255.0;
        assert!((a_mid - expected_mid).abs() < 1e-4);
        assert!((mt_mid.unwrap() - expected_mid).abs() < 1e-4);

        // Settled after animation ends (t=116.0): holds 20/255.
        let (a_end, mt_end) = flatten_at(&sechud_row, 116.0);
        assert!((a_end - 20.0 / 255.0).abs() < 1e-5);
        assert!((mt_end.unwrap() - 20.0 / 255.0).abs() < 1e-5);

        // Image with RESET_ALPHA ignores loc alpha at every point.
        assert!((flatten_at(&reset_row, 107.5).0 - 1.0).abs() < 1e-5);
        assert!((flatten_at(&reset_row, 116.0).0 - 1.0).abs() < 1e-5);
    }
}
