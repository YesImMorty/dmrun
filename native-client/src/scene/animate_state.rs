//! Native client runtime state for BYOND `animate()` timelines and `flick()` overrides.
//!
//! Bridges wire `protocol::AnimTrack` / `FlickMsg` / `ServerPacket::Animate` into
//! `dmrun_client_core::animate` with smooth server-clock interpolation.

use crate::protocol::{
    AnimStep, AnimTrack, App, AppearanceFilter, DecodedView, FlickMsg, ThresholdValue, WireColor,
    WireColorEntry,
};
use crate::scene::assets::{AssetManager, DecodedSpriteSheet};
use dmrun_client_core::animate::{
    AnimBaseOffsets, AnimColor, AnimTrackMode, AnimValue, CoreAnimSlice, CoreAnimStep,
    CoreAnimTrack, SampledAnim, parse_hex_color, sample_tracks, sample_tracks_raw, tracks_end_time,
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Default fallback duration (seconds) for a `flick()` when DMI metadata is not yet loaded.
pub const DEFAULT_FLICK_DURATION_SEC: f64 = 0.6;
/// WAN arrival jitter deadband in deciseconds (`±0.25 ds` = `±25 ms`) so 20 Hz packet timing
/// jitter never steps short `animate()` / recoil timelines backward.
pub const CLOCK_SYNC_JITTER_DEADBAND_DS: f64 = 0.25;
/// Drift threshold in deciseconds (`1.0 ds` = `100 ms`) beyond which `sync_clock_at` snaps immediately.
pub const CLOCK_SYNC_SNAP_THRESHOLD_DS: f64 = 1.0;

/// Active temporary `flick()` state/icon override attached to a specific atom ID.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveFlick {
    /// Optional replacement icon file path (`None` keeps the atom's current icon).
    pub icon: Option<String>,
    /// Temporary `icon_state` name (empty string for whole-icon flicks).
    pub state: String,
    /// Client monotonic timestamp (seconds) when the flick started.
    pub started_sec: f64,
    /// One-shot playback duration (seconds) after which the original appearance resumes.
    pub duration_sec: f64,
}

impl ActiveFlick {
    #[inline]
    pub fn is_active(&self, now_sec: f64) -> bool {
        now_sec < self.started_sec + self.duration_sec
    }

    /// Elapsed playback time in deciseconds since the flick began.
    #[inline]
    pub fn elapsed_ds(&self, now_sec: f64) -> f64 {
        (now_sec - self.started_sec).max(0.0) * 10.0
    }
}

/// Runtime animation & flick manager holding the smoothly interpolated server `world.time`
/// clock, active `flick()` overrides, and any standalone `ServerPacket::Animate` timelines.
#[derive(Debug, Clone)]
pub struct AnimationState {
    world_time: f64,
    tick_lag: f64,
    explicit_clock: bool,
    anchor_wt: Option<f64>,
    anchor_now_ms: f64,
    last_view_wt: Option<f64>,
    last_synced_wt: Option<f64>,
    flicks: HashMap<u64, ActiveFlick>,
    standalone_tracks: HashMap<u64, Vec<CoreAnimTrack>>,
    flick_rev: u64,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimationState {
    pub fn new() -> Self {
        Self {
            world_time: 0.0,
            tick_lag: 0.5,
            explicit_clock: false,
            anchor_wt: None,
            anchor_now_ms: 0.0,
            last_view_wt: None,
            last_synced_wt: None,
            flicks: HashMap::new(),
            standalone_tracks: HashMap::new(),
            flick_rev: 0,
        }
    }

    /// Current interpolated server `world.time` in deciseconds.
    #[inline]
    pub fn world_time(&self) -> f64 {
        self.world_time
    }

    /// Current server `world.tick_lag` in deciseconds (default `0.5` = 20 Hz).
    #[inline]
    pub fn tick_lag(&self) -> f64 {
        self.tick_lag
    }

    /// Monotonic revision bumped whenever a flick or standalone animate override is added/removed.
    #[inline]
    pub fn flick_rev(&self) -> u64 {
        self.flick_rev
    }

    /// Explicitly set the current `world.time` (deciseconds) — useful for deterministic rendering/tests.
    pub fn set_world_time(&mut self, wt: f64) {
        if wt.is_finite() {
            self.world_time = wt;
            self.explicit_clock = true;
            self.anchor_wt = None;
            self.last_synced_wt = Some(wt);
        }
    }

    /// Resync the interpolated server clock from `view.wt` or `ServerPacket::Clock { wt, tl }`
    /// using manual `advance(dt_sec)` stepping (used by deterministic/offline tests).
    pub fn sync_clock(&mut self, wt: f64, tl: f64) {
        if wt.is_finite() {
            self.world_time = wt;
            self.explicit_clock = true;
            self.anchor_wt = None;
            self.last_synced_wt = Some(wt);
        }
        if tl.is_finite() && tl > 0.0 {
            self.tick_lag = tl;
        }
    }

    /// Anchor the server `world.time` clock to monotonic wall-clock `now_ms` (milliseconds),
    /// matching the web client (`wt + (now - at) / 100.0`). Animations then advance at exact
    /// 1.0× real time regardless of FPS cap, VSync mode, or skipped frames.
    ///
    /// Applies a `±0.25 ds` (`±25 ms`) WAN arrival jitter deadband around the running projection
    /// so normal 20 Hz packet jitter never steps short animations backward, while snapping
    /// immediately on first sync or `> 1.0 ds` drift.
    pub fn sync_clock_at(&mut self, wt: f64, tl: f64, now_ms: f64) {
        if wt.is_finite() && now_ms.is_finite() {
            if !self.explicit_clock {
                if let Some(prev_wt) = self.anchor_wt {
                    let projected = prev_wt + (now_ms - self.anchor_now_ms).max(0.0) / 100.0;
                    let diff = wt - projected;
                    if diff.abs() <= CLOCK_SYNC_JITTER_DEADBAND_DS {
                        self.world_time = projected;
                        self.last_synced_wt = Some(wt);
                        if tl.is_finite() && tl > 0.0 {
                            self.tick_lag = tl;
                        }
                        return;
                    }
                    if diff.abs() <= CLOCK_SYNC_SNAP_THRESHOLD_DS {
                        let next_wt = if diff < 0.0 {
                            projected
                        } else {
                            projected + diff * 0.5
                        };
                        self.world_time = next_wt;
                        self.anchor_wt = Some(next_wt);
                        self.anchor_now_ms = now_ms;
                        self.last_synced_wt = Some(wt);
                        if tl.is_finite() && tl > 0.0 {
                            self.tick_lag = tl;
                        }
                        return;
                    }
                }
            }
            self.world_time = wt;
            self.anchor_wt = Some(wt);
            self.anchor_now_ms = now_ms;
            self.last_synced_wt = Some(wt);
            self.explicit_clock = false;
        }
        if tl.is_finite() && tl > 0.0 {
            self.tick_lag = tl;
        }
    }

    /// Returns `true` when `world_time` is anchored to monotonic wall-clock `now_ms` rather than
    /// stepped incrementally via `advance(dt_sec)`.
    #[inline]
    pub fn is_wall_clock_anchored(&self) -> bool {
        !self.explicit_clock && self.anchor_wt.is_some()
    }

    /// Advance the interpolated server clock by `dt_sec` seconds (`10.0 * dt_sec` deciseconds/sec).
    pub fn advance(&mut self, dt_sec: f64) {
        if dt_sec.is_finite() && dt_sec > 0.0 {
            self.world_time += dt_sec * 10.0;
            self.explicit_clock = true;
        }
    }

    /// Read-only projection of `world.time` at monotonic wall-clock `now_ms` (milliseconds),
    /// matching [`Self::resolve_frame_world_time`] without mutating clock state so preflight
    /// frame-skip checks (`can_skip_present`) evaluate the live animated timestamp.
    #[inline]
    pub fn world_time_at(&self, now_ms: f64, fallback_time_ds: f64) -> f64 {
        if self.explicit_clock {
            return self.world_time;
        }
        if let Some(base_wt) = self.anchor_wt {
            let elapsed_ds = (now_ms - self.anchor_now_ms).max(0.0) / 100.0;
            base_wt + elapsed_ds
        } else {
            fallback_time_ds
        }
    }

    /// Synchronize clock automatically from `DecodedView.wt` & monotonic `now_ms` when the
    /// caller has not driven `sync_clock`/`set_world_time`/`advance` directly.
    pub fn resolve_frame_world_time(
        &mut self,
        view_wt: Option<f64>,
        view_tl: f64,
        now_ms: f64,
        fallback_time_ds: f64,
    ) -> f64 {
        if self.explicit_clock {
            if view_tl.is_finite() && view_tl > 0.0 {
                self.tick_lag = view_tl;
            }
            return self.world_time;
        }
        if let Some(wt) = view_wt.filter(|w| w.is_finite()) {
            if self.last_view_wt != Some(wt) {
                self.last_view_wt = Some(wt);
                // Only adopt `DecodedView.wt` if no authoritative `sync_clock_at` has already
                // anchored the clock at an equal or newer `world.time`. Otherwise a periodic
                // standalone `Clock` packet while `current_view` is stationary would make
                // `last_view_wt != Some(stale_view_wt)` and hard-rewind animations back to T0.
                if self.anchor_wt.is_none() || self.last_synced_wt.is_none_or(|synced| wt > synced)
                {
                    self.sync_clock_at(wt, view_tl, now_ms);
                }
            }
            let base_wt = self.anchor_wt.unwrap_or(wt);
            let elapsed_ds = (now_ms - self.anchor_now_ms).max(0.0) / 100.0;
            self.world_time = base_wt + elapsed_ds;
            self.world_time
        } else if let Some(base_wt) = self.anchor_wt {
            let elapsed_ds = (now_ms - self.anchor_now_ms).max(0.0) / 100.0;
            self.world_time = base_wt + elapsed_ds;
            self.world_time
        } else {
            if view_tl.is_finite() && view_tl > 0.0 {
                self.tick_lag = view_tl;
            }
            self.world_time = fallback_time_ds;
            fallback_time_ds
        }
    }

    /// Register a temporary `flick()` override on `msg.id` starting at `now_sec` (seconds).
    ///
    /// Expires cleanly after `dmi_duration_sec` (one full play-through of the flicked DMI state)
    /// or [`DEFAULT_FLICK_DURATION_SEC`] (`0.6s`) when DMI metadata isn't available.
    pub fn apply_flick(
        &mut self,
        msg: &FlickMsg,
        now_sec: f64,
        dmi_duration_sec: Option<f64>,
    ) {
        if msg.id == 0 {
            return;
        }
        let duration_sec = dmi_duration_sec
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(DEFAULT_FLICK_DURATION_SEC);
        let (icon, state) = if msg.kind.eq_ignore_ascii_case("icon") {
            (
                (!msg.value.is_empty()).then(|| msg.value.clone()),
                String::new(),
            )
        } else {
            (
                msg.icon.clone().filter(|s| !s.is_empty()),
                msg.value.clone(),
            )
        };
        self.flicks.insert(
            msg.id,
            ActiveFlick {
                icon,
                state,
                started_sec: now_sec,
                duration_sec,
            },
        );
        self.flick_rev = self.flick_rev.wrapping_add(1);
    }

    /// Convenience helper that resolves the flicked DMI state's exact duration from `assets`
    /// (falling back to the atom's current icon in `view` when `msg.icon` is omitted).
    pub fn apply_flick_with_assets(
        &mut self,
        msg: &FlickMsg,
        view: Option<&DecodedView>,
        assets: &AssetManager,
        now_sec: f64,
    ) {
        let icon_path: Option<String> = if msg.kind.eq_ignore_ascii_case("icon") {
            (!msg.value.is_empty()).then(|| msg.value.clone())
        } else {
            msg.icon
                .clone()
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    view.and_then(|v| {
                        v.atoms
                            .iter()
                            .find(|a| a.id == msg.id)
                            .and_then(|a| a.app.i.clone())
                            .or_else(|| {
                                v.screen
                                    .iter()
                                    .find(|s| s.id == msg.id)
                                    .and_then(|s| s.app.i.clone())
                            })
                    })
                })
        };
        let is_icon_flick = msg.kind.eq_ignore_ascii_case("icon");
        let state_name = if is_icon_flick {
            ""
        } else {
            msg.value.as_str()
        };
        let sheet = icon_path
            .as_deref()
            .and_then(|path| assets.get_or_request(path));
        if !is_icon_flick {
            if let Some(ref s) = sheet {
                // BYOND treats state flicks for states absent from a loaded DMI as a no-op
                // (e.g. ghost DNR button `MouseEntered` flicking nonexistent `"dnr_anim"`).
                if !s.meta.states.is_empty() && dmi_state_duration_sec(s, state_name).is_none() {
                    return;
                }
            }
        }
        let dmi_dur = sheet
            .as_deref()
            .and_then(|s| dmi_state_duration_sec(s, state_name));
        self.apply_flick(msg, now_sec, dmi_dur);
    }

    /// Apply a standalone `ServerPacket::Animate(Value)` packet if received outside `view.atoms`.
    pub fn apply_animate_packet(&mut self, val: &Value) {
        let Some(id) = val.get("id").and_then(crate::protocol::json_as_u64) else {
            return;
        };
        let Some(raw_tracks) = val.get("an").or_else(|| val.get("tracks")) else {
            // Empty/cancel animate packet removes standalone override.
            if self.standalone_tracks.remove(&id).is_some() {
                self.flick_rev = self.flick_rev.wrapping_add(1);
            }
            return;
        };
        if let Ok(parsed) = serde_json::from_value::<Vec<AnimTrack>>(raw_tracks.clone()) {
            let core = protocol_tracks_to_core(&parsed);
            if core.is_empty() {
                if self.standalone_tracks.remove(&id).is_some() {
                    self.flick_rev = self.flick_rev.wrapping_add(1);
                }
            } else {
                self.standalone_tracks.insert(id, core);
                self.flick_rev = self.flick_rev.wrapping_add(1);
            }
        }
    }

    /// Remove any expired flicks (and finished standalone tracks) at `now_sec`, returning `true`
    /// if the set changed.
    pub fn prune_expired_flicks(&mut self, now_sec: f64) -> bool {
        let before_flicks = self.flicks.len();
        self.flicks.retain(|_, f| f.is_active(now_sec));
        let wt = self.world_time;
        let before_standalone = self.standalone_tracks.len();
        self.standalone_tracks
            .retain(|_, tracks| tracks_end_time(tracks, None) > wt);
        let changed =
            self.flicks.len() != before_flicks || self.standalone_tracks.len() != before_standalone;
        if changed {
            self.flick_rev = self.flick_rev.wrapping_add(1);
        }
        changed
    }

    /// Fetch the active `flick()` override for `atom_id` at `now_sec`, if not expired.
    #[inline]
    pub fn active_flick(&self, atom_id: u64, now_sec: f64) -> Option<&ActiveFlick> {
        self.flicks.get(&atom_id).filter(|f| f.is_active(now_sec))
    }

    #[inline]
    pub fn has_flick_for(&self, atom_id: u64) -> bool {
        self.flicks.contains_key(&atom_id)
    }

    #[inline]
    pub fn has_any_flicks(&self) -> bool {
        !self.flicks.is_empty()
    }

    #[inline]
    pub fn standalone_tracks(&self, atom_id: u64) -> Option<&[CoreAnimTrack]> {
        self.standalone_tracks.get(&atom_id).map(Vec::as_slice)
    }

    #[inline]
    pub fn has_standalone_for(&self, atom_id: u64) -> bool {
        self.standalone_tracks.contains_key(&atom_id)
    }

    /// Reset all active flicks and standalone animation overrides (e.g. on reconnect/reboot).
    pub fn clear(&mut self) {
        self.flicks.clear();
        self.standalone_tracks.clear();
        self.anchor_wt = None;
        self.last_view_wt = None;
        self.last_synced_wt = None;
        self.flick_rev = self.flick_rev.wrapping_add(1);
    }

    /// Returns `true` if `view` has any active `animate()` timelines, standalone overrides,
    /// or live `flick()` overrides at the current `self.world_time()`.
    pub fn has_active_animations(&self, view: &DecodedView) -> bool {
        self.has_active_animations_at(view, self.world_time, None)
    }

    /// Returns `true` if `view` has any active `animate()` timelines, standalone overrides,
    /// or live `flick()` overrides at `(world_time, now_sec)`.
    pub fn has_active_animations_at(
        &self,
        view: &DecodedView,
        world_time: f64,
        now_sec: Option<f64>,
    ) -> bool {
        if let Some(now) = now_sec {
            if self.flicks.values().any(|f| f.is_active(now)) {
                return true;
            }
        } else if !self.flicks.is_empty() {
            return true;
        }
        if self
            .standalone_tracks
            .values()
            .any(|tracks| tracks_end_time(tracks, None) > world_time)
        {
            return true;
        }
        view.atoms
            .iter()
            .any(|a| app_has_active_animation(&a.app, world_time))
            || view
                .screen
                .iter()
                .any(|s| app_has_active_animation(&s.app, world_time))
    }
}

/// Compute exact one-shot playback duration (in seconds) of a DMI state, honoring `rewind`.
/// Does NOT fall back to `""` when `state_name` is non-empty, matching BYOND's `flick()` semantics.
pub fn dmi_state_duration_sec(sheet: &DecodedSpriteSheet, state_name: &str) -> Option<f64> {
    let st = if state_name.is_empty() {
        sheet.meta.states.get("")?
    } else {
        sheet.meta.states.get(state_name)?
    };
    let n = st.frames.max(1);
    let seq_len = if st.rewind && n > 2 { 2 * n - 2 } else { n };
    let mut total_ds = 0.0f64;
    for i in 0..seq_len {
        let frame_i = if i < n { i } else { 2 * n - 2 - i };
        let d = f64::from(st.delays.get(frame_i).copied().unwrap_or(1.0).max(0.1));
        total_ds += d;
    }
    Some((total_ds * 0.1).max(0.05))
}

fn json_to_anim_value(v: &Value) -> AnimValue {
    match v {
        Value::Null => AnimValue::Null,
        Value::Number(n) => AnimValue::Num(n.as_f64().unwrap_or(0.0) as f32),
        Value::String(s) => AnimValue::Str(s.clone()),
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(item.as_f64().unwrap_or(0.0) as f32);
            }
            AnimValue::Vec(out)
        }
        Value::Bool(b) => AnimValue::Num(if *b { 1.0 } else { 0.0 }),
        Value::Object(_) => AnimValue::Null,
    }
}

/// Convert protocol JSON `AnimTrack`s (`app.an`) into pure-Rust `CoreAnimTrack`s.
pub fn protocol_tracks_to_core(tracks: &[AnimTrack]) -> Vec<CoreAnimTrack> {
    let mut out = Vec::with_capacity(tracks.len());
    for tr in tracks {
        let mut steps = Vec::with_capacity(tr.st.len());
        for AnimStep { t, e, f, v } in &tr.st {
            let mut changes = Vec::with_capacity(v.len());
            for entry in v {
                if let Some(arr) = entry.as_array() {
                    if arr.len() >= 3 {
                        if let Some(key) = arr[0].as_str() {
                            changes.push((
                                key.to_string(),
                                json_to_anim_value(&arr[1]),
                                json_to_anim_value(&arr[2]),
                            ));
                        }
                    }
                }
            }
            steps.push(CoreAnimStep {
                t: *t,
                e: *e,
                f: *f,
                v: changes,
            });
        }
        let mode = tr.mode.as_deref().and_then(AnimTrackMode::parse);
        out.push(CoreAnimTrack {
            s: tr.s,
            l: tr.l.unwrap_or(1),
            st: steps,
            parallel: tr.parallel.unwrap_or(false),
            mode,
        });
    }
    out
}

/// Convert protocol `app.as` JSON object into `CoreAnimSlice`.
pub fn protocol_slice_to_core(val: &Value) -> Option<CoreAnimSlice> {
    let obj = val.as_object()?;
    let start = obj.get("start")?.as_f64()?;
    let phase = obj.get("phase")?.as_f64()?;
    let duration = obj.get("duration")?.as_f64()?;
    let loops = obj
        .get("loops")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
        .unwrap_or(1) as i32;
    Some(CoreAnimSlice {
        start,
        phase,
        duration,
        loops,
    })
}

/// Fetch or lazily parse an `App`'s cached `CoreAnimTrack` slice once.
#[inline]
fn cached_app_core_tracks(app: &App) -> Option<std::borrow::Cow<'_, [CoreAnimTrack]>> {
    let tracks = app.an.as_deref()?;
    if tracks.is_empty() {
        return None;
    }
    Some(
        app.cached_an
            .get_or_init(tracks, || Arc::from(protocol_tracks_to_core(tracks))),
    )
}

/// Fetch or lazily parse an `App`'s cached `CoreAnimSlice` once.
#[inline]
fn cached_app_core_slice(app: &App) -> Option<CoreAnimSlice> {
    let raw = app.anim_slice.as_ref()?;
    app.cached_slice.get_or_init(|| protocol_slice_to_core(raw))
}

/// Fetch or lazily parse an `AppearanceFilter`'s cached `CoreAnimTrack` slice once.
#[inline]
fn cached_filter_core_tracks(filter: &AppearanceFilter) -> Option<std::borrow::Cow<'_, [CoreAnimTrack]>> {
    let tracks = filter.an.as_deref()?;
    if tracks.is_empty() {
        return None;
    }
    Some(
        filter
            .cached_an
            .get_or_init(tracks, || Arc::from(protocol_tracks_to_core(tracks))),
    )
}

/// Sample an `App`'s `an` (and optional `as` slice) at `world_time` (deciseconds).
///
/// Pre-parses `CoreAnimTrack`s once into `app.cached_an` (`OnceLock<Arc<[CoreAnimTrack]>>`)
/// so steady-state 60–240 Hz frames do zero `serde_json::Value` parsing or `Vec` allocations.
pub fn sample_app_at(app: &App, world_time: f64) -> Option<SampledAnim> {
    let core_tracks = cached_app_core_tracks(app)?;
    let slice = cached_app_core_slice(app);
    let base_offsets = AnimBaseOffsets {
        x: app.x.unwrap_or(0.0),
        y: app.y.unwrap_or(0.0),
        w: app.w.unwrap_or(0.0),
        z: app.z.unwrap_or(0.0),
    };
    sample_tracks(core_tracks.as_ref(), world_time, slice, Some(base_offsets))
}

/// Sample pre-converted `CoreAnimTrack`s with an `App`'s baseline pixel offsets.
pub fn sample_core_tracks_for_app(
    tracks: &[CoreAnimTrack],
    slice: Option<CoreAnimSlice>,
    app: &App,
    world_time: f64,
) -> Option<SampledAnim> {
    let base_offsets = AnimBaseOffsets {
        x: app.x.unwrap_or(0.0),
        y: app.y.unwrap_or(0.0),
        w: app.w.unwrap_or(0.0),
        z: app.z.unwrap_or(0.0),
    };
    sample_tracks(tracks, world_time, slice, Some(base_offsets))
}

/// Convert `dmrun_client_core::animate::AnimColor` into `protocol::WireColor`.
pub fn sampled_color_to_wire(c: &AnimColor) -> WireColor {
    match c {
        AnimColor::Hex(s) => WireColor::Hex(s.clone()),
        AnimColor::Matrix(vals) => {
            WireColor::Matrix(vals.iter().copied().map(WireColorEntry::Num).collect())
        }
    }
}

/// Sample active `animate(filter, ...)` tracks for a single appearance filter at `world_time`.
pub fn sample_filter_at(filter: &AppearanceFilter, world_time: f64) -> AppearanceFilter {
    let Some(core_tracks) = cached_filter_core_tracks(filter) else {
        return filter.clone();
    };
    let Some(raw) = sample_tracks_raw(core_tracks.as_ref(), world_time, None, None) else {
        return filter.clone();
    };
    let mut out = filter.clone();
    if let Some(AnimValue::Num(v)) = raw.get("x") {
        out.x = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("y") {
        out.y = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("size") {
        out.size = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("offset") {
        out.offset = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("radius") {
        out.radius = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("falloff") {
        out.falloff = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("factor") {
        out.factor = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("density") {
        out.density = Some(*v);
    }
    if let Some(AnimValue::Num(v)) = raw.get("repeat") {
        out.repeat = Some(*v);
    }
    match raw.get("threshold") {
        Some(AnimValue::Num(v)) => out.threshold = Some(ThresholdValue::Num(*v)),
        Some(AnimValue::Str(s)) => out.threshold = Some(ThresholdValue::Color(WireColor::Hex(s.clone()))),
        _ => {}
    }
    match raw.get("c") {
        Some(AnimValue::Str(s)) => out.color = Some(WireColor::Hex(s.clone())),
        Some(AnimValue::Vec(vals)) => {
            out.color = Some(WireColor::Matrix(
                vals.iter().copied().map(WireColorEntry::Num).collect(),
            ));
        }
        _ => {}
    }
    if let Some(AnimValue::Vec(vals)) = raw.get("tr") {
        if vals.len() == 6 {
            out.transform = Some([vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]]);
        }
    }
    if let Some(AnimValue::Num(a)) = raw.get("a") {
        let a_byte = a.round().clamp(0.0, 255.0) as u8;
        out.alpha = Some(f32::from(a_byte));
        if matches!(out.filter_type.as_deref(), Some("outline" | "drop_shadow")) {
            let base = match out.color.as_ref() {
                Some(WireColor::Hex(s)) => parse_hex_color(s).unwrap_or([0, 0, 0, 255]),
                _ => [0, 0, 0, 255],
            };
            out.color = Some(WireColor::Hex(format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                base[0], base[1], base[2], a_byte
            )));
        }
    }
    out
}

/// Returns `true` if `app` or any recursive overlay/underlay declares an `an` track list.
pub fn app_has_any_tracks(app: &App) -> bool {
    if app.an.as_ref().is_some_and(|v| !v.is_empty()) {
        return true;
    }
    if app
        .filters
        .as_ref()
        .is_some_and(|fs| fs.iter().any(|f| f.an.as_ref().is_some_and(|v| !v.is_empty())))
    {
        return true;
    }
    if app
        .o
        .as_ref()
        .is_some_and(|list| list.iter().any(app_has_any_tracks))
    {
        return true;
    }
    if app
        .u
        .as_ref()
        .is_some_and(|list| list.iter().any(app_has_any_tracks))
    {
        return true;
    }
    false
}

/// Returns `true` when `app`'s root `an` track list animates `"a"` (`alpha`).
pub fn app_has_root_alpha_tracks(app: &App) -> bool {
    app.an.as_ref().is_some_and(|tracks| {
        tracks.iter().any(|t| {
            t.st.iter().any(|st| {
                st.v.iter().any(|entry| {
                    entry
                        .as_array()
                        .and_then(|arr| arr.first())
                        .and_then(|k| k.as_str())
                        == Some("a")
                })
            })
        })
    })
}

fn track_list_active(tracks: &[AnimTrack], world_time: f64) -> bool {
    if tracks.is_empty() {
        return false;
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
    for tr in &tracks[start_idx..] {
        let loops = match tr.l.unwrap_or(1) {
            0 => 1,
            l => l,
        };
        if loops < 0 {
            return true;
        }
        let total: f64 = tr.st.iter().map(|s| f64::from(s.t)).sum();
        if tr.s + total * f64::from(loops) > world_time {
            return true;
        }
    }
    false
}

/// Returns `true` if `app` or any recursive overlay/underlay has a track still running at `world_time`.
pub fn app_has_active_animation(app: &App, world_time: f64) -> bool {
    if let Some(tracks) = app.an.as_deref() {
        if !tracks.is_empty() {
            let slice = cached_app_core_slice(app);
            if let Some(sl) = slice {
                let loops = if sl.loops == 0 { 1 } else { sl.loops };
                let end = if loops > 0 {
                    sl.start + sl.duration * f64::from(loops)
                } else {
                    f64::INFINITY
                };
                if end > world_time {
                    return true;
                }
            } else if track_list_active(tracks, world_time) {
                return true;
            }
        }
    }
    if let Some(filters) = app.filters.as_deref() {
        for f in filters {
            if let Some(tracks) = f.an.as_deref() {
                if track_list_active(tracks, world_time) {
                    return true;
                }
            }
        }
    }
    if app
        .o
        .as_ref()
        .is_some_and(|list| list.iter().any(|c| app_has_active_animation(c, world_time)))
    {
        return true;
    }
    if app
        .u
        .as_ref()
        .is_some_and(|list| list.iter().any(|c| app_has_active_animation(c, world_time)))
    {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::dmi::{DmiMetadata, DmiState};
    use crate::scene::DecodedSpriteSheet;
    use std::collections::HashMap;

    fn ghost_hud_assets() -> AssetManager {
        let assets = AssetManager::new(8);
        let mut states = HashMap::new();
        states.insert(
            "".to_string(),
            DmiState {
                name: "".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                loop_count: 0,
                rewind: false,
                movement: false,
                first_frame: 0,
            },
        );
        states.insert(
            "dnr".to_string(),
            DmiState {
                name: "dnr".to_string(),
                dirs: 1,
                frames: 1,
                delays: vec![1.0],
                loop_count: 0,
                rewind: false,
                movement: false,
                first_frame: 1,
            },
        );
        states.insert(
            "orbit_anim".to_string(),
            DmiState {
                name: "orbit_anim".to_string(),
                dirs: 1,
                frames: 3,
                delays: vec![1.0, 1.0, 1.0],
                loop_count: 0,
                rewind: false,
                movement: false,
                first_frame: 2,
            },
        );
        assets.insert_sheet(DecodedSpriteSheet {
            path: "icons/hud/screen_ghost.dmi".into(),
            width: 96,
            height: 32,
            rgba: vec![255; 96 * 32 * 4],
            meta: DmiMetadata {
                version: "4.0".into(),
                width: 32,
                height: 32,
                states,
                total_frames: 5,
            },
        });
        assets
    }

    #[test]
    fn state_flick_ignores_missing_dmi_state_even_when_unnamed_default_exists() {
        let assets = ghost_hud_assets();
        let mut anim = AnimationState::new();
        let missing = FlickMsg {
            id: 42,
            kind: "state".into(),
            value: "dnr_anim".into(),
            icon: Some("icons/hud/screen_ghost.dmi".into()),
        };
        anim.apply_flick_with_assets(&missing, None, &assets, 1.0);
        assert!(
            anim.active_flick(42, 1.0).is_none(),
            "missing DMI state `dnr_anim` must not install an active flick"
        );

        let present = FlickMsg {
            id: 43,
            kind: "state".into(),
            value: "orbit_anim".into(),
            icon: Some("icons/hud/screen_ghost.dmi".into()),
        };
        anim.apply_flick_with_assets(&present, None, &assets, 1.0);
        let active = anim.active_flick(43, 1.0).expect("existing state flick should install");
        assert_eq!(active.state, "orbit_anim");
        assert!((active.duration_sec - 0.3).abs() < 1e-6);
    }

    #[test]
    fn wall_clock_anchored_sync_runs_exact_realtime_across_arbitrary_fps_and_skips() {
        let mut anim = AnimationState::new();
        anim.sync_clock_at(1000.0, 0.5, 5000.0);
        assert!(anim.is_wall_clock_anchored());
        // Simulate 90 FPS non-VSync frame after 11.11ms (even with skipped intermediate wakeups)
        let wt1 = anim.resolve_frame_world_time(Some(1000.0), 0.5, 5011.11, 0.0);
        assert!((wt1 - 1000.1111).abs() < 1e-4, "expected 1000.1111, got {wt1}");
        // Simulate 150ms pickup animation completion regardless of frame cadence
        let wt2 = anim.resolve_frame_world_time(Some(1000.0), 0.5, 5150.0, 0.0);
        assert!((wt2 - 1001.5).abs() < 1e-4, "expected 1001.5, got {wt2}");
        // Next server tick re-anchors cleanly without drifting
        anim.sync_clock_at(1002.0, 0.5, 5200.0);
        let wt3 = anim.resolve_frame_world_time(Some(1002.0), 0.5, 5225.0, 0.0);
        assert!((wt3 - 1002.25).abs() < 1e-4, "expected 1002.25, got {wt3}");
    }

    #[test]
    fn sync_clock_at_jitter_deadband_never_steps_backward_and_snaps_on_large_drift() {
        let mut anim = AnimationState::new();
        anim.sync_clock_at(100.0, 0.5, 1000.0);

        // Next 20 Hz tick (`wt = 100.5`) arrives 18 ms late at 1068 ms:
        // wall-clock projection is 100.68 (`diff = -0.18 ds`, within ±0.25 ds deadband).
        // Must stay monotonic at 100.68 instead of stepping short animations backward to 100.50!
        anim.sync_clock_at(100.5, 0.5, 1068.0);
        assert!(
            (anim.world_time() - 100.68).abs() < 1e-6,
            "expected monotonic 100.68 within jitter deadband, got {}",
            anim.world_time()
        );

        // Moderate negative jitter (-0.45 ds, <= 1.0 ds) also never steps backward.
        anim.sync_clock_at(101.0, 0.5, 1145.0);
        assert!(
            anim.world_time() >= 101.44,
            "moderate negative jitter must never step backward, got {}",
            anim.world_time()
        );

        // Large drift (> 1.0 ds, e.g. server pause/reconnect jump) snaps immediately!
        anim.sync_clock_at(125.0, 0.5, 1200.0);
        assert!(
            (anim.world_time() - 125.0).abs() < 1e-6,
            "drift > 1.0 ds must snap immediately, got {}",
            anim.world_time()
        );
    }

    #[test]
    fn clock_heartbeat_with_stale_stationary_view_wt_never_rewinds_orbit_animation() {
        let mut anim = AnimationState::new();
        // Initial view arrives with a 20 ds (2.0 s) looping ghost orbit starting at T0 = 1000.0.
        anim.sync_clock_at(1000.0, 0.5, 0.0);
        let wt0 = anim.resolve_frame_world_time(Some(1000.0), 0.5, 0.0, 0.0);
        assert!((wt0 - 1000.0).abs() < 1e-6);

        // 0.5 s later (1/4 turn = 5.0 ds), stationary scene fast-skips views and a standalone
        // `Clock` packet arrives with wt = 1005.0 while `current_view.wt` is still Some(1000.0).
        anim.sync_clock_at(1005.0, 0.5, 500.0);
        let wt1 = anim.resolve_frame_world_time(Some(1000.0), 0.5, 500.0, 0.0);
        assert!(
            (wt1 - 1005.0).abs() < 1e-4,
            "stale view.wt after Clock heartbeat must NOT rewind back to 1000.0, got {wt1}"
        );

        // 1.5 s later (3/4 turn = 15.0 ds), another Clock heartbeat arrives with wt = 1015.0.
        anim.sync_clock_at(1015.0, 0.5, 1500.0);
        let wt2 = anim.resolve_frame_world_time(Some(1000.0), 0.5, 1500.0, 0.0);
        assert!(
            (wt2 - 1015.0).abs() < 1e-4,
            "second Clock heartbeat must keep orbit advancing past 3/4 turn, got {wt2}"
        );

        // 2.25 s later (past full 360° revolution), animation smoothly wraps through 1022.5.
        let wt3 = anim.resolve_frame_world_time(Some(1000.0), 0.5, 2250.0, 0.0);
        assert!(
            (wt3 - 1022.5).abs() < 1e-4,
            "expected continuous projection to 1022.5, got {wt3}"
        );
    }

    #[test]
    fn filter_animation_pulses_healthdoll_wound_outline_and_keeps_active() {
        let wound_filter = AppearanceFilter {
            filter_type: Some("outline".into()),
            size: Some(1.2),
            color: Some(WireColor::Hex("#ff003300".into())),
            alpha: Some(0.0),
            an: Some(vec![AnimTrack {
                s: 0.0,
                l: Some(-1),
                st: vec![
                    AnimStep {
                        t: 15.0,
                        e: 0,
                        f: Some(0),
                        v: vec![serde_json::json!(["a", 0, 200])],
                    },
                    AnimStep {
                        t: 15.0,
                        e: 0,
                        f: Some(0),
                        v: vec![serde_json::json!(["a", 200, 0])],
                    },
                ],
                parallel: None,
                mode: None,
            }]),
            ..Default::default()
        };
        let app = App {
            i: Some("icons/hud/healthdoll.dmi".into()),
            s: Some("chest".into()),
            p: Some(40),
            filters: Some(vec![wound_filter.clone()]),
            ..Default::default()
        };
        assert!(app_has_any_tracks(&app));
        assert!(app_has_active_animation(&app, 0.0));
        assert!(app_has_active_animation(&app, 9999.0));

        let check = |t: f64, expected_hex: &str, expected_alpha: f32| {
            let sampled = sample_filter_at(&wound_filter, t);
            assert_eq!(sampled.alpha, Some(expected_alpha), "t={t}");
            assert_eq!(
                sampled.color,
                Some(WireColor::Hex(expected_hex.into())),
                "t={t}"
            );
        };
        check(0.0, "#ff003300", 0.0);
        check(7.5, "#ff003364", 100.0);
        check(15.0, "#ff0033c8", 200.0);
        check(22.5, "#ff003364", 100.0);
        check(30.0, "#ff003300", 0.0);
    }

    #[test]
    fn cached_core_tracks_reuse_once_lock_and_detect_struct_update_replacement() {
        let mk_track = |to_x: f32| AnimTrack {
            s: 0.0,
            l: Some(1),
            st: vec![AnimStep {
                t: 10.0,
                e: 0,
                f: Some(0),
                v: vec![serde_json::json!(["x", 0.0, to_x])],
            }],
            parallel: None,
            mode: None,
        };
        let app = App {
            i: Some("mob.dmi".into()),
            an: Some(vec![mk_track(20.0)]),
            ..Default::default()
        };
        let unsampled_clone = app.clone();

        // First sample populates `cached_an`; second sample reuses exact same slice pointer!
        let s1 = sample_app_at(&app, 5.0).expect("sampled at t=5");
        assert!((s1.pixel_x.unwrap() - 10.0).abs() < 1e-4);
        assert_eq!(app, unsampled_clone, "CachedCoreTracks must stay PartialEq-transparent");

        let ptr1 = cached_app_core_tracks(&app).unwrap().as_ptr();
        let ptr2 = cached_app_core_tracks(&app).unwrap().as_ptr();
        assert_eq!(ptr1, ptr2, "repeated sampling must reuse cached CoreAnimTrack slice");

        // Replacing `an` via struct-update (`..app`) after sampling must NOT serve stale tracks!
        let replaced = App {
            an: Some(vec![mk_track(100.0)]),
            ..app
        };
        let s_replaced = sample_app_at(&replaced, 5.0).expect("sampled replaced app");
        assert!((s_replaced.pixel_x.unwrap() - 50.0).abs() < 1e-4);
    }
}
