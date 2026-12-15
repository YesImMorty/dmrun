//! Local movement prediction independent of protocol types, clocks and rendering.

pub use crate::TILE_SIZE_PX;
use crate::{compute_step_glide, grid::BitGrid, StepGlide};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const SNAP_TELEPORT_TILES: f32 = 3.0;
pub const MAX_PENDING_INPUTS: usize = 64;

/// BYOND N/S/E/W bits. Opposing directions cancel.
pub fn dir_to_delta(dir: u8) -> (i32, i32) {
    let bit = |mask| i32::from(dir & mask != 0);
    (bit(4) - bit(8), bit(1) - bit(2))
}

pub fn delta_to_dir(dx: i32, dy: i32) -> u8 {
    u8::from(dy > 0) | (u8::from(dy < 0) << 1) | (u8::from(dx > 0) << 2) | (u8::from(dx < 0) << 3)
}

#[derive(Debug, Clone, Default)]
pub struct TileWalkability {
    blocked: BitGrid,
}

impl TileWalkability {
    pub fn new(cx: i32, cy: i32, rx: i32, ry: i32) -> Self {
        Self::from_masks(cx, cy, rx, ry, None, None, [])
    }

    /// Dense atom positions exclude the player's mob, eye and attached images.
    /// Use the general opacity mask only on legacy views without a valid turf mask.
    pub fn from_masks(
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        sight_turf_opaque: Option<&str>,
        sight_opaque: Option<&str>,
        dense_atoms: impl IntoIterator<Item = (i32, i32)>,
    ) -> Self {
        let mut blocked = BitGrid::new(cx, cy, rx, ry, sight_turf_opaque, sight_opaque);
        for (x, y) in dense_atoms {
            blocked.set(x, y, true);
        }
        Self { blocked }
    }

    pub fn set_blocked(&mut self, x: i32, y: i32, blocked: bool) {
        self.blocked.set(x, y, blocked);
    }

    /// Match Native's optimistic handling of tiles outside the visible window.
    pub fn is_blocked(&self, x: i32, y: i32) -> bool {
        self.blocked.get(x, y).unwrap_or(false)
    }

    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        !self.is_blocked(x, y)
    }

    pub fn blocked_tile_count(&self) -> usize {
        self.blocked.count()
    }

    fn destination(&self, x: i32, y: i32, dx: i32, dy: i32) -> Option<(i32, i32)> {
        if (dx, dy) == (0, 0) || !(-1..=1).contains(&dx) || !(-1..=1).contains(&dy) {
            return None;
        }
        let (nx, ny) = (x.checked_add(dx)?, y.checked_add(dy)?);
        if self.is_blocked(nx, ny)
            || (dx != 0 && dy != 0 && self.is_blocked(nx, y) && self.is_blocked(x, ny))
        {
            return None;
        }
        Some((nx, ny))
    }

    pub fn can_step(&self, x: i32, y: i32, dx: i32, dy: i32) -> bool {
        self.destination(x, y, dx, dy).is_some()
    }
}

/// World pixel coordinates use the same origin as `visual_world_px`:
/// tile (x, y) with step (sx, sy) starts at (x * tile_size + sx, y * tile_size + sy).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PixelMoveConfig {
    pub step_size: f32,
    pub bound_x: f32,
    pub bound_y: f32,
    pub bound_width: f32,
    pub bound_height: f32,
    pub tile_size: f32,
}

impl Default for PixelMoveConfig {
    fn default() -> Self {
        Self {
            step_size: 4.,
            bound_x: 0.,
            bound_y: 0.,
            bound_width: TILE_SIZE_PX,
            bound_height: TILE_SIZE_PX,
            tile_size: TILE_SIZE_PX,
        }
    }
}

impl PixelMoveConfig {
    pub fn is_valid(self) -> bool {
        [
            self.tile_size,
            self.step_size,
            self.bound_width,
            self.bound_height,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v > 0.)
            && self.step_size <= self.tile_size
            && self.bound_x.is_finite()
            && self.bound_y.is_finite()
    }

    fn tile(self, [x, y]: [f32; 2]) -> Tile {
        (
            (x / self.tile_size).floor() as i32,
            (y / self.tile_size).floor() as i32,
        )
    }

    fn clear(self, grid: &TileWalkability, x: f32, y: f32) -> bool {
        // Half-open bounds: touching a wall exactly is legal. Compute the
        // inclusive tile range without subtracting a whole pixel (Q4 steps).
        let range = |p: f32, offset: f32, size: f32| {
            let lo = f64::from(p) + f64::from(offset);
            let scale = f64::from(self.tile_size);
            let first = (lo / scale).floor();
            let last = ((lo + f64::from(size)) / scale).ceil() - 1.;
            (first >= f64::from(i32::MIN) && last <= f64::from(i32::MAX) && first <= last)
                .then_some((first as i32, last as i32))
        };
        let Some((left, right)) = range(x, self.bound_x, self.bound_width) else {
            return false;
        };
        let Some((bottom, top)) = range(y, self.bound_y, self.bound_height) else {
            return false;
        };
        // Bound work for malformed inputs, including an overflowing area.
        let w = i64::from(right) - i64::from(left) + 1;
        let h = i64::from(top) - i64::from(bottom) + 1;
        w.saturating_mul(h) <= 1 << 20
            && (bottom..=top).all(|ty| (left..=right).all(|tx| grid.is_walkable(tx, ty)))
    }

    fn destination(self, grid: &TileWalkability, [x, y]: [f32; 2], dir: u8) -> Option<[f32; 2]> {
        let (dx, dy) = dir_to_delta(dir);
        let nx = x + dx as f32 * self.step_size;
        let ny = y + dy as f32 * self.step_size;
        if (nx == x && ny == y) || !self.clear(grid, nx, ny) {
            return None;
        }
        // Test both swept side cells even for a footprint smaller than the stride.
        if dx != 0 && dy != 0 && (!self.clear(grid, nx, y) || !self.clear(grid, x, ny)) {
            return None;
        }
        Some([nx, ny])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PendingPixelMoveInput {
    pub seq: u32,
    pub dir: u8,
    pub sent_at_ms: f64,
    pub predicted_px: [f32; 2],
}

#[derive(Debug, Clone)]
struct PixelTrack {
    config: PixelMoveConfig,
    auth: [f32; 2],
    predicted: [f32; 2],
    pending: VecDeque<PendingPixelMoveInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PendingMoveInput {
    pub seq: u32,
    pub dir: u8,
    pub sent_at_ms: f64,
    pub predicted_x: i32,
    pub predicted_y: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct PredictionStats {
    pub pending_inputs: usize,
    pub reconcile_error_px: f32,
    pub mispredictions_total: u64,
    pub predictions_total: u64,
    pub snaps_total: u64,
    pub enabled: bool,
}

type Tile = (i32, i32);

fn difference(a: Tile, b: Tile) -> [f32; 2] {
    [
        (i64::from(a.0) - i64::from(b.0)) as f32,
        (i64::from(a.1) - i64::from(b.1)) as f32,
    ]
}

/// Both movement modes use the same serial arithmetic, timeout fallback
/// and ordered replay. Return the expected acknowledged position and new tip.
fn replay<P: Copy + PartialEq, M>(
    pending: &mut VecDeque<M>,
    previous: P,
    auth: P,
    ack_seq: Option<u32>,
    expire_before: f64,
    inspect: impl Fn(&M) -> (u32, f64, P),
    step: impl Fn(&mut M, P) -> Option<P>,
) -> (P, P) {
    let mut expected = previous;
    if let Some(ack) = ack_seq {
        while let Some((seq, _, position)) = pending.front().map(&inspect) {
            if ack == 0 || ack.wrapping_sub(seq) >= 1 << 31 {
                break;
            }
            expected = position;
            pending.pop_front();
        }
    } else if let Some(i) = pending.iter().position(|p| inspect(p).2 == auth) {
        pending.drain(..=i);
        expected = auth;
    } else if auth != previous {
        pending.clear();
    } else {
        pending.retain(|p| inspect(p).1 >= expire_before);
    }
    let mut pos = auth;
    pending.retain_mut(|p| {
        let Some(next) = step(p, pos) else {
            return false;
        };
        pos = next;
        true
    });
    (expected, pos)
}

#[derive(Debug, Clone)]
pub struct PredictionEngine {
    pub enabled: bool,
    pub reconcile_decay_rate: f32,
    next_seq: u32,
    last_ack: Option<u32>,
    pending: VecDeque<PendingMoveInput>,
    initialized: bool,
    auth: Tile,
    z: Option<i32>,
    predicted: Tile,
    pixel: Option<PixelTrack>,
    offset: [f32; 2],
    error_velocity: [f32; 2],
    glide: Option<StepGlide>,
    ack_timeout_ms: f64,
    walkability: TileWalkability,
    totals: PredictionStats,
}

impl Default for PredictionEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PredictionEngine {
    pub fn new() -> Self {
        Self {
            enabled: true,
            reconcile_decay_rate: 16.0,
            next_seq: 1,
            last_ack: None,
            pending: VecDeque::with_capacity(MAX_PENDING_INPUTS),
            initialized: false,
            auth: (0, 0),
            z: None,
            predicted: (0, 0),
            pixel: None,
            offset: [0.0; 2],
            error_velocity: [0.; 2],
            glide: None,
            ack_timeout_ms: 350.0,
            walkability: TileWalkability::default(),
            totals: PredictionStats::default(),
        }
    }

    /// Preserve tuning and sequence numbers across reconnects.
    pub fn reset(&mut self) {
        self.initialized = false;
        self.pixel = None;
        self.last_ack = None;
        self.z = None;
        self.auth = (0, 0);
        self.snap_to_authority();
        self.walkability = TileWalkability::default();
        self.totals = PredictionStats::default();
    }

    fn snap_to_authority(&mut self) {
        self.predicted = self.auth;
        self.pending.clear();
        if let Some(p) = &mut self.pixel {
            p.pending.clear();
            p.predicted = p.auth;
        }
        self.error_velocity = [0.; 2];
        self.offset = [0.0; 2];
        self.glide = None;
    }

    pub fn set_rtt_ms(&mut self, rtt_ms: f32) {
        if rtt_ms.is_finite() {
            self.ack_timeout_ms = (f64::from(rtt_ms) * 2.0 + 180.0).clamp(220.0, 1500.0);
        }
    }

    pub fn ack_timeout_ms(&self) -> f64 {
        self.ack_timeout_ms
    }
    pub fn walkability(&self) -> &TileWalkability {
        &self.walkability
    }
    pub fn walkability_mut(&mut self) -> &mut TileWalkability {
        &mut self.walkability
    }
    pub fn pending_inputs(&self) -> &VecDeque<PendingMoveInput> {
        &self.pending
    }
    pub fn predicted_tile(&self) -> Tile {
        self.predicted
    }
    pub fn authoritative_tile(&self) -> Tile {
        self.auth
    }
    pub fn reconcile_offset_px(&self) -> [f32; 2] {
        self.offset
    }
    /// Optional renderer interpolation, kept separate from reconciliation to avoid double gliding.
    pub fn step_glide(&self) -> Option<StepGlide> {
        self.glide
    }

    pub fn visual_delta_from_auth_px(&self) -> [f32; 2] {
        if !self.enabled || !self.initialized {
            return [0.0; 2];
        }
        if let Some(p) = &self.pixel {
            return std::array::from_fn(|i| p.predicted[i] - p.auth[i] + self.offset[i]);
        }
        let diff = difference(self.predicted, self.auth);
        std::array::from_fn(|i| diff[i] * TILE_SIZE_PX + self.offset[i])
    }

    pub fn visual_world_px(&self) -> [f32; 2] {
        let px = self.predicted_px();
        std::array::from_fn(|i| px[i] + self.offset[i])
    }

    pub fn predicted_px(&self) -> [f32; 2] {
        self.pixel.as_ref().map_or_else(
            || {
                [
                    self.predicted.0 as f32 * TILE_SIZE_PX,
                    self.predicted.1 as f32 * TILE_SIZE_PX,
                ]
            },
            |p| p.predicted,
        )
    }

    pub fn authoritative_px(&self) -> [f32; 2] {
        self.pixel.as_ref().map_or_else(
            || {
                [
                    self.auth.0 as f32 * TILE_SIZE_PX,
                    self.auth.1 as f32 * TILE_SIZE_PX,
                ]
            },
            |p| p.auth,
        )
    }

    pub fn pixel_config(&self) -> Option<PixelMoveConfig> {
        self.pixel.as_ref().map(|p| p.config)
    }

    pub fn pending_pixel_inputs(&self) -> Option<&VecDeque<PendingPixelMoveInput>> {
        self.pixel.as_ref().map(|p| &p.pending)
    }

    /// Start pixel mode with `reconcile_pixel` before submitting directions.
    pub fn predict_pixel_move(
        &mut self,
        dir: u8,
        sent_at_ms: f64,
    ) -> Option<PendingPixelMoveInput> {
        if !self.enabled || !sent_at_ms.is_finite() {
            return None;
        }
        let p = self.pixel.as_mut()?;
        let predicted_px = p.config.destination(&self.walkability, p.predicted, dir)?;
        let input = PendingPixelMoveInput {
            seq: self.next_seq,
            dir,
            sent_at_ms,
            predicted_px,
        };
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        p.predicted = predicted_px;
        self.predicted = p.config.tile(predicted_px);
        self.totals.predictions_total += 1;
        if p.pending.len() == MAX_PENDING_INPUTS {
            p.pending.pop_front();
        }
        p.pending.push_back(input);
        Some(input)
    }

    pub fn predict_move(&mut self, dir: u8, sent_at_ms: f64) -> Option<PendingMoveInput> {
        self.predict_move_with_glide(dir, sent_at_ms, 0.0, 50.0)
    }

    pub fn predict_move_with_glide(
        &mut self,
        dir: u8,
        sent_at_ms: f64,
        glide_size: f32,
        tick_ms: f64,
    ) -> Option<PendingMoveInput> {
        if !self.enabled || !self.initialized || self.pixel.is_some() || !sent_at_ms.is_finite() {
            return None;
        }
        let (dx, dy) = dir_to_delta(dir);
        let (x, y) = self
            .walkability
            .destination(self.predicted.0, self.predicted.1, dx, dy)?;
        let input = PendingMoveInput {
            seq: self.next_seq,
            dir,
            sent_at_ms,
            predicted_x: x,
            predicted_y: y,
        };
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        self.predicted = (x, y);
        self.glide = compute_step_glide(
            self.glide, -dx as f32, -dy as f32, glide_size, tick_ms, sent_at_ms,
        );
        self.totals.predictions_total += 1;
        if self.pending.len() == MAX_PENDING_INPUTS {
            self.pending.pop_front();
        }
        self.pending.push_back(input);
        Some(input)
    }

    /// Check before replacing a grid from a potentially out-of-order frame.
    pub fn is_stale_ack(&self, seq: Option<u32>) -> bool {
        matches!((seq, self.last_ack), (Some(ack), Some(last)) if ack.wrapping_sub(last) >= 1 << 31)
    }

    /// Reconcile eye coordinates after updating walkability. Without an echoed sequence,
    /// match the observed trajectory or expire rejected steps after the RTT allowance.
    pub fn reconcile(&mut self, x: i32, y: i32, z: Option<i32>, ack_seq: Option<u32>, now_ms: f64) {
        if self.is_stale_ack(ack_seq) {
            return;
        }
        let previous = self.auth;
        self.auth = (x, y);
        let switched = self.pixel.take().is_some();
        if self.begin_reconcile(z, ack_seq, switched) {
            return;
        }
        let (expected, pos) = replay(
            &mut self.pending,
            previous,
            self.auth,
            ack_seq,
            now_ms - self.ack_timeout_ms,
            |p| (p.seq, p.sent_at_ms, (p.predicted_x, p.predicted_y)),
            |p, (x, y)| {
                let (dx, dy) = dir_to_delta(p.dir);
                let next = self.walkability.destination(x, y, dx, dy)?;
                (p.predicted_x, p.predicted_y) = next;
                Some(next)
            },
        );
        let error = difference(self.predicted, pos);
        self.predicted = pos;
        self.correct(difference(self.auth, expected), error, TILE_SIZE_PX);
    }

    /// Authoritative absolute pixel position. Switching movement modes or tile
    /// scale starts a fresh trajectory. Updated bounds also apply to pending steps.
    pub fn reconcile_pixel(
        &mut self,
        x_px: f32,
        y_px: f32,
        z: Option<i32>,
        ack_seq: Option<u32>,
        now_ms: f64,
        config: PixelMoveConfig,
    ) {
        if self.is_stale_ack(ack_seq)
            || !config.is_valid()
            || !x_px.is_finite()
            || !y_px.is_finite()
            || !now_ms.is_finite()
        {
            return;
        }
        let auth = [x_px, y_px];
        self.auth = config.tile(auth);
        let switched = self
            .pixel
            .as_ref()
            .is_none_or(|p| p.config.tile_size != config.tile_size);
        let p = self.pixel.get_or_insert_with(|| PixelTrack {
            config,
            auth,
            predicted: auth,
            pending: VecDeque::new(),
        });
        let previous = p.auth;
        p.config = config;
        p.auth = auth;
        if self.begin_reconcile(z, ack_seq, switched) {
            return;
        }
        let p = self.pixel.as_mut().unwrap();
        let (expected, pos) = replay(
            &mut p.pending,
            previous,
            auth,
            ack_seq,
            now_ms - self.ack_timeout_ms,
            |m| (m.seq, m.sent_at_ms, m.predicted_px),
            |m, from| {
                m.predicted_px = config.destination(&self.walkability, from, m.dir)?;
                Some(m.predicted_px)
            },
        );
        let delta =
            |a: [f32; 2], b: [f32; 2]| std::array::from_fn(|i| (a[i] - b[i]) / config.tile_size);
        let error = delta(p.predicted, pos);
        p.predicted = pos;
        self.predicted = config.tile(pos);
        self.correct(delta(auth, expected), error, config.tile_size);
    }

    fn begin_reconcile(&mut self, z: Option<i32>, ack: Option<u32>, switched: bool) -> bool {
        self.last_ack = ack.or(self.last_ack);
        let changed_z = matches!((self.z,z), (Some(a),Some(b)) if a!=b);
        self.z = z.or(self.z);
        if !self.initialized || changed_z || !self.enabled || switched {
            self.initialized = true;
            self.totals.snaps_total += u64::from(changed_z);
            self.snap_to_authority();
            return true;
        }
        false
    }

    fn correct(&mut self, unexpected: [f32; 2], error: [f32; 2], scale: f32) {
        if unexpected[0].hypot(unexpected[1]) > SNAP_TELEPORT_TILES {
            self.totals.snaps_total += 1;
            self.totals.mispredictions_total += 1;
            self.snap_to_authority();
            return;
        }
        if error == [0.; 2] {
            return;
        }
        self.totals.mispredictions_total += 1;
        if error[0].hypot(error[1]) > SNAP_TELEPORT_TILES {
            self.offset = [0.; 2];
            self.error_velocity = [0.; 2];
            self.glide = None;
            self.totals.snaps_total += 1;
        } else {
            // Keep the sampled glide and correction velocity continuous.
            for (offset, delta) in self.offset.iter_mut().zip(error) {
                *offset += delta * scale;
            }
        }
    }

    pub fn tick_smoothing(&mut self, dt_secs: f32) {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return;
        }
        // Analytic critically damped spring x(t) = (x0 + (v0 + w*x0)t) exp(-wt).
        // Integrating the velocity too keeps repeated corrections C1 continuous.
        let dt = dt_secs.min(0.25);
        let w = self.reconcile_decay_rate.max(1.0);
        let decay = (-w * dt).exp();
        for (x, v) in self.offset.iter_mut().zip(self.error_velocity.iter_mut()) {
            let c = (*v + w * *x) * dt;
            *x = (*x + c) * decay;
            *v = (*v - w * c) * decay;
            if x.abs() < 0.001 && v.abs() < 0.02 {
                *x = 0.;
                *v = 0.;
            }
        }
    }

    pub fn stats(&self) -> PredictionStats {
        PredictionStats {
            pending_inputs: self
                .pixel
                .as_ref()
                .map_or(self.pending.len(), |p| p.pending.len()),
            enabled: self.enabled,
            reconcile_error_px: self.offset[0].hypot(self.offset[1]),
            ..self.totals
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> PredictionEngine {
        let mut e = PredictionEngine::new();
        assert!(e.predict_move(4, 0.).is_none());
        e.reconcile(10, 10, Some(1), None, 0.);
        e
    }

    #[test]
    fn real_walls_dense_atoms_and_smoke_are_distinct() {
        let mut g = TileWalkability::from_masks(
            10,
            10,
            1,
            1,
            Some("800"),
            Some("820"),
            [(10, 11), (10, 11), (90, 90)],
        );
        assert_eq!(g.blocked_tile_count(), 2);
        assert!(g.is_walkable(11, 10));
        assert!(!g.can_step(10, 10, -1, 0));
        assert!(!g.can_step(10, 10, -1, 1));
        g.set_blocked(10, 11, false);
        assert!(g.can_step(10, 10, -1, 1));
        let legacy = TileWalkability::from_masks(10, 10, 1, 1, Some(""), Some("820"), []);
        assert!(legacy.is_blocked(11, 10));
    }

    #[test]
    fn directions_bounds_empty_and_extreme_maps() {
        for dir in 0..=255 {
            let (dx, dy) = dir_to_delta(dir);
            assert_eq!(dir_to_delta(delta_to_dir(dx, dy)), (dx, dy));
        }
        assert_eq!(dir_to_delta(15), (0, 0));
        for mut map in [
            TileWalkability::default(),
            TileWalkability::new(0, 0, -1, 0),
            TileWalkability::new(0, 0, i32::MAX, i32::MAX),
        ] {
            map.set_blocked(0, 0, true);
            assert_eq!(map.blocked_tile_count(), 0);
            assert!(!map.can_step(i32::MAX, 0, 1, 0));
            assert!(!map.can_step(0, i32::MIN, 0, -1));
            assert!(!map.can_step(0, 0, 2, 0));
            assert!(!map.can_step(0, 0, 0, 0));
        }
        let mut e = player();
        e.reconcile(i32::MAX, i32::MIN, None, None, 1.);
        assert!(e.predict_move(4, 2.).is_none());
        e.reconcile(i32::MIN, i32::MAX, None, None, 3.);
        assert_eq!(e.visual_delta_from_auth_px(), [0.; 2]);
    }

    #[test]
    fn replay_after_partial_ack_respects_changed_walls() {
        let mut e = player();
        *e.walkability_mut() = TileWalkability::new(10, 10, 4, 4);
        let first = e.predict_move_with_glide(4, 5., 8., 50.).unwrap();
        assert_eq!(e.step_glide().unwrap().ox, -32.);
        e.predict_move(1, 10.).unwrap();
        e.predict_move(4, 15.).unwrap();
        e.walkability_mut().set_blocked(11, 11, true);
        e.reconcile(11, 10, Some(1), Some(first.seq), 20.);
        assert_eq!(e.predicted_tile(), (12, 10));
        assert_eq!(e.pending_inputs().len(), 1);
        assert_eq!(e.pending_inputs()[0].predicted_y, 10);
        assert_eq!(e.reconcile_offset_px(), [0., 32.]);
        assert!(e.step_glide().is_some());
        e.tick_smoothing(0.1);
        assert!((0.0..32.0).contains(&e.reconcile_offset_px()[1]));
        e.reconcile(12, 10, None, None, 30.);
        assert_eq!(e.stats().pending_inputs, 0);
    }

    #[test]
    fn trajectory_ack_timeout_and_reset() {
        let mut e = player();
        e.set_rtt_ms(200.);
        assert_eq!(e.ack_timeout_ms(), 580.);
        e.predict_move(4, 10.).unwrap();
        e.predict_move_with_glide(1, 20., -1., 50.).unwrap();
        assert!(e.step_glide().is_none());
        e.reconcile(11, 10, None, None, 500.);
        assert_eq!(e.predicted_tile(), (11, 11));
        e.reconcile(11, 10, None, None, 600.);
        assert_eq!(e.stats().pending_inputs, 1);
        e.reconcile(11, 10, None, None, 601.);
        assert_eq!(e.predicted_tile(), (11, 10));
        assert_eq!(e.stats().mispredictions_total, 1);
        e.reset();
        assert_eq!(e.stats().predictions_total, 0);
        assert!(e.predict_move(4, 520.).is_none());
    }

    #[test]
    fn three_tiles_smooth_but_teleports_and_z_changes_snap() {
        let mut e = player();
        e.reconcile(13, 10, None, None, 1.);
        assert_eq!(e.reconcile_offset_px(), [-96., 0.]);
        e.predict_move(4, 2.).unwrap();
        e.reconcile(17, 10, Some(1), Some(0), 3.);
        assert_eq!(e.stats().snaps_total, 1);
        assert_eq!(e.predicted_tile(), (17, 10));
        assert_eq!(e.reconcile_offset_px(), [0.; 2]);
        e.predict_move(4, 4.).unwrap();
        e.reconcile(17, 10, Some(2), None, 5.);
        assert_eq!(e.stats().snaps_total, 2);
        assert!(e.pending_inputs().is_empty());
        e.enabled = false;
        assert!(e.predict_move(4, 6.).is_none());
    }

    #[test]
    fn overseas_rtt_partial_ack_and_stale_frames() {
        let mut e = player();
        e.set_rtt_ms(350.);
        assert_eq!(e.ack_timeout_ms(), 880.);
        let first = e.predict_move(4, 10.).unwrap();
        let second = e.predict_move(1, 60.).unwrap();
        e.reconcile(10, 10, None, None, 870.);
        assert_eq!(e.pending_inputs().len(), 2);
        e.reconcile(11, 10, None, Some(first.seq), 1000.);
        assert_eq!(e.pending_inputs()[0].seq, second.seq);
        e.reconcile(10, 10, None, Some(0), 1010.);
        assert_eq!(e.predicted_tile(), (11, 11));
        e.reconcile(11, 11, None, Some(second.seq), 1100.);
        assert_eq!(e.stats().pending_inputs, 0);
        assert_eq!(e.stats().mispredictions_total, 0);
        e.set_rtt_ms(2000.);
        assert_eq!(e.ack_timeout_ms(), 1500.);
        e.set_rtt_ms(0.);
        assert_eq!(e.ack_timeout_ms(), 220.);
    }

    #[test]
    fn pixel_bounds_walls_and_swept_corners() {
        for stride in [1. / 16., 1., 4., 8.] {
            let mut e = player();
            *e.walkability_mut() = TileWalkability::new(10, 10, 4, 4);
            let cfg = PixelMoveConfig {
                step_size: stride,
                bound_x: -4.,
                bound_width: 64.,
                bound_height: 16.,
                ..Default::default()
            };
            e.walkability_mut().set_blocked(12, 10, true);
            e.reconcile_pixel(324. - stride, 320., None, None, 0., cfg);
            assert_eq!(
                e.predict_pixel_move(4, 1.).unwrap().predicted_px,
                [324., 320.]
            );
            assert!(e.predict_pixel_move(4, 2.).is_none());
            e.walkability_mut().set_blocked(10, 11, true);
            let tiny = PixelMoveConfig {
                step_size: stride,
                bound_width: stride,
                bound_height: stride,
                ..Default::default()
            };
            e.reconcile_pixel(352. - stride, 352. - stride, None, None, 3., tiny);
            // Destination is free, but the northern side of the corner is blocked.
            assert!(e.predict_pixel_move(5, 4.).is_none());
            e.walkability_mut().set_blocked(10, 11, false);
            assert_eq!(
                e.predict_pixel_move(5, 5.).unwrap().predicted_px,
                [352., 352.]
            );
            assert_eq!(e.predicted_tile(), (11, 11));
        }
    }

    #[test]
    fn pixel_replay_checks_updated_grid_and_snaps_on_teleport() {
        let mut e = player();
        let cfg = PixelMoveConfig {
            step_size: 4.,
            tile_size: 16.,
            bound_width: 8.,
            bound_height: 8.,
            ..Default::default()
        };
        *e.walkability_mut() = TileWalkability::new(10, 10, 3, 3);
        e.reconcile_pixel(164., 160., None, None, 0., cfg);
        let first = e.predict_pixel_move(4, 1.).unwrap();
        e.predict_pixel_move(4, 2.).unwrap();
        e.predict_pixel_move(1, 3.).unwrap();
        let before = e.visual_world_px();
        e.walkability_mut().set_blocked(11, 10, true);
        e.reconcile_pixel(168., 160., None, Some(first.seq), 350., cfg);
        assert_eq!(e.visual_world_px(), before);
        assert_eq!(e.predicted_px(), [168., 164.]);
        assert_eq!(e.pending_pixel_inputs().unwrap().len(), 1);
        e.reconcile_pixel(500., 0., None, Some(0), 360., cfg);
        assert_eq!(e.authoritative_px(), [168., 160.]);
        e.reconcile_pixel(500., 0., None, Some(first.seq), 370., cfg);
        assert_eq!(e.visual_world_px(), [500., 0.]);
        assert_eq!(e.stats().pending_inputs, 0);
    }

    #[test]
    fn correction_preserves_glide_position_and_velocity() {
        let mut e = player();
        let p = e.predict_move_with_glide(4, 0., 8., 50.).unwrap();
        let glide = e.step_glide().unwrap();
        let before = e.visual_world_px();
        e.reconcile(10, 10, None, Some(p.seq), 100.);
        assert_eq!(e.step_glide(), Some(glide));
        assert_eq!(e.visual_world_px(), before);
        let mut last = 32.;
        let mut speed = 0.;
        for _ in 0..1000 {
            e.tick_smoothing(0.001);
            let x = e.reconcile_offset_px()[0];
            let next_speed = (last - x) * 1000.;
            assert!(x <= last && x >= 0.);
            assert!((next_speed - speed).abs() < 9.);
            speed = next_speed;
            last = x;
        }
        assert_eq!(last, 0.);
        e.reconcile(11, 10, None, None, 1200.);
        e.tick_smoothing(0.05);
        let v = e.error_velocity;
        e.reconcile(12, 10, None, None, 1250.);
        assert_eq!(e.error_velocity, v);
    }

    #[test]
    fn sequence_wrap_and_bounded_queue() {
        let mut e = player();
        e.next_seq = u32::MAX;
        assert_eq!(e.predict_move(4, 1.).unwrap().seq, u32::MAX);
        assert_eq!(e.predict_move(4, 2.).unwrap().seq, 1);
        e.reconcile(11, 10, None, Some(u32::MAX), 3.);
        assert_eq!(e.stats().pending_inputs, 1);
        e.reconcile(12, 10, None, Some(1), 4.);
        assert!(e.pending_inputs().is_empty());
        e.reconcile(11, 10, None, Some(u32::MAX), 5.);
        assert_eq!(e.authoritative_tile(), (12, 10));
        for i in 0..100 {
            e.predict_move(4, 5. + i as f64).unwrap();
        }
        assert_eq!(e.pending_inputs().len(), MAX_PENDING_INPUTS);
    }
}
