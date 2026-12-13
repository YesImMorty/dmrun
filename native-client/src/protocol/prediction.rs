use crate::protocol::delta::DecodedView;
use crate::protocol::types::AtomRow;
use std::collections::{HashMap, VecDeque};

/// Standard BYOND tile edge length in logical pixels.
pub const TILE_SIZE_PX: f32 = 32.0;

/// Corrections larger than this many tiles snap immediately instead of smoothing
/// (prevents camera lag on teleports, pod launches, or admin jumps).
pub const SNAP_TELEPORT_TILES: f32 = 3.0;

/// Maximum queued unacknowledged inputs retained in memory.
const MAX_PENDING_INPUTS: usize = 64;

/// Convert a BYOND directional bitmask (`1=N, 2=S, 4=E, 8=W`) into a tile step `(dx, dy)`.
/// Opposing directions cancel out cleanly.
pub fn dir_to_delta(dir: u8) -> (i32, i32) {
    let mut dx = 0i32;
    let mut dy = 0i32;
    if (dir & 1) != 0 {
        dy += 1;
    }
    if (dir & 2) != 0 {
        dy -= 1;
    }
    if (dir & 4) != 0 {
        dx += 1;
    }
    if (dir & 8) != 0 {
        dx -= 1;
    }
    (dx, dy)
}

/// Convert a `(dx, dy)` step back into a canonical BYOND directional bitmask.
pub fn delta_to_dir(dx: i32, dy: i32) -> u8 {
    let mut d = 0u8;
    if dy > 0 {
        d |= 1;
    } else if dy < 0 {
        d |= 2;
    }
    if dx > 0 {
        d |= 4;
    } else if dx < 0 {
        d |= 8;
    }
    d
}

/// One unacknowledged client movement step tracked until the authoritative server
/// catches up or reconciles the player's position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingMoveInput {
    pub seq: u32,
    pub dir: u8,
    pub sent_at_ms: f64,
    pub predicted_x: i32,
    pub predicted_y: i32,
}

/// Live prediction telemetry exposed for the F3 Performance & Telemetry HUD.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PredictionStats {
    pub pending_inputs: usize,
    pub reconcile_error_px: f32,
    pub mispredictions_total: u64,
    pub predictions_total: u64,
    pub snaps_total: u64,
    pub enabled: bool,
}

/// Local tile walkability / density oracle built from the latest authoritative `DecodedView`.
///
/// Prevents client-side movement prediction from walking through walls, closed airlocks,
/// or solid furniture by combining the server's `sightOpaque` bitfield with dense turf/atom
/// heuristics and optional explicit overrides.
#[derive(Debug, Clone, Default)]
pub struct TileWalkability {
    pub cx: i32,
    pub cy: i32,
    pub rx: i32,
    pub ry: i32,
    /// Map of `(x, y) -> blocked` (`true` = impassable, `false` = passable).
    tiles: HashMap<(i32, i32), bool>,
}

impl TileWalkability {
    pub fn new(cx: i32, cy: i32, rx: i32, ry: i32) -> Self {
        Self {
            cx,
            cy,
            rx: rx.max(0),
            ry: ry.max(0),
            tiles: HashMap::new(),
        }
    }

    /// Build a walkability oracle from the latest `DecodedView`'s `sight_turf_opaque` grid
    /// (falling back to `sight_opaque` for legacy servers) and visible turf/atom occupancy.
    pub fn from_view(view: &DecodedView) -> Self {
        let mut oracle = Self::new(view.cx, view.cy, view.rx, view.ry);

        // 1. Unpack bottom-up hex-nibble `sight_turf_opaque` bitset (falling back to legacy
        //    `sight_opaque`): only solid opaque turfs are unwalkable walls (smoke is walkable!).
        let cols = (2 * view.rx + 1).max(1) as usize;
        let rows = (2 * view.ry + 1).max(1) as usize;
        let total = cols * rows;
        let expected_hex = total.div_ceil(4);
        let turf_opaque_hex = view
            .sight_turf_opaque
            .as_deref()
            .filter(|h| h.len() == expected_hex)
            .or(view.sight_opaque.as_deref());
        if let Some(opaque_hex) = turf_opaque_hex {
            if opaque_hex.len() == expected_hex {
                let bytes = opaque_hex.as_bytes();
                let min_x = view.cx - view.rx;
                let min_y = view.cy - view.ry;
                for i in 0..total {
                    let nib = hex_nibble(bytes[i >> 2]);
                    let bit = 1u8 << (i & 3);
                    let gx = (i % cols) as i32;
                    let gy = (i / cols) as i32;
                    let is_opaque = (nib & bit) != 0;
                    oracle.tiles.insert((min_x + gx, min_y + gy), is_opaque);
                }
            }
        }

        // 2. Refine occupancy from visible turfs (`rank == 0`) and dense movables (`rank == 1`).
        let self_ids = [view.mob_id, view.eye_id];
        for atom in &view.atoms {
            if self_ids.iter().flatten().any(|&id| id == atom.id) {
                continue;
            }
            let pos = (atom.x, atom.y);
            // Ensure tile is known (defaults to walkable unless marked blocked).
            let entry = oracle.tiles.entry(pos).or_insert(false);
            if *entry {
                continue;
            }
            if atom_blocks_movement(atom) {
                *entry = true;
            }
        }

        oracle
    }

    /// Explicitly mark a tile as blocked (`true`) or walkable (`false`).
    pub fn set_blocked(&mut self, x: i32, y: i32, blocked: bool) {
        self.tiles.insert((x, y), blocked);
    }

    /// Returns `true` when tile `(x, y)` is known to be blocked/impassable.
    pub fn is_blocked(&self, x: i32, y: i32) -> bool {
        self.tiles.get(&(x, y)).copied().unwrap_or(false)
    }

    /// Returns `true` when tile `(x, y)` is passable for local movement prediction.
    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        !self.is_blocked(x, y)
    }

    /// Check whether stepping from `(from_x, from_y)` by `(dx, dy)` is locally walkable.
    /// Diagonal steps require the destination to be walkable and forbid squeezing through
    /// two adjacent diagonal corner walls.
    pub fn can_step(&self, from_x: i32, from_y: i32, dx: i32, dy: i32) -> bool {
        if dx == 0 && dy == 0 {
            return false;
        }
        let nx = from_x + dx;
        let ny = from_y + dy;
        if self.is_blocked(nx, ny) {
            return false;
        }
        if dx != 0 && dy != 0 {
            // Prevent diagonal corner clipping when both cardinal neighbors are walls.
            if self.is_blocked(from_x + dx, from_y) && self.is_blocked(from_x, from_y + dy) {
                return false;
            }
        }
        true
    }

    pub fn blocked_tile_count(&self) -> usize {
        self.tiles.values().filter(|&&b| b).count()
    }
}

/// Heuristic dense-atom classifier from visible `AtomRow` metadata.
fn atom_blocks_movement(atom: &AtomRow) -> bool {
    // Ignore client.images attached to another loc and low floor-decal layers.
    if atom.loc.is_some() {
        return false;
    }
    let layer = atom.app.l.unwrap_or(2.0);
    let name_lower = atom.name.to_ascii_lowercase();
    let icon_lower = atom
        .app
        .i
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let state_lower = atom
        .app
        .s
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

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
                || name_lower.contains("vending");
            is_dense_structure
        }
        // Mobs (`rank >= 2`): generally swappable / non-blocking for smooth crowd prediction.
        _ => false,
    }
}

#[inline]
fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

/// Competitive-game client-side movement prediction & server reconciliation engine.
///
/// - Predicts local tile steps immediately on player keypress using `TileWalkability`.
/// - Retains a ring of unacknowledged `PendingMoveInput`s.
/// - Reconciles against authoritative `DecodedView` updates:
///   - Drops acknowledged inputs and replays remaining in-flight steps for zero-jitter
///     responsiveness across 0–200 ms RTT.
///   - Applies smooth exponential pixel reconciliation (`reconcile_offset_px`) on minor
///     mispredictions (`<= 3` tiles).
///   - Snaps cleanly on large teleports (`> 3` tiles) or Z-level transitions.
#[derive(Debug, Clone)]
pub struct PredictionEngine {
    pub enabled: bool,
    next_seq: u32,
    pending: VecDeque<PendingMoveInput>,
    initialized: bool,
    auth_x: i32,
    auth_y: i32,
    auth_z: Option<i32>,
    pred_x: i32,
    pred_y: i32,
    /// Visual reconciliation offset in logical pixels, exponentially decaying toward `[0, 0]`.
    reconcile_offset_px: [f32; 2],
    /// Exponential decay rate (1/seconds). Higher values settle faster.
    pub reconcile_decay_rate: f32,
    /// Dynamic expiration window (ms) for unacknowledged inputs before assuming server rejection.
    ack_timeout_ms: f64,
    walkability: TileWalkability,
    mispredictions_total: u64,
    predictions_total: u64,
    snaps_total: u64,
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
            next_seq: 1,
            pending: VecDeque::with_capacity(MAX_PENDING_INPUTS),
            initialized: false,
            auth_x: 0,
            auth_y: 0,
            auth_z: None,
            pred_x: 0,
            pred_y: 0,
            reconcile_offset_px: [0.0, 0.0],
            reconcile_decay_rate: 16.0,
            ack_timeout_ms: 350.0,
            walkability: TileWalkability::default(),
            mispredictions_total: 0,
            predictions_total: 0,
            snaps_total: 0,
        }
    }

    /// Clear all prediction state (e.g., on disconnect / reconnect).
    pub fn reset(&mut self) {
        self.pending.clear();
        self.initialized = false;
        self.auth_x = 0;
        self.auth_y = 0;
        self.auth_z = None;
        self.pred_x = 0;
        self.pred_y = 0;
        self.reconcile_offset_px = [0.0, 0.0];
        self.walkability = TileWalkability::default();
        self.mispredictions_total = 0;
        self.predictions_total = 0;
        self.snaps_total = 0;
    }

    /// Tune the unacknowledged input timeout from live measured WebSocket RTT so
    /// in-flight steps never prematurely roll back across 0–200 ms RTT.
    pub fn set_rtt_ms(&mut self, rtt_ms: f32) {
        let rtt = f64::from(rtt_ms.clamp(0.0, 1000.0));
        self.ack_timeout_ms = (rtt * 1.75 + 140.0).clamp(220.0, 850.0);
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

    pub fn predicted_tile(&self) -> (i32, i32) {
        (self.pred_x, self.pred_y)
    }

    pub fn authoritative_tile(&self) -> (i32, i32) {
        (self.auth_x, self.auth_y)
    }

    /// Current visual reconciliation error offset in logical pixels.
    pub fn reconcile_offset_px(&self) -> [f32; 2] {
        self.reconcile_offset_px
    }

    /// Total visual displacement from the authoritative server tile `(auth_x, auth_y)`
    /// to the smoothed predicted visual position, in logical pixels.
    pub fn visual_delta_from_auth_px(&self) -> [f32; 2] {
        if !self.enabled || !self.initialized {
            return [0.0, 0.0];
        }
        [
            (self.pred_x - self.auth_x) as f32 * TILE_SIZE_PX + self.reconcile_offset_px[0],
            (self.pred_y - self.auth_y) as f32 * TILE_SIZE_PX + self.reconcile_offset_px[1],
        ]
    }

    /// Smoothed predicted visual world position in logical pixels.
    pub fn visual_world_px(&self) -> [f32; 2] {
        [
            self.pred_x as f32 * TILE_SIZE_PX + self.reconcile_offset_px[0],
            self.pred_y as f32 * TILE_SIZE_PX + self.reconcile_offset_px[1],
        ]
    }

    /// Immediately predict a local movement input on keypress.
    ///
    /// Returns `Some(PendingMoveInput)` if the predicted step was walkable and enqueued,
    /// or `None` if prediction is disabled, uninitialized, `dir == 0`, or blocked by a wall.
    pub fn predict_move(&mut self, dir: u8, sent_at_ms: f64) -> Option<PendingMoveInput> {
        if !self.enabled || !self.initialized || dir == 0 {
            return None;
        }
        let (dx, dy) = dir_to_delta(dir);
        if dx == 0 && dy == 0 {
            return None;
        }
        if !self.walkability.can_step(self.pred_x, self.pred_y, dx, dy) {
            return None;
        }

        let next_x = self.pred_x + dx;
        let next_y = self.pred_y + dy;
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);

        self.pred_x = next_x;
        self.pred_y = next_y;
        self.predictions_total += 1;

        let entry = PendingMoveInput {
            seq,
            dir,
            sent_at_ms,
            predicted_x: next_x,
            predicted_y: next_y,
        };
        if self.pending.len() >= MAX_PENDING_INPUTS {
            self.pending.pop_front();
        }
        self.pending.push_back(entry);
        Some(entry)
    }

    /// Reconcile against an authoritative `DecodedView` frame from the server.
    pub fn on_authoritative_view(&mut self, view: &DecodedView, now_ms: f64) {
        self.on_authoritative_view_with_ack(view, None, now_ms);
    }

    /// Reconcile against an authoritative `DecodedView` with an optional explicit
    /// acknowledged input sequence number.
    pub fn on_authoritative_view_with_ack(
        &mut self,
        view: &DecodedView,
        ack_seq: Option<u32>,
        now_ms: f64,
    ) {
        self.walkability = TileWalkability::from_view(view);
        let (eye_x, eye_y) = authoritative_eye_coords(view);

        if !self.initialized {
            self.initialized = true;
            self.auth_x = eye_x;
            self.auth_y = eye_y;
            self.auth_z = view.cz;
            self.pred_x = eye_x;
            self.pred_y = eye_y;
            self.reconcile_offset_px = [0.0, 0.0];
            self.pending.clear();
            return;
        }

        // Z-level transition always snaps cleanly.
        if self.auth_z.is_some() && view.cz.is_some() && self.auth_z != view.cz {
            self.auth_x = eye_x;
            self.auth_y = eye_y;
            self.auth_z = view.cz;
            self.pred_x = eye_x;
            self.pred_y = eye_y;
            self.reconcile_offset_px = [0.0, 0.0];
            self.pending.clear();
            self.snaps_total += 1;
            return;
        }
        self.auth_z = view.cz;

        if !self.enabled {
            self.auth_x = eye_x;
            self.auth_y = eye_y;
            self.pred_x = eye_x;
            self.pred_y = eye_y;
            self.reconcile_offset_px = [0.0, 0.0];
            self.pending.clear();
            return;
        }

        let prev_auth = (self.auth_x, self.auth_y);
        let old_visual = self.visual_world_px();
        let old_pred = (self.pred_x, self.pred_y);

        self.auth_x = eye_x;
        self.auth_y = eye_y;

        // Explicit sequence acknowledgement path (for servers/protocols echoing input seq).
        if let Some(acked) = ack_seq {
            while let Some(front) = self.pending.front() {
                if front.seq <= acked {
                    self.pending.pop_front();
                } else {
                    break;
                }
            }
            self.replay_and_reconcile(eye_x, eye_y, old_pred, old_visual, false);
            return;
        }

        // Trajectory-matched acknowledgement path (stock DMRun servers without seq echo):
        // 1. Did the server advance onto one of our pending predicted coordinates?
        if let Some(matched_idx) = self
            .pending
            .iter()
            .position(|p| p.predicted_x == eye_x && p.predicted_y == eye_y)
        {
            for _ in 0..=matched_idx {
                self.pending.pop_front();
            }
            self.replay_and_reconcile(eye_x, eye_y, old_pred, old_visual, false);
            return;
        }

        // 2. Server stayed at previous authoritative tile (e.g. periodic tick while our
        //    latest move is still in flight across RTT): keep fresh inputs, expire timed-out ones.
        if (eye_x, eye_y) == prev_auth {
            let mut expired_any = false;
            while let Some(front) = self.pending.front() {
                if now_ms - front.sent_at_ms > self.ack_timeout_ms {
                    self.pending.pop_front();
                    expired_any = true;
                } else {
                    break;
                }
            }
            self.replay_and_reconcile(eye_x, eye_y, old_pred, old_visual, expired_any);
            return;
        }

        // 3. Server moved the player to an unexpected tile (teleport, slip, stun, pull, conveyor).
        self.pending.clear();
        self.pred_x = eye_x;
        self.pred_y = eye_y;
        self.mispredictions_total += 1;
        self.apply_visual_error(old_pred, old_visual);
    }

    fn replay_and_reconcile(
        &mut self,
        start_x: i32,
        start_y: i32,
        old_pred: (i32, i32),
        old_visual: [f32; 2],
        expired_stale: bool,
    ) {
        let mut cx = start_x;
        let mut cy = start_y;
        let mut replayed = VecDeque::with_capacity(self.pending.len());
        let mut blocked_during_replay = false;

        for mut input in self.pending.drain(..) {
            let (dx, dy) = dir_to_delta(input.dir);
            if self.walkability.can_step(cx, cy, dx, dy) {
                cx += dx;
                cy += dy;
                input.predicted_x = cx;
                input.predicted_y = cy;
                replayed.push_back(input);
            } else {
                blocked_during_replay = true;
            }
        }
        self.pending = replayed;
        self.pred_x = cx;
        self.pred_y = cy;

        if (cx, cy) != old_pred || expired_stale || blocked_during_replay {
            if (cx, cy) != old_pred {
                self.mispredictions_total += 1;
            }
            self.apply_visual_error(old_pred, old_visual);
        }
    }

    fn apply_visual_error(&mut self, old_pred: (i32, i32), old_visual: [f32; 2]) {
        let dx_tiles = (self.pred_x - old_pred.0) as f32;
        let dy_tiles = (self.pred_y - old_pred.1) as f32;
        let dist_tiles = dx_tiles.hypot(dy_tiles);

        if dist_tiles > SNAP_TELEPORT_TILES {
            // Large teleport (> 3 tiles): snap cleanly with zero rubber-band lag.
            self.reconcile_offset_px = [0.0, 0.0];
            self.snaps_total += 1;
        } else {
            // Smooth exponential reconciliation from old visual position to new target.
            let target_x = self.pred_x as f32 * TILE_SIZE_PX;
            let target_y = self.pred_y as f32 * TILE_SIZE_PX;
            self.reconcile_offset_px = [old_visual[0] - target_x, old_visual[1] - target_y];
        }
    }

    /// Advance exponential reconciliation smoothing by `dt_secs` seconds.
    pub fn tick_smoothing(&mut self, dt_secs: f32) {
        let dt = dt_secs.clamp(0.0, 0.25);
        if dt <= 0.0 {
            return;
        }
        let decay = (-self.reconcile_decay_rate.max(1.0) * dt).exp();
        self.reconcile_offset_px[0] *= decay;
        self.reconcile_offset_px[1] *= decay;
        if self.reconcile_offset_px[0].abs() < 0.05 {
            self.reconcile_offset_px[0] = 0.0;
        }
        if self.reconcile_offset_px[1].abs() < 0.05 {
            self.reconcile_offset_px[1] = 0.0;
        }
    }

    /// Snapshot live telemetry stats for the F3 Performance & Telemetry HUD.
    pub fn stats(&self) -> PredictionStats {
        PredictionStats {
            pending_inputs: self.pending.len(),
            reconcile_error_px: self.reconcile_offset_px[0].hypot(self.reconcile_offset_px[1]),
            mispredictions_total: self.mispredictions_total,
            predictions_total: self.predictions_total,
            snaps_total: self.snaps_total,
            enabled: self.enabled,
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
