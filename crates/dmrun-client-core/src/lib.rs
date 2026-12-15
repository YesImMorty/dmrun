//! # `dmrun-client-core` — Shared Pure-Rust Client Core (Native + Web WASM)
//!
//! `dmrun-client-core` is the single source of truth for deterministic, platform-independent
//! BYOND/DMRun client semantics shared across:
//!
//! - **Native desktop client (`native-client/`)**: links `dmrun-client-core` directly with
//!   zero runtime overhead alongside `wgpu` rendering, `rodio` 3A spatial audio, and `wry` WebView.
//! - **Web browser client (`client/`)**: compiles cleanly to `wasm32-unknown-unknown` with zero
//!   OS, GUI, or networking dependencies, exposing JSON/primitive bridge entrypoints in
//!   [`wasm_abi`] for direct use from JavaScript.
//!
//! ## Modules
//!
//! - [`screen_loc`]: Exact BYOND `screen_loc` coordinate/range parser, secondary-map detector,
//!   and click-location formatter.
//! - [`glide`]: Smooth step/throw glide interpolation (`StepGlide`, `compute_step_glide`),
//!   including `NO_STEPS = -1.0` snapping and corner-turn handling.
//! - [`browse_rules`]: Docked/utility browser classification, hidden geometry detection,
//!   TGUI chat sequence normalization, `browse()`/`winset()` option parsing, and docked-ready
//!   handshake matching.
//! - [`audio_math`]: Canonical BYOND sound status bitflags (`SOUND_MUTE = 1`, `SOUND_PAUSED = 2`,
//!   `SOUND_STREAM = 4`, `SOUND_UPDATE = 16`), playback rate calculation, and 3-bus audio routing.
//! - [`macro_rules`]: BYOND key normalization, `.dmf` macro lookup precedence
//!   (`Alt+Ctrl+Shift+Key -> Key -> Any`, `+UP` release suffix), and `[[*]]` command substitution.
//! - [`graphics_quality`]: Graphics presets and linear-light reference equations.
//! - [`prediction`]: Tile walkability, movement replay and correction smoothing.
//! - [`replay_player`]: DMRREC1 range reading, playback, and viewport slicing.
//! - [`acoustics`]: Wall, vacuum, panning and reverb parameters.
//! - [`acoustic_hud`]: Bounded directional sound cues.
//! - [`interaction_lens`]: Cursor magnifier placement and sampling geometry.
//! - [`scene_math`]: Color passes, affine transforms, depth ordering and fog.
//! - [`view_delta`]: Compact order and pose updates.
//! - [`wasm_abi`]: Zero-external-dependency C/WASM-friendly JSON and scalar bridge functions.

pub mod acoustic_hud;
pub mod acoustics;
pub mod animate;
pub mod audio_math;
pub mod browse_rules;
pub mod glide;
pub mod graphics_quality;
mod grid;
pub mod interaction_lens;
pub mod macro_rules;
pub mod prediction;
pub mod replay_player;
pub mod scene_math;
pub mod screen_loc;
pub mod view_delta;
pub mod wasm_abi;

pub use animate::{
    AFFINE_IDENTITY, ANIMATION_CONTINUE, ANIMATION_END_NOW, ANIMATION_LINEAR_TRANSFORM,
    ANIMATION_PARALLEL, ANIMATION_RELATIVE, AnimBaseOffsets, AnimColor, AnimTrackMode, AnimValue,
    BACK_EASING, BOUNCE_EASING, CIRCULAR_EASING, CUBIC_EASING, CoreAnimSlice, CoreAnimStep,
    CoreAnimTrack, EASE_IN, EASE_OUT, ELASTIC_EASING, JUMP_EASING, LINEAR_EASING, QUAD_EASING,
    SINE_EASING, SampledAnim, compose_affine, compose_relative_value, easing, lerp_hex_color,
    parse_hex_color, sample_tracks, tracks_end_time, transform_lerp,
};
pub use audio_math::{
    AudioBus, DEFAULT_SAMPLE_RATE, SOUND_MUTE, SOUND_PAUSED, SOUND_STREAM, SOUND_UPDATE,
    classify_sound_bus_from_meta, playback_rate_of,
};
pub use browse_rules::{
    BrowserRole, classify_browser_role, extract_asset_cache_confirm_href,
    fix_empty_sequence_json, hidden_browser_geometry, hidden_browser_geometry_frameless,
    is_always_hidden_utility, is_docked_browser_ready_href, is_docked_skin_browser,
    is_floating_browser, is_headless_background_browser, is_initially_hidden_control,
    is_known_docked_panel, is_map_overlay_browser, is_script_only_tgui_shell,
    is_utility_browser_id, normalize_tgui_chat_message, parse_browse_options, parse_pos_pair,
    parse_size_pair, parse_skin_flag, strip_html_tags,
};
pub use glide::{
    MAX_BURST_GLIDE_TILES, MAX_STEP_INTERVAL_MS, MAX_THROW_GLIDE_TILES, StepGlide,
    compute_step_glide, compute_step_glide_with_authority, compute_trajectory_glide,
    compute_trajectory_glide_with_authority,
};
pub use macro_rules::{
    byond_key_to_move_dir, lookup_macro_command, macro_lookup_candidates,
    normalize_byond_key_name, split_macro_command_lines, substitute_macro_command,
    substitute_macro_key,
};
pub use screen_loc::{
    TILE_SIZE_PX, format_click_screen_loc, format_click_screen_loc_with_tile,
    is_secondary_map_screen_loc, parse_screen_loc, parse_screen_positions,
};

pub use acoustic_hud::{
    AcousticCategory, AcousticHudMode, AcousticHudState, AcousticPulse, ActiveAcousticArc,
};
pub use acoustics::{AcousticGrid, AcousticSettings, SpatialAcoustics, compute_spatial_acoustics};
pub use graphics_quality::{
    AntiAliasingMode, BloomLevel, GpuPreference, GraphicsPreset, MapScalingMode, RenderSettings,
    TonemapMode, VisibleLight, apply_emissive_protected_ao, carve_raytraced_shadow,
    composite_radiance_pixel, cone_shadow_penumbra, extract_physical_emission, linear_to_srgb,
    radiative_transfer_step, soft_shoulder_tonemap, srgb_to_linear, temporal_multibounce_emit,
    VolumetricSettings, volumetric_beam_scatter, volumetric_dust_modulate,
};
pub use interaction_lens::{LensConfig, LensLayout, compute_lens_layout};
pub use prediction::{
    PendingMoveInput, PendingPixelMoveInput, PixelMoveConfig, PredictionEngine, PredictionStats,
    TileWalkability, delta_to_dir, dir_to_delta,
};
pub use replay_player::{ReplayPlayer, ReplayTimeline, ReplayWorldState};
pub use scene_math::{
    Depth, FogGrid, Transform2D, apply_color_matrix_chain, apply_color_matrix_clamped,
    build_fog_grid, compare_depth, compare_layers, infer_side_map, side_map_glide_row_delta,
    side_map_offset_row, side_map_row, side_map_step_row, SIDE_MAP, BACKGROUND_LAYER, TOPDOWN_LAYER,
    EFFECTS_LAYER, COLOR_IDENTITY,
};
pub use view_delta::{
    OrderError, OrderRun, Pose, PoseDelta, apply_pose_delta, expand_order_rle, resolve_order,
};
