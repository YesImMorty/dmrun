use crate::{
    acoustic_hud::{AcousticCategory, AcousticHudState},
    acoustics::{compute_with_settings, AcousticGrid, AcousticSettings},
    graphics_quality::{
        composite_radiance_pixel, extract_physical_emission, linear_to_srgb,
        radiative_transfer_step, soft_shoulder_tonemap, srgb_to_linear, RenderSettings,
    },
    prediction::{
        PendingMoveInput, PendingPixelMoveInput, PixelMoveConfig, PredictionEngine, TileWalkability,
    },
    replay_player::{self, ReplayArchiveHeader, ReplayPlayer, ReplaySeekIndex, ReplaySegmentBody},
    scene_math::{apply_color_matrix_chain, build_fog_grid},
    view_delta::{apply_pose_delta, resolve_order, OrderRun, Pose, PoseDelta},
};
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize};
use std::cell::RefCell;
use std::ptr::{null, null_mut};

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static REPLAY: RefCell<ReplaySession> = RefCell::default();
    static PREDICTION: RefCell<PredictionEngine> = RefCell::new(PredictionEngine::new());
    static AUDIO: RefCell<(AcousticGrid, AcousticSettings)> = RefCell::default();
    static HUD: RefCell<AcousticHudState> = RefCell::default();
    static CUE: RefCell<[f32;6]> = const { RefCell::new([0.0;6]) };
}

/// Reserve a host-writable region. No host-supplied pointer is dereferenced.
#[no_mangle]
pub extern "C" fn dmrun_input(len: usize) -> *mut u8 {
    reserve_input(len, 8 * 1024 * 1024)
}

/// Larger bounded input region for replay metadata and uncompressed segments.
#[no_mangle]
pub extern "C" fn dmrun_replay_input(len: usize) -> *mut u8 {
    reserve_input(len, replay_player::MAX_SEGMENT + 65536)
}

fn reserve_input(len: usize, limit: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|bytes| {
        bytes.clear();
        if len == 0 || len > limit || bytes.try_reserve(len).is_err() {
            return null_mut();
        }
        bytes.resize(len, 0);
        bytes.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn dmrun_output_len() -> usize {
    BUFFER.with_borrow(Vec::len)
}

fn read<T: DeserializeOwned>() -> Option<T> {
    BUFFER.with_borrow_mut(|bytes| {
        let value = serde_json::from_slice(bytes).ok();
        bytes.clear();
        value
    })
}

fn json(value: &impl Serialize) -> *const u8 {
    BUFFER.with_borrow_mut(|bytes| {
        bytes.clear();
        if serde_json::to_writer(&mut *bytes, value).is_err() {
            bytes.clear();
            return null();
        }
        bytes.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn dmrun_normalize_graphics_quality() -> *const u8 {
    let Some(settings) = read::<RenderSettings>() else {
        return null();
    };
    json(&settings)
}

#[no_mangle]
pub extern "C" fn dmrun_srgb_to_linear(value: f32) -> f32 {
    srgb_to_linear(value)
}

#[no_mangle]
pub extern "C" fn dmrun_linear_to_srgb(value: f32) -> f32 {
    linear_to_srgb(value)
}

#[derive(Deserialize)]
struct Grid {
    #[serde(default)]
    cx: i32,
    #[serde(default)]
    cy: i32,
    rx: i32,
    ry: i32,
    #[serde(alias = "sightOpaque")]
    sight_opaque: Option<String>,
    #[serde(alias = "sightTurfOpaque")]
    sight_turf_opaque: Option<String>,
    #[serde(alias = "sightShade")]
    sight_shade: Option<String>,
    #[serde(default)]
    dense_atoms: Vec<(i32, i32)>,
    vacuum: Option<String>,
}

#[derive(Deserialize)]
struct Reconcile {
    x: i32,
    y: i32,
    z: Option<i32>,
    ack_seq: Option<u32>,
    now_ms: f64,
    grid: Option<Grid>,
    rtt_ms: Option<f32>,
}

fn update_oracle(engine: &mut PredictionEngine, grid: Option<Grid>, rtt: Option<f32>) {
    if let Some(g) = grid {
        *engine.walkability_mut() = TileWalkability::from_masks(
            g.cx,
            g.cy,
            g.rx,
            g.ry,
            g.sight_turf_opaque.as_deref(),
            g.sight_opaque.as_deref(),
            g.dense_atoms,
        );
    }
    if let Some(rtt) = rtt {
        engine.set_rtt_ms(rtt);
    }
}

fn snapshot(engine: &PredictionEngine, input: Option<PendingMoveInput>) -> *const u8 {
    #[derive(Serialize)]
    struct Snapshot {
        input: Option<PendingMoveInput>,
        predicted: (i32, i32),
        authoritative: (i32, i32),
        offset_px: [f32; 2],
        glide: Option<crate::StepGlide>,
        stats: crate::PredictionStats,
    }
    json(&Snapshot {
        input,
        predicted: engine.predicted_tile(),
        authoritative: engine.authoritative_tile(),
        offset_px: engine.reconcile_offset_px(),
        glide: engine.step_glide(),
        stats: engine.stats(),
    })
}

#[no_mangle]
pub extern "C" fn dmrun_prediction_reset() {
    PREDICTION.with_borrow_mut(PredictionEngine::reset)
}

/// JSON {x,y,now_ms,z?,ack_seq?,rtt_ms?,grid?}. Omitted grids retain the last oracle.
#[no_mangle]
pub extern "C" fn dmrun_prediction_reconcile() -> *const u8 {
    let Some(req) = read::<Reconcile>() else {
        return null();
    };
    PREDICTION.with_borrow_mut(|engine| {
        if engine.is_stale_ack(req.ack_seq) {
            return snapshot(engine, None);
        }
        update_oracle(engine, req.grid, req.rtt_ms);
        engine.reconcile(req.x, req.y, req.z, req.ack_seq, req.now_ms);
        snapshot(engine, None)
    })
}

/// Scalar inputs, JSON snapshot. A blocked step has a null input.
#[no_mangle]
pub extern "C" fn dmrun_prediction_step(
    dir: u8,
    now_ms: f64,
    glide_size: f32,
    tick_ms: f64,
) -> *const u8 {
    PREDICTION.with_borrow_mut(|engine| {
        let input = engine.predict_move_with_glide(dir, now_ms, glide_size, tick_ms);
        snapshot(engine, input)
    })
}

#[no_mangle]
pub extern "C" fn dmrun_prediction_tick(dt_secs: f32) -> *const u8 {
    PREDICTION.with_borrow_mut(|engine| {
        engine.tick_smoothing(dt_secs);
        snapshot(engine, None)
    })
}

/// Load {grid,settings?} once per view, returning one on success.
#[no_mangle]
pub extern "C" fn dmrun_set_acoustic_grid() -> u32 {
    #[derive(Deserialize)]
    struct Request {
        grid: Grid,
        #[serde(default)]
        settings: AcousticSettings,
    }
    let Some(Request { grid: g, settings }) = read::<Request>() else {
        return 0;
    };
    let grid = AcousticGrid::from_masks(
        g.cx,
        g.cy,
        g.rx,
        g.ry,
        g.sight_turf_opaque.as_deref(),
        g.sight_opaque.as_deref(),
        g.vacuum.as_deref(),
    );
    AUDIO.set((grid, settings));
    1
}

/// Packed scalar: wall count in bits 0..30 and vacuum in bit 31.
#[no_mangle]
pub extern "C" fn dmrun_raycast_occlusion(lx: i32, ly: i32, sx: i32, sy: i32) -> u32 {
    AUDIO.with_borrow(|(grid, _)| {
        let (hits, vacuum) = grid.raycast_occlusion(lx, ly, sx, sy);
        hits | (u32::from(vacuum) << 31)
    })
}

/// Fixed Float32Array(6) in SpatialAcoustics field order. Reused per cue,
/// independent of the JSON buffer and dmrun_output_len.
#[no_mangle]
pub extern "C" fn dmrun_spatial_acoustics(
    lx: i32,
    ly: i32,
    sx: i32,
    sy: i32,
    falloff: f32,
) -> *const f32 {
    let p =
        AUDIO.with_borrow(|(grid, s)| compute_with_settings(grid, (lx, ly), (sx, sy), falloff, *s));
    CUE.with_borrow_mut(|cue| {
        *cue = [
            p.lowpass_cutoff_hz,
            p.occlusion_gain,
            p.reverb_mix,
            p.pan_l,
            p.pan_r,
            p.wall_hits as f32,
        ];
        cue.as_ptr()
    })
}

/// Allocation-free push. Categories 0..=5 are footstep, machinery, alarm,
/// impact, speech and other. Returns 1 if accepted, including merges.
#[no_mangle]
pub extern "C" fn dmrun_acoustic_hud_push(
    dx: f32,
    dy: f32,
    gain: f32,
    wall_hits: u32,
    vacuum: u32,
    bus_eligible: u32,
    category: u32,
    now_ms: f64,
) -> u32 {
    if !now_ms.is_finite() || now_ms < 0. {
        return 0;
    }
    let category = match category {
        0 => AcousticCategory::Footstep,
        1 => AcousticCategory::Machinery,
        2 => AcousticCategory::Alarm,
        3 => AcousticCategory::Impact,
        4 => AcousticCategory::Speech,
        _ => AcousticCategory::Other,
    };
    HUD.with_borrow_mut(|hud| {
        let pulse = hud.push_spatial(
            dx,
            dy,
            gain,
            wall_hits.min(u8::MAX as u32) as u8,
            vacuum != 0,
            bus_eligible != 0,
            category,
            now_ms as u64,
        );
        u32::from(pulse.is_some())
    })
}

/// JSON array of active arcs in clockwise order.
#[no_mangle]
pub extern "C" fn dmrun_acoustic_hud_sample(now_ms: f64) -> *const u8 {
    if !now_ms.is_finite() || now_ms < 0. {
        BUFFER.with_borrow_mut(Vec::clear);
        return null();
    }
    HUD.with_borrow(|hud| json(&hud.active_pulses(now_ms as u64)))
}

#[no_mangle]
pub extern "C" fn dmrun_acoustic_hud_reset() {
    HUD.with_borrow_mut(AcousticHudState::reset)
}

/// JSON [cursor_x, cursor_y, viewport_w, viewport_h, config].
/// Returns JSON null for a hidden lens.
#[no_mangle]
pub extern "C" fn dmrun_interaction_lens_layout() -> *const u8 {
    let Some((x, y, w, h, cfg)) = read::<(f32, f32, f32, f32, crate::LensConfig)>() else {
        return null();
    };
    json(&crate::compute_lens_layout(x, y, w, h, cfg))
}

#[no_mangle]
pub extern "C" fn dmrun_apply_color_matrix_chain() -> *const u8 {
    #[derive(Deserialize)]
    struct Request {
        rgba: [f32; 4],
        matrices: Vec<[f32; 20]>,
        #[serde(default)]
        preserve_transparent: bool,
    }
    let Some(req) = read::<Request>() else {
        return null();
    };
    json(&apply_color_matrix_chain(
        req.rgba,
        &req.matrices,
        req.preserve_transparent,
    ))
}

/// JSON {rx,ry,sightOpaque,sightTurfOpaque?,sightShade?} to raw RGBA8.
#[no_mangle]
pub extern "C" fn dmrun_build_fog_grid() -> *const u8 {
    let Some(g) = read::<Grid>() else {
        return null();
    };
    let Some(fog) = build_fog_grid(
        g.sight_shade.as_deref(),
        g.sight_opaque.as_deref(),
        g.sight_turf_opaque.as_deref(),
        g.rx,
        g.ry,
    ) else {
        return null();
    };
    let ptr = fog.rgba.as_ptr();
    BUFFER.set(fog.rgba);
    ptr
}

/// JSON {previous,runs?,legacy?}. Keep omitted runs distinct from explicit null.
#[no_mangle]
pub extern "C" fn dmrun_expand_order_rle() -> *const u8 {
    fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<Vec<OrderRun>>>, D::Error> {
        Option::deserialize(d).map(Some)
    }
    #[derive(Deserialize)]
    struct Request {
        previous: Vec<u64>,
        #[serde(default, deserialize_with = "present")]
        runs: Option<Option<Vec<OrderRun>>>,
        #[serde(default)]
        legacy: Vec<u64>,
    }
    let Some(req) = read::<Request>() else {
        return null();
    };
    let runs = req.runs.as_ref().map(Option::as_deref);
    let Ok(ids) = resolve_order(&req.previous, runs, &req.legacy) else {
        return null();
    };
    json(&ids)
}

/// JSON [previousPose, [id,x,y,sx,sy,dir,glide]].
#[no_mangle]
pub extern "C" fn dmrun_apply_pose_delta() -> *const u8 {
    let Some((p, d)) = read::<(Pose, PoseDelta)>() else {
        return null();
    };
    json(&apply_pose_delta(p, d))
}

/// Reference lighting operations for shader parity checks. Pass JSON arrays
/// in the same argument order as the Rust functions. Colors are RGB triples.
#[no_mangle]
pub extern "C" fn dmrun_extract_physical_emission() -> *const u8 {
    type Rgb = [f32; 3];
    let Some((base, light, avg, alpha, wall)) = read::<(Rgb, Rgb, Rgb, f32, f32)>() else {
        return null();
    };
    json(&extract_physical_emission(base, light, avg, alpha, wall))
}

/// Returns [radiance, transmittance].
#[no_mangle]
pub extern "C" fn dmrun_radiative_transfer_step() -> *const u8 {
    let Some((r, t, e, sigma, step, d)) = read::<([f32; 3], f32, [f32; 3], f32, f32, f32)>() else {
        return null();
    };
    json(&radiative_transfer_step(r, t, e, sigma, step, d))
}

#[no_mangle]
pub extern "C" fn dmrun_composite_radiance_pixel() -> *const u8 {
    let Some((base, gi, vis, intensity, ao)) = read::<([f32; 3], [f32; 3], f32, f32, f32)>() else {
        return null();
    };
    json(&composite_radiance_pixel(base, gi, vis, intensity, ao))
}

#[no_mangle]
pub extern "C" fn dmrun_soft_shoulder_tonemap() -> *const u8 {
    let Some(rgb) = read::<[f32; 3]>() else {
        return null();
    };
    json(&soft_shoulder_tonemap(rgb))
}

fn pixel_snapshot(engine: &PredictionEngine, input: Option<PendingPixelMoveInput>) -> *const u8 {
    #[derive(Serialize)]
    struct Snapshot {
        input: Option<PendingPixelMoveInput>,
        predicted_px: [f32; 2],
        authoritative_px: [f32; 2],
        visual_px: [f32; 2],
        offset_px: [f32; 2],
        stats: crate::PredictionStats,
    }
    json(&Snapshot {
        input,
        predicted_px: engine.predicted_px(),
        authoritative_px: engine.authoritative_px(),
        visual_px: engine.visual_world_px(),
        offset_px: engine.reconcile_offset_px(),
        stats: engine.stats(),
    })
}

/// JSON {x_px,y_px,now_ms,config?,z?,ack_seq?,grid?,rtt_ms?}.
#[no_mangle]
pub extern "C" fn dmrun_prediction_reconcile_pixel() -> *const u8 {
    #[derive(Deserialize)]
    struct Request {
        x_px: f32,
        y_px: f32,
        z: Option<i32>,
        ack_seq: Option<u32>,
        now_ms: f64,
        config: Option<PixelMoveConfig>,
        grid: Option<Grid>,
        rtt_ms: Option<f32>,
    }
    let Some(req) = read::<Request>() else {
        return null();
    };
    PREDICTION.with_borrow_mut(|e| {
        if !e.is_stale_ack(req.ack_seq) {
            let config = req.config.or_else(|| e.pixel_config()).unwrap_or_default();
            if !config.is_valid() {
                return null();
            }
            update_oracle(e, req.grid, req.rtt_ms);
            e.reconcile_pixel(req.x_px, req.y_px, req.z, req.ack_seq, req.now_ms, config);
        }
        pixel_snapshot(e, None)
    })
}

#[no_mangle]
pub extern "C" fn dmrun_prediction_pixel_step(dir: u8, now_ms: f64) -> *const u8 {
    PREDICTION.with_borrow_mut(|e| {
        let input = e.predict_pixel_move(dir, now_ms);
        pixel_snapshot(e, input)
    })
}

#[no_mangle]
pub extern "C" fn dmrun_prediction_pixel_tick(dt_secs: f32) -> *const u8 {
    PREDICTION.with_borrow_mut(|e| {
        e.tick_smoothing(dt_secs);
        pixel_snapshot(e, None)
    })
}

/// JSON [previous, dx, dy, glide_size, tick_ms, now_ms, authority_time_ms].
#[no_mangle]
pub extern "C" fn dmrun_trajectory_glide_with_authority() -> *const u8 {
    type Args = (
        Option<crate::StepGlide>,
        f32,
        f32,
        f32,
        f64,
        f64,
        Option<f64>,
    );
    let Some((prev, dx, dy, size, tick, now, auth)) = read::<Args>() else {
        return null();
    };
    json(&crate::compute_trajectory_glide_with_authority(
        prev, dx, dy, size, tick, now, auth,
    ))
}

/// JSON [linear_rgb, cone_weight, radial_falloff, ray_vis, strength].
#[no_mangle]
pub extern "C" fn dmrun_volumetric_scatter() -> *const u8 {
    let Some((light, cone, radial, vis, strength)) = read::<([f32; 3], f32, f32, f32, f32)>()
    else {
        return null();
    };
    json(&crate::volumetric_beam_scatter(
        light, cone, radial, vis, strength,
    ))
}

#[no_mangle]
pub extern "C" fn dmrun_carve_raytraced_shadow() -> *const u8 {
    let Some((light, vis, floor)) = read::<([f32; 3], f32, f32)>() else {
        return null();
    };
    json(&crate::carve_raytraced_shadow(light, vis, floor))
}

#[no_mangle]
pub extern "C" fn dmrun_apply_emissive_protected_ao(ao: f32, alpha: f32) -> f32 {
    crate::apply_emissive_protected_ao(ao, alpha)
}

#[no_mangle]
pub extern "C" fn dmrun_temporal_multibounce_emit() -> *const u8 {
    let Some((gi, albedo, factor)) = read::<([f32; 3], [f32; 3], f32)>() else {
        return null();
    };
    json(&crate::temporal_multibounce_emit(gi, albedo, factor))
}

#[no_mangle]
pub extern "C" fn dmrun_cone_shadow_penumbra(distance: f32, t: f32, bulb: f32) -> f32 {
    crate::cone_shadow_penumbra(distance, t, bulb)
}

#[derive(Default)]
struct ReplaySession {
    header: Option<(ReplayArchiveHeader, u32)>,
    index: Option<ReplaySeekIndex>,
    player: Option<ReplayPlayer>,
}

fn parse_bytes<T>(parse: impl FnOnce(&[u8]) -> replay_player::ReplayResult<T>) -> Option<T> {
    BUFFER.with_borrow_mut(|bytes| {
        let result = parse(bytes).ok();
        bytes.clear();
        result
    })
}

/// Raw DMRREC1 prefix -> [header, flags, segments_start]. Starts a new session.
#[no_mangle]
pub extern "C" fn dmrun_replay_parse_header() -> *const u8 {
    let Some((h, flags, start)) = parse_bytes(replay_player::parse_header) else {
        return null();
    };
    let out = json(&(&h, flags, start));
    REPLAY.set(ReplaySession {
        header: Some((h, flags)),
        ..Default::default()
    });
    out
}

/// Raw 52-byte tail -> [index_offset, index_len, sha256_bytes].
#[no_mangle]
pub extern "C" fn dmrun_replay_parse_footer_locator() -> *const u8 {
    parse_bytes(replay_player::parse_footer_locator).map_or(null(), |f| json(&f))
}

/// Raw 24-byte segment header plus payload -> header. Inflate externally.
#[no_mangle]
pub extern "C" fn dmrun_replay_parse_segment() -> *const u8 {
    parse_bytes(|bytes| replay_player::parse_segment(bytes).map(|(h, _)| h))
        .map_or(null(), |h| json(&h))
}

/// Parse the JSON index. With a prior header this initializes the player.
/// Standalone indexes also support dmrun_replay_segment_for_tick.
#[no_mangle]
pub extern "C" fn dmrun_replay_parse_seek_index() -> *const u8 {
    let Some(idx) = parse_bytes(replay_player::parse_seek_index) else {
        return null();
    };
    let out = json(&idx);
    REPLAY.with_borrow_mut(|session| {
        if let Some((h, flags)) = &session.header {
            session.player = Some(ReplayPlayer::new(h.clone(), *flags, idx));
        } else {
            session.index = Some(idx);
        }
    });
    out
}

#[no_mangle]
pub extern "C" fn dmrun_replay_segment_for_tick(tick: u32) -> i32 {
    REPLAY.with_borrow(|session| {
        session
            .player
            .as_ref()
            .map(|p| &p.index)
            .or(session.index.as_ref())
            .and_then(|idx| replay_player::segment_for_tick(idx, tick))
            .map_or(-1, |i| i as i32)
    })
}

/// Input is the uncompressed JSON body. Return 1 on success.
#[no_mangle]
pub extern "C" fn dmrun_replay_load_segment(i: usize) -> u32 {
    let Some(body) = read::<ReplaySegmentBody>() else {
        return 0;
    };
    REPLAY.with_borrow_mut(|s| {
        u32::from(
            s.player
                .as_mut()
                .is_some_and(|p| p.load_segment(i, body).is_ok()),
        )
    })
}

#[no_mangle]
pub extern "C" fn dmrun_replay_unload_segment(i: usize) {
    REPLAY.with_borrow_mut(|s| {
        if let Some(p) = &mut s.player {
            p.unload_segment(i)
        }
    })
}

fn with_player(
    op: impl FnOnce(&mut ReplayPlayer) -> replay_player::ReplayResult<*const u8>,
) -> *const u8 {
    BUFFER.with_borrow_mut(Vec::clear);
    REPLAY.with_borrow_mut(|s| s.player.as_mut().and_then(|p| op(p).ok()).unwrap_or(null()))
}

#[no_mangle]
pub extern "C" fn dmrun_replay_seek_tick(tick: u32) -> *const u8 {
    with_player(|p| {
        p.seek_tick(tick)?;
        Ok(json(&p.timeline))
    })
}

#[no_mangle]
pub extern "C" fn dmrun_replay_step_delta(delta: i32) -> *const u8 {
    with_player(|p| {
        p.step_delta(delta)?;
        Ok(json(&p.timeline))
    })
}

/// Set playback state and return clock metadata.
#[no_mangle]
pub extern "C" fn dmrun_replay_clock(playing: u32, speed: f64) -> *const u8 {
    with_player(|p| {
        p.timeline.set_speed(speed);
        if playing != 0 {
            p.timeline.play()
        } else {
            p.timeline.pause()
        }
        Ok(json(&p.timeline))
    })
}

/// Returns the traversed tick numbers. The world is at the last applied tick.
#[no_mangle]
pub extern "C" fn dmrun_replay_advance_ms(dt_ms: f64) -> *const u8 {
    with_player(|p| Ok(json(&p.advance_ms(dt_ms)?)))
}

/// JSON {cam_x,cam_y,cam_z,rx,ry,follow_mob_id?,include_admin?}.
#[no_mangle]
pub extern "C" fn dmrun_replay_slice_viewport() -> *const u8 {
    #[derive(Deserialize)]
    struct Camera {
        cam_x: i32,
        cam_y: i32,
        cam_z: i32,
        rx: i32,
        ry: i32,
        follow_mob_id: Option<u64>,
        #[serde(default)]
        include_admin: bool,
    }
    let Some(c) = read::<Camera>() else {
        return null();
    };
    with_player(|p| {
        Ok(json(&p.world.slice_viewport(
            c.cam_x,
            c.cam_y,
            c.cam_z,
            c.rx,
            c.ry,
            c.follow_mob_id,
            c.include_admin,
        )))
    })
}

#[no_mangle]
pub extern "C" fn dmrun_replay_reset() {
    REPLAY.set(ReplaySession::default());
}
