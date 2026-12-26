pub mod animate_state;
pub mod assets;
pub mod camera;
pub mod color;
pub mod dmi;
pub mod flatten;
pub mod layer;
pub mod overscan;
pub mod transform;
pub mod units;

pub use animate_state::{
    ActiveFlick, AnimationState, DEFAULT_FLICK_DURATION_SEC, app_has_active_animation,
    app_has_any_tracks, app_has_root_alpha_tracks, dmi_state_duration_sec,
    protocol_slice_to_core, protocol_tracks_to_core, sample_app_at, sample_core_tracks_for_app,
    sample_filter_at, sampled_color_to_wire,
};
pub use assets::{AssetManager, DecodedSpriteSheet};
pub use camera::{
    CameraFollow, FogGrid, HitResult, StepGlide, ViewportConfig, ZoomMode, build_fog_grid,
    build_hit_test_ops, build_hit_test_ops_animated, build_hit_test_ops_with_anim,
    compute_stage_present_rect, departing_view_edge, hit_test,
};
pub use color::{
    COLOR_IDENTITY, ColorMatrix, apply_color_chain_rgba, apply_color_matrix_rgba,
    compose_color_matrices, parse_color,
};
pub use dmi::{
    DmiMetadata, DmiState, DmiTimelineTracker, MOVEMENT_STATE_PREFIX, dir_to_slot, frame_uv_rect,
    lookup_state, parse_dmi_description, parse_dmi_from_png, select_frame_index,
    select_frame_index_with_loop, try_frame_uv_rect, try_frame_uv_rect_ext,
};
pub use flatten::{
    DrawOp, FLOAT_PLANE, FlattenAnimCtx, MaptextOp, PLANE_MASTER, RESET_ALPHA, SubmapBatch,
    SubmapDrawOp, extract_submap_batches, extract_submap_batches_from_view, flatten_atom,
    flatten_atom_animated, flatten_atom_with_side_map, flatten_atom_with_side_map_glide,
    flatten_atom_with_side_map_glide_alpha, is_secondary_map_screen_loc, parse_screen_loc,
    parse_screen_positions, sample_loc_effective_alpha, split_secondary_map_screen_loc,
};
pub use layer::{
    BACKGROUND_LAYER, EFFECTS_LAYER, SIDE_MAP, TOPDOWN_LAYER, compare_depth, compare_draw_ops,
    compare_layers, infer_side_map, order_grouped_ops, side_map_glide_row_delta,
    side_map_offset_row, side_map_row, side_map_step_row, sort_draw_ops,
};
pub use overscan::{
    PlateMasterInfo, PlateRelayOp, compute_overscan_planes, is_game_color_plate,
    select_active_game_color_plate,
};
pub use transform::{Affine2D, compose_transform, inverse_point};
pub use units::{DpiScale, LogicalPx, LogicalVec2, PhysicalPx, PhysicalVec2, TILE_LOGICAL};
