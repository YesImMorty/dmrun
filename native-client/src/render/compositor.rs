use crate::protocol::{
    App, AppearanceFilter, AtomRow, DecodedView, FlickMsg, ThresholdValue, WireColor,
    WireColorEntry,
};
use crate::render::SHADERS_WGSL;
use crate::render::atlas::{
    AtlasRegion, EPHEMERAL_DISPLACED_PREFIX, GpuMegaAtlas, MEGA_ATLAS_SIZE,
    max_atlas_layers_for_tier_and_vram,
};
use crate::render::compute_particles::{GpuParticleSystem, ParticleEmitterDesc};
use crate::render::filters::{
    CpuCompositeSprite, CpuDisplaceSpec, CpuFilterMask, CpuFilterStage, build_alpha_mask_uniform,
    build_blur_uniform, build_color_filter_uniform, build_directional_blur_uniform,
    build_displace_uniform, build_drop_shadow_uniform, build_layer_filter_uniform,
    build_outline_uniform, build_rays_uniform, build_ripple_uniform,
    build_transformed_relay_uniform_aa, build_wave_uniform, compute_gaussian_kernel,
    cpu_composite_small_group_premul, cpu_eval_static_icon_filter_chain_premul, drop_shadow_kernel,
    extract_filter_icon_premul, filter_origin_shift, parse_bloom_threshold, parse_filter_rgba,
    sprite_source_filter_shift, sprite_source_layer_shift,
};
use crate::render::maptext::{
    DEFAULT_MAPTEXT_CACHE_BYTES, DEFAULT_MAPTEXT_GLYPH_ATLAS_SIZE, LOW_VRAM_MAPTEXT_CACHE_BYTES,
    LOW_VRAM_MAPTEXT_GLYPH_ATLAS_SIZE, MaptextEngine,
};
use crate::render::pipeline::{
    ColorFilterPairUniformRaw, ColorFilterUniformRaw, ColorMatrixGpu, GpuMemoryTier,
    PostUniformRaw, SpriteInstanceCompact, ViewportUniformRaw, pack_rgba8_unorm,
};
use crate::render::radiance_cascades::{
    OccluderRect2D, PointLight2D, RadianceCascadesPass, build_radiance_scene_grid,
    is_volumetric_beam_cone,
};
use crate::render::render_graph::{
    CompiledRenderGraph, PassKind, PlaneSpec, RenderGraphBuilder, TextureFormatDesc,
    TransientTexturePool,
};
use crate::render::scene_pace::{
    DMI_FLIP_WAKE_MARGIN, dmi_state_next_change_ds, ds_delta_to_instant, next_app_anim_change_ds,
    next_core_tracks_change_ds,
};
use crate::render::sprite_particles::{
    EmittedParticleQuad, FALLBACK_PARTICLE_DOT_KEY, SpriteParticleManager,
    generate_fallback_particle_dot_rgba,
};
use crate::scene::camera::{SEE_TURFS, is_full_xray};
use crate::scene::dmi::{
    DmiTimelineTracker, MOVEMENT_STATE_PREFIX, dir_to_slot, lookup_state,
    select_frame_index_with_loop,
};
use crate::scene::layer::{SideMapOverlapKey, resolve_side_map_overlaps};
use crate::scene::{
    Affine2D, AnimationState, AssetManager, CameraFollow, ColorMatrix, DpiScale, DrawOp,
    FOG_POLAR_BINS, FOG_POLAR_H, FOG_POLAR_W, FlattenAnimCtx, FogGrid, MaptextOp, PLANE_MASTER,
    PhysicalVec2, PlateMasterInfo, PlateRelayOp, RESET_ALPHA, SIDE_MAP, SubmapBatch,
    ViewportConfig, ZoomMode, app_has_any_tracks, app_has_root_alpha_tracks, build_fog_grid,
    build_fog_polar_map, compare_depth, compare_draw_ops,
    compute_stage_present_rect, extract_submap_batches_from_view, flatten_atom_with_side_map,
    flatten_atom_with_side_map_glide_alpha, infer_side_map,
    is_game_color_plate, is_secondary_map_screen_loc, order_grouped_ops, parse_color,
    sample_app_at, sample_app_at_with_base,
    sample_core_tracks_for_app_with_base, sample_filter_at, sample_loc_effective_alpha,
    sampled_color_to_wire, select_active_game_color_plate, side_map_offset_row, side_map_step_row,
};
use dmrun_client_core::{parse_screen_positions_for_icon, screen_loc_uses_edge_alignment};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
use std::time::Duration;

/// Lightweight non-cryptographic Fx-style hasher for internal integer/pointer maps
/// (zero extra dependencies, ~10× faster than SipHash on hot per-tick/per-frame tables).
#[derive(Default)]
struct FastFxHasher(u64);

impl Hasher for FastFxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut h = self.0;
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes(bytes[..8].try_into().unwrap());
            h = (h.rotate_left(5) ^ word).wrapping_mul(K);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let word = u64::from(u32::from_ne_bytes(bytes[..4].try_into().unwrap()));
            h = (h.rotate_left(5) ^ word).wrapping_mul(K);
            bytes = &bytes[4..];
        }
        for &b in bytes {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(K);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ (i as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write_u32(i as u32);
    }
}

type FastHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FastFxHasher>>;
type FastHashSet<K> = HashSet<K, BuildHasherDefault<FastFxHasher>>;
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
/// (retained for compatibility; pixelated maptext now packs `ATLAS_LAYER_FORCE_NEAREST` into
/// `SpriteInstanceCompact::atlas_layer` so it never splits instanced draw calls!).
const BLEND_BUCKET_FORCE_NEAREST: u8 = 0x80;
/// Bit 31 of `SpriteInstanceCompact::atlas_layer`: forces exact texel-center nearest sampling
/// in `fs_sprite_atlas` without switching sampler bind groups or splitting instanced draw calls.
const ATLAS_LAYER_FORCE_NEAREST: u32 = 1u32 << 31;
const MAX_DISPLACED_SPRITE_CACHE: usize = 8192;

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
/// Hard caps on sampler-bearing `wgpu::BindGroup` caches (sum = 896 << DX12's 2,048-sampler heap limit).
pub const MAX_CACHED_POST_BGS: usize = 384;
pub const MAX_CACHED_POST_LINEAR_BGS: usize = 384;
pub const MAX_CACHED_PLANE_COLOR_BGS: usize = 64;
pub const MAX_CACHED_COLOR_FILTER_BGS: usize = 64;
/// Upper bounds on long-session ghost-mode sheet/cell metadata tables.
pub const MAX_RESOLVED_SHEETS: usize = 4096;
pub const MAX_SLICED_CELL_CACHE: usize = 16384;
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
/// (cutting texel fetches by 16×–64× and preventing Windows GPU TDR on dilated or large soft shadows).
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
            (dilate_r > 0 || size >= 4.0)
                && u64::from(sw).saturating_mul(u64::from(sh))
                    >= HALF_RES_DILATE_SCISSOR_AREA_THRESHOLD
                && (out_w >= 512 || out_h >= 512)
        }
    }
}

/// Decide whether a `blur` filter should run on compact `filter_half_targets`.
#[inline]
pub fn should_use_half_res_blur(scissor: Option<[u32; 4]>, size: f32) -> bool {
    scissor.is_none() && size >= 2.0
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
    /// frame temporarily exceeded `max_entries`, evicting only the oldest excess entries.
    pub(super) fn prune_at_frame_start(&mut self)
    where
        K: Clone,
    {
        let len = self.entries.len();
        if len <= self.max_entries {
            return;
        }
        let excess = len - self.max_entries;
        let mut by_age: Vec<(u64, K)> = self
            .entries
            .iter()
            .map(|(k, (_, stamp))| (*stamp, k.clone()))
            .collect();
        if excess < by_age.len() {
            by_age.select_nth_unstable_by_key(excess, |(stamp, _)| *stamp);
            for (_, k) in &by_age[..excess] {
                self.entries.remove(k);
            }
        } else {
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
    FogPolar,
    FogVis,
}

#[derive(Clone)]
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

#[derive(Clone)]
struct PlaneGroupItem {
    alpha: f32,
    blend: u8,
    composed_cm: Option<ColorRun>,
    transform: Option<Affine2D>,
    pivot: [f32; 2],
    filters: Option<Arc<[AppearanceFilter]>>,
    target: Option<String>,
    origin_xy: [f32; 2],
    items: Vec<PlaneDrawItem>,
}

impl PlaneGroupItem {
    #[inline]
    fn filters_slice(&self) -> &[AppearanceFilter] {
        self.filters.as_deref().unwrap_or(&[])
    }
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

    #[inline]
    fn next_frame_change_ds(&self, time_ds: f64, elapsed_ds: Option<f64>) -> Option<f64> {
        if self.frames <= 1 || self.total_delay <= 0.0 || !self.total_delay.is_finite() {
            return None;
        }
        let n = self.frames;
        let seq_len = if self.rewind && n > 2 { 2 * n - 2 } else { n };
        if self.loop_count > 0 {
            let t = elapsed_ds.unwrap_or(time_ds).max(0.0);
            let max_total = self.total_delay * f64::from(self.loop_count);
            if t >= max_total {
                return None;
            }
            let max_rem = max_total - t;
            let mut rem = t % self.total_delay;
            for i in 0..seq_len {
                let frame_i = if i < n { i } else { 2 * n - 2 - i };
                let d = f64::from(self.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
                if rem < d {
                    return Some((d - rem).min(max_rem).max(0.0));
                }
                rem -= d;
            }
            return Some(max_rem.max(0.0));
        }
        let mut rem = time_ds.rem_euclid(self.total_delay);
        for i in 0..seq_len {
            let frame_i = if i < n { i } else { 2 * n - 2 - i };
            let d = f64::from(self.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
            if rem < d {
                return Some((d - rem).max(0.0));
            }
            rem -= d;
        }
        Some(0.0)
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
        filters: Option<Arc<[AppearanceFilter]>>,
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
        let filters = op.filters;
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
    effective_dir: Option<u8>,
    rank: u8,
    loc: Option<u64>,
    loc_mouse: Option<u8>,
    loc_plane: Option<i32>,
    inherited_alpha_bits: u32,
    side_map: bool,
    /// Under BYOND `SIDE_MAP`, vertical pixel/step offsets cross non-linear half-tile
    /// row thresholds, so include `(anchor_y + eff_py, step_y)` in the key only when `side_map`.
    /// Under `TOPDOWN_MAP`, `(x, y, px, py)` changes hit the cache and translate linearly!
    side_map_py_step_bits: Option<(u32, u32)>,
}

impl StaticAtomCacheKey {
    #[inline]
    fn from_atom(atom: &AtomRow, side_map: bool, inherited_alpha: f32) -> Self {
        let side_map_py_step_bits = side_map.then(|| {
            let py = atom.anchor_y.unwrap_or(0.0) + atom.effective_py().unwrap_or(0.0);
            let sy = atom.effective_step_y();
            (py.to_bits(), sy.to_bits())
        });
        Self {
            id: atom.id,
            app_ptr: Arc::as_ptr(&atom.app) as usize,
            effective_dir: atom.effective_dir(),
            rank: atom.rank,
            loc: atom.loc,
            loc_mouse: atom.loc_mouse,
            loc_plane: atom.loc_plane,
            inherited_alpha_bits: inherited_alpha.to_bits(),
            side_map,
            side_map_py_step_bits,
        }
    }
}

#[inline]
fn atom_cache_base_coords(atom: &AtomRow) -> (i32, i32, f32, f32) {
    (
        atom.x,
        atom.y,
        atom.anchor_x.unwrap_or(0.0) + atom.effective_px().unwrap_or(0.0),
        atom.anchor_y.unwrap_or(0.0) + atom.effective_py().unwrap_or(0.0),
    )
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
    icon_w: u32,
    icon_h: u32,
}

impl StaticScreenCacheKey {
    #[inline]
    fn from_screen(
        scr: &crate::protocol::ScreenObjRow,
        cols: i32,
        rows: i32,
        is_carrier: bool,
        plane_id: i32,
        icon_w: u32,
        icon_h: u32,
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
            icon_w,
            icon_h,
        }
    }
}

struct CachedStaticAtomEntry {
    /// Holds a strong reference to the source `Arc<App>` so its heap address cannot be
    /// freed and reused while this entry lives in `prev_entries`, guaranteeing `app_ptr`
    /// equality implies exact appearance identity.
    _pin_app: Arc<App>,
    _pin_screen_loc: Option<Arc<str>>,
    /// Base `(tx, ty, anchor_x + eff_px, anchor_y + eff_py)` captured when flattened so
    /// moving atoms without appearance changes translate linearly on cache hit!
    base_tx: i32,
    base_ty: i32,
    base_px: f32,
    base_py: f32,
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
    atom_map: FastHashMap<StaticAtomCacheKey, u32>,
    screen_map: FastHashMap<StaticScreenCacheKey, u32>,
    prev_entries: Vec<Option<CachedStaticAtomEntry>>,
    prev_atom_map: FastHashMap<StaticAtomCacheKey, u32>,
    prev_screen_map: FastHashMap<StaticScreenCacheKey, u32>,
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
            atom_map: FastHashMap::with_capacity_and_hasher(2048, Default::default()),
            screen_map: FastHashMap::with_capacity_and_hasher(256, Default::default()),
            prev_entries: Vec::with_capacity(2048),
            prev_atom_map: FastHashMap::with_capacity_and_hasher(2048, Default::default()),
            prev_screen_map: FastHashMap::with_capacity_and_hasher(256, Default::default()),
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
    #[allow(clippy::too_many_arguments)]
    fn emit_entry_translated(
        entry: &CachedStaticAtomEntry,
        cache_slot: u32,
        dtx: i32,
        dty: i32,
        dpx: f32,
        dpy: f32,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> bool {
        let base_seq = *seq;
        let has_shift = dtx != 0 || dty != 0 || dpx != 0.0 || dpy != 0.0;
        let dty_px = (dty as f32) * 32.0;
        for (op_idx, tmpl) in entry.ops.iter().enumerate() {
            let mut op = tmpl.clone();
            op.seq += base_seq;
            op.stack_seq += base_seq;
            op.group = op.group.map(|g| g + base_seq);
            op.parent_group = op.parent_group.map(|g| g + base_seq);
            op.cache_slot = cache_slot;
            op.cache_op_idx = op_idx.min(usize::from(u16::MAX)) as u16;
            if has_shift {
                op.tx = op.tx.wrapping_add(dtx);
                op.ty = op.ty.wrapping_add(dty);
                op.px += dpx;
                op.py += dpy;
                if dty != 0 {
                    if let Some(sy) = op.side_y.as_mut() {
                        *sy += dty_px;
                    }
                    if let Some(sp) = op.side_phys_y.as_mut() {
                        *sp += dty_px;
                    }
                    if let Some(sr) = op.side_row.as_mut() {
                        *sr = sr.wrapping_add(dty);
                    }
                }
            }
            out_ops.push(op);
        }
        if !entry.maptext.is_empty() {
            for tmpl in &entry.maptext {
                let mut mt = tmpl.clone();
                mt.stack_seq += base_seq;
                mt.group = mt.group.map(|g| g + base_seq);
                mt.after_seq = mt.after_seq.map(|s| s + base_seq);
                mt.before_seq += base_seq;
                if has_shift {
                    mt.tx = mt.tx.wrapping_add(dtx);
                    mt.ty = mt.ty.wrapping_add(dty);
                    mt.px += dpx;
                    mt.py += dpy;
                    if dty != 0 {
                        if let Some(sy) = mt.side_y.as_mut() {
                            *sy += dty_px;
                        }
                        if let Some(sr) = mt.side_row.as_mut() {
                            *sr = sr.wrapping_add(dty);
                        }
                    }
                }
                out_mt.push(mt);
            }
        }
        let had_pa = !entry.particles.is_empty();
        if had_pa {
            for tmpl in &entry.particles {
                let mut pa = tmpl.clone();
                pa.seq += base_seq;
                pa.group = pa.group.map(|g| g + base_seq);
                if has_shift {
                    pa.tx = pa.tx.wrapping_add(dtx);
                    pa.ty = pa.ty.wrapping_add(dty);
                    pa.px += dpx;
                    pa.py += dpy;
                    if dty != 0 {
                        if let Some(sy) = pa.side_y.as_mut() {
                            *sy += dty_px;
                        }
                        if let Some(sr) = pa.side_row.as_mut() {
                            *sr = sr.wrapping_add(dty);
                        }
                    }
                }
                out_pa.push(pa);
            }
        }
        *seq += entry.seq_span;
        had_pa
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
        Self::emit_entry_translated(entry, cache_slot, 0, 0, 0.0, 0.0, seq, out_ops, out_mt, out_pa)
    }

    /// Try to emit a cached static world atom directly from `prev_entries`, translating
    /// output coordinates linearly if the atom moved `(tx, ty, px, py)` with the same appearance.
    /// Returns `Some(had_particles)` on cache hit, or `None` on cache miss.
    fn try_reuse_atom(
        &mut self,
        atom: &AtomRow,
        key: StaticAtomCacheKey,
        seq: &mut u64,
        out_ops: &mut Vec<StaticOpEntry>,
        out_mt: &mut Vec<MaptextOp>,
        out_pa: &mut Vec<ParticleAnchorEntry>,
    ) -> Option<bool> {
        let &old_slot = self.prev_atom_map.get(&key)?;
        let entry = self.prev_entries.get_mut(old_slot as usize)?.take()?;
        let new_slot = self.entries.len() as u32;
        let (cur_tx, cur_ty, cur_px, cur_py) = atom_cache_base_coords(atom);
        let dtx = cur_tx.wrapping_sub(entry.base_tx);
        let dty = cur_ty.wrapping_sub(entry.base_ty);
        let dpx = cur_px - entry.base_px;
        let dpy = cur_py - entry.base_py;
        let had_pa = Self::emit_entry_translated(
            &entry, new_slot, dtx, dty, dpx, dpy, seq, out_ops, out_mt, out_pa,
        );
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
        let (base_tx, base_ty, base_px, base_py) = atom_cache_base_coords(atom);
        let entry = CachedStaticAtomEntry {
            _pin_app: Arc::clone(&atom.app),
            _pin_screen_loc: None,
            base_tx,
            base_ty,
            base_px,
            base_py,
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
                pose: None,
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
            base_tx: 0,
            base_ty: 0,
            base_px: 0.0,
            base_py: 0.0,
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
    Departing(usize, usize),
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
    /// Cached `(sprite_target_name, producer_plane_id)` pairs restored into `target_to_plane`
    /// on DAG cache hits across `view_rev` ticks.
    sprite_target_planes: Vec<(String, i32)>,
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
    /// Reusable scratch buffers for unified static+dynamic+departing `SIDE_MAP` overlap resolution.
    scratch_dyn_units: Vec<StaticUnitSpan>,
    scratch_dep_units: Vec<StaticUnitSpan>,
    scratch_merged_units: Vec<MergedUnit>,
    /// When `false` (default), skip unused `RenderGraphBuilder` compilation on multi-plane frames.
    render_graph_telemetry_enabled: bool,
    /// Reusable scratch buffer for sliced mega-DMI atlas keys (`"{icon}#cell:{slot}"`).
    cell_key_scratch: String,
    /// Fast `(sheet_idx, slot) -> (AtlasRegion, layer_gen)` side-table avoiding per-frame key formatting.
    sliced_cell_cache: HashMap<(usize, usize), (AtlasRegion, u64)>,
    /// Reusable per-emitter scratch quad vector for BYOND sprite particles.
    scratch_emitted_particles: Vec<EmittedParticleQuad>,
    /// Per-slot dirty scissor region for the current frame (supports single-rect & multi-rect batches).
    slot_dirty_rect: Vec<planes::SlotDirty>,
    /// Batched visible plane composites targeting `scene_target_key` (`(src_slot, pipe_idx, uniform_off)`).
    pending_scene_composites: Vec<(usize, usize, u32)>,
    /// Reusable scratch maps/sets for zero-copy `inline_simple_sprite_targets`.
    inline_scratch: planes::InlineTargetScratch,
    /// Reusable scratch tables for non-overlapping alternating `blend_bucket` sprite compaction.
    sprite_bucket_scratch: planes::SpriteBucketScratch,
    /// Zero-copy identity relay aliases (`pid -> root_src_pid`) resolved before liveness coloring.
    identity_aliases: HashMap<i32, i32>,
    /// Single-consumer `*` planes inlined directly into their unique consumer's RenderPass (`src_pid -> dst_pid`).
    inlined_planes: HashMap<i32, i32>,
    /// Reusable buffer for expanding inlined producer items into a consumer plane's draw stream.
    expanded_items: Vec<PlaneDrawItem>,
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
    /// Last compositor `frame_id` when this sliced sheet was touched in `AssetManager` CPU RAM LRU.
    last_ram_touch_frame: u64,
}

impl ResolvedSheet {
    /// Returns `true` for giant sliced sheets (`> GIANT_SHEET_RGBA_BYTES`, e.g. 79 MiB
    /// `screen_full.dmi` or 144 MiB `station_explosion.dmi`) whose active cell(s) live in
    /// Mega-Atlas so per-frame CPU-RAM touches do not pin their 79–144 MiB RGBA buffers hot.
    #[inline]
    fn is_giant_sliced(&self) -> bool {
        self.sliced
            && (self.width as usize)
                .saturating_mul(self.height as usize)
                .saturating_mul(4)
                > crate::scene::assets::GIANT_SHEET_RGBA_BYTES
    }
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
struct DisplaceSpriteSource {
    icon: Arc<str>,
    state: Arc<str>,
    dir: u8,
    time_ds: f64,
    elapsed_ds: Option<f64>,
    flick_ds: Option<f64>,
    moving: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DisplacedSpriteKey {
    /// Content kind: `0` = single static-icon filtered sprite, `1` = 2..=8 sprite composite group.
    kind: u8,
    src_layer: u32,
    src_gen: u64,
    src_uv_bits: [u32; 4],
    src_size_q4: [i32; 2],
    pivot_rel_q4: [i32; 2],
    /// Non-zero for `layer` filter chains with sprite color/alpha, or multi-sprite composite hash.
    extra_hash_lo: u64,
    extra_hash_hi: u64,
    filters_hash_lo: u64,
    filters_hash_hi: u64,
    filter_count: u8,
}

impl DisplacedSpriteKey {
    #[inline]
    fn content_hash128(&self) -> (u64, u64) {
        let mut h1 = 0xcbf2_9ce4_8422_2325u64;
        let mut h2 = 0x8422_2325_cbf2_9ce4u64;
        let mix = |a: &mut u64, b: &mut u64, v: u64| {
            *a ^= v;
            *a = a.wrapping_mul(0x0000_0100_0000_01b3);
            *a ^= *a >> 27;
            *b ^= v.rotate_left(17).wrapping_add(0x9e37_79b9_7f4a_7c15);
            *b = b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *b ^= *b >> 29;
        };
        mix(&mut h1, &mut h2, u64::from(self.kind) | (u64::from(self.filter_count) << 8) | (u64::from(self.src_layer) << 16));
        mix(&mut h1, &mut h2, self.src_gen);
        mix(&mut h1, &mut h2, u64::from(self.src_uv_bits[0]) | (u64::from(self.src_uv_bits[1]) << 32));
        mix(&mut h1, &mut h2, u64::from(self.src_uv_bits[2]) | (u64::from(self.src_uv_bits[3]) << 32));
        mix(&mut h1, &mut h2, u64::from(self.src_size_q4[0] as u32) | (u64::from(self.src_size_q4[1] as u32) << 32));
        mix(&mut h1, &mut h2, u64::from(self.pivot_rel_q4[0] as u32) | (u64::from(self.pivot_rel_q4[1] as u32) << 32));
        mix(&mut h1, &mut h2, self.extra_hash_lo);
        mix(&mut h1, &mut h2, self.extra_hash_hi);
        mix(&mut h1, &mut h2, self.filters_hash_lo);
        mix(&mut h1, &mut h2, self.filters_hash_hi);
        (h1, h2)
    }
}

#[derive(Clone, Copy)]
struct CachedDisplacedSprite {
    region: AtlasRegion,
    atlas_gen: u64,
    /// Bitmask of source atlas layers (< 64) used to bake this entry, for selective eviction.
    src_layers_mask: u64,
    out_size: [f32; 2],
    pad: f32,
    last_used_frame: u64,
}

struct OpenGroupFrame {
    gid: u64,
    plane: i32,
    star_shift: [f32; 2],
    group_translate: [f32; 2],
    can_cpu_bake: bool,
    has_filters: bool,
    displace_srcs: Vec<(u32, DisplaceSpriteSource)>,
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
    plane_color_blend_pipelines: [Option<wgpu::RenderPipeline>; 5],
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
    plane_color_layout: wgpu::PipelineLayout,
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
    cpu_filter_masks: HashMap<String, Arc<CpuFilterMask>>,
    displaced_sprite_cache: HashMap<DisplacedSpriteKey, CachedDisplacedSprite>,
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
    fog_polar_tex: Option<(wgpu::Texture, wgpu::TextureView)>,
    fog_polar_buf: Box<[u8; FOG_POLAR_BINS * 4]>,
    fog_polar_cache_key: Option<(u64, [i32; 2])>,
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
    /// Icon paths referenced by edge-aligned `screen_loc` objects that were not yet decoded
    /// during the last view partition; triggers a partition rebuild as soon as any finishes loading.
    pub(super) pending_edge_screen_icons: Vec<String>,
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
    cached_plane_specs_dirty: bool,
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
    /// Deduplicated active visible icon paths (sliced and non-sliced) referenced by
    /// `prepared_static_ops`, kept touched in `AssetManager` CPU RAM LRU so un-interacted
    /// on-screen sprites stay warm ahead of off-screen rooms.
    prepared_active_icons: Vec<Arc<str>>,
    /// Deduplicated icon paths whose sprite resolution missed in `pack_frame_sprites` while
    /// an async disk/HTTP load was in flight (prevents freezing incomplete frames in the
    /// static-frame skip cache and signals `has_incomplete_work` as soon as loaded).
    unresolved_frame_icons: Vec<Arc<str>>,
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
    scratch_checked_sheets: Vec<u8>,
    scratch_need_resolve_ops: Vec<usize>,
    last_assets_rev: u64,
    last_assets_invalidation_gen: u64,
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

    /// Selectively invalidate ONLY specific asset paths (for per-path `ReloadAssets`,
    /// `/rsc-manifest` updates, or legacy missing-state self-heal) without wiping unrelated
    /// resident sprite sheets from the GPU Mega-Atlas!
    pub fn invalidate_asset_paths(&mut self, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        let mut target_paths: std::collections::HashSet<String> =
            std::collections::HashSet::with_capacity(paths.len());
        for raw in paths {
            if raw.is_empty() {
                continue;
            }
            target_paths.insert(raw.clone());
            let norm = raw.replace('\\', "/");
            if norm != *raw {
                target_paths.insert(norm);
            }
        }
        if target_paths.is_empty() {
            return;
        }

        self.mega_atlas.invalidate_paths(paths);

        let mut purged_sheet_indices: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        let mut purged_sheet_serials: std::collections::HashSet<u64> =
            std::collections::HashSet::new();
        for path in &target_paths {
            if let Some(sheet_idx) = self.icon_to_sheet.remove(path) {
                purged_sheet_indices.insert(sheet_idx);
                if let Some(entry) = self.resolved_sheets.get_mut(sheet_idx) {
                    purged_sheet_serials.insert(entry.serial);
                    // Bump the slot's serial immediately so any `CachedBakedSprite` referencing
                    // this sheet in `static_atom_cache` is invalidated in O(1) without clearing
                    // unrelated cached bakes!
                    entry.serial = self.next_sheet_serial;
                    self.next_sheet_serial = self.next_sheet_serial.wrapping_add(1).max(1);
                }
                self.free_sheet_slots.push(sheet_idx);
            }
        }

        if !purged_sheet_serials.is_empty() {
            self.baked_cell_cache
                .retain(|(serial, _, _), _| !purged_sheet_serials.contains(serial));
        }
        if !purged_sheet_indices.is_empty() {
            self.mp_scratch
                .sliced_cell_cache
                .retain(|(sheet_idx, _), _| !purged_sheet_indices.contains(sheet_idx));
        }

        let mut purged_filter_icon = false;
        for path in &target_paths {
            if let Some(idx) = self.filter_icon_map.remove(path) {
                if let Some(entry) = self.filter_icon_textures.get_mut(idx) {
                    entry.last_used_frame = 0;
                }
                purged_filter_icon = true;
            }
        }
        if purged_filter_icon {
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
        }

        // Trigger a lightweight `rebuild_prepared_static` pass: 99%+ of unaffected atoms hit
        // their valid `cached_bake` in O(1) with zero GPU re-uploads, while affected ops
        // (including previously skipped `Empty` ops) re-resolve cleanly.
        self.prepared_static_dirty = true;
        self.last_frame_sig = None;
        self.last_dynamic_anim_hash = None;
    }

    /// Clear cached GPU icon/filter textures (called on full `ReloadAssets` / cache clear).
    pub fn invalidate_assets(&mut self) {
        self.mega_atlas.invalidate_all();
        let _ = self.mega_atlas.take_evicted_layers();
        self.last_atlas_evictions = self.mega_atlas.evictions();
        self.icon_to_sheet.clear();
        self.resolved_sheets.clear();
        self.free_sheet_slots.clear();
        self.baked_cell_cache.clear();
        self.unresolved_static_indices.clear();
        self.mp_scratch.sliced_cell_cache.clear();
        self.prepared_used_layers.clear();
        self.prepared_active_icons.clear();
        self.unresolved_frame_icons.clear();
        self.last_frame_used_layers_mask = 0;
        self.filter_icon_textures.clear();
        self.filter_icon_map.clear();
        self.cpu_filter_masks.clear();
        self.displaced_sprite_cache.clear();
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
        self.cpu_filter_masks.clear();
        self.displaced_sprite_cache.clear();
        self.mega_atlas.invalidate_all();
        let _ = self.mega_atlas.take_evicted_layers();
        self.last_atlas_evictions = self.mega_atlas.evictions();
        self.icon_to_sheet.clear();
        self.resolved_sheets.clear();
        self.free_sheet_slots.clear();
        self.baked_cell_cache.clear();
        self.unresolved_static_indices.clear();
        self.prepared_active_icons.clear();
        self.unresolved_frame_icons.clear();
        self.mp_scratch.sliced_cell_cache.clear();
        self.fog_tex = None;
        self.fog_polar_tex = None;
        self.fog_polar_cache_key = None;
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
        self.pending_edge_screen_icons.clear();
        self.fog_uploaded_rev = 0;
        self.fog_polar_cache_key = None;
        self.fog_vis_cache_key = None;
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
        self.cached_plane_specs_dirty = true;
        self.cached_fog_grid = None;
        self.prepared_static_ops.clear();
        self.unresolved_static_indices.clear();
        self.mp_scratch.prepared_static_units.clear();
        self.mp_scratch.prepared_static_unit_order.clear();
        self.prepared_dmi_anim_indices.clear();
        self.prepared_used_layers.clear();
        self.prepared_active_icons.clear();
        self.unresolved_frame_icons.clear();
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
        self.pending_edge_screen_icons.clear();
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
            Some(DmiTimelineAccess::ReadOnly(&self.dmi_timelines)),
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
            Some(DmiTimelineAccess::Mutable(&mut self.dmi_timelines)),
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
            || self.anim.has_pending_flicks()
            || (!self.pending_edge_screen_icons.is_empty()
                && self
                    .pending_edge_screen_icons
                    .iter()
                    .any(|p| assets.get_or_request(p).is_some() || assets.is_failed(p)))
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
            &self.dmi_timelines,
            camera,
            now_ms,
            time_ds,
        ) == Some(self.last_dmi_frame_hash)
    }

    /// Returns `true` when deferred/incomplete compositor work is ready to make progress on an
    /// immediate follow-up frame (e.g., newly arrived assets for unresolved static ops or pending
    /// edge-aligned HUD icons, pending atlas evictions requiring re-bake, or dirty static tables).
    pub fn has_incomplete_work(&self, assets: &AssetManager) -> bool {
        self.prepared_static_dirty
            || self.incoming_view_rev != self.cached_view_rev
            || self.cached_flick_rev != self.anim.flick_rev()
            || assets.revision() != self.last_assets_rev
            || assets.invalidation_generation() != self.last_assets_invalidation_gen
            || self.mega_atlas.evictions() != self.last_atlas_evictions
            || (!self.pending_edge_screen_icons.is_empty()
                && self
                    .pending_edge_screen_icons
                    .iter()
                    .any(|p| assets.get_or_request(p).is_some() || assets.is_failed(p)))
            || (!self.unresolved_frame_icons.is_empty()
                && self
                    .unresolved_frame_icons
                    .iter()
                    .any(|p| assets.is_loaded(p)))
    }

    /// Exact next wall-clock `Instant` when the live scene will visually change on its own,
    /// without waiting for external network or user input:
    /// - Continuous motion (active glides, `animate(client, ...)`, active continuous `animate()`
    ///   tracks, live sprite/compute particles, volumetric dust, prediction reconciliation, or
    ///   ready incomplete work) -> `Some(now)` (immediate next VSync/frame cadence).
    /// - Discrete timed transitions (multi-frame DMI `delays`, discrete/future `animate()` steps,
    ///   active `flick()` expirations, dormant particle emitter next spawn tick) -> exact future
    ///   `Instant`.
    /// - Truly static scenes -> `None` (caller sleeps cleanly until external input arrives).
    #[allow(clippy::too_many_arguments)]
    pub fn next_scene_change_at(
        &self,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        extras: &SceneExtras,
        now: Instant,
        now_ms: f64,
        time_ds: f64,
        prediction_reconciling: bool,
    ) -> Option<Instant> {
        let wt = self.anim.world_time_at(now_ms, time_ds);
        let now_sec = now_ms * 0.001;
        if self.incoming_view_rev == 0
            || self.has_incomplete_work(assets)
            || prediction_reconciling
            || self.animate_dust
            || self
                .particles
                .as_ref()
                .is_some_and(|p| p.active_particles() > 0)
            || !extras.extra_planes.is_empty()
            || !extras.extra_emitters.is_empty()
            || !extras.extra_overlay_ops.is_empty()
            || !extras.extra_lights.is_empty()
            || !extras.extra_occluders.is_empty()
            || camera.has_active_glides(now_ms)
            || camera.has_active_client_anim(wt)
        {
            return Some(now);
        }

        let mut earliest: Option<Instant> = None;
        let mut record = |cand: Instant| {
            earliest = Some(match earliest {
                Some(cur) => cur.min(cand),
                None => cand,
            });
        };

        // 1. BYOND sprite particle emitters (live particles -> immediate, dormant -> next 100 ms tick).
        if let Some(delay_ms) = self.sprite_particles.next_change_delay_ms(now_ms) {
            if delay_ms <= 0.0 {
                return Some(now);
            }
            record(now + Duration::from_secs_f64(delay_ms * 0.001) + DMI_FLIP_WAKE_MARGIN);
        }

        // 2. Animated `PLANE_MASTER` tracks & filters (skipping invisible alpha == 0 planes with
        //    no root alpha track that could make them visible).
        for (plane_id, app) in &self.cached_anim_plane_masters {
            let sampled = sample_app_at(app, wt);
            let base_alpha_255 = self
                .cached_base_plane_masters
                .get(plane_id)
                .map_or(255.0, |m| m.alpha * 255.0);
            let eff_alpha_u8 = sampled
                .as_ref()
                .and_then(|s| s.alpha)
                .unwrap_or(base_alpha_255)
                .clamp(0.0, 255.0)
                .round() as u8;
            if eff_alpha_u8 == 0 && !app_has_root_alpha_tracks(app) {
                continue;
            }
            if let Some(d) = next_app_anim_change_ds(app, wt) {
                if d <= 0.0 {
                    return Some(now);
                }
                record(ds_delta_to_instant(now, d));
            }
        }

        // 3. Dynamic atoms (active `flick()`s, `animate()` tracks, standalone tracks, `loc_app`
        //    alpha tracks, and any animated DMI icons hosted on dynamic atoms).
        let mut saw_active_flick = false;
        for entry in &self.cached_dynamic_atoms {
            let atom_id = entry.atom.id;
            if let Some(flick) = self.anim.active_flick(atom_id, now_sec) {
                saw_active_flick = true;
                if flick.pending_asset {
                    if let Some(path) = flick.pending_icon_path.as_deref() {
                        if assets.get_or_request(path).is_some() || assets.is_failed(path) {
                            return Some(now);
                        }
                    }
                    let rem_s = (flick.queued_sec
                        + crate::scene::animate_state::PENDING_FLICK_TIMEOUT_SEC
                        - now_sec)
                        .max(0.0)
                        .min(3600.0);
                    record(now + Duration::from_secs_f64(rem_s) + DMI_FLIP_WAKE_MARGIN);
                } else {
                    let expire_s = (flick.started_sec + flick.duration_sec - now_sec).max(0.0);
                    if expire_s <= 0.0 {
                        return Some(now);
                    }
                    record(now + Duration::from_secs_f64(expire_s.min(3600.0)) + DMI_FLIP_WAKE_MARGIN);
                    let flick_icon = flick.icon.as_deref().or(entry.atom.app.i.as_deref());
                    if let Some(path) = flick_icon.filter(|p| !p.is_empty()) {
                        let st_name = if flick.is_icon_flick {
                            ""
                        } else {
                            flick.state.as_str()
                        };
                        let meta_opt = self
                            .icon_to_sheet
                            .get(path)
                            .map(|&idx| &self.resolved_sheets[idx].meta);
                        if let Some(meta) = meta_opt {
                            if let Some(st) = lookup_state(meta, st_name, false) {
                                let elapsed = flick.elapsed_ds(now_sec);
                                if let Some(d) = dmi_state_next_change_ds(st, elapsed, Some(elapsed))
                                {
                                    if d <= 0.0 {
                                        return Some(now);
                                    }
                                    record(ds_delta_to_instant(now, d));
                                }
                            }
                        } else if let Some(sheet) = assets.get_or_request(path) {
                            if let Some(st) = lookup_state(&sheet.meta, st_name, false) {
                                let elapsed = flick.elapsed_ds(now_sec);
                                if let Some(d) = dmi_state_next_change_ds(st, elapsed, Some(elapsed))
                                {
                                    if d <= 0.0 {
                                        return Some(now);
                                    }
                                    record(ds_delta_to_instant(now, d));
                                }
                            }
                        }
                    }
                }
            }
            if let Some(loc_app) = entry.loc_app.as_deref() {
                if let Some(d) = next_app_anim_change_ds(loc_app, wt) {
                    if d <= 0.0 {
                        return Some(now);
                    }
                    record(ds_delta_to_instant(now, d));
                }
                if let Some(lid) = entry.atom.loc {
                    if let Some(tracks) = self.anim.standalone_tracks(lid) {
                        if let Some(d) = next_core_tracks_change_ds(tracks, wt) {
                            if d <= 0.0 {
                                return Some(now);
                            }
                            record(ds_delta_to_instant(now, d));
                        }
                    }
                }
            }
            if let Some(tracks) = self.anim.standalone_tracks(atom_id) {
                if let Some(d) = next_core_tracks_change_ds(tracks, wt) {
                    if d <= 0.0 {
                        return Some(now);
                    }
                    record(ds_delta_to_instant(now, d));
                }
            }
            if let Some(d) = next_app_anim_change_ds(&entry.atom.app, wt) {
                if d <= 0.0 {
                    return Some(now);
                }
                record(ds_delta_to_instant(now, d));
            }
            if let Some(d) = next_dynamic_app_dmi_change_ds(
                &entry.atom.app,
                None,
                atom_id,
                entry.abs.is_none(),
                &self.icon_to_sheet,
                &self.resolved_sheets,
                &self.dmi_timelines,
                camera,
                now_ms,
                time_ds,
                0,
            ) {
                if d <= 0.0 {
                    return Some(now);
                }
                record(ds_delta_to_instant(now, d));
            }
        }

        if self.anim.has_any_flicks() && !saw_active_flick {
            // Check view if any active flick wasn't partitioned yet, or trigger immediate prune.
            let mut found_in_view = false;
            if let Some(v) = view {
                for id in v
                    .atoms
                    .iter()
                    .map(|a| a.id)
                    .chain(v.screen.iter().map(|s| s.id))
                {
                    if let Some(flick) = self.anim.active_flick(id, now_sec) {
                        found_in_view = true;
                        let expire_s = (flick.started_sec + flick.duration_sec - now_sec).max(0.0);
                        if expire_s <= 0.0 {
                            return Some(now);
                        }
                        record(
                            now + Duration::from_secs_f64(expire_s.min(3600.0))
                                + DMI_FLIP_WAKE_MARGIN,
                        );
                    }
                }
            }
            if !found_in_view {
                return Some(now);
            }
        }

        // 4. Prepared static multi-frame DMI sprites (O(animated sprites) only!).
        for &idx in &self.prepared_dmi_anim_indices {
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
            } = &self.prepared_static_ops[idx].kind
            else {
                continue;
            };
            let elapsed = if *has_finite_loop {
                match self.dmi_timelines.peek_elapsed_ds(*id, icon, state, time_ds) {
                    Some(e) => Some(e),
                    None => return Some(now),
                }
            } else {
                None
            };
            let moving = *has_movement_state && abs.is_none() && camera.is_atom_moving(*id, now_ms);
            let delta_ds = if !*oversized_sheet && !moving {
                if let Some(anim) = dmi_anim {
                    anim.next_frame_change_ds(time_ds, elapsed)
                } else if *has_movement_state || *has_finite_loop {
                    self.icon_to_sheet
                        .get(icon.as_ref())
                        .and_then(|&sheet_idx| {
                            lookup_state(&self.resolved_sheets[sheet_idx].meta, state, false)
                        })
                        .and_then(|st| dmi_state_next_change_ds(st, time_ds, elapsed))
                } else {
                    None
                }
            } else {
                self.icon_to_sheet
                    .get(icon.as_ref())
                    .and_then(|&sheet_idx| {
                        let meta = &self.resolved_sheets[sheet_idx].meta;
                        if meta.states.is_empty() {
                            None
                        } else {
                            lookup_state(meta, state, moving)
                                .and_then(|st| dmi_state_next_change_ds(st, time_ds, elapsed))
                        }
                    })
            };
            if let Some(d) = delta_ds {
                if d <= 0.0 {
                    return Some(now);
                }
                record(ds_delta_to_instant(now, d));
            }
        }

        // 5. Pending transient asset retries: wake at the earliest backoff deadline so failed
        //    sprites self-heal even while the player stands still (without spinning CPU once
        //    re-enqueued or when detached).
        if let Some(retry_at) = assets.next_retry_at() {
            if retry_at <= now {
                if assets.enqueue_due_retries(now) > 0 {
                    if let Some(next_later) = assets.next_retry_at() {
                        record(next_later);
                    }
                }
            } else {
                record(retry_at);
            }
        }

        earliest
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
            self.prepared_active_icons.clear();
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
        let _flicks_resolved = self.anim.resolve_pending_flicks(assets, now_sec);
        let _flicks_pruned = self.anim.prune_expired_flicks(now_sec);
        let cur_flick_rev = self.anim.flick_rev();
        let cam_off = camera.camera_offset_at(now_ms, world_time);

        // 2. Rebuild retained static/dynamic split ONLY when the 20Hz view revision, flick set,
        //    or effective FogGrid requirement changes (always fresh when `incoming_view_rev == 0`).
        //    Skip `build_fog_grid` for x-ray ghosts when neither `smooth_lighting` nor `radiance_cascades` is on.
        let want_fog_grid = settings.smooth_lighting
            || settings.radiance_cascades
            || (settings.fog_of_war && !view.is_some_and(|v| is_full_xray(v.sight_flags)));
        let edge_screen_ready = !self.pending_edge_screen_icons.is_empty()
            && self.pending_edge_screen_icons.iter().any(|p| {
                self.lookup_icon_cell_size(p).is_some()
                    || assets.get_or_request_with_priority(p, true).is_some()
                    || assets.is_failed(p)
            });
        let need_rebuild_ops = self.incoming_view_rev == 0
            || self.incoming_view_rev != self.cached_view_rev
            || self.cached_flick_rev != cur_flick_rev
            || self.cached_fog_setting != want_fog_grid
            || edge_screen_ready;

        if need_rebuild_ops {
            self.rebuild_view_partition(view, camera, assets, want_fog_grid, cur_flick_rev);
        }

        // 3. Maintain pre-resolved static sprite table:
        //    - Always touch active & previous-frame atlas layers (even on `need_rebuild_ops`)
        //      so movement / tram arrivals never LRU-evict live animated/sliced/HUD layers!
        //    - Apply granular per-path asset invalidations without wiping unrelated Mega-Atlas
        //      sheets; only full cache clears / server switches invoke `invalidate_assets()`.
        //    - Full rebuild only when `prepared_static_dirty` (new 20 Hz view / flick / clear).
        //    - Selective per-layer eviction when Mega-Atlas evicted specific layer(s).
        //    - Incremental O(unresolved) resolution when `assets_rev` bumped during streaming HTTP downloads!
        self.touch_active_atlas_layers();
        if !self.prepared_static_dirty && !self.prepared_active_icons.is_empty() {
            assets.touch_paths(self.prepared_active_icons.iter().map(Arc::as_ref));
        }
        match assets.take_invalidation_delta(&mut self.last_assets_invalidation_gen) {
            crate::scene::AssetInvalidationDelta::None => {}
            crate::scene::AssetInvalidationDelta::Paths(paths) => {
                self.invalidate_asset_paths(&paths);
            }
            crate::scene::AssetInvalidationDelta::Full => {
                self.invalidate_assets();
            }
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
        let cur_frame_sig = self.frame_signature(
            camera,
            cam_off,
            assets_rev,
            cur_flick_rev,
            settings,
            dpi_scale,
        );

        let can_be_static = self.incoming_view_rev != 0
            && !self.prepared_static_dirty
            && !self.sprite_particles.needs_step_or_live(now_ms)
            && !extras_has_work
            && !camera.has_active_glides(now_ms)
            && !camera.has_active_client_anim(world_time);
        let (dynamic_anim_hash, dmi_frame_hash) =
            if can_be_static && self.last_frame_sig.as_ref() == Some(&cur_frame_sig) {
                (
                    self.compute_dynamic_anim_hash(camera, now_ms, time_ds, world_time),
                    Some(self.compute_dmi_frame_hash(camera, now_ms, time_ds)),
                )
            } else {
                (None, None)
            };

        let static_frame = can_be_static
            && dynamic_anim_hash.is_some()
            && self.last_dynamic_anim_hash == dynamic_anim_hash
            && self.last_frame_sig.as_ref() == Some(&cur_frame_sig)
            && dmi_frame_hash == Some(self.last_dmi_frame_hash);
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
                        self.resolve_sheet_index(device, queue, assets, &op.icon, op.screen);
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
                            Some((op.icon.clone(), op.screen))
                        } else {
                            None
                        }
                    };
                    if let Some((icon, is_screen)) = missing_icon {
                        self.resolve_sheet_index(device, queue, assets, &icon, is_screen);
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
            // Ensure newly flattened dynamic sprites' sheets are uploaded into the Mega-Atlas,
            // prioritizing HUD/screen ops ahead of world ops so inventory/UI never waits behind map loads.
            for pass_screen in [true, false] {
                for op in &ordered_dyn {
                    if op.screen == pass_screen && !op.icon.is_empty() && op.source.is_none() {
                        self.resolve_sheet_index(device, queue, assets, &op.icon, op.screen);
                    }
                }
            }
            // Keep `cached_static_departing_ops` completely separate and merge it directly by
            // index inside `pack_frame_sprites` as a read-only 4th stream (zero `DrawOp::clone`!).
            compute_root_sort_keys(&ordered_dyn, &mut self.scratch_dynamic_keys);
            self.scratch_dynamic_ops = ordered_dyn;
        }
        let has_cached_departing_stream =
            use_cached_departing && !self.cached_static_departing_ops.is_empty();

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
        let op_needs_plane = |op: &DrawOp| {
            op.group_anchor
                || op.source.is_some()
                || op.target.is_some()
                || op.filters.as_ref().is_some_and(|f| !f.is_empty())
        };
        let has_dynamic_groups_or_targets = self.scratch_dynamic_ops.iter().any(op_needs_plane)
            || (has_cached_departing_stream
                && self.cached_static_departing_ops.iter().any(op_needs_plane));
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
            if self.cached_plane_specs_dirty {
                self.cached_plane_specs =
                    extract_plane_specs(&self.cached_static_ops, &self.cached_base_plane_masters);
                self.cached_plane_specs_dirty = false;
            }
            let mut plane_specs = self.cached_plane_specs.clone();
            if !self.scratch_dynamic_ops.is_empty() {
                augment_plane_specs(&mut plane_specs, &self.scratch_dynamic_ops);
            }
            if has_cached_departing_stream {
                augment_plane_specs(&mut plane_specs, &self.cached_static_departing_ops);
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
            has_cached_departing_stream,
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
                    has_cached_departing_stream,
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
            } else if self.mega_atlas.peek_evicted_layers() != (false, 0) {
                let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
                let unresolved_before = self.unresolved_static_indices.len();
                self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
                if evicted_all || self.unresolved_static_indices.len() > unresolved_before {
                    self.prepared_static_dirty = true;
                }
            }
        }

        if needs_plane_pipeline {
            self.inline_simple_sprite_targets();
            self.coalesce_non_overlapping_sprite_buckets();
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
        // Re-evaluate `dynamic_anim_hash` / `dmi_frame_hash` when skipped in step 4 or if step 7
        // just uploaded a dynamic atom's icon sheet for the first time so the very next stationary
        // frame hits the skip cache immediately.
        let can_cache_static = self.incoming_view_rev != 0
            && !frame_evicted
            && !self.prepared_static_dirty
            && self.unresolved_frame_icons.is_empty()
            && !self.sprite_particles.needs_step_or_live(now_ms)
            && !extras_has_work
            && !camera.has_active_glides(now_ms)
            && !camera.has_active_client_anim(world_time);
        let final_dynamic_anim_hash = if !can_cache_static {
            None
        } else if dynamic_anim_hash.is_some() {
            dynamic_anim_hash
        } else {
            self.compute_dynamic_anim_hash(camera, now_ms, time_ds, world_time)
        };
        if can_cache_static && final_dynamic_anim_hash.is_some() {
            let final_dmi_frame_hash = dmi_frame_hash
                .unwrap_or_else(|| self.compute_dmi_frame_hash(camera, now_ms, time_ds));
            let mut updated_sig = cur_frame_sig;
            updated_sig.atlas_rev = self.mega_atlas.revision();
            updated_sig.maptext_rev = rendered_maptext_rev;
            self.last_frame_sig = Some(updated_sig);
            self.last_dmi_frame_hash = final_dmi_frame_hash;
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
        assets: &AssetManager,
        fog_of_war: bool,
        cur_flick_rev: u64,
    ) {
        self.pending_edge_screen_icons.clear();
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
            // Index only visible world atoms with custom static/animated alpha when any atom
            // carries `loc.is_some()` so non-override `client.images` without `RESET_ALPHA`
            // inherit their `loc`'s live alpha (BYOND).
            let any_atom_has_loc = v.atoms.iter().any(|a| a.loc.is_some());
            let mut loc_apps: FastHashMap<u64, Arc<App>> = FastHashMap::default();
            if any_atom_has_loc {
                for atom in &v.atoms {
                    if atom.loc.is_none()
                        && (atom.app.a.is_some()
                            || app_has_root_alpha_tracks(&atom.app)
                            || self.anim.has_standalone_for(atom.id))
                    {
                        loc_apps.insert(atom.id, Arc::clone(&atom.app));
                    }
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
                        atom,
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
                        let loc_spec = if scr.screen_loc.trim().is_empty() {
                            "CENTER,CENTER"
                        } else {
                            &scr.screen_loc
                        };
                        let (icon_w, icon_h) = if screen_loc_uses_edge_alignment(loc_spec) {
                            if let Some(path) = scr.app.i.as_deref() {
                                if let Some([w, h]) = self.lookup_icon_cell_size(path) {
                                    (w.max(1.0) as u32, h.max(1.0) as u32)
                                } else if let Some(sheet) =
                                    assets.get_or_request_with_priority(path, true)
                                {
                                    let w = if sheet.meta.width > 0 { sheet.meta.width } else { sheet.width.max(1) };
                                    let h = if sheet.meta.height > 0 { sheet.meta.height } else { sheet.height.max(1) };
                                    (w, h)
                                } else {
                                    if !assets.is_failed(path)
                                        && !self.pending_edge_screen_icons.iter().any(|p| p == path)
                                    {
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
                        let key = StaticScreenCacheKey::from_screen(
                            scr, cols, rows, true, plane_id, icon_w, icon_h,
                        );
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
                        let positions = parse_screen_positions_for_icon(
                            loc_spec,
                            cols,
                            rows,
                            icon_w as f32,
                            icon_h as f32,
                        );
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
                                    pose: None,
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
                let (icon_w, icon_h) = if screen_loc_uses_edge_alignment(&scr.screen_loc) {
                    let icon_path = self
                        .anim
                        .flick_icon_for(scr.id)
                        .or(scr.app.i.as_deref());
                    if let Some(path) = icon_path {
                        if let Some([w, h]) = self.lookup_icon_cell_size(path) {
                            (w.max(1.0) as u32, h.max(1.0) as u32)
                        } else if let Some(sheet) = assets.get_or_request_with_priority(path, true)
                        {
                            let w = if sheet.meta.width > 0 { sheet.meta.width } else { sheet.width.max(1) };
                            let h = if sheet.meta.height > 0 { sheet.meta.height } else { sheet.height.max(1) };
                            (w, h)
                        } else {
                            if !assets.is_failed(path)
                                && !self.pending_edge_screen_icons.iter().any(|p| p == path)
                            {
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
                let screen_key = StaticScreenCacheKey::from_screen(
                    scr, cols, rows, false, 0, icon_w, icon_h,
                );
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
                            pose: None,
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
        self.cached_plane_specs_dirty = true;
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
            .any(|(inst, &page_gen)| {
                page_gen
                    != self
                        .mega_atlas
                        .layer_generation(inst.atlas_layer & !ATLAS_LAYER_FORCE_NEAREST)
            })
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
            let raw_layer = inst.atlas_layer & !ATLAS_LAYER_FORCE_NEAREST;
            if *page_gen != self.mega_atlas.layer_generation(raw_layer) {
                inst.atlas_layer = fb.layer | (inst.atlas_layer & ATLAS_LAYER_FORCE_NEAREST);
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
            self.prepared_active_icons.clear();
            self.mp_scratch.sliced_cell_cache.clear();
            self.displaced_sprite_cache.clear();
            self.fallback_particle_dot_uploaded = false;
            self.prepared_static_dirty = true;
            return;
        }
        let atlas = &self.mega_atlas;
        // Every eviction in `ShelfAtlasAllocator` increments `page.generation` via `clear_for_reuse`,
        // so comparing `layer_generation(layer) != layer_gen` strictly purges dead entries from
        // evicted layers WITHOUT falsely evicting brand-new live sheets placed onto the reused
        // layer during the same pass!
        let is_stale_layer = |layer: u32, layer_gen: u64| -> bool {
            atlas.layer_generation(layer) != layer_gen
        };

        // 1. Purge only sliced cells, pre-baked cells, & displaced sprites residing on evicted layer(s).
        self.mp_scratch
            .sliced_cell_cache
            .retain(|_, (reg, layer_gen)| !is_stale_layer(reg.layer, *layer_gen));
        self.displaced_sprite_cache.retain(|k, entry| {
            (entry.src_layers_mask & evicted_mask) == 0
                && !is_stale_layer(k.src_layer, k.src_gen)
                && !is_stale_layer(entry.region.layer, entry.atlas_gen)
        });
        self.baked_cell_cache
            .retain(|_, b| b.is_empty || b.oversized_sheet || !is_stale_layer(b.atlas_layer, b.atlas_gen));

        // 2. Purge only non-sliced sheets residing on evicted layer(s) from `icon_to_sheet`,
        //    recycling their `resolved_sheets` slot indices without shifting unaffected sheets.
        let resolved = &self.resolved_sheets;
        let free_slots = &mut self.free_sheet_slots;
        self.icon_to_sheet.retain(|_, &mut idx| {
            let entry = &resolved[idx];
            if !entry.sliced && is_stale_layer(entry.region.layer, entry.region_gen) {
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
                if is_stale_layer(*atlas_layer, *atlas_gen) {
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
        high_priority: bool,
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
                        let sheet = assets.get_or_request_with_priority(icon, high_priority)?;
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
        let sheet = assets.get_or_request_with_priority(icon, high_priority)?;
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
            last_ram_touch_frame: self.frame_id,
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

    #[inline]
    fn record_unresolved_frame_icon(&mut self, assets: &AssetManager, icon: &str) {
        if icon.is_empty() || self.unresolved_frame_icons.len() >= 64 {
            return;
        }
        if !(assets.is_in_flight(icon) || assets.is_loaded(icon)) {
            return;
        }
        if !self
            .unresolved_frame_icons
            .iter()
            .any(|p| p.as_ref() == icon)
        {
            self.unresolved_frame_icons.push(Arc::from(icon));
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
        high_priority: bool,
    ) -> Option<([f32; 4], u32, u64, [f32; 2])> {
        let Some(sheet_idx) = self.resolve_sheet_index(device, queue, assets, icon, high_priority)
        else {
            self.record_unresolved_frame_icon(assets, icon);
            return None;
        };
        if !self.resolved_sheets[sheet_idx].is_giant_sliced()
            && self.resolved_sheets[sheet_idx].last_ram_touch_frame != self.frame_id
        {
            self.resolved_sheets[sheet_idx].last_ram_touch_frame = self.frame_id;
            assets.touch_path(icon);
        }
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
                match meta.states.get(state) {
                    Some(st) => st,
                    None => {
                        assets.maybe_refresh_missing_state(icon, state);
                        return None;
                    }
                }
            }
        } else {
            match lookup_state(meta, state, moving) {
                Some(st) => st,
                None => {
                    assets.maybe_refresh_missing_state(icon, state);
                    return None;
                }
            }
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
                let Some(sheet) = assets.get_or_request_with_priority(icon, high_priority) else {
                    self.mp_scratch.cell_key_scratch = cell_key;
                    self.record_unresolved_frame_icon(assets, icon);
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
                        abs.is_some(),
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

        let (op_icon, op_state, op_dir, op_screen, cache_slot, cache_op_idx) = {
            let op = &self.cached_static_ops[cached_op_idx];
            (
                Arc::clone(&op.icon),
                Arc::clone(&op.state),
                op.dir,
                op.screen,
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
                    // If this DMI came from persistent disk cache and lacks a non-empty state
                    // requested by the server, trigger a one-time HTTP refresh before caching
                    // an empty bake so stale pre-update `.dmi` files self-heal immediately.
                    if assets.maybe_refresh_missing_state(&op_icon, &op_state) {
                        let op_group = self.cached_static_ops[cached_op_idx].group;
                        return (PreparedStaticKind::Empty { group: op_group }, false, None);
                    }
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
                    } else if let Some(sheet) =
                        assets.get_or_request_with_priority(&op_icon, op_screen)
                    {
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
                        // Sliced sheet was evicted from CPU RAM while reloading asynchronously:
                        // emit `PendingSprite` (without caching) so `unresolved_static_indices`
                        // upgrades it back to a baked static sprite as soon as `assets_rev` bumps!
                        let op_group = self.cached_static_ops[cached_op_idx].group;
                        return (
                            PreparedStaticKind::PendingSprite {
                                cached_op_idx,
                                group: op_group,
                            },
                            false,
                            None,
                        );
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
        if self.baked_cell_cache.len() >= 4096 {
            self.baked_cell_cache.clear();
        }
        self.baked_cell_cache.insert(cell_cache_key, baked.clone());
        if persist_to_atom_cache {
            self.static_atom_cache
                .store_bake(cache_slot, cache_op_idx, baked.clone());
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
                    let (icon, is_screen) = {
                        let op = &self.cached_static_ops[c_idx];
                        (Arc::clone(&op.icon), op.screen)
                    };
                    if icon.is_empty() {
                        continue;
                    }
                    if self
                        .resolve_sheet_index(device, queue, assets, &icon, is_screen)
                        .is_some()
                    {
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
                    let (icon, is_screen) = {
                        let op = &self.cached_static_ops[c_idx];
                        (Arc::clone(&op.icon), op.screen)
                    };
                    let Some(sheet_idx) =
                        self.resolve_sheet_index(device, queue, assets, &icon, is_screen)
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
                    let still_pending =
                        matches!(new_kind, PreparedStaticKind::PendingSprite { .. });
                    self.prepared_static_ops[prep_idx].kind = new_kind;
                    if still_pending {
                        still_unresolved.push(prep_idx);
                        continue;
                    }
                    if !self.resolved_sheets[sheet_idx].is_giant_sliced() {
                        if self.resolved_sheets[sheet_idx].last_ram_touch_frame != self.frame_id {
                            self.resolved_sheets[sheet_idx].last_ram_touch_frame = self.frame_id;
                            assets.touch_path(&icon);
                        }
                        if !self
                            .prepared_active_icons
                            .iter()
                            .any(|p| p.as_ref() == icon.as_ref())
                        {
                            self.prepared_active_icons.push(icon);
                        }
                    }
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
            let is_screen = self.cached_static_ops[i].screen;
            if let Some(filters) = &self.cached_static_ops[i].filters {
                for f in filters.iter() {
                    if let Some(ficon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                        let _ = assets.get_or_request_with_priority(ficon, is_screen);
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
            //    EVERY op referencing a missing/stale sheet in `need_resolve_ops` (with `checked_sheets`
            //    states: 0 = unchecked, 1 = verified live, 2 = known stale, 3 = failed re-resolution).
            op_sheets.clear();
            op_sheets.resize(ops_len, usize::MAX);
            checked_sheets.clear();
            checked_sheets.resize(self.resolved_sheets.len(), 0);
            need_resolve_ops.clear();
            // Seed with the previous frame's active layers so dynamic overlays, animated sliced
            // cells, and HUD sheets stay protected during Pass 1 sheet uploads.
            let mut touched_layers_mask: u64 = self.last_frame_used_layers_mask;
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
                    let entry = &self.resolved_sheets[sidx];
                    match checked_sheets[sidx] {
                        0 => {
                            if !entry.sliced {
                                if self.mega_atlas.layer_generation(entry.region.layer)
                                    == entry.region_gen
                                {
                                    checked_sheets[sidx] = 1;
                                    op_sheets[i] = sidx;
                                    if entry.region.layer < 64 {
                                        touched_layers_mask |= 1u64 << entry.region.layer;
                                    }
                                } else {
                                    checked_sheets[sidx] = 2;
                                    op_sheets[i] = usize::MAX;
                                    need_resolve_ops.push(i);
                                }
                            } else {
                                checked_sheets[sidx] = 1;
                                op_sheets[i] = sidx;
                                any_unbaked_sliced = true;
                            }
                        }
                        1 => {
                            op_sheets[i] = sidx;
                            if entry.sliced {
                                any_unbaked_sliced = true;
                            }
                        }
                        _ => {
                            // Shared stale sheet: NEVER leave `op_sheets[i] = sidx`, or ops 2..N
                            // would bake dead atlas coordinates if re-resolution returns `None`!
                            op_sheets[i] = usize::MAX;
                            need_resolve_ops.push(i);
                        }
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

            // Resolve only the genuinely missing/evicted icons (empty on ~95% of walk steps!),
            // processing HUD/screen ops (`op.screen == true`) FIRST so inventory & UI icons always
            // receive high priority ahead of world sprites (even when sharing a sheet with a floor item!).
            if !need_resolve_ops.is_empty() {
                for pass_screen in [true, false] {
                    for &i in &need_resolve_ops {
                        let is_screen = self.cached_static_ops[i].screen;
                        if is_screen != pass_screen {
                            continue;
                        }
                        let icon = Arc::clone(&self.cached_static_ops[i].icon);
                        if let Some(&sidx) = self.icon_to_sheet.get(icon.as_ref()) {
                            let state = checked_sheets.get(sidx).copied().unwrap_or(0);
                            if state == 3 {
                                // Already failed re-resolution in this pass (evicted from CPU RAM,
                                // reload already triggered); keep ALL sharing ops as `PendingSprite`!
                                op_sheets[i] = usize::MAX;
                                continue;
                            }
                            if state == 1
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
                        if let Some(idx) =
                            self.resolve_sheet_index(device, queue, assets, &icon, is_screen)
                        {
                            op_sheets[i] = idx;
                            if idx >= checked_sheets.len() {
                                checked_sheets.resize(idx + 1, 0);
                            }
                            checked_sheets[idx] = 1;
                            if self.resolved_sheets[idx].sliced {
                                any_unbaked_sliced = true;
                            }
                        } else {
                            op_sheets[i] = usize::MAX;
                            if let Some(&sidx) = self.icon_to_sheet.get(icon.as_ref()) {
                                if sidx >= checked_sheets.len() {
                                    checked_sheets.resize(sidx + 1, 0);
                                }
                                checked_sheets[sidx] = 3;
                            }
                        }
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
                            filters: op.filters.clone(),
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
                    let sheet_stale = sheet_idx != usize::MAX
                        && self.resolved_sheets.get(sheet_idx).is_none_or(|entry| {
                            !entry.sliced
                                && self.mega_atlas.layer_generation(entry.region.layer)
                                    != entry.region_gen
                        });
                    if sheet_idx == usize::MAX || sheet_stale {
                        // Icon is still streaming/reloading (or its sheet was evicted mid-pass) —
                        // keep an exact-order placeholder slot so `resolve_unresolved_static_ops`
                        // fills it in-place in O(1) instead of baking dead atlas coordinates!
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
                if matches!(kind, PreparedStaticKind::PendingSprite { .. }) {
                    let out_idx = self.prepared_static_ops.len();
                    self.unresolved_static_indices.push(out_idx);
                    self.prepared_static_ops.push(PreparedStaticOp {
                        plane,
                        sort_key,
                        overlap_key,
                        kind,
                    });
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
            // (e.g., an `ensure_uploaded_subrect` eviction invalidating an earlier base sheet or cell!),
            // and ALWAYS purge dead off-screen/dynamic/HUD sheet references before advancing
            // `last_atlas_evictions`!
            let evictions_after_pass = self.mega_atlas.evictions();
            if evictions_after_pass != evictions_before_pass {
                let (evicted_all, evicted_mask) = self.mega_atlas.take_evicted_layers();
                if self.fallback_particle_dot_uploaded
                    && self.mega_atlas.peek(FALLBACK_PARTICLE_DOT_KEY).is_none()
                {
                    self.fallback_particle_dot_uploaded = false;
                }
                let any_stale = evicted_all
                    || self.prepared_static_ops.iter().any(|op| {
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
                    // transparent fallback, purge dead sheet/cell caches, and keep
                    // `prepared_static_dirty = true` without swallowing `last_atlas_evictions`.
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
                    self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
                    break;
                } else {
                    // Even when no live static op was invalidated (e.g. an evicted layer belonged
                    // to dynamic, HUD, or off-screen sheets), we MUST still purge dead entries
                    // from `icon_to_sheet`, `baked_cell_cache`, `sliced_cell_cache`, and
                    // `displaced_sprite_cache` before `last_atlas_evictions` advances!
                    self.invalidate_evicted_atlas_layers(evicted_all, evicted_mask);
                }
            }

            finalized_cleanly = true;
            break;
        }

        // Keep ALL active visible sprite sheets (normal sliced mega-DMIs and non-sliced
        // floors/walls/machines/HUD) warm in `AssetManager` CPU RAM LRU so un-interacted
        // visible sprites never evict ahead of off-screen rooms — while skipping giant sliced
        // sheets (> 24 MiB, e.g. 79 MiB `screen_full.dmi`) whose active cell(s) already live in
        // Mega-Atlas so they can evict cleanly from CPU RAM without pinning 79–144 MiB hot!
        self.prepared_active_icons.clear();
        checked_sheets.clear();
        checked_sheets.resize(self.resolved_sheets.len(), 0);
        for i in 0..ops_len {
            let sidx = op_sheets[i];
            if sidx == usize::MAX
                || sidx >= self.resolved_sheets.len()
                || checked_sheets[sidx] != 0
            {
                continue;
            }
            checked_sheets[sidx] = 1;
            if self.resolved_sheets[sidx].is_giant_sliced() {
                continue;
            }
            self.resolved_sheets[sidx].last_ram_touch_frame = self.frame_id;
            self.prepared_active_icons
                .push(Arc::clone(&self.cached_static_ops[i].icon));
        }
        if !self.prepared_active_icons.is_empty() {
            assets.touch_paths(self.prepared_active_icons.iter().map(Arc::as_ref));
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
        use_cached_departing: bool,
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
        self.unresolved_frame_icons.clear();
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

        // Departing smooth-camera edge atoms are cached per `view_rev` and read directly as a
        // separate read-only 4th stream alongside `scratch_dynamic_ops` (zero `DrawOp::clone`!).
        let prepared_static = std::mem::take(&mut self.prepared_static_ops);
        let dyn_ops_vec = std::mem::take(&mut self.scratch_dynamic_ops);
        let dyn_keys_vec = std::mem::take(&mut self.scratch_dynamic_keys);
        let (dep_ops_vec, dep_keys_vec) = if use_cached_departing {
            (
                std::mem::take(&mut self.cached_static_departing_ops),
                std::mem::take(&mut self.cached_static_departing_keys),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let dyn_ops_slice: &[DrawOp] = &dyn_ops_vec;
        let dyn_keys_slice: &[OpSortKey] = &dyn_keys_vec;
        let dep_ops_slice: &[DrawOp] = &dep_ops_vec;
        let dep_keys_slice: &[OpSortKey] = &dep_keys_vec;

        let est_total =
            prepared_static.len() + dyn_ops_slice.len() + dep_ops_slice.len() + ungrouped_extras.len();
        self.scratch_instances.reserve(est_total);
        self.scratch_instance_gens.reserve(est_total);

        // Active nested `KEEP_TOGETHER` / filtered group stack.
        let mut group_stack = std::mem::take(&mut self.group_stack);
        group_stack.clear();
        // 1-entry active plane cursor eliminating ~99.5% of per-sprite HashMap/HashSet lookups
        // (since `prepared_static` is already sorted by `plane`).
        let mut cur_plane_id: Option<i32> = None;
        let mut cur_plane_items: Vec<PlaneDrawItem> = Vec::new();
        let mut cur_plane_has_world = false;
        let mut cur_plane_has_screen = false;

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

        let cur_frame_id = self.frame_id;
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
                                 planes_seen: &mut HashSet<i32>,
                                 mega_atlas: &mut GpuMegaAtlas,
                                 atlas_tex_bgl: &wgpu::BindGroupLayout,
                                 nearest_sampler: &wgpu::Sampler,
                                 linear_sampler: &wgpu::Sampler,
                                 cpu_filter_masks: &mut HashMap<String, Arc<CpuFilterMask>>,
                                 displaced_cache: &mut HashMap<
                                     DisplacedSpriteKey,
                                     CachedDisplacedSprite,
                                 >| {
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
                            atlas_layer: mt.atlas_layer
                                | if mt.pixelated {
                                    ATLAS_LAYER_FORCE_NEAREST
                                } else {
                                    0
                                },
                            cm_index,
                            alpha_bits: mt.alpha_bits,
                        });
                        instance_gens.push(mt.atlas_gen);
                        if mt.atlas_layer < 64 {
                            *layers_mask |= 1u64 << mt.atlas_layer;
                        }
                        push_sprite_item(&mut frame.group.items, 0, idx);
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
                if frame.group.items.is_empty()
                    && frame.group.target.is_none()
                    && !planes::group_can_generate_on_empty(&frame.group)
                {
                    continue;
                }
                // Fast-path inline flattening for trivial / pure-RGB-tint `KEEP_TOGETHER` groups
                // (e.g. bloody footprints, human mobs, blood overlays) that have no filters, no
                // render_target, no non-translational transform, default src-over blending, and
                // alpha == 1.0: drawing children directly into the parent/plane instanced batch
                // is mathematically bit-identical and avoids 2 full-viewport offscreen passes per atom!
                let mut inlined = try_inline_trivial_group(&mut frame.group, instances, cms);
                if !inlined {
                    // For filtered groups with leaf sprites only, fold pre-filter `composed_cm`,
                    // `alpha`, and `transform` directly into each child `SpriteInstanceCompact`
                    // (eliminating `dmrun_group_color_matrix` + `dmrun_group_pre_filter_transform`
                    // passes AND normalizing identical-filter groups for multi-scissor batching!).
                    fold_filtered_group_pre_passes(&mut frame.group, instances, cms);
                    if frame.can_cpu_bake && !frame.displace_srcs.is_empty() {
                        inlined = try_bake_displace_group_into_atlas(
                            device,
                            queue,
                            assets,
                            &mut frame.group,
                            &frame.displace_srcs,
                            instances,
                            instance_gens,
                            layers_mask,
                            cms,
                            mega_atlas,
                            atlas_tex_bgl,
                            nearest_sampler,
                            linear_sampler,
                            cur_frame_id,
                            fallback_region,
                            cpu_filter_masks,
                            displaced_cache,
                        );
                    }
                }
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

        macro_rules! flush_active_plane {
            () => {
                if let Some(prev_pl) = cur_plane_id.take() {
                    if cur_plane_has_world {
                        self.scratch_plane_has_world.insert(prev_pl);
                    }
                    if cur_plane_has_screen {
                        self.scratch_plane_has_screen.insert(prev_pl);
                    }
                    self.scratch_plane_items
                        .insert(prev_pl, std::mem::take(&mut cur_plane_items));
                }
            };
        }

        macro_rules! select_active_plane {
            ($pl:expr) => {
                let target_pl: i32 = $pl;
                if cur_plane_id != Some(target_pl) {
                    flush_active_plane!();
                    cur_plane_id = Some(target_pl);
                    self.scratch_planes_seen.insert(target_pl);
                    cur_plane_items = self.scratch_plane_items.remove(&target_pl).unwrap_or_default();
                    cur_plane_has_world = self.scratch_plane_has_world.contains(&target_pl);
                    cur_plane_has_screen = self.scratch_plane_has_screen.contains(&target_pl);
                }
            };
        }

        macro_rules! flush_groups {
            ($keep_gid:expr) => {
                if !group_stack.is_empty() {
                    let keep = $keep_gid;
                    if group_stack.last().is_some_and(|top| Some(top.gid) != keep) {
                        flush_active_plane!();
                        flush_group_stack(
                            &mut group_stack,
                            keep,
                            &mut grouped_mt,
                            &mut grouped_pt,
                            &mut self.scratch_instances,
                            &mut self.scratch_instance_gens,
                            &mut frame_layers_mask,
                            &mut self.scratch_cms,
                            &mut self.scratch_plane_items,
                            &mut self.scratch_planes_seen,
                            &mut self.mega_atlas,
                            &self.atlas_tex_bgl,
                            &self.nearest_sampler,
                            &self.linear_sampler,
                            &mut self.cpu_filter_masks,
                            &mut self.displaced_sprite_cache,
                        );
                    }
                }
            };
        }

        macro_rules! push_packed_sprite {
            ($plane:expr, $blend_bucket:expr, $idx:expr, $target:expr, $origin:expr, $size:expr, $is_screen:expr) => {{
                let pl = $plane;
                let is_scr = $is_screen;
                select_active_plane!(pl);
                if is_scr {
                    cur_plane_has_screen = true;
                } else {
                    cur_plane_has_world = true;
                }
                if needs_plane_pipeline {
                    let is_mixed_hud_split = split_world_hud
                        && is_scr
                        && $target.is_none()
                        && group_stack.is_empty()
                        && cur_plane_has_world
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
                            filters: None,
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
                                cur_plane_items.push(PlaneDrawItem::Group(Box::new(wrap)));
                            }
                        } else {
                            cur_plane_items.push(PlaneDrawItem::Group(Box::new(wrap)));
                        }
                    } else if let Some(top) = group_stack.last_mut() {
                        push_sprite_item(&mut top.group.items, $blend_bucket, $idx);
                    } else {
                        push_sprite_item(&mut cur_plane_items, $blend_bucket, $idx);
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
        let mut last_moving_id: u64 = u64::MAX;
        let mut last_moving_val: bool = false;
        let mut is_atom_moving_cached = |id: u64, abs: Option<[f32; 2]>| -> bool {
            if abs.is_some() {
                return false;
            }
            if id == last_moving_id {
                return last_moving_val;
            }
            let moving = camera.is_atom_moving(id, now_ms);
            last_moving_id = id;
            last_moving_val = moving;
            moving
        };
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
                let op_row = &prepared_static[si];
                let plane = op_row.plane;
                match &op_row.kind {
                    PreparedStaticKind::PendingSprite { .. }
                    | PreparedStaticKind::Empty { .. } => {}
                    PreparedStaticKind::GroupAnchor {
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
                    } => {
                        if needs_plane_pipeline {
                            let pos = compute_pos(*id, *tx, *ty, *px, *py, *abs);
                            let is_star_target =
                                target.as_deref().is_some_and(|t| t.starts_with('*'));
                            flush_groups!(*parent_group);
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
                            let half =
                                icon_size.map_or([16.0, 16.0], |[w, h]| [w * 0.5, h * 0.5]);
                            let has_filters =
                                filters.as_deref().is_some_and(|f| !f.is_empty());
                            let can_cpu_bake = target.is_none()
                                && filters
                                    .as_deref()
                                    .map_or(true, is_static_icon_displace_chain);
                            group_stack.push(OpenGroupFrame {
                                gid: *gid,
                                plane,
                                star_shift,
                                group_translate,
                                can_cpu_bake,
                                has_filters,
                                displace_srcs: Vec::new(),
                                group: PlaneGroupItem {
                                    alpha: *alpha,
                                    blend: *blend,
                                    composed_cm: composed_cm.clone(),
                                    transform: baked_transform,
                                    pivot: [origin_xy[0] + half[0], origin_xy[1] + half[1]],
                                    filters: filters.clone(),
                                    target: target.as_deref().map(str::to_owned),
                                    origin_xy,
                                    items: Vec::new(),
                                },
                            });
                        }
                    }
                    PreparedStaticKind::Relay {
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
                    } => {
                        if needs_plane_pipeline {
                            let pos = compute_pos(*id, *tx, *ty, *px, *py, *abs);
                            flush_groups!(*group);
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
                                select_active_plane!(plane);
                                cur_plane_items.push(item);
                            }
                        }
                    }
                    PreparedStaticKind::Sprite {
                        id,
                        icon,
                        state,
                        dir,
                        tx,
                        ty,
                        px,
                        py,
                        abs,
                        affine_abcd,
                        affine_cf,
                        tint_rgba,
                        color_matrix,
                        atlas_layer,
                        atlas_gen,
                        static_uv,
                        size,
                        alpha_bits,
                        blend_bucket,
                        group,
                        target,
                        dmi_anim,
                        has_movement_state,
                        has_finite_loop,
                        oversized_sheet,
                        ..
                    } => {
                        if needs_plane_pipeline {
                            flush_groups!(*group);
                        }
                        let needs_dynamic_cell = *oversized_sheet
                            || *has_finite_loop
                            || (*has_movement_state && is_atom_moving_cached(*id, *abs));
                        let resolved = if needs_dynamic_cell {
                            let moving = is_atom_moving_cached(*id, *abs);
                            let elapsed = if *has_finite_loop {
                                Some(self.dmi_timelines.elapsed_ds(*id, icon, state, time_ds))
                            } else {
                                None
                            };
                            self.resolve_sprite_cell(
                                device,
                                queue,
                                assets,
                                icon,
                                state,
                                *dir,
                                time_ds,
                                elapsed,
                                None,
                                moving,
                                abs.is_some(),
                            )
                        } else {
                            let uv_rect = match dmi_anim {
                                Some(anim) => anim.uv_at(time_ds, None),
                                None => *static_uv,
                            };
                            Some((uv_rect, *atlas_layer, *atlas_gen, *size))
                        };

                        if let Some((uv_rect, atlas_layer, atlas_gen, size)) = resolved {
                            let is_star_standalone =
                                target.as_deref().is_some_and(|t| t.starts_with('*'));
                            if !(is_star_standalone && !needs_plane_pipeline) {
                                let raw_pos = compute_pos(*id, *tx, *ty, *px, *py, *abs);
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
                                let cm_index = match color_matrix {
                                    Some(cm) => cm.upload(&mut self.scratch_cms),
                                    None => 0,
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
                                    affine_abcd: *affine_abcd,
                                    clip_rect: [0.0; 4],
                                    tint_rgba: *tint_rgba,
                                    atlas_layer,
                                    cm_index,
                                    alpha_bits: *alpha_bits,
                                });
                                self.scratch_instance_gens.push(atlas_gen);
                                if atlas_layer < 64 {
                                    frame_layers_mask |= 1u64 << atlas_layer;
                                }
                                if target.is_none() {
                                    if let Some(top) = group_stack.last_mut() {
                                        if top.can_cpu_bake {
                                            let max_srcs = if top.has_filters { 16 } else { 8 };
                                            if top.displace_srcs.len() >= max_srcs {
                                                top.can_cpu_bake = false;
                                                top.displace_srcs.clear();
                                            } else {
                                                let moving = is_atom_moving_cached(*id, *abs);
                                                let elapsed = if *has_finite_loop {
                                                    Some(self.dmi_timelines.elapsed_ds(
                                                        *id, icon, state, time_ds,
                                                    ))
                                                } else {
                                                    None
                                                };
                                                top.displace_srcs.push((
                                                    idx,
                                                    DisplaceSpriteSource {
                                                        icon: Arc::clone(icon),
                                                        state: Arc::clone(state),
                                                        dir: *dir,
                                                        time_ds,
                                                        elapsed_ds: elapsed,
                                                        flick_ds: None,
                                                        moving,
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                }
                                push_packed_sprite!(
                                    plane,
                                    *blend_bucket,
                                    idx,
                                    target.as_deref().map(str::to_owned),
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
            ($ops:expr, $di:expr) => {{
                let di: usize = $di;
                let op = &$ops[di];
                    if op.group_anchor {
                        if needs_plane_pipeline {
                            if let Some(gid) = op.group {
                                let pos = compute_pos(op.id, op.tx, op.ty, op.px, op.py, op.abs);
                                let is_star_target =
                                    op.target.as_deref().is_some_and(|t| t.starts_with('*'));
                                flush_groups!(op.parent_group);
                                let (parent_shift, parent_translate) = group_stack
                                    .last()
                                    .map_or(([0.0, 0.0], [0.0, 0.0]), |f| {
                                        (f.star_shift, f.group_translate)
                                    });
                                let composed_cm = ColorRun::parse(&op.colors);
                                let icon_size = if !op.icon.is_empty() {
                                    self.resolve_sheet_index(
                                        device, queue, assets, &op.icon, op.screen,
                                    );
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
                                let has_filters = op.filters.as_deref().is_some_and(|f| !f.is_empty());
                                let can_cpu_bake = op.target.is_none()
                                    && op
                                        .filters
                                        .as_deref()
                                        .map_or(true, is_static_icon_displace_chain);
                                group_stack.push(OpenGroupFrame {
                                    gid,
                                    plane: op.plane,
                                    star_shift,
                                    group_translate,
                                    can_cpu_bake,
                                    has_filters,
                                    displace_srcs: Vec::new(),
                                    group: PlaneGroupItem {
                                        alpha: op.alpha,
                                        blend: op.blend,
                                        composed_cm,
                                        transform: baked_transform,
                                        pivot: [
                                            origin_xy[0] + half[0],
                                            origin_xy[1] + half[1],
                                        ],
                                        filters: op.filters.clone(),
                                        target: op.target.clone(),
                                        origin_xy,
                                        items: Vec::new(),
                                    },
                                });
                            }
                        }
                    } else if op.alpha > 0.0 {
                        if needs_plane_pipeline {
                            flush_groups!(op.group);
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
                                    select_active_plane!(op.plane);
                                    cur_plane_items.push(item);
                                }
                            }
                        } else if !op.icon.is_empty() {
                            let is_star_standalone =
                                op.target.as_deref().is_some_and(|t| t.starts_with('*'));
                            if !(is_star_standalone && !needs_plane_pipeline) {
                                let moving = is_atom_moving_cached(op.id, op.abs);
                                let elapsed = Some(
                                    self.dmi_timelines
                                        .elapsed_ds(op.id, &op.icon, &op.state, time_ds),
                                );
                                let mut used_flick_fallback = false;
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
                                        op.screen,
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
                                        let fb_res = self.resolve_sprite_cell(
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
                                            op.screen,
                                        );
                                        if fb_res.is_some() {
                                            used_flick_fallback = true;
                                        }
                                        fb_res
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
                                    if op.target.is_none() {
                                        if let Some(top) = group_stack.last_mut() {
                                            if top.can_cpu_bake {
                                                let max_srcs = if top.has_filters { 16 } else { 8 };
                                                if top.displace_srcs.len() >= max_srcs {
                                                    top.can_cpu_bake = false;
                                                    top.displace_srcs.clear();
                                                } else {
                                                    let (src_icon, src_state, src_elapsed, src_flick) =
                                                        if used_flick_fallback {
                                                            let (fb_i, fb_s) =
                                                                op.flick_fallback.as_ref().unwrap();
                                                            (
                                                                Arc::<str>::from(fb_i.as_str()),
                                                                Arc::<str>::from(fb_s.as_str()),
                                                                Some(self.dmi_timelines.elapsed_ds(
                                                                    op.id, fb_i, fb_s, time_ds,
                                                                )),
                                                                None,
                                                            )
                                                        } else {
                                                            (
                                                                Arc::<str>::from(op.icon.as_str()),
                                                                Arc::<str>::from(op.state.as_str()),
                                                                elapsed,
                                                                op.flick_elapsed_ds,
                                                            )
                                                        };
                                                    top.displace_srcs.push((
                                                        idx,
                                                        DisplaceSpriteSource {
                                                            icon: src_icon,
                                                            state: src_state,
                                                            dir: op.dir,
                                                            time_ds,
                                                            elapsed_ds: src_elapsed,
                                                            flick_ds: src_flick,
                                                            moving,
                                                        },
                                                    ));
                                                }
                                            }
                                        }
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
                    flush_groups!(None);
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
                                atlas_layer: mt.atlas_layer
                                    | if mt.pixelated {
                                        ATLAS_LAYER_FORCE_NEAREST
                                    } else {
                                        0
                                    },
                                cm_index,
                                alpha_bits: mt.alpha_bits,
                            });
                            self.scratch_instance_gens.push(mt.atlas_gen);
                            if mt.atlas_layer < 64 {
                                frame_layers_mask |= 1u64 << mt.atlas_layer;
                            }
                            push_packed_sprite!(
                                mt.plane,
                                0u8,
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

        // 4-way depth-ordered merge: static prepared ops + dynamic ops + cached departing ops + ungrouped maptext/particles!
        // Note: We clone nothing in any path by indexing each pre-sorted slice directly.
        let s_len = prepared_static.len();
        let d_len = dyn_ops_slice.len();
        let p_len = dep_ops_slice.len();
        let e_len = ungrouped_extras.len();

        if !self.cached_side_map {
            let mut cur_si = 0usize;
            let mut cur_di = 0usize;
            let mut cur_pi = 0usize;
            let mut cur_ei = 0usize;
            if d_len == 0 && p_len == 0 && e_len == 0 {
                while cur_si < s_len {
                    emit_static_op!(cur_si);
                    cur_si += 1;
                }
            } else {
                while cur_si < s_len || cur_di < d_len || cur_pi < p_len || cur_ei < e_len {
                    // Find the smallest non-static key ONCE, then stream all static ops `<= next_other`
                    // in a tight inner loop without 4-way Option comparisons per static sprite!
                    let mut next_other_kind = 0u8;
                    let mut next_other_key: Option<OpSortKey> = None;
                    if cur_di < d_len {
                        next_other_key = Some(dyn_keys_slice[cur_di]);
                        next_other_kind = 1;
                    }
                    if cur_pi < p_len {
                        let k = dep_keys_slice[cur_pi];
                        if next_other_key.map_or(true, |bk| k.cmp_depth(&bk) == Ordering::Less) {
                            next_other_key = Some(k);
                            next_other_kind = 2;
                        }
                    }
                    if cur_ei < e_len {
                        let k = ungrouped_extras[cur_ei].sort_key();
                        if next_other_key.map_or(true, |bk| k.cmp_depth(&bk) == Ordering::Less) {
                            next_other_key = Some(k);
                            next_other_kind = 3;
                        }
                    }
                    if let Some(nk) = next_other_key {
                        while cur_si < s_len
                            && prepared_static[cur_si].sort_key.cmp_depth(&nk) != Ordering::Greater
                        {
                            emit_static_op!(cur_si);
                            cur_si += 1;
                        }
                        match next_other_kind {
                            1 => {
                                emit_dynamic_op!(dyn_ops_slice, cur_di);
                                cur_di += 1;
                            }
                            2 => {
                                emit_dynamic_op!(dep_ops_slice, cur_pi);
                                cur_pi += 1;
                            }
                            _ => {
                                emit_extra_op!(cur_ei);
                                cur_ei += 1;
                            }
                        }
                    } else {
                        while cur_si < s_len {
                            emit_static_op!(cur_si);
                            cur_si += 1;
                        }
                    }
                }
            }
        } else if d_len == 0 && p_len == 0 {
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
            // Unified SIDE_MAP merge: monotonically merge static + dynamic + departing root units
            // in baseline depth order, resolve physical-Y overlaps across the unified stream, then
            // emit each top-level unit atomically so KEEP_TOGETHER / filtered groups stay contiguous.
            let mut dyn_units = std::mem::take(&mut self.mp_scratch.scratch_dyn_units);
            let mut dep_units = std::mem::take(&mut self.mp_scratch.scratch_dep_units);
            let mut merged_units = std::mem::take(&mut self.mp_scratch.scratch_merged_units);
            extract_dyn_units(
                dyn_ops_slice,
                dyn_keys_slice,
                camera,
                now_ms,
                &mut dyn_units,
            );
            extract_dyn_units(
                dep_ops_slice,
                dep_keys_slice,
                camera,
                now_ms,
                &mut dep_units,
            );
            merge_side_map_units(
                &self.mp_scratch.prepared_static_units,
                &dyn_units,
                &dep_units,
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
                            emit_dynamic_op!(dyn_ops_slice, cur_di);
                        }
                    }
                    MergeUnitSource::Departing(start, end) => {
                        for cur_pi in start..end {
                            emit_dynamic_op!(dep_ops_slice, cur_pi);
                        }
                    }
                }
            }
            while cur_ei < e_len {
                emit_extra_op!(cur_ei);
                cur_ei += 1;
            }
            self.mp_scratch.scratch_dyn_units = dyn_units;
            self.mp_scratch.scratch_dep_units = dep_units;
            self.mp_scratch.scratch_merged_units = merged_units;
        }

        // Flush any remaining open groups & orphan grouped maptext/particles (when plane pipeline is off).
        flush_groups!(None);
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
                    atlas_layer: mt.atlas_layer
                        | if mt.pixelated {
                            ATLAS_LAYER_FORCE_NEAREST
                        } else {
                            0
                        },
                    cm_index,
                    alpha_bits: mt.alpha_bits,
                });
                self.scratch_instance_gens.push(mt.atlas_gen);
                if mt.atlas_layer < 64 {
                    frame_layers_mask |= 1u64 << mt.atlas_layer;
                }
                push_packed_sprite!(
                    mt.plane,
                    0u8,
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
        flush_active_plane!();
        self.prepared_static_ops = prepared_static;
        self.grouped_mt = grouped_mt;
        self.grouped_pt = grouped_pt;
        self.ungrouped_extras = ungrouped_extras;
        self.group_stack = group_stack;
        let _ = fallback_region;
        self.last_frame_used_layers_mask = frame_layers_mask;
        self.scratch_dynamic_ops = dyn_ops_vec;
        self.scratch_dynamic_keys = dyn_keys_vec;
        if use_cached_departing {
            self.cached_static_departing_ops = dep_ops_vec;
            self.cached_static_departing_keys = dep_keys_vec;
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
        self.stage_plane_color_slot_alpha(
            device,
            queue,
            cursor,
            cm,
            straight_in,
            straight_out,
            1.0,
        )
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn stage_plane_color_slot_alpha(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cursor: &mut usize,
        cm: ColorMatrixGpu,
        straight_in: bool,
        straight_out: bool,
        alpha: f32,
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
                    1.0 - alpha.clamp(0.0, 1.0),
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
        self.stage_color_filter_pair_raw(device, queue, cursor, ColorFilterPairUniformRaw::single(u))
    }

    #[inline]
    fn stage_color_filter_pair_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cursor: &mut usize,
        first: ColorFilterUniformRaw,
        second: ColorFilterUniformRaw,
    ) -> u32 {
        self.stage_color_filter_pair_raw(
            device,
            queue,
            cursor,
            ColorFilterPairUniformRaw::pair(first, second),
        )
    }

    #[inline]
    fn stage_color_filter_pair_raw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cursor: &mut usize,
        pair: ColorFilterPairUniformRaw,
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
        let src = bytemuck::bytes_of(&pair);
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
            BgTexKey::FogPolar => self
                .fog_polar_tex
                .as_ref()
                .map_or(&self.output_target.view, |(_, v)| v),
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

    /// Fast 2-pass SS14-style Analytic 1D Polar Shadow Map Fog-of-War:
    /// - CPU builds a 4096-bin (`2048x2` RGBA8, 16 KiB) analytic polar distance texture (`FogPolar`)
    ///   storing exact solid wall front-edge distances (RG) and movable-opaque exit-edge distances (BA).
    /// - Pass 1 (`fs_fog_vis_mask`): evaluates a loop-free 9-tap adaptive screen-space PCF lookup at
    ///   full 1:1 logical resolution (capped <=1024px) into `fog_vis_target`, skipped when unchanged.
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

        // Full 1:1 logical visibility mask (capped <=1024px) — loop-free 9-tap polar PCF is
        // L1-resident and cheap enough to run crisp 1:1 on both integrated and discrete GPUs.
        let max_dim = logical_size[0].max(logical_size[1]).max(1.0);
        let max_cap = 1024.0_f32;
        let mask_scale = (max_cap / max_dim).min(1.0);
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
        if self.fog_polar_tex.is_none() {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("fog_polar_tex"),
                size: wgpu::Extent3d {
                    width: FOG_POLAR_W,
                    height: FOG_POLAR_H,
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
            self.fog_polar_tex = Some((tex, view));
            self.fog_polar_cache_key = None;
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
        }

        // Quantize `q_cam` and `eye_tile` cleanly to 0.25 logical px so -0.0/+0.0 and tiny
        // sub-quarter-pixel float jitter never trigger redundant Pass-1 invalidations.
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
        // Pass 1: Analytic 1D polar visibility mask (`Fog`, `FogPolar` -> `FogVis`), skipped when unchanged.
        if self.fog_vis_cache_key != Some(vis_cache_key) {
            let polar_key = (self.fog_uploaded_rev, eye_q);
            if self.fog_polar_cache_key != Some(polar_key) {
                if let (Some(fog), Some((polar_tex, _))) =
                    (self.cached_fog_grid.as_ref(), self.fog_polar_tex.as_ref())
                {
                    build_fog_polar_map(fog, fog_eye, &mut self.fog_polar_buf);
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: polar_tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &self.fog_polar_buf[..],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(FOG_POLAR_W * 4),
                            rows_per_image: Some(FOG_POLAR_H),
                        },
                        wgpu::Extent3d {
                            width: FOG_POLAR_W,
                            height: FOG_POLAR_H,
                            depth_or_array_layers: 1,
                        },
                    );
                    self.fog_polar_cache_key = Some(polar_key);
                }
            }
            self.ensure_fog_vis_pipeline(device);
            self.ensure_post_bg(device, BgTexKey::Fog, BgTexKey::FogPolar);
            let bg_mask = &self.cached_post_bgs[&(BgTexKey::Fog, BgTexKey::FogPolar)];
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

    let total_ops = ops.len();
    let mut group_nodes: FastHashMap<u64, GroupNode> = FastHashMap::default();
    let mut group_order: Vec<u64> = Vec::new();
    let mut plain: Vec<StaticOpEntry> = Vec::with_capacity(total_ops);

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

    let mut children_of: FastHashMap<u64, Vec<u64>> = FastHashMap::default();
    for &gid in &group_order {
        if let Some(parent) = group_nodes.get(&gid).and_then(|n| n.parent) {
            children_of.entry(parent).or_default().push(gid);
        }
    }

    fn build_group(
        gid: u64,
        nodes: &mut FastHashMap<u64, GroupNode>,
        children_of: &FastHashMap<u64, Vec<u64>>,
        built: &mut FastHashSet<u64>,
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

    let mut built: FastHashSet<u64> = FastHashSet::default();
    let mut root_units: Vec<Option<Unit>> = Vec::with_capacity(plain.len() + group_order.len());
    for op in plain {
        root_units.push(Some(Unit::Leaf(op)));
    }

    for &gid in &group_order {
        let is_top = group_nodes.get(&gid).is_some_and(|n| n.parent.is_none());
        if !is_top {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(Some(unit));
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Some(Unit::Leaf(op)));
            }
        }
    }

    for &gid in &group_order {
        if built.contains(&gid) {
            continue;
        }
        if let Some(unit) = build_group(gid, &mut group_nodes, &children_of, &mut built) {
            root_units.push(Some(unit));
        } else if let Some(node) = group_nodes.remove(&gid) {
            for op in node.members {
                root_units.push(Some(Unit::Leaf(op)));
            }
        }
    }

    // Sort compact `(index, OpSortKey)` pairs instead of swapping bulky `Unit` structs!
    let mut order: Vec<(usize, OpSortKey)> = root_units
        .iter()
        .enumerate()
        .map(|(i, u)| (i, OpSortKey::from_static_op(u.as_ref().unwrap().key())))
        .collect();
    order.sort_by(|a, b| a.1.cmp_depth(&b.1));
    if apply_side_map_overlaps
        && root_units
            .iter()
            .any(|u| u.as_ref().unwrap().key().side_y.is_some())
    {
        resolve_side_map_overlaps(&mut order, |&(i, _)| {
            root_units[i].as_ref().unwrap().key().overlap_key()
        });
    }

    let mut result = Vec::with_capacity(total_ops);
    for (idx, _) in order {
        if let Some(unit) = root_units[idx].take() {
            unit.expand(&mut result);
        }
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

/// Merge monotonic baseline-ordered static, dynamic, and cached departing root units and
/// resolve BYOND 516 `SIDE_MAP` physical-Y overlaps across the unified stream without cloning.
fn merge_side_map_units(
    static_units: &[StaticUnitSpan],
    dyn_units: &[StaticUnitSpan],
    dep_units: &[StaticUnitSpan],
    out: &mut Vec<MergedUnit>,
) {
    out.clear();
    out.reserve(static_units.len() + dyn_units.len() + dep_units.len());
    let mut su = 0usize;
    let mut du = 0usize;
    let mut pu = 0usize;
    while su < static_units.len() || du < dyn_units.len() || pu < dep_units.len() {
        let mut best_kind = 0u8;
        let mut best_key: Option<OpSortKey> = None;
        if su < static_units.len() {
            best_key = Some(static_units[su].sort_key);
            best_kind = 0;
        }
        if du < dyn_units.len() {
            let k = dyn_units[du].sort_key;
            if best_key.map_or(true, |bk| k.cmp_depth(&bk) == Ordering::Less) {
                best_key = Some(k);
                best_kind = 1;
            }
        }
        if pu < dep_units.len() {
            let k = dep_units[pu].sort_key;
            if best_key.map_or(true, |bk| k.cmp_depth(&bk) == Ordering::Less) {
                best_kind = 2;
            }
        }
        match best_kind {
            0 => {
                let u = static_units[su];
                out.push(MergedUnit {
                    source: MergeUnitSource::Static(u.start, u.end),
                    sort_key: u.sort_key,
                    overlap_key: u.overlap_key,
                });
                su += 1;
            }
            1 => {
                let u = dyn_units[du];
                out.push(MergedUnit {
                    source: MergeUnitSource::Dynamic(u.start, u.end),
                    sort_key: u.sort_key,
                    overlap_key: u.overlap_key,
                });
                du += 1;
            }
            _ => {
                let u = dep_units[pu];
                out.push(MergedUnit {
                    source: MergeUnitSource::Departing(u.start, u.end),
                    sort_key: u.sort_key,
                    overlap_key: u.overlap_key,
                });
                pu += 1;
            }
        }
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
        + atom.effective_px().unwrap_or(0.0)
        + atom.app.w.unwrap_or(0.0);
    let py = atom.anchor_y.unwrap_or(0.0)
        + atom.effective_py().unwrap_or(0.0)
        + atom.app.z.unwrap_or(0.0);
    let anchor_y = atom.anchor_y.unwrap_or(0.0);
    let eff_y = atom.effective_py().unwrap_or(0.0);
    let (side_y, side_row) = if side_map && abs.is_none() {
        let step_y = atom.effective_step_y();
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
    let eff_y = atom.effective_py().unwrap_or(0.0);
    let px = atom.anchor_x.unwrap_or(0.0)
        + atom.effective_px().unwrap_or(0.0)
        + atom.app.w.unwrap_or(0.0);
    let py = anchor_y + eff_y + atom.app.z.unwrap_or(0.0);
    let step_y = atom.effective_step_y();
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

#[inline]
fn is_std_src_over_bucket(b: u8) -> bool {
    b == 0 || b == BLEND_BUCKET_FORCE_NEAREST
}

#[inline]
fn is_pure_translation_affine([ga, gb, _, gd, ge, _]: [f32; 6]) -> bool {
    (ga - 1.0).abs() <= 1e-5
        && gb.abs() <= 1e-5
        && gd.abs() <= 1e-5
        && (ge - 1.0).abs() <= 1e-5
}

#[inline]
fn apply_group_transform_to_inst(inst: &mut SpriteInstanceCompact, pivot: [f32; 2], tr: [f32; 6]) {
    let [ga, gb, gc, gd, ge, gf] = tr;
    if is_pure_translation_affine(tr) {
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
}

#[inline]
fn inst_cm_stage_count(inst: &SpriteInstanceCompact) -> usize {
    if inst.cm_index > 0 {
        ((inst.cm_index >> 20) as usize) + 1
    } else if inst.tint_rgba != 0xFFFF_FFFF {
        1
    } else {
        0
    }
}

fn append_cm_run_to_inst(
    inst: &mut SpriteInstanceCompact,
    run: &[ColorMatrixGpu],
    cms: &mut Vec<ColorMatrixGpu>,
) {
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
    if group.target.is_some() || !group.filters_slice().is_empty() {
        return false;
    }
    // Discard 0-sprite groups and fully transparent groups outright.
    if group.items.is_empty() || group.alpha <= 0.0 {
        group.items.clear();
        return true;
    }

    let is_std_src_over = is_std_src_over_bucket;
    let is_pure_translation = is_pure_translation_affine;
    let inst_cm_stages = inst_cm_stage_count;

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

    // A group with its own blend or opacity still needs a separate pass.
    // For sprite-only groups we can move the geometry before rasterization:
    // rotating the viewport-sized scratch texture loses offscreen sprites
    // that would have rotated into view.
    let needs_pass = group.blend >= 2 || group.alpha < 0.999;
    if needs_pass && (group.transform.is_none() || group.composed_cm.is_some()) {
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
                        (needs_pass || is_std_src_over(*blend_bucket))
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
                // The sprites already carry the transform. In the separate
                // pass, composite them once with the original blend and alpha.
                group.transform = None;
                !needs_pass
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
        Some(run) if run.as_slice().len() != 1 => false,
        Some(run) => {
            let cm = &run.as_slice()[0];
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

/// P0.1 Part A: For filtered `PlaneGroupItem`s that have `target.is_none()` and contain ONLY
/// leaf `PlaneDrawItem::Sprites` (no nested `Group`/`Relay`), fold pre-filter `composed_cm`,
/// `alpha`, and `transform` directly into each child `SpriteInstanceCompact` (preserving exact
/// BYOND pre-filter order `color -> alpha -> transform -> filter` and shifting `group.pivot`
/// by `(tr[2], tr[5])`).
///
/// Eliminates `dmrun_group_color_matrix` and `dmrun_group_pre_filter_transform` offscreen passes
/// (saving 2 full RenderPasses per filtered bullet/explosion!) and normalizes outer group state
/// (`composed_cm: None`, `transform: None`, `alpha: 1.0`) so identical-filter groups batch cleanly!
fn fold_filtered_group_pre_passes(
    group: &mut PlaneGroupItem,
    instances: &mut [SpriteInstanceCompact],
    cms: &mut Vec<ColorMatrixGpu>,
) -> bool {
    if group.target.is_some()
        || group.filters_slice().is_empty()
        || group.items.is_empty()
        || group.alpha <= 0.0
    {
        return false;
    }
    if group.composed_cm.is_none()
        && group.transform.is_none()
        && (group.alpha - 1.0).abs() <= 1e-4
    {
        return false;
    }

    // Must contain ONLY leaf `PlaneDrawItem::Sprites` (no nested `Group` or `Relay`).
    let mut total_sprites = 0usize;
    for item in &group.items {
        match item {
            PlaneDrawItem::Sprites { range, .. } => {
                let start = range.start as usize;
                let end = range.end as usize;
                if end > instances.len() || end < start {
                    return false;
                }
                total_sprites += end - start;
            }
            PlaneDrawItem::Group(_) | PlaneDrawItem::Relay { .. } => return false,
        }
    }
    if total_sprites == 0 {
        return false;
    }

    let mut folded_any = false;

    // Case 1: Single-sprite filtered group (covers bullets, plasma bolts, explosion tiles,
    // glowing effects): no sibling overlap exists, so `composed_cm`, `alpha`, and `transform`
    // fold bit-exactly into the single `SpriteInstanceCompact`!
    if total_sprites == 1 && group.items.len() == 1 {
        let PlaneDrawItem::Sprites {
            blend_bucket,
            range,
        } = &mut group.items[0]
        else {
            return false;
        };
        let base_blend = *blend_bucket & !BLEND_BUCKET_FORCE_NEAREST;
        if base_blend > 1 {
            return false;
        }
        let idx = range.start as usize;
        // Inside a fresh transparent target (`dst == 0`), BLEND_ADD (1) and BLEND_NORMAL (0)
        // write identical premultiplied pixels; normalize to 0 so batched sprites share 1 pipeline!
        if base_blend == 1 {
            *blend_bucket &= BLEND_BUCKET_FORCE_NEAREST;
        }

        // Step 1: Fold `composed_cm` ahead of `alpha` and `transform`.
        if let Some(run) = &group.composed_cm {
            let slice = run.as_slice();
            let inst = &instances[idx];
            let child_alpha = f32::from_bits(inst.alpha_bits);
            let color_ok = inst_cm_stage_count(inst) + slice.len() <= 4096
                && slice.iter().all(|cm| {
                    cm.cm_offset[3].abs() <= 1e-5
                        && (slice.len() == 1 || cm_commutes_with_alpha(cm))
                        && (child_alpha >= 0.999 || cm_commutes_with_alpha(cm))
                });
            if color_ok {
                append_cm_run_to_inst(&mut instances[idx], slice, cms);
                group.composed_cm = None;
                folded_any = true;
            }
        }

        // Step 2: Fold `alpha` once `composed_cm` is cleared (exact `color -> alpha` order).
        if group.composed_cm.is_none() && group.alpha < 0.999 {
            let inst = &mut instances[idx];
            let combined_alpha =
                (f32::from_bits(inst.alpha_bits) * group.alpha.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            inst.alpha_bits = combined_alpha.to_bits();
            group.alpha = 1.0;
            folded_any = true;
        }

        // Step 3: Fold `transform` around `group.pivot` once `composed_cm` is cleared,
        // shifting `group.pivot` by `[tr[2], tr[5]]` so spatial filters keep exact origin!
        if group.composed_cm.is_none() {
            if let Some(tr) = group.transform {
                let det = tr[0] * tr[4] - tr[1] * tr[3];
                let inst = &instances[idx];
                let has_clip = inst.clip_rect[2] > inst.clip_rect[0]
                    && inst.clip_rect[3] > inst.clip_rect[1];
                if det.is_finite() && det.abs() >= 1e-6 && (!has_clip || is_pure_translation_affine(tr)) {
                    apply_group_transform_to_inst(&mut instances[idx], group.pivot, tr);
                    group.pivot = [group.pivot[0] + tr[2], group.pivot[1] + tr[5]];
                    group.transform = None;
                    folded_any = true;
                }
            }
        }
        return folded_any;
    }

    // Case 2: Multi-sprite filtered group (leaf sprites only):
    // - Pure linear RGB tint `ColorRun::One` distributes across std src-over children by linearity.
    // - `transform` folds directly into all leaf sprites (when no child has `clip_rect`, or pure translation).
    // - `alpha < 0.999` stays at group level to preserve flat `KEEP_TOGETHER` opacity across overlaps!
    if let Some(cm) = group.composed_cm.as_ref().and_then(ColorRun::single) {
        if is_pure_linear_rgb_tint_cm(cm) {
            let can_distribute = group.items.iter().all(|it| match it {
                PlaneDrawItem::Sprites {
                    blend_bucket,
                    range,
                } => {
                    is_std_src_over_bucket(*blend_bucket)
                        && range
                            .clone()
                            .all(|idx| inst_cm_stage_count(&instances[idx as usize]) + 1 <= 4096)
                }
                _ => false,
            });
            if can_distribute {
                let cm_val = *cm;
                let mut shared_cm_idx: Option<u32> = None;
                for it in &group.items {
                    if let PlaneDrawItem::Sprites { range, .. } = it {
                        for idx in range.clone() {
                            let inst = &mut instances[idx as usize];
                            if inst.cm_index == 0 && inst.tint_rgba == 0xFFFF_FFFF {
                                let cm_idx = *shared_cm_idx.get_or_insert_with(|| {
                                    let slot = (cms.len() as u32) + 1;
                                    cms.push(cm_val);
                                    slot
                                });
                                inst.cm_index = cm_idx;
                            } else {
                                append_cm_run_to_inst(inst, &[cm_val], cms);
                            }
                        }
                    }
                }
                group.composed_cm = None;
                folded_any = true;
            }
        }
    }

    if group.composed_cm.is_none() {
        if let Some(tr) = group.transform {
            let det = tr[0] * tr[4] - tr[1] * tr[3];
            let pure_tr = is_pure_translation_affine(tr);
            let can_transform_all = det.is_finite()
                && det.abs() >= 1e-6
                && group.items.iter().all(|it| match it {
                    PlaneDrawItem::Sprites { range, .. } => range.clone().all(|idx| {
                        let s = &instances[idx as usize];
                        pure_tr
                            || !(s.clip_rect[2] > s.clip_rect[0]
                                && s.clip_rect[3] > s.clip_rect[1])
                    }),
                    _ => false,
                });
            if can_transform_all {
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
                group.pivot = [group.pivot[0] + tr[2], group.pivot[1] + tr[5]];
                group.transform = None;
                folded_any = true;
            }
        }
    }

    folded_any
}

/// Returns `true` when `filters` is a non-empty chain of static-icon `displace` and/or `layer`
/// filters (no `render_source`, bounded displacement/offset `<= 32` px, identity `layer`
/// transform, `blend_mode <= 5`) such as TG13/SPLURT height `displace` and textured bodypart
/// `layer` filters.
fn is_static_icon_displace_chain(filters: &[AppearanceFilter]) -> bool {
    if filters.is_empty() || filters.len() > 8 {
        return false;
    }
    let mut total_size = 0.0f32;
    for f in filters {
        if f.render_source.as_deref().is_some_and(|s| !s.is_empty()) {
            return false;
        }
        if f.icon.as_deref().map_or(true, str::is_empty) {
            return false;
        }
        let x = f.x.unwrap_or(0.0);
        let y = f.y.unwrap_or(0.0);
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        match f.filter_type.as_deref() {
            Some("displace") => {
                let sz = f.size.unwrap_or(1.0);
                if !sz.is_finite() || sz.abs() > 32.0 {
                    return false;
                }
                total_size += sz.abs();
            }
            Some("layer") => {
                if x.abs() > 32.0 || y.abs() > 32.0 || f.blend_mode.unwrap_or(0) > 5 {
                    return false;
                }
                if let Some(tr) = f.transform {
                    let is_id = (tr[0] - 1.0).abs() <= 1e-5
                        && tr[1].abs() <= 1e-5
                        && tr[2].abs() <= 1e-5
                        && tr[3].abs() <= 1e-5
                        && (tr[4] - 1.0).abs() <= 1e-5
                        && tr[5].abs() <= 1e-5;
                    if !is_id {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
    total_size <= 32.0
}

#[inline]
fn hash_displace_filters(filters: &[AppearanceFilter]) -> (u64, u64) {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    let mix = |h: &mut u64, v: u64, mul: u64| {
        *h ^= v;
        *h = h.wrapping_mul(mul);
        *h ^= *h >> 27;
    };
    for f in filters {
        let kind_tag: u64 = if f.filter_type.as_deref() == Some("layer") { 2 } else { 1 };
        mix(&mut h1, kind_tag, 0x0000_0100_0000_01b3);
        mix(&mut h2, kind_tag.wrapping_add(0x5a), 0x9e37_79b9_7f4a_7c15);
        let icon = f.icon.as_deref().unwrap_or("");
        for b in icon.as_bytes() {
            mix(&mut h1, u64::from(*b), 0x0000_0100_0000_01b3);
            mix(&mut h2, u64::from(*b).wrapping_add(0x9e), 0x9e37_79b9_7f4a_7c15);
        }
        let xq = (f.x.unwrap_or(0.0) * 16.0).round() as i32 as u32 as u64;
        let yq = (f.y.unwrap_or(0.0) * 16.0).round() as i32 as u32 as u64;
        let sq = (f.size.unwrap_or(1.0) * 16.0).round() as i32 as u32 as u64;
        let fl = u64::from(f.flags.unwrap_or(0)) | (u64::from(f.blend_mode.unwrap_or(0)) << 8);
        let packed = xq ^ (yq.rotate_left(16)) ^ (sq.rotate_left(32)) ^ (fl.rotate_left(48));
        mix(&mut h1, packed, 0x0000_0100_0000_01b3);
        mix(&mut h2, packed.rotate_left(13), 0x9e37_79b9_7f4a_7c15);
        if kind_tag == 2 {
            let col = parse_filter_rgba(f.color.as_ref(), [1.0, 1.0, 1.0, 1.0]);
            let col_u32 = pack_rgba8_unorm(col[0], col[1], col[2], col[3]);
            mix(&mut h1, u64::from(col_u32), 0x0000_0100_0000_01b3);
            mix(&mut h2, u64::from(col_u32).rotate_left(9), 0x9e37_79b9_7f4a_7c15);
        }
    }
    (h1, h2)
}

#[inline]
fn hash_inst_color_matrices(inst: &SpriteInstanceCompact, cms: &[ColorMatrixGpu]) -> u64 {
    if inst.cm_index == 0 {
        return 0;
    }
    let start = ((inst.cm_index & 0xfffff) as usize).saturating_sub(1);
    let count = ((inst.cm_index >> 20) as usize) + 1;
    let Some(slice) = cms.get(start..start.saturating_add(count)) else {
        return 0;
    };
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for cm in slice {
        for v in cm
            .cm0
            .iter()
            .chain(cm.cm1.iter())
            .chain(cm.cm2.iter())
            .chain(cm.cm3.iter())
            .chain(cm.cm_offset.iter())
        {
            h ^= u64::from(v.to_bits());
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

#[inline]
fn slice_inst_color_matrices<'a>(
    inst: &SpriteInstanceCompact,
    cms: &'a [ColorMatrixGpu],
) -> Option<&'a [ColorMatrixGpu]> {
    if inst.cm_index == 0 {
        return Some(&[]);
    }
    let start = ((inst.cm_index & 0xfffff) as usize).saturating_sub(1);
    let count = ((inst.cm_index >> 20) as usize) + 1;
    cms.get(start..start.saturating_add(count))
}

fn evict_displaced_cache_lru(
    displaced_cache: &mut HashMap<DisplacedSpriteKey, CachedDisplacedSprite>,
    mega_atlas: &GpuMegaAtlas,
    frame_id: u64,
) {
    if displaced_cache.len() < MAX_DISPLACED_SPRITE_CACHE {
        return;
    }
    displaced_cache.retain(|_, e| mega_atlas.layer_generation(e.region.layer) == e.atlas_gen);
    if displaced_cache.len() < MAX_DISPLACED_SPRITE_CACHE {
        return;
    }
    // Age-based LRU eviction: drop the oldest 25% of non-active-frame entries instead of
    // hard-clearing the entire hot working set!
    let mut stamps: Vec<u64> = displaced_cache
        .values()
        .filter(|e| e.last_used_frame < frame_id)
        .map(|e| e.last_used_frame)
        .collect();
    if stamps.is_empty() {
        return;
    }
    let target_drop = (MAX_DISPLACED_SPRITE_CACHE / 4).max(1).min(stamps.len() - 1);
    let (_, cutoff, _) = stamps.select_nth_unstable(target_drop);
    let cutoff_frame = *cutoff;
    let mut dropped = 0usize;
    let drop_budget = (MAX_DISPLACED_SPRITE_CACHE / 4).max(1);
    displaced_cache.retain(|_, e| {
        if e.last_used_frame < frame_id && e.last_used_frame <= cutoff_frame && dropped < drop_budget
        {
            dropped += 1;
            false
        } else {
            true
        }
    });
}

#[inline]
fn inst_cm_commutes_with_displace(inst: &SpriteInstanceCompact, cms: &[ColorMatrixGpu]) -> bool {
    if inst.cm_index == 0 {
        return true;
    }
    let start = ((inst.cm_index & 0xfffff) as usize).saturating_sub(1);
    let count = ((inst.cm_index >> 20) as usize) + 1;
    let Some(slice) = cms.get(start..start.saturating_add(count)) else {
        return false;
    };
    slice.iter().all(|cm| {
        cm.cm_offset.iter().all(|v| v.abs() <= 1e-5)
            && cm.cm3[0].abs() <= 1e-5
            && cm.cm3[1].abs() <= 1e-5
            && cm.cm3[2].abs() <= 1e-5
            && (cm.cm3[3] - 1.0).abs() <= 1e-5
    })
}

fn extract_sprite_cell_straight_rgba(
    assets: &AssetManager,
    src: &DisplaceSpriteSource,
) -> Option<(u32, u32, Vec<u8>)> {
    let sheet = assets.get_or_request(&src.icon)?;
    let sw = sheet.width.max(1);
    let sh = sheet.height.max(1);
    if sheet.meta.states.is_empty() {
        return Some((sw, sh, sheet.rgba.clone()));
    }
    let st = if src.flick_ds.is_some() {
        if src.state.is_empty() {
            sheet.meta.states.get("")?
        } else {
            sheet.meta.states.get(src.state.as_ref())?
        }
    } else {
        lookup_state(&sheet.meta, &src.state, src.moving)?
    };
    let icon_w = sheet.meta.width.max(1);
    let icon_h = sheet.meta.height.max(1);
    let cols = (sw / icon_w).max(1) as usize;
    let dir_slot = dir_to_slot(src.dir, st.dirs);
    let frame_i = if let Some(fds) = src.flick_ds {
        select_frame_index_one_shot(st, fds)
    } else {
        select_frame_index_with_loop(st, src.time_ds, src.elapsed_ds)
    };
    let slot = st.first_frame + frame_i * usize::from(st.dirs.max(1)) + dir_slot;
    let col = (slot % cols) as u32;
    let row = (slot / cols) as u32;
    let x0 = col.saturating_mul(icon_w);
    let y0 = row.saturating_mul(icon_h);
    if x0 + icon_w > sw || y0 + icon_h > sh {
        return None;
    }
    let mut out = vec![0u8; (icon_w as usize) * (icon_h as usize) * 4];
    let row_bytes = (icon_w as usize) * 4;
    for r in 0..icon_h as usize {
        let src_off = ((y0 as usize + r) * (sw as usize) + (x0 as usize)) * 4;
        let dst_off = r * row_bytes;
        if src_off + row_bytes > sheet.rgba.len() {
            return None;
        }
        out[dst_off..dst_off + row_bytes].copy_from_slice(&sheet.rgba[src_off..src_off + row_bytes]);
    }
    Some((icon_w, icon_h, out))
}

/// CPU-bake and Mega-Atlas-cache:
/// 1. Static-icon `displace` and/or `layer` filter groups (e.g. TG13/SPLURT height `displace`
///    and textured bodypart `layer` filters on 10–15 overlays per human);
/// 2. Small (`2..=8` sprite) leaf `KEEP_TOGETHER` / `BLEND_INSET_OVERLAY` groups (e.g. bloody
///    clothing overlays, with or without `displace`/`layer` filters), collapsing them into a
///    single Mega-Atlas sprite so outer `KEEP_TOGETHER` humans inline cleanly into 1 draw call!
#[allow(clippy::too_many_arguments)]
fn try_bake_displace_group_into_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets: &AssetManager,
    group: &mut PlaneGroupItem,
    displace_srcs: &[(u32, DisplaceSpriteSource)],
    instances: &mut Vec<SpriteInstanceCompact>,
    instance_gens: &mut Vec<u64>,
    layers_mask: &mut u64,
    cms: &[ColorMatrixGpu],
    mega_atlas: &mut GpuMegaAtlas,
    atlas_tex_bgl: &wgpu::BindGroupLayout,
    nearest_sampler: &wgpu::Sampler,
    linear_sampler: &wgpu::Sampler,
    frame_id: u64,
    fallback_region: AtlasRegion,
    cpu_filter_masks: &mut HashMap<String, Arc<CpuFilterMask>>,
    displaced_cache: &mut HashMap<DisplacedSpriteKey, CachedDisplacedSprite>,
) -> bool {
    let filters = group.filters_slice();
    let has_filters = !filters.is_empty();
    if group.target.is_some()
        || group.composed_cm.is_some()
        || group.transform.is_some()
        || group.items.is_empty()
        || group.blend > 5
    {
        return false;
    }
    if has_filters {
        if (group.alpha - 1.0).abs() > 1e-4 || !is_static_icon_displace_chain(filters) {
            return false;
        }
    }

    // Validate leaf-only sprite structure and collect `(sprite_idx, base_blend_bucket)`.
    let mut sprite_entries: Vec<(u32, u8)> = Vec::with_capacity(displace_srcs.len().min(16));
    let mut max_child_blend = 0u8;
    let mut any_force_nearest = false;
    for item in &group.items {
        match item {
            PlaneDrawItem::Sprites {
                blend_bucket,
                range,
            } => {
                let base_blend = *blend_bucket & !BLEND_BUCKET_FORCE_NEAREST;
                if (*blend_bucket & BLEND_BUCKET_FORCE_NEAREST) != 0 {
                    any_force_nearest = true;
                }
                max_child_blend = max_child_blend.max(base_blend);
                for idx in range.clone() {
                    if sprite_entries.len() >= 16 || (idx as usize) >= instances.len() {
                        return false;
                    }
                    sprite_entries.push((idx, base_blend));
                }
            }
            PlaneDrawItem::Group(_) | PlaneDrawItem::Relay { .. } => return false,
        }
    }
    if sprite_entries.is_empty() {
        return false;
    }

    let fb_uv_bits = [
        fallback_region.u0.to_bits(),
        fallback_region.v0.to_bits(),
        fallback_region.u1.to_bits(),
        fallback_region.v1.to_bits(),
    ];
    let has_layer_filter = filters
        .iter()
        .any(|f| f.filter_type.as_deref() == Some("layer"));
    let (filters_hash_lo, filters_hash_hi) = if has_filters {
        hash_displace_filters(filters)
    } else {
        (0, 0)
    };
    let filter_count = filters.len() as u8;
    let pivot = group.pivot;

    // Helper to lazily load CPU masks for `filters` once on cache miss.
    let load_filter_masks = |loaded_masks: &mut Vec<Arc<CpuFilterMask>>,
                             cpu_filter_masks: &mut HashMap<String, Arc<CpuFilterMask>>|
     -> bool {
        if !loaded_masks.is_empty() || filters.is_empty() {
            return true;
        }
        loaded_masks.reserve(filters.len());
        for f in filters {
            let icon_name = f.icon.as_deref().unwrap_or("");
            if let Some(m) = cpu_filter_masks.get(icon_name) {
                loaded_masks.push(Arc::clone(m));
            } else {
                let Some(sheet) = assets.get_or_request(icon_name) else {
                    return false;
                };
                let mask = Arc::new(extract_filter_icon_premul(&sheet));
                if cpu_filter_masks.len() >= 256 {
                    cpu_filter_masks.clear();
                }
                cpu_filter_masks.insert(icon_name.to_string(), Arc::clone(&mask));
                loaded_masks.push(mask);
            }
        }
        true
    };

    fn build_filter_stages<'a>(
        filters: &[AppearanceFilter],
        loaded_masks: &'a [Arc<CpuFilterMask>],
    ) -> Vec<CpuFilterStage<'a>> {
        filters
            .iter()
            .zip(loaded_masks.iter())
            .map(|(f, m)| {
                if f.filter_type.as_deref() == Some("layer") {
                    CpuFilterStage::Layer {
                        mask: m.as_ref(),
                        x: f.x.unwrap_or(0.0),
                        y: f.y.unwrap_or(0.0),
                        blend_mode: f.blend_mode.unwrap_or(0),
                        underlay: (f.flags.unwrap_or(0) & 2) != 0,
                        color: parse_filter_rgba(f.color.as_ref(), [1.0, 1.0, 1.0, 1.0]),
                    }
                } else {
                    CpuFilterStage::Displace(CpuDisplaceSpec {
                        mask: m.as_ref(),
                        x: f.x.unwrap_or(0.0),
                        y: f.y.unwrap_or(0.0),
                        size: f.size.unwrap_or(1.0),
                        flags: f.flags.unwrap_or(0),
                    })
                }
            })
            .collect()
    }

    // Route B: Multi-sprite composite bake into 1 single Mega-Atlas sprite!
    // Handles 2..=8 leaf sprites whenever:
    //  - `filters` is empty (e.g. bloody clothes with `BLEND_INSET_OVERLAY` child, or semi-transparent
    //    multi-sprite `KEEP_TOGETHER` overlays), OR
    //  - `filters` has `layer` or children have non-standard blends (cannot bake per-sprite independently).
    let needs_composite_bake = sprite_entries.len() >= 2
        && (!has_filters || has_layer_filter || max_child_blend != 0 || group.blend > 1);
    if needs_composite_bake {
        if sprite_entries.len() > 8 || max_child_blend > 4 {
            return false;
        }
        // Compute tight bounding box in Y-up logical pixels.
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &(idx, _) in &sprite_entries {
            let inst = &instances[idx as usize];
            if (inst.affine_abcd[0] - 1.0).abs() > 1e-5
                || inst.affine_abcd[1].abs() > 1e-5
                || inst.affine_abcd[2].abs() > 1e-5
                || (inst.affine_abcd[3] - 1.0).abs() > 1e-5
            {
                return false;
            }
            if inst.clip_rect[2] > inst.clip_rect[0] && inst.clip_rect[3] > inst.clip_rect[1] {
                return false;
            }
            let x0 = inst.pos_size[0];
            let y0 = inst.pos_size[1];
            let sw = inst.pos_size[2];
            let sh = inst.pos_size[3];
            if !x0.is_finite()
                || !y0.is_finite()
                || !sw.is_finite()
                || !sh.is_finite()
                || sw < 1.0
                || sh < 1.0
                || sw > 96.0
                || sh > 96.0
                || (sw - sw.round()).abs() > 1e-3
                || (sh - sh.round()).abs() > 1e-3
            {
                return false;
            }
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x0 + sw);
            max_y = max_y.max(y0 + sh);
        }
        let cw_f = max_x - min_x;
        let ch_f = max_y - min_y;
        if !cw_f.is_finite()
            || !ch_f.is_finite()
            || cw_f < 1.0
            || ch_f < 1.0
            || cw_f > 96.0
            || ch_f > 96.0
            || (cw_f - cw_f.round()).abs() > 1e-3
            || (ch_f - ch_f.round()).abs() > 1e-3
        {
            return false;
        }
        let canvas_w = cw_f.round() as u32;
        let canvas_h = ch_f.round() as u32;
        let pivot_rel = [pivot[0] - min_x, pivot[1] - min_y];
        if !pivot_rel[0].is_finite() || !pivot_rel[1].is_finite() {
            return false;
        }

        // Validate integer relative offsets & hash all child sprites into a deterministic key.
        let mut rel_offsets: Vec<[u32; 2]> = Vec::with_capacity(sprite_entries.len());
        let mut src_layers_mask: u64 = 0;
        let mut h_lo = 0xcbf2_9ce4_8422_2325u64;
        let mut h_hi = 0x8422_2325_cbf2_9ce4u64;
        let mix2 = |a: &mut u64, b: &mut u64, v: u64| {
            *a ^= v;
            *a = a.wrapping_mul(0x0000_0100_0000_01b3);
            *a ^= *a >> 27;
            *b ^= v.rotate_left(19).wrapping_add(0x9e37_79b9_7f4a_7c15);
            *b = b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *b ^= *b >> 29;
        };
        mix2(&mut h_lo, &mut h_hi, sprite_entries.len() as u64);

        for &(idx, blend_bucket) in &sprite_entries {
            let inst = &instances[idx as usize];
            let raw_layer = inst.atlas_layer & !ATLAS_LAYER_FORCE_NEAREST;
            let src_gen = instance_gens[idx as usize];
            let uv_bits = [
                inst.uv_rect[0].to_bits(),
                inst.uv_rect[1].to_bits(),
                inst.uv_rect[2].to_bits(),
                inst.uv_rect[3].to_bits(),
            ];
            if raw_layer == fallback_region.layer && uv_bits == fb_uv_bits {
                return false;
            }
            let dx = inst.pos_size[0] - min_x;
            let dy = inst.pos_size[1] - min_y;
            if (dx - dx.round()).abs() > 1e-3 || (dy - dy.round()).abs() > 1e-3 || dx < -0.5 || dy < -0.5 {
                return false;
            }
            let ox = dx.round().max(0.0) as u32;
            let oy = dy.round().max(0.0) as u32;
            rel_offsets.push([ox, oy]);
            if raw_layer < 64 {
                src_layers_mask |= 1u64 << raw_layer;
            }
            let cm_hash = hash_inst_color_matrices(inst, cms);
            mix2(&mut h_lo, &mut h_hi, u64::from(raw_layer) | (u64::from(blend_bucket) << 32));
            mix2(&mut h_lo, &mut h_hi, src_gen);
            mix2(&mut h_lo, &mut h_hi, u64::from(uv_bits[0]) | (u64::from(uv_bits[1]) << 32));
            mix2(&mut h_lo, &mut h_hi, u64::from(uv_bits[2]) | (u64::from(uv_bits[3]) << 32));
            mix2(&mut h_lo, &mut h_hi, u64::from(ox) | (u64::from(oy) << 16) | (u64::from(inst.pos_size[2].round() as u32) << 32) | (u64::from(inst.pos_size[3].round() as u32) << 48));
            mix2(&mut h_lo, &mut h_hi, u64::from(inst.tint_rgba) | (u64::from(inst.alpha_bits) << 32));
            mix2(&mut h_lo, &mut h_hi, cm_hash);
        }

        let first_idx = sprite_entries[0].0;
        let first_inst = &instances[first_idx as usize];
        let key = DisplacedSpriteKey {
            kind: 1,
            src_layer: first_inst.atlas_layer & !ATLAS_LAYER_FORCE_NEAREST,
            src_gen: instance_gens[first_idx as usize],
            src_uv_bits: [
                first_inst.uv_rect[0].to_bits(),
                first_inst.uv_rect[1].to_bits(),
                first_inst.uv_rect[2].to_bits(),
                first_inst.uv_rect[3].to_bits(),
            ],
            src_size_q4: [(canvas_w as i32) * 16, (canvas_h as i32) * 16],
            pivot_rel_q4: if has_filters {
                [(pivot_rel[0] * 16.0).round() as i32, (pivot_rel[1] * 16.0).round() as i32]
            } else {
                [0, 0]
            },
            extra_hash_lo: h_lo,
            extra_hash_hi: h_hi,
            filters_hash_lo,
            filters_hash_hi,
            filter_count,
        };

        let entry = if let Some(existing) = displaced_cache.get_mut(&key) {
            if mega_atlas.layer_generation(existing.region.layer) == existing.atlas_gen {
                existing.last_used_frame = frame_id;
                mega_atlas.touch_layer(existing.region.layer, frame_id);
                *existing
            } else {
                displaced_cache.remove(&key);
                // Re-bake below.
                let mut loaded_masks = Vec::new();
                if !load_filter_masks(&mut loaded_masks, cpu_filter_masks) {
                    return false;
                }
                let mut cell_bufs: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(sprite_entries.len());
                for &(idx, _) in &sprite_entries {
                    let Some((_, src)) = displace_srcs.iter().find(|(si, _)| *si == idx) else {
                        return false;
                    };
                    let Some((cw, ch, rgba)) = extract_sprite_cell_straight_rgba(assets, src) else {
                        return false;
                    };
                    let inst = &instances[idx as usize];
                    if cw != inst.pos_size[2].round() as u32 || ch != inst.pos_size[3].round() as u32 {
                        return false;
                    }
                    cell_bufs.push((cw, ch, rgba));
                }
                let mut comp_sprites: Vec<CpuCompositeSprite<'_>> = Vec::with_capacity(sprite_entries.len());
                for (i, &(idx, blend_bucket)) in sprite_entries.iter().enumerate() {
                    let inst = &instances[idx as usize];
                    let Some(cm_slice) = slice_inst_color_matrices(inst, cms) else {
                        return false;
                    };
                    comp_sprites.push(CpuCompositeSprite {
                        straight_rgba: &cell_bufs[i].2,
                        width: cell_bufs[i].0,
                        height: cell_bufs[i].1,
                        offset_x: rel_offsets[i][0],
                        offset_y: rel_offsets[i][1],
                        blend_bucket,
                        tint_rgba: inst.tint_rgba,
                        color_matrices: cm_slice,
                        alpha: f32::from_bits(inst.alpha_bits),
                    });
                }
                let Some(premul) = cpu_composite_small_group_premul(canvas_w, canvas_h, &comp_sprites) else {
                    return false;
                };
                let stages = build_filter_stages(filters, &loaded_masks);
                let Some((out_w, out_h, pad, out_rgba)) =
                    cpu_eval_static_icon_filter_chain_premul(&premul, canvas_w, canvas_h, pivot_rel, &stages)
                else {
                    return false;
                };
                let (kh_lo, kh_hi) = key.content_hash128();
                let atlas_key = format!("{EPHEMERAL_DISPLACED_PREFIX}{kh_lo:016x}{kh_hi:016x}");
                let region = mega_atlas.ensure_uploaded(
                    device, queue, atlas_tex_bgl, nearest_sampler, linear_sampler,
                    &atlas_key, out_w, out_h, &out_rgba, frame_id,
                );
                let atlas_gen = mega_atlas.layer_generation(region.layer);
                let baked = CachedDisplacedSprite {
                    region,
                    atlas_gen,
                    src_layers_mask,
                    out_size: [out_w as f32, out_h as f32],
                    pad: pad as f32,
                    last_used_frame: frame_id,
                };
                evict_displaced_cache_lru(displaced_cache, mega_atlas, frame_id);
                displaced_cache.insert(key, baked);
                baked
            }
        } else {
            let mut loaded_masks = Vec::new();
            if !load_filter_masks(&mut loaded_masks, cpu_filter_masks) {
                return false;
            }
            let mut cell_bufs: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(sprite_entries.len());
            for &(idx, _) in &sprite_entries {
                let Some((_, src)) = displace_srcs.iter().find(|(si, _)| *si == idx) else {
                    return false;
                };
                let Some((cw, ch, rgba)) = extract_sprite_cell_straight_rgba(assets, src) else {
                    return false;
                };
                let inst = &instances[idx as usize];
                if cw != inst.pos_size[2].round() as u32 || ch != inst.pos_size[3].round() as u32 {
                    return false;
                }
                cell_bufs.push((cw, ch, rgba));
            }
            let mut comp_sprites: Vec<CpuCompositeSprite<'_>> = Vec::with_capacity(sprite_entries.len());
            for (i, &(idx, blend_bucket)) in sprite_entries.iter().enumerate() {
                let inst = &instances[idx as usize];
                let Some(cm_slice) = slice_inst_color_matrices(inst, cms) else {
                    return false;
                };
                comp_sprites.push(CpuCompositeSprite {
                    straight_rgba: &cell_bufs[i].2,
                    width: cell_bufs[i].0,
                    height: cell_bufs[i].1,
                    offset_x: rel_offsets[i][0],
                    offset_y: rel_offsets[i][1],
                    blend_bucket,
                    tint_rgba: inst.tint_rgba,
                    color_matrices: cm_slice,
                    alpha: f32::from_bits(inst.alpha_bits),
                });
            }
            let Some(premul) = cpu_composite_small_group_premul(canvas_w, canvas_h, &comp_sprites) else {
                return false;
            };
            let stages = build_filter_stages(filters, &loaded_masks);
            let Some((out_w, out_h, pad, out_rgba)) =
                cpu_eval_static_icon_filter_chain_premul(&premul, canvas_w, canvas_h, pivot_rel, &stages)
            else {
                return false;
            };
            let (kh_lo, kh_hi) = key.content_hash128();
            let atlas_key = format!("{EPHEMERAL_DISPLACED_PREFIX}{kh_lo:016x}{kh_hi:016x}");
            let region = mega_atlas.ensure_uploaded(
                device, queue, atlas_tex_bgl, nearest_sampler, linear_sampler,
                &atlas_key, out_w, out_h, &out_rgba, frame_id,
            );
            let atlas_gen = mega_atlas.layer_generation(region.layer);
            let baked = CachedDisplacedSprite {
                region,
                atlas_gen,
                src_layers_mask,
                out_size: [out_w as f32, out_h as f32],
                pad: pad as f32,
                last_used_frame: frame_id,
            };
            evict_displaced_cache_lru(displaced_cache, mega_atlas, frame_id);
            displaced_cache.insert(key, baked);
            baked
        };

        // Collapse all `sprite_entries` into 1 single `SpriteInstanceCompact` at `first_idx`,
        // truncating the contiguous tail so adjacent parent sprites merge into 1 instanced draw call!
        let is_contiguous_tail = sprite_entries
            .iter()
            .enumerate()
            .all(|(k, &(idx, _))| idx == first_idx + k as u32)
            && (first_idx as usize) + sprite_entries.len() == instances.len();
        let force_nearest_inst_bit = instances[first_idx as usize].atlas_layer & ATLAS_LAYER_FORCE_NEAREST;
        {
            let dst = &mut instances[first_idx as usize];
            dst.pos_size = [
                min_x - entry.pad,
                min_y - entry.pad,
                entry.out_size[0],
                entry.out_size[1],
            ];
            dst.uv_rect = [
                entry.region.u0,
                entry.region.v0,
                entry.region.u1,
                entry.region.v1,
            ];
            dst.atlas_layer = entry.region.layer | force_nearest_inst_bit;
            dst.tint_rgba = 0xFFFF_FFFF;
            dst.cm_index = 0;
            dst.alpha_bits = group.alpha.clamp(0.0, 1.0).to_bits();
        }
        instance_gens[first_idx as usize] = entry.atlas_gen;
        if is_contiguous_tail {
            instances.truncate(first_idx as usize + 1);
            instance_gens.truncate(first_idx as usize + 1);
        }
        if entry.region.layer < 64 {
            *layers_mask |= 1u64 << entry.region.layer;
        }
        let out_bucket = blend_mode_pipeline_index(group.blend)
            | if any_force_nearest {
                BLEND_BUCKET_FORCE_NEAREST
            } else {
                0
            };
        group.items.clear();
        group.items.push(PlaneDrawItem::Sprites {
            blend_bucket: out_bucket,
            range: first_idx..(first_idx + 1),
        });
        group.filters = None;
        return true;
    }

    // Route A: Per-sprite static-icon `displace` / `layer` filter bake.
    if !has_filters {
        return false;
    }
    let single_sprite = sprite_entries.len() == 1;
    if single_sprite {
        if max_child_blend > 1 || group.blend > 5 {
            return false;
        }
    } else if max_child_blend != 0 || group.blend > 1 {
        return false;
    }

    // Resolve or bake every sprite atomically BEFORE mutating any instance.
    let mut planned: Vec<(u32, CachedDisplacedSprite, bool)> =
        Vec::with_capacity(sprite_entries.len());
    let mut loaded_masks: Vec<Arc<CpuFilterMask>> = Vec::new();

    for &(idx, _) in &sprite_entries {
        let inst = &instances[idx as usize];
        if (inst.affine_abcd[0] - 1.0).abs() > 1e-5
            || inst.affine_abcd[1].abs() > 1e-5
            || inst.affine_abcd[2].abs() > 1e-5
            || (inst.affine_abcd[3] - 1.0).abs() > 1e-5
        {
            return false;
        }
        if inst.clip_rect[2] > inst.clip_rect[0] && inst.clip_rect[3] > inst.clip_rect[1] {
            return false;
        }
        let sw_f = inst.pos_size[2];
        let sh_f = inst.pos_size[3];
        if !sw_f.is_finite()
            || !sh_f.is_finite()
            || sw_f < 1.0
            || sh_f < 1.0
            || sw_f > 128.0
            || sh_f > 128.0
            || (sw_f - sw_f.round()).abs() > 1e-3
            || (sh_f - sh_f.round()).abs() > 1e-3
        {
            return false;
        }
        let sp_alpha = f32::from_bits(inst.alpha_bits);
        let has_sprite_color =
            inst.tint_rgba != 0xFFFF_FFFF || inst.cm_index != 0 || (sp_alpha - 1.0).abs() > 1e-4;
        // For pure `displace` chains, commuting tint/CM stays on `SpriteInstanceCompact` so
        // differently colored variants share 1 atlas entry! For chains containing `layer`, tint/CM
        // cannot commute across `layer` so we bake sprite color into the canvas before `layer`.
        let bake_color_into_canvas = has_layer_filter && has_sprite_color;
        if !bake_color_into_canvas && !inst_cm_commutes_with_displace(inst, cms) {
            return false;
        }
        let raw_layer = inst.atlas_layer & !ATLAS_LAYER_FORCE_NEAREST;
        let src_gen = instance_gens[idx as usize];
        let src_uv_bits = [
            inst.uv_rect[0].to_bits(),
            inst.uv_rect[1].to_bits(),
            inst.uv_rect[2].to_bits(),
            inst.uv_rect[3].to_bits(),
        ];
        if raw_layer == fallback_region.layer && src_uv_bits == fb_uv_bits {
            return false;
        }
        let pivot_rel = [pivot[0] - inst.pos_size[0], pivot[1] - inst.pos_size[1]];
        if !pivot_rel[0].is_finite() || !pivot_rel[1].is_finite() {
            return false;
        }
        let (extra_hash_lo, extra_hash_hi) = if bake_color_into_canvas {
            (
                u64::from(inst.tint_rgba) | (u64::from(inst.alpha_bits) << 32),
                hash_inst_color_matrices(inst, cms),
            )
        } else {
            (0, 0)
        };
        let key = DisplacedSpriteKey {
            kind: 0,
            src_layer: raw_layer,
            src_gen,
            src_uv_bits,
            src_size_q4: [(sw_f * 16.0).round() as i32, (sh_f * 16.0).round() as i32],
            pivot_rel_q4: [
                (pivot_rel[0] * 16.0).round() as i32,
                (pivot_rel[1] * 16.0).round() as i32,
            ],
            extra_hash_lo,
            extra_hash_hi,
            filters_hash_lo,
            filters_hash_hi,
            filter_count,
        };

        if let Some(entry) = displaced_cache.get_mut(&key) {
            if mega_atlas.layer_generation(entry.region.layer) == entry.atlas_gen {
                entry.last_used_frame = frame_id;
                mega_atlas.touch_layer(entry.region.layer, frame_id);
                planned.push((idx, *entry, bake_color_into_canvas));
                continue;
            }
            displaced_cache.remove(&key);
        }

        let Some((_, src)) = displace_srcs.iter().find(|(si, _)| *si == idx) else {
            return false;
        };
        if !load_filter_masks(&mut loaded_masks, cpu_filter_masks) {
            return false;
        }
        let Some((cell_w, cell_h, src_rgba)) = extract_sprite_cell_straight_rgba(assets, src)
        else {
            return false;
        };
        if cell_w != sw_f.round() as u32 || cell_h != sh_f.round() as u32 {
            return false;
        }
        let premul = if bake_color_into_canvas {
            let Some(cm_slice) = slice_inst_color_matrices(inst, cms) else {
                return false;
            };
            let Some(p) = cpu_composite_small_group_premul(
                cell_w,
                cell_h,
                &[CpuCompositeSprite {
                    straight_rgba: &src_rgba,
                    width: cell_w,
                    height: cell_h,
                    offset_x: 0,
                    offset_y: 0,
                    blend_bucket: 0,
                    tint_rgba: inst.tint_rgba,
                    color_matrices: cm_slice,
                    alpha: sp_alpha,
                }],
            ) else {
                return false;
            };
            p
        } else {
            let mut p = Vec::with_capacity((cell_w as usize) * (cell_h as usize));
            for px in src_rgba.chunks_exact(4) {
                let a = f32::from(px[3]) * (1.0 / 255.0);
                p.push([
                    f32::from(px[0]) * (1.0 / 255.0) * a,
                    f32::from(px[1]) * (1.0 / 255.0) * a,
                    f32::from(px[2]) * (1.0 / 255.0) * a,
                    a,
                ]);
            }
            p
        };
        let stages = build_filter_stages(filters, &loaded_masks);
        let Some((out_w, out_h, pad, out_rgba)) =
            cpu_eval_static_icon_filter_chain_premul(&premul, cell_w, cell_h, pivot_rel, &stages)
        else {
            return false;
        };
        let (kh_lo, kh_hi) = key.content_hash128();
        let atlas_key = format!("{EPHEMERAL_DISPLACED_PREFIX}{kh_lo:016x}{kh_hi:016x}");
        let region = mega_atlas.ensure_uploaded(
            device,
            queue,
            atlas_tex_bgl,
            nearest_sampler,
            linear_sampler,
            &atlas_key,
            out_w,
            out_h,
            &out_rgba,
            frame_id,
        );
        let atlas_gen = mega_atlas.layer_generation(region.layer);
        let entry = CachedDisplacedSprite {
            region,
            atlas_gen,
            src_layers_mask: if raw_layer < 64 { 1u64 << raw_layer } else { 0 },
            out_size: [out_w as f32, out_h as f32],
            pad: pad as f32,
            last_used_frame: frame_id,
        };
        evict_displaced_cache_lru(displaced_cache, mega_atlas, frame_id);
        displaced_cache.insert(key, entry);
        planned.push((idx, entry, bake_color_into_canvas));
    }

    // Commit all baked sprite replacements atomically and drop the group wrapper!
    for (idx, entry, baked_color) in planned {
        let inst = &mut instances[idx as usize];
        let force_nearest_bit = inst.atlas_layer & ATLAS_LAYER_FORCE_NEAREST;
        inst.pos_size = [
            inst.pos_size[0] - entry.pad,
            inst.pos_size[1] - entry.pad,
            entry.out_size[0],
            entry.out_size[1],
        ];
        inst.uv_rect = [
            entry.region.u0,
            entry.region.v0,
            entry.region.u1,
            entry.region.v1,
        ];
        inst.atlas_layer = entry.region.layer | force_nearest_bit;
        if baked_color {
            inst.tint_rgba = 0xFFFF_FFFF;
            inst.cm_index = 0;
            inst.alpha_bits = 1.0f32.to_bits();
        }
        instance_gens[idx as usize] = entry.atlas_gen;
        if entry.region.layer < 64 {
            *layers_mask |= 1u64 << entry.region.layer;
        }
    }
    if single_sprite {
        if let Some(PlaneDrawItem::Sprites { blend_bucket, .. }) = group.items.first_mut() {
            let force_nearest = *blend_bucket & BLEND_BUCKET_FORCE_NEAREST;
            *blend_bucket = blend_mode_pipeline_index(group.blend) | force_nearest;
        }
    }
    group.filters = None;
    true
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
                for f in g.filters_slice() {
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
                for f in g.filters_slice() {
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

/// Compact 16-byte handle to 1+ BYOND 4×5 color matrices (`Option<ColorRun>` = 16 bytes
/// instead of 96 bytes inline, cutting `StaticOpEntry` and `PreparedStaticOp` cache footprints!).
#[derive(Clone, Debug)]
struct ColorRun(Arc<[ColorMatrixGpu]>);

impl ColorRun {
    #[inline]
    fn one(cm: ColorMatrixGpu) -> Self {
        Self(Arc::from([cm]))
    }

    #[inline]
    #[cfg(test)]
    fn many(ms: Arc<[ColorMatrixGpu]>) -> Self {
        Self(ms)
    }

    #[inline]
    fn single(&self) -> Option<&ColorMatrixGpu> {
        (self.0.len() == 1).then(|| &self.0[0])
    }

    fn parse(colors: &[WireColor]) -> Option<Self> {
        let mut iter = colors
            .iter()
            .filter_map(parse_color)
            .map(|m| ColorMatrixGpu::from_byond_matrix(&m));
        let first = iter.next()?;
        Some(if let Some(second) = iter.next() {
            Self([first, second].into_iter().chain(iter).collect())
        } else {
            Self::one(first)
        })
    }

    #[inline]
    fn as_slice(&self) -> &[ColorMatrixGpu] {
        &self.0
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
                        std::mem::size_of::<ColorFilterPairUniformRaw>() as u64,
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
        BgTexKey::FilterIcon(_)
        | BgTexKey::FilterHalf(_)
        | BgTexKey::Fog
        | BgTexKey::FogPolar
        | BgTexKey::FogVis => {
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
            return if group.filters_slice().is_empty() {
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

    for f in group.filters_slice() {
        let Some(kind) = f.filter_type.as_deref() else {
            continue;
        };
        match kind {
            "color" | "alpha" => {}
            "outline" => {
                if f.size.is_some_and(|s| !s.is_finite() || s <= 0.0) {
                    continue;
                }
                let pad = f.size.unwrap_or(1.0).round().clamp(1.0, 16.0);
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
                let blur = drop_shadow_kernel(f.size.unwrap_or(1.0), 1.0).radius as f32;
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
                let blur = compute_gaussian_kernel(f.size.unwrap_or(1.0) * 0.5).radius as f32;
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
        // Fallback for non-tg or single-Z maps: iterate live planes in deterministic ascending
        // order so multi-Z scenes never pick a random deck's lighting plane via HashSet iteration.
        let mut live_sorted: Vec<i32> = mp.live.iter().copied().collect();
        live_sorted.sort_unstable();
        for &pid in &live_sorted {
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
        if lighting_pid.is_none() {
            for &pid in &live_sorted {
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
    }

    // Prefer the exact emissive plane referenced by the lighting plane's filters (tg's
    // `RENDER_PLANE_EMISSIVE`), falling back deterministically to the lowest live `*emissive*` target.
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
                emissive_pid = Some(emissive_pid.map_or(pid, |best| best.min(pid)));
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
    let mut best: Option<i32> = None;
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
            best = Some(best.map_or(pid, |cur| cur.min(pid)));
        }
    }
    best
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

enum DmiTimelineAccess<'a> {
    ReadOnly(&'a DmiTimelineTracker),
    Mutable(&'a mut DmiTimelineTracker),
}

impl DmiTimelineAccess<'_> {
    #[inline]
    fn reborrow(&mut self) -> DmiTimelineAccess<'_> {
        match self {
            DmiTimelineAccess::ReadOnly(t) => DmiTimelineAccess::ReadOnly(t),
            DmiTimelineAccess::Mutable(t) => DmiTimelineAccess::Mutable(t),
        }
    }

    #[inline]
    fn elapsed_ds(&mut self, atom_id: u64, icon: &str, state: &str, now_ds: f64) -> Option<f64> {
        match self {
            DmiTimelineAccess::ReadOnly(t) => t.peek_elapsed_ds(atom_id, icon, state, now_ds),
            DmiTimelineAccess::Mutable(t) => Some(t.elapsed_ds(atom_id, icon, state, now_ds)),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn hash_dynamic_app_tree(
    h: &mut u64,
    app: &App,
    root_pose: Option<crate::protocol::PoseOverride>,
    atom_id: u64,
    is_root: bool,
    is_world: bool,
    anim: &AnimationState,
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    mut dmi_timelines: Option<DmiTimelineAccess<'_>>,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
    world_time: f64,
) -> Option<()> {
    let base_x = if is_root {
        match root_pose {
            Some(p) => p.pixel_x,
            None => app.x,
        }
    } else {
        app.x
    }
    .unwrap_or(0.0);
    let base_y = if is_root {
        match root_pose {
            Some(p) => p.pixel_y,
            None => app.y,
        }
    } else {
        app.y
    }
    .unwrap_or(0.0);
    let sampled = sample_app_at_with_base(app, world_time, base_x, base_y).or_else(|| {
        if is_root {
            anim.standalone_tracks(atom_id).and_then(|tracks| {
                sample_core_tracks_for_app_with_base(tracks, None, app, world_time, base_x, base_y)
            })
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
                    let timelines = dmi_timelines.as_mut()?;
                    let elapsed = timelines.elapsed_ds(atom_id, eff_icon, eff_state, time_ds)?;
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
                None,
                atom_id,
                false,
                is_world,
                anim,
                icon_to_sheet,
                resolved_sheets,
                dmi_timelines.as_mut().map(DmiTimelineAccess::reborrow),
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
                None,
                atom_id,
                false,
                is_world,
                anim,
                icon_to_sheet,
                resolved_sheets,
                dmi_timelines.as_mut().map(DmiTimelineAccess::reborrow),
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
    mut dmi_timelines: Option<DmiTimelineAccess<'_>>,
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
            entry.atom.pose,
            entry.atom.id,
            true,
            entry.abs.is_none(),
            anim,
            icon_to_sheet,
            resolved_sheets,
            dmi_timelines.as_mut().map(DmiTimelineAccess::reborrow),
            camera,
            now_ms,
            time_ds,
            world_time,
        )?;
    }
    Some(h)
}

#[allow(clippy::too_many_arguments)]
fn next_dynamic_app_dmi_change_ds(
    app: &App,
    inherited_icon: Option<&str>,
    atom_id: u64,
    is_world: bool,
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    dmi_timelines: &DmiTimelineTracker,
    camera: &CameraFollow,
    now_ms: f64,
    time_ds: f64,
    depth: u8,
) -> Option<f64> {
    let mut earliest: Option<f64> = None;
    let mut record = |d: f64| {
        earliest = Some(match earliest {
            Some(cur) => cur.min(d),
            None => d,
        });
    };
    let eff_icon = app.i.as_deref().or(inherited_icon);
    if let Some(icon_path) = eff_icon.filter(|p| !p.is_empty()) {
        if let Some(&sheet_idx) = icon_to_sheet.get(icon_path) {
            let entry = &resolved_sheets[sheet_idx];
            let state_name = app.s.as_deref().unwrap_or("");
            let moving = entry.has_movement_states && is_world && camera.is_atom_moving(atom_id, now_ms);
            if let Some(st) = lookup_state(&entry.meta, state_name, moving) {
                if st.frames > 1 {
                    let elapsed = if st.loop_count > 0 {
                        match dmi_timelines.peek_elapsed_ds(atom_id, icon_path, state_name, time_ds) {
                            Some(e) => Some(e),
                            None => return Some(0.0),
                        }
                    } else {
                        None
                    };
                    if let Some(d) = dmi_state_next_change_ds(st, time_ds, elapsed) {
                        if d <= 0.0 {
                            return Some(0.0);
                        }
                        record(d);
                    }
                }
            }
        }
    }
    if depth >= 8 {
        return earliest;
    }
    if let Some(underlays) = app.u.as_deref() {
        for child in underlays {
            if let Some(d) = next_dynamic_app_dmi_change_ds(
                child,
                eff_icon,
                atom_id,
                is_world,
                icon_to_sheet,
                resolved_sheets,
                dmi_timelines,
                camera,
                now_ms,
                time_ds,
                depth + 1,
            ) {
                if d <= 0.0 {
                    return Some(0.0);
                }
                record(d);
            }
        }
    }
    if let Some(overlays) = app.o.as_deref() {
        for child in overlays {
            if let Some(d) = next_dynamic_app_dmi_change_ds(
                child,
                eff_icon,
                atom_id,
                is_world,
                icon_to_sheet,
                resolved_sheets,
                dmi_timelines,
                camera,
                now_ms,
                time_ds,
                depth + 1,
            ) {
                if d <= 0.0 {
                    return Some(0.0);
                }
                record(d);
            }
        }
    }
    earliest
}

/// Side-effect-free DMI frame hash matching [`hash_prepared_dmi_frames`] bit-for-bit.
/// Uses [`DmiTimelineTracker::peek_elapsed_ds`] for finite-loop (`loop > 0`) DMI sprites,
/// returning `None` only before a finite-loop sprite's start time has been recorded so
/// stationary rooms with completed finite-loop sprites still hit `can_skip_present()`.
#[allow(clippy::too_many_arguments)]
fn try_hash_prepared_dmi_frames_readonly(
    prepared_dmi_anim_indices: &[usize],
    prepared_static_ops: &[PreparedStaticOp],
    icon_to_sheet: &HashMap<String, usize>,
    resolved_sheets: &[ResolvedSheet],
    dmi_timelines: &DmiTimelineTracker,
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
        let elapsed = if *has_finite_loop {
            Some(dmi_timelines.peek_elapsed_ds(*id, icon, state, time_ds)?)
        } else {
            None
        };
        let moving = *has_movement_state && abs.is_none() && camera.is_atom_moving(*id, now_ms);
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
    use crate::scene::{flatten_atom_with_side_map_glide, parse_screen_positions};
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
            pose: None,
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
                    pose: None,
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
                    pose: None,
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
            filters: Some(Arc::from([AppearanceFilter {
                filter_type: Some("alpha".into()),
                render_source: Some("*mask".into()),
                ..Default::default()
            }])),
            target: Some("*old_space_parallax".into()),
            origin_xy: [0.0, 0.0],
            items: vec![PlaneDrawItem::Group(Box::new(PlaneGroupItem {
                alpha: 0.5,
                blend: 0,
                composed_cm: None,
                transform: None,
                pivot: [16.0, 16.0],
                filters: None,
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
            pose: None,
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
                filters: Some(Arc::from([AppearanceFilter {
                    filter_type: Some("alpha".into()),
                    render_source: Some("*used_mask".into()),
                    ..Default::default()
                }])),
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
            composed_cm: Some(ColorRun::one(blood_cm)),
            transform: None,
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: None,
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
            filters: None,
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..2,
            }],
        };
        assert!(!try_inline_trivial_group(&mut ghost_group, &mut instances, &mut cms));

        // The group must stay separate, but can rotate its sprites before
        // clipping. One clipped child must prevent rotating the entire batch.
        let turn = [0.0, -1.0, 0.0, 1.0, 0.0, 0.0];
        ghost_group.transform = Some(turn);
        instances[1].clip_rect = [32.0, 0.0, 48.0, 32.0];
        assert!(!try_inline_trivial_group(&mut ghost_group, &mut instances, &mut cms));
        assert_eq!(ghost_group.transform, Some(turn));
        assert_eq!(instances[0].affine_abcd, [1.0, 0.0, 0.0, 1.0]);
        instances[1].clip_rect = [0.0; 4];
        assert!(!try_inline_trivial_group(&mut ghost_group, &mut instances, &mut cms));
        assert_eq!(ghost_group.transform, None);
        assert_eq!(instances[1].pos_size, [0.0, 32.0, 32.0, 32.0]);
        assert_eq!(instances[1].alpha_bits, 1.0f32.to_bits());
        assert_eq!(ghost_group.alpha, 0.5);

        // 2b. 0-sprite group discards cleanly and 1-sprite group folds alpha/transform/blend/ColorRun::One!
        let mut empty_group = PlaneGroupItem {
            alpha: 1.0,
            blend: 2,
            composed_cm: None,
            transform: Some([0.0, -1.0, 4.0, 1.0, 0.0, 2.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: None,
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
            composed_cm: Some(ColorRun::one(blood_cm)),
            transform: Some([0.0, -1.0, 10.0, 1.0, 0.0, -4.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: None,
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
            filters: Some(Arc::from([shadow_filter])),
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
            filters: None,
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
            last_ram_touch_frame: 0,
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
            last_ram_touch_frame: 0,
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
            pose: None,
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
            last_ram_touch_frame: 0,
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
            self.prepared_active_icons.clear();
            self.unresolved_frame_icons.clear();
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
            pose: None,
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
            pose: None,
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
    fn selective_path_invalidation_preserves_cpu_evicted_wall_and_hud_in_mega_atlas() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 96, 96);
        let assets = AssetManager::with_disk_cache_dir(64, None, 0);
        let wall_red = [210u8, 40u8, 40u8, 255];
        let prop_green = [30u8, 210u8, 60u8, 255];
        let prop_blue = [40u8, 90u8, 230u8, 255];

        assets.insert_sheet(make_solid_sheet("icons/turf/wall.dmi", 32, 32, wall_red));
        assets.insert_sheet(make_solid_sheet("icons/obj/prop.dmi", 32, 32, prop_green));

        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.preset = GraphicsPreset::Ultra;
        settings.fog_of_war = false;
        settings.smooth_camera = false;
        let view = make_3x3_view(vec![
            make_tile_atom(1, 0, 1, "icons/turf/wall.dmi", None),
            make_tile_atom(2, 1, 1, "icons/obj/prop.dmi", None),
        ]);

        // Frame 1: both wall (tile 0,1) and prop (tile 1,1) upload into GPU Mega-Atlas.
        let (w, _, rgba1) =
            render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 0.0, 0.0);
        assert_tile_rect_rgba(&rgba1, w, 0, 32, 32, 32, wall_red, "Initial wall tile");
        assert_tile_rect_rgba(&rgba1, w, 32, 32, 32, 32, prop_green, "Initial prop tile");

        // Evict `icons/turf/wall.dmi` from CPU RAM `AssetManager` (simulating 128 MiB CPU LRU
        // eviction after minutes of gameplay) while it remains resident in GPU Mega-Atlas!
        for i in 0..16 {
            assets.insert_sheet(make_solid_sheet(
                &format!("icons/filler_{i}.dmi"),
                384,
                384,
                [10, 10, 10, 255],
            ));
        }
        assets.set_ram_budget_bytes(4 * 1024 * 1024);

        // Now invalidate ONLY `icons/obj/prop.dmi` and re-insert updated pixels for it.
        assets.invalidate_paths(&["icons/obj/prop.dmi".to_string()]);
        assets.insert_sheet(make_solid_sheet("icons/obj/prop.dmi", 32, 32, prop_blue));

        let evictions_before = comp.mega_atlas.evictions();
        let (w2, _, rgba2) =
            render_and_readback_rgba(&gpu, &mut comp, &view, 2, &mut cam, &assets, &settings, 16.0, 0.2);

        // The CPU-evicted wall MUST stay solid red (ZERO black flash / zero atlas wipe!),
        // while the invalidated prop updates cleanly to blue.
        assert_eq!(
            comp.mega_atlas.evictions(),
            evictions_before,
            "selective per-path invalidation must not wipe Mega-Atlas"
        );
        assert_tile_rect_rgba(
            &rgba2,
            w2,
            0,
            32,
            32,
            32,
            wall_red,
            "CPU-evicted wall must remain resident in GPU Mega-Atlas without black flicker",
        );
        assert_tile_rect_rgba(
            &rgba2,
            w2,
            32,
            32,
            32,
            32,
            prop_blue,
            "Selectively invalidated prop must re-upload fresh blue pixels",
        );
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
            pose: None,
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
                        filters: None,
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
        merge_side_map_units(&static_units, &dyn_units, &[], &mut merged);

        let mut expanded: Vec<String> = Vec::new();
        for unit in &merged {
            match unit.source {
                MergeUnitSource::Departing(_, _) => {}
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
            pose: None,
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
                pose: None,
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
    fn can_skip_present_succeeds_on_finished_finite_loop_dmi_and_readonly_hash() {
        // 1. Pure CPU unit test verifying read-only hashing works for a started/finished `loop = 1` DMI
        //    even on headless CI machines without a GPU adapter.
        let mut states = HashMap::new();
        states.insert(
            "door_open".to_string(),
            crate::scene::DmiState {
                name: "door_open".to_string(),
                dirs: 1,
                frames: 2,
                delays: vec![3.0, 3.0],
                loop_count: 1,
                rewind: false,
                movement: false,
                first_frame: 0,
            },
        );
        let meta = crate::scene::DmiMetadata {
            version: "4.0".to_string(),
            width: 32,
            height: 32,
            states,
            total_frames: 2,
        };
        let dummy_region = AtlasRegion {
            layer: 0,
            x: 0,
            y: 0,
            width: 64,
            height: 32,
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
        };
        let mut icon_to_sheet = HashMap::new();
        icon_to_sheet.insert("icons/obj/door.dmi".to_string(), 0);
        let resolved_sheets = vec![ResolvedSheet {
            serial: 1,
            width: 64,
            height: 32,
            meta: meta.clone(),
            region: dummy_region,
            region_gen: 1,
            sliced: false,
            has_movement_states: false,
            last_ram_touch_frame: 0,
        }];
        let prepared_ops = vec![PreparedStaticOp {
            plane: 0,
            sort_key: OpSortKey {
                plane: 0,
                layer: 2.0,
                stack_seq: 1,
                sub: 0.0,
                screen: false,
                side_y: None,
                side_row: None,
                seq: 1,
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
                id: 42,
                icon: Arc::from("icons/obj/door.dmi"),
                state: Arc::from("door_open"),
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
                static_uv: [0.0, 0.0, 0.5, 1.0],
                size: [32.0, 32.0],
                alpha_bits: 1.0f32.to_bits(),
                blend_bucket: 0,
                group: None,
                target: None,
                dmi_anim: None,
                has_movement_state: false,
                has_finite_loop: true,
                oversized_sheet: false,
            },
        }];
        let indices = [0usize];
        let mut cam = CameraFollow::new(false);
        let mut timelines = DmiTimelineTracker::new();

        // Before first frame initializes timeline: read-only returns None.
        assert_eq!(
            try_hash_prepared_dmi_frames_readonly(
                &indices,
                &prepared_ops,
                &icon_to_sheet,
                &resolved_sheets,
                &timelines,
                &cam,
                100.0,
                1.0,
            ),
            None
        );

        // First render records start at time_ds = 1.0 (frame 0).
        timelines.begin_frame();
        let h_start = hash_prepared_dmi_frames(
            &indices,
            &prepared_ops,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            100.0,
            1.0,
        );
        timelines.end_frame_prune();

        // Still frame 0 at time_ds = 2.5 -> read-only matches h_start!
        assert_eq!(
            try_hash_prepared_dmi_frames_readonly(
                &indices,
                &prepared_ops,
                &icon_to_sheet,
                &resolved_sheets,
                &timelines,
                &cam,
                250.0,
                2.5,
            ),
            Some(h_start)
        );
        // After finite loop completes (elapsed >= 6.0 -> permanently frame 1):
        let h_done = hash_prepared_dmi_frames(
            &indices,
            &prepared_ops,
            &icon_to_sheet,
            &resolved_sheets,
            &mut timelines,
            &cam,
            1000.0,
            10.0,
        );
        assert_ne!(h_done, h_start);
        assert_eq!(
            try_hash_prepared_dmi_frames_readonly(
                &indices,
                &prepared_ops,
                &icon_to_sheet,
                &resolved_sheets,
                &timelines,
                &cam,
                5000.0,
                50.0,
            ),
            Some(h_done),
            "finished loop=1 DMI must hash stably read-only so can_skip_present() succeeds"
        );

        // 2. End-to-end GPU compositor check when a headless GPU adapter is available.
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new(&gpu.device, &gpu.queue, 160, 160);
        let assets = AssetManager::new(16);
        let mut rgba = vec![0u8; 64 * 32 * 4];
        for y in 0..32usize {
            for x in 0..32usize {
                let off0 = (y * 64 + x) * 4;
                rgba[off0..off0 + 4].copy_from_slice(&[200, 50, 50, 255]);
                let off1 = (y * 64 + (x + 32)) * 4;
                rgba[off1..off1 + 4].copy_from_slice(&[50, 200, 50, 255]);
            }
        }
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "icons/obj/door.dmi".to_string(),
            width: 64,
            height: 32,
            rgba,
            meta,
        });
        let view = make_test_view(
            10,
            10,
            vec![AtomRow {
                id: 42,
                x: 10,
                y: 10,
                rank: 0,
                name: "door".into(),
                app: Arc::new(App {
                    i: Some("icons/obj/door.dmi".into()),
                    s: Some("door_open".into()),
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
                pose: None,
            }],
            Vec::new(),
        );
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;
        let extras = SceneExtras::default();
        let dpi = DpiScale::new(1.0);

        // Initial render at t=1.0 ds (frame 0).
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 100.0, 1.0);
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 250.0, 2.5, dpi),
            "started loop=1 DMI should skip redundant presents within frame 0"
        );
        // Frame 1 starts at elapsed=3.0 (time_ds=4.0): must wake!
        assert!(
            !comp.can_skip_present(&cam, &assets, &settings, &extras, 450.0, 4.5, dpi),
            "loop=1 DMI must wake when advancing to frame 1"
        );
        // Render final frame at time_ds=10.0 (elapsed=9.0 >= total 6.0 -> completed!).
        let _ = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 1000.0, 10.0);
        assert!(
            comp.can_skip_present(&cam, &assets, &settings, &extras, 5000.0, 50.0, dpi),
            "finished loop=1 DMI must allow can_skip_present() on stationary rooms"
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
                pose: None,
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

        // 13 simultaneously live planes (-46..-34): each has an atom and (for non-mob aux planes)
        // a plane-level color matrix so single-consumer plane inlining keeps all 13 materialized
        // simultaneously, exercising Low-tier slot pressure (`scratch_base >= 13`) + `depth_cap >= 2`.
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
                    c: (pid != MOB_PLANE).then(|| WireColor::Hex("#fefefe".into())),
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
                    pose: None,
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
                pose: None,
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
        // - Depth-1 `KEEP_TOGETHER` group (`f = 32`, `a = 240.0`, no-op `blur(0)` to keep GPU depth 1)
        // - Child overlay opens GPU depth-2 filtered group (`blur(0)` + `displace(size=16.0)`) so
        //   this test strictly exercises Low-tier 25-plane DAG GPU `depth_cap >= 2` slot reservation.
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
                filters: Some(vec![AppearanceFilter {
                    filter_type: Some("blur".into()),
                    size: Some(0.0),
                    ..Default::default()
                }]),
                o: Some(vec![App {
                    i: Some("icons/mob/body.dmi".into()),
                    l: Some(-10.0),
                    f: Some(32),
                    filters: Some(vec![
                        AppearanceFilter {
                            filter_type: Some("blur".into()),
                            size: Some(0.0),
                            ..Default::default()
                        },
                        AppearanceFilter {
                            filter_type: Some("displace".into()),
                            icon: Some("icons/mob/cut_displace.dmi".into()),
                            size: Some(16.0),
                            ..Default::default()
                        },
                    ]),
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

        // Large scissored dilated or soft (`size >= 4.0`) targets route to half-res;
        // small sprite groups stay crisp full-res.
        assert!(should_use_half_res_drop_shadow(
            Some([0, 0, 800, 600]),
            1920,
            1080,
            1.0,
            8
        ));
        assert!(should_use_half_res_drop_shadow(
            Some([0, 0, 640, 512]),
            1920,
            1080,
            4.0,
            0
        ));
        assert!(!should_use_half_res_drop_shadow(
            Some([0, 0, 640, 512]),
            1920,
            1080,
            3.0,
            0
        ));
        assert!(!should_use_half_res_drop_shadow(
            Some([100, 100, 64, 64]),
            1920,
            1080,
            2.0,
            4
        ));

        // Full-plane blur (`scissor.is_none() && size >= 2.0`) routes to half-res.
        assert!(should_use_half_res_blur(None, 2.0));
        assert!(should_use_half_res_blur(None, 6.0));
        assert!(!should_use_half_res_blur(None, 1.5));
        assert!(!should_use_half_res_blur(Some([0, 0, 800, 600]), 4.0));
    }

    #[test]
    fn additive_parallax_tiles_cover_view_before_and_after_rotation() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            eprintln!("No headless GPU, skipping parallax readback");
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 608, 480);
        let assets = AssetManager::new(8);
        assets.insert_sheet(make_solid_sheet("stars.dmi", 480, 480, [40, 80, 180, 255]));
        let mut cam = CameraFollow::new(false);
        let mut tiles = Vec::new();
        for x in -2..=2 {
            for y in -2..=2 {
                if (x, y) != (0, 0) {
                    tiles.push(App {
                        i: Some("stars.dmi".into()),
                        w: Some((480 * x) as f32),
                        z: Some((480 * y) as f32),
                        l: Some(-1.0),
                        p: Some(-32767),
                        ..Default::default()
                    });
                }
            }
        }
        let k = std::f32::consts::FRAC_1_SQRT_2;
        for (frame, tr) in [
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0, -1.0, 0.0, -480.0],
            [k, k, 119.0, -k, k, -290.0],
            [-1.0, 0.0, -480.0, 0.0, -1.0, -480.0],
            [k, -k, -137.0, k, k, 85.0],
            [1.0, 0.0, -239.0, 0.0, 1.0, 239.0],
        ].into_iter().enumerate() {
            let layer = App {
                i: Some("stars.dmi".into()),
                p: Some(-20),
                l: Some(1.0),
                f: Some(570), // KEEP_TOGETHER with UI and reset flags
                b: Some(2),
                tr: Some(tr),
                o: Some(tiles.clone()),
                ..Default::default()
            };
            let home = crate::protocol::ScreenObjRow {
                id: 501,
                screen_loc: "CENTER-7,CENTER-7".into(),
                name: "".into(),
                app: Arc::new(App {
                    p: Some(-20),
                    f: Some(794),
                    b: Some(2),
                    o: Some(vec![layer]),
                    ..Default::default()
                }),
            };
            let mut view = make_test_view(10, 10, vec![], vec![
                test_master(App { p: Some(-20), ..Default::default() }), home,
            ]);
            view.rx = 9;
            let (w, h, pixels) = render_and_readback_rgba(
                &gpu, &mut comp, &view, frame as u64 + 1, &mut cam, &assets,
                &RenderSettings::default(), frame as f64 * 50.0, frame as f64 * 0.5,
            );
            assert_eq!((w, h), (608, 480));
            let gaps = pixels.chunks_exact(4).filter(|p| p[2] < 140 || p[0] > 100).count();
            assert_eq!(gaps, 0, "uncovered pixels in frame {frame}, transform {tr:?}");
        }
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
            composed_cm: Some(ColorRun::many(vec![tint_red, tint_blue].into())),
            transform: Some([1.0, 0.0, 5.0, 0.0, 1.0, -3.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: None,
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
            composed_cm: Some(ColorRun::one(tint_red)),
            transform: Some([0.0, -1.0, 4.0, 1.0, 0.0, -2.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: None,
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
    fn fold_filtered_group_pre_passes_folds_single_and_preserves_multi_sprite_alpha() {
        let shadow = Arc::<[AppearanceFilter]>::from([AppearanceFilter {
            filter_type: Some("drop_shadow".into()),
            size: Some(3.0),
            x: Some(2.0),
            y: Some(-2.0),
            ..Default::default()
        }]);
        let tint_red = ColorMatrixGpu::from_byond_matrix(&[
            1.0, 0.0, 0.0, 0.0,
            0.0, 0.4, 0.0, 0.0,
            0.0, 0.0, 0.2, 0.0,
            0.0, 0.0, 0.0, 1.0,
            0.0, 0.0, 0.0, 0.0,
        ]);

        // 1. Single-sprite filtered bullet with color + alpha + rotate/translate folds ALL 3
        //    directly into SpriteInstanceCompact, clearing composed_cm/transform/alpha and
        //    shifting pivot by (tr[2], tr[5])!
        let mut s_instances = vec![SpriteInstanceCompact {
            pos_size: [32.0, 0.0, 32.0, 32.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            affine_abcd: [1.0, 0.0, 0.0, 1.0],
            clip_rect: [0.0; 4],
            tint_rgba: 0xFFFF_FFFF,
            atlas_layer: 0,
            cm_index: 0,
            alpha_bits: 0.8f32.to_bits(),
        }];
        let mut s_cms = Vec::new();
        let mut bullet = PlaneGroupItem {
            alpha: 0.5,
            blend: 0,
            composed_cm: Some(ColorRun::one(tint_red)),
            transform: Some([0.0, -1.0, 10.0, 1.0, 0.0, -4.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Some(Arc::clone(&shadow)),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 1, // BLEND_ADD inside fresh transparent target normalizes to 0!
                range: 0..1,
            }],
        };
        assert!(fold_filtered_group_pre_passes(&mut bullet, &mut s_instances, &mut s_cms));
        assert!(bullet.composed_cm.is_none());
        assert!(bullet.transform.is_none());
        assert_eq!(bullet.alpha, 1.0);
        assert_eq!(bullet.pivot, [26.0, 12.0]);
        assert_eq!(s_cms.len(), 1);
        assert_eq!(s_instances[0].cm_index, 1);
        assert!((f32::from_bits(s_instances[0].alpha_bits) - 0.4).abs() < 1e-5);
        assert!((s_instances[0].pos_size[0] - 10.0).abs() < 1e-4);
        assert!((s_instances[0].pos_size[1] - 28.0).abs() < 1e-4);
        assert_eq!(s_instances[0].affine_abcd, [0.0, -1.0, 1.0, 0.0]);
        assert!(matches!(bullet.items[0], PlaneDrawItem::Sprites { blend_bucket: 0, .. }));

        // 2. Multi-sprite filtered KEEP_TOGETHER mob folds pure linear RGB tint + transform,
        //    but keeps group alpha < 1.0 on the group to prevent double-blending overlapping parts!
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
        let mut m_cms = Vec::new();
        let mut mob = PlaneGroupItem {
            alpha: 0.5,
            blend: 0,
            composed_cm: Some(ColorRun::one(tint_red)),
            transform: Some([0.0, -1.0, 0.0, 1.0, 0.0, 0.0]),
            pivot: [16.0, 16.0],
            origin_xy: [0.0, 0.0],
            filters: Some(shadow),
            target: None,
            items: vec![PlaneDrawItem::Sprites {
                blend_bucket: 0,
                range: 0..2,
            }],
        };
        assert!(fold_filtered_group_pre_passes(&mut mob, &mut m_instances, &mut m_cms));
        assert!(mob.composed_cm.is_none());
        assert!(mob.transform.is_none());
        assert_eq!(mob.alpha, 0.5, "multi-sprite group alpha must stay on group");
        assert_eq!(m_instances[0].alpha_bits, 1.0f32.to_bits());
        assert_eq!(m_instances[1].alpha_bits, 1.0f32.to_bits());
        assert_eq!(m_instances[0].cm_index, 1);
        assert_eq!(m_instances[1].cm_index, 1);
        assert_eq!(m_instances[0].affine_abcd, [0.0, -1.0, 1.0, 0.0]);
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
                filters: None,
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
                    pose: None,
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
                    pose: None,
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
            pose: None,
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
        // Analytic 1D polar FoW eliminates the 64-step DDA loop completely and keeps a single
        // syntactic `eval_polar_vis` call site so `fs_fog_vis_mask` compiles in milliseconds.
        let count_calls = |ident: &str| -> usize {
            let def_pat = format!("fn {ident}(");
            let call_pat = format!("{ident}(");
            let total = SHADERS_WGSL.matches(&call_pat).count();
            let defs = SHADERS_WGSL.matches(&def_pat).count();
            assert_eq!(defs, 1, "expected exactly 1 definition of `{ident}`");
            total.saturating_sub(defs)
        };
        assert_eq!(
            count_calls("eval_polar_vis"),
            1,
            "eval_polar_vis must have exactly 1 syntactic call site in shaders.wgsl"
        );
        assert!(
            !SHADERS_WGSL.contains("fn trace_fog_ray("),
            "legacy 64-step DDA trace_fog_ray must be replaced by analytic polar FoW"
        );
        assert!(
            !SHADERS_WGSL.contains("fn fog_integrate_span("),
            "legacy aperture quadrature must be replaced by analytic polar FoW"
        );
    }

    #[test]
    fn fog_analytic_polar_oblique_window_and_diagonal_corner_no_streaks() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let cols = 15usize;
        let rows = 15usize;
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, (cols * 32) as u32, (rows * 32) as u32);
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet("fow_tile.dmi", 32, 32, [210, 210, 210, 255]));

        let mut opaque_nibbles = vec![0u8; (cols * rows).div_ceil(4)];
        let mut turf_nibbles = vec![0u8; (cols * rows).div_ceil(4)];
        let set_bit = |nibbles: &mut [u8], tx: usize, ty: usize| {
            let idx = ty * cols + tx;
            nibbles[idx >> 2] |= 1u8 << (idx & 3);
        };
        // 1) Oblique 1-tile window slit at (5, 8) between solid wall (5, 9..=11) and closed airlock (5, 7),
        //    plus a wall (4, 7) directly behind the closed airlock (5, 7) from eye (7.5, 7.5).
        for wy in 9..=11 {
            set_bit(&mut opaque_nibbles, 5, wy);
            set_bit(&mut turf_nibbles, 5, wy);
        }
        set_bit(&mut opaque_nibbles, 5, 7); // closed airlock (movable-opaque)
        set_bit(&mut opaque_nibbles, 4, 7); // solid wall directly behind closed airlock
        set_bit(&mut turf_nibbles, 4, 7);
        set_bit(&mut opaque_nibbles, 5, 6); // second closed airlock with open floor (4, 6) behind it
        // 2) Diagonal 0px wall corner: walls at (8, 8) and (9, 7) meeting at vertex (9, 8) NE of eye (7, 7).
        set_bit(&mut opaque_nibbles, 8, 8);
        set_bit(&mut turf_nibbles, 8, 8);
        set_bit(&mut opaque_nibbles, 9, 7);
        set_bit(&mut turf_nibbles, 9, 7);

        let mut atoms = Vec::new();
        let mut next_id = 1u64;
        for ty in 0..rows as i32 {
            for tx in 0..cols as i32 {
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
            cx: 7,
            cy: 7,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(0.0),
            tl: 0.5,
            pipeline: false,
            atoms,
            screen: vec![],
        };
        let mut cam = CameraFollow::new(false);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = true;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;

        let (w, h, rgba) = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            0.0,
            0.0,
        );
        let sample_world = |wx: f32, wy: f32| -> [u8; 4] {
            let u = wx / cols as f32;
            let v = 1.0 - wy / rows as f32;
            let px = ((u * w as f32) as u32).min(w - 1);
            let py = ((v * h as f32) as u32).min(h - 1);
            let o = ((py * w + px) * 4) as usize;
            [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
        };

        // Oblique 1-tile window cone must have zero black streak/dots all the way across the room!
        for step in 1..=20 {
            let t = step as f32 / 20.0;
            let wx = 4.5 - 3.5 * t;
            let wy = 8.9 + 1.6 * t;
            let px = sample_world(wx, wy);
            assert!(
                px[0] > 140,
                "oblique window cone at ({wx:.2}, {wy:.2}) must stay brightly lit without dark streaks; got {px:?}"
            );
        }
        // Closed airlock (5, 7) must stay visible, while solid wall (4, 7) directly behind it must be dark.
        let airlock_px = sample_world(5.5, 7.5);
        let wall_behind_airlock_px = sample_world(4.5, 7.5);
        assert!(
            airlock_px[0] > 140,
            "closed airlock facing eye must stay lit; got {airlock_px:?}"
        );
        assert!(
            wall_behind_airlock_px[0] < 35,
            "wall directly behind closed airlock must stay occluded; got {wall_behind_airlock_px:?}"
        );
        // Open floor immediately behind closed airlock (5, 6) must be dark with zero ~8px shadow gap.
        let airlock2_px = sample_world(5.5, 6.5);
        let floor_right_behind_airlock_px = sample_world(4.92, 6.5);
        assert!(
            airlock2_px[0] > 140,
            "second closed airlock (5, 6) facing eye must stay lit; got {airlock2_px:?}"
        );
        assert!(
            floor_right_behind_airlock_px[0] < 20,
            "open floor 0.08 tiles (~2.5px) behind closed airlock must have zero light gap; got {floor_right_behind_airlock_px:?}"
        );
        // Diagonal 0px corner (8, 8) + (9, 7) must completely seal (9, 8), (10, 9), (11, 10) with zero leak.
        for (wx, wy) in [(9.5, 8.5), (10.5, 9.5), (11.5, 10.5)] {
            let px = sample_world(wx, wy);
            assert!(
                px[0] < 35,
                "diagonal 0px wall corner must seal ({wx}, {wy}) without light leak; got {px:?}"
            );
        }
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
            bg_comp.plane_color_blend_pipelines[0].is_some()
                && bg_comp.color_filter_pipeline.is_some(),
            "background init must prewarm fused plane-color src-over and color-filter pipelines"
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
            pose: None,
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
        // 4 consecutive color filters fuse into 2 `ColorFilterPairUniformRaw` slots per sprite
        // (600 * 2 = 1,200 > INITIAL_PLANE_COLOR_SLOTS = 1,024), verifying both 2-stage fusion
        // and mid-frame `plane_color_buf` growth + split-submit pixel parity.
        let heavy_filters = vec![
            tint_a.clone(),
            tint_b.clone(),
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
                pose: None,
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
            pose: None,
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
            pose: None,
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
            pose: None,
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
            pose: None,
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
            pose: None,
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
            pose: None,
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
            pose: None,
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

        // 2. Zero-draw empty groups with a generative filter (`layer`) gated by an unresolved
        //    alpha mask open `dmrun_ss13_empty_group_clear` render passes without emitting draw
        //    calls; pass-based counting MUST track and chunk them so Metal cannot deadlock.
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
                    filters: Some(vec![
                        AppearanceFilter {
                            filter_type: Some("alpha".into()),
                            render_source: Some("*unresolved_mask".into()),
                            ..Default::default()
                        },
                        AppearanceFilter {
                            filter_type: Some("layer".into()),
                            icon: Some("unstreamed_missing.dmi".into()),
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
                pose: None,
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
        // 4 consecutive color filters fuse into 2 `ColorFilterPairUniformRaw` slots per sprite
        // (600 * 2 = 1,200 > INITIAL_PLANE_COLOR_SLOTS = 1,024), exercising mid-frame
        // `plane_color_buf` growth while testing both 2-stage fusion and buffer reallocation.
        let heavy_filters = vec![
            identity_color_filter.clone(),
            identity_color_filter.clone(),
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
                pose: None,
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
            pose: None,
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
            pose: None,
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
            pose: None,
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
                    .try_reuse_atom(atom, key, &mut seq, &mut ops, &mut mt, &mut pa)
                    .is_none()
                {
                    cache.flatten_and_cache_atom(atom, key, false, 1.0, &mut seq, &mut ops, &mut mt, &mut pa);
                }
            }
            for scr in screens {
                let key = StaticScreenCacheKey::from_screen(scr, 15, 15, false, 0, 32, 32);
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
        let op_atom10 = ops1.iter().find(|o| o.id == 10).unwrap();
        cache.store_bake(op_atom2.cache_slot, op_atom2.cache_op_idx, synthetic_bake.clone());
        cache.store_bake(op_atom9.cache_slot, op_atom9.cache_op_idx, synthetic_bake.clone());
        cache.store_bake(op_atom10.cache_slot, op_atom10.cache_op_idx, synthetic_bake);

        // Frame 2 (1-tile step + pose movement):
        // - atom 1 departs; atoms 2..=8 stay identical (7 hits)
        // - atom 9 changes `app` pointer -> miss
        // - atom 10 moves position `(10, 5) -> (10, 6)` + PoseOverride `(px=+4, py=-3)` -> HIT with translation!
        // - atom 11 enters -> miss
        // - scr 101 stays identical -> hit; scr 102 changes `app` -> miss
        atoms1.remove(0);
        atoms1.iter_mut().find(|a| a.id == 9).unwrap().app = Arc::clone(&alt_app);
        {
            let a10 = atoms1.iter_mut().find(|a| a.id == 10).unwrap();
            a10.y = 6;
            a10.pose = Some(crate::protocol::PoseOverride {
                dir: a10.effective_dir(),
                pixel_x: Some(4.0),
                pixel_y: Some(-3.0),
                step: Some([4.0, -3.0]),
            });
        }
        atoms1.push(make_atom(11, 11, 5, &floor_app));
        let scr2 = vec![
            scr1[0].clone(),
            make_scr(102, "2,1", &alt_app),
        ];

        let ops2 = run_rebuild(&mut cache, &atoms1, &scr2);
        assert_eq!(cache.atom_hits, 8, "7 unchanged + 1 moved atom must hit StaticAtomCache");
        assert_eq!(cache.atom_misses, 10 + 2, "only changed app and new atom must miss");
        assert_eq!(cache.screen_hits, 1, "unchanged HUD object must hit StaticAtomCache");
        assert_eq!(cache.screen_misses, 2 + 1, "changed HUD object must miss");

        // Unchanged atom #2 retained its pre-baked sprite cell across the view rebuild.
        let reused_op2 = ops2.iter().find(|o| o.id == 2).unwrap();
        assert!(reused_op2.cached_bake.is_some());
        assert_eq!(reused_op2.cached_bake.as_ref().unwrap().sheet_serial, 77);
        assert_eq!(reused_op2.state.as_ref(), "plating");

        // Changed-app atom #9 invalidated and rebuilt cleanly; moved atom #10 HIT & translated!
        let rebuilt_op9 = ops2.iter().find(|o| o.id == 9).unwrap();
        assert!(rebuilt_op9.cached_bake.is_none());
        assert_eq!(rebuilt_op9.state.as_ref(), "tile_alt");
        let moved_op10 = ops2.iter().find(|o| o.id == 10).unwrap();
        assert!(moved_op10.cached_bake.is_some(), "moved atom must retain cached_bake on hit");
        assert_eq!((moved_op10.tx, moved_op10.ty, moved_op10.px, moved_op10.py), (10, 6, 4.0, -3.0));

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
                    pose: None,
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
            pose: None,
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
        assert_eq!(
            comp.static_atom_cache.atom_hits, 8,
            "7 unchanged tiles + 1 translated moving tile must hit atom cache"
        );
        assert_eq!(
            comp.static_atom_cache.atom_misses,
            9 + 2,
            "only mutated and newly added tiles must miss"
        );
        assert_eq!(
            comp.static_atom_cache.bake_hits, 8,
            "all 8 cached tiles (including translated tile #9) must skip sheet/state baking via O(1) CachedBakedSprite"
        );
    }

    #[test]
    fn p0_1_filtered_group_fold_and_batch_matches_unbatched_pixels_and_collapses_passes() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let assets = AssetManager::new(16);
        assets.insert_sheet(make_solid_sheet(
            "icons/bullet.dmi",
            16,
            16,
            [255, 255, 255, 255],
        ));
        let shadow = AppearanceFilter {
            filter_type: Some("drop_shadow".into()),
            size: Some(2.0),
            x: Some(2.0),
            y: Some(-2.0),
            color: Some(crate::protocol::WireColor::Hex("#ff2200".into())),
            ..Default::default()
        };
        let make_bullet = |id: u64, tx: i32, ty: i32, blend: u8, rt: Option<String>| AtomRow {
            id,
            x: tx,
            y: ty,
            rank: 1,
            name: format!("bullet_{id}").into(),
            app: Arc::new(App {
                i: Some("icons/bullet.dmi".into()),
                p: Some(0),
                l: Some(4.0),
                c: Some(crate::protocol::WireColor::Hex("#ff8833".into())),
                a: Some(217.0),
                b: Some(blend),
                tr: Some([0.0, -1.0, 2.0, 1.0, 0.0, -1.0]), // 90 deg rotation + shift
                filters: Some(vec![shadow.clone()]),
                rt,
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

        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        settings.smooth_camera = false;

        // 1) Pixel-exact equivalence: 8 scattered bullets (color + alpha + transform + drop_shadow)
        //    rendered via P0.1 Part A + Part B vs legacy unbatched multi-pass path (`rt: Some(...)`).
        let mut opt_atoms = Vec::new();
        let mut ref_atoms = Vec::new();
        for i in 0..8u64 {
            let tx = 4 + (i as i32 % 4) * 3;
            let ty = 6 + (i as i32 / 4) * 4;
            opt_atoms.push(make_bullet(100 + i, tx, ty, 0, None));
            ref_atoms.push(make_bullet(100 + i, tx, ty, 0, Some(format!("ref_{i}"))));
        }
        let view_opt = make_test_view(8, 8, opt_atoms, Vec::new());
        let view_ref = make_test_view(8, 8, ref_atoms, Vec::new());

        let mut comp_opt = WgpuCompositor::new_for_gpu(&gpu, 512, 320);
        let mut cam_opt = CameraFollow::new(false);
        let px_opt = render_and_readback_rgba(
            &gpu,
            &mut comp_opt,
            &view_opt,
            1,
            &mut cam_opt,
            &assets,
            &settings,
            0.0,
            0.0,
        );
        let passes_opt = comp_opt.unsubmitted_passes + comp_opt.submitted_passes;

        let mut comp_ref = WgpuCompositor::new_for_gpu(&gpu, 512, 320);
        let mut cam_ref = CameraFollow::new(false);
        let px_ref = render_and_readback_rgba(
            &gpu,
            &mut comp_ref,
            &view_ref,
            1,
            &mut cam_ref,
            &assets,
            &settings,
            0.0,
            0.0,
        );
        let passes_ref = comp_ref.unsubmitted_passes + comp_ref.submitted_passes;

        let mut max_diff = 0u8;
        let mut lit_pixels = 0usize;
        for (a, b) in px_opt.2.chunks_exact(4).zip(px_ref.2.chunks_exact(4)) {
            if a[0] > 10 || a[1] > 10 || a[2] > 10 {
                lit_pixels += 1;
            }
            for c in 0..4 {
                max_diff = max_diff.max(a[c].abs_diff(b[c]));
            }
        }
        assert!(lit_pixels > 1500, "bullets & drop shadows must render visibly (lit={lit_pixels})");
        assert!(
            max_diff <= 1,
            "P0.1 folded+batched output must match unbatched multi-pass output pixel-for-pixel (max_diff={max_diff})"
        );
        assert!(
            passes_opt * 4 <= passes_ref,
            "8 filtered bullets should cut render passes by >= 4x (opt={passes_opt}, ref={passes_ref})"
        );

        // 2) Combat chaos stress: 40 scattered glowing bullets + 25 adjacent BLEND_ADD explosion tiles
        //    (65 filtered groups that previously needed ~390 render passes -> now <= 25 passes!).
        let mut chaos_atoms = Vec::new();
        let mut next_id = 1000u64;
        for gy in 0..5 {
            for gx in 0..8 {
                chaos_atoms.push(make_bullet(next_id, 2 + gx * 3, 2 + gy * 3, 0, None));
                next_id += 1;
            }
        }
        for ty in 0..5 {
            for tx in 0..5 {
                chaos_atoms.push(make_bullet(next_id, 10 + tx, 6 + ty, 2, None));
                next_id += 1;
            }
        }
        let view_chaos = make_test_view(12, 8, chaos_atoms, Vec::new());
        let mut comp_chaos = WgpuCompositor::new_for_gpu(&gpu, 1024, 640);
        let mut cam_chaos = CameraFollow::new(false);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp_chaos,
            &view_chaos,
            1,
            &mut cam_chaos,
            &assets,
            &settings,
            0.0,
            0.0,
        );
        let passes_chaos = comp_chaos.unsubmitted_passes + comp_chaos.submitted_passes;
        assert!(
            passes_chaos <= 25,
            "65 filtered combat bullets + explosion tiles must collapse to <= 25 render passes, got {passes_chaos}"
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
            pose: None,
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
            last_ram_touch_frame: 0,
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
                pose: None,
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
                pose: None,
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
            pose: None,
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
                .try_reuse_atom(&sechud_row, key, &mut seq, &mut ops, &mut mt, &mut pa)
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
            last_ram_touch_frame: 0,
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

    #[test]
    fn crowded_shuttle_height_displace_humans_bake_into_atlas_with_minimal_draw_calls() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let assets = AssetManager::new(16);
        // 32x32 human torso/clothing sheet with a colored lower band so displacement is visible.
        let mut clothing_rgba = vec![0u8; 32 * 32 * 4];
        for y in 16..28usize {
            for x in 10..22usize {
                let o = (y * 32 + x) * 4;
                clothing_rgba[o..o + 4].copy_from_slice(&[220, 80, 40, 255]);
            }
        }
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "uniform.dmi".into(),
            width: 32,
            height: 32,
            rgba: clothing_rgba,
            meta: crate::scene::dmi::DmiMetadata::default(),
        });
        // Static 32x32 height displacement mask (G=255 pulls pixels up by `size` px).
        let mask_rgba = [128u8, 255, 0, 255].repeat(32 * 32);
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "cut_legs.dmi".into(),
            width: 32,
            height: 32,
            rgba: mask_rgba.clone(),
            meta: crate::scene::dmi::DmiMetadata::default(),
        });
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "cut_torso.dmi".into(),
            width: 32,
            height: 32,
            rgba: mask_rgba,
            meta: crate::scene::dmi::DmiMetadata::default(),
        });

        let height_filters = vec![
            AppearanceFilter {
                filter_type: Some("displace".into()),
                icon: Some("cut_torso.dmi".into()),
                x: Some(0.0),
                y: Some(0.0),
                size: Some(1.0),
                flags: Some(0),
                ..Default::default()
            },
            AppearanceFilter {
                filter_type: Some("displace".into()),
                icon: Some("cut_legs.dmi".into()),
                x: Some(0.0),
                y: Some(0.0),
                size: Some(1.0),
                flags: Some(0),
                ..Default::default()
            },
        ];

        // 50 custom-height KEEP_TOGETHER humans × 10 displaced clothing/bodypart overlays = 500 displace groups!
        let mut atoms = Vec::with_capacity(51);
        for h in 0..50u64 {
            let mut overlays = Vec::with_capacity(10);
            for ov in 0..10u32 {
                overlays.push(App {
                    i: Some("uniform.dmi".into()),
                    p: Some(0),
                    l: Some(4.0 + ov as f32 * 0.01),
                    c: Some(WireColor::Hex(
                        format!("#{:02x}{:02x}cc", (h * 17) % 256, (ov * 23) % 256).into(),
                    )),
                    filters: Some(height_filters.clone()),
                    ..Default::default()
                });
            }
            atoms.push(AtomRow {
                id: 100 + h,
                x: (h % 3) as i32,
                y: ((h / 3) % 3) as i32,
                rank: 0,
                name: format!("human_{h}").into(),
                app: Arc::new(App {
                    i: Some("uniform.dmi".into()),
                    p: Some(0),
                    l: Some(4.0),
                    f: Some(32), // KEEP_TOGETHER
                    o: Some(overlays),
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
        let mut view = make_3x3_view(atoms);
        view.pipeline = true;
        // Include a plane master with alpha=255 so the multi-plane SS13 path is active.
        view.screen = vec![test_master(App {
            p: Some(0),
            ..Default::default()
        })];

        let mut camera = CameraFollow::new(false);
        camera.on_view(&view, 0.0);
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let settings = RenderSettings::default();
        let surface = create_offscreen_target(
            device,
            "test_shuttle_displace",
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

        // Without the Mega-Atlas CPU displace cache, 500 displaced groups would produce ~2,000+ draw calls!
        // With the cache, ALL 500 overlays + 50 KEEP_TOGETHER humans coalesce into <= 4 draw calls!
        assert!(
            comp.telemetry.draw_calls <= 4,
            "expected 500 height-displaced human overlays to coalesce into <= 4 draw calls, got {}",
            comp.telemetry.draw_calls
        );
        assert!(
            comp.telemetry.sprite_instances >= 500,
            "all 500+ human sprites must still be rendered, got {}",
            comp.telemetry.sprite_instances
        );
        assert_eq!(
            comp.displaced_sprite_cache.len(),
            1,
            "all 500 overlays sharing the same source cell + height filter chain must share 1 cached Mega-Atlas tile"
        );
        let px = readback_texture_rgba(device, queue, &surface.texture, 96, 96);
        assert!(
            px.chunks_exact(4).any(|p| p[0] > 40 || p[1] > 40 || p[2] > 40),
            "displaced human sprites must render visible non-black pixels"
        );
    }

    #[test]
    fn crowded_layer_filter_and_inset_blood_groups_bake_and_reuse_dag_across_views() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let (device, queue) = (&gpu.device, &gpu.queue);
        let assets = AssetManager::new(16);

        // 32x32 shirt sheet with an opaque white 12x12 center patch (10..22, 10..22) and
        // transparent perimeter so BLEND_INSET_OVERLAY masking & color non-commutation are verified!
        let mut shirt_rgba = vec![0u8; 32 * 32 * 4];
        for y in 10..22usize {
            for x in 10..22usize {
                let o = (y * 32 + x) * 4;
                shirt_rgba[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "shirt.dmi".into(),
            width: 32,
            height: 32,
            rgba: shirt_rgba,
            meta: crate::scene::dmi::DmiMetadata::default(),
        });
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "blood.dmi".into(),
            width: 32,
            height: 32,
            rgba: [220u8, 20, 20, 255].repeat(32 * 32),
            meta: crate::scene::dmi::DmiMetadata::default(),
        });
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "cut.dmi".into(),
            width: 32,
            height: 32,
            rgba: [128u8, 210, 0, 255].repeat(32 * 32),
            meta: crate::scene::dmi::DmiMetadata::default(),
        });

        let layer_filter = vec![AppearanceFilter {
            filter_type: Some("layer".into()),
            icon: Some("blood.dmi".into()),
            blend_mode: Some(5), // BLEND_INSET_OVERLAY
            x: Some(0.0),
            y: Some(0.0),
            flags: Some(0),
            ..Default::default()
        }];
        let displace_filter = vec![AppearanceFilter {
            filter_type: Some("displace".into()),
            icon: Some("cut.dmi".into()),
            x: Some(0.0),
            y: Some(0.0),
            size: Some(2.0),
            flags: Some(1), // overlay displaced over original
            ..Default::default()
        }];

        // 1. Visual accuracy check: dyed blue shirt (#0040ff) with red blood via:
        //    - atom 1 at (1, 1): static-icon `layer` filter (blend_mode = 5)
        //    - atom 2 at (2, 1): 2-sprite `KEEP_TOGETHER` + `BLEND_INSET_OVERLAY` child
        //    Both MUST render red blood inside the 12x12 shirt patch and transparent outside!
        let accuracy_atoms = vec![
            AtomRow {
                id: 1,
                x: 1,
                y: 1,
                rank: 2,
                name: "layered_shirt".into(),
                app: Arc::new(App {
                    i: Some("shirt.dmi".into()),
                    p: Some(0),
                    l: Some(4.0),
                    c: Some(WireColor::Hex("#0040ff".into())),
                    filters: Some(layer_filter.clone()),
                    ..Default::default()
                }),
                glide: None, loc: None, anchor_x: None, anchor_y: None, loc_mouse: None, loc_plane: None, pose: None,
            },
            AtomRow {
                id: 2,
                x: 2,
                y: 1,
                rank: 2,
                name: "inset_blood_shirt".into(),
                app: Arc::new(App {
                    p: Some(0),
                    l: Some(4.0),
                    f: Some(32), // KEEP_TOGETHER
                    o: Some(vec![
                        App {
                            i: Some("shirt.dmi".into()),
                            p: Some(0),
                            l: Some(4.05),
                            c: Some(WireColor::Hex("#0040ff".into())),
                            ..Default::default()
                        },
                        App {
                            i: Some("blood.dmi".into()),
                            p: Some(0),
                            l: Some(4.1),
                            b: Some(5), // BLEND_INSET_OVERLAY
                            ..Default::default()
                        },
                    ]),
                    ..Default::default()
                }),
                glide: None, loc: None, anchor_x: None, anchor_y: None, loc_mouse: None, loc_plane: None, pose: None,
            },
        ];
        let mut view = make_3x3_view(accuracy_atoms);
        view.pipeline = true;
        view.screen = vec![
            crate::protocol::ScreenObjRow {
                id: 501, screen_loc: "CENTER".into(), name: "m_game".into(),
                app: Arc::new(App { p: Some(0), f: Some(PLANE_MASTER), rt: Some("*game".into()), ..Default::default() }),
            },
            crate::protocol::ScreenObjRow {
                id: 9001, screen_loc: "1,1".into(), name: "rg".into(),
                app: Arc::new(App { p: Some(100), l: Some(1.0), rs: Some("*game".into()), ..Default::default() }),
            },
        ];
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(false);
        let (_, _, rgba) = render_and_readback_rgba(&gpu, &mut comp, &view, 1, &mut cam, &assets, &settings, 16.0, 1.0);
        assert!(
            comp.telemetry.draw_calls <= 6,
            "baked layer + inset blood shirts must collapse into minimal draw calls (got {})",
            comp.telemetry.draw_calls
        );
        let px = |x: usize, y_top: usize| -> [u8; 4] {
            let o = (y_top * 96 + x) * 4;
            [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
        };
        for (label, cx, edge_x) in [("layer_filter", 48usize, 34usize), ("inset_group", 80usize, 66usize)] {
            let center = px(cx, 48);
            let outside = px(edge_x, 34);
            assert!(
                center[0] > 180 && center[2] < 40 && center[3] > 240,
                "{label}: blood over dyed blue shirt must remain bright red (got {center:?})"
            );
            assert!(
                outside[0] < 10 && outside[1] < 10 && outside[2] < 10,
                "{label}: BLEND_INSET_OVERLAY blood must stay masked outside shirt alpha (got {outside:?})"
            );
        }

        // 2. Crowded 30-human shuttle across 4 view_rev ticks: verify draw calls <= 6 AND DAG cache reuse!
        let build_crowded = |tick: i32| {
            let mut atoms = Vec::new();
            for h in 0..30i32 {
                atoms.push(AtomRow {
                    id: 100 + h as u64,
                    x: (h + tick) % 3,
                    y: (h / 3) % 3,
                    rank: 2,
                    name: format!("Crew_{h}").into(),
                    app: Arc::new(App {
                        i: Some("shirt.dmi".into()),
                        p: Some(0),
                        l: Some(4.0 + h as f32 * 0.001),
                        f: Some(32), // KEEP_TOGETHER
                        o: Some(vec![
                            App { i: Some("shirt.dmi".into()), p: Some(0), l: Some(4.1), filters: Some(displace_filter.clone()), ..Default::default() },
                            App { i: Some("shirt.dmi".into()), p: Some(0), l: Some(4.2), filters: Some(layer_filter.clone()), ..Default::default() },
                            App {
                                i: Some("shirt.dmi".into()),
                                p: Some(0),
                                l: Some(4.3),
                                f: Some(32),
                                o: Some(vec![App { i: Some("blood.dmi".into()), p: Some(0), l: Some(4.35), b: Some(5), ..Default::default() }]),
                                ..Default::default()
                            },
                        ]),
                        ..Default::default()
                    }),
                    glide: None, loc: None, anchor_x: None, anchor_y: None, loc_mouse: None, loc_plane: None, pose: None,
                });
            }
            let mut v = make_3x3_view(atoms);
            v.pipeline = true;
            v.screen = view.screen.clone();
            v
        };
        let surface = create_offscreen_target(device, "test_crowded", 96, 96, gpu.supports_view_formats);
        let hits_before = comp.mp_scratch.dag_cache_hits;
        for rev in 2..=5u64 {
            let v = build_crowded(rev as i32);
            cam.on_view(&v, (rev as f64) * 50.0);
            comp.notify_view_revision(rev);
            let mut enc = device.create_command_encoder(&Default::default());
            comp.render_scene_with_extras(
                device, queue, &mut enc, Some(&v), &cam, &assets, &settings,
                DpiScale::new(1.0), (rev as f64) * 50.0, (rev as f64) * 50.0, None,
            );
            comp.present_to_surface_view(
                device, queue, &mut enc, &surface.view, TARGET_FORMAT, [96, 96], wgpu::Color::BLACK, &settings,
            );
            queue.submit(Some(enc.finish()));
            assert!(
                comp.telemetry.draw_calls <= 6,
                "30 crowded humans with displace+layer+inset blood must batch into <= 6 draw calls (got {})",
                comp.telemetry.draw_calls
            );
        }
        assert!(
            comp.mp_scratch.dag_cache_hits >= hits_before + 3,
            "steady-topology view_rev ticks must reuse compiled plane DAG (hits {} -> {})",
            hits_before,
            comp.mp_scratch.dag_cache_hits
        );
    }

    #[test]
    fn compositor_next_scene_change_at_covers_static_dmi_delay_and_continuous_motion() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let assets = AssetManager::new(16);
        // 1. Static single-frame floor sheet.
        let mut static_states = HashMap::new();
        static_states.insert(
            "floor".to_string(),
            crate::scene::DmiState {
                name: "floor".into(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "static_floor.dmi".into(),
            width: 32,
            height: 32,
            rgba: vec![255u8; 32 * 32 * 4],
            meta: crate::scene::DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: static_states,
                total_frames: 1,
            },
        });

        // 2. Animated 2-frame DMI with delays = [4.0, 8.0] ds (400 ms, 800 ms).
        let mut anim_states = HashMap::new();
        anim_states.insert(
            "blink".to_string(),
            crate::scene::DmiState {
                name: "blink".into(),
                dirs: 1,
                frames: 2,
                delays: vec![4.0, 8.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        assets.insert_sheet(crate::scene::DecodedSpriteSheet {
            path: "anim_blink.dmi".into(),
            width: 64,
            height: 32,
            rgba: vec![255u8; 64 * 32 * 4],
            meta: crate::scene::DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: anim_states,
                total_frames: 2,
            },
        });

        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let mut settings = RenderSettings::default();
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let extras = SceneExtras::default();
        let mut cam = CameraFollow::new(true);

        // Render purely static room -> next_scene_change_at MUST be None!
        let static_view = make_3x3_view(vec![AtomRow {
            id: 1,
            x: 1,
            y: 1,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("static_floor.dmi".into()),
                s: Some("floor".into()),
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
            pose: None,
        }]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &static_view,
            1,
            &mut cam,
            &assets,
            &settings,
            100.0,
            1.0,
        );
        let t0 = Instant::now();
        assert_eq!(
            comp.next_scene_change_at(
                Some(&static_view),
                &cam,
                &assets,
                &extras,
                t0,
                100.0,
                1.0,
                false,
            ),
            None,
            "purely static compositor scene must return None"
        );

        // Render scene with discrete animated DMI (`delay = 4.0, 8.0` ds) at `time_ds = 1.5`:
        // frame 0 has `2.5 ds` = `250 ms` remaining.
        let mut anim_view = static_view.clone();
        anim_view.atoms.push(AtomRow {
            id: 2,
            x: 1,
            y: 1,
            rank: 1,
            name: "blinker".into(),
            app: Arc::new(App {
                i: Some("anim_blink.dmi".into()),
                s: Some("blink".into()),
                p: Some(0),
                l: Some(3.0),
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
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &anim_view,
            2,
            &mut cam,
            &assets,
            &settings,
            150.0,
            1.5,
        );
        let flip_at = comp
            .next_scene_change_at(
                Some(&anim_view),
                &cam,
                &assets,
                &extras,
                t0,
                150.0,
                1.5,
                false,
            )
            .expect("animated DMI must return exact future flip Instant");
        let rem = flip_at.saturating_duration_since(t0);
        assert!(
            rem >= Duration::from_millis(250) && rem <= Duration::from_millis(252),
            "expected ~250ms until DMI flip, got {rem:?}"
        );

        // Prediction reconciliation or active glide -> immediate `Some(t0)`.
        assert_eq!(
            comp.next_scene_change_at(
                Some(&anim_view),
                &cam,
                &assets,
                &extras,
                t0,
                150.0,
                1.5,
                true,
            ),
            Some(t0)
        );

        // Static scene with permanent 404 asset failure -> stays `None` (0% CPU).
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &static_view,
            3,
            &mut cam,
            &assets,
            &settings,
            200.0,
            2.0,
        );
        assets.mark_permanently_failed_at("icons/404_missing.dmi", t0);
        assert_eq!(
            comp.next_scene_change_at(
                Some(&static_view),
                &cam,
                &assets,
                &extras,
                t0,
                200.0,
                2.0,
                false,
            ),
            None,
            "permanent 404 failure must not schedule retry wakeups"
        );

        // Static scene with transient asset failure -> returns exact future `retry_after` (~1s)!
        assets.mark_failed_at("icons/transient_503.dmi", t0);
        let retry_wake = comp
            .next_scene_change_at(
                Some(&static_view),
                &cam,
                &assets,
                &extras,
                t0,
                200.0,
                2.0,
                false,
            )
            .expect("transient asset failure must schedule exact retry wakeup");
        let retry_rem = retry_wake.saturating_duration_since(t0);
        assert!(
            retry_rem >= Duration::from_millis(900) && retry_rem <= Duration::from_millis(1100),
            "expected ~1s transient retry wakeup, got {retry_rem:?}"
        );
    }

    #[test]
    fn phase_e_eviction_with_no_stale_static_ops_purges_evicted_icon_and_baked_caches() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        // Tiny 2-layer atlas (layer 0 = pinned fallback, layer 1 = single 256x256 durable page)
        // so each 200x200 sheet occupies an entire page and a 3rd sheet MUST evict layer 1!
        comp.replace_mega_atlas_for_test(&gpu.device, &gpu.queue, 256, 2);

        let assets = AssetManager::with_disk_cache_dir(32, None, 0);
        // Layer 0 (pinned) holds `pinned_fill.dmi` (200x200); layer 1 (unpinned) holds
        // `offscreen.dmi` (200x200); uploading `new_room.dmi` (200x200) then MUST evict layer 1!
        assets.insert_sheet(make_solid_sheet("pinned_fill.dmi", 200, 200, [0, 0, 255, 255]));
        assets.insert_sheet(make_solid_sheet("offscreen.dmi", 200, 200, [255, 0, 0, 255]));
        assets.insert_sheet(make_solid_sheet("new_room.dmi", 200, 200, [0, 255, 0, 255]));
        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);

        // Frame 1: render Room A (`pinned_fill.dmi` fills layer 0; `offscreen.dmi` occupies layer 1 gen 1).
        let view_a = make_3x3_view(vec![
            AtomRow {
                id: 1,
                x: 0,
                y: 0,
                rank: 0,
                name: "pinned_fill".into(),
                app: Arc::new(App {
                    i: Some("pinned_fill.dmi".into()),
                    s: Some(String::new()),
                    p: Some(0),
                    l: Some(1.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            },
            AtomRow {
                id: 2,
                x: 1,
                y: 1,
                rank: 1,
                name: "room_a".into(),
                app: Arc::new(App {
                    i: Some("offscreen.dmi".into()),
                    s: Some(String::new()),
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
                pose: None,
            },
        ]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view_a,
            1,
            &mut cam,
            &assets,
            &settings,
            10.0,
            0.1,
        );
        assert!(comp.icon_to_sheet.contains_key("offscreen.dmi"));
        let offscreen_layer = comp.resolved_sheets[comp.icon_to_sheet["offscreen.dmi"]]
            .region
            .layer;
        assert_eq!(
            offscreen_layer, 1,
            "offscreen.dmi must land on evictable layer 1"
        );
        let evictions_before = comp.mega_atlas.evictions();
        assert!(!comp.baked_cell_cache.is_empty());

        // Frame 2: switch to Room B (`new_room.dmi` evicts layer 1 during Pass 1/Phase B and
        // lands on reused layer 1 at gen 2, so Phase E sees `evictions_after != before` with
        // `any_stale == false`).
        let view_b = make_3x3_view(vec![AtomRow {
            id: 3,
            x: 1,
            y: 1,
            rank: 0,
            name: "room_b".into(),
            app: Arc::new(App {
                i: Some("new_room.dmi".into()),
                s: Some(String::new()),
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
            pose: None,
        }]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view_b,
            2,
            &mut cam,
            &assets,
            &settings,
            26.0,
            0.26,
        );

        assert!(
            comp.mega_atlas.evictions() > evictions_before,
            "uploading new_room.dmi must trigger a real layer-1 eviction"
        );

        assert!(
            !comp.icon_to_sheet.contains_key("offscreen.dmi"),
            "Phase E must purge evicted off-screen sheets from icon_to_sheet even when any_stale == false"
        );
        assert!(
            comp.icon_to_sheet.contains_key("new_room.dmi"),
            "newly uploaded live sheet on the reused layer must remain in icon_to_sheet"
        );
        assert!(
            comp.baked_cell_cache.values().all(|b| {
                b.is_empty
                    || b.oversized_sheet
                    || comp.mega_atlas.layer_generation(b.atlas_layer) == b.atlas_gen
            }),
            "baked_cell_cache must retain zero entries pointing at evicted layer generations"
        );
        assert_eq!(
            comp.prepared_static_ops
                .iter()
                .filter(|op| matches!(op.kind, PreparedStaticKind::Sprite { .. }))
                .count(),
            1,
            "new_room.dmi must remain a live baked Sprite (not converted to PendingSprite)"
        );
        assert!(!comp.prepared_static_dirty);
        assert_eq!(comp.last_atlas_evictions, comp.mega_atlas.evictions());
    }

    #[test]
    fn multi_op_shared_stale_sheet_evicted_from_ram_marks_all_ops_pending_and_recovers() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        comp.replace_mega_atlas_for_test(&gpu.device, &gpu.queue, 256, 2);

        let assets = AssetManager::with_disk_cache_dir(32, None, 0);
        assets.insert_sheet(make_solid_sheet("pinned_fill.dmi", 200, 200, [10, 10, 10, 255]));
        let shared = make_solid_sheet("shared_floor.dmi", 200, 200, [40, 180, 220, 255]);
        assets.insert_sheet(shared.clone());
        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);

        let mk_tile = |id: u64, x: i32, y: i32| AtomRow {
            id,
            x,
            y,
            rank: 0,
            name: format!("tile_{id}").into(),
            app: Arc::new(App {
                i: Some("shared_floor.dmi".into()),
                s: Some(String::new()),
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
            pose: None,
        };

        // Frame 1: `pinned_fill.dmi` occupies pinned layer 0; `shared_floor.dmi` occupies layer 1 (gen 1).
        let view1 = make_3x3_view(vec![
            AtomRow {
                id: 1,
                x: 0,
                y: 0,
                rank: 0,
                name: "pinned".into(),
                app: Arc::new(App {
                    i: Some("pinned_fill.dmi".into()),
                    s: Some(String::new()),
                    p: Some(0),
                    l: Some(1.0),
                    ..Default::default()
                }),
                glide: None,
                loc: None,
                anchor_x: None,
                anchor_y: None,
                loc_mouse: None,
                loc_plane: None,
                pose: None,
            },
            mk_tile(2, 1, 0),
        ]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view1,
            1,
            &mut cam,
            &assets,
            &settings,
            10.0,
            0.1,
        );
        let sidx = comp.icon_to_sheet["shared_floor.dmi"];
        let old_layer = comp.resolved_sheets[sidx].region.layer;
        let old_gen = comp.resolved_sheets[sidx].region_gen;
        assert_eq!(old_layer, 1, "shared_floor.dmi must land on evictable layer 1");

        // Evict layer 1 in `mega_atlas` (bumping its generation) while leaving `icon_to_sheet`
        // holding the stale `sidx` (exact state produced if an eviction was missed), AND clear
        // `shared_floor.dmi` from `assets` CPU RAM so `resolve_sheet_index` returns `None`!
        let _ = comp.mega_atlas.ensure_uploaded(
            &gpu.device,
            &gpu.queue,
            &comp.atlas_tex_bgl,
            &comp.nearest_sampler,
            &comp.linear_sampler,
            "evictor.dmi",
            200,
            200,
            &vec![255u8; 200 * 200 * 4],
            comp.frame_id + 1,
        );
        let _ = comp.mega_atlas.take_evicted_layers();
        comp.last_atlas_evictions = comp.mega_atlas.evictions();
        assert_ne!(comp.mega_atlas.layer_generation(old_layer), old_gen);

        assets.clear();
        comp.last_assets_invalidation_gen = assets.invalidation_generation();
        // Clear Frame 1's baked_cell_cache so we directly prove Frame 2 does NOT bake dead
        // gen-1 atlas coordinates for ops 2..3 into baked_cell_cache!
        comp.baked_cell_cache.clear();

        // Frame 2: 3 fresh static tiles ALL share the stale `shared_floor.dmi` entry!
        let view2 = make_3x3_view(vec![mk_tile(10, 0, 0), mk_tile(11, 1, 0), mk_tile(12, 2, 0)]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view2,
            2,
            &mut cam,
            &assets,
            &settings,
            26.0,
            0.26,
        );

        assert_eq!(
            comp.prepared_static_ops.len(),
            3,
            "all 3 sharing ops must emit PendingSprite slots"
        );
        assert!(
            comp.prepared_static_ops
                .iter()
                .all(|op| matches!(op.kind, PreparedStaticKind::PendingSprite { .. })),
            "ALL 3 ops sharing a stale evicted sheet must become PendingSprite (none may bake dead atlas coords)"
        );
        assert_eq!(comp.unresolved_static_indices, vec![0, 1, 2]);
        assert!(
            comp.baked_cell_cache.values().all(|b| {
                b.is_empty
                    || b.oversized_sheet
                    || comp.mega_atlas.layer_generation(b.atlas_layer) == b.atlas_gen
            }),
            "no stale atlas coords may be persisted into baked_cell_cache"
        );

        // Once the sheet finishes reloading into `assets`, `has_incomplete_work` flips true and
        // the next frame incrementally resolves ALL 3 ops into live Sprites!
        assets.insert_sheet(shared);
        assert!(comp.has_incomplete_work(&assets));
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view2,
            2,
            &mut cam,
            &assets,
            &settings,
            42.0,
            0.42,
        );
        assert!(comp.unresolved_static_indices.is_empty());
        assert_eq!(
            comp.prepared_static_ops
                .iter()
                .filter(|op| matches!(op.kind, PreparedStaticKind::Sprite { .. }))
                .count(),
            3
        );
    }

    #[test]
    fn release_transient_caches_invalidates_mega_atlas_and_syncs_evictions() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::with_disk_cache_dir(16, None, 0);
        assets.insert_sheet(make_solid_sheet("floor.dmi", 32, 32, [100, 120, 140, 255]));
        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);
        let view = make_3x3_view(vec![AtomRow {
            id: 1,
            x: 1,
            y: 1,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("floor.dmi".into()),
                s: Some(String::new()),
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
            pose: None,
        }]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            10.0,
            0.1,
        );
        assert!(comp.mega_atlas.peek("floor.dmi").is_some());
        assert!(!comp.prepared_active_icons.is_empty());

        comp.release_transient_caches(&gpu.device);
        assert!(comp.mega_atlas.peek("floor.dmi").is_none());
        assert_eq!(comp.mega_atlas.peek_evicted_layers(), (false, 0));
        assert_eq!(comp.last_atlas_evictions, comp.mega_atlas.evictions());
        assert!(comp.icon_to_sheet.is_empty());
        assert!(comp.prepared_active_icons.is_empty());
        assert!(comp.unresolved_frame_icons.is_empty());
    }

    #[test]
    fn active_nonsliced_and_dynamic_visible_sheets_stay_warm_in_asset_lru_ahead_of_offscreen() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::with_disk_cache_dir(64, None, 0);

        // Insert visible non-sliced static & dynamic sheets FIRST (so they sit at the very back
        // of the LRU queue unless actively touched by the compositor without any pointer hover!).
        assets.insert_sheet(make_solid_sheet(
            "visible_static.dmi",
            384,
            384,
            [20, 200, 80, 255],
        ));
        assets.insert_sheet(make_solid_sheet(
            "visible_dyn.dmi",
            384,
            384,
            [200, 80, 20, 255],
        ));
        // Insert 10 cold off-screen room sheets (~576 KiB each; total ~6.9 MiB > 4 MiB budget).
        for i in 0..10 {
            assets.insert_sheet(make_solid_sheet(
                &format!("offscreen_{i}.dmi"),
                384,
                384,
                [80, 80, 80, 255],
            ));
        }

        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);

        // Make atom 2 dynamic via an active `flick()` so it renders through `resolve_sprite_cell`.
        comp.apply_flick(
            &crate::protocol::FlickMsg {
                id: 2,
                kind: "flick".into(),
                value: String::new(),
                icon: Some("visible_dyn.dmi".into()),
            },
            0.0,
            Some(10.0),
        );

        let view = make_3x3_view(vec![
            AtomRow {
                id: 1,
                x: 0,
                y: 0,
                rank: 0,
                name: "static_floor".into(),
                app: Arc::new(App {
                    i: Some("visible_static.dmi".into()),
                    s: Some(String::new()),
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
                pose: None,
            },
            AtomRow {
                id: 2,
                x: 1,
                y: 1,
                rank: 1,
                name: "dynamic_mob".into(),
                app: Arc::new(App {
                    i: Some("visible_dyn.dmi".into()),
                    s: Some(String::new()),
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
            },
        ]);

        // Render two frames (without ever calling `get_hit_sheet_or_request` / pointer hover).
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            16.0,
            0.16,
        );
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            32.0,
            0.32,
        );

        // Enforce 4 MiB RAM budget -> cold off-screen rooms must evict BEFORE visible sheets!
        assets.set_ram_budget_bytes(4 * 1024 * 1024);
        assert!(
            assets.is_loaded("visible_static.dmi"),
            "non-interacted visible static sheet must be touched in AssetManager LRU and survive eviction"
        );
        assert!(
            assets.is_loaded("visible_dyn.dmi"),
            "non-interacted visible dynamic sheet must be touched in AssetManager LRU and survive eviction"
        );
        assert!(
            !assets.is_loaded("offscreen_0.dmi"),
            "cold off-screen sheets must evict before active visible sheets"
        );
    }

    #[test]
    fn sliced_transient_fallback_emits_pending_and_recovers_when_reloaded() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::with_disk_cache_dir(32, None, 0);

        // Build a sparse mega-DMI (>512px, >=12 states, >=64 frames, 32x32 cells) so it resolves
        // as `sliced = true`!
        let mut states = HashMap::new();
        for i in 0..16usize {
            states.insert(
                format!("st_{i}"),
                crate::scene::dmi::DmiState {
                    name: format!("st_{i}"),
                    dirs: 4,
                    frames: 1,
                    delays: vec![1.0],
                    rewind: false,
                    loop_count: 0,
                    movement: false,
                    first_frame: i * 4,
                },
            );
        }
        let mega_sheet = crate::scene::DecodedSpriteSheet {
            path: "mega_sliced.dmi".into(),
            width: 544,
            height: 544,
            rgba: vec![255u8; 544 * 544 * 4],
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states,
                total_frames: 64,
            },
        };
        assets.insert_sheet(mega_sheet.clone());
        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);

        // Frame 1: resolve `mega_sliced.dmi` (`st_0`) so `icon_to_sheet` caches its `sliced=true` metadata.
        let view1 = make_3x3_view(vec![AtomRow {
            id: 1,
            x: 0,
            y: 0,
            rank: 0,
            name: "s0".into(),
            app: Arc::new(App {
                i: Some("mega_sliced.dmi".into()),
                s: Some("st_0".into()),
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
            pose: None,
        }]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view1,
            1,
            &mut cam,
            &assets,
            &settings,
            10.0,
            0.1,
        );
        let sidx = comp.icon_to_sheet["mega_sliced.dmi"];
        assert!(comp.resolved_sheets[sidx].sliced);

        // Evict `mega_sliced.dmi` from CPU RAM (simulating LRU eviction while `resolved_sheets`
        // keeps `sliced=true` metadata), then request a NEVER-UPLOADED state `st_1`!
        assets.clear();
        comp.last_assets_invalidation_gen = assets.invalidation_generation();

        let view2 = make_3x3_view(vec![AtomRow {
            id: 2,
            x: 1,
            y: 1,
            rank: 0,
            name: "s1".into(),
            app: Arc::new(App {
                i: Some("mega_sliced.dmi".into()),
                s: Some("st_1".into()),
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
            pose: None,
        }]);
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view2,
            2,
            &mut cam,
            &assets,
            &settings,
            26.0,
            0.26,
        );

        assert!(
            matches!(
                comp.prepared_static_ops.first().map(|o| &o.kind),
                Some(PreparedStaticKind::PendingSprite { .. })
            ),
            "evicted sliced sheet subcell miss must emit PendingSprite instead of un-tracked fallback"
        );
        assert_eq!(comp.unresolved_static_indices, vec![0]);

        // Re-insert `mega_sliced.dmi` (simulating background reload finishing) -> `has_incomplete_work`
        // becomes true and next frame resolves it cleanly into a baked Sprite!
        assets.insert_sheet(mega_sheet);
        assert!(comp.has_incomplete_work(&assets));
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view2,
            2,
            &mut cam,
            &assets,
            &settings,
            42.0,
            0.42,
        );
        assert!(comp.unresolved_static_indices.is_empty());
        assert!(matches!(
            comp.prepared_static_ops.first().map(|o| &o.kind),
            Some(PreparedStaticKind::Sprite {
                oversized_sheet: false,
                ..
            })
        ));
    }

    #[test]
    fn dynamic_missing_sprite_tracks_unresolved_frame_icon_and_avoids_freezing_static_frame() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let assets = AssetManager::with_disk_cache_dir(32, None, 0);
        // Attach a closed endpoint and hold all HTTP permits so `in_flight` stays active for our test!
        let ep = crate::protocol::ServerEndpoint {
            http_base: "http://127.0.0.1:1/".into(),
            ws_base: "ws://127.0.0.1:1/".into(),
            ws_port_override: None,
            display_host: "127.0.0.1:1".into(),
            secure: false,
        };
        assets.attach_endpoint(rt.handle(), ep);
        let _held = rt.block_on(async {
            assets
                .http_sem_for_test()
                .acquire_many_owned(4)
                .await
                .unwrap()
        });

        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);
        comp.apply_flick(
            &crate::protocol::FlickMsg {
                id: 7,
                kind: "flick".into(),
                value: String::new(),
                icon: Some("dyn_loading.dmi".into()),
            },
            0.0,
            Some(10.0),
        );
        let view = make_3x3_view(vec![AtomRow {
            id: 7,
            x: 1,
            y: 1,
            rank: 0,
            name: "dyn_mob".into(),
            app: Arc::new(App {
                i: Some("dyn_loading.dmi".into()),
                s: Some(String::new()),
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
        }]);

        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            16.0,
            0.16,
        );
        assert!(
            comp.unresolved_frame_icons
                .iter()
                .any(|p| p.as_ref() == "dyn_loading.dmi"),
            "missing in-flight dynamic sprite must be recorded in unresolved_frame_icons"
        );
        assert!(
            comp.last_frame_sig.is_none(),
            "frame with unresolved in-flight sprite must not freeze into static-frame skip cache"
        );

        // Once the sheet finishes loading, `has_incomplete_work` signals immediately and the
        // follow-up frame clears `unresolved_frame_icons`!
        assets.insert_sheet(make_solid_sheet(
            "dyn_loading.dmi",
            32,
            32,
            [255, 255, 0, 255],
        ));
        assert!(comp.has_incomplete_work(&assets));
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            32.0,
            0.32,
        );
        assert!(comp.unresolved_frame_icons.is_empty());

        assets.detach();
    }

    #[test]
    fn giant_sliced_hud_sheet_is_not_pinned_in_cpu_ram_and_avoids_edge_reload_loop() {
        let Ok(gpu) = crate::render::GpuContext::initialize_headless() else {
            return;
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let ep = crate::protocol::ServerEndpoint {
            http_base: "http://127.0.0.1:1/".into(),
            ws_base: "ws://127.0.0.1:1/".into(),
            ws_port_override: None,
            display_host: "127.0.0.1:1".into(),
            secure: false,
        };
        let mut comp = WgpuCompositor::new_for_gpu(&gpu, 96, 96);
        let assets = AssetManager::with_disk_cache_dir(64, None, 0);
        assets.attach_endpoint(rt.handle(), ep);

        // Giant sliced HUD sheet: 4096x2048 = 32 MiB RGBA (> GIANT_SHEET_RGBA_BYTES 24 MiB,
        // width > 2046 so `sliced = true`) with a 32x32 state `hud_bg`.
        let giant_path = "icons/hud/screen_full_test.dmi";
        let mut giant_states = HashMap::new();
        giant_states.insert(
            "hud_bg".into(),
            crate::scene::dmi::DmiState {
                name: "hud_bg".into(),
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
            path: giant_path.into(),
            width: 4096,
            height: 2048,
            rgba: vec![200u8; 4096 * 2048 * 4],
            meta: crate::scene::dmi::DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states: giant_states,
                total_frames: 1,
            },
        });
        assets.insert_sheet(make_solid_sheet(
            "icons/turf/normal_floor.dmi",
            384,
            384,
            [30, 180, 90, 255],
        ));

        let mut view = make_3x3_view(vec![make_tile_atom(
            1,
            1,
            1,
            "icons/turf/normal_floor.dmi",
            None,
        )]);
        // Edge-aligned `screen_loc` ("WEST,SOUTH") exercises `rebuild_view_partition`'s edge
        // alignment size lookup too!
        view.screen = vec![crate::protocol::ScreenObjRow {
            id: 700,
            screen_loc: "WEST,SOUTH".into(),
            name: "fullscreen_hud".into(),
            app: Arc::new(App {
                i: Some(giant_path.into()),
                s: Some("hud_bg".into()),
                p: Some(100),
                l: Some(1.0),
                ..Default::default()
            }),
        }];

        let mut settings = RenderSettings::default();
        settings.smooth_lighting = false;
        settings.fog_of_war = false;
        settings.radiance_cascades = false;
        let mut cam = CameraFollow::new(true);

        // Frame 1: uploads the active 32x32 cell of the giant sliced sheet to Mega-Atlas.
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            1,
            &mut cam,
            &assets,
            &settings,
            16.0,
            0.16,
        );
        assert!(
            comp.prepared_active_icons
                .iter()
                .any(|p| p.as_ref() == "icons/turf/normal_floor.dmi"),
            "normal visible sheet must stay in prepared_active_icons"
        );
        assert!(
            !comp
                .prepared_active_icons
                .iter()
                .any(|p| p.as_ref() == giant_path),
            "giant sliced sheet must NOT be pinned in prepared_active_icons"
        );

        // Evict giant sheet under tight RAM budget: giant evicts, normal floor survives!
        assets.set_ram_budget_bytes(4 * 1024 * 1024);
        assert!(!assets.is_loaded(giant_path));
        assert!(assets.is_loaded("icons/turf/normal_floor.dmi"));

        // Frame 2 with a new `view_rev` triggers `rebuild_view_partition` (edge alignment) and
        // rendering from Mega-Atlas: must NOT re-request the evicted giant sliced sheet!
        let _ = render_and_readback_rgba(
            &gpu,
            &mut comp,
            &view,
            2,
            &mut cam,
            &assets,
            &settings,
            32.0,
            0.32,
        );
        assert!(
            !assets.is_in_flight(giant_path),
            "evicted giant sliced HUD sheet whose cell is in Mega-Atlas must NOT trigger a 20 Hz reload loop!"
        );

        assets.detach();
    }
}
