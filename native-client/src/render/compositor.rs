use crate::protocol::{App, AppearanceFilter, AtomRow, DecodedView, FlickMsg, WireColor};
use crate::render::SHADERS_WGSL;
use crate::render::atlas::{
    AtlasRegion, GpuMegaAtlas, MEGA_ATLAS_SIZE, MegaAtlasStats, max_atlas_layers_for_tier,
};
use crate::render::compute_particles::{GpuParticleSystem, ParticleEmitterDesc};
use crate::render::filters::{
    build_alpha_mask_uniform, build_blur_uniform, build_color_filter_uniform,
    build_directional_blur_uniform, build_displace_uniform, build_drop_shadow_uniform,
    build_layer_filter_uniform, build_outline_uniform, build_rays_uniform, build_ripple_uniform,
    build_transformed_relay_uniform_aa, build_wave_uniform, compute_gaussian_kernel,
    filter_origin_shift, parse_bloom_threshold,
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
};
use crate::render::render_graph::{
    CompiledRenderGraph, PassKind, PlaneSpec, RenderGraphBuilder, RenderGraphStats,
    TextureFormatDesc, TransientTexturePool,
};
use crate::render::sprite_particles::{
    FALLBACK_PARTICLE_DOT_KEY, SpriteParticleManager, generate_fallback_particle_dot_rgba,
};
use crate::scene::camera::{SEE_TURFS, is_full_xray};
use crate::scene::dmi::{
    DmiTimelineTracker, dir_to_slot, lookup_state, select_frame_index_with_loop,
};
use crate::scene::{
    Affine2D, AnimationState, AssetManager, CameraFollow, ColorMatrix, DpiScale, DrawOp,
    FlattenAnimCtx, FogGrid, MaptextOp, PLANE_MASTER, PhysicalVec2, PlateMasterInfo,
    PlateRelayOp, SIDE_MAP, SubmapBatch, ViewportConfig, ZoomMode, app_has_any_tracks,
    build_fog_grid, compare_depth, compose_color_matrices, compute_stage_present_rect,
    extract_submap_batches_from_view, flatten_atom_with_side_map, flatten_atom_with_side_map_glide,
    infer_side_map,
    is_game_color_plate, is_secondary_map_screen_loc, order_grouped_ops, parse_color,
    parse_screen_positions, sample_app_at, sampled_color_to_wire, select_active_game_color_plate,
    side_map_offset_row, side_map_step_row,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::Instant;
use wgpu::util::DeviceExt;

const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const INITIAL_INSTANCE_CAPACITY: usize = 4096;
const INITIAL_CM_CAPACITY: usize = 256;
const UNIFORM_SLOT_STRIDE: u64 = 256;
const MAX_POST_SLOTS: usize = 1024;
const MAX_PLANE_COLOR_SLOTS: usize = 256;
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

/// Physical pixel sub-rectangle of `#stage` inside the host window swapchain
/// (`x, y` from top-left in physical pixels; `width, height` in physical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageViewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

fn default_true() -> bool {
    true
}

fn default_gi_intensity() -> f32 {
    1.0
}

/// Default frame rate cap (`0` = follow display VSync cleanly when `vsync == true`,
/// or unlimited when `vsync == false`; positive values disable VSync and apply a software FPS cap).
pub const DEFAULT_MAX_FPS: u32 = 0;

/// User-selectable map viewport scaling policy layered on top of `.dmf` defaults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapScalingMode {
    /// Scale proportionally to fill the stage while preserving aspect ratio (default).
    #[default]
    Fit,
    /// Snap scale to exact integer multiples (`1×`, `2×`, `3×`, ...) for razor-sharp pixels.
    Integer,
    /// Render at native 1:1 logical pixel size (`32 px/tile`, `zoom = 1.0`).
    Pixel,
}

impl MapScalingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Integer => "integer",
            Self::Pixel => "pixel",
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fit" => Some(Self::Fit),
            "integer" => Some(Self::Integer),
            "pixel" => Some(Self::Pixel),
            _ => None,
        }
    }

    /// Apply user map scaling preference onto a `.dmf`-derived `ViewportConfig`.
    pub fn apply_to_viewport(self, mut cfg: ViewportConfig) -> ViewportConfig {
        match self {
            Self::Fit => {
                cfg.integer_crisp = false;
            }
            Self::Integer => {
                cfg.integer_crisp = true;
                cfg.letterbox = true;
                if cfg.zoom_mode == ZoomMode::Distort {
                    cfg.zoom_mode = ZoomMode::Normal;
                }
            }
            Self::Pixel => {
                cfg.integer_crisp = false;
                cfg.letterbox = true;
                cfg.zoom = 1.0;
                cfg.icon_size = 0;
                if cfg.zoom_mode == ZoomMode::Distort {
                    cfg.zoom_mode = ZoomMode::Normal;
                }
            }
        }
        cfg
    }
}

fn default_max_fps() -> u32 {
    DEFAULT_MAX_FPS
}

fn default_gpu_preference() -> String {
    "auto".to_string()
}

/// Normalize user GPU adapter preference to `"auto"` | `"low_power"` | `"high_performance"`.
pub fn sanitize_gpu_preference(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low_power" | "low-power" | "lowpower" | "igpu" | "power_saving" => "low_power",
        "high_performance" | "high-performance" | "highperformance" | "dgpu" => "high_performance",
        _ => "auto",
    }
}

/// Returns `true` if a plane-level appearance filter should be skipped when
/// `reduce_plane_filters` (or `GraphicsPreset::Performance`) is active.
///
/// Skips heavy cosmetic plane filters (`bloom`, `drop_shadow`, `blur`, `outline`) while strictly
/// preserving gameplay-critical `alpha` masks, `color` matrices (lighting cutoffs, emissive
/// masks, dark/colorblind tint), and all `render_source` relays.
#[inline]
pub fn should_skip_plane_filter(filter_type: &str, reduce_plane_filters: bool) -> bool {
    reduce_plane_filters && matches!(filter_type, "bloom" | "drop_shadow" | "blur" | "outline")
}

#[inline]
fn plane_has_active_filters(filters: &[AppearanceFilter], reduce_plane_filters: bool) -> bool {
    filters.iter().any(|f| {
        f.filter_type
            .as_deref()
            .is_some_and(|k| !should_skip_plane_filter(k, reduce_plane_filters))
    })
}

/// User-selectable graphics quality preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphicsPreset {
    #[serde(rename = "performance", alias = "Performance")]
    Performance,
    #[serde(alias = "crisp_pixel")]
    CrispPixel,
    #[serde(alias = "balanced")]
    Balanced,
    #[serde(alias = "ultra")]
    Ultra,
}

impl GraphicsPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Performance => "Performance",
            Self::CrispPixel => "Crisp Pixel",
            Self::Balanced => "Balanced",
            Self::Ultra => "Ultra",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderSettings {
    pub preset: GraphicsPreset,
    pub resolution_scale: f32,
    #[serde(default = "default_true")]
    pub smooth_camera: bool,
    pub anti_aliasing: bool,
    #[serde(default = "default_true")]
    pub fog_of_war: bool,
    /// Optional real-time 2D Radiance Cascades Global Illumination (default OFF preserves classic SS13 lighting).
    #[serde(default)]
    pub radiance_cascades: bool,
    #[serde(default = "default_gi_intensity")]
    pub gi_intensity: f32,
    /// Vertical Sync (default ON to synchronize frame presentation to monitor refresh rate and
    /// prevent uncapped DX12/iGPU 100% 3D spin and staging-memory exhaustion).
    #[serde(default = "default_true")]
    pub vsync: bool,
    /// Maximum render frame rate cap (`0` = follow display VSync when `vsync == true` or unlimited
    /// when `vsync == false`; positive values cleanly disable VSync and enforce a fixed FPS cap).
    #[serde(default = "default_max_fps", alias = "maxFps")]
    pub max_fps: u32,
    /// User-selectable map viewport scaling mode (`"fit"` | `"integer"` | `"pixel"`).
    #[serde(default, alias = "mapScaling")]
    pub map_scaling: MapScalingMode,
    /// Skip heavy cosmetic plane-level filters (`bloom`, `drop_shadow`, `blur`, `outline`)
    /// while keeping gameplay-critical `alpha` masks, `color` matrices, and relays intact.
    #[serde(default, alias = "reducePlaneFilters")]
    pub reduce_plane_filters: bool,
    /// Preferred GPU adapter policy (`"auto"` | `"low_power"` | `"high_performance"`).
    /// Selecting `"low_power"` pins hybrid laptops to the integrated GPU to avoid cross-adapter
    /// DirectComposition copies and dGPU contention when running another 3D game.
    #[serde(default = "default_gpu_preference", alias = "gpuPreference")]
    pub gpu_preference: String,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            preset: GraphicsPreset::CrispPixel,
            resolution_scale: 1.0,
            smooth_camera: true,
            anti_aliasing: false,
            fog_of_war: true,
            radiance_cascades: false,
            gi_intensity: 1.0,
            vsync: true,
            max_fps: DEFAULT_MAX_FPS,
            map_scaling: MapScalingMode::Fit,
            reduce_plane_filters: false,
            gpu_preference: default_gpu_preference(),
        }
    }
}

/// Live per-frame compositor statistics shown in the F3 overlay, Settings drawer & JSON benchmarks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RenderTelemetry {
    pub draw_calls: usize,
    pub sprite_draw_calls: usize,
    pub sprite_instances: usize,
    pub uploaded_textures: usize,
    pub active_planes: usize,
    /// Allocated full-res offscreen `plane_targets` slot count (for VRAM diagnostics).
    #[serde(default)]
    pub plane_target_count: usize,
    pub fog_enabled: bool,
    pub physical_size: (u32, u32),
    pub logical_size: (f32, f32),
    pub gpu_particles_active: u32,
    pub radiance_cascades_enabled: bool,
    pub radiance_cascades_ms: f32,
    pub render_graph: RenderGraphStats,
    pub mega_atlas: MegaAtlasStats,
    /// Total Mega-Atlas LRU layer evictions since startup (0 in steady-state with 64 layers).
    #[serde(default)]
    pub atlas_evictions: u64,
    /// `true` when this frame reused the cached `output_target` without re-rendering GPU passes.
    #[serde(default)]
    pub frame_cache_hit: bool,
}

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
        composed_cm: Option<ColorMatrixGpu>,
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
    composed_cm: Option<ColorMatrixGpu>,
    transform: Option<Affine2D>,
    pivot: [f32; 2],
    filters: Vec<AppearanceFilter>,
    target: Option<String>,
    origin_xy: [f32; 2],
    items: Vec<PlaneDrawItem>,
}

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
    spec: Value,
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
    color_matrix: Option<ColorMatrixGpu>,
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
            self.sub,
            self.screen,
            self.side_y,
            self.side_row,
            self.seq,
            other.plane,
            other.layer,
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
        composed_cm: Option<ColorMatrixGpu>,
        transform: Option<Affine2D>,
        filters: Vec<AppearanceFilter>,
        target: Option<String>,
        icon_size: Option<[f32; 2]>,
    },
    Sprite {
        id: u64,
        icon: String,
        state: String,
        dir: u8,
        tx: i32,
        ty: i32,
        px: f32,
        py: f32,
        abs: Option<[f32; 2]>,
        affine_abcd: [f32; 4],
        affine_cf: [f32; 2],
        tint_rgba: u32,
        color_matrix: Option<ColorMatrixGpu>,
        atlas_layer: u32,
        atlas_gen: u64,
        static_uv: [f32; 4],
        size: [f32; 2],
        alpha_bits: u32,
        blend_bucket: u8,
        group: Option<u64>,
        target: Option<String>,
        dmi_anim: Option<Box<PreparedDmiAnim>>,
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
        source_target: String,
        blend: u8,
        alpha: f32,
        composed_cm: Option<ColorMatrixGpu>,
        transform: Option<Affine2D>,
        group: Option<u64>,
    },
}

struct PreparedStaticOp {
    plane: i32,
    sort_key: OpSortKey,
    kind: PreparedStaticKind,
}

#[derive(Clone)]
struct DynamicAtomEntry {
    atom: AtomRow,
    abs: Option<[f32; 2]>,
    base_seq: u64,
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
    preset: u8,
    anti_aliasing: bool,
    resolution_scale_bits: u32,
    reduce_plane_filters: bool,
}

#[derive(Default)]
struct MultiPlaneScratch {
    target_to_plane: HashMap<String, i32>,
    all_planes: BTreeSet<i32>,
    deps_of: HashMap<i32, Vec<i32>>,
    live: HashSet<i32>,
    bfs: VecDeque<i32>,
    referenced_targets: HashSet<i32>,
    in_deg: HashMap<i32, usize>,
    rev_adj: HashMap<i32, Vec<i32>>,
    ready: BTreeSet<(u8, i32)>,
    order: Vec<i32>,
    placed: HashSet<i32>,
    target_slot_map: HashMap<i32, usize>,
    rendered_nonempty: HashMap<i32, usize>,
    named_target_slots: HashMap<String, usize>,
    named_target_origins: HashMap<String, [f32; 2]>,
    sprite_target_names: BTreeSet<String>,
    referenced_source_names: HashSet<String>,
    sprite_target_slots: HashMap<String, usize>,
    rendered_sprite_targets: HashSet<String>,
}

/// Lightweight per-sheet entry cached by `WgpuCompositor`.
///
/// Drops the multi-MB `Arc<DecodedSpriteSheet>` RGBA8 pixel buffer from compositor state so
/// `AssetManager`'s 256 MiB LRU budget actually frees CPU RAM. Large or sparse multi-state
/// DMI sheets (`sliced = true`) upload only visible cells on demand via `ensure_uploaded_subrect`,
/// consulting `AssetManager` solely on a Mega-Atlas cache miss!
struct ResolvedSheet {
    width: u32,
    height: u32,
    meta: crate::scene::dmi::DmiMetadata,
    region: AtlasRegion,
    /// Mega-Atlas page generation when `region` was uploaded/verified (`0` for sliced sheets).
    region_gen: u64,
    sliced: bool,
}

/// Number of persistent staging slots in the non-blocking GPU->CPU readback ring
/// used by the Linux GTK+WebKitGTK overlay presenter. Three slots allow true CPU/GPU
/// pipelining (one copying on GPU, one mapping/presenting, one ready to accept next frame)
/// while bounding in-flight lag to <= 2 frames on slow integrated GPUs.
const ASYNC_READBACK_SLOTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AsyncReadbackSlotState {
    Idle,
    Queued,
    Pending,
}

struct AsyncReadbackSlot {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_bpr: u32,
    state: AsyncReadbackSlotState,
    ready: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    seq: u64,
}

struct AsyncReadbackRing {
    slots: Vec<AsyncReadbackSlot>,
    next_seq: u64,
    last_delivered_seq: u64,
}

impl AsyncReadbackRing {
    fn new() -> Self {
        Self {
            slots: Vec::with_capacity(ASYNC_READBACK_SLOTS),
            next_seq: 0,
            last_delivered_seq: 0,
        }
    }

    fn has_idle_slot(&self) -> bool {
        self.slots.len() < ASYNC_READBACK_SLOTS
            || self
                .slots
                .iter()
                .any(|s| s.state == AsyncReadbackSlotState::Idle)
    }

    fn has_pending(&self) -> bool {
        self.slots
            .iter()
            .any(|s| s.state == AsyncReadbackSlotState::Pending)
    }

    fn acquire_idle_slot(&mut self, device: &wgpu::Device, w: u32, h: u32) -> Option<usize> {
        let unpadded_bpr = w.saturating_mul(4);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buf_size = u64::from(padded_bpr) * u64::from(h);

        if let Some(idx) = self
            .slots
            .iter()
            .position(|s| s.state == AsyncReadbackSlotState::Idle)
        {
            let slot = &mut self.slots[idx];
            if slot.width != w || slot.height != h || slot.padded_bpr != padded_bpr {
                slot.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("dmrun_async_readback_staging"),
                    size: buf_size.max(256),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                slot.width = w;
                slot.height = h;
                slot.padded_bpr = padded_bpr;
            }
            return Some(idx);
        }

        if self.slots.len() < ASYNC_READBACK_SLOTS {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dmrun_async_readback_staging"),
                size: buf_size.max(256),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.slots.push(AsyncReadbackSlot {
                buffer,
                width: w,
                height: h,
                padded_bpr,
                state: AsyncReadbackSlotState::Idle,
                ready: Arc::new(AtomicBool::new(false)),
                failed: Arc::new(AtomicBool::new(false)),
                seq: 0,
            });
            return Some(self.slots.len() - 1);
        }

        None
    }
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
    fog_vis_pipeline: wgpu::RenderPipeline,
    fog_composite_pipeline: wgpu::RenderPipeline,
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
    plane_color_buf: wgpu::Buffer,
    post_staging: Vec<u8>,
    plane_color_staging: Vec<u8>,
    nearest_sampler: wgpu::Sampler,
    linear_sampler: wgpu::Sampler,

    // Persistent BindGroup caches keyed by surface slot (0 create_bind_group calls per steady frame!)
    cached_post_bgs: HashMap<(BgTexKey, BgTexKey), wgpu::BindGroup>,
    cached_post_linear_bgs: HashMap<(BgTexKey, BgTexKey), wgpu::BindGroup>,
    cached_plane_color_bgs: HashMap<BgTexKey, wgpu::BindGroup>,
    cached_color_filter_bgs: HashMap<BgTexKey, wgpu::BindGroup>,
    filter_icon_textures: Vec<(String, wgpu::Texture, wgpu::TextureView, u32, u32)>,
    filter_icon_map: HashMap<String, usize>,
    last_transient_sig: (u32, u32, usize),

    mega_atlas: GpuMegaAtlas,
    transient_pool: TransientTexturePool,
    plane_targets: Vec<OffscreenTarget>,
    plane_targets_shrink_countdown: u32,
    filter_half_targets: Option<[OffscreenTarget; 2]>,
    particles: Option<GpuParticleSystem>,
    sprite_particles: SpriteParticleManager,
    fallback_particle_dot_uploaded: bool,
    maptext: MaptextEngine,
    dmi_timelines: DmiTimelineTracker,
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
    cached_static_ops: Vec<DrawOp>,
    cached_static_maptext: Vec<MaptextOp>,
    cached_particle_anchors: Vec<ParticleAnchorEntry>,
    cached_dynamic_atoms: Vec<DynamicAtomEntry>,
    cached_base_plane_masters: HashMap<i32, PlaneMasterInfo>,
    cached_anim_plane_masters: Vec<(i32, Arc<App>)>,
    cached_plane_masters: HashMap<i32, PlaneMasterInfo>,
    cached_plane_specs: Vec<PlaneSpec>,
    cached_fog_grid: Option<FogGrid>,
    cached_has_view_particles: bool,
    cached_has_static_relays: bool,
    cached_has_static_groups_or_targets: bool,

    // Pre-resolved static sprite table & sheet cache (eliminates 3,915+ String HashMap lookups/frame!)
    prepared_static_dirty: bool,
    prepared_static_ops: Vec<PreparedStaticOp>,
    prepared_dmi_anim_indices: Vec<usize>,
    prepared_used_layers: Vec<u32>,
    last_frame_used_layers_mask: u64,
    resolved_sheets: Vec<ResolvedSheet>,
    icon_to_sheet: HashMap<String, usize>,
    last_assets_rev: u64,
    last_atlas_evictions: u64,

    // Compiled Render Graph cache & Static-Frame GPU Skip cache
    cached_graph_key: Option<GraphCacheKey>,
    cached_compiled_graph: Option<CompiledRenderGraph>,
    last_frame_sig: Option<StaticFrameSig>,
    last_dmi_frame_hash: u64,

    /// Lazily allocated persistent staging ring for non-blocking GPU->CPU readback (Linux GTK overlay).
    async_readback: Option<AsyncReadbackRing>,

    /// Registered texture ID inside `egui_wgpu::Renderer` for zero-copy UI display.
    pub egui_texture_id: Option<egui::TextureId>,
    pub telemetry: RenderTelemetry,
}

impl WgpuCompositor {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
    ) -> Self {
        Self::new_with_memory_tier(
            device,
            queue,
            init_width,
            init_height,
            true,
            GpuMemoryTier::High,
        )
    }

    pub fn new_for_gpu(
        gpu: &super::pipeline::GpuContext,
        init_width: u32,
        init_height: u32,
    ) -> Self {
        Self::new_with_memory_tier(
            &gpu.device,
            &gpu.queue,
            init_width,
            init_height,
            gpu.supports_view_formats,
            gpu.info.memory_tier(),
        )
    }

    pub fn new_with_capabilities(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
    ) -> Self {
        Self::new_with_memory_tier(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            GpuMemoryTier::High,
        )
    }

    const BLEND_STATES: [wgpu::BlendState; 5] = [
        // 0: Normal premultiplied source-over
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 1: BLEND_ADD (matching WebGL2 gl.blendFuncSeparate(ONE, ONE, ONE, ONE))
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 2: BLEND_SUBTRACT
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::ReverseSubtract,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 3: BLEND_MULTIPLY (alpha-masked via DstColor + OneMinusSrcAlpha)
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
        // 4: BLEND_INSET_OVERLAY (source-atop)
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::DstAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        },
    ];

    fn create_post_pipeline(
        device: &wgpu::Device,
        post_layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        label: &str,
        entry: &str,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(post_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_quad"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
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
        })
    }

    fn ensure_transformed_relay_pipeline(&mut self, device: &wgpu::Device, pipe_idx: usize) {
        if self.transformed_relay_pipelines[pipe_idx].is_some() {
            return;
        }
        let blend = Self::BLEND_STATES[pipe_idx];
        self.transformed_relay_pipelines[pipe_idx] =
            Some(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("transformed_relay_hw_composite_pipeline"),
                layout: Some(&self.post_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_transformed_relay"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(blend),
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
            }));
    }

    fn ensure_color_filter_pipeline(&mut self, device: &wgpu::Device) {
        if self.color_filter_pipeline.is_some() {
            return;
        }
        self.color_filter_pipeline =
            Some(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("color_filter_pipeline"),
                layout: Some(&self.color_filter_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_color_filter"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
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
            }));
    }

    fn ensure_blur_pipeline(&mut self, device: &wgpu::Device) {
        if self.blur_pipeline.is_none() {
            self.blur_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "blur_separable_pipeline",
                "fs_blur_separable",
            ));
        }
    }

    fn ensure_drop_shadow_pipeline(&mut self, device: &wgpu::Device) {
        if self.drop_shadow_pipeline.is_none() {
            self.drop_shadow_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "drop_shadow_pipeline",
                "fs_drop_shadow",
            ));
        }
    }

    fn ensure_outline_pipeline(&mut self, device: &wgpu::Device) {
        if self.outline_pipeline.is_none() {
            self.outline_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "outline_pipeline",
                "fs_outline",
            ));
        }
    }

    fn ensure_bloom_extract_pipeline(&mut self, device: &wgpu::Device) {
        if self.bloom_extract_pipeline.is_none() {
            self.bloom_extract_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "bloom_extract_pipeline",
                "fs_bloom_extract",
            ));
        }
    }

    fn ensure_bloom_composite_pipeline(&mut self, device: &wgpu::Device) {
        if self.bloom_composite_pipeline.is_none() {
            self.bloom_composite_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "bloom_composite_pipeline",
                "fs_bloom_composite",
            ));
        }
    }

    fn ensure_displace_pipeline(&mut self, device: &wgpu::Device) {
        if self.displace_pipeline.is_none() {
            self.displace_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "displace_pipeline",
                "fs_displace",
            ));
        }
    }

    fn ensure_wave_pipeline(&mut self, device: &wgpu::Device) {
        if self.wave_pipeline.is_none() {
            self.wave_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "wave_pipeline",
                "fs_wave",
            ));
        }
    }

    fn ensure_ripple_pipeline(&mut self, device: &wgpu::Device) {
        if self.ripple_pipeline.is_none() {
            self.ripple_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "ripple_pipeline",
                "fs_ripple",
            ));
        }
    }

    fn ensure_rays_pipeline(&mut self, device: &wgpu::Device) {
        if self.rays_pipeline.is_none() {
            self.rays_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "rays_pipeline",
                "fs_rays",
            ));
        }
    }

    fn ensure_layer_filter_pipeline(&mut self, device: &wgpu::Device) {
        if self.layer_filter_pipeline.is_none() {
            self.layer_filter_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "layer_filter_pipeline",
                "fs_layer_filter",
            ));
        }
    }

    fn ensure_directional_blur_pipeline(&mut self, device: &wgpu::Device) {
        if self.directional_blur_pipeline.is_none() {
            self.directional_blur_pipeline = Some(Self::create_post_pipeline(
                device,
                &self.post_layout,
                &self.shader_module,
                "directional_blur_pipeline",
                "fs_directional_blur",
            ));
        }
    }

    pub fn new_with_budget(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        is_constrained_gpu: bool,
    ) -> Self {
        let tier = if is_constrained_gpu {
            GpuMemoryTier::Low
        } else {
            GpuMemoryTier::High
        };
        Self::new_with_memory_tier(
            device,
            queue,
            init_width,
            init_height,
            supports_view_formats,
            tier,
        )
    }

    pub fn new_with_memory_tier(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        init_width: u32,
        init_height: u32,
        supports_view_formats: bool,
        memory_tier: GpuMemoryTier,
    ) -> Self {
        let is_constrained_gpu = memory_tier == GpuMemoryTier::Low;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("DMRun 3A Compositor WGSL"),
            source: wgpu::ShaderSource::Wgsl(SHADERS_WGSL.into()),
        });

        let atlas_scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("atlas_scene_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let atlas_tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mega_atlas_tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_pass_bgl"),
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
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<PostUniformRaw>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let plane_color_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("plane_color_bgl"),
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ColorMatrixGpu>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let color_filter_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("color_filter_bgl"),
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ColorFilterUniformRaw>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let atlas_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mega_atlas_pipeline_layout"),
            bind_group_layouts: &[&atlas_scene_bgl, &atlas_tex_bgl],
            push_constant_ranges: &[],
        });

        let blend_states = Self::BLEND_STATES;

        let atlas_pipelines = blend_states.map(|blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mega_atlas_sprite_pipeline"),
                layout: Some(&atlas_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_sprite_atlas"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_sprite_atlas"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        });

        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_pipeline_layout"),
            bind_group_layouts: &[&post_bgl],
            push_constant_ranges: &[],
        });

        let plane_composite_pipelines = blend_states.map(|blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("plane_hw_composite_pipeline"),
                layout: Some(&post_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_composite"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(blend),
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
            })
        });

        // Only eagerly compile the 15 core pipelines required on every standard frame
        // (5 atlas + 5 plane_composite + composite + alpha_mask + fog_vis + fog_composite + plane_color).
        // The remaining 18 filter & transformed-relay pipelines compile lazily on first use,
        // slashing DX12 cold-start shader compilation time by >50%.
        let composite_pipeline =
            Self::create_post_pipeline(device, &post_layout, &shader, "composite_pipeline", "fs_composite");
        let alpha_mask_pipeline =
            Self::create_post_pipeline(device, &post_layout, &shader, "alpha_mask_pipeline", "fs_alpha_mask");
        let fog_vis_pipeline =
            Self::create_post_pipeline(device, &post_layout, &shader, "fog_vis_pipeline", "fs_fog_vis_mask");
        let fog_composite_pipeline = Self::create_post_pipeline(
            device,
            &post_layout,
            &shader,
            "fog_composite_pipeline",
            "fs_fog_composite",
        );

        let plane_color_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("plane_color_pipeline_layout"),
            bind_group_layouts: &[&plane_color_bgl],
            push_constant_ranges: &[],
        });
        let plane_color_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("plane_color_pipeline"),
                layout: Some(&plane_color_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_plane_color"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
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

        let color_filter_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("color_filter_pipeline_layout"),
            bind_group_layouts: &[&color_filter_bgl],
            push_constant_ranges: &[],
        });

        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest_sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let viewport_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewport_uniform"),
            contents: bytemuck::bytes_of(&ViewportUniformRaw {
                logical_size: [480.0, 480.0],
                camera_offset: [0.0, 0.0],
                aa_params: [0.0; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let instance_buf = create_storage_buf(
            device,
            "mega_atlas_sprite_instances",
            INITIAL_INSTANCE_CAPACITY * std::mem::size_of::<SpriteInstanceCompact>(),
        );
        let color_matrix_buf = create_storage_buf(
            device,
            "mega_atlas_color_matrices",
            INITIAL_CM_CAPACITY * std::mem::size_of::<ColorMatrixGpu>(),
        );
        let atlas_scene_bg = create_atlas_scene_bg(
            device,
            &atlas_scene_bgl,
            &viewport_buf,
            &instance_buf,
            &color_matrix_buf,
        );

        let post_buf_bytes = MAX_POST_SLOTS * (UNIFORM_SLOT_STRIDE as usize);
        let plane_color_buf_bytes = MAX_PLANE_COLOR_SLOTS * (UNIFORM_SLOT_STRIDE as usize);
        let post_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post_uniform_ring"),
            size: post_buf_bytes as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let plane_color_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("plane_color_uniform_ring"),
            size: plane_color_buf_bytes as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let atlas_max_layers =
            max_atlas_layers_for_tier(memory_tier, device.limits().max_texture_array_layers);
        let mega_atlas = GpuMegaAtlas::new_with_budget(
            device,
            queue,
            &atlas_tex_bgl,
            &nearest_sampler,
            &linear_sampler,
            MEGA_ATLAS_SIZE,
            atlas_max_layers,
            is_constrained_gpu,
        );
        let maptext = if memory_tier == GpuMemoryTier::Low {
            MaptextEngine::with_memory_budget(
                LOW_VRAM_MAPTEXT_GLYPH_ATLAS_SIZE,
                LOW_VRAM_MAPTEXT_CACHE_BYTES,
            )
        } else {
            MaptextEngine::with_memory_budget(
                DEFAULT_MAPTEXT_GLYPH_ATLAS_SIZE,
                DEFAULT_MAPTEXT_CACHE_BYTES,
            )
        };

        let max_output_dim = if is_constrained_gpu {
            IGPU_MAX_OUTPUT_DIM
        } else {
            DISCRETE_GPU_MAX_OUTPUT_DIM
        };
        let max_group_depth = if is_constrained_gpu {
            IGPU_MAX_GROUP_DEPTH
        } else {
            DISCRETE_GPU_MAX_GROUP_DEPTH
        };
        let w = init_width.clamp(64, max_output_dim);
        let h = init_height.clamp(64, max_output_dim);
        let output_target =
            create_offscreen_target(device, "dmrun_viewport_out", w, h, supports_view_formats);

        Self {
            shader_module: shader,
            atlas_pipelines,
            plane_composite_pipelines,
            transformed_relay_pipelines: [None, None, None, None, None],
            composite_pipeline,
            alpha_mask_pipeline,
            rays_pipeline: None,
            fog_vis_pipeline,
            fog_composite_pipeline,
            plane_color_pipeline,
            color_filter_pipeline: None,
            blur_pipeline: None,
            drop_shadow_pipeline: None,
            outline_pipeline: None,
            bloom_extract_pipeline: None,
            bloom_composite_pipeline: None,
            displace_pipeline: None,
            wave_pipeline: None,
            ripple_pipeline: None,
            directional_blur_pipeline: None,
            layer_filter_pipeline: None,
            present_pipelines: HashMap::new(),
            atlas_scene_bgl,
            atlas_tex_bgl,
            post_bgl,
            plane_color_bgl,
            color_filter_bgl,
            post_layout,
            color_filter_layout,
            viewport_buf,
            instance_buf,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            color_matrix_buf,
            cm_capacity: INITIAL_CM_CAPACITY,
            atlas_scene_bg,
            post_buf,
            plane_color_buf,
            post_staging: vec![0u8; post_buf_bytes],
            plane_color_staging: vec![0u8; plane_color_buf_bytes],
            nearest_sampler,
            linear_sampler,
            cached_post_bgs: HashMap::with_capacity(32),
            cached_post_linear_bgs: HashMap::with_capacity(16),
            cached_plane_color_bgs: HashMap::with_capacity(16),
            cached_color_filter_bgs: HashMap::with_capacity(16),
            filter_icon_textures: Vec::new(),
            filter_icon_map: HashMap::new(),
            last_transient_sig: (0, 0, 0),
            mega_atlas,
            transient_pool: TransientTexturePool::new(),
            plane_targets: Vec::new(),
            plane_targets_shrink_countdown: 0,
            filter_half_targets: None,
            particles: None,
            sprite_particles: SpriteParticleManager::new(),
            fallback_particle_dot_uploaded: false,
            maptext,
            dmi_timelines: DmiTimelineTracker::new(),
            radiance_cascades: None,
            output_target,
            supports_view_formats,
            memory_tier,
            is_constrained_gpu,
            max_output_dim,
            max_group_depth,
            stage_viewport: None,
            viewport_config: ViewportConfig::default(),
            last_logical_size: [480.0, 480.0],
            last_egui_filter: None,
            fog_tex: None,
            fog_vis_target: None,
            fog_uploaded_rev: 0,
            fog_data_rev: 0,
            frame_id: 0,
            anim: AnimationState::new(),
            scratch_instances: Vec::with_capacity(4096),
            scratch_instance_gens: Vec::with_capacity(4096),
            scratch_cms: Vec::with_capacity(128),
            scratch_blend_runs: Vec::with_capacity(32),
            scratch_hud_blend_runs: Vec::with_capacity(16),
            scratch_plane_items: HashMap::with_capacity(64),
            scratch_planes_seen: HashSet::with_capacity(64),
            scratch_plane_has_world: HashSet::with_capacity(32),
            scratch_plane_has_screen: HashSet::with_capacity(32),
            scratch_dynamic_ops: Vec::with_capacity(64),
            scratch_dynamic_maptext: Vec::with_capacity(16),
            scratch_dynamic_keys: Vec::with_capacity(64),
            scratch_ready_maptext: Vec::with_capacity(32),
            scratch_ready_particles: Vec::with_capacity(128),
            mp_scratch: MultiPlaneScratch::default(),
            incoming_view_rev: 0,
            cached_view_rev: 0,
            cached_flick_rev: u64::MAX,
            cached_fog_setting: true,
            cached_sight_flags: 0,
            cached_view_pipeline: true,
            map_format: None,
            cached_side_map: false,
            cached_static_ops: Vec::new(),
            cached_static_maptext: Vec::new(),
            cached_particle_anchors: Vec::new(),
            cached_dynamic_atoms: Vec::new(),
            cached_base_plane_masters: HashMap::new(),
            cached_anim_plane_masters: Vec::new(),
            cached_plane_masters: HashMap::new(),
            cached_plane_specs: Vec::new(),
            cached_fog_grid: None,
            cached_has_view_particles: false,
            cached_has_static_relays: false,
            cached_has_static_groups_or_targets: false,
            prepared_static_dirty: true,
            prepared_static_ops: Vec::new(),
            prepared_dmi_anim_indices: Vec::new(),
            prepared_used_layers: Vec::new(),
            last_frame_used_layers_mask: 0,
            resolved_sheets: Vec::new(),
            icon_to_sheet: HashMap::with_capacity(512),
            last_assets_rev: 0,
            last_atlas_evictions: 0,
            cached_graph_key: None,
            cached_compiled_graph: None,
            last_frame_sig: None,
            last_dmi_frame_hash: 0,
            async_readback: None,
            egui_texture_id: None,
            telemetry: RenderTelemetry::default(),
        }
    }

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

    /// Clear cached GPU icon/filter textures (called on `ServerPacket::ReloadAssets`).
    pub fn invalidate_assets(&mut self) {
        self.mega_atlas.invalidate_all();
        self.icon_to_sheet.clear();
        self.resolved_sheets.clear();
        self.prepared_used_layers.clear();
        self.last_frame_used_layers_mask = 0;
        self.filter_icon_textures.clear();
        self.filter_icon_map.clear();
        self.cached_post_bgs.clear();
        self.cached_post_linear_bgs.clear();
        self.fallback_particle_dot_uploaded = false;
        self.prepared_static_dirty = true;
        self.last_frame_sig = None;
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
        self.cached_plane_color_bgs.clear();
        self.cached_color_filter_bgs.clear();
        self.filter_icon_textures.clear();
        self.filter_icon_map.clear();
        self.icon_to_sheet.clear();
        self.resolved_sheets.clear();
        self.fog_tex = None;
        self.fog_vis_target = None;
        self.fog_uploaded_rev = 0;
        self.radiance_cascades = None;
        self.particles = None;
        self.cached_static_ops.clear();
        self.cached_static_maptext.clear();
        self.cached_particle_anchors.clear();
        self.cached_dynamic_atoms.clear();
        self.cached_base_plane_masters.clear();
        self.cached_anim_plane_masters.clear();
        self.cached_plane_masters.clear();
        self.cached_plane_specs.clear();
        self.cached_fog_grid = None;
        self.prepared_static_ops.clear();
        self.prepared_dmi_anim_indices.clear();
        self.prepared_used_layers.clear();
        self.last_frame_used_layers_mask = 0;
        self.cached_compiled_graph = None;
        self.cached_graph_key = None;
        self.last_transient_sig = (0, 0, 0);
        self.last_frame_sig = None;
        self.prepared_static_dirty = true;
        self.map_format = None;
        self.cached_side_map = false;
        self.fallback_particle_dot_uploaded = false;
        device.poll(wgpu::Maintain::Poll);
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
        let [px, py, pw, ph] =
            compute_stage_present_rect([clamped_x, clamped_y, clamped_w, clamped_h], logical, &cfg);

        if !self.present_pipelines.contains_key(&surface_format) {
            let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("present_stage_pipeline"),
                layout: Some(&self.post_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_quad"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_present_stage"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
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
            self.present_pipelines.insert(surface_format, pipe);
        }

        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let is_exact_1to1 = pw == out_w && ph == out_h;
        let is_non_integer_scale = pw > 0
            && ph > 0
            && !is_exact_1to1
            && !(pw % out_w == 0 && ph % out_h == 0);
        // Pixel-Art Anti-Aliasing presentation mode:
        // - Exact 1:1 presentation (`pw == out_w && ph == out_h`) ALWAYS uses bit-exact Nearest
        //   blit (`mode = 0, linear = false`) so HiDPI/1x output never gets double-filtered or blurred.
        // - Explicit BYOND `ZOOM_MODE_BLUR` uses smooth bilinear (`mode = 0`, `linear`).
        // - When `settings.anti_aliasing` is ON and upscaling: use Mode 2 (Sharp-Bilinear + Edge-Directed
        //   Diagonal Pixel-Art AA) for native 1x pixel art, or Mode 1 (analytical Sharp-Bilinear) when
        //   already supersampled — NEVER blurry raw bilinear!
        // - When `settings.anti_aliasing` is OFF: crisp Nearest on integer multiples, Sharp-Bilinear
        //   on non-integer window scales so pixel rows stay uniform without shimmer.
        let is_upscaling_native_pixels = (pw > out_w || ph > out_h)
            && (out_w as f32) <= self.last_logical_size[0].max(1.0) * 1.15;
        let (present_mode, use_linear) = if is_exact_1to1 && cfg.zoom_mode != ZoomMode::Blur {
            (0.0f32, false)
        } else if cfg.zoom_mode == ZoomMode::Blur {
            (0.0f32, true)
        } else if settings.anti_aliasing {
            if is_upscaling_native_pixels {
                (2.0f32, true)
            } else {
                (1.0f32, true)
            }
        } else if cfg.zoom_mode == ZoomMode::Normal && is_non_integer_scale {
            (1.0f32, true)
        } else {
            (0.0f32, false)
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
                0.0,
            ],
            p1: [0.0; 4],
            color: [1.0; 4],
        };
        // Write into the dedicated last post slot so it never clobbers scene post uniforms.
        let present_slot_offset = ((MAX_POST_SLOTS - 1) * (UNIFORM_SLOT_STRIDE as usize)) as u64;
        queue.write_buffer(&self.post_buf, present_slot_offset, bytemuck::bytes_of(&uniform));

        // `output_target` stores sRGB-encoded bytes (rendered via `Rgba8Unorm`). When presenting
        // onto an sRGB swapchain (`Bgra8UnormSrgb`/`Rgba8UnormSrgb`), sample through the hardware
        // `Rgba8UnormSrgb` view (`OutputSrgb`) so sRGB->linear decode cancels linear->sRGB encode
        // with zero double-gamma washout!
        let src_key = if surface_format.is_srgb() {
            BgTexKey::OutputSrgb
        } else {
            BgTexKey::Output
        };
        if use_linear {
            self.ensure_post_bg_linear(device, src_key, src_key);
        } else {
            self.ensure_post_bg(device, src_key, src_key);
        }
        let bg = if use_linear {
            &self.cached_post_linear_bgs[&(src_key, src_key)]
        } else {
            &self.cached_post_bgs[&(src_key, src_key)]
        };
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
            rpass.set_bind_group(0, bg, &[present_slot_offset as u32]);
            rpass.draw(0..4, 0..1);
        }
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

    /// Full 3A render path with optional synthetic planes, emitters, and Radiance Cascades lights.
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
        //    or fog setting changes (always fresh when `incoming_view_rev == 0`).
        let need_rebuild_ops = self.incoming_view_rev == 0
            || self.incoming_view_rev != self.cached_view_rev
            || self.cached_flick_rev != cur_flick_rev
            || self.cached_fog_setting != settings.fog_of_war;

        if need_rebuild_ops {
            self.rebuild_view_partition(view, camera, settings.fog_of_war, cur_flick_rev);
        }

        // 3. Rebuild pre-resolved static sprite table ONLY when view/assets/atlas evictions changed!
        //    When the view itself did not change (e.g. streaming asset download), pre-touch live
        //    atlas layers BEFORE uploading so active visible sheets are never LRU-evicted.
        if !need_rebuild_ops {
            self.touch_active_atlas_layers();
        }
        let assets_rev = assets.revision();
        let atlas_evictions_before = self.mega_atlas.evictions();
        if self.prepared_static_dirty
            || assets_rev != self.last_assets_rev
            || atlas_evictions_before != self.last_atlas_evictions
        {
            self.rebuild_prepared_static(device, queue, assets, assets_rev);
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
        let has_dynamic_work = self.cached_dynamic_atoms.iter().any(|e| !e.glide_only)
            || !self.cached_anim_plane_masters.is_empty()
            || self.anim.has_any_flicks();
        let dmi_frame_hash = self.compute_dmi_frame_hash(camera, now_ms, time_ds);

        let cur_frame_sig = StaticFrameSig {
            view_rev: self.incoming_view_rev,
            assets_rev,
            atlas_rev: self.mega_atlas.revision(),
            flick_rev: cur_flick_rev,
            maptext_rev: self.maptext.revision(),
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
            preset: settings.preset as u8,
            anti_aliasing: settings.anti_aliasing,
            resolution_scale_bits: settings.resolution_scale.to_bits(),
            reduce_plane_filters: settings.reduce_plane_filters
                || settings.preset == GraphicsPreset::Performance,
        };

        if self.incoming_view_rev != 0
            && !self.prepared_static_dirty
            && !has_dynamic_work
            && !self.cached_has_view_particles
            && !self.sprite_particles.has_live_particles()
            && !extras_has_work
            && !camera.has_active_glides(now_ms)
            && !camera.has_active_client_anim(world_time)
            && self.last_frame_sig.as_ref() == Some(&cur_frame_sig)
            && self.last_dmi_frame_hash == dmi_frame_hash
        {
            // Keep resident atlas layers warm in LRU without doing any GPU work.
            self.touch_active_atlas_layers();
            let atlas_stats = self.mega_atlas.stats();
            self.telemetry.draw_calls = 0;
            self.telemetry.sprite_draw_calls = 0;
            self.telemetry.uploaded_textures = atlas_stats.entries;
            self.telemetry.atlas_evictions = atlas_stats.evictions;
            self.telemetry.mega_atlas = atlas_stats;
            self.telemetry.frame_cache_hit = true;
            return;
        }

        // 5. Upload viewport uniform (including analytical Pixel-Art AA switch for `fs_sprite_atlas`).
        let use_pixel_aa = settings.anti_aliasing;
        self.last_logical_size = logical.raw();
        let q_cam = self.raster_motion(cam_off).camera;
        queue.write_buffer(
            &self.viewport_buf,
            0,
            bytemuck::bytes_of(&ViewportUniformRaw {
                logical_size: logical.raw(),
                camera_offset: q_cam,
                aa_params: [if use_pixel_aa { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            }),
        );

        // Touch resident static + previous-frame dynamic/sliced/particle atlas layers in O(<= 64)
        // BEFORE dynamic/maptext/particle uploads run so active visible sheets stay hot in LRU.
        self.touch_active_atlas_layers();

        // 6. Update animated `PLANE_MASTER`s (if any) at `world_time`.
        self.refresh_active_plane_masters(world_time);

        // 7. Incrementally flatten ONLY animated/flicked atoms (typically 0..50 out of 3,915!),
        //    departing smooth-camera edge atoms (turfs, lighting, walls, maptext), and live
        //    cursor overlay ops (e.g. translucent drag-and-drop sprite ghosts).
        self.scratch_dynamic_ops.clear();
        self.scratch_dynamic_maptext.clear();
        self.scratch_dynamic_keys.clear();
        let departing_atoms = camera.departing_atoms(now_ms);
        if !self.cached_dynamic_atoms.is_empty()
            || !departing_atoms.is_empty()
            || has_extra_overlays
        {
            let anim_ctx = FlattenAnimCtx {
                world_time,
                now_sec,
                anim: &self.anim,
            };
            let mut tmp_ops = std::mem::take(&mut self.scratch_dynamic_ops);
            let side_map = self.cached_side_map;
            for entry in &self.cached_dynamic_atoms {
                let mut seq = entry.base_seq;
                let glide_y = if side_map && entry.abs.is_none() {
                    camera.atom_offset(entry.atom.id, now_ms)[1]
                } else {
                    0.0
                };
                flatten_atom_with_side_map_glide(
                    &entry.atom,
                    &mut tmp_ops,
                    &mut self.scratch_dynamic_maptext,
                    &mut seq,
                    entry.abs,
                    Some(anim_ctx),
                    side_map,
                    glide_y,
                );
            }
            if !departing_atoms.is_empty() {
                let mut dep_seq = u64::MAX / 2;
                for dep_atom in departing_atoms {
                    let glide_y = if side_map {
                        camera.atom_offset(dep_atom.id, now_ms)[1]
                    } else {
                        0.0
                    };
                    flatten_atom_with_side_map_glide(
                        dep_atom,
                        &mut tmp_ops,
                        &mut self.scratch_dynamic_maptext,
                        &mut dep_seq,
                        None,
                        Some(anim_ctx),
                        side_map,
                        glide_y,
                    );
                }
            }
            if let Some(ex) = extras {
                if !ex.extra_overlay_ops.is_empty() {
                    tmp_ops.extend(ex.extra_overlay_ops.iter().cloned());
                }
            }
            let ordered_dyn = order_grouped_ops(tmp_ops);
            // Compute root-anchor sort keys for dynamic ops so grouped ops merge atomically.
            compute_root_sort_keys(&ordered_dyn, &mut self.scratch_dynamic_keys);
            // Ensure dynamic & departing sprites' sheets are uploaded into the Mega-Atlas.
            for op in &ordered_dyn {
                if !op.icon.is_empty() && op.source.is_none() {
                    self.resolve_sheet_index(device, queue, assets, &op.icon);
                }
            }
            self.scratch_dynamic_ops = ordered_dyn;
        }

        // 7b. Rasterize active `maptext` ops (runechat, screentips, HUD counters) into Mega-Atlas
        //     at actual `output_target` texel density (capped <= 3x so HiDPI stays sharp without bloat).
        let target_sx = (self.output_target.width as f32) / logical.x.get().max(1.0);
        let target_sy = (self.output_target.height as f32) / logical.y.get().max(1.0);
        let maptext_dpr = target_sx.max(target_sy).clamp(1.0, 3.0);
        self.prepare_frame_maptext(device, queue, camera, now_ms, maptext_dpr);

        // 7c. Step BYOND sprite-based particle emitters & upload referenced particle sprites.
        let mut sprite_particles_active =
            self.prepare_frame_sprite_particles(device, queue, camera, assets, now_ms, time_ds);

        // 8. Gather optional synthetic GPU compute particle emitters (`extras.extra_emitters`).
        let emitters: Vec<ParticleEmitterDesc> = extras
            .map(|ex| ex.extra_emitters.clone())
            .unwrap_or_default();
        let has_gpu_compute_particles = !emitters.is_empty();
        let gi_enabled = settings.radiance_cascades;
        if !gi_enabled && self.radiance_cascades.is_some() {
            self.radiance_cascades = None;
        }
        let has_fog = self.cached_fog_grid.is_some();

        // 9. Decide whether this frame needs real multi-plane SS13 composition or 1-Draw-Call fast path
        //    BEFORE syncing `transient_pool`: multi-plane SS13 renders via `plane_targets`, so
        //    allocating `transient_pool` in multi-plane mode would waste 10–20 full-screen textures!
        let has_dynamic_groups_or_targets = self.scratch_dynamic_ops.iter().any(|op| {
            op.group_anchor
                || op.source.is_some()
                || op.target.is_some()
                || op.filters.as_ref().is_some_and(|f| !f.is_empty())
        });
        let needs_plane_pipeline = self.cached_view_pipeline
            && (self.cached_plane_masters.values().any(|pm| {
                pm.blend_mode >= 2
                    || pm.alpha < 0.999
                    || pm.color.is_some()
                    || !pm.filters.is_empty()
                    || pm.render_target.as_deref().is_some_and(|rt| rt.starts_with('*'))
            }) || self.cached_has_static_relays
                || self.cached_has_static_groups_or_targets
                || has_dynamic_groups_or_targets);
        let need_transient_pool = !needs_plane_pipeline && (gi_enabled || has_fog);

        // 10. Compile Render Graph ONLY when graph topology / viewport / feature flags change!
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
        let need_compile_graph = self.incoming_view_rev == 0
            || self.cached_graph_key.as_ref() != Some(&graph_key)
            || self.cached_compiled_graph.is_none();

        if need_compile_graph {
            let mut plane_specs = self.cached_plane_specs.clone();
            if !self.scratch_dynamic_ops.is_empty() {
                augment_plane_specs(&mut plane_specs, &self.scratch_dynamic_ops);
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

        let has_game_color_plate = needs_plane_pipeline && {
            let targets: HashMap<String, i32> = self
                .cached_plane_masters
                .values()
                .filter_map(|m| m.render_target.as_ref().map(|rt| (rt.clone(), m.plane_id)))
                .collect();
            targets
                .keys()
                .any(|t| is_game_color_plate(Some(t.as_str()), &targets))
        };
        // Split world vs HUD/screen sprites whenever world-only post FX (GI / GPU 2D DDA Fog)
        // are active and the game does not already isolate world rendering inside a paired
        // `*Game rendering plate` + `*Non-Game rendering plate` pair.
        let split_world_hud = (gi_enabled || has_fog) && !has_game_color_plate;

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
        );

        // 11b. Mid-frame Mega-Atlas eviction consistency guard:
        //      `queue.write_texture` flushes before this frame's render passes, so if a dynamic/sliced/
        //      maptext/particle upload evicted an atlas layer referenced by an earlier instance in
        //      `scratch_instances`, rebuild & re-pack once so the GPU NEVER samples overwritten pixels!
        let frame_evicted = self.mega_atlas.evictions() != evictions_after_static
            || self.mega_atlas.ephemeral_evictions() != eph_evictions_after_static;
        if frame_evicted {
            if self.has_stale_packed_instance() {
                self.prepared_static_dirty = true;
                self.rebuild_prepared_static(device, queue, assets, assets_rev);
                self.prepare_frame_maptext(device, queue, camera, now_ms, maptext_dpr);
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
                );
                // Hard safety net: if a single pathological frame's working set exceeded `max_layers`
                // even after retry, neutralize any evicted instance to the transparent fallback tile
                // rather than letting the GPU sample unrelated sprite texels from a reused layer.
                if self.neutralize_stale_packed_instances() {
                    self.prepared_static_dirty = true;
                }
            }
            if self.mega_atlas.evictions() != self.last_atlas_evictions {
                self.prepared_static_dirty = true;
            }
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
            particles.simulate(
                queue,
                encoder,
                &emitters,
                logical.raw(),
                cam_off.raw(),
                dt,
                (now_ms * 0.001) as f32,
            )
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
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.043,
                                g: 0.035,
                                b: 0.071,
                                a: 1.0,
                            }),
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

            match scene_slot_idx {
                Some(s) => BgTexKey::Transient(s),
                None => BgTexKey::Output,
            }
        };

        // ── Render Pass B: Optional 2D Radiance Cascades Global Illumination (single-pass fallback) ──
        if gi_enabled && !world_fx_applied {
            let rc_t0 = Instant::now();
            let extra_lights = extras.map_or(&[][..], |ex| &ex.extra_lights);
            let extra_occluders = extras.map_or(&[][..], |ex| &ex.extra_occluders);
            let grid = build_radiance_scene_grid(
                view,
                camera,
                extra_lights,
                extra_occluders,
                now_ms,
            );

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
            rc_pass.execute_with_scene(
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
            draw_calls += 1;
            scene_src_key = dst_key;
            rc_encode_ms = rc_t0.elapsed().as_secs_f32() * 1000.0;
        }

        // ── Render Pass C: Fast 2-Pass 2D DDA Fog-of-War (single-pass fallback, smooth sub-pixel eye!) ──
        if !world_fx_applied && self.cached_fog_grid.is_some() {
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
        }

        // 13. Flush all staged post & plane-color uniform slots in ONE single write_buffer each!
        if post_slot_cursor > 0 {
            let bytes = post_slot_cursor * (UNIFORM_SLOT_STRIDE as usize);
            queue.write_buffer(&self.post_buf, 0, &self.post_staging[..bytes]);
        }
        if color_slot_cursor > 0 {
            let bytes = color_slot_cursor * (UNIFORM_SLOT_STRIDE as usize);
            queue.write_buffer(&self.plane_color_buf, 0, &self.plane_color_staging[..bytes]);
        }

        // 14. Update static-frame skip cache signature & telemetry!
        if self.incoming_view_rev != 0
            && !frame_evicted
            && !self.prepared_static_dirty
            && !has_dynamic_work
            && !self.cached_has_view_particles
            && !self.sprite_particles.has_live_particles()
            && !extras_has_work
            && !camera.has_active_glides(now_ms)
        {
            let mut updated_sig = cur_frame_sig;
            updated_sig.atlas_rev = self.mega_atlas.revision();
            self.last_frame_sig = Some(updated_sig);
            self.last_dmi_frame_hash = dmi_frame_hash;
        } else {
            self.last_frame_sig = None;
        }

        let atlas_stats = self.mega_atlas.stats();
        let graph_stats = self
            .cached_compiled_graph
            .as_ref()
            .map(|g| g.stats.clone())
            .unwrap_or_default();
        let total_planes = self
            .scratch_planes_seen
            .len()
            .max(self.cached_plane_specs.len());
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
            render_graph: graph_stats,
            atlas_evictions: atlas_stats.evictions,
            mega_atlas: atlas_stats,
            frame_cache_hit: false,
        };
    }

    /// Partition `view` once per 20Hz revision into static pre-resolvable ops vs dynamic
    /// animated/flicked atoms, plane masters, maptext, particle anchors, and optional Fog-of-War grid.
    fn rebuild_view_partition(
        &mut self,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        fog_of_war: bool,
        cur_flick_rev: u64,
    ) {
        let cap = view.map_or(64, |v| v.atoms.len().saturating_mul(2) + v.screen.len());
        let mut static_ops: Vec<DrawOp> = Vec::with_capacity(cap);
        let mut maptext: Vec<MaptextOp> = Vec::new();
        let mut particle_anchors: Vec<ParticleAnchorEntry> = Vec::new();
        let mut dynamic_atoms: Vec<DynamicAtomEntry> = Vec::new();
        let mut base_masters: HashMap<i32, PlaneMasterInfo> = HashMap::new();
        let mut anim_masters: Vec<(i32, Arc<App>)> = Vec::new();
        let mut seq = 1u64;
        let mut has_view_particles = false;
        let view_pipeline = view.map_or(true, |v| v.pipeline);
        let side_map = match self.map_format {
            Some(fmt) => fmt == SIDE_MAP,
            None => view.is_some_and(infer_side_map),
        };
        self.cached_side_map = side_map;

        let fog_grid: Option<FogGrid> = if let Some(v) = view {
            for atom in &v.atoms {
                let start_ops_len = static_ops.len();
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
                    collect_nested_particle_anchors(
                        atom,
                        None,
                        seq,
                        side_map,
                        &mut particle_anchors,
                    );
                    if !particle_anchors.is_empty() {
                        has_view_particles = true;
                    }
                }
                let is_anim_dynamic = app_has_any_tracks(&atom.app)
                    || self.anim.has_flick_for(atom.id)
                    || self.anim.has_standalone_for(atom.id);
                let is_glide_dynamic = side_map && camera.has_vertical_glide(atom.id);
                if is_anim_dynamic || is_glide_dynamic {
                    let base_seq = seq;
                    seq += 1024;
                    dynamic_atoms.push(DynamicAtomEntry {
                        atom: atom.clone(),
                        abs: None,
                        base_seq,
                        glide_only: !is_anim_dynamic,
                    });
                } else {
                    flatten_atom_with_side_map(
                        atom,
                        &mut static_ops,
                        &mut maptext,
                        &mut seq,
                        None,
                        None,
                        side_map,
                    );
                    // Attach any newly collected particle anchors for this atom to its group if open.
                    if let Some(gid) = static_ops[start_ops_len..]
                        .iter()
                        .find(|o| o.group_anchor)
                        .and_then(|o| o.group)
                    {
                        for pa in particle_anchors.iter_mut().rev() {
                            if pa.atom_id == atom.id && pa.group.is_none() {
                                pa.group = Some(gid);
                            } else if pa.atom_id != atom.id {
                                break;
                            }
                        }
                    }
                }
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
                        PlaneMasterInfo {
                            plane_id,
                            alpha,
                            blend_mode,
                            color,
                            render_target,
                            filters,
                        },
                    );
                    if scr.app.an.as_ref().is_some_and(|t| !t.is_empty()) {
                        anim_masters.push((plane_id, Arc::clone(&scr.app)));
                    }

                    // Plane masters can host weather/visual holders in vis_contents / overlays / underlays.
                    let has_carrier = scr.app.o.as_ref().is_some_and(|l| !l.is_empty())
                        || scr.app.u.as_ref().is_some_and(|l| !l.is_empty())
                        || scr.app.particles.is_some();
                    if has_carrier {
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
                        for abs in parse_screen_positions(loc_spec, cols, rows) {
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
                            if carrier_dynamic {
                                let base_seq = seq;
                                seq += 1024;
                                dynamic_atoms.push(DynamicAtomEntry {
                                    atom: fake_atom,
                                    abs: Some(abs),
                                    base_seq,
                                    glide_only: false,
                                });
                            } else {
                                flatten_atom_with_side_map(
                                    &fake_atom,
                                    &mut static_ops,
                                    &mut maptext,
                                    &mut seq,
                                    Some(abs),
                                    None,
                                    false,
                                );
                            }
                        }
                    }
                    continue;
                }

                let positions = parse_screen_positions(&scr.screen_loc, cols, rows);
                if positions.is_empty() {
                    continue;
                }
                // P0 FIX: Server omits `"p"` when `plane == 0` (`server/src/appearance.rs:1161-1168`).
                // Keep omitted `p` at BYOND default plane 0 instead of hijacking to HUD_PLANE (40)!
                let screen_app = Arc::clone(&scr.app);
                let is_dynamic = app_has_any_tracks(&screen_app)
                    || self.anim.has_flick_for(scr.id)
                    || self.anim.has_standalone_for(scr.id);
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
                    if is_dynamic {
                        let base_seq = seq;
                        seq += 1024;
                        dynamic_atoms.push(DynamicAtomEntry {
                            atom: fake_atom,
                            abs: Some(abs),
                            base_seq,
                            glide_only: false,
                        });
                    } else {
                        flatten_atom_with_side_map(
                            &fake_atom,
                            &mut static_ops,
                            &mut maptext,
                            &mut seq,
                            Some(abs),
                            None,
                            false,
                        );
                    }
                }
            }

            if fog_of_war && !is_full_xray(v.sight_flags) {
                build_fog_grid(
                    v.sight_shade.as_deref(),
                    v.sight_opaque.as_deref(),
                    v.sight_turf_opaque.as_deref(),
                    v.rx,
                    v.ry,
                )
            } else {
                None
            }
        } else {
            None
        };

        self.cached_sight_flags = view.map_or(0, |v| v.sight_flags);

        let ordered_static = order_grouped_ops(static_ops);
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
        self.prepared_static_dirty = true;
        self.scratch_plane_items.clear();
        self.cached_graph_key = None;
        self.last_frame_sig = None;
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
        let idx = self.resolved_sheets.len();
        self.resolved_sheets.push(ResolvedSheet {
            width: sheet.width,
            height: sheet.height,
            meta: sheet.meta.clone(),
            region,
            region_gen,
            sliced,
        });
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
            let cell_key = format!("{icon}#cell:{slot}");
            let sub_reg = if let Some(hit) = self.mega_atlas.get_region(&cell_key, self.frame_id) {
                hit
            } else {
                let sheet = assets.get_or_request(icon)?;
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
            let sub_gen = self.mega_atlas.layer_generation(sub_reg.layer);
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
    fn prepare_frame_maptext(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &CameraFollow,
        now_ms: f64,
        dpr: f32,
    ) {
        self.scratch_ready_maptext.clear();
        let ephemeral_cap = if self.memory_tier == GpuMemoryTier::Low {
            256
        } else {
            512
        };
        self.mega_atlas
            .prune_ephemeral_maptext(ephemeral_cap, self.frame_id);
        let total = self.cached_static_maptext.len() + self.scratch_dynamic_maptext.len();
        if total == 0 {
            return;
        }
        let tile = crate::scene::TILE_LOGICAL.get();
        let cam_off = camera.camera_offset_at(now_ms, self.anim.world_time());
        let motion = self.raster_motion(cam_off);
        let origin_x = camera.cx - camera.rx;
        let origin_y = camera.cy - camera.ry;
        let texel_sx = (self.output_target.width as f32) / self.last_logical_size[0].max(1.0);
        let texel_sy = (self.output_target.height as f32) / self.last_logical_size[1].max(1.0);

        let all_mt: Vec<MaptextOp> = self
            .cached_static_maptext
            .iter()
            .chain(self.scratch_dynamic_maptext.iter())
            .cloned()
            .collect();

        for mt in all_mt {
            if mt.alpha <= 0.0 || mt.html.trim().is_empty() {
                continue;
            }
            let Some(raster) = self.maptext.rasterize(&mt.html, mt.w, mt.h, dpr) else {
                continue;
            };
            let region = self.mega_atlas.ensure_uploaded(
                device,
                queue,
                &self.atlas_tex_bgl,
                &self.nearest_sampler,
                &self.linear_sampler,
                &raster.atlas_key,
                raster.width,
                raster.height,
                &raster.rgba,
                self.frame_id,
            );
            let atlas_gen = self.mega_atlas.layer_generation(region.layer);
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
            self.scratch_ready_maptext.push(ReadyMaptextQuad {
                plane: mt.plane,
                group: mt.group,
                sort_key: OpSortKey {
                    plane: mt.plane,
                    layer: mt.layer,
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
                    pa.spec.clone(),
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
            let Some((dims, quads)) = self.sprite_particles.step_and_emit_with_camera(
                atom_id,
                &spec,
                now_ms,
                owner_tr,
                anchor_world_cam,
            ) else {
                continue;
            };
            if quads.is_empty() {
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
                sub: sub + 2e-6,
                screen: abs.is_some(),
                side_y,
                side_row,
                seq: seq.saturating_add(2),
            };

            for q in quads {
                let resolved = if q.icon == FALLBACK_PARTICLE_DOT_KEY {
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
        self.sprite_particles.end_frame_prune();
        self.sprite_particles.active_particle_count()
    }

    /// Pre-resolve all static `DrawOp`s into a cache-friendly flat table (`prepared_static_ops`),
    /// preserving `KEEP_TOGETHER` / filtered `GroupAnchor`s, single-sprite `*` targets, and relays.
    fn rebuild_prepared_static(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        assets_rev: u64,
    ) {
        use std::fmt::Write as _;

        // Only Mega-Atlas LRU layer evictions invalidate existing `AtlasRegion` indices.
        // Normal `assets_rev` increments during streaming HTTP downloads ONLY add new sheets;
        // explicit hot-reload invalidations go through `invalidate_assets()`, which already
        // clears `mega_atlas`, `filter_icon_textures`, and `cached_post_bgs`. Avoiding wholesale
        // clears on every streaming download eliminates 300+ redundant DX12 rebuilds!
        if self.mega_atlas.evictions() != self.last_atlas_evictions {
            self.icon_to_sheet.clear();
            self.resolved_sheets.clear();
            self.fallback_particle_dot_uploaded = false;
        }

        let ops_len = self.cached_static_ops.len();
        // Prefetch any filter `icon=` masks once before sheet uploads.
        for i in 0..ops_len {
            if let Some(filters) = &self.cached_static_ops[i].filters {
                for f in filters {
                    if let Some(ficon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                        let _ = assets.get_or_request(ficon);
                    }
                }
            }
        }

        let mut static_keys = Vec::with_capacity(ops_len);
        compute_root_sort_keys(&self.cached_static_ops, &mut static_keys);
        let mut cell_key_buf = String::with_capacity(96);

        let mut finalized_cleanly = false;
        let mut layers_seen: u64 = 0;

        for attempt in 0..3u8 {
            // Phase A: Pre-touch all already-resident non-sliced sheets referenced by the NEW view
            // BEFORE any new upload runs, so visible layers have `last_used_frame == self.frame_id`
            // and off-screen layers from older frames are evicted first.
            for op in &self.cached_static_ops {
                if (op.alpha <= 0.0 && !op.group_anchor)
                    || op.icon.is_empty()
                    || op.source.is_some()
                {
                    continue;
                }
                let _ = self.mega_atlas.get_region(&op.icon, self.frame_id);
            }
            for entry in &self.cached_dynamic_atoms {
                if let Some(icon) = entry.atom.app.i.as_deref() {
                    if !icon.is_empty() {
                        let _ = self.mega_atlas.get_region(icon, self.frame_id);
                    }
                }
            }

            let evictions_before_pass = self.mega_atlas.evictions();

            // Phase B: Resolve/verify every unique icon referenced by static ops (including `*`
            // sprite targets and group anchors for exact pivot sizing).
            let mut checked_sheets: Vec<bool> = vec![false; self.resolved_sheets.len()];
            for i in 0..ops_len {
                let (need, icon_opt) = {
                    let op = &self.cached_static_ops[i];
                    if !(op.group_anchor || op.alpha > 0.0)
                        || op.icon.is_empty()
                        || op.source.is_some()
                    {
                        (false, None)
                    } else if let Some(&sheet_idx) = self.icon_to_sheet.get(&op.icon) {
                        if checked_sheets.get(sheet_idx).copied().unwrap_or(false) {
                            (false, None)
                        } else {
                            (true, Some(op.icon.clone()))
                        }
                    } else {
                        (true, Some(op.icon.clone()))
                    }
                };
                if need {
                    if let Some(icon) = icon_opt {
                        if let Some(idx) = self.resolve_sheet_index(device, queue, assets, &icon) {
                            if idx >= checked_sheets.len() {
                                checked_sheets.resize(idx + 1, false);
                            }
                            checked_sheets[idx] = true;
                        }
                    }
                }
            }

            // Phase C: Pre-touch all already-resident single-frame static sliced cells BEFORE
            // `ensure_uploaded_subrect` uploads any missing cells in Phase D!
            for op in &self.cached_static_ops {
                if op.alpha <= 0.0 || op.group_anchor || op.source.is_some() || op.icon.is_empty() {
                    continue;
                }
                let Some(&sheet_idx) = self.icon_to_sheet.get(&op.icon) else {
                    continue;
                };
                let entry = &self.resolved_sheets[sheet_idx];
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

            // Phase D: Bake static ops into `prepared_static_ops`, recording each op's exact
            // `atlas_gen` captured at region-resolution time.
            self.prepared_static_ops.clear();
            self.prepared_static_ops.reserve(ops_len);
            self.prepared_dmi_anim_indices.clear();
            layers_seen = 0;
            let fallback_region = self.mega_atlas.fallback_region();
            let fallback_gen = self.mega_atlas.layer_generation(fallback_region.layer);

            for (i, op) in self.cached_static_ops.iter().enumerate() {
                if op.alpha <= 0.0 && !op.group_anchor {
                    continue;
                }
                let sort_key = static_keys[i];
                if op.group_anchor {
                    let Some(gid) = op.group else {
                        continue;
                    };
                    let composed_cm = if op.colors.is_empty() {
                        None
                    } else {
                        let parsed: Vec<ColorMatrix> =
                            op.colors.iter().filter_map(parse_color).collect();
                        (!parsed.is_empty()).then(|| {
                            ColorMatrixGpu::from_byond_matrix(&compose_color_matrices(&parsed))
                        })
                    };
                    let icon_size = if !op.icon.is_empty() {
                        self.lookup_icon_cell_size(&op.icon)
                    } else {
                        None
                    };
                    self.prepared_static_ops.push(PreparedStaticOp {
                        plane: op.plane,
                        sort_key,
                        kind: PreparedStaticKind::GroupAnchor {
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
                            composed_cm,
                            transform: op.transform,
                            filters: op.filters.clone().unwrap_or_default(),
                            target: op.target.clone(),
                            icon_size,
                        },
                    });
                    continue;
                }
                if let Some(rs) = &op.source {
                    let composed_cm = if op.colors.is_empty() {
                        None
                    } else {
                        let parsed: Vec<ColorMatrix> =
                            op.colors.iter().filter_map(parse_color).collect();
                        (!parsed.is_empty()).then(|| {
                            ColorMatrixGpu::from_byond_matrix(&compose_color_matrices(&parsed))
                        })
                    };
                    self.prepared_static_ops.push(PreparedStaticOp {
                        plane: op.plane,
                        sort_key,
                        kind: PreparedStaticKind::Relay {
                            id: op.id,
                            tx: op.tx,
                            ty: op.ty,
                            px: op.px,
                            py: op.py,
                            abs: op.abs,
                            source_target: rs.clone(),
                            blend: op.blend,
                            alpha: op.alpha,
                            composed_cm,
                            transform: op.transform,
                            group: op.group,
                        },
                    });
                    continue;
                }
                if op.icon.is_empty() {
                    continue;
                }

                let mut has_movement_state = false;
                let mut has_finite_loop = false;
                let Some(&sheet_idx) = self.icon_to_sheet.get(&op.icon) else {
                    // Icon is either failed or still being fetched over HTTP (the prefetch loop
                    // above already called `resolve_sheet_index` -> `assets.get_or_request`).
                    // Skip drawing until loaded (`assets.revision()` triggers rebuild) instead of
                    // painting an opaque placeholder square over live tiles.
                    continue;
                };
                let (sw, sh, region, region_gen, sliced_sheet, has_states, icon_w, icon_h, st_opt) = {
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
                        has_movement_state = entry
                            .meta
                            .states
                            .contains_key(&format!("\0move\0{}", op.state));
                        let Some(st) = lookup_state(&entry.meta, &op.state, false) else {
                            // BYOND missing icon_state on a DMI with declared states draws nothing!
                            continue;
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
                            Some(st.clone()),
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
                    let st = st_opt.unwrap();
                    has_finite_loop = st.loop_count > 0;
                    let cols = (sw / icon_w).max(1) as usize;
                    let dir_slot = dir_to_slot(op.dir, st.dirs);
                    if sliced_sheet {
                        if st.frames <= 1 && !has_movement_state && !has_finite_loop {
                            // Bake single-frame static cell from huge/sparse DMI sheet directly into
                            // Mega-Atlas once per view revision — zero per-frame lookup overhead!
                            let slot = st.first_frame + dir_slot;
                            let col = (slot % cols) as u32;
                            let row = (slot / cols) as u32;
                            cell_key_buf.clear();
                            let _ = write!(&mut cell_key_buf, "{}#cell:{slot}", op.icon);
                            let baked = if let Some(hit) =
                                self.mega_atlas.get_region(&cell_key_buf, self.frame_id)
                            {
                                Some(hit)
                            } else if let Some(sheet) = assets.get_or_request(&op.icon) {
                                Some(self.mega_atlas.ensure_uploaded_subrect(
                                    device,
                                    queue,
                                    &self.atlas_tex_bgl,
                                    &self.nearest_sampler,
                                    &self.linear_sampler,
                                    &cell_key_buf,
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
                            // Animated/movement cell from huge sheet resolved per-frame via `ensure_uploaded_subrect`.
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
                    } else if st.frames <= 1 {
                        let slot = st.first_frame + dir_slot;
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
                        let n = st.frames;
                        let seq_len = if st.rewind && n > 2 { 2 * n - 2 } else { n };
                        let mut total_delay = 0.0f64;
                        for k in 0..seq_len {
                            let fi = if k < n { k } else { 2 * n - 2 - k };
                            total_delay += f64::from(
                                st.delays.get(fi).copied().unwrap_or(1.0).max(0.1),
                            );
                        }
                        let anim = PreparedDmiAnim {
                            sheet_w: sw as f32,
                            sheet_h: sh as f32,
                            icon_w,
                            icon_h,
                            cols,
                            first_frame: st.first_frame,
                            dirs: st.dirs,
                            dir_slot,
                            frames: st.frames,
                            rewind: st.rewind,
                            loop_count: st.loop_count,
                            delays: st.delays.clone(),
                            total_delay,
                            region,
                        };
                        let uv0 = anim.uv_at(0.0, None);
                        (
                            region.layer,
                            region_gen,
                            uv0,
                            [icon_w as f32, icon_h as f32],
                            Some(Box::new(anim)),
                        )
                    }
                };

                if atlas_layer < 64 && !oversized_sheet {
                    layers_seen |= 1u64 << atlas_layer;
                }
                let [a, b, c, d, e, f] = op.transform.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
                let (tint_rgba, color_matrix) = prebake_sprite_color(&op.colors);
                let out_idx = self.prepared_static_ops.len();
                if dmi_anim.is_some() || oversized_sheet || has_movement_state || has_finite_loop {
                    self.prepared_dmi_anim_indices.push(out_idx);
                }
                self.prepared_static_ops.push(PreparedStaticOp {
                    plane: op.plane,
                    sort_key,
                    kind: PreparedStaticKind::Sprite {
                        id: op.id,
                        icon: op.icon.clone(),
                        state: op.state.clone(),
                        dir: op.dir,
                        tx: op.tx,
                        ty: op.ty,
                        px: op.px,
                        py: op.py,
                        abs: op.abs,
                        affine_abcd: [a, b, d, e],
                        affine_cf: [c, f],
                        tint_rgba,
                        color_matrix,
                        atlas_layer,
                        atlas_gen,
                        static_uv,
                        size,
                        alpha_bits: op.alpha.clamp(0.0, 1.0).to_bits(),
                        blend_bucket: blend_mode_pipeline_index(op.blend),
                        group: op.group,
                        target: op.target.clone(),
                        dmi_anim,
                        has_movement_state,
                        has_finite_loop,
                        oversized_sheet,
                    },
                });
            }

            // Phase E: Verify NO baked static op points to a layer evicted during Phase B or Phase D
            // (e.g., an `ensure_uploaded_subrect` eviction invalidating an earlier base sheet or cell!).
            let evictions_after_pass = self.mega_atlas.evictions();
            if evictions_after_pass != evictions_before_pass {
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
                        self.icon_to_sheet.clear();
                        self.resolved_sheets.clear();
                        self.fallback_particle_dot_uploaded = false;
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

        self.prepared_used_layers.clear();
        for bit in 0..64u32 {
            if (layers_seen & (1u64 << bit)) != 0 {
                self.prepared_used_layers.push(bit);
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
            let mut updated = base.clone();
            if let Some(sampled) = sample_app_at(app, world_time) {
                if let Some(a) = sampled.alpha {
                    updated.alpha = (a / 255.0).clamp(0.0, 1.0);
                }
                if let Some(sc) = &sampled.color {
                    let wc = sampled_color_to_wire(sc);
                    updated.color = parse_color(&wc);
                }
            }
            self.cached_plane_masters.insert(*plane_id, updated);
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
        let mut grouped_mt: HashMap<u64, Vec<ReadyMaptextQuad>> = HashMap::new();
        let mut grouped_pt: HashMap<u64, Vec<ReadyParticleQuad>> = HashMap::new();
        let mut ungrouped_extras: Vec<UngroupedExtra> = Vec::new();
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

        // Departing smooth-camera edge atoms were already flattened, sheet-indexed, and
        // merged into `self.scratch_dynamic_ops` (+ maptext) in step 7 above.
        let dyn_ops_vec = std::mem::take(&mut self.scratch_dynamic_ops);
        let dyn_keys_vec = std::mem::take(&mut self.scratch_dynamic_keys);
        let dyn_ops_slice: &[DrawOp] = &dyn_ops_vec;
        let dyn_keys_slice: &[OpSortKey] = &dyn_keys_vec;

        // Active nested `KEEP_TOGETHER` / filtered group stack.
        struct OpenGroupFrame {
            gid: u64,
            plane: i32,
            star_shift: [f32; 2],
            group_translate: [f32; 2],
            group: PlaneGroupItem,
        }
        let mut group_stack: Vec<OpenGroupFrame> = Vec::new();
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
                        let cm_index = if let Some(cm) = mt.color_matrix {
                            let ci = cms.len() as u32;
                            cms.push(cm);
                            ci + 1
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
                let dst_items: &mut Vec<PlaneDrawItem> = if let Some(parent) = stack.last_mut() {
                    &mut parent.group.items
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
                        && !self.cached_plane_masters.get(&pl).is_some_and(|m| {
                            m.blend_mode >= 2
                                || m.render_target.is_some()
                                || !m.filters.is_empty()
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
                        if let Some(top) = group_stack.last_mut() {
                            top.group.items.push(PlaneDrawItem::Group(Box::new(wrap)));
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
        let compute_pos = |id: u64, tx: i32, ty: i32, px: f32, py: f32, abs: Option<[f32; 2]>| -> [f32; 2] {
            if let Some([ax, ay]) = abs {
                [ax + px, ay + py]
            } else {
                let [gx, gy] = motion.offset(camera, id, now_ms);
                [
                    ((tx - origin_x) as f32) * tile + px + gx,
                    ((ty - origin_y) as f32) * tile + py + gy,
                ]
            }
        };

        // 3-way depth-ordered merge: static prepared ops + dynamic ops + ungrouped maptext/particles!
        // Note: We clone nothing in the hot static-only path by indexing `self.prepared_static_ops` directly.
        let s_len = self.prepared_static_ops.len();
        let d_len = dyn_ops_slice.len();
        let e_len = ungrouped_extras.len();
        let mut si = 0usize;
        let mut di = 0usize;
        let mut ei = 0usize;

        while si < s_len || di < d_len || ei < e_len {
            // Choose smallest sort_key among the 3 streams (static <= dynamic <= extra).
            let pick: u8 = {
                let sk = (si < s_len).then(|| self.prepared_static_ops[si].sort_key);
                let dk = (di < d_len).then(|| dyn_keys_slice[di]);
                let ek = (ei < e_len).then(|| ungrouped_extras[ei].sort_key());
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
                    let plane = self.prepared_static_ops[si].plane;
                    // Handle GroupAnchor, Relay, or Sprite from `prepared_static_ops[si]`.
                    let op_tag = match &self.prepared_static_ops[si].kind {
                        PreparedStaticKind::GroupAnchor { .. } => 0u8,
                        PreparedStaticKind::Relay { .. } => 1u8,
                        PreparedStaticKind::Sprite { .. } => 2u8,
                    };
                    match op_tag {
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
                                            composed_cm: *composed_cm,
                                            transform: baked_transform,
                                            pivot: [
                                                origin_xy[0] + half[0],
                                                origin_xy[1] + half[1],
                                            ],
                                            filters: filters.clone(),
                                            target: target.clone(),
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
                                        source_target.clone(),
                                        *blend,
                                        *alpha,
                                        *composed_cm,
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
                                    *color_matrix,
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
                                if is_star_standalone && !needs_plane_pipeline {
                                    si += 1;
                                    continue;
                                }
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
                                    let ci = self.scratch_cms.len() as u32;
                                    self.scratch_cms.push(cm);
                                    ci + 1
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
                                    target_opt,
                                    [sx, sy],
                                    size,
                                    abs.is_some()
                                );
                            }
                        }
                    }
                    si += 1;
                }
                1 => {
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
                                let composed_cm = if op.colors.is_empty() {
                                    None
                                } else {
                                    let parsed: Vec<ColorMatrix> =
                                        op.colors.iter().filter_map(parse_color).collect();
                                    (!parsed.is_empty()).then(|| {
                                        ColorMatrixGpu::from_byond_matrix(&compose_color_matrices(
                                            &parsed,
                                        ))
                                    })
                                };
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
                                let composed_cm = if op.colors.is_empty() {
                                    None
                                } else {
                                    let parsed: Vec<ColorMatrix> =
                                        op.colors.iter().filter_map(parse_color).collect();
                                    (!parsed.is_empty()).then(|| {
                                        ColorMatrixGpu::from_byond_matrix(&compose_color_matrices(
                                            &parsed,
                                        ))
                                    })
                                };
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
                    di += 1;
                }
                _ => {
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
                            let cm_index = if let Some(cm) = mt.color_matrix {
                                let ci = self.scratch_cms.len() as u32;
                                self.scratch_cms.push(cm);
                                ci + 1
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
                    ei += 1;
                }
            }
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
        for (_, mts) in grouped_mt {
            for mt in mts {
                let cm_index = if let Some(cm) = mt.color_matrix {
                    let ci = self.scratch_cms.len() as u32;
                    self.scratch_cms.push(cm);
                    ci + 1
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
        for (_, pts) in grouped_pt {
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
        let _ = fallback_region;
        self.last_frame_used_layers_mask = frame_layers_mask;
        self.scratch_dynamic_ops = dyn_ops_vec;
        self.scratch_dynamic_keys = dyn_keys_vec;
        self.dmi_timelines.end_frame_prune();
    }

    #[inline]
    fn stage_post_slot(&mut self, cursor: &mut usize, uniform: PostUniformRaw) -> u32 {
        let slot = (*cursor).min(MAX_POST_SLOTS - 1);
        *cursor = (*cursor + 1).min(MAX_POST_SLOTS);
        let byte_offset = slot * (UNIFORM_SLOT_STRIDE as usize);
        let src = bytemuck::bytes_of(&uniform);
        self.post_staging[byte_offset..byte_offset + src.len()].copy_from_slice(src);
        byte_offset as u32
    }

    #[inline]
    fn stage_plane_color_slot(&mut self, cursor: &mut usize, cm: ColorMatrixGpu) -> u32 {
        let slot = (*cursor).min(MAX_PLANE_COLOR_SLOTS - 1);
        *cursor = (*cursor + 1).min(MAX_PLANE_COLOR_SLOTS);
        let byte_offset = slot * (UNIFORM_SLOT_STRIDE as usize);
        let src = bytemuck::bytes_of(&cm);
        self.plane_color_staging[byte_offset..byte_offset + src.len()].copy_from_slice(src);
        byte_offset as u32
    }

    #[inline]
    fn stage_color_filter_slot(&mut self, cursor: &mut usize, u: ColorFilterUniformRaw) -> u32 {
        let slot = (*cursor).min(MAX_PLANE_COLOR_SLOTS - 1);
        *cursor = (*cursor + 1).min(MAX_PLANE_COLOR_SLOTS);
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
                .map_or(&self.output_target.view, |(_, _, v, _, _)| v),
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

    /// Ensure a cached `post_bgl` BindGroup exists for `(src, aux)` using nearest sampling.
    #[inline]
    fn ensure_post_bg(&mut self, device: &wgpu::Device, src: BgTexKey, aux: BgTexKey) {
        if self.cached_post_bgs.contains_key(&(src, aux)) {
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
        self.cached_post_bgs.insert((src, aux), bg);
    }

    /// Ensure a cached `post_bgl` BindGroup exists for `(src, aux)` using bilinear sampling.
    #[inline]
    fn ensure_post_bg_linear(&mut self, device: &wgpu::Device, src: BgTexKey, aux: BgTexKey) {
        if self.cached_post_linear_bgs.contains_key(&(src, aux)) {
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
        self.cached_post_linear_bgs.insert((src, aux), bg);
    }

    /// Ensure a cached `plane_color_bgl` BindGroup exists for `src`.
    #[inline]
    fn ensure_plane_color_bg(&mut self, device: &wgpu::Device, src: BgTexKey) {
        if self.cached_plane_color_bgs.contains_key(&src) {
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
        self.cached_plane_color_bgs.insert(src, bg);
    }

    /// Ensure a cached `color_filter_bgl` BindGroup exists for `src` (`fs_color_filter` with space).
    #[inline]
    fn ensure_color_filter_bg(&mut self, device: &wgpu::Device, src: BgTexKey) {
        if self.cached_color_filter_bgs.contains_key(&src) {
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
        self.cached_color_filter_bgs.insert(src, bg);
    }

    /// Upload a BYOND filter `icon=` image (used by `alpha`, `displace`, `layer` filters) to a
    /// dedicated premultiplied 2D texture and return `(BgTexKey::FilterIcon(idx), [w, h])`.
    fn ensure_filter_icon_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetManager,
        icon: &str,
    ) -> Option<(BgTexKey, [f32; 2])> {
        if let Some(&idx) = self.filter_icon_map.get(icon) {
            let (_, _, _, w, h) = &self.filter_icon_textures[idx];
            return Some((BgTexKey::FilterIcon(idx), [*w as f32, *h as f32]));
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
        let idx = self.filter_icon_textures.len();
        self.filter_icon_textures
            .push((icon.to_string(), tex, view, w, h));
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

    /// Read back the current GPU-rendered offscreen viewport texture into tightly-packed RGBA8 bytes.
    pub fn readback_output_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let w = self.output_target.width;
        let h = self.output_target.height;
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buf_size = u64::from(padded_bpr) * u64::from(h);

        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dmrun_screenshot_staging"),
            size: buf_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("dmrun_screenshot_copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output_target.texture,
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
        queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("screenshot channel closed: {e}"))?
            .map_err(|e| format!("screenshot map_async failed: {e:?}"))?;

        let mapped = slice.get_mapped_range();
        let mut pixels = vec![0u8; (unpadded_bpr * h) as usize];
        for row in 0..h as usize {
            let src_start = row * padded_bpr as usize;
            let dst_start = row * unpadded_bpr as usize;
            pixels[dst_start..dst_start + unpadded_bpr as usize]
                .copy_from_slice(&mapped[src_start..src_start + unpadded_bpr as usize]);
        }
        drop(mapped);
        staging.unmap();
        Ok((w, h, pixels))
    }

    /// Returns `true` if the non-blocking async readback ring has capacity for another frame.
    /// When `false`, all staging slots are in flight on the GPU (automatic backpressure).
    pub fn has_idle_readback_slot(&self) -> bool {
        self.async_readback
            .as_ref()
            .is_none_or(AsyncReadbackRing::has_idle_slot)
    }

    /// Returns `true` when at least one async GPU->CPU readback copy is still in flight.
    pub fn has_pending_readback(&self) -> bool {
        self.async_readback
            .as_ref()
            .is_some_and(AsyncReadbackRing::has_pending)
    }

    /// Encode a `copy_texture_to_buffer` of `output_target` onto an existing render
    /// `CommandEncoder` using a persistent staging buffer from the async ring.
    /// Call `begin_async_readback_map(slot)` immediately after `queue.submit(...)`.
    pub fn encode_async_readback(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Option<usize> {
        let w = self.output_target.width;
        let h = self.output_target.height;
        if w == 0 || h == 0 {
            return None;
        }
        let ring = self
            .async_readback
            .get_or_insert_with(AsyncReadbackRing::new);
        let idx = ring.acquire_idle_slot(device, w, h)?;
        ring.next_seq = ring.next_seq.wrapping_add(1).max(1);
        let seq = ring.next_seq;
        let slot = &mut ring.slots[idx];
        slot.seq = seq;
        slot.ready.store(false, AtomicOrdering::Release);
        slot.failed.store(false, AtomicOrdering::Release);
        slot.state = AsyncReadbackSlotState::Queued;

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output_target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(slot.padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        Some(idx)
    }

    /// Initiate non-blocking `map_async(Read)` for a slot returned by `encode_async_readback`
    /// right after submitting the command encoder to `queue`.
    pub fn begin_async_readback_map(&mut self, slot_idx: usize) {
        let Some(ring) = self.async_readback.as_mut() else {
            return;
        };
        let Some(slot) = ring.slots.get_mut(slot_idx) else {
            return;
        };
        if slot.state != AsyncReadbackSlotState::Queued {
            return;
        }
        slot.state = AsyncReadbackSlotState::Pending;
        let ready = Arc::clone(&slot.ready);
        let failed = Arc::clone(&slot.failed);
        slot.buffer.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            if res.is_err() {
                failed.store(true, AtomicOrdering::Release);
            }
            ready.store(true, AtomicOrdering::Release);
        });
    }

    /// Non-blocking poll for completed async readback frames. Invokes `on_frame` at most once
    /// with the newest completed `(width, height, padded_bpr, rgba_bytes)` slice directly from
    /// mapped staging memory (zero intermediate `Vec` allocation), unmapping and recycling all
    /// completed slots.
    pub fn poll_async_readback_with<F>(
        &mut self,
        device: &wgpu::Device,
        mut on_frame: F,
    ) -> bool
    where
        F: FnMut(u32, u32, u32, &[u8]),
    {
        let Some(ring) = self.async_readback.as_mut() else {
            return false;
        };
        if !ring.has_pending() {
            return false;
        }
        device.poll(wgpu::Maintain::Poll);

        let mut newest_idx: Option<usize> = None;
        let mut newest_seq: u64 = ring.last_delivered_seq;
        for (i, slot) in ring.slots.iter().enumerate() {
            if slot.state == AsyncReadbackSlotState::Pending
                && slot.ready.load(AtomicOrdering::Acquire)
                && !slot.failed.load(AtomicOrdering::Acquire)
                && slot.seq > newest_seq
            {
                newest_seq = slot.seq;
                newest_idx = Some(i);
            }
        }

        let mut delivered = false;
        for (i, slot) in ring.slots.iter_mut().enumerate() {
            if slot.state != AsyncReadbackSlotState::Pending
                || !slot.ready.load(AtomicOrdering::Acquire)
            {
                continue;
            }
            let ok = !slot.failed.load(AtomicOrdering::Acquire);
            if ok {
                // A mapping that became ready after the selection pass belongs
                // to the next poll. Never recycle an undelivered newer frame.
                if slot.seq > newest_seq {
                    continue;
                }
                if newest_idx == Some(i) {
                    let mapped = slot.buffer.slice(..).get_mapped_range();
                    on_frame(slot.width, slot.height, slot.padded_bpr, &mapped);
                    drop(mapped);
                    ring.last_delivered_seq = slot.seq;
                    delivered = true;
                }
                slot.buffer.unmap();
            }
            slot.ready.store(false, AtomicOrdering::Release);
            slot.failed.store(false, AtomicOrdering::Release);
            slot.state = AsyncReadbackSlotState::Idle;
        }
        delivered
    }

    /// Capture the current GPU-rendered offscreen viewport texture directly to a PNG file.
    pub fn capture_output_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &Path,
    ) -> Result<(u32, u32), String> {
        let (w, h, pixels) = self.readback_output_rgba(device, queue)?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create screenshot directory: {e}"))?;
        }
        let img = image::RgbaImage::from_raw(w, h, pixels)
            .ok_or_else(|| "failed to construct RgbaImage from GPU readback".to_string())?;
        img.save_with_format(path, image::ImageFormat::Png)
            .map_err(|e| format!("failed to save screenshot PNG {}: {e}", path.display()))?;
        Ok((w, h))
    }

    fn ensure_plane_targets(&mut self, device: &wgpu::Device, count: usize) {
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
                self.cached_post_bgs.clear();
                self.cached_post_linear_bgs.clear();
                self.cached_plane_color_bgs.clear();
                self.cached_color_filter_bgs.clear();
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

    /// Execute the real SS13 multi-plane + `KEEP_TOGETHER` group + 14-filter composition DAG
    /// (`PLANE_MASTER`, `BLEND_MULTIPLY`/`ADD`/`SUBTRACT`/`INSET`, `*` plane & sprite render targets,
    /// positioned/transformed `render_source` relays, and all 14 BYOND filters on BOTH planes and
    /// sprite groups) using cached BindGroups, hardware ROP blending, and disjoint depth-indexed
    /// scratch pools!
    ///
    /// When Radiance Cascades 2D GI or GPU 2D DDA Fog-of-War is enabled, both passes execute
    /// strictly on the **WORLD** plate (`*Game rendering plate` on tg/NovaSector, or all non-HUD
    /// planes on custom worlds) BEFORE HUD / screen overlays are composited onto `output_target`.
    #[allow(clippy::too_many_arguments)]
    fn execute_multi_plane_ss13(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        logical_size: [f32; 2],
        now_ms: f64,
        extras: Option<&SceneExtras>,
        use_linear: bool,
        gi_enabled: bool,
        has_fog: bool,
        gpu_particles_active: u32,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) -> (BgTexKey, bool, f32, bool) {
        // 1. Reuse scratch maps/sets to construct the plane + sprite-target DAG.
        let mut mp = std::mem::take(&mut self.mp_scratch);
        mp.target_to_plane.clear();
        mp.all_planes.clear();
        mp.deps_of.clear();
        mp.live.clear();
        mp.bfs.clear();
        mp.referenced_targets.clear();
        mp.in_deg.clear();
        mp.rev_adj.clear();
        mp.ready.clear();
        mp.order.clear();
        mp.placed.clear();
        mp.target_slot_map.clear();
        mp.rendered_nonempty.clear();
        mp.named_target_slots.clear();
        mp.named_target_origins.clear();
        mp.sprite_target_names.clear();
        mp.referenced_source_names.clear();
        mp.sprite_target_slots.clear();
        mp.rendered_sprite_targets.clear();

        for pm in self.cached_plane_masters.values() {
            if let Some(rt) = &pm.render_target {
                mp.target_to_plane.insert(rt.clone(), pm.plane_id);
            }
        }

        let mut max_depth = 0usize;
        for (&pid, items) in &self.scratch_plane_items {
            if !items.is_empty() {
                mp.all_planes.insert(pid);
                max_depth = max_depth.max(max_group_depth(items));
                collect_sprite_targets_in_items(
                    pid,
                    items,
                    &mut mp.target_to_plane,
                    &mut mp.sprite_target_names,
                );
            }
        }
        mp.all_planes.extend(self.cached_plane_masters.keys().copied());

        for &pid in &mp.all_planes {
            let mut deps = Vec::new();
            if let Some(items) = self.scratch_plane_items.get(&pid) {
                collect_item_source_deps(pid, items, &mp.target_to_plane, &mut deps);
            }
            if let Some(pm) = self.cached_plane_masters.get(&pid) {
                for f in &pm.filters {
                    if let Some(rs) = &f.render_source {
                        if let Some(&src_pid) = mp.target_to_plane.get(rs) {
                            if src_pid != pid && !deps.contains(&src_pid) {
                                deps.push(src_pid);
                            }
                        }
                    }
                }
            }
            if !deps.is_empty() {
                mp.deps_of.insert(pid, deps);
            }
        }

        // 2. Backward reachability BFS from non-empty visible non-star planes.
        for &pid in &mp.all_planes {
            let pm = self.cached_plane_masters.get(&pid);
            let is_star = pm
                .and_then(|m| m.render_target.as_deref())
                .is_some_and(|rt| rt.starts_with('*'));
            let alpha = pm.map_or(1.0, |m| m.alpha);
            let has_items = self
                .scratch_plane_items
                .get(&pid)
                .is_some_and(|v| !v.is_empty());
            if !is_star && alpha > 0.0 && has_items && mp.live.insert(pid) {
                mp.bfs.push_back(pid);
            }
        }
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

        // 2b. Identify the active Z-level's `*Game rendering plate`, lighting plane, and emissive plane.
        let want_world_fx = gi_enabled || has_fog;
        let active_game_plate: Option<i32> = if want_world_fx {
            let plate_masters: HashMap<i32, PlateMasterInfo> = self
                .cached_plane_masters
                .iter()
                .map(|(&pid, m)| {
                    (
                        pid,
                        PlateMasterInfo {
                            rt: m.render_target.clone(),
                            alpha: m.alpha,
                            transform: None,
                            filters: m.filters.clone(),
                        },
                    )
                })
                .collect();
            let mut plate_relays = Vec::new();
            for (&pid, items) in &self.scratch_plane_items {
                collect_plate_relay_ops(pid, items, &mut plate_relays);
            }
            select_active_game_color_plate(&mp.target_to_plane, &plate_relays, &plate_masters)
                .filter(|pid| mp.live.contains(pid))
        } else {
            None
        };

        let (lighting_plane_id, emissive_plane_id) = if gi_enabled {
            find_lighting_and_emissive_planes(
                active_game_plate,
                &mp,
                &self.cached_plane_masters,
                &self.scratch_plane_items,
            )
        } else {
            (None, None)
        };
        if gi_enabled {
            if let Some(lp) = lighting_plane_id {
                mp.referenced_targets.insert(lp);
            }
            if let Some(ep) = emissive_plane_id {
                mp.referenced_targets.insert(ep);
            }
        }

        // 3. Topological sort (Kahn), scheduling ready `*`-star planes before visible scene planes
        //    so consecutive simple visible planes coalesce into 1 render pass!
        for &pid in &mp.live {
            mp.in_deg.insert(pid, 0);
        }
        for &pid in &mp.live {
            if let Some(deps) = mp.deps_of.get(&pid) {
                for &dep in deps {
                    if mp.live.contains(&dep) {
                        *mp.in_deg.entry(pid).or_insert(0) += 1;
                        mp.rev_adj.entry(dep).or_default().push(pid);
                    }
                }
            }
        }
        let star_rank = |pid: i32, masters: &HashMap<i32, PlaneMasterInfo>| -> u8 {
            let is_star = masters
                .get(&pid)
                .and_then(|m| m.render_target.as_deref())
                .is_some_and(|rt| rt.starts_with('*'));
            if is_star { 0 } else { 1 }
        };
        for (&pid, &deg) in &mp.in_deg {
            if deg == 0 {
                mp.ready
                    .insert((star_rank(pid, &self.cached_plane_masters), pid));
            }
        }
        while let Some((_, pid)) = mp.ready.pop_first() {
            mp.order.push(pid);
            if let Some(consumers) = mp.rev_adj.get(&pid) {
                for &c in consumers {
                    if let Some(d) = mp.in_deg.get_mut(&c) {
                        *d = d.saturating_sub(1);
                        if *d == 0 {
                            mp.ready
                                .insert((star_rank(c, &self.cached_plane_masters), c));
                        }
                    }
                }
            }
        }
        if mp.order.len() < mp.live.len() {
            mp.placed.extend(mp.order.iter().copied());
            for &pid in &mp.all_planes {
                if mp.live.contains(&pid) && !mp.placed.contains(&pid) {
                    mp.order.push(pid);
                }
            }
        }

        // 4. Partition execution order into world vs pure-HUD when no paired `*Game rendering plate` exists
        //    BEFORE liveness slot assignment so lifetimes match actual execution order!
        let use_world_hud_split = want_world_fx && active_game_plate.is_none();
        let (world_order, hud_order): (Vec<i32>, Vec<i32>) = if use_world_hud_split {
            let mut w_ord = Vec::with_capacity(mp.order.len());
            let mut h_ord = Vec::new();
            for &pid in &mp.order {
                let pm = self.cached_plane_masters.get(&pid);
                let is_star = pm
                    .and_then(|m| m.render_target.as_deref())
                    .is_some_and(|rt| rt.starts_with('*'));
                let blend_mode = pm.map_or(0, |m| m.blend_mode);
                let is_pure_hud = !is_star
                    && !mp.referenced_targets.contains(&pid)
                    && lighting_plane_id != Some(pid)
                    && emissive_plane_id != Some(pid)
                    && blend_mode <= 1
                    && self.scratch_plane_has_screen.contains(&pid)
                    && !self.scratch_plane_has_world.contains(&pid);
                if is_pure_hud {
                    h_ord.push(pid);
                } else {
                    w_ord.push(pid);
                }
            }
            (w_ord, h_ord)
        } else {
            (mp.order.clone(), Vec::new())
        };

        // 5. Assign offscreen texture slots using liveness interval coloring (register allocation!)
        //    so consumed plane targets immediately recycle their slots for later planes in the
        //    same frame — cutting 20–30 dedicated full-res plane textures down to ~4–8 peak slots!
        //
        //    Layout:
        //      0                    = world scene accumulator (non-tg multi-plane GI/Fog)
        //      1..scratch_base      = live-aliased referenced plane targets + live sprite targets
        //      scratch_base..+2     = 2 global non-recursive filter scratch slots (`s2`, `s3`)
        //      scratch_base+2..     = 3 disjoint slots per recursion depth (`s0`, `s1`, `relay_cm`)
        let total_exec = world_order.len() + hud_order.len();
        let mut prod_pos: HashMap<i32, usize> = HashMap::with_capacity(total_exec);
        for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
            prod_pos.insert(pid, pos);
        }
        let mut last_use: HashMap<i32, usize> = HashMap::with_capacity(mp.referenced_targets.len());
        for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
            if let Some(deps) = mp.deps_of.get(&pid) {
                for &dep in deps {
                    let e = last_use.entry(dep).or_insert(pos);
                    if pos > *e {
                        *e = pos;
                    }
                }
            }
        }
        if gi_enabled {
            let gi_end = if use_world_hud_split {
                world_order.len()
            } else if let Some(agp) = active_game_plate {
                prod_pos.get(&agp).copied().unwrap_or(total_exec)
            } else {
                total_exec
            };
            for extra_pid in [lighting_plane_id, emissive_plane_id].into_iter().flatten() {
                let e = last_use.entry(extra_pid).or_insert(gi_end);
                if gi_end > *e {
                    *e = gi_end;
                }
            }
        }

        let mut next_slot = 1usize;
        let mut free_slots: Vec<usize> = Vec::new();
        let mut live_slots: Vec<(usize, usize)> = Vec::new();
        for (pos, &pid) in world_order.iter().chain(hud_order.iter()).enumerate() {
            // Allocate producer slot BEFORE expiring dependencies read at `pos` so a plane
            // never aliases the slot of any input dependency it consumes on the same step!
            if mp.referenced_targets.contains(&pid) {
                let has_items = self
                    .scratch_plane_items
                    .get(&pid)
                    .is_some_and(|v| !v.is_empty());
                let alpha = self.cached_plane_masters.get(&pid).map_or(1.0, |m| m.alpha);
                if has_items && alpha > 0.0 {
                    let slot = free_slots.pop().unwrap_or_else(|| {
                        let s = next_slot;
                        next_slot += 1;
                        s
                    });
                    mp.target_slot_map.insert(pid, slot);
                    let end_pos = last_use
                        .get(&pid)
                        .copied()
                        .filter(|&e| e >= pos)
                        .unwrap_or(total_exec);
                    live_slots.push((slot, end_pos));
                }
            }
            // Return slots whose final consumer has now executed.
            let mut k = 0;
            while k < live_slots.len() {
                if live_slots[k].1 <= pos {
                    let (expired_slot, _) = live_slots.swap_remove(k);
                    free_slots.push(expired_slot);
                } else {
                    k += 1;
                }
            }
        }

        // Collect all render_source target names actually referenced by LIVE planes so dead or
        // unreferenced `*` sprite targets do not allocate idle full-screen offscreen textures.
        for &pid in &mp.live {
            if let Some(items) = self.scratch_plane_items.get(&pid) {
                collect_referenced_source_names_in_items(items, &mut mp.referenced_source_names);
            }
            if let Some(pm) = self.cached_plane_masters.get(&pid) {
                for f in &pm.filters {
                    if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                        mp.referenced_source_names.insert(rs.to_string());
                    }
                }
            }
        }
        let sprite_target_list: Vec<String> = mp
            .sprite_target_names
            .iter()
            .filter(|tname| {
                mp.referenced_source_names.contains(tname.as_str())
                    && mp
                        .target_to_plane
                        .get(tname.as_str())
                        .is_some_and(|pid| mp.live.contains(pid))
            })
            .cloned()
            .collect();
        for tname in sprite_target_list {
            // Reserve deterministic per-target slots without publishing them until actually rendered
            // in the current frame; prevents consumers from sampling stale previous-frame contents.
            mp.sprite_target_slots.insert(tname, next_slot);
            next_slot += 1;
        }
        let scratch_base = next_slot;
        let depth_cap = max_depth.min(self.max_group_depth);
        // 2 global non-recursive filter scratch slots + 3 disjoint slots per group recursion depth!
        let total_slots = scratch_base + 2 + (depth_cap + 1) * 3;
        self.ensure_plane_targets(device, total_slots.max(6));

        let scene_target_key = if use_world_hud_split {
            BgTexKey::PlaneTarget(0)
        } else {
            BgTexKey::Output
        };
        let mut scene_cleared = false;
        let mut world_fx_applied = false;
        let mut rc_encode_ms = 0.0f32;
        let mut fog_active = false;

        // 6. Execute world planes (and in tg `*Game rendering plate` mode, apply GI + DDA Fog
        //    directly onto the active game plate before it is relayed beneath HUD planes!).
        self.execute_plane_slice(
            device,
            queue,
            encoder,
            view,
            camera,
            assets,
            settings,
            &world_order,
            scene_target_key,
            &mut scene_cleared,
            active_game_plate,
            lighting_plane_id,
            emissive_plane_id,
            scratch_base,
            depth_cap,
            logical_size,
            now_ms,
            extras,
            use_linear,
            gi_enabled,
            has_fog,
            &mut mp,
            post_slot_cursor,
            color_slot_cursor,
            draw_calls,
            sprite_draw_calls,
            &mut world_fx_applied,
            &mut rc_encode_ms,
            &mut fog_active,
        );

        // Ensure scene target is cleared to crisp black if zero visible planes drew anything.
        if !scene_cleared {
            let scene_view = self.resolve_bg_tex_view(scene_target_key);
            let _clr = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_empty_scene_clear"),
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
        }

        // Draw any synthetic GPU compute particles (from `extras.extra_emitters`) onto the world.
        if gpu_particles_active > 0 {
            let scene_view = self.resolve_bg_tex_view(scene_target_key);
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_particles_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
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
            if self
                .particles
                .as_ref()
                .is_some_and(|p| p.render_in_pass(&mut rpass))
            {
                *draw_calls += 1;
            }
        }

        // 7. Non-tg multi-plane world-only GI & GPU 2D DDA Fog -> `BgTexKey::Output`,
        //    followed by pure HUD planes composited cleanly ON TOP of `BgTexKey::Output`!
        let mut final_key = scene_target_key;
        if use_world_hud_split {
            let mut cur_key = BgTexKey::PlaneTarget(0);
            if gi_enabled {
                let rc_t0 = Instant::now();
                let extra_lights = extras.map_or(&[][..], |ex| &ex.extra_lights);
                let extra_occluders = extras.map_or(&[][..], |ex| &ex.extra_occluders);
                let grid = build_radiance_scene_grid(
                    view,
                    camera,
                    extra_lights,
                    extra_occluders,
                    now_ms,
                );
                let dst_key = if has_fog {
                    BgTexKey::PlaneTarget(scratch_base)
                } else {
                    BgTexKey::Output
                };
                let lighting_slot = lighting_plane_id.and_then(|lp| mp.rendered_nonempty.get(&lp).copied());
                let emissive_slot = emissive_plane_id.and_then(|ep| mp.rendered_nonempty.get(&ep).copied());
                let src_view = resolve_view_from(
                    &self.plane_targets,
                    &self.transient_pool,
                    &self.output_target,
                    cur_key,
                );
                let dst_view = resolve_view_from(
                    &self.plane_targets,
                    &self.transient_pool,
                    &self.output_target,
                    dst_key,
                );
                let lighting_view = lighting_slot.map(|s| &self.plane_targets[s].view);
                let emissive_view = emissive_slot.map(|s| &self.plane_targets[s].view);
                let shader = &self.shader_module;
                let rc_pass = self
                    .radiance_cascades
                    .get_or_insert_with(|| RadianceCascadesPass::new(device, shader, TARGET_FORMAT));
                rc_pass.execute_with_scene(
                    device,
                    queue,
                    encoder,
                    &grid,
                    src_view,
                    dst_view,
                    lighting_view,
                    emissive_view,
                    true,
                    logical_size,
                    settings.gi_intensity,
                );
                *draw_calls += 1;
                cur_key = dst_key;
                rc_encode_ms = rc_t0.elapsed().as_secs_f32() * 1000.0;
                world_fx_applied = true;
            }
            if has_fog && self.cached_fog_grid.is_some() {
                let eye_tile = camera.eye_grid_pos(now_ms);
                let q_cam = self
                    .raster_motion(camera.camera_offset_at(now_ms, self.anim.world_time()))
                    .camera;
                if self.encode_two_pass_fog(
                    device,
                    queue,
                    encoder,
                    cur_key,
                    BgTexKey::Output,
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    logical_size,
                    q_cam,
                    eye_tile,
                    post_slot_cursor,
                    draw_calls,
                ) {
                    cur_key = BgTexKey::Output;
                    fog_active = true;
                    world_fx_applied = true;
                }
            }
            if cur_key != BgTexKey::Output {
                let offset = self.stage_post_slot(
                    post_slot_cursor,
                    PostUniformRaw {
                        logical_size,
                        offset_xy: [0.0, 0.0],
                        p0: [COMPOSITE_MODE_DIRECT_COPY, 1.0, 0.0, 0.0],
                        p1: [0.0; 4],
                        color: [1.0; 4],
                    },
                );
                self.ensure_post_bg(device, cur_key, cur_key);
                let bg = &self.cached_post_bgs[&(cur_key, cur_key)];
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_world_to_output_copy"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.output_target.view,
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
                rpass.set_pipeline(&self.composite_pipeline);
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                *draw_calls += 1;
            }
            final_key = BgTexKey::Output;

            if !hud_order.is_empty() {
                let mut hud_cleared = true;
                let mut unused_fx = false;
                let mut unused_rc = 0.0;
                let mut unused_fog = false;
                self.execute_plane_slice(
                    device,
                    queue,
                    encoder,
                    view,
                    camera,
                    assets,
                    settings,
                    &hud_order,
                    BgTexKey::Output,
                    &mut hud_cleared,
                    None,
                    None,
                    None,
                    scratch_base,
                    depth_cap,
                    logical_size,
                    now_ms,
                    extras,
                    use_linear,
                    false,
                    false,
                    &mut mp,
                    post_slot_cursor,
                    color_slot_cursor,
                    draw_calls,
                    sprite_draw_calls,
                    &mut unused_fx,
                    &mut unused_rc,
                    &mut unused_fog,
                );
            }
        } else if active_game_plate.is_some() {
            // Active game plate path writes directly into `BgTexKey::Output`; prevent fallback
            // passes from running on top of HUD even if the plate had zero items this frame.
            world_fx_applied = true;
        }

        self.mp_scratch = mp;
        (final_key, world_fx_applied, rc_encode_ms, fog_active)
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_plane_slice(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: Option<&DecodedView>,
        camera: &CameraFollow,
        assets: &AssetManager,
        settings: &RenderSettings,
        plane_slice: &[i32],
        scene_target_key: BgTexKey,
        scene_cleared: &mut bool,
        active_game_plate: Option<i32>,
        lighting_plane_id: Option<i32>,
        emissive_plane_id: Option<i32>,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        now_ms: f64,
        extras: Option<&SceneExtras>,
        use_linear: bool,
        gi_enabled: bool,
        has_fog: bool,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
        world_fx_applied: &mut bool,
        rc_encode_ms: &mut f32,
        fog_active: &mut bool,
    ) {
        let reduce_plane_filters =
            settings.reduce_plane_filters || settings.preset == GraphicsPreset::Performance;
        let order_len = plane_slice.len();
        let mut idx = 0usize;
        while idx < order_len {
            let pid = plane_slice[idx];
            let is_simple = |p: i32| -> bool {
                if active_game_plate == Some(p) || mp.referenced_targets.contains(&p) {
                    return false;
                }
                let pm = self.cached_plane_masters.get(&p);
                if let Some(m) = pm {
                    if m.render_target.as_deref().is_some_and(|rt| rt.starts_with('*'))
                        || m.blend_mode >= 2
                        || m.alpha < 0.999
                        || m.color.is_some()
                        || plane_has_active_filters(&m.filters, reduce_plane_filters)
                    {
                        return false;
                    }
                }
                self.scratch_plane_items.get(&p).is_some_and(|items| {
                    !items.is_empty()
                        && items
                            .iter()
                            .all(|it| matches!(it, PlaneDrawItem::Sprites { .. }))
                })
            };

            if is_simple(pid) {
                let start_idx = idx;
                while idx < order_len && is_simple(plane_slice[idx]) {
                    idx += 1;
                }
                let load_op = if *scene_cleared {
                    wgpu::LoadOp::Load
                } else {
                    *scene_cleared = true;
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                };
                let scene_view = self.resolve_bg_tex_view(scene_target_key);
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_coalesced_world_planes"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                rpass.set_bind_group(0, &self.atlas_scene_bg, &[]);
                let mut cur_linear: Option<bool> = None;

                let mut pending_run: Option<(u8, Range<u32>)> = None;
                for &spid in &plane_slice[start_idx..idx] {
                    if let Some(items) = self.scratch_plane_items.get(&spid) {
                        for item in items {
                            if let PlaneDrawItem::Sprites {
                                blend_bucket,
                                range,
                            } = item
                            {
                                match pending_run.as_mut() {
                                    Some((pb, pr))
                                        if *pb == *blend_bucket && pr.end == range.start =>
                                    {
                                        pr.end = range.end;
                                    }
                                    Some((pb, pr)) => {
                                        let force_nearest = (*pb & BLEND_BUCKET_FORCE_NEAREST) != 0;
                                        let pipe_idx = (*pb & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                                        let want_linear = use_linear && !force_nearest;
                                        if cur_linear != Some(want_linear) {
                                            rpass.set_bind_group(
                                                1,
                                                self.mega_atlas.bind_group(want_linear),
                                                &[],
                                            );
                                            cur_linear = Some(want_linear);
                                        }
                                        rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                                        rpass.draw(0..6, pr.clone());
                                        *draw_calls += 1;
                                        *sprite_draw_calls += 1;
                                        pending_run = Some((*blend_bucket, range.clone()));
                                    }
                                    None => {
                                        pending_run = Some((*blend_bucket, range.clone()));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((pb, pr)) = pending_run {
                    let force_nearest = (pb & BLEND_BUCKET_FORCE_NEAREST) != 0;
                    let pipe_idx = (pb & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                    let want_linear = use_linear && !force_nearest;
                    if cur_linear != Some(want_linear) {
                        rpass.set_bind_group(1, self.mega_atlas.bind_group(want_linear), &[]);
                    }
                    rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                    rpass.draw(0..6, pr);
                    *draw_calls += 1;
                    *sprite_draw_calls += 1;
                }
                continue;
            }

            idx += 1;
            let pm = self.cached_plane_masters.get(&pid).cloned();
            let pm_alpha = pm.as_ref().map_or(1.0, |m| m.alpha);
            if pm_alpha <= 0.0 {
                continue;
            }
            let plane_items = self
                .scratch_plane_items
                .get_mut(&pid)
                .map(std::mem::take)
                .unwrap_or_default();
            if plane_items.is_empty() {
                continue;
            }

            // Fast-cull check: if a plane has a non-inverse `alpha` filter referencing an unrendered
            // `render_source` (and no `icon=` mask), skip rendering the plane completely!
            let mut masked_empty = false;
            if let Some(master) = &pm {
                for f in &master.filters {
                    if f.filter_type.as_deref() == Some("alpha") && f.icon.is_none() {
                        if let Some(rs) = f.render_source.as_deref() {
                            let inverse = (f.flags.unwrap_or(0) & 1) != 0;
                            let resolved = resolve_named_target_slot(mp, rs);
                            if resolved.is_none() && !inverse {
                                masked_empty = true;
                                break;
                            }
                        }
                    }
                }
            }
            if masked_empty {
                self.scratch_plane_items.insert(pid, plane_items);
                continue;
            }

            let is_star = pm
                .as_ref()
                .and_then(|m| m.render_target.as_deref())
                .is_some_and(|rt| rt.starts_with('*'));
            let is_active_game_plate = active_game_plate == Some(pid);
            let ded_slot = mp.target_slot_map.get(&pid).copied();
            let has_post = pm.as_ref().is_some_and(|m| {
                plane_has_active_filters(&m.filters, reduce_plane_filters) || m.color.is_some()
            });
            let direct_to_ded = ded_slot.is_some()
                && pm_alpha >= 0.999
                && !has_post
                && !(is_active_game_plate && (gi_enabled || has_fog));

            let depth_base = scratch_base + 2;
            let initial_slot = if direct_to_ded {
                ded_slot.unwrap()
            } else {
                depth_base
            };

            let rendered = self.execute_plane_items(
                device,
                queue,
                encoder,
                assets,
                &plane_items,
                initial_slot,
                0,
                scratch_base,
                depth_cap,
                logical_size,
                use_linear,
                None,
                mp,
                post_slot_cursor,
                color_slot_cursor,
                draw_calls,
                sprite_draw_calls,
            );
            // Put items back into scratch map to preserve Vec allocations across frames.
            self.scratch_plane_items.insert(pid, plane_items);

            if !rendered {
                continue;
            }

            let mut plane_cur = initial_slot;
            if let Some(master) = &pm {
                let plane_cm = master.color.map(|m| ColorMatrixGpu::from_byond_matrix(&m));
                if plane_has_active_filters(&master.filters, reduce_plane_filters)
                    || plane_cm.is_some()
                {
                    let Some(filtered_slot) = self.execute_filter_chain(
                        device,
                        queue,
                        encoder,
                        assets,
                        plane_cur,
                        depth_base,
                        scratch_base,
                        &master.filters,
                        plane_cm,
                        true,
                        reduce_plane_filters,
                        None,
                        None,
                        logical_size,
                        mp,
                        post_slot_cursor,
                        color_slot_cursor,
                        draw_calls,
                    ) else {
                        continue;
                    };
                    plane_cur = filtered_slot;
                }
            }

            // World-only Radiance Cascades 2D GI & GPU 2D DDA Fog-of-War on tg's `*Game rendering plate`:
            // Runs strictly BEFORE the game plate is snapshotted and relayed beneath HUD / screen planes!
            if is_active_game_plate && (gi_enabled || has_fog) {
                if gi_enabled {
                    let rc_t0 = Instant::now();
                    let extra_lights = extras.map_or(&[][..], |ex| &ex.extra_lights);
                    let extra_occluders = extras.map_or(&[][..], |ex| &ex.extra_occluders);
                    let grid = build_radiance_scene_grid(
                        view,
                        camera,
                        extra_lights,
                        extra_occluders,
                        now_ms,
                    );
                    let alt_slot = if plane_cur == depth_base {
                        depth_base + 1
                    } else {
                        depth_base
                    };
                    let lighting_slot =
                        lighting_plane_id.and_then(|lp| mp.rendered_nonempty.get(&lp).copied());
                    let emissive_slot =
                        emissive_plane_id.and_then(|ep| mp.rendered_nonempty.get(&ep).copied());
                    let src_view = &self.plane_targets[plane_cur].view;
                    let dst_view = &self.plane_targets[alt_slot].view;
                    let lighting_view = lighting_slot.map(|s| &self.plane_targets[s].view);
                    let emissive_view = emissive_slot.map(|s| &self.plane_targets[s].view);
                    let shader = &self.shader_module;
                    let rc_pass = self
                        .radiance_cascades
                        .get_or_insert_with(|| RadianceCascadesPass::new(device, shader, TARGET_FORMAT));
                    rc_pass.execute_with_scene(
                        device,
                        queue,
                        encoder,
                        &grid,
                        src_view,
                        dst_view,
                        lighting_view,
                        emissive_view,
                        true,
                        logical_size,
                        settings.gi_intensity,
                    );
                    plane_cur = alt_slot;
                    *draw_calls += 1;
                    *rc_encode_ms = rc_t0.elapsed().as_secs_f32() * 1000.0;
                    *world_fx_applied = true;
                }
                if has_fog && self.cached_fog_grid.is_some() {
                    let eye_tile = camera.eye_grid_pos(now_ms);
                    let q_cam = self
                        .raster_motion(camera.camera_offset_at(now_ms, self.anim.world_time()))
                        .camera;
                    let alt_slot = if plane_cur == depth_base {
                        depth_base + 1
                    } else {
                        depth_base
                    };
                    if self.encode_two_pass_fog(
                        device,
                        queue,
                        encoder,
                        BgTexKey::PlaneTarget(plane_cur),
                        BgTexKey::PlaneTarget(alt_slot),
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        logical_size,
                        q_cam,
                        eye_tile,
                        post_slot_cursor,
                        draw_calls,
                    ) {
                        plane_cur = alt_slot;
                        *fog_active = true;
                        *world_fx_applied = true;
                    }
                }
            }

            // Snapshot into `ded_slot` if this plane is referenced as a `render_target`.
            if let Some(ds) = ded_slot {
                if plane_cur != ds {
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [COMPOSITE_MODE_DIRECT_COPY, pm_alpha, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    );
                    let src_key = BgTexKey::PlaneTarget(plane_cur);
                    self.ensure_post_bg(device, src_key, src_key);
                    let bg = &self.cached_post_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_ss13_target_snapshot"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[ds].view,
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
                    rpass.set_pipeline(&self.composite_pipeline);
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                }
                mp.rendered_nonempty.insert(pid, ds);
                if let Some(rt) = pm.as_ref().and_then(|m| m.render_target.as_ref()) {
                    mp.named_target_slots.insert(rt.clone(), ds);
                    mp.named_target_origins.insert(rt.clone(), [0.0, 0.0]);
                }
            }

            // Composite visible non-star plane onto `scene_target_key` using hardware ROP blending.
            if !is_star {
                let blend_mode = pm.as_ref().map_or(0, |m| m.blend_mode);
                let pipe_idx = blend_mode_pipeline_index(blend_mode) as usize;
                let offset = self.stage_post_slot(
                    post_slot_cursor,
                    PostUniformRaw {
                        logical_size,
                        offset_xy: [0.0, 0.0],
                        p0: [COMPOSITE_MODE_DIRECT_COPY, pm_alpha, 0.0, 0.0],
                        p1: [0.0; 4],
                        color: [1.0; 4],
                    },
                );
                let src_key = BgTexKey::PlaneTarget(plane_cur);
                self.ensure_post_bg(device, src_key, src_key);
                let bg = &self.cached_post_bgs[&(src_key, src_key)];
                let load_op = if *scene_cleared {
                    wgpu::LoadOp::Load
                } else {
                    *scene_cleared = true;
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                };
                let scene_view = self.resolve_bg_tex_view(scene_target_key);
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_plane_hw_composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: load_op,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                rpass.set_pipeline(&self.plane_composite_pipelines[pipe_idx]);
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                *draw_calls += 1;
            }
        }
    }

    /// Recursively execute `PlaneDrawItem`s (`Sprites`, positioned/transformed `Relay`s, and nested
    /// `KEEP_TOGETHER`/filtered/targeted `Group`s) into `dst_slot`. Returns `true` if anything drew.
    #[allow(clippy::too_many_arguments)]
    fn execute_plane_items(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        items: &[PlaneDrawItem],
        dst_slot: usize,
        depth: usize,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        use_linear: bool,
        scissor: Option<[u32; 4]>,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) -> bool {
        let mut dst_cleared = false;
        let depth_base = scratch_base + 2;
        let relay_cm_slot = depth_base + depth.min(depth_cap) * 3 + 2;

        // Pass 0: Pre-render `*`-star sprite target producers on this plane (e.g. `GLOB.starlight_objects[1]`
        // on `LIGHTING_PLANE` with `screen = true`, producing `*space_overlay_target0`) BEFORE same-plane
        // consumers (`GLOB.starlight_overlays[1]` with `screen = false`) read from them. Eliminates
        // same-plane read-before-write & previous-frame slot-churn flicker during smooth-camera glides.
        for item in items {
            if let PlaneDrawItem::Group(group) = item {
                if group
                    .target
                    .as_deref()
                    .is_some_and(|t| t.starts_with('*') && !mp.rendered_sprite_targets.contains(t))
                {
                    self.execute_group_item(
                        device,
                        queue,
                        encoder,
                        assets,
                        group,
                        dst_slot,
                        &mut dst_cleared,
                        depth,
                        scratch_base,
                        depth_cap,
                        logical_size,
                        use_linear,
                        mp,
                        post_slot_cursor,
                        color_slot_cursor,
                        draw_calls,
                        sprite_draw_calls,
                    );
                }
            }
        }

        let item_count = items.len();
        let mut i = 0usize;

        while i < item_count {
            match &items[i] {
                PlaneDrawItem::Sprites { .. } => {
                    let start = i;
                    while i < item_count && matches!(items[i], PlaneDrawItem::Sprites { .. }) {
                        i += 1;
                    }
                    let load_op = if dst_cleared {
                        wgpu::LoadOp::Load
                    } else {
                        dst_cleared = true;
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    };
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_ss13_plane_sprites"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[dst_slot].view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: load_op,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, &self.atlas_scene_bg, &[]);
                    let mut cur_linear: Option<bool> = None;
                    for item in &items[start..i] {
                        if let PlaneDrawItem::Sprites {
                            blend_bucket,
                            range,
                        } = item
                        {
                            let force_nearest = (*blend_bucket & BLEND_BUCKET_FORCE_NEAREST) != 0;
                            let pipe_idx = (*blend_bucket & !BLEND_BUCKET_FORCE_NEAREST) as usize;
                            let want_linear = use_linear && !force_nearest;
                            if cur_linear != Some(want_linear) {
                                rpass.set_bind_group(
                                    1,
                                    self.mega_atlas.bind_group(want_linear),
                                    &[],
                                );
                                cur_linear = Some(want_linear);
                            }
                            rpass.set_pipeline(&self.atlas_pipelines[pipe_idx]);
                            rpass.draw(0..6, range.clone());
                            *draw_calls += 1;
                            *sprite_draw_calls += 1;
                        }
                    }
                }
                PlaneDrawItem::Relay {
                    source_target,
                    blend,
                    alpha,
                    composed_cm,
                    offset_xy,
                    pivot,
                    transform,
                    is_fullscreen,
                } => {
                    i += 1;
                    let Some(src_slot) = resolve_named_target_slot(mp, source_target) else {
                        continue;
                    };
                    let src_origin = mp
                        .named_target_origins
                        .get(source_target)
                        .copied()
                        .unwrap_or([0.0, 0.0]);

                    let eff_src_slot = if let Some(cm_gpu) = *composed_cm {
                        let cm_off = self.stage_plane_color_slot(color_slot_cursor, cm_gpu);
                        let src_key = BgTexKey::PlaneTarget(src_slot);
                        self.ensure_plane_color_bg(device, src_key);
                        let cm_bg = &self.cached_plane_color_bgs[&src_key];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_relay_color_matrix"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[relay_cm_slot].view,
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
                        rpass.set_pipeline(&self.plane_color_pipeline);
                        rpass.set_bind_group(0, cm_bg, &[cm_off]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                        relay_cm_slot
                    } else {
                        src_slot
                    };

                    let delta = [offset_xy[0] - src_origin[0], offset_xy[1] - src_origin[1]];
                    let direct_fullscreen = *is_fullscreen
                        && delta[0].abs() < 0.01
                        && delta[1].abs() < 0.01
                        && transform.is_none();

                    let src_key = BgTexKey::PlaneTarget(eff_src_slot);
                    let pipe_idx = blend_mode_pipeline_index(*blend) as usize;
                    let load_op = if dst_cleared {
                        wgpu::LoadOp::Load
                    } else {
                        dst_cleared = true;
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    };

                    if direct_fullscreen {
                        let offset = self.stage_post_slot(
                            post_slot_cursor,
                            PostUniformRaw {
                                logical_size,
                                offset_xy: [0.0, 0.0],
                                p0: [COMPOSITE_MODE_DIRECT_COPY, *alpha, 0.0, 0.0],
                                p1: [0.0; 4],
                                color: [1.0; 4],
                            },
                        );
                        self.ensure_post_bg(device, src_key, src_key);
                        let bg = &self.cached_post_bgs[&(src_key, src_key)];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_relay_hw_composite"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[dst_slot].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(&self.plane_composite_pipelines[pipe_idx]);
                        rpass.set_bind_group(0, bg, &[offset]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    } else {
                        let eff_pivot = if mp.named_target_origins.contains_key(source_target)
                            && !mp.target_to_plane.get(source_target).is_some_and(|pid| {
                                self.cached_plane_masters
                                    .get(pid)
                                    .and_then(|m| m.render_target.as_deref())
                                    == Some(source_target.as_str())
                            })
                        {
                            // Sprite target pivot around its source origin + 16px
                            [src_origin[0] + 16.0, src_origin[1] + 16.0]
                        } else {
                            *pivot
                        };
                        let u = build_transformed_relay_uniform_aa(
                            logical_size,
                            delta,
                            eff_pivot,
                            *transform,
                            *alpha,
                            use_linear,
                        );
                        let offset = self.stage_post_slot(post_slot_cursor, u);
                        self.ensure_transformed_relay_pipeline(device, pipe_idx);
                        let bg = if use_linear {
                            self.ensure_post_bg_linear(device, src_key, src_key);
                            &self.cached_post_linear_bgs[&(src_key, src_key)]
                        } else {
                            self.ensure_post_bg(device, src_key, src_key);
                            &self.cached_post_bgs[&(src_key, src_key)]
                        };
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_ss13_relay_transformed_composite"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[dst_slot].view,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: load_op,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        rpass.set_pipeline(
                            self.transformed_relay_pipelines[pipe_idx]
                                .as_ref()
                                .expect("transformed_relay_pipeline ensured"),
                        );
                        rpass.set_bind_group(0, bg, &[offset]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                }
                PlaneDrawItem::Group(group) => {
                    i += 1;
                    if group
                        .target
                        .as_deref()
                        .is_some_and(|t| t.starts_with('*') && mp.rendered_sprite_targets.contains(t))
                    {
                        continue;
                    }
                    self.execute_group_item(
                        device,
                        queue,
                        encoder,
                        assets,
                        group,
                        dst_slot,
                        &mut dst_cleared,
                        depth,
                        scratch_base,
                        depth_cap,
                        logical_size,
                        use_linear,
                        mp,
                        post_slot_cursor,
                        color_slot_cursor,
                        draw_calls,
                        sprite_draw_calls,
                    );
                }
            }
        }
        dst_cleared
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_group_item(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        group: &PlaneGroupItem,
        dst_slot: usize,
        dst_cleared: &mut bool,
        depth: usize,
        scratch_base: usize,
        depth_cap: usize,
        logical_size: [f32; 2],
        use_linear: bool,
        mp: &mut MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
        sprite_draw_calls: &mut usize,
    ) {
        if group.alpha <= 0.0 {
            return;
        }
        // Compute tight padded physical scissor rect for this `KEEP_TOGETHER` / filtered group:
        // cuts per-sprite filtered group GPU fragment work by 50x-200x and culls offscreen groups!
        let out_w = self.output_target.width.max(1);
        let out_h = self.output_target.height.max(1);
        let group_scissor: Option<[u32; 4]> =
            compute_group_logical_aabb(group, &self.scratch_instances).map(|aabb| {
                logical_aabb_to_scissor_rect(aabb, logical_size, out_w, out_h)
            });
        if let Some([_, _, sw, sh]) = group_scissor {
            if (sw == 0 || sh == 0) && group.target.is_none() {
                return;
            }
        }
        let active_scissor = group_scissor.filter(|&[_, _, sw, sh]| sw > 0 && sh > 0);
        let child_depth = (depth + 1).min(depth_cap);
        let depth_base = scratch_base + 2;
        let child_base = depth_base + child_depth * 3;
        let rendered = self.execute_plane_items(
            device,
            queue,
            encoder,
            assets,
            &group.items,
            child_base,
            child_depth,
            scratch_base,
            depth_cap,
            logical_size,
            use_linear,
            active_scissor,
            mp,
            post_slot_cursor,
            color_slot_cursor,
            draw_calls,
            sprite_draw_calls,
        );
        if !rendered && group.filters.is_empty() {
            return;
        }
        // If a filter like `rays` / `layer` operates on an empty group, ensure cleared.
        if !rendered {
            let _clr = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_empty_group_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[child_base].view,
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
        }

        let mut grp_cur = child_base;
        let grp_s0 = child_base;
        let grp_s1 = child_base + 1;
        let next_grp_alt = |c: usize| -> usize { if c == grp_s0 { grp_s1 } else { grp_s0 } };
        let mut group_alpha_applied = false;
        let mut group_transform_applied = false;

        // BYOND & Web appearance evaluation order:
        //   1. Render group items (already in `grp_cur = child_base`)
        //   2. Apply appearance color matrix (`group.composed_cm`)
        //   3. If `group.filters` is non-empty: apply `group.alpha` and `group.transform`
        //      BEFORE filters so filters run in final transformed space, anchored at
        //      `Some(filter_origin)` (`group.pivot`) instead of viewport center.
        if let Some(cm_gpu) = group.composed_cm {
            let alt = next_grp_alt(grp_cur);
            let offset = self.stage_plane_color_slot(color_slot_cursor, cm_gpu);
            let src_key = BgTexKey::PlaneTarget(grp_cur);
            self.ensure_plane_color_bg(device, src_key);
            let bg = &self.cached_plane_color_bgs[&src_key];
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_group_color_matrix"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[alt].view,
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
            rpass.set_pipeline(&self.plane_color_pipeline);
            if let Some([sx, sy, sw, sh]) = active_scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            *draw_calls += 1;
            grp_cur = alt;
        }

        if !group.filters.is_empty() {
            if group.transform.is_some() || group.alpha < 0.999 {
                let alt = next_grp_alt(grp_cur);
                let src_key = BgTexKey::PlaneTarget(grp_cur);
                let use_tr = group.transform.is_some();
                let offset = if use_tr {
                    self.stage_post_slot(
                        post_slot_cursor,
                        build_transformed_relay_uniform_aa(
                            logical_size,
                            [0.0, 0.0],
                            group.pivot,
                            group.transform,
                            group.alpha,
                            use_linear,
                        ),
                    )
                } else {
                    self.stage_post_slot(
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [COMPOSITE_MODE_DIRECT_COPY, group.alpha, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    )
                };
                if use_tr {
                    self.ensure_transformed_relay_pipeline(device, 0);
                }
                let bg = if use_tr && use_linear {
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    &self.cached_post_linear_bgs[&(src_key, src_key)]
                } else {
                    self.ensure_post_bg(device, src_key, src_key);
                    &self.cached_post_bgs[&(src_key, src_key)]
                };
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_group_pre_filter_transform"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.plane_targets[alt].view,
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
                if use_tr {
                    rpass.set_pipeline(
                        self.transformed_relay_pipelines[0]
                            .as_ref()
                            .expect("transformed_relay_pipeline[0] ensured"),
                    );
                } else {
                    rpass.set_pipeline(&self.composite_pipeline);
                }
                if let Some([sx, sy, sw, sh]) = active_scissor {
                    rpass.set_scissor_rect(sx, sy, sw, sh);
                }
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                *draw_calls += 1;
                grp_cur = alt;
                group_alpha_applied = true;
                group_transform_applied = true;
            }

            let filter_origin = match group.transform {
                Some(tr) if group_transform_applied => {
                    [group.pivot[0] + tr[2], group.pivot[1] + tr[5]]
                }
                _ => group.pivot,
            };
            let Some(filtered_slot) = self.execute_filter_chain(
                device,
                queue,
                encoder,
                assets,
                grp_cur,
                child_base,
                scratch_base,
                &group.filters,
                None,
                false,
                false,
                Some(filter_origin),
                active_scissor,
                logical_size,
                mp,
                post_slot_cursor,
                color_slot_cursor,
                draw_calls,
            ) else {
                return;
            };
            grp_cur = filtered_slot;
        }

        let final_alpha = if group_alpha_applied { 1.0 } else { group.alpha };
        let final_transform = if group_transform_applied {
            None
        } else {
            group.transform
        };

        // Publish to dedicated sprite render target slot if `render_target` is set!
        let mut is_star_target = false;
        if let Some(tname) = &group.target {
            is_star_target = tname.starts_with('*');
            if let Some(&tslot) = mp.sprite_target_slots.get(tname) {
                let src_key = BgTexKey::PlaneTarget(grp_cur);
                let use_tr = final_transform.is_some();
                let offset = if use_tr {
                    self.stage_post_slot(
                        post_slot_cursor,
                        build_transformed_relay_uniform_aa(
                            logical_size,
                            [0.0, 0.0],
                            group.pivot,
                            final_transform,
                            final_alpha,
                            use_linear,
                        ),
                    )
                } else {
                    self.stage_post_slot(
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [COMPOSITE_MODE_DIRECT_COPY, final_alpha, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    )
                };
                if use_tr {
                    self.ensure_transformed_relay_pipeline(device, 0);
                }
                let bg = if use_tr && use_linear {
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    &self.cached_post_linear_bgs[&(src_key, src_key)]
                } else {
                    self.ensure_post_bg(device, src_key, src_key);
                    &self.cached_post_bgs[&(src_key, src_key)]
                };
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("dmrun_ss13_sprite_target_snapshot"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.plane_targets[tslot].view,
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
                if use_tr {
                    rpass.set_pipeline(
                        self.transformed_relay_pipelines[0]
                            .as_ref()
                            .expect("transformed_relay_pipeline[0] ensured"),
                    );
                } else {
                    rpass.set_pipeline(&self.composite_pipeline);
                }
                if let Some([sx, sy, sw, sh]) = active_scissor {
                    rpass.set_scissor_rect(sx, sy, sw, sh);
                }
                rpass.set_bind_group(0, bg, &[offset]);
                rpass.draw(0..4, 0..1);
                *draw_calls += 1;
                mp.named_target_slots.insert(tname.clone(), tslot);
                mp.named_target_origins.insert(tname.clone(), group.origin_xy);
                if is_star_target {
                    mp.rendered_sprite_targets.insert(tname.clone());
                }
            }
        }

        if is_star_target {
            return;
        }

        // Composite the finished `KEEP_TOGETHER` / filtered group into `dst_slot`!
        let src_key = BgTexKey::PlaneTarget(grp_cur);
        let pipe_idx = blend_mode_pipeline_index(group.blend) as usize;
        let load_op = if *dst_cleared {
            wgpu::LoadOp::Load
        } else {
            *dst_cleared = true;
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        };

        if final_transform.is_some() {
            let offset = self.stage_post_slot(
                post_slot_cursor,
                build_transformed_relay_uniform_aa(
                    logical_size,
                    [0.0, 0.0],
                    group.pivot,
                    final_transform,
                    final_alpha,
                    use_linear,
                ),
            );
            self.ensure_transformed_relay_pipeline(device, pipe_idx);
            let bg = if use_linear {
                self.ensure_post_bg_linear(device, src_key, src_key);
                &self.cached_post_linear_bgs[&(src_key, src_key)]
            } else {
                self.ensure_post_bg(device, src_key, src_key);
                &self.cached_post_bgs[&(src_key, src_key)]
            };
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_group_transformed_composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[dst_slot].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(
                self.transformed_relay_pipelines[pipe_idx]
                    .as_ref()
                    .expect("transformed_relay_pipeline ensured"),
            );
            if let Some([sx, sy, sw, sh]) = active_scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            *draw_calls += 1;
        } else {
            let offset = self.stage_post_slot(
                post_slot_cursor,
                PostUniformRaw {
                    logical_size,
                    offset_xy: [0.0, 0.0],
                    p0: [COMPOSITE_MODE_DIRECT_COPY, final_alpha, 0.0, 0.0],
                    p1: [0.0; 4],
                    color: [1.0; 4],
                },
            );
            self.ensure_post_bg(device, src_key, src_key);
            let bg = &self.cached_post_bgs[&(src_key, src_key)];
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_ss13_group_hw_composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[dst_slot].view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: load_op,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&self.plane_composite_pipelines[pipe_idx]);
            if let Some([sx, sy, sw, sh]) = active_scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            *draw_calls += 1;
        }
    }

    /// Execute ALL 14 BYOND appearance filters + optional trailing 4×5 color matrix on a plane or
    /// `KEEP_TOGETHER`/sprite surface using disjoint 2-slot ping-pong (`level_base..level_base+2`)
    /// plus 2 shared non-recursive filter scratch slots (`filter_scratch_base..filter_scratch_base+2`).
    /// `filter_origin` is `Some(group.pivot)` for sprite/group filters (anchoring spatial filters
    /// on the sprite center instead of viewport center) and `None` for plane masters.
    /// Returns `Some(final_slot)` or `None` if an `alpha` mask culled the surface to empty.
    #[allow(clippy::too_many_arguments)]
    fn execute_filter_chain(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        assets: &AssetManager,
        initial_slot: usize,
        level_base: usize,
        filter_scratch_base: usize,
        filters: &[AppearanceFilter],
        trailing_cm: Option<ColorMatrixGpu>,
        is_plane: bool,
        reduce_plane_filters: bool,
        filter_origin: Option<[f32; 2]>,
        scissor: Option<[u32; 4]>,
        logical_size: [f32; 2],
        mp: &MultiPlaneScratch,
        post_slot_cursor: &mut usize,
        color_slot_cursor: &mut usize,
        draw_calls: &mut usize,
    ) -> Option<usize> {
        let mut cur = initial_slot;
        let s0 = level_base;
        let s1 = level_base + 1;
        let s2 = filter_scratch_base;
        let s3 = filter_scratch_base + 1;
        let next_alt = |c: usize| -> usize { if c == s0 { s1 } else { s0 } };
        let origin_shift = filter_origin_shift(logical_size, filter_origin);

        for f in filters {
            let Some(kind) = f.filter_type.as_deref() else {
                continue;
            };
            if is_plane && should_skip_plane_filter(kind, reduce_plane_filters) {
                continue;
            }
            let alt = next_alt(cur);
            match kind {
                "alpha" => {
                    let flags = f.flags.unwrap_or(0);
                    let inverse = (flags & 1) != 0;
                    let (mask_res, is_icon_source): (Option<(BgTexKey, [f32; 2])>, bool) =
                        if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                            (
                                resolve_named_target_slot(mp, rs)
                                    .map(|slot| (BgTexKey::PlaneTarget(slot), logical_size)),
                                false,
                            )
                        } else if let Some(icon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                            (
                                self.ensure_filter_icon_texture(device, queue, assets, icon),
                                true,
                            )
                        } else {
                            continue;
                        };
                    let Some((mask_key, mask_size)) = mask_res else {
                        if !inverse {
                            return None;
                        }
                        continue;
                    };
                    let mask_shift = if is_icon_source {
                        origin_shift
                    } else {
                        [0.0, 0.0]
                    };
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_alpha_mask_uniform(logical_size, f, mask_size, mask_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_post_bg(device, src_key, mask_key);
                    let bg = &self.cached_post_bgs[&(src_key, mask_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_alpha"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(&self.alpha_mask_pipeline);
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "color" => {
                    let Some(u) = build_color_filter_uniform(f) else {
                        continue;
                    };
                    let offset = self.stage_color_filter_slot(color_slot_cursor, u);
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_color_filter_pipeline(device);
                    self.ensure_color_filter_bg(device, src_key);
                    let bg = &self.cached_color_filter_bgs[&src_key];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_color"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.color_filter_pipeline
                            .as_ref()
                            .expect("color_filter_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "blur" => {
                    let kernel = compute_gaussian_kernel(f.size.unwrap_or(1.0));
                    if kernel.radius == 0 {
                        continue;
                    }
                    self.ensure_blur_pipeline(device);
                    // Pass 1: Horizontal (`cur` -> `s2`)
                    let off_h =
                        self.stage_post_slot(post_slot_cursor, build_blur_uniform(logical_size, kernel, 0));
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_post_bg(device, src_key, src_key);
                    let bg_h = &self.cached_post_bgs[&(src_key, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_blur_h"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[s2].view,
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
                        rpass.set_pipeline(
                            self.blur_pipeline
                                .as_ref()
                                .expect("blur_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_h, &[off_h]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    // Pass 2: Vertical (`s2` -> `alt`)
                    let off_v =
                        self.stage_post_slot(post_slot_cursor, build_blur_uniform(logical_size, kernel, 1));
                    let s2_key = BgTexKey::PlaneTarget(s2);
                    self.ensure_post_bg(device, s2_key, s2_key);
                    let bg_v = &self.cached_post_bgs[&(s2_key, s2_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_blur_v"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[alt].view,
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
                        rpass.set_pipeline(
                            self.blur_pipeline
                                .as_ref()
                                .expect("blur_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_v, &[off_v]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    cur = alt;
                }
                "drop_shadow" => {
                    let kernel = compute_gaussian_kernel(f.size.unwrap_or(1.0));
                    let dilate_r = f.offset.unwrap_or(0.0).max(0.0).round().min(12.0) as u32;
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_drop_shadow_pipeline(device);

                    // Optional Pass 0: Circular alpha dilation (`cur` -> `s2`)
                    let blur_in = if dilate_r > 0 {
                        let off_d = self.stage_post_slot(
                            post_slot_cursor,
                            build_drop_shadow_uniform(logical_size, f, kernel, 0, Some(dilate_r)),
                        );
                        self.ensure_post_bg(device, src_key, src_key);
                        let bg_d = &self.cached_post_bgs[&(src_key, src_key)];
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_shadow_dilate"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[s2].view,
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
                        rpass.set_pipeline(
                            self.drop_shadow_pipeline
                                .as_ref()
                                .expect("drop_shadow_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_d, &[off_d]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                        BgTexKey::PlaneTarget(s2)
                    } else {
                        src_key
                    };

                    // Pass 1: Horizontal alpha blur (`blur_in` -> `s3`)
                    let off_h = self.stage_post_slot(
                        post_slot_cursor,
                        build_drop_shadow_uniform(logical_size, f, kernel, 1, None),
                    );
                    self.ensure_post_bg(device, blur_in, src_key);
                    let bg_h = &self.cached_post_bgs[&(blur_in, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_shadow_h"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[s3].view,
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
                        rpass.set_pipeline(
                            self.drop_shadow_pipeline
                                .as_ref()
                                .expect("drop_shadow_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_h, &[off_h]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }

                    // Pass 2: Vertical alpha blur + offset + composite behind `aux = cur` (`s3`, `cur` -> `alt`)
                    let off_v = self.stage_post_slot(
                        post_slot_cursor,
                        build_drop_shadow_uniform(logical_size, f, kernel, 2, None),
                    );
                    let s3_key = BgTexKey::PlaneTarget(s3);
                    self.ensure_post_bg(device, s3_key, src_key);
                    let bg_v = &self.cached_post_bgs[&(s3_key, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_shadow_v_comp"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[alt].view,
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
                        rpass.set_pipeline(
                            self.drop_shadow_pipeline
                                .as_ref()
                                .expect("drop_shadow_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_v, &[off_v]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    cur = alt;
                }
                "outline" => {
                    let offset =
                        self.stage_post_slot(post_slot_cursor, build_outline_uniform(logical_size, f));
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_outline_pipeline(device);
                    self.ensure_post_bg(device, src_key, src_key);
                    let bg = &self.cached_post_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_outline"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.outline_pipeline
                            .as_ref()
                            .expect("outline_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "bloom" => {
                    let thresh = parse_bloom_threshold(f);
                    let (hw, hh) = self.ensure_filter_half_targets(device, logical_size);
                    let out_w = self.output_target.width.max(1);
                    let out_h = self.output_target.height.max(1);
                    let down_ratio = (hw as f32 / logical_size[0].max(1.0))
                        .min(hh as f32 / logical_size[1].max(1.0))
                        .clamp(0.15, 1.0);
                    let extract_r = f
                        .offset
                        .unwrap_or(1.0)
                        .max(if hw < out_w { 1.0 } else { 0.0 })
                        .round()
                        .min(12.0);
                    let kernel = compute_gaussian_kernel(f.size.unwrap_or(1.0) * down_ratio);
                    let glow_alpha = (f.alpha.unwrap_or(255.0) / 255.0).clamp(0.0, 1.0);
                    let glow_only = (f.flags.unwrap_or(0) & 1) != 0;
                    let src_key = BgTexKey::PlaneTarget(cur);
                    let half0_key = BgTexKey::FilterHalf(0);
                    let half1_key = BgTexKey::FilterHalf(1);
                    let half_scissor = scissor.and_then(|[sx, sy, sw, sh]| {
                        let rx = hw as f32 / out_w as f32;
                        let ry = hh as f32 / out_h as f32;
                        let hx0 = ((sx as f32) * rx).floor().max(0.0) as u32;
                        let hy0 = ((sy as f32) * ry).floor().max(0.0) as u32;
                        let hx1 = ((((sx + sw) as f32) * rx).ceil() as u32)
                            .saturating_add(1)
                            .min(hw);
                        let hy1 = ((((sy + sh) as f32) * ry).ceil() as u32)
                            .saturating_add(1)
                            .min(hh);
                        let hx0 = hx0.saturating_sub(1).min(hx1);
                        let hy0 = hy0.saturating_sub(1).min(hy1);
                        let hsw = hx1.saturating_sub(hx0);
                        let hsh = hy1.saturating_sub(hy0);
                        (hsw > 0 && hsh > 0).then_some([hx0, hy0, hsw, hsh])
                    });
                    self.ensure_bloom_extract_pipeline(device);
                    self.ensure_bloom_composite_pipeline(device);
                    if kernel.radius > 0 {
                        self.ensure_blur_pipeline(device);
                    }

                    // Pass 0: Threshold + circular extract into half-res target (`cur` -> `half[0]`)
                    let off_ext = self.stage_post_slot(
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [thresh[0], thresh[1], thresh[2], extract_r],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    );
                    self.ensure_post_bg(device, src_key, src_key);
                    let bg_ext = &self.cached_post_bgs[&(src_key, src_key)];
                    {
                        let half_view = &self
                            .filter_half_targets
                            .as_ref()
                            .expect("filter_half_targets ensured")[0]
                            .view;
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_bloom_extract"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: half_view,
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
                        rpass.set_pipeline(
                            self.bloom_extract_pipeline
                                .as_ref()
                                .expect("bloom_extract_pipeline ensured"),
                        );
                        if let Some([hx, hy, hsw, hsh]) = half_scissor {
                            rpass.set_scissor_rect(hx, hy, hsw, hsh);
                        }
                        rpass.set_bind_group(0, bg_ext, &[off_ext]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }

                    // Pass 1 & 2: Separable Gaussian blur on compact half-res targets (`half[0]` -> `half[1]` -> `half[0]`)
                    if kernel.radius > 0 {
                        let off_h = self.stage_post_slot(
                            post_slot_cursor,
                            build_blur_uniform([hw as f32, hh as f32], kernel, 0),
                        );
                        self.ensure_post_bg(device, half0_key, half0_key);
                        let bg_h = &self.cached_post_bgs[&(half0_key, half0_key)];
                        {
                            let half1_view = &self
                                .filter_half_targets
                                .as_ref()
                                .expect("filter_half_targets ensured")[1]
                                .view;
                            let mut rpass =
                                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("dmrun_filter_bloom_h"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: half1_view,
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
                            rpass.set_pipeline(
                                self.blur_pipeline
                                    .as_ref()
                                    .expect("blur_pipeline ensured"),
                            );
                            if let Some([hx, hy, hsw, hsh]) = half_scissor {
                                rpass.set_scissor_rect(hx, hy, hsw, hsh);
                            }
                            rpass.set_bind_group(0, bg_h, &[off_h]);
                            rpass.draw(0..4, 0..1);
                            *draw_calls += 1;
                        }
                        let off_v = self.stage_post_slot(
                            post_slot_cursor,
                            build_blur_uniform([hw as f32, hh as f32], kernel, 1),
                        );
                        self.ensure_post_bg(device, half1_key, half1_key);
                        let bg_v = &self.cached_post_bgs[&(half1_key, half1_key)];
                        {
                            let half0_view = &self
                                .filter_half_targets
                                .as_ref()
                                .expect("filter_half_targets ensured")[0]
                                .view;
                            let mut rpass =
                                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("dmrun_filter_bloom_v"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: half0_view,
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
                            rpass.set_pipeline(
                                self.blur_pipeline
                                    .as_ref()
                                    .expect("blur_pipeline ensured"),
                            );
                            if let Some([hx, hy, hsw, hsh]) = half_scissor {
                                rpass.set_scissor_rect(hx, hy, hsw, hsh);
                            }
                            rpass.set_bind_group(0, bg_v, &[off_v]);
                            rpass.draw(0..4, 0..1);
                            *draw_calls += 1;
                        }
                    }

                    // Pass 3: Additive bilinear-upsampled bloom composite (`half[0]` over `aux = cur` -> `alt`)
                    let off_comp = self.stage_post_slot(
                        post_slot_cursor,
                        PostUniformRaw {
                            logical_size,
                            offset_xy: [0.0, 0.0],
                            p0: [glow_alpha, if glow_only { 1.0 } else { 0.0 }, 0.0, 0.0],
                            p1: [0.0; 4],
                            color: [1.0; 4],
                        },
                    );
                    self.ensure_post_bg_linear(device, half0_key, src_key);
                    let bg_c = &self.cached_post_linear_bgs[&(half0_key, src_key)];
                    {
                        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("dmrun_filter_bloom_comp"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &self.plane_targets[alt].view,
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
                        rpass.set_pipeline(
                            self.bloom_composite_pipeline
                                .as_ref()
                                .expect("bloom_composite_pipeline ensured"),
                        );
                        if let Some([sx, sy, sw, sh]) = scissor {
                            rpass.set_scissor_rect(sx, sy, sw, sh);
                        }
                        rpass.set_bind_group(0, bg_c, &[off_comp]);
                        rpass.draw(0..4, 0..1);
                        *draw_calls += 1;
                    }
                    cur = alt;
                }
                "displace" => {
                    let (mask_res, is_icon_source): (Option<(BgTexKey, [f32; 2])>, bool) =
                        if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                            (
                                resolve_named_target_slot(mp, rs)
                                    .map(|slot| (BgTexKey::PlaneTarget(slot), logical_size)),
                                false,
                            )
                        } else if let Some(icon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                            (
                                self.ensure_filter_icon_texture(device, queue, assets, icon),
                                true,
                            )
                        } else {
                            (None, false)
                        };
                    let Some((mask_key, mask_size)) = mask_res else {
                        continue;
                    };
                    let mask_shift = if is_icon_source {
                        origin_shift
                    } else {
                        [0.0, 0.0]
                    };
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_displace_uniform(logical_size, f, mask_size, mask_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_displace_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, mask_key);
                    let bg = &self.cached_post_linear_bgs[&(src_key, mask_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_displace"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.displace_pipeline
                            .as_ref()
                            .expect("displace_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "wave" => {
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_wave_uniform(logical_size, f, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_wave_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    let bg = &self.cached_post_linear_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_wave"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.wave_pipeline
                            .as_ref()
                            .expect("wave_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "ripple" => {
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_ripple_uniform(logical_size, f, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_ripple_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    let bg = &self.cached_post_linear_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_ripple"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.ripple_pipeline
                            .as_ref()
                            .expect("ripple_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "rays" => {
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_rays_uniform(logical_size, f, is_plane, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_rays_pipeline(device);
                    self.ensure_post_bg(device, src_key, src_key);
                    let bg = &self.cached_post_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_rays"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.rays_pipeline
                            .as_ref()
                            .expect("rays_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "layer" => {
                    let (layer_res, is_icon_source): (Option<(BgTexKey, [f32; 2])>, bool) =
                        if let Some(rs) = f.render_source.as_deref().filter(|s| !s.is_empty()) {
                            (
                                resolve_named_target_slot(mp, rs)
                                    .map(|slot| (BgTexKey::PlaneTarget(slot), logical_size)),
                                false,
                            )
                        } else if let Some(icon) = f.icon.as_deref().filter(|s| !s.is_empty()) {
                            (
                                self.ensure_filter_icon_texture(device, queue, assets, icon),
                                true,
                            )
                        } else {
                            (None, false)
                        };
                    let Some((layer_key, layer_size)) = layer_res else {
                        continue;
                    };
                    let layer_shift = if is_icon_source {
                        origin_shift
                    } else {
                        [0.0, 0.0]
                    };
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_layer_filter_uniform(logical_size, f, layer_size, layer_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_layer_filter_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, layer_key);
                    let bg = &self.cached_post_linear_bgs[&(src_key, layer_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_layer"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.layer_filter_pipeline
                            .as_ref()
                            .expect("layer_filter_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                "angular_blur" | "radial_blur" | "motion_blur" => {
                    let mode = match kind {
                        "angular_blur" => 0,
                        "radial_blur" => 1,
                        _ => 2,
                    };
                    let offset = self.stage_post_slot(
                        post_slot_cursor,
                        build_directional_blur_uniform(logical_size, f, mode, origin_shift),
                    );
                    let src_key = BgTexKey::PlaneTarget(cur);
                    self.ensure_directional_blur_pipeline(device);
                    self.ensure_post_bg_linear(device, src_key, src_key);
                    let bg = &self.cached_post_linear_bgs[&(src_key, src_key)];
                    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("dmrun_filter_dir_blur"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.plane_targets[alt].view,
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
                    rpass.set_pipeline(
                        self.directional_blur_pipeline
                            .as_ref()
                            .expect("directional_blur_pipeline ensured"),
                    );
                    if let Some([sx, sy, sw, sh]) = scissor {
                        rpass.set_scissor_rect(sx, sy, sw, sh);
                    }
                    rpass.set_bind_group(0, bg, &[offset]);
                    rpass.draw(0..4, 0..1);
                    *draw_calls += 1;
                    cur = alt;
                }
                _ => {}
            }
        }

        if let Some(cm_gpu) = trailing_cm {
            let alt = next_alt(cur);
            let offset = self.stage_plane_color_slot(color_slot_cursor, cm_gpu);
            let src_key = BgTexKey::PlaneTarget(cur);
            self.ensure_plane_color_bg(device, src_key);
            let bg = &self.cached_plane_color_bgs[&src_key];
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dmrun_filter_trailing_cm"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.plane_targets[alt].view,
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
            rpass.set_pipeline(&self.plane_color_pipeline);
            if let Some([sx, sy, sw, sh]) = scissor {
                rpass.set_scissor_rect(sx, sy, sw, sh);
            }
            rpass.set_bind_group(0, bg, &[offset]);
            rpass.draw(0..4, 0..1);
            *draw_calls += 1;
            cur = alt;
        }

        Some(cur)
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

    /// Fast 2-pass Soft-Ray GPU 2D DDA Fog-of-War:
    /// - Pass 1 (`fs_fog_vis_mask`): evaluates 12-ray Vogel disk DDA with 4-ray coarse early-out
    ///   into a compact half-logical-res `fog_vis_target` (`~300x240`, ~40x–100x fewer pixels
    ///   than 2.5K/4K HiDPI output!).
    /// - Pass 2 (`fs_fog_composite`): full-res composite reading bit-exact scene texels via
    ///   `textureLoad` and hardware bilinearly upsampled soft visibility from `fog_vis_target`.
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

        // Ensure compact half-logical-res visibility target (e.g. 304x240 for 19x15 view, <=512px).
        let vis_w = (logical_size[0] * 0.5).round().clamp(64.0, 512.0) as u32;
        let vis_h = (logical_size[1] * 0.5).round().clamp(64.0, 512.0) as u32;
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
            self.cached_post_bgs.clear();
            self.cached_post_linear_bgs.clear();
        }

        let offset = self.stage_post_slot(
            post_slot_cursor,
            PostUniformRaw {
                logical_size,
                offset_xy: [-q_cam[0], -q_cam[1]],
                p0: [eye_tile[0], eye_tile[1], fcols_f, frows_f],
                p1: [fog_mode, 32.0, 0.0, 0.0],
                color: [1.0; 4],
            },
        );

        // Pass 1: Compact soft-ray visibility mask (`Fog` -> `FogVis`).
        self.ensure_post_bg(device, BgTexKey::Fog, BgTexKey::Fog);
        let bg_mask = &self.cached_post_bgs[&(BgTexKey::Fog, BgTexKey::Fog)];
        if let Some(vis_target) = self.fog_vis_target.as_ref() {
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
            rpass.set_pipeline(&self.fog_vis_pipeline);
            rpass.set_bind_group(0, bg_mask, &[offset]);
            rpass.draw(0..4, 0..1);
            *draw_calls += 1;
        }

        // Pass 2: Full-res scene + hardware-bilinear soft visibility composite (`src_key`, `FogVis` -> `dst_key`).
        self.ensure_post_bg_linear(device, src_key, BgTexKey::FogVis);
        let bg_comp = &self.cached_post_linear_bgs[&(src_key, BgTexKey::FogVis)];
        let dst_view = self.resolve_bg_tex_view(dst_key);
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
        rpass.set_pipeline(&self.fog_composite_pipeline);
        rpass.set_bind_group(0, bg_comp, &[offset]);
        rpass.draw(0..4, 0..1);
        *draw_calls += 1;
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
        spec: spec.clone(),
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
                        spec: p.clone(),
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
    composed_cm: Option<ColorMatrixGpu>,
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

/// Check if a `PlaneGroupItem` can be inlined directly into its parent/plane draw list without an
/// offscreen render target (eliminating redundant full-screen clear+composite passes for blood
/// footprints, human mobs, and blood overlays while staying mathematically bit-exact).
fn try_inline_trivial_group(
    group: &mut PlaneGroupItem,
    instances: &mut [SpriteInstanceCompact],
    cms: &mut Vec<ColorMatrixGpu>,
) -> bool {
    if group.target.is_some()
        || !group.filters.is_empty()
        || group.transform.is_some()
        || group.blend >= 2
        || group.alpha < 0.999
    {
        return false;
    }
    let is_std_src_over = |b: u8| b == 0 || b == BLEND_BUCKET_FORCE_NEAREST;
    match group.composed_cm {
        None => {
            // Only inline when every direct child uses standard src-over blending (so nested
            // BLEND_ADD / BLEND_MULTIPLY overlays still isolate inside the group alpha if any).
            let all_std_src_over = group.items.iter().all(|it| match it {
                PlaneDrawItem::Sprites { blend_bucket, .. } => is_std_src_over(*blend_bucket),
                PlaneDrawItem::Group(_) | PlaneDrawItem::Relay { .. } => false,
            });
            all_std_src_over
        }
        Some(cm) => {
            if !is_pure_linear_rgb_tint_cm(&cm) {
                return false;
            }
            let can_distribute = group.items.iter().all(|it| match it {
                PlaneDrawItem::Sprites {
                    blend_bucket,
                    range,
                } => {
                    is_std_src_over(*blend_bucket)
                        && range
                            .clone()
                            .all(|idx| instances.get(idx as usize).is_some_and(|s| s.cm_index == 0))
                }
                PlaneDrawItem::Group(_) | PlaneDrawItem::Relay { .. } => false,
            });
            if !can_distribute {
                return false;
            }
            let cm_idx = (cms.len() as u32) + 1;
            cms.push(cm);
            for it in &group.items {
                if let PlaneDrawItem::Sprites { range, .. } = it {
                    for idx in range.clone() {
                        instances[idx as usize].cm_index = cm_idx;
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

fn prebake_sprite_color(colors: &[WireColor]) -> (u32, Option<ColorMatrixGpu>) {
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
    let parsed: Vec<_> = colors.iter().filter_map(parse_color).collect();
    if parsed.is_empty() {
        return (0xFFFF_FFFF, None);
    }
    let composed = compose_color_matrices(&parsed);
    (0xFFFF_FFFF, Some(ColorMatrixGpu::from_byond_matrix(&composed)))
}

fn encode_sprite_color(colors: &[WireColor], cms: &mut Vec<ColorMatrixGpu>) -> (u32, u32) {
    let (tint, cm_opt) = prebake_sprite_color(colors);
    if let Some(cm) = cm_opt {
        let idx = cms.len() as u32;
        cms.push(cm);
        (0xFFFF_FFFF, idx + 1)
    } else {
        (tint, 0)
    }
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
                    size: wgpu::BufferSize::new(std::mem::size_of::<ColorMatrixGpu>() as u64),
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
    ops: &[DrawOp],
    masters: &HashMap<i32, PlaneMasterInfo>,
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
        if let Some(rt) = &op.target {
            if entry.render_target.is_none() {
                entry.render_target = Some(rt.clone());
            }
        }
        if let Some(rs) = &op.source {
            if !entry.render_sources.contains(rs) {
                entry.render_sources.push(rs.clone());
            }
        }
        if let Some(filters) = &op.filters {
            for f in filters {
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
    masters: &HashMap<i32, PlaneMasterInfo>,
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
                if let Some(&sheet_idx) = icon_to_sheet.get(icon) {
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
        } else if let Some(&sheet_idx) = icon_to_sheet.get(icon) {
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
            PlaneMasterInfo {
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
            },
        );
        masters.insert(
            16,
            PlaneMasterInfo {
                plane_id: 16,
                alpha: 1.0,
                blend_mode: 0,
                color: None,
                render_target: Some("*RENDER_PLANE_EMISSIVE".into()),
                filters: Vec::new(),
            },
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
        assert_eq!(parsed.map_scaling, MapScalingMode::Fit);
        assert!((parsed.gi_intensity - 1.0).abs() < 1e-6);

        let explicit_false = r#"{"preset":"CrispPixel","resolution_scale":1.0,"smooth_camera":false,"anti_aliasing":false,"fog_of_war":false,"vsync":false,"max_fps":144,"mapScaling":"integer"}"#;
        let parsed_false: RenderSettings =
            serde_json::from_str(explicit_false).expect("explicit false should deserialize");
        assert!(!parsed_false.smooth_camera);
        assert!(!parsed_false.fog_of_war);
        assert!(!parsed_false.vsync);
        assert_eq!(parsed_false.max_fps, 144);
        assert_eq!(parsed_false.map_scaling, MapScalingMode::Integer);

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
            composed_cm: Some(blood_cm),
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

        // 2. Semi-transparent ghost (`alpha < 1.0`) MUST stay offscreen to prevent double-blending!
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
                range: 0..1,
            }],
        };
        assert!(!try_inline_trivial_group(&mut ghost_group, &mut instances, &mut cms));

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

        // `reduce_plane_filters` skips heavy cosmetic filters while keeping lighting masks & color matrices.
        for skipped in ["bloom", "drop_shadow", "blur", "outline"] {
            assert!(should_skip_plane_filter(skipped, true));
            assert!(!should_skip_plane_filter(skipped, false));
        }
        for preserved in ["alpha", "color", "rays", "wave", "angular_blur"] {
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
                              dmi_anim: Option<Box<PreparedDmiAnim>>,
                              has_movement_state: bool,
                              has_finite_loop: bool,
                              oversized_sheet: bool| PreparedStaticOp {
            plane: 0,
            sort_key: OpSortKey {
                plane: 0,
                layer: 2.0,
                sub: 0.0,
                screen: false,
                side_y: None,
                side_row: None,
                seq: id,
            },
            kind: PreparedStaticKind::Sprite {
                id,
                icon: icon.to_string(),
                state: state.to_string(),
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
            Some(Box::new(finite_anim)),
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
            self.prepared_static_ops.clear();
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
            name: format!("tile_{id}"),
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
            name: format!("pad_{id}"),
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
        let settings = RenderSettings {
            preset: GraphicsPreset::Ultra,
            anti_aliasing: false,
            fog_of_war: false,
            smooth_camera: false,
            ..Default::default()
        };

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
        let settings = RenderSettings {
            preset: GraphicsPreset::Ultra,
            anti_aliasing: false,
            fog_of_war: false,
            smooth_camera: false,
            ..Default::default()
        };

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
        let settings = RenderSettings {
            preset: GraphicsPreset::Ultra,
            anti_aliasing: false,
            fog_of_war: false,
            smooth_camera: false,
            ..Default::default()
        };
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
}
