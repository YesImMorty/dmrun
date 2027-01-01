pub mod settings;
pub use settings::{AntiAliasing, Bloom, Tonemap};
pub mod atlas;
pub mod compositor;
pub mod compute_particles;
pub mod filters;
pub mod maptext;
pub mod pipeline;
pub mod radiance_cascades;
pub mod render_graph;
pub mod scene_pace;
pub mod sprite_particles;

pub use atlas::{
    ATLAS_GUTTER_PX, AtlasAllocOutcome, AtlasRegion, GpuMegaAtlas, MEGA_ATLAS_MAX_LAYERS,
    MEGA_ATLAS_MAX_LAYERS_IGPU, MEGA_ATLAS_SIZE, MegaAtlasStats, ShelfAtlasAllocator,
    max_atlas_layers_for_gpu, max_atlas_layers_for_tier_and_vram, next_atlas_layer_count,
};
pub use compositor::{
    DEFAULT_MAX_FPS, DISCRETE_GPU_MAX_OUTPUT_DIM, GraphicsPreset, IGPU_MAX_GROUP_DEPTH,
    IGPU_MAX_OUTPUT_DIM, MapScalingMode, RenderSettings, RenderTelemetry, SceneExtras,
    StageViewport, WgpuCompositor,
};
pub use compute_particles::{
    GpuParticle, GpuParticleEmitter, GpuParticleSystem, MAX_GPU_EMITTERS, MAX_GPU_PARTICLES,
    PARTICLE_WORKGROUP_SIZE, ParticleEmitterDesc, ParticleSimUniform, extract_emitters_from_view,
    pack_gpu_emitters,
};
pub use filters::{GaussianKernelParams, compute_gaussian_kernel, invert_linear_2x2};
pub use maptext::{
    MaptextEngine, MaptextHAlign, MaptextRun, MaptextStyle, MaptextVAlign, ParsedMaptext,
    RasterizedMaptext, parse_maptext_html,
};
pub use pipeline::{
    ColorFilterUniformRaw, ColorMatrixGpu, GpuBackendInfo, GpuContext, GpuRecoveryAction,
    GpuRecoveryState, PostUniformRaw, SpriteInstanceCompact, SpriteInstanceRaw, ViewportUniformRaw,
    pack_rgba8_unorm,
};
pub use radiance_cascades::{
    OccluderRect2D, PointLight2D, RC_CASCADE_ATLAS_SIZE, RC_CASCADE_LEVELS, RC_SCENE_SIZE,
    RadianceCascadeUniform, RadianceCascadesPass, RadianceCompositeUniform, RadianceSceneGrid,
    build_radiance_scene_grid, cascade_interval,
};
pub use render_graph::{
    CompiledRenderGraph, GraphResourceDesc, GraphResourceId, PassKind, PlaneSpec,
    RenderGraphBuilder, RenderGraphStats, RenderPassNode, ResourceKind, ResourceLifetime,
    TextureFormatDesc, TransientTexturePool,
};
pub use scene_pace::{
    DEFAULT_IN_FLIGHT_SAFETY_TIMEOUT, DMI_FLIP_WAKE_MARGIN, ScenePace, ScenePaceAction,
    dmi_state_next_change_ds, ds_delta_to_instant, next_anim_tracks_change_ds,
    next_app_anim_change_ds, next_core_tracks_change_ds, next_view_scene_change_at,
};
pub use sprite_particles::{
    EmittedParticleQuad, FALLBACK_PARTICLE_DOT_KEY, LiveParticle, ParticleSpecParsed,
    SpriteParticleEmitter, SpriteParticleManager, project_particle,
};

/// Embedded WGSL shader source for all native 3A GPU compositor, compute particle, and GI passes.
pub const SHADERS_WGSL: &str = include_str!("shaders.wgsl");
