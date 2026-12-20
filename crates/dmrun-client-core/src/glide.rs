//! Smooth BYOND step & throw glide interpolation shared by Native and Web clients.
//!
//! Enforces exact BYOND semantics:
//! - `glide_size < 0.0` (`NO_STEPS = -1.0`): immediate snap (`None`), zero backwards lag.
//! - Single-tile movement (`dist <= 1.5`): smooth linear interpolation with perpendicular turn
//!   detection so 90° turns don't rubber-band.
//! - Multi-tile throws (`1.5 < dist <= 8.0` with `glide_size > 0.0`) and coalesced TCP-retransmit
//!   walk bursts (`1.5 < dist <= 4.0` with `glide_size == 0.0`): smooth multi-tile glide.
//! - Long teleports (`dist > 8.0`, or `dist > 4.0` when `glide_size == 0.0`): instant snap.

use crate::screen_loc::TILE_SIZE_PX;
use serde::{Deserialize, Serialize};

/// Upper bound on a single step glide duration in milliseconds.
pub const MAX_STEP_INTERVAL_MS: f64 = 1000.0;
/// Maximum distance (in tiles) eligible for multi-tile throw gliding (`glide_size > 0.0`).
pub const MAX_THROW_GLIDE_TILES: f32 = 8.0;
/// Maximum distance (in tiles) eligible for default-speed (`glide_size == 0.0`) TCP-burst gliding
/// before treating the jump as an instant teleport.
pub const MAX_BURST_GLIDE_TILES: f32 = 4.0;

/// One immediately preceding linear glide leg expressed relative to the new target.
///
/// When a smoothed display clock (`FrameClock`) samples slightly earlier than a newly
/// arrived view's `t0_ms`, [`StepGlide::sample`] evaluates this prior leg instead of
/// clamping flat at `u = 0` (mirroring Web `Glide.before`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StepGlideBefore {
    pub t0_ms: f64,
    pub duration_ms: f64,
    pub ox: f32,
    pub oy: f32,
    pub dx: f32,
    pub dy: f32,
}

/// Linear or C1-continuous Cubic Hermite glide state for a moving atom or camera eye.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StepGlide {
    /// Initial pixel offset from target position at `t0_ms` (decays to 0).
    pub ox: f32,
    pub oy: f32,
    /// Duration of glide in milliseconds.
    pub duration_ms: f64,
    /// Start timestamp in milliseconds.
    pub t0_ms: f64,
    /// Step direction delta X in tiles (`old_x - new_x`).
    pub dx: f32,
    /// Step direction delta Y in tiles (`old_y - new_y`).
    pub dy: f32,
    /// Normalized Cubic Hermite initial tangent `dP/du` at `u = 0` (pixels per duration).
    #[serde(default)]
    pub mx: f32,
    #[serde(default)]
    pub my: f32,
    /// When `true`, [`Self::sample`] evaluates a C1-continuous Cubic Hermite curve
    /// (`P(0) = (ox, oy)`, `P(1) = (0, 0)`, `P'(0) = (mx, my)`, `P'(1) = (0, 0)`).
    /// When `false`, evaluates exact linear BYOND step interpolation.
    #[serde(default)]
    pub curved: bool,
    /// Smoothed inter-step arrival interval in milliseconds (for adaptive item cadence).
    #[serde(default)]
    pub cadence_ms: f64,
    /// `true` when this glide originates purely from a within-tile visual `pixel_x`/`pixel_y`
    /// offset change rather than tile or `step_x`/`step_y` movement (must not trigger DMI
    /// `movement = 1` sprite states or compound oscillating in-place shakes).
    #[serde(default)]
    pub pixel_only: bool,
    /// Server authoritative timestamp in milliseconds (`view.wt * 100.0`) for this step.
    #[serde(default)]
    pub authority_time_ms: Option<f64>,
    /// Smoothed authoritative inter-step interval in milliseconds derived from repeated
    /// same-direction server timestamps (immune to client network arrival jitter).
    #[serde(default)]
    pub authority_interval_ms: Option<f64>,
    /// Exponentially smoothed step length in pixels along a continuous run (mirrors Web `avgStepPx`).
    #[serde(default)]
    pub avg_step_px: Option<f64>,
    /// Decaying upper envelope of local minus server time, in milliseconds.
    #[serde(default)]
    pub phase_max_ms: Option<f64>,
    /// One immediately preceding linear leg for smooth sampling when `now_ms < t0_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<StepGlideBefore>,
}

impl StepGlide {
    /// Sample the remaining pixel offset `[dx_px, dy_px]` at timestamp `now_ms`.
    #[inline]
    pub fn sample(&self, now_ms: f64) -> [f32; 2] {
        if self.duration_ms <= 0.0 {
            return [0.0, 0.0];
        }
        if now_ms < self.t0_ms {
            if let Some(b) = self.before {
                if b.duration_ms > 0.0 {
                    let rem = (1.0 - (now_ms - b.t0_ms) / b.duration_ms).clamp(0.0, 1.0) as f32;
                    return [b.dx + b.ox * rem, b.dy + b.oy * rem];
                }
            }
        }
        let u = ((now_ms - self.t0_ms) / self.duration_ms).clamp(0.0, 1.0) as f32;
        if self.curved {
            let inv = 1.0 - u;
            let inv2 = inv * inv;
            let h00 = inv2 * (1.0 + 2.0 * u);
            let h10 = u * inv2;
            [self.ox * h00 + self.mx * h10, self.oy * h00 + self.my * h10]
        } else {
            let rem = 1.0 - u;
            [self.ox * rem, self.oy * rem]
        }
    }

    /// Instantaneous visual velocity `[vx, vy]` in pixels per millisecond at `now_ms`.
    #[inline]
    pub fn velocity_px_per_ms(&self, now_ms: f64) -> [f32; 2] {
        if self.duration_ms <= 0.0 || now_ms >= self.t0_ms + self.duration_ms {
            return [0.0, 0.0];
        }
        if now_ms < self.t0_ms {
            if let Some(b) = self.before {
                if b.duration_ms > 0.0 && now_ms >= b.t0_ms && now_ms < b.t0_ms + b.duration_ms {
                    let inv_b = 1.0 / (b.duration_ms as f32);
                    return [-b.ox * inv_b, -b.oy * inv_b];
                }
            }
            return [0.0, 0.0];
        }
        let inv_d = 1.0 / (self.duration_ms as f32);
        if self.curved {
            let u = ((now_ms - self.t0_ms) / self.duration_ms).clamp(0.0, 1.0) as f32;
            let dh00 = 6.0 * u * (u - 1.0);
            let dh10 = (1.0 - u) * (1.0 - 3.0 * u);
            [
                (self.ox * dh00 + self.mx * dh10) * inv_d,
                (self.oy * dh00 + self.my * dh10) * inv_d,
            ]
        } else {
            [-self.ox * inv_d, -self.oy * inv_d]
        }
    }

    /// Returns `true` while the glide has remaining duration at `now_ms`.
    #[inline]
    pub fn is_active(&self, now_ms: f64) -> bool {
        self.duration_ms > 0.0 && now_ms - self.t0_ms < self.duration_ms
    }
}

/// Retarget a single-tile step, sub-tile pixel step, or multi-tile throw/burst glide smoothly
/// without visual overshooting.
///
/// Delegates to [`compute_step_glide_with_authority`] with `authority_time_ms = None`.
pub fn compute_step_glide(
    previous: Option<StepGlide>,
    dx_tiles: f32,
    dy_tiles: f32,
    glide_size: f32,
    tick_ms: f64,
    now_ms: f64,
) -> Option<StepGlide> {
    compute_step_glide_with_authority(
        previous, dx_tiles, dy_tiles, glide_size, tick_ms, now_ms, None,
    )
}

#[inline]
fn same_axis_dir(a: f32, b: f32) -> bool {
    (a.abs() < 1e-4 && b.abs() < 1e-4)
        || (a.abs() >= 1e-4 && b.abs() >= 1e-4 && a.signum() == b.signum())
}

/// Retarget a single-tile step, sub-tile pixel step, or multi-tile throw/burst glide with
/// optional server authoritative timestamp (`view.wt * 100.0`) cadence tracking.
///
/// Arguments:
/// - `previous`: any prior glide for the same atom or eye (may be recently expired for cadence).
/// - `dx_tiles`, `dy_tiles`: displacement in tiles from new position back to previous position
///   (`old_tile - new_tile + (old_step - new_step) / 32.0`).
/// - `glide_size`: BYOND `atom.glide_size` (`< 0` = `NO_STEPS` snap, `0` = default 4 px/tick,
///   `> 0` = explicit pixels per tick).
/// - `tick_ms`: server tick duration in milliseconds (`world.tick_lag * 100.0`).
/// - `now_ms`: monotonic client clock in milliseconds.
/// - `authority_time_ms`: optional server `world.time * 100.0` in milliseconds (immune to TCP
///   arrival jitter, mirroring Web `client/src/movement-glide.ts`).
pub fn compute_step_glide_with_authority(
    previous: Option<StepGlide>,
    dx_tiles: f32,
    dy_tiles: f32,
    glide_size: f32,
    tick_ms: f64,
    now_ms: f64,
    authority_time_ms: Option<f64>,
) -> Option<StepGlide> {
    let tile = TILE_SIZE_PX;
    if !dx_tiles.is_finite()
        || !dy_tiles.is_finite()
        || !glide_size.is_finite()
        || !tick_ms.is_finite()
        || tick_ms <= 0.0
        || tick_ms > MAX_STEP_INTERVAL_MS
        || !now_ms.is_finite()
    {
        return None;
    }
    if glide_size < 0.0 {
        // BYOND NO_STEPS (-1): snap immediately.
        return None;
    }
    let dist_tiles = dx_tiles.abs().max(dy_tiles.abs());
    if dist_tiles < 1e-4 {
        return None;
    }
    let auth_ms = authority_time_ms.filter(|t| t.is_finite());
    let speed = if glide_size > 0.0 { glide_size } else { 4.0 };
    let tile_ms = f64::from(tile / speed) * tick_ms;

    let prev_active = previous.filter(|p| p.is_active(now_ms));
    let prev_rem = prev_active.map_or([0.0, 0.0], |p| p.sample(now_ms));
    let fast_step = tile_ms <= tick_ms * 1.25;

    if dist_tiles > 1.5 {
        // Multi-tile throw glide (`glide_size > 0`, up to `MAX_THROW_GLIDE_TILES = 8`), or
        // coalesced TCP-retransmit walk burst (`glide_size == 0`, up to `MAX_BURST_GLIDE_TILES = 4`);
        // longer jumps are real teleports and snap immediately.
        let max_tiles = if glide_size > 0.0 {
            MAX_THROW_GLIDE_TILES
        } else {
            MAX_BURST_GLIDE_TILES
        };
        if dist_tiles > max_tiles {
            return None;
        }
        let max_span = max_tiles * tile;
        let ox = (dx_tiles * tile + prev_rem[0]).clamp(-max_span, max_span);
        let oy = (dy_tiles * tile + prev_rem[1]).clamp(-max_span, max_span);
        if ox.abs() < 1e-3 && oy.abs() < 1e-3 {
            return None;
        }
        let span_tiles = f64::from(ox.abs().max(oy.abs()) / tile);
        let max_ms = if glide_size > 0.0 {
            tick_ms * 2.5
        } else {
            (tick_ms * 4.0).min(MAX_STEP_INTERVAL_MS)
        };
        let ms = (span_tiles * tile_ms).clamp(tick_ms * 0.85, max_ms);
        return Some(StepGlide {
            ox,
            oy,
            duration_ms: ms.max(1.0),
            t0_ms: now_ms,
            dx: dx_tiles,
            dy: dy_tiles,
            mx: 0.0,
            my: 0.0,
            curved: false,
            cadence_ms: 0.0,
            pixel_only: false,
            authority_time_ms: auth_ms,
            authority_interval_ms: None,
            avg_step_px: None,
            phase_max_ms: None,
            before: None,
        });
    }

    // Preserve collinear residual momentum along active movement axes (continuing or reversing
    // along X/Y, including NE -> E heading adjustments). On sub-tile steps (e.g. corner-funneling
    // `(dx, nudge_y) -> (dx, 0)`), also preserve visible orthogonal residuals (`0.5..=12px`) so
    // in-flight perpendicular glide drains smoothly instead of snapping to 0 on a single frame,
    // while still zeroing sub-pixel dust and orthogonal remnants on genuine full-tile 90-degree turns.
    const MIN_SUBTILE_ORTHO_RESIDUAL_PX: f32 = 0.5;
    const MAX_SUBTILE_ORTHO_RESIDUAL_PX: f32 = 12.0;
    let sub_tile = dist_tiles < 0.95;
    let active_x = dx_tiles.abs() > 1e-4;
    let active_y = dy_tiles.abs() > 1e-4;
    let keep_x = prev_active.is_some()
        && (active_x
            || (sub_tile
                && active_y
                && prev_rem[0].abs() >= MIN_SUBTILE_ORTHO_RESIDUAL_PX
                && prev_rem[0].abs() <= MAX_SUBTILE_ORTHO_RESIDUAL_PX));
    let keep_y = prev_active.is_some()
        && (active_y
            || (sub_tile
                && active_x
                && prev_rem[1].abs() >= MIN_SUBTILE_ORTHO_RESIDUAL_PX
                && prev_rem[1].abs() <= MAX_SUBTILE_ORTHO_RESIDUAL_PX));
    let max_offset = if fast_step { 2.0 * tile } else { 1.5 * tile };
    let ox =
        (dx_tiles * tile + if keep_x { prev_rem[0] } else { 0.0 }).clamp(-max_offset, max_offset);
    let oy =
        (dy_tiles * tile + if keep_y { prev_rem[1] } else { 0.0 }).clamp(-max_offset, max_offset);
    if ox.abs() < 1e-3 && oy.abs() < 1e-3 {
        return None;
    }

    let distance = f64::from(dist_tiles * tile);
    let prev_dist = previous.map_or(0.0, |p| f64::from(p.dx.abs().max(p.dy.abs()) * tile));
    let same_direction = previous.is_some_and(|p| {
        same_axis_dir(dx_tiles, p.dx)
            && same_axis_dir(dy_tiles, p.dy)
            && prev_dist > 0.0
            && (distance - prev_dist).abs() <= 2.5_f64.max(prev_dist * 0.35)
    });
    let avg_step_px = match previous
        .filter(|_| same_direction)
        .and_then(|p| p.avg_step_px)
    {
        Some(prev_avg) => prev_avg * 0.8 + distance * 0.2,
        None => distance,
    };
    // Keep only the immediately preceding linear leg so a smoothed display clock slightly
    // earlier than `t0_ms` evaluates the previous segment continuously instead of clamping.
    let elapsed_prev = previous.map_or(f64::INFINITY, |p| (now_ms - p.t0_ms).max(0.0));
    let before = previous
        .filter(|p| {
            !p.curved
                && same_direction
                && p.duration_ms > 0.0
                && elapsed_prev < p.duration_ms + tick_ms
        })
        .map(|p| {
            let remaining = (1.0 - elapsed_prev / p.duration_ms).clamp(0.0, 1.0) as f32;
            StepGlideBefore {
                t0_ms: p.t0_ms,
                duration_ms: p.duration_ms,
                ox: p.ox,
                oy: p.oy,
                dx: ox - p.ox * remaining,
                dy: oy - p.oy * remaining,
            }
        });

    // Maintain constant linear velocity (`total_dist / speed`) across early/late network
    // packets (matching Web `movement-glide.ts`), using server `authority_time_ms` cadence when
    // available and giving continuous sub-tile pixel movement ("不走格子") and 1-tick fast moves
    // a smooth jitter reserve so 20-35 ms WAN arrival jitter never stalls the stride.
    let total_dist = f64::from(ox.abs().max(oy.abs()));
    let prior_dist = f64::from(
        (if prev_active.is_some() && active_x {
            prev_rem[0].abs()
        } else {
            0.0
        })
        .max(if prev_active.is_some() && active_y {
            prev_rem[1].abs()
        } else {
            0.0
        }),
    );
    let base = (tile_ms * f64::from(dist_tiles)).clamp(tick_ms, MAX_STEP_INTERVAL_MS);
    let cushion = tick_ms.min(base / 3.0);
    let nominal_speed = f64::from(tile) / tile_ms.max(1.0);

    let authority_interval = match (auth_ms, previous.and_then(|p| p.authority_time_ms)) {
        (Some(cur), Some(prev_auth)) if same_direction => {
            let dt = cur - prev_auth;
            if dt >= tick_ms - 1.0 && dt <= MAX_STEP_INTERVAL_MS {
                Some(dt)
            } else {
                None
            }
        }
        _ => None,
    };

    // Learn the interval only after two compatible server deltas. A symmetric
    // filter doesn't bias alternating short/long ticks towards the longer one.
    let cadence = authority_interval
        .zip(previous.and_then(|p| p.authority_interval_ms))
        .filter(|(dt, prior)| (dt - prior).abs() <= 1.0_f64.max(tick_ms.min(dt.max(*prior) * 0.35)))
        .map(|(dt, prior)| prior + (dt - prior) * 0.5);
    let duration = cadence.unwrap_or(base);
    let confirmed_speed = avg_step_px / duration;
    // Whole tiles have no stride rounding. Even a small persistent speed
    // mismatch would drain the reserve and cause a periodic stop.
    let stable_tiles = dist_tiles == 1.0
        && prev_dist == f64::from(tile)
        && cadence
            .zip(authority_interval)
            .is_some_and(|(avg, dt)| (avg - dt).abs() <= 0.5);
    let speed = if stable_tiles
        || (cadence.is_some() && (confirmed_speed - nominal_speed).abs() > nominal_speed * 0.15)
    {
        confirmed_speed
    } else {
        nominal_speed
    };

    // When a packet arrives early the existing residual is larger. Give it
    // room to drain at the same speed instead of forcing every segment under
    // a fixed duration cap. Only differences in phase matter (arbitrary epochs).
    let phase = auth_ms.map(|t| now_ms - t);
    let phase_max_ms = phase.map(|cur| {
        let Some((prev, dt)) = previous.zip(authority_interval) else {
            return cur;
        };
        let last = cur + dt - (now_ms - prev.t0_ms);
        if (cur - last).abs() > tick_ms * 2.0 {
            cur
        } else {
            cur.max(prev.phase_max_ms.unwrap_or(last) - tick_ms / 32.0)
        }
    });
    let early = phase_max_ms
        .zip(phase)
        .map_or(0.0, |(peak, cur)| peak - cur);
    let every_tick = duration <= tick_ms + 1.0;
    let reserve = if sub_tile && every_tick {
        tick_ms * 0.6
    } else if every_tick {
        tick_ms * 0.35
    } else if duration > base + cushion {
        tick_ms * 0.125
    } else {
        tick_ms * 0.25
    };
    let max_extra = if sub_tile && every_tick {
        tick_ms * 0.75
    } else if every_tick {
        tick_ms * 0.65
    } else if cadence.is_none() {
        cushion
    } else if (duration - base).abs() > cushion {
        // Drop queued lag promptly when authoritative speed replaces stale metadata.
        reserve
    } else {
        (reserve + early).min(tick_ms).min(duration * 0.5)
    };

    // Reserve only when starting or nearly drained. Reapplying a 1.6-tick
    // minimum to every 8px step brakes late packets and accelerates early ones.
    let linear_ms = total_dist / speed;
    // Refill on sustained lateness when the remaining buffer cannot cover
    // another arrival delayed by the same amount.
    let late = previous.map_or(0.0, |p| (now_ms - p.t0_ms - duration).max(0.0));
    // Scale the drained-buffer tolerance down to Q4 precision on tiny strides.
    let epsilon = (distance / 16.0).min(0.5);
    let refill = prior_dist < epsilon || (sub_tile && every_tick && prior_dist < late * speed);
    let ms = if refill && total_dist >= distance - epsilon {
        let tick_boundary = (base / tick_ms - 1e-6).ceil() * tick_ms;
        if cadence.is_none() && !every_tick {
            (base + reserve).max(tick_boundary)
        } else {
            duration + reserve
        }
    } else {
        linear_ms.max(tick_ms * 0.85)
    }
    .min(duration + max_extra)
    .clamp(1.0, MAX_STEP_INTERVAL_MS);

    Some(StepGlide {
        ox,
        oy,
        duration_ms: ms,
        t0_ms: now_ms,
        dx: dx_tiles,
        dy: dy_tiles,
        mx: 0.0,
        my: 0.0,
        curved: false,
        cadence_ms: cadence.unwrap_or(0.0),
        pixel_only: false,
        authority_time_ms: auth_ms,
        authority_interval_ms: cadence.or(authority_interval),
        avg_step_px: Some(avg_step_px),
        phase_max_ms,
        before,
    })
}

/// SS14-style continuous simulated trajectory interpolation for moving items & movables.
///
/// Unlike strict grid-corner BYOND step gliding:
/// - Smoothly glides multi-tile moves (`<= MAX_THROW_GLIDE_TILES`) even when `glide_size == 0.0`
///   (only `glide_size < 0.0` `NO_STEPS` or long teleports `> 8` tiles snap).
/// - Preserves exact visual position and inherits velocity across Bresenham diagonal stair-steps
///   and turns via a C1-continuous Cubic Hermite spline (`P(1) = 0`, `P'(1) = 0`), eliminating
///   rigid L-shaped grid corner snaps.
/// - Clamps target-axis launch tangent to `<= 1.85 * L` (mathematically guaranteed zero overshoot
///   past the authoritative tile) and lateral tangent to `<= 0.65 * L` (tight corridor arcs),
///   while damping >90° reversals cleanly for crisp wall bounces.
/// - Adapts duration smoothly to observed server step cadence when `glide_size == 0.0`.
pub fn compute_trajectory_glide(
    previous: Option<StepGlide>,
    dx_tiles: f32,
    dy_tiles: f32,
    glide_size: f32,
    tick_ms: f64,
    now_ms: f64,
) -> Option<StepGlide> {
    compute_trajectory_glide_with_authority(
        previous, dx_tiles, dy_tiles, glide_size, tick_ms, now_ms, None,
    )
}

/// As [`compute_trajectory_glide`], using server `wt * 100` to measure the stride
/// interval. Sampling and retargeting always stay on the local monotonic clock.
pub fn compute_trajectory_glide_with_authority(
    previous: Option<StepGlide>,
    dx_tiles: f32,
    dy_tiles: f32,
    glide_size: f32,
    tick_ms: f64,
    now_ms: f64,
    authority_time_ms: Option<f64>,
) -> Option<StepGlide> {
    compute_trajectory_glide_for_motion(
        previous,
        dx_tiles,
        dy_tiles,
        glide_size,
        tick_ms,
        now_ms,
        authority_time_ms,
        false,
    )
}

/// Extended [`compute_trajectory_glide_with_authority`] that distinguishes true world movement
/// (`pixel_only == false`) from within-tile `pixel_x`/`pixel_y` nudges (`pixel_only == true`).
///
/// World-moving linear continuations and sub-tile pixel steps delegate to
/// [`compute_step_glide_with_authority`] for constant linear velocity with zero stop-start
/// Hermite oscillation, while corners/turns, multi-tile throws, and pixel-only drops keep C1
/// Cubic Hermite curves.
#[allow(clippy::too_many_arguments)]
pub fn compute_trajectory_glide_for_motion(
    previous: Option<StepGlide>,
    dx_tiles: f32,
    dy_tiles: f32,
    glide_size: f32,
    tick_ms: f64,
    now_ms: f64,
    authority_time_ms: Option<f64>,
    pixel_only: bool,
) -> Option<StepGlide> {
    let tile = TILE_SIZE_PX;
    if !dx_tiles.is_finite()
        || !dy_tiles.is_finite()
        || !glide_size.is_finite()
        || !tick_ms.is_finite()
        || tick_ms <= 0.0
        || tick_ms > MAX_STEP_INTERVAL_MS
        || !now_ms.is_finite()
    {
        return None;
    }
    if glide_size < 0.0 {
        return None;
    }
    let dist_tiles = dx_tiles.abs().max(dy_tiles.abs());
    if dist_tiles < 1e-4 || dist_tiles > MAX_THROW_GLIDE_TILES {
        return None;
    }

    let prev_active = previous.filter(|p| p.is_active(now_ms));
    // Rapid back-and-forth sub-tile pixel oscillation (e.g. vibrating machinery, tick-by-tick
    // manual DM shake loops) must snap cleanly instead of compounding Hermite lag & keeping
    // `has_active_glides` permanently active.
    if dist_tiles < 0.5 {
        if let Some(p) = prev_active {
            let prev_dist = p.dx.abs().max(p.dy.abs());
            if prev_dist < 0.5 && (dx_tiles * p.dx + dy_tiles * p.dy) < 0.0 {
                return None;
            }
        }
    }
    let prev_rem = prev_active.map_or([0.0, 0.0], |p| p.sample(now_ms));
    let prev_vel = prev_active.map_or([0.0, 0.0], |p| p.velocity_px_per_ms(now_ms));

    // Preserve exact C0 visual position across corners & diagonal Bresenham steps.
    let max_span = if dist_tiles > 1.5 {
        MAX_THROW_GLIDE_TILES * tile
    } else {
        2.5 * tile
    };
    let ox = (dx_tiles * tile + prev_rem[0]).clamp(-max_span, max_span);
    let oy = (dy_tiles * tile + prev_rem[1]).clamp(-max_span, max_span);
    let span_px = ox.hypot(oy);
    if span_px < 1e-3 {
        return None;
    }

    // A delivery stall or two packets in the same frame should not change
    // the learned cadence. Fall back to arrival deltas only without a clock pair.
    let auth = authority_time_ms.filter(|t| t.is_finite());
    let server_dt = auth
        .zip(previous.and_then(|p| p.authority_time_ms))
        .map(|(t, prev)| t - prev);
    let elapsed = if auth.is_some() {
        server_dt
    } else {
        previous.map(|p| now_ms - p.t0_ms)
    };
    let recent_prev = previous.filter(|_| elapsed.is_some_and(|dt| (0.0..=550.0).contains(&dt)));
    let observed_dt = elapsed.filter(|&dt| dt >= tick_ms * 0.6 && dt <= 550.0);
    let authority_interval_ms = server_dt.and(observed_dt);
    let cadence_ms = match (
        recent_prev
            .filter(|p| auth.is_none() || p.authority_interval_ms.is_some())
            .map(|p| p.cadence_ms)
            .filter(|&c| c > 0.0),
        observed_dt,
    ) {
        (Some(prev_c), Some(dt)) => prev_c * 0.6 + dt * 0.4,
        (None, Some(dt)) => dt,
        (Some(prev_c), None) => prev_c,
        (None, None) => 0.0,
    };

    let ms = if dist_tiles > 1.5 {
        // Multi-tile throw / knockback / conveyor jump (supports both authored and default glide_size).
        let speed = if glide_size > 0.0 { glide_size } else { 12.0 };
        let tile_ms = f64::from(tile / speed) * tick_ms;
        let span_tiles = f64::from(ox.abs().max(oy.abs()) / tile);
        let min_ms = if glide_size > 0.0 {
            tick_ms * 0.9
        } else {
            tick_ms * 1.1
        };
        let max_ms = if glide_size > 0.0 {
            tick_ms * 3.0
        } else {
            tick_ms * 3.5
        };
        (span_tiles * tile_ms).clamp(min_ms, max_ms)
    } else if dist_tiles < 0.95 && glide_size == 0.0 {
        // Gentle within-tile drop / nudge / fractional pixel slide.
        let base = f64::from(span_px / tile) * 180.0;
        base.clamp((tick_ms * 1.1).min(180.0), 180.0)
    } else if glide_size > 0.0 {
        // Respect authored DM glide speed while covering tick boundaries cleanly.
        let tile_ms = f64::from(tile / glide_size) * tick_ms;
        let base = (tile_ms * f64::from(dist_tiles)).clamp(tick_ms, MAX_STEP_INTERVAL_MS);
        let cushion = tick_ms.min(base / 3.0);
        (base + cushion * 0.5).clamp(tick_ms, MAX_STEP_INTERVAL_MS)
    } else {
        // Default `glide_size == 0`: responsive 6.4 px/tick (~250ms/tile at 50ms ticks),
        // smoothly adapting to real conveyor / pulling / throwing cadence.
        let default_tile_ms =
            (f64::from(tile / 6.4) * tick_ms).clamp((tick_ms * 1.2).min(280.0), 280.0);
        let target = if cadence_ms > 0.0 {
            (cadence_ms * 1.12).clamp((tick_ms * 1.05).min(340.0), 340.0)
        } else {
            default_tile_ms
        };
        let lag_ratio = f64::from((span_px / tile).clamp(0.85, 1.5));
        (target * lag_ratio.min(1.25)).clamp(tick_ms.min(380.0), 380.0)
    };
    let distance_px = f64::from(dist_tiles * tile);
    let same_dir_recent = recent_prev.is_some_and(|p| {
        !p.pixel_only
            && same_axis_dir(dx_tiles, p.dx)
            && same_axis_dir(dy_tiles, p.dy)
            && {
                let prev_dist = f64::from(p.dx.abs().max(p.dy.abs()) * tile);
                prev_dist > 0.0 && (distance_px - prev_dist).abs() <= 2.5_f64.max(prev_dist * 0.35)
            }
    });
    // Continuous straight walking (1-tile NPCs & mobs) and sub-tile pixel-stepping (tolerating
    // Bresenham ±2.5px stride variation) must hold constant linear velocity instead of easing to
    // zero at the end of every step and lunging at 1.25× on the next. Keep Cubic Hermite for
    // corners/turns, multi-tile throws, and within-tile pixel-only nudges.
    let linear_step = !pixel_only
        && dist_tiles <= 1.5
        && (glide_size > 0.0 || cadence_ms > 0.0)
        && ((dist_tiles < 0.95 && glide_size > 0.0)
            || (glide_size > 0.0 && prev_active.is_none())
            || same_dir_recent);
    if linear_step {
        let eff_glide_size = if glide_size > 0.0 {
            glide_size
        } else {
            let stride_px = recent_prev
                .filter(|_| same_dir_recent)
                .and_then(|p| p.avg_step_px)
                .map_or(distance_px, |avg| avg * 0.8 + distance_px * 0.2);
            if dist_tiles < 0.95 && cadence_ms <= tick_ms + 1.0 {
                stride_px as f32
            } else {
                ((stride_px * tick_ms) / cadence_ms.max(tick_ms)) as f32
            }
        };
        let mut run = compute_step_glide_with_authority(
            previous,
            dx_tiles,
            dy_tiles,
            eff_glide_size,
            tick_ms,
            now_ms,
            auth,
        )?;
        run.cadence_ms = cadence_ms;
        if run.authority_interval_ms.is_none() {
            run.authority_interval_ms = authority_interval_ms;
        }
        return Some(run);
    }
    let duration_ms = if dist_tiles < 0.95 && auth.is_some() {
        if cadence_ms <= tick_ms + 1.0 {
            ms.max(tick_ms * 1.6)
        } else if glide_size == 0.0 {
            cadence_ms * 1.12
        } else {
            ms
        }
    } else {
        ms
    }
    .max(1.0);

    // Compute C1-continuous Cubic Hermite initial tangent M0 = dP/du at u = 0.
    // Default launch from rest: M0 = -1.25 * P0 (snappy immediate response, strict monotonic ease-out).
    let rest_mx = -1.25 * ox;
    let rest_my = -1.25 * oy;

    let (mx, my) = if prev_vel[0].abs() + prev_vel[1].abs() > 1e-4 {
        let pmx = prev_vel[0] * (duration_ms as f32);
        let pmy = prev_vel[1] * (duration_ms as f32);
        let pm_len = pmx.hypot(pmy);
        // Unit vector pointing from P0 toward target (0, 0).
        let tx = -ox / span_px;
        let ty = -oy / span_px;
        let cos_theta = if pm_len > 1e-4 {
            (pmx * tx + pmy * ty) / pm_len
        } else {
            -1.0
        };
        if cos_theta >= 0.0 {
            // Forward or diagonal/corner turn (0°..90°): blend inherited velocity into smooth arc.
            let scale = if pm_len > 1.5 * span_px {
                (1.5 * span_px) / pm_len
            } else {
                1.0
            };
            let bx = 0.75 * pmx * scale + 0.25 * rest_mx;
            let by = 0.75 * pmy * scale + 0.25 * rest_my;
            // Decompose into target-axis and perpendicular components to guarantee zero overshoot
            // past target (`along <= 1.85 * L`) and tight corridor curving (`|perp| <= 0.65 * L`).
            let along = (bx * tx + by * ty).clamp(0.55 * span_px, 1.85 * span_px);
            let px_vec = -ty;
            let py_vec = tx;
            let perp = (bx * px_vec + by * py_vec).clamp(-0.65 * span_px, 0.65 * span_px);
            (tx * along + px_vec * perp, ty * along + py_vec * perp)
        } else {
            // Sharp reversal (>90°, e.g., wall bounce): reset cleanly with zero backwards loop.
            (rest_mx, rest_my)
        }
    } else {
        (rest_mx, rest_my)
    };

    Some(StepGlide {
        ox,
        oy,
        duration_ms,
        t0_ms: now_ms,
        dx: dx_tiles,
        dy: dy_tiles,
        mx,
        my,
        curved: true,
        cadence_ms,
        pixel_only,
        authority_time_ms: auth,
        authority_interval_ms,
        avg_step_px: None,
        phase_max_ms: None,
        before: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trajectory_clock_survives_batched_delivery_and_resets_on_rewind() {
        let step = |p, now, wt| {
            compute_trajectory_glide_with_authority(p, -1., 0., 0., 50., now, Some(wt)).unwrap()
        };
        let a = step(None, 10., 100.);
        let b = step(Some(a), 700., 200.);
        let c = step(Some(b), 700., 300.);
        assert_eq!(c.cadence_ms, 100.);
        assert_eq!(c.authority_interval_ms, Some(100.));
        assert_eq!(c.t0_ms, 700.);
        assert_eq!(step(Some(c), 750., 20.).cadence_ms, 0.);
        let q4 =
            compute_trajectory_glide_with_authority(None, -1. / 512., 0., 0., 50., 0., Some(0.))
                .unwrap();
        assert!(q4.is_active(75.));
        assert_eq!(q4.ox, -1. / 16.);
        let mut last = q4;
        for i in 1..60 {
            let t = i as f64 * 50.;
            let now = t + [0., 4., -3.][i % 3];
            let next = compute_trajectory_glide_with_authority(
                Some(last),
                -1. / 512.,
                0.,
                0.,
                50.,
                now,
                Some(t),
            )
            .unwrap();
            assert!(last.is_active(now));
            assert!((next.ox + 1. / 16. - last.sample(now)[0]).abs() < 1e-6);
            assert!((next.velocity_px_per_ms(now)[0] - 1. / 800.).abs() < 1e-7);
            last = next;
        }
    }

    #[test]
    fn authoritative_trajectory_does_not_blend_in_old_arrival_cadence() {
        let a = compute_trajectory_glide(None, -1., 0., 0., 50., 10.).unwrap();
        let b = compute_trajectory_glide(Some(a), -1., 0., 0., 50., 410.).unwrap();
        assert_eq!(b.cadence_ms, 400.);
        let c = compute_trajectory_glide_with_authority(Some(b), -1., 0., 0., 50., 480., Some(0.))
            .unwrap();
        let d =
            compute_trajectory_glide_with_authority(Some(c), -1., 0., 0., 50., 640., Some(100.))
                .unwrap();
        assert_eq!(d.cadence_ms, 100.);
        assert!(
            compute_trajectory_glide_with_authority(None, -0.1, 0., 0., 200., 0., Some(0.))
                .is_some()
        );
    }

    #[test]
    fn q4_stride_keeps_velocity_and_collinear_residue() {
        let mut prev: Option<StepGlide> = None;
        for i in 0..80 {
            let t = i as f64 * 50.;
            let now = t + [0., 5., -5., 3.][i % 4];
            let g = compute_step_glide_with_authority(
                prev,
                -1. / 512.,
                if i == 0 { -1. / 512. } else { 0. },
                1. / 16.,
                50.,
                now,
                Some(t),
            )
            .unwrap();
            if let Some(p) = prev {
                assert!(p.is_active(now));
                assert!((g.ox + 1. / 16. - p.sample(now)[0]).abs() < 1e-6);
                assert_eq!(g.oy, 0.);
                assert!((g.velocity_px_per_ms(now)[0] - 1. / 800.).abs() < 1e-7);
            }
            prev = Some(g);
        }
    }

    #[test]
    fn no_steps_negative_glide_size_snaps_immediately() {
        assert!(compute_step_glide(None, -1.0, 0.0, -1.0, 50.0, 1000.0).is_none());
        assert!(compute_step_glide(None, 0.0, 0.0, 8.0, 50.0, 1000.0).is_none());
    }

    #[test]
    fn single_step_interpolates_linearly_to_zero() {
        let g = compute_step_glide(None, -1.0, 0.0, 8.0, 50.0, 100.0).expect("glide");
        assert!((g.ox + 32.0).abs() < 1e-4);
        assert_eq!(g.oy, 0.0);
        assert!(g.is_active(100.0));
        assert_eq!(g.sample(100.0), [-32.0, 0.0]);
        let mid = g.sample(100.0 + g.duration_ms * 0.5);
        assert!((mid[0] + 16.0).abs() < 1e-3);
        assert_eq!(g.sample(100.0 + g.duration_ms), [0.0, 0.0]);
        assert!(!g.is_active(100.0 + g.duration_ms));
    }

    #[test]
    fn perpendicular_turn_drops_residual_offset_while_straight_run_blends() {
        let first = compute_step_glide(None, -1.0, 0.0, 8.0, 50.0, 100.0).unwrap();
        // Same axis continuation at half duration adds remaining -16px (clamped to -48px).
        let straight = compute_step_glide(
            Some(first),
            -1.0,
            0.0,
            8.0,
            50.0,
            100.0 + first.duration_ms * 0.5,
        )
        .unwrap();
        assert!((straight.ox + 48.0).abs() < 1e-3);

        // 90° turn drops previous X residual cleanly.
        let turned = compute_step_glide(
            Some(first),
            0.0,
            -1.0,
            8.0,
            50.0,
            100.0 + first.duration_ms * 0.5,
        )
        .unwrap();
        assert_eq!(turned.ox, 0.0);
        assert!((turned.oy + 32.0).abs() < 1e-4);
    }

    #[test]
    fn throw_glide_clamps_duration_and_long_teleport_snaps() {
        // Multi-tile throw with glide_size > 0 glides smoothly.
        let throw = compute_step_glide(None, -4.0, 0.0, 16.0, 50.0, 500.0).expect("throw");
        assert!((throw.ox + 128.0).abs() < 1e-3);
        assert!(throw.duration_ms >= 50.0 * 0.85 - 1e-6);
        assert!(throw.duration_ms <= 50.0 * 2.5 + 1e-6);

        // Multi-tile TCP burst with glide_size == 0 up to 4 tiles glides smoothly;
        // longer teleports (>4 when glide_size == 0, >8 when glide_size > 0) and NO_STEPS snap.
        let burst = compute_step_glide(None, -3.0, 0.0, 0.0, 50.0, 500.0).expect("tcp burst");
        assert!((burst.ox + 96.0).abs() < 1e-3);
        assert!(burst.duration_ms >= 50.0 * 0.85 - 1e-6);
        assert!(burst.duration_ms <= 50.0 * 4.0 + 1e-6);

        let burst4 = compute_step_glide(None, -4.0, 0.0, 0.0, 50.0, 500.0).expect("4-tile burst");
        assert!((burst4.ox + 128.0).abs() < 1e-3);

        assert!(compute_step_glide(None, -5.0, 0.0, 0.0, 50.0, 500.0).is_none());
        assert!(compute_step_glide(None, -3.0, 0.0, -1.0, 50.0, 500.0).is_none());
        assert!(compute_step_glide(None, -10.0, 0.0, 16.0, 50.0, 500.0).is_none());
    }

    #[test]
    fn trajectory_glide_glides_multi_tile_default_speed_and_snaps_no_steps() {
        assert!(compute_trajectory_glide(None, -1.0, 0.0, -1.0, 50.0, 100.0).is_none());
        assert!(compute_trajectory_glide(None, -10.0, 0.0, 0.0, 50.0, 100.0).is_none());

        // Multi-tile knockback / throw with glide_size == 0 glides smoothly instead of snapping!
        let g = compute_trajectory_glide(None, -3.0, -1.0, 0.0, 50.0, 100.0).expect("throw");
        assert!(g.curved);
        assert!((g.ox + 96.0).abs() < 1e-3);
        assert!((g.oy + 32.0).abs() < 1e-3);
        assert_eq!(g.sample(100.0), [g.ox, g.oy]);
        assert_eq!(g.sample(100.0 + g.duration_ms), [0.0, 0.0]);
        // Monotonic non-overshooting launch from rest: x stays in [-96, 0] for every sample.
        let mut prev_x = g.ox;
        for step in 1..=20 {
            let t = 100.0 + g.duration_ms * (step as f64 / 20.0);
            let [sx, sy] = g.sample(t);
            assert!(
                sx >= prev_x - 1e-4 && sx <= 1e-4,
                "overshoot x={sx} prev={prev_x}"
            );
            assert!(sy <= 1e-4, "overshoot y={sy}");
            prev_x = sx;
        }
    }

    #[test]
    fn trajectory_glide_preserves_diagonal_continuity_without_corner_snapping() {
        // Bresenham diagonal throw/pull: East then North mid-glide.
        let step1 = compute_trajectory_glide(None, -1.0, 0.0, 0.0, 50.0, 0.0).unwrap();
        let mid_t = step1.duration_ms * 0.45;
        let before_turn = step1.sample(mid_t);
        assert!(before_turn[0] < -5.0, "still moving east before turn");

        // Second step North arrives at mid_t: visual world position MUST be C0 continuous
        // (no X jump to 0!) and arc smoothly diagonally toward target.
        let step2 = compute_trajectory_glide(Some(step1), 0.0, -1.0, 0.0, 50.0, mid_t).unwrap();
        let at_turn = step2.sample(mid_t);
        assert!(
            (at_turn[0] - before_turn[0]).abs() < 1e-3,
            "corner snap detected: before={} after={}",
            before_turn[0],
            at_turn[0]
        );
        assert!((at_turn[1] + 32.0).abs() < 1e-3);
        // Curve remains curved and lands cleanly at (0, 0).
        let quarter = step2.sample(mid_t + step2.duration_ms * 0.25);
        assert!(quarter[0] > at_turn[0] && quarter[0] < 1.0);
        assert!(quarter[1] > at_turn[1] && quarter[1] < 0.0);
        assert_eq!(step2.sample(mid_t + step2.duration_ms), [0.0, 0.0]);
    }

    #[test]
    fn trajectory_glide_damps_sharp_reversal_with_zero_backwards_overshoot() {
        let east = compute_trajectory_glide(None, -1.0, 0.0, 0.0, 50.0, 0.0).unwrap();
        let mid_t = east.duration_ms * 0.3;
        // Sudden 180° bounce back West (dx = +1.0 => target is West, ox > 0).
        let bounce = compute_trajectory_glide(Some(east), 1.0, 0.0, 0.0, 50.0, mid_t).unwrap();
        let start_x = bounce.ox;
        assert!(start_x > 0.0);
        for step in 1..=20 {
            let t = mid_t + bounce.duration_ms * (step as f64 / 20.0);
            let [sx, _] = bounce.sample(t);
            assert!(
                sx <= start_x + 1e-3 && sx >= -1e-3,
                "reversal looped backwards or overshot: sx={sx} start={start_x}"
            );
        }
    }

    #[test]
    fn non_finite_and_invalid_inputs_snap_without_poisoning_glides() {
        assert!(compute_step_glide(None, f32::NAN, 0.0, 8.0, 50.0, 100.0).is_none());
        assert!(compute_step_glide(None, -1.0, f32::INFINITY, 8.0, 50.0, 100.0).is_none());
        assert!(compute_step_glide(None, -1.0, 0.0, 8.0, 0.0, 100.0).is_none());
        assert!(compute_trajectory_glide(None, f32::NAN, 0.0, 0.0, 50.0, 100.0).is_none());
        assert!(compute_trajectory_glide(None, -1.0, 0.0, f32::NAN, 50.0, 100.0).is_none());
        assert!(compute_trajectory_glide(None, -1.0, 0.0, 0.0, -5.0, 100.0).is_none());
    }

    #[test]
    fn step_glide_zero_offset_reversal_returns_none_with_no_phantom_active_glide() {
        let east = compute_step_glide(None, -1.0, 0.0, 32.0, 50.0, 100.0).unwrap();
        // Immediate same-timestamp reversal cancels ox = +32 + (-32) = 0 -> must snap to None.
        assert!(compute_step_glide(Some(east), 1.0, 0.0, 32.0, 50.0, 100.0).is_none());
    }

    #[test]
    fn trajectory_glide_snaps_rapid_subtile_pixel_oscillation_and_ignores_stale_cadence() {
        // Sub-tile shake (+2px then -2px within active glide window) must snap instead of flickering.
        let shake1 = compute_trajectory_glide(None, -2.0 / 32.0, 0.0, 0.0, 50.0, 100.0)
            .expect("initial one-shot nudge glides");
        assert!(shake1.is_active(140.0));
        assert!(
            compute_trajectory_glide(Some(shake1), 4.0 / 32.0, 0.0, 0.0, 50.0, 140.0).is_none(),
            "opposing sub-tile oscillation must snap cleanly instead of compounding Hermite lag"
        );

        // Stale cadence (>550ms old) must not pollute a fresh step's duration.
        let fast_prev = StepGlide {
            ox: -32.0,
            oy: 0.0,
            duration_ms: 60.0,
            t0_ms: 0.0,
            dx: -1.0,
            dy: 0.0,
            mx: 40.0,
            my: 0.0,
            curved: true,
            cadence_ms: 52.0,
            pixel_only: false,
            authority_time_ms: None,
            authority_interval_ms: None,
            avg_step_px: None,
            phase_max_ms: None,
            before: None,
        };
        let fresh = compute_trajectory_glide(Some(fast_prev), -1.0, 0.0, 0.0, 50.0, 5000.0)
            .expect("fresh move");
        assert_eq!(fresh.cadence_ms, 0.0);
        let cold = compute_step_glide(None, -1.0, 0.0, 0.0, 50.0, 5000.0);
        let _ = cold;
        let cold_t = compute_trajectory_glide(None, -1.0, 0.0, 0.0, 50.0, 5000.0).unwrap();
        assert!((fresh.duration_ms - cold_t.duration_ms).abs() < 1e-6);
    }

    #[test]
    fn fast_ghost_flight_maintains_constant_velocity_and_absorbs_wan_jitter() {
        // Ghost moving East at 1 tile / 50ms (`glide_size = 32`, `tick_ms = 50`).
        let g1 = compute_step_glide(None, -1.0, 0.0, 32.0, 50.0, 0.0).unwrap();
        assert!(
            g1.duration_ms >= 65.0,
            "initial ghost step needs jitter reserve above 50ms, got {}",
            g1.duration_ms
        );
        // Late packet arriving at 62ms (12ms WAN jitter) must still be gliding smoothly (no dead freeze!).
        assert!(g1.is_active(62.0));
        // Early follow-up packet arriving 35ms after g1: remaining offset chains cleanly AND
        // velocity stays locked to nominal 32px / 50ms = 0.64 px/ms (no speed-up burst!).
        let g2 = compute_step_glide(Some(g1), -1.0, 0.0, 32.0, 50.0, 35.0).unwrap();
        let vel = (g2.ox.abs() as f64) / g2.duration_ms;
        assert!(
            (vel - 0.64).abs() < 0.05,
            "ghost velocity must stay constant near 0.64 px/ms, got {vel:.3} (ox={}, ms={})",
            g2.ox,
            g2.duration_ms
        );
        // Heading adjustment NE -> E keeps East momentum without corner-cutting Y.
        let ne = compute_step_glide(None, -1.0, -1.0, 32.0, 50.0, 100.0).unwrap();
        let turn_e = compute_step_glide(Some(ne), -1.0, 0.0, 32.0, 50.0, 130.0).unwrap();
        assert!(turn_e.ox < -32.0, "must preserve East residual momentum");
        assert!(turn_e.oy.abs() < 1e-4, "must drop orthogonal North remnant");
    }

    #[test]
    fn authority_time_tracks_true_server_cadence_across_jittery_arrival_timestamps() {
        // Server steps 1 tile every 200 ms (`wt * 100 = 1000, 1200, 1400, 1600`), while
        // `glide_size = 0` defaults to 400 ms/tile and WAN arrival times jitter wildly
        // (dt = 260 ms late, then 140 ms early, then 220 ms late).
        let g1 =
            compute_step_glide_with_authority(None, -1.0, 0.0, 0.0, 50.0, 1000.0, Some(1000.0))
                .expect("step 1");
        assert_eq!(g1.authority_time_ms, Some(1000.0));
        assert_eq!(g1.authority_interval_ms, None);

        let g2 =
            compute_step_glide_with_authority(Some(g1), -1.0, 0.0, 0.0, 50.0, 1260.0, Some(1200.0))
                .expect("step 2");
        assert_eq!(g2.authority_time_ms, Some(1200.0));
        assert_eq!(g2.authority_interval_ms, Some(200.0));

        // Step 3 repeats the 200 ms authoritative interval -> locks onto true 200 ms cadence
        // (32 px / 200 ms = 0.16 px/ms) instead of default 400 ms/tile despite 140 ms arrival gap.
        let g3 =
            compute_step_glide_with_authority(Some(g2), -1.0, 0.0, 0.0, 50.0, 1400.0, Some(1400.0))
                .expect("step 3");
        assert_eq!(g3.authority_interval_ms, Some(200.0));
        assert!(
            g3.duration_ms <= 220.0,
            "confirmed 200ms authority cadence must not stay sluggish at 400ms, got {}",
            g3.duration_ms
        );

        let g4 =
            compute_step_glide_with_authority(Some(g3), -1.0, 0.0, 0.0, 50.0, 1620.0, Some(1600.0))
                .expect("step 4");
        assert_eq!(g4.authority_interval_ms, Some(200.0));
        assert!(
            g4.duration_ms >= 195.0 && g4.duration_ms <= 220.0,
            "steady authority-paced glide should stay near 200ms + reserve, got {}",
            g4.duration_ms
        );
    }

    #[test]
    fn steady_runs_carry_residual_distance_at_constant_speed_under_dispatch_jitter() {
        for (strides, duration, size) in [
            ([32.0; 4], 150.0, 32.0 / 3.0),
            ([8.0, 9.0, 9.0, 9.0], 50.0, 8.75),
        ] {
            let mut previous: Option<StepGlide> = None;
            for i in 0..120 {
                let authority = i as f64 * duration;
                let now = authority + [0.0, 5.0, -4.0, 2.0, -5.0][i % 5];
                let stride = strides[i % 4];
                let g = compute_step_glide_with_authority(
                    previous,
                    -stride / 32.0,
                    0.0,
                    size,
                    50.0,
                    now,
                    Some(authority + 5000.0),
                )
                .unwrap();
                if let Some(prev) = previous {
                    assert!(prev.is_active(now), "stalled at {i}: {prev:?}");
                    assert!((g.ox + stride - prev.sample(now)[0]).abs() < 1e-4);
                    let velocity = g.velocity_px_per_ms(now)[0];
                    assert!((velocity / (size / 50.0) - 1.0).abs() < 0.02, "{i}: {g:?}");
                }
                assert!(g.duration_ms <= duration + 50.0);
                assert_eq!(g.sample(now + g.duration_ms + 1.0), [0.0; 2]);
                previous = Some(g);
            }
        }
    }

    #[test]
    fn repeated_full_tiles_correct_small_metadata_speed_error() {
        let mut prev = None;
        for i in 0..40 {
            let t = i as f64 * 150.0;
            let g =
                compute_step_glide_with_authority(prev, -1.0, 0.0, 32.0 / 2.8, 50.0, t, Some(t))
                    .unwrap();
            if i >= 3 {
                assert!(g.is_active(t + 149.99));
                assert!((g.velocity_px_per_ms(t)[0] - 32.0 / 150.0).abs() < 1e-5);
            }
            prev = Some(g);
        }
    }

    #[test]
    fn phase_history_resets_after_a_pause_or_clock_discontinuity() {
        let step = |prev, t, server| {
            compute_step_glide_with_authority(prev, -1.0, 0.0, 8.0, 50.0, t, Some(server)).unwrap()
        };
        let a = step(None, 100.0, 0.0);
        let b = step(Some(a), 290.0, 200.0);
        assert!(b.phase_max_ms.unwrap() > 90.0);
        let paused = step(Some(b), 3000.0, 4000.0);
        assert_eq!(paused.authority_interval_ms, None);
        assert_eq!(paused.phase_max_ms, Some(-1000.0));
        let reset = step(Some(paused), 3200.0, 50.0);
        assert_eq!(reset.phase_max_ms, Some(3150.0));
        assert_eq!(reset.authority_interval_ms, None);
    }

    #[test]
    fn sub_tile_pixel_movement_stays_active_across_25ms_wan_jitter() {
        // Continuous 20 Hz sub-tile pixel movement (`dx = -0.25` = 8 px/tick, `glide_size = 8`,
        // `tick_ms = 50`). Previously had only ~8.3 ms cushion (58.3 ms duration) and froze on
        // every 25 ms WAN jitter spike.
        let g1 = compute_step_glide_with_authority(None, -0.25, 0.0, 8.0, 50.0, 0.0, Some(0.0))
            .expect("sub-tile step 1");
        assert!(
            g1.duration_ms >= 75.0 && g1.duration_ms <= 90.0,
            "sub-tile step needs >=25ms jitter reserve without bloating latency, got {}",
            g1.duration_ms
        );
        // Packet delayed by 25 ms WAN jitter (arriving at 75 ms instead of 50 ms): MUST still glide!
        assert!(
            g1.is_active(75.0),
            "sub-tile glide stalled before 25ms WAN jitter window (dur={})",
            g1.duration_ms
        );

        // Follow-up late packet at t=75 ms, then another at t=150 ms (back-to-back 25 ms jitter):
        let g2 =
            compute_step_glide_with_authority(Some(g1), -0.25, 0.0, 8.0, 50.0, 75.0, Some(50.0))
                .expect("sub-tile step 2");
        assert!(
            g2.is_active(75.0 + 75.0),
            "continuing sub-tile step must remain active across 25ms WAN jitter (dur={})",
            g2.duration_ms
        );

        let g3 =
            compute_step_glide_with_authority(Some(g2), -0.25, 0.0, 8.0, 50.0, 150.0, Some(100.0))
                .expect("sub-tile step 3");
        assert_eq!(g3.authority_interval_ms, Some(50.0));
        assert!(
            g3.is_active(150.0 + 75.0),
            "confirmed 20 Hz sub-tile cadence must remain active across 25ms jitter (dur={})",
            g3.duration_ms
        );

        // Early packet burst (arriving 15 ms after g3) clamps duration so lag never bloats.
        let g4 =
            compute_step_glide_with_authority(Some(g3), -0.25, 0.0, 8.0, 50.0, 165.0, Some(150.0))
                .expect("sub-tile catch-up burst");
        assert!(
            g4.duration_ms <= 50.0 + 50.0 * 0.75 + 1e-6,
            "burst catch-up duration must stay bounded, got {}",
            g4.duration_ms
        );
    }

    #[test]
    fn step_glide_before_leg_samples_previous_segment_continuously_and_serde_stays_compatible() {
        let mut g = compute_step_glide_with_authority(
            None,
            -1.0,
            0.0,
            32.0 / 3.0,
            50.0,
            10.0,
            Some(1000.0),
        )
        .expect("step 0");
        assert!(g.before.is_none());

        for i in 1..20 {
            let t = 10.0 + i as f64 * 150.0;
            let next = compute_step_glide_with_authority(
                Some(g),
                -1.0,
                0.0,
                32.0 / 3.0,
                50.0,
                t,
                Some(1000.0 + i as f64 * 150.0),
            )
            .expect("step i");
            assert!(next.before.is_some(), "step {i} must preserve previous leg");
            for age in [0.0, 0.5, 4.0, 9.0, 16.0] {
                let sample_next = next.sample(t - age)[0];
                let sample_prev = g.sample(t - age)[0];
                assert!(
                    (sample_next + 32.0 - sample_prev).abs() < 1e-3,
                    "step {i} age={age}: before leg mismatch ({sample_next} vs {sample_prev})"
                );
            }
            assert!(
                next.velocity_px_per_ms(t - 4.0)[0] > 0.0,
                "velocity before t0_ms must follow previous leg"
            );
            g = next;
        }

        // Round-trip serialization with `before: Some(...)`.
        let json_with_before = serde_json::to_string(&g).unwrap();
        assert!(json_with_before.contains("\"before\""));
        let decoded: StepGlide = serde_json::from_str(&json_with_before).unwrap();
        assert_eq!(decoded, g);

        // Long pause clears `before`, and `None` is omitted from serialized JSON.
        let paused = compute_step_glide_with_authority(
            Some(g),
            -1.0,
            0.0,
            32.0 / 3.0,
            50.0,
            10_000.0,
            Some(20_000.0),
        )
        .expect("paused step");
        assert!(paused.before.is_none());
        let json_no_before = serde_json::to_string(&paused).unwrap();
        assert!(!json_no_before.contains("\"before\""));
        let decoded_no_before: StepGlide = serde_json::from_str(&json_no_before).unwrap();
        assert_eq!(decoded_no_before, paused);
    }

    #[test]
    fn trajectory_glide_holds_constant_linear_velocity_for_pixel_mobs_and_walking_npcs() {
        // 1. Continuous pixel-stepped mob alternating Bresenham 10, 11, 10, 11 px/tick.
        let strides = [10.0f32, 11.0, 10.0, 11.0, 10.0, 11.0, 10.0, 11.0, 10.0, 11.0];
        let mut prev: Option<StepGlide> = None;
        for (i, &px) in strides.iter().enumerate() {
            let t = i as f64 * 50.0;
            let now = t + [0.0, 3.0, -2.0, 4.0][i % 4];
            let g = compute_trajectory_glide_for_motion(
                prev,
                -px / 32.0,
                0.0,
                10.5,
                50.0,
                now,
                Some(t),
                false,
            )
            .expect("pixel mob step");
            assert!(!g.curved, "pixel-stepped mob step {i} must stay linear");
            if i >= 3 {
                let v_start = g.velocity_px_per_ms(now)[0];
                let v_end = g.velocity_px_per_ms(now + g.duration_ms - 1.0)[0];
                assert!(
                    (v_start - v_end).abs() < 1e-6,
                    "step {i} must not brake at end of tick: start={v_start} end={v_end}"
                );
                assert!(
                    (v_start - 10.5 / 50.0).abs() < 0.015,
                    "step {i} velocity drifted from 0.21 px/ms: got {v_start}"
                );
            }
            prev = Some(g);
        }

        // 2. 1-tile walking NPC (`dist_tiles == 1.0`, `glide_size = 8.0` -> 200ms/tile).
        let mut npc_prev: Option<StepGlide> = None;
        for i in 0..8 {
            let t = i as f64 * 200.0;
            let g = compute_trajectory_glide_for_motion(
                npc_prev,
                -1.0,
                0.0,
                8.0,
                50.0,
                t,
                Some(t),
                false,
            )
            .expect("npc step");
            assert!(!g.curved, "1-tile walking NPC step {i} must stay linear");
            let v_start = g.velocity_px_per_ms(t)[0];
            let v_late = g.velocity_px_per_ms(t + g.duration_ms * 0.9)[0];
            assert!(
                (v_start - v_late).abs() < 1e-6,
                "walking NPC step {i} must not brake before next step: start={v_start} late={v_late}"
            );
            npc_prev = Some(g);
        }

        // 3. Mid-glide 90° turn keeps Cubic Hermite corner smoothing.
        let last_t = 7.0 * 200.0;
        let turn = compute_trajectory_glide_for_motion(
            npc_prev,
            0.0,
            -1.0,
            8.0,
            50.0,
            last_t + 100.0,
            Some(last_t + 200.0),
            false,
        )
        .expect("corner turn");
        assert!(turn.curved, "90-degree turn must stay Cubic Hermite curved");

        // 4. Within-tile pixel-only nudge keeps Cubic Hermite and `pixel_only == true`.
        let nudge = compute_trajectory_glide_for_motion(
            None,
            -8.0 / 32.0,
            0.0,
            8.0,
            50.0,
            100.0,
            Some(100.0),
            true,
        )
        .expect("pixel nudge");
        assert!(nudge.curved && nudge.pixel_only);
    }

    #[test]
    fn sub_tile_corner_funnel_preserves_small_orthogonal_residual_while_full_tile_turn_drops_it() {
        // 1. Corner-funneling: Tick 1 diagonal sub-tile step `(10, -6)` px (`dx = 10/32, dy = -6/32`),
        //    followed at 50% progress by cardinal `(10, 0)` px. The in-flight `-3px` Y residual must
        //    drain smoothly instead of snapping to 0 on a single frame.
        let tick1 =
            compute_step_glide_with_authority(None, 10.0 / 32.0, -6.0 / 32.0, 10.0, 50.0, 0.0, Some(0.0))
                .expect("funnel diagonal step");
        let mid_t = tick1.duration_ms * 0.5;
        let rem = tick1.sample(mid_t);
        assert!((rem[0] - 5.0).abs() < 1e-3 && (rem[1] + 3.0).abs() < 1e-3, "rem={rem:?}");

        let tick2 = compute_step_glide_with_authority(
            Some(tick1),
            10.0 / 32.0,
            0.0,
            10.0,
            50.0,
            mid_t,
            Some(50.0),
        )
        .expect("cardinal clear-corner step");
        assert!(
            (tick2.oy - rem[1]).abs() < 1e-3 && (tick2.oy + 3.0).abs() < 1e-3,
            "must preserve in-flight -3px Y residual instead of snapping to 0, got oy={}",
            tick2.oy
        );
        assert!((tick2.ox - (10.0 + rem[0])).abs() < 1e-3);
        assert_eq!(tick2.sample(mid_t + tick2.duration_ms), [0.0, 0.0]);

        // 2. Large (>12px) orthogonal residual from a full-tile move is still dropped on a sub-tile turn.
        let big = compute_step_glide_with_authority(None, 1.0, 0.0, 8.0, 50.0, 0.0, Some(0.0)).unwrap();
        let big_t = big.duration_ms * 0.4; // rem_x = 19.2px > 12px
        assert!(big.sample(big_t)[0].abs() > 12.0);
        let small_y =
            compute_step_glide_with_authority(Some(big), 0.0, 10.0 / 32.0, 10.0, 50.0, big_t, Some(50.0))
                .unwrap();
        assert!(
            small_y.ox.abs() < 1e-4,
            "large >12px orthogonal residual should drop, got ox={}",
            small_y.ox
        );

        // 3. Full-tile 90-degree turn `(32, 0)` -> `(0, 32)` cleanly zeroes orthogonal X residual.
        let full_x = compute_step_glide_with_authority(None, 1.0, 0.0, 32.0, 50.0, 0.0, Some(0.0)).unwrap();
        let turn_t = full_x.duration_ms * 0.75; // rem_x = 8px <= 12px, but next step is full tile
        assert!(full_x.sample(turn_t)[0].abs() <= 12.0);
        let full_y =
            compute_step_glide_with_authority(Some(full_x), 0.0, 1.0, 32.0, 50.0, turn_t, Some(50.0))
                .unwrap();
        assert!(
            full_y.ox.abs() < 1e-4,
            "full-tile 90-degree turn must zero orthogonal X residual, got ox={}",
            full_y.ox
        );
        assert!((full_y.oy - 32.0).abs() < 1e-3);
    }
}
