use crate::protocol::delta::DecodedView;
use crate::protocol::types::AtomRow;
use dmrun_client_core::prediction;
pub use prediction::{
    PendingMoveInput, PredictionStats, SNAP_TELEPORT_TILES, TILE_SIZE_PX, delta_to_dir,
    dir_to_delta,
};

/// Native view metadata alongside the shared collision grid.
#[derive(Debug, Clone, Default)]
pub struct TileWalkability {
    pub cx: i32,
    pub cy: i32,
    pub rx: i32,
    pub ry: i32,
    grid: prediction::TileWalkability,
}

impl TileWalkability {
    pub fn new(cx: i32, cy: i32, rx: i32, ry: i32) -> Self {
        Self {
            cx,
            cy,
            rx,
            ry,
            grid: prediction::TileWalkability::new(cx, cy, rx, ry),
        }
    }

    pub fn from_view(view: &DecodedView) -> Self {
        let dense = view
            .atoms
            .iter()
            .filter(|a| {
                Some(a.id) != view.mob_id && Some(a.id) != view.eye_id && atom_blocks_movement(a)
            })
            .map(|a| (a.x, a.y));
        let (cx, cy, rx, ry) = (view.cx, view.cy, view.rx, view.ry);
        let grid = prediction::TileWalkability::from_masks(
            cx,
            cy,
            rx,
            ry,
            view.solid_mask().as_deref(),
            view.sight_opaque.as_deref(),
            dense,
        );
        Self {
            cx,
            cy,
            rx,
            ry,
            grid,
        }
    }

    pub fn set_blocked(&mut self, x: i32, y: i32, blocked: bool) {
        self.grid.set_blocked(x, y, blocked)
    }
    pub fn is_blocked(&self, x: i32, y: i32) -> bool {
        self.grid.is_blocked(x, y)
    }
    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        self.grid.is_walkable(x, y)
    }
    pub fn can_step(&self, x: i32, y: i32, dx: i32, dy: i32) -> bool {
        self.grid.can_step(x, y, dx, dy)
    }
    pub fn blocked_tile_count(&self) -> usize {
        self.grid.blocked_tile_count()
    }
}

/// Heuristic dense-atom classifier from visible `AtomRow` metadata.
fn atom_blocks_movement(atom: &AtomRow) -> bool {
    // Ignore client.images attached to another loc and low floor-decal layers.
    if atom.loc.is_some() {
        return false;
    }
    if let Some(dense) = atom.app.density {
        return dense;
    }
    let layer = atom.app.l.unwrap_or(2.0);
    let name_lower = atom.name.to_ascii_lowercase();
    let icon_lower = atom.app.i.as_deref().unwrap_or("").to_ascii_lowercase();
    let state_lower = atom.app.s.as_deref().unwrap_or("").to_ascii_lowercase();

    match atom.rank {
        // Turf (`rank == 0`): solid walls, rocks, closed borders.
        0 => {
            if name_lower.contains("floor")
                || name_lower.contains("plating")
                || name_lower.contains("space")
                || name_lower.contains("carpet")
                || name_lower.contains("catwalk")
            {
                return false;
            }
            name_lower.contains("wall")
                || name_lower.contains("rock")
                || name_lower.contains("mineral")
                || icon_lower.contains("/walls")
                || icon_lower.contains("rwall")
                || icon_lower.contains("shuttle_wall")
                || state_lower.starts_with("wall")
                || state_lower.starts_with("rwall")
        }
        // Movable / object (`rank == 1`): dense structures, closed doors, windows, tables.
        1 => {
            // Floor cables, pipes, blood, decals sit below layer 2.5.
            if layer < 2.5 {
                return false;
            }
            if state_lower.contains("open")
                || state_lower.contains("broken")
                || name_lower.contains("open ")
                || name_lower.contains("poster")
                || name_lower.contains("sign")
                || name_lower.contains("light")
            {
                return false;
            }
            let is_dense_structure = name_lower.contains("airlock")
                || name_lower.contains("blast door")
                || name_lower.contains("firelock")
                || name_lower.contains("grille")
                || name_lower.contains("girder")
                || name_lower.contains("barricade")
                || name_lower.contains("reinforced window")
                || name_lower.contains("fulltile window")
                || name_lower.contains("glass wall")
                || name_lower.contains("wall")
                || name_lower.contains("table")
                || name_lower.contains("locker")
                || name_lower.contains("closet")
                || name_lower.contains("vending")
                || name_lower.contains("crate")
                || name_lower.contains("canister")
                || name_lower.contains("chair")
                || name_lower.contains("cart")
                || name_lower.contains("computer")
                || name_lower.contains("console")
                || name_lower.contains("machine")
                || name_lower.contains("rack")
                || name_lower.contains("tank")
                || atom.name.contains('箱')
                || atom.name.contains('柜')
                || atom.name.contains('桌')
                || atom.name.contains('椅')
                || atom.name.contains('门')
                || atom.name.contains("气闸")
                || atom.name.contains('墙')
                || atom.name.contains('窗')
                || atom.name.contains('罐')
                || atom.name.contains('机')
                || atom.name.contains('台')
                || atom.name.contains('车')
                || atom.name.contains('架');
            is_dense_structure
        }
        // Mobs (`rank >= 2`): generally swappable / non-blocking for smooth crowd prediction.
        _ => false,
    }
}

/// Let the core reconcile tile inputs, then apply native wire sequencing,
/// measured sub-tile strides and visual smoothing on top.
#[derive(Debug, Clone)]
pub struct PredictionEngine {
    pub enabled: bool,
    pub reconcile_decay_rate: f32,
    engine: prediction::PredictionEngine,
    timeout: f64,
    // Every wire move has a sequence, including locally blocked attempts.
    wire_seq: u32,
    last_wire_ack: Option<u32>,
    wire_map: std::collections::VecDeque<(u32, u32)>,
    pixel_stride: f32,
    last_step: Option<[f32; 2]>,
    visual: [f32; 2],
    eye: Option<u64>,
    walkability: TileWalkability,
    blocked_bump: Option<((i32, i32), u8, f64)>,
    confirmed_handoff_px: [f32; 2],
}

impl Default for PredictionEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PredictionEngine {
    pub fn new() -> Self {
        let engine = prediction::PredictionEngine::new();
        Self {
            enabled: engine.enabled,
            reconcile_decay_rate: engine.reconcile_decay_rate,
            engine,
            timeout: 350.,
            wire_seq: 0,
            last_wire_ack: None,
            wire_map: Default::default(),
            pixel_stride: TILE_SIZE_PX,
            last_step: None,
            visual: [0.; 2],
            eye: None,
            walkability: TileWalkability::default(),
            blocked_bump: None,
            confirmed_handoff_px: [0.; 2],
        }
    }
    pub fn set_rtt_ms(&mut self, rtt_ms: f32) {
        if rtt_ms.is_finite() && rtt_ms >= 0. {
            self.timeout = (rtt_ms as f64 * 2. + 180.).clamp(220., 1500.);
        }
        self.engine.set_rtt_ms(rtt_ms)
    }
    pub fn ack_timeout_ms(&self) -> f64 {
        self.timeout
    }
    pub fn pending_inputs(&self) -> &std::collections::VecDeque<PendingMoveInput> {
        self.engine.pending_inputs()
    }
    pub fn predicted_tile(&self) -> (i32, i32) {
        self.engine.predicted_tile()
    }
    pub fn authoritative_tile(&self) -> (i32, i32) {
        self.engine.authoritative_tile()
    }
    pub fn reconcile_offset_px(&self) -> [f32; 2] {
        self.engine.reconcile_offset_px()
    }
    pub fn visual_delta_from_auth_px(&self) -> [f32; 2] {
        if self.enabled { self.visual } else { [0.; 2] }
    }
    pub fn visual_world_px(&self) -> [f32; 2] {
        let (x, y) = self.authoritative_tile();
        let delta = self.visual_delta_from_auth_px();
        let step = self.last_step.unwrap_or_default();
        [
            x as f32 * TILE_SIZE_PX + step[0] + delta[0],
            y as f32 * TILE_SIZE_PX + step[1] + delta[1],
        ]
    }
    pub fn tick_smoothing(&mut self, dt_secs: f32) {
        if !dt_secs.is_finite() || dt_secs <= 0. {
            return;
        }
        self.engine.reconcile_decay_rate = self.reconcile_decay_rate;
        self.engine.tick_smoothing(dt_secs);
        // Interpolate pending displacement independently of the authoritative
        // glide. Acknowledged motion is already represented by that glide.
        let mut target = [0.; 2];
        for p in self.pending_inputs() {
            let (dx, dy) = dir_to_delta(p.dir);
            target[0] += dx as f32 * self.pixel_stride;
            target[1] += dy as f32 * self.pixel_stride;
        }
        let alpha = 1. - (-self.reconcile_decay_rate.max(12.) * dt_secs.clamp(0., 0.25)).exp();
        for (v, t) in self.visual.iter_mut().zip(target) {
            *v += (t - *v) * alpha;
            if (*v - t).abs() < 0.05 {
                *v = t;
            }
        }
    }
    pub fn stats(&self) -> PredictionStats {
        PredictionStats {
            enabled: self.enabled,
            ..self.engine.stats()
        }
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        self.last_wire_ack = None;
        self.wire_map.clear();
        self.visual = [0.; 2];
        self.eye = None;
        self.pixel_stride = TILE_SIZE_PX;
        self.last_step = None;
        self.walkability = TileWalkability::default();
        self.blocked_bump = None;
        self.confirmed_handoff_px = [0.; 2];
    }

    /// Take the forward predicted visual displacement absorbed by the most recent
    /// confirmed authoritative step so `CameraFollow` trims its new `eye_glide`
    /// seamlessly instead of rubber-banding backward on the first step.
    pub fn take_confirmed_visual_handoff(&mut self) -> [f32; 2] {
        std::mem::take(&mut self.confirmed_handoff_px)
    }
    pub fn walkability(&self) -> &TileWalkability {
        &self.walkability
    }
    pub fn walkability_mut(&mut self) -> &mut TileWalkability {
        &mut self.walkability
    }

    // Native exposes a replaceable grid with view coordinates. Loan its backing
    // bitset to the core for each simulation operation without copying cells.
    fn simulate<T>(
        &mut self,
        (x, y): (i32, i32),
        f: impl FnOnce(&mut prediction::PredictionEngine) -> T,
    ) -> T {
        self.engine.enabled = self.enabled;
        if self.pixel_stride < TILE_SIZE_PX {
            // One core step represents one measured pixel stride. Project the
            // reachable input grid onto world tiles, including both edges of
            // a tile-sized footprint straddling a physical tile boundary.
            let r = self.pending_inputs().len() as i32 + 1;
            let mut grid = prediction::TileWalkability::new(x, y, r, r);
            let step = self.last_step.unwrap_or_default();
            let span = |base: i32, offset: f32, n: i32| {
                let p = (offset + n as f32 * self.pixel_stride) / TILE_SIZE_PX;
                base.saturating_add(p.floor() as i32)..=base.saturating_add(p.ceil() as i32)
            };
            for dy in -r..=r {
                for dx in -r..=r {
                    if span(x, step[0], dx).any(|tx| {
                        span(y, step[1], dy).any(|ty| self.walkability.is_blocked(tx, ty))
                    }) {
                        grid.set_blocked(x.saturating_add(dx), y.saturating_add(dy), true);
                    }
                }
            }
            *self.engine.walkability_mut() = grid;
            return f(&mut self.engine);
        }
        std::mem::swap(self.engine.walkability_mut(), &mut self.walkability.grid);
        let result = f(&mut self.engine);
        std::mem::swap(self.engine.walkability_mut(), &mut self.walkability.grid);
        result
    }

    pub fn predict_move(&mut self, dir: u8, sent_at_ms: f64) -> Option<PendingMoveInput> {
        if let Some((tile, bdir, until)) = self.blocked_bump {
            if tile == self.authoritative_tile() && bdir == dir && sent_at_ms < until {
                return None;
            }
        }
        self.simulate(self.authoritative_tile(), |engine| {
            engine.predict_move(dir, sent_at_ms)
        })
    }

    pub fn issue_move(&mut self, dir: u8, ms: f64) -> u32 {
        self.wire_seq = self.wire_seq.wrapping_add(1).max(1);
        if let Some(p) = self.predict_move(dir, ms) {
            self.wire_map.push_back((self.wire_seq, p.seq));
            if self.wire_map.len() > 64 {
                self.wire_map.pop_front();
            }
        }
        self.wire_seq
    }

    /// Reconcile against an authoritative `DecodedView` frame from the server.
    pub fn on_authoritative_view(&mut self, view: &DecodedView, now_ms: f64) {
        let mut ack = None;
        if let Some(wire) = view.ack_seq.filter(|&s| s != 0) {
            if self
                .last_wire_ack
                .is_some_and(|old| wire.wrapping_sub(old) >= 1 << 31)
            {
                return;
            }
            self.last_wire_ack = Some(wire);
            while self
                .wire_map
                .front()
                .is_some_and(|&(seq, _)| wire.wrapping_sub(seq) < 1 << 31)
            {
                ack = self.wire_map.pop_front().map(|p| p.1);
            }
            if self.wire_seq == 0 && !self.pending_inputs().is_empty() {
                ack = Some(wire);
            } else if ack.is_none() && !self.wire_map.is_empty() {
                ack = self.pending_inputs().front().map(|p| p.seq.wrapping_sub(1));
            }
        }
        self.on_authoritative_view_with_ack(view, ack, now_ms);
    }

    /// Reconcile against an authoritative `DecodedView` with an optional explicit
    /// acknowledged input sequence number.
    pub fn on_authoritative_view_with_ack(
        &mut self,
        view: &DecodedView,
        ack_seq: Option<u32>,
        now_ms: f64,
    ) {
        if self.engine.is_stale_ack(ack_seq) {
            return;
        }
        let eye = view.eye_id.or(view.mob_id);
        if self.eye != eye {
            let last = self.last_wire_ack;
            self.reset();
            self.eye = eye;
            self.last_wire_ack = last;
        }
        self.walkability = TileWalkability::from_view(view);
        let (x, y) = authoritative_eye_coords(view);
        let prev = self.authoritative_tile();
        let step = view.eye_step_frac.or(view.eye_step);
        let mut ack = ack_seq;
        if let (Some(old), Some(new)) = (self.last_step, step) {
            let dx = (x as f64 - prev.0 as f64) as f32 * TILE_SIZE_PX + new[0] - old[0];
            let dy = (y as f64 - prev.1 as f64) as f32 * TILE_SIZE_PX + new[1] - old[1];
            // A coalesced view may acknowledge several inputs at once.
            let mut net = (0_i32, 0_i32);
            if let Some(seq) = ack_seq {
                for p in self
                    .pending_inputs()
                    .iter()
                    .take_while(|p| seq.wrapping_sub(p.seq) < 1 << 31)
                {
                    let d = dir_to_delta(p.dir);
                    net.0 += d.0;
                    net.1 += d.1;
                }
            }
            let stride = dx.abs().max(dy.abs()) / net.0.abs().max(net.1.abs()).max(1) as f32;
            if stride > 0. && stride <= TILE_SIZE_PX {
                self.pixel_stride = stride;
                if stride < TILE_SIZE_PX && ack.is_none() {
                    ack = self
                        .pending_inputs()
                        .front()
                        .filter(|p| {
                            let (a, b) = dir_to_delta(p.dir);
                            dx * a as f32 + dy * b as f32 > 0.
                        })
                        .map(|p| p.seq);
                }
            }
        }
        let prev_step_val = self.last_step.unwrap_or_default();
        let next_step_val = step.unwrap_or_default();
        self.last_step = step;
        let before_snaps = self.stats().snaps_total;
        let before_mispred = self.stats().mispredictions_total;
        let first_pending_dir = self.pending_inputs().front().map(|p| p.dir);
        // Retain the same timeout even when linked against a core that
        // limits its internal RTT estimator to 850 ms.
        let expiry_now = now_ms + self.engine.ack_timeout_ms() - self.timeout;
        if let Some(expired) = self
            .pending_inputs()
            .iter()
            .take_while(|p| now_ms - p.sent_at_ms > self.timeout)
            .last()
        {
            if ack.is_none_or(|seq| expired.seq.wrapping_sub(seq) < 1 << 31) {
                ack = Some(expired.seq);
            }
        }
        self.simulate((x, y), |engine| {
            engine.reconcile(x, y, view.cz, ack, expiry_now)
        });
        let moved_px = [
            (x as f64 - prev.0 as f64) as f32 * TILE_SIZE_PX + next_step_val[0] - prev_step_val[0],
            (y as f64 - prev.1 as f64) as f32 * TILE_SIZE_PX + next_step_val[1] - prev_step_val[1],
        ];
        let moved = moved_px[0].abs() > 0.25 || moved_px[1].abs() > 0.25;
        if moved {
            self.blocked_bump = None;
        }
        // Transfer any forward predicted visual displacement along a confirmed step into
        // CameraFollow's new eye_glide so the camera never reverses on the first step.
        self.confirmed_handoff_px = [0.; 2];
        if self.enabled && self.stats().snaps_total == before_snaps {
            for axis in 0..2 {
                let m = moved_px[axis];
                let v = self.visual[axis];
                if m.abs() > 0.5 && m * v > 0. {
                    let take = v.abs().min(m.abs()).copysign(m);
                    self.visual[axis] -= take;
                    self.confirmed_handoff_px[axis] = take;
                }
            }
        }
        // Suppress repeated push/bump camera shake when the server kept us stationary
        // (e.g. pushing a crate, bumping a closed airlock, or hitting a directional window).
        if self.stats().mispredictions_total != before_mispred && !moved {
            self.visual = [0.; 2];
            if let Some(dir) = first_pending_dir {
                self.blocked_bump = Some(((x, y), dir, now_ms + 600.0));
            }
        }
        if self.stats().snaps_total != before_snaps
            && (self.pixel_stride == TILE_SIZE_PX || x.abs_diff(prev.0).max(y.abs_diff(prev.1)) > 3)
        {
            self.visual = [0.; 2];
            self.confirmed_handoff_px = [0.; 2];
            self.pixel_stride = TILE_SIZE_PX;
        }
        if !self.enabled {
            self.visual = [0.; 2];
        }
        if self.pending_inputs().is_empty() {
            self.wire_map.clear();
        }
    }
}

fn authoritative_eye_coords(view: &DecodedView) -> (i32, i32) {
    if let Some(eye_id) = view.eye_id.or(view.mob_id) {
        if let Some(atom) = view.atoms.iter().find(|a| a.id == eye_id) {
            return (atom.x, atom.y);
        }
    }
    (view.cx, view.cy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walkability_allows_opaque_smoke_and_blocks_solid_turf_walls() {
        // 3x3 grid centered at (10,10): (9..=11, 9..=11).
        // bit 5 -> (11, 10) = smoke (sight_opaque=1, sight_turf_opaque=0)
        // bit 3 -> (9, 10)  = solid wall (sight_opaque=1, sight_turf_opaque=1)
        let view = DecodedView {
            is_delta: false,
            mob_id: Some(1),
            eye_id: Some(1),
            eye_step: None,
            eye_pixel: [0.0, 0.0],
            client_anim: None,
            eye_glide: None,
            eye_mount: None,
            sight_shade: Some("000".into()),
            sight_opaque: Some("820".into()),
            ack_seq: None,
            eye_step_frac: None,
            sight_solid_opaque: None,
            visible_lights: None,
            sight_turf_opaque: Some("800".into()),
            sight_flags: 0,
            cx: 10,
            cy: 10,
            cz: Some(1),
            rx: 1,
            ry: 1,
            wt: Some(1.0),
            tl: 0.5,
            pipeline: true,
            atoms: Vec::new(),
            screen: Vec::new(),
        };

        let oracle = TileWalkability::from_view(&view);
        assert!(oracle.is_walkable(11, 10));
        assert!(oracle.can_step(10, 10, 1, 0));
        assert!(oracle.is_blocked(9, 10));
        assert!(!oracle.can_step(10, 10, -1, 0));

        // A delayed ack must not replace the collision grid for the current eye.
        let mut engine = PredictionEngine::new();
        engine.on_authoritative_view_with_ack(&view, Some(2), 0.);
        let mut stale = view.clone();
        stale.sight_turf_opaque = Some("000".into());
        engine.on_authoritative_view_with_ack(&stale, Some(1), 5.);
        assert!(engine.predict_move(8, 6.).is_none());
        engine.walkability_mut().set_blocked(9, 10, false);
        assert!(engine.predict_move(8, 7.).is_some());

        // Legacy fallback when sight_turf_opaque is absent
        let legacy = DecodedView {
            sight_turf_opaque: None,
            ..view
        };
        let legacy_oracle = TileWalkability::from_view(&legacy);
        assert!(legacy_oracle.is_blocked(11, 10));
        assert!(legacy_oracle.is_blocked(9, 10));
    }
}
