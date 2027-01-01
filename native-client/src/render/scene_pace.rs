//! Scene-driven frame pacing (`ScenePace`) with exact next-change deadlines and
//! single-frame presentation backpressure.
//!
//! Replaces fixed-interval idle polling with an exact, event-driven state machine:
//! - `inputs_gen` monotonically increments whenever any external input mutates the
//!   visible scene (network view, clock/animate/flick, skin, HUD, chat/UI state,
//!   pointer/key input, resize, settings, or streaming asset arrival).
//! - `next_change_at` holds the exact `Instant` of the next time-driven scene transition
//!   computed from the live scene (active glides, `animate()` tracks, DMI icon frame
//!   delays, `flick()` expirations, active particle emitters, camera smoothing, prediction
//!   reconciliation), or `None` when the scene is completely static.
//! - `in_flight` enforces single-frame presentation backpressure from submission/present
//!   until GPU completion or display frame-callback acknowledgement, guarded by a bounded
//!   safety timeout so a dropped callback or driver hiccup can never wedge rendering.
//! - `again` records deferred/incomplete work from the previous frame (e.g., ready asset
//!   uploads, atlas re-baking, unresolved static sprites, pending edge screen icons, or
//!   unprimed double-buffered swapchains) to schedule an immediate follow-up once the
//!   in-flight present completes.

use crate::protocol::{AnimStep, AnimTrack, App, DecodedView};
use crate::scene::{
    AnimationState, AssetManager, CameraFollow, DmiState, lookup_state,
    protocol_slice_to_core,
};
use dmrun_client_core::animate::{CoreAnimSlice, CoreAnimTrack, JUMP_EASING};
use std::time::{Duration, Instant};

/// Bounded safety timeout for single-frame `in_flight` presentation backpressure.
/// Ensures a dropped compositor frame callback or stalled presentation can never wedge the loop.
pub const DEFAULT_IN_FLIGHT_SAFETY_TIMEOUT: Duration = Duration::from_millis(120);

/// Tiny positive margin added when converting discrete decisecond frame boundaries into wall-clock
/// `Instant` wakeups so floating-point rounding never wakes a fraction of a millisecond early.
pub const DMI_FLIP_WAKE_MARGIN: Duration = Duration::from_micros(250);

/// Maximum future horizon clamped when converting decisecond deltas into `Duration`.
const MAX_SCENE_WAKE_SECS: f64 = 3600.0;

/// High-level scheduling action returned by [`ScenePace::poll_action`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenePaceAction {
    /// Render and present a new frame immediately.
    RenderNow,
    /// Do not render right now; sleep cleanly until this exact `Instant` (or an external wakeup).
    WaitUntil(Instant),
    /// Scene is completely static and settled; park until an external event bumps `inputs_gen`.
    Park,
}

/// Self-contained scene pacing and single-frame presentation backpressure state machine.
#[derive(Debug, Clone)]
pub struct ScenePace {
    inputs_gen: u64,
    prepared_gen: u64,
    next_change_at: Option<Instant>,
    in_flight: bool,
    in_flight_since: Option<Instant>,
    in_flight_timeout: Duration,
    again: bool,
}

impl Default for ScenePace {
    fn default() -> Self {
        Self::new()
    }
}

impl ScenePace {
    /// Create a new `ScenePace` with `inputs_gen = 1` and `prepared_gen = 0` so the initial
    /// frame is wanted immediately.
    pub fn new() -> Self {
        Self::with_in_flight_timeout(DEFAULT_IN_FLIGHT_SAFETY_TIMEOUT)
    }

    /// Create a new `ScenePace` with a custom bounded safety timeout for `in_flight` backpressure.
    pub fn with_in_flight_timeout(in_flight_timeout: Duration) -> Self {
        Self {
            inputs_gen: 1,
            prepared_gen: 0,
            next_change_at: None,
            in_flight: false,
            in_flight_since: None,
            in_flight_timeout: in_flight_timeout.max(Duration::from_millis(1)),
            again: false,
        }
    }

    #[inline]
    pub fn inputs_gen(&self) -> u64 {
        self.inputs_gen
    }

    #[inline]
    pub fn prepared_gen(&self) -> u64 {
        self.prepared_gen
    }

    #[inline]
    pub fn next_change_at(&self) -> Option<Instant> {
        self.next_change_at
    }

    #[inline]
    pub fn in_flight(&self) -> bool {
        self.in_flight
    }

    #[inline]
    pub fn again(&self) -> bool {
        self.again
    }

    #[inline]
    pub fn in_flight_timeout(&self) -> Duration {
        self.in_flight_timeout
    }

    /// Returns `true` when external inputs have advanced past the most recently prepared frame.
    #[inline]
    pub fn has_pending_inputs(&self) -> bool {
        self.inputs_gen != self.prepared_gen
    }

    /// Monotonically advance `inputs_gen` whenever network views, skins, HUD, chat, user input,
    /// resize, render settings, or streaming assets mutate visual state.
    #[inline]
    pub fn bump_inputs(&mut self) -> u64 {
        self.inputs_gen = self.inputs_gen.wrapping_add(1);
        if self.inputs_gen == self.prepared_gen {
            self.inputs_gen = self.inputs_gen.wrapping_add(1);
        }
        self.inputs_gen
    }

    /// Record that deferred/incomplete work requires an immediate follow-up frame once the
    /// current presentation completes.
    #[inline]
    pub fn mark_incomplete_work(&mut self) {
        self.again = true;
    }

    /// Snapshot `inputs_gen` right before preparing/rendering a frame so any external input
    /// arriving mid-frame remains visible as `inputs_gen != prepared_gen`.
    #[inline]
    pub fn begin_prepare(&self) -> u64 {
        self.inputs_gen
    }

    /// Record completion of scene preparation for `prepared_gen`, storing the exact next
    /// time-driven visual change deadline and whether incomplete/deferred work remains (`again`).
    #[inline]
    pub fn prepared(&mut self, prepared_gen: u64, next_change_at: Option<Instant>, again: bool) {
        self.prepared_gen = prepared_gen;
        self.next_change_at = next_change_at;
        self.again = again;
    }

    /// Arm single-frame presentation backpressure when a frame is submitted/presented.
    #[inline]
    pub fn mark_presented(&mut self, now: Instant) {
        self.in_flight = true;
        self.in_flight_since = Some(now);
    }

    /// Release single-frame presentation backpressure when surface presentation or the display
    /// frame callback completes.
    #[inline]
    pub fn on_present_complete(&mut self) {
        self.in_flight = false;
        self.in_flight_since = None;
    }

    /// Safety guard: automatically release `in_flight` if presentation has been outstanding for
    /// at least `in_flight_timeout`, preventing permanent stalls on dropped callbacks or driver resets.
    #[inline]
    pub fn release_in_flight_if_timed_out(&mut self, now: Instant) -> bool {
        if self.in_flight
            && self
                .in_flight_since
                .is_some_and(|since| now.saturating_duration_since(since) >= self.in_flight_timeout)
        {
            self.in_flight = false;
            self.in_flight_since = None;
            return true;
        }
        false
    }

    /// Synchronize `in_flight` against live GPU pending submission count and optional compositor
    /// frame-callback pending flag. Releases `in_flight` once both signals clear or on safety timeout.
    #[inline]
    pub fn sync_in_flight(
        &mut self,
        gpu_pending_frames: u32,
        frame_callback_pending: bool,
        now: Instant,
    ) -> bool {
        if self.in_flight {
            if gpu_pending_frames == 0 && !frame_callback_pending {
                self.on_present_complete();
            } else {
                self.release_in_flight_if_timed_out(now);
            }
        }
        self.in_flight
    }

    /// Deadline at which an armed `in_flight` gate will safety-release, if currently in flight.
    #[inline]
    pub fn in_flight_deadline(&self, now: Instant) -> Option<Instant> {
        self.in_flight
            .then(|| self.in_flight_since.unwrap_or(now) + self.in_flight_timeout)
    }

    /// Returns `true` if the scene itself has work due at `now`, ignoring `in_flight` backpressure.
    #[inline]
    pub fn has_due_work(&self, now: Instant) -> bool {
        self.inputs_gen != self.prepared_gen
            || self.again
            || self.next_change_at.is_some_and(|due| now >= due)
    }

    /// Returns `true` when a new frame should be prepared & presented right now:
    /// - Releases `in_flight` if its bounded safety timeout has elapsed.
    /// - Suppresses new frames while single-frame `in_flight` backpressure is active.
    /// - Otherwise returns `true` if `inputs_gen != prepared_gen`, `again` is set, or
    ///   `now >= next_change_at`.
    #[inline]
    pub fn wanted(&mut self, now: Instant) -> bool {
        self.release_in_flight_if_timed_out(now);
        if self.in_flight {
            return false;
        }
        self.has_due_work(now)
    }

    /// Compute the next scheduling action for the event or render loop.
    ///
    /// When `uncapped_active` is `true` (explicit uncapped benchmark / `vsync == false && max_fps == 0`
    /// continuous mode), `RenderNow` is returned immediately whenever `!in_flight`.
    /// Otherwise static scenes cleanly return `WaitUntil(next_change_at)` or `Park`.
    #[inline]
    pub fn poll_action(&mut self, now: Instant, uncapped_active: bool) -> ScenePaceAction {
        self.release_in_flight_if_timed_out(now);
        if self.in_flight {
            return ScenePaceAction::WaitUntil(
                self.in_flight_since.unwrap_or(now) + self.in_flight_timeout,
            );
        }
        if uncapped_active || self.has_due_work(now) {
            return ScenePaceAction::RenderNow;
        }
        match self.next_change_at {
            Some(due) => ScenePaceAction::WaitUntil(due),
            None => ScenePaceAction::Park,
        }
    }

    /// Clear presentation backpressure and schedule an immediate fresh frame (used on GPU
    /// device recovery, swapchain reset, or session reconnect).
    pub fn reset(&mut self) {
        self.in_flight = false;
        self.in_flight_since = None;
        self.next_change_at = None;
        self.again = false;
        self.bump_inputs();
    }
}

/// Convert a decisecond delta (`0.1 s` units) into a wall-clock `Instant` relative to `now`.
///
/// - `delta_ds <= 0.0` (continuous animation / already due) returns `now` (immediate cadence).
/// - Positive discrete deltas add [`DMI_FLIP_WAKE_MARGIN`] (`250 µs`) so wakeup lands cleanly
///   inside the new frame instead of waking fractions of a millisecond before the boundary.
#[inline]
pub fn ds_delta_to_instant(now: Instant, delta_ds: f64) -> Instant {
    if !delta_ds.is_finite() || delta_ds <= 0.0 {
        return now;
    }
    let secs = (delta_ds * 0.1).min(MAX_SCENE_WAKE_SECS);
    now + Duration::from_secs_f64(secs) + DMI_FLIP_WAKE_MARGIN
}

/// Compute the exact remaining deciseconds until `state` flips to its next animation frame
/// at `(time_ds, elapsed_ds)`, matching `scene::dmi::select_frame_index_with_loop`.
///
/// - Single-frame states (`frames <= 1`) return `None` (static).
/// - Completed finite-loop (`loop_count > 0`) states return `None` (held permanently on final frame).
/// - Active looping or finite-loop states return `Some(remaining_ds)` until the next frame flip.
pub fn dmi_state_next_change_ds(
    state: &DmiState,
    time_ds: f64,
    elapsed_ds: Option<f64>,
) -> Option<f64> {
    if state.frames <= 1 {
        return None;
    }
    let n = state.frames;
    let seq_len = if state.rewind && n > 2 { 2 * n - 2 } else { n };
    let mut total = 0.0f64;
    for i in 0..seq_len {
        let frame_i = if i < n { i } else { 2 * n - 2 - i };
        let d = f64::from(state.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
        total += d;
    }
    if total <= 0.0 || !total.is_finite() {
        return None;
    }
    let mut rem = if state.loop_count > 0 {
        let t = elapsed_ds.unwrap_or(time_ds).max(0.0);
        let max_total = total * f64::from(state.loop_count);
        if t >= max_total {
            return None;
        }
        let rem_in_cycle = t % total;
        let max_rem = max_total - t;
        let mut cursor = rem_in_cycle;
        for i in 0..seq_len {
            let frame_i = if i < n { i } else { 2 * n - 2 - i };
            let d = f64::from(state.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
            if cursor < d {
                return Some((d - cursor).min(max_rem).max(0.0));
            }
            cursor -= d;
        }
        return Some(max_rem.max(0.0));
    } else {
        time_ds.rem_euclid(total)
    };
    for i in 0..seq_len {
        let frame_i = if i < n { i } else { 2 * n - 2 - i };
        let d = f64::from(state.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
        if rem < d {
            return Some((d - rem).max(0.0));
        }
        rem -= d;
    }
    Some(0.0)
}

#[inline]
fn is_discrete_anim_key(key: &str) -> bool {
    matches!(key, "d" | "i" | "s" | "mt")
}

#[inline]
fn anim_step_is_continuous(step: &AnimStep) -> bool {
    if step.t <= 0.0 || (step.e & 63) == JUMP_EASING {
        return false;
    }
    step.v.iter().any(|entry| {
        entry.as_array().is_some_and(|arr| {
            arr.len() >= 3
                && arr[0]
                    .as_str()
                    .is_some_and(|k| !is_discrete_anim_key(k))
                && arr[1] != arr[2]
        })
    })
}

#[inline]
fn core_step_is_continuous(step: &dmrun_client_core::animate::CoreAnimStep) -> bool {
    if step.t <= 0.0 || (step.e & 63) == JUMP_EASING {
        return false;
    }
    step.v
        .iter()
        .any(|(k, from, to)| !is_discrete_anim_key(k) && from != to)
}

#[inline]
fn min_opt_f64(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

/// Compute remaining deciseconds until the next visual change across a slice of wire `AnimTrack`s.
///
/// - Returns `Some(0.0)` when a continuous interpolated step is currently running at `world_time`.
/// - Returns `Some(dt_ds)` (> 0) when a track starts in the future or is currently inside a
///   discrete / `JUMP_EASING` / hold step.
/// - Returns `None` when all finite tracks have finished.
pub fn next_anim_tracks_change_ds(
    tracks: &[AnimTrack],
    slice: Option<CoreAnimSlice>,
    world_time: f64,
) -> Option<f64> {
    if tracks.is_empty() {
        return None;
    }
    if let Some(sl) = slice {
        let loops = if sl.loops == 0 { 1 } else { sl.loops };
        if loops > 0 && sl.start + sl.duration * f64::from(loops) <= world_time {
            return None;
        }
        if sl.start > world_time {
            return Some(sl.start - world_time);
        }
        return Some(0.0);
    }
    let start_idx = if tracks[0].mode.is_some() {
        tracks
            .iter()
            .enumerate()
            .skip(1)
            .rfind(|(_, t)| t.mode.as_deref() == Some("replace"))
            .map_or(0, |(i, _)| i)
    } else {
        0
    };
    let mut earliest: Option<f64> = None;
    for tr in &tracks[start_idx..] {
        let loops = match tr.l.unwrap_or(1) {
            0 => 1,
            l => l,
        };
        let total: f64 = tr.st.iter().map(|s| f64::from(s.t.max(0.0))).sum();
        if total <= 0.0 {
            if tr.s > world_time {
                earliest = min_opt_f64(earliest, Some(tr.s - world_time));
            }
            continue;
        }
        if loops > 0 {
            let end = tr.s + total * f64::from(loops);
            if end <= world_time {
                continue;
            }
        }
        if tr.s > world_time {
            earliest = min_opt_f64(earliest, Some(tr.s - world_time));
            continue;
        }
        let elapsed = world_time - tr.s;
        let local_t = elapsed % total;
        let mut cursor = 0.0f64;
        for step in &tr.st {
            let dur = f64::from(step.t.max(0.0));
            let step_end = cursor + dur;
            if dur > 0.0 && local_t < step_end {
                if anim_step_is_continuous(step) {
                    return Some(0.0);
                }
                let rem = (step_end - local_t).max(0.0);
                earliest = min_opt_f64(earliest, Some(rem));
                break;
            }
            cursor = step_end;
        }
    }
    earliest
}

/// Compute remaining deciseconds until the next visual change across pre-parsed `CoreAnimTrack`s.
pub fn next_core_tracks_change_ds(tracks: &[CoreAnimTrack], world_time: f64) -> Option<f64> {
    if tracks.is_empty() {
        return None;
    }
    let start_idx = if tracks[0].mode.is_some() {
        tracks
            .iter()
            .enumerate()
            .skip(1)
            .rfind(|(_, t)| t.mode == Some(dmrun_client_core::animate::AnimTrackMode::Replace))
            .map_or(0, |(i, _)| i)
    } else {
        0
    };
    let mut earliest: Option<f64> = None;
    for tr in &tracks[start_idx..] {
        let loops = if tr.l == 0 { 1 } else { tr.l };
        let total: f64 = tr.st.iter().map(|s| f64::from(s.t.max(0.0))).sum();
        if total <= 0.0 {
            if tr.s > world_time {
                earliest = min_opt_f64(earliest, Some(tr.s - world_time));
            }
            continue;
        }
        if loops > 0 {
            let end = tr.s + total * f64::from(loops);
            if end <= world_time {
                continue;
            }
        }
        if tr.s > world_time {
            earliest = min_opt_f64(earliest, Some(tr.s - world_time));
            continue;
        }
        let elapsed = world_time - tr.s;
        let local_t = elapsed % total;
        let mut cursor = 0.0f64;
        for step in &tr.st {
            let dur = f64::from(step.t.max(0.0));
            let step_end = cursor + dur;
            if dur > 0.0 && local_t < step_end {
                if core_step_is_continuous(step) {
                    return Some(0.0);
                }
                let rem = (step_end - local_t).max(0.0);
                earliest = min_opt_f64(earliest, Some(rem));
                break;
            }
            cursor = step_end;
        }
    }
    earliest
}

/// Recursively compute the earliest next visual change (in deciseconds) across an `App`'s
/// `animate()` tracks, animated filters, overlays, and underlays.
pub fn next_app_anim_change_ds(app: &App, world_time: f64) -> Option<f64> {
    next_app_anim_change_ds_depth(app, world_time, 0)
}

fn next_app_anim_change_ds_depth(app: &App, world_time: f64, depth: u8) -> Option<f64> {
    let mut earliest: Option<f64> = None;
    if let Some(tracks) = app.an.as_deref() {
        let slice = app.anim_slice.as_ref().and_then(protocol_slice_to_core);
        if let Some(d) = next_anim_tracks_change_ds(tracks, slice, world_time) {
            if d <= 0.0 {
                return Some(0.0);
            }
            earliest = min_opt_f64(earliest, Some(d));
        }
    }
    if let Some(filters) = app.filters.as_deref() {
        for f in filters {
            if let Some(tracks) = f.an.as_deref() {
                if let Some(d) = next_anim_tracks_change_ds(tracks, None, world_time) {
                    if d <= 0.0 {
                        return Some(0.0);
                    }
                    earliest = min_opt_f64(earliest, Some(d));
                }
            }
        }
    }
    if depth >= 8 {
        return earliest;
    }
    if let Some(overlays) = app.o.as_deref() {
        for child in overlays {
            if let Some(d) = next_app_anim_change_ds_depth(child, world_time, depth + 1) {
                if d <= 0.0 {
                    return Some(0.0);
                }
                earliest = min_opt_f64(earliest, Some(d));
            }
        }
    }
    if let Some(underlays) = app.u.as_deref() {
        for child in underlays {
            if let Some(d) = next_app_anim_change_ds_depth(child, world_time, depth + 1) {
                if d <= 0.0 {
                    return Some(0.0);
                }
                earliest = min_opt_f64(earliest, Some(d));
            }
        }
    }
    earliest
}

fn next_app_dmi_change_ds_depth(
    app: &App,
    inherited_icon: Option<&str>,
    assets: &AssetManager,
    moving: bool,
    time_ds: f64,
    depth: u8,
) -> Option<f64> {
    let mut earliest: Option<f64> = None;
    let eff_icon = app.i.as_deref().or(inherited_icon);
    if let Some(path) = eff_icon.filter(|p| !p.is_empty()) {
        if let Some(sheet) = assets.get_or_request(path) {
            let state_name = app.s.as_deref().unwrap_or("");
            if let Some(st) = lookup_state(&sheet.meta, state_name, moving) {
                if let Some(d) = dmi_state_next_change_ds(st, time_ds, None) {
                    if d <= 0.0 {
                        return Some(0.0);
                    }
                    earliest = min_opt_f64(earliest, Some(d));
                }
            }
        }
    }
    if depth >= 8 {
        return earliest;
    }
    if let Some(overlays) = app.o.as_deref() {
        for child in overlays {
            if let Some(d) =
                next_app_dmi_change_ds_depth(child, eff_icon, assets, moving, time_ds, depth + 1)
            {
                if d <= 0.0 {
                    return Some(0.0);
                }
                earliest = min_opt_f64(earliest, Some(d));
            }
        }
    }
    if let Some(underlays) = app.u.as_deref() {
        for child in underlays {
            if let Some(d) =
                next_app_dmi_change_ds_depth(child, eff_icon, assets, moving, time_ds, depth + 1)
            {
                if d <= 0.0 {
                    return Some(0.0);
                }
                earliest = min_opt_f64(earliest, Some(d));
            }
        }
    }
    earliest
}

/// Pure, GPU-free exact calculation of the next time-driven scene transition for a live view.
///
/// Accounts for:
/// - Active glides & camera smoothing (`CameraFollow::has_active_glides`, `has_active_client_anim`)
/// - Prediction reconciliation, active particle emitters, and volumetric dust (`Some(now)`)
/// - Active `flick()` expiration timestamps & flicked DMI frame flips
/// - Active `animate()` tracks (continuous -> `Some(now)`, discrete/future -> exact boundary)
/// - Animated DMI icon states (`delays`, `rewind`, finite `loop` completion -> exact flip `Instant`)
/// - Truly static scenes -> `None`
#[allow(clippy::too_many_arguments)]
pub fn next_view_scene_change_at(
    view: Option<&DecodedView>,
    camera: &CameraFollow,
    anim: &AnimationState,
    assets: &AssetManager,
    now: Instant,
    now_ms: f64,
    now_sec: f64,
    time_ds: f64,
    prediction_reconciling: bool,
    active_particles: bool,
    animate_dust: bool,
) -> Option<Instant> {
    let wt = anim.world_time_at(now_ms, time_ds);
    if prediction_reconciling
        || active_particles
        || animate_dust
        || camera.has_active_glides(now_ms)
        || camera.has_active_client_anim(wt)
    {
        return Some(now);
    }
    let view = view?;
    let mut earliest: Option<Instant> = None;
    let mut record_instant = |cand: Instant| {
        earliest = Some(match earliest {
            Some(cur) => cur.min(cand),
            None => cand,
        });
    };

    let mut saw_active_flick = false;
    let mut check_entity = |id: u64, app: &App, is_world: bool| -> bool {
        if let Some(flick) = anim.active_flick(id, now_sec) {
            saw_active_flick = true;
            if flick.pending_asset {
                if let Some(path) = flick.pending_icon_path.as_deref() {
                    if assets.get_or_request(path).is_some() || assets.is_failed(path) {
                        return true;
                    }
                }
                let rem_s = (flick.queued_sec + crate::scene::animate_state::PENDING_FLICK_TIMEOUT_SEC
                    - now_sec)
                    .max(0.0)
                    .min(MAX_SCENE_WAKE_SECS);
                record_instant(now + Duration::from_secs_f64(rem_s) + DMI_FLIP_WAKE_MARGIN);
            } else {
                let expire_s = (flick.started_sec + flick.duration_sec - now_sec).max(0.0);
                if expire_s <= 0.0 {
                    return true;
                }
                record_instant(
                    now + Duration::from_secs_f64(expire_s.min(MAX_SCENE_WAKE_SECS))
                        + DMI_FLIP_WAKE_MARGIN,
                );
                let flick_icon = flick.icon.as_deref().or(app.i.as_deref());
                if let Some(path) = flick_icon.filter(|p| !p.is_empty()) {
                    if let Some(sheet) = assets.get_or_request(path) {
                        let st_name = if flick.is_icon_flick {
                            ""
                        } else {
                            flick.state.as_str()
                        };
                        if let Some(st) = lookup_state(&sheet.meta, st_name, false) {
                            let elapsed = flick.elapsed_ds(now_sec);
                            if let Some(d) = dmi_state_next_change_ds(st, elapsed, Some(elapsed)) {
                                let flip_at = ds_delta_to_instant(now, d);
                                if flip_at <= now {
                                    return true;
                                }
                                record_instant(flip_at);
                            }
                        }
                    }
                }
            }
        }
        if let Some(tracks) = anim.standalone_tracks(id) {
            if let Some(d) = next_core_tracks_change_ds(tracks, wt) {
                if d <= 0.0 {
                    return true;
                }
                record_instant(ds_delta_to_instant(now, d));
            }
        }
        if let Some(d) = next_app_anim_change_ds(app, wt) {
            if d <= 0.0 {
                return true;
            }
            record_instant(ds_delta_to_instant(now, d));
        }
        let moving = is_world && camera.is_atom_moving(id, now_ms);
        if let Some(d) = next_app_dmi_change_ds_depth(app, None, assets, moving, time_ds, 0) {
            if d <= 0.0 {
                return true;
            }
            record_instant(ds_delta_to_instant(now, d));
        }
        false
    };

    for atom in &view.atoms {
        if check_entity(atom.id, &atom.app, true) {
            return Some(now);
        }
    }
    for scr in &view.screen {
        if check_entity(scr.id, &scr.app, false) {
            return Some(now);
        }
    }
    if anim.has_any_flicks() && !saw_active_flick {
        // An expired or off-screen flick still needs pruning so static caches re-engage.
        return Some(now);
    }
    earliest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{AtomRow, FlickMsg};
    use crate::scene::{DecodedSpriteSheet, DmiMetadata};
    use std::collections::HashMap;
    use std::sync::Arc;

    fn make_empty_view() -> DecodedView {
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
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 7,
            ry: 7,
            wt: Some(100.0),
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        }
    }

    fn insert_test_dmi(assets: &AssetManager, path: &str, state_name: &str, state: DmiState) {
        let mut states = HashMap::new();
        states.insert(state_name.to_string(), state);
        let sheet = DecodedSpriteSheet {
            path: path.to_string(),
            width: 64,
            height: 32,
            rgba: vec![255u8; 64 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".to_string(),
                width: 32,
                height: 32,
                states,
                total_frames: 2,
            },
        };
        assets.insert_sheet(sheet);
    }

    #[test]
    fn scene_pace_wanted_prepared_and_static_park() {
        let t0 = Instant::now();
        let mut pace = ScenePace::new();

        // Initial state wants a frame immediately.
        assert!(pace.has_pending_inputs());
        assert!(pace.wanted(t0));
        assert_eq!(pace.poll_action(t0, false), ScenePaceAction::RenderNow);

        // Prepare static frame with no future change and no incomplete work.
        let prep_gen = pace.begin_prepare();
        pace.prepared(prep_gen, None, false);
        pace.mark_presented(t0);

        // Single-frame in-flight backpressure suppresses immediate re-render.
        assert!(pace.in_flight());
        assert!(!pace.wanted(t0 + Duration::from_millis(2)));
        assert_eq!(
            pace.poll_action(t0 + Duration::from_millis(2), false),
            ScenePaceAction::WaitUntil(t0 + DEFAULT_IN_FLIGHT_SAFETY_TIMEOUT)
        );

        // Present completion releases backpressure; static scene parks cleanly.
        pace.on_present_complete();
        assert!(!pace.in_flight());
        assert!(!pace.wanted(t0 + Duration::from_millis(5)));
        assert_eq!(
            pace.poll_action(t0 + Duration::from_millis(5), false),
            ScenePaceAction::Park
        );

        // External input bumps inputs_gen and wakes immediately.
        pace.bump_inputs();
        assert!(pace.wanted(t0 + Duration::from_millis(6)));
        assert_eq!(
            pace.poll_action(t0 + Duration::from_millis(6), false),
            ScenePaceAction::RenderNow
        );
    }

    #[test]
    fn scene_pace_single_frame_backpressure_and_safety_timeout_release() {
        let t0 = Instant::now();
        let mut pace = ScenePace::with_in_flight_timeout(Duration::from_millis(80));

        let prep_gen = pace.begin_prepare();
        pace.prepared(prep_gen, Some(t0), false);
        pace.mark_presented(t0);

        // Even with new inputs arriving while in flight, backpressure holds to 1 frame in flight.
        pace.bump_inputs();
        assert!(!pace.wanted(t0 + Duration::from_millis(16)));
        assert!(!pace.wanted(t0 + Duration::from_millis(79)));
        assert!(pace.in_flight());

        // Bounded safety timeout guarantees a dropped callback can never wedge the client.
        assert!(pace.wanted(t0 + Duration::from_millis(80)));
        assert!(!pace.in_flight());
        assert_eq!(
            pace.poll_action(t0 + Duration::from_millis(80), false),
            ScenePaceAction::RenderNow
        );
    }

    #[test]
    fn scene_pace_sleeps_until_exact_next_change_at_and_handles_incomplete_work() {
        let t0 = Instant::now();
        let mut pace = ScenePace::new();
        let flip_at = t0 + Duration::from_millis(450);

        // Static scene with discrete future flip sleeps cleanly until `flip_at`.
        let prep_gen = pace.begin_prepare();
        pace.prepared(prep_gen, Some(flip_at), false);
        pace.mark_presented(t0);
        pace.on_present_complete();

        assert!(!pace.wanted(t0 + Duration::from_millis(100)));
        assert_eq!(
            pace.poll_action(t0 + Duration::from_millis(100), false),
            ScenePaceAction::WaitUntil(flip_at)
        );
        assert!(pace.wanted(flip_at));
        assert_eq!(pace.poll_action(flip_at, false), ScenePaceAction::RenderNow);

        // Incomplete work (`again = true`) triggers an immediate follow-up once present completes.
        let gen2 = pace.begin_prepare();
        pace.prepared(gen2, None, true);
        pace.mark_presented(flip_at);
        assert!(!pace.wanted(flip_at + Duration::from_millis(1)));
        pace.on_present_complete();
        assert!(pace.again());
        assert!(pace.wanted(flip_at + Duration::from_millis(2)));
        assert_eq!(
            pace.poll_action(flip_at + Duration::from_millis(2), false),
            ScenePaceAction::RenderNow
        );
    }

    #[test]
    fn scene_pace_mid_frame_input_bump_is_never_lost_on_prepared() {
        let t0 = Instant::now();
        let mut pace = ScenePace::new();
        let snap = pace.begin_prepare();
        // Simulate a network view arriving while the CPU was building the previous frame.
        pace.bump_inputs();
        pace.prepared(snap, None, false);
        assert!(pace.has_pending_inputs());
        assert!(pace.wanted(t0));
    }

    #[test]
    fn next_scene_change_at_distinguishes_static_discrete_dmi_and_continuous_motion() {
        let t0 = Instant::now();
        let assets = AssetManager::new(16);
        let anim = AnimationState::new();
        let mut cam = CameraFollow::new(true);

        // 1. Static single-frame scene -> `None`.
        insert_test_dmi(
            &assets,
            "icons/floor.dmi",
            "plating",
            DmiState {
                name: "plating".into(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        let mut view = make_empty_view();
        view.atoms.push(AtomRow {
            id: 10,
            x: 10,
            y: 10,
            rank: 0,
            name: "floor".into(),
            app: Arc::new(App {
                i: Some("icons/floor.dmi".into()),
                s: Some("plating".into()),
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
        cam.on_view(&view, 0.0);
        assert_eq!(
            next_view_scene_change_at(
                Some(&view),
                &cam,
                &anim,
                &assets,
                t0,
                0.0,
                0.0,
                0.0,
                false,
                false,
                false,
            ),
            None
        );

        // 2. Discrete animated DMI (`delay = 5, 10` ds = 500ms, 1000ms) at `time_ds = 2.0`:
        //    remaining in frame 0 is `3.0 ds` = `300 ms` (+ wake margin).
        insert_test_dmi(
            &assets,
            "icons/apc.dmi",
            "blink",
            DmiState {
                name: "blink".into(),
                dirs: 1,
                frames: 2,
                delays: vec![5.0, 10.0],
                rewind: false,
                movement: false,
                loop_count: 0,
                first_frame: 0,
            },
        );
        view.atoms.push(AtomRow {
            id: 20,
            x: 11,
            y: 10,
            rank: 1,
            name: "APC".into(),
            app: Arc::new(App {
                i: Some("icons/apc.dmi".into()),
                s: Some("blink".into()),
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
        let next_dmi = next_view_scene_change_at(
            Some(&view),
            &cam,
            &anim,
            &assets,
            t0,
            200.0,
            0.2,
            2.0,
            false,
            false,
            false,
        )
        .expect("animated DMI must schedule future flip");
        let delta = next_dmi.saturating_duration_since(t0);
        assert!(
            delta >= Duration::from_millis(300) && delta <= Duration::from_millis(302),
            "expected ~300ms until DMI flip, got {delta:?}"
        );

        // 3. Active glide -> immediate frame cadence (`Some(t0)`).
        let mut moved_view = view.clone();
        moved_view.cx = 11;
        moved_view.eye_glide = Some(8.0);
        cam.on_view(&moved_view, 250.0);
        assert_eq!(
            next_view_scene_change_at(
                Some(&moved_view),
                &cam,
                &anim,
                &assets,
                t0,
                260.0,
                0.26,
                2.6,
                false,
                false,
                false,
            ),
            Some(t0)
        );

        // 4. Active particles or prediction reconciliation -> immediate frame cadence (`Some(t0)`).
        let static_cam = CameraFollow::new(true);
        assert_eq!(
            next_view_scene_change_at(
                Some(&view),
                &static_cam,
                &anim,
                &assets,
                t0,
                200.0,
                0.2,
                2.0,
                false,
                true,
                false,
            ),
            Some(t0)
        );
        assert_eq!(
            next_view_scene_change_at(
                Some(&view),
                &static_cam,
                &anim,
                &assets,
                t0,
                200.0,
                0.2,
                2.0,
                true,
                false,
                false,
            ),
            Some(t0)
        );

        // 5. Active flick expiration schedules exact expiration deadline.
        let mut flick_anim = AnimationState::new();
        flick_anim.apply_flick(
            &FlickMsg {
                id: 10,
                kind: "state".into(),
                icon: None,
                value: "spark".into(),
            },
            1.0,
            Some(0.45),
        );
        let static_only_view = {
            let mut v = make_empty_view();
            v.atoms.push(view.atoms[0].clone());
            v
        };
        let flick_due = next_view_scene_change_at(
            Some(&static_only_view),
            &static_cam,
            &flick_anim,
            &assets,
            t0,
            1150.0,
            1.15,
            11.5,
            false,
            false,
            false,
        )
        .expect("active flick must schedule expiration");
        let flick_delta = flick_due.saturating_duration_since(t0);
        assert!(
            flick_delta >= Duration::from_millis(299) && flick_delta <= Duration::from_millis(302),
            "expected ~300ms until flick expires, got {flick_delta:?}"
        );
    }

    #[test]
    fn dmi_finite_loop_returns_none_after_completion_and_continuous_animate_returns_immediate() {
        let finite = DmiState {
            name: "door_open".into(),
            dirs: 1,
            frames: 3,
            delays: vec![2.0, 2.0, 2.0],
            rewind: false,
            movement: false,
            loop_count: 1,
            first_frame: 0,
        };
        // Mid-frame 0 at elapsed 0.5 ds -> 1.5 ds left.
        let rem = dmi_state_next_change_ds(&finite, 10.0, Some(0.5)).unwrap();
        assert!((rem - 1.5).abs() < 1e-6);
        // Past 6.0 ds total -> completed forever -> None!
        assert_eq!(dmi_state_next_change_ds(&finite, 20.0, Some(6.0)), None);
        assert_eq!(dmi_state_next_change_ds(&finite, 20.0, Some(50.0)), None);

        // Continuous animate() track -> Some(0.0) while running, None after end.
        let track = AnimTrack {
            s: 10.0,
            l: Some(1),
            st: vec![AnimStep {
                t: 5.0,
                e: 0,
                f: None,
                v: vec![serde_json::json!(["x", 0.0, 16.0])],
            }],
            parallel: None,
            mode: None,
        };
        // Before start -> exact wait of 2.0 ds.
        let before = next_anim_tracks_change_ds(&[track.clone()], None, 8.0).unwrap();
        assert!((before - 2.0).abs() < 1e-6);
        // Active continuous interpolation -> immediate 0.0.
        assert_eq!(next_anim_tracks_change_ds(&[track.clone()], None, 12.0), Some(0.0));
        // Finished -> None.
        assert_eq!(next_anim_tracks_change_ds(&[track], None, 15.0), None);

        // Discrete JUMP_EASING track -> exact step boundary instead of continuous 0.0.
        let jump_track = AnimTrack {
            s: 10.0,
            l: Some(1),
            st: vec![AnimStep {
                t: 4.0,
                e: JUMP_EASING,
                f: None,
                v: vec![serde_json::json!(["x", 0.0, 16.0])],
            }],
            parallel: None,
            mode: None,
        };
        let jump_rem = next_anim_tracks_change_ds(&[jump_track], None, 11.5).unwrap();
        assert!((jump_rem - 2.5).abs() < 1e-6);
    }
}
