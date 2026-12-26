use crate::protocol::{
    App, AppearanceFilter, AtomRow, DecodedView, FlickMsg, ThresholdValue, WireColor,
    WireColorEntry,
};
use crate::render::SHADERS_WGSL;
use crate::render::atlas::{
    AtlasRegion, GpuMegaAtlas, MEGA_ATLAS_SIZE, max_atlas_layers_for_tier_and_vram,
};
use crate::render::compute_particles::{GpuParticleSystem, ParticleEmitterDesc};
use crate::render::filters::{
    build_alpha_mask_uniform, build_blur_uniform, build_color_filter_uniform,
    build_directional_blur_uniform, build_displace_uniform, build_drop_shadow_uniform,
    build_layer_filter_uniform, build_outline_uniform, build_rays_uniform, build_ripple_uniform,
    build_transformed_relay_uniform_aa, build_wave_uniform, compute_gaussian_kernel,
    filter_origin_shift, parse_bloom_threshold, sprite_source_filter_shift,
    sprite_source_layer_shift,
};
use crate::render::maptext::{
    DEFAULT_MAPTEXT_CACHE_BYTES, DEFAULT_MAPTEXT_GLYPH_ATLAS_SIZE, LOW_VRAM_MAPTEXT_CACHE_BYTES,
    LOW_VRAM_MAPTEXT_GLYPH_ATLAS_SIZE, MaptextEngine,
};
use crate::render::pipeline::{
    ColorFilterUniformRaw, ColorMatrixGpu, GpuMemoryTier, PostUniformRaw, SpriteInstanceCompact,
    ViewportUniformRaw, pack_rgba8_unorm,
};
use crate::render::radiance_cascades::{
    OccluderRect2D, PointLight2D, RadianceCascadesPass, build_radiance_scene_grid,
    is_volumetric_beam_cone,
};
use crate::render::render_graph::{
    CompiledRenderGraph, PassKind, PlaneSpec, RenderGraphBuilder, TextureFormatDesc,
    TransientTexturePool,
};
use crate::render::sprite_particles::{
    EmittedParticleQuad, FALLBACK_PARTICLE_DOT_KEY, SpriteParticleManager,
    generate_fallback_particle_dot_rgba,
};
use crate::scene::animate_state::sample_core_tracks_for_app;
use crate::scene::camera::{SEE_TURFS, is_full_xray};
use crate::scene::dmi::{
    DmiTimelineTracker, MOVEMENT_STATE_PREFIX, dir_to_slot, lookup_state,
    select_frame_index_with_loop,
};
use crate::scene::layer::{SideMapOverlapKey, resolve_side_map_overlaps};
use crate::scene::{
    Affine2D, AnimationState, AssetManager, CameraFollow, ColorMatrix, DpiScale, DrawOp,
    FlattenAnimCtx, FogGrid, MaptextOp, PLANE_MASTER, PhysicalVec2, PlateMasterInfo, PlateRelayOp,
    RESET_ALPHA, SIDE_MAP, SubmapBatch, ViewportConfig, ZoomMode, app_has_any_tracks,
    app_has_root_alpha_tracks, build_fog_grid, compare_depth, compare_draw_ops,
    compute_stage_present_rect, extract_submap_batches_from_view, flatten_atom_with_side_map,
    flatten_atom_with_side_map_glide, flatten_atom_with_side_map_glide_alpha, infer_side_map,
    is_game_color_plate, is_secondary_map_screen_loc, order_grouped_ops, parse_color,
    parse_screen_positions, sample_app_at, sample_filter_at, sample_loc_effective_alpha,
    sampled_color_to_wire, select_active_game_color_plate, side_map_offset_row, side_map_step_row,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use std::time::Instant;
use wgpu::util::DeviceExt;

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const INITIAL_INSTANCE_CAPACITY: usize = 4096;
const INITIAL_CM_CAPACITY: usize = 256;
const UNIFORM_SLOT_STRIDE: u64 = 256;
const INITIAL_POST_SLOTS: usize = 2048;
/// Maximum uncommitted render/compute passes per `CommandEncoder` on Metal before chunked
/// submission. `wgpu-hal`'s Metal backend caps queues at 2,048 active `MTLCommandBuffer`s and
/// consumes 2 per pass via `close_and_swap`; 256 passes (~512 command buffers) keeps ample
/// headroom for multi-pass filters and Radiance Cascades.
const MAX_PASSES_PER_SUBMIT: usize = 256;
const INITIAL_PLANE_COLOR_SLOTS: usize = 1024;

#[inline]
pub(super) fn default_passes_per_submit_for_backend(backend: &str) -> usize {
    if backend == "Metal" {
        MAX_PASSES_PER_SUBMIT
    } else {
        usize::MAX
    }
}

#[inline]
pub(super) fn default_passes_per_submit_for_platform() -> usize {
    if cfg!(target_os = "macos") {
        MAX_PASSES_PER_SUBMIT
    } else {
        usize::MAX
    }
}

/// Compute the `(slot_start..slot_end)` slice of a uniform ring buffer that must be uploaded via
/// `queue.write_buffer` given the cursor already flushed to the current GPU buffer (`flushed`),
/// the total staged cursor (`staged_slots`), and the current GPU buffer slot capacity (`capacity`).
///
/// Returns `None` if no new slots were staged since `flushed`. When `staged_slots` has exceeded
/// the hard ceiling `capacity`, `stage_*_slot` overwrites only the single clamped tail slot
/// `capacity - 1`; if `flushed` already reached `capacity`, this uploads strictly that tail slot.
#[inline]
fn uniform_flush_slot_range(
    flushed: usize,
    staged_slots: usize,
    capacity: usize,
) -> Option<Range<usize>> {
    if capacity == 0 || staged_slots <= flushed {
        return None;
    }
    let end = staged_slots.min(capacity);
    let start = flushed.min(capacity - 1);
    (end > start).then_some(start..end)
}
const MAX_UNIFORM_RING_SLOTS: usize = 65_536;
/// Direct-copy / alpha-scale mode in `fs_composite` (`i32(-2.0 + 0.5) == -1 < 0`).
const COMPOSITE_MODE_DIRECT_COPY: f32 = -2.0;
/// Bit flag packed into `blend_bucket` to force crisp nearest-neighbor Mega-Atlas sampling
/// (used for pixelated BYOND maptext fonts so they remain razor-sharp even when AA is ON).
const BLEND_BUCKET_FORCE_NEAREST: u8 = 0x80;

/// Maximum offscreen `output_target` / `plane_targets` dimension on discrete GPUs.
pub const DISCRETE_GPU_MAX_OUTPUT_DIM: u32 = 4096;
/// Maximum offscreen `output_target` / `plane_targets` dimension on integrated/software GPUs
/// (`1920px` is still 3–4× supersampled for 480–608px SS13 views while cutting 2.5K/3K/4K
/// HiDPI multi-plane VRAM by 2–4× on 8 GB shared-memory laptops).
pub const IGPU_MAX_OUTPUT_DIM: u32 = 1920;
/// Maximum nested `KEEP_TOGETHER` group scratch depth on integrated/software GPUs
/// (`(4+1)*5 = 25` max scratch slots instead of `45`).
pub const IGPU_MAX_GROUP_DEPTH: usize = 4;
const DISCRETE_GPU_MAX_GROUP_DEPTH: usize = 8;
/// Consecutive frames of excess `plane_targets` before trimming idle slots back to live demand.
const PLANE_TARGET_SHRINK_FRAMES: u32 = 60;
/// Soft cap on full-res offscreen `plane_targets` slots on `Low` VRAM / integrated GPUs.
/// Optional `*` sprite targets and extra nested-group recursion depth (`> 2`) stay within this cap;
/// core `render_target` planes are never dropped until [`MAX_PLANE_TARGETS_HARD_CEILING`].
pub const MAX_PLANE_TARGETS_LOW: usize = 24;
/// Soft cap on full-res offscreen `plane_targets` slots on `Standard` VRAM GPUs.
pub const MAX_PLANE_TARGETS_STANDARD: usize = 28;
/// Soft cap on full-res offscreen `plane_targets` slots on `High` VRAM GPUs (6 GB+).
pub const MAX_PLANE_TARGETS_HIGH: usize = 36;
/// Strict upper safety ceiling on full-res offscreen `plane_targets` slots across all tiers.
/// Guarantees core multi-Z TGstation/SS13 `render_target` plane graphs never silently drop planes
/// while preventing runaway offscreen texture allocation.
pub const MAX_PLANE_TARGETS_HARD_CEILING: usize = 48;
/// Maximum resident BYOND filter `icon=` textures before LRU replacement.
pub const MAX_FILTER_ICON_TEXTURES: usize = 128;
/// Hard caps on sampler-bearing `wgpu::BindGroup` caches (sum = 384 << DX12's 2,048-sampler heap limit).
pub const MAX_CACHED_POST_BGS: usize = 128;
pub const MAX_CACHED_POST_LINEAR_BGS: usize = 128;
pub const MAX_CACHED_PLANE_COLOR_BGS: usize = 64;
pub const MAX_CACHED_COLOR_FILTER_BGS: usize = 64;
/// Upper bounds on long-session ghost-mode sheet/cell metadata tables.
pub const MAX_RESOLVED_SHEETS: usize = 4096;
pub const MAX_SLICED_CELL_CACHE: usize = 4096;
/// Maximum full-res circular dilation radius for `fs_drop_shadow` (matches WGSL `mode == 0` clamp).
pub const FULL_RES_MAX_DROP_SHADOW_DILATE_R: u32 = 6;
/// Minimum scissored pixel area (512×512) at which dilated `drop_shadow` routes through `filter_half_targets`.
const HALF_RES_DILATE_SCISSOR_AREA_THRESHOLD: u64 = 262_144;

/// Soft cap on offscreen `plane_targets` slots for the active [`GpuMemoryTier`].
#[inline]
pub fn max_plane_targets_for_tier(tier: GpuMemoryTier) -> usize {
    match tier {
        GpuMemoryTier::High => MAX_PLANE_TARGETS_HIGH,
        GpuMemoryTier::Standard => MAX_PLANE_TARGETS_STANDARD,
        GpuMemoryTier::Low => MAX_PLANE_TARGETS_LOW,
    }
}

/// Decide whether a `drop_shadow` filter should run on compact `filter_half_targets`
/// (cutting texel fetches by 16×–64× and preventing Windows GPU TDR on dilated full-plane shadows).
#[inline]
pub fn should_use_half_res_drop_shadow(
    scissor: Option<[u32; 4]>,
    out_w: u32,
    out_h: u32,
    size: f32,
    dilate_r: u32,
) -> bool {
    match scissor {
        None => dilate_r > 0 || size >= 2.0,
        Some([_, _, sw, sh]) => {
            dilate_r > 0
                && u64::from(sw).saturating_mul(u64::from(sh))
                    >= HALF_RES_DILATE_SCISSOR_AREA_THRESHOLD
                && (out_w >= 512 || out_h >= 512)
        }
    }
}

/// Compute safe slot budget for multi-plane `plane_targets`:
/// - Core `referenced_targets` planes ALWAYS receive a slot up to
///   `MAX_PLANE_TARGETS_HARD_CEILING - min_scratch`, never silently dropped by tier soft caps.
/// - Optional `*` sprite targets and extra nested-group recursion depth (`> 2`) stay bounded
///   by the tier soft cap (`max_slots`), while preserving up to `depth_cap >= 2` whenever
///   `wanted_depth >= 2` and room remains under [`MAX_PLANE_TARGETS_HARD_CEILING`] (so nested
///   per-part filters like dwarf/monkey height `displace` inside `KEEP_TOGETHER` mobs never drop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaneSlotBudget {
    /// Tier soft cap (`24` Low, `28` Standard, `36` High) constraining optional sprite targets
    /// and extra group recursion depth beyond `reserved_depth` (`<= 2`).
    pub max_slots: usize,
    /// Strict upper safety ceiling (`MAX_PLANE_TARGETS_HARD_CEILING`) bounding total allocation.
    pub hard_ceiling: usize,
    /// Exclusive upper bound on slot indices for core plane `render_target` producers
    /// (`start_slot..max_plane_slot_end`), sized against `hard_ceiling - min_scratch`.
    pub max_plane_slot_end: usize,
    /// Exclusive upper bound on slot indices for optional `*` sprite targets
    /// (`start_slot..max_sprite_slot_end`), constrained by the tier soft cap without starving
    /// nested groups up to `reserved_depth`.
    pub max_sprite_slot_end: usize,
    pub raw_light_extra: usize,
    /// Guaranteed nested-group recursion depth (`0..=2`) reserved before allocating optional
    /// sprite targets or applying the tier soft cap.
    pub reserved_depth: usize,
}

impl PlaneSlotBudget {
    pub fn for_tier(tier: GpuMemoryTier, has_raw_light_slot: bool, wanted_depth: usize) -> Self {
        let hard_ceiling = MAX_PLANE_TARGETS_HARD_CEILING;
        let max_slots = max_plane_targets_for_tier(tier).clamp(6, hard_ceiling);
        let raw_light_extra = usize::from(has_raw_light_slot);
        // Minimum mandatory scratch slots: 2 filter scratch (`s2`, `s3`) + 3 depth-0 slots + optional raw_light.
        let min_scratch = 2 + 3 + raw_light_extra;
        // Reserve room for up to depth 2 (`+reserved_depth * 3` slots) before handing slots to
        // optional `*` sprite targets so depth-2 filters inside `KEEP_TOGETHER` mobs stay intact.
        let reserved_depth = wanted_depth.min(2);
        let pref_scratch = min_scratch + reserved_depth * 3;
        let max_plane_slot_end = hard_ceiling.saturating_sub(min_scratch).max(1);
        let max_sprite_slot_end = max_slots.saturating_sub(pref_scratch).max(1);
        Self {
            max_slots,
            hard_ceiling,
            max_plane_slot_end,
            max_sprite_slot_end,
            raw_light_extra,
            reserved_depth,
        }
    }

    /// Finalize `(depth_cap, total_slots)` given the chosen `scratch_base` (`next_slot`).
    ///
    /// Guarantees `scratch_base + 2 + (depth_cap + 1) * 3 + raw_light_extra <= total_slots <= hard_ceiling`
    /// whenever `scratch_base <= max_plane_slot_end`, and preserves up to `depth_cap >= 2`
    /// (`wanted_depth.min(2)`) whenever those scratch slots fit inside `hard_ceiling`.
    pub fn finalize(&self, scratch_base: usize, max_depth: usize, max_group_depth: usize) -> (usize, usize) {
        let base_fixed = scratch_base + 2 + self.raw_light_extra;
        let remaining_soft = self.max_slots.saturating_sub(base_fixed);
        let soft_fitting_depth = (remaining_soft / 3).saturating_sub(1);
        let remaining_hard = self.hard_ceiling.saturating_sub(base_fixed);
        let hard_fitting_depth = (remaining_hard / 3).saturating_sub(1);
        let wanted_depth = max_depth.min(max_group_depth);
        let min_group_depth = wanted_depth.min(2).min(hard_fitting_depth);
        let depth_cap = wanted_depth
            .min(soft_fitting_depth.max(min_group_depth))
            .min(hard_fitting_depth);
        let total_slots = (base_fixed + (depth_cap + 1) * 3)
            .min(self.hard_ceiling)
            .max(6);
        (depth_cap, total_slots)
    }
}

/// Frame-stamped bounded cache for GPU `BindGroup`s.
///
/// Evicts stale (`last_used_frame < current_frame_id`) entries on overflow so DX12's hard
/// 2,048-sampler heap can NEVER be exhausted, while guaranteeing entries created in the active
/// frame (e.g. for deferred `pending_composites` or `prepared_relays`) are never evicted mid-frame.
pub(super) struct BoundedFrameCache<K: Eq + std::hash::Hash, V> {
    entries: HashMap<K, (V, u64)>,
    max_entries: usize,
}

impl<K: Eq + std::hash::Hash, V> BoundedFrameCache<K, V> {
    pub(super) fn new(max_entries: usize) -> Self {
        let cap = max_entries.max(1);
        Self {
            entries: HashMap::with_capacity(cap.min(64)),
            max_entries: cap,
        }
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    #[inline]
    pub(super) fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&K, &mut V) -> bool,
    {
        self.entries.retain(|k, (v, _)| f(k, v));
    }

    /// Refresh an existing entry's frame stamp and return `true` on cache hit.
    #[inline]
    pub(super) fn touch(&mut self, key: &K, frame_id: u64) -> bool {
        if let Some((_, stamp)) = self.entries.get_mut(key) {
            *stamp = frame_id;
            true
        } else {
            false
        }
    }

    /// Insert a new entry, evicting stale entries from prior frames when at capacity.
    pub(super) fn insert(&mut self, key: K, value: V, frame_id: u64) {
        if self.entries.len() >= self.max_entries && !self.entries.contains_key(&key) {
            // Retain only entries touched during the active frame; if everything was stale,
            // this reclaims all stale slots cleanly in one pass without invalidating active-frame BGs.
            self.entries.retain(|_, (_, stamp)| *stamp == frame_id);
        }
        self.entries.insert(key, (value, frame_id));
    }

    /// Trim cache at frame start (when zero in-frame passes hold key references) if a spike
    /// frame temporarily exceeded `max_entries`.
    pub(super) fn prune_at_frame_start(&mut self) {
        if self.entries.len() > self.max_entries {
            self.entries.clear();
        }
    }
}

impl<K: Eq + std::hash::Hash, V> std::ops::Index<&K> for BoundedFrameCache<K, V> {
    type Output = V;

    #[inline]
    fn index(&self, key: &K) -> &Self::Output {
        &self.entries[key].0
    }
}

struct FilterIconEntry {
    key: String,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    last_used_frame: u64,
}

/// Physical pixel sub-rectangle of `#stage` inside the host window swapchain
/// (`x, y` from top-left in physical pixels; `width, height` in physical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageViewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

pub use super::settings::*;

/// Optional extra scene descriptors injected by synthetic benchmarks, overlays, or custom worlds.
#[derive(Debug, Clone, Default)]
pub struct SceneExtras {
    pub dt: f32,
    pub extra_planes: Vec<PlaneSpec>,
    pub extra_emitters: Vec<ParticleEmitterDesc>,
    pub extra_lights: Vec<PointLight2D>,
    pub extra_occluders: Vec<OccluderRect2D>,
    pub extra_overlay_ops: Vec<DrawOp>,
}

struct OffscreenTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

struct OutputTarget {
    texture: wgpu::Texture,
    /// Linear-byte `Rgba8Unorm` view for sRGB-space 2D BYOND compositing & PNG readback.
    view: wgpu::TextureView,
    /// `Rgba8UnormSrgb` view registered into `egui_wgpu::Renderer` (hardware sRGB->linear
    /// decode on sample prevents double-gamma washed-out lighting on `Bgra8UnormSrgb` swapchains).
    egui_view: wgpu::TextureView,
    egui_view_format: wgpu::TextureFormat,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone)]
struct PlaneMasterInfo {
    plane_id: i32,
    alpha: f32,
    blend_mode: u8,
    color: Option<ColorMatrix>,
    transform: Option<Affine2D>,
    render_target: Option<String>,
    filters: Vec<AppearanceFilter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BgTexKey {
    PlaneTarget(usize),
    Transient(usize),
    FilterIcon(usize),
    FilterHalf(usize),
    Output,
    OutputSrgb,
    Fog,
    FogVis,
}

enum PlaneDrawItem {
    Sprites {
        blend_bucket: u8,
        range: Range<u32>,
    },
    Relay {
        source_target: String,
        blend: u8,
        alpha: f32,
        composed_cm: Option<ColorRun>,
        offset_xy: [f32; 2],
        pivot: [f32; 2],
        transform: Option<Affine2D>,
        is_fullscreen: bool,
    },
    Group(Box<PlaneGroupItem>),
}

struct PlaneGroupItem {
    alpha: f32,
    blend: u8,
    composed_cm: Option<ColorRun>,
    transform: Option<Affine2D>,
    pivot: [f32; 2],
    filters: Vec<AppearanceFilter>,
    target: Option<String>,
    origin_xy: [f32; 2],
    items: Vec<PlaneDrawItem>,
}

#[derive(Clone)]
struct ParticleAnchorEntry {
    atom_id: u64,
    tx: i32,
    ty: i32,
    abs: Option<[f32; 2]>,
    /// True for `PLANE_MASTER`-hosted carriers (e.g. weather plates anchored at `CENTER,CENTER`)
    /// whose particles should counter-shift opposite world camera movement instead of following
    /// the player's viewport.
    world_camera_locked: bool,
    px: f32,
    py: f32,
    plane: i32,
    layer: f32,
    sub: f64,
    side_y: Option<f32>,
    side_row: Option<i32>,
    seq: u64,
    group: Option<u64>,
    transform: Option<Affine2D>,
    blend: u8,
    alpha: f32,
    spec: Arc<Value>,
}

struct ReadyMaptextQuad {
    plane: i32,
    group: Option<u64>,
    sort_key: OpSortKey,
    pos_size: [f32; 4],
    uv_rect: [f32; 4],
    atlas_layer: u32,
    atlas_gen: u64,
    affine_abcd: [f32; 4],
    tint_rgba: u32,
    color_matrix: Option<ColorRun>,
    alpha_bits: u32,
    pixelated: bool,
}

struct ReadyParticleQuad {
    plane: i32,
    group: Option<u64>,
    sort_key: OpSortKey,
    pos_size: [f32; 4],
    uv_rect: [f32; 4],
    atlas_layer: u32,
    atlas_gen: u64,
    affine_abcd: [f32; 4],
    clip_rect: [f32; 4],
    tint_rgba: u32,
    alpha_bits: u32,
    blend_bucket: u8,
}

#[derive(Debug, Clone, Copy)]
struct OpSortKey {
    plane: i32,
    layer: f32,
    stack_seq: u64,
    sub: f64,
    screen: bool,
    side_y: Option<f32>,
    side_row: Option<i32>,
    seq: u64,
}

impl OpSortKey {
    #[inline]
    fn from_op(op: &DrawOp) -> Self {
        Self {
            plane: op.plane,
            layer: op.layer,
            stack_seq: op.stack_seq,
            sub: op.sub,
            screen: op.screen,
            side_y: op.side_y,
            side_row: op.side_row,
            seq: op.seq,
        }
    }

    #[inline]
    fn from_static_op(op: &StaticOpEntry) -> Self {
        Self {
            plane: op.plane,
            layer: op.layer,
            stack_seq: op.stack_seq,
            sub: op.sub,
            screen: op.screen,
            side_y: op.side_y,
            side_row: op.side_row,
            seq: op.seq,
        }
    }

    #[inline]
    fn cmp_depth(&self, other: &Self) -> Ordering {
        compare_depth(
            self.plane,
            self.layer,
            self.stack_seq,
            self.sub,
            self.screen,
            self.side_y,
            self.side_row,
            self.seq,
            other.plane,
            other.layer,
            other.stack_seq,
            other.sub,
            other.screen,
            other.side_y,
            other.side_row,
            other.seq,
            false,
        )
    }
}

#[derive(Clone)]
struct PreparedDmiAnim {
    sheet_w: f32,
    sheet_h: f32,
    icon_w: u32,
    icon_h: u32,
    cols: usize,
    first_frame: usize,
    dirs: u8,
    dir_slot: usize,
    frames: usize,
    rewind: bool,
    loop_count: i32,
    delays: Vec<f32>,
    total_delay: f64,
    region: AtlasRegion,
}

impl PreparedDmiAnim {
    #[inline]
    fn frame_index(&self, time_ds: f64, elapsed_ds: Option<f64>) -> usize {
        if self.frames <= 1 || self.total_delay <= 0.0 {
            return 0;
        }
        let n = self.frames;
        let seq_len = if self.rewind && n > 2 { 2 * n - 2 } else { n };
        let mut rem = if self.loop_count > 0 {
            let t = elapsed_ds.unwrap_or(time_ds).max(0.0);
            let max_total = self.total_delay * f64::from(self.loop_count);
            if t >= max_total {
                return if self.rewind { 0 } else { n - 1 };
            }
            t % self.total_delay
        } else {
            time_ds.rem_euclid(self.total_delay)
        };
        for i in 0..seq_len {
            let frame_i = if i < n { i } else { 2 * n - 2 - i };
            let d = f64::from(self.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
            if rem < d {
                return frame_i;
            }
            rem -= d;
        }
        if self.rewind { 0 } else { n - 1 }
    }

    #[inline]
    fn uv_at(&self, time_ds: f64, elapsed_ds: Option<f64>) -> [f32; 4] {
        let f = self.frame_index(time_ds, elapsed_ds);
        let slot = self.first_frame + f * usize::from(self.dirs.max(1)) + self.dir_slot;
        let col = (slot % self.cols) as u32;
        let row = (slot / self.cols) as u32;
        let x0 = (col * self.icon_w) as f32;
        let y0 = (row * self.icon_h) as f32;
        let local = [
            x0 / self.sheet_w,
            y0 / self.sheet_h,
            (x0 + self.icon_w as f32) / self.sheet_w,
            (y0 + self.icon_h as f32) / self.sheet_h,
        ];
        self.region.sub_uv(local)
    }
}

enum PreparedStaticKind {
    GroupAnchor {
        cached_op_idx: usize,
        gid: u64,
        parent_group: Option<u64>,
        id: u64,
        tx: i32,
        ty: i32,
        px: f32,
        py: f32,
        abs: Option<[f32; 2]>,
        alpha: f32,
        blend: u8,
        composed_cm: Option<ColorRun>,
        transform: Option<Affine2D>,
        filters: Vec<AppearanceFilter>,
        target: Option<Arc<str>>,
        icon_size: Option<[f32; 2]>,
    },
    Sprite {
        cached_op_idx: usize,
        id: u64,
        icon: Arc<str>,
        state: Arc<str>,
        dir: u8,
        tx: i32,
        ty: i32,
        px: f32,
        py: f32,
        abs: Option<[f32; 2]>,
        affine_abcd: [f32; 4],
        affine_cf: [f32; 2],
        tint_rgba: u32,
        color_matrix: Option<ColorRun>,
        atlas_layer: u32,
        atlas_gen: u64,
        static_uv: [f32; 4],
        size: [f32; 2],
        alpha_bits: u32,
        blend_bucket: u8,
        group: Option<u64>,
        target: Option<Arc<str>>,
        dmi_anim: Option<Arc<PreparedDmiAnim>>,
        has_movement_state: bool,
        has_finite_loop: bool,
        oversized_sheet: bool,
    },
    Relay {
        id: u64,
        tx: i32,
        ty: i32,
        px: f32,
        py: f32,
        abs: Option<[f32; 2]>,
        source_target: Arc<str>,
        blend: u8,
        alpha: f32,
        composed_cm: Option<ColorRun>,
        transform: Option<Affine2D>,
        group: Option<u64>,
    },
    /// Static sprite awaiting streaming DMI sheet download (resolved in-place on `assets_rev`).
    PendingSprite {
        cached_op_idx: usize,
        group: Option<u64>,
    },
    /// Static sprite whose DMI sheet loaded without the requested `icon_state` (draws nothing).
    Empty {
        group: Option<u64>,
    },
}

/// Bounded `Arc<str>` interner for compositor-local icon paths, DMI states, and render target names.
/// Eliminates thousands of per-delta `String` heap allocations across `rebuild_view_partition`
/// and `rebuild_prepared_static`.
struct StrInterner {
    empty: Arc<str>,
    table: HashSet<Arc<str>>,
}

impl StrInterner {
    fn new() -> Self {
        Self {
            empty: Arc::from(""),
            table: HashSet::with_capacity(512),
        }
    }

    #[inline]
    fn intern(&mut self, s: &str) -> Arc<str> {
        if s.is_empty() {
            return Arc::clone(&self.empty);
        }
        if let Some(existing) = self.table.get(s) {
            return Arc::clone(existing);
        }
        if self.table.len() >= 8192 {
            self.table.clear();
        }
        let arc: Arc<str> = Arc::from(s);
        self.table.insert(Arc::clone(&arc));
        arc
    }

    #[inline]
    fn intern_opt(&mut self, s: Option<&str>) -> Option<Arc<str>> {
        s.map(|v| self.intern(v))
    }

    fn clear(&mut self) {
        self.table.clear();
    }
}

/// Pre-baked GPU cell metadata cached alongside a static op template so ~93% unchanged atoms
/// across adjacent 1-tile steps copy their `PreparedStaticKind::Sprite` in O(1) without
/// `icon_to_sheet`, `mega_atlas.get_region`, `lookup_state`, or `String` allocations.
#[derive(Clone)]
struct CachedBakedSprite {
    sheet_idx: usize,
    sheet_serial: u64,
    atlas_layer: u32,
    atlas_gen: u64,
    static_uv: [f32; 4],
    size: [f32; 2],
    dmi_anim: Option<Arc<PreparedDmiAnim>>,
    has_movement_state: bool,
    has_finite_loop: bool,
    oversized_sheet: bool,
    is_empty: bool,
}

/// Compositor-private flattened static op using interned `Arc<str>` strings, pre-parsed
/// color runs/tints, and an optional cached GPU sprite bake reused across `view_rev`s.
#[derive(Clone)]
struct StaticOpEntry {
    id: u64,
    icon: Arc<str>,
    state: Arc<str>,
    dir: u8,
    plane: i32,
    layer: f32,
    stack_seq: u64,
    sub: f64,
    seq: u64,
    tx: i32,
    ty: i32,
    px: f32,
    py: f32,
    side_y: Option<f32>,
    side_phys_y: Option<f32>,
    side_row: Option<i32>,
    alpha: f32,
    blend: u8,
    source: Option<Arc<str>>,
    target: Option<Arc<str>>,
    transform: Option<Affine2D>,
    abs: Option<[f32; 2]>,
    screen: bool,
    filters: Option<Arc<[AppearanceFilter]>>,
    group: Option<u64>,
    parent_group: Option<u64>,
    group_anchor: bool,
    sprite_tint_rgba: u32,
    sprite_cm: Option<ColorRun>,
    group_or_relay_cm: Option<ColorRun>,
    cached_bake: Option<CachedBakedSprite>,
    cache_slot: u32,
    cache_op_idx: u16,
}

impl StaticOpEntry {
    fn from_draw_op(op: DrawOp, interner: &mut StrInterner) -> Self {
        let (sprite_tint_rgba, sprite_cm, group_or_relay_cm) =
            if op.group_anchor || op.source.is_some() {
                (0xFFFF_FFFF, None, ColorRun::parse(&op.colors))
            } else {
                let (tint, cm) = prebake_sprite_color(&op.colors);
                (tint, cm, None)
            };
        let icon = interner.intern(&op.icon);
        let state = interner.intern(&op.state);
        let source = interner.intern_opt(op.source.as_deref());
        let target = interner.intern_opt(op.target.as_deref());
        let filters = op.filters.map(Arc::<[AppearanceFilter]>::from);
        Self {
            id: op.id,
            icon,
            state,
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
            side_phys_y: op.side_phys_y,
            side_row: op.side_row,
            alpha: op.alpha,
            blend: op.blend,
            source,
            target,
            transform: op.transform,
            abs: op.abs,
            screen: op.screen,
            filters,
            group: op.group,
            parent_group: op.parent_group,
            group_anchor: op.group_anchor,
            sprite_tint_rgba,
            sprite_cm,
            group_or_relay_cm,
            cached_bake: None,
            cache_slot: u32::MAX,
            cache_op_idx: 0,
        }
    }

    #[inline]
    fn overlap_key(&self) -> SideMapOverlapKey {
        SideMapOverlapKey {
            plane: self.plane,
            layer: self.layer,
            screen: self.screen,
            side_y: self.side_y,
            side_phys_y: self.side_phys_y,
            vis_x: (self.tx as f32) * 32.0 + self.px,
            vis_y: (self.ty as f32) * 32.0 + self.py,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StaticAtomCacheKey {
    id: u64,
    app_ptr: usize,
    x: i32,
    y: i32,
    rank: u8,
    loc: Option<u64>,
    anchor_x_bits: Option<u32>,
    anchor_y_bits: Option<u32>,
    glide_bits: Option<u32>,
    loc_mouse: Option<u8>,
    loc_plane: Option<i32>,
    inherited_alpha_bits: u32,
    side_map: bool,
}

impl StaticAtomCacheKey {
    #[inline]
    fn from_atom(atom: &AtomRow, side_map: bool, inherited_alpha: f32) -> Self {
        Self {
            id: atom.id,
            app_ptr: Arc::as_ptr(&atom.app) as usize,
            x: atom.x,
            y: atom.y,
            rank: atom.rank,
            loc: atom.loc,
            anchor_x_bits: atom.anchor_x.map(f32::to_bits),
            anchor_y_bits: atom.anchor_y.map(f32::to_bits),
            glide_bits: atom.glide.map(f32::to_bits),
            loc_mouse: atom.loc_mouse,
            loc_plane: atom.loc_plane,
            inherited_alpha_bits: inherited_alpha.to_bits(),
            side_map,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct StaticScreenCacheKey {
    id: u64,
    app_ptr: usize,
    screen_loc_ptr: usize,
    screen_loc_len: usize,
    cols: i32,
    rows: i32,
    is_carrier: bool,
    plane_id: i32,
}

impl StaticScreenCacheKey {
    #[inline]
    fn from_screen(
        scr: &crate::protocol::ScreenObjRow,
        cols: i32,
        rows: i32,
        is_carrier: bool,
        plane_id: i32,
    ) -> Self {
        Self {
            id: scr.id,
            app_ptr: Arc::as_ptr(&scr.app) as usize,
            screen_loc_ptr: scr.screen_loc.as_ptr() as usize,
            screen_loc_len: scr.screen_loc.len(),
            cols,
            rows,
            is_carrier,
            plane_id,
        }
    }
}

struct CachedStaticAtomEntry {
    /// Holds a strong reference to the source `Arc<App>` so its heap address cannot be
    /// freed and reused while this entry lives in `prev_entries`, guaranteeing `app_ptr`
    /// equality implies exact appearance identity.
    _pin_app: Arc<App>,
    _pin_screen_loc: Option<Arc<str>>,
    ops: Vec<StaticOpEntry>,
    maptext: Vec<MaptextOp>,
    particles: Vec<ParticleAnchorEntry>,
    seq_span: u64,
}

/// Double-buffered per-atom & per-screen static flattening + pre-bake cache.
///
/// Across adjacent 1-tile walk steps (~93% unchanged atoms, ~100% unchanged HUD screen objects),
/// unchanged entries move straight from `prev_entries` into `entries` with zero re-flattening,
/// zero `app_has_any_tracks` tree traversal, zero color parsing, zero String heap allocations,
/// and direct reuse of pre-baked GPU sprite cells! Departed edge tiles are dropped immediately
/// in `finish_view_rebuild()`.
struct StaticAtomCache {
    interner: StrInterner,
    entries: Vec<Option<CachedStaticAtomEntry>>,
    atom_map: HashMap<StaticAtomCacheKey, u32>,
    screen_map: HashMap<StaticScreenCacheKey, u32>,
    prev_entries: Vec<Option<CachedStaticAtomEntry>>,
    prev_atom_map: HashMap<StaticAtomCacheKey, u32>,
    prev_screen_map: HashMap<StaticScreenCacheKey, u32>,
    tmp_ops: Vec<DrawOp>,
    tmp_mt: Vec<MaptextOp>,
    tmp_pa: Vec<ParticleAnchorEntry>,
    atom_hits: u64,
    atom_misses: u64,
    screen_hits: u64,
    screen_misses: u64,
    bake_hits: u64,
    bake_misses: u64,
}

impl StaticAtomCache {
    fn new() -> Self {
        Self {
            interner: StrInterner::new(),
            entries: Vec::with_capacity(2048),
            atom_map: HashMap::with_capacity(2048),
            screen_map: HashMap::with_capacity(256),
            prev_entries: Vec::with_capacity(2048),
            prev_atom_map: HashMap::with_capacity(2048),
            prev_screen_map: HashMap::with_capacity(256),
            tmp_ops: Vec::with_capacity(16),
            tmp_mt: Vec::with_capacity(4),
            tmp_pa: Vec::with_capacity(4),
            atom_hits: 0,
            atom_misses: 0,
            screen_hits: 0,
            screen_misses: 0,
            bake_hits: 0,
            bake_misses: 0,
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.atom_map.clear();
        self.screen_map.clear();
        self.prev_entries.clear();
        self.prev_atom_map.clear();
        self.prev_screen_map.clear();
        self.interner.clear();
    }

    fn begin_view_rebuild(&mut self) {
        std::mem::swap(&mut self.entries, &mut self.prev_entries);
        std::mem::swap(&mut self.atom_map, &mut self.prev_atom_map);
        std::mem::swap(&mut self.screen_map, &mut self.prev_screen_map);
        self.entries.clear();
        self.atom_map.clear();
        self.screen_map.clear();
    }

    fn finish_view_rebuild(&mut self) {
        self.prev_entries.clear();
        self.prev_atom_map.clear();
        self.prev_screen_map.clear();
    }

    #[inline]
    fn emit_entry(
        entry: &CachedStaticAtomEntry,
        cache_slot: u32,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> bool {
        let base_seq = *seq;
        for (op_idx, tmpl) in entry.ops.iter().enumerate() {
            let mut op = tmpl.clone();
            op.seq += base_seq;
            op.stack_seq += base_seq;
            op.group = op.group.map(|g| g + base_seq);
            op.parent_group = op.parent_group.map(|g| g + base_seq);
            op.cache_slot = cache_slot;
            op.cache_op_idx = op_idx.min(usize::from(u16::MAX)) as u16;
            out_ops.push(op);
        }
        if !entry.maptext.is_empty() {
            for tmpl in &entry.maptext {
                let mut mt = tmpl.clone();
                mt.stack_seq += base_seq;
                mt.group = mt.group.map(|g| g + base_seq);
                mt.after_seq = mt.after_seq.map(|s| s + base_seq);
                mt.before_seq += base_seq;
                out_mt.push(mt);
            }
        }
        let had_pa = !entry.particles.is_empty();
        if had_pa {
            for tmpl in &entry.particles {
                let mut pa = tmpl.clone();
                pa.seq += base_seq;
                pa.group = pa.group.map(|g| g + base_seq);
                out_pa.push(pa);
            }
        }
        *seq += entry.seq_span;
        had_pa
    }

    /// Try to emit a cached static world atom directly from `prev_entries`.
    /// Returns `Some(had_particles)` on cache hit, or `None` on cache miss.
    fn try_reuse_atom(
        &mut self,
        key: StaticAtomCacheKey,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> Option<bool> {
        let &old_slot = self.prev_atom_map.get(&key)?;
        let entry = self.prev_entries.get_mut(old_slot as usize)?.take()?;
        let new_slot = self.entries.len() as u32;
        let had_pa = Self::emit_entry(&entry, new_slot, seq, out_ops, out_mt, out_pa);
        self.entries.push(Some(entry));
        self.atom_map.insert(key, new_slot);
        self.atom_hits = self.atom_hits.wrapping_add(1);
        Some(had_pa)
    }

    /// Flatten, cache, and emit a static world atom on cache miss.
    /// Returns `true` if any particle anchors were collected.
    #[allow(clippy::too_many_arguments)]
    fn flatten_and_cache_atom(
        &mut self,
        atom: &AtomRow,
        key: StaticAtomCacheKey,
        side_map: bool,
        inherited_alpha: f32,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> bool {
        self.tmp_ops.clear();
        self.tmp_mt.clear();
        self.tmp_pa.clear();
        let mut local_seq = 0u64;

        if let Some(p) = &atom.app.particles {
            collect_particle_anchors(atom, None, local_seq, p, side_map, &mut self.tmp_pa);
        } else {
            collect_nested_particle_anchors(atom, None, local_seq, side_map, &mut self.tmp_pa);
        }
        flatten_atom_with_side_map_glide_alpha(
            atom,
            &mut self.tmp_ops,
            &mut self.tmp_mt,
            &mut local_seq,
            None,
            None,
            side_map,
            0.0,
            inherited_alpha,
        );
        if let Some(gid) = self
            .tmp_ops
            .iter()
            .find(|o| o.group_anchor)
            .and_then(|o| o.group)
        {
            for pa in &mut self.tmp_pa {
                if pa.atom_id == atom.id && pa.group.is_none() {
                    pa.group = Some(gid);
                }
            }
        }

        let mut ops = Vec::with_capacity(self.tmp_ops.len());
        for op in self.tmp_ops.drain(..) {
            ops.push(StaticOpEntry::from_draw_op(op, &mut self.interner));
        }
        let entry = CachedStaticAtomEntry {
            _pin_app: Arc::clone(&atom.app),
            _pin_screen_loc: None,
            ops,
            maptext: std::mem::take(&mut self.tmp_mt),
            particles: std::mem::take(&mut self.tmp_pa),
            seq_span: local_seq,
        };
        let new_slot = self.entries.len() as u32;
        let had_pa = Self::emit_entry(&entry, new_slot, seq, out_ops, out_mt, out_pa);
        self.entries.push(Some(entry));
        self.atom_map.insert(key, new_slot);
        self.atom_misses = self.atom_misses.wrapping_add(1);
        had_pa
    }

    /// Try to emit a cached static HUD screen object or plane-master carrier directly from `prev_entries`.
    fn try_reuse_screen(
        &mut self,
        key: StaticScreenCacheKey,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> Option<bool> {
        let &old_slot = self.prev_screen_map.get(&key)?;
        let entry = self.prev_entries.get_mut(old_slot as usize)?.take()?;
        let new_slot = self.entries.len() as u32;
        let had_pa = Self::emit_entry(&entry, new_slot, seq, out_ops, out_mt, out_pa);
        self.entries.push(Some(entry));
        self.screen_map.insert(key, new_slot);
        self.screen_hits = self.screen_hits.wrapping_add(1);
        Some(had_pa)
    }

    /// Flatten, cache, and emit a static screen object (or plane-master carrier) across all parsed positions.
    #[allow(clippy::too_many_arguments)]
    fn flatten_and_cache_screen(
        &mut self,
        scr: &crate::protocol::ScreenObjRow,
        effective_app: &Arc<App>,
        positions: &[[f32; 2]],
        loc_plane: Option<i32>,
        world_camera_locked: bool,
        key: StaticScreenCacheKey,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> bool {
        self.tmp_ops.clear();
        self.tmp_mt.clear();
        self.tmp_pa.clear();
        let mut local_seq = 0u64;

        for &abs in positions {
            let fake_atom = AtomRow {
                id: scr.id,
                x: 0,
                y: 0,
                rank: 2,
                name: Arc::clone(&scr.name),
                app: Arc::clone(effective_app),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane,
            };
            let before_pa = self.tmp_pa.len();
            if let Some(p) = &effective_app.particles {
                collect_particle_anchors(
                    &fake_atom,
                    Some(abs),
                    local_seq,
                    p,
                    false,
                    &mut self.tmp_pa,
                );
            }
            collect_nested_particle_anchors(
                &fake_atom,
                Some(abs),
                local_seq,
                false,
                &mut self.tmp_pa,
            );
            if world_camera_locked && self.tmp_pa.len() > before_pa {
                for pa in &mut self.tmp_pa[before_pa..] {
                    pa.world_camera_locked = true;
                }
            }
            flatten_atom_with_side_map(
                &fake_atom,
                &mut self.tmp_ops,
                &mut self.tmp_mt,
                &mut local_seq,
                Some(abs),
                None,
                false,
            );
        }

        let mut ops = Vec::with_capacity(self.tmp_ops.len());
        for op in self.tmp_ops.drain(..) {
            ops.push(StaticOpEntry::from_draw_op(op, &mut self.interner));
        }
        let entry = CachedStaticAtomEntry {
            _pin_app: Arc::clone(&scr.app),
            _pin_screen_loc: Some(Arc::clone(&scr.screen_loc)),
            ops,
            maptext: std::mem::take(&mut self.tmp_mt),
            particles: std::mem::take(&mut self.tmp_pa),
            seq_span: local_seq,
        };
        let new_slot = self.entries.len() as u32;
        let had_pa = Self::emit_entry(&entry, new_slot, seq, out_ops, out_mt, out_pa);
        self.entries.push(Some(entry));
        self.screen_map.insert(key, new_slot);
        self.screen_misses = self.screen_misses.wrapping_add(1);
        had_pa
    }

    #[inline]
    fn store_bake(&mut self, cache_slot: u32, cache_op_idx: u16, baked: CachedBakedSprite) {
        if let Some(Some(entry)) = self.entries.get_mut(cache_slot as usize) {
            if let Some(op) = entry.ops.get_mut(cache_op_idx as usize) {
                op.cached_bake = Some(baked);
            }
        }
    }
}

struct PreparedStaticOp {
    plane: i32,
    sort_key: OpSortKey,
    overlap_key: SideMapOverlapKey,
    kind: PreparedStaticKind,
}

#[derive(Clone, Copy)]
struct StaticUnitSpan {
    start: usize,
    end: usize,
    sort_key: OpSortKey,
    overlap_key: SideMapOverlapKey,
}

#[derive(Clone, Copy)]
enum MergeUnitSource {
    Static(usize, usize),
    Dynamic(usize, usize),
}

#[derive(Clone, Copy)]
struct MergedUnit {
    source: MergeUnitSource,
    sort_key: OpSortKey,
    overlap_key: SideMapOverlapKey,
}

#[derive(Clone)]
struct DynamicAtomEntry {
    atom: AtomRow,
    abs: Option<[f32; 2]>,
    base_seq: u64,
    /// Optional parent `loc` root appearance for `client.images` without `RESET_ALPHA`,
    /// sampled live every frame so HUD overlays fade in lockstep with `animate(loc, alpha = ...)`.
    loc_app: Option<Arc<App>>,
    /// `true` when this atom is in `dynamic_atoms` solely for live `SIDE_MAP` vertical glide sorting.
    glide_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GraphCacheKey {
    view_rev: u64,
    flick_rev: u64,
    width: u32,
    height: u32,
    has_particles: bool,
    gi_enabled: bool,
    has_fog: bool,
    extra_planes_len: usize,
    has_dynamic_atoms: bool,
    has_extra_overlays: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StaticFrameSig {
    view_rev: u64,
    assets_rev: u64,
    atlas_rev: u64,
    flick_rev: u64,
    maptext_rev: u64,
    view_pipeline: bool,
    output_size: (u32, u32),
    logical_bits: (u32, u32),
    cam_off_milli: (i64, i64),
    cam_bounds: (i32, i32, i32, i32),
    fog_of_war: bool,
    radiance_cascades: bool,
    gi_intensity_bits: u32,
    beams: (bool, u32),
    preset: u8,
    sharpening: u32,
    anti_aliasing: AntiAliasing,
    lighting_fx: (bool, Bloom, Tonemap, bool),
    dpi_bits: u32,
    resolution_scale_bits: u32,
    reduce_plane_filters: bool,
}

#[derive(Default)]
struct MultiPlaneScratch {
    plate_masters: HashMap<i32, PlateMasterInfo>,
    relays: Vec<PlateRelayOp>,
    target_to_plane: HashMap<String, i32>,
    all_planes: BTreeSet<i32>,
    deps_of: HashMap<i32, Vec<i32>>,
    live: HashSet<i32>,
    bfs: VecDeque<i32>,
    referenced_targets: HashSet<i32>,
    evaluated: HashSet<i32>,
    raw_light: Option<usize>,
    world: Vec<i32>,
    hud: Vec<i32>,
    prod_pos: HashMap<i32, usize>,
    last_use: HashMap<i32, usize>,
    free_slots: Vec<usize>,
    live_slots: Vec<(usize, usize)>,
    in_deg: HashMap<i32, usize>,
    rev_adj: HashMap<i32, Vec<i32>>,
    rem_consumers: HashMap<i32, usize>,
    ready: Vec<i32>,
    order: Vec<i32>,
    placed: HashSet<i32>,
    target_slot_map: HashMap<i32, usize>,
    rendered_nonempty: HashMap<i32, usize>,
    named_target_slots: HashMap<String, usize>,
    named_target_origins: HashMap<String, [f32; 2]>,
    /// Logical pivot (center) of rendered **sprite** `render_target`s inside their offscreen slot.
    /// Plane-master render targets are absent from this map so filters distinguish full-viewport
    /// plane targets from sprite-local targets (such as `makeHologram()`'s `*HoloScanline`).
    named_target_pivots: HashMap<String, [f32; 2]>,
    sprite_target_names: BTreeSet<String>,
    referenced_source_names: HashSet<String>,
    /// Live `render_source` names referenced by plane/group filters (`alpha`, `displace`, `layer`).
    filter_referenced_source_names: HashSet<String>,
    sprite_target_slots: HashMap<String, usize>,
    rendered_sprite_targets: HashSet<String>,
    /// Top-level root units (single op or contiguous `KEEP_TOGETHER` / filtered group tree)
    /// inside `prepared_static_ops`, stored in baseline monotonic `OpSortKey::cmp_depth` order.
    prepared_static_units: Vec<StaticUnitSpan>,
    /// Precomputed `resolve_side_map_overlaps` permutation of `prepared_static_units` indices
    /// for the zero-allocation static-only `SIDE_MAP` path.
    prepared_static_unit_order: Vec<usize>,
    /// Reusable scratch buffers for unified static+dynamic `SIDE_MAP` overlap resolution.
    scratch_dyn_units: Vec<StaticUnitSpan>,
    scratch_merged_units: Vec<MergedUnit>,
    /// When `false` (default), skip unused `RenderGraphBuilder` compilation on multi-plane frames.
    render_graph_telemetry_enabled: bool,
    /// Reusable scratch buffer for sliced mega-DMI atlas keys (`"{icon}#cell:{slot}"`).
    cell_key_scratch: String,
    /// Fast `(sheet_idx, slot) -> (AtlasRegion, layer_gen)` side-table avoiding per-frame key formatting.
    sliced_cell_cache: HashMap<(usize, usize), (AtlasRegion, u64)>,
    /// Reusable per-emitter scratch quad vector for BYOND sprite particles.
    scratch_emitted_particles: Vec<EmittedParticleQuad>,
    /// Per-slot dirty scissor region for the current frame:
    /// - `None`: untouched this frame (requires `LoadOp::Clear`)
    /// - `Some(None)`: written unscissored / full-viewport dirty (requires `LoadOp::Clear`)
    /// - `Some(Some(rect))`: guaranteed transparent outside `rect` (can clear `rect` in-pass)
    slot_dirty_rect: Vec<Option<Option<[u32; 4]>>>,
    /// Batched visible plane composites targeting `scene_target_key` (`(src_slot, pipe_idx, uniform_off)`).
    pending_scene_composites: Vec<(usize, usize, u32)>,
    /// Reusable scratch maps/sets for zero-copy `inline_simple_sprite_targets`.
    inline_scratch: planes::InlineTargetScratch,
    /// Zero-copy identity relay aliases (`pid -> root_src_pid`) resolved before liveness coloring.
    identity_aliases: HashMap<i32, i32>,
    /// Cached multi-plane DAG topology + register-allocated slot plan across identical glide frames.
    dag_cache_key: Option<planes::PlaneDagCacheKey>,
    dag_cached_plan: Option<planes::CachedPlaneDagPlan>,
    /// Reusable sorted plane-ID scratch buffer for deterministic DAG cache signature hashing.
    dag_sig_planes: Vec<i32>,
    dag_cache_hits: u64,
    dag_cache_misses: u64,
}

/// Lightweight per-sheet entry cached by `WgpuCompositor`.
///
/// Drops the multi-MB `Arc<DecodedSpriteSheet>` RGBA8 pixel buffer from compositor state so
/// `AssetManager`'s 256 MiB LRU budget actually frees CPU RAM. Large or sparse multi-state
/// DMI sheets (`sliced = true`) upload only visible cells on demand via `ensure_uploaded_subrect`,
/// consulting `AssetManager` solely on a Mega-Atlas cache miss!
struct ResolvedSheet {
    serial: u64,
    width: u32,
    height: u32,
    meta: crate::scene::dmi::DmiMetadata,
    region: AtlasRegion,
    /// Mega-Atlas page generation when `region` was uploaded/verified (`0` for sliced sheets).
    region_gen: u64,
    sliced: bool,
    /// Precomputed flag indicating whether any `movement = 1` state (`"\0move\0*"`) exists in `meta`.
    has_movement_states: bool,
}

#[path = "planes.rs"]
mod planes;
#[path = "readback.rs"]
mod readback;
use readback::AsyncReadbackRing;

enum UngroupedExtra {
    Maptext(ReadyMaptextQuad),
    Particle(ReadyParticleQuad),
}
impl UngroupedExtra {
    fn sort_key(&self) -> OpSortKey {
        match self {
            Self::Maptext(m) => m.sort_key,
            Self::Particle(p) => p.sort_key,
        }
    }
}
struct OpenGroupFrame {
    gid: u64,
    plane: i32,
    star_shift: [f32; 2],
    group_translate: [f32; 2],
    group: PlaneGroupItem,
}

/// Native 3A `wgpu` 2D scene compositor featuring:
/// - Cached DAG Render Graph compiler with dead-pass culling & transient texture aliasing pool
/// - Shelf-packed `2048×2048×64` lazy-grown `Texture2DArray` Mega-Atlas + 1-Draw-Call storage-buffer batching
/// - Zero-allocation cached BindGroup & hardware-blended multi-plane SS13 `PLANE_MASTER` pipeline
/// - Pre-resolved static sprite table + incremental `animate()`/`flick()` dynamic flattening
/// - Static-frame GPU skip cache reusing `output_target` when scene/camera/animations are unchanged
/// - GPU Compute Shader particle simulation (`@compute @workgroup_size(64)`) + 1-draw-call render
/// - Optional real-time 2D Radiance Cascades Global Illumination
/// - Zero-CPU-readback offscreen presentation directly into `egui_wgpu::Renderer`.
pub struct WgpuCompositor {
    shader_module: wgpu::ShaderModule,
    // 1-Draw-Call Mega-Atlas instanced pipelines (0=Normal, 1=Add, 2=Subtract, 3=Multiply, 4=Inset)
    atlas_pipelines: [wgpu::RenderPipeline; 5],
    // Hardware-blended fullscreen plane composite pipelines (eliminates ping-pong & aux texture reads!)
    plane_composite_pipelines: [wgpu::RenderPipeline; 5],
    // Positioned / 2D-affine-transformed relay & `KEEP_TOGETHER` group composite pipelines (lazy!)
    transformed_relay_pipelines: [Option<wgpu::RenderPipeline>; 5],
    composite_pipeline: wgpu::RenderPipeline,
    alpha_mask_pipeline: wgpu::RenderPipeline,
    rays_pipeline: Option<wgpu::RenderPipeline>,
    fog_vis_pipeline: Option<wgpu::RenderPipeline>,
    fog_composite_pipeline: Option<wgpu::RenderPipeline>,
    plane_color_pipeline: wgpu::RenderPipeline,
    color_filter_pipeline: Option<wgpu::RenderPipeline>,
    blur_pipeline: Option<wgpu::RenderPipeline>,
    drop_shadow_pipeline: Option<wgpu::RenderPipeline>,
    outline_pipeline: Option<wgpu::RenderPipeline>,
    bloom_extract_pipeline: Option<wgpu::RenderPipeline>,
    bloom_composite_pipeline: Option<wgpu::RenderPipeline>,
    displace_pipeline: Option<wgpu::RenderPipeline>,
    wave_pipeline: Option<wgpu::RenderPipeline>,
    ripple_pipeline: Option<wgpu::RenderPipeline>,
    directional_blur_pipeline: Option<wgpu::RenderPipeline>,
    layer_filter_pipeline: Option<wgpu::RenderPipeline>,
    present_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,

    atlas_scene_bgl: wgpu::BindGroupLayout,
    atlas_tex_bgl: wgpu::BindGroupLayout,
    post_bgl: wgpu::BindGroupLayout,
    plane_color_bgl: wgpu::BindGroupLayout,
    color_filter_bgl: wgpu::BindGroupLayout,
    post_layout: wgpu::PipelineLayout,
    color_filter_layout: wgpu::PipelineLayout,

    viewport_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    instance_capacity: usize,
    color_matrix_buf: wgpu::Buffer,
    cm_capacity: usize,
    atlas_scene_bg: wgpu::BindGroup,

    post_buf: wgpu::Buffer,
    post_capacity: usize,
    present_post_buf: wgpu::Buffer,
    plane_color_buf: wgpu::Buffer,
    plane_color_capacity: usize,
    post_staging: Vec<u8>,
    plane_color_staging: Vec<u8>,
    frame_retired_buffers: Vec<wgpu::Buffer>,
    flushed_post_slots: usize,
    flushed_color_slots: usize,
    unsubmitted_passes: usize,
    submitted_passes: usize,
    passes_per_submit: usize,
    nearest_sampler: wgpu::Sampler,
    linear_sampler: wgpu::Sampler,

    // Persistent bounded BindGroup caches keyed by surface slot (0 create_bind_group calls per
    // steady frame; capped well below DX12's hard 2,048-slot shader-visible sampler heap!).
    cached_post_bgs: BoundedFrameCache<(BgTexKey, BgTexKey), wgpu::BindGroup>,
    cached_post_linear_bgs: BoundedFrameCache<(BgTexKey, BgTexKey), wgpu::BindGroup>,
    cached_present_bgs: [Option<wgpu::BindGroup>; 4],
    cached_plane_color_bgs: BoundedFrameCache<BgTexKey, wgpu::BindGroup>,
    cached_color_filter_bgs: BoundedFrameCache<BgTexKey, wgpu::BindGroup>,
    filter_icon_textures: Vec<FilterIconEntry>,
    filter_icon_map: HashMap<String, usize>,
    last_transient_sig: (u32, u32, usize),

    mega_atlas: GpuMegaAtlas,
    transient_pool: TransientTexturePool,
    plane_targets: Vec<OffscreenTarget>,
    plane_targets_shrink_countdown: u32,
    world_pipelines: HashMap<&'static str, wgpu::RenderPipeline>,
    filter_half_targets: Option<[OffscreenTarget; 2]>,
    particles: Option<GpuParticleSystem>,
    sprite_particles: SpriteParticleManager,
    fallback_particle_dot_uploaded: bool,
    maptext: MaptextEngine,
    dmi_timelines: DmiTimelineTracker,
    animate_dust: bool,
    reuse_static_gi: bool,
    rc_grid: crate::render::radiance_cascades::SceneGridScratch,
    radiance_cascades: Option<RadianceCascadesPass>,

    output_target: OutputTarget,
    supports_view_formats: bool,
    memory_tier: GpuMemoryTier,
    is_constrained_gpu: bool,
    max_output_dim: u32,
    max_group_depth: usize,
    stage_viewport: Option<StageViewport>,
    viewport_config: ViewportConfig,
    last_logical_size: [f32; 2],
    last_egui_filter: Option<wgpu::FilterMode>,
    fog_tex: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    fog_vis_target: Option<OffscreenTarget>,
    fog_vis_cache_key: Option<(u64, u32, u32, [u32; 2], [i32; 2], [i32; 2], u32)>,
    fog_uploaded_rev: u64,
    fog_data_rev: u64,
    frame_id: u64,

    // Runtime `animate()` & `flick()` state (smooth server clock + flick overrides)
    anim: AnimationState,

    // Reusable CPU staging buffers (zero per-frame heap reallocations!)
    scratch_instances: Vec<SpriteInstanceCompact>,
    scratch_instance_gens: Vec<u64>,
    scratch_cms: Vec<ColorMatrixGpu>,
    scratch_blend_runs: Vec<(u8, Range<u32>)>,
    scratch_hud_blend_runs: Vec<(u8, Range<u32>)>,
    scratch_plane_items: HashMap<i32, Vec<PlaneDrawItem>>,
    scratch_planes_seen: HashSet<i32>,
    scratch_plane_has_world: HashSet<i32>,
    scratch_plane_has_screen: HashSet<i32>,
    scratch_dynamic_ops: Vec<DrawOp>,
    scratch_dynamic_maptext: Vec<MaptextOp>,
    scratch_dynamic_keys: Vec<OpSortKey>,
    grouped_mt: HashMap<u64, Vec<ReadyMaptextQuad>>,
    grouped_pt: HashMap<u64, Vec<ReadyParticleQuad>>,
    ungrouped_extras: Vec<UngroupedExtra>,
    group_stack: Vec<OpenGroupFrame>,
    scratch_ready_maptext: Vec<ReadyMaptextQuad>,
    scratch_ready_particles: Vec<ReadyParticleQuad>,
    mp_scratch: MultiPlaneScratch,

    // Retained 20 Hz view cache split into static (pre-resolved!) and dynamic (animated/flicked) sets
    incoming_view_rev: u64,
    cached_view_rev: u64,
    cached_flick_rev: u64,
    cached_fog_setting: bool,
    cached_sight_flags: u32,
    cached_view_pipeline: bool,
    map_format: Option<i32>,
    cached_side_map: bool,
    cached_static_ops: Vec<StaticOpEntry>,
    static_atom_cache: StaticAtomCache,
    cached_static_maptext: Vec<MaptextOp>,
    cached_particle_anchors: Vec<ParticleAnchorEntry>,
    cached_dynamic_atoms: Vec<DynamicAtomEntry>,
    has_game_plate: bool,
    cached_base_plane_masters: HashMap<i32, Arc<PlaneMasterInfo>>,
    cached_anim_plane_masters: Vec<(i32, Arc<App>)>,
    cached_plane_masters: HashMap<i32, Arc<PlaneMasterInfo>>,
    cached_plane_specs: Vec<PlaneSpec>,
    cached_fog_grid: Option<FogGrid>,
    cached_has_view_particles: bool,
    cached_has_static_relays: bool,
    cached_has_static_groups_or_targets: bool,

    // Pre-resolved static sprite table & sheet cache (eliminates 3,915+ String HashMap lookups/frame!)
    prepared_static_dirty: bool,
    prepared_static_ops: Vec<PreparedStaticOp>,
    unresolved_static_indices: Vec<usize>,
    prepared_dmi_anim_indices: Vec<usize>,
    prepared_used_layers: Vec<u32>,
    last_frame_used_layers_mask: u64,
    resolved_sheets: Vec<ResolvedSheet>,
    next_sheet_serial: u64,
    free_sheet_slots: Vec<usize>,
    icon_to_sheet: HashMap<String, usize>,
    /// Pre-baked `(sheet_serial, state, dir)` cell cache so newly entering edge tiles sharing
    /// common states (`"floor"`, `"wall"`, etc.) skip `lookup_state` and `PreparedDmiAnim` builds.
    baked_cell_cache: HashMap<(u64, Arc<str>, u8), CachedBakedSprite>,
    // Reusable scratch vectors for zero-allocation `rebuild_prepared_static` passes.
    scratch_static_keys: Vec<OpSortKey>,
    scratch_op_sheets: Vec<usize>,
    scratch_checked_sheets: Vec<bool>,
    scratch_need_resolve_ops: Vec<usize>,
    last_assets_rev: u64,
    last_atlas_evictions: u64,

    // Per-view_rev cached flattened static departing-edge atoms (avoids 60-240 Hz re-flattening!)
    cached_departing_key: Option<(u64, u64, bool)>,
    cached_departing_assets_rev: u64,
    cached_static_departing_ops: Vec<DrawOp>,
    cached_static_departing_keys: Vec<OpSortKey>,
    cached_static_departing_maptext: Vec<MaptextOp>,
    cached_dynamic_departing_atoms: Vec<(AtomRow, u64, Option<Arc<App>>)>,

    // Compiled Render Graph cache & Static-Frame GPU Skip cache
    cached_graph_key: Option<GraphCacheKey>,
    cached_compiled_graph: Option<CompiledRenderGraph>,
    last_frame_sig: Option<StaticFrameSig>,
    last_dmi_frame_hash: u64,
    last_dynamic_anim_hash: Option<u64>,

    /// Lazily allocated persistent staging ring for non-blocking GPU->CPU readback (Linux GTK overlay).
    async_readback: Option<AsyncReadbackRing>,
    gtk_target: Option<(wgpu::Texture,wgpu::TextureView)>,

    /// Registered texture ID inside `egui_wgpu::Renderer` for zero-copy UI display.
    pub egui_texture_id: Option<egui::TextureId>,
    pub telemetry: RenderTelemetry,
}

fn needs_srgb_decode(format: wgpu::TextureFormat, supports_view_formats: bool) -> bool {
    format.is_srgb() && !supports_view_formats
}

#[path = "pipelines.rs"]
mod pipelines;

impl WgpuCompositor {
    /// Register custom BYOND `font_resource` TTF/OTF bytes for `maptext` rasterization.
    pub fn register_font_resource(&mut self, name: impl AsRef<str>, bytes: Vec<u8>) -> bool {
        let ok = self.maptext.register_font_resource(name, bytes);
        if ok {
            self.last_frame_sig = None;
        }
        ok
    }

    /// Register custom BYOND font bytes with explicit `@font-face` / skin aliases for `maptext`.
    pub fn register_font_with_aliases(
        &mut self,
        name: impl AsRef<str>,
        aliases: &[String],
        bytes: Vec<u8>,
    ) -> bool {
        let ok = self
            .maptext
            .register_font_with_aliases(name, aliases, bytes);
        if ok {
            self.last_frame_sig = None;
        }
        ok
    }

    /// Configure default `.maptext` CSS style from `.dmf` skin `map.text-style`.
    pub fn set_skin_maptext_style(&mut self, css: &str) {
        self.maptext.set_skin_maptext_style(css);
        self.last_frame_sig = None;
    }

    /// Configure the `#stage` physical sub-rectangle inside the host swapchain so splitting/resizing
    /// UI panels never forces swapchain recreation.
    pub fn set_stage_viewport(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.stage_viewport = Some(StageViewport {
            x,
            y,
            width,
            height,
        });
    }

    /// Clear any explicit `#stage` sub-rectangle (present fills the entire surface).
    pub fn clear_stage_viewport(&mut self) {
        self.stage_viewport = None;
    }

    /// Current `#stage` sub-rectangle, if configured.
    pub fn stage_viewport(&self) -> Option<StageViewport> {
        self.stage_viewport
    }

    /// Update BYOND `MAP` presentation scaling settings (`icon-size`, `zoom`, `zoom-mode`, `letterbox`).
    pub fn set_viewport_config(&mut self, cfg: ViewportConfig) {
        self.viewport_config = cfg;
    }

    /// Current BYOND `MAP` presentation scaling settings.
    pub fn viewport_config(&self) -> ViewportConfig {
        self.viewport_config
    }

    /// Toggle `RenderGraphBuilder` compilation during multi-plane SS13 frames (needed only
    /// when telemetry / inspector overlays or automated benchmarks inspect graph statistics).
    pub fn set_render_graph_telemetry_enabled(&mut self, enabled: bool) {
        self.mp_scratch.render_graph_telemetry_enabled = enabled;
    }

    /// Clear cached GPU icon/filter textures (called on `ServerPacket::ReloadAssets`).
    pub fn invalidate_assets(&mut self) {
        self.mega_atlas.invalidate_all();
        let _ = self.mega_atlas.take_evicted_layers();
        self.icon_to_sheet.clear();
        self.resolved_sheets.clear();
        self.free_sheet_slots.clear();
        self.baked_cell_cache.clear();
        self.unresolved_static_indices.clear();
        self.mp_scratch.sliced_cell_cache.clear();
        self.prepared_used_layers.clear();
        self.last_frame_used_layers_mask = 0;
        self.filter_icon_textures.clear();
        self.filter_icon_map.clear();
        self.cached_post_bgs.clear();
        self.cached_post_linear_bgs.clear();
        self.fallback_particle_dot_uploaded = false;
        self.prepared_static_dirty = true;
        self.last_frame_sig = None;
        self.last_dynamic_anim_hash = None;
    }

    /// Release per-session offscreen render targets, transient pools, filter textures, and optional
    /// GI/particle passes (called on disconnect/reconnect so GPU memory never accumulates across
    /// reconnect loops).
    pub fn release_transient_caches(&mut self, device: &wgpu::Device) {
        self.plane_targets.clear();
        self.plane_targets_shrink_countdown = 0;
        self.filter_half_targets = None;
        self.transient_pool.clear();
        self.cached_post_bgs.clear();
        self.cached_post_linear_bgs.clear();
        self.cached_present_bgs = [None, None, None, None];
        self.cached_plane_color_bgs.clear();
        self.cached_color_filter_bgs.clear();
        self.frame_retired_buffers.clear();
        self.filter_icon_textures.clear();
        self.filter_icon_map.clear();
        self.icon_to_sheet.clear();
        self.resolved_sheets.clear();
        self.free_sheet_slots.clear();
        self.baked_cell_cache.clear();
        self.unresolved_static_indices.clear();
        self.mp_scratch.sliced_cell_cache.clear();
        self.fog_tex = None;
        self.fog_vis_target = None;
        self.fog_vis_cache_key = None;
        self.fog_uploaded_rev = 0;
        self.radiance_cascades = None;
        self.reset_round();
        self.fallback_particle_dot_uploaded = false;
        device.poll(wgpu::Maintain::Poll);
    }

    /// Round-local handles may be reused by the new world. Retain the atlas,
    /// decoded sheets, pipelines and render targets but forget their old contents.
    pub fn reset_round(&mut self) {
        self.anim.clear();
        self.sprite_particles.clear();
        self.particles = None;
        self.cached_view_rev = 0;
        self.fog_uploaded_rev = 0;
        self.rc_grid.cached = None;
        self.rc_grid.cached_cpu_key = None;
        self.rc_grid.cached_gi_view_key = None;
        self.rc_grid.cached_gi_glide_key = None;
        self.rc_grid.cached_gi_tile = (0, 0);
        self.rc_grid.cached_gi_lights_hash = 0;
        self.rc_grid.cached_gi_time_ms = 0.0;
        self.rc_grid.cached_gi_camera_px = [0.0, 0.0];
        self.animate_dust = false;
        self.reuse_static_gi = false;
        if let Some(rc) = self.radiance_cascades.as_ref() {
            rc.reset_history();
        }
        self.cached_static_ops.clear();
        self.static_atom_cache.clear();
        self.baked_cell_cache.clear();
        self.cached_static_maptext.clear();
        self.cached_particle_anchors.clear();
        self.cached_dynamic_atoms.clear();
        self.cached_departing_key = None;
        self.cached_departing_assets_rev = 0;
        self.cached_static_departing_ops.clear();
        self.cached_static_departing_keys.clear();
        self.cached_static_departing_maptext.clear();
        self.cached_dynamic_departing_atoms.clear();
        self.cached_base_plane_masters.clear();
        self.cached_anim_plane_masters.clear();
        self.cached_plane_masters.clear();
        self.cached_plane_specs.clear();
        self.cached_fog_grid = None;
        self.prepared_static_ops.clear();
        self.unresolved_static_indices.clear();
        self.mp_scratch.prepared_static_units.clear();
        self.mp_scratch.prepared_static_unit_order.clear();
        self.prepared_dmi_anim_indices.clear();
        self.prepared_used_layers.clear();
        self.last_frame_used_layers_mask = 0;
        self.cached_compiled_graph = None;
        self.cached_graph_key = None;
        self.mp_scratch.dag_cache_key = None;
        self.mp_scratch.dag_cached_plan = None;
        self.last_transient_sig = (0, 0, 0);
        self.last_frame_sig = None;
        self.last_dynamic_anim_hash = None;
        self.prepared_static_dirty = true;
        self.map_format = None;
        self.cached_side_map = false;
    }

    /// Configure explicit BYOND `world.map_format` (e.g. `SIDE_MAP = 2`) sent by the server.
    pub fn set_map_format(&mut self, fmt: Option<i32>) {
        if self.map_format != fmt {
            self.map_format = fmt;
            self.cached_view_rev = 0;
            self.prepared_static_dirty = true;
            self.last_frame_sig = None;
        }
    }

    /// Maximum offscreen output dimension enforced for this GPU tier (`1920` on iGPU/software,
    /// `4096` on discrete GPUs).
    #[inline]
    pub fn max_output_dim(&self) -> u32 {
        self.max_output_dim
    }

    /// Returns `true` when the compositor is running with conservative low-VRAM/iGPU/software budgets.
    #[inline]
    pub fn is_constrained_gpu(&self) -> bool {
        self.is_constrained_gpu
    }

    /// Detected [`GpuMemoryTier`] governing atlas layers, sparse DMI slicing, and maptext budgets.
    #[inline]
    pub fn memory_tier(&self) -> GpuMemoryTier {
        self.memory_tier
    }

    /// Extract secondary-map (`character_preview_map`, `<ByondUi type="map">`) batches from `view`
    /// using this compositor's active `animate()`/`flick()` state.
    pub fn extract_submap_batches(
        &self,
        view: &DecodedView,
        now_sec: f64,
        world_time: f64,
    ) -> HashMap<String, SubmapBatch> {
        let ctx = FlattenAnimCtx {
            world_time,
            now_sec,
            anim: &self.anim,
        };
        extract_submap_batches_from_view(view, Some(ctx))
    }

    /// Present the offscreen `output_target` directly into the `#stage` sub-rectangle of a full-window
    /// DX12/Vulkan swapchain view with zero swapchain recreation on UI splitter drags!
    #[allow(clippy::too_many_arguments)]
    pub fn present_to_surface_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
        surface_size: [u32; 2],
        clear_color: wgpu::Color,
        settings: &RenderSettings,
    ) {
        let surf_w = surface_size[0].max(1);
        let surf_h = surface_size[1].max(1);
        let stage = self.stage_viewport.unwrap_or(StageViewport {
            x: 0,
            y: 0,
            width: surf_w,
            height: surf_h,
        });
        let clamped_x = stage.x.min(surf_w);
        let clamped_y = stage.y.min(surf_h);
        let clamped_w = stage.width.min(surf_w.saturating_sub(clamped_x));
        let clamped_h = stage.height.min(surf_h.saturating_sub(clamped_y));

        let cfg = self.viewport_config;
        let logical = if self.frame_id > 0
            && self.last_logical_size[0] >= 1.0
            && self.last_logical_size[1] >= 1.0
        {
            self.last_logical_size
        } else {
            [
                self.output_target.width.max(1) as f32,
                self.output_target.height.max(1) as f32,
            ]
        };
        let [px, py, pw, ph] = if self.gtk_target.is_some() {
            [0, 0, surf_w, surf_h]
        } else {
            compute_stage_present_rect([clamped_x, clamped_y, clamped_w, clamped_h], logical, &cfg)
        };

        self.ensure_present_pipeline(device, surface_format);

        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let (present_mode, use_linear) = if cfg.zoom_mode == ZoomMode::Blur {
            (0., true)
        } else {
            (
                settings.anti_aliasing.mode(),
                settings.anti_aliasing.enabled(),
            )
        };
        // Pass the actual `output_target -> swapchain` scale ratio (NOT `pw / logical`, which
        // over-sharpened/warped HiDPI output targets in `fs_present_stage`!).
        let scale_x = (pw.max(1) as f32) / (out_w as f32);
        let scale_y = (ph.max(1) as f32) / (out_h as f32);
        let uniform = PostUniformRaw {
            logical_size: logical,
            offset_xy: [0.0, 0.0],
            p0: [
                scale_x.max(1.0),
                scale_y.max(1.0),
                present_mode,
                u8::from(needs_srgb_decode(
                    surface_format,
                    self.supports_view_formats,
                )) as f32,
            ],
            p1: [
                settings.sharpening.clamp(0., 1.),
                u8::from(use_linear) as f32,
                0.,
                0.,
            ],
            color: [0.0; 4],
        };
        // Write into the dedicated `present_post_buf` so presentation can never collide with
        // scene post uniforms in `post_buf` regardless of how many post slots were staged.
        queue.write_buffer(&self.present_post_buf, 0, bytemuck::bytes_of(&uniform));

        // `output_target` stores sRGB-encoded bytes (rendered via `Rgba8Unorm`). When presenting
        // onto an sRGB swapchain (`Bgra8UnormSrgb`/`Rgba8UnormSrgb`), sample through the hardware
        // `Rgba8UnormSrgb` view (`OutputSrgb`) so sRGB->linear decode cancels linear->sRGB encode
        // with zero double-gamma washout!
        let is_srgb = surface_format.is_srgb();
        let src_key = if is_srgb {
            BgTexKey::OutputSrgb
        } else {
            BgTexKey::Output
        };
        let bg_idx = (usize::from(is_srgb) << 1) | usize::from(use_linear);
        if self.cached_present_bgs[bg_idx].is_none() {
            let src_view = self.resolve_bg_tex_view(src_key);
            let sampler = if use_linear {
                &self.linear_sampler
            } else {
                &self.nearest_sampler
            };
            self.cached_present_bgs[bg_idx] = Some(create_post_bg(
                device,
                &self.post_bgl,
                src_view,
                src_view,
                sampler,
                &self.present_post_buf,
                "cached_present_bg",
            ));
        }
        let bg = self.cached_present_bgs[bg_idx]
            .as_ref()
            .expect("cached_present_bg initialized");
        let pipe = &self.present_pipelines[&surface_format];

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dmrun_present_stage_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: surface_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        if pw > 0 && ph > 0 {
            rpass.set_viewport(px as f32, py as f32, pw as f32, ph as f32, 0.0, 1.0);
            rpass.set_scissor_rect(px, py, pw, ph);
            rpass.set_pipeline(pipe);
            rpass.set_bind_group(0, bg, &[0]);
            rpass.draw(0..4, 0..1);
        }
        drop(rpass);
        self.record_render_pass();
    }

    /// Access the compositor's runtime `animate()` & `flick()` state (immutable).
    #[inline]
    pub fn anim(&self) -> &AnimationState {
        &self.anim
    }

    /// Access the compositor's runtime `animate()` & `flick()` state (mutable) to
    /// drive `sync_clock`, `advance`, `apply_flick`, or `apply_animate_packet`.
    #[inline]
    pub fn anim_mut(&mut self) -> &mut AnimationState {
        self.last_frame_sig = None;
        &mut self.anim
    }

    /// Set the animation clock explicitly to `wt` (deciseconds).
    pub fn set_world_time(&mut self, wt: f64) {
        self.anim.set_world_time(wt);
        self.last_frame_sig = None;
    }

    /// Sync the interpolated server clock from `ServerPacket::Clock { wt, tl }` or `view.wt`.
    pub fn sync_clock(&mut self, wt: f64, tl: f64) {
        self.anim.sync_clock(wt, tl);
        self.last_frame_sig = None;
    }

    #[inline]
    fn should_invalidate_frame_sig_on_clock_sync(
        has_dynamic_atoms: bool,
        has_anim_plane_masters: bool,
        has_any_flicks: bool,
    ) -> bool {
        has_dynamic_atoms || has_anim_plane_masters || has_any_flicks
    }

    /// Anchor the server clock to monotonic wall-clock `now_ms` so animations advance at exact
    /// 1.0× real time independent of FPS caps or skipped redraws.
    ///
    /// Preserves the static-frame cache on idle scenes (20 Hz server clock syncs only invalidate
    /// `last_frame_sig` when dynamic `animate()` atoms, animated plane masters, or flicks exist).
    pub fn sync_clock_at(&mut self, wt: f64, tl: f64, now_ms: f64) {
        self.anim.sync_clock_at(wt, tl, now_ms);
        if Self::should_invalidate_frame_sig_on_clock_sync(
            self.cached_dynamic_atoms.iter().any(|e| !e.glide_only),
            !self.cached_anim_plane_masters.is_empty(),
            self.anim.has_any_flicks(),
        ) {
            self.last_frame_sig = None;
        }
    }

    /// Advance the animation clock by `dt_sec` seconds (`10.0 * dt_sec` deciseconds).
    pub fn advance_animation_clock(&mut self, dt_sec: f64) {
        self.anim.advance(dt_sec);
    }

    /// Apply a `flick()` override with optional known DMI duration (falls back to `0.6s`).
    pub fn apply_flick(
        &mut self,
        msg: &FlickMsg,
        now_sec: f64,
        dmi_duration_sec: Option<f64>,
    ) {
        self.anim.apply_flick(msg, now_sec, dmi_duration_sec);
        self.last_frame_sig = None;
    }

    /// Apply a `flick()` override while resolving DMI duration automatically from `assets`.
    pub fn apply_flick_with_assets(
        &mut self,
        msg: &FlickMsg,
        view: Option<&DecodedView>,
        assets: &AssetManager,
        now_sec: f64,
    ) {
        self.anim
            .apply_flick_with_assets(msg, view, assets, now_sec);
        self.last_frame_sig = None;
    }

    /// Inform the compositor of the current monotonic `DecodedView` revision so
    /// 144–240 Hz render frames between 20 Hz server ticks skip redundant CPU tree flattening.
    pub fn notify_view_revision(&mut self, rev: u64) {
        self.incoming_view_rev = rev;
    }

    /// Resize the offscreen output target (used by both UI and headless/benchmark paths).
    pub fn resize_output(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let w = width.clamp(64, self.max_output_dim);
        let h = height.clamp(64, self.max_output_dim);
        if self.output_target.width != w || self.output_target.height != h {
            self.output_target = create_offscreen_target(
                device,
                "dmrun_viewport_out",
                w,
                h,
                self.supports_view_formats,
            );
            self.transient_pool.clear();
            self.plane_targets.clear();
            self.plane_targets_shrink_countdown = 0;
            self.filter_half_targets = None;
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
            self.cached_present_bgs = [None, None, None, None];
            self.cached_plane_color_bgs.clear();
            self.cached_color_filter_bgs.clear();
            self.last_transient_sig = (0, 0, 0);
            self.cached_graph_key = None;
            self.last_frame_sig = None;
            device.poll(wgpu::Maintain::Poll);
            true
        } else {
            false
        }
    }

    /// Storage texture format of the offscreen viewport target (`Rgba8UnormSrgb`).
    pub fn output_texture_format(&self) -> wgpu::TextureFormat {
        self.output_target.texture.format()
    }

    /// Texture view format registered into `egui_wgpu::Renderer` (`Rgba8UnormSrgb`, avoiding double-gamma).
    pub fn output_egui_view_format(&self) -> wgpu::TextureFormat {
        self.output_target.egui_view_format
    }

    /// Ensure the offscreen output `wgpu::Texture` matches physical dimensions and is
    /// registered directly into `egui_wgpu::Renderer` (zero CPU readback!).
    pub fn ensure_viewport_texture(
        &mut self,
        device: &wgpu::Device,
        egui_renderer: &mut egui_wgpu::Renderer,
        physical_size: PhysicalVec2,
        _linear_presentation: bool,
    ) -> egui::TextureId {
        let (w, h) = physical_size.dimensions_u32();
        // Pixel-art AA is performed analytically inside the sprite & stage shaders; keep the
        // legacy egui texture view crisp Nearest unless BYOND explicitly requested `ZOOM_MODE_BLUR`.
        let filter = if self.viewport_config.zoom_mode == ZoomMode::Blur {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };

        let resized = self.resize_output(device, w, h);
        let filter_changed = self.last_egui_filter != Some(filter);
        self.last_egui_filter = Some(filter);
        match self.egui_texture_id {
            Some(id) => {
                if resized || filter_changed {
                    egui_renderer.update_egui_texture_from_wgpu_texture(
                        device,
                        &self.output_target.egui_view,
                        filter,
                        id,
                    );
                }
                id
            }
            None => {
                let id = egui_renderer.register_native_texture(
                    device,
                    &self.output_target.egui_view,
                    filter,
                );
                self.egui_texture_id = Some(id);
                id
            }
        }
    }

    /// Render the current DMRun scene directly into the offscreen `wgpu::Texture`.
    /// Preserves 100% backwards-compatible signature for `DmrunApp` & integration tests.
    ///
    /// # Encoder Lifecycle
    /// On long frames (by default on Metal, or whenever `passes_per_submit` is reached), this
    /// method may finish and submit `encoder` to `queue` mid-frame and replace `*encoder` in place
    /// with a fresh `wgpu::CommandEncoder`. Callers must therefore pass an encoder without open
    /// debug groups and must not defer `queue.write_buffer` uploads for passes encoded prior to
    /// calling this method.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        dpi_scale: DpiScale,
        now_ms: f64,
        time_ds: f64,
    ) {
        self.render_scene_with_extras(
            device,
            queue,
            encoder,
            view,
            camera,
            assets,
            settings,
            dpi_scale,
            now_ms,
            time_ds,
            None,
        );
    }

    #[inline]
    fn effective_maptext_rev(&self) -> u64 {
        if self.cached_static_maptext.is_empty() && self.scratch_dynamic_maptext.is_empty() {
            0
        } else {
            self.maptext.revision()
        }
    }

    fn frame_signature(
        &self,
        camera: &CameraFollow,
        cam_off: crate::scene::LogicalVec2,
        assets_rev: u64,
        cur_flick_rev: u64,
        settings: &RenderSettings,
        dpi: DpiScale,
    ) -> StaticFrameSig {
        let logical = camera.logical_view_size();
        StaticFrameSig {
            view_rev: self.incoming_view_rev,
            assets_rev,
            atlas_rev: self.mega_atlas.revision(),
            flick_rev: cur_flick_rev,
            maptext_rev: self.effective_maptext_rev(),
            view_pipeline: self.cached_view_pipeline,
            output_size: (self.output_target.width, self.output_target.height),
            logical_bits: (logical.x.get().to_bits(), logical.y.get().to_bits()),
            cam_off_milli: (
                (cam_off.x.get() * 1000.0).round() as i64,
                (cam_off.y.get() * 1000.0).round() as i64,
            ),
            cam_bounds: (camera.cx, camera.cy, camera.rx, camera.ry),
            fog_of_war: settings.fog_of_war,
            radiance_cascades: settings.radiance_cascades,
            gi_intensity_bits: settings.gi_intensity.to_bits(),
            beams: (settings.volumetric_beams, settings.dust_density.to_bits()),
            preset: settings.preset as u8,
            sharpening: settings.sharpening.to_bits(),
            anti_aliasing: settings.anti_aliasing,
            lighting_fx: (
                settings.smooth_lighting,
                settings.bloom,
                settings.tonemap,
                settings.hidpi_maptext,
            ),
            dpi_bits: dpi.get().to_bits(),
            resolution_scale_bits: settings.resolution_scale.to_bits(),
            reduce_plane_filters: settings.reduce_plane_filters
                || settings.preset == GraphicsPreset::Performance,
        }
    }

    /// Side-effect-free quantized hash of all active `animate()` plane masters, dynamic atoms
    /// (including nested overlays/underlays, animated filters, and standalone tracks), and any
    /// DMI animations hosted on dynamic atoms.
    ///
    /// Returns `None` when a live `flick()` is running, a dynamic atom's icon sheet is still
    /// streaming, or (in read-only mode) a dynamic atom holds a finite-loop DMI requiring
    /// `DmiTimelineTracker` mutation. Between discrete ticks or sub-LSB fade steps, identical
    /// quantized outputs hash identically so stationary scenes with infinite-loop `animate()`
    /// tracks still hit the static-frame skip cache!
    fn try_hash_dynamic_anim_state_readonly(
        &self,
        camera: &CameraFollow,
        now_ms: f64,
        time_ds: f64,
        world_time: f64,
    ) -> Option<u64> {
        hash_dynamic_anim_state_impl(
            &self.anim,
            &self.cached_anim_plane_masters,
            &self.cached_base_plane_masters,
            &self.cached_dynamic_atoms,
            &self.icon_to_sheet,
            &self.resolved_sheets,
            None,
            camera,
            now_ms,
            time_ds,
            world_time,
        )
    }

    #[inline]
    fn compute_dynamic_anim_hash(
        &mut self,
        camera: &CameraFollow,
        now_ms: f64,
        time_ds: f64,
        world_time: f64,
    ) -> Option<u64> {
        hash_dynamic_anim_state_impl(
            &self.anim,
            &self.cached_anim_plane_masters,
            &self.cached_base_plane_masters,
            &self.cached_dynamic_atoms,
            &self.icon_to_sheet,
            &self.resolved_sheets,
            Some(&mut self.dmi_timelines),
            camera,
            now_ms,
            time_ds,
            world_time,
        )
    }

    /// Side-effect-free preflight before acquiring the swapchain.
    ///
    /// Computes both the static DMI animation frame hash and quantized `animate()` dynamic state
    /// hash read-only (without mutating finite-loop timelines) so static scenes with looping
    /// animated DMIs or discrete/slow infinite-loop `animate()` tracks skip redundant swapchain
    /// presents between visible ticks while waking immediately when any visual value advances.
    #[allow(clippy::too_many_arguments)]
    pub fn can_skip_present(
        &self,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        extras: &SceneExtras,
        now_ms: f64,
        time_ds: f64,
        dpi: DpiScale,
    ) -> bool {
        let wt = self.anim.world_time_at(now_ms, time_ds);
        if self.animate_dust
            || self.incoming_view_rev == 0
            || self.prepared_static_dirty
            || self.sprite_particles.needs_step_or_live(now_ms)
            || !extras.extra_planes.is_empty()
            || !extras.extra_emitters.is_empty()
            || !extras.extra_overlay_ops.is_empty()
            || !extras.extra_lights.is_empty()
            || !extras.extra_occluders.is_empty()
            || camera.has_active_glides(now_ms)
            || camera.has_active_client_anim(wt)
        {
            return false;
        }
        let sig_ok = self.last_frame_sig
            == Some(self.frame_signature(
                camera,
                camera.camera_offset_at(now_ms, wt),
                assets.revision(),
                self.anim.flick_rev(),
                settings,
                dpi,
            ));
        if !sig_ok {
            return false;
        }
        if self.last_dynamic_anim_hash.is_none()
            || self.try_hash_dynamic_anim_state_readonly(camera, now_ms, time_ds, wt)
                != self.last_dynamic_anim_hash
        {
            return false;
        }
        try_hash_prepared_dmi_frames_readonly(
            &self.prepared_dmi_anim_indices,
            &self.prepared_static_ops,
            &self.icon_to_sheet,
            &self.resolved_sheets,
            camera,
            now_ms,
            time_ds,
        ) == Some(self.last_dmi_frame_hash)
    }

    /// Full 3A render path with optional synthetic planes, emitters, and Radiance Cascades lights.
    ///
    /// # Encoder Lifecycle
    /// On long frames (by default on Metal, or whenever `passes_per_submit` is reached), this
    /// method may finish and submit `encoder` to `queue` mid-frame and replace `*encoder` in place
    /// with a fresh `wgpu::CommandEncoder`. Callers must therefore pass an encoder without open
    /// debug groups and must not defer `queue.write_buffer` uploads for passes encoded prior to
    /// calling this method.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_with_extras(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        dpi_scale: DpiScale,
        now_ms: f64,
        time_ds: f64,
        extras: Option<&SceneExtras>,
    ) {
        self.frame_id = self.frame_id.wrapping_add(1);
        self.frame_retired_buffers.clear();
        self.flushed_post_slots = 0;
        self.flushed_color_slots = 0;
        self.unsubmitted_passes = 0;
        self.submitted_passes = 0;
        self.cached_post_bgs.prune_at_frame_start();
        self.cached_post_linear_bgs.prune_at_frame_start();
        self.cached_plane_color_bgs.prune_at_frame_start();
        self.cached_color_filter_bgs.prune_at_frame_start();
        if self.resolved_sheets.len() > MAX_RESOLVED_SHEETS {
            self.icon_to_sheet.clear();
            self.resolved_sheets.clear();
            self.free_sheet_slots.clear();
            self.baked_cell_cache.clear();
            self.mp_scratch.sliced_cell_cache.clear();
            self.prepared_static_dirty = true;
        } else if self.mp_scratch.sliced_cell_cache.len() > MAX_SLICED_CELL_CACHE {
            let atlas = &self.mega_atlas;
            self.mp_scratch
                .sliced_cell_cache
                .retain(|_, (reg, layer_gen)| atlas.layer_generation(reg.layer) == *layer_gen);
            if self.mp_scratch.sliced_cell_cache.len() > MAX_SLICED_CELL_CACHE {
                self.mp_scratch.sliced_cell_cache.clear();
            }
        }
        let logical = camera.logical_view_size();
        let _expected_phys =
            logical.to_physical(DpiScale::new(dpi_scale.get() * settings.resolution_scale));

        // 1. Resolve animation clock & prune expired flicks before checking view/frame caches.
        let now_sec = now_ms * 0.001;
        let view_wt = view.and_then(|v| v.wt);
        let view_tl = view.map_or(0.5, |v| v.tl);
        let world_time = self
            .anim
            .resolve_frame_world_time(view_wt, view_tl, now_ms, time_ds);
        let _flicks_pruned = self.anim.prune_expired_flicks(now_sec);
        let cur_flick_rev = self.anim.flick_rev();
        let cam_off = camera.camera_offset_at(now_ms, world_time);

        // 2. Rebuild retained static/dynamic split ONLY when the 20Hz view revision, flick set,
        //    or effective FogGrid requirement changes (always fresh when `incoming_view_rev == 0`).
        //    Skip `build_fog_grid` for x-ray ghosts when neither `smooth_lighting` nor `radiance_cascades` is on.
        let want_fog_grid = settings.smooth_lighting
            || settings.radiance_cascades
            || (settings.fog_of_war && !view.is_some_and(|v| is_full_xray(v.sight_flags)));
        let need_rebuild_ops = self.incoming_view_rev == 0
            || self.incoming_view_rev != self.cached_view_rev
            || self.cached_flick_rev != cur_flick_rev
            || self.cached_fog_setting != want_fog_grid;

        if need_rebuild_ops {
            self.rebuild_view_partition(view, camera, want_fog_grid, cur_flick_rev);
        }

        // 3. Maintain pre-resolved static sprite table:
        //    - Full rebuild only when `prepared_static_dirty` (new 20 Hz view / flick / full clear).
        //    - Selective per-layer eviction when Mega-Atlas evicted specific layer(s).
        //    - Incremental O(unresolved) resolution when `assets_rev` bumped during streaming HTTP downloads!
        if !need_rebuild_ops {
            self.touch_active_atlas_layers();
        }
        let assets_rev = assets.revision();
        let atlas_evictions_before = self.mega_atlas.evictions();
        if self.prepared_static_dirty {
            self.rebuild_prepared_static(device, queue, assets, assets_rev, None);
        } else if atlas_evictions_before != self.last_atlas_evictions {
            let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
            self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
            self.last_atlas_evictions = atlas_evictions_before;
            if evicted_all
                || !self.resolve_unresolved_static_ops(device, queue, assets, assets_rev)
            {
                self.rebuild_prepared_static(device, queue, assets, assets_rev, None);
            }
        } else if assets_rev != self.last_assets_rev {
            if !self.resolve_unresolved_static_ops(device, queue, assets, assets_rev) {
                self.rebuild_prepared_static(device, queue, assets, assets_rev, None);
            }
        }
        let evictions_after_static = self.mega_atlas.evictions();
        let eph_evictions_after_static = self.mega_atlas.ephemeral_evictions();

        // 4. Static-Frame GPU Skip Cache: if view, assets, atlas, flicks, maptext, camera, settings,
        //    and all DMI/animate() states are unchanged, reuse `output_target` with 0 GPU passes!
        let has_extra_overlays = extras.is_some_and(|ex| !ex.extra_overlay_ops.is_empty());
        let extras_has_work = extras.is_some_and(|ex| {
            !ex.extra_planes.is_empty()
                || !ex.extra_emitters.is_empty()
                || !ex.extra_lights.is_empty()
                || !ex.extra_occluders.is_empty()
                || !ex.extra_overlay_ops.is_empty()
        });
        let dynamic_anim_hash = self.compute_dynamic_anim_hash(camera, now_ms, time_ds, world_time);
        let dmi_frame_hash = self.compute_dmi_frame_hash(camera, now_ms, time_ds);

        let cur_frame_sig = self.frame_signature(
            camera,
            cam_off,
            assets_rev,
            cur_flick_rev,
            settings,
            dpi_scale,
        );

        let static_frame = self.incoming_view_rev != 0
            && !self.prepared_static_dirty
            && dynamic_anim_hash.is_some()
            && self.last_dynamic_anim_hash == dynamic_anim_hash
            && !self.sprite_particles.needs_step_or_live(now_ms)
            && !extras_has_work
            && !camera.has_active_glides(now_ms)
            && !camera.has_active_client_anim(world_time)
            && self.last_frame_sig.as_ref() == Some(&cur_frame_sig)
            && self.last_dmi_frame_hash == dmi_frame_hash;
        self.animate_dust = settings.radiance_cascades
            && settings.volumetric_beams
            && settings.dust_density > 0.
            && view
                .and_then(|v| v.visible_lights.as_ref())
                .is_some_and(|lights| {
                    lights
                        .iter()
                        .take(64)
                        .any(|l| is_volumetric_beam_cone(l.cone_half_deg))
                });
        // Only the final world resolve needs a new clock. Reuse the shadow field
        // and cascades until the normal static scene signature changes.
        self.reuse_static_gi = static_frame && self.animate_dust;
        if static_frame && !self.animate_dust {
            // Keep resident atlas layers warm in LRU without doing any GPU work.
            self.touch_active_atlas_layers();
            let atlas_stats = self.mega_atlas.stats();
            self.telemetry.draw_calls = 0;
            self.telemetry.sprite_draw_calls = 0;
            self.telemetry.uploaded_textures = atlas_stats.entries;
            self.telemetry.atlas_evictions = atlas_stats.evictions;
            self.telemetry.mega_atlas = atlas_stats;
            self.telemetry.frame_cache_hit = true;
            self.telemetry.radiance_cache_hit = false;
            return;
        }

        // 5. Upload viewport uniform (including analytical Pixel-Art AA switch & atlas inset epsilon).
        let use_pixel_aa = settings.anti_aliasing.enabled();
        let nearest_eps = 0.01 / self.mega_atlas.page_size().max(1) as f32;
        self.last_logical_size = logical.raw();
        let q_cam = self.raster_motion(cam_off).camera;
        queue.write_buffer(
            &self.viewport_buf,
            0,
            bytemuck::bytes_of(&ViewportUniformRaw {
                logical_size: logical.raw(),
                camera_offset: q_cam,
                aa_params: [if use_pixel_aa { 1.0 } else { 0.0 }, nearest_eps, 0.0, 0.0],
            }),
        );

        // Touch resident static + previous-frame dynamic/sliced/particle atlas layers in O(<= 64)
        // BEFORE dynamic/maptext/particle uploads run so active visible sheets stay hot in LRU.
        self.touch_active_atlas_layers();

        // 6. Update animated `PLANE_MASTER`s (if any) at `world_time`.
        self.refresh_active_plane_masters(world_time);

        // 7. Incrementally flatten ONLY animated/flicked atoms (typically 0..50 out of 3,915!),
        //    cache flattened static departing-edge atoms ONCE per `view_rev` (avoiding 60–240 Hz
        //    re-flattening of 100–400 edge atoms during glides!), and append live cursor overlays.
        self.scratch_dynamic_ops.clear();
        self.scratch_dynamic_maptext.clear();
        self.scratch_dynamic_keys.clear();
        let has_active_glides = camera.has_active_glides(now_ms);
        let departing_atoms = if has_active_glides {
            camera.departing_atoms(now_ms)
        } else {
            &[]
        };
        let side_map = self.cached_side_map;
        let use_cached_departing = if !departing_atoms.is_empty() {
            let dep_key = (self.incoming_view_rev, cur_flick_rev, side_map);
            if self.incoming_view_rev == 0 || self.cached_departing_key != Some(dep_key) {
                self.cached_static_departing_ops.clear();
                self.cached_static_departing_keys.clear();
                self.cached_static_departing_maptext.clear();
                self.cached_dynamic_departing_atoms.clear();
                let mut dep_loc_apps: HashMap<u64, Arc<App>> = HashMap::new();
                for a in departing_atoms {
                    if a.loc.is_none()
                        && (a.app.a.is_some()
                            || app_has_root_alpha_tracks(&a.app)
                            || self.anim.has_standalone_for(a.id))
                    {
                        dep_loc_apps.insert(a.id, Arc::clone(&a.app));
                    }
                }
                if let Some(v) = view {
                    for a in &v.atoms {
                        if a.loc.is_none() {
                            if a.app.a.is_some()
                                || app_has_root_alpha_tracks(&a.app)
                                || self.anim.has_standalone_for(a.id)
                            {
                                dep_loc_apps.insert(a.id, Arc::clone(&a.app));
                            } else {
                                dep_loc_apps.remove(&a.id);
                            }
                        }
                    }
                }
                let mut static_dep_raw = Vec::with_capacity(departing_atoms.len().saturating_mul(2));
                let mut dep_seq = u64::MAX / 2;
                for dep_atom in departing_atoms {
                    let dep_loc_app = dep_atom
                        .loc
                        .filter(|_| (dep_atom.app.f.unwrap_or(0) & RESET_ALPHA) == 0)
                        .and_then(|lid| dep_loc_apps.get(&lid));
                    let dep_loc_alpha_dynamic = dep_loc_app.is_some_and(|la| {
                        app_has_root_alpha_tracks(la)
                            || dep_atom
                                .loc
                                .is_some_and(|lid| self.anim.has_standalone_for(lid))
                    });
                    let is_dep_dynamic = app_has_any_tracks(&dep_atom.app)
                        || dep_loc_alpha_dynamic
                        || self.anim.has_flick_for(dep_atom.id)
                        || self.anim.has_standalone_for(dep_atom.id)
                        || (side_map && camera.has_vertical_glide(dep_atom.id));
                    if is_dep_dynamic {
                        let base_seq = dep_seq;
                        dep_seq = dep_seq.saturating_add(1024);
                        self.cached_dynamic_departing_atoms.push((
                            dep_atom.clone(),
                            base_seq,
                            dep_loc_app.cloned(),
                        ));
                    } else {
                        let inherited_alpha = dep_loc_app
                            .map_or(1.0, |la| la.a.unwrap_or(255.0).clamp(0.0, 255.0) / 255.0);
                        flatten_atom_with_side_map_glide_alpha(
                            dep_atom,
                            &mut static_dep_raw,
                            &mut self.cached_static_departing_maptext,
                            &mut dep_seq,
                            None,
                            None,
                            side_map,
                            0.0,
                            inherited_alpha,
                        );
                    }
                }
                let ordered_static_dep = if side_map {
                    order_grouped_ops_baseline(static_dep_raw)
                } else {
                    order_grouped_ops(static_dep_raw)
                };
                compute_root_sort_keys(&ordered_static_dep, &mut self.cached_static_departing_keys);
                for op in &ordered_static_dep {
                    if !op.icon.is_empty() && op.source.is_none() {
                        self.resolve_sheet_index(device, queue, assets, &op.icon);
                    }
                }
                self.cached_static_departing_ops = ordered_static_dep;
                self.cached_departing_key = (self.incoming_view_rev != 0).then_some(dep_key);
                self.cached_departing_assets_rev = assets_rev;
            } else if self.cached_departing_assets_rev != assets_rev {
                for i in 0..self.cached_static_departing_ops.len() {
                    let missing_icon = {
                        let op = &self.cached_static_departing_ops[i];
                        if !op.icon.is_empty()
                            && op.source.is_none()
                            && !self.icon_to_sheet.contains_key(&op.icon)
                        {
                            Some(op.icon.clone())
                        } else {
                            None
                        }
                    };
                    if let Some(icon) = missing_icon {
                        self.resolve_sheet_index(device, queue, assets, &icon);
                    }
                }
                self.cached_departing_assets_rev = assets_rev;
            }
            true
        } else {
            false
        };

        let has_live_dyn = !self.cached_dynamic_atoms.is_empty()
            || (use_cached_departing && !self.cached_dynamic_departing_atoms.is_empty())
            || has_extra_overlays;
        if has_live_dyn {
            let anim_ctx = FlattenAnimCtx {
                world_time,
                now_sec,
                anim: &self.anim,
            };
            let mut tmp_ops = std::mem::take(&mut self.scratch_dynamic_ops);
            for entry in &self.cached_dynamic_atoms {
                let mut seq = entry.base_seq;
                let glide_y = if side_map && entry.abs.is_none() {
                    camera.atom_offset(entry.atom.id, now_ms)[1]
                } else {
                    0.0
                };
                let inherited_alpha = entry.loc_app.as_deref().map_or(1.0, |la| {
                    sample_loc_effective_alpha(la, entry.atom.loc.unwrap_or(0), Some(anim_ctx))
                });
                flatten_atom_with_side_map_glide_alpha(
                    &entry.atom,
                    &mut tmp_ops,
                    &mut self.scratch_dynamic_maptext,
                    &mut seq,
                    entry.abs,
                    Some(anim_ctx),
                    side_map,
                    glide_y,
                    inherited_alpha,
                );
            }
            if use_cached_departing {
                for (dep_atom, base_seq, dep_loc_app) in &self.cached_dynamic_departing_atoms {
                    let mut seq = *base_seq;
                    let glide_y = if side_map {
                        camera.atom_offset(dep_atom.id, now_ms)[1]
                    } else {
                        0.0
                    };
                    let inherited_alpha = dep_loc_app.as_deref().map_or(1.0, |la| {
                        sample_loc_effective_alpha(la, dep_atom.loc.unwrap_or(0), Some(anim_ctx))
                    });
                    flatten_atom_with_side_map_glide_alpha(
                        dep_atom,
                        &mut tmp_ops,
                        &mut self.scratch_dynamic_maptext,
                        &mut seq,
                        None,
                        Some(anim_ctx),
                        side_map,
                        glide_y,
                        inherited_alpha,
                    );
                }
            }
            if let Some(ex) = extras {
                if !ex.extra_overlay_ops.is_empty() {
                    tmp_ops.extend(ex.extra_overlay_ops.iter().cloned());
                }
            }
            let ordered_dyn = if side_map {
                order_grouped_ops_baseline(tmp_ops)
            } else {
                order_grouped_ops(tmp_ops)
            };
            // Ensure newly flattened dynamic sprites' sheets are uploaded into the Mega-Atlas.
            for op in &ordered_dyn {
                if !op.icon.is_empty() && op.source.is_none() {
                    self.resolve_sheet_index(device, queue, assets, &op.icon);
                }
            }
            if use_cached_departing && !self.cached_static_departing_ops.is_empty() {
                // Merge two pre-sorted streams (dynamic ops + cached static departing ops) in O(D + S_dep)
                // without re-flattening or re-sorting static departing atoms!
                let mut dyn_keys = Vec::with_capacity(ordered_dyn.len());
                compute_root_sort_keys(&ordered_dyn, &mut dyn_keys);
                let total = ordered_dyn.len() + self.cached_static_departing_ops.len();
                let mut merged_ops = Vec::with_capacity(total);
                let mut merged_keys = Vec::with_capacity(total);
                let mut di = 0usize;
                let mut si = 0usize;
                let s_ops = &self.cached_static_departing_ops;
                let s_keys = &self.cached_static_departing_keys;
                let mut dyn_iter = ordered_dyn.into_iter();
                let mut cur_d = dyn_iter.next();
                while cur_d.is_some() || si < s_ops.len() {
                    let take_dyn = match (&cur_d, si < s_ops.len()) {
                        (Some(_), false) => true,
                        (None, true) => false,
                        (Some(_), true) => {
                            dyn_keys[di].cmp_depth(&s_keys[si]) != Ordering::Greater
                        }
                        (None, false) => break,
                    };
                    if take_dyn {
                        merged_ops.push(cur_d.take().unwrap());
                        merged_keys.push(dyn_keys[di]);
                        di += 1;
                        cur_d = dyn_iter.next();
                    } else {
                        merged_ops.push(s_ops[si].clone());
                        merged_keys.push(s_keys[si]);
                        si += 1;
                    }
                }
                self.scratch_dynamic_ops = merged_ops;
                self.scratch_dynamic_keys = merged_keys;
            } else {
                compute_root_sort_keys(&ordered_dyn, &mut self.scratch_dynamic_keys);
                self.scratch_dynamic_ops = ordered_dyn;
            }
        }
        let use_direct_cached_departing =
            !has_live_dyn && use_cached_departing && !self.cached_static_departing_ops.is_empty();

        // 7b. Rasterize active `maptext` ops (runechat, screentips, HUD counters) into Mega-Atlas
        //     at actual `output_target` texel density (capped <= 3x so HiDPI stays sharp without bloat).
        let target_sx = (self.output_target.width as f32) / logical.x.get().max(1.0);
        let target_sy = (self.output_target.height as f32) / logical.y.get().max(1.0);
        let maptext_dpr = if settings.hidpi_maptext {
            target_sx
                .max(target_sy)
                .max(dpi_scale.get())
                .clamp(1.0, 3.0)
        } else {
            1.
        };
        let mut rendered_maptext_rev =
            self.prepare_frame_maptext(device, queue, camera, now_ms, maptext_dpr, use_cached_departing);

        // 7c. Step BYOND sprite-based particle emitters & upload referenced particle sprites.
        let mut sprite_particles_active =
            self.prepare_frame_sprite_particles(device, queue, camera, assets, now_ms, time_ds);

        // 8. Gather optional synthetic GPU compute particle emitters (`extras.extra_emitters`).
        let emitters = extras.map_or(&[][..], |ex| ex.extra_emitters.as_slice());
        let has_gpu_compute_particles = !emitters.is_empty();
        let gi_enabled = settings.radiance_cascades;
        if !gi_enabled && self.radiance_cascades.is_some() {
            self.radiance_cascades = None;
        }
        let has_fog = settings.fog_of_war
            && !is_full_xray(self.cached_sight_flags)
            && self.cached_fog_grid.is_some();

        // 9. Decide whether this frame needs real multi-plane SS13 composition or 1-Draw-Call fast path
        //    BEFORE syncing `transient_pool`: multi-plane SS13 renders via `plane_targets`, so
        //    allocating `transient_pool` in multi-plane mode would waste 10–20 full-screen textures!
        let active_dyn_slice = if use_direct_cached_departing {
            self.cached_static_departing_ops.as_slice()
        } else {
            self.scratch_dynamic_ops.as_slice()
        };
        let has_dynamic_groups_or_targets = active_dyn_slice.iter().any(|op| {
            op.group_anchor
                || op.source.is_some()
                || op.target.is_some()
                || op.filters.as_ref().is_some_and(|f| !f.is_empty())
        });
        let needs_plane_pipeline = self.cached_view_pipeline
            && (self.cached_plane_masters.values().any(|pm| {
                pm.blend_mode >= 2
                    || pm.alpha < 0.999
                    || pm.transform.is_some()
                    || pm.color.is_some()
                    || !pm.filters.is_empty()
                    || pm.render_target.as_deref().is_some_and(|rt| rt.starts_with('*'))
            }) || self.cached_has_static_relays
                || self.cached_has_static_groups_or_targets
                || has_dynamic_groups_or_targets);
        let need_transient_pool = !needs_plane_pipeline && (gi_enabled || has_fog);

        // 10. Compile Render Graph ONLY when needed (single-pass fallback or explicit telemetry/inspector);
        //     multi-plane SS13 executes directly via `planes.rs` without consulting `RenderGraphBuilder`.
        let need_render_graph = !needs_plane_pipeline || self.mp_scratch.render_graph_telemetry_enabled;
        let extra_planes_len = extras.map_or(0, |ex| ex.extra_planes.len());
        let graph_key = GraphCacheKey {
            view_rev: self.incoming_view_rev,
            flick_rev: cur_flick_rev,
            width: self.output_target.width,
            height: self.output_target.height,
            has_particles: has_gpu_compute_particles || sprite_particles_active > 0,
            gi_enabled,
            has_fog,
            extra_planes_len,
            has_dynamic_atoms: !self.cached_dynamic_atoms.is_empty(),
            has_extra_overlays,
        };
        let need_compile_graph = need_render_graph
            && (self.incoming_view_rev == 0
                || self.cached_graph_key.as_ref() != Some(&graph_key)
                || self.cached_compiled_graph.is_none());

        if need_compile_graph {
            let mut plane_specs = self.cached_plane_specs.clone();
            let active_dyn_for_graph = if use_direct_cached_departing {
                self.cached_static_departing_ops.as_slice()
            } else {
                self.scratch_dynamic_ops.as_slice()
            };
            if !active_dyn_for_graph.is_empty() {
                augment_plane_specs(&mut plane_specs, active_dyn_for_graph);
            }
            if let Some(ex) = extras {
                if !ex.extra_planes.is_empty() {
                    plane_specs.extend(ex.extra_planes.iter().cloned());
                }
            }
            let viewport_desc =
                TextureFormatDesc::rgba8(self.output_target.width, self.output_target.height);
            let (graph_builder, _output_res) = RenderGraphBuilder::build_ss13_frame(
                &plane_specs,
                viewport_desc,
                has_gpu_compute_particles || sprite_particles_active > 0,
                gi_enabled,
                has_fog,
            );
            let compiled = graph_builder.compile();
            if need_transient_pool {
                self.transient_pool.sync_with_graph(device, &compiled);
            } else if self.transient_pool.allocated_count() > 0 {
                self.transient_pool.clear();
            }
            let t_sig = (
                self.output_target.width,
                self.output_target.height,
                self.transient_pool.allocated_count(),
            );
            if t_sig != self.last_transient_sig {
                self.last_transient_sig = t_sig;
                self.cached_post_bgs.clear();
                self.cached_post_linear_bgs.clear();
                self.cached_plane_color_bgs.clear();
                self.cached_color_filter_bgs.clear();
            }
            self.cached_compiled_graph = Some(compiled);
            self.cached_graph_key = Some(graph_key);
        } else if !need_transient_pool && self.transient_pool.allocated_count() > 0 {
            self.transient_pool.clear();
            self.last_transient_sig = (self.output_target.width, self.output_target.height, 0);
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
            self.cached_plane_color_bgs.clear();
            self.cached_color_filter_bgs.clear();
        }

        let has_game_color_plate = needs_plane_pipeline && self.has_game_plate;
        // Split world vs HUD/screen sprites whenever world-only post FX (GI / GPU 2D DDA Fog)
        // are active and the game does not already isolate world rendering inside a paired
        // `*Game rendering plate` + `*Non-Game rendering plate` pair.
        let split_world_hud =
            (gi_enabled || has_fog || settings.post_enabled()) && !has_game_color_plate;

        // 11. Pack visible sprites, maptext, sprite particles & departing edge into contiguous GPU buffers!
        self.pack_frame_sprites(
            device,
            queue,
            camera,
            assets,
            logical.raw(),
            now_ms,
            time_ds,
            needs_plane_pipeline,
            split_world_hud,
            use_direct_cached_departing,
        );

        // 11b. Mid-frame Mega-Atlas eviction consistency guard:
        //      `queue.write_texture` flushes before this frame's render passes, so if a dynamic/sliced/
        //      maptext/particle upload evicted an atlas layer referenced by an earlier instance in
        //      `scratch_instances`, selectively invalidate ONLY the evicted layer(s) and re-resolve!
        let frame_evicted = self.mega_atlas.evictions() != evictions_after_static
            || self.mega_atlas.ephemeral_evictions() != eph_evictions_after_static;
        if frame_evicted {
            if self.has_stale_packed_instance() {
                let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
                self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
                let resolved_incrementally = !evicted_all
                    && self.resolve_unresolved_static_ops(device, queue, assets, assets_rev);
                if !resolved_incrementally {
                    self.prepared_static_dirty = true;
                    self.rebuild_prepared_static(device, queue, assets, assets_rev, Some(camera));
                }
                rendered_maptext_rev = self.prepare_frame_maptext(
                    device,
                    queue,
                    camera,
                    now_ms,
                    maptext_dpr,
                    use_cached_departing,
                );
                sprite_particles_active = self.prepare_frame_sprite_particles(
                    device, queue, camera, assets, now_ms, time_ds,
                );
                self.pack_frame_sprites(
                    device,
                    queue,
                    camera,
                    assets,
                    logical.raw(),
                    now_ms,
                    time_ds,
                    needs_plane_pipeline,
                    split_world_hud,
                    use_direct_cached_departing,
                );
                // Hard safety net: if a single pathological frame's working set exceeded `max_layers`
                // even after retry, neutralize any evicted instance to the transparent fallback tile
                // rather than letting the GPU sample unrelated sprite texels from a reused layer.
                if self.neutralize_stale_packed_instances() {
                    self.prepared_static_dirty = true;
                }
            }
            if self.mega_atlas.evictions() != self.last_atlas_evictions {
                let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
                self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
                if evicted_all || !self.unresolved_static_indices.is_empty() {
                    self.prepared_static_dirty = true;
                } else {
                    // Only off-screen sheets from a previous room were evicted; zero live static
                    // ops were affected so no next-frame full rebuild is required!
                    self.last_atlas_evictions = self.mega_atlas.evictions();
                }
            }
        }

        if needs_plane_pipeline {
            self.inline_simple_sprite_targets();
        }

        // Grow persistent GPU storage buffers only if needed (zero per-frame allocations!).
        self.ensure_storage_capacities(
            device,
            self.scratch_instances.len().max(1),
            self.scratch_cms.len().max(1),
        );
        if !self.scratch_instances.is_empty() {
            queue.write_buffer(
                &self.instance_buf,
                0,
                bytemuck::cast_slice(&self.scratch_instances),
            );
        }
        queue.write_buffer(
            &self.color_matrix_buf,
            0,
            bytemuck::cast_slice(&self.scratch_cms),
        );

        // 12. Compute GPU particle simulation pass ONLY for synthetic `extras.extra_emitters`
        //     (BYOND view particles already live in exact plane/layer order via `sprite_particles`!).
        let dt = extras.map_or(1.0 / 60.0, |ex| ex.dt.clamp(0.001, 0.05));
        let gpu_particles_active = if has_gpu_compute_particles {
            let shader = &self.shader_module;
            let particles = self
                .particles
                .get_or_insert_with(|| GpuParticleSystem::new(device, shader, TARGET_FORMAT));
            let active = particles.simulate(
                queue,
                encoder,
                &emitters,
                logical.raw(),
                cam_off.raw(),
                dt,
                (now_ms * 0.001) as f32,
            );
            if active > 0 {
                self.record_compute_pass();
            }
            active
        } else {
            0
        };
        let total_particles_active = gpu_particles_active.saturating_add(sprite_particles_active);

        let mut draw_calls = 0usize;
        let mut sprite_draw_calls = 0usize;
        let mut post_slot_cursor = 0usize;
        let mut color_slot_cursor = 0usize;
        // Analytical Sharp-Bilinear Pixel-Art AA in `fs_sprite_atlas` / `fs_transformed_relay`
        // works across ALL presets whenever `anti_aliasing` is enabled (zero blurry bilinear).
        let use_linear = use_pixel_aa;

        let mut rc_encode_ms = 0.0f32;
        let mut fog_active = false;
        let mut world_fx_applied = false;

        let mut scene_src_key: BgTexKey = if needs_plane_pipeline {
            // ── Zero-Waste Hardware-Blended SS13 Multi-Plane + Group + 14-Filter Compositor ──
            // Applies GI & GPU 2D DDA strictly onto the WORLD plate BEFORE HUD / screen planes!
            let (out_key, fx_done, mp_rc_ms, mp_fog) = self.execute_multi_plane_ss13(
                device,
                queue,
                encoder,
                view,
                camera,
                assets,
                settings,
                logical.raw(),
                now_ms,
                extras,
                use_linear,
                gi_enabled,
                has_fog,
                gpu_particles_active,
                &mut post_slot_cursor,
                &mut color_slot_cursor,
                &mut draw_calls,
                &mut sprite_draw_calls,
            );
            world_fx_applied = fx_done;
            rc_encode_ms = mp_rc_ms;
            fog_active = mp_fog;
            out_key
        } else {
            // ── Fast Path: Single-Pass 1-Draw-Call Mega-Atlas Sprites + 1-Draw-Call GPU Compute Particles ──
            let need_post_stage = gi_enabled || has_fog;
            let scene_slot_idx = if need_post_stage {
                self.cached_compiled_graph
                    .as_ref()
                    .and_then(|cg| {
                        cg.execution_order.iter().find_map(|p| {
                            if matches!(
                                p.kind,
                                PassKind::RadianceCascadesGi { .. } | PassKind::FogOfWar
                            ) {
                                p.reads.first().and_then(|r| cg.slot_for(*r))
                            } else {
                                None
                            }
                        })
                    })
                    .or(if self.transient_pool.allocated_count() > 0 {
                        Some(0)
                    } else {
                        None
                    })
            } else {
                None
            };

            {
                let scene_view = scene_slot_idx
                    .and_then(|s| self.transient_pool.slot_view(s))
                    .unwrap_or(&self.output_target.view);

                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_mega_atlas_scene_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });

                if !self.scratch_blend_runs.is_empty() {
                    rpass.set_bind_group(0, &self.atlas_scene_bg, &[]);
                    let mut cur_linear: Option<bool> = None;
                    for (bucket, range) in &self.scratch_blend_runs {
                        let force_nearest = (*bucket & BLEND_BUCKET_FORCE_NEAREST) != 0;
                        let pipe_idx = (*bucket & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                        let want_linear = use_linear && !force_nearest;
                        if cur_linear != Some(want_linear) {
                            rpass.set_bind_group(1, self.mega_atlas.bind_group(want_linear), &[]);
                            cur_linear = Some(want_linear);
                        }
                        rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                        rpass.draw(0..6, range.clone());
                        draw_calls += 1;
                        sprite_draw_calls += 1;
                    }
                }

                if gpu_particles_active > 0
                    && self
                        .particles
                        .as_ref()
                        .is_some_and(|p| p.render_in_pass(&mut rpass))
                {
                    draw_calls += 1;
                }
            }
            self.record_render_pass();

            match scene_slot_idx {
                Some(s) => BgTexKey::Transient(s),
                None => BgTexKey::Output,
            }
        };

        // ── Render Pass B: Optional 2D Radiance Cascades Global Illumination (single-pass fallback) ──
        if gi_enabled && !world_fx_applied {
            let rc_t0 = Instant::now();
            let grid = self.radiance_grid(view, camera, extras, now_ms, settings);

            let current_transient = match scene_src_key {
                BgTexKey::Transient(s) => Some(s),
                _ => None,
            };
            let dst_slot = if has_fog {
                self.cached_compiled_graph
                    .as_ref()
                    .and_then(|cg| {
                        cg.execution_order.iter().find_map(|p| {
                            if matches!(p.kind, PassKind::RadianceCascadesGi { .. }) {
                                p.writes.first().and_then(|w| cg.slot_for(*w))
                            } else {
                                None
                            }
                        })
                    })
                    .filter(|&s| Some(s) != current_transient)
            } else {
                None
            };

            let dst_key = match dst_slot {
                Some(s) => BgTexKey::Transient(s),
                None => BgTexKey::Output,
            };
            let src_view = resolve_view_from(
                &self.plane_targets,
                &self.transient_pool,
                &self.output_target,
                scene_src_key,
            );
            let dst_view = resolve_view_from(
                &self.plane_targets,
                &self.transient_pool,
                &self.output_target,
                dst_key,
            );

            let shader = &self.shader_module;
            let rc_pass = self
                .radiance_cascades
                .get_or_insert_with(|| RadianceCascadesPass::new(device, shader, TARGET_FORMAT));
            let (reused, rc_passes) = rc_pass.execute_with_scene_counted(
                device,
                queue,
                encoder,
                &grid,
                src_view,
                dst_view,
                None,
                None,
                true,
                logical.raw(),
                settings.gi_intensity,
            );
            self.reuse_static_gi = reused;
            self.record_passes(rc_passes);
            self.rc_grid.cached = Some(grid);
            draw_calls += 1;
            scene_src_key = dst_key;
            rc_encode_ms = rc_t0.elapsed().as_secs_f32() * 1000.0;
        }

        if !needs_plane_pipeline && settings.post_enabled() {
            self.ensure_plane_targets(device, 1);
            let dst = if has_fog || scene_src_key == BgTexKey::Output {
                BgTexKey::PlaneTarget(0)
            } else {
                BgTexKey::Output
            };
            self.world_post(
                device,
                queue,
                encoder,
                settings,
                logical.raw(),
                scene_src_key,
                None,
                dst,
                &mut post_slot_cursor,
                &mut draw_calls,
            );
            scene_src_key = dst;
            if !has_fog && dst != BgTexKey::Output {
                let pipe = self.composite_pipeline.clone();
                self.draw_fx(
                    device,
                    queue,
                    encoder,
                    &pipe,
                    dst,
                    dst,
                    BgTexKey::Output,
                    PostUniformRaw {
                        logical_size: logical.raw(),
                        offset_xy: [0.; 2],
                        p0: [COMPOSITE_MODE_DIRECT_COPY, 1., 0., 0.],
                        p1: [0.; 4],
                        color: [1.; 4],
                    },
                    false,
                    &mut post_slot_cursor,
                    &mut draw_calls,
                );
            }
        }
        // ── Render Pass C: Fast 2-Pass 2D DDA Fog-of-War (single-pass fallback, smooth sub-pixel eye!) ──
        if !world_fx_applied && has_fog {
            let eye_tile = camera.eye_grid_pos(now_ms);
            if self.encode_two_pass_fog(
                device,
                queue,
                encoder,
                scene_src_key,
                BgTexKey::Output,
                wgpu::LoadOp::Load,
                logical.raw(),
                q_cam,
                eye_tile,
                &mut post_slot_cursor,
                &mut draw_calls,
            ) {
                fog_active = true;
            }
        }

        // ── Render Pass D: Composite separated HUD / screen sprites strictly ON TOP of world FX ──
        if !self.scratch_hud_blend_runs.is_empty() {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_hud_overlay_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.output_target.view,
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
            rpass.set_bind_group(0, &self.atlas_scene_bg, &[]);
            let mut cur_linear: Option<bool> = None;
            for (bucket, range) in &self.scratch_hud_blend_runs {
                let force_nearest = (*bucket & BLEND_BUCKET_FORCE_NEAREST) != 0;
                let pipe_idx = (*bucket & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                let want_linear = use_linear && !force_nearest;
                if cur_linear != Some(want_linear) {
                    rpass.set_bind_group(1, self.mega_atlas.bind_group(want_linear), &[]);
                    cur_linear = Some(want_linear);
                }
                rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                rpass.draw(0..6, range.clone());
                draw_calls += 1;
                sprite_draw_calls += 1;
            }
            drop(rpass);
            self.record_render_pass();
        }

        // 13. Flush all staged post & plane-color uniform slots in ONE single write_buffer each!
        self.flush_uniform_slots(queue, post_slot_cursor, color_slot_cursor);

        // 14. Update static-frame skip cache signature & telemetry!
        // Re-evaluate `dynamic_anim_hash` if step 7 just uploaded a dynamic atom's icon sheet
        // for the first time so the very next stationary frame hits the skip cache immediately.
        let final_dynamic_anim_hash = if dynamic_anim_hash.is_some() {
            dynamic_anim_hash
        } else if self.incoming_view_rev != 0 && !frame_evicted && !self.prepared_static_dirty {
            self.compute_dynamic_anim_hash(camera, now_ms, time_ds, world_time)
        } else {
            None
        };
        if self.incoming_view_rev != 0
            && !frame_evicted
            && !self.prepared_static_dirty
            && final_dynamic_anim_hash.is_some()
            && !self.sprite_particles.needs_step_or_live(now_ms)
            && !extras_has_work
            && !camera.has_active_glides(now_ms)
            && !camera.has_active_client_anim(world_time)
        {
            let mut updated_sig = cur_frame_sig;
            updated_sig.atlas_rev = self.mega_atlas.revision();
            updated_sig.maptext_rev = rendered_maptext_rev;
            self.last_frame_sig = Some(updated_sig);
            self.last_dmi_frame_hash = dmi_frame_hash;
            self.last_dynamic_anim_hash = final_dynamic_anim_hash;
        } else {
            self.last_frame_sig = None;
            self.last_dynamic_anim_hash = None;
        }

        let atlas_stats = self.mega_atlas.stats();
        let graph_stats = self
            .cached_compiled_graph
            .as_ref()
            .map(|g| g.stats.clone())
            .unwrap_or_default();
        let total_planes = self.scratch_planes_seen.len();
        self.telemetry = RenderTelemetry {
            draw_calls,
            sprite_draw_calls,
            sprite_instances: self.scratch_instances.len(),
            uploaded_textures: atlas_stats.entries,
            active_planes: total_planes,
            plane_target_count: self.plane_targets.len(),
            fog_enabled: fog_active,
            physical_size: (self.output_target.width, self.output_target.height),
            logical_size: (logical.x.get(), logical.y.get()),
            gpu_particles_active: total_particles_active,
            radiance_cascades_enabled: gi_enabled,
            radiance_cascades_ms: rc_encode_ms,
            radiance_cache_hit: self.reuse_static_gi,
            render_graph: graph_stats,
            atlas_evictions: atlas_stats.evictions,
            mega_atlas: atlas_stats,
            frame_cache_hit: false,
        };
    }

    /// Partition `view` once per 20Hz revision into static pre-resolvable ops vs dynamic
    /// animated/flicked atoms, plane masters, maptext, particle anchors, and optional Fog-of-War grid.
    ///
    /// Reuses flattened `StaticOpEntry` templates (and their pre-baked GPU sprite cells!) across
    /// adjacent 1-tile steps for ~93% unchanged world atoms and ~100% unchanged HUD screen objects.
    fn rebuild_view_partition(
        &mut self,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        fog_of_war: bool,
        cur_flick_rev: u64,
    ) {
        let cap = view.map_or(64, |v| v.atoms.len().saturating_mul(2) + v.screen.len());
        let mut static_ops: Vec<StaticOpEntry> = Vec::with_capacity(cap);
        let mut maptext: Vec<MaptextOp> = Vec::new();
        let mut particle_anchors: Vec<ParticleAnchorEntry> = Vec::new();
        let mut dynamic_atoms: Vec<DynamicAtomEntry> = Vec::new();
        let mut base_masters: HashMap<i32, Arc<PlaneMasterInfo>> = HashMap::new();
        let mut anim_masters: Vec<(i32, Arc<App>)> = Vec::new();
        let mut seq = 1u64;
        let mut has_view_particles = false;
        let view_pipeline = view.map_or(true, |v| v.pipeline);
        let side_map = match self.map_format {
            Some(fmt) => fmt == SIDE_MAP,
            None => view.is_some_and(infer_side_map),
        };
        self.cached_side_map = side_map;

        self.static_atom_cache.begin_view_rebuild();
        let has_any_flicks = self.anim.has_any_flicks();

        let fog_grid: Option<FogGrid> = if let Some(v) = view {
            let eye_or_mob = v.eye_id.or(v.mob_id);
            // Index only visible world atoms with custom static/animated alpha so non-override
            // `client.images` without `RESET_ALPHA` inherit their `loc`'s live alpha (BYOND).
            let mut loc_apps: HashMap<u64, Arc<App>> = HashMap::new();
            for atom in &v.atoms {
                if atom.loc.is_none()
                    && (atom.app.a.is_some()
                        || app_has_root_alpha_tracks(&atom.app)
                        || self.anim.has_standalone_for(atom.id))
                {
                    loc_apps.insert(atom.id, Arc::clone(&atom.app));
                }
            }
            for atom in &v.atoms {
                let is_glide_dynamic = side_map
                    && (camera.has_vertical_glide(atom.id)
                        || eye_or_mob == Some(atom.id)
                        || v.eye_mount == Some(atom.id));
                let has_override = (has_any_flicks && self.anim.has_flick_for(atom.id))
                    || self.anim.has_standalone_for(atom.id);
                let loc_app = atom
                    .loc
                    .filter(|_| (atom.app.f.unwrap_or(0) & RESET_ALPHA) == 0)
                    .and_then(|lid| loc_apps.get(&lid));
                let loc_alpha_dynamic = loc_app.is_some_and(|la| {
                    app_has_root_alpha_tracks(la)
                        || atom.loc.is_some_and(|lid| self.anim.has_standalone_for(lid))
                });
                let static_inherited_alpha = if !loc_alpha_dynamic {
                    loc_app.map_or(1.0, |la| la.a.unwrap_or(255.0).clamp(0.0, 255.0) / 255.0)
                } else {
                    1.0
                };

                if !is_glide_dynamic && !has_override && !loc_alpha_dynamic {
                    let key = StaticAtomCacheKey::from_atom(atom, side_map, static_inherited_alpha);
                    if let Some(had_pa) = self.static_atom_cache.try_reuse_atom(
                        key,
                        &mut seq,
                        &mut static_ops,
                        &mut maptext,
                        &mut particle_anchors,
                    ) {
                        if had_pa {
                            has_view_particles = true;
                        }
                        continue;
                    }
                    if !app_has_any_tracks(&atom.app) {
                        let had_pa = self.static_atom_cache.flatten_and_cache_atom(
                            atom,
                            key,
                            side_map,
                            static_inherited_alpha,
                            &mut seq,
                            &mut static_ops,
                            &mut maptext,
                            &mut particle_anchors,
                        );
                        if had_pa {
                            has_view_particles = true;
                        }
                        continue;
                    }
                }

                // Dynamic atom path (animated tracks, loc alpha animation, active flick/standalone, or SIDE_MAP vertical glide).
                if let Some(p) = &atom.app.particles {
                    has_view_particles = true;
                    collect_particle_anchors(
                        atom,
                        None,
                        seq,
                        p,
                        side_map,
                        &mut particle_anchors,
                    );
                } else {
                    let before_pa = particle_anchors.len();
                    collect_nested_particle_anchors(
                        atom,
                        None,
                        seq,
                        side_map,
                        &mut particle_anchors,
                    );
                    if particle_anchors.len() > before_pa {
                        has_view_particles = true;
                    }
                }
                let is_anim_dynamic =
                    has_override || loc_alpha_dynamic || app_has_any_tracks(&atom.app);
                let base_seq = seq;
                seq += 1024;
                dynamic_atoms.push(DynamicAtomEntry {
                    atom: atom.clone(),
                    abs: None,
                    base_seq,
                    loc_app: loc_app.cloned(),
                    glide_only: !is_anim_dynamic,
                });
            }

            let cols = 2 * v.rx + 1;
            let rows = 2 * v.ry + 1;
            for scr in &v.screen {
                if is_secondary_map_screen_loc(&scr.screen_loc) {
                    continue;
                }
                let flags = scr.app.f.unwrap_or(0);
                if (flags & PLANE_MASTER) != 0 {
                    let plane_id = scr.app.p.unwrap_or(0);
                    let alpha = (scr.app.a.unwrap_or(255.0) / 255.0).clamp(0.0, 1.0);
                    let blend_mode = scr.app.b.unwrap_or(0);
                    let color = scr.app.c.as_ref().and_then(parse_color);
                    let render_target = scr.app.rt.clone().filter(|s| !s.is_empty());
                    let filters = scr.app.filters.clone().unwrap_or_default();
                    base_masters.insert(
                        plane_id,
                        Arc::new(PlaneMasterInfo {
                            plane_id,
                            transform: scr.app.tr,
                            alpha,
                            blend_mode,
                            color,
                            render_target,
                            filters,
                        }),
                    );
                    let has_filter_anim = scr.app.filters.as_ref().is_some_and(|fs| {
                        fs.iter().any(|f| f.an.as_ref().is_some_and(|t| !t.is_empty()))
                    });
                    if scr.app.an.as_ref().is_some_and(|t| !t.is_empty()) || has_filter_anim {
                        anim_masters.push((plane_id, Arc::clone(&scr.app)));
                    }

                    // Plane masters can host weather/visual holders in vis_contents / overlays / underlays.
                    let has_carrier = scr.app.o.as_ref().is_some_and(|l| !l.is_empty())
                        || scr.app.u.as_ref().is_some_and(|l| !l.is_empty())
                        || scr.app.particles.is_some();
                    if has_carrier {
                        let key = StaticScreenCacheKey::from_screen(scr, cols, rows, true, plane_id);
                        if let Some(had_pa) = self.static_atom_cache.try_reuse_screen(
                            key,
                            &mut seq,
                            &mut static_ops,
                            &mut maptext,
                            &mut particle_anchors,
                        ) {
                            if had_pa {
                                has_view_particles = true;
                            }
                            continue;
                        }
                        let carrier_app = Arc::new(App {
                            p: Some(plane_id),
                            x: scr.app.x,
                            y: scr.app.y,
                            w: scr.app.w,
                            z: scr.app.z,
                            o: scr.app.o.clone(),
                            u: scr.app.u.clone(),
                            particles: scr.app.particles.clone(),
                            ..Default::default()
                        });
                        let carrier_dynamic = app_has_any_tracks(&carrier_app);
                        let loc_spec = if scr.screen_loc.trim().is_empty() {
                            "CENTER,CENTER"
                        } else {
                            &scr.screen_loc
                        };
                        let positions = parse_screen_positions(loc_spec, cols, rows);
                        if !carrier_dynamic {
                            let had_pa = self.static_atom_cache.flatten_and_cache_screen(
                                scr,
                                &carrier_app,
                                &positions,
                                Some(plane_id),
                                true,
                                key,
                                &mut seq,
                                &mut static_ops,
                                &mut maptext,
                                &mut particle_anchors,
                            );
                            if had_pa {
                                has_view_particles = true;
                            }
                        } else {
                            for abs in positions {
                                let fake_atom = AtomRow {
                                    id: scr.id,
                                    x: 0,
                                    y: 0,
                                    rank: 2,
                                    name: scr.name.clone(),
                                    app: Arc::clone(&carrier_app),
                                    glide: None,
                                    loc: None,
                                    anchor_x: None,
                                    anchor_y: None,
                                    loc_mouse: None,
                                    loc_plane: Some(plane_id),
                                };
                                let before_pa = particle_anchors.len();
                                if let Some(p) = &carrier_app.particles {
                                    collect_particle_anchors(
                                        &fake_atom,
                                        Some(abs),
                                        seq,
                                        p,
                                        false,
                                        &mut particle_anchors,
                                    );
                                }
                                collect_nested_particle_anchors(
                                    &fake_atom,
                                    Some(abs),
                                    seq,
                                    false,
                                    &mut particle_anchors,
                                );
                                if particle_anchors.len() > before_pa {
                                    for pa in &mut particle_anchors[before_pa..] {
                                        pa.world_camera_locked = true;
                                    }
                                    has_view_particles = true;
                                }
                                let base_seq = seq;
                                seq += 1024;
                                dynamic_atoms.push(DynamicAtomEntry {
                                    atom: fake_atom,
                                    abs: Some(abs),
                                    base_seq,
                                    loc_app: None,
                                    glide_only: false,
                                });
                            }
                        }
                    }
                    continue;
                }

                let has_override = (has_any_flicks && self.anim.has_flick_for(scr.id))
                    || self.anim.has_standalone_for(scr.id);
                let screen_key = StaticScreenCacheKey::from_screen(scr, cols, rows, false, 0);
                if !has_override {
                    if let Some(had_pa) = self.static_atom_cache.try_reuse_screen(
                        screen_key,
                        &mut seq,
                        &mut static_ops,
                        &mut maptext,
                        &mut particle_anchors,
                    ) {
                        if had_pa {
                            has_view_particles = true;
                        }
                        continue;
                    }
                }

                let positions = parse_screen_positions(&scr.screen_loc, cols, rows);
                if positions.is_empty() {
                    continue;
                }
                // P0 FIX: Server omits `"p"` when `plane == 0` (`server/src/appearance.rs:1161-1168`).
                // Keep omitted `p` at BYOND default plane 0 instead of hijacking to HUD_PLANE (40)!
                let screen_app = Arc::clone(&scr.app);
                let is_dynamic = has_override || app_has_any_tracks(&screen_app);
                if !is_dynamic {
                    let had_pa = self.static_atom_cache.flatten_and_cache_screen(
                        scr,
                        &screen_app,
                        &positions,
                        None,
                        false,
                        screen_key,
                        &mut seq,
                        &mut static_ops,
                        &mut maptext,
                        &mut particle_anchors,
                    );
                    if had_pa {
                        has_view_particles = true;
                    }
                } else {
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
                        };
                        let before_pa = particle_anchors.len();
                        if let Some(p) = &screen_app.particles {
                            collect_particle_anchors(
                                &fake_atom,
                                Some(abs),
                                seq,
                                p,
                                false,
                                &mut particle_anchors,
                            );
                        }
                        collect_nested_particle_anchors(
                            &fake_atom,
                            Some(abs),
                            seq,
                            false,
                            &mut particle_anchors,
                        );
                        if particle_anchors.len() > before_pa {
                            has_view_particles = true;
                        }
                        let base_seq = seq;
                        seq += 1024;
                        dynamic_atoms.push(DynamicAtomEntry {
                            atom: fake_atom,
                            abs: Some(abs),
                            base_seq,
                            loc_app: None,
                            glide_only: false,
                        });
                    }
                }
            }

            if fog_of_war {
                let solid = v.solid_mask();
                build_fog_grid(
                    v.sight_shade.as_deref(),
                    v.sight_opaque.as_deref().or(solid.as_deref()),
                    solid.as_deref(),
                    v.rx,
                    v.ry,
                )
            } else {
                None
            }
        } else {
            None
        };

        self.static_atom_cache.finish_view_rebuild();
        self.cached_sight_flags = view.map_or(0, |v| v.sight_flags);

        let ordered_static = order_grouped_static_ops(static_ops, !side_map);
        let plane_specs = extract_plane_specs(&ordered_static, &base_masters);
        let has_static_relays = ordered_static.iter().any(|op| op.source.is_some());
        let has_static_groups_or_targets = ordered_static.iter().any(|op| {
            op.group_anchor
                || op.target.is_some()
                || op.filters.as_ref().is_some_and(|f| !f.is_empty())
        });

        self.cached_static_ops = ordered_static;
        self.cached_static_maptext = maptext;
        self.cached_particle_anchors = particle_anchors;
        self.cached_dynamic_atoms = dynamic_atoms;
        let targets = &mut self.mp_scratch.target_to_plane;
        targets.clear();
        targets.extend(
            base_masters
                .values()
                .filter_map(|m| m.render_target.as_ref().map(|rt| (rt.clone(), m.plane_id))),
        );
        self.has_game_plate = targets
            .keys()
            .any(|t| is_game_color_plate(Some(t.as_str()), targets));
        // Plate selection only reads target names and alpha. Rebuild once per view.
        let plates = &mut self.mp_scratch.plate_masters;
        plates.clear();
        if self.has_game_plate {
            plates.extend(base_masters.iter().map(|(&p, m)| {
                (
                    p,
                    PlateMasterInfo {
                        rt: m.render_target.clone(),
                        alpha: m.alpha,
                        ..Default::default()
                    },
                )
            }));
        }
        self.cached_base_plane_masters = base_masters.clone();
        self.cached_anim_plane_masters = anim_masters;
        self.cached_plane_masters = base_masters;
        self.cached_plane_specs = plane_specs;
        if self.cached_fog_grid != fog_grid {
            self.cached_fog_grid = fog_grid;
            self.fog_data_rev = self.fog_data_rev.wrapping_add(1).max(1);
        }
        self.cached_view_pipeline = view_pipeline;
        self.cached_has_view_particles = has_view_particles;
        self.cached_has_static_relays = has_static_relays;
        self.cached_has_static_groups_or_targets = has_static_groups_or_targets;
        self.cached_view_rev = self.incoming_view_rev;
        self.cached_flick_rev = cur_flick_rev;
        self.cached_fog_setting = fog_of_war;
        self.cached_departing_key = None;
        self.cached_static_departing_ops.clear();
        self.cached_static_departing_keys.clear();
        self.cached_static_departing_maptext.clear();
        self.cached_dynamic_departing_atoms.clear();
        self.prepared_static_dirty = true;
        if self.scratch_plane_items.len() > 256 {
            self.scratch_plane_items.clear();
        } else {
            for items in self.scratch_plane_items.values_mut() {
                items.clear();
            }
        }
        self.cached_graph_key = None;
        self.mp_scratch.dag_cache_key = None;
        self.mp_scratch.dag_cached_plan = None;
        self.last_frame_sig = None;
        self.last_dynamic_anim_hash = None;
    }

    /// Touch every active static & previous-frame atlas layer in O(<= 64) so visible sprites,
    /// sliced mega-DMI cells, particles, and maptext stay warm in Mega-Atlas LRU.
    #[inline]
    fn touch_active_atlas_layers(&mut self) {
        for &layer in &self.prepared_used_layers {
            self.mega_atlas.touch_layer(layer, self.frame_id);
        }
        let mut mask = self.last_frame_used_layers_mask;
        while mask != 0 {
            let layer = mask.trailing_zeros();
            self.mega_atlas.touch_layer(layer, self.frame_id);
            mask &= mask - 1;
        }
    }

    /// Returns `true` if any packed `SpriteInstanceCompact` references an atlas layer whose page
    /// generation changed (evicted/reused) after that instance's UV region was resolved.
    fn has_stale_packed_instance(&self) -> bool {
        debug_assert_eq!(self.scratch_instances.len(), self.scratch_instance_gens.len());
        self.scratch_instances
            .iter()
            .zip(self.scratch_instance_gens.iter())
            .any(|(inst, &page_gen)| page_gen != self.mega_atlas.layer_generation(inst.atlas_layer))
    }

    /// Last-resort safety net: replace any packed instance pointing at an evicted layer with the
    /// transparent layer-0 fallback tile so the GPU can never sample unrelated sprite texels.
    fn neutralize_stale_packed_instances(&mut self) -> bool {
        let fb = self.mega_atlas.fallback_region();
        let fb_uv = [fb.u0, fb.v0, fb.u1, fb.v1];
        let fb_gen = self.mega_atlas.layer_generation(fb.layer);
        let mut neutralized = false;
        for (inst, page_gen) in self
            .scratch_instances
            .iter_mut()
            .zip(self.scratch_instance_gens.iter_mut())
        {
            if *page_gen != self.mega_atlas.layer_generation(inst.atlas_layer) {
                inst.atlas_layer = fb.layer;
                inst.uv_rect = fb_uv;
                *page_gen = fb_gen;
                neutralized = true;
            }
        }
        neutralized
    }

    /// Selectively purge ONLY `ResolvedSheet`, `icon_to_sheet`, `sliced_cell_cache`, and
    /// `prepared_static_ops` entries belonging to evicted Mega-Atlas layer(s) instead of
    /// nuking 100% of resident atlas metadata on every LRU eviction!
    fn invalidate_evicted_atlas_layers(&mut self, evicted_all: bool, evicted_mask: u64) {
        if evicted_all {
            self.icon_to_sheet.clear();
            self.resolved_sheets.clear();
            self.free_sheet_slots.clear();
            self.baked_cell_cache.clear();
            self.mp_scratch.sliced_cell_cache.clear();
            self.fallback_particle_dot_uploaded = false;
            self.prepared_static_dirty = true;
            return;
        }
        let atlas = &self.mega_atlas;
        let is_evicted_layer = |layer: u32, layer_gen: u64| -> bool {
            (layer < 64 && (evicted_mask & (1u64 << layer)) != 0)
                || atlas.layer_generation(layer) != layer_gen
        };

        // 1. Purge only sliced cells & pre-baked cells residing on evicted layer(s).
        self.mp_scratch
            .sliced_cell_cache
            .retain(|_, (reg, layer_gen)| !is_evicted_layer(reg.layer, *layer_gen));
        self.baked_cell_cache
            .retain(|_, b| b.is_empty || b.oversized_sheet || !is_evicted_layer(b.atlas_layer, b.atlas_gen));

        // 2. Purge only non-sliced sheets residing on evicted layer(s) from `icon_to_sheet`,
        //    recycling their `resolved_sheets` slot indices without shifting unaffected sheets.
        let resolved = &self.resolved_sheets;
        let free_slots = &mut self.free_sheet_slots;
        self.icon_to_sheet.retain(|_, &mut idx| {
            let entry = &resolved[idx];
            if !entry.sliced && is_evicted_layer(entry.region.layer, entry.region_gen) {
                free_slots.push(idx);
                false
            } else {
                true
            }
        });

        // 3. Re-check fallback particle dot only if it was evicted.
        if self.fallback_particle_dot_uploaded
            && self.mega_atlas.peek(FALLBACK_PARTICLE_DOT_KEY).is_none()
        {
            self.fallback_particle_dot_uploaded = false;
        }

        // 4. Mark ONLY `prepared_static_ops` entries on evicted layer(s) as `PendingSprite`
        //    so unaffected ops (~95% of the scene) stay untouched!
        let mut invalidated_any_anim = false;
        for (idx, op) in self.prepared_static_ops.iter_mut().enumerate() {
            if let PreparedStaticKind::Sprite {
                cached_op_idx,
                atlas_layer,
                atlas_gen,
                group,
                oversized_sheet: false,
                ..
            } = &op.kind
            {
                if is_evicted_layer(*atlas_layer, *atlas_gen) {
                    let c_idx = *cached_op_idx;
                    let grp = *group;
                    op.kind = PreparedStaticKind::PendingSprite {
                        cached_op_idx: c_idx,
                        group: grp,
                    };
                    if !self.unresolved_static_indices.contains(&idx) {
                        self.unresolved_static_indices.push(idx);
                    }
                    invalidated_any_anim = true;
                }
            }
        }
        if invalidated_any_anim {
            let ops_ref = &self.prepared_static_ops;
            self.prepared_dmi_anim_indices
                .retain(|&idx| matches!(ops_ref.get(idx).map(|o| &o.kind), Some(PreparedStaticKind::Sprite { .. })));
            self.last_frame_sig = None;
            self.last_dynamic_anim_hash = None;
        }
        if evicted_mask != 0 {
            self.prepared_used_layers
                .retain(|&layer| layer >= 64 || (evicted_mask & (1u64 << layer)) == 0);
        }
    }

    /// Resolve an icon path into `self.resolved_sheets`.
    /// Sheets exceeding the Mega-Atlas max sprite dim (`>2046px`) OR large sparse multi-state
    /// mega-DMIs (`>512px`, `>=12` states, `>=64` frames, cell `<=128px`) are marked `sliced = true`
    /// and upload only visible cells on demand via `ensure_uploaded_subrect`, saving 5x–10x VRAM!
    fn resolve_sheet_index(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        icon: &str,
    ) -> Option<usize> {
        if let Some(&idx) = self.icon_to_sheet.get(icon) {
            if !self.resolved_sheets[idx].sliced {
                let cached_region = self.resolved_sheets[idx].region;
                let cached_gen = self.resolved_sheets[idx].region_gen;
                match self.mega_atlas.get_region(icon, self.frame_id) {
                    Some(live_region) => {
                        let live_gen = self.mega_atlas.layer_generation(live_region.layer);
                        if live_region != cached_region || live_gen != cached_gen {
                            self.resolved_sheets[idx].region = live_region;
                            self.resolved_sheets[idx].region_gen = live_gen;
                            self.prepared_static_dirty = true;
                        }
                    }
                    None => {
                        let sheet = assets.get_or_request(icon)?;
                        let new_region = self.mega_atlas.ensure_uploaded(
                            device,
                            queue,
                            &self.atlas_tex_bgl,
                            &self.nearest_sampler,
                            &self.linear_sampler,
                            icon,
                            sheet.width,
                            sheet.height,
                            &sheet.rgba,
                            self.frame_id,
                        );
                        let new_gen = self.mega_atlas.layer_generation(new_region.layer);
                        self.resolved_sheets[idx].region = new_region;
                        self.resolved_sheets[idx].region_gen = new_gen;
                        self.prepared_static_dirty = true;
                    }
                }
            }
            return Some(idx);
        }
        let sheet = assets.get_or_request(icon)?;
        let max_dim = self.mega_atlas.max_sprite_dim();
        let has_valid_dmi_cells = !sheet.meta.states.is_empty()
            && sheet.meta.width > 0
            && sheet.meta.height > 0
            && sheet.meta.width <= max_dim
            && sheet.meta.height <= max_dim;
        let oversized = (sheet.width > max_dim || sheet.height > max_dim) && has_valid_dmi_cells;
        let sparse_mega_dmi = if self.memory_tier == GpuMemoryTier::Low {
            has_valid_dmi_cells
                && (sheet.width > 256 || sheet.height > 256)
                && sheet.meta.states.len() >= 8
                && sheet.meta.total_frames >= 32
                && sheet.meta.width <= 128
                && sheet.meta.height <= 128
        } else {
            has_valid_dmi_cells
                && (sheet.width > 512 || sheet.height > 512)
                && sheet.meta.states.len() >= 12
                && sheet.meta.total_frames >= 64
                && sheet.meta.width <= 128
                && sheet.meta.height <= 128
        };
        let sliced = oversized || sparse_mega_dmi;
        let (region, region_gen) = if sliced {
            (self.mega_atlas.fallback_region(), 0)
        } else {
            let r = self.mega_atlas.ensure_uploaded(
                device,
                queue,
                &self.atlas_tex_bgl,
                &self.nearest_sampler,
                &self.linear_sampler,
                icon,
                sheet.width,
                sheet.height,
                &sheet.rgba,
                self.frame_id,
            );
            let g = self.mega_atlas.layer_generation(r.layer);
            (r, g)
        };
        let has_movement_states = sheet
            .meta
            .states
            .keys()
            .any(|k| k.starts_with(MOVEMENT_STATE_PREFIX));
        let sheet_serial = self.next_sheet_serial;
        self.next_sheet_serial = self.next_sheet_serial.wrapping_add(1).max(1);
        let resolved_entry = ResolvedSheet {
            serial: sheet_serial,
            width: sheet.width,
            height: sheet.height,
            meta: sheet.meta.clone(),
            region,
            region_gen,
            sliced,
            has_movement_states,
        };
        let idx = loop {
            if let Some(slot) = self.free_sheet_slots.pop() {
                if slot < self.resolved_sheets.len() {
                    self.resolved_sheets[slot] = resolved_entry;
                    break slot;
                }
            } else {
                let next = self.resolved_sheets.len();
                self.resolved_sheets.push(resolved_entry);
                break next;
            }
        };
        self.icon_to_sheet.insert(icon.to_string(), idx);
        Some(idx)
    }

    /// Return the logical cell dimensions `[w, h]` of a resolved icon sheet (DMI cell size
    /// when states exist, otherwise full image dimensions).
    #[inline]
    fn lookup_icon_cell_size(&self, icon: &str) -> Option<[f32; 2]> {
        let &sheet_idx = self.icon_to_sheet.get(icon)?;
        let entry = &self.resolved_sheets[sheet_idx];
        if !entry.meta.states.is_empty() && entry.meta.width > 0 && entry.meta.height > 0 {
            Some([entry.meta.width as f32, entry.meta.height as f32])
        } else {
            Some([entry.width.max(1) as f32, entry.height.max(1) as f32])
        }
    }

    /// Resolve a sprite's `(atlas_uv, atlas_layer, atlas_gen, size)` handling oversized DMI cell
    /// slicing, `movement=1` states, finite `loop` timelines, and `flick()` one-shot animations.
    #[allow(clippy::too_many_arguments)]
    fn resolve_sprite_cell(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        icon: &str,
        state: &str,
        dir: u8,
        time_ds: f64,
        elapsed_ds: Option<f64>,
        flick_ds: Option<f64>,
        moving: bool,
    ) -> Option<([f32; 4], u32, u64, [f32; 2])> {
        let sheet_idx = self.resolve_sheet_index(device, queue, assets, icon)?;
        let (sw, sh, region, region_gen, sliced) = {
            let entry = &self.resolved_sheets[sheet_idx];
            (
                entry.width.max(1),
                entry.height.max(1),
                entry.region,
                entry.region_gen,
                entry.sliced,
            )
        };
        let meta = &self.resolved_sheets[sheet_idx].meta;
        if meta.states.is_empty() {
            return Some((
                [region.u0, region.v0, region.u1, region.v1],
                region.layer,
                region_gen,
                [sw as f32, sh as f32],
            ));
        }
        let st = if flick_ds.is_some() {
            // BYOND `flick()` for a nonexistent DMI state is a no-op; never fall back to `""`
            // when `state` is non-empty, allowing callers to fall back to the pre-flick state.
            if state.is_empty() {
                meta.states.get("")?
            } else {
                meta.states.get(state)?
            }
        } else {
            lookup_state(meta, state, moving)?
        };
        let icon_w = meta.width.max(1);
        let icon_h = meta.height.max(1);
        let cols = (sw / icon_w).max(1) as usize;
        let dir_slot = dir_to_slot(dir, st.dirs);
        let frame_i = if let Some(fds) = flick_ds {
            select_frame_index_one_shot(st, fds)
        } else {
            select_frame_index_with_loop(st, time_ds, elapsed_ds)
        };
        let slot = st.first_frame + frame_i * usize::from(st.dirs.max(1)) + dir_slot;
        let col = (slot % cols) as u32;
        let row = (slot / cols) as u32;
        if sliced {
            if let Some(&(cached_reg, cached_gen)) =
                self.mp_scratch.sliced_cell_cache.get(&(sheet_idx, slot))
            {
                if self.mega_atlas.layer_generation(cached_reg.layer) == cached_gen {
                    self.mega_atlas.touch_layer(cached_reg.layer, self.frame_id);
                    return Some((
                        [cached_reg.u0, cached_reg.v0, cached_reg.u1, cached_reg.v1],
                        cached_reg.layer,
                        cached_gen,
                        [icon_w as f32, icon_h as f32],
                    ));
                }
            }
            use std::fmt::Write as _;
            let mut cell_key = std::mem::take(&mut self.mp_scratch.cell_key_scratch);
            cell_key.clear();
            let _ = write!(&mut cell_key, "{icon}#cell:{slot}");
            let sub_reg = if let Some(hit) = self.mega_atlas.get_region(&cell_key, self.frame_id) {
                hit
            } else {
                let Some(sheet) = assets.get_or_request(icon) else {
                    self.mp_scratch.cell_key_scratch = cell_key;
                    return None;
                };
                self.mega_atlas.ensure_uploaded_subrect(
                    device,
                    queue,
                    &self.atlas_tex_bgl,
                    &self.nearest_sampler,
                    &self.linear_sampler,
                    &cell_key,
                    sheet.width,
                    sheet.height,
                    &sheet.rgba,
                    col * icon_w,
                    row * icon_h,
                    icon_w,
                    icon_h,
                    self.frame_id,
                )
            };
            self.mp_scratch.cell_key_scratch = cell_key;
            let sub_gen = self.mega_atlas.layer_generation(sub_reg.layer);
            if self.mp_scratch.sliced_cell_cache.len() >= MAX_SLICED_CELL_CACHE {
                let atlas = &self.mega_atlas;
                self.mp_scratch
                    .sliced_cell_cache
                    .retain(|_, (reg, layer_gen)| atlas.layer_generation(reg.layer) == *layer_gen);
                if self.mp_scratch.sliced_cell_cache.len() >= MAX_SLICED_CELL_CACHE {
                    self.mp_scratch.sliced_cell_cache.clear();
                }
            }
            self.mp_scratch
                .sliced_cell_cache
                .insert((sheet_idx, slot), (sub_reg, sub_gen));
            Some((
                [sub_reg.u0, sub_reg.v0, sub_reg.u1, sub_reg.v1],
                sub_reg.layer,
                sub_gen,
                [icon_w as f32, icon_h as f32],
            ))
        } else {
            let x0 = (col * icon_w) as f32;
            let y0 = (row * icon_h) as f32;
            let local = [
                x0 / sw as f32,
                y0 / sh as f32,
                (x0 + icon_w as f32) / sw as f32,
                (y0 + icon_h as f32) / sh as f32,
            ];
            Some((
                region.sub_uv(local),
                region.layer,
                region_gen,
                [icon_w as f32, icon_h as f32],
            ))
        }
    }

    /// Rasterize all active static & dynamic BYOND `maptext` boxes and upload them to Mega-Atlas.
    ///
    /// Returns the effective `maptext_rev` captured right before rasterizing (`0` when this frame
    /// renders no stationary maptext) so async background CJK font probing never invalidates
    /// maptext-free scenes while reliably waking any frame that actually displays maptext.
    fn prepare_frame_maptext(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &CameraFollow,
        now_ms: f64,
        dpr: f32,
        include_cached_departing: bool,
    ) -> u64 {
        self.scratch_ready_maptext.clear();
        let ephemeral_cap = if self.memory_tier == GpuMemoryTier::Low {
            256
        } else {
            512
        };
        self.mega_atlas
            .prune_ephemeral_maptext(ephemeral_cap, self.frame_id);
        let dep_mt_len = if include_cached_departing {
            self.cached_static_departing_maptext.len()
        } else {
            0
        };
        let total =
            self.cached_static_maptext.len() + dep_mt_len + self.scratch_dynamic_maptext.len();
        if total == 0 {
            return 0;
        }
        let used_maptext_rev = self.maptext.sync_cjk_fallback_and_revision();
        let tile = crate::scene::TILE_LOGICAL.get();
        let cam_off = camera.camera_offset_at(now_ms, self.anim.world_time());
        let motion = self.raster_motion(cam_off);
        let origin_x = camera.cx - camera.rx;
        let origin_y = camera.cy - camera.ry;
        let texel_sx = (self.output_target.width as f32) / self.last_logical_size[0].max(1.0);
        let texel_sy = (self.output_target.height as f32) / self.last_logical_size[1].max(1.0);

        let Self {
            cached_static_maptext,
            cached_static_departing_maptext,
            scratch_dynamic_maptext,
            maptext,
            mega_atlas,
            atlas_tex_bgl,
            nearest_sampler,
            linear_sampler,
            scratch_ready_maptext,
            frame_id,
            ..
        } = self;

        let dep_slice: &[MaptextOp] = if include_cached_departing {
            cached_static_departing_maptext.as_slice()
        } else {
            &[]
        };

        for mt in cached_static_maptext
            .iter()
            .chain(dep_slice.iter())
            .chain(scratch_dynamic_maptext.iter())
        {
            if mt.alpha <= 0.0 || mt.html.trim().is_empty() {
                continue;
            }
            let Some(raster) = maptext.rasterize(&mt.html, mt.w, mt.h, dpr) else {
                continue;
            };
            let region = mega_atlas.ensure_uploaded(
                device,
                queue,
                atlas_tex_bgl,
                nearest_sampler,
                linear_sampler,
                &raster.atlas_key,
                raster.width,
                raster.height,
                &raster.rgba,
                *frame_id,
            );
            let atlas_gen = mega_atlas.layer_generation(region.layer);
            let [sx, sy] = if let Some([ax, ay]) = mt.abs {
                [ax + mt.px + mt.mx, ay + mt.py + mt.my]
            } else {
                let [gx, gy] = motion.offset(camera, mt.id, now_ms);
                [
                    ((mt.tx - origin_x) as f32) * tile + mt.px + mt.mx + gx,
                    ((mt.ty - origin_y) as f32) * tile + mt.py + mt.my + gy,
                ]
            };
            let [a, b, c, d, e, f] = mt.transform.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
            let is_untransformed = (a - 1.0).abs() <= 1e-4
                && b.abs() <= 1e-4
                && d.abs() <= 1e-4
                && (e - 1.0).abs() <= 1e-4;
            let [qx, qy] = if is_untransformed {
                [
                    ((sx + c + raster.logical_offset_x) * texel_sx).round() / texel_sx,
                    ((sy + f + raster.logical_offset_y) * texel_sy).round() / texel_sy,
                ]
            } else {
                // Transform cropped quad around the ORIGINAL uncropped maptext box center!
                let orig_cx = sx + raster.orig_logical_w * 0.5;
                let orig_cy = sy + raster.orig_logical_h * 0.5;
                let dcx = raster.logical_offset_x + raster.logical_w * 0.5 - raster.orig_logical_w * 0.5;
                let dcy = raster.logical_offset_y + raster.logical_h * 0.5 - raster.orig_logical_h * 0.5;
                let tcx = orig_cx + (a * dcx + b * dcy) + c;
                let tcy = orig_cy + (d * dcx + e * dcy) + f;
                [tcx - raster.logical_w * 0.5, tcy - raster.logical_h * 0.5]
            };
            let (tint_rgba, color_matrix) = prebake_sprite_color(&mt.colors);
            let sort_seq = mt
                .after_seq
                .map_or(mt.before_seq, |s| s.saturating_add(1));
            scratch_ready_maptext.push(ReadyMaptextQuad {
                plane: mt.plane,
                group: mt.group,
                sort_key: OpSortKey {
                    plane: mt.plane,
                    layer: mt.layer,
                    stack_seq: mt.stack_seq,
                    sub: mt.sub + 1e-6,
                    screen: mt.screen,
                    side_y: mt.side_y,
                    side_row: mt.side_row,
                    seq: sort_seq,
                },
                pos_size: [qx, qy, raster.logical_w, raster.logical_h],
                uv_rect: [region.u0, region.v0, region.u1, region.v1],
                atlas_layer: region.layer,
                atlas_gen,
                affine_abcd: [a, b, d, e],
                tint_rgba,
                color_matrix,
                alpha_bits: mt.alpha.clamp(0.0, 1.0).to_bits(),
                pixelated: raster.pixelated,
            });
        }
        if self.cached_static_maptext.is_empty() && self.scratch_dynamic_maptext.is_empty() {
            0
        } else {
            used_maptext_rev
        }
    }

    /// Step all active BYOND sprite-based particle emitters & pack their depth-ordered quads.
    fn prepare_frame_sprite_particles(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &CameraFollow,
        assets: &AssetManager,
        now_ms: f64,
        time_ds: f64,
    ) -> u32 {
        self.scratch_ready_particles.clear();
        self.sprite_particles.begin_frame();
        if self.cached_particle_anchors.is_empty() {
            self.sprite_particles.end_frame_prune();
            return 0;
        }
        let tile = crate::scene::TILE_LOGICAL.get();
        let cam_off = camera.camera_offset_at(now_ms, self.anim.world_time());
        let motion = self.raster_motion(cam_off);
        let [cam_x, cam_y] = motion.camera;
        let world_cam = [
            (camera.cx as f32) * tile + cam_x,
            (camera.cy as f32) * tile + cam_y,
        ];
        let origin_x = camera.cx - camera.rx;
        let origin_y = camera.cy - camera.ry;

        let anchor_count = self.cached_particle_anchors.len();
        let mut emitted_quads = std::mem::take(&mut self.mp_scratch.scratch_emitted_particles);
        for idx in 0..anchor_count {
            let (
                atom_id,
                tx,
                ty,
                abs,
                world_camera_locked,
                px,
                py,
                plane,
                layer,
                sub,
                side_y,
                side_row,
                seq,
                group,
                owner_tr,
                blend,
                alpha,
                spec,
            ) = {
                let pa = &self.cached_particle_anchors[idx];
                (
                    pa.atom_id,
                    pa.tx,
                    pa.ty,
                    pa.abs,
                    pa.world_camera_locked,
                    pa.px,
                    pa.py,
                    pa.plane,
                    pa.layer,
                    pa.sub,
                    pa.side_y,
                    pa.side_row,
                    pa.seq,
                    pa.group,
                    pa.transform,
                    pa.blend,
                    pa.alpha,
                    Arc::clone(&pa.spec),
                )
            };
            if alpha <= 0.0 {
                continue;
            }
            let anchor_world_cam = if world_camera_locked {
                Some((world_cam, camera.cz))
            } else {
                None
            };
            let Some(dims) = self.sprite_particles.step_and_emit_arc_into(
                atom_id,
                &spec,
                now_ms,
                owner_tr,
                anchor_world_cam,
                &mut emitted_quads,
            ) else {
                continue;
            };
            if emitted_quads.is_empty() {
                continue;
            }
            let [base_x, base_y] = if let Some([ax, ay]) = abs {
                [ax + px, ay + py]
            } else {
                let [gx, gy] = motion.offset(camera, atom_id, now_ms);
                [
                    ((tx - origin_x) as f32) * tile + px + gx,
                    ((ty - origin_y) as f32) * tile + py + gy,
                ]
            };
            let cx = base_x + 16.0;
            let cy = base_y + 16.0;
            let clip_rect = [
                cx - dims[0] * 0.5,
                cy - dims[1] * 0.5,
                cx + dims[0] * 0.5,
                cy + dims[1] * 0.5,
            ];
            let blend_bucket = blend_mode_pipeline_index(blend);
            let sort_key = OpSortKey {
                plane,
                layer,
                stack_seq: seq,
                sub: sub + 2e-6,
                screen: abs.is_some(),
                side_y,
                side_row,
                seq: seq.saturating_add(2),
            };

            for q in emitted_quads.drain(..) {
                let resolved = if q.icon.as_ref() == FALLBACK_PARTICLE_DOT_KEY {
                    if !self.fallback_particle_dot_uploaded
                        || self.mega_atlas.peek(FALLBACK_PARTICLE_DOT_KEY).is_none()
                    {
                        let (dw, dh, rgba) = generate_fallback_particle_dot_rgba();
                        self.mega_atlas.ensure_uploaded(
                            device,
                            queue,
                            &self.atlas_tex_bgl,
                            &self.nearest_sampler,
                            &self.linear_sampler,
                            FALLBACK_PARTICLE_DOT_KEY,
                            dw,
                            dh,
                            &rgba,
                            self.frame_id,
                        );
                        self.fallback_particle_dot_uploaded = true;
                    }
                    self.mega_atlas
                        .get_region(FALLBACK_PARTICLE_DOT_KEY, self.frame_id)
                        .map(|r| {
                            let g = self.mega_atlas.layer_generation(r.layer);
                            ([r.u0, r.v0, r.u1, r.v1], r.layer, g, [8.0f32, 8.0f32])
                        })
                } else {
                    self.resolve_sprite_cell(
                        device,
                        queue,
                        assets,
                        &q.icon,
                        &q.state,
                        2,
                        time_ds,
                        None,
                        None,
                        false,
                    )
                };
                let Some((uv_rect, atlas_layer, atlas_gen, size)) = resolved else {
                    continue;
                };
                let eff_alpha = (q.alpha * q.color_rgba[3] * alpha).clamp(0.0, 1.0);
                if eff_alpha <= 0.001 {
                    continue;
                }
                let tint_rgba =
                    pack_rgba8_unorm(q.color_rgba[0], q.color_rgba[1], q.color_rgba[2], 1.0);
                let [a, b, _c, d, e, _f] = q.transform;
                self.scratch_ready_particles.push(ReadyParticleQuad {
                    plane,
                    group,
                    sort_key,
                    pos_size: [
                        cx + q.rel_x - size[0] * 0.5,
                        cy + q.rel_y - size[1] * 0.5,
                        size[0],
                        size[1],
                    ],
                    uv_rect,
                    atlas_layer,
                    atlas_gen,
                    affine_abcd: [a, b, d, e],
                    clip_rect,
                    tint_rgba,
                    alpha_bits: eff_alpha.to_bits(),
                    blend_bucket,
                });
            }
        }
        self.mp_scratch.scratch_emitted_particles = emitted_quads;
        self.sprite_particles.end_frame_prune();
        self.sprite_particles.active_particle_count()
    }

    /// Returns `true` when `baked` still points to the exact same `ResolvedSheet` and live
    /// non-evicted Mega-Atlas page generation (O(1) array + generation check, zero hashing!).
    #[inline]
    fn is_cached_bake_valid(&self, baked: &CachedBakedSprite) -> bool {
        let Some(entry) = self.resolved_sheets.get(baked.sheet_idx) else {
            return false;
        };
        if entry.serial != baked.sheet_serial {
            return false;
        }
        if !baked.is_empty && !baked.oversized_sheet {
            if !entry.sliced && entry.region_gen != baked.atlas_gen {
                return false;
            }
            if self.mega_atlas.layer_generation(baked.atlas_layer) != baked.atlas_gen {
                return false;
            }
        }
        true
    }

    /// Assemble a `PreparedStaticKind` directly from a `StaticOpEntry` and a validated
    /// `CachedBakedSprite` using `Arc::clone` refcount bumps (zero String heap allocations!).
    #[inline]
    fn build_prepared_sprite_from_baked(
        cached_op_idx: usize,
        op: &StaticOpEntry,
        baked: &CachedBakedSprite,
    ) -> (PreparedStaticKind, bool, Option<u32>) {
        if baked.is_empty {
            return (PreparedStaticKind::Empty { group: op.group }, false, None);
        }
        let used_layer =
            (!baked.oversized_sheet && baked.atlas_layer < 64).then_some(baked.atlas_layer);
        let [a, b, c, d, e, f] = op.transform.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let needs_anim_track = baked.dmi_anim.is_some()
            || baked.oversized_sheet
            || baked.has_movement_state
            || baked.has_finite_loop;
        (
            PreparedStaticKind::Sprite {
                cached_op_idx,
                id: op.id,
                icon: Arc::clone(&op.icon),
                state: Arc::clone(&op.state),
                dir: op.dir,
                tx: op.tx,
                ty: op.ty,
                px: op.px,
                py: op.py,
                abs: op.abs,
                affine_abcd: [a, b, d, e],
                affine_cf: [c, f],
                tint_rgba: op.sprite_tint_rgba,
                color_matrix: op.sprite_cm.clone(),
                atlas_layer: baked.atlas_layer,
                atlas_gen: baked.atlas_gen,
                static_uv: baked.static_uv,
                size: baked.size,
                alpha_bits: op.alpha.clamp(0.0, 1.0).to_bits(),
                blend_bucket: blend_mode_pipeline_index(op.blend),
                group: op.group,
                target: op.target.clone(),
                dmi_anim: baked.dmi_anim.clone(),
                has_movement_state: baked.has_movement_state,
                has_finite_loop: baked.has_finite_loop,
                oversized_sheet: baked.oversized_sheet,
            },
            needs_anim_track,
            used_layer,
        )
    }

    /// Bake a single static `StaticOpEntry` (whose sheet is resident at `sheet_idx`) into a
    /// `PreparedStaticKind` (`Sprite` or `Empty` when the DMI omits the requested `icon_state`),
    /// reusing `baked_cell_cache` for shared `(sheet_serial, state, dir)` cells and storing the
    /// result back onto the owning `StaticAtomCache` entry so subsequent `view_rev`s hit in O(1)!
    #[allow(clippy::too_many_arguments)]
    fn bake_static_sprite_kind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        cached_op_idx: usize,
        sheet_idx: usize,
        fallback_region: AtlasRegion,
        fallback_gen: u64,
        cell_key_buf: &mut String,
        move_key_buf: &mut String,
        persist_to_atom_cache: bool,
    ) -> (PreparedStaticKind, bool, Option<u32>) {
        use std::fmt::Write as _;

        let (op_icon, op_state, op_dir, cache_slot, cache_op_idx) = {
            let op = &self.cached_static_ops[cached_op_idx];
            (
                Arc::clone(&op.icon),
                Arc::clone(&op.state),
                op.dir,
                op.cache_slot,
                op.cache_op_idx,
            )
        };
        let sheet_serial = self.resolved_sheets[sheet_idx].serial;
        let cell_cache_key = (sheet_serial, Arc::clone(&op_state), op_dir);

        if let Some(hit) = self.baked_cell_cache.get(&cell_cache_key).cloned() {
            if self.is_cached_bake_valid(&hit) {
                if persist_to_atom_cache {
                    self.static_atom_cache
                        .store_bake(cache_slot, cache_op_idx, hit.clone());
                }
                let op = &self.cached_static_ops[cached_op_idx];
                return Self::build_prepared_sprite_from_baked(cached_op_idx, op, &hit);
            }
        }

        let mut has_movement_state = false;
        let mut has_finite_loop = false;
        let (
            sw,
            sh,
            region,
            region_gen,
            sliced_sheet,
            has_states,
            icon_w,
            icon_h,
            st_info,
        ) = {
            let entry = &self.resolved_sheets[sheet_idx];
            if entry.meta.states.is_empty() {
                (
                    entry.width.max(1),
                    entry.height.max(1),
                    entry.region,
                    entry.region_gen,
                    entry.sliced,
                    false,
                    entry.width.max(1),
                    entry.height.max(1),
                    None,
                )
            } else {
                if entry.has_movement_states {
                    move_key_buf.clear();
                    move_key_buf.push_str(MOVEMENT_STATE_PREFIX);
                    move_key_buf.push_str(&op_state);
                    has_movement_state = entry.meta.states.contains_key(move_key_buf.as_str());
                }
                let Some(st) = lookup_state(&entry.meta, &op_state, false) else {
                    // BYOND missing icon_state on a DMI with declared states draws nothing!
                    let empty_bake = CachedBakedSprite {
                        sheet_idx,
                        sheet_serial,
                        atlas_layer: 0,
                        atlas_gen: 0,
                        static_uv: [0.0; 4],
                        size: [0.0; 2],
                        dmi_anim: None,
                        has_movement_state: false,
                        has_finite_loop: false,
                        oversized_sheet: false,
                        is_empty: true,
                    };
                    if self.baked_cell_cache.len() >= 4096 {
                        self.baked_cell_cache.clear();
                    }
                    self.baked_cell_cache
                        .insert(cell_cache_key, empty_bake.clone());
                    if persist_to_atom_cache {
                        self.static_atom_cache
                            .store_bake(cache_slot, cache_op_idx, empty_bake);
                    }
                    let op_group = self.cached_static_ops[cached_op_idx].group;
                    return (PreparedStaticKind::Empty { group: op_group }, false, None);
                };
                let delays = if !entry.sliced && st.frames > 1 {
                    Some(st.delays.clone())
                } else {
                    None
                };
                (
                    entry.width.max(1),
                    entry.height.max(1),
                    entry.region,
                    entry.region_gen,
                    entry.sliced,
                    true,
                    entry.meta.width.max(1),
                    entry.meta.height.max(1),
                    Some((
                        st.dirs,
                        st.frames,
                        st.first_frame,
                        st.rewind,
                        st.loop_count,
                        delays,
                    )),
                )
            }
        };

        let mut oversized_sheet = false;
        let mut transient_fallback = false;
        let (atlas_layer, atlas_gen, static_uv, size, dmi_anim) = if !has_states {
            (
                region.layer,
                region_gen,
                [region.u0, region.v0, region.u1, region.v1],
                [sw as f32, sh as f32],
                None,
            )
        } else {
            let (st_dirs, st_frames, st_first_frame, st_rewind, st_loop_count, st_delays) =
                st_info.unwrap();
            has_finite_loop = st_loop_count > 0;
            let cols = (sw / icon_w).max(1) as usize;
            let dir_slot = dir_to_slot(op_dir, st_dirs);
            if sliced_sheet {
                if st_frames <= 1 && !has_movement_state && !has_finite_loop {
                    let slot = st_first_frame + dir_slot;
                    let col = (slot % cols) as u32;
                    let row = (slot / cols) as u32;
                    cell_key_buf.clear();
                    let _ = write!(cell_key_buf, "{op_icon}#cell:{slot}");
                    let baked = if let Some(hit) =
                        self.mega_atlas.get_region(cell_key_buf, self.frame_id)
                    {
                        Some(hit)
                    } else if let Some(sheet) = assets.get_or_request(&op_icon) {
                        Some(self.mega_atlas.ensure_uploaded_subrect(
                            device,
                            queue,
                            &self.atlas_tex_bgl,
                            &self.nearest_sampler,
                            &self.linear_sampler,
                            cell_key_buf,
                            sheet.width,
                            sheet.height,
                            &sheet.rgba,
                            col * icon_w,
                            row * icon_h,
                            icon_w,
                            icon_h,
                            self.frame_id,
                        ))
                    } else {
                        None
                    };
                    if let Some(sub_reg) = baked {
                        let sub_gen = self.mega_atlas.layer_generation(sub_reg.layer);
                        (
                            sub_reg.layer,
                            sub_gen,
                            [sub_reg.u0, sub_reg.v0, sub_reg.u1, sub_reg.v1],
                            [icon_w as f32, icon_h as f32],
                            None,
                        )
                    } else {
                        oversized_sheet = true;
                        transient_fallback = true;
                        (
                            fallback_region.layer,
                            fallback_gen,
                            [
                                fallback_region.u0,
                                fallback_region.v0,
                                fallback_region.u1,
                                fallback_region.v1,
                            ],
                            [icon_w as f32, icon_h as f32],
                            None,
                        )
                    }
                } else {
                    oversized_sheet = true;
                    (
                        fallback_region.layer,
                        fallback_gen,
                        [
                            fallback_region.u0,
                            fallback_region.v0,
                            fallback_region.u1,
                            fallback_region.v1,
                        ],
                        [icon_w as f32, icon_h as f32],
                        None,
                    )
                }
            } else if st_frames <= 1 {
                let slot = st_first_frame + dir_slot;
                let col = (slot % cols) as u32;
                let row = (slot / cols) as u32;
                let x0 = (col * icon_w) as f32;
                let y0 = (row * icon_h) as f32;
                let local = [
                    x0 / sw as f32,
                    y0 / sh as f32,
                    (x0 + icon_w as f32) / sw as f32,
                    (y0 + icon_h as f32) / sh as f32,
                ];
                (
                    region.layer,
                    region_gen,
                    region.sub_uv(local),
                    [icon_w as f32, icon_h as f32],
                    None,
                )
            } else {
                let delays = st_delays.unwrap_or_default();
                let n = st_frames;
                let seq_len = if st_rewind && n > 2 { 2 * n - 2 } else { n };
                let mut total_delay = 0.0f64;
                for k in 0..seq_len {
                    let fi = if k < n { k } else { 2 * n - 2 - k };
                    total_delay += f64::from(delays.get(fi).copied().unwrap_or(1.0).max(0.1));
                }
                let anim = PreparedDmiAnim {
                    sheet_w: sw as f32,
                    sheet_h: sh as f32,
                    icon_w,
                    icon_h,
                    cols,
                    first_frame: st_first_frame,
                    dirs: st_dirs,
                    dir_slot,
                    frames: st_frames,
                    rewind: st_rewind,
                    loop_count: st_loop_count,
                    delays,
                    total_delay,
                    region,
                };
                let uv0 = anim.uv_at(0.0, None);
                (
                    region.layer,
                    region_gen,
                    uv0,
                    [icon_w as f32, icon_h as f32],
                    Some(Arc::new(anim)),
                )
            }
        };

        let baked = CachedBakedSprite {
            sheet_idx,
            sheet_serial,
            atlas_layer,
            atlas_gen,
            static_uv,
            size,
            dmi_anim,
            has_movement_state,
            has_finite_loop,
            oversized_sheet,
            is_empty: false,
        };
        if !transient_fallback {
            if self.baked_cell_cache.len() >= 4096 {
                self.baked_cell_cache.clear();
            }
            self.baked_cell_cache.insert(cell_cache_key, baked.clone());
            if persist_to_atom_cache {
                self.static_atom_cache
                    .store_bake(cache_slot, cache_op_idx, baked.clone());
            }
        }
        let op = &self.cached_static_ops[cached_op_idx];
        Self::build_prepared_sprite_from_baked(cached_op_idx, op, &baked)
    }

    /// Incrementally resolve ONLY `self.unresolved_static_indices` when `assets_rev` advances
    /// (or after selective per-layer eviction) without re-running the 4-pass 6k–12k op rebuild.
    ///
    /// Returns `false` if a Mega-Atlas eviction occurred during incremental resolution so the
    /// caller can fall back cleanly to `rebuild_prepared_static`.
    fn resolve_unresolved_static_ops(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        assets_rev: u64,
    ) -> bool {
        if self.unresolved_static_indices.is_empty() {
            self.last_assets_rev = assets_rev;
            return true;
        }
        let evictions_before = self.mega_atlas.evictions();
        let fallback_region = self.mega_atlas.fallback_region();
        let fallback_gen = self.mega_atlas.layer_generation(fallback_region.layer);
        let mut cell_key_buf = String::with_capacity(96);
        let mut move_key_buf = String::with_capacity(64);
        let mut still_unresolved = Vec::new();
        let mut resolved_any = false;
        let pending = std::mem::take(&mut self.unresolved_static_indices);

        for prep_idx in pending {
            let Some(op_slot) = self.prepared_static_ops.get(prep_idx) else {
                continue;
            };
            match &op_slot.kind {
                PreparedStaticKind::GroupAnchor {
                    cached_op_idx,
                    icon_size,
                    ..
                } => {
                    if icon_size.is_some() {
                        continue;
                    }
                    let c_idx = *cached_op_idx;
                    let icon = Arc::clone(&self.cached_static_ops[c_idx].icon);
                    if icon.is_empty() {
                        continue;
                    }
                    if self.resolve_sheet_index(device, queue, assets, &icon).is_some() {
                        let new_size = self.lookup_icon_cell_size(&icon);
                        if let PreparedStaticKind::GroupAnchor { icon_size, .. } =
                            &mut self.prepared_static_ops[prep_idx].kind
                        {
                            *icon_size = new_size;
                        }
                        resolved_any = true;
                    } else {
                        still_unresolved.push(prep_idx);
                    }
                }
                PreparedStaticKind::PendingSprite { cached_op_idx, .. } => {
                    let c_idx = *cached_op_idx;
                    let icon = Arc::clone(&self.cached_static_ops[c_idx].icon);
                    let Some(sheet_idx) = self.resolve_sheet_index(device, queue, assets, &icon)
                    else {
                        still_unresolved.push(prep_idx);
                        continue;
                    };
                    let (new_kind, needs_anim, used_layer) = self.bake_static_sprite_kind(
                        device,
                        queue,
                        assets,
                        c_idx,
                        sheet_idx,
                        fallback_region,
                        fallback_gen,
                        &mut cell_key_buf,
                        &mut move_key_buf,
                        true,
                    );
                    self.prepared_static_ops[prep_idx].kind = new_kind;
                    if needs_anim && !self.prepared_dmi_anim_indices.contains(&prep_idx) {
                        self.prepared_dmi_anim_indices.push(prep_idx);
                    }
                    if let Some(layer) = used_layer {
                        if !self.prepared_used_layers.contains(&layer) {
                            self.prepared_used_layers.push(layer);
                        }
                    }
                    resolved_any = true;
                }
                _ => {}
            }
        }

        self.unresolved_static_indices = still_unresolved;

        // If any sheet upload triggered a Mega-Atlas layer eviction, fall back cleanly to
        // full `rebuild_prepared_static` so no already-baked op references an evicted page!
        if self.mega_atlas.evictions() != evictions_before {
            return false;
        }

        self.last_assets_rev = assets_rev;
        if resolved_any {
            self.last_frame_sig = None;
            self.last_dynamic_anim_hash = None;
        }
        true
    }

    /// Pre-resolve all static ops into a cache-friendly flat table (`prepared_static_ops`),
    /// reusing pre-baked `CachedBakedSprite`s in O(1) for ~93% unchanged atoms and consolidating
    /// sheet-index + LRU touch lookups into a single pass without redundant HashMap probes.
    fn rebuild_prepared_static(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        assets_rev: u64,
        overflow_camera: Option<&CameraFollow>,
    ) {
        let outside = |op: &StaticOpEntry| {
            overflow_camera.is_some_and(|camera| {
                if op.group.is_some()
                    || op.target.is_some()
                    || op.source.is_some()
                    || op.transform.is_some()
                    || op.filters.is_some()
                    || op.group_anchor
                    || op.screen
                {
                    return false;
                }
                let tile = crate::scene::TILE_LOGICAL.get();
                let [x, y] = op.abs.unwrap_or([
                    ((op.tx - camera.cx + camera.rx) as f32) * tile,
                    ((op.ty - camera.cy + camera.ry) as f32) * tile,
                ]);
                let size = camera.logical_view_size();
                x + op.px > size.x.get() + tile * 2. || y + op.py > size.y.get() + tile * 2.
            })
        };
        use std::fmt::Write as _;

        // Selectively invalidate ONLY evicted Mega-Atlas layer(s) rather than clearing 100%
        // of resident sheets and sliced cells.
        if self.mega_atlas.evictions() != self.last_atlas_evictions {
            let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
            self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
        }

        let ops_len = self.cached_static_ops.len();
        // Prefetch any filter `icon=` masks once before sheet uploads.
        for i in 0..ops_len {
            if let Some(filters) = &self.cached_static_ops[i].filters {
                for f in filters.iter() {
                    if let Some(ficon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                        let _ = assets.get_or_request(ficon);
                    }
                }
            }
        }

        let mut static_keys = std::mem::take(&mut self.scratch_static_keys);
        compute_static_root_sort_keys(&self.cached_static_ops, &mut static_keys);
        let mut op_sheets = std::mem::take(&mut self.scratch_op_sheets);
        let mut checked_sheets = std::mem::take(&mut self.scratch_checked_sheets);
        let mut need_resolve_ops = std::mem::take(&mut self.scratch_need_resolve_ops);
        let mut cell_key_buf = String::with_capacity(96);
        let mut move_key_buf = String::with_capacity(64);
        let persist_bakes = overflow_camera.is_none();

        let mut finalized_cleanly = false;
        let mut layers_seen: u64 = 0;

        for attempt in 0..3u8 {
            // Consolidated Pass 1 (replaces separate Phase A + Phase B scans):
            //  - Pre-baked unchanged ops (~93%) validate in O(1) array lookup and set a bit in
            //    `touched_layers_mask` (zero `icon_to_sheet` or `mega_atlas` HashMap probes!).
            //  - Unbaked ops look up `icon_to_sheet` ONCE and store `op_sheets[i]`, recording
            //    only genuinely missing/evicted icons in `need_resolve_ops`.
            op_sheets.clear();
            op_sheets.resize(ops_len, usize::MAX);
            checked_sheets.clear();
            checked_sheets.resize(self.resolved_sheets.len(), false);
            need_resolve_ops.clear();
            let mut touched_layers_mask: u64 = 0;
            let mut any_unbaked_sliced = false;

            for i in 0..ops_len {
                let op = &self.cached_static_ops[i];
                if outside(op)
                    || (op.alpha <= 0.0 && !op.group_anchor)
                    || op.icon.is_empty()
                    || op.source.is_some()
                {
                    continue;
                }
                if !op.group_anchor {
                    if let Some(ref b) = op.cached_bake {
                        if self.is_cached_bake_valid(b) {
                            op_sheets[i] = b.sheet_idx;
                            if !b.is_empty && !b.oversized_sheet && b.atlas_layer < 64 {
                                touched_layers_mask |= 1u64 << b.atlas_layer;
                            }
                            continue;
                        }
                    }
                }
                if let Some(&sidx) = self.icon_to_sheet.get(op.icon.as_ref()) {
                    op_sheets[i] = sidx;
                    let entry = &self.resolved_sheets[sidx];
                    if !checked_sheets[sidx] {
                        checked_sheets[sidx] = true;
                        if !entry.sliced {
                            if self.mega_atlas.layer_generation(entry.region.layer)
                                == entry.region_gen
                            {
                                if entry.region.layer < 64 {
                                    touched_layers_mask |= 1u64 << entry.region.layer;
                                }
                            } else {
                                need_resolve_ops.push(i);
                            }
                        } else {
                            any_unbaked_sliced = true;
                        }
                    } else if entry.sliced {
                        any_unbaked_sliced = true;
                    }
                } else {
                    need_resolve_ops.push(i);
                }
            }

            // Touch every active resident atlas layer in O(<= 64) BEFORE any new upload runs so
            // LRU evicts off-screen rooms first.
            let mut m = touched_layers_mask;
            while m != 0 {
                let layer = m.trailing_zeros();
                self.mega_atlas.touch_layer(layer, self.frame_id);
                m &= m - 1;
            }
            for entry in &self.cached_dynamic_atoms {
                if let Some(icon) = entry.atom.app.i.as_deref() {
                    if !icon.is_empty() {
                        let _ = self.mega_atlas.get_region(icon, self.frame_id);
                    }
                }
            }

            let evictions_before_pass = self.mega_atlas.evictions();

            // Resolve only the genuinely missing/evicted icons (empty on ~95% of walk steps!).
            if !need_resolve_ops.is_empty() {
                for &i in &need_resolve_ops {
                    let icon = Arc::clone(&self.cached_static_ops[i].icon);
                    if let Some(&sidx) = self.icon_to_sheet.get(icon.as_ref()) {
                        if checked_sheets.get(sidx).copied().unwrap_or(false)
                            && (self.resolved_sheets[sidx].sliced
                                || self.mega_atlas.layer_generation(
                                    self.resolved_sheets[sidx].region.layer,
                                ) == self.resolved_sheets[sidx].region_gen)
                        {
                            op_sheets[i] = sidx;
                            if self.resolved_sheets[sidx].sliced {
                                any_unbaked_sliced = true;
                            }
                            continue;
                        }
                    }
                    if let Some(idx) = self.resolve_sheet_index(device, queue, assets, &icon) {
                        op_sheets[i] = idx;
                        if idx >= checked_sheets.len() {
                            checked_sheets.resize(idx + 1, false);
                        }
                        checked_sheets[idx] = true;
                        if self.resolved_sheets[idx].sliced {
                            any_unbaked_sliced = true;
                        }
                    } else {
                        op_sheets[i] = usize::MAX;
                    }
                }
            }

            // Conditional Phase C: Pre-touch already-resident single-frame sliced cells ONLY when
            // unbaked sliced ops exist (using pre-resolved `op_sheets[i]` with zero icon hashing!).
            if any_unbaked_sliced {
                for i in 0..ops_len {
                    let sidx = op_sheets[i];
                    if sidx == usize::MAX {
                        continue;
                    }
                    let op = &self.cached_static_ops[i];
                    if op.group_anchor || op.cached_bake.as_ref().is_some_and(|b| self.is_cached_bake_valid(b)) {
                        continue;
                    }
                    let entry = &self.resolved_sheets[sidx];
                    if !entry.sliced || entry.meta.states.is_empty() {
                        continue;
                    }
                    if let Some(st) = lookup_state(&entry.meta, &op.state, false) {
                        if st.frames <= 1 && st.loop_count == 0 {
                            let slot = st.first_frame + dir_to_slot(op.dir, st.dirs);
                            cell_key_buf.clear();
                            let _ = write!(&mut cell_key_buf, "{}#cell:{slot}", op.icon);
                            let _ = self.mega_atlas.get_region(&cell_key_buf, self.frame_id);
                        }
                    }
                }
            }

            // Pass 2 (Phase D): Emit `prepared_static_ops` directly from `cached_bake` on cache
            // hits (O(1), zero HashMap lookups, zero String allocs!) or bake misses via
            // `bake_static_sprite_kind` (which also populates `baked_cell_cache` + atom cache).
            self.prepared_static_ops.clear();
            self.prepared_static_ops.reserve(ops_len);
            self.unresolved_static_indices.clear();
            self.prepared_dmi_anim_indices.clear();
            layers_seen = 0;
            let fallback_region = self.mega_atlas.fallback_region();
            let fallback_gen = self.mega_atlas.layer_generation(fallback_region.layer);

            for i in 0..ops_len {
                let (skip, plane, overlap_key, is_anchor, has_source, icon_empty, op_group) = {
                    let op = &self.cached_static_ops[i];
                    if outside(op) || (op.alpha <= 0.0 && !op.group_anchor) {
                        (true, 0, op.overlap_key(), false, false, true, None)
                    } else {
                        (
                            false,
                            op.plane,
                            op.overlap_key(),
                            op.group_anchor,
                            op.source.is_some(),
                            op.icon.is_empty(),
                            op.group,
                        )
                    }
                };
                if skip {
                    continue;
                }
                let sort_key = static_keys[i];
                if is_anchor {
                    let Some(gid) = op_group else {
                        continue;
                    };
                    let sidx = op_sheets[i];
                    let icon_size = if !icon_empty && sidx != usize::MAX {
                        let entry = &self.resolved_sheets[sidx];
                        if !entry.meta.states.is_empty()
                            && entry.meta.width > 0
                            && entry.meta.height > 0
                        {
                            Some([entry.meta.width as f32, entry.meta.height as f32])
                        } else {
                            Some([entry.width.max(1) as f32, entry.height.max(1) as f32])
                        }
                    } else {
                        None
                    };
                    let op = &self.cached_static_ops[i];
                    let out_idx = self.prepared_static_ops.len();
                    if !icon_empty && icon_size.is_none() {
                        self.unresolved_static_indices.push(out_idx);
                    }
                    self.prepared_static_ops.push(PreparedStaticOp {
                        plane,
                        sort_key,
                        overlap_key,
                        kind: PreparedStaticKind::GroupAnchor {
                            cached_op_idx: i,
                            gid,
                            parent_group: op.parent_group,
                            id: op.id,
                            tx: op.tx,
                            ty: op.ty,
                            px: op.px,
                            py: op.py,
                            abs: op.abs,
                            alpha: op.alpha,
                            blend: op.blend,
                            composed_cm: op.group_or_relay_cm.clone(),
                            transform: op.transform,
                            filters: op
                                .filters
                                .as_deref()
                                .map(<[AppearanceFilter]>::to_vec)
                                .unwrap_or_default(),
                            target: op.target.clone(),
                            icon_size,
                        },
                    });
                    continue;
                }
                if has_source {
                    let op = &self.cached_static_ops[i];
                    let rs = Arc::clone(op.source.as_ref().unwrap());
                    self.prepared_static_ops.push(PreparedStaticOp {
                        plane,
                        sort_key,
                        overlap_key,
                        kind: PreparedStaticKind::Relay {
                            id: op.id,
                            tx: op.tx,
                            ty: op.ty,
                            px: op.px,
                            py: op.py,
                            abs: op.abs,
                            source_target: rs,
                            blend: op.blend,
                            alpha: op.alpha,
                            composed_cm: op.group_or_relay_cm.clone(),
                            transform: op.transform,
                            group: op.group,
                        },
                    });
                    continue;
                }
                if icon_empty {
                    continue;
                }

                // O(1) pre-baked cache hit fast path (~93% of ops across walk steps!).
                let cached_hit = {
                    let op = &self.cached_static_ops[i];
                    op.cached_bake
                        .as_ref()
                        .filter(|b| self.is_cached_bake_valid(b))
                        .map(|b| Self::build_prepared_sprite_from_baked(i, op, b))
                };
                let (kind, needs_anim, used_layer) = if let Some(hit) = cached_hit {
                    self.static_atom_cache.bake_hits =
                        self.static_atom_cache.bake_hits.wrapping_add(1);
                    hit
                } else {
                    let sheet_idx = op_sheets[i];
                    if sheet_idx == usize::MAX {
                        // Icon is still streaming over HTTP — keep an exact-order placeholder slot
                        // so `resolve_unresolved_static_ops` fills it in-place in O(1) when it arrives!
                        let out_idx = self.prepared_static_ops.len();
                        self.unresolved_static_indices.push(out_idx);
                        self.prepared_static_ops.push(PreparedStaticOp {
                            plane,
                            sort_key,
                            overlap_key,
                            kind: PreparedStaticKind::PendingSprite {
                                cached_op_idx: i,
                                group: op_group,
                            },
                        });
                        continue;
                    }
                    self.static_atom_cache.bake_misses =
                        self.static_atom_cache.bake_misses.wrapping_add(1);
                    self.bake_static_sprite_kind(
                        device,
                        queue,
                        assets,
                        i,
                        sheet_idx,
                        fallback_region,
                        fallback_gen,
                        &mut cell_key_buf,
                        &mut move_key_buf,
                        persist_bakes,
                    )
                };
                if matches!(kind, PreparedStaticKind::Empty { .. }) {
                    continue;
                }
                if let Some(layer) = used_layer {
                    layers_seen |= 1u64 << layer;
                }
                let out_idx = self.prepared_static_ops.len();
                if needs_anim {
                    self.prepared_dmi_anim_indices.push(out_idx);
                }
                self.prepared_static_ops.push(PreparedStaticOp {
                    plane,
                    sort_key,
                    overlap_key,
                    kind,
                });
            }

            // Phase E: Verify NO baked static op points to a layer evicted during Phase B or Phase D
            // (e.g., an `ensure_uploaded_subrect` eviction invalidating an earlier base sheet or cell!).
            let evictions_after_pass = self.mega_atlas.evictions();
            if evictions_after_pass != evictions_before_pass {
                let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
                if self.fallback_particle_dot_uploaded
                    && self.mega_atlas.peek(FALLBACK_PARTICLE_DOT_KEY).is_none()
                {
                    self.fallback_particle_dot_uploaded = false;
                }
                let any_stale = self.prepared_static_ops.iter().any(|op| {
                    matches!(
                        &op.kind,
                        PreparedStaticKind::Sprite {
                            atlas_layer,
                            atlas_gen,
                            oversized_sheet: false,
                            ..
                        } if *atlas_gen != self.mega_atlas.layer_generation(*atlas_layer)
                    )
                });
                if any_stale {
                    if attempt < 2 {
                        // Selectively purge ONLY the evicted layer(s) before retrying so the
                        // remaining ~95% of resident sheets stay cached across retries!
                        self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
                        continue;
                    }
                    // Pathological single-view overflow (> max_layers): neutralize stale entries to
                    // transparent fallback and keep `prepared_static_dirty = true` without swallowing
                    // `last_atlas_evictions`.
                    let fb = self.mega_atlas.fallback_region();
                    let fb_uv = [fb.u0, fb.v0, fb.u1, fb.v1];
                    let fb_gen = self.mega_atlas.layer_generation(fb.layer);
                    for op in &mut self.prepared_static_ops {
                        if let PreparedStaticKind::Sprite {
                            atlas_layer,
                            atlas_gen,
                            static_uv,
                            dmi_anim,
                            oversized_sheet: false,
                            ..
                        } = &mut op.kind
                        {
                            if *atlas_gen != self.mega_atlas.layer_generation(*atlas_layer) {
                                *atlas_layer = fb.layer;
                                *atlas_gen = fb_gen;
                                *static_uv = fb_uv;
                                *dmi_anim = None;
                            }
                        }
                    }
                    break;
                }
            }

            finalized_cleanly = true;
            break;
        }

        self.scratch_static_keys = static_keys;
        self.scratch_op_sheets = op_sheets;
        self.scratch_checked_sheets = checked_sheets;
        self.scratch_need_resolve_ops = need_resolve_ops;

        self.prepared_used_layers.clear();
        for bit in 0..64u32 {
            if (layers_seen & (1u64 << bit)) != 0 {
                self.prepared_used_layers.push(bit);
            }
        }

        {
            let mp = &mut self.mp_scratch;
            mp.prepared_static_units.clear();
            mp.prepared_static_unit_order.clear();
            if self.cached_side_map && !self.prepared_static_ops.is_empty() {
                extract_prepared_static_units(
                    &self.prepared_static_ops,
                    &mut mp.prepared_static_units,
                );
                let unit_count = mp.prepared_static_units.len();
                mp.prepared_static_unit_order.reserve(unit_count);
                mp.prepared_static_unit_order.extend(0..unit_count);
                let units_ref = &mp.prepared_static_units;
                resolve_side_map_overlaps(&mut mp.prepared_static_unit_order, |&ui| {
                    units_ref[ui].overlap_key
                });
            }
        }

        self.last_assets_rev = assets_rev;
        if finalized_cleanly {
            self.prepared_static_dirty = false;
            self.last_atlas_evictions = self.mega_atlas.evictions();
        } else {
            self.prepared_static_dirty = true;
        }
    }

    #[inline]
    fn compute_dmi_frame_hash(
        &mut self,
        camera: &CameraFollow,
        now_ms: f64,
        time_ds: f64,
    ) -> u64 {
        hash_prepared_dmi_frames(
            &self.prepared_dmi_anim_indices,
            &self.prepared_static_ops,
            &self.icon_to_sheet,
            &self.resolved_sheets,
            &mut self.dmi_timelines,
            camera,
            now_ms,
            time_ds,
        )
    }

    /// Sample any animated `PLANE_MASTER`s (`alpha`, `color`) into `self.cached_plane_masters`.
    fn refresh_active_plane_masters(&mut self, world_time: f64) {
        if self.cached_anim_plane_masters.is_empty() {
            return;
        }
        for (plane_id, app) in &self.cached_anim_plane_masters {
            let Some(base) = self.cached_base_plane_masters.get(plane_id) else {
                continue;
            };
            let Some(active) = self.cached_plane_masters.get_mut(plane_id) else {
                continue;
            };
            let updated = Arc::make_mut(active);
            updated.alpha = base.alpha;
            updated.transform = base.transform;
            updated.color = base.color;
            if let Some(sampled) = sample_app_at(app, world_time) {
                updated.transform = sampled.transform.or(base.transform);
                if let Some(a) = sampled.alpha {
                    updated.alpha = (a / 255.0).clamp(0.0, 1.0);
                }
                if let Some(sc) = &sampled.color {
                    let wc = sampled_color_to_wire(sc);
                    updated.color = parse_color(&wc);
                }
            }
            if base
                .filters
                .iter()
                .any(|f| f.an.as_ref().is_some_and(|t| !t.is_empty()))
            {
                updated.filters = base
                    .filters
                    .iter()
                    .map(|f| sample_filter_at(f, world_time))
                    .collect();
            }
            if let Some(plate) = self.mp_scratch.plate_masters.get_mut(plane_id) {
                plate.alpha = updated.alpha;
            }
        }
    }

    /// Pack static + dynamic sprites, `KEEP_TOGETHER` / filtered groups, single-sprite `*` targets,
    /// positioned/transformed relays, rasterized `maptext`, sprite particles, and departing edge
    /// atoms into contiguous GPU buffers and per-plane item trees!
    #[allow(clippy::too_many_arguments)]
    fn pack_frame_sprites(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &CameraFollow,
        assets: &AssetManager,
        logical_size: [f32; 2],
        now_ms: f64,
        time_ds: f64,
        needs_plane_pipeline: bool,
        split_world_hud: bool,
        use_direct_cached_departing: bool,
    ) {
        self.scratch_instances.clear();
        self.scratch_instance_gens.clear();
        self.scratch_cms.clear();
        self.scratch_cms.push(ColorMatrixGpu::identity()); // slot 0 dummy
        self.scratch_blend_runs.clear();
        self.scratch_hud_blend_runs.clear();
        self.scratch_planes_seen.clear();
        self.scratch_plane_has_world.clear();
        self.scratch_plane_has_screen.clear();
        for items in self.scratch_plane_items.values_mut() {
            items.clear();
        }
        self.dmi_timelines.begin_frame();
        let mut frame_layers_mask: u64 = 0;

        let tile = crate::scene::TILE_LOGICAL.get();
        let cam_off = camera.camera_offset_at(now_ms, self.anim.world_time());
        let motion = self.raster_motion(cam_off);
        let origin_x = camera.cx - camera.rx;
        let origin_y = camera.cy - camera.ry;
        let fallback_region = self.mega_atlas.fallback_region();

        // Partition prepared maptext & sprite particle quads into grouped (attached to group ID)
        // vs ungrouped (merged by exact `OpSortKey` depth order!).
        let mut grouped_mt = std::mem::take(&mut self.grouped_mt);
        grouped_mt.clear();
        let mut grouped_pt = std::mem::take(&mut self.grouped_pt);
        grouped_pt.clear();
        let mut ungrouped_extras = std::mem::take(&mut self.ungrouped_extras);
        ungrouped_extras.clear();
        for mt in self.scratch_ready_maptext.drain(..) {
            if let Some(gid) = mt.group {
                grouped_mt.entry(gid).or_default().push(mt);
            } else {
                ungrouped_extras.push(UngroupedExtra::Maptext(mt));
            }
        }
        for pt in self.scratch_ready_particles.drain(..) {
            if let Some(gid) = pt.group {
                grouped_pt.entry(gid).or_default().push(pt);
            } else {
                ungrouped_extras.push(UngroupedExtra::Particle(pt));
            }
        }
        ungrouped_extras.sort_by(|a, b| a.sort_key().cmp_depth(&b.sort_key()));

        // Departing smooth-camera edge atoms were already cached per `view_rev` (zero re-flatten!)
        // and either read directly from `cached_static_departing_ops` or merged with dynamic ops.
        let (dyn_ops_vec, dyn_keys_vec) = if use_direct_cached_departing {
            (
                std::mem::take(&mut self.cached_static_departing_ops),
                std::mem::take(&mut self.cached_static_departing_keys),
            )
        } else {
            (
                std::mem::take(&mut self.scratch_dynamic_ops),
                std::mem::take(&mut self.scratch_dynamic_keys),
            )
        };
        let dyn_ops_slice: &[DrawOp] = &dyn_ops_vec;
        let dyn_keys_slice: &[OpSortKey] = &dyn_keys_vec;

        // Active nested `KEEP_TOGETHER` / filtered group stack.
        let mut group_stack = std::mem::take(&mut self.group_stack);
        group_stack.clear();
        let mut last_plane: Option<i32> = None;

        fn push_sprite_item(
            items: &mut Vec<PlaneDrawItem>,
            blend_bucket: u8,
            idx: u32,
        ) {
            if let Some(PlaneDrawItem::Sprites {
                blend_bucket: last_b,
                range,
            }) = items.last_mut()
            {
                if *last_b == blend_bucket && range.end == idx {
                    range.end = idx + 1;
                    return;
                }
            }
            items.push(PlaneDrawItem::Sprites {
                blend_bucket,
                range: idx..(idx + 1),
            });
        }

        // Helper to pop open groups that do not contain `next_group`, flushing grouped maptext & particles.
        let flush_group_stack = |stack: &mut Vec<OpenGroupFrame>,
                                 keep_gid: Option<u64>,
                                 grouped_mt: &mut HashMap<u64, Vec<ReadyMaptextQuad>>,
                                 grouped_pt: &mut HashMap<u64, Vec<ReadyParticleQuad>>,
                                 instances: &mut Vec<SpriteInstanceCompact>,
                                 instance_gens: &mut Vec<u64>,
                                 layers_mask: &mut u64,
                                 cms: &mut Vec<ColorMatrixGpu>,
                                 plane_items: &mut HashMap<i32, Vec<PlaneDrawItem>>,
                                 planes_seen: &mut HashSet<i32>| {
            while let Some(top) = stack.last() {
                if Some(top.gid) == keep_gid {
                    break;
                }
                let mut frame = stack.pop().unwrap();
                let net_shift = [
                    frame.group_translate[0] - frame.star_shift[0],
                    frame.group_translate[1] - frame.star_shift[1],
                ];
                if let Some(mts) = grouped_mt.remove(&frame.gid) {
                    for mt in mts {
                        let cm_index = if let Some(ref cm) = mt.color_matrix {
                            cm.upload(cms)
                        } else {
                            0
                        };
                        let idx = instances.len() as u32;
                        instances.push(SpriteInstanceCompact {
                            pos_size: [
                                mt.pos_size[0] + net_shift[0],
                                mt.pos_size[1] + net_shift[1],
                                mt.pos_size[2],
                                mt.pos_size[3],
                            ],
                            uv_rect: mt.uv_rect,
                            affine_abcd: mt.affine_abcd,
                            clip_rect: [0.0; 4],
                            tint_rgba: mt.tint_rgba,
                            atlas_layer: mt.atlas_layer,
                            cm_index,
                            alpha_bits: mt.alpha_bits,
                        });
                        instance_gens.push(mt.atlas_gen);
                        if mt.atlas_layer < 64 {
                            *layers_mask |= 1u64 << mt.atlas_layer;
                        }
                        let mt_bucket = if mt.pixelated {
                            BLEND_BUCKET_FORCE_NEAREST
                        } else {
                            0
                        };
                        push_sprite_item(&mut frame.group.items, mt_bucket, idx);
                    }
                }
                if let Some(pts) = grouped_pt.remove(&frame.gid) {
                    for pt in pts {
                        let idx = instances.len() as u32;
                        let clip = if pt.clip_rect[2] > pt.clip_rect[0] {
                            [
                                pt.clip_rect[0] + net_shift[0],
                                pt.clip_rect[1] + net_shift[1],
                                pt.clip_rect[2] + net_shift[0],
                                pt.clip_rect[3] + net_shift[1],
                            ]
                        } else {
                            [0.0; 4]
                        };
                        instances.push(SpriteInstanceCompact {
                            pos_size: [
                                pt.pos_size[0] + net_shift[0],
                                pt.pos_size[1] + net_shift[1],
                                pt.pos_size[2],
                                pt.pos_size[3],
                            ],
                            uv_rect: pt.uv_rect,
                            affine_abcd: pt.affine_abcd,
                            clip_rect: clip,
                            tint_rgba: pt.tint_rgba,
                            atlas_layer: pt.atlas_layer,
                            cm_index: 0,
                            alpha_bits: pt.alpha_bits,
                        });
                        instance_gens.push(pt.atlas_gen);
                        if pt.atlas_layer < 64 {
                            *layers_mask |= 1u64 << pt.atlas_layer;
                        }
                        push_sprite_item(&mut frame.group.items, pt.blend_bucket, idx);
                    }
                }
                if frame.group.items.is_empty() && frame.group.filters.is_empty() {
                    continue;
                }
                // Fast-path inline flattening for trivial / pure-RGB-tint `KEEP_TOGETHER` groups
                // (e.g. bloody footprints, human mobs, blood overlays) that have no filters, no
                // render_target, no non-translational transform, default src-over blending, and
                // alpha == 1.0: drawing children directly into the parent/plane instanced batch
                // is mathematically bit-identical and avoids 2 full-viewport offscreen passes per atom!
                let inlined = try_inline_trivial_group(&mut frame.group, instances, cms);
                let is_star_group = frame
                    .group
                    .target
                    .as_deref()
                    .is_some_and(|t| t.starts_with('*'));
                let dst_items: &mut Vec<PlaneDrawItem> = if !is_star_group {
                    if let Some(parent) = stack.last_mut() {
                        &mut parent.group.items
                    } else {
                        planes_seen.insert(frame.plane);
                        plane_items.entry(frame.plane).or_default()
                    }
                } else {
                    planes_seen.insert(frame.plane);
                    plane_items.entry(frame.plane).or_default()
                };
                if inlined {
                    merge_plane_draw_items(dst_items, frame.group.items);
                } else {
                    dst_items.push(PlaneDrawItem::Group(Box::new(frame.group)));
                }
            }
        };

        macro_rules! push_packed_sprite {
            ($plane:expr, $blend_bucket:expr, $idx:expr, $target:expr, $origin:expr, $size:expr, $is_screen:expr) => {{
                let pl = $plane;
                let is_scr = $is_screen;
                if is_scr {
                    self.scratch_plane_has_screen.insert(pl);
                } else {
                    self.scratch_plane_has_world.insert(pl);
                }
                if last_plane != Some(pl) {
                    self.scratch_planes_seen.insert(pl);
                    last_plane = Some(pl);
                }
                if needs_plane_pipeline {
                    let is_mixed_hud_split = split_world_hud
                        && is_scr
                        && $target.is_none()
                        && group_stack.is_empty()
                        && self.scratch_plane_has_world.contains(&pl)
                        && !self.cached_plane_masters.get(&pl).is_some_and(|m| {
                            m.blend_mode >= 2
                                || m.render_target.is_some()
                                || !m.filters.is_empty()
                                || m.transform.is_some()
                                || m.color.is_some()
                                || m.alpha < 0.999
                        });
                    if is_mixed_hud_split {
                        if let Some(last) = self.scratch_hud_blend_runs.last_mut() {
                            if last.0 == $blend_bucket && last.1.end == $idx {
                                last.1.end = $idx + 1;
                            } else {
                                self.scratch_hud_blend_runs
                                    .push(($blend_bucket, $idx..($idx + 1)));
                            }
                        } else {
                            self.scratch_hud_blend_runs
                                .push(($blend_bucket, $idx..($idx + 1)));
                        }
                    } else if let Some(rt_name) = $target {
                        let is_star_rt = rt_name.starts_with('*');
                        let wrap_size: [f32; 2] = $size;
                        let wrap = PlaneGroupItem {
                            alpha: 1.0,
                            blend: 0,
                            composed_cm: None,
                            transform: None,
                            pivot: [
                                $origin[0] + wrap_size[0] * 0.5,
                                $origin[1] + wrap_size[1] * 0.5,
                            ],
                            filters: Vec::new(),
                            target: Some(rt_name),
                            origin_xy: $origin,
                            items: vec![PlaneDrawItem::Sprites {
                                blend_bucket: $blend_bucket,
                                range: $idx..($idx + 1),
                            }],
                        };
                        // Hoist `*` offscreen sprite targets to plane top-level so Pass 0 renders
                        // them before same-plane `KEEP_TOGETHER` parents evaluate their filters
                        // without consuming nested group recursion depth.
                        if !is_star_rt {
                            if let Some(top) = group_stack.last_mut() {
                                top.group.items.push(PlaneDrawItem::Group(Box::new(wrap)));
                            } else {
                                self.scratch_plane_items
                                    .entry(pl)
                                    .or_default()
                                    .push(PlaneDrawItem::Group(Box::new(wrap)));
                            }
                        } else {
                            self.scratch_plane_items
                                .entry(pl)
                                .or_default()
                                .push(PlaneDrawItem::Group(Box::new(wrap)));
                        }
                    } else if let Some(top) = group_stack.last_mut() {
                        push_sprite_item(&mut top.group.items, $blend_bucket, $idx);
                    } else {
                        push_sprite_item(
                            self.scratch_plane_items.entry(pl).or_default(),
                            $blend_bucket,
                            $idx,
                        );
                    }
                } else {
                    let target_runs = if split_world_hud && is_scr {
                        &mut self.scratch_hud_blend_runs
                    } else {
                        &mut self.scratch_blend_runs
                    };
                    if let Some(last) = target_runs.last_mut() {
                        if last.0 == $blend_bucket && last.1.end == $idx {
                            last.1.end = $idx + 1;
                        } else {
                            target_runs.push(($blend_bucket, $idx..($idx + 1)));
                        }
                    } else {
                        target_runs.push(($blend_bucket, $idx..($idx + 1)));
                    }
                }
            }};
        }

        // Helper closure to compute an item's logical [sx, sy] position.
        // Uses a 1-entry register cache on `id` (consecutive overlays of the same mob/turf
        // hit in 1 comparison) plus an O(1) static fast-path when no atom is gliding/stepping.
        let has_dynamic_motion = camera.has_dynamic_atom_motion();
        let neg_cam = [-motion.camera[0], -motion.camera[1]];
        let mut last_motion_id: u64 = u64::MAX;
        let mut last_motion_off: [f32; 2] = neg_cam;
        let mut compute_pos = |id: u64, tx: i32, ty: i32, px: f32, py: f32, abs: Option<[f32; 2]>| -> [f32; 2] {
            if let Some([ax, ay]) = abs {
                [ax + px, ay + py]
            } else {
                let [gx, gy] = if !has_dynamic_motion {
                    neg_cam
                } else if id == last_motion_id {
                    last_motion_off
                } else {
                    let off = motion.offset(camera, id, now_ms);
                    last_motion_id = id;
                    last_motion_off = off;
                    off
                };
                [
                    ((tx - origin_x) as f32) * tile + px + gx,
                    ((ty - origin_y) as f32) * tile + py + gy,
                ]
            }
        };

        macro_rules! emit_static_op {
            ($si:expr) => {{
                let si: usize = $si;
                let plane = self.prepared_static_ops[si].plane;
                // Handle GroupAnchor, Relay, Sprite, or skipped Pending/Empty from `prepared_static_ops[si]`.
                let op_tag = match &self.prepared_static_ops[si].kind {
                    PreparedStaticKind::GroupAnchor { .. } => 0u8,
                    PreparedStaticKind::Relay { .. } => 1u8,
                    PreparedStaticKind::Sprite { .. } => 2u8,
                    PreparedStaticKind::PendingSprite { .. }
                    | PreparedStaticKind::Empty { .. } => 3u8,
                };
                match op_tag {
                        3 => {}
                        0 => {
                            if needs_plane_pipeline {
                                if let PreparedStaticKind::GroupAnchor {
                                    gid,
                                    parent_group,
                                    id,
                                    tx,
                                    ty,
                                    px,
                                    py,
                                    abs,
                                    alpha,
                                    blend,
                                    composed_cm,
                                    transform,
                                    filters,
                                    target,
                                    icon_size,
                                    ..
                                } = &self.prepared_static_ops[si].kind
                                {
                                    let gid = *gid;
                                    let parent_group = *parent_group;
                                    let pos = compute_pos(*id, *tx, *ty, *px, *py, *abs);
                                    let is_star_target = target
                                        .as_deref()
                                        .is_some_and(|t| t.starts_with('*'));
                                    flush_group_stack(
                                        &mut group_stack,
                                        parent_group,
                                        &mut grouped_mt,
                                        &mut grouped_pt,
                                        &mut self.scratch_instances,
                                        &mut self.scratch_instance_gens,
                                        &mut frame_layers_mask,
                                        &mut self.scratch_cms,
                                        &mut self.scratch_plane_items,
                                        &mut self.scratch_planes_seen,
                                    );
                                    let (parent_shift, parent_translate) = group_stack
                                        .last()
                                        .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                            (f.star_shift, f.group_translate)
                                        });
                                    let (star_shift, group_translate, baked_transform, origin_xy) =
                                        if is_star_target {
                                            (pos, [0.0, 0.0], *transform, [0.0, 0.0])
                                        } else {
                                            let (own_tr_xy, rem_tr) =
                                                split_group_translation(*transform);
                                            let total_tr = [
                                                parent_translate[0] + own_tr_xy[0],
                                                parent_translate[1] + own_tr_xy[1],
                                            ];
                                            let origin_xy = [
                                                pos[0] - parent_shift[0] + total_tr[0],
                                                pos[1] - parent_shift[1] + total_tr[1],
                                            ];
                                            (parent_shift, total_tr, rem_tr, origin_xy)
                                        };
                                    let half = icon_size
                                        .map_or([16.0, 16.0], |[w, h]| [w * 0.5, h * 0.5]);
                                    group_stack.push(OpenGroupFrame {
                                        gid,
                                        plane,
                                        star_shift,
                                        group_translate,
                                        group: PlaneGroupItem {
                                            alpha: *alpha,
                                            blend: *blend,
                                            composed_cm: composed_cm.clone(),
                                            transform: baked_transform,
                                            pivot: [
                                                origin_xy[0] + half[0],
                                                origin_xy[1] + half[1],
                                            ],
                                            filters: filters.clone(),
                                            target: target.as_deref().map(str::to_owned),
                                            origin_xy,
                                            items: Vec::new(),
                                        },
                                    });
                                }
                            }
                        }
                        1 => {
                            if needs_plane_pipeline {
                                if let PreparedStaticKind::Relay {
                                    id,
                                    tx,
                                    ty,
                                    px,
                                    py,
                                    abs,
                                    source_target,
                                    blend,
                                    alpha,
                                    composed_cm,
                                    transform,
                                    group,
                                } = &self.prepared_static_ops[si].kind
                                {
                                    let pos = compute_pos(*id, *tx, *ty, *px, *py, *abs);
                                    let grp = *group;
                                    flush_group_stack(
                                        &mut group_stack,
                                        grp,
                                        &mut grouped_mt,
                                        &mut grouped_pt,
                                        &mut self.scratch_instances,
                                        &mut self.scratch_instance_gens,
                                        &mut frame_layers_mask,
                                        &mut self.scratch_cms,
                                        &mut self.scratch_plane_items,
                                        &mut self.scratch_planes_seen,
                                    );
                                    let (shift, translate) = group_stack
                                        .last()
                                        .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                            (f.star_shift, f.group_translate)
                                        });
                                    let adj_pos = [
                                        pos[0] - shift[0] + translate[0],
                                        pos[1] - shift[1] + translate[1],
                                    ];
                                    let item = build_relay_draw_item(
                                        source_target.as_ref().to_owned(),
                                        *blend,
                                        *alpha,
                                        composed_cm.clone(),
                                        adj_pos,
                                        *transform,
                                        logical_size,
                                    );
                                    if let Some(top) = group_stack.last_mut() {
                                        top.group.items.push(item);
                                    } else {
                                        if last_plane != Some(plane) {
                                            self.scratch_planes_seen.insert(plane);
                                            last_plane = Some(plane);
                                        }
                                        self.scratch_plane_items
                                            .entry(plane)
                                            .or_default()
                                            .push(item);
                                    }
                                }
                            }
                        }
                        _ => {
                            // Extract lightweight metadata before any mutable borrow on `self`.
                            let (
                                id,
                                tx,
                                ty,
                                px,
                                py,
                                abs,
                                affine_abcd,
                                affine_cf,
                                tint_rgba,
                                color_matrix,
                                alpha_bits,
                                blend_bucket,
                                group,
                                needs_dynamic_cell,
                                target_opt,
                            ) = match &self.prepared_static_ops[si].kind {
                                PreparedStaticKind::Sprite {
                                    id,
                                    tx,
                                    ty,
                                    px,
                                    py,
                                    abs,
                                    affine_abcd,
                                    affine_cf,
                                    tint_rgba,
                                    color_matrix,
                                    alpha_bits,
                                    blend_bucket,
                                    group,
                                    target,
                                    has_movement_state,
                                    has_finite_loop,
                                    oversized_sheet,
                                    ..
                                } => (
                                    *id,
                                    *tx,
                                    *ty,
                                    *px,
                                    *py,
                                    *abs,
                                    *affine_abcd,
                                    *affine_cf,
                                    *tint_rgba,
                                    color_matrix.clone(),
                                    *alpha_bits,
                                    *blend_bucket,
                                    *group,
                                    *oversized_sheet
                                        || *has_finite_loop
                                        || (*has_movement_state
                                            && abs.is_none()
                                            && camera.is_atom_moving(*id, now_ms)),
                                    target.clone(),
                                ),
                                _ => unreachable!(),
                            };

                            if needs_plane_pipeline {
                                flush_group_stack(
                                    &mut group_stack,
                                    group,
                                    &mut grouped_mt,
                                    &mut grouped_pt,
                                    &mut self.scratch_instances,
                                    &mut self.scratch_instance_gens,
                                    &mut frame_layers_mask,
                                    &mut self.scratch_cms,
                                    &mut self.scratch_plane_items,
                                    &mut self.scratch_planes_seen,
                                );
                            }

                            let resolved = if needs_dynamic_cell {
                                let (icon, state, dir, has_finite) =
                                    match &self.prepared_static_ops[si].kind {
                                        PreparedStaticKind::Sprite {
                                            icon,
                                            state,
                                            dir,
                                            has_finite_loop,
                                            ..
                                        } => (icon.clone(), state.clone(), *dir, *has_finite_loop),
                                        _ => unreachable!(),
                                    };
                                let moving = abs.is_none() && camera.is_atom_moving(id, now_ms);
                                let elapsed = if has_finite {
                                    Some(self.dmi_timelines.elapsed_ds(id, &icon, &state, time_ds))
                                } else {
                                    None
                                };
                                self.resolve_sprite_cell(
                                    device, queue, assets, &icon, &state, dir, time_ds, elapsed,
                                    None, moving,
                                )
                            } else {
                                match &self.prepared_static_ops[si].kind {
                                    PreparedStaticKind::Sprite {
                                        atlas_layer,
                                        atlas_gen,
                                        static_uv,
                                        size,
                                        dmi_anim,
                                        ..
                                    } => {
                                        let uv_rect = match dmi_anim {
                                            Some(anim) => anim.uv_at(time_ds, None),
                                            None => *static_uv,
                                        };
                                        Some((uv_rect, *atlas_layer, *atlas_gen, *size))
                                    }
                                    _ => unreachable!(),
                                }
                            };

                            if let Some((uv_rect, atlas_layer, atlas_gen, size)) = resolved {
                                // Skip standalone `*` sprite targets when plane pipeline is off.
                                let is_star_standalone = target_opt
                                    .as_deref()
                                    .is_some_and(|t| t.starts_with('*'));
                                if !(is_star_standalone && !needs_plane_pipeline) {
                                    let raw_pos = compute_pos(id, tx, ty, px, py, abs);
                                    let (shift, translate) = if is_star_standalone {
                                        (raw_pos, [0.0, 0.0])
                                    } else {
                                        group_stack
                                            .last()
                                            .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                                (f.star_shift, f.group_translate)
                                            })
                                    };
                                    let sx = raw_pos[0] - shift[0] + translate[0];
                                    let sy = raw_pos[1] - shift[1] + translate[1];
                                    let cm_index = if let Some(cm) = color_matrix {
                                        cm.upload(&mut self.scratch_cms)
                                    } else {
                                        0
                                    };
                                    let idx = self.scratch_instances.len() as u32;
                                    self.scratch_instances.push(SpriteInstanceCompact {
                                        pos_size: [
                                            sx + affine_cf[0],
                                            sy + affine_cf[1],
                                            size[0],
                                            size[1],
                                        ],
                                        uv_rect,
                                        affine_abcd,
                                        clip_rect: [0.0; 4],
                                        tint_rgba,
                                        atlas_layer,
                                        cm_index,
                                        alpha_bits,
                                    });
                                    self.scratch_instance_gens.push(atlas_gen);
                                    if atlas_layer < 64 {
                                        frame_layers_mask |= 1u64 << atlas_layer;
                                    }
                                    push_packed_sprite!(
                                        plane,
                                        blend_bucket,
                                        idx,
                                        target_opt.as_deref().map(str::to_owned),
                                        [sx, sy],
                                        size,
                                        abs.is_some()
                                    );
                                }
                            }
                        }
                    }
                }};
        }

        macro_rules! emit_dynamic_op {
            ($di:expr) => {{
                let di: usize = $di;
                let op = &dyn_ops_slice[di];
                    if op.group_anchor {
                        if needs_plane_pipeline {
                            if let Some(gid) = op.group {
                                let pos = compute_pos(op.id, op.tx, op.ty, op.px, op.py, op.abs);
                                let is_star_target =
                                    op.target.as_deref().is_some_and(|t| t.starts_with('*'));
                                flush_group_stack(
                                    &mut group_stack,
                                    op.parent_group,
                                    &mut grouped_mt,
                                    &mut grouped_pt,
                                    &mut self.scratch_instances,
                                    &mut self.scratch_instance_gens,
                                    &mut frame_layers_mask,
                                    &mut self.scratch_cms,
                                    &mut self.scratch_plane_items,
                                    &mut self.scratch_planes_seen,
                                );
                                let (parent_shift, parent_translate) = group_stack
                                    .last()
                                    .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                        (f.star_shift, f.group_translate)
                                    });
                                let composed_cm = ColorRun::parse(&op.colors);
                                let icon_size = if !op.icon.is_empty() {
                                    self.resolve_sheet_index(device, queue, assets, &op.icon);
                                    self.lookup_icon_cell_size(&op.icon)
                                } else {
                                    None
                                };
                                let (star_shift, group_translate, baked_transform, origin_xy) =
                                    if is_star_target {
                                        (pos, [0.0, 0.0], op.transform, [0.0, 0.0])
                                    } else {
                                        let (own_tr_xy, rem_tr) =
                                            split_group_translation(op.transform);
                                        let total_tr = [
                                            parent_translate[0] + own_tr_xy[0],
                                            parent_translate[1] + own_tr_xy[1],
                                        ];
                                        let origin_xy = [
                                            pos[0] - parent_shift[0] + total_tr[0],
                                            pos[1] - parent_shift[1] + total_tr[1],
                                        ];
                                        (parent_shift, total_tr, rem_tr, origin_xy)
                                    };
                                let half = icon_size
                                    .map_or([16.0, 16.0], |[w, h]| [w * 0.5, h * 0.5]);
                                group_stack.push(OpenGroupFrame {
                                    gid,
                                    plane: op.plane,
                                    star_shift,
                                    group_translate,
                                    group: PlaneGroupItem {
                                        alpha: op.alpha,
                                        blend: op.blend,
                                        composed_cm,
                                        transform: baked_transform,
                                        pivot: [
                                            origin_xy[0] + half[0],
                                            origin_xy[1] + half[1],
                                        ],
                                        filters: op.filters.clone().unwrap_or_default(),
                                        target: op.target.clone(),
                                        origin_xy,
                                        items: Vec::new(),
                                    },
                                });
                            }
                        }
                    } else if op.alpha > 0.0 {
                        if needs_plane_pipeline {
                            flush_group_stack(
                                &mut group_stack,
                                op.group,
                                &mut grouped_mt,
                                &mut grouped_pt,
                                &mut self.scratch_instances,
                                &mut self.scratch_instance_gens,
                                &mut frame_layers_mask,
                                &mut self.scratch_cms,
                                &mut self.scratch_plane_items,
                                &mut self.scratch_planes_seen,
                            );
                        }
                        if let Some(rs) = &op.source {
                            if needs_plane_pipeline {
                                let pos = compute_pos(op.id, op.tx, op.ty, op.px, op.py, op.abs);
                                let (shift, translate) = group_stack
                                    .last()
                                    .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                        (f.star_shift, f.group_translate)
                                    });
                                let adj_pos = [
                                    pos[0] - shift[0] + translate[0],
                                    pos[1] - shift[1] + translate[1],
                                ];
                                let composed_cm = ColorRun::parse(&op.colors);
                                let item = build_relay_draw_item(
                                    rs.clone(),
                                    op.blend,
                                    op.alpha,
                                    composed_cm,
                                    adj_pos,
                                    op.transform,
                                    logical_size,
                                );
                                if let Some(top) = group_stack.last_mut() {
                                    top.group.items.push(item);
                                } else {
                                    if last_plane != Some(op.plane) {
                                        self.scratch_planes_seen.insert(op.plane);
                                        last_plane = Some(op.plane);
                                    }
                                    self.scratch_plane_items
                                        .entry(op.plane)
                                        .or_default()
                                        .push(item);
                                }
                            }
                        } else if !op.icon.is_empty() {
                            let is_star_standalone =
                                op.target.as_deref().is_some_and(|t| t.starts_with('*'));
                            if !(is_star_standalone && !needs_plane_pipeline) {
                                let moving =
                                    op.abs.is_none() && camera.is_atom_moving(op.id, now_ms);
                                let elapsed = Some(
                                    self.dmi_timelines
                                        .elapsed_ds(op.id, &op.icon, &op.state, time_ds),
                                );
                                let resolved = self
                                    .resolve_sprite_cell(
                                        device,
                                        queue,
                                        assets,
                                        &op.icon,
                                        &op.state,
                                        op.dir,
                                        time_ds,
                                        elapsed,
                                        op.flick_elapsed_ds,
                                        moving,
                                    )
                                    .or_else(|| {
                                        if op.flick_elapsed_ds.is_none() {
                                            return None;
                                        }
                                        let (fb_icon, fb_state) = op.flick_fallback.as_ref()?;
                                        if fb_icon.is_empty() {
                                            return None;
                                        }
                                        let fb_elapsed = Some(
                                            self.dmi_timelines
                                                .elapsed_ds(op.id, fb_icon, fb_state, time_ds),
                                        );
                                        self.resolve_sprite_cell(
                                            device,
                                            queue,
                                            assets,
                                            fb_icon,
                                            fb_state,
                                            op.dir,
                                            time_ds,
                                            fb_elapsed,
                                            None,
                                            moving,
                                        )
                                    });
                                if let Some((atlas_uv, atlas_layer, atlas_gen, size)) = resolved {
                                    let raw_pos =
                                        compute_pos(op.id, op.tx, op.ty, op.px, op.py, op.abs);
                                    let (shift, translate) = if is_star_standalone {
                                        (raw_pos, [0.0, 0.0])
                                    } else {
                                        group_stack
                                            .last()
                                            .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                                (f.star_shift, f.group_translate)
                                            })
                                    };
                                    let sx = raw_pos[0] - shift[0] + translate[0];
                                    let sy = raw_pos[1] - shift[1] + translate[1];
                                    let [a, b, c, d, e, f] =
                                        op.transform.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
                                    let (tint_rgba, cm_index) =
                                        encode_sprite_color(&op.colors, &mut self.scratch_cms);
                                    let idx = self.scratch_instances.len() as u32;
                                    self.scratch_instances.push(SpriteInstanceCompact {
                                        pos_size: [sx + c, sy + f, size[0], size[1]],
                                        uv_rect: atlas_uv,
                                        affine_abcd: [a, b, d, e],
                                        clip_rect: [0.0; 4],
                                        tint_rgba,
                                        atlas_layer,
                                        cm_index,
                                        alpha_bits: op.alpha.clamp(0.0, 1.0).to_bits(),
                                    });
                                    self.scratch_instance_gens.push(atlas_gen);
                                    if atlas_layer < 64 {
                                        frame_layers_mask |= 1u64 << atlas_layer;
                                    }
                                    let blend_bucket = blend_mode_pipeline_index(op.blend);
                                    push_packed_sprite!(
                                        op.plane,
                                        blend_bucket,
                                        idx,
                                        op.target.clone(),
                                        [sx, sy],
                                        size,
                                        op.screen
                                    );
                                }
                            }
                        }
                    }
                }};
        }

        macro_rules! emit_extra_op {
            ($ei:expr) => {{
                let ei: usize = $ei;
                if needs_plane_pipeline {
                    flush_group_stack(
                        &mut group_stack,
                        None,
                        &mut grouped_mt,
                        &mut grouped_pt,
                        &mut self.scratch_instances,
                        &mut self.scratch_instance_gens,
                        &mut frame_layers_mask,
                        &mut self.scratch_cms,
                        &mut self.scratch_plane_items,
                        &mut self.scratch_planes_seen,
                    );
                }
                    match &ungrouped_extras[ei] {
                        UngroupedExtra::Maptext(mt) => {
                            let cm_index = if let Some(ref cm) = mt.color_matrix {
                                cm.upload(&mut self.scratch_cms)
                            } else {
                                0
                            };
                            let idx = self.scratch_instances.len() as u32;
                            self.scratch_instances.push(SpriteInstanceCompact {
                                pos_size: mt.pos_size,
                                uv_rect: mt.uv_rect,
                                affine_abcd: mt.affine_abcd,
                                clip_rect: [0.0; 4],
                                tint_rgba: mt.tint_rgba,
                                atlas_layer: mt.atlas_layer,
                                cm_index,
                                alpha_bits: mt.alpha_bits,
                            });
                            self.scratch_instance_gens.push(mt.atlas_gen);
                            if mt.atlas_layer < 64 {
                                frame_layers_mask |= 1u64 << mt.atlas_layer;
                            }
                            let mt_bucket = if mt.pixelated {
                                BLEND_BUCKET_FORCE_NEAREST
                            } else {
                                0
                            };
                            push_packed_sprite!(
                                mt.plane,
                                mt_bucket,
                                idx,
                                None::<String>,
                                [0.0, 0.0],
                                [mt.pos_size[2], mt.pos_size[3]],
                                mt.sort_key.screen
                            );
                        }
                        UngroupedExtra::Particle(pt) => {
                            let idx = self.scratch_instances.len() as u32;
                            self.scratch_instances.push(SpriteInstanceCompact {
                                pos_size: pt.pos_size,
                                uv_rect: pt.uv_rect,
                                affine_abcd: pt.affine_abcd,
                                clip_rect: pt.clip_rect,
                                tint_rgba: pt.tint_rgba,
                                atlas_layer: pt.atlas_layer,
                                cm_index: 0,
                                alpha_bits: pt.alpha_bits,
                            });
                            self.scratch_instance_gens.push(pt.atlas_gen);
                            if pt.atlas_layer < 64 {
                                frame_layers_mask |= 1u64 << pt.atlas_layer;
                            }
                            push_packed_sprite!(
                                pt.plane,
                                pt.blend_bucket,
                                idx,
                                None::<String>,
                                [0.0, 0.0],
                                [pt.pos_size[2], pt.pos_size[3]],
                                pt.sort_key.screen
                            );
                        }
                    }
                }};
        }

        // 3-way depth-ordered merge: static prepared ops + dynamic ops + ungrouped maptext/particles!
        // Note: We clone nothing in any path by indexing `self.prepared_static_ops` / `dyn_ops_slice` directly.
        let s_len = self.prepared_static_ops.len();
        let d_len = dyn_ops_slice.len();
        let e_len = ungrouped_extras.len();

        if !self.cached_side_map {
            let mut cur_si = 0usize;
            let mut cur_di = 0usize;
            let mut cur_ei = 0usize;
            while cur_si < s_len || cur_di < d_len || cur_ei < e_len {
                // Choose smallest sort_key among the 3 streams (static <= dynamic <= extra).
                let pick: u8 = {
                    let sk = (cur_si < s_len).then(|| self.prepared_static_ops[cur_si].sort_key);
                    let dk = (cur_di < d_len).then(|| dyn_keys_slice[cur_di]);
                    let ek = (cur_ei < e_len).then(|| ungrouped_extras[cur_ei].sort_key());
                    let mut best_kind = 0u8;
                    let mut best_key: Option<OpSortKey> = None;
                    if let Some(k) = sk {
                        best_key = Some(k);
                        best_kind = 0;
                    }
                    if let Some(k) = dk {
                        if best_key.map_or(true, |bk| k.cmp_depth(&bk) == Ordering::Less) {
                            best_key = Some(k);
                            best_kind = 1;
                        }
                    }
                    if let Some(k) = ek {
                        if best_key.map_or(true, |bk| k.cmp_depth(&bk) == Ordering::Less) {
                            best_kind = 2;
                        }
                    }
                    best_kind
                };
                match pick {
                    0 => {
                        emit_static_op!(cur_si);
                        cur_si += 1;
                    }
                    1 => {
                        emit_dynamic_op!(cur_di);
                        cur_di += 1;
                    }
                    _ => {
                        emit_extra_op!(cur_ei);
                        cur_ei += 1;
                    }
                }
            }
        } else if d_len == 0 {
            // Static-only SIDE_MAP fast path: reuse precomputed overlap-resolved unit order
            // with zero per-frame allocations or overlap graph rebuilds.
            let static_units = std::mem::take(&mut self.mp_scratch.prepared_static_units);
            let static_unit_order =
                std::mem::take(&mut self.mp_scratch.prepared_static_unit_order);
            let mut cur_ei = 0usize;
            for &ui in &static_unit_order {
                let unit = static_units[ui];
                while cur_ei < e_len
                    && ungrouped_extras[cur_ei]
                        .sort_key()
                        .cmp_depth(&unit.sort_key)
                        == Ordering::Less
                {
                    emit_extra_op!(cur_ei);
                    cur_ei += 1;
                }
                for cur_si in unit.start..unit.end {
                    emit_static_op!(cur_si);
                }
            }
            while cur_ei < e_len {
                emit_extra_op!(cur_ei);
                cur_ei += 1;
            }
            self.mp_scratch.prepared_static_units = static_units;
            self.mp_scratch.prepared_static_unit_order = static_unit_order;
        } else {
            // Unified SIDE_MAP merge: monotonically merge static + dynamic root units in baseline
            // depth order, resolve physical-Y overlaps across the unified stream, then emit each
            // top-level unit atomically so KEEP_TOGETHER / filtered groups stay contiguous.
            let mut dyn_units = std::mem::take(&mut self.mp_scratch.scratch_dyn_units);
            let mut merged_units = std::mem::take(&mut self.mp_scratch.scratch_merged_units);
            extract_dyn_units(
                dyn_ops_slice,
                dyn_keys_slice,
                camera,
                now_ms,
                &mut dyn_units,
            );
            merge_side_map_units(
                &self.mp_scratch.prepared_static_units,
                &dyn_units,
                &mut merged_units,
            );
            let mut cur_ei = 0usize;
            for &unit in &merged_units {
                while cur_ei < e_len
                    && ungrouped_extras[cur_ei]
                        .sort_key()
                        .cmp_depth(&unit.sort_key)
                        == Ordering::Less
                {
                    emit_extra_op!(cur_ei);
                    cur_ei += 1;
                }
                match unit.source {
                    MergeUnitSource::Static(start, end) => {
                        for cur_si in start..end {
                            emit_static_op!(cur_si);
                        }
                    }
                    MergeUnitSource::Dynamic(start, end) => {
                        for cur_di in start..end {
                            emit_dynamic_op!(cur_di);
                        }
                    }
                }
            }
            while cur_ei < e_len {
                emit_extra_op!(cur_ei);
                cur_ei += 1;
            }
            self.mp_scratch.scratch_dyn_units = dyn_units;
            self.mp_scratch.scratch_merged_units = merged_units;
        }

        // Flush any remaining open groups & orphan grouped maptext/particles (when plane pipeline is off).
        flush_group_stack(
            &mut group_stack,
            None,
            &mut grouped_mt,
            &mut grouped_pt,
            &mut self.scratch_instances,
            &mut self.scratch_instance_gens,
            &mut frame_layers_mask,
            &mut self.scratch_cms,
            &mut self.scratch_plane_items,
            &mut self.scratch_planes_seen,
        );
        for (_, mts) in grouped_mt.drain() {
            for mt in mts {
                let cm_index = if let Some(ref cm) = mt.color_matrix {
                    cm.upload(&mut self.scratch_cms)
                } else {
                    0
                };
                let idx = self.scratch_instances.len() as u32;
                self.scratch_instances.push(SpriteInstanceCompact {
                    pos_size: mt.pos_size,
                    uv_rect: mt.uv_rect,
                    affine_abcd: mt.affine_abcd,
                    clip_rect: [0.0; 4],
                    tint_rgba: mt.tint_rgba,
                    atlas_layer: mt.atlas_layer,
                    cm_index,
                    alpha_bits: mt.alpha_bits,
                });
                self.scratch_instance_gens.push(mt.atlas_gen);
                if mt.atlas_layer < 64 {
                    frame_layers_mask |= 1u64 << mt.atlas_layer;
                }
                let mt_bucket = if mt.pixelated {
                    BLEND_BUCKET_FORCE_NEAREST
                } else {
                    0
                };
                push_packed_sprite!(
                    mt.plane,
                    mt_bucket,
                    idx,
                    None::<String>,
                    [0.0, 0.0],
                    [mt.pos_size[2], mt.pos_size[3]],
                    mt.sort_key.screen
                );
            }
        }
        for (_, pts) in grouped_pt.drain() {
            for pt in pts {
                let idx = self.scratch_instances.len() as u32;
                self.scratch_instances.push(SpriteInstanceCompact {
                    pos_size: pt.pos_size,
                    uv_rect: pt.uv_rect,
                    affine_abcd: pt.affine_abcd,
                    clip_rect: pt.clip_rect,
                    tint_rgba: pt.tint_rgba,
                    atlas_layer: pt.atlas_layer,
                    cm_index: 0,
                    alpha_bits: pt.alpha_bits,
                });
                self.scratch_instance_gens.push(pt.atlas_gen);
                if pt.atlas_layer < 64 {
                    frame_layers_mask |= 1u64 << pt.atlas_layer;
                }
                push_packed_sprite!(
                    pt.plane,
                    pt.blend_bucket,
                    idx,
                    None::<String>,
                    [0.0, 0.0],
                    [pt.pos_size[2], pt.pos_size[3]],
                    pt.sort_key.screen
                );
            }
        }
        self.grouped_mt = grouped_mt;
        self.grouped_pt = grouped_pt;
        self.ungrouped_extras = ungrouped_extras;
        self.group_stack = group_stack;
        let _ = fallback_region;
        self.last_frame_used_layers_mask = frame_layers_mask;
        if use_direct_cached_departing {
            self.cached_static_departing_ops = dyn_ops_vec;
            self.cached_static_departing_keys = dyn_keys_vec;
        } else {
            self.scratch_dynamic_ops = dyn_ops_vec;
            self.scratch_dynamic_keys = dyn_keys_vec;
        }
        self.dmi_timelines.end_frame_prune();
    }

    #[inline]
    pub(super) fn record_render_pass(&mut self) {
        self.unsubmitted_passes = self.unsubmitted_passes.saturating_add(1);
    }

    #[inline]
    pub(super) fn record_compute_pass(&mut self) {
        self.unsubmitted_passes = self.unsubmitted_passes.saturating_add(1);
    }

    #[inline]
    pub(super) fn record_passes(&mut self, count: usize) {
        self.unsubmitted_passes = self.unsubmitted_passes.saturating_add(count);
    }

    #[inline]
    pub(super) fn should_submit_long_frame(&self) -> bool {
        self.passes_per_submit > 0
            && self.unsubmitted_passes > 0
            && self.unsubmitted_passes >= self.passes_per_submit
    }

    /// Submit what a long frame has recorded so far and continue in a fresh encoder. Metal allows
    /// 2048 unfinished command buffers per queue, wgpu uses two per render/compute pass via
    /// `close_and_swap`, and exceeding the limit blocks indefinitely.
    pub(super) fn submit_long_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        post_slots: usize,
        color_slots: usize,
    ) {
        if !self.should_submit_long_frame() {
            return;
        }
        self.submitted_passes = self
            .submitted_passes
            .saturating_add(self.unsubmitted_passes);
        self.unsubmitted_passes = 0;
        self.flush_uniform_slots(queue, post_slots, color_slots);
        let next = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("dmrun_long_frame"),
        });
        queue.submit(Some(std::mem::replace(encoder, next).finish()));
    }

    /// Incrementally upload only newly staged uniform slots `[flushed..end]` to `post_buf` and
    /// `plane_color_buf` so chunked mid-frame submits perform O(N) total staging traffic rather
    /// than O(K * N) prefix re-uploads.
    fn flush_uniform_slots(&mut self, queue: &wgpu::Queue, post_slots: usize, color_slots: usize) {
        let stride = UNIFORM_SLOT_STRIDE as usize;
        if let Some(range) =
            uniform_flush_slot_range(self.flushed_post_slots, post_slots, self.post_capacity)
        {
            queue.write_buffer(
                &self.post_buf,
                (range.start * stride) as u64,
                &self.post_staging[range.start * stride..range.end * stride],
            );
            self.flushed_post_slots = post_slots;
        }
        if let Some(range) = uniform_flush_slot_range(
            self.flushed_color_slots,
            color_slots,
            self.plane_color_capacity,
        ) {
            queue.write_buffer(
                &self.plane_color_buf,
                (range.start * stride) as u64,
                &self.plane_color_staging[range.start * stride..range.end * stride],
            );
            self.flushed_color_slots = color_slots;
        }
    }

    #[inline]
    fn max_uniform_ring_slots(device: &wgpu::Device) -> usize {
        let limit_slots = (device.limits().max_buffer_size / UNIFORM_SLOT_STRIDE)
            .min(u32::MAX as u64 / UNIFORM_SLOT_STRIDE);
        (limit_slots as usize).clamp(1, MAX_UNIFORM_RING_SLOTS)
    }

    /// Grow `post_buf` / `post_staging` mid-frame without corrupting already-recorded passes:
    /// flush only the unflushed suffix `flushed_post_slots..flush_slots` into the retiring
    /// `old_buf` via `queue.write_buffer` (which WebGPU executes strictly before the upcoming
    /// `queue.submit`), keep `old_buf` alive for the rest of the frame, allocate a 2× larger
    /// buffer, preserve `post_staging` contents, reset `flushed_post_slots = 0` so pre-growth
    /// deferred offsets (`pending_composites`) are uploaded into `new_buf` on the next flush,
    /// and invalidate cached `post_buf` bind groups so subsequent passes bind `new_buf`.
    fn ensure_post_capacity(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        needed_slots: usize,
        staged_slots: usize,
    ) {
        if needed_slots <= self.post_capacity {
            return;
        }
        let max_slots = Self::max_uniform_ring_slots(device);
        if self.post_capacity >= max_slots {
            return;
        }
        if let Some(range) =
            uniform_flush_slot_range(self.flushed_post_slots, staged_slots, self.post_capacity)
        {
            let stride = UNIFORM_SLOT_STRIDE as usize;
            queue.write_buffer(
                &self.post_buf,
                (range.start * stride) as u64,
                &self.post_staging[range.start * stride..range.end * stride],
            );
        }
        let new_cap = needed_slots
            .next_power_of_two()
            .max(self.post_capacity.saturating_mul(2))
            .max(INITIAL_POST_SLOTS)
            .min(max_slots);
        let new_bytes = new_cap * (UNIFORM_SLOT_STRIDE as usize);
        let new_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post_uniform_ring"),
            size: new_bytes as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let old_buf = std::mem::replace(&mut self.post_buf, new_buf);
        self.frame_retired_buffers.push(old_buf);
        self.post_capacity = new_cap;
        self.flushed_post_slots = 0;
        self.post_staging.resize(new_bytes, 0);
        self.cached_post_bgs.clear();
        self.cached_post_linear_bgs.clear();
    }

    /// Grow `plane_color_buf` / `plane_color_staging` mid-frame using the same incremental
    /// retired-suffix flush and reset invariant as [`Self::ensure_post_capacity`].
    fn ensure_plane_color_capacity(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        needed_slots: usize,
        staged_slots: usize,
    ) {
        if needed_slots <= self.plane_color_capacity {
            return;
        }
        let max_slots = Self::max_uniform_ring_slots(device);
        if self.plane_color_capacity >= max_slots {
            return;
        }
        if let Some(range) = uniform_flush_slot_range(
            self.flushed_color_slots,
            staged_slots,
            self.plane_color_capacity,
        ) {
            let stride = UNIFORM_SLOT_STRIDE as usize;
            queue.write_buffer(
                &self.plane_color_buf,
                (range.start * stride) as u64,
                &self.plane_color_staging[range.start * stride..range.end * stride],
            );
        }
        let new_cap = needed_slots
            .next_power_of_two()
            .max(self.plane_color_capacity.saturating_mul(2))
            .max(INITIAL_PLANE_COLOR_SLOTS)
            .min(max_slots);
        let new_bytes = new_cap * (UNIFORM_SLOT_STRIDE as usize);
        let new_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("plane_color_uniform_ring"),
            size: new_bytes as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let old_buf = std::mem::replace(&mut self.plane_color_buf, new_buf);
        self.frame_retired_buffers.push(old_buf);
        self.plane_color_capacity = new_cap;
        self.flushed_color_slots = 0;
        self.plane_color_staging.resize(new_bytes, 0);
        self.cached_plane_color_bgs.clear();
        self.cached_color_filter_bgs.clear();
    }

    #[inline]
    fn stage_post_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cursor: &mut usize,
        uniform: PostUniformRaw,
    ) -> u32 {
        let needed = (*cursor).saturating_add(1);
        if needed > self.post_capacity {
            self.ensure_post_capacity(device, queue, needed, *cursor);
        }
        let slot = if *cursor < self.post_capacity {
            *cursor
        } else {
            if *cursor == self.post_capacity {
                tracing::warn!(
                    capacity = self.post_capacity,
                    "post_uniform_ring reached hard slot ceiling; clamping overflow slot"
                );
            }
            self.post_capacity - 1
        };
        *cursor = (*cursor).saturating_add(1);
        let byte_offset = slot * (UNIFORM_SLOT_STRIDE as usize);
        let src = bytemuck::bytes_of(&uniform);
        self.post_staging[byte_offset..byte_offset + src.len()].copy_from_slice(src);
        byte_offset as u32
    }

    #[inline]
    fn stage_plane_color_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cursor: &mut usize,
        cm: ColorMatrixGpu,
        straight_in: bool,
        straight_out: bool,
    ) -> u32 {
        self.stage_color_filter_slot(
            device,
            queue,
            cursor,
            ColorFilterUniformRaw {
                cm0: cm.cm0,
                cm1: cm.cm1,
                cm2: cm.cm2,
                cm3: cm.cm3,
                cm_offset: cm.cm_offset,
                params: [
                    0.,
                    u8::from(straight_in) as f32,
                    u8::from(straight_out) as f32,
                    0.,
                ],
            },
        )
    }

    #[inline]
    fn stage_color_filter_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cursor: &mut usize,
        u: ColorFilterUniformRaw,
    ) -> u32 {
        let needed = (*cursor).saturating_add(1);
        if needed > self.plane_color_capacity {
            self.ensure_plane_color_capacity(device, queue, needed, *cursor);
        }
        let slot = if *cursor < self.plane_color_capacity {
            *cursor
        } else {
            if *cursor == self.plane_color_capacity {
                tracing::warn!(
                    capacity = self.plane_color_capacity,
                    "plane_color_uniform_ring reached hard slot ceiling; clamping overflow slot"
                );
            }
            self.plane_color_capacity - 1
        };
        *cursor = (*cursor).saturating_add(1);
        let byte_offset = slot * (UNIFORM_SLOT_STRIDE as usize);
        let src = bytemuck::bytes_of(&u);
        self.plane_color_staging[byte_offset..byte_offset + src.len()].copy_from_slice(src);
        byte_offset as u32
    }

    #[inline]
    fn resolve_bg_tex_view(&self, key: BgTexKey) -> &wgpu::TextureView {
        match key {
            BgTexKey::PlaneTarget(idx) => &self.plane_targets[idx].view,
            BgTexKey::Transient(idx) => self
                .transient_pool
                .slot_view(idx)
                .unwrap_or(&self.output_target.view),
            BgTexKey::FilterIcon(idx) => self
                .filter_icon_textures
                .get(idx)
                .map_or(&self.output_target.view, |entry| &entry.view),
            BgTexKey::FilterHalf(idx) => self
                .filter_half_targets
                .as_ref()
                .and_then(|pair| pair.get(idx))
                .map_or(&self.output_target.view, |t| &t.view),
            BgTexKey::Output => &self.output_target.view,
            BgTexKey::OutputSrgb => &self.output_target.egui_view,
            BgTexKey::Fog => self
                .fog_tex
                .as_ref()
                .map_or(&self.output_target.view, |(_, v, _, _)| v),
            BgTexKey::FogVis => self
                .fog_vis_target
                .as_ref()
                .map_or(&self.output_target.view, |t| &t.view),
        }
    }

    fn radiance_grid(
        &mut self,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        extras: Option<&SceneExtras>,
        now_ms: f64,
        settings: &RenderSettings,
    ) -> crate::render::RadianceSceneGrid {
        if self.reuse_static_gi {
            if let Some(mut cached) = self.rc_grid.cached.take() {
                cached.time_ms = now_ms;
                cached.gi_uv_offset = [0.0, 0.0];
                cached.reuse_static_gi = true;
                return cached;
            }
        }
        // Match the snapped camera used for rasterization and wall-aware taps.
        let offset = self.raster_motion(camera.camera_offset_at(now_ms, self.anim.world_time()));
        let extra_lights = extras.map_or(&[][..], |ex| ex.extra_lights.as_slice());
        let extra_occluders = extras.map_or(&[][..], |ex| ex.extra_occluders.as_slice());
        let has_glides = camera.has_active_glides(now_ms);
        let logical = camera.logical_view_size();
        let lw = logical.x.get().max(1.0);
        let lh = logical.y.get().max(1.0);
        let current_camera_px = [
            camera.cx as f32 * 32.0 + offset.camera[0],
            camera.cy as f32 * 32.0 + offset.camera[1],
        ];

        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0000_0100_0000_01B3);
        };

        let mut occ_hash = 0xcbf2_9ce4_8422_2325u64;
        mix(&mut occ_hash, extra_occluders.len() as u64);
        for occ in extra_occluders {
            mix(&mut occ_hash, occ.x0.to_bits() as u64);
            mix(&mut occ_hash, occ.y0.to_bits() as u64);
            mix(&mut occ_hash, occ.x1.to_bits() as u64);
            mix(&mut occ_hash, occ.y1.to_bits() as u64);
        }

        let mut extra_lights_hash = 0xcbf2_9ce4_8422_2325u64;
        mix(&mut extra_lights_hash, extra_lights.len() as u64);
        for l in extra_lights {
            mix(
                &mut extra_lights_hash,
                ((l.uv[0].to_bits() as u64) << 32) | l.uv[1].to_bits() as u64,
            );
            mix(&mut extra_lights_hash, l.radius_uv.to_bits() as u64);
            mix(
                &mut extra_lights_hash,
                ((l.color[0].to_bits() as u64) << 32) | l.color[1].to_bits() as u64,
            );
            mix(
                &mut extra_lights_hash,
                ((l.color[2].to_bits() as u64) << 32) | l.intensity.to_bits() as u64,
            );
        }

        let has_solid_opaque = view.is_some_and(|v| v.sight_solid_opaque.is_some());
        let can_cache_keys = self.incoming_view_rev != 0;

        // Structural glide-reprojection key omitting `cached_view_rev`, `fog_data_rev`, and
        // `(cx, cy)` so 1-tile walking steps preserve continuous world-space camera reprojection
        // (`gi_uv_offset`) up to the 30 Hz (`33.3 ms`) cadence while instantly invalidating on
        // Z-level change, viewport/zoom resize, sight-flag toggle, extra lights/occluders, or
        // same-tile lighting changes.
        let gi_glide_key = {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            mix(&mut h, u64::from(view.is_some()));
            mix(
                &mut h,
                ((camera.rx as u32 as u64) << 32) | (camera.ry as u32 as u64),
            );
            mix(&mut h, camera.cz.map_or(u64::MAX, |z| z as u32 as u64));
            mix(
                &mut h,
                ((lw.to_bits() as u64) << 32) | lh.to_bits() as u64,
            );
            mix(&mut h, u64::from(self.cached_sight_flags));
            mix(&mut h, occ_hash);
            mix(&mut h, extra_lights_hash);
            mix(&mut h, u64::from(settings.volumetric_beams));
            h
        };

        let visible_lights_hash = {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            if let Some(lights) = view.and_then(|v| v.visible_lights.as_ref()) {
                mix(&mut h, lights.len() as u64);
                for l in lights.iter().take(64) {
                    mix(
                        &mut h,
                        ((l.x_px.to_bits() as u64) << 32) | u64::from(l.y_px.to_bits()),
                    );
                    mix(
                        &mut h,
                        ((l.radius_px.to_bits() as u64) << 32) | u64::from(l.bulb_r.to_bits()),
                    );
                    let packed = u64::from(l.rgb[0])
                        | (u64::from(l.rgb[1]) << 8)
                        | (u64::from(l.rgb[2]) << 16)
                        | (u64::from(l.dir_deg as u16) << 24)
                        | (u64::from(l.cone_half_deg) << 40);
                    mix(&mut h, packed);
                }
            }
            h
        };

        // Full tile-snapped view key `(view_rev, fog_rev, cx, cy, ...)` for stationary `scene_key`.
        let gi_view_key = {
            let mut h = gi_glide_key;
            mix(&mut h, self.cached_view_rev);
            mix(&mut h, self.fog_data_rev);
            mix(
                &mut h,
                ((camera.cx as u32 as u64) << 32) | (camera.cy as u32 as u64),
            );
            mix(&mut h, visible_lights_hash);
            h
        };

        // During high-FPS walking/gliding (including across 1-tile `view_rev` boundaries!),
        // reuse the cached world-space GI cascade up to 33.3 ms (~30 Hz) and apply exact
        // world-space UV reprojection `gi_uv_offset` in `fs_radiance_composite` (0 CPU grid
        // build, 0 of 14+ GPU compute passes, zero delta-arrival RC spike!).
        if can_cache_keys && has_glides {
            if let Some(uv_off) = compute_rc_glide_reprojection_uv(
                self.rc_grid.cached_gi_glide_key,
                gi_glide_key,
                self.rc_grid.cached_gi_tile,
                (camera.cx, camera.cy),
                self.rc_grid.cached_gi_lights_hash,
                visible_lights_hash,
                self.rc_grid.cached_gi_time_ms,
                now_ms,
                self.rc_grid.cached_gi_camera_px,
                current_camera_px,
                [lw, lh],
            ) {
                if let Some(mut cached) = self.rc_grid.cached.take() {
                    cached.time_ms = now_ms;
                    cached.volumetric_beams = settings.volumetric_beams;
                    cached.dust_density = settings.dust_density;
                    cached.camera_px = current_camera_px;
                    cached.gi_uv_offset = uv_off;
                    cached.reuse_static_gi = true;
                    return cached;
                }
            }
        }

        // Quantize camera offset to the 256×256 SDF texel grid so sub-texel glide steps never
        // unnecessarily trigger 8 JFA `cs_build_sdf` compute passes.
        let rc_dim = crate::render::radiance_cascades::RC_SCENE_SIZE as f32;
        let sdf_cam_q = [
            (offset.camera[0] * rc_dim / lw).round() as i32,
            (offset.camera[1] * rc_dim / lh).round() as i32,
        ];

        // SDF depends only on wall occluders (`fog_grid` + fallback wall atoms when
        // `sight_solid_opaque.is_none()` + `extra_occluders`), quantized camera offset, and viewport size.
        let sdf_key = if can_cache_keys && (has_solid_opaque || !has_glides) {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            mix(&mut h, u64::from(view.is_some()));
            mix(&mut h, self.fog_data_rev);
            if let Some(fg) = self.cached_fog_grid.as_ref() {
                mix(&mut h, 1);
                mix(&mut h, ((fg.cols as u64) << 32) | fg.rows as u64);
            } else {
                mix(&mut h, 0);
            }
            mix(&mut h, u64::from(has_solid_opaque));
            if !has_solid_opaque {
                mix(&mut h, self.cached_view_rev);
                mix(
                    &mut h,
                    ((camera.cx as u32 as u64) << 32) | (camera.cy as u32 as u64),
                );
                mix(
                    &mut h,
                    ((camera.rx as u32 as u64) << 32) | (camera.ry as u32 as u64),
                );
            }
            mix(
                &mut h,
                ((sdf_cam_q[0] as u32 as u64) << 32) | (sdf_cam_q[1] as u32 as u64),
            );
            mix(
                &mut h,
                ((lw.to_bits() as u64) << 32) | lh.to_bits() as u64,
            );
            mix(&mut h, occ_hash);
            Some(h)
        } else {
            None
        };

        // Full CPU scene grid (`rgba` + `lights`) depends on tile-snapped view key + quantized
        // camera offset (and `!has_glides` so moving handheld lights update when throttled tick fires).
        let scene_key = if can_cache_keys && !has_glides {
            let mut h = sdf_key.unwrap_or(0xcbf2_9ce4_8422_2325u64);
            mix(&mut h, gi_view_key);
            mix(
                &mut h,
                ((offset.camera[0].to_bits() as u64) << 32) | offset.camera[1].to_bits() as u64,
            );
            Some(h)
        } else {
            None
        };

        if let Some(sk) = scene_key {
            if self.rc_grid.cached_cpu_key == Some(sk) {
                if let Some(mut cached) = self.rc_grid.cached.take() {
                    cached.time_ms = now_ms;
                    cached.volumetric_beams = settings.volumetric_beams;
                    cached.dust_density = settings.dust_density;
                    cached.gi_uv_offset = [0.0, 0.0];
                    cached.reuse_static_gi = false;
                    cached.scene_key = Some(sk);
                    cached.sdf_key = sdf_key;
                    self.rc_grid.cached_gi_time_ms = now_ms;
                    self.rc_grid.cached_gi_camera_px = current_camera_px;
                    self.rc_grid.cached_gi_view_key = Some(gi_view_key);
                    self.rc_grid.cached_gi_glide_key = Some(gi_glide_key);
                    self.rc_grid.cached_gi_tile = (camera.cx, camera.cy);
                    self.rc_grid.cached_gi_lights_hash = visible_lights_hash;
                    return cached;
                }
            }
        }

        let mut grid = self.rc_grid.build(
            view,
            camera,
            extra_lights,
            extra_occluders,
            now_ms,
            self.cached_fog_grid.as_ref(),
            offset.camera,
        );
        grid.volumetric_beams = settings.volumetric_beams;
        grid.dust_density = settings.dust_density;
        grid.gi_uv_offset = [0.0, 0.0];
        grid.scene_key = scene_key;
        grid.sdf_key = sdf_key;
        self.rc_grid.cached_cpu_key = scene_key;
        self.rc_grid.cached_gi_time_ms = now_ms;
        self.rc_grid.cached_gi_camera_px = current_camera_px;
        self.rc_grid.cached_gi_view_key = can_cache_keys.then_some(gi_view_key);
        self.rc_grid.cached_gi_glide_key = can_cache_keys.then_some(gi_glide_key);
        self.rc_grid.cached_gi_tile = (camera.cx, camera.cy);
        self.rc_grid.cached_gi_lights_hash = visible_lights_hash;
        grid
    }

    fn world_pipe(&mut self, device: &wgpu::Device, entry: &'static str) -> wgpu::RenderPipeline {
        self.world_pipelines
            .entry(entry)
            .or_insert_with(|| {
                Self::create_post_pipeline(
                    device,
                    &self.post_layout,
                    &self.shader_module,
                    entry,
                    entry,
                )
            })
            .clone()
    }
    #[allow(clippy::too_many_arguments)]
    fn world_post(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        settings: &RenderSettings,
        logical_size: [f32; 2],
        src: BgTexKey,
        mask: Option<usize>,
        dst: BgTexKey,
        cursor: &mut usize,
        draws: &mut usize,
    ) {
        let intensity = match settings.bloom {
            Bloom::Off => 0.,
            Bloom::Subtle => 0.12,
            Bloom::Medium => 0.25,
        };
        let u = PostUniformRaw {
            logical_size,
            offset_xy: [0.; 2],
            p0: [
                intensity,
                u8::from(mask.is_some()) as f32,
                u8::from(settings.tonemap == Tonemap::Aces) as f32,
                0.,
            ],
            p1: [0.; 4],
            color: [1.; 4],
        };
        let mut glow = src;
        if intensity > 0. {
            self.ensure_filter_half_targets(device, logical_size);
            glow = BgTexKey::FilterHalf(0);
            let pipe = self.world_pipe(device, "fs_down_emission");
            self.draw_fx(
                device,
                queue,
                encoder,
                &pipe,
                src,
                mask.map_or(src, BgTexKey::PlaneTarget),
                glow,
                u,
                true,
                cursor,
                draws,
            );
        }
        let pipe = self.world_pipe(device, "fs_up_resolve");
        self.draw_fx(
            device, queue, encoder, &pipe, src, glow, dst, u, true, cursor, draws,
        );
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn draw_fx(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipe: &wgpu::RenderPipeline,
        src: BgTexKey,
        aux: BgTexKey,
        dst: BgTexKey,
        u: PostUniformRaw,
        linear: bool,
        cursor: &mut usize,
        draws: &mut usize,
    ) {
        let offset = self.stage_post_slot(device, queue, cursor, u);
        let bg = if linear {
            self.ensure_post_bg_linear(device, src, aux);
            &self.cached_post_linear_bgs[&(src, aux)]
        } else {
            self.ensure_post_bg(device, src, aux);
            &self.cached_post_bgs[&(src, aux)]
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("world_effect"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.resolve_bg_tex_view(dst),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, bg, &[offset]);
        pass.draw(0..4, 0..1);
        drop(pass);
        *draws += 1;
        self.record_render_pass();
    }

    fn ensure_post_bg(&mut self, device: &wgpu::Device, src: BgTexKey, aux: BgTexKey) {
        if self.cached_post_bgs.touch(&(src, aux), self.frame_id) {
            return;
        }
        let src_view = self.resolve_bg_tex_view(src);
        let aux_view = self.resolve_bg_tex_view(aux);
        let bg = create_post_bg(
            device,
            &self.post_bgl,
            src_view,
            aux_view,
            &self.nearest_sampler,
            &self.post_buf,
            "cached_post_bg",
        );
        self.cached_post_bgs.insert((src, aux), bg, self.frame_id);
    }

    /// Ensure a cached `post_bgl` BindGroup exists for `(src, aux)` using bilinear sampling.
    #[inline]
    fn ensure_post_bg_linear(&mut self, device: &wgpu::Device, src: BgTexKey, aux: BgTexKey) {
        if self.cached_post_linear_bgs.touch(&(src, aux), self.frame_id) {
            return;
        }
        let src_view = self.resolve_bg_tex_view(src);
        let aux_view = self.resolve_bg_tex_view(aux);
        let bg = create_post_bg(
            device,
            &self.post_bgl,
            src_view,
            aux_view,
            &self.linear_sampler,
            &self.post_buf,
            "cached_post_linear_bg",
        );
        self.cached_post_linear_bgs
            .insert((src, aux), bg, self.frame_id);
    }

    /// Ensure a cached `plane_color_bgl` BindGroup exists for `src`.
    #[inline]
    fn ensure_plane_color_bg(&mut self, device: &wgpu::Device, src: BgTexKey) {
        if self.cached_plane_color_bgs.touch(&src, self.frame_id) {
            return;
        }
        let src_view = self.resolve_bg_tex_view(src);
        let bg = create_plane_color_bg(
            device,
            &self.plane_color_bgl,
            src_view,
            &self.nearest_sampler,
            &self.plane_color_buf,
        );
        self.cached_plane_color_bgs.insert(src, bg, self.frame_id);
    }

    /// Ensure a cached `color_filter_bgl` BindGroup exists for `src` (`fs_color_filter` with space).
    #[inline]
    fn ensure_color_filter_bg(&mut self, device: &wgpu::Device, src: BgTexKey) {
        if self.cached_color_filter_bgs.touch(&src, self.frame_id) {
            return;
        }
        let src_view = self.resolve_bg_tex_view(src);
        let bg = create_color_filter_bg(
            device,
            &self.color_filter_bgl,
            src_view,
            &self.nearest_sampler,
            &self.plane_color_buf,
        );
        self.cached_color_filter_bgs.insert(src, bg, self.frame_id);
    }

    /// Upload a BYOND filter `icon=` image (used by `alpha`, `displace`, `layer` filters) to a
    /// dedicated premultiplied 2D texture and return `(BgTexKey::FilterIcon(idx), [w, h])`.
    /// Bounded to [`MAX_FILTER_ICON_TEXTURES`] entries with LRU in-place replacement so ghost-mode
    /// traversal across the entire station never leaks VRAM or exhausts DX12 sampler descriptors.
    fn ensure_filter_icon_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        icon: &str,
    ) -> Option<(BgTexKey, [f32; 2])> {
        if let Some(&idx) = self.filter_icon_map.get(icon) {
            let entry = &mut self.filter_icon_textures[idx];
            entry.last_used_frame = self.frame_id;
            return Some((BgTexKey::FilterIcon(idx), [entry.width as f32, entry.height as f32]));
        }
        let sheet = assets.get_or_request(icon)?;
        // Extract the default `""` state frame (or frame 0) when the icon is a DMI sheet.
        let (w, h, rgba_straight) = if !sheet.meta.states.is_empty()
            && sheet.meta.width > 0
            && sheet.meta.height > 0
            && sheet.meta.width <= sheet.width
            && sheet.meta.height <= sheet.height
        {
            let cw = sheet.meta.width;
            let ch = sheet.meta.height;
            let cols = (sheet.width / cw).max(1) as usize;
            let slot = sheet
                .meta
                .states
                .get("")
                .map_or(0, |st| st.first_frame);
            let col = (slot % cols) as u32;
            let row0 = (slot / cols) as u32;
            let x0 = if (col + 1) * cw <= sheet.width { col * cw } else { 0 };
            let y0 = if (row0 + 1) * ch <= sheet.height { row0 * ch } else { 0 };
            let mut out = vec![0u8; (cw * ch * 4) as usize];
            for row in 0..ch as usize {
                let src_off = ((y0 as usize + row) * (sheet.width as usize) + x0 as usize) * 4;
                let dst_off = row * (cw as usize) * 4;
                out[dst_off..dst_off + (cw as usize) * 4]
                    .copy_from_slice(&sheet.rgba[src_off..src_off + (cw as usize) * 4]);
            }
            (cw, ch, out)
        } else {
            (sheet.width.max(1), sheet.height.max(1), sheet.rgba.clone())
        };
        // Premultiply RGB by alpha to match offscreen render target encoding.
        let mut premul = rgba_straight;
        for px in premul.chunks_exact_mut(4) {
            let a = u16::from(px[3]);
            px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
            px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
            px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dmrun_filter_icon_tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &premul,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let new_entry = FilterIconEntry {
            key: icon.to_string(),
            _texture: tex,
            view,
            width: w,
            height: h,
            last_used_frame: self.frame_id,
        };
        let idx = if self.filter_icon_textures.len() < MAX_FILTER_ICON_TEXTURES {
            let idx = self.filter_icon_textures.len();
            self.filter_icon_textures.push(new_entry);
            idx
        } else {
            // LRU replacement in-place (preferring entries not used during the active frame).
            let victim_idx = self
                .filter_icon_textures
                .iter()
                .enumerate()
                .filter(|(_, e)| e.last_used_frame < self.frame_id)
                .min_by_key(|(_, e)| e.last_used_frame)
                .map(|(i, _)| i)
                .or_else(|| {
                    self.filter_icon_textures
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, e)| e.last_used_frame)
                        .map(|(i, _)| i)
                })
                .unwrap_or(0);
            let old_key = self.filter_icon_textures[victim_idx].key.clone();
            self.filter_icon_map.remove(&old_key);
            let victim_bg = BgTexKey::FilterIcon(victim_idx);
            self.cached_post_bgs
                .retain(|(a, b), _| *a != victim_bg && *b != victim_bg);
            self.cached_post_linear_bgs
                .retain(|(a, b), _| *a != victim_bg && *b != victim_bg);
            self.cached_plane_color_bgs.retain(|k, _| *k != victim_bg);
            self.cached_color_filter_bgs.retain(|k, _| *k != victim_bg);
            self.filter_icon_textures[victim_idx] = new_entry;
            victim_idx
        };
        self.filter_icon_map.insert(icon.to_string(), idx);
        Some((BgTexKey::FilterIcon(idx), [w as f32, h as f32]))
    }

    /// Measure isolated GPU execution time (in ms) of the 2D Radiance Cascades pass
    /// by running `iterations` synchronized GPU submissions (used exclusively by benchmarks).
    #[allow(clippy::too_many_arguments)]
    pub fn benchmark_radiance_cascades_ms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        settings: &RenderSettings,
        now_ms: f64,
        extras: Option<&SceneExtras>,
        iterations: usize,
    ) -> Vec<f64> {
        let iters = iterations.max(1);
        let logical = camera.logical_view_size();
        let extra_lights = extras.map_or(&[][..], |ex| &ex.extra_lights);
        let extra_occluders = extras.map_or(&[][..], |ex| &ex.extra_occluders);
        let grid = build_radiance_scene_grid(view, camera, extra_lights, extra_occluders, now_ms);

        let scratch = create_offscreen_target(
            device,
            "rc_bench_src",
            self.output_target.width,
            self.output_target.height,
            self.supports_view_formats,
        );

        let shader = &self.shader_module;
        let rc_pass = self
            .radiance_cascades
            .get_or_insert_with(|| RadianceCascadesPass::new(device, shader, TARGET_FORMAT));

        for _ in 0..4 {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rc_isolated_warmup_encoder"),
            });
            rc_pass.execute(
                device,
                queue,
                &mut enc,
                &grid,
                &scratch.view,
                &self.output_target.view,
                logical.raw(),
                settings.gi_intensity,
            );
            queue.submit(Some(enc.finish()));
            device.poll(wgpu::Maintain::Wait);
        }

        let mut samples = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t0 = Instant::now();
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rc_isolated_bench_encoder"),
            });
            rc_pass.execute(
                device,
                queue,
                &mut enc,
                &grid,
                &scratch.view,
                &self.output_target.view,
                logical.raw(),
                settings.gi_intensity,
            );
            queue.submit(Some(enc.finish()));
            device.poll(wgpu::Maintain::Wait);
            samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        samples
    }

    fn ensure_plane_targets(&mut self, device: &wgpu::Device, count: usize) {
        let count = count.clamp(6, MAX_PLANE_TARGETS_HARD_CEILING);
        let w = self.output_target.width;
        let h = self.output_target.height;
        if self
            .plane_targets
            .first()
            .is_some_and(|t| t.width != w || t.height != h)
        {
            self.plane_targets.clear();
            self.plane_targets_shrink_countdown = 0;
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
            self.cached_plane_color_bgs.clear();
            self.cached_color_filter_bgs.clear();
        }
        if self.plane_targets.len() < count {
            self.plane_targets_shrink_countdown = 0;
            while self.plane_targets.len() < count {
                let idx = self.plane_targets.len();
                self.plane_targets.push(create_plane_target(
                    device,
                    &format!("dmrun_plane_target_{idx}"),
                    w,
                    h,
                ));
            }
        } else if self.plane_targets.len() > count.saturating_add(4) {
            self.plane_targets_shrink_countdown =
                self.plane_targets_shrink_countdown.saturating_add(1);
            if self.plane_targets_shrink_countdown >= PLANE_TARGET_SHRINK_FRAMES {
                self.plane_targets.truncate(count);
                self.plane_targets_shrink_countdown = 0;
                let is_shrunk = |k: &BgTexKey| matches!(*k, BgTexKey::PlaneTarget(slot) if slot >= count);
                self.cached_post_bgs
                    .retain(|(a, b), _| !is_shrunk(a) && !is_shrunk(b));
                self.cached_post_linear_bgs
                    .retain(|(a, b), _| !is_shrunk(a) && !is_shrunk(b));
                self.cached_plane_color_bgs.retain(|k, _| !is_shrunk(k));
                self.cached_color_filter_bgs.retain(|k, _| !is_shrunk(k));
                device.poll(wgpu::Maintain::Poll);
            }
        } else {
            self.plane_targets_shrink_countdown = 0;
        }
    }

    /// Ensure compact half-logical-res ping-pong targets (`160..=512 × 120..=384`, clamped to
    /// `output_target` dims) exist for `bloom` extract + separable H/V blur passes.
    fn ensure_filter_half_targets(
        &mut self,
        device: &wgpu::Device,
        logical_size: [f32; 2],
    ) -> (u32, u32) {
        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let hw = ((logical_size[0] * 0.5).round() as u32)
            .clamp(160, 512)
            .min(out_w);
        let hh = ((logical_size[1] * 0.5).round() as u32)
            .clamp(120, 384)
            .min(out_h);
        let needs_alloc = self
            .filter_half_targets
            .as_ref()
            .is_none_or(|pair| pair[0].width != hw || pair[0].height != hh);
        if needs_alloc {
            self.cached_post_bgs.retain(|(a, b), _| {
                !matches!(a, BgTexKey::FilterHalf(_)) && !matches!(b, BgTexKey::FilterHalf(_))
            });
            self.cached_post_linear_bgs.retain(|(a, b), _| {
                !matches!(a, BgTexKey::FilterHalf(_)) && !matches!(b, BgTexKey::FilterHalf(_))
            });
            let t0 = create_plane_target(device, "dmrun_filter_half_0", hw, hh);
            let t1 = create_plane_target(device, "dmrun_filter_half_1", hw, hh);
            self.filter_half_targets = Some([t0, t1]);
        }
        (hw, hh)
    }

    fn ensure_storage_capacities(
        &mut self,
        device: &wgpu::Device,
        need_instances: usize,
        need_cms: usize,
    ) {
        let mut changed = false;
        if need_instances > self.instance_capacity {
            let new_cap = need_instances
                .next_power_of_two()
                .max(INITIAL_INSTANCE_CAPACITY);
            self.instance_buf = create_storage_buf(
                device,
                "mega_atlas_sprite_instances",
                new_cap * std::mem::size_of::<SpriteInstanceCompact>(),
            );
            self.instance_capacity = new_cap;
            changed = true;
        }
        if need_cms > self.cm_capacity {
            let new_cap = need_cms.next_power_of_two().max(INITIAL_CM_CAPACITY);
            self.color_matrix_buf = create_storage_buf(
                device,
                "mega_atlas_color_matrices",
                new_cap * std::mem::size_of::<ColorMatrixGpu>(),
            );
            self.cm_capacity = new_cap;
            changed = true;
        }
        if changed {
            self.atlas_scene_bg = create_atlas_scene_bg(
                device,
                &self.atlas_scene_bgl,
                &self.viewport_buf,
                &self.instance_buf,
                &self.color_matrix_buf,
            );
        }
    }

    /// Fast 2-pass noise-free Soft-Ray GPU 2D DDA Fog-of-War:
    /// - Pass 1 (`fs_fog_vis_mask`): evaluates deterministic 1D transverse aperture quadrature with
    ///   adaptive binary edge refinement and 3/5-ray early-out into a full-logical-res `fog_vis_target`
    ///   (capped <=1024px, still far smaller than 2.5K/4K HiDPI output while keeping crisp 1:1 tile edges).
    /// - Pass 2 (`fs_fog_composite`): full-res composite reading bit-exact scene texels via
    ///   `textureLoad` and smoothstep-UV bilinearly upsampled soft visibility from `fog_vis_target`.
    #[allow(clippy::too_many_arguments)]
    fn encode_two_pass_fog(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        src_key: BgTexKey,
        dst_key: BgTexKey,
        dst_load_op: wgpu::LoadOp<wgpu::Color>,
        logical_size: [f32; 2],
        q_cam: [f32; 2],
        eye_tile: [f32; 2],
        post_slot_cursor: &mut usize,
        draw_calls: &mut usize,
    ) -> bool {
        self.sync_fog_texture(device, queue);
        let Some((_, _, fcols, frows)) = self.fog_tex.as_ref() else {
            return false;
        };
        let fcols_f = *fcols as f32;
        let frows_f = *frows as f32;
        let fog_mode = if (self.cached_sight_flags & SEE_TURFS) != 0 {
            1.0
        } else {
            0.0
        };

        // Tiered visibility mask target (0.5x <=512px on constrained GPUs, 0.75x <=768px on discrete GPUs).
        let max_dim = logical_size[0].max(logical_size[1]).max(1.0);
        let (base_scale, max_cap) = if self.is_constrained_gpu {
            (0.5_f32, 512.0_f32)
        } else {
            (0.75_f32, 768.0_f32)
        };
        let mask_scale = (max_cap / max_dim).min(base_scale);
        let vis_w = (logical_size[0] * mask_scale).round().clamp(64.0, max_cap) as u32;
        let vis_h = (logical_size[1] * mask_scale).round().clamp(64.0, max_cap) as u32;
        let need_vis_alloc = match &self.fog_vis_target {
            Some(t) => t.width != vis_w || t.height != vis_h,
            None => true,
        };
        if need_vis_alloc {
            self.fog_vis_target = Some(create_plane_target(
                device,
                "dmrun_fog_vis_mask",
                vis_w,
                vis_h,
            ));
            self.fog_vis_cache_key = None;
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
        }

        // Quantize `q_cam` and `eye_tile` cleanly to 0.25 logical px (well below 1 FogVis texel
        // of 1.33–2.0 logical px) so -0.0/+0.0 and tiny sub-quarter-pixel float jitter never
        // trigger redundant Pass-1 soft-ray DDA invalidations!
        let q_cam_q = [
            (q_cam[0] * 4.0).round() as i32,
            (q_cam[1] * 4.0).round() as i32,
        ];
        let eye_q = [
            (eye_tile[0] * 128.0).round() as i32,
            (eye_tile[1] * 128.0).round() as i32,
        ];
        let fog_cam = [q_cam_q[0] as f32 * 0.25, q_cam_q[1] as f32 * 0.25];
        let fog_eye = [eye_q[0] as f32 / 128.0, eye_q[1] as f32 / 128.0];

        let offset = self.stage_post_slot(
            device,
            queue,
            post_slot_cursor,
            PostUniformRaw {
                logical_size,
                offset_xy: [-fog_cam[0], -fog_cam[1]],
                p0: [fog_eye[0], fog_eye[1], fcols_f, frows_f],
                p1: [fog_mode, 32.0, 0.0, 0.0],
                color: [1.0; 4],
            },
        );

        let vis_cache_key = (
            self.fog_uploaded_rev,
            vis_w,
            vis_h,
            [logical_size[0].to_bits(), logical_size[1].to_bits()],
            q_cam_q,
            eye_q,
            fog_mode.to_bits(),
        );
        // Pass 1: Compact noise-free soft-ray visibility mask (`Fog` -> `FogVis`), skipped when unchanged.
        if self.fog_vis_cache_key != Some(vis_cache_key) {
            self.ensure_fog_vis_pipeline(device);
            self.ensure_post_bg(device, BgTexKey::Fog, BgTexKey::Fog);
            let bg_mask = &self.cached_post_bgs[&(BgTexKey::Fog, BgTexKey::Fog)];
            if let (Some(vis_target), Some(fog_vis_pipe)) =
                (self.fog_vis_target.as_ref(), self.fog_vis_pipeline.as_ref())
            {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_fog_vis_mask_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vis_target.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                rpass.set_pipeline(fog_vis_pipe);
                rpass.set_bind_group(0, bg_mask, &[offset]);
                rpass.draw(0..4, 0..1);
                drop(rpass);
                *draw_calls += 1;
                self.record_render_pass();
                self.fog_vis_cache_key = Some(vis_cache_key);
            }
        }

        // Pass 2: Full-res scene + hardware-bilinear soft visibility composite (`src_key`, `FogVis` -> `dst_key`).
        self.ensure_fog_composite_pipeline(device);
        self.ensure_post_bg_linear(device, src_key, BgTexKey::FogVis);
        let bg_comp = &self.cached_post_linear_bgs[&(src_key, BgTexKey::FogVis)];
        let dst_view = self.resolve_bg_tex_view(dst_key);
        let fog_comp_pipe = self
            .fog_composite_pipeline
            .as_ref()
            .expect("fog_composite_pipeline initialized");
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("dmrun_fog_composite_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: dst_load_op,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        rpass.set_pipeline(fog_comp_pipe);
        rpass.set_bind_group(0, bg_comp, &[offset]);
        rpass.draw(0..4, 0..1);
        drop(rpass);
        *draw_calls += 1;
        self.record_render_pass();
        true
    }

    /// Upload `cached_fog_grid` ONLY when its data revision actually changed (20Hz, not 240Hz!).
    fn sync_fog_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(fog) = &self.cached_fog_grid else {
            return;
        };
        let needs_alloc = match &self.fog_tex {
            Some((_, _, w, h)) => *w != fog.cols || *h != fog.rows,
            None => true,
        };
        if needs_alloc {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("fog_grid_tex"),
                size: wgpu::Extent3d {
                    width: fog.cols.max(1),
                    height: fog.rows.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TARGET_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.fog_tex = Some((tex, view, fog.cols, fog.rows));
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
            self.fog_uploaded_rev = 0;
        }
        if self.fog_uploaded_rev != self.fog_data_rev {
            if let Some((tex, _, _, _)) = &self.fog_tex {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &fog.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(fog.cols * 4),
                        rows_per_image: Some(fog.rows),
                    },
                    wgpu::Extent3d {
                        width: fog.cols,
                        height: fog.rows,
                        depth_or_array_layers: 1,
                    },
                );
                self.fog_uploaded_rev = self.fog_data_rev;
            }
        }
    }
}

/// Compute each op's effective root sort key (for grouped ops, inherits the outermost group anchor's
fn compute_static_root_sort_keys(ops: &[StaticOpEntry], out: &mut Vec<OpSortKey>) {
    out.clear();
    out.reserve(ops.len());
    let has_groups = ops.iter().any(|op| op.group.is_some());
    if !has_groups {
        for op in ops {
            out.push(OpSortKey::from_static_op(op));
        }
        return;
    }

    let mut parent_of: HashMap<u64, Option<u64>> = HashMap::new();
    let mut anchor_key: HashMap<u64, OpSortKey> = HashMap::new();
    for op in ops {
        if op.group_anchor {
            if let Some(gid) = op.group {
                parent_of.insert(gid, op.parent_group);
                anchor_key.insert(gid, OpSortKey::from_static_op(op));
            }
        }
    }

    for op in ops {
        let key = if let Some(mut gid) = op.group {
            let mut guard = 0usize;
            while let Some(Some(par)) = parent_of.get(&gid) {
                if !anchor_key.contains_key(par) || guard >= 16 {
                    break;
                }
                gid = *par;
                guard += 1;
            }
            anchor_key
                .get(&gid)
                .copied()
                .unwrap_or_else(|| OpSortKey::from_static_op(op))
        } else {
            OpSortKey::from_static_op(op)
        };
        out.push(key);
    }
}

#[inline]
fn compare_static_ops(a: &StaticOpEntry, b: &StaticOpEntry) -> Ordering {
    compare_depth(
        a.plane, a.layer, a.stack_seq, a.sub, a.screen, a.side_y, a.side_row, a.seq,
        b.plane, b.layer, b.stack_seq, b.sub, b.screen, b.side_y, b.side_row, b.seq,
        false,
    )
}

/// Order compositor-private `StaticOpEntry`s matching `order_grouped_ops` / `order_grouped_ops_baseline`
/// 1:1 while avoiding `DrawOp` `String` copies.
fn order_grouped_static_ops(
    mut ops: Vec<StaticOpEntry>,
    apply_side_map_overlaps: bool,
) -> Vec<StaticOpEntry> {
    if !ops.iter().any(|op| op.group.is_some()) {
        ops.sort_by(compare_static_ops);
        if apply_side_map_overlaps && ops.iter().any(|op| op.side_y.is_some()) {
            resolve_side_map_overlaps(&mut ops, StaticOpEntry::overlap_key);
        }
        return ops;
    }

    #[inline]
    fn compare_group_members(a: &StaticOpEntry, b: &StaticOpEntry) -> Ordering {
        compare_depth(
            a.plane, a.layer, a.stack_seq, a.sub, a.screen, a.side_y, a.side_row, a.seq,
            b.plane, b.layer, b.stack_seq, b.sub, b.screen, b.side_y, b.side_row, b.seq,
            true,
        )
    }

    struct GroupNode {
        anchor: Option<StaticOpEntry>,
        parent: Option<u64>,
        members: Vec<StaticOpEntry>,
    }

    enum Unit {
        Leaf(StaticOpEntry),
        Group {
            anchor: StaticOpEntry,
            items: Vec<Unit>,
        },
    }

    impl Unit {
        fn key(&self) -> &StaticOpEntry {
            match self {
                Self::Leaf(op) => op,
                Self::Group { anchor, .. } => anchor,
            }
        }

        fn expand(self, out: &mut Vec<StaticOpEntry>) {
            match self {
                Self::Leaf(op) => out.push(op),
                Self::Group { anchor, items } => {
                    out.push(anchor);
                    for item in items {
                        item.expand(out);
                    }
                }
            }
        }
    }

    let mut group_nodes: HashMap<u64, GroupNode> = HashMap::new();
    let mut group_order: Vec<u64> = Vec::new();
    let mut plain: Vec<StaticOpEntry> = Vec::new();

    for op in ops {
        let Some(gid) = op.group else {
            plain.push(op);
            continue;
        };
        let entry = group_nodes.entry(gid).or_insert_with(|| {
            group_order.push(gid);
            GroupNode {
                anchor: None,
                parent: None,
                members: Vec::new(),
            }
        });
        if op.group_anchor {
            entry.parent = op.parent_group;
            entry.anchor = Some(op);
        } else {
            entry.members.push(op);
        }
    }

    let mut children_of: HashMap<u64, Vec<u64>> = HashMap::new();
    for &gid in &group_order {
        if let Some(parent) = group_nodes.get(&gid).and_then(|n| n.parent) {
            children_of.entry(parent).or_default().push(gid);
        }
    }

    fn build_group(
        gid: u64,
        nodes: &mut HashMap<u64, GroupNode>,
        children_of: &HashMap<u64, Vec<u64>>,
        built: &mut HashSet<u64>,
    ) -> Option<Unit> {
        if built.contains(&gid) {
            return None;
        }
        let has_anchor = nodes.get(&gid).and_then(|n| n.anchor.as_ref()).is_some();
        if !has_anchor {
            return None;
        }
        built.insert(gid);
        let node = nodes.remove(&gid)?;
        let anchor = node.anchor?;
        let mut items: Vec<Unit> = node.members.into_iter().map(Unit::Leaf).collect();
        if let Some(child_ids) = children_of.get(&gid) {
            for &cid in child_ids {
                if let Some(unit) = build_group(cid, nodes, children_of, built) {
                    items.push(unit);
                }
            }
        }
        items.sort_by(|a, b| compare_group_members(a.key(), b.key()));
        Some(Unit::Group { anchor, items })
    }

    let mut built: HashSet<u64> = HashSet::new();
    let mut root_units: Vec<Unit> = plain.into_iter().map(Unit::Leaf).collect();

    for &gid in &group_order {
        let is_top = group_nodes.get(&gid).is_some_and(|n| n.parent.is_none());
        if !is_top {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(unit);
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Unit::Leaf(op));
            }
        }
    }

    for &gid in &group_order {
        if built.contains(&gid) {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(unit);
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Unit::Leaf(op));
            }
        }
    }

    root_units.sort_by(|a, b| compare_static_ops(a.key(), b.key()));
    if apply_side_map_overlaps && root_units.iter().any(|u| u.key().side_y.is_some()) {
        resolve_side_map_overlaps(&mut root_units, |u| u.key().overlap_key());
    }

    let mut result = Vec::new();
    for unit in root_units {
        unit.expand(&mut result);
    }
    result
}

/// sort key so static/dynamic merge never splits a contiguous `KEEP_TOGETHER` / filtered group).
fn compute_root_sort_keys(ops: &[DrawOp], out: &mut Vec<OpSortKey>) {
    out.clear();
    out.reserve(ops.len());
    let has_groups = ops.iter().any(|op| op.group.is_some());
    if !has_groups {
        for op in ops {
            out.push(OpSortKey::from_op(op));
        }
        return;
    }

    let mut parent_of: HashMap<u64, Option<u64>> = HashMap::new();
    let mut anchor_key: HashMap<u64, OpSortKey> = HashMap::new();
    for op in ops {
        if op.group_anchor {
            if let Some(gid) = op.group {
                parent_of.insert(gid, op.parent_group);
                anchor_key.insert(gid, OpSortKey::from_op(op));
            }
        }
    }

    for op in ops {
        let key = if let Some(mut gid) = op.group {
            let mut guard = 0usize;
            while let Some(Some(par)) = parent_of.get(&gid) {
                if !anchor_key.contains_key(par) || guard >= 16 {
                    break;
                }
                gid = *par;
                guard += 1;
            }
            anchor_key
                .get(&gid)
                .copied()
                .unwrap_or_else(|| OpSortKey::from_op(op))
        } else {
            OpSortKey::from_op(op)
        };
        out.push(key);
    }
}

#[inline]
fn draw_op_overlap_key(op: &DrawOp, glide_y_round: f32) -> SideMapOverlapKey {
    SideMapOverlapKey {
        plane: op.plane,
        layer: op.layer,
        screen: op.screen,
        side_y: op.side_y,
        side_phys_y: op.side_phys_y,
        vis_x: (op.tx as f32) * 32.0 + op.px,
        vis_y: (op.ty as f32) * 32.0 + op.py + glide_y_round,
    }
}

/// Order `DrawOp`s into contiguous `KEEP_TOGETHER` / filtered group trees in monotonic
/// baseline `compare_draw_ops` order (without `resolve_side_map_overlaps`), matching
/// `crate::scene::layer::order_grouped_ops` 1:1 on group construction so static and dynamic
/// streams can merge monotonically before unified `SIDE_MAP` overlap resolution.
fn order_grouped_ops_baseline(mut ops: Vec<DrawOp>) -> Vec<DrawOp> {
    if !ops.iter().any(|op| op.group.is_some()) {
        ops.sort_by(compare_draw_ops);
        return ops;
    }

    #[inline]
    fn compare_group_members(a: &DrawOp, b: &DrawOp) -> Ordering {
        compare_depth(
            a.plane, a.layer, a.stack_seq, a.sub, a.screen, a.side_y, a.side_row, a.seq,
            b.plane, b.layer, b.stack_seq, b.sub, b.screen, b.side_y, b.side_row, b.seq,
            true,
        )
    }

    struct GroupNode {
        anchor: Option<DrawOp>,
        parent: Option<u64>,
        members: Vec<DrawOp>,
    }

    enum Unit {
        Leaf(DrawOp),
        Group { anchor: DrawOp, items: Vec<Unit> },
    }

    impl Unit {
        fn key(&self) -> &DrawOp {
            match self {
                Self::Leaf(op) => op,
                Self::Group { anchor, .. } => anchor,
            }
        }

        fn expand(self, out: &mut Vec<DrawOp>) {
            match self {
                Self::Leaf(op) => out.push(op),
                Self::Group { anchor, items } => {
                    out.push(anchor);
                    for item in items {
                        item.expand(out);
                    }
                }
            }
        }
    }

    let mut group_nodes: HashMap<u64, GroupNode> = HashMap::new();
    let mut group_order: Vec<u64> = Vec::new();
    let mut plain: Vec<DrawOp> = Vec::new();

    for op in ops {
        let Some(gid) = op.group else {
            plain.push(op);
            continue;
        };
        let entry = group_nodes.entry(gid).or_insert_with(|| {
            group_order.push(gid);
            GroupNode {
                anchor: None,
                parent: None,
                members: Vec::new(),
            }
        });
        if op.group_anchor {
            entry.parent = op.parent_group;
            entry.anchor = Some(op);
        } else {
            entry.members.push(op);
        }
    }

    let mut children_of: HashMap<u64, Vec<u64>> = HashMap::new();
    for &gid in &group_order {
        if let Some(parent) = group_nodes.get(&gid).and_then(|n| n.parent) {
            children_of.entry(parent).or_default().push(gid);
        }
    }

    fn build_group(
        gid: u64,
        nodes: &mut HashMap<u64, GroupNode>,
        children_of: &HashMap<u64, Vec<u64>>,
        built: &mut HashSet<u64>,
    ) -> Option<Unit> {
        if built.contains(&gid) {
            return None;
        }
        let has_anchor = nodes.get(&gid).and_then(|n| n.anchor.as_ref()).is_some();
        if !has_anchor {
            return None;
        }
        built.insert(gid);
        let node = nodes.remove(&gid)?;
        let anchor = node.anchor?;
        let mut items: Vec<Unit> = node.members.into_iter().map(Unit::Leaf).collect();
        if let Some(child_ids) = children_of.get(&gid) {
            for &cid in child_ids {
                if let Some(unit) = build_group(cid, nodes, children_of, built) {
                    items.push(unit);
                }
            }
        }
        items.sort_by(|a, b| compare_group_members(a.key(), b.key()));
        Some(Unit::Group { anchor, items })
    }

    let mut built: HashSet<u64> = HashSet::new();
    let mut root_units: Vec<Unit> = plain.into_iter().map(Unit::Leaf).collect();

    for &gid in &group_order {
        let is_top = group_nodes.get(&gid).is_some_and(|n| n.parent.is_none());
        if !is_top {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(unit);
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Unit::Leaf(op));
            }
        }
    }

    for &gid in &group_order {
        if built.contains(&gid) {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(unit);
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Unit::Leaf(op));
            }
        }
    }

    root_units.sort_by(|a, b| compare_draw_ops(a.key(), b.key()));

    let mut result = Vec::new();
    for unit in root_units {
        unit.expand(&mut result);
    }
    result
}

/// Partition a baseline-ordered `prepared_static_ops` slice into indivisible top-level
/// root units (single plain ops or contiguous outermost `KEEP_TOGETHER` / filtered group trees).
fn extract_prepared_static_units(ops: &[PreparedStaticOp], out: &mut Vec<StaticUnitSpan>) {
    out.clear();
    let mut open_stack: Vec<u64> = Vec::with_capacity(8);
    let mut unit_start: Option<usize> = None;
    let mut unit_sort_key: Option<OpSortKey> = None;
    let mut unit_overlap_key: Option<SideMapOverlapKey> = None;

    for (i, op) in ops.iter().enumerate() {
        let (is_anchor, group, parent_group) = match &op.kind {
            PreparedStaticKind::GroupAnchor {
                gid, parent_group, ..
            } => (true, Some(*gid), *parent_group),
            PreparedStaticKind::Sprite { group, .. }
            | PreparedStaticKind::Relay { group, .. }
            | PreparedStaticKind::PendingSprite { group, .. }
            | PreparedStaticKind::Empty { group } => (false, *group, None),
        };
        let belongs_to_open_unit = if open_stack.is_empty() {
            false
        } else if is_anchor {
            parent_group.is_some_and(|pg| open_stack.contains(&pg))
        } else {
            group.is_some_and(|g| open_stack.contains(&g))
        };

        if belongs_to_open_unit {
            let keep_gid = if is_anchor {
                parent_group.unwrap()
            } else {
                group.unwrap()
            };
            while open_stack.last().copied() != Some(keep_gid) {
                open_stack.pop();
            }
            if is_anchor {
                if let Some(gid) = group {
                    open_stack.push(gid);
                }
            }
        } else {
            if let Some(start) = unit_start {
                out.push(StaticUnitSpan {
                    start,
                    end: i,
                    sort_key: unit_sort_key.unwrap(),
                    overlap_key: unit_overlap_key.unwrap(),
                });
            }
            open_stack.clear();
            unit_start = Some(i);
            unit_sort_key = Some(op.sort_key);
            unit_overlap_key = Some(op.overlap_key);
            if is_anchor {
                if let Some(gid) = group {
                    open_stack.push(gid);
                }
            }
        }
    }

    if let Some(start) = unit_start {
        out.push(StaticUnitSpan {
            start,
            end: ops.len(),
            sort_key: unit_sort_key.unwrap(),
            overlap_key: unit_overlap_key.unwrap(),
        });
    }
}

/// Partition a baseline-ordered dynamic `DrawOp` slice into indivisible top-level root units,
/// incorporating each gliding world atom's live vertical glide offset into `vis_y`.
fn extract_dyn_units(
    ops: &[DrawOp],
    keys: &[OpSortKey],
    camera: &CameraFollow,
    now_ms: f64,
    out: &mut Vec<StaticUnitSpan>,
) {
    debug_assert_eq!(ops.len(), keys.len());
    out.clear();
    let mut open_stack: Vec<u64> = Vec::with_capacity(8);
    let mut unit_start: Option<usize> = None;
    let mut unit_sort_key: Option<OpSortKey> = None;
    let mut unit_overlap_key: Option<SideMapOverlapKey> = None;

    for (i, op) in ops.iter().enumerate() {
        let is_anchor = op.group_anchor;
        let group = op.group;
        let parent_group = op.parent_group;
        let belongs_to_open_unit = if open_stack.is_empty() {
            false
        } else if is_anchor {
            parent_group.is_some_and(|pg| open_stack.contains(&pg))
        } else {
            group.is_some_and(|g| open_stack.contains(&g))
        };

        if belongs_to_open_unit {
            let keep_gid = if is_anchor {
                parent_group.unwrap()
            } else {
                group.unwrap()
            };
            while open_stack.last().copied() != Some(keep_gid) {
                open_stack.pop();
            }
            if is_anchor {
                if let Some(gid) = group {
                    open_stack.push(gid);
                }
            }
        } else {
            if let Some(start) = unit_start {
                out.push(StaticUnitSpan {
                    start,
                    end: i,
                    sort_key: unit_sort_key.unwrap(),
                    overlap_key: unit_overlap_key.unwrap(),
                });
            }
            open_stack.clear();
            unit_start = None;
            if !is_anchor && op.alpha <= 0.0 {
                continue;
            }
            let glide_y_round = if op.abs.is_none() && op.side_y.is_some() {
                camera.atom_offset(op.id, now_ms)[1].round()
            } else {
                0.0
            };
            unit_start = Some(i);
            unit_sort_key = Some(keys[i]);
            unit_overlap_key = Some(draw_op_overlap_key(op, glide_y_round));
            if is_anchor {
                if let Some(gid) = group {
                    open_stack.push(gid);
                }
            }
        }
    }

    if let Some(start) = unit_start {
        out.push(StaticUnitSpan {
            start,
            end: ops.len(),
            sort_key: unit_sort_key.unwrap(),
            overlap_key: unit_overlap_key.unwrap(),
        });
    }
}

/// Merge monotonic baseline-ordered static and dynamic root units and resolve BYOND 516
/// `SIDE_MAP` physical-Y overlaps across the unified stream without cloning any `DrawOp`.
fn merge_side_map_units(
    static_units: &[StaticUnitSpan],
    dyn_units: &[StaticUnitSpan],
    out: &mut Vec<MergedUnit>,
) {
    out.clear();
    out.reserve(static_units.len() + dyn_units.len());
    let mut su = 0usize;
    let mut du = 0usize;
    while su < static_units.len() && du < dyn_units.len() {
        if dyn_units[du]
            .sort_key
            .cmp_depth(&static_units[su].sort_key)
            == Ordering::Less
        {
            let u = dyn_units[du];
            out.push(MergedUnit {
                source: MergeUnitSource::Dynamic(u.start, u.end),
                sort_key: u.sort_key,
                overlap_key: u.overlap_key,
            });
            du += 1;
        } else {
            let u = static_units[su];
            out.push(MergedUnit {
                source: MergeUnitSource::Static(u.start, u.end),
                sort_key: u.sort_key,
                overlap_key: u.overlap_key,
            });
            su += 1;
        }
    }
    while su < static_units.len() {
        let u = static_units[su];
        out.push(MergedUnit {
            source: MergeUnitSource::Static(u.start, u.end),
            sort_key: u.sort_key,
            overlap_key: u.overlap_key,
        });
        su += 1;
    }
    while du < dyn_units.len() {
        let u = dyn_units[du];
        out.push(MergedUnit {
            source: MergeUnitSource::Dynamic(u.start, u.end),
            sort_key: u.sort_key,
            overlap_key: u.overlap_key,
        });
        du += 1;
    }
    resolve_side_map_overlaps(out, |u| u.overlap_key);
}

/// Collect a top-level particle emitter anchor from an atom.
fn collect_particle_anchors(
    atom: &AtomRow,
    abs: Option<[f32; 2]>,
    seq: u64,
    spec: &Value,
    side_map: bool,
    out: &mut Vec<ParticleAnchorEntry>,
) {
    let px = atom.anchor_x.unwrap_or(0.0)
        + atom.app.x.unwrap_or(0.0)
        + atom.app.w.unwrap_or(0.0);
    let py = atom.anchor_y.unwrap_or(0.0)
        + atom.app.y.unwrap_or(0.0)
        + atom.app.z.unwrap_or(0.0);
    let anchor_y = atom.anchor_y.unwrap_or(0.0);
    let eff_y = atom.app.y.unwrap_or(0.0);
    let (side_y, side_row) = if side_map && abs.is_none() {
        let step_y = atom.app.step.map_or(0.0, |s| s[1]);
        let bsr = side_map_step_row(atom.y, step_y);
        let acc = anchor_y + (eff_y - step_y);
        (
            Some((atom.y as f32) * 32.0 + anchor_y + eff_y),
            Some(side_map_offset_row(bsr, acc)),
        )
    } else {
        (None, None)
    };
    let plane = atom.app.p.or(atom.loc_plane).unwrap_or(0);
    let default_layer = match atom.rank {
        0 => 2.0,
        1 => 3.0,
        _ => 4.0,
    };
    let layer = atom.app.l.unwrap_or(default_layer);
    out.push(ParticleAnchorEntry {
        atom_id: atom.app.oid.unwrap_or(atom.id),
        tx: atom.x,
        ty: atom.y,
        abs,
        world_camera_locked: false,
        px,
        py,
        plane,
        layer,
        sub: 0.0,
        side_y,
        side_row,
        seq,
        group: None,
        transform: atom.app.tr,
        blend: atom.app.b.unwrap_or(0),
        alpha: (atom.app.a.unwrap_or(255.0) / 255.0).clamp(0.0, 1.0),
        spec: Arc::new(spec.clone()),
    });
}

/// Recursively collect particle anchors nested inside overlays/underlays (`app.o`, `app.u`).
fn collect_nested_particle_anchors(
    atom: &AtomRow,
    abs: Option<[f32; 2]>,
    seq: u64,
    side_map: bool,
    out: &mut Vec<ParticleAnchorEntry>,
) {
    #[allow(clippy::too_many_arguments)]
    fn walk(
        atom: &AtomRow,
        app: &App,
        abs: Option<[f32; 2]>,
        px: f32,
        py: f32,
        plane: i32,
        layer: f32,
        alpha: f32,
        side_y: Option<f32>,
        base_step_row: i32,
        pixel_accum: f32,
        side_row: Option<i32>,
        locked_side: Option<(f32, Option<i32>)>,
        seq: u64,
        out: &mut Vec<ParticleAnchorEntry>,
    ) {
        let keep_together = (app.f.unwrap_or(0) & 32) != 0;
        let child_lock = if keep_together {
            locked_side.or_else(|| side_y.map(|sy| (sy, side_row)))
        } else {
            locked_side
        };
        for child_list in [&app.u, &app.o] {
            let Some(children) = child_list else {
                continue;
            };
            for c in children {
                let cy_off = c.y.unwrap_or(0.0);
                let cpx = px + c.x.unwrap_or(0.0) + c.w.unwrap_or(0.0);
                let cpy = py + cy_off + c.z.unwrap_or(0.0);
                let cpl = c.p.filter(|&p| p > -32767).unwrap_or(plane);
                let cl = c.l.filter(|&l| l > 0.0).unwrap_or(layer);
                let detached = (c.f.unwrap_or(0) & 64) != 0 || cpl != plane;
                let (c_side_y, c_side_row, c_pixel_accum) = if let Some(sy) = side_y {
                    if let Some((lsy, lsr)) = child_lock {
                        if !detached {
                            (Some(lsy), lsr, pixel_accum)
                        } else {
                            let acc = pixel_accum + cy_off;
                            (
                                Some(sy + cy_off),
                                Some(side_map_offset_row(base_step_row, acc)),
                                acc,
                            )
                        }
                    } else {
                        let acc = pixel_accum + cy_off;
                        (
                            Some(sy + cy_off),
                            Some(side_map_offset_row(base_step_row, acc)),
                            acc,
                        )
                    }
                } else {
                    (None, None, pixel_accum)
                };
                let c_lock = if detached { None } else { child_lock };
                let ca = if (c.f.unwrap_or(0) & 4) != 0 {
                    1.0
                } else {
                    alpha
                } * (c.a.unwrap_or(255.0) / 255.0).clamp(0.0, 1.0);
                if let Some(p) = &c.particles {
                    out.push(ParticleAnchorEntry {
                        atom_id: c.oid.unwrap_or(atom.id),
                        tx: atom.x,
                        ty: atom.y,
                        abs,
                        world_camera_locked: false,
                        px: cpx,
                        py: cpy,
                        plane: cpl,
                        layer: cl,
                        sub: 0.0,
                        side_y: c_side_y,
                        side_row: c_side_row,
                        seq,
                        group: None,
                        transform: c.tr,
                        blend: c.b.unwrap_or(0),
                        alpha: ca,
                        spec: Arc::new(p.clone()),
                    });
                }
                walk(
                    atom,
                    c,
                    abs,
                    cpx,
                    cpy,
                    cpl,
                    cl,
                    ca,
                    c_side_y,
                    base_step_row,
                    c_pixel_accum,
                    c_side_row,
                    c_lock,
                    seq,
                    out,
                );
            }
        }
    }
    let anchor_y = atom.anchor_y.unwrap_or(0.0);
    let eff_y = atom.app.y.unwrap_or(0.0);
    let px = atom.anchor_x.unwrap_or(0.0)
        + atom.app.x.unwrap_or(0.0)
        + atom.app.w.unwrap_or(0.0);
    let py = anchor_y + eff_y + atom.app.z.unwrap_or(0.0);
    let step_y = atom.app.step.map_or(0.0, |s| s[1]);
    let base_step_row = side_map_step_row(atom.y, step_y);
    let pixel_accum = anchor_y + (eff_y - step_y);
    let (side_y, side_row) = if side_map && abs.is_none() {
        (
            Some((atom.y as f32) * 32.0 + anchor_y + eff_y),
            Some(side_map_offset_row(base_step_row, pixel_accum)),
        )
    } else {
        (None, None)
    };
    let plane = atom.app.p.or(atom.loc_plane).unwrap_or(0);
    let default_layer = match atom.rank {
        0 => 2.0,
        1 => 3.0,
        _ => 4.0,
    };
    let layer = atom.app.l.unwrap_or(default_layer);
    let alpha = (atom.app.a.unwrap_or(255.0) / 255.0).clamp(0.0, 1.0);
    walk(
        atom,
        &atom.app,
        abs,
        px,
        py,
        plane,
        layer,
        alpha,
        side_y,
        base_step_row,
        pixel_accum,
        side_row,
        None,
        seq,
        out,
    );
}

/// Split a BYOND 2D affine transform `[a, b, c, d, e, f]` into its translation `[c, f]`
/// and its remaining linear transform `[a, b, 0, d, e, 0]` (or `None` when `[a, b, d, e]` is
/// identity). Baking `[c, f]` into child coordinates of non-star `KEEP_TOGETHER` groups keeps
/// offscreen tiled children (e.g. shuttle parallax) from clipping against the viewport-sized
/// scratch surface before translation moves them onscreen.
#[inline]
fn split_group_translation(transform: Option<Affine2D>) -> ([f32; 2], Option<Affine2D>) {
    let Some([a, b, c, d, e, f]) = transform else {
        return ([0.0, 0.0], None);
    };
    let linear_is_identity = (a - 1.0).abs() < 1e-6
        && b.abs() < 1e-6
        && d.abs() < 1e-6
        && (e - 1.0).abs() < 1e-6;
    let rem = if linear_is_identity {
        None
    } else {
        Some([a, b, 0.0, d, e, 0.0])
    };
    ([c, f], rem)
}

fn build_relay_draw_item(
    source_target: String,
    blend: u8,
    alpha: f32,
    composed_cm: Option<ColorRun>,
    pos: [f32; 2],
    transform: Option<Affine2D>,
    logical_size: [f32; 2],
) -> PlaneDrawItem {
    let is_fullscreen = pos[0].abs() < 0.01 && pos[1].abs() < 0.01 && transform.is_none();
    PlaneDrawItem::Relay {
        source_target,
        blend,
        alpha,
        composed_cm,
        offset_xy: pos,
        pivot: [logical_size[0] * 0.5, logical_size[1] * 0.5],
        transform,
        is_fullscreen,
    }
}

fn max_group_depth(items: &[PlaneDrawItem]) -> usize {
    let mut best = 0usize;
    for item in items {
        if let PlaneDrawItem::Group(g) = item {
            best = best.max(1 + max_group_depth(&g.items));
        }
    }
    best
}

/// Returns `true` when `cm` is a pure linear RGB-only attenuating color matrix (zero offset,
/// identity alpha channel, non-negative RGB coefficients with row sums <= 1.0 so clamping never
/// triggers). By linearity, `M * src_over(A, B) == src_over(M * A, M * B)` bit-for-bit!
#[inline]
fn is_pure_linear_rgb_tint_cm(cm: &ColorMatrixGpu) -> bool {
    const EPS: f32 = 1e-5;
    if cm.cm_offset.iter().any(|v| v.abs() > EPS) {
        return false;
    }
    if cm.cm3[0].abs() > EPS
        || cm.cm3[1].abs() > EPS
        || cm.cm3[2].abs() > EPS
        || (cm.cm3[3] - 1.0).abs() > EPS
    {
        return false;
    }
    if cm.cm0[3].abs() > EPS || cm.cm1[3].abs() > EPS || cm.cm2[3].abs() > EPS {
        return false;
    }
    for row in 0..3 {
        let r0 = cm.cm0[row];
        let r1 = cm.cm1[row];
        let r2 = cm.cm2[row];
        if r0 < -EPS || r1 < -EPS || r2 < -EPS || (r0 + r1 + r2) > 1.0 + EPS {
            return false;
        }
    }
    true
}

/// Merge `src` draw items into `dst`, coalescing adjacent `Sprites` ranges of the same blend bucket
/// so inlined `KEEP_TOGETHER` atoms batch into a single GPU instanced draw call.
fn merge_plane_draw_items(dst: &mut Vec<PlaneDrawItem>, src: Vec<PlaneDrawItem>) {
    for item in src {
        if let PlaneDrawItem::Sprites {
            blend_bucket,
            range,
        } = &item
        {
            if let Some(PlaneDrawItem::Sprites {
                blend_bucket: last_b,
                range: last_r,
            }) = dst.last_mut()
            {
                if *last_b == *blend_bucket && last_r.end == range.start {
                    last_r.end = range.end;
                    continue;
                }
            }
        }
        dst.push(item);
    }
}

/// Returns `true` when `cm` has no alpha-offset or RGB↔alpha cross-coupling, so multiplying
/// sprite alpha before vs after applying `cm` produces an identical straight-RGBA result.
#[inline]
fn cm_commutes_with_alpha(cm: &ColorMatrixGpu) -> bool {
    const EPS: f32 = 1e-5;
    cm.cm_offset[3].abs() <= EPS
        && cm.cm0[3].abs() <= EPS
        && cm.cm1[3].abs() <= EPS
        && cm.cm2[3].abs() <= EPS
        && cm.cm3[0].abs() <= EPS
        && cm.cm3[1].abs() <= EPS
        && cm.cm3[2].abs() <= EPS
}

#[inline]
fn tint_rgba_to_cm(tint_rgba: u32) -> ColorMatrixGpu {
    let r = (tint_rgba & 0xFF) as f32 / 255.0;
    let g = ((tint_rgba >> 8) & 0xFF) as f32 / 255.0;
    let b = ((tint_rgba >> 16) & 0xFF) as f32 / 255.0;
    let a = ((tint_rgba >> 24) & 0xFF) as f32 / 255.0;
    ColorMatrixGpu {
        cm0: [r, 0.0, 0.0, 0.0],
        cm1: [0.0, g, 0.0, 0.0],
        cm2: [0.0, 0.0, b, 0.0],
        cm3: [0.0, 0.0, 0.0, a],
        cm_offset: [0.0; 4],
    }
}

/// Check if a `PlaneGroupItem` can be inlined directly into its parent/plane draw list without an
/// offscreen render target:
/// - 0-sprite groups with no target/filters are discarded immediately.
/// - 1-sprite groups with no target/filters safely fold `alpha`, `transform`, `blend`, and
///   `ColorRun::One` directly into the single child `SpriteInstanceCompact` (bit-exact because
///   no sibling overlap/double-blending exists for a single sprite!).
/// - Multi-sprite groups with `alpha == 1.0`, identity transform, src-over blend, and either
///   no color matrix or a pure linear RGB tint matrix distribute into children bit-exactly.
fn try_inline_trivial_group(
    group: &mut PlaneGroupItem,
    instances: &mut [SpriteInstanceCompact],
    cms: &mut Vec<ColorMatrixGpu>,
) -> bool {
    if group.target.is_some() || !group.filters.is_empty() {
        return false;
    }
    // Discard 0-sprite groups and fully transparent groups outright.
    if group.items.is_empty() || group.alpha <= 0.0 {
        group.items.clear();
        return true;
    }

    let is_std_src_over = |b: u8| b == 0 || b == BLEND_BUCKET_FORCE_NEAREST;
    let is_pure_translation = |[ga, gb, _, gd, ge, _]: [f32; 6]| -> bool {
        (ga - 1.0).abs() <= 1e-5
            && gb.abs() <= 1e-5
            && gd.abs() <= 1e-5
            && (ge - 1.0).abs() <= 1e-5
    };
    let apply_group_transform_to_inst =
        |inst: &mut SpriteInstanceCompact, pivot: [f32; 2], tr: [f32; 6]| {
            let [ga, gb, gc, gd, ge, gf] = tr;
            if is_pure_translation(tr) {
                inst.pos_size[0] += gc;
                inst.pos_size[1] += gf;
                if inst.clip_rect[2] > inst.clip_rect[0] && inst.clip_rect[3] > inst.clip_rect[1] {
                    inst.clip_rect[0] += gc;
                    inst.clip_rect[1] += gf;
                    inst.clip_rect[2] += gc;
                    inst.clip_rect[3] += gf;
                }
                return;
            }
            let [sa, sb, sd, se] = inst.affine_abcd;
            let [x, y, w, h] = inst.pos_size;
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            let dx = cx - pivot[0];
            let dy = cy - pivot[1];
            let new_cx = pivot[0] + (ga * dx + gb * dy) + gc;
            let new_cy = pivot[1] + (gd * dx + ge * dy) + gf;
            inst.pos_size[0] = new_cx - w * 0.5;
            inst.pos_size[1] = new_cy - h * 0.5;
            inst.affine_abcd = [
                ga * sa + gb * sd,
                ga * sb + gb * se,
                gd * sa + ge * sd,
                gd * sb + ge * se,
            ];
        };
    let inst_cm_stages = |inst: &SpriteInstanceCompact| -> usize {
        if inst.cm_index > 0 {
            ((inst.cm_index >> 20) as usize) + 1
        } else if inst.tint_rgba != 0xFFFF_FFFF {
            1
        } else {
            0
        }
    };
    let append_cm_run_to_inst =
        |inst: &mut SpriteInstanceCompact, run: &[ColorMatrixGpu], cms: &mut Vec<ColorMatrixGpu>| {
            let start = (cms.len() as u32) + 1;
            let mut count = 0u32;
            if inst.cm_index > 0 {
                let src_start = ((inst.cm_index & 0xFFFFF) - 1) as usize;
                let src_len = ((inst.cm_index >> 20) as usize) + 1;
                for k in 0..src_len {
                    let existing = cms[src_start + k];
                    cms.push(existing);
                    count += 1;
                }
            } else if inst.tint_rgba != 0xFFFF_FFFF {
                cms.push(tint_rgba_to_cm(inst.tint_rgba));
                count += 1;
            }
            for &cm in run {
                cms.push(cm);
                count += 1;
            }
            if count > 0 {
                inst.tint_rgba = 0xFFFF_FFFF;
                inst.cm_index = start | ((count - 1) << 20);
            }
        };

    // 1-sprite group fast path: no child-to-child overlap exists, so `alpha`, `transform`,
    // `blend`, and `composed_cm` (`ColorRun::One` or `ColorRun::Many`) fold directly into
    // the single `SpriteInstanceCompact` (0 extra RenderPasses!).
    if group.items.len() == 1 {
        if let PlaneDrawItem::Sprites {
            blend_bucket,
            range,
        } = &group.items[0]
        {
            let base_blend = *blend_bucket & !BLEND_BUCKET_FORCE_NEAREST;
            // Inside a fresh transparent group target (`dst == 0`), both BLEND_NORMAL (0) and
            // BLEND_ADD (1) write identical premultiplied pixels (`src + 0 == src`).
            if range.end == range.start.saturating_add(1) && base_blend <= 1 {
                let idx = range.start as usize;
                if let Some(inst) = instances.get(idx) {
                    let has_clip = inst.clip_rect[2] > inst.clip_rect[0]
                        && inst.clip_rect[3] > inst.clip_rect[1];
                    let transform_ok = match group.transform {
                        None => true,
                        Some(tr) => !has_clip || is_pure_translation(tr),
                    };
                    let child_alpha = f32::from_bits(inst.alpha_bits);
                    let color_ok = match &group.composed_cm {
                        None => true,
                        Some(run) => {
                            let slice = run.as_slice();
                            inst_cm_stages(inst) + slice.len() <= 4096
                                && slice.iter().all(|cm| {
                                    // Never inline non-zero alpha offset (which would paint empty
                                    // pixels across the group scissor rect), and only fold `cm`
                                    // ahead of `child_alpha` when `child_alpha == 1` or `cm`
                                    // commutes with alpha.
                                    cm.cm_offset[3].abs() <= 1e-5
                                        && (child_alpha >= 0.999 || cm_commutes_with_alpha(cm))
                                })
                        }
                    };
                    if transform_ok && color_ok {
                        let inst = &mut instances[idx];
                        if let Some(run) = &group.composed_cm {
                            append_cm_run_to_inst(inst, run.as_slice(), cms);
                        }
                        if let Some(tr) = group.transform {
                            apply_group_transform_to_inst(inst, group.pivot, tr);
                        }
                        let combined_alpha =
                            (child_alpha * group.alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        inst.alpha_bits = combined_alpha.to_bits();
                        let force_nearest = *blend_bucket & BLEND_BUCKET_FORCE_NEAREST;
                        if let PlaneDrawItem::Sprites {
                            blend_bucket: b, ..
                        } = &mut group.items[0]
                        {
                            *b = blend_mode_pipeline_index(group.blend) | force_nearest;
                        }
                        return true;
                    }
                }
            }
        }
    }

    if group.blend >= 2 || group.alpha < 0.999 {
        return false;
    }
    match &group.composed_cm {
        None => {
            if let Some(tr) = group.transform {
                let pure_tr = is_pure_translation(tr);
                let can_transform_all = group.items.iter().all(|it| match it {
                    PlaneDrawItem::Sprites {
                        blend_bucket,
                        range,
                    } => {
                        is_std_src_over(*blend_bucket)
                            && range.clone().all(|idx| {
                                instances.get(idx as usize).is_some_and(|s| {
                                    pure_tr
                                        || !(s.clip_rect[2] > s.clip_rect[0]
                                            && s.clip_rect[3] > s.clip_rect[1])
                                })
                            })
                    }
                    PlaneDrawItem::Group(_) | PlaneDrawItem::Relay { .. } => false,
                });
                if !can_transform_all {
                    return false;
                }
                for it in &group.items {
                    if let PlaneDrawItem::Sprites { range, .. } = it {
                        for idx in range.clone() {
                            apply_group_transform_to_inst(
                                &mut instances[idx as usize],
                                group.pivot,
                                tr,
                            );
                        }
                    }
                }
                true
            } else {
                // Src-over with `alpha >= 0.999`, identity transform, and no color matrix is
                // strictly associative across standard src-over sprites, src-over relays, and
                // nested src-over non-target groups!
                group.items.iter().all(|it| match it {
                    PlaneDrawItem::Sprites { blend_bucket, .. } => is_std_src_over(*blend_bucket),
                    PlaneDrawItem::Relay { blend, .. } => *blend <= 1,
                    PlaneDrawItem::Group(cg) => cg.blend <= 1 && cg.target.is_none(),
                })
            }
        }
        Some(ColorRun::Many(_)) => false,
        Some(ColorRun::One(cm)) => {
            if !is_pure_linear_rgb_tint_cm(cm) {
                return false;
            }
            let pure_tr = group.transform.map_or(true, is_pure_translation);
            let can_distribute = group.items.iter().all(|it| match it {
                PlaneDrawItem::Sprites {
                    blend_bucket,
                    range,
                } => {
                    is_std_src_over(*blend_bucket)
                        && range.clone().all(|idx| {
                            instances.get(idx as usize).is_some_and(|s| {
                                inst_cm_stages(s) + 1 <= 4096
                                    && (pure_tr
                                        || !(s.clip_rect[2] > s.clip_rect[0]
                                            && s.clip_rect[3] > s.clip_rect[1]))
                            })
                        })
                }
                PlaneDrawItem::Group(_) | PlaneDrawItem::Relay { .. } => false,
            });
            if !can_distribute {
                return false;
            }
            let mut shared_cm_idx: Option<u32> = None;
            let tr_opt = group.transform;
            let pivot = group.pivot;
            for it in &group.items {
                if let PlaneDrawItem::Sprites { range, .. } = it {
                    for idx in range.clone() {
                        let inst = &mut instances[idx as usize];
                        if inst.cm_index == 0 && inst.tint_rgba == 0xFFFF_FFFF {
                            let cm_idx = *shared_cm_idx.get_or_insert_with(|| {
                                let slot = (cms.len() as u32) + 1;
                                cms.push(*cm);
                                slot
                            });
                            inst.cm_index = cm_idx;
                        } else {
                            append_cm_run_to_inst(inst, &[*cm], cms);
                        }
                        if let Some(tr) = tr_opt {
                            apply_group_transform_to_inst(inst, pivot, tr);
                        }
                    }
                }
            }
            true
        }
    }
}

/// A single translation grid for the world, actors, text, particles and fog.
/// Snap in output texels (including supersampled targets), never logical tiles.
/// Dyadic logical offsets keep adjacent tile edges bit-identical in f32.
struct RasterMotion {
    raw: [f32; 2],
    camera: [f32; 2],
    scale: [f32; 2],
}

impl WgpuCompositor {
    fn raster_motion(&self, cam: crate::scene::LogicalVec2) -> RasterMotion {
        RasterMotion::new(
            cam.raw(),
            [
                self.output_target.width.max(1) as f32 / self.last_logical_size[0].max(1.0),
                self.output_target.height.max(1) as f32 / self.last_logical_size[1].max(1.0),
            ],
        )
    }
}

impl RasterMotion {
    fn new(raw: [f32; 2], scale: [f32; 2]) -> Self {
        let camera = [Self::snap(raw[0], scale[0]), Self::snap(raw[1], scale[1])];
        Self { raw, camera, scale }
    }

    #[inline]
    fn snap(value: f32, scale: f32) -> f32 {
        ((value * scale).round() / scale * 1024.0).round() / 1024.0
    }

    #[inline]
    fn relative(&self, glide: [f32; 2], step: [f32; 2]) -> [f32; 2] {
        if glide == [0.0; 2] && step == [0.0; 2] {
            return [-self.camera[0], -self.camera[1]];
        }
        // Cancel the eye and mount against the UNROUNDED camera first.
        std::array::from_fn(|i| {
            Self::snap(glide[i] + step[i] - self.raw[i], self.scale[i]) - step[i]
        })
    }

    #[inline]
    fn offset(&self, camera: &CameraFollow, id: u64, now_ms: f64) -> [f32; 2] {
        self.relative(camera.atom_offset(id, now_ms), camera.atom_step(id))
    }
}

fn collect_sprite_targets_in_items(
    pid: i32,
    items: &[PlaneDrawItem],
    target_to_plane: &mut HashMap<String, i32>,
    sprite_target_names: &mut BTreeSet<String>,
) {
    for item in items {
        if let PlaneDrawItem::Group(g) = item {
            if let Some(rt) = &g.target {
                if !rt.is_empty() {
                    target_to_plane.entry(rt.clone()).or_insert(pid);
                    sprite_target_names.insert(rt.clone());
                }
            }
            collect_sprite_targets_in_items(pid, &g.items, target_to_plane, sprite_target_names);
        }
    }
}

fn collect_item_source_deps(
    pid: i32,
    items: &[PlaneDrawItem],
    target_to_plane: &HashMap<String, i32>,
    deps: &mut Vec<i32>,
) {
    for item in items {
        match item {
            PlaneDrawItem::Relay { source_target, .. } => {
                if let Some(&src_pid) = target_to_plane.get(source_target) {
                    if src_pid != pid && !deps.contains(&src_pid) {
                        deps.push(src_pid);
                    }
                }
            }
            PlaneDrawItem::Group(g) => {
                for f in &g.filters {
                    if let Some(rs) = &f.render_source {
                        if let Some(&src_pid) = target_to_plane.get(rs) {
                            if src_pid != pid && !deps.contains(&src_pid) {
                                deps.push(src_pid);
                            }
                        }
                    }
                }
                collect_item_source_deps(pid, &g.items, target_to_plane, deps);
            }
            PlaneDrawItem::Sprites { .. } => {}
        }
    }
}

fn collect_referenced_source_names_in_items(
    items: &[PlaneDrawItem],
    out: &mut HashSet<String>,
) {
    for item in items {
        match item {
            PlaneDrawItem::Relay { source_target, .. } => {
                if !source_target.is_empty() {
                    out.insert(source_target.clone());
                }
            }
            PlaneDrawItem::Group(g) => {
                for f in &g.filters {
                    if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                        out.insert(rs.to_string());
                    }
                }
                collect_referenced_source_names_in_items(&g.items, out);
            }
            PlaneDrawItem::Sprites { .. } => {}
        }
    }
}

fn resolve_named_target_slot(mp: &MultiPlaneScratch, name: &str) -> Option<usize> {
    if let Some(&slot) = mp.named_target_slots.get(name) {
        return Some(slot);
    }
    // Sprite targets are only published to `named_target_slots` after actually rendering this frame;
    // never fall back to the parent plane when a sprite target was culled or not yet rendered.
    if mp.sprite_target_slots.contains_key(name) || mp.sprite_target_names.contains(name) {
        return None;
    }
    mp.target_to_plane
        .get(name)
        .and_then(|src_pid| mp.rendered_nonempty.get(src_pid))
        .copied()
}

/// One-shot DMI frame index for `flick()` playback (plays once from frame 0 and clamps at final frame).
fn select_frame_index_one_shot(st: &crate::scene::dmi::DmiState, elapsed_ds: f64) -> usize {
    let n = st.frames.max(1);
    if n <= 1 {
        return 0;
    }
    let seq_len = if st.rewind && n > 2 { 2 * n - 2 } else { n };
    let mut rem = elapsed_ds.max(0.0);
    let mut chosen = if st.rewind { 0 } else { n - 1 };
    for i in 0..seq_len {
        let frame_i = if i < n { i } else { 2 * n - 2 - i };
        let dur = f64::from(st.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
        if rem < dur {
            chosen = frame_i;
            break;
        }
        rem -= dur;
    }
    chosen
}

#[inline]
fn blend_mode_pipeline_index(blend: u8) -> u8 {
    match blend {
        2 => 1, // BLEND_ADD
        3 => 2, // BLEND_SUBTRACT
        4 => 3, // BLEND_MULTIPLY
        5 => 4, // BLEND_INSET_OVERLAY
        _ => 0, // Normal premultiplied source-over
    }
}

#[derive(Clone, Debug)]
enum ColorRun {
    One(ColorMatrixGpu),
    Many(Arc<[ColorMatrixGpu]>),
}
impl ColorRun {
    fn parse(colors: &[WireColor]) -> Option<Self> {
        let mut iter = colors
            .iter()
            .filter_map(parse_color)
            .map(|m| ColorMatrixGpu::from_byond_matrix(&m));
        let first = iter.next()?;
        Some(if let Some(second) = iter.next() {
            Self::Many([first, second].into_iter().chain(iter).collect())
        } else {
            Self::One(first)
        })
    }
    fn as_slice(&self) -> &[ColorMatrixGpu] {
        match self {
            Self::One(m) => std::slice::from_ref(m),
            Self::Many(ms) => ms,
        }
    }
    // Low 20 bits hold the one-based index. Upper bits count additional matrices.
    fn upload(&self, cms: &mut Vec<ColorMatrixGpu>) -> u32 {
        let index = cms.len() as u32 + 1;
        let run = self.as_slice();
        cms.extend_from_slice(run);
        index | ((run.len().min(4096) as u32 - 1) << 20)
    }
}

fn prebake_sprite_color(colors: &[WireColor]) -> (u32, Option<ColorRun>) {
    if colors.is_empty() {
        return (0xFFFF_FFFF, None);
    }
    if colors.len() == 1 {
        if let WireColor::Hex(hex) = &colors[0] {
            if let Some(rgba) = parse_simple_hex_tint(hex) {
                return (pack_rgba8_unorm(rgba[0], rgba[1], rgba[2], rgba[3]), None);
            }
        }
    }
    (0xffff_ffff, ColorRun::parse(colors))
}

fn encode_sprite_color(colors: &[WireColor], cms: &mut Vec<ColorMatrixGpu>) -> (u32, u32) {
    let (tint, run) = prebake_sprite_color(colors);
    (tint, run.map_or(0, |r| r.upload(cms)))
}

fn parse_simple_hex_tint(s: &str) -> Option<[f32; 4]> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() == 3 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        return Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]);
    }
    if hex.len() == 4 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
        return Some([
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        ]);
    }
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
        return Some([r, g, b, 1.0]);
    }
    if hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
        let a = u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0;
        return Some([r, g, b, a]);
    }
    None
}

fn create_color_filter_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    src_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    cm_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ss13_color_filter_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: cm_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(
                        std::mem::size_of::<ColorFilterUniformRaw>() as u64,
                    ),
                }),
            },
        ],
    })
}

fn create_post_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    src_view: &wgpu::TextureView,
    aux_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    post_buf: &wgpu::Buffer,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(aux_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: post_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<PostUniformRaw>() as u64),
                }),
            },
        ],
    })
}

fn create_plane_color_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    src_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    cm_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ss13_plane_color_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: cm_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<ColorFilterUniformRaw>() as u64),
                }),
            },
        ],
    })
}

fn create_plane_target(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> OffscreenTarget {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    OffscreenTarget {
        _texture: texture,
        view,
        width,
        height,
    }
}

fn extract_plane_specs(
    ops: &[StaticOpEntry],
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
) -> Vec<PlaneSpec> {
    let mut by_plane: HashMap<i32, PlaneSpec> = HashMap::new();
    for pm in masters.values() {
        let filter_sources = pm
            .filters
            .iter()
            .map(|f| {
                (
                    f.filter_type.clone().unwrap_or_else(|| "filter".to_string()),
                    f.render_source.clone(),
                )
            })
            .collect();
        by_plane.insert(
            pm.plane_id,
            PlaneSpec {
                plane_id: pm.plane_id,
                render_target: pm.render_target.clone(),
                alpha: pm.alpha,
                blend_mode: pm.blend_mode,
                render_sources: Vec::new(),
                filter_sources,
                has_sprites: false,
            },
        );
    }
    for op in ops {
        let entry = by_plane.entry(op.plane).or_insert_with(|| PlaneSpec {
            plane_id: op.plane,
            render_target: None,
            alpha: 1.0,
            blend_mode: 0,
            render_sources: Vec::new(),
            filter_sources: Vec::new(),
            has_sprites: false,
        });
        if !op.group_anchor && !op.icon.is_empty() && op.alpha > 0.0 && op.source.is_none() {
            entry.has_sprites = true;
        }
        if let Some(rt) = op.target.as_deref() {
            if entry.render_target.is_none() {
                entry.render_target = Some(rt.to_owned());
            }
        }
        if let Some(rs) = op.source.as_deref() {
            if !entry.render_sources.iter().any(|s| s == rs) {
                entry.render_sources.push(rs.to_owned());
            }
        }
        if let Some(filters) = &op.filters {
            for f in filters.iter() {
                let kind = f.filter_type.clone().unwrap_or_else(|| "filter".to_string());
                entry.filter_sources.push((kind, f.render_source.clone()));
            }
        }
    }
    if by_plane.is_empty() {
        return vec![PlaneSpec::default()];
    }
    by_plane.into_values().collect()
}

fn augment_plane_specs(specs: &mut Vec<PlaneSpec>, dyn_ops: &[DrawOp]) {
    for op in dyn_ops {
        if op.group_anchor || op.alpha <= 0.0 {
            continue;
        }
        let spec = if let Some(existing) = specs.iter_mut().find(|s| s.plane_id == op.plane) {
            existing
        } else {
            specs.push(PlaneSpec {
                plane_id: op.plane,
                render_target: None,
                alpha: 1.0,
                blend_mode: 0,
                render_sources: Vec::new(),
                filter_sources: Vec::new(),
                has_sprites: false,
            });
            specs.last_mut().unwrap()
        };
        if !op.icon.is_empty() && op.source.is_none() {
            spec.has_sprites = true;
        }
        if let Some(rs) = &op.source {
            if !spec.render_sources.contains(rs) {
                spec.render_sources.push(rs.clone());
            }
        }
    }
}

fn create_storage_buf(device: &wgpu::Device, label: &str, size_bytes: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size_bytes.max(64) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_atlas_scene_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    viewport_buf: &wgpu::Buffer,
    instance_buf: &wgpu::Buffer,
    cm_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mega_atlas_scene_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: viewport_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: instance_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: cm_buf.as_entire_binding(),
            },
        ],
    })
}

fn create_offscreen_target(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    supports_view_formats: bool,
) -> OutputTarget {
    if !supports_view_formats {
        // OpenGL / GLES downlevel fallback: avoid `view_formats` aliasing when unsupported.
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let egui_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        return OutputTarget {
            texture,
            view,
            egui_view,
            egui_view_format: TARGET_FORMAT,
            width,
            height,
        };
    }

    let egui_view_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: egui_view_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[TARGET_FORMAT],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(TARGET_FORMAT),
        ..Default::default()
    });
    let egui_view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(egui_view_format),
        ..Default::default()
    });
    OutputTarget {
        texture,
        view,
        egui_view,
        egui_view_format,
        width,
        height,
    }
}

#[inline]
fn resolve_view_from<'a>(
    plane_targets: &'a [OffscreenTarget],
    transient_pool: &'a TransientTexturePool,
    output_target: &'a OutputTarget,
    key: BgTexKey,
) -> &'a wgpu::TextureView {
    match key {
        BgTexKey::PlaneTarget(idx) => &plane_targets[idx].view,
        BgTexKey::Transient(idx) => transient_pool
            .slot_view(idx)
            .unwrap_or(&output_target.view),
        BgTexKey::Output => &output_target.view,
        BgTexKey::OutputSrgb => &output_target.egui_view,
        BgTexKey::FilterIcon(_) | BgTexKey::FilterHalf(_) | BgTexKey::Fog | BgTexKey::FogVis => {
            &output_target.view
        }
    }
}

/// Compute the conservative logical screen-space AABB `[min_x, min_y, max_x, max_y]` (`+Y` up)
/// of a `PlaneGroupItem`, padded by any enclosing group transform, child transforms, filter
/// radii/offsets, and a 2 px safety margin. Returns `None` when the group contains unbounded
/// items (`Relay`, `rays`, `layer`, `angular_blur`, `radial_blur`) requiring full-viewport passes.
fn compute_group_logical_aabb(
    group: &PlaneGroupItem,
    instances: &[SpriteInstanceCompact],
) -> Option<[f32; 4]> {
    let mut raw: Option<[f32; 4]> = None;
    let union_aabb = |dst: &mut Option<[f32; 4]>, b: [f32; 4]| {
        if let Some(cur) = dst.as_mut() {
            cur[0] = cur[0].min(b[0]);
            cur[1] = cur[1].min(b[1]);
            cur[2] = cur[2].max(b[2]);
            cur[3] = cur[3].max(b[3]);
        } else {
            *dst = Some(b);
        }
    };

    for item in &group.items {
        match item {
            PlaneDrawItem::Sprites { range, .. } => {
                let start = (range.start as usize).min(instances.len());
                let end = (range.end as usize).min(instances.len());
                for inst in &instances[start..end] {
                    let [x, y, w, h] = inst.pos_size;
                    let [a, b, d, e] = inst.affine_abcd;
                    let cx = x + w * 0.5;
                    let cy = y + h * 0.5;
                    let hx = w.abs() * 0.5;
                    let hy = h.abs() * 0.5;
                    let ehx = a.abs() * hx + b.abs() * hy;
                    let ehy = d.abs() * hx + e.abs() * hy;
                    union_aabb(&mut raw, [cx - ehx, cy - ehy, cx + ehx, cy + ehy]);
                }
            }
            PlaneDrawItem::Relay { .. } => return None,
            PlaneDrawItem::Group(child) => {
                // `*` offscreen child targets never composite into their parent group and sit at
                // `[0, 0]`; exclude them so they do not bloat the parent's scissor rect.
                if child.target.as_deref().is_some_and(|t| t.starts_with('*')) {
                    continue;
                }
                let child_box = compute_group_logical_aabb(child, instances)?;
                if child_box[2] > child_box[0] && child_box[3] > child_box[1] {
                    union_aabb(&mut raw, child_box);
                }
            }
        }
    }

    let raw_box = match raw {
        Some(b) => b,
        None => {
            return if group.filters.is_empty() {
                Some([0.0, 0.0, 0.0, 0.0])
            } else {
                None
            };
        }
    };

    let mut post_box = if let Some([a, b, c, d, e, f]) = group.transform {
        let rcx = (raw_box[0] + raw_box[2]) * 0.5;
        let rcy = (raw_box[1] + raw_box[3]) * 0.5;
        let rhx = (raw_box[2] - raw_box[0]) * 0.5;
        let rhy = (raw_box[3] - raw_box[1]) * 0.5;
        let dx = rcx - group.pivot[0];
        let dy = rcy - group.pivot[1];
        let tcx = group.pivot[0] + a * dx + b * dy + c;
        let tcy = group.pivot[1] + d * dx + e * dy + f;
        let thx = a.abs() * rhx + b.abs() * rhy;
        let thy = d.abs() * rhx + e.abs() * rhy;
        [tcx - thx, tcy - thy, tcx + thx, tcy + thy]
    } else {
        raw_box
    };

    for f in &group.filters {
        let Some(kind) = f.filter_type.as_deref() else {
            continue;
        };
        match kind {
            "color" | "alpha" => {}
            "outline" => {
                if f.size.is_some_and(|s| !s.is_finite() || s <= 0.0) {
                    continue;
                }
                let pad = f.size.unwrap_or(1.0).abs().clamp(1.0, 16.0);
                post_box[0] -= pad;
                post_box[1] -= pad;
                post_box[2] += pad;
                post_box[3] += pad;
            }
            "blur" => {
                let pad = compute_gaussian_kernel(f.size.unwrap_or(1.0)).radius as f32;
                post_box[0] -= pad;
                post_box[1] -= pad;
                post_box[2] += pad;
                post_box[3] += pad;
            }
            "drop_shadow" => {
                let dilate = f.offset.unwrap_or(0.0).max(0.0).round().min(12.0);
                let blur = compute_gaussian_kernel(f.size.unwrap_or(1.0)).radius as f32;
                let pad = dilate + blur;
                let ox = f.x.unwrap_or(0.0);
                let oy = f.y.unwrap_or(0.0);
                post_box[0] = (post_box[0] + ox.min(0.0) - pad).min(post_box[0] - pad);
                post_box[1] = (post_box[1] + oy.min(0.0) - pad).min(post_box[1] - pad);
                post_box[2] = (post_box[2] + ox.max(0.0) + pad).max(post_box[2] + pad);
                post_box[3] = (post_box[3] + oy.max(0.0) + pad).max(post_box[3] + pad);
            }
            "bloom" => {
                let ext = f.offset.unwrap_or(1.0).max(0.0).round().min(12.0);
                let blur = compute_gaussian_kernel(f.size.unwrap_or(1.0)).radius as f32;
                let pad = ext + blur + 2.0;
                post_box[0] -= pad;
                post_box[1] -= pad;
                post_box[2] += pad;
                post_box[3] += pad;
            }
            "wave" | "ripple" | "displace" => {
                let pad = f.size.unwrap_or(1.0).abs().min(64.0) + 2.0;
                post_box[0] -= pad;
                post_box[1] -= pad;
                post_box[2] += pad;
                post_box[3] += pad;
            }
            "motion_blur" => {
                let px = f.x.unwrap_or(0.0).abs() * 0.5 + 2.0;
                let py = f.y.unwrap_or(0.0).abs() * 0.5 + 2.0;
                post_box[0] -= px;
                post_box[1] -= py;
                post_box[2] += px;
                post_box[3] += py;
            }
            _ => return None,
        }
    }

    // Union raw child bounds and post-transform/post-filter bounds + 2 logical px safety margin.
    const MARGIN: f32 = 2.0;
    Some([
        raw_box[0].min(post_box[0]) - MARGIN,
        raw_box[1].min(post_box[1]) - MARGIN,
        raw_box[2].max(post_box[2]) + MARGIN,
        raw_box[3].max(post_box[3]) + MARGIN,
    ])
}

/// Convert a logical screen-space AABB (`[min_x, min_y, max_x, max_y]`, `+Y` up) into a clamped
/// physical framebuffer scissor rectangle `[x, y, width, height]` (`+Y` down).
fn logical_aabb_to_scissor_rect(
    aabb: [f32; 4],
    logical_size: [f32; 2],
    out_w: u32,
    out_h: u32,
) -> [u32; 4] {
    if aabb[2] <= aabb[0] || aabb[3] <= aabb[1] || out_w == 0 || out_h == 0 {
        return [0, 0, 0, 0];
    }
    let lw = logical_size[0].max(1.0);
    let lh = logical_size[1].max(1.0);
    let sx = (out_w as f32) / lw;
    let sy = (out_h as f32) / lh;
    let x0 = (aabb[0] * sx).floor().clamp(0.0, out_w as f32) as u32;
    let x1 = (aabb[2] * sx).ceil().clamp(0.0, out_w as f32) as u32;
    let y0 = ((lh - aabb[3]) * sy).floor().clamp(0.0, out_h as f32) as u32;
    let y1 = ((lh - aabb[1]) * sy).ceil().clamp(0.0, out_h as f32) as u32;
    let w = x1.saturating_sub(x0);
    let h = y1.saturating_sub(y0);
    if w == 0 || h == 0 {
        return [0, 0, 0, 0];
    }
    // Add 1 physical px guard around non-empty rects for bilinear filter edge taps.
    let gx0 = x0.saturating_sub(1);
    let gy0 = y0.saturating_sub(1);
    let gx1 = x1.saturating_add(1).min(out_w);
    let gy1 = y1.saturating_add(1).min(out_h);
    [gx0, gy0, gx1.saturating_sub(gx0), gy1.saturating_sub(gy0)]
}

fn collect_plate_relay_ops(plane: i32, items: &[PlaneDrawItem], out: &mut Vec<PlateRelayOp>) {
    for item in items {
        match item {
            PlaneDrawItem::Relay {
                source_target,
                blend,
                alpha,
                offset_xy,
                transform,
                ..
            } => {
                out.push(PlateRelayOp {
                    plane,
                    source: Some(source_target.clone()),
                    alpha: *alpha,
                    px: offset_xy[0],
                    py: offset_xy[1],
                    transform: *transform,
                    has_filters: false,
                    has_clip: false,
                    has_grid: false,
                    target: None,
                    group: None,
                    blend: *blend,
                });
            }
            PlaneDrawItem::Group(group) => {
                collect_plate_relay_ops(plane, &group.items, out);
            }
            PlaneDrawItem::Sprites { .. } => {}
        }
    }
}

fn find_multiply_relay_source(
    items: &[PlaneDrawItem],
    target_to_plane: &HashMap<String, i32>,
    live: &HashSet<i32>,
) -> Option<i32> {
    for item in items {
        match item {
            PlaneDrawItem::Relay {
                source_target,
                blend,
                alpha,
                ..
            } => {
                if *blend == 4 && *alpha > 0.0 {
                    let lower = source_target.to_ascii_lowercase();
                    if !lower.contains("mask") {
                        if let Some(&src_pid) = target_to_plane.get(source_target) {
                            if live.contains(&src_pid) {
                                return Some(src_pid);
                            }
                        }
                    }
                }
            }
            PlaneDrawItem::Group(group) => {
                if let Some(found) =
                    find_multiply_relay_source(&group.items, target_to_plane, live)
                {
                    return Some(found);
                }
            }
            PlaneDrawItem::Sprites { .. } => {}
        }
    }
    None
}

/// Identify the live lighting plane (e.g. tg's `lighting_plane` / `BLEND_MULTIPLY` lightmap)
/// and emissive plane (e.g. tg's `*RENDER_PLANE_EMISSIVE`) for physically grounded 2D GI bounce.
fn find_lighting_and_emissive_planes(
    active_game_plate: Option<i32>,
    mp: &MultiPlaneScratch,
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    plane_items: &HashMap<i32, Vec<PlaneDrawItem>>,
) -> (Option<i32>, Option<i32>) {
    let mut lighting_pid = active_game_plate.and_then(|gpid| {
        plane_items
            .get(&gpid)
            .and_then(|items| find_multiply_relay_source(items, &mp.target_to_plane, &mp.live))
    });

    if lighting_pid.is_none() {
        // Fallback for non-tg or single-Z maps: find dedicated lighting master or BLEND_MULTIPLY light plane.
        for &pid in &mp.live {
            let Some(m) = masters.get(&pid) else {
                continue;
            };
            if m.alpha <= 0.0 {
                continue;
            }
            let rt_lower = m
                .render_target
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            let has_emissive_mask = m.filters.iter().any(|f| {
                f.render_source
                    .as_deref()
                    .is_some_and(|rs| rs.to_ascii_lowercase().contains("emissive"))
            });
            let is_named_light = rt_lower == "lighting_plane"
                || (rt_lower.contains("lighting") && !rt_lower.contains("mask"));
            if has_emissive_mask || is_named_light {
                lighting_pid = Some(pid);
                break;
            }
        }
    }
    if lighting_pid.is_none() {
        for &pid in &mp.live {
            let Some(m) = masters.get(&pid) else {
                continue;
            };
            if m.alpha > 0.0
                && m.blend_mode == 4
                && !m
                    .render_target
                    .as_deref()
                    .is_some_and(|rt| rt.to_ascii_lowercase().contains("mask"))
            {
                lighting_pid = Some(pid);
                break;
            }
        }
    }

    // Prefer the exact emissive plane referenced by the lighting plane's filters (tg's
    // `RENDER_PLANE_EMISSIVE`), falling back to any live `*emissive*` render target.
    let mut emissive_pid = lighting_pid.and_then(|lpid| {
        masters.get(&lpid).and_then(|m| {
            m.filters.iter().find_map(|f| {
                let rs = f.render_source.as_deref()?;
                let lower = rs.to_ascii_lowercase();
                if lower.contains("emissive") && !lower.contains("blocker") {
                    mp.target_to_plane
                        .get(rs)
                        .copied()
                        .filter(|p| mp.live.contains(p))
                } else {
                    None
                }
            })
        })
    });
    if emissive_pid.is_none() {
        for (rt, &pid) in &mp.target_to_plane {
            let lower = rt.to_ascii_lowercase();
            if lower.contains("emissive")
                && !lower.contains("blocker")
                && !lower.contains("mask")
                && mp.live.contains(&pid)
                && Some(pid) != lighting_pid
            {
                emissive_pid = Some(pid);
                break;
            }
        }
    }

    (lighting_pid, emissive_pid)
}

/// Identify a live specular highlight plane (e.g. tg/SPLURT's `Specular plate #0`, masked by
/// `*RENDER_PLANE_SPECULAR_MASK`) so wall-aware `fs_smooth_light` smooths its underlying turf
/// lighting field BEFORE the character silhouette mask is applied (eliminating tile-stepping
/// character highlights while preserving pixel-sharp silhouette edges).
fn find_specular_plane(
    mp: &MultiPlaneScratch,
    masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    lighting_plane_id: Option<i32>,
) -> Option<i32> {
    for &pid in &mp.live {
        if Some(pid) == lighting_plane_id {
            continue;
        }
        let Some(m) = masters.get(&pid) else {
            continue;
        };
        if m.alpha <= 0.0 {
            continue;
        }
        let has_specular_mask = m.filters.iter().any(|f| {
            f.render_source
                .as_deref()
                .is_some_and(|rs| rs.to_ascii_lowercase().contains("specular_mask"))
        });
        let rt_lower = m
            .render_target
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_named_specular = rt_lower.contains("specular")
            && !rt_lower.contains("mask")
            && m.filters
                .iter()
                .any(|f| f.filter_type.as_deref() == Some("alpha"));
        if has_specular_mask || is_named_specular {
            return Some(pid);
        }
    }
    None
}

/// Pure world-space Radiance Cascades glide-reprojection check (30 Hz / `33.3 ms` cadence).
///
/// Returns `Some([du, dv])` when the cached GI cascade can be reused with sub-pixel world-space
/// UV reprojection across continuous walking/gliding steps (even when `view_rev` and `(cx, cy)`
/// step by `±1` tile!), or `None` when a fresh RC rebuild is required (first frame, Z-level or
/// zoom change, `>= 33.3 ms` elapsed, teleport `> 1` tile or `> 24 px` world drift, or
/// same-tile lighting change).
const GLIDE_GI_THROTTLE_MS: f64 = 33.3;
const GLIDE_GI_MAX_DRIFT_PX: f32 = 24.0;

#[allow(clippy::too_many_arguments)]
fn compute_rc_glide_reprojection_uv(
    cached_glide_key: Option<u64>,
    cur_glide_key: u64,
    cached_tile: (i32, i32),
    cur_tile: (i32, i32),
    cached_lights_hash: u64,
    cur_lights_hash: u64,
    cached_time_ms: f64,
    now_ms: f64,
    cached_camera_px: [f32; 2],
    cur_camera_px: [f32; 2],
    logical_size: [f32; 2],
) -> Option<[f32; 2]> {
    if cached_glide_key != Some(cur_glide_key) {
        return None;
    }
    if now_ms < cached_time_ms || (now_ms - cached_time_ms) >= GLIDE_GI_THROTTLE_MS {
        return None;
    }
    let tile_dx = cur_tile.0.saturating_sub(cached_tile.0).abs();
    let tile_dy = cur_tile.1.saturating_sub(cached_tile.1).abs();
    if tile_dx > 1 || tile_dy > 1 {
        return None;
    }
    // On the exact same tile, a changed `visible_lights` set means a light switched on/off
    // rather than an edge tile entering/leaving during movement — invalidate immediately!
    if tile_dx == 0 && tile_dy == 0 && cached_lights_hash != cur_lights_hash {
        return None;
    }
    let dpx = [
        cur_camera_px[0] - cached_camera_px[0],
        cur_camera_px[1] - cached_camera_px[1],
    ];
    if !dpx[0].is_finite()
        || !dpx[1].is_finite()
        || dpx[0].abs() > GLIDE_GI_MAX_DRIFT_PX
        || dpx[1].abs() > GLIDE_GI_MAX_DRIFT_PX
    {
        return None;
    }
    Some([
        dpx[0] / logical_size[0].max(1.0),
        dpx[1] / logical_size[1].max(1.0),
    ])
}

#[inline]
fn anim_mix_u64(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x0000_0100_0000_01B3);
}

#[inline]
fn anim_mix_str(h: &mut u64, s: &str) {
    anim_mix_u64(h, s.len() as u64);
    for chunk in s.as_bytes().chunks(8) {
        let mut word = 0u64;
        for (i, &b) in chunk.iter().enumerate() {
            word |= u64::from(b) << (i * 8);
        }
        anim_mix_u64(h, word);
    }
}

#[inline]
fn anim_mix_opt_q(h: &mut u64, val: Option<f32>, scale: f32) {
    match val {
        Some(v) if v.is_finite() => {
            anim_mix_u64(h, 1);
            anim_mix_u64(h, (v * scale).round() as i64 as u64);
        }
        _ => anim_mix_u64(h, 0),
    }
}

#[inline]
fn anim_mix_opt_alpha_u8(h: &mut u64, val: Option<f32>) {
    match val {
        Some(v) if v.is_finite() => {
            anim_mix_u64(h, 1);
            anim_mix_u64(h, u64::from(v.clamp(0.0, 255.0).round() as u8));
        }
        _ => anim_mix_u64(h, 0),
    }
}

#[inline]
fn anim_mix_transform(h: &mut u64, tr: Option<[f32; 6]>) {
    match tr {
        Some([a, b, c, d, e, f]) => {
            anim_mix_u64(h, 1);
            // Linear/rotation terms quantized to 1/512 (< 0.1 deg), translation to 1/8 logical px.
            anim_mix_u64(h, (a * 512.0).round() as i64 as u64);
            anim_mix_u64(h, (b * 512.0).round() as i64 as u64);
            anim_mix_u64(h, (c * 8.0).round() as i64 as u64);
            anim_mix_u64(h, (d * 512.0).round() as i64 as u64);
            anim_mix_u64(h, (e * 512.0).round() as i64 as u64);
            anim_mix_u64(h, (f * 8.0).round() as i64 as u64);
        }
        None => anim_mix_u64(h, 0),
    }
}

fn anim_mix_wire_color(h: &mut u64, c: Option<&WireColor>) {
    match c {
        None => anim_mix_u64(h, 0),
        Some(WireColor::Hex(s)) => {
            anim_mix_u64(h, 1);
            anim_mix_str(h, s);
        }
        Some(WireColor::Matrix(entries)) => {
            anim_mix_u64(h, 2);
            anim_mix_u64(h, entries.len() as u64);
            for e in entries {
                match e {
                    WireColorEntry::Num(v) => {
                        anim_mix_u64(h, 1);
                        anim_mix_u64(h, (v * 255.0).round() as i64 as u64);
                    }
                    WireColorEntry::Str(s) => {
                        anim_mix_u64(h, 2);
                        anim_mix_str(h, s);
                    }
                    WireColorEntry::Null => anim_mix_u64(h, 0),
                }
            }
        }
    }
}

fn anim_mix_sampled(h: &mut u64, s: &dmrun_client_core::animate::SampledAnim) {
    anim_mix_opt_q(h, s.pixel_x, 8.0);
    anim_mix_opt_q(h, s.pixel_y, 8.0);
    anim_mix_opt_q(h, s.pixel_w, 8.0);
    anim_mix_opt_q(h, s.pixel_z, 8.0);
    anim_mix_opt_alpha_u8(h, s.alpha);
    match &s.color {
        None => anim_mix_u64(h, 0),
        Some(dmrun_client_core::animate::AnimColor::Hex(hex)) => {
            anim_mix_u64(h, 1);
            anim_mix_str(h, hex);
        }
        Some(dmrun_client_core::animate::AnimColor::Matrix(vals)) => {
            anim_mix_u64(h, 2);
            anim_mix_u64(h, vals.len() as u64);
            for &v in vals {
                anim_mix_u64(h, (v * 255.0).round() as i64 as u64);
            }
        }
    }
    anim_mix_transform(h, s.transform);
    anim_mix_u64(h, s.dir.map_or(u64::MAX, u64::from));
    match s.icon.as_deref() {
        Some(ic) => {
            anim_mix_u64(h, 1);
            anim_mix_str(h, ic);
        }
        None => anim_mix_u64(h, 0),
    }
    match s.icon_state.as_deref() {
        Some(st) => {
            anim_mix_u64(h, 1);
            anim_mix_str(h, st);
        }
        None => anim_mix_u64(h, 0),
    }
    anim_mix_opt_q(h, s.layer, 1024.0);
    match s.maptext.as_deref() {
        Some(mt) => {
            anim_mix_u64(h, 1);
            anim_mix_str(h, mt);
        }
        None => anim_mix_u64(h, 0),
    }
    anim_mix_opt_q(h, s.maptext_width, 8.0);
    anim_mix_opt_q(h, s.maptext_height, 8.0);
    anim_mix_opt_q(h, s.maptext_x, 8.0);
    anim_mix_opt_q(h, s.maptext_y, 8.0);
}

fn anim_mix_filter(h: &mut u64, f: &AppearanceFilter, world_time: f64) {
    if !f.an.as_ref().is_some_and(|t| !t.is_empty()) {
        return;
    }
    let sf = sample_filter_at(f, world_time);
    anim_mix_opt_q(h, sf.x, 8.0);
    anim_mix_opt_q(h, sf.y, 8.0);
    anim_mix_opt_q(h, sf.size, 8.0);
    anim_mix_opt_q(h, sf.offset, 8.0);
    anim_mix_opt_q(h, sf.radius, 8.0);
    anim_mix_opt_q(h, sf.falloff, 256.0);
    anim_mix_opt_q(h, sf.factor, 256.0);
    anim_mix_opt_q(h, sf.density, 256.0);
    anim_mix_opt_q(h, sf.repeat, 256.0);
    anim_mix_opt_alpha_u8(h, sf.alpha);
    anim_mix_wire_color(h, sf.color.as_ref());
    match &sf.threshold {
        None => anim_mix_u64(h, 0),
        Some(ThresholdValue::Num(v)) => {
            anim_mix_u64(h, 1);
            anim_mix_u64(h, (v * 255.0).round() as i64 as u64);
        }
        Some(ThresholdValue::Color(c)) => {
            anim_mix_u64(h, 2);
            anim_mix_wire_color(h, Some(c));
        }
    }
    anim_mix_transform(h, sf.transform);
}

#[allow(clippy::too_many_arguments)]
fn hash_dynamic_app_tree(
    h: &mut u64,
    app: &App,
    atom_id: u64,
    is_root: bool,
    is_world: bool,
    anim: &AnimationState,
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    mut dmi_timelines: Option<&mut DmiTimelineTracker>,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
    world_time: f64,
) -> Option<()> {
    let sampled = sample_app_at(app, world_time).or_else(|| {
        if is_root {
            anim.standalone_tracks(atom_id)
                .and_then(|tracks| sample_core_tracks_for_app(tracks, None, app, world_time))
        } else {
            None
        }
    });
    if let Some(ref s) = sampled {
        anim_mix_u64(h, 1);
        anim_mix_sampled(h, s);
    } else {
        anim_mix_u64(h, 0);
    }
    if let Some(filters) = app.filters.as_deref() {
        for f in filters {
            anim_mix_filter(h, f, world_time);
        }
    }
    // Also hash any DMI frame animation on this dynamic atom / overlay / underlay so
    // stationary frame skipping still wakes on discrete DMI frame ticks!
    let eff_icon = sampled
        .as_ref()
        .and_then(|s| s.icon.as_deref())
        .or(app.i.as_deref())
        .unwrap_or("");
    if !eff_icon.is_empty() && app.rs.is_none() {
        let &sheet_idx = icon_to_sheet.get(eff_icon)?;
        let entry = &resolved_sheets[sheet_idx];
        if !entry.meta.states.is_empty() {
            let eff_state = sampled
                .as_ref()
                .and_then(|s| s.icon_state.as_deref())
                .or(app.s.as_deref())
                .unwrap_or("");
            let moving = entry.has_movement_states && is_world && camera.is_atom_moving(atom_id, now_ms);
            if let Some(st) = lookup_state(&entry.meta, eff_state, moving) {
                if st.loop_count > 0 {
                    let timelines = dmi_timelines.as_deref_mut()?;
                    let elapsed = timelines.elapsed_ds(atom_id, eff_icon, eff_state, time_ds);
                    let fi = select_frame_index_with_loop(st, time_ds, Some(elapsed)) as u64;
                    anim_mix_u64(h, (st.first_frame as u64).rotate_left(20) ^ fi);
                } else if st.frames > 1 || entry.has_movement_states {
                    let fi = select_frame_index_with_loop(st, time_ds, None) as u64;
                    anim_mix_u64(
                        h,
                        (st.first_frame as u64).rotate_left(20) ^ fi ^ (u64::from(moving) << 63),
                    );
                }
            }
        }
    }
    if let Some(underlays) = app.u.as_deref() {
        anim_mix_u64(h, underlays.len() as u64);
        for child in underlays {
            hash_dynamic_app_tree(
                h,
                child,
                atom_id,
                false,
                is_world,
                anim,
                icon_to_sheet,
                resolved_sheets,
                dmi_timelines.as_deref_mut(),
                camera,
                now_ms,
                time_ds,
                world_time,
            )?;
        }
    }
    if let Some(overlays) = app.o.as_deref() {
        anim_mix_u64(h, overlays.len() as u64);
        for child in overlays {
            hash_dynamic_app_tree(
                h,
                child,
                atom_id,
                false,
                is_world,
                anim,
                icon_to_sheet,
                resolved_sheets,
                dmi_timelines.as_deref_mut(),
                camera,
                now_ms,
                time_ds,
                world_time,
            )?;
        }
    }
    Some(())
}

#[allow(clippy::too_many_arguments)]
fn hash_dynamic_anim_state_impl(
    anim: &AnimationState,
    anim_plane_masters: &[(i32, Arc<App>)],
    base_plane_masters: &HashMap<i32, Arc<PlaneMasterInfo>>,
    dynamic_atoms: &[DynamicAtomEntry],
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    mut dmi_timelines: Option<&mut DmiTimelineTracker>,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
    world_time: f64,
) -> Option<u64> {
    if anim.has_any_flicks() {
        return None;
    }
    if anim_plane_masters.is_empty() && dynamic_atoms.is_empty() {
        return Some(0);
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (plane_id, app) in anim_plane_masters {
        anim_mix_u64(&mut h, *plane_id as u32 as u64);
        let sampled = sample_app_at(app, world_time);
        let base_alpha_255 = base_plane_masters
            .get(plane_id)
            .map_or(255.0, |m| m.alpha * 255.0);
        let eff_alpha_u8 = sampled
            .as_ref()
            .and_then(|s| s.alpha)
            .unwrap_or(base_alpha_255)
            .clamp(0.0, 255.0)
            .round() as u8;
        anim_mix_u64(&mut h, u64::from(eff_alpha_u8));
        // Invisible plane masters (alpha == 0) are skipped during composition, so hidden
        // Z-level filter animations never defeat stationary frame caching!
        if eff_alpha_u8 == 0 {
            continue;
        }
        if let Some(ref s) = sampled {
            anim_mix_transform(&mut h, s.transform);
            match &s.color {
                None => anim_mix_u64(&mut h, 0),
                Some(dmrun_client_core::animate::AnimColor::Hex(hex)) => {
                    anim_mix_u64(&mut h, 1);
                    anim_mix_str(&mut h, hex);
                }
                Some(dmrun_client_core::animate::AnimColor::Matrix(vals)) => {
                    anim_mix_u64(&mut h, 2);
                    anim_mix_u64(&mut h, vals.len() as u64);
                    for &v in vals {
                        anim_mix_u64(&mut h, (v * 255.0).round() as i64 as u64);
                    }
                }
            }
        } else {
            anim_mix_u64(&mut h, 0);
        }
        if let Some(base) = base_plane_masters.get(plane_id) {
            for f in &base.filters {
                anim_mix_filter(&mut h, f, world_time);
            }
        }
    }
    for entry in dynamic_atoms {
        anim_mix_u64(&mut h, entry.atom.id);
        anim_mix_u64(&mut h, entry.base_seq);
        if let Some(loc_app) = entry.loc_app.as_deref() {
            let anim_ctx = FlattenAnimCtx {
                world_time,
                now_sec: now_ms / 1000.0,
                anim,
            };
            let loc_alpha_u8 = (sample_loc_effective_alpha(
                loc_app,
                entry.atom.loc.unwrap_or(0),
                Some(anim_ctx),
            ) * 255.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            anim_mix_u64(&mut h, u64::from(loc_alpha_u8));
        }
        hash_dynamic_app_tree(
            &mut h,
            &entry.atom.app,
            entry.atom.id,
            true,
            entry.abs.is_none(),
            anim,
            icon_to_sheet,
            resolved_sheets,
            dmi_timelines.as_deref_mut(),
            camera,
            now_ms,
            time_ds,
            world_time,
        )?;
    }
    Some(h)
}

/// Side-effect-free DMI frame hash matching [`hash_prepared_dmi_frames`] bit-for-bit when no
/// finite-loop (`loop > 0`) DMI sprites are present. Returns `None` if any sprite requires
/// advancing a finite-loop timeline in `DmiTimelineTracker`.
fn try_hash_prepared_dmi_frames_readonly(
    prepared_dmi_anim_indices: &[usize],
    prepared_static_ops: &[PreparedStaticOp],
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
) -> Option<u64> {
    if prepared_dmi_anim_indices.is_empty() {
        return Some(0);
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &idx in prepared_dmi_anim_indices {
        let PreparedStaticKind::Sprite {
            id,
            icon,
            state,
            abs,
            dmi_anim,
            has_movement_state,
            has_finite_loop,
            oversized_sheet,
            ..
        } = &prepared_static_ops[idx].kind
        else {
            continue;
        };
        if *has_finite_loop {
            return None;
        }
        let moving = *has_movement_state && abs.is_none() && camera.is_atom_moving(*id, now_ms);
        let (state_slot_tag, frame_i) = if !*oversized_sheet && !moving {
            if let Some(anim) = dmi_anim {
                (
                    anim.first_frame as u64,
                    anim.frame_index(time_ds, None) as u64,
                )
            } else if *has_movement_state {
                if let Some(&sheet_idx) = icon_to_sheet.get(icon.as_ref()) {
                    if let Some(st) = lookup_state(&resolved_sheets[sheet_idx].meta, state, false) {
                        (
                            st.first_frame as u64,
                            select_frame_index_with_loop(st, time_ds, None) as u64,
                        )
                    } else {
                        (u64::MAX, 0)
                    }
                } else {
                    (u64::MAX, 0)
                }
            } else {
                continue;
            }
        } else if let Some(&sheet_idx) = icon_to_sheet.get(icon.as_ref()) {
            let meta = &resolved_sheets[sheet_idx].meta;
            if meta.states.is_empty() {
                (0, 0)
            } else if let Some(st) = lookup_state(meta, state, moving) {
                (
                    st.first_frame as u64,
                    select_frame_index_with_loop(st, time_ds, None) as u64,
                )
            } else {
                (u64::MAX, 0)
            }
        } else {
            (u64::MAX - 1, time_ds.floor() as i64 as u64)
        };
        let mixed = frame_i
            ^ state_slot_tag.rotate_left(20)
            ^ (u64::from(moving) << 63)
            ^ ((idx as u64).wrapping_shl(32));
        h ^= mixed;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    Some(h)
}

#[allow(clippy::too_many_arguments)]
fn hash_prepared_dmi_frames(
    prepared_dmi_anim_indices: &[usize],
    prepared_static_ops: &[PreparedStaticOp],
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    dmi_timelines: &mut DmiTimelineTracker,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
) -> u64 {
    if prepared_dmi_anim_indices.is_empty() {
        return 0;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &idx in prepared_dmi_anim_indices {
        let PreparedStaticKind::Sprite {
            id,
            icon,
            state,
            abs,
            dmi_anim,
            has_movement_state,
            has_finite_loop,
            oversized_sheet,
            ..
        } = &prepared_static_ops[idx].kind
        else {
            continue;
        };
        let moving = *has_movement_state && abs.is_none() && camera.is_atom_moving(*id, now_ms);
        let elapsed = if *has_finite_loop {
            Some(dmi_timelines.elapsed_ds(*id, icon, state, time_ds))
        } else {
            None
        };
        let (state_slot_tag, frame_i) = if !*oversized_sheet && !moving {
            if let Some(anim) = dmi_anim {
                (
                    anim.first_frame as u64,
                    anim.frame_index(time_ds, elapsed) as u64,
                )
            } else if *has_movement_state || *has_finite_loop {
                if let Some(&sheet_idx) = icon_to_sheet.get(icon.as_ref()) {
                    if let Some(st) = lookup_state(&resolved_sheets[sheet_idx].meta, state, false) {
                        (
                            st.first_frame as u64,
                            select_frame_index_with_loop(st, time_ds, elapsed) as u64,
                        )
                    } else {
                        (u64::MAX, 0)
                    }
                } else {
                    (u64::MAX, 0)
                }
            } else {
                continue;
            }
        } else if let Some(&sheet_idx) = icon_to_sheet.get(icon.as_ref()) {
            // Covers `oversized_sheet` (sliced huge/sparse DMIs like 96x96.dmi) AND active
            // `has_movement_state` sprites whose movement state has its own `first_frame`/delays.
            let meta = &resolved_sheets[sheet_idx].meta;
            if meta.states.is_empty() {
                (0, 0)
            } else if let Some(st) = lookup_state(meta, state, moving) {
                (
                    st.first_frame as u64,
                    select_frame_index_with_loop(st, time_ds, elapsed) as u64,
                )
            } else {
                (u64::MAX, 0)
            }
        } else {
            // Sheet still loading: vary with decisecond tick so static-frame cache cannot freeze.
            (u64::MAX - 1, time_ds.floor() as i64 as u64)
        };
        let mixed = frame_i
            ^ state_slot_tag.rotate_left(20)
            ^ (u64::from(moving) << 63)
            ^ ((idx as u64).wrapping_shl(32));
        h ^= mixed;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn raster_motion_locks_eye_and_translates_the_whole_world_by_output_texels() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for n in -500..=500 {
                let x = n as f32 * 0.067;
                let motion = RasterMotion::new([x + 9.0, -x], [scale; 2]);
                assert_eq!(motion.relative([x, -x], [9.0, 0.0]), [-9.0, 0.0]);
                let [dx, dy] = motion.relative([0.0; 2], [0.0; 2]);
                assert_eq!([dx, dy], motion.camera.map(|c| -c));
                for shift in [dx, dy] {
                    assert!((shift * scale - (shift * scale).round()).abs() < 0.001);
                    assert_eq!((512.0 + shift) + 32.0, 544.0 + shift);
                }
            }
        }
    }

    #[test]
    fn wgsl_shaders_parse_and_validate_with_naga() {
        let module = naga::front::wgsl::parse_str(SHADERS_WGSL)
            .expect("SHADERS_WGSL must parse without WGSL syntax errors");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .expect("SHADERS_WGSL must pass full naga validation");

        let entry_names: HashSet<&str> = module
            .entry_points
            .iter()
            .map(|ep| ep.name.as_str())
            .collect();
        for required in [
            "vs_sprite",
            "fs_sprite",
            "vs_sprite_atlas",
            "fs_sprite_atlas",
            "vs_quad",
            "fs_composite",
            "fs_plane_color",
            "fs_color_filter",
            "fs_alpha_mask",
            "fs_rays",
            "fs_blur_separable",
            "fs_drop_shadow",
            "fs_outline",
            "fs_bloom_extract",
            "fs_bloom_composite",
            "fs_displace",
            "fs_wave",
            "fs_ripple",
            "fs_directional_blur",
            "fs_layer_filter",
            "fs_transformed_relay",
            "fs_present_stage",
            "fs_fog_of_war",
            "cs_simulate_particles",
            "vs_particle",
            "fs_particle",
            "cs_extract_rc_scene",
            "cs_build_sdf",
            "cs_radiance_cascade",
            "fs_radiance_composite",
        ] {
            assert!(
                entry_names.contains(required),
                "missing WGSL entry point `{required}`"
            );
        }
        assert_eq!(std::mem::size_of::<ViewportUniformRaw>(), 32);
        assert_eq!(std::mem::size_of::<ColorFilterUniformRaw>(), 96);
        assert_eq!(std::mem::size_of::<PostUniformRaw>(), 64);
    }

    fn make_test_view(
        cx: i32,
        cy: i32,
        atoms: Vec<AtomRow>,
        screen: Vec<crate::protocol::ScreenObjRow>,
    ) -> DecodedView {
        DecodedView {
            is_delta: false,
            mob_id: Some(1),
            eye_id: Some(1),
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
            rx: 7,
            ry: 7,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: true,
            atoms,
            screen,
        }
    }

    #[test]
    fn smooth_eye_grid_and_viewport_uv_track_step_glide_without_snapping() {
        let mut cam = CameraFollow::new(true);
        let player = AtomRow {
            id: 1,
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
        };
        let view1 = make_test_view(10, 10, vec![player.clone()], Vec::new());
        cam.on_view(&view1, 0.0);
        let view2 = make_test_view(
            11,
            10,
            vec![AtomRow { x: 11, ..player }],
            Vec::new(),
        );
        cam.on_view(&view2, 100.0);

        // Mid-glide (t = 120ms): camera offset is smoothly fractional (between -32 and 0 px),
        // so `eye_grid_pos` must smoothly interpolate instead of snapping to integer `7.5`!
        let pos_mid = cam.eye_grid_pos(120.0);
        let pos_end = cam.eye_grid_pos(500.0);
        assert!(
            pos_mid[0] < pos_end[0] - 0.05 && pos_mid[0] > 6.5,
            "eye_grid_pos must smoothly follow step glide: mid={pos_mid:?} end={pos_end:?}"
        );
        // `eye_viewport_uv` tracks the player sprite right at the viewport center (0.5, 0.5)
        // when the camera follows the eye smoothly (no 1-tile jump!).
        let uv_mid = cam.eye_viewport_uv(Some(&view2), 120.0);
        assert!(
            (uv_mid[0] - 0.5).abs() < 0.02 && (uv_mid[1] - 0.5).abs() < 0.02,
            "eye_viewport_uv must stay locked onto interpolated player sprite: {uv_mid:?}"
        );
    }

    #[test]
    fn radiance_grid_skips_fake_item_glow_and_lantern_when_authored_lighting_present() {
        let mut cam = CameraFollow::new(true);
        let view = make_test_view(
            10,
            10,
            vec![
                AtomRow {
                    id: 1,
                    x: 10,
                    y: 10,
                    rank: 2,
                    name: "crewmember".into(),
                    app: Arc::new(App::default()),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
                AtomRow {
                    id: 2,
                    x: 11,
                    y: 10,
                    rank: 1,
                    name: "vending console".into(),
                    app: Arc::new(App {
                        i: Some("icons/obj/vending.dmi".into()),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
            ],
            vec![crate::protocol::ScreenObjRow {
                id: 900,
                screen_loc: "CENTER,CENTER".into(),
                name: "lighting plane".into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(15),
                    b: Some(4),
                    rt: Some("lighting_plane".into()),
                    ..Default::default()
                }),
            }],
        );
        cam.on_view(&view, 0.0);
        let grid = build_radiance_scene_grid(Some(&view), &cam, &[], &[], 0.0);
        // When authored lighting planes exist, CPU heuristics must NOT inject fake console/lantern blobs!
        assert_eq!(
            grid.light_count, 0,
            "authored-lighting worlds must derive GI from GPU lighting/emissive planes, not fake heuristics"
        );
    }

    #[test]
    fn find_lighting_and_emissive_planes_resolves_tg_plane_graph() {
        let mut mp = MultiPlaneScratch::default();
        mp.target_to_plane.insert(
            "*Game rendering plate: AUTOGENERATED RENDER TGT".into(),
            -2,
        );
        mp.target_to_plane.insert("lighting_plane".into(), 15);
        mp.target_to_plane
            .insert("*RENDER_PLANE_EMISSIVE".into(), 16);
        mp.live.extend([-2, 15, 16, 0]);

        let mut masters = HashMap::new();
        masters.insert(
            15,
            Arc::new(PlaneMasterInfo {
                transform: None,
                plane_id: 15,
                alpha: 1.0,
                blend_mode: 4,
                color: None,
                render_target: Some("lighting_plane".into()),
                filters: vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*RENDER_PLANE_EMISSIVE".into()),
                    flags: Some(1),
                    ..Default::default()
                }],
            }),
        );
        masters.insert(
            16,
            Arc::new(PlaneMasterInfo {
                transform: None,
                plane_id: 16,
                alpha: 1.0,
                blend_mode: 0,
                color: None,
                render_target: Some("*RENDER_PLANE_EMISSIVE".into()),
                filters: Vec::new(),
            }),
        );

        let mut plane_items = HashMap::new();
        plane_items.insert(
            -2,
            vec![PlaneDrawItem::Relay {
                source_target: "lighting_plane".into(),
                blend: 4,
                alpha: 1.0,
                composed_cm: None,
                offset_xy: [0.0, 0.0],
                pivot: [0.0, 0.0],
                transform: None,
                is_fullscreen: true,
            }],
        );

        let (lp, ep) = find_lighting_and_emissive_planes(Some(-2), &mp, &masters, &plane_items);
        assert_eq!(lp, Some(15));
        assert_eq!(ep, Some(16));

        // TianGuan13/SPLURT Specular plate #0 (p=24 masked by *RENDER_PLANE_SPECULAR_MASK #0)
        mp.live.insert(24);
        masters.insert(
            24,
            Arc::new(PlaneMasterInfo {
                transform: None,
                plane_id: 24,
                render_target: Some("*Specular plate #0: AUTOGENERATED RENDER TGT #0".into()),
                blend_mode: 0,
                alpha: 1.0,
                color: None,
                filters: vec![crate::protocol::AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*RENDER_PLANE_SPECULAR_MASK #0".into()),
                    ..Default::default()
                }],
            }),
        );
        assert_eq!(find_specular_plane(&mp, &masters, lp), Some(24));
    }

    #[test]
    fn relay_and_group_depth_and_target_collection_work() {
        let fs_relay = build_relay_draw_item(
            "*game".into(),
            0,
            1.0,
            None,
            [0.0, 0.0],
            None,
            [480.0, 480.0],
        );
        assert!(matches!(
            fs_relay,
            PlaneDrawItem::Relay {
                is_fullscreen: true,
                ..
            }
        ));

        let scaled_relay = build_relay_draw_item(
            "*z_below".into(),
            0,
            0.8,
            None,
            [0.0, 0.0],
            Some([0.95, 0.0, 0.0, 0.0, 0.95, 0.0]),
            [480.0, 480.0],
        );
        assert!(matches!(
            scaled_relay,
            PlaneDrawItem::Relay {
                is_fullscreen: false,
                ..
            }
        ));

        let nested = vec![PlaneDrawItem::Group(Box::new(PlaneGroupItem {
            alpha: 1.0,
            blend: 0,
            composed_cm: None,
            transform: None,
            pivot: [16.0, 16.0],
            filters: vec![AppearanceFilter {
                filter_type: Some("alpha".into()),
                render_source: Some("*mask".into()),
                ..Default::default()
            }],
            target: Some("*old_space_parallax".into()),
            origin_xy: [0.0, 0.0],
            items: vec![PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                alpha: 0.5,
                blend: 0,
                composed_cm: None,
                transform: None,
                pivot: [16.0, 16.0],
                filters: Vec::new(),
                target: None,
                origin_xy: [0.0, 0.0],
                items: vec![scaled_relay],
            }))],
        }))];

        assert_eq!(max_group_depth(&nested), 2);
        let mut target_to_plane = HashMap::new();
        target_to_plane.insert("*mask".to_string(), -2);
        target_to_plane.insert("*z_below".to_string(), -10);
        let mut sprite_targets = BTreeSet::new();
        collect_sprite_targets_in_items(0, &nested, &mut target_to_plane, &mut sprite_targets);
        assert!(sprite_targets.contains("*old_space_parallax"));
        assert_eq!(target_to_plane.get("*old_space_parallax"), Some(&0));

        let mut deps = Vec::new();
        collect_item_source_deps(0, &nested, &target_to_plane, &mut deps);
        assert!(deps.contains(&-2));
        assert!(deps.contains(&-10));
    }

    #[test]
    fn split_group_translation_bakes_translation_and_drops_identity_linear() {
        assert_eq!(split_group_translation(None), ([0.0, 0.0], None));
        assert_eq!(
            split_group_translation(Some([1.0, 0.0, 0.0, 0.0, 1.0, 480.0])),
            ([0.0, 480.0], None)
        );
        assert_eq!(
            split_group_translation(Some([0.0, -1.0, 24.0, 1.0, 0.0, -12.0])),
            ([24.0, -12.0], Some([0.0, -1.0, 0.0, 1.0, 0.0, 0.0]))
        );
    }

    #[test]
    fn collect_particle_anchors_finds_top_and_nested_emitters() {
        let atom = AtomRow {
            id: 10,
            x: 3,
            y: 4,
            rank: 1,
            name: "fire".into(),
            app: Arc::new(App {
                p: Some(2),
                l: Some(4.5),
                x: Some(2.0),
                y: Some(-3.0),
                particles: Some(json!({"id": 1, "spawning": 2})),
                o: Some(vec![App {
                    oid: Some(99),
                    x: Some(4.0),
                    y: Some(5.0),
                    particles: Some(json!({"id": 2, "spawning": 1})),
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
        let mut anchors = Vec::new();
        collect_particle_anchors(
            &atom,
            None,
            1,
            atom.app.particles.as_ref().unwrap(),
            false,
            &mut anchors,
        );
        collect_nested_particle_anchors(&atom, None, 1, false, &mut anchors);
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].atom_id, 10);
        assert_eq!(anchors[0].plane, 2);
        assert_eq!(anchors[1].atom_id, 99);
        assert_eq!(anchors[1].px, 6.0);
        assert_eq!(anchors[1].py, 2.0);
    }

    #[test]
    fn render_settings_partial_json_defaults_smooth_camera_fog_and_vsync_true() {
        let partial = r#"{"preset":"CrispPixel","resolution_scale":1.0,"anti_aliasing":false}"#;
        let parsed: RenderSettings =
            serde_json::from_str(partial).expect("partial RenderSettings should deserialize");
        assert!(parsed.smooth_camera);
        assert!(parsed.fog_of_war);
        assert!(!parsed.radiance_cascades);
        assert!(parsed.vsync, "vsync must default to true to prevent uncapped iGPU spin");
        assert_eq!(parsed.max_fps, 0, "max_fps must default to 0 (follow display VSync cleanly)");
        assert_eq!(parsed.max_fps, DEFAULT_MAX_FPS);
        assert_eq!(parsed.scaling_mode, MapScalingMode::Fit);
        assert!((parsed.gi_intensity - 0.7).abs() < 1e-6);

        let explicit_false = r#"{"preset":"CrispPixel","resolution_scale":1.0,"smooth_camera":false,"anti_aliasing":false,"fog_of_war":false,"vsync":false,"max_fps":144,"mapScaling":"integer"}"#;
        let parsed_false: RenderSettings =
            serde_json::from_str(explicit_false).expect("explicit false should deserialize");
        assert!(!parsed_false.smooth_camera);
        assert!(!parsed_false.fog_of_war);
        assert!(!parsed_false.vsync);
        assert_eq!(parsed_false.max_fps, 144);
        assert_eq!(parsed_false.scaling_mode, MapScalingMode::Integer);

        let pixel_cfg = MapScalingMode::Pixel.apply_to_viewport(ViewportConfig::default());
        assert_eq!(pixel_cfg.zoom, 1.0);
        assert!(!pixel_cfg.integer_crisp);
        assert!(pixel_cfg.letterbox);

        let int_cfg = MapScalingMode::Integer.apply_to_viewport(ViewportConfig::default());
        assert!(int_cfg.integer_crisp);
        assert!(int_cfg.letterbox);

        let unlimited: RenderSettings =
            serde_json::from_str(r#"{"preset":"CrispPixel","resolution_scale":1.0,"anti_aliasing":false,"maxFps":0}"#)
                .expect("camelCase maxFps=0 should deserialize");
        assert_eq!(unlimited.max_fps, 0);
    }

    #[test]
    fn igpu_budget_constants_cap_output_and_group_depth_tightly() {
        assert_eq!(IGPU_MAX_OUTPUT_DIM, 1920);
        assert_eq!(DISCRETE_GPU_MAX_OUTPUT_DIM, 4096);
        assert!(IGPU_MAX_OUTPUT_DIM < DISCRETE_GPU_MAX_OUTPUT_DIM);
        assert_eq!(IGPU_MAX_GROUP_DEPTH, 4);
        assert!(IGPU_MAX_GROUP_DEPTH < DISCRETE_GPU_MAX_GROUP_DEPTH);

        // Verify unreferenced sprite target pruning helper collects ONLY referenced sources.
        let mut refs = HashSet::new();
        let items = vec![
            PlaneDrawItem::Relay {
                source_target: "*used_sprite_target".into(),
                blend: 0,
                alpha: 1.0,
                composed_cm: None,
                offset_xy: [0.0, 0.0],
                pivot: [0.0, 0.0],
                transform: None,
                is_fullscreen: false,
            },
            PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                alpha: 1.0,
                blend: 0,
                composed_cm: None,
                transform: None,
                pivot: [0.0, 0.0],
                origin_xy: [0.0, 0.0],
                filters: vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*used_mask".into()),
                    ..Default::default()
                }],
                target: Some("*unused_dead_target".into()),
                items: Vec::new(),
            })),
        ];
        collect_referenced_source_names_in_items(&items, &mut refs);
        assert!(refs.contains("*used_sprite_target"));
        assert!(refs.contains("*used_mask"));
        assert!(!refs.contains("*unused_dead_target"));
    }

    #[test]
    fn resolve_named_target_slot_never_reads_unrendered_sprite_target_or_parent_plane() {
        let mut mp = MultiPlaneScratch::default();
        mp.target_to_plane
            .insert("*space_overlay_target0".to_string(), 10);
        mp.rendered_nonempty.insert(10, 2);
        // Pre-allocated slot before pass 0 renders the producer.
        mp.sprite_target_slots
            .insert("*space_overlay_target0".to_string(), 5);
        assert_eq!(
            resolve_named_target_slot(&mp, "*space_overlay_target0"),
            None,
            "unrendered sprite target must not expose stale slot or parent plane"
        );
        // After pass 0 renders and publishes the producer:
        mp.named_target_slots
            .insert("*space_overlay_target0".to_string(), 5);
        assert_eq!(
            resolve_named_target_slot(&mp, "*space_overlay_target0"),
            Some(5)
        );
    }

    #[test]
    fn trivial_and_linear_rgb_keep_together_groups_inline_without_offscreen_passes() {
        let mut instances = vec![
            SpriteInstanceCompact {
                pos_size: [0.0, 0.0, 32.0, 32.0],
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                affine_abcd: [1.0, 0.0, 0.0, 1.0],
                clip_rect: [0.0; 4],
                tint_rgba: 0xFFFF_FFFF,
                atlas_layer: 0,
                cm_index: 0,
                alpha_bits: 1.0f32.to_bits(),
            },
            SpriteInstanceCompact {
                pos_size: [32.0, 0.0, 32.0, 32.0],
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                affine_abcd: [1.0, 0.0, 0.0, 1.0],
                clip_rect: [0.0; 4],
                tint_rgba: 0xFFFF_FFFF,
                atlas_layer: 0,
                cm_index: 0,
                alpha_bits: 1.0f32.to_bits(),
            },
        ];
        let mut cms = Vec::new();
        // 1. Bloody footprint (`KEEP_TOGETHER` + red RGB tint `#A10808`, alpha=1, no filters) -> inlines!
        let blood_cm = ColorMatrixGpu::from_byond_matrix(&[
            0.631, 0.0, 0.0, 0.0,
            0.0, 0.031, 0.0, 0.0,
            0.0, 0.0, 0.031, 0.0,
            0.0, 0.0, 0.0, 1.0,
            0.0, 0.0, 0.0, 0.0,
        ]);
        let mut blood_group = PlaneGroupItem {
            alpha: 1.0,
            blend: 0,
            composed_cm: Some(ColorRun::One(blood_cm)),
            transform: None,
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Vec::new(),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..2,
            }],
        };
        assert!(try_inline_trivial_group(&mut blood_group, &mut instances, &mut cms));
        assert_eq!(cms.len(), 1);
        assert_eq!(instances[0].cm_index, 1);
        assert_eq!(instances[1].cm_index, 1);

        // 2. Multi-sprite semi-transparent ghost (`alpha < 1.0`) MUST stay offscreen to prevent double-blending!
        let mut ghost_group = PlaneGroupItem {
            alpha: 0.5,
            blend: 0,
            composed_cm: None,
            transform: None,
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Vec::new(),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..2,
            }],
        };
        assert!(!try_inline_trivial_group(&mut ghost_group, &mut instances, &mut cms));

        // 2b. 0-sprite group discards cleanly and 1-sprite group folds alpha/transform/blend/ColorRun::One!
        let mut empty_group = PlaneGroupItem {
            alpha: 1.0,
            blend: 2,
            composed_cm: None,
            transform: Some([0.0, -1.0, 4.0, 1.0, 0.0, 2.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Vec::new(),
            target: None,
            items: Vec::new(),
        };
        assert!(try_inline_trivial_group(&mut empty_group, &mut instances, &mut cms));
        assert!(empty_group.items.is_empty());

        let mut single_instances = vec![SpriteInstanceCompact {
            pos_size: [32.0, 0.0, 32.0, 32.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            affine_abcd: [1.0, 0.0, 0.0, 1.0],
            clip_rect: [0.0; 4],
            tint_rgba: 0xFFFF_FFFF,
            atlas_layer: 0,
            cm_index: 0,
            alpha_bits: 0.8f32.to_bits(),
        }];
        let mut single_cms = Vec::new();
        let mut single_group = PlaneGroupItem {
            alpha: 0.5,
            blend: 2, // BLEND_ADD -> pipeline index 1
            composed_cm: Some(ColorRun::One(blood_cm)),
            transform: Some([0.0, -1.0, 10.0, 1.0, 0.0, -4.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Vec::new(),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..1,
            }],
        };
        assert!(try_inline_trivial_group(
            &mut single_group,
            &mut single_instances,
            &mut single_cms
        ));
        assert_eq!(single_cms.len(), 1);
        assert_eq!(single_instances[0].cm_index, 1);
        assert!((f32::from_bits(single_instances[0].alpha_bits) - 0.4).abs() < 1e-5);
        // Center (48,16) rotated 90° CCW around pivot (16,16) -> (16,48), translated +(10,-4) -> (26,44) -> pos=(10,28)
        assert!((single_instances[0].pos_size[0] - 10.0).abs() < 1e-4);
        assert!((single_instances[0].pos_size[1] - 28.0).abs() < 1e-4);
        assert_eq!(single_instances[0].affine_abcd, [0.0, -1.0, 1.0, 0.0]);
        assert!(matches!(
            single_group.items[0],
            PlaneDrawItem::Sprites {
                blend_bucket: 1,
                ..
            }
        ));

        // 3. Additive offset color matrix MUST stay offscreen!
        let mut offset_cm = blood_cm;
        offset_cm.cm_offset[0] = 0.2;
        assert!(!is_pure_linear_rgb_tint_cm(&offset_cm));

        // 4. Adjacent inlined sprite ranges coalesce into one single instanced draw call.
        let mut plane_items = vec![PlaneDrawItem::Sprites {
            blend_bucket: 0,
            range: 0..1,
        }];
        merge_plane_draw_items(
            &mut plane_items,
            vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 1..2,
            }],
        );
        assert_eq!(plane_items.len(), 1);
        assert!(matches!(
            plane_items[0],
            PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: std::ops::Range { start: 0, end: 2 }
            }
        ));
    }

    #[test]
    fn performance_preset_serde_and_reduce_plane_filters_preserve_gameplay_masks() {
        assert_eq!(
            serde_json::to_string(&GraphicsPreset::Performance).unwrap(),
            "\"performance\""
        );
        assert_eq!(
            serde_json::from_str::<GraphicsPreset>("\"performance\"").unwrap(),
            GraphicsPreset::Performance
        );
        assert_eq!(
            serde_json::from_str::<GraphicsPreset>("\"Performance\"").unwrap(),
            GraphicsPreset::Performance
        );

        // `reduce_plane_filters` skips heavy cosmetic filters while keeping lighting masks, outlines, & color matrices.
        for skipped in ["bloom", "drop_shadow", "blur"] {
            assert!(should_skip_plane_filter(skipped, true));
            assert!(!should_skip_plane_filter(skipped, false));
        }
        for preserved in ["alpha", "color", "outline", "rays", "wave", "angular_blur"] {
            assert!(
                !should_skip_plane_filter(preserved, true),
                "gameplay-critical filter `{preserved}` must never be skipped"
            );
        }
    }

    #[test]
    fn group_aabb_and_scissor_rect_pad_filters_and_cull_offscreen_groups() {
        let sprite = SpriteInstanceCompact {
            pos_size: [100.0, 200.0, 32.0, 32.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            affine_abcd: [1.0, 0.0, 0.0, 1.0],
            clip_rect: [0.0; 4],
            tint_rgba: 0xFFFF_FFFF,
            atlas_layer: 0,
            cm_index: 0,
            alpha_bits: 1.0f32.to_bits(),
        };
        let offscreen_sprite = SpriteInstanceCompact {
            pos_size: [-200.0, -200.0, 32.0, 32.0],
            ..sprite
        };
        let instances = vec![sprite, offscreen_sprite];
        let shadow_filter = AppearanceFilter {
            filter_type: Some("drop_shadow".into()),
            size: Some(4.0),
            x: Some(3.0),
            y: Some(-2.0),
            ..Default::default()
        };
        let group = PlaneGroupItem {
            alpha: 1.0,
            blend: 0,
            composed_cm: None,
            transform: None,
            pivot: [116.0, 216.0],
            origin_xy: [100.0, 200.0],
            filters: vec![shadow_filter],
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..1,
            }],
        };
        let aabb = compute_group_logical_aabb(&group, &instances).expect("visible group AABB");
        let scissor = logical_aabb_to_scissor_rect(aabb, [608.0, 480.0], 608, 480);
        assert!(scissor[2] > 32 && scissor[3] > 32, "expected padded scissor, got {scissor:?}");
        assert!(scissor[2] < 96 && scissor[3] < 96, "expected tight scissor, got {scissor:?}");
        assert!(scissor[0] + scissor[2] <= 608 && scissor[1] + scissor[3] <= 480);

        let offscreen_group = PlaneGroupItem {
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 1..2,
            }],
            filters: Vec::new(),
            ..group
        };
        let off_aabb = compute_group_logical_aabb(&offscreen_group, &instances).expect("offscreen aabb");
        let off_scissor = logical_aabb_to_scissor_rect(off_aabb, [608.0, 480.0], 608, 480);
        assert!(
            off_scissor[2] == 0 || off_scissor[3] == 0,
            "completely offscreen group must cull cleanly, got {off_scissor:?}"
        );
    }

    #[test]
    fn sync_clock_at_preserves_static_frame_cache_on_idle_scenes() {
        assert!(!WgpuCompositor::should_invalidate_frame_sig_on_clock_sync(
            false, false, false
        ));
        assert!(WgpuCompositor::should_invalidate_frame_sig_on_clock_sync(
            true, false, false
        ));
        assert!(WgpuCompositor::should_invalidate_frame_sig_on_clock_sync(
            false, true, false
        ));
        assert!(WgpuCompositor::should_invalidate_frame_sig_on_clock_sync(
            false, false, true
        ));
    }

    #[test]
    fn compute_dmi_frame_hash_tracks_oversized_movement_and_finite_loop_sprites() {
        let dummy_region = AtlasRegion {
            layer: 0,
            x: 0,
            y: 0,
            width: 32,
            height: 32,
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
        };
        let make_sprite_op = |id: u64,
                              icon: &str,
                              state: &str,
                              dmi_anim: Option<Arc<PreparedDmiAnim>>,
                              has_movement_state: bool,
                              has_finite_loop: bool,
                              oversized_sheet: bool| PreparedStaticOp {
            plane: 0,
            sort_key: OpSortKey {
                plane: 0,
                layer: 2.0,
                stack_seq: id,
                sub: 0.0,
                screen: false,
                side_y: None,
                side_row: None,
                seq: id,
            },
            overlap_key: SideMapOverlapKey {
                plane: 0,
                layer: 2.0,
                screen: false,
                side_y: None,
                side_phys_y: None,
                vis_x: 320.0,
                vis_y: 320.0,
            },
            kind: PreparedStaticKind::Sprite {
                cached_op_idx: 0,
                id,
                icon: Arc::from(icon),
                state: Arc::from(state),
                dir: 2,
                tx: 10,
                ty: 10,
                px: 0.0,
                py: 0.0,
                abs: None,
                affine_abcd: [1.0, 0.0, 0.0, 1.0],
                affine_cf: [0.0, 0.0],
                tint_rgba: 0xFFFF_FFFF,
                color_matrix: None,
                atlas_layer: 0,
                atlas_gen: 1,
                static_uv: [0.0, 0.0, 1.0, 1.0],
                size: [96.0, 96.0],
                alpha_bits: 1.0f32.to_bits(),
                blend_bucket: 0,
                group: None,
                target: None,
                dmi_anim,
                has_movement_state,
                has_finite_loop,
                oversized_sheet,
            },
        };

        // 1. Oversized sliced sheet (e.g. 96x96.dmi smoke/runes > 2046px, dmi_anim=None, oversized_sheet=true).
        let mut oversized_states = HashMap::new();
        oversized_states.insert(
            "ash_rune".to_string(),
            crate::scene::dmi::DmiState {
                name: "ash_rune".to_string(),
                dirs: 1,
                frames: 3,
                delays: vec![2.0, 2.0, 2.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 4,
            },
        );
        let oversized_sheet = ResolvedSheet {
            serial: 1,
            width: 2400,
            height: 2400,
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".to_string(),
                width: 96,
                height: 96,
                states: oversized_states,
                total_frames: 10,
            },
            region: dummy_region,
            region_gen: 0,
            sliced: true,
            has_movement_states: false,
        };
        let mut icon_to_sheet = HashMap::new();
        icon_to_sheet.insert("icons/effects/96x96.dmi".to_string(), 0usize);
        let mut resolved_sheets = vec![oversized_sheet];
        let mut timelines = DmiTimelineTracker::new();
        let mut cam = CameraFollow::new(true);

        let ops_oversized = vec![make_sprite_op(
            10,
            "icons/effects/96x96.dmi",
            "ash_rune",
            None,
            false,
            false,
            true,
        )];
        let h_t0 = hash_prepared_dmi_frames(
            &[0],
            &ops_oversized,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            0.0,
            0.5,
        );
        let h_t0_same = hash_prepared_dmi_frames(
            &[0],
            &ops_oversized,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            16.0,
            1.5,
        );
        let h_t1 = hash_prepared_dmi_frames(
            &[0],
            &ops_oversized,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            250.0,
            2.5,
        );
        let h_t2 = hash_prepared_dmi_frames(
            &[0],
            &ops_oversized,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            450.0,
            4.5,
        );
        assert_eq!(h_t0, h_t0_same, "hash stays stable within same frame window");
        assert_ne!(h_t0, h_t1, "oversized_sheet DMI must change hash on frame 0 -> 1");
        assert_ne!(h_t1, h_t2, "oversized_sheet DMI must change hash on frame 1 -> 2");

        // 2. Movement state sprite: must change hash when atom transitions moving -> idle and while animating.
        let mut move_states = HashMap::new();
        move_states.insert(
            "golem".to_string(),
            crate::scene::dmi::DmiState {
                name: "golem".to_string(),
                dirs: 4,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        move_states.insert(
            "\0move\0golem".to_string(),
            crate::scene::dmi::DmiState {
                name: "golem".to_string(),
                dirs: 4,
                frames: 2,
                delays: vec![1.0, 1.0],
                rewind: false,
                movement: true,
                loop_count: 0,
                first_frame: 4,
            },
        );
        icon_to_sheet.insert("icons/mob/golem.dmi".to_string(), resolved_sheets.len());
        resolved_sheets.push(ResolvedSheet {
            serial: 2,
            width: 128,
            height: 128,
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states: move_states,
                total_frames: 12,
            },
            region: dummy_region,
            region_gen: 1,
            sliced: false,
            has_movement_states: true,
        });
        let mover = AtomRow {
            id: 77,
            x: 10,
            y: 10,
            rank: 2,
            name: "golem".into(),
            app: Arc::new(App::default()),
            glide: Some(8.0),
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let v1 = make_test_view(10, 10, vec![mover.clone()], Vec::new());
        cam.on_view(&v1, 0.0);
        let v2 = make_test_view(10, 10, vec![AtomRow { x: 11, ..mover }], Vec::new());
        cam.on_view(&v2, 100.0);
        assert!(cam.is_atom_moving(77, 120.0));
        assert!(!cam.is_atom_moving(77, 500.0));

        let ops_move = vec![make_sprite_op(
            77,
            "icons/mob/golem.dmi",
            "golem",
            None,
            true,
            false,
            false,
        )];
        let h_move_f0 = hash_prepared_dmi_frames(
            &[0],
            &ops_move,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            120.0,
            0.2,
        );
        let h_move_f1 = hash_prepared_dmi_frames(
            &[0],
            &ops_move,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            120.0,
            1.2,
        );
        let h_idle = hash_prepared_dmi_frames(
            &[0],
            &ops_move,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            500.0,
            0.2,
        );
        assert_ne!(h_move_f0, h_move_f1, "movement state must animate across frames while moving");
        assert_ne!(h_move_f0, h_idle, "movement state must invalidate cache when settling to idle");

        // 3. Finite-loop sprite (loop_count=1): must use elapsed_ds from dmi_timelines even at huge time_ds!
        let mut finite_states = HashMap::new();
        finite_states.insert(
            "burst".to_string(),
            crate::scene::dmi::DmiState {
                name: "burst".to_string(),
                dirs: 1,
                frames: 3,
                delays: vec![1.0, 1.0, 1.0],
                rewind: false,
                movement: false,
                loop_count: 1,
                first_frame: 0,
            },
        );
        icon_to_sheet.insert("icons/effects/burst.dmi".to_string(), resolved_sheets.len());
        resolved_sheets.push(ResolvedSheet {
            serial: 3,
            width: 96,
            height: 32,
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states: finite_states,
                total_frames: 3,
            },
            region: dummy_region,
            region_gen: 1,
            sliced: false,
            has_movement_states: false,
        });
        let finite_anim = PreparedDmiAnim {
            sheet_w: 96.0,
            sheet_h: 32.0,
            icon_w: 32,
            icon_h: 32,
            cols: 3,
            first_frame: 0,
            dirs: 1,
            dir_slot: 0,
            frames: 3,
            rewind: false,
            loop_count: 1,
            delays: vec![1.0, 1.0, 1.0],
            total_delay: 3.0,
            region: dummy_region,
        };
        let ops_finite = vec![make_sprite_op(
            88,
            "icons/effects/burst.dmi",
            "burst",
            Some(Arc::new(finite_anim)),
            false,
            true,
            false,
        )];
        // Even at huge global clock time_ds=50_000.0, finite loop starts at elapsed_ds=0 -> frame 0 -> 1 -> 2 -> hold 2.
        let hf0 = hash_prepared_dmi_frames(
            &[0],
            &ops_finite,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            0.0,
            50_000.0,
        );
        let hf1 = hash_prepared_dmi_frames(
            &[0],
            &ops_finite,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            120.0,
            50_001.2,
        );
        let hf2 = hash_prepared_dmi_frames(
            &[0],
            &ops_finite,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            220.0,
            50_002.2,
        );
        let hf_done = hash_prepared_dmi_frames(
            &[0],
            &ops_finite,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            500.0,
            50_005.0,
        );
        assert_ne!(hf0, hf1, "finite-loop sprite must advance from frame 0 -> 1 via elapsed_ds");
        assert_ne!(hf1, hf2, "finite-loop sprite must advance from frame 1 -> 2 via elapsed_ds");
        assert_eq!(hf2, hf_done, "finite-loop sprite must stabilize on final frame once completed");
    }

    impl WgpuCompositor {
        fn replace_mega_atlas_for_test(
            &mut self,
            device: &wgpu::Device,
            queue: &wgpu::Queue,
            page_size: u32,
            max_layers: u32,
        ) {
            self.mega_atlas = GpuMegaAtlas::new_with_budget(
                device,
                queue,
                &self.atlas_tex_bgl,
                &self.nearest_sampler,
                &self.linear_sampler,
                page_size,
                max_layers,
                true,
            );
            self.icon_to_sheet.clear();
            self.resolved_sheets.clear();
            self.free_sheet_slots.clear();
            self.unresolved_static_indices.clear();
            self.prepared_static_ops.clear();
            self.mp_scratch.prepared_static_units.clear();
            self.mp_scratch.prepared_static_unit_order.clear();
            self.prepared_used_layers.clear();
            self.last_frame_used_layers_mask = 0;
            self.prepared_static_dirty = true;
            self.last_atlas_evictions = self.mega_atlas.evictions();
            self.last_frame_sig = None;
        }
    }

    fn make_solid_sheet(
        path: &str,
        width: u32,
        height: u32,
        rgba_pixel: [u8; 4],
    ) -> crate::scene::DecodedSpriteSheet {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            rgba.extend_from_slice(&rgba_pixel);
        }
        crate::scene::DecodedSpriteSheet {
            path: path.to_string(),
            width,
            height,
            rgba,
            meta: crate::scene::dmi::DmiMetadata {
                width,
                height,
                ..Default::default()
            },
        }
    }

    fn make_two_state_floor_sheet(
        path: &str,
        grass_rgba: [u8; 4],
        stone_rgba: [u8; 4],
    ) -> crate::scene::DecodedSpriteSheet {
        let width = 64u32;
        let height = 32u32;
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let px = if x < 32 { grass_rgba } else { stone_rgba };
                let off = ((y * width + x) * 4) as usize;
                rgba[off..off + 4].copy_from_slice(&px);
            }
        }
        let mut states = HashMap::new();
        states.insert(
            "grass".to_string(),
            crate::scene::dmi::DmiState {
                name: "grass".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        states.insert(
            "stone".to_string(),
            crate::scene::dmi::DmiState {
                name: "stone".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 1,
            },
        );
        crate::scene::DecodedSpriteSheet {
            path: path.to_string(),
            width,
            height,
            rgba,
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states,
                total_frames: 2,
            },
        }
    }

    fn make_oversized_black_mega_dmi(path: &str) -> crate::scene::DecodedSpriteSheet {
        // 256x256 exceeds `max_sprite_dim = 254` on a 256px test atlas, forcing `sliced = true`
        // so individual 32x32 cells upload as 34x34 padded subrects via `ensure_uploaded_subrect`.
        let width = 256u32;
        let height = 256u32;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            rgba.extend_from_slice(&[0, 0, 0, 255]);
        }
        let mut states = HashMap::new();
        for i in 0..60usize {
            states.insert(
                format!("blk_{i}"),
                crate::scene::dmi::DmiState {
                    name: format!("blk_{i}"),
                    dirs: 1,
                    frames: 1,
                    delays: vec![1.0],
                    rewind: false,
                    movement: false,
                    loop_count: 0,
                    first_frame: i,
                },
            );
        }
        states.insert(
            "blk_anim".to_string(),
            crate::scene::dmi::DmiState {
                name: "blk_anim".to_string(),
                dirs: 1,
                frames: 2,
                delays: vec![1.0, 1.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 60,
            },
        );
        crate::scene::DecodedSpriteSheet {
            path: path.to_string(),
            width,
            height,
            rgba,
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states,
                total_frames: 64,
            },
        }
    }

    fn make_tile_atom(id: u64, x: i32, y: i32, icon: &str, state: Option<&str>) -> AtomRow {
        AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: format!("tile_{id}").into(),
            app: Arc::new(App {
                i: Some(icon.to_string()),
                s: state.map(str::to_string),
                p: Some(0),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }
    }

    fn make_offscreen_pad_atom(id: u64, icon: &str) -> AtomRow {
        AtomRow {
            id,
            x: 1,
            y: 1,
            rank: 0,
            name: format!("pad_{id}").into(),
            app: Arc::new(App {
                i: Some(icon.to_string()),
                p: Some(0),
                l: Some(1.0),
                x: Some(500.0),
                y: Some(500.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        }
    }

    #[test]
    fn presentation_decodes_only_downlevel_srgb() {
        use wgpu::TextureFormat::*;
        assert!(needs_srgb_decode(Bgra8UnormSrgb, false));
        assert!(!needs_srgb_decode(Bgra8UnormSrgb, true));
        assert!(!needs_srgb_decode(Bgra8Unorm, false));
    }

    #[test]
    fn downlevel_presentation_roundtrips_srgb_bytes() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        if !gpu.supports_view_formats {
            return;
        }
        let (device, queue) = (&gpu.device, &gpu.queue);
        // Emulate a downlevel source while using the GPU sRGB attachment as a swapchain.
        let mut comp = WgpuCompositor::new_with_capabilities(device, queue, 32, 32, false);
        let surface = create_offscreen_target(device, "test_srgb_swapchain", 32, 32, true);
        let mut enc = device.create_command_encoder(&Default::default());
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &comp.output_target.view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 24. / 255.,
                        g: 64. / 255.,
                        b: 128. / 255.,
                        a: 1.,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        comp.present_to_surface_view(
            device, queue, &mut enc, &surface.egui_view, surface.egui_view_format,
            [32, 32], wgpu::Color::BLACK, &RenderSettings::default(),
        );
        queue.submit(Some(enc.finish()));
        comp.output_target = surface;
        let (_, _, pixels) = comp.readback_output_rgba(device, queue).unwrap();
        assert_eq!(&pixels[..4], &[24, 64, 128, 255]);
    }

    fn test_master(app: App) -> crate::protocol::ScreenObjRow {
        crate::protocol::ScreenObjRow {
            id: 500,
            screen_loc: "CENTER".into(),
            name: "master".into(),
            app: Arc::new(App {
                f: Some(PLANE_MASTER),
                ..app
            }),
        }
    }

    #[test]
    fn master_color_precedes_filters_preserving_transparent_red() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("red.dmi", 32, 32, [255, 0, 0, 255]));
        let mut view = make_3x3_view(vec![make_tile_atom(1, 1, 1, "red.dmi", None)]);
        view.pipeline = true;
        let matrix = |m: [f32; 20]| {
            WireColor::Matrix(
                m.into_iter()
                    .map(crate::protocol::WireColorEntry::Num)
                    .collect(),
            )
        };
        let mut first = [0.; 20];
        first[0] = 1.;
        let mut second = [0.; 20];
        second[1] = 1.;
        second[3] = 1.;
        view.screen.push(test_master(App {
            p: Some(0),
            c: Some(matrix(first)),
            filters: Some(vec![AppearanceFilter {
                filter_type: Some("color".into()),
                color: Some(matrix(second)),
                ..Default::default()
            }]),
            ..Default::default()
        }));
        let (w, h, rgba) = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut CameraFollow::new(false),
            &assets,
            &RenderSettings::default(),
            0.,
            0.,
        );
        let i = (((h / 2) * w + w / 2) * 4) as usize;
        assert_eq!(&rgba[i..i + 4], &[0, 255, 0, 255]);
    }

    #[test]
    fn ultra_white_lightmap_preserves_black_and_neutral_midtones() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::new(16);
        let mut settings = RenderSettings::default();
        settings.apply_preset(GraphicsPreset::Ultra);
        settings.fog_of_war = false;
        assets.insert_sheet(make_solid_sheet("light.dmi", 32, 32, [255; 4]));
        for (rev, c) in [(1, 0u8), (2, 128u8)] {
            let icon = format!("tile{rev}.dmi");
            assets.insert_sheet(make_solid_sheet(&icon, 32, 32, [c, c, c, 255]));
            let mut atoms = vec![];
            for i in 0..9 {
                let (x, y) = (i % 3, i / 3);
                atoms.push(make_tile_atom(1 + i as u64, x, y, &icon, None));
                let mut lamp = make_tile_atom(20 + i as u64, x, y, "light.dmi", None);
                Arc::make_mut(&mut lamp.app).p = Some(15);
                atoms.push(lamp);
            }
            let mut view = make_3x3_view(atoms);
            view.pipeline = true;
            view.sight_turf_opaque = Some("000".into());
            view.screen.push(test_master(App {
                p: Some(15),
                b: Some(4),
                rt: Some("lighting_plane".into()),
                ..Default::default()
            }));
            let (w, h, rgba) = render_and_readback_rgba(
                &gpu,
                &mut comp,
                &view,
                rev,
                &mut CameraFollow::new(false),
                &assets,
                &settings,
                rev as f64,
                0.,
            );
            let i = (((h / 2) * w + w / 2) * 4) as usize;
            for &v in &rgba[i..i + 3] {
                assert!(
                    v.abs_diff(c) <= if c == 0 { 0 } else { 1 },
                    "expected {c}, got {v}"
                );
            }
        }
    }

    #[test]
    fn colored_bounce_is_blocked_by_walls_and_contact_shadows_stay_local() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let comp = WgpuCompositor::new_for_gpu(&gpu, 128, 128);
        let rc = RadianceCascadesPass::new(device, &comp.shader_module, TARGET_FORMAT);
        let source = create_offscreen_target(
            device,
            "matte_surface",
            128,
            128,
            comp.supports_view_formats,
        );
        let light = PointLight2D {
            uv: [0.55, 0.5],
            radius_uv: 0.07,
            color: [1., 0., 0.],
            intensity: 1.,
        };
        let wall = OccluderRect2D {
            x0: 0.46,
            x1: 0.48,
            y0: 0.,
            y1: 1.,
        };
        let render = |gray: f64, walls: &[OccluderRect2D]| {
            let grid =
                build_radiance_scene_grid(None, &CameraFollow::new(false), &[light], walls, 0.);
            let mut enc = device.create_command_encoder(&Default::default());
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &source.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: gray,
                            g: gray,
                            b: gray,
                            a: 1.,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            rc.execute(
                device,
                queue,
                &mut enc,
                &grid,
                &source.view,
                &comp.output_target.view,
                [480.; 2],
                1.,
            );
            queue.submit(Some(enc.finish()));
            let (_, _, px) = comp.readback_output_rgba(device, queue).unwrap();
            let sample = |x: usize| {
                let i = (64 * 128 + x) * 4;
                [px[i], px[i + 1], px[i + 2]]
            };
            (sample(57), sample(20))
        };
        assert_eq!(render(0., &[]).0, [0; 3]);
        let (open, _) = render(128. / 255., &[]);
        let (blocked, away) = render(128. / 255., &[wall]);
        assert!(open[0] > open[1], "open {open:?}");
        assert!(blocked[0].abs_diff(blocked[1]) <= 1, "blocked {blocked:?}");
        assert!(
            blocked[1] < away[1] && away[1] == 128,
            "contact {blocked:?}, far {away:?}"
        );
    }

    #[test]
    fn referenced_nonstar_lighting_only_appears_through_multiply_relay() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("floor.dmi", 32, 32, [80, 120, 160, 255]));
        assets.insert_sheet(make_solid_sheet("lamp.dmi", 32, 32, [128, 128, 128, 255]));
        let mut lamp = make_tile_atom(2, 1, 1, "lamp.dmi", None);
        Arc::make_mut(&mut lamp.app).p = Some(15);
        // The relay is a fullscreen layer on the world plane, anchored at the origin.
        let mut relay = make_tile_atom(3, 0, 0, "", None);
        relay.app = Arc::new(App {
            p: Some(0),
            l: Some(3.),
            rs: Some("lighting_plane".into()),
            b: Some(4),
            ..Default::default()
        });
        let mut view = make_3x3_view(vec![
            make_tile_atom(1, 1, 1, "floor.dmi", None),
            lamp,
            relay,
        ]);
        view.pipeline = true;
        view.screen.push(test_master(App {
            p: Some(15),
            rt: Some("lighting_plane".into()),
            ..Default::default()
        }));
        let (w, h, rgba) = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut CameraFollow::new(false),
            &assets,
            &RenderSettings::default(),
            0.,
            0.,
        );
        let i = (((h / 2) * w + w / 2) * 4) as usize;
        assert_eq!(&rgba[i..i + 4], &[40, 60, 80, 255]);
    }

    fn make_3x3_view(atoms: Vec<AtomRow>) -> DecodedView {
        let mut v = make_test_view(1, 1, atoms, Vec::new());
        v.rx = 1;
        v.ry = 1;
        v.pipeline = false;
        v
    }

    fn render_and_readback_rgba(
        gpu: &crate::render::GpuContext,
        comp: &mut WgpuCompositor,
        view: &DecodedView,
        view_rev: u64,
        cam: &mut CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        now_ms: f64,
        time_ds: f64,
    ) -> (u32, u32, Vec<u8>) {
        cam.on_view(view, now_ms);
        comp.notify_view_revision(view_rev);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test_atlas_eviction_enc"),
            });
        comp.render_scene(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            Some(view),
            cam,
            assets,
            settings,
            DpiScale::new(1.0),
            now_ms,
            time_ds,
        );
        gpu.queue.submit(Some(encoder.finish()));
        comp.readback_output_rgba(&gpu.device, &gpu.queue)
            .expect("readback must succeed")
    }

    fn assert_tile_rect_rgba(
        rgba: &[u8],
        img_w: u32,
        x0: u32,
        y0: u32,
        w: u32,
        h: u32,
        expected: [u8; 4],
        label: &str,
    ) {
        for y in y0..(y0 + h) {
            for x in x0..(x0 + w) {
                let off = ((y * img_w + x) * 4) as usize;
                let px = [rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]];
                assert_eq!(
                    px, expected,
                    "{label}: corrupted pixel at ({x}, {y}) — expected {expected:?}, got {px:?}"
                );
            }
        }
    }

    #[test]
    fn mega_atlas_eviction_during_static_subrect_rebuild_never_corrupts_floor_tiles() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
        // 3-layer 256px atlas: layer 0 pinned fallback + 2 usable layers (1 & 2).
        comp.replace_mega_atlas_for_test(&gpu.device, &gpu.queue, 256, 3);

        let grass = [40u8, 200, 50, 255];
        let stone = [40u8, 100, 220, 255];
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_two_state_floor_sheet(
            "icons/turf/floors.dmi",
            grass,
            stone,
        ));
        // Fills remaining height of pinned layer 0 (4 + 250 = 254 -> leaves only 2px).
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/layer0_pad.dmi",
            254,
            248,
            [90, 90, 90, 255],
        ));
        // Fills remaining width on shelf 0 of layer 1 alongside 64x32 `floors.dmi` (66 + 190 = 256).
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/layer1_shelf0_pad.dmi",
            188,
            32,
            [180, 180, 40, 255],
        ));
        // Fills remaining height of layer 1 below shelf 0 (34 + 212 = 246 -> leaves only 10px).
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/layer1_pad.dmi",
            254,
            210,
            [200, 200, 40, 255],
        ));
        // Fills layer 2 completely (256x256 padded).
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/old_room.dmi",
            254,
            254,
            [200, 40, 200, 255],
        ));
        // Oversized 256x256 pure-black sliced mega-DMI (> max_sprite_dim = 254).
        assets.insert_sheet(make_oversized_black_mega_dmi("icons/obj/black_mega.dmi"));

        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.preset = GraphicsPreset::Ultra;
        settings.fog_of_war = false;
        settings.smooth_camera = false;

        // Frame 1: fill pinned layer 0, fill layer 1 (`floors.dmi` + shelf0/height pads), and fill layer 2 (`old_room.dmi`).
        let v1 = make_3x3_view(vec![
            make_offscreen_pad_atom(10, "icons/turf/layer0_pad.dmi"),
            make_tile_atom(1, 0, 1, "icons/turf/floors.dmi", Some("grass")),
            make_tile_atom(2, 1, 1, "icons/turf/floors.dmi", Some("stone")),
            make_offscreen_pad_atom(11, "icons/turf/layer1_shelf0_pad.dmi"),
            make_offscreen_pad_atom(3, "icons/turf/layer1_pad.dmi"),
            make_offscreen_pad_atom(4, "icons/turf/old_room.dmi"),
        ]);
        let _ = render_and_readback_rgba(&gpu, &mut comp, &v1, 1, &mut cam, &assets, &settings, 0.0, 0.0);
        assert_eq!(
            comp.mega_atlas.peek("icons/turf/floors.dmi").map(|r| r.layer),
            Some(1)
        );
        assert_eq!(
            comp.mega_atlas.peek("icons/turf/old_room.dmi").map(|r| r.layer),
            Some(2)
        );

        // Frame 2: only `old_room.dmi` is visible -> layer 2 gets `last_used_frame = 2` while
        // `floors.dmi` on layer 1 remains older (`last_used_frame = 1`), yet still cached in `icon_to_sheet`.
        let v2 = make_3x3_view(vec![make_tile_atom(
            4,
            2,
            1,
            "icons/turf/old_room.dmi",
            None,
        )]);
        let _ = render_and_readback_rgba(&gpu, &mut comp, &v2, 2, &mut cam, &assets, &settings, 16.0, 0.2);

        // Frame 3: `floors.dmi` (grass + stone) returns alongside sliced `black_mega.dmi#blk_0`.
        // Previously, `rebuild_prepared_static` did not touch `floors.dmi`, so `ensure_uploaded_subrect`
        // evicted layer 1 and wrote a 34x34 black cell directly over `grass` and the left 1px column of
        // `stone`, then swallowed `last_atlas_evictions` permanently until reconnect!
        let v3 = make_3x3_view(vec![
            make_tile_atom(1, 0, 1, "icons/turf/floors.dmi", Some("grass")),
            make_tile_atom(2, 1, 1, "icons/turf/floors.dmi", Some("stone")),
            make_tile_atom(5, 2, 1, "icons/obj/black_mega.dmi", Some("blk_0")),
        ]);
        let (w, h, rgba3) =
            render_and_readback_rgba(&gpu, &mut comp, &v3, 3, &mut cam, &assets, &settings, 32.0, 0.4);
        assert_eq!((w, h), (96, 96));
        assert!(
            comp.mega_atlas.evictions() >= 1,
            "test must exercise a real Mega-Atlas LRU eviction"
        );
        assert_eq!(
            comp.last_atlas_evictions,
            comp.mega_atlas.evictions(),
            "eviction counter must stay synchronized after clean rebuild"
        );
        assert_tile_rect_rgba(&rgba3, w, 0, 32, 32, 32, grass, "Frame 3 grass tile");
        assert_tile_rect_rgba(
            &rgba3,
            w,
            32,
            32,
            32,
            32,
            stone,
            "Frame 3 stone tile (must have zero 1px left-edge black seam)",
        );
        assert_tile_rect_rgba(
            &rgba3,
            w,
            64,
            32,
            32,
            32,
            [0, 0, 0, 255],
            "Frame 3 sliced black_mega cell",
        );

        // Frame 4: steady-state follow-up frame must remain 100% clean.
        let (w4, _, rgba4) =
            render_and_readback_rgba(&gpu, &mut comp, &v3, 3, &mut cam, &assets, &settings, 48.0, 0.6);
        assert_tile_rect_rgba(&rgba4, w4, 0, 32, 32, 32, grass, "Frame 4 grass tile");
        assert_tile_rect_rgba(&rgba4, w4, 32, 32, 32, 32, stone, "Frame 4 stone tile");
    }

    #[test]
    fn mega_atlas_mid_frame_eviction_during_pack_never_corrupts_rendered_sprites() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
        comp.replace_mega_atlas_for_test(&gpu.device, &gpu.queue, 256, 3);

        let grass = [40u8, 200, 50, 255];
        let stone = [40u8, 100, 220, 255];
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_two_state_floor_sheet(
            "icons/turf/floors.dmi",
            grass,
            stone,
        ));
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/layer0_pad.dmi",
            254,
            248,
            [90, 90, 90, 255],
        ));
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/layer1_shelf0_pad.dmi",
            188,
            32,
            [180, 180, 40, 255],
        ));
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/layer1_pad.dmi",
            254,
            210,
            [200, 200, 40, 255],
        ));
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/old_room.dmi",
            254,
            254,
            [200, 40, 200, 255],
        ));
        assets.insert_sheet(make_oversized_black_mega_dmi("icons/obj/black_mega.dmi"));

        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.preset = GraphicsPreset::Ultra;
        settings.fog_of_war = false;
        settings.smooth_camera = false;

        // Case A: Non-overflow mid-pack eviction triggered by animated sliced `blk_anim` inside
        // `pack_frame_sprites` -> `resolve_sprite_cell`.
        let v1 = make_3x3_view(vec![
            make_offscreen_pad_atom(10, "icons/turf/layer0_pad.dmi"),
            make_tile_atom(1, 0, 1, "icons/turf/floors.dmi", Some("grass")),
            make_tile_atom(2, 1, 1, "icons/turf/floors.dmi", Some("stone")),
            make_offscreen_pad_atom(11, "icons/turf/layer1_shelf0_pad.dmi"),
            make_offscreen_pad_atom(3, "icons/turf/layer1_pad.dmi"),
            make_offscreen_pad_atom(4, "icons/turf/old_room.dmi"),
        ]);
        let _ = render_and_readback_rgba(&gpu, &mut comp, &v1, 1, &mut cam, &assets, &settings, 0.0, 0.0);

        let v2 = make_3x3_view(vec![
            make_tile_atom(1, 0, 1, "icons/turf/floors.dmi", Some("grass")),
            make_tile_atom(2, 1, 1, "icons/turf/floors.dmi", Some("stone")),
            // 2-frame oversized sliced state uploads inside `pack_frame_sprites`, NOT `rebuild_prepared_static`!
            make_tile_atom(6, 2, 1, "icons/obj/black_mega.dmi", Some("blk_anim")),
        ]);
        let (w, _, rgba2) =
            render_and_readback_rgba(&gpu, &mut comp, &v2, 2, &mut cam, &assets, &settings, 16.0, 0.0);
        assert!(comp.mega_atlas.evictions() >= 1);
        assert_tile_rect_rgba(&rgba2, w, 0, 32, 32, 32, grass, "Mid-pack grass tile");
        assert_tile_rect_rgba(&rgba2, w, 32, 32, 32, 32, stone, "Mid-pack stone tile");
        assert_tile_rect_rgba(
            &rgba2,
            w,
            64,
            32,
            32,
            32,
            [0, 0, 0, 255],
            "Mid-pack animated black_mega cell",
        );

        // Case B: Pathological single-frame overflow (> max_layers full pages simultaneously) where
        // layer 1 MUST be evicted mid-pack after `floors.dmi` instances were already pushed.
        // The hard generation safety net must never allow black texels from `blk_anim` to bleed
        // onto `grass` or `stone` tiles!
        comp.replace_mega_atlas_for_test(&gpu.device, &gpu.queue, 256, 3);
        let v_overflow = make_3x3_view(vec![
            make_offscreen_pad_atom(10, "icons/turf/layer0_pad.dmi"),
            make_tile_atom(1, 0, 1, "icons/turf/floors.dmi", Some("grass")),
            make_tile_atom(2, 1, 1, "icons/turf/floors.dmi", Some("stone")),
            make_offscreen_pad_atom(11, "icons/turf/layer1_shelf0_pad.dmi"),
            make_offscreen_pad_atom(3, "icons/turf/layer1_pad.dmi"),
            make_offscreen_pad_atom(4, "icons/turf/old_room.dmi"),
            make_tile_atom(6, 2, 1, "icons/obj/black_mega.dmi", Some("blk_anim")),
        ]);
        let (wo, _, rgba_over) = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &v_overflow,
            10,
            &mut cam,
            &assets,
            &settings,
            32.0,
            0.0,
        );
        assert!(comp.mega_atlas.evictions() >= 1);
        assert!(
            !comp.has_stale_packed_instance(),
            "no stale instance referencing an evicted atlas generation may reach GPU submission"
        );
        // Zero pure-black `(0, 0, 0, 255)` foreign texels may appear inside `grass` or `stone` tiles!
        for y in 32..64u32 {
            for x in 0..64u32 {
                let off = ((y * wo + x) * 4) as usize;
                let px = [
                    rgba_over[off],
                    rgba_over[off + 1],
                    rgba_over[off + 2],
                    rgba_over[off + 3],
                ];
                assert_ne!(
                    px,
                    [0, 0, 0, 255],
                    "foreign black sprite texel leaked onto floor tile at ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn invalidate_assets_purges_mega_atlas_entries_for_hot_reload() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
        let assets = AssetManager::new(16);
        let red = [220u8, 30, 30, 255];
        let cyan = [20u8, 210, 230, 255];
        assets.insert_sheet(make_solid_sheet("icons/turf/hot.dmi", 32, 32, red));

        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.preset = GraphicsPreset::Ultra;
        settings.fog_of_war = false;
        settings.smooth_camera = false;
        let view = make_3x3_view(vec![make_tile_atom(1, 1, 1, "icons/turf/hot.dmi", None)]);

        let (w, _, rgba1) =
            render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 0.0, 0.0);
        assert_tile_rect_rgba(&rgba1, w, 32, 32, 32, 32, red, "Initial hot-reload tile");

        // Replace asset bytes under the SAME path & invoke `invalidate_assets()`.
        assets.insert_sheet(make_solid_sheet("icons/turf/hot.dmi", 32, 32, cyan));
        comp.invalidate_assets();
        let (w2, _, rgba2) =
            render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 16.0, 0.2);
        assert_tile_rect_rgba(&rgba2, w2, 32, 32, 32, 32, cyan, "Post-reload tile must show new cyan pixels");
    }

    #[test]
    fn side_map_unified_static_dynamic_merge_preserves_robotics_lab_plasteel_and_groups() {
        use crate::protocol::{AnimStep, AnimTrack};

        let mk_atom = |id: u64, x: i32, y: i32, rank: u8, app: App| AtomRow {
            id,
            x,
            y,
            rank,
            name: format!("atom_{id}").into(),
            app: Arc::new(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };

        let drop_track = || {
            Some(vec![AnimTrack {
                s: 1.0,
                l: Some(1),
                st: vec![AnimStep {
                    t: 2.0,
                    e: 0,
                    f: None,
                    v: vec![json!(["y", 10.0, 0.0])],
                }],
                parallel: None,
                mode: None,
            }])
        };

        // Static Robotics Lab column (177, 120..123) + KEEP_TOGETHER mob with nested filtered group +
        // unrelated southern column (180, 118..110).
        let static_atoms = vec![
            mk_atom(1, 177, 123, 1, App { i: Some("t.dmi".into()), s: Some("table_123".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
            mk_atom(2, 177, 123, 2, App {
                i: Some("h.dmi".into()),
                s: Some("mob_body".into()),
                p: Some(-4),
                l: Some(4.0),
                f: Some(32), // KEEP_TOGETHER
                a: Some(200.0), // opens group anchor
                o: Some(vec![
                    App {
                        i: Some("h.dmi".into()),
                        s: Some("mob_hat".into()),
                        l: Some(-180.0),
                        f: Some(32),
                        a: Some(200.0), // opens nested child group
                        o: Some(vec![App {
                            i: Some("h.dmi".into()),
                            s: Some("mob_badge".into()),
                            l: Some(-170.0),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    },
                    App {
                        i: Some("h.dmi".into()),
                        s: Some("mob_hair".into()),
                        l: Some(-160.0),
                        ..Default::default()
                    },
                ]),
                ..Default::default()
            }),
            mk_atom(3, 177, 122, 1, App { i: Some("t.dmi".into()), s: Some("table_122".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
            mk_atom(4, 177, 121, 1, App { i: Some("t.dmi".into()), s: Some("table_121".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
            mk_atom(5, 177, 121, 1, App { i: Some("i.dmi".into()), s: Some("prox_121".into()), p: Some(-4), l: Some(3.0), y: Some(4.0), ..Default::default() }),
            mk_atom(6, 177, 120, 1, App { i: Some("t.dmi".into()), s: Some("table_120".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
            mk_atom(7, 177, 120, 1, App { i: Some("i.dmi".into()), s: Some("sniffer_120".into()), p: Some(-4), l: Some(2.9), y: Some(5.0), ..Default::default() }),
            mk_atom(8, 180, 118, 1, App { i: Some("t.dmi".into()), s: Some("other_118".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
            mk_atom(9, 180, 110, 1, App { i: Some("t.dmi".into()), s: Some("other_110".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
        ];

        // Dynamic dropped items (TG13 `do_drop_animation` leaves finished `an` track forever!).
        let dyn_atoms = vec![
            mk_atom(10, 177, 120, 1, App { i: Some("i.dmi".into()), s: Some("plasteel_120".into()), p: Some(-4), l: Some(3.0), an: drop_track(), ..Default::default() }),
            mk_atom(11, 177, 122, 1, App { i: Some("i.dmi".into()), s: Some("item_122".into()), p: Some(-4), l: Some(3.0), y: Some(-6.0), an: drop_track(), ..Default::default() }),
        ];

        let mut static_ops = Vec::new();
        let mut mt = Vec::new();
        let mut seq = 1u64;
        for a in &static_atoms {
            flatten_atom_with_side_map(a, &mut static_ops, &mut mt, &mut seq, None, None, true);
        }
        let ordered_static = order_grouped_ops_baseline(static_ops);
        let mut static_keys = Vec::new();
        compute_root_sort_keys(&ordered_static, &mut static_keys);

        let prepared: Vec<PreparedStaticOp> = ordered_static
            .iter()
            .enumerate()
            .map(|(i, op)| {
                let overlap_key = draw_op_overlap_key(op, 0.0);
                let kind = if op.group_anchor {
                    PreparedStaticKind::GroupAnchor {
                        cached_op_idx: i,
                        gid: op.group.unwrap(),
                        parent_group: op.parent_group,
                        id: op.id,
                        tx: op.tx,
                        ty: op.ty,
                        px: op.px,
                        py: op.py,
                        abs: op.abs,
                        alpha: op.alpha,
                        blend: op.blend,
                        composed_cm: None,
                        transform: op.transform,
                        filters: Vec::new(),
                        target: None,
                        icon_size: None,
                    }
                } else {
                    PreparedStaticKind::Sprite {
                        cached_op_idx: i,
                        id: op.id,
                        icon: Arc::from(op.icon.as_str()),
                        state: Arc::from(op.state.as_str()),
                        dir: op.dir,
                        tx: op.tx,
                        ty: op.ty,
                        px: op.px,
                        py: op.py,
                        abs: op.abs,
                        affine_abcd: [1.0, 0.0, 0.0, 1.0],
                        affine_cf: [0.0, 0.0],
                        tint_rgba: u32::MAX,
                        color_matrix: None,
                        atlas_layer: 0,
                        atlas_gen: 0,
                        static_uv: [0.0, 0.0, 1.0, 1.0],
                        size: [32.0, 32.0],
                        alpha_bits: 1.0f32.to_bits(),
                        blend_bucket: 0,
                        group: op.group,
                        target: None,
                        dmi_anim: None,
                        has_movement_state: false,
                        has_finite_loop: false,
                        oversized_sheet: false,
                    }
                };
                PreparedStaticOp {
                    plane: op.plane,
                    sort_key: static_keys[i],
                    overlap_key,
                    kind,
                }
            })
            .collect();

        let mut anim = AnimationState::new();
        anim.set_world_time(100.0); // finished track (`1.0 + 2.0 <= 100.0`)
        let anim_ctx = FlattenAnimCtx {
            world_time: 100.0,
            now_sec: 10.0,
            anim: &anim,
        };
        let mut dyn_ops = Vec::new();
        for a in &dyn_atoms {
            flatten_atom_with_side_map_glide(a, &mut dyn_ops, &mut mt, &mut seq, None, Some(anim_ctx), true, 0.0);
        }
        let ordered_dyn = order_grouped_ops_baseline(dyn_ops);
        let mut dyn_keys = Vec::new();
        compute_root_sort_keys(&ordered_dyn, &mut dyn_keys);

        let cam = CameraFollow::new(false);
        let mut static_units = Vec::new();
        let mut dyn_units = Vec::new();
        let mut merged = Vec::new();
        extract_prepared_static_units(&prepared, &mut static_units);
        extract_dyn_units(&ordered_dyn, &dyn_keys, &cam, 0.0, &mut dyn_units);
        merge_side_map_units(&static_units, &dyn_units, &mut merged);

        let mut expanded: Vec<String> = Vec::new();
        for unit in &merged {
            match unit.source {
                MergeUnitSource::Static(s, e) => {
                    for op in &prepared[s..e] {
                        match &op.kind {
                            PreparedStaticKind::GroupAnchor { gid, .. } => {
                                expanded.push(format!("anchor:{gid}"));
                            }
                            PreparedStaticKind::Sprite { state, .. } => {
                                expanded.push(state.as_ref().to_owned());
                            }
                            PreparedStaticKind::Relay { .. } => expanded.push("relay".into()),
                            PreparedStaticKind::PendingSprite { .. }
                            | PreparedStaticKind::Empty { .. } => {}
                        }
                    }
                }
                MergeUnitSource::Dynamic(s, e) => {
                    for op in &ordered_dyn[s..e] {
                        if op.group_anchor {
                            expanded.push(format!("anchor:{}", op.group.unwrap_or(0)));
                        } else {
                            expanded.push(op.state.clone());
                        }
                    }
                }
            }
        }

        let pos = |name: &str| {
            expanded
                .iter()
                .position(|s| s == name)
                .unwrap_or_else(|| panic!("missing {name} in {expanded:?}"))
        };
        assert!(
            pos("table_120") < pos("plasteel_120"),
            "dynamic plasteel_120 must draw AFTER static table_120, got {expanded:?}"
        );
        assert!(
            pos("table_122") < pos("item_122") && pos("table_121") < pos("item_122"),
            "dynamic item_122(py=-6) must draw AFTER both table_122 and table_121, got {expanded:?}"
        );
        assert!(
            pos("plasteel_120") < pos("other_118") && pos("other_118") < pos("other_110"),
            "table_120/plasteel_120 must stay ahead of southern rows, got {expanded:?}"
        );

        // Verify the KEEP_TOGETHER mob & its nested child group stayed 100% contiguous.
        let mob_body_pos = pos("mob_body");
        let mob_hat_pos = pos("mob_hat");
        let mob_badge_pos = pos("mob_badge");
        let mob_hair_pos = pos("mob_hair");
        let min_m = mob_body_pos.min(mob_hat_pos).min(mob_badge_pos).min(mob_hair_pos);
        let max_m = mob_body_pos.max(mob_hat_pos).max(mob_badge_pos).max(mob_hair_pos);
        // Span covers: mob_body + nested anchor + mob_hat + mob_badge + mob_hair (5 contiguous slots).
        assert_eq!(
            max_m - min_m,
            4,
            "nested KEEP_TOGETHER mob group must remain contiguous, got {expanded:?}"
        );
        assert!(
            expanded[min_m - 1].starts_with("anchor:"),
            "outer KEEP_TOGETHER anchor must immediately precede its members, got {expanded:?}"
        );
    }

    #[test]
    fn side_map_compositor_renders_dynamic_dropped_plasteel_above_table_in_robotics_lab_column() {
        use crate::protocol::{AnimStep, AnimTrack};

        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        // 5x5 tile viewport (160x160) centered at (177, 121): rows 119..=123.
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        comp.set_map_format(Some(SIDE_MAP));

        let table_col = [70u8, 80, 95, 255];
        let prox_col = [200u8, 60, 60, 255];
        let sniffer_col = [80u8, 190, 80, 255];
        let plasteel_col = [235u8, 220, 45, 255];
        let item122_col = [45u8, 210, 240, 255];

        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("icons/obj/table.dmi", 32, 32, table_col));
        assets.insert_sheet(make_solid_sheet("icons/obj/prox.dmi", 32, 32, prox_col));
        assets.insert_sheet(make_solid_sheet("icons/obj/sniffer.dmi", 32, 32, sniffer_col));
        assets.insert_sheet(make_solid_sheet("icons/obj/plasteel.dmi", 32, 32, plasteel_col));
        assets.insert_sheet(make_solid_sheet("icons/obj/item122.dmi", 32, 32, item122_col));

        let mk_atom = |id: u64, x: i32, y: i32, app: App| AtomRow {
            id,
            x,
            y,
            rank: 1,
            name: format!("atom_{id}").into(),
            app: Arc::new(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let drop_track = || {
            Some(vec![AnimTrack {
                s: 1.0,
                l: Some(1),
                st: vec![AnimStep {
                    t: 2.0,
                    e: 0,
                    f: None,
                    v: vec![json!(["y", 10.0, 0.0])],
                }],
                parallel: None,
                mode: None,
            }])
        };

        let mut view = make_test_view(
            177,
            121,
            vec![
                mk_atom(1, 177, 123, App { i: Some("icons/obj/table.dmi".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
                mk_atom(2, 177, 122, App { i: Some("icons/obj/table.dmi".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
                mk_atom(3, 177, 122, App { i: Some("icons/obj/item122.dmi".into()), p: Some(-4), l: Some(3.0), y: Some(-6.0), an: drop_track(), ..Default::default() }),
                mk_atom(4, 177, 121, App { i: Some("icons/obj/table.dmi".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
                mk_atom(5, 177, 121, App { i: Some("icons/obj/prox.dmi".into()), p: Some(-4), l: Some(3.0), x: Some(14.0), y: Some(4.0), ..Default::default() }),
                mk_atom(6, 177, 120, App { i: Some("icons/obj/table.dmi".into()), p: Some(-4), l: Some(2.8), ..Default::default() }),
                mk_atom(7, 177, 120, App { i: Some("icons/obj/sniffer.dmi".into()), p: Some(-4), l: Some(2.9), y: Some(5.0), ..Default::default() }),
                mk_atom(8, 177, 120, App { i: Some("icons/obj/plasteel.dmi".into()), p: Some(-4), l: Some(3.0), an: drop_track(), ..Default::default() }),
            ],
            Vec::new(),
        );
        view.rx = 2;
        view.ry = 2;
        view.mob_id = None;
        view.eye_id = None;
        view.pipeline = false;
        view.wt = Some(100.0);

        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.preset = GraphicsPreset::Ultra;
        settings.fog_of_war = false;
        settings.smooth_camera = false;

        let (w, h, rgba) =
            render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 0.0, 100.0);
        assert_eq!((w, h), (160, 160));
        assert_eq!(
            comp.cached_dynamic_atoms.len(),
            2,
            "plasteel_120 and item_122 must both route through the dynamic stream"
        );

        // Tile (177, 120) maps to x=64..96, y=96..128 (top-down). Plasteel must draw ABOVE table_120!
        let px_at = |x: u32, y: u32| -> [u8; 4] {
            let off = ((y * w + x) * 4) as usize;
            [rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]]
        };
        assert_eq!(
            px_at(70, 112),
            plasteel_col,
            "dropped dynamic plasteel on (177, 120) must render ABOVE table_120"
        );
        // Tile (177, 122) item with pixel_y=-6 overhangs y=64..70 of tile (177, 121);
        // at x=70 (left of prox_121 at x>=78), item122 must render ABOVE table_121!
        assert_eq!(
            px_at(70, 66),
            item122_col,
            "dynamic item_122(pixel_y=-6) overhang must render ABOVE table_121"
        );
    }

    #[test]
    fn can_skip_present_skips_between_dmi_animation_frames_and_wakes_on_frame_advance() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);

        // 2-frame looping DMI (5 ds per frame = 2 Hz): frame 0 in [0, 5), frame 1 in [5, 10).
        let mut rgba = vec![0u8; 64 * 32 * 4];
        for y in 0..32usize {
            for x in 0..32usize {
                let off0 = (y * 64 + x) * 4;
                rgba[off0..off0 + 4].copy_from_slice(&[220, 40, 40, 255]);
                let off1 = (y * 64 + (x + 32)) * 4;
                rgba[off1..off1 + 4].copy_from_slice(&[40, 220, 40, 255]);
            }
        }
        let mut states = HashMap::new();
        states.insert(
            "blink".to_string(),
            crate::scene::DmiState {
                name: "blink".to_string(),
                dirs: 1,
                frames: 2,
                delays: vec![5.0, 5.0],
                loop_count: 0,
                rewind: false,
                movement: false,
                first_frame: 0,
            },
        );
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "icons/obj/blink.dmi".to_string(),
            width: 64,
            height: 32,
            rgba,
            meta: crate::scene::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states,
                total_frames: 2,
            },
        });

        let view = make_test_view(
            10,
            10,
            vec![AtomRow {
                id: 1,
                x: 10,
                y: 10,
                rank: 0,
                name: "blinker".into(),
                app: Arc::new(App {
                    i: Some("icons/obj/blink.dmi".into()),
                    s: Some("blink".into()),
                    p: Some(0),
                    l: Some(2.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            }],
            Vec::new(),
        );
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;
        let extras = SceneExtras::default();
        let dpi = DpiScale::new(1.0);

        // Render initial frame at time_ds = 1.0 (frame 0).
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 100.0, 1.0);
        assert!(
            !comp.prepared_dmi_anim_indices.is_empty(),
            "looping animated DMI must be tracked in prepared_dmi_anim_indices"
        );
        // Same DMI frame (time_ds = 2.5 and 4.9 -> still frame 0): present MUST skip!
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 250.0, 2.5, dpi),
            "static map with looping animated DMI must skip redundant presents within the same frame"
        );
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 490.0, 4.9, dpi),
            "must still skip right up to frame boundary"
        );
        // Frame advances to frame 1 at time_ds = 5.1: present MUST NOT skip!
        assert!(
            !comp.can_skip_present(&cam, &assets, &settings, &extras, 510.0, 5.1, dpi),
            "must wake immediately when the animated DMI advances to its next frame"
        );
        // Render frame 1 at time_ds = 5.1, then verify skipping resumes at time_ds = 6.5.
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 510.0, 5.1);
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 650.0, 6.5, dpi),
            "must resume skipping after rendering the new DMI frame"
        );
    }

    #[test]
    fn can_skip_present_engages_after_finite_animate_track_settles() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("icons/obj/box.dmi", 32, 32, [180, 120, 60, 255]));

        let track = Some(vec![crate::protocol::AnimTrack {
            s: 10.0,
            l: Some(1),
            st: vec![crate::protocol::AnimStep {
                t: 2.0,
                e: 0,
                f: None,
                v: vec![json!(["x", 0.0, 8.0])],
            }],
            parallel: None,
            mode: None,
        }]);
        let mut view = make_test_view(
            10,
            10,
            vec![AtomRow {
                id: 1,
                x: 10,
                y: 10,
                rank: 1,
                name: "sliding_box".into(),
                app: Arc::new(App {
                    i: Some("icons/obj/box.dmi".into()),
                    p: Some(0),
                    l: Some(2.0),
                    an: track,
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            }],
            Vec::new(),
        );
        view.wt = Some(10.5);
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;
        let extras = SceneExtras::default();
        let dpi = DpiScale::new(1.0);

        // Mid-animation (wt = 10.5 < end 12.0): must NOT skip present.
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 1050.0, 10.5);
        assert!(
            !comp.can_skip_present(&cam, &assets, &settings, &extras, 1100.0, 11.0, dpi),
            "active animate() track must prevent idle skipping"
        );

        // Advance past track end (wt = 13.0 > 12.0), render settled frame, then skip must engage!
        view.wt = Some(13.0);
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 2, &mut cam, &assets, &settings, 1300.0, 13.0);
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 1350.0, 13.5, dpi),
            "once finite animate() track settles and renders its final frame, idle skipping must engage"
        );
    }

    #[test]
    fn plane_target_caps_and_slot_budget_stay_strictly_bounded() {
        assert_eq!(max_plane_targets_for_tier(GpuMemoryTier::Low), 24);
        assert_eq!(max_plane_targets_for_tier(GpuMemoryTier::Standard), 28);
        assert_eq!(max_plane_targets_for_tier(GpuMemoryTier::High), 36);
        assert_eq!(MAX_PLANE_TARGETS_HARD_CEILING, 48);

        for tier in [GpuMemoryTier::Low, GpuMemoryTier::Standard, GpuMemoryTier::High] {
            for has_raw_light in [false, true] {
                let budget = PlaneSlotBudget::for_tier(tier, has_raw_light, 2);
                let min_scratch = 2 + 3 + usize::from(has_raw_light);
                assert_eq!(budget.hard_ceiling, MAX_PLANE_TARGETS_HARD_CEILING);
                assert_eq!(budget.max_plane_slot_end, MAX_PLANE_TARGETS_HARD_CEILING - min_scratch);
                assert_eq!(budget.reserved_depth, 2);
                assert!(budget.max_sprite_slot_end <= budget.max_plane_slot_end);

                // Even at maximum core plane pressure, total_slots stays <= hard_ceiling with zero OOB.
                let (depth_at_max, total_at_max) =
                    budget.finalize(budget.max_plane_slot_end, 16, DISCRETE_GPU_MAX_GROUP_DEPTH);
                assert!(
                    total_at_max <= MAX_PLANE_TARGETS_HARD_CEILING,
                    "total_slots={total_at_max} exceeded hard ceiling={MAX_PLANE_TARGETS_HARD_CEILING} (tier={tier:?})"
                );
                assert!(
                    budget.max_plane_slot_end + 2 + (depth_at_max + 1) * 3 + budget.raw_light_extra
                        <= total_at_max
                );

                // When core planes exceed the tier soft cap but still have room under the hard ceiling,
                // depth_cap >= 2 is ALWAYS preserved so nested filters inside KEEP_TOGETHER mobs never drop.
                let heavy_core_slots = budget.max_slots.saturating_sub(2);
                let (depth_heavy, total_heavy) =
                    budget.finalize(heavy_core_slots, 4, DISCRETE_GPU_MAX_GROUP_DEPTH);
                assert!(
                    depth_heavy >= 2,
                    "expected depth_cap >= 2 for heavy core planes (tier={tier:?}, raw_light={has_raw_light})"
                );
                assert!(total_heavy <= MAX_PLANE_TARGETS_HARD_CEILING);
                assert!(
                    heavy_core_slots + 2 + (depth_heavy + 1) * 3 + budget.raw_light_extra
                        <= total_heavy
                );

                // Under normal demand within soft cap, total_slots stays within tier soft cap.
                let (depth_normal, total_normal) =
                    budget.finalize(budget.max_sprite_slot_end, 16, DISCRETE_GPU_MAX_GROUP_DEPTH);
                assert!(depth_normal >= 2);
                assert!(
                    total_normal <= budget.max_slots,
                    "normal total_slots={total_normal} exceeded soft cap={} (tier={tier:?})",
                    budget.max_slots
                );
            }
        }
    }

    #[test]
    fn tianguan_full_plane_dag_drops_zero_core_planes_across_all_tiers() {
        const EMISSIVE: i32 = -46;
        const SPACE: i32 = -45;
        const PARALLAX: i32 = -44;
        const FLOOR: i32 = -43;
        const WALL: i32 = -42;
        const GAME: i32 = -41;
        const ABOVE_GAME: i32 = -40;
        const RENDER_PLANE_GAME_WORLD: i32 = -35;
        const LIGHTING: i32 = -30;
        const O_LIGHT: i32 = -29;
        const R_TURF_LIGHT: i32 = -25;
        const R_EMISSIVE: i32 = -24;
        const R_BLOOM_MASK: i32 = -23;
        const R_BLOOM: i32 = -22;
        const R_SPEC_MASK: i32 = -21;
        const R_UNLIT: i32 = -20;
        const R_O_LIGHT: i32 = -19;
        const R_LIGHTING: i32 = -18;
        const R_LIGHT_MASK: i32 = -17;
        const R_SPEC: i32 = -16;
        const HUD: i32 = 10;
        const ABOVE_HUD: i32 = 11;
        const R_GAME: i32 = 20;
        const R_NON_GAME: i32 = 21;
        const R_MASTER: i32 = 22;

        let planes: &[(i32, Option<&str>, &[i32])] = &[
            (EMISSIVE, Some("*EMISSIVE"), &[]),
            (SPACE, Some("*SPACE"), &[]),
            (PARALLAX, Some("*PARALLAX"), &[]),
            (FLOOR, Some("*FLOOR"), &[]),
            (WALL, Some("*WALL"), &[]),
            (GAME, Some("*GAME"), &[]),
            (ABOVE_GAME, Some("*ABOVE_GAME"), &[]),
            (
                RENDER_PLANE_GAME_WORLD,
                Some("*RENDER_PLANE_GAME_WORLD"),
                &[SPACE, PARALLAX, FLOOR, WALL, GAME, ABOVE_GAME],
            ),
            (LIGHTING, Some("*LIGHTING"), &[]),
            (O_LIGHT, Some("*O_LIGHT"), &[]),
            (R_TURF_LIGHT, Some("*R_TURF_LIGHT"), &[FLOOR, LIGHTING]),
            (R_EMISSIVE, Some("*R_EMISSIVE"), &[EMISSIVE]),
            (R_BLOOM_MASK, Some("*R_BLOOM_MASK"), &[R_EMISSIVE]),
            (R_BLOOM, Some("*R_BLOOM"), &[R_EMISSIVE, R_BLOOM_MASK]),
            (R_SPEC_MASK, Some("*R_SPEC_MASK"), &[R_EMISSIVE]),
            (
                R_UNLIT,
                Some("*RENDER_PLANE_UNLIT_GAME"),
                &[RENDER_PLANE_GAME_WORLD],
            ),
            (R_O_LIGHT, Some("*R_O_LIGHT"), &[O_LIGHT]),
            (
                R_LIGHTING,
                Some("*RENDER_PLANE_LIGHTING"),
                &[LIGHTING, R_TURF_LIGHT, R_EMISSIVE, R_O_LIGHT],
            ),
            (R_LIGHT_MASK, Some("*R_LIGHT_MASK"), &[R_LIGHTING]),
            (
                R_SPEC,
                Some("*R_SPEC"),
                &[RENDER_PLANE_GAME_WORLD, R_SPEC_MASK, R_LIGHTING],
            ),
            (HUD, Some("*HUD"), &[]),
            (ABOVE_HUD, Some("*ABOVE_HUD"), &[]),
            (
                R_GAME,
                Some("*RENDER_PLANE_GAME"),
                &[
                    RENDER_PLANE_GAME_WORLD,
                    R_UNLIT,
                    R_LIGHTING,
                    R_LIGHT_MASK,
                    R_BLOOM,
                    R_SPEC,
                ],
            ),
            (R_NON_GAME, Some("*R_NON_GAME"), &[HUD, ABOVE_HUD]),
            (R_MASTER, None, &[R_GAME, R_NON_GAME]),
        ];
        assert_eq!(planes.len(), 25);

        let mut masters: HashMap<i32, Arc<PlaneMasterInfo>> = HashMap::new();
        let mut plane_items: HashMap<i32, Vec<PlaneDrawItem>> = HashMap::new();
        let mut target_names: HashMap<i32, String> = HashMap::new();
        for &(pid, rt, _) in planes {
            if let Some(name) = rt {
                target_names.insert(pid, name.to_string());
            }
            masters.insert(
                pid,
                Arc::new(PlaneMasterInfo {
                    plane_id: pid,
                    render_target: rt.map(str::to_string),
                    blend_mode: 0,
                    alpha: 1.0,
                    color: None,
                    transform: None,
                    filters: Vec::new(),
                }),
            );
        }
        for &(pid, _, deps) in planes {
            let mut items = Vec::new();
            if deps.is_empty() {
                items.push(PlaneDrawItem::Sprites {
                    blend_bucket: 0,
                    range: 0..1,
                });
            } else {
                for &dep in deps {
                    items.push(build_relay_draw_item(
                        target_names[&dep].clone(),
                        0,
                        1.0,
                        None,
                        [0.0, 0.0],
                        None,
                        [480.0, 480.0],
                    ));
                }
            }
            plane_items.insert(pid, items);
        }

        for tier in [GpuMemoryTier::Low, GpuMemoryTier::Standard, GpuMemoryTier::High] {
            let max_group_depth = if tier == GpuMemoryTier::Low {
                IGPU_MAX_GROUP_DEPTH
            } else {
                DISCRETE_GPU_MAX_GROUP_DEPTH
            };
            for has_raw_light in [false, true] {
                for use_world_hud_split in [false, true] {
                    let mut mp = MultiPlaneScratch::default();
                    for &(pid, rt, deps) in planes {
                        mp.all_planes.insert(pid);
                        if let Some(name) = rt {
                            mp.target_to_plane.insert(name.to_string(), pid);
                        }
                        mp.deps_of.insert(pid, deps.to_vec());
                    }

                    // Backward reachability BFS from visible root `R_MASTER`.
                    mp.live.insert(R_MASTER);
                    mp.bfs.push_back(R_MASTER);
                    while let Some(pid) = mp.bfs.pop_front() {
                        if let Some(deps) = mp.deps_of.get(&pid) {
                            for &dep in deps {
                                mp.referenced_targets.insert(dep);
                                if mp.live.insert(dep) {
                                    mp.bfs.push_back(dep);
                                }
                            }
                        }
                    }
                    assert_eq!(mp.live.len(), 25);
                    assert_eq!(mp.referenced_targets.len(), 24);

                    planes::toposort_plane_dag(&mut mp, &masters);
                    assert_eq!(mp.order.len(), 25);

                    // Verify topological validity (every dependency executes before its consumer).
                    let order_pos: HashMap<i32, usize> = mp
                        .order
                        .iter()
                        .enumerate()
                        .map(|(i, &p)| (p, i))
                        .collect();
                    for &(pid, _, deps) in planes {
                        for &dep in deps {
                            assert!(
                                order_pos[&dep] < order_pos[&pid],
                                "dependency {dep} must precede consumer {pid} in Kahn order"
                            );
                        }
                    }

                    let mut world_order: Vec<i32> = mp
                        .order
                        .iter()
                        .copied()
                        .filter(|p| mp.referenced_targets.contains(p))
                        .collect();
                    world_order.push(R_MASTER);
                    let hud_order: Vec<i32> = Vec::new();

                    mp.prod_pos.clear();
                    for (pos, &pid) in world_order.iter().enumerate() {
                        mp.prod_pos.entry(pid).or_insert(pos);
                    }
                    mp.last_use.clear();
                    for (pos, &pid) in world_order.iter().enumerate() {
                        if let Some(deps) = mp.deps_of.get(&pid) {
                            for &dep in deps {
                                let e = mp.last_use.entry(dep).or_insert(pos);
                                if pos > *e {
                                    *e = pos;
                                }
                            }
                        }
                    }
                    if has_raw_light {
                        let gi_end = mp.prod_pos[&R_GAME];
                        for extra in [R_LIGHTING, R_EMISSIVE] {
                            let e = mp.last_use.entry(extra).or_insert(gi_end);
                            if gi_end > *e {
                                *e = gi_end;
                            }
                        }
                    }

                    let budget =
                        PlaneSlotBudget::for_tier(tier, has_raw_light, 3usize.min(max_group_depth));
                    let scratch_base = planes::assign_referenced_plane_slots(
                        &mut mp,
                        &world_order,
                        &hud_order,
                        &plane_items,
                        &masters,
                        use_world_hud_split,
                        budget,
                    );
                    let (depth_cap, total_slots) = budget.finalize(scratch_base, 3, max_group_depth);

                    // ZERO core planes may be dropped on ANY memory tier!
                    assert_eq!(
                        mp.target_slot_map.len(),
                        mp.referenced_targets.len(),
                        "dropped core planes on tier={tier:?} raw_light={has_raw_light} split={use_world_hud_split}"
                    );

                    // Core gameplay plates must all hold valid distinct slots at R_GAME consumption.
                    let s_world = mp.target_slot_map[&RENDER_PLANE_GAME_WORLD];
                    let s_unlit = mp.target_slot_map[&R_UNLIT];
                    let s_light = mp.target_slot_map[&R_LIGHTING];
                    let s_game = mp.target_slot_map[&R_GAME];
                    let distinct_core: HashSet<usize> = [s_world, s_unlit, s_light, s_game].into_iter().collect();
                    assert_eq!(
                        distinct_core.len(),
                        4,
                        "GAME_WORLD({s_world}), UNLIT({s_unlit}), LIGHTING({s_light}), R_GAME({s_game}) must hold distinct live slots"
                    );

                    // No two simultaneously live planes may ever alias the same texture slot.
                    let assigned: Vec<(i32, usize)> = mp
                        .target_slot_map
                        .iter()
                        .map(|(&p, &s)| (p, s))
                        .collect();
                    for i in 0..assigned.len() {
                        let (pa, sa) = assigned[i];
                        assert!(sa < scratch_base && sa < total_slots);
                        let (a_start, a_end) = (mp.prod_pos[&pa], mp.last_use[&pa]);
                        for &(pb, sb) in &assigned[i + 1..] {
                            let (b_start, b_end) = (mp.prod_pos[&pb], mp.last_use[&pb]);
                            if a_start <= b_end && b_start <= a_end {
                                assert_ne!(
                                    sa, sb,
                                    "overlapping planes {pa} [{a_start}..={a_end}] and {pb} [{b_start}..={b_end}] aliased slot {sa}"
                                );
                            }
                        }
                    }

                    // Slot 0 reclamation check: reused when !use_world_hud_split, reserved otherwise.
                    let uses_slot_0 = mp.target_slot_map.values().any(|&s| s == 0);
                    assert_eq!(
                        uses_slot_0, !use_world_hud_split,
                        "slot 0 reclamation mismatch for use_world_hud_split={use_world_hud_split}"
                    );

                    // Group depth >= 2 and strict OOB safety on every tier!
                    assert!(
                        depth_cap >= 2,
                        "expected depth_cap >= 2 on tier={tier:?} (got {depth_cap})"
                    );
                    assert!(total_slots <= MAX_PLANE_TARGETS_HARD_CEILING);
                    assert!(
                        scratch_base + 2 + (depth_cap + 1) * 3 + budget.raw_light_extra
                            <= total_slots
                    );
                    // Dependency-freeing Kahn tie-breaking keeps peak live slots compact.
                    let peak_live = scratch_base - usize::from(use_world_hud_split);
                    assert!(
                        peak_live <= 14,
                        "expected Kahn dependency-freeing order to keep peak_live <= 14 (got {peak_live})"
                    );
                }
            }
        }
    }

    #[test]
    fn low_tier_tianguan_dag_executes_depth_2_displace_filter_inside_keep_together_mob() {
        // Pure slot-budget check for the exact FB-281 failure window (`GpuMemoryTier::Low`,
        // `scratch_base >= 13`, e.g. 25-plane TianGuan13 DAG + sunglasses extra active plane).
        for has_raw_light in [false, true] {
            let budget = PlaneSlotBudget::for_tier(GpuMemoryTier::Low, has_raw_light, 2);
            for scratch_base in [13usize, 14, 15, 18] {
                let (depth_cap, total_slots) =
                    budget.finalize(scratch_base, 2, IGPU_MAX_GROUP_DEPTH);
                assert!(
                    depth_cap >= 2,
                    "FB-281: Low tier scratch_base={scratch_base} raw_light={has_raw_light} must keep depth_cap >= 2 (got {depth_cap})"
                );
                assert!(total_slots <= MAX_PLANE_TARGETS_HARD_CEILING);
                assert!(
                    scratch_base + 2 + (depth_cap + 1) * 3 + budget.raw_light_extra <= total_slots
                );
            }
        }

        // End-to-end headless GPU render check on `GpuMemoryTier::Low`:
        // Build a 25-plane TianGuan13-style DAG whose peak live plane slots force `scratch_base >= 13`
        // (13 simultaneously live referenced planes + 11 additional core planes + master = 25 planes),
        // then render a depth-1 `KEEP_TOGETHER` mob with a depth-2 `displace` filter (like TianGuan13's
        // `Cut1`/`Cut2` dwarf/monkey height shorten filter) and assert pixels are actually displaced!
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        comp.memory_tier = GpuMemoryTier::Low;

        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet(
            "icons/mob/body.dmi",
            32,
            32,
            [220, 30, 30, 255],
        ));
        // Transparent placeholder sprite for aux plane liveness.
        assets.insert_sheet(make_solid_sheet(
            "icons/aux/empty.dmi",
            32,
            32,
            [0, 0, 0, 0],
        ));
        // Displacement icon: R=128 (0 X shift), G=0 (max downward pull in `fs_displace`), A=255.
        // With `size = 16.0`, every pixel in the sprite samples 16px higher in the source texture,
        // shifting the red body downward so the top half of the 32x32 sprite becomes transparent!
        assets.insert_sheet(make_solid_sheet(
            "icons/mob/cut_displace.dmi",
            32,
            32,
            [128, 0, 255, 255],
        ));

        // 25-plane DAG:
        // - Planes -46..-34 (13 planes) are all live simultaneously because R_GAME (-10) consumes
        //   all 13 of them together, guaranteeing `scratch_base >= 13`!
        // - Planes -33..-23 (11 planes) form an extra chain feeding into R_NON_GAME (21).
        // - R_MASTER (22) composites R_GAME (-10) and R_NON_GAME (21) directly to output.
        const MOB_PLANE: i32 = -41;
        const R_GAME: i32 = -10;
        const R_NON_GAME: i32 = 21;
        const R_MASTER: i32 = 22;

        let mut atoms: Vec<AtomRow> = Vec::new();
        let mut screen: Vec<crate::protocol::ScreenObjRow> = Vec::new();
        let mut next_id = 100u64;

        // 13 simultaneously live planes (-46..-34): each has an atom so it is non-empty and gets a slot.
        for pid in -46..=-34 {
            let rt = format!("*TG_CORE_{pid}");
            screen.push(crate::protocol::ScreenObjRow {
                id: next_id,
                screen_loc: Arc::from("CENTER,CENTER"),
                name: format!("pm_{pid}").into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(pid),
                    rt: Some(rt.clone()),
                    ..Default::default()
                }),
            });
            next_id += 1;
            // Relay into R_GAME (-10) so all 13 planes remain simultaneously live!
            screen.push(crate::protocol::ScreenObjRow {
                id: next_id,
                screen_loc: Arc::from("1,1"),
                name: format!("relay_{pid}").into(),
                app: Arc::new(App {
                    p: Some(R_GAME),
                    rs: Some(rt),
                    ..Default::default()
                }),
            });
            next_id += 1;
            if pid != MOB_PLANE {
                atoms.push(AtomRow {
                    id: next_id,
                    x: 10,
                    y: 10,
                    rank: 0,
                    name: format!("aux_{pid}").into(),
                    app: Arc::new(App {
                        i: Some("icons/aux/empty.dmi".into()),
                        p: Some(pid),
                        l: Some(2.0),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                });
                next_id += 1;
            }
        }

        // 9 additional non-game planes (-33..-25) + R_GAME (-10) + R_NON_GAME (21) + R_MASTER (22) = 25 planes total.
        for pid in -33..=-25 {
            let rt = format!("*TG_EXTRA_{pid}");
            screen.push(crate::protocol::ScreenObjRow {
                id: next_id,
                screen_loc: Arc::from("CENTER,CENTER"),
                name: format!("pm_{pid}").into(),
                app: Arc::new(App {
                    f: Some(PLANE_MASTER),
                    p: Some(pid),
                    rt: Some(rt.clone()),
                    ..Default::default()
                }),
            });
            next_id += 1;
            screen.push(crate::protocol::ScreenObjRow {
                id: next_id,
                screen_loc: Arc::from("1,1"),
                name: format!("relay_{pid}").into(),
                app: Arc::new(App {
                    p: Some(R_NON_GAME),
                    rs: Some(rt),
                    ..Default::default()
                }),
            });
            next_id += 1;
            atoms.push(AtomRow {
                id: next_id,
                x: 10,
                y: 10,
                rank: 0,
                name: format!("extra_{pid}").into(),
                app: Arc::new(App {
                    i: Some("icons/aux/empty.dmi".into()),
                    p: Some(pid),
                    l: Some(2.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
            next_id += 1;
        }

        // R_GAME (-10), R_NON_GAME (21), and visible root R_MASTER (22).
        screen.push(crate::protocol::ScreenObjRow {
            id: next_id,
            screen_loc: Arc::from("CENTER,CENTER"),
            name: "r_game".into(),
            app: Arc::new(App {
                f: Some(PLANE_MASTER),
                p: Some(R_GAME),
                rt: Some("*RENDER_PLANE_GAME".into()),
                ..Default::default()
            }),
        });
        next_id += 1;
        screen.push(crate::protocol::ScreenObjRow {
            id: next_id,
            screen_loc: Arc::from("CENTER,CENTER"),
            name: "r_non_game".into(),
            app: Arc::new(App {
                f: Some(PLANE_MASTER),
                p: Some(R_NON_GAME),
                rt: Some("*R_NON_GAME".into()),
                ..Default::default()
            }),
        });
        next_id += 1;
        screen.push(crate::protocol::ScreenObjRow {
            id: next_id,
            screen_loc: Arc::from("CENTER,CENTER"),
            name: "r_master".into(),
            app: Arc::new(App {
                f: Some(PLANE_MASTER),
                p: Some(R_MASTER),
                ..Default::default()
            }),
        });
        next_id += 1;
        screen.push(crate::protocol::ScreenObjRow {
            id: next_id,
            screen_loc: Arc::from("1,1"),
            name: "master_game_relay".into(),
            app: Arc::new(App {
                p: Some(R_MASTER),
                rs: Some("*RENDER_PLANE_GAME".into()),
                ..Default::default()
            }),
        });
        next_id += 1;
        screen.push(crate::protocol::ScreenObjRow {
            id: next_id,
            screen_loc: Arc::from("1,1"),
            name: "master_nongame_relay".into(),
            app: Arc::new(App {
                p: Some(R_MASTER),
                rs: Some("*R_NON_GAME".into()),
                ..Default::default()
            }),
        });

        // Mob at center tile (10, 10) on MOB_PLANE (-41):
        // - Depth-1 `KEEP_TOGETHER` group (`f = 32`, `a = 240.0` so it opens a real depth-1 group)
        // - Child overlay opens depth-2 filtered group with `displace` (`size = 16.0`, pulling downward)
        atoms.push(AtomRow {
            id: 1,
            x: 10,
            y: 10,
            rank: 1,
            name: "dwarf_mob".into(),
            app: Arc::new(App {
                p: Some(MOB_PLANE),
                l: Some(4.0),
                f: Some(32),
                a: Some(240.0),
                o: Some(vec![App {
                    i: Some("icons/mob/body.dmi".into()),
                    l: Some(-10.0),
                    f: Some(32),
                    filters: Some(vec![AppearanceFilter {
                        filter_type: Some("displace".into()),
                        icon: Some("icons/mob/cut_displace.dmi".into()),
                        size: Some(16.0),
                        ..Default::default()
                    }]),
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
        });

        let mut view = make_test_view(10, 10, atoms, screen);
        // 5x5 logical tiles * 32px = 160x160 (1:1 with output target), so center tile (10,10) is [64..96, 64..96].
        view.rx = 2;
        view.ry = 2;
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;

        let (w, h, rgba) =
            render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 100.0, 1.0);
        assert_eq!((w, h), (160, 160));

        let plan = comp
            .mp_scratch
            .dag_cached_plan
            .expect("compiled 25-plane DAG plan must be cached");
        assert!(
            plan.scratch_base >= 13,
            "regression precondition: expected scratch_base >= 13 for 25-plane DAG (got {})",
            plan.scratch_base
        );
        assert!(
            plan.depth_cap >= 2,
            "FB-281: Low tier 25-plane DAG must keep depth_cap >= 2 (got {})",
            plan.depth_cap
        );

        // Center tile occupies [64..96, 64..96] on the 160x160 viewport (5x5 tiles of 32px).
        // With the depth-2 `displace` filter (size=16, green=0) pulling pixels downward:
        // - Top band (x=80, y=68) must be displaced away (transparent / black background, red < 20).
        // - Bottom band (x=80, y=88) must still show the displaced red body (red > 150).
        let top_off = ((68 * w + 80) * 4) as usize;
        let bot_off = ((88 * w + 80) * 4) as usize;
        let top_px = [rgba[top_off], rgba[top_off + 1], rgba[top_off + 2], rgba[top_off + 3]];
        let bot_px = [rgba[bot_off], rgba[bot_off + 1], rgba[bot_off + 2], rgba[bot_off + 3]];
        assert!(
            top_px[0] < 20,
            "FB-281: depth-2 displace filter must shift the top half of the mob downward (got top_px={top_px:?}, bot_px={bot_px:?})"
        );
        assert!(
            bot_px[0] > 150,
            "FB-281: displaced mob lower half must remain visible (got top_px={top_px:?}, bot_px={bot_px:?})"
        );
    }

    #[test]
    fn bounded_frame_cache_evicts_stale_entries_while_preserving_active_frame() {
        let mut cache = BoundedFrameCache::<u32, u32>::new(4);
        for k in 0..4u32 {
            cache.insert(k, k * 10, 1);
        }
        assert_eq!(cache.len(), 4);
        assert!(cache.touch(&2, 2));
        // Inserting on frame 2 evicts stale frame-1 entries (0, 1, 3) while keeping frame-2 entry (2).
        cache.insert(4, 40, 2);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache[&2], 20);
        assert_eq!(cache[&4], 40);

        // Active-frame inserts past cap never panic or evict same-frame entries mid-frame,
        // and prune_at_frame_start trims them cleanly on the next frame boundary.
        for k in 10..16u32 {
            cache.insert(k, k, 2);
        }
        assert_eq!(cache[&2], 20);
        assert_eq!(cache[&15], 15);
        cache.prune_at_frame_start();
        assert!(cache.len() <= 4);
    }

    #[test]
    fn drop_shadow_half_res_routing_covers_full_plane_and_large_dilated_targets() {
        // Full-plane dilated drop shadow MUST route to half-res even when size < 2.0.
        assert!(should_use_half_res_drop_shadow(None, 1920, 1080, 1.0, 6));
        assert!(should_use_half_res_drop_shadow(None, 1920, 1080, 4.0, 0));
        assert!(!should_use_half_res_drop_shadow(None, 1920, 1080, 1.0, 0));

        // Large scissored dilated targets route to half-res; small sprite groups stay crisp full-res.
        assert!(should_use_half_res_drop_shadow(
            Some([0, 0, 800, 600]),
            1920,
            1080,
            1.0,
            8
        ));
        assert!(!should_use_half_res_drop_shadow(
            Some([100, 100, 64, 64]),
            1920,
            1080,
            2.0,
            4
        ));
    }

    #[test]
    fn try_inline_trivial_group_handles_multi_sprite_affine_and_single_sprite_color_chain() {
        let tint_red = ColorMatrixGpu::from_byond_matrix(&[
            1.0, 0.0, 0.0, 0.0,
            0.0, 0.5, 0.0, 0.0,
            0.0, 0.0, 0.5, 0.0,
            0.0, 0.0, 0.0, 1.0,
            0.0, 0.0, 0.0, 0.0,
        ]);
        let tint_blue = ColorMatrixGpu::from_byond_matrix(&[
            0.5, 0.0, 0.0, 0.0,
            0.0, 0.5, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
            0.0, 0.0, 0.0, 0.0,
        ]);

        // 1. Single-sprite group with existing non-white `tint_rgba`, `ColorRun::Many`,
        //    `clip_rect`, and pure translation -> inlines & chains sprite tint + 2 group matrices!
        let mut s_instances = vec![SpriteInstanceCompact {
            pos_size: [10.0, 20.0, 32.0, 32.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            affine_abcd: [1.0, 0.0, 0.0, 1.0],
            clip_rect: [10.0, 20.0, 26.0, 36.0],
            tint_rgba: crate::render::pipeline::pack_rgba8_unorm(0.8, 0.9, 1.0, 1.0),
            atlas_layer: 0,
            cm_index: 0,
            alpha_bits: 1.0f32.to_bits(),
        }];
        let mut s_cms = Vec::new();
        let mut s_group = PlaneGroupItem {
            alpha: 0.6,
            blend: 0,
            composed_cm: Some(ColorRun::Many(vec![tint_red, tint_blue].into())),
            transform: Some([1.0, 0.0, 5.0, 0.0, 1.0, -3.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Vec::new(),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..1,
            }],
        };
        assert!(try_inline_trivial_group(&mut s_group, &mut s_instances, &mut s_cms));
        // 1 converted tint_rgba matrix + 2 group matrices = 3 chained matrices (start=1, count-1=2).
        assert_eq!(s_cms.len(), 3);
        assert_eq!(s_instances[0].cm_index & 0x000F_FFFF, 1);
        assert_eq!((s_instances[0].cm_index >> 20) + 1, 3);
        assert_eq!(s_instances[0].tint_rgba, 0xFFFF_FFFF);
        assert_eq!(s_instances[0].pos_size, [15.0, 17.0, 32.0, 32.0]);
        assert_eq!(s_instances[0].clip_rect, [15.0, 17.0, 31.0, 33.0]);
        assert!((f32::from_bits(s_instances[0].alpha_bits) - 0.6).abs() < 1e-5);

        // 2. Multi-sprite opaque (`alpha >= 0.999`) group with rotation + translation around pivot
        //    and linear RGB tint inlines both sprites directly into parent pass!
        let mut m_instances = vec![
            SpriteInstanceCompact {
                pos_size: [32.0, 0.0, 32.0, 32.0],
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                affine_abcd: [1.0, 0.0, 0.0, 1.0],
                clip_rect: [0.0; 4],
                tint_rgba: 0xFFFF_FFFF,
                atlas_layer: 0,
                cm_index: 0,
                alpha_bits: 1.0f32.to_bits(),
            },
            SpriteInstanceCompact {
                pos_size: [0.0, 32.0, 32.0, 32.0],
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                affine_abcd: [1.0, 0.0, 0.0, 1.0],
                clip_rect: [0.0; 4],
                tint_rgba: 0xFFFF_FFFF,
                atlas_layer: 0,
                cm_index: 0,
                alpha_bits: 1.0f32.to_bits(),
            },
        ];
        let mut m_cms = Vec::new();
        let mut m_group = PlaneGroupItem {
            alpha: 1.0,
            blend: 0,
            composed_cm: Some(ColorRun::One(tint_red)),
            transform: Some([0.0, -1.0, 4.0, 1.0, 0.0, -2.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Vec::new(),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..2,
            }],
        };
        assert!(try_inline_trivial_group(&mut m_group, &mut m_instances, &mut m_cms));
        assert_eq!(m_cms.len(), 1);
        assert_eq!(m_instances[0].affine_abcd, [0.0, -1.0, 1.0, 0.0]);
        assert_eq!(m_instances[1].affine_abcd, [0.0, -1.0, 1.0, 0.0]);
        assert_eq!(m_instances[0].cm_index, 1);
        assert_eq!(m_instances[1].cm_index, 1);
    }

    #[test]
    fn inline_simple_sprite_targets_reuses_scratch_and_avoids_copying_untouched_instances() {
        let mut scratch = planes::InlineTargetScratch::default();
        let masters = HashMap::new();
        let mk_inst = |x: f32| SpriteInstanceCompact {
            pos_size: [x, 0.0, 32.0, 32.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            affine_abcd: [1.0, 0.0, 0.0, 1.0],
            clip_rect: [0.0; 4],
            tint_rgba: 0xFFFF_FFFF,
            atlas_layer: 0,
            cm_index: 0,
            alpha_bits: 1.0f32.to_bits(),
        };

        // 100 untouched sprites in plane 0 + 1 simple target producer in plane 1 + 1 relay in plane 2.
        let mut instances: Vec<SpriteInstanceCompact> = (0..101).map(|i| mk_inst(i as f32)).collect();
        let mut cms = Vec::new();
        let mut plane_items: HashMap<i32, Vec<PlaneDrawItem>> = HashMap::new();
        plane_items.insert(
            0,
            vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..100,
            }],
        );
        plane_items.insert(
            1,
            vec![PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                alpha: 1.0,
                blend: 0,
                composed_cm: None,
                transform: None,
                pivot: [16.0, 16.0],
                origin_xy: [0.0, 0.0],
                filters: Vec::new(),
                target: Some("*simple_star".into()),
                items: vec![PlaneDrawItem::Sprites {
                    blend_bucket: 0,
                    range: 100..101,
                }],
            }))],
        );
        plane_items.insert(
            2,
            vec![PlaneDrawItem::Relay {
                source_target: "*simple_star".into(),
                blend: 0,
                alpha: 0.5,
                composed_cm: None,
                offset_xy: [12.0, -4.0],
                pivot: [16.0, 16.0],
                transform: None,
                is_fullscreen: false,
            }],
        );

        let rewrote = planes::inline_simple_sprite_targets_impl(
            &masters,
            &mut plane_items,
            &mut instances,
            &mut cms,
            &mut scratch,
        );
        assert!(rewrote);
        // Untouched 0..100 range stays untouched in place; producer group removed; relay rewritten to 101..102!
        assert!(matches!(
            plane_items[&0].as_slice(),
            [PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range
            }] if *range == (0..100)
        ));
        assert!(plane_items[&1].is_empty());
        assert_eq!(instances.len(), 102);
        assert!((instances[101].pos_size[0] - 112.0).abs() < 1e-4);
        assert!((instances[101].pos_size[1] - (-4.0)).abs() < 1e-4);
        assert!((f32::from_bits(instances[101].alpha_bits) - 0.5).abs() < 1e-5);
        assert!(scratch.producer_counts.capacity() > 0);
        // Second call with no remaining targets short-circuits cleanly without modifying instances.
        assert!(!planes::inline_simple_sprite_targets_impl(
            &masters,
            &mut plane_items,
            &mut instances,
            &mut cms,
            &mut scratch,
        ));
        assert_eq!(instances.len(), 102);
    }

    #[test]
    fn incremental_asset_resolution_selective_layer_eviction_and_xray_fog_skip() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);

        let mk_sheet = |path: &str, rgb: [u8; 3]| crate::scene::DecodedSpriteSheet {
            path: path.to_string(),
            width: 32,
            height: 32,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(32 * 32),
            meta: crate::scene::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states: Default::default(),
                total_frames: 1,
            },
        };
        assets.insert_sheet(mk_sheet("icons/turf/loaded.dmi", [40, 160, 80]));

        let mut view = make_test_view(
            10,
            10,
            vec![
                AtomRow {
                    id: 1,
                    x: 10,
                    y: 10,
                    rank: 0,
                    name: "floor".into(),
                    app: Arc::new(App {
                        i: Some("icons/turf/loaded.dmi".into()),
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
                },
                AtomRow {
                    id: 2,
                    x: 11,
                    y: 10,
                    rank: 0,
                    name: "pending_wall".into(),
                    app: Arc::new(App {
                        i: Some("icons/turf/streaming.dmi".into()),
                        p: Some(-2),
                        l: Some(2.1),
                        ..Default::default()
                    }),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                },
            ],
            Vec::new(),
        );
        // Full X-ray ghost sight flags (SEE_TURFS | SEE_OBJS | SEE_MOBS).
        view.sight_flags = 4 | 8 | 16;

        let mut cam = CameraFollow::new(false);
        cam.on_view(&view, 0.0);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = true;
        settings.smooth_lighting = false;
        settings.radiance_cascades = false;
        let dpi = DpiScale::new(1.0);

        // Frame 1: `loaded.dmi` bakes into Sprite; `streaming.dmi` stays PendingSprite; FogGrid skipped!
        comp.notify_view_revision(1);
        let mut enc1 = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        comp.render_scene_with_extras(
            &gpu.device,
            &gpu.queue,
            &mut enc1,
            Some(&view),
            &cam,
            &assets,
            &settings,
            dpi,
            0.0,
            0.0,
            None,
        );
        gpu.queue.submit(Some(enc1.finish()));
        assert!(
            comp.cached_fog_grid.is_none(),
            "x-ray ghost without smooth_lighting/GI must skip FogGrid rebuild"
        );
        assert_eq!(comp.unresolved_static_indices.len(), 1);
        assert!(comp.icon_to_sheet.contains_key("icons/turf/loaded.dmi"));
        assert!(!comp.icon_to_sheet.contains_key("icons/turf/streaming.dmi"));

        // Frame 2: `streaming.dmi` arrives (assets_rev bumps, view_rev unchanged -> incremental resolve!).
        assets.insert_sheet(mk_sheet("icons/turf/streaming.dmi", [200, 60, 60]));
        let mut enc2 = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        comp.render_scene_with_extras(
            &gpu.device,
            &gpu.queue,
            &mut enc2,
            Some(&view),
            &cam,
            &assets,
            &settings,
            dpi,
            16.0,
            0.16,
            None,
        );
        gpu.queue.submit(Some(enc2.finish()));
        assert!(
            comp.unresolved_static_indices.is_empty(),
            "incremental resolution must resolve pending op on assets_rev bump"
        );
        assert!(comp.icon_to_sheet.contains_key("icons/turf/streaming.dmi"));
        assert_eq!(
            comp.prepared_static_ops
                .iter()
                .filter(|op| matches!(op.kind, PreparedStaticKind::Sprite { .. }))
                .count(),
            2
        );

        // Selective per-layer eviction: mark op[1] + its sheet on synthetic layer 5, evict ONLY layer 5,
        // and verify op[0] & `loaded.dmi` stay resident & baked without full rebuild!
        let streaming_slot = comp.icon_to_sheet["icons/turf/streaming.dmi"];
        comp.resolved_sheets[streaming_slot].region.layer = 5;
        if let PreparedStaticKind::Sprite { atlas_layer, .. } = &mut comp.prepared_static_ops[1].kind {
            *atlas_layer = 5;
        }
        comp.invalidate_evicted_atlas_layers(false, 1u64 << 5);
        assert!(
            !comp.prepared_static_dirty,
            "selective single-layer eviction must not force full prepared_static_dirty rebuild"
        );
        assert!(comp.icon_to_sheet.contains_key("icons/turf/loaded.dmi"));
        assert!(!comp.icon_to_sheet.contains_key("icons/turf/streaming.dmi"));
        assert!(matches!(
            comp.prepared_static_ops[0].kind,
            PreparedStaticKind::Sprite { .. }
        ));
        assert!(matches!(
            comp.prepared_static_ops[1].kind,
            PreparedStaticKind::PendingSprite { .. }
        ));
        assert_eq!(comp.unresolved_static_indices, vec![1]);
    }

    #[test]
    fn ai_holopad_hologram_renders_blue_scanlined_figure_with_star_overlay_alpha_mask() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("floor.dmi", 32, 32, [20, 20, 20, 255]));
        assets.insert_sheet(make_solid_sheet("ai_holo.dmi", 32, 32, [255, 255, 255, 255]));
        // Build a 32x32 scanline sheet: even rows opaque (alpha=255), odd rows transparent (alpha=0).
        let mut scan_px = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            if y % 2 == 0 {
                for x in 0..32 {
                    let i = (y * 32 + x) * 4;
                    scan_px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
        let mut scan_states = HashMap::new();
        scan_states.insert(
            "scanline".to_string(),
            crate::scene::dmi::DmiState {
                name: "scanline".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                loop_count: 0,
                movement: false,
                first_frame: 0,
            },
        );
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "effects.dmi".to_string(),
            width: 32,
            height: 32,
            rgba: scan_px,
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states: scan_states,
                total_frames: 1,
            },
        });

        // Center tile (1,1) maps to logical [32..64, 32..64], NOT [0..32, 0..32]!
        // Before the sprite render_source alignment fix, `*HoloScanline 0` rendered at [0..32, 0..32]
        // while `fs_alpha_mask` sampled [32..64, 32..64] (alpha == 0), erasing the entire hologram.
        let holo_color = WireColor::Matrix(
            [
                125.0 / 255.0, 0.0, 0.0, 0.0,
                0.0, 180.0 / 255.0, 0.0, 0.0,
                0.0, 0.0, 225.0 / 255.0, 0.0,
                0.0, 0.0, 0.0, 127.0 / 255.0,
                0.0, 0.0, 0.0, 0.0,
            ]
            .into_iter()
            .map(crate::protocol::WireColorEntry::Num)
            .collect(),
        );
        let hologram = AtomRow {
            id: 500,
            x: 1,
            y: 1,
            rank: 2,
            name: "AI".into(),
            app: Arc::new(App {
                i: Some("ai_holo.dmi".into()),
                s: Some("".into()),
                l: Some(5.0),
                p: Some(-3),
                f: Some(32), // KEEP_TOGETHER
                rt: Some("HOLOGRAM 0".into()),
                filters: Some(vec![
                    AppearanceFilter {
                        filter_type: Some("color".into()),
                        color: Some(holo_color),
                        space: Some(0),
                        ..Default::default()
                    },
                    AppearanceFilter {
                        filter_type: Some("alpha".into()),
                        render_source: Some("*HoloScanline 0".into()),
                        ..Default::default()
                    },
                ]),
                o: Some(vec![App {
                    i: Some("effects.dmi".into()),
                    s: Some("scanline".into()),
                    l: Some(2.0),
                    p: Some(-4),
                    f: Some(8), // RESET_TRANSFORM
                    rt: Some("*HoloScanline 0".into()),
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
        let mut floor = make_tile_atom(1, 1, 1, "floor.dmi", None);
        Arc::make_mut(&mut floor.app).p = Some(-4);
        let mut view = make_3x3_view(vec![floor, hologram]);
        view.pipeline = true;
        view.screen.push(test_master(App {
            p: Some(-4),
            ..Default::default()
        }));
        view.screen.push(test_master(App {
            p: Some(-3),
            ..Default::default()
        }));

        let (w, h, rgba) = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut CameraFollow::new(false),
            &assets,
            &RenderSettings::default(),
            0.0,
            0.0,
        );
        // Inspect center tile [32..64, 32..64]: scanline-on rows must show blue-tinted hologram
        // blended over the [20, 20, 20] floor (B > G > R >> 20), while scanline-off rows stay [20, 20, 20].
        assert_eq!((w, h), (96, 96));
        let mut lit_rows = 0usize;
        let mut dark_rows = 0usize;
        for y in 32..64 {
            let i = ((y * w + 48) * 4) as usize;
            let [r, g, b, _a] = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
            if b > 80 && b > g && g > r && r > 40 {
                lit_rows += 1;
            } else if r.abs_diff(20) <= 2 && g.abs_diff(20) <= 2 && b.abs_diff(20) <= 2 {
                dark_rows += 1;
            }
        }
        assert_eq!(lit_rows, 16, "expected 16 visible blue scanline rows on hologram");
        assert_eq!(dark_rows, 16, "expected 16 masked-out scanline gap rows on hologram");
    }

    #[test]
    fn fog_wgsl_has_single_trace_fog_ray_call_site_to_prevent_fxc_inlining_explosion() {
        // DX12 FXC SM 5.1 inlines all HLSL functions and unrolls constant loops.
        // Multiple syntactic call sites to `sample_soft_fog_vis` / `trace_fog_ray` exploded
        // `fs_fog_vis_mask` into ~127 copies of the 64-step DDA loop (196s compile freeze!).
        let count_calls = |ident: &str| -> usize {
            let def_pat = format!("fn {ident}(");
            let call_pat = format!("{ident}(");
            let total = SHADERS_WGSL.matches(&call_pat).count();
            let defs = SHADERS_WGSL.matches(&def_pat).count();
            assert_eq!(defs, 1, "expected exactly 1 definition of `{ident}`");
            total.saturating_sub(defs)
        };
        assert_eq!(
            count_calls("trace_fog_ray"),
            1,
            "trace_fog_ray must have exactly 1 syntactic call site in shaders.wgsl"
        );
        assert_eq!(
            count_calls("eye_aperture_origin"),
            1,
            "eye_aperture_origin must have exactly 1 syntactic call site in shaders.wgsl"
        );
        assert_eq!(
            count_calls("sample_soft_fog_vis"),
            1,
            "sample_soft_fog_vis must have exactly 1 syntactic call site in shaders.wgsl"
        );
        assert!(
            !SHADERS_WGSL.contains("fn fog_integrate_span("),
            "fog_integrate_span must remain folded into sample_soft_fog_vis single-call loop"
        );
    }

    #[test]
    fn fog_pipelines_compile_lazily_and_background_init_prewarms_and_cancels() {
        use std::sync::atomic::AtomicBool;
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };

        // 1. Standard construction must keep fog pipelines lazy (`None`) so `fog_of_war == false`
        //    pays 0 ms for FoW shader compilation.
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 160, 160);
        assert!(comp.fog_vis_pipeline.is_none());
        assert!(comp.fog_composite_pipeline.is_none());

        // 2. Rendering a `fog_of_war == false` frame must NOT compile FoW pipelines.
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("fow_tile.dmi", 32, 32, [210, 210, 210, 255]));
        let mut atoms = Vec::new();
        let cols = 5usize;
        let rows = 5usize;
        let mut opaque_nibbles = vec![0u8; (cols * rows).div_ceil(4)];
        let mut turf_nibbles = vec![0u8; (cols * rows).div_ceil(4)];
        let set_bit = |nibbles: &mut [u8], tx: usize, ty: usize| {
            let idx = ty * cols + tx;
            nibbles[idx >> 2] |= 1u8 << (idx & 3);
        };
        // Wall at (3, 1..=3), movable-opaque smoke at (1, 2), eye at (2, 2).
        for wy in 1..=3 {
            set_bit(&mut opaque_nibbles, 3, wy);
            set_bit(&mut turf_nibbles, 3, wy);
        }
        set_bit(&mut opaque_nibbles, 1, 2); // movable-opaque only (smoke)
        let mut next_id = 1u64;
        for ty in 0..5i32 {
            for tx in 0..5i32 {
                atoms.push(make_tile_atom(next_id, tx, ty, "fow_tile.dmi", None));
                next_id += 1;
            }
        }
        let to_hex = |n: &[u8]| -> String {
            n.iter()
                .map(|&v| char::from_digit(u32::from(v), 16).unwrap())
                .collect()
        };
        let view = DecodedView {
            is_delta: false,
            mob_id: None,
            eye_id: None,
            eye_step: Some([0.0, 0.0]),
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: None,
            sight_opaque: Some(to_hex(&opaque_nibbles)),
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: Some(to_hex(&turf_nibbles)),
            sight_flags: 0,
            cx: 2,
            cy: 2,
            cz: Some(1),
            rx: 2,
            ry: 2,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: false,
            atoms,
            screen: vec![],
        };
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 0.0, 0.0);
        assert!(
            comp.fog_vis_pipeline.is_none() && comp.fog_composite_pipeline.is_none(),
            "fog pipelines must stay uncompiled when fog_of_war == false"
        );

        // 3. First `fog_of_war == true` frame compiles both pipelines lazily and shades correctly:
        //    eye (2,2), smoke tile (1,2), and front wall face (3,2) stay lit; occluded (4,2) is dark.
        settings.fog_of_war = true;
        let (w, h, rgba) = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            2,
            &mut cam,
            &assets,
            &settings,
            16.0,
            0.0,
        );
        assert!(comp.fog_vis_pipeline.is_some());
        assert!(comp.fog_composite_pipeline.is_some());
        let sample = |tx: i32, ty: i32| -> [u8; 4] {
            let u = (tx as f32 + 0.5) / 5.0;
            let v = 1.0 - (ty as f32 + 0.5) / 5.0;
            let px = ((u * w as f32) as u32).min(w - 1);
            let py = ((v * h as f32) as u32).min(h - 1);
            let o = ((py * w + px) * 4) as usize;
            [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
        };
        let eye_px = sample(2, 2);
        let smoke_px = sample(1, 2);
        let wall_px = sample(3, 2);
        let occluded_px = sample(4, 2);
        assert!(eye_px[0] > 140, "eye tile must stay lit; got {eye_px:?}");
        assert!(smoke_px[0] > 140, "movable-opaque smoke tile must stay visible; got {smoke_px:?}");
        assert!(wall_px[0] > 100, "front-facing solid wall tile must stay visible; got {wall_px:?}");
        assert!(occluded_px[0] < 35, "tile behind solid wall must be occluded; got {occluded_px:?}");

        // 4. Background init respects cancel / device_lost immediately and prewarms present + clear.
        let cancelled = AtomicBool::new(true);
        let not_lost = AtomicBool::new(false);
        assert!(
            WgpuCompositor::new_for_background_init(
                &gpu.device,
                &gpu.queue,
                160,
                160,
                gpu.supports_view_formats,
                gpu.info.memory_tier(),
                gpu.info.dedicated_vram_mb,
                wgpu::TextureFormat::Bgra8UnormSrgb,
                false,
                &cancelled,
                &not_lost,
            )
            .is_none(),
            "cancelled background init must abort immediately"
        );
        let not_cancelled = AtomicBool::new(false);
        let lost = AtomicBool::new(true);
        assert!(
            WgpuCompositor::new_for_background_init(
                &gpu.device,
                &gpu.queue,
                160,
                160,
                gpu.supports_view_formats,
                gpu.info.memory_tier(),
                gpu.info.dedicated_vram_mb,
                wgpu::TextureFormat::Bgra8UnormSrgb,
                false,
                &not_cancelled,
                &lost,
            )
            .is_none(),
            "device-lost background init must abort immediately"
        );

        let dev = gpu.device.clone();
        let queue = gpu.queue.clone();
        let svf = gpu.supports_view_formats;
        let tier = gpu.info.memory_tier();
        let vram = gpu.info.dedicated_vram_mb;
        let bg_comp = std::thread::Builder::new()
            .name("dmrun-compositor-init-test".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let c = AtomicBool::new(false);
                let l = AtomicBool::new(false);
                WgpuCompositor::new_for_background_init(
                    &dev,
                    &queue,
                    160,
                    160,
                    svf,
                    tier,
                    vram,
                    wgpu::TextureFormat::Bgra8UnormSrgb,
                    false,
                    &c,
                    &l,
                )
            })
            .expect("spawn bg init test thread")
            .join()
            .expect("join bg init test thread")
            .expect("bg init must succeed when not cancelled");
        assert!(
            bg_comp
                .present_pipelines
                .contains_key(&wgpu::TextureFormat::Bgra8UnormSrgb),
            "background init must prewarm present_stage_pipeline for the swapchain format"
        );
        assert!(
            bg_comp.world_pipelines.contains_key("fs_clear_transparent"),
            "background init must prewarm fs_clear_transparent pipeline"
        );
        assert!(
            bg_comp.fog_vis_pipeline.is_none() && bg_comp.fog_composite_pipeline.is_none(),
            "background init must keep fog pipelines lazy when prewarm_fog is false"
        );

        let c_fog = AtomicBool::new(false);
        let l_fog = AtomicBool::new(false);
        let bg_comp_fog = WgpuCompositor::new_for_background_init(
            &gpu.device,
            &gpu.queue,
            160,
            160,
            gpu.supports_view_formats,
            gpu.info.memory_tier(),
            gpu.info.dedicated_vram_mb,
            wgpu::TextureFormat::Bgra8UnormSrgb,
            true,
            &c_fog,
            &l_fog,
        )
        .expect("bg init with prewarm_fog=true must succeed");
        assert!(
            bg_comp_fog.fog_vis_pipeline.is_some() && bg_comp_fog.fog_composite_pipeline.is_some(),
            "background init must prewarm fog pipelines off the UI thread when prewarm_fog is true"
        );
    }

    fn readback_texture_rgba(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        w: u32,
        h: u32,
    ) -> Vec<u8> {
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test_tex_readback_staging"),
            size: (padded_bpr * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range();
        let mut out = vec![0u8; (unpadded_bpr * h) as usize];
        for row in 0..h as usize {
            let src = row * padded_bpr as usize;
            let dst = row * unpadded_bpr as usize;
            out[dst..dst + unpadded_bpr as usize]
                .copy_from_slice(&mapped[src..src + unpadded_bpr as usize]);
        }
        drop(mapped);
        staging.unmap();
        out
    }

    #[test]
    fn uniform_rings_grow_dynamically_without_clamping_or_clobbering_earlier_passes() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 32, 32);
        assert_eq!(comp.post_capacity, INITIAL_POST_SLOTS);
        assert_eq!(comp.plane_color_capacity, INITIAL_PLANE_COLOR_SLOTS);

        // Allocate 6 offscreen targets: [0]=white src, [1]=color before grow, [2]=color after grow,
        // [3]=post before grow, [4]=post after grow.
        comp.ensure_plane_targets(device, 6);
        let present_surface =
            create_offscreen_target(device, "test_present_surface", 32, 32, gpu.supports_view_formats);

        let mut enc = device.create_command_encoder(&Default::default());
        // Seed slot 0 with solid opaque white.
        {
            let _clr = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_seed_white"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[0].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }

        // 1. Record a plane_color pass at slot 0 BEFORE growth (white -> pure RED).
        let mut color_cursor = 0usize;
        let red_cm = ColorMatrixGpu {
            cm0: [1.0, 0.0, 0.0, 0.0],
            cm1: [0.0, 0.0, 0.0, 0.0],
            cm2: [0.0, 0.0, 0.0, 0.0],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        };
        let red_off = comp.stage_plane_color_slot(device, queue, &mut color_cursor, red_cm, false, false);
        assert_eq!(red_off, 0);
        comp.ensure_plane_color_bg(device, BgTexKey::PlaneTarget(0));
        {
            let bg = &comp.cached_plane_color_bgs[&BgTexKey::PlaneTarget(0)];
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_color_before_grow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[1].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.plane_color_pipeline);
            rpass.set_bind_group(0, bg, &[red_off]);
            rpass.draw(0..4, 0..1);
        }

        // Stage 1,500 distinct color filter slots (exceeding INITIAL_PLANE_COLOR_SLOTS = 1024)
        // in the SAME encoder to force mid-frame `plane_color_buf` growth.
        let color_count = INITIAL_PLANE_COLOR_SLOTS + 476; // 1500 total additional slots
        for i in 1..=color_count {
            let tag = i as f32;
            let u = ColorFilterUniformRaw {
                cm0: [tag, 0.0, 0.0, 0.0],
                cm1: [0.0, tag * 0.5, 0.0, 0.0],
                cm2: [0.0, 0.0, tag * 0.25, 0.0],
                cm3: [0.0, 0.0, 0.0, 1.0],
                cm_offset: [tag, -tag, 0.0, 0.0],
                params: [0.0, 0.0, 0.0, tag],
            };
            let off = comp.stage_color_filter_slot(device, queue, &mut color_cursor, u);
            assert_eq!(off, (i * UNIFORM_SLOT_STRIDE as usize) as u32);
        }
        assert!(comp.plane_color_capacity > INITIAL_PLANE_COLOR_SLOTS);
        assert!(comp.plane_color_capacity >= color_count + 2);

        // Record a plane_color pass AFTER growth (white -> pure BLUE).
        let blue_cm = ColorMatrixGpu {
            cm0: [0.0, 0.0, 0.0, 0.0],
            cm1: [0.0, 0.0, 0.0, 0.0],
            cm2: [0.0, 0.0, 1.0, 0.0],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        };
        let blue_slot = color_cursor;
        let blue_off =
            comp.stage_plane_color_slot(device, queue, &mut color_cursor, blue_cm, false, false);
        assert_eq!(blue_off, (blue_slot * UNIFORM_SLOT_STRIDE as usize) as u32);
        comp.ensure_plane_color_bg(device, BgTexKey::PlaneTarget(0));
        {
            let bg = &comp.cached_plane_color_bgs[&BgTexKey::PlaneTarget(0)];
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_color_after_grow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[2].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.plane_color_pipeline);
            rpass.set_bind_group(0, bg, &[blue_off]);
            rpass.draw(0..4, 0..1);
        }

        // Verify EVERY staged color filter slot `0..color_cursor` is intact in staging.
        for i in 1..=color_count {
            let off = i * (UNIFORM_SLOT_STRIDE as usize);
            let stored: ColorFilterUniformRaw =
                *bytemuck::from_bytes(&comp.plane_color_staging[off..off + std::mem::size_of::<ColorFilterUniformRaw>()]);
            assert_eq!(stored.cm0[0], i as f32);
            assert_eq!(stored.params[3], i as f32);
        }

        // 2. Record a post pass at slot 0 BEFORE growth (white * 0.5 alpha -> ~128 grey).
        let mut post_cursor = 0usize;
        let half_off = comp.stage_post_slot(
            device,
            queue,
            &mut post_cursor,
            PostUniformRaw {
                logical_size: [32.0, 32.0],
                offset_xy: [0.0, 0.0],
                p0: [COMPOSITE_MODE_DIRECT_COPY, 0.5, 0.0, 0.0],
                p1: [0.0; 4],
                color: [1.0; 4],
            },
        );
        assert_eq!(half_off, 0);
        comp.ensure_post_bg(device, BgTexKey::PlaneTarget(0), BgTexKey::PlaneTarget(0));
        {
            let bg = &comp.cached_post_bgs[&(BgTexKey::PlaneTarget(0), BgTexKey::PlaneTarget(0))];
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_post_before_grow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[3].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.composite_pipeline);
            rpass.set_bind_group(0, bg, &[half_off]);
            rpass.draw(0..4, 0..1);
        }

        // Stage 2,500 distinct post slots (exceeding INITIAL_POST_SLOTS = 2048) to force mid-frame growth.
        let post_count = INITIAL_POST_SLOTS + 452; // 2500 additional slots
        for i in 1..=post_count {
            let tag = i as f32;
            let u = PostUniformRaw {
                logical_size: [32.0, 32.0],
                offset_xy: [tag, -tag],
                p0: [COMPOSITE_MODE_DIRECT_COPY, 1.0, tag, 0.0],
                p1: [tag, 0.0, 0.0, 0.0],
                color: [1.0; 4],
            };
            let off = comp.stage_post_slot(device, queue, &mut post_cursor, u);
            assert_eq!(off, (i * UNIFORM_SLOT_STRIDE as usize) as u32);
        }
        assert!(comp.post_capacity > INITIAL_POST_SLOTS);
        assert!(comp.post_capacity >= post_count + 2);
        assert!(
            comp.frame_retired_buffers.len() >= 2,
            "both grown uniform rings must retain their retired buffers until frame end"
        );

        // Record a post pass AFTER growth (copying RED plane_targets[1] into output_target at full alpha).
        let full_slot = post_cursor;
        let full_off = comp.stage_post_slot(
            device,
            queue,
            &mut post_cursor,
            PostUniformRaw {
                logical_size: [32.0, 32.0],
                offset_xy: [0.0, 0.0],
                p0: [COMPOSITE_MODE_DIRECT_COPY, 1.0, 0.0, 0.0],
                p1: [0.0; 4],
                color: [1.0; 4],
            },
        );
        assert_eq!(full_off, (full_slot * UNIFORM_SLOT_STRIDE as usize) as u32);
        comp.ensure_post_bg(device, BgTexKey::PlaneTarget(1), BgTexKey::PlaneTarget(1));
        {
            let bg = &comp.cached_post_bgs[&(BgTexKey::PlaneTarget(1), BgTexKey::PlaneTarget(1))];
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_post_after_grow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.output_target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.composite_pipeline);
            rpass.set_bind_group(0, bg, &[full_off]);
            rpass.draw(0..4, 0..1);
        }

        // Verify EVERY staged post slot `1..=post_count` is intact in staging.
        for i in 1..=post_count {
            let off = i * (UNIFORM_SLOT_STRIDE as usize);
            let stored: PostUniformRaw =
                *bytemuck::from_bytes(&comp.post_staging[off..off + std::mem::size_of::<PostUniformRaw>()]);
            assert_eq!(stored.offset_xy[0], i as f32);
            assert_eq!(stored.p0[2], i as f32);
        }

        // Flush staged rings to the current buffers (exactly like render_scene_with_extras step 13),
        // then call present_to_surface_view() on the SAME CommandEncoder BEFORE submit!
        queue.write_buffer(
            &comp.post_buf,
            0,
            &comp.post_staging[..post_cursor * (UNIFORM_SLOT_STRIDE as usize)],
        );
        queue.write_buffer(
            &comp.plane_color_buf,
            0,
            &comp.plane_color_staging[..color_cursor * (UNIFORM_SLOT_STRIDE as usize)],
        );
        comp.present_to_surface_view(
            device,
            queue,
            &mut enc,
            &present_surface.view,
            TARGET_FORMAT,
            [32, 32],
            wgpu::Color::BLACK,
            &RenderSettings::default(),
        );
        queue.submit(Some(enc.finish()));

        // Verify GPU readbacks for BOTH pre-grow passes (old buffers), post-grow passes (new buffers),
        // and dedicated present_post_buf output!
        let px_red_before = readback_texture_rgba(device, queue, &comp.plane_targets[1]._texture, 32, 32);
        assert_eq!(
            &px_red_before[..4],
            &[255, 0, 0, 255],
            "pre-grow plane_color pass must read flushed prefix from retired buffer, not zeroes"
        );
        let px_blue_after = readback_texture_rgba(device, queue, &comp.plane_targets[2]._texture, 32, 32);
        assert_eq!(
            &px_blue_after[..4],
            &[0, 0, 255, 255],
            "post-grow plane_color pass must read exact slot from grown buffer"
        );
        let px_post_before = readback_texture_rgba(device, queue, &comp.plane_targets[3]._texture, 32, 32);
        assert!(
            (px_post_before[0] as i32 - 128).abs() <= 2 && (px_post_before[3] as i32 - 128).abs() <= 2,
            "pre-grow post pass must read flushed alpha=0.5 prefix from retired buffer, got {:?}",
            &px_post_before[..4]
        );
        let px_output = readback_texture_rgba(device, queue, &comp.output_target.texture, 32, 32);
        assert_eq!(
            &px_output[..4],
            &[255, 0, 0, 255],
            "post-grow composite pass must read exact slot from grown post_buf"
        );
        let px_present = readback_texture_rgba(device, queue, &present_surface.texture, 32, 32);
        assert_eq!(
            &px_present[..4],
            &[255, 0, 0, 255],
            "present_to_surface_view must render cleanly via dedicated present_post_buf without colliding with scene post slots"
        );
    }

    #[test]
    fn long_frames_submitted_in_parts_render_like_a_single_submit() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let filter = |kind: &str| AppearanceFilter {
            filter_type: Some(kind.into()),
            size: Some(2.0),
            x: Some(1.0),
            y: Some(-1.0),
            color: Some(WireColor::Hex("#ff8800".into())),
            ..Default::default()
        };
        let color = AppearanceFilter {
            filter_type: Some("color".into()),
            color: Some(WireColor::Matrix(
                [0.2, 0.7, 0.1, 0.5, 0.2, 0.3, 0.1, 0.1, 0.8, 0.1, 0.0, 0.0]
                    .into_iter()
                    .map(crate::protocol::WireColorEntry::Num)
                    .collect(),
            )),
            ..Default::default()
        };
        let chains = [
            vec![filter("outline"), color.clone()],
            vec![filter("blur")],
            vec![color, filter("drop_shadow"), filter("outline")],
        ];
        let atoms = (0..36u64)
            .map(|idx| {
                let mut atom = make_tile_atom(
                    100 + idx,
                    (idx % 3) as i32,
                    (idx / 3 % 3) as i32,
                    "white.dmi",
                    None,
                );
                atom.app = Arc::new(App {
                    i: Some("white.dmi".into()),
                    p: Some((idx % 2) as i32),
                    l: Some(3.0),
                    x: Some((idx % 7) as f32 - 3.0),
                    c: Some(WireColor::Hex(
                        format!("#{:02x}c0{:02x}", idx * 5 % 256, idx * 11 % 256).into(),
                    )),
                    a: Some(180.0),
                    filters: Some(chains[idx as usize % 3].clone()),
                    ..Default::default()
                });
                atom
            })
            .collect();
        let mut view = make_3x3_view(atoms);
        view.pipeline = true;
        let mut camera = CameraFollow::new(false);
        camera.on_view(&view, 0.0);
        let render = |passes_per_submit| {
            let (device, queue) = (&gpu.device, &gpu.queue);
            let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
            assert_eq!(
                comp.passes_per_submit,
                default_passes_per_submit_for_backend(&gpu.info.backend)
            );
            comp.passes_per_submit = passes_per_submit;
            let assets = AssetManager::new(16);
            assets.insert_sheet(make_solid_sheet("white.dmi", 32, 32, [255, 255, 255, 255]));
            let settings = RenderSettings::default();
            let surface = create_offscreen_target(
                device,
                "test_long_frame",
                96,
                96,
                gpu.supports_view_formats,
            );
            let mut enc = device.create_command_encoder(&Default::default());
            comp.render_scene_with_extras(
                device,
                queue,
                &mut enc,
                Some(&view),
                &camera,
                &assets,
                &settings,
                DpiScale::new(1.0),
                0.0,
                0.0,
                None,
            );
            comp.present_to_surface_view(
                device,
                queue,
                &mut enc,
                &surface.view,
                TARGET_FORMAT,
                [96, 96],
                wgpu::Color::BLACK,
                &settings,
            );
            queue.submit(Some(enc.finish()));
            (
                comp.submitted_passes,
                readback_texture_rgba(device, queue, &surface.texture, 96, 96),
            )
        };
        let (split_at, whole) = render(usize::MAX);
        assert_eq!(split_at, 0);
        let (zero_split, zero_px) = render(0);
        assert_eq!(zero_split, 0, "passes_per_submit == 0 must not submit empty encoders");
        assert!(whole == zero_px, "zero threshold must match single submit");
        let (split_at, parts) = render(1);
        assert!(split_at > 0);
        assert!(whole.iter().any(|&byte| byte != whole[0]));
        assert!(whole == parts, "splitting a frame changed its pixels");
    }

    #[test]
    fn long_frames_split_matches_single_with_ring_growth_relays_and_star_targets() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut atoms = Vec::with_capacity(620);
        // Plane -2 (`early_target`, non-star visible plane referenced by plane 10): renders into
        // its own dedicated slot and queues into `pending_composites` BEFORE plane 0 grows both
        // uniform rings and submits mid-frame chunks!
        atoms.push(AtomRow {
            id: 1,
            x: 1,
            y: 1,
            rank: 0,
            name: "early_tile".into(),
            app: Arc::new(App {
                i: Some("blue.dmi".into()),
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
        });
        // Plane 0: green floor at center (1, 1) + 600 sprites with chained `color -> color`
        // (straight-alpha intermediate) and 4 `outline` filters to exceed BOTH
        // INITIAL_PLANE_COLOR_SLOTS (1024) and INITIAL_POST_SLOTS (2048).
        atoms.push(make_tile_atom(2, 1, 1, "floor.dmi", None));
        let tint_a = AppearanceFilter {
            filter_type: Some("color".into()),
            color: Some(WireColor::Matrix(
                [
                    0.8, 0.2, 0.0, 0.0,
                    0.0, 0.9, 0.1, 0.0,
                    0.1, 0.0, 0.9, 0.0,
                    0.0, 0.0, 0.0, 1.0,
                    0.0, 0.0, 0.0, 0.0,
                ]
                .into_iter()
                .map(crate::protocol::WireColorEntry::Num)
                .collect(),
            )),
            ..Default::default()
        };
        let tint_b = AppearanceFilter {
            filter_type: Some("color".into()),
            color: Some(WireColor::Matrix(
                [
                    1.0, 0.0, 0.0, 0.0,
                    0.0, 0.75, 0.0, 0.0,
                    0.0, 0.0, 1.0, 0.0,
                    0.0, 0.0, 0.0, 1.0,
                    0.05, 0.0, 0.0, 0.0,
                ]
                .into_iter()
                .map(crate::protocol::WireColorEntry::Num)
                .collect(),
            )),
            ..Default::default()
        };
        let outline_filter = AppearanceFilter {
            filter_type: Some("outline".into()),
            size: Some(1.0),
            color: Some(WireColor::Hex("#ff6600".into())),
            ..Default::default()
        };
        let heavy_filters = vec![
            tint_a,
            tint_b,
            outline_filter.clone(),
            outline_filter.clone(),
            outline_filter.clone(),
            outline_filter,
        ];
        for idx in 0..600u64 {
            atoms.push(AtomRow {
                id: 100 + idx,
                x: 0,
                y: 0,
                rank: 0,
                name: format!("heavy_{idx}").into(),
                app: Arc::new(App {
                    i: Some("white.dmi".into()),
                    p: Some(0),
                    l: Some(3.0),
                    a: Some(200.0),
                    filters: Some(heavy_filters.clone()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
        }
        // Plane 5 (`*backdrop_star`): star-target plane consumed via render_source relay on plane 10.
        atoms.push(AtomRow {
            id: 900,
            x: 2,
            y: 0,
            rank: 0,
            name: "star_producer".into(),
            app: Arc::new(App {
                i: Some("blue.dmi".into()),
                p: Some(5),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        // Plane 10: relays both `early_target` (shifted) and `*backdrop_star` + hosts a `*` sprite
        // target producer/consumer pair.
        atoms.push(AtomRow {
            id: 910,
            x: 0,
            y: 2,
            rank: 0,
            name: "relay_early".into(),
            app: Arc::new(App {
                rs: Some("early_target".into()),
                p: Some(10),
                l: Some(2.0),
                a: Some(160.0),
                x: Some(4.0),
                y: Some(-4.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        atoms.push(AtomRow {
            id: 911,
            x: 2,
            y: 0,
            rank: 0,
            name: "relay_star".into(),
            app: Arc::new(App {
                rs: Some("*backdrop_star".into()),
                p: Some(10),
                l: Some(3.0),
                a: Some(220.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        atoms.push(AtomRow {
            id: 912,
            x: 2,
            y: 1,
            rank: 0,
            name: "sprite_star_prod".into(),
            app: Arc::new(App {
                i: Some("white.dmi".into()),
                rt: Some("*sprite_star_mask".into()),
                p: Some(10),
                l: Some(4.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        atoms.push(AtomRow {
            id: 913,
            x: 2,
            y: 1,
            rank: 0,
            name: "sprite_star_cons".into(),
            app: Arc::new(App {
                i: Some("floor.dmi".into()),
                p: Some(10),
                l: Some(5.0),
                filters: Some(vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*sprite_star_mask".into()),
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
        });
        // Plane 15 (lighting, BLEND_MULTIPLY) & Plane 16 (`*emissive_mask`).
        atoms.push(AtomRow {
            id: 920,
            x: 1,
            y: 1,
            rank: 0,
            name: "light_center".into(),
            app: Arc::new(App {
                i: Some("white.dmi".into()),
                p: Some(15),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        atoms.push(AtomRow {
            id: 921,
            x: 2,
            y: 2,
            rank: 0,
            name: "emissive_corner".into(),
            app: Arc::new(App {
                i: Some("white.dmi".into()),
                p: Some(16),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });

        let mut view = make_3x3_view(atoms);
        view.pipeline = true;
        view.screen = vec![
            test_master(App {
                p: Some(-2),
                rt: Some("early_target".into()),
                a: Some(200.0),
                ..Default::default()
            }),
            test_master(App {
                p: Some(5),
                rt: Some("*backdrop_star".into()),
                ..Default::default()
            }),
            test_master(App {
                p: Some(16),
                rt: Some("*emissive_mask".into()),
                ..Default::default()
            }),
            test_master(App {
                p: Some(15),
                b: Some(4),
                c: Some(WireColor::Hex("#f0fff0".into())),
                filters: Some(vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*emissive_mask".into()),
                    flags: Some(1),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
        ];

        let mut camera = CameraFollow::new(false);
        camera.on_view(&view, 0.0);

        let render = |passes_per_submit| {
            let (device, queue) = (&gpu.device, &gpu.queue);
            let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
            comp.passes_per_submit = passes_per_submit;
            let assets = AssetManager::new(16);
            assets.insert_sheet(make_solid_sheet("floor.dmi", 32, 32, [60, 220, 80, 255]));
            assets.insert_sheet(make_solid_sheet("white.dmi", 32, 32, [255, 255, 255, 255]));
            assets.insert_sheet(make_solid_sheet("blue.dmi", 32, 32, [40, 120, 255, 255]));
            let settings = RenderSettings::default();
            let surface = create_offscreen_target(
                device,
                "test_ring_growth_split",
                96,
                96,
                gpu.supports_view_formats,
            );
            let mut enc = device.create_command_encoder(&Default::default());
            comp.render_scene_with_extras(
                device,
                queue,
                &mut enc,
                Some(&view),
                &camera,
                &assets,
                &settings,
                DpiScale::new(1.0),
                0.0,
                0.0,
                None,
            );
            comp.present_to_surface_view(
                device,
                queue,
                &mut enc,
                &surface.view,
                TARGET_FORMAT,
                [96, 96],
                wgpu::Color::BLACK,
                &settings,
            );
            queue.submit(Some(enc.finish()));
            assert!(
                comp.post_capacity > INITIAL_POST_SLOTS,
                "expected post_buf growth, got capacity {}",
                comp.post_capacity
            );
            assert!(
                comp.plane_color_capacity > INITIAL_PLANE_COLOR_SLOTS,
                "expected plane_color_buf growth, got capacity {}",
                comp.plane_color_capacity
            );
            assert!(comp.flushed_post_slots > INITIAL_POST_SLOTS);
            assert!(comp.flushed_color_slots > INITIAL_PLANE_COLOR_SLOTS);
            (
                comp.submitted_passes,
                readback_texture_rgba(device, queue, &surface.texture, 96, 96),
            )
        };

        let (single_submits, whole) = render(usize::MAX);
        assert_eq!(single_submits, 0);
        let (split_submits, parts) = render(64);
        assert!(
            split_submits > 2000,
            "expected many passes split across mid-frame submits, got {split_submits}"
        );
        // Verify the lit green center tile (1, 1) and relayed `*backdrop_star` tile (2, 0) actually
        // rendered non-black pixels (not silently culled or zeroed by buffer growth).
        let center_px = &whole[((48 * 96) + 48) * 4..((48 * 96) + 48) * 4 + 4];
        assert!(
            center_px[1] >= 180 && center_px[3] == 255,
            "lit center green floor must render brightly, got {center_px:?}"
        );
        assert!(whole.iter().any(|&b| b != whole[0]));
        assert!(
            whole == parts,
            "mid-frame splitting with uniform ring growth + relays + star targets diverged from single submit"
        );
    }

    #[test]
    fn incremental_uniform_flush_tracks_ranges_growth_and_ceiling_clamping() {
        // 1. Pure range/offset unit verification.
        assert_eq!(uniform_flush_slot_range(0, 0, 2048), None);
        assert_eq!(uniform_flush_slot_range(0, 100, 2048), Some(0..100));
        assert_eq!(uniform_flush_slot_range(100, 100, 2048), None);
        assert_eq!(uniform_flush_slot_range(100, 250, 2048), Some(100..250));
        assert_eq!(uniform_flush_slot_range(250, 2048, 2048), Some(250..2048));
        assert_eq!(uniform_flush_slot_range(2048, 2048, 2048), None);
        // Hard ceiling clamp: re-upload strictly the single tail slot `capacity - 1`.
        assert_eq!(uniform_flush_slot_range(2048, 2049, 2048), Some(2047..2048));
        assert_eq!(uniform_flush_slot_range(2049, 2049, 2048), None);
        assert_eq!(uniform_flush_slot_range(2049, 2055, 2048), Some(2047..2048));
        // Jumping across the ceiling in a single chunk uploads `[flushed..capacity]`.
        assert_eq!(uniform_flush_slot_range(500, 2055, 2048), Some(500..2048));
        // Degenerate capacities.
        assert_eq!(uniform_flush_slot_range(0, 5, 0), None);
        assert_eq!(uniform_flush_slot_range(0, 1, 1), Some(0..1));
        assert_eq!(uniform_flush_slot_range(1, 2, 1), Some(0..1));
        assert_eq!(uniform_flush_slot_range(2, 2, 1), None);

        // 2. Live GPU test verifying incremental flush across a chunk submit AND mid-frame grow.
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 16, 16);
        comp.ensure_plane_targets(device, 6);

        let mut enc = device.create_command_encoder(&Default::default());
        {
            let _clr = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_inc_seed_white"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[0].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }

        // Chunk 1: stage slot 0 (pure red), draw to target[1], flush ONLY 0..1, and submit!
        let mut color_cursor = 0usize;
        let red_cm = ColorMatrixGpu {
            cm0: [1.0, 0.0, 0.0, 0.0],
            cm1: [0.0; 4],
            cm2: [0.0; 4],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        };
        let red_off =
            comp.stage_plane_color_slot(device, queue, &mut color_cursor, red_cm, false, false);
        comp.ensure_plane_color_bg(device, BgTexKey::PlaneTarget(0));
        {
            let bg = &comp.cached_plane_color_bgs[&BgTexKey::PlaneTarget(0)];
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_inc_chunk1_red"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[1].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.plane_color_pipeline);
            rpass.set_bind_group(0, bg, &[red_off]);
            rpass.draw(0..4, 0..1);
        }
        comp.flush_uniform_slots(queue, 0, color_cursor);
        assert_eq!(comp.flushed_color_slots, 1);
        assert_eq!(comp.flushed_post_slots, 0);
        queue.submit(Some(enc.finish()));

        // Chunk 2: stage slot 1 (pure green) on the SAME old buffer, record pass to target[2],
        // then stage past INITIAL_PLANE_COLOR_SLOTS so `ensure_plane_color_capacity` flushes ONLY
        // the incremental suffix `1..INITIAL_PLANE_COLOR_SLOTS` to old_buf and resets flushed to 0.
        let mut enc2 = device.create_command_encoder(&Default::default());
        let green_cm = ColorMatrixGpu {
            cm0: [0.0; 4],
            cm1: [0.0, 1.0, 0.0, 0.0],
            cm2: [0.0; 4],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        };
        let green_off =
            comp.stage_plane_color_slot(device, queue, &mut color_cursor, green_cm, false, false);
        assert_eq!(green_off, UNIFORM_SLOT_STRIDE as u32);
        comp.ensure_plane_color_bg(device, BgTexKey::PlaneTarget(0));
        {
            let bg = &comp.cached_plane_color_bgs[&BgTexKey::PlaneTarget(0)];
            let mut rpass = enc2.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_inc_chunk2_green_pre_grow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[2].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.plane_color_pipeline);
            rpass.set_bind_group(0, bg, &[green_off]);
            rpass.draw(0..4, 0..1);
        }

        // Trigger growth of `plane_color_buf`.
        let blue_cm = ColorMatrixGpu {
            cm0: [0.0; 4],
            cm1: [0.0; 4],
            cm2: [0.0, 0.0, 1.0, 0.0],
            cm3: [0.0, 0.0, 0.0, 1.0],
            cm_offset: [0.0; 4],
        };
        let mut blue_off = 0u32;
        while color_cursor <= INITIAL_PLANE_COLOR_SLOTS {
            blue_off = comp.stage_plane_color_slot(
                device,
                queue,
                &mut color_cursor,
                blue_cm,
                false,
                false,
            );
        }
        assert!(comp.plane_color_capacity > INITIAL_PLANE_COLOR_SLOTS);
        assert_eq!(
            comp.flushed_color_slots, 0,
            "swapping in grown buffer must reset flushed_color_slots to 0"
        );

        // Draw BOTH pre-growth `red_off` (deferred-offset invariant!) and post-growth `blue_off`
        // using the NEW grown buffer.
        comp.ensure_plane_color_bg(device, BgTexKey::PlaneTarget(0));
        {
            let bg = &comp.cached_plane_color_bgs[&BgTexKey::PlaneTarget(0)];
            let mut rpass = enc2.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_inc_chunk2_deferred_red_on_new_buf"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[3].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.plane_color_pipeline);
            rpass.set_bind_group(0, bg, &[red_off]);
            rpass.draw(0..4, 0..1);
        }
        {
            let bg = &comp.cached_plane_color_bgs[&BgTexKey::PlaneTarget(0)];
            let mut rpass = enc2.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test_inc_chunk2_blue_post_grow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &comp.plane_targets[4].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&comp.plane_color_pipeline);
            rpass.set_bind_group(0, bg, &[blue_off]);
            rpass.draw(0..4, 0..1);
        }
        comp.flush_uniform_slots(queue, 0, color_cursor);
        assert_eq!(comp.flushed_color_slots, color_cursor);
        queue.submit(Some(enc2.finish()));

        assert_eq!(
            &readback_texture_rgba(device, queue, &comp.plane_targets[1]._texture, 16, 16)[..4],
            &[255, 0, 0, 255],
            "chunk 1 pre-grow slot 0 must read pure red"
        );
        assert_eq!(
            &readback_texture_rgba(device, queue, &comp.plane_targets[2]._texture, 16, 16)[..4],
            &[0, 255, 0, 255],
            "chunk 2 pre-grow slot 1 flushed incrementally into retired buffer must read pure green"
        );
        assert_eq!(
            &readback_texture_rgba(device, queue, &comp.plane_targets[3]._texture, 16, 16)[..4],
            &[255, 0, 0, 255],
            "deferred pre-growth offset 0 bound against grown buffer must read pure red"
        );
        assert_eq!(
            &readback_texture_rgba(device, queue, &comp.plane_targets[4]._texture, 16, 16)[..4],
            &[0, 0, 255, 255],
            "post-grow slot on grown buffer must read pure blue"
        );
    }

    #[test]
    fn pass_based_submit_counts_empty_group_clears_and_gates_chunking_to_metal() {
        // 1. Default chunking policy is gated strictly to Metal.
        assert_eq!(
            default_passes_per_submit_for_backend("Metal"),
            MAX_PASSES_PER_SUBMIT
        );
        assert_eq!(default_passes_per_submit_for_backend("DX12"), usize::MAX);
        assert_eq!(default_passes_per_submit_for_backend("Vulkan"), usize::MAX);
        assert_eq!(default_passes_per_submit_for_backend("OpenGL"), usize::MAX);

        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);

        // 2. Zero-draw empty groups with unresolved alpha masks still open
        //    `dmrun_ss13_empty_group_clear` render passes; pass-based counting MUST track and
        //    chunk them so Metal cannot deadlock even when `draw_calls == 0`.
        let empty_group_atoms: Vec<AtomRow> = (0..20u64)
            .map(|idx| AtomRow {
                id: 500 + idx,
                x: (idx % 3) as i32,
                y: (idx / 3 % 3) as i32,
                rank: 0,
                name: format!("unstreamed_{idx}").into(),
                app: Arc::new(App {
                    i: Some("unstreamed_missing.dmi".into()),
                    p: Some(0),
                    l: Some(2.0),
                    filters: Some(vec![AppearanceFilter {
                        filter_type: Some("alpha".into()),
                        render_source: Some("*unresolved_mask".into()),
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
            })
            .collect();
        let mut empty_view = make_3x3_view(empty_group_atoms);
        empty_view.pipeline = true;
        let mut cam = CameraFollow::new(false);
        cam.on_view(&empty_view, 0.0);
        let assets = AssetManager::new(16);
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        comp.passes_per_submit = 4;
        let mut enc = device.create_command_encoder(&Default::default());
        comp.render_scene_with_extras(
            device,
            queue,
            &mut enc,
            Some(&empty_view),
            &cam,
            &assets,
            &RenderSettings::default(),
            DpiScale::new(1.0),
            0.0,
            0.0,
            None,
        );
        queue.submit(Some(enc.finish()));
        assert_eq!(
            comp.telemetry.draw_calls, 0,
            "unstreamed empty alpha-masked groups must emit 0 draw calls"
        );
        assert!(
            comp.submitted_passes >= 16,
            "20 empty-group clear passes at threshold 4 must trigger mid-frame submits, got {}",
            comp.submitted_passes
        );

        // 3. Conversely, a single coalesced render pass containing many blend-bucket draw calls
        //    must count as 1 pass and NOT trigger spurious mid-frame submits.
        assets.insert_sheet(make_solid_sheet("white.dmi", 32, 32, [255, 255, 255, 255]));
        let blend_modes = [0u8, 2, 4, 2, 0, 4];
        let coalesced_atoms: Vec<AtomRow> = (0..24u64)
            .map(|idx| AtomRow {
                id: 700 + idx,
                x: (idx % 3) as i32,
                y: (idx / 3 % 3) as i32,
                rank: 0,
                name: format!("blend_{idx}").into(),
                app: Arc::new(App {
                    i: Some("white.dmi".into()),
                    p: Some(0),
                    l: Some(2.0 + idx as f32 * 0.01),
                    b: Some(blend_modes[idx as usize % blend_modes.len()]),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            })
            .collect();
        let mut coalesced_view = make_3x3_view(coalesced_atoms);
        coalesced_view.pipeline = true;
        let mut cam2 = CameraFollow::new(false);
        cam2.on_view(&coalesced_view, 0.0);
        let mut comp2 = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        comp2.passes_per_submit = 4;
        let mut enc2 = device.create_command_encoder(&Default::default());
        comp2.render_scene_with_extras(
            device,
            queue,
            &mut enc2,
            Some(&coalesced_view),
            &cam2,
            &assets,
            &RenderSettings::default(),
            DpiScale::new(1.0),
            0.0,
            0.0,
            None,
        );
        queue.submit(Some(enc2.finish()));
        assert!(
            comp2.telemetry.draw_calls >= 16,
            "expected >=16 draw calls across blend-bucket switches, got {}",
            comp2.telemetry.draw_calls
        );
        assert_eq!(
            comp2.submitted_passes, 0,
            "single coalesced render pass must NOT trigger spurious mid-frame submits"
        );
        assert_eq!(
            comp2.unsubmitted_passes, 1,
            "single coalesced world plane pass must count as exactly 1 pass"
        );
    }

    #[test]
    fn many_color_filter_sprites_do_not_clobber_lighting_plane_or_present() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("floor.dmi", 32, 32, [60, 220, 80, 255]));
        assets.insert_sheet(make_solid_sheet("white.dmi", 32, 32, [255, 255, 255, 255]));

        // Build a 3x3 world with:
        // - Green floor on plane 0 at center tile (1, 1)
        // - 600 sprites at corner tile (0, 0), each with 2 chained `color` filters and 4 `outline`
        //   filters -> >1,200 color filter slots (> INITIAL_PLANE_COLOR_SLOTS = 1024) AND >3,000
        //   post slots (> INITIAL_POST_SLOTS = 2048), triggering mid-frame growth of BOTH rings!
        // - Lighting plane (plane 15, BLEND_MULTIPLY) with a trailing `alpha` mask filter sourcing
        //   `*emissive_mask` (plane 16) + a bright white light at center tile (1, 1) and plane color
        //   matrix — the exact SS13 pattern that previously turned pitch black on slot 1023/255 collision!
        let mut atoms = Vec::with_capacity(605);
        atoms.push(make_tile_atom(1, 1, 1, "floor.dmi", None));

        let identity_color_filter = AppearanceFilter {
            filter_type: Some("color".into()),
            color: Some(WireColor::Matrix(
                [
                    1.0, 0.0, 0.0, 0.0,
                    0.0, 1.0, 0.0, 0.0,
                    0.0, 0.0, 1.0, 0.0,
                    0.0, 0.0, 0.0, 1.0,
                    0.0, 0.0, 0.0, 0.0,
                ]
                .into_iter()
                .map(crate::protocol::WireColorEntry::Num)
                .collect(),
            )),
            ..Default::default()
        };
        let outline_filter = AppearanceFilter {
            filter_type: Some("outline".into()),
            size: Some(1.0),
            color: Some(WireColor::Hex("#ff00ff".into())),
            ..Default::default()
        };
        let heavy_filters = vec![
            identity_color_filter.clone(),
            identity_color_filter,
            outline_filter.clone(),
            outline_filter.clone(),
            outline_filter.clone(),
            outline_filter,
        ];
        for idx in 0..600u64 {
            atoms.push(AtomRow {
                id: 100 + idx,
                x: 0,
                y: 0,
                rank: 0,
                name: format!("dyed_{idx}").into(),
                app: Arc::new(App {
                    i: Some("white.dmi".into()),
                    p: Some(0),
                    l: Some(3.0),
                    filters: Some(heavy_filters.clone()),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            });
        }
        // Bright white lighting tile covering center tile (1, 1) on lighting plane 15.
        atoms.push(AtomRow {
            id: 2000,
            x: 1,
            y: 1,
            rank: 0,
            name: "light_center".into(),
            app: Arc::new(App {
                i: Some("white.dmi".into()),
                p: Some(15),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });
        // Emissive mask sprite on tile (2, 2) so `*emissive_mask` is non-empty and alpha mask runs.
        atoms.push(AtomRow {
            id: 2001,
            x: 2,
            y: 2,
            rank: 0,
            name: "emissive_corner".into(),
            app: Arc::new(App {
                i: Some("white.dmi".into()),
                p: Some(16),
                l: Some(2.0),
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        });

        let mut view = make_3x3_view(atoms);
        view.pipeline = true;
        view.screen = vec![
            // Emissive mask plane (`*emissive_mask`)
            test_master(App {
                p: Some(16),
                rt: Some("*emissive_mask".into()),
                ..Default::default()
            }),
            // Lighting plane (`BLEND_MULTIPLY = 4`) with inverse alpha mask against `*emissive_mask`
            // and a plane color matrix (both `post_buf` and `plane_color_buf` after overflow!).
            test_master(App {
                p: Some(15),
                b: Some(4),
                c: Some(WireColor::Hex("#ffffff".into())),
                filters: Some(vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*emissive_mask".into()),
                    flags: Some(1), // MASK_INVERSE: keep lighting everywhere outside emissive corner
                    ..Default::default()
                }]),
                ..Default::default()
            }),
        ];

        let mut camera = CameraFollow::new(false);
        camera.on_view(&view, 0.0);
        let present_surface =
            create_offscreen_target(device, "test_heavy_present", 96, 96, gpu.supports_view_formats);
        let mut enc = device.create_command_encoder(&Default::default());
        comp.render_scene_with_extras(
            device,
            queue,
            &mut enc,
            Some(&view),
            &camera,
            &assets,
            &RenderSettings::default(),
            DpiScale::new(1.0),
            0.0,
            0.0,
            None,
        );
        comp.present_to_surface_view(
            device,
            queue,
            &mut enc,
            &present_surface.view,
            TARGET_FORMAT,
            [96, 96],
            wgpu::Color::BLACK,
            &RenderSettings::default(),
        );
        queue.submit(Some(enc.finish()));

        assert!(
            comp.post_capacity > INITIAL_POST_SLOTS,
            "expected >{INITIAL_POST_SLOTS} post slots to grow post_buf, got capacity {}",
            comp.post_capacity
        );
        assert!(
            comp.plane_color_capacity > INITIAL_PLANE_COLOR_SLOTS,
            "expected >{INITIAL_PLANE_COLOR_SLOTS} color slots to grow plane_color_buf, got capacity {}",
            comp.plane_color_capacity
        );

        let rgba = readback_texture_rgba(device, queue, &present_surface.texture, 96, 96);
        let center_off = ((48 * 96) + 48) * 4;
        let center_px = &rgba[center_off..center_off + 4];
        assert!(
            center_px[1] >= 200 && center_px[0] <= 80 && center_px[2] <= 100 && center_px[3] == 255,
            "lit green floor at center must stay bright green (not black-screened by ring overflow or present collision), got {center_px:?}"
        );
    }

    #[test]
    fn static_atom_cache_reuses_unchanged_atoms_invalidates_on_app_or_pos_change_and_matches_uncached() {
        let floor_app = Arc::new(App {
            i: Some("icons/turf/floors.dmi".into()),
            s: Some("plating".into()),
            p: Some(0),
            l: Some(2.0),
            ..Default::default()
        });
        let alt_app = Arc::new(App {
            i: Some("icons/turf/floors.dmi".into()),
            s: Some("tile_alt".into()),
            p: Some(0),
            l: Some(2.0),
            ..Default::default()
        });
        let hud_app = Arc::new(App {
            i: Some("icons/hud/ui.dmi".into()),
            s: Some("btn".into()),
            p: Some(40),
            l: Some(20.0),
            ..Default::default()
        });

        let make_atom = |id: u64, x: i32, y: i32, app: &Arc<App>| AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: format!("a{id}").into(),
            app: Arc::clone(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let make_scr = |id: u64, loc: &str, app: &Arc<App>| crate::protocol::ScreenObjRow {
            id,
            screen_loc: Arc::from(loc),
            name: format!("s{id}").into(),
            app: Arc::clone(app),
        };

        // Frame 1: 10 static atoms + 2 HUD screen objects.
        let mut atoms1: Vec<AtomRow> = (1..=10)
            .map(|i| make_atom(i, i as i32, 5, &floor_app))
            .collect();
        let scr1 = vec![
            make_scr(101, "1,1", &hud_app),
            make_scr(102, "2,1", &hud_app),
        ];

        let mut cache = StaticAtomCache::new();
        let run_rebuild = |cache: &mut StaticAtomCache,
                           atoms: &[AtomRow],
                           screens: &[crate::protocol::ScreenObjRow]|
         -> Vec<StaticOpEntry> {
            cache.begin_view_rebuild();
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut pa = Vec::new();
            let mut seq = 1u64;
            for atom in atoms {
                let key = StaticAtomCacheKey::from_atom(atom, false, 1.0);
                if cache
                    .try_reuse_atom(key, &mut seq, &mut ops, &mut mt, &mut pa)
                    .is_none()
                {
                    cache.flatten_and_cache_atom(atom, key, false, 1.0, &mut seq, &mut ops, &mut mt, &mut pa);
                }
            }
            for scr in screens {
                let key = StaticScreenCacheKey::from_screen(scr, 15, 15, false, 0);
                if cache
                    .try_reuse_screen(key, &mut seq, &mut ops, &mut mt, &mut pa)
                    .is_none()
                {
                    let positions = parse_screen_positions(&scr.screen_loc, 15, 15);
                    cache.flatten_and_cache_screen(
                        scr,
                        &scr.app,
                        &positions,
                        None,
                        false,
                        key,
                        &mut seq,
                        &mut ops,
                        &mut mt,
                        &mut pa,
                    );
                }
            }
            cache.finish_view_rebuild();
            ops
        };

        let ops1 = run_rebuild(&mut cache, &atoms1, &scr1);
        assert_eq!(cache.atom_misses, 10);
        assert_eq!(cache.atom_hits, 0);
        assert_eq!(cache.screen_misses, 2);
        assert_eq!(cache.screen_hits, 0);
        assert_eq!(ops1.len(), 12);

        // Attach a synthetic pre-baked cell onto unchanged atom #2 and changed atom #9.
        let synthetic_bake = CachedBakedSprite {
            sheet_idx: 3,
            sheet_serial: 77,
            atlas_layer: 1,
            atlas_gen: 5,
            static_uv: [0.0, 0.0, 0.25, 0.25],
            size: [32.0, 32.0],
            dmi_anim: None,
            has_movement_state: false,
            has_finite_loop: false,
            oversized_sheet: false,
            is_empty: false,
        };
        let op_atom2 = ops1.iter().find(|o| o.id == 2).unwrap();
        let op_atom9 = ops1.iter().find(|o| o.id == 9).unwrap();
        cache.store_bake(op_atom2.cache_slot, op_atom2.cache_op_idx, synthetic_bake.clone());
        cache.store_bake(op_atom9.cache_slot, op_atom9.cache_op_idx, synthetic_bake);

        // Frame 2 (1-tile step):
        // - atom 1 departs; atoms 2..=8 stay identical (7 hits)
        // - atom 9 changes `app` pointer -> miss
        // - atom 10 moves position `(10, 5) -> (10, 6)` -> miss
        // - atom 11 enters -> miss
        // - scr 101 stays identical -> hit; scr 102 changes `app` -> miss
        atoms1.remove(0);
        atoms1.iter_mut().find(|a| a.id == 9).unwrap().app = Arc::clone(&alt_app);
        atoms1.iter_mut().find(|a| a.id == 10).unwrap().y = 6;
        atoms1.push(make_atom(11, 11, 5, &floor_app));
        let scr2 = vec![
            scr1[0].clone(),
            make_scr(102, "2,1", &alt_app),
        ];

        let ops2 = run_rebuild(&mut cache, &atoms1, &scr2);
        assert_eq!(cache.atom_hits, 7, "7 unchanged atoms must hit StaticAtomCache");
        assert_eq!(cache.atom_misses, 10 + 3, "changed app, moved pos, and new atom must miss");
        assert_eq!(cache.screen_hits, 1, "unchanged HUD object must hit StaticAtomCache");
        assert_eq!(cache.screen_misses, 2 + 1, "changed HUD object must miss");

        // Unchanged atom #2 retained its pre-baked sprite cell across the view rebuild.
        let reused_op2 = ops2.iter().find(|o| o.id == 2).unwrap();
        assert!(reused_op2.cached_bake.is_some());
        assert_eq!(reused_op2.cached_bake.as_ref().unwrap().sheet_serial, 77);
        assert_eq!(reused_op2.state.as_ref(), "plating");

        // Changed-app atom #9 and moved atom #10 invalidated and rebuilt cleanly.
        let rebuilt_op9 = ops2.iter().find(|o| o.id == 9).unwrap();
        assert!(rebuilt_op9.cached_bake.is_none());
        assert_eq!(rebuilt_op9.state.as_ref(), "tile_alt");
        let rebuilt_op10 = ops2.iter().find(|o| o.id == 10).unwrap();
        assert!(rebuilt_op10.cached_bake.is_none());
        assert_eq!(rebuilt_op10.ty, 6);

        // Verify exact ordering & field parity against uncached flatten_atom_with_side_map + order_grouped_ops.
        let mut raw_ops = Vec::new();
        let mut raw_mt = Vec::new();
        let mut raw_seq = 1u64;
        for atom in &atoms1 {
            flatten_atom_with_side_map(atom, &mut raw_ops, &mut raw_mt, &mut raw_seq, None, None, false);
        }
        for scr in &scr2 {
            for abs in parse_screen_positions(&scr.screen_loc, 15, 15) {
                let fake = AtomRow {
                    id: scr.id,
                    x: 0,
                    y: 0,
                    rank: 2,
                    name: Arc::clone(&scr.name),
                    app: Arc::clone(&scr.app),
                    glide: None,
                    loc: None,
                    anchor_x: None,
                    anchor_y: None,
                    loc_mouse: None,
                    loc_plane: None,
                };
                flatten_atom_with_side_map(&fake, &mut raw_ops, &mut raw_mt, &mut raw_seq, Some(abs), None, false);
            }
        }
        let ordered_cached = order_grouped_static_ops(ops2, false);
        let ordered_raw = order_grouped_ops(raw_ops);
        assert_eq!(ordered_cached.len(), ordered_raw.len());
        for (c, r) in ordered_cached.iter().zip(ordered_raw.iter()) {
            assert_eq!(c.id, r.id);
            assert_eq!(c.plane, r.plane);
            assert_eq!(c.tx, r.tx);
            assert_eq!(c.ty, r.ty);
            assert_eq!(c.icon.as_ref(), r.icon.as_str());
            assert_eq!(c.state.as_ref(), r.state.as_str());
            assert_eq!(c.seq, r.seq);
        }
    }

    #[test]
    fn incremental_static_cache_and_baked_sprites_survive_tile_step_in_compositor() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("icons/turf/floor_a.dmi", 32, 32, [50, 180, 90, 255]));
        assets.insert_sheet(make_solid_sheet("icons/turf/floor_b.dmi", 32, 32, [200, 60, 40, 255]));

        let app_a = Arc::new(App {
            i: Some("icons/turf/floor_a.dmi".into()),
            p: Some(0),
            l: Some(2.0),
            ..Default::default()
        });
        let app_b = Arc::new(App {
            i: Some("icons/turf/floor_b.dmi".into()),
            p: Some(0),
            l: Some(2.0),
            ..Default::default()
        });
        let make_a = |id: u64, x: i32, y: i32, app: &Arc<App>| AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: format!("t{id}").into(),
            app: Arc::clone(app),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };

        let mut atoms: Vec<AtomRow> = (0..9)
            .map(|i| make_a(i + 1, 9 + (i as i32 % 3), 9 + (i as i32 / 3), &app_a))
            .collect();
        let view1 = make_test_view(10, 10, atoms.clone(), Vec::new());
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;

        let _ = render_and_readback_rgba(&gpu, &mut comp, &view1, 1, &mut cam, &assets, &settings, 0.0, 0.0);
        assert_eq!(comp.static_atom_cache.atom_misses, 9);
        assert_eq!(comp.static_atom_cache.atom_hits, 0);
        assert_eq!(comp.static_atom_cache.bake_misses, 9);

        // Step 1 tile: keep 7 atoms identical, mutate atom #5 (center tile) app -> red,
        // move atom #9 by +1 tile, add edge atom #10.
        atoms.iter_mut().find(|a| a.id == 5).unwrap().app = Arc::clone(&app_b);
        atoms.iter_mut().find(|a| a.id == 9).unwrap().x += 1;
        atoms.push(make_a(10, 12, 10, &app_a));
        let view2 = make_test_view(11, 10, atoms, Vec::new());

        let _ = render_and_readback_rgba(&gpu, &mut comp, &view2, 2, &mut cam, &assets, &settings, 50.0, 0.5);
        assert_eq!(comp.static_atom_cache.atom_hits, 7, "7 unchanged tiles must hit atom cache");
        assert_eq!(comp.static_atom_cache.atom_misses, 9 + 3, "mutated, moved, and new tiles must miss");
        assert_eq!(
            comp.static_atom_cache.bake_hits, 7,
            "all 7 unchanged tiles must skip sheet/state baking via O(1) CachedBakedSprite"
        );
    }

    #[test]
    fn plane_dag_topology_cache_hits_on_identical_glide_frames_and_invalidates_on_plane_change() {
        let mut mp = MultiPlaneScratch::default();
        let mut plane_items: HashMap<i32, Vec<PlaneDrawItem>> = HashMap::new();
        plane_items.insert(0, vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 0..40 }]);
        plane_items.insert(15, vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 40..44 }]);
        plane_items.insert(16, vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 44..46 }]);
        plane_items.insert(40, vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 46..52 }]);

        let mut plane_has_world = HashSet::new();
        plane_has_world.extend([0, 15, 16]);
        let mut plane_has_screen = HashSet::new();
        plane_has_screen.insert(40);

        let mut masters: HashMap<i32, Arc<PlaneMasterInfo>> = HashMap::new();
        masters.insert(
            16,
            Arc::new(PlaneMasterInfo {
                plane_id: 16,
                transform: None,
                alpha: 1.0,
                blend_mode: 0,
                color: None,
                render_target: Some("*emissive_mask".to_string()),
                filters: Vec::new(),
            }),
        );
        masters.insert(
            15,
            Arc::new(PlaneMasterInfo {
                plane_id: 15,
                transform: None,
                alpha: 1.0,
                blend_mode: 4, // BLEND_MULTIPLY
                color: None,
                render_target: None,
                filters: vec![AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*emissive_mask".into()),
                    flags: Some(1),
                    ..Default::default()
                }],
            }),
        );

        mp.target_to_plane
            .insert("*emissive_mask".to_string(), 16);

        // 1. Initial compile (with `has_fog = true` so world/HUD split is active) -> cache miss.
        let (plan1, hit1) = planes::compile_or_reuse_plane_dag(
            &mut mp,
            &plane_items,
            &plane_has_world,
            &plane_has_screen,
            &masters,
            10,
            (1280, 800),
            GpuMemoryTier::High,
            DISCRETE_GPU_MAX_GROUP_DEPTH,
            false,
            GraphicsPreset::High,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(!hit1);
        assert_eq!(mp.dag_cache_misses, 1);
        assert_eq!(mp.dag_cache_hits, 0);
        assert!(plan1.use_world_hud_split);
        let world_order1 = mp.world.clone();
        let hud_order1 = mp.hud.clone();
        let target_slots1 = mp.target_slot_map.clone();
        assert!(world_order1.contains(&0) && world_order1.contains(&15) && world_order1.contains(&16));
        assert!(hud_order1.contains(&40));
        assert!(target_slots1.contains_key(&16));

        // Simulate runtime execution dirtying per-frame tables + glide frame changing sprite instance ranges.
        mp.evaluated.insert(0);
        mp.rendered_nonempty.insert(0, 1);
        mp.named_target_slots.insert("*emissive_mask".to_string(), 2);
        plane_items.insert(0, vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 5..95 }]);

        // 2. Identical glide frame -> O(1) cache HIT, runtime tables cleared, DAG plan preserved!
        let (plan2, hit2) = planes::compile_or_reuse_plane_dag(
            &mut mp,
            &plane_items,
            &plane_has_world,
            &plane_has_screen,
            &masters,
            10,
            (1280, 800),
            GpuMemoryTier::High,
            DISCRETE_GPU_MAX_GROUP_DEPTH,
            false,
            GraphicsPreset::High,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(hit2, "glide frame with identical plane topology must hit DAG cache");
        assert_eq!(plan2, plan1);
        assert_eq!(mp.dag_cache_hits, 1);
        assert_eq!(mp.dag_cache_misses, 1);
        assert!(mp.evaluated.is_empty(), "per-frame evaluated table must reset on cache hit");
        assert!(mp.rendered_nonempty.is_empty(), "per-frame rendered_nonempty must reset on cache hit");
        assert!(mp.named_target_slots.is_empty(), "per-frame named_target_slots must reset on cache hit");
        assert_eq!(mp.world, world_order1);
        assert_eq!(mp.hud, hud_order1);
        assert_eq!(mp.target_slot_map, target_slots1);

        // 3. Adding a new active plane invalidates cache cleanly.
        plane_items.insert(5, vec![PlaneDrawItem::Sprites { blend_bucket: 0, range: 95..99 }]);
        plane_has_world.insert(5);
        let (_plan3, hit3) = planes::compile_or_reuse_plane_dag(
            &mut mp,
            &plane_items,
            &plane_has_world,
            &plane_has_screen,
            &masters,
            10,
            (1280, 800),
            GpuMemoryTier::High,
            DISCRETE_GPU_MAX_GROUP_DEPTH,
            false,
            GraphicsPreset::High,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(!hit3, "adding a new active plane must invalidate DAG cache");
        assert_eq!(mp.dag_cache_misses, 2);
        assert!(mp.world.contains(&5));

        // 4. Changing plane master alpha/filter invalidates cache.
        masters.insert(
            15,
            Arc::new(PlaneMasterInfo {
                plane_id: 15,
                transform: None,
                alpha: 0.5,
                blend_mode: 4,
                color: None,
                render_target: None,
                filters: Vec::new(),
            }),
        );
        let (_plan4, hit4) = planes::compile_or_reuse_plane_dag(
            &mut mp,
            &plane_items,
            &plane_has_world,
            &plane_has_screen,
            &masters,
            10,
            (1280, 800),
            GpuMemoryTier::High,
            DISCRETE_GPU_MAX_GROUP_DEPTH,
            false,
            GraphicsPreset::High,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(!hit4, "changing plane master properties must invalidate DAG cache");
        assert_eq!(mp.dag_cache_misses, 3);

        // 5. Changing target size invalidates cache, then repeating hits again.
        let (plan5, hit5) = planes::compile_or_reuse_plane_dag(
            &mut mp,
            &plane_items,
            &plane_has_world,
            &plane_has_screen,
            &masters,
            10,
            (1920, 1080),
            GpuMemoryTier::High,
            DISCRETE_GPU_MAX_GROUP_DEPTH,
            false,
            GraphicsPreset::High,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(!hit5, "viewport resize must invalidate DAG cache");
        let (plan6, hit6) = planes::compile_or_reuse_plane_dag(
            &mut mp,
            &plane_items,
            &plane_has_world,
            &plane_has_screen,
            &masters,
            10,
            (1920, 1080),
            GpuMemoryTier::High,
            DISCRETE_GPU_MAX_GROUP_DEPTH,
            false,
            GraphicsPreset::High,
            false,
            false,
            false,
            true,
            false,
        );
        assert!(hit6);
        assert_eq!(plan6, plan5);
        assert_eq!(mp.dag_cache_hits, 2);
    }

    #[test]
    fn stationary_frame_cache_hits_between_infinite_animate_ticks_and_misses_on_advance_or_glide() {
        // Discrete infinite-loop `animate()` track: holds x=0 for 5 ds, then x=8 for 5 ds (repeats forever).
        let infinite_discrete_track = Some(vec![crate::protocol::AnimTrack {
            s: 10.0,
            l: Some(-1),
            st: vec![
                crate::protocol::AnimStep {
                    t: 5.0,
                    e: 0,
                    f: None,
                    v: vec![json!(["x", 0.0, 0.0])],
                },
                crate::protocol::AnimStep {
                    t: 5.0,
                    e: 0,
                    f: None,
                    v: vec![json!(["x", 8.0, 8.0])],
                },
            ],
            parallel: None,
            mode: None,
        }]);
        // Invisible (alpha = 0) infinite-loop animated plane master (common Z-level hidden plane).
        let hidden_master_track = Some(vec![crate::protocol::AnimTrack {
            s: 10.0,
            l: Some(-1),
            st: vec![crate::protocol::AnimStep {
                t: 10.0,
                e: 0,
                f: None,
                v: vec![json!(["tr", [1.0, 0.0, 0.0, 0.0, 1.0, 0.0], [1.0, 0.0, 32.0, 0.0, 1.0, 0.0]])],
            }],
            parallel: None,
            mode: None,
        }]);

        let anim_atom = AtomRow {
            id: 1,
            x: 10,
            y: 10,
            rank: 1,
            name: "inf_blinker".into(),
            app: Arc::new(App {
                i: Some("icons/obj/box.dmi".into()),
                p: Some(0),
                l: Some(2.0),
                an: infinite_discrete_track,
                ..Default::default()
            }),
            glide: None,
            loc: None,
            anchor_x: None,
            anchor_y: None,
            loc_mouse: None,
            loc_plane: None,
        };
        let hidden_pm_app = Arc::new(App {
            p: Some(22),
            f: Some(PLANE_MASTER),
            a: Some(0.0),
            an: hidden_master_track,
            ..Default::default()
        });

        // 1. Pure non-GPU hash + world_time projection + glide check (always runs without GPU).
        let mut anim_state = AnimationState::new();
        anim_state.sync_clock_at(10.5, 0.5, 100.0);
        assert!((anim_state.world_time_at(250.0, 0.0) - 12.0).abs() < 1e-6);
        assert!((anim_state.world_time_at(650.0, 0.0) - 16.0).abs() < 1e-6);
        let mut cam_pure = CameraFollow::new(true);
        let mut base_pms = HashMap::new();
        base_pms.insert(
            22,
            Arc::new(PlaneMasterInfo {
                plane_id: 22,
                transform: None,
                alpha: 0.0,
                blend_mode: 0,
                color: None,
                render_target: None,
                filters: Vec::new(),
            }),
        );
        let anim_pms = vec![(22, Arc::clone(&hidden_pm_app))];
        let dyn_atoms = vec![DynamicAtomEntry {
            atom: anim_atom.clone(),
            abs: None,
            base_seq: 1,
            loc_app: None,
            glide_only: false,
        }];
        let mut icon_to_sheet = HashMap::new();
        icon_to_sheet.insert("icons/obj/box.dmi".to_string(), 0usize);
        let dummy_region = AtlasRegion {
            layer: 0,
            x: 0,
            y: 0,
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
            width: 32,
            height: 32,
        };
        let resolved_sheets = vec![ResolvedSheet {
            serial: 1,
            width: 32,
            height: 32,
            meta: crate::scene::dmi::DmiMetadata::default(),
            region: dummy_region,
            region_gen: 1,
            sliced: false,
            has_movement_states: false,
        }];

        let wt_a = anim_state.world_time_at(100.0, 10.5);
        let wt_b = anim_state.world_time_at(250.0, 12.0);
        let wt_c = anim_state.world_time_at(650.0, 16.0);
        let h_step0_a = hash_dynamic_anim_state_impl(
            &anim_state,
            &anim_pms,
            &base_pms,
            &dyn_atoms,
            &icon_to_sheet,
            &resolved_sheets,
            None,
            &cam_pure,
            100.0,
            wt_a,
            wt_a,
        );
        let h_step0_b = hash_dynamic_anim_state_impl(
            &anim_state,
            &anim_pms,
            &base_pms,
            &dyn_atoms,
            &icon_to_sheet,
            &resolved_sheets,
            None,
            &cam_pure,
            250.0,
            wt_b,
            wt_b,
        );
        let h_step1 = hash_dynamic_anim_state_impl(
            &anim_state,
            &anim_pms,
            &base_pms,
            &dyn_atoms,
            &icon_to_sheet,
            &resolved_sheets,
            None,
            &cam_pure,
            650.0,
            wt_c,
            wt_c,
        );
        assert!(h_step0_a.is_some());
        assert_eq!(
            h_step0_a, h_step0_b,
            "infinite-loop animate() between discrete ticks (plus alpha=0 animated plane master) must hash identically"
        );
        assert_ne!(
            h_step0_a, h_step1,
            "quantized dynamic anim hash must change immediately when discrete animation advances"
        );

        // Smooth continuous linear animation wakes smoothly on sub-pixel 1/8-px steps.
        let smooth_dyn = vec![DynamicAtomEntry {
            atom: AtomRow {
                app: Arc::new(App {
                    i: Some("icons/obj/box.dmi".into()),
                    an: Some(vec![crate::protocol::AnimTrack {
                        s: 10.0,
                        l: Some(-1),
                        st: vec![crate::protocol::AnimStep {
                            t: 10.0,
                            e: 0,
                            f: None,
                            v: vec![json!(["x", 0.0, 32.0])],
                        }],
                        parallel: None,
                        mode: None,
                    }]),
                    ..Default::default()
                }),
                ..anim_atom.clone()
            },
            abs: None,
            base_seq: 1,
            loc_app: None,
            glide_only: false,
        }];
        let hs0 = hash_dynamic_anim_state_impl(
            &anim_state,
            &[],
            &base_pms,
            &smooth_dyn,
            &icon_to_sheet,
            &resolved_sheets,
            None,
            &cam_pure,
            100.0,
            10.0,
            10.0,
        );
        let hs1 = hash_dynamic_anim_state_impl(
            &anim_state,
            &[],
            &base_pms,
            &smooth_dyn,
            &icon_to_sheet,
            &resolved_sheets,
            None,
            &cam_pure,
            116.0,
            10.16,
            10.16,
        );
        assert_ne!(hs0, hs1, "smooth continuous animate() must stay fluid at high refresh");

        // Active camera glide must be detected and defeat stationary frame skipping.
        let mut glide_view_a = make_test_view(10, 10, vec![anim_atom.clone()], Vec::new());
        glide_view_a.eye_id = Some(1);
        cam_pure.on_view(&glide_view_a, 800.0);
        assert!(!cam_pure.has_active_glides(800.0));
        let mut glide_view_b = glide_view_a.clone();
        glide_view_b.cx = 11;
        glide_view_b.atoms[0].x = 11;
        glide_view_b.atoms[0].glide = Some(4.0);
        cam_pure.on_view(&glide_view_b, 850.0);
        assert!(
            cam_pure.has_active_glides(860.0),
            "1-tile step with glide speed must keep camera.has_active_glides=true"
        );

        // Active flick must force None so flick frames never skip.
        anim_state.apply_flick(
            &crate::protocol::FlickMsg {
                id: 1,
                kind: "state".to_string(),
                value: "spark".to_string(),
                icon: None,
            },
            0.1,
            Some(0.3),
        );
        assert_eq!(
            hash_dynamic_anim_state_impl(
                &anim_state,
                &anim_pms,
                &base_pms,
                &dyn_atoms,
                &icon_to_sheet,
                &resolved_sheets,
                None,
                &cam_pure,
                150.0,
                11.0,
                11.0,
            ),
            None
        );

        // 2. Full WgpuCompositor check (can_skip_present + telemetry.frame_cache_hit + glide miss).
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("icons/obj/box.dmi", 32, 32, [180, 120, 60, 255]));

        let mut view = make_test_view(
            10,
            10,
            vec![anim_atom],
            vec![crate::protocol::ScreenObjRow {
                id: 900,
                screen_loc: Arc::from("CENTER,CENTER"),
                name: "hidden_pm".into(),
                app: hidden_pm_app,
            }],
        );
        view.wt = Some(10.5);
        view.eye_id = Some(1);

        let mut cam = CameraFollow::new(true);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = true;
        let extras = SceneExtras::default();
        let dpi = DpiScale::new(1.0);

        // Frame 1 at wt=10.5 (step 0, x=0): full render.
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 100.0, 10.5);
        assert!(!comp.telemetry.frame_cache_hit);

        // Frame 2 at wt=12.0 (now_ms=250, still step 0, x=0): MUST hit stationary frame cache!
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 250.0, 12.0, dpi),
            "stationary scene with infinite-loop animate() between discrete ticks must skip present"
        );
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        comp.render_scene_with_extras(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            Some(&view),
            &cam,
            &assets,
            &settings,
            dpi,
            250.0,
            12.0,
            None,
        );
        gpu.queue.submit(Some(enc.finish()));
        assert!(
            comp.telemetry.frame_cache_hit,
            "render_scene_with_extras must report frame_cache_hit=true between discrete animation ticks"
        );

        // Frame 3 at wt=16.0 (now_ms=650, step 1, x=8): MUST miss and re-render!
        assert!(
            !comp.can_skip_present(&cam, &assets, &settings, &extras, 650.0, 16.0, dpi),
            "advancing discrete animate() step must invalidate stationary frame cache"
        );
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 650.0, 16.0);
        assert!(!comp.telemetry.frame_cache_hit);

        // Frame 4 at wt=17.5 (now_ms=800, still step 1, x=8): hits cache again!
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 800.0, 17.5, dpi),
            "frame cache must re-engage after rendering the new discrete animation step"
        );

        // Frame 5: active camera glide (eye moves 1 tile with glide speed) -> MUST NOT skip!
        let mut moved_view = view.clone();
        moved_view.cx = 11;
        moved_view.atoms[0].x = 11;
        moved_view.atoms[0].glide = Some(4.0);
        moved_view.wt = Some(18.0);
        cam.on_view(&moved_view, 850.0);
        assert!(
            cam.has_active_glides(860.0),
            "camera must have active glide after 1-tile step"
        );
        assert!(
            !comp.can_skip_present(&cam, &assets, &settings, &extras, 860.0, 18.1, dpi),
            "active camera glide must disable stationary frame cache skipping"
        );
    }

    #[test]
    fn async_maptext_rev_bump_ignores_maptext_free_scenes_and_wakes_maptext_scenes() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("icons/obj/box.dmi", 32, 32, [180, 120, 60, 255]));
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;
        let extras = SceneExtras::default();
        let dpi = DpiScale::new(1.0);

        // 1. Scene WITHOUT maptext: bumping `maptext.revision()` (as happens when async
        //    `dmrun-cjk-font-probe` completes mid-frame) must NEVER invalidate frame skipping.
        let plain_view = make_test_view(
            10,
            10,
            vec![AtomRow {
                id: 1,
                x: 10,
                y: 10,
                rank: 0,
                name: "box".into(),
                app: Arc::new(App {
                    i: Some("icons/obj/box.dmi".into()),
                    p: Some(0),
                    l: Some(2.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            }],
            Vec::new(),
        );
        let _ = render_and_readback_rgba(&gpu, &mut comp, &plain_view, 1, &mut cam, &assets, &settings, 100.0, 1.0);
        assert!(comp.can_skip_present(&cam, &assets, &settings, &extras, 150.0, 1.5, dpi));
        // Simulate async CJK probe bumping `maptext.revision()` without touching `last_frame_sig`.
        comp.maptext.set_skin_maptext_style("font-size: 10px;");
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 200.0, 2.0, dpi),
            "maptext-free scene must still skip after async maptext revision bump"
        );

        // 2. Scene WITH maptext: wait for the one-time background CJK probe to settle first so
        //    only our explicit `maptext` revision bump triggers the wake assertion below.
        comp.maptext.wait_for_cjk_fallback_for_test();
        let mt_view = make_test_view(
            10,
            10,
            vec![AtomRow {
                id: 2,
                x: 10,
                y: 10,
                rank: 0,
                name: "label".into(),
                app: Arc::new(App {
                    i: Some("icons/obj/box.dmi".into()),
                    p: Some(0),
                    l: Some(2.0),
                    mt: Some("<span>hi</span>".into()),
                    mw: Some(64.0),
                    mh: Some(24.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
            }],
            Vec::new(),
        );
        let _ = render_and_readback_rgba(&gpu, &mut comp, &mt_view, 2, &mut cam, &assets, &settings, 250.0, 2.5);
        assert!(comp.can_skip_present(&cam, &assets, &settings, &extras, 300.0, 3.0, dpi));
        comp.maptext.set_skin_maptext_style("font-size: 12px;");
        assert!(
            !comp.can_skip_present(&cam, &assets, &settings, &extras, 350.0, 3.5, dpi),
            "scene with visible maptext must wake when maptext revision bumps"
        );
        let _ = render_and_readback_rgba(&gpu, &mut comp, &mt_view, 2, &mut cam, &assets, &settings, 350.0, 3.5);
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 400.0, 4.0, dpi),
            "scene with visible maptext must resume skipping after re-rasterizing"
        );
    }

    #[test]
    fn rc_glide_reprojection_survives_one_tile_walk_step_and_invalidates_on_structural_or_light_change() {
        let glide_key = 0x1234_5678u64;
        let logical = [640.0, 480.0];

        // 1. 1-tile walking step within 33.3ms throttle window & <=24px continuous camera drift:
        //    reprojects cleanly even though tile (10,10)->(11,10) and edge lights_hash changed!
        let uv = compute_rc_glide_reprojection_uv(
            Some(glide_key),
            glide_key,
            (10, 10),
            (11, 10),
            111,
            222,
            1000.0,
            1012.0,
            [320.0, 320.0],
            [324.0, 320.0],
            logical,
        );
        assert_eq!(uv, Some([4.0 / 640.0, 0.0]));

        // 2. Same tile with changed visible_lights hash (a light toggled on/off) -> instant invalidation!
        let same_tile_light = compute_rc_glide_reprojection_uv(
            Some(glide_key),
            glide_key,
            (10, 10),
            (10, 10),
            111,
            222,
            1000.0,
            1012.0,
            [320.0, 320.0],
            [320.0, 320.0],
            logical,
        );
        assert_eq!(same_tile_light, None);

        // 3. Throttle window expired (>= 33.3 ms) -> fresh 30 Hz RC rebuild.
        let expired = compute_rc_glide_reprojection_uv(
            Some(glide_key),
            glide_key,
            (10, 10),
            (11, 10),
            111,
            222,
            1000.0,
            1034.0,
            [320.0, 320.0],
            [324.0, 320.0],
            logical,
        );
        assert_eq!(expired, None);

        // 4. Structural change (Z-level, zoom, sight flags, extra lights, volumetric beams) -> instant invalidation.
        let structural = compute_rc_glide_reprojection_uv(
            Some(glide_key),
            glide_key ^ 1,
            (10, 10),
            (11, 10),
            111,
            111,
            1000.0,
            1012.0,
            [320.0, 320.0],
            [324.0, 320.0],
            logical,
        );
        assert_eq!(structural, None);

        // 5. Teleport (>1 tile or >24px drift) -> instant invalidation.
        let teleport_tile = compute_rc_glide_reprojection_uv(
            Some(glide_key),
            glide_key,
            (10, 10),
            (12, 10),
            111,
            222,
            1000.0,
            1012.0,
            [320.0, 320.0],
            [324.0, 320.0],
            logical,
        );
        assert_eq!(teleport_tile, None);
        let teleport_px = compute_rc_glide_reprojection_uv(
            Some(glide_key),
            glide_key,
            (10, 10),
            (11, 10),
            111,
            222,
            1000.0,
            1012.0,
            [320.0, 320.0],
            [350.0, 320.0],
            logical,
        );
        assert_eq!(teleport_px, None);
    }

    #[test]
    fn client_image_static_cache_and_dynamic_hash_track_loc_alpha_fb300() {
        // 1. StaticAtomCache key incorporates inherited loc alpha so reusing the exact same
        //    Arc<App> SecHUD row across mob alpha transitions invalidates and updates op.alpha.
        let sechud_row = AtomRow {
            id: 201,
            x: 5,
            y: 5,
            rank: 2,
            name: Arc::from(""),
            app: Arc::new(App {
                i: Some("hud.dmi".into()),
                s: Some("hudsec".into()),
                f: Some(2 | 16 | 64), // RESET_COLOR | PIXEL_SCALE | KEEP_APART (no RESET_ALPHA)
                ..Default::default()
            }),
            glide: None,
            loc: Some(100),
            anchor_x: Some(0.0),
            anchor_y: Some(0.0),
            loc_mouse: Some(1),
            loc_plane: Some(0),
        };
        let mut cache = StaticAtomCache::new();
        let run_static = |cache: &mut StaticAtomCache, inherited_alpha: f32| -> (f32, u64) {
            cache.begin_view_rebuild();
            let mut ops = Vec::new();
            let mut mt = Vec::new();
            let mut pa = Vec::new();
            let mut seq = 1u64;
            let key = StaticAtomCacheKey::from_atom(&sechud_row, false, inherited_alpha);
            if cache
                .try_reuse_atom(key, &mut seq, &mut ops, &mut mt, &mut pa)
                .is_none()
            {
                cache.flatten_and_cache_atom(
                    &sechud_row,
                    key,
                    false,
                    inherited_alpha,
                    &mut seq,
                    &mut ops,
                    &mut mt,
                    &mut pa,
                );
            }
            cache.finish_view_rebuild();
            (ops[0].alpha, cache.atom_hits)
        };

        let (a_opaque, hits0) = run_static(&mut cache, 1.0);
        assert!((a_opaque - 1.0).abs() < 1e-6);
        assert_eq!(hits0, 0);

        let (a_opaque_hit, hits1) = run_static(&mut cache, 1.0);
        assert!((a_opaque_hit - 1.0).abs() < 1e-6);
        assert_eq!(hits1, 1);

        let (a_stealth, hits2) = run_static(&mut cache, 20.0 / 255.0);
        assert!((a_stealth - 20.0 / 255.0).abs() < 1e-6);
        assert_eq!(hits2, 1, "loc alpha change must miss StaticAtomCache and re-flatten");

        let (a_stealth_hit, hits3) = run_static(&mut cache, 20.0 / 255.0);
        assert!((a_stealth_hit - 20.0 / 255.0).abs() < 1e-6);
        assert_eq!(hits3, 2, "steady stealth loc alpha hits StaticAtomCache");

        let (a_restored, hits4) = run_static(&mut cache, 1.0);
        assert!((a_restored - 1.0).abs() < 1e-6);
        assert_eq!(hits4, 2, "unstealth must miss StaticAtomCache and restore alpha=1");

        // 2. Dynamic anim hash wakes while loc animates alpha and settles once animation finishes.
        let loc_app = Arc::new(App {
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
                    v: vec![json!(["a", 255.0, 20.0])],
                }],
                parallel: None,
                mode: None,
            }]),
            ..Default::default()
        });
        assert!(app_has_root_alpha_tracks(&loc_app));
        let dyn_entries = vec![DynamicAtomEntry {
            atom: sechud_row.clone(),
            abs: None,
            base_seq: 1,
            loc_app: Some(Arc::clone(&loc_app)),
            glide_only: false,
        }];
        let anim = AnimationState::new();
        let base_pms = HashMap::new();
        let mut icon_to_sheet = HashMap::new();
        icon_to_sheet.insert("hud.dmi".to_string(), 0usize);
        let resolved_sheets = vec![ResolvedSheet {
            serial: 1,
            width: 32,
            height: 32,
            meta: crate::scene::dmi::DmiMetadata::default(),
            region: AtlasRegion {
                layer: 0,
                x: 0,
                y: 0,
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
                width: 32,
                height: 32,
            },
            region_gen: 1,
            sliced: false,
            has_movement_states: false,
        }];
        let cam = CameraFollow::new(false);
        let hash_at = |wt: f64| {
            hash_dynamic_anim_state_impl(
                &anim,
                &[],
                &base_pms,
                &dyn_entries,
                &icon_to_sheet,
                &resolved_sheets,
                None,
                &cam,
                wt * 100.0,
                wt,
                wt,
            )
        };
        let h_start = hash_at(100.0);
        let h_mid = hash_at(107.5);
        let h_end = hash_at(115.0);
        let h_after = hash_at(120.0);
        assert!(h_start.is_some());
        assert_ne!(h_start, h_mid, "hash must wake while loc fades alpha");
        assert_ne!(h_mid, h_end, "hash must advance through end of fade");
        assert_eq!(h_end, h_after, "hash must settle for stationary frame skip after fade");
    }
}
