use std::fmt::Write as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::appearance::{push_json_f32, push_json_str};
use crate::fast::HashMap;
use crate::interp::*;
use crate::value::*;

mod binary_wire;
mod chunk_fanout;
mod dictionary;
mod parallel;
mod proof;
mod rows;
mod tiles;

pub(in crate::world) use proof::{ObjTable, Watch};
use rows::{Budget, Handle, Placement, Rows};

const BLIND: i32 = 1;
const SEE_MOBS: i32 = 1 << 2;
const SEE_OBJS: i32 = 1 << 3;
const SEE_TURFS: i32 = 1 << 4;
const SEE_SELF: i32 = 1 << 5;
const SEE_THRU: i32 = 1 << 9;
const BLIND_OVERRIDE_MASK: i32 = SEE_MOBS | SEE_OBJS | SEE_TURFS | SEE_SELF;
const MAX_EYE_PIXEL_TILE_SHIFT: i32 = 16;
/// A scope may pan by up to two view widths. Keep the combined sight
/// radius bounded even when the view itself is large (up to radius 30).
fn eye_shift_limit(radius: i32) -> i32 {
    const MAX_SIGHT_RADIUS: i32 = 48;
    (2 * (2 * radius + 1)).min(MAX_SIGHT_RADIUS - radius).max(MAX_EYE_PIXEL_TILE_SHIFT)
}
/// Sub-tile camera shake deadzone (1/4 tile = 8 px on 32×32 tiles): ignores
/// tiny gun-recoil kicks for PVS/LOS expansion so shooting does not thrash
/// `LOS_CACHE`, churn outer-ring tiles, or clear `departing_ground`.
const EYE_PIXEL_SHIFT_DEADZONE_FRAC: f32 = 0.25;
const MAX_CLIENT_ANIM_BYTES: usize = 65_536;
pub(crate) const MAX_UNSENT_VIEWS: usize = 4;

fn byond_dir_to_deg(dir: i32) -> i16 {
    match dir {
        1 => 90,
        2 => -90,
        8 => 180,
        5 => 45,
        6 => -45,
        9 => 135,
        10 => -135,
        _ => 0,
    }
}

/// Parse DM `light_color` strings (`#RRGGBB`, `#RRGGBBAA`, `#RGB`, `#RGBA`, or common BYOND/CSS
/// named colors) without letting alpha bytes shift RGB channels.
fn parse_dm_light_color(raw: &str) -> (u8, u8, u8) {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#').or_else(|| {
        (matches!(s.len(), 3 | 4 | 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
    }) {
        let bytes = hex.as_bytes();
        let nibble = |b: u8| -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            }
        };
        if bytes.len() == 6 || bytes.len() == 8 {
            if let (Some(r0), Some(r1), Some(g0), Some(g1), Some(b0), Some(b1)) = (
                nibble(bytes[0]),
                nibble(bytes[1]),
                nibble(bytes[2]),
                nibble(bytes[3]),
                nibble(bytes[4]),
                nibble(bytes[5]),
            ) {
                return ((r0 << 4) | r1, (g0 << 4) | g1, (b0 << 4) | b1);
            }
        } else if bytes.len() == 3 || bytes.len() == 4 {
            if let (Some(r), Some(g), Some(b)) = (nibble(bytes[0]), nibble(bytes[1]), nibble(bytes[2])) {
                return (r * 17, g * 17, b * 17);
            }
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => (0, 0, 0),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "pink" => (255, 192, 203),
        "gold" => (255, 215, 0),
        "teal" => (0, 128, 128),
        "navy" => (0, 0, 128),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "silver" => (192, 192, 192),
        "gray" | "grey" => (128, 128, 128),
        _ => (255, 255, 255),
    }
}

/// Resolve volumetric cone half-angle in degrees (`180` = omnidirectional room light, no beam).
///
/// TGStation/NovaSector wall light tubes (`/obj/machinery/light`) and fireplaces set
/// `light_angle = 170` for 170-degree room hemisphere fill, NOT narrow volumetric flashlight
/// beams. Genuine flashlights/headlamps/spotlights either use `OVERLAY_LIGHT_DIRECTIONAL` (`3`) /
/// `OVERLAY_LIGHT_BEAM` (`4`) or specify a narrow `light_angle <= 130`.
fn resolve_light_cone_half_deg(light_system: i32, light_angle: f32) -> u16 {
    if matches!(light_system, 3 | 4) {
        if light_angle > 0. && light_angle <= 130. {
            (light_angle / 2.).round().clamp(12., 65.) as u16
        } else {
            38
        }
    } else if light_angle > 0. && light_angle <= 130. {
        (light_angle / 2.).round().clamp(12., 65.) as u16
    } else {
        180
    }
}

#[derive(Default)]
pub(crate) struct InputObserverSteps {
    regular_view_cost: Duration,
    tick: Option<u64>,
    steps: Vec<(ObjId, Eye, (i32, i32))>,
}

#[cfg(test)]
thread_local! {
    static TEST_EARLY_INPUT_VIEWS_ENABLED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_test_early_input_views_enabled(enabled: Option<bool>) {
    TEST_EARLY_INPUT_VIEWS_ENABLED.with(|c| c.set(enabled));
}

#[inline]
pub(crate) fn early_input_views_active() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_EARLY_INPUT_VIEWS_ENABLED.with(std::cell::Cell::get) {
        return v;
    }
    crate::settings::early_input_views_enabled()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct EyePose {
    pub(crate) eye: ObjId,
    pub(crate) mob: ObjId,
    pub(crate) center: (i32, i32, i32),
    pub(crate) step: [i32; 2],
}

#[cfg(test)]
thread_local! {
    static TEST_EARLY_DEDUP_SKIPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone)]
pub(super) struct EarlyDedupState {
    frame_tick: u64,
    mob: ObjId,
    eye: ObjId,
    center: (i32, i32, i32),
    extent: (i32, i32),
    shift: (i32, i32, i32, i32),
    eye_step: [i32; 2],
    eye_pixel: [u32; 2],
    eye_glide: u32,
    eye_rev: u32,
    mob_sight_flags: i32,
    perspective: i32,
    see_bits: u32,
    catalog: Option<std::num::NonZeroU64>,
    icon_size: (u16, u16),
    tl_bits: u32,
    pipeline: bool,
    mount: Option<ObjId>,
    viewport_opacity_rev: u64,
    level_opacity_rev: u64,
    global_light_rev: u64,
    vp_light_hash: u64,
    ack_seq: Option<u32>,
    eye_step_frac: Option<[i32; 2]>,
    had_images: bool,
    chunks: smallvec::SmallVec<[(chunk_fanout::SpatialChunkKey, u64); 9]>,
}

#[derive(Clone)]
struct EarlyClientRecord {
    attempted_tick: u64,
    sent_tick: Option<u64>,
    pose: EyePose,
    prev_delta: [i32; 2],
    dedup: Option<EarlyDedupState>,
}

/// Engine-level per-tick state for generic input-driven early view flushes.
/// Lives inside `Vm::caches` so it adds zero fields to `ClientConn`.
#[derive(Default)]
pub(crate) struct EarlyInputViews {
    /// True while `run_scheduler()` is executing due tasks so `relocate` /
    /// `step_x` / `step_y` / `client.eye` writes record moved web clients in O(1).
    pub(crate) capturing_task_moves: bool,
    /// Deduplicated list of connected web clients moved during the current task.
    moved_clients: smallvec::SmallVec<[ObjId; 8]>,
    /// Connected web clients whose `client.eye != client.mob` (e.g. AI cameras),
    /// stored as `(eye_id, client_id)`. Usually empty.
    custom_eye_clients: smallvec::SmallVec<[(ObjId, ObjId); 4]>,
    /// Per-client last early-view attempt/send record, shared between generic
    /// early input views and legacy observer early views so neither path ever
    /// emits duplicate frames on the same frame tick.
    records: HashMap<ObjId, EarlyClientRecord>,
    last_prune_tick: u64,
}

impl EarlyInputViews {
    #[inline]
    pub(crate) fn has_pending_task_moves(&self) -> bool {
        !self.moved_clients.is_empty()
    }

    #[inline]
    pub(crate) fn mark_moved(&mut self, client: ObjId) {
        if !self.moved_clients.contains(&client) {
            self.moved_clients.push(client);
        }
    }

    #[inline]
    pub(crate) fn take_moved_clients(&mut self) -> smallvec::SmallVec<[ObjId; 8]> {
        std::mem::take(&mut self.moved_clients)
    }

    #[inline]
    pub(crate) fn clear_moved_clients(&mut self) {
        self.moved_clients.clear();
    }

    #[inline]
    pub(crate) fn clear_custom_eyes(&mut self) {
        self.custom_eye_clients.clear();
    }

    #[inline]
    fn already_attempted(&self, client: ObjId, frame_tick: u64) -> bool {
        self.records.get(&client).is_some_and(|r| r.attempted_tick == frame_tick)
    }

    #[inline]
    fn record_attempted(&mut self, client: ObjId, frame_tick: u64) {
        if let Some(rec) = self.records.get_mut(&client) {
            rec.attempted_tick = frame_tick;
            rec.dedup = None;
        } else {
            self.records.insert(
                client,
                EarlyClientRecord {
                    attempted_tick: frame_tick,
                    sent_tick: None,
                    pose: EyePose { eye: ObjId(0), mob: ObjId(0), center: (0, 0, 0), step: [0, 0] },
                    prev_delta: [0, 0],
                    dedup: None,
                },
            );
        }
    }

    #[inline]
    fn record_sent(&mut self, client: ObjId, frame_tick: u64, pose: EyePose, prev_delta: [i32; 2]) {
        if let Some(rec) = self.records.get_mut(&client) {
            rec.attempted_tick = frame_tick;
            rec.sent_tick = Some(frame_tick);
            rec.pose = pose;
            rec.prev_delta = prev_delta;
        } else {
            self.records.insert(
                client,
                EarlyClientRecord {
                    attempted_tick: frame_tick,
                    sent_tick: Some(frame_tick),
                    pose,
                    prev_delta,
                    dedup: None,
                },
            );
        }
    }

    #[inline]
    fn set_dedup(&mut self, client: ObjId, dedup: Option<EarlyDedupState>) {
        if let Some(rec) = self.records.get_mut(&client) {
            rec.dedup = dedup;
        }
    }

    #[inline]
    fn dedup_state(&self, client: ObjId, frame_tick: u64) -> Option<&EarlyDedupState> {
        self.records
            .get(&client)
            .and_then(|r| r.dedup.as_ref())
            .filter(|d| d.frame_tick == frame_tick)
    }

    #[inline]
    fn carried_prev_delta(&self, client: ObjId, frame_tick: u64, pose: EyePose) -> [i32; 2] {
        self.records
            .get(&client)
            .filter(|r| r.sent_tick == Some(frame_tick) && r.pose == pose)
            .map_or([0, 0], |r| r.prev_delta)
    }

    fn prune_disconnected(&mut self, live_clients: &HashMap<ObjId, ClientConn>, frame_tick: u64) {
        if self.records.len() > live_clients.len() + 16 && self.last_prune_tick != frame_tick {
            self.last_prune_tick = frame_tick;
            self.records.retain(|id, _| live_clients.contains_key(id));
        }
    }
}

/// Optional early presentations draw from one world budget. The ordinary
/// end-of-tick view still runs for every connection, including those denied here.
#[derive(Default)]
pub(crate) struct EarlyObserverBudget {
    tick: Option<u64>,
    started: Option<Instant>,
    requests: u64,
    grants: u64,
    order: u64,
    wait_for_other_grants: u64,
    spent: Duration,
}

impl EarlyObserverBudget {
    fn admit(&mut self, tick: u64, last_grant: Option<u64>, now: Instant, allowance: Duration,
        estimate: Duration) -> Option<u64> {
        if estimate > allowance { return None; }
        if self.tick != Some(tick) {
            // When a crowd repeats in the same traversal order, recent winners
            // yield until the previous round's omitted players have had a turn.
            self.wait_for_other_grants = if self.requests > self.grants
                && self.started.is_some_and(|start| now.duration_since(start) < Duration::from_secs(1))
            {
                self.requests.saturating_sub(1)
            } else {
                0
            };
            self.tick = Some(tick);
            self.started = Some(now);
            self.requests = 0;
            self.grants = 0;
            self.spent = Duration::ZERO;
        }
        self.requests += 1;
        if self.grants >= 8 || self.spent >= allowance || self.spent + estimate > allowance
            || last_grant.is_some_and(|order| self.order.saturating_sub(order) < self.wait_for_other_grants)
        {
            return None;
        }
        self.grants += 1;
        self.order += 1;
        Some(self.order)
    }
}

#[cfg(test)]
mod early_observer_budget_tests {
    use super::*;

    #[test]
    fn a_repeated_crowd_shares_early_views_without_starving_the_last_player() {
        let mut budget = EarlyObserverBudget::default();
        let mut grants = [None; 100];
        let mut counts = [0; 100];
        let start = Instant::now();
        for tick in 0..26 {
            let now = start + Duration::from_millis(tick * 50);
            for (index, last) in grants.iter_mut().enumerate() {
                if let Some(order) = budget.admit(tick, *last, now, Duration::from_millis(1), Duration::ZERO) {
                    *last = Some(order);
                    counts[index] += 1;
                }
            }
            assert!(budget.grants <= 8);
        }
        assert_eq!(counts, [2; 100]);
    }

    #[test]
    fn measured_view_must_fit_the_remaining_tick_budget() {
        let mut budget = EarlyObserverBudget::default();
        let now = Instant::now();
        let allowance = Duration::from_millis(1);
        assert!(budget.admit(10, None, now, allowance, Duration::from_micros(700)).is_some());
        budget.spent += Duration::from_micros(740);
        assert!(budget.admit(10, None, now, allowance, Duration::from_micros(270)).is_none());
        assert!(budget.admit(10, None, now, allowance, Duration::from_micros(230)).is_some());
    }

    #[test]
    fn a_costly_view_ends_the_budget_and_an_isolated_start_gets_a_fresh_turn() {
        let mut budget = EarlyObserverBudget::default();
        let now = Instant::now();
        let allowance = Duration::from_micros(500);
        let winner = budget.admit(10, None, now, allowance, Duration::ZERO);
        assert!(winner.is_some());
        budget.spent = allowance;
        assert_eq!(budget.admit(10, None, now, allowance, Duration::ZERO), None);
        assert!(budget.admit(70, winner, now + Duration::from_secs(3), allowance, Duration::ZERO).is_some());
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Header {
    cx: i32,
    cy: i32,
    rx: i32,
    ry: i32,
    tl: u32,
    pipeline: bool,
}

struct HudWatch {
    list: std::rc::Weak<crate::value::ListCell>,
    valid: Rc<std::cell::Cell<bool>>,
    dep_lists: Vec<Rc<std::cell::Cell<bool>>>,
    interned: Vec<(ObjId, proof::Stamp)>,
    interned_epoch: std::cell::Cell<u64>,
    icon_resources: Vec<(ObjId, ResourceFile)>,
    recheck_rows: Vec<Handle>,
    dead_refs: Vec<ObjId>,
    see_min: f32,
    see_max_excl: f32,
    screen_has_images: bool,
    screen_image_candidates: Vec<(ObjId, ObjId)>,
    unattached_screen_images: Vec<(ObjId, ObjId)>,
    icon_size: (u16, u16),
    catalog: Option<std::num::NonZeroU64>,
}

enum CachedEyeSight {
    None,
    All,
    Remote {
        x: i32,
        y: i32,
        rx: i32,
        ry: i32,
        los: Option<Rc<[bool]>>,
        opaque: Option<Rc<[bool]>>,
        turf_opaque: Option<Rc<[bool]>>,
        flags: i32,
        blind: bool,
        mob: ObjId,
    },
}

impl CachedEyeSight {
    fn from_eye_sight(s: &EyeSight) -> Self {
        match s {
            EyeSight::None => Self::None,
            EyeSight::All => Self::All,
            EyeSight::Remote { x, y, rx, ry, los, opaque, turf_opaque, flags, blind, mob } => {
                Self::Remote {
                    x: *x,
                    y: *y,
                    rx: *rx,
                    ry: *ry,
                    los: los.as_ref().map(Rc::clone),
                    opaque: opaque.as_ref().map(Rc::clone),
                    turf_opaque: turf_opaque.as_ref().map(Rc::clone),
                    flags: *flags,
                    blind: *blind,
                    mob: *mob,
                }
            }
        }
    }

    fn to_eye_sight(&self) -> EyeSight {
        match self {
            Self::None => EyeSight::None,
            Self::All => EyeSight::All,
            Self::Remote { x, y, rx, ry, los, opaque, turf_opaque, flags, blind, mob } => {
                EyeSight::Remote {
                    x: *x,
                    y: *y,
                    rx: *rx,
                    ry: *ry,
                    los: los.as_ref().map(Rc::clone),
                    opaque: opaque.as_ref().map(Rc::clone),
                    turf_opaque: turf_opaque.as_ref().map(Rc::clone),
                    flags: *flags,
                    blind: *blind,
                    mob: *mob,
                }
            }
        }
    }
}

struct CachedClientLos {
    vm_id: usize,
    global_opacity_rev: std::cell::Cell<u64>,
    vp_opacity_rev: u64,
    mob: ObjId,
    eye: ObjId,
    center: (i32, i32, i32),
    los_extent: (i32, i32),
    eye_step: [i32; 2],
    prev_delta: [i32; 2],
    sight_flags: i32,
    perspective: i32,
    ray_fow: bool,
    mob_coords: Option<(i32, i32, i32)>,
    sight: CachedEyeSight,
}

impl CachedClientLos {
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn matches(
        &self,
        vm: &Vm,
        mob: ObjId,
        eye: ObjId,
        center: (i32, i32, i32),
        los_rx: i32,
        los_ry: i32,
        eye_step: [i32; 2],
        prev_delta: [i32; 2],
        sight_flags: i32,
        perspective: i32,
        ray_fow: bool,
        mob_coords: Option<(i32, i32, i32)>,
    ) -> bool {
        let (eff_step, eff_prev) = if ray_fow { (eye_step, prev_delta) } else { ([0, 0], [0, 0]) };
        if self.vm_id != (vm as *const Vm as usize)
            || self.mob != mob
            || self.eye != eye
            || self.center != center
            || self.los_extent != (los_rx, los_ry)
            || self.eye_step != eff_step
            || self.prev_delta != eff_prev
            || self.sight_flags != sight_flags
            || self.perspective != perspective
            || self.ray_fow != ray_fow
            || self.mob_coords != mob_coords
        {
            return false;
        }
        if self.global_opacity_rev.get() == vm.opacity_rev {
            return true;
        }
        match &self.sight {
            CachedEyeSight::None
            | CachedEyeSight::All
            | CachedEyeSight::Remote { los: None, .. } => {
                self.global_opacity_rev.set(vm.opacity_rev);
                true
            }
            CachedEyeSight::Remote { x, y, rx, ry, .. } => {
                let vp_op = vm.grid.viewport_opacity_rev_hash(
                    center.2,
                    *x - *rx,
                    *x + *rx,
                    *y - *ry,
                    *y + *ry,
                    vm.opacity_rev,
                );
                if vp_op == self.vp_opacity_rev {
                    self.global_opacity_rev.set(vm.opacity_rev);
                    true
                } else {
                    false
                }
            }
        }
    }
}

struct ClientImagesWatch {
    list: std::rc::Weak<crate::value::ListCell>,
    valid: Rc<std::cell::Cell<bool>>,
    entries: Vec<parallel::CachedClientImage>,
}

#[derive(Default)]
pub struct ViewSnapshot {
    header: Header,
    eye: Option<Eye>,
    client_anim: Option<String>,
    atoms: Rc<Rows>,
    omitted: Rc<HashMap<ObjId, Handle>>,
    screen_omitted: HashMap<ObjId, Handle>,
    screen: Rows,
    edge_guard: crate::fast::HashSet<ObjId>,
    sight_shade: Option<Rc<[bool]>>,
    sight_opaque: Option<Rc<[bool]>>,
    sight_turf_opaque: Option<Rc<[bool]>>,
    sight_flags: i32,
    departing_ground: HashMap<(i32, i32), (i32, i32)>,
    opacity_revision: u64,
    // Outer None means the connection has never been sent a cursor.
    last_cursor: Option<Option<String>>,
    known_appearances: dictionary::SlotTable,
    known_layers: dictionary::SlotTable,
    hud_valid: std::cell::RefCell<Option<HudWatch>>,
    hud_watch_failed: bool,
    cached_los: Option<CachedClientLos>,
    images_watch: std::cell::RefCell<Option<ClientImagesWatch>>,
    ext2: Option<std::sync::Arc<dmrun_protocol::binary_view::ViewExtras>>,
    ext2_opaque_key: Option<(i32, i32, i32, i32, i32, u64)>,
    ext2_lights_key: Option<(i32, i32, i32, i32, i32, (u16, u16), u64, u64, u64)>,
    screen_fast_icon_size: (u16, u16),
    screen_fast: Vec<(ObjId, Option<proof::Stamp>)>,
    screen_has_images: bool,
}

impl ViewSnapshot {
    pub(super) fn invalidate_los(&mut self) {
        self.cached_los = None;
    }

    fn rebuild_screen_fast(&mut self, icon_size: (u16, u16)) {
        self.hud_valid.take();
        self.hud_watch_failed = false;
        self.screen_fast_icon_size = icon_size;
        self.screen_fast.clear();
        self.screen_fast.reserve(self.screen.order.len());
        for row in &self.screen.order {
            self.screen_fast.push((row.id, row.simple_screen_stamp(icon_size)));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Eye {
    id: ObjId,
    mob: ObjId,
    z: i32,
    step: [i32; 2],
    glide: u32,
    mount: Option<ObjId>,
    pixel: [u32; 2],
}

#[inline]
fn expanded_los_extent((rx, ry): (i32, i32), (min_dx, max_dx, min_dy, max_dy): (i32, i32, i32, i32)) -> (i32, i32) {
    (rx + min_dx.abs().max(max_dx.abs()), ry + min_dy.abs().max(max_dy.abs()))
}

fn crop_centered_mask(mask: &[bool], big_rx: i32, big_ry: i32, rx: i32, ry: i32) -> Rc<[bool]> {
    let big_w = (2 * big_rx + 1) as usize;
    let small_w = (2 * rx + 1) as usize;
    let small_h = (2 * ry + 1) as usize;
    let off_x = (big_rx - rx) as usize;
    let off_y = (big_ry - ry) as usize;
    let mut out = Vec::with_capacity(small_w * small_h);
    for y in 0..small_h {
        let row = (y + off_y) * big_w + off_x;
        out.extend_from_slice(&mask[row..row + small_w]);
    }
    out.into()
}

fn push_mask_hex(out: &mut String, field: &str, bits: &[bool], invert: bool) {
    out.push_str(",\"");
    out.push_str(field);
    out.push_str("\":\"");
    for group in bits.chunks(4) {
        let bits = group.iter().enumerate().fold(0, |acc, (i, &val)| acc | (u32::from(if invert { !val } else { val }) << i));
        out.push(char::from_digit(bits, 16).unwrap());
    }
    out.push('"');
}

// Public windows share their serialized rows, but each recipient follows its own eye.
fn with_eye(packet: String, eye: Eye, time: Option<f32>, edge_guard: &crate::fast::HashSet<ObjId>, edge_forget: &[(i32, i32)], sight_shade: Option<&[bool]>, sight_opaque: Option<&[bool]>, sight_flags: i32, trace_move: Option<super::move_trace::TraceMove>) -> String {
    with_eye_anim(packet, eye, time, edge_guard, edge_forget, sight_shade, sight_opaque, None, sight_flags, trace_move, None)
}

#[allow(clippy::too_many_arguments)]
fn with_eye_anim(mut packet: String, eye: Eye, time: Option<f32>, edge_guard: &crate::fast::HashSet<ObjId>, edge_forget: &[(i32, i32)], sight_shade: Option<&[bool]>, sight_opaque: Option<&[bool]>, sight_turf_opaque: Option<&[bool]>, sight_flags: i32, trace_move: Option<super::move_trace::TraceMove>, client_anim: Option<&str>) -> String {
    packet.pop(); // closing brace of the view object
    if let Some(time) = time { write!(packet, ",\"wt\":{time}").unwrap(); }
    if let Some(mount) = eye.mount {
        packet.push_str(",\"eyeMount\":");
        push_u32(&mut packet, mount.0);
    }
    if eye.step != [0, 0] {
        packet.push_str(",\"eyeStep\":[");
        push_i32(&mut packet, eye.step[0]);
        packet.push(',');
        push_i32(&mut packet, eye.step[1]);
        packet.push(']');
    }
    let glide = f32::from_bits(eye.glide);
    if glide.is_finite() && glide != 0.0 { write!(packet, ",\"eyeGlide\":{glide}").unwrap(); }
    let px = f32::from_bits(eye.pixel[0]);
    let py = f32::from_bits(eye.pixel[1]);
    if px.is_finite() && py.is_finite() && (px != 0.0 || py != 0.0) {
        packet.push_str(",\"eyePixel\":[");
        push_json_f32(&mut packet, px);
        packet.push(',');
        push_json_f32(&mut packet, py);
        packet.push(']');
    }
    if let Some(anim) = client_anim.filter(|s| !s.is_empty()) {
        packet.push_str(",\"clientAnim\":");
        packet.push_str(anim);
    }
    if !edge_guard.is_empty() {
        let mut ids: smallvec::SmallVec<[u32; 32]> = edge_guard.iter().map(|id| id.0).collect();
        ids.sort_unstable();
        packet.push_str(",\"edgeGuard\":[");
        for (i, id) in ids.into_iter().enumerate() {
            if i != 0 { packet.push(','); }
            push_u32(&mut packet, id);
        }
        packet.push(']');
    }
    if !edge_forget.is_empty() {
        packet.push_str(",\"edgeForget\":[");
        for (i, &(x, y)) in edge_forget.iter().enumerate() {
            if i != 0 { packet.push(','); }
            packet.push('[');
            push_i32(&mut packet, x);
            packet.push(',');
            push_i32(&mut packet, y);
            packet.push(']');
        }
        packet.push(']');
    }
    if let Some(seen) = sight_shade {
        push_mask_hex(&mut packet, "sightShade", seen, true);
    }
    if let Some(opaque) = sight_opaque {
        push_mask_hex(&mut packet, "sightOpaque", opaque, false);
    }
    if let Some(turf_opaque) = sight_turf_opaque {
        push_mask_hex(&mut packet, "sightTurfOpaque", turf_opaque, false);
    }
    if sight_flags != 0 {
        packet.push_str(",\"sightFlags\":");
        push_i32(&mut packet, sight_flags);
    }
    if let Some(movement) = trace_move {
        packet.push_str(",\"moveTrace\":");
        packet.push_str(&serde_json::to_string(&movement).unwrap());
    }
    packet.push_str(",\"eyeId\":");
    push_u32(&mut packet, eye.id.0);
    packet.push_str(",\"mobId\":");
    push_u32(&mut packet, eye.mob.0);
    packet.push_str(",\"cz\":");
    push_i32(&mut packet, eye.z);
    packet.push('}');
    packet
}

impl Vm {
    /// Whether the client may name `id`, going by what it was last shown.
    pub(crate) fn view_contains(&self, client: ObjId, id: ObjId) -> bool {
        let Some(c) = self.clients.get(&client) else { return false };
        match &c.native {
            Some(native) => native.shows(id) && self.native_view_ids(client).contains(&id),
            None => c.snapshot_contains(id),
        }
    }
}

impl ClientConn {
    pub(crate) fn snapshot_contains(&self, id: ObjId) -> bool {
        self.last_snapshot.as_ref().or(self.spare_snapshot.as_ref()).is_some_and(|s| {
            (s.atoms.index.contains_key(&id) && !s.edge_guard.contains(&id)) || s.screen.index.contains_key(&id)
        })
    }
}

pub(super) struct ClientMap {
    pub eye: ObjId,
    pub extent: (i32, i32),
    pub atoms: Vec<ObjId>,
}

/// How far a spatial query reaches from its center tile to each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QueryBox {
    pub west: i32,
    pub east: i32,
    pub south: i32,
    pub north: i32,
}

impl QueryBox {
    pub(crate) const MAX_SIDE: i32 = 255;
    const MAX_TILES: i32 = 71 * 71;

    pub fn around(rx: i32, ry: i32) -> Self {
        Self { west: rx, east: rx, south: ry, north: ry }
    }

    /// An even size has its extra tile in the west and south. Too many tiles shorten the longer side.
    pub(crate) fn sized(w: i32, h: i32) -> Self {
        if w <= 0 || h <= 0 {
            return Self { west: 0, east: -1, south: 0, north: -1 };
        }
        let (mut w, mut h) = (w.min(Self::MAX_SIDE), h.min(Self::MAX_SIDE));
        if w * h > Self::MAX_TILES {
            let short = w.min(h).min(71);
            let long = Self::MAX_TILES / short;
            (w, h) = if w < h { (short, long) } else { (long, short) };
        }
        Self { west: w / 2, east: w - 1 - w / 2, south: h / 2, north: h - 1 - h / 2 }
    }

    pub fn is_empty(self) -> bool {
        self.east < 0
    }

    pub fn clipped(self, (cx, cy): (i32, i32), maxx: i32, maxy: i32) -> Self {
        Self {
            west: self.west.min(cx - 1),
            east: self.east.min(maxx - cx),
            south: self.south.min(cy - 1),
            north: self.north.min(maxy - cy),
        }
    }

    /// Offsets in the order of range() and view(): ring by ring from the center, each by x, then y.
    #[inline]
    pub fn for_each_ring(self, mut visit: impl FnMut(i32, i32)) {
        if self.east < 0 || self.north < 0 {
            return;
        }
        visit(0, 0);
        for r in 1..=self.west.max(self.east).max(self.south).max(self.north) {
            let (y0, y1) = (-r.min(self.south), r.min(self.north));
            if r <= self.west {
                for y in y0..=y1 { visit(-r, y); }
            }
            if r <= self.south || r <= self.north {
                for x in -(r - 1).min(self.west)..=(r - 1).min(self.east) {
                    if r <= self.south { visit(x, -r); }
                    if r <= self.north { visit(x, r); }
                }
            }
            if r <= self.east {
                for y in y0..=y1 { visit(r, y); }
            }
        }
    }

    /// Offsets in the order of viewers() and hearers(): by x, then y.
    pub fn for_each_column(self, mut visit: impl FnMut(i32, i32)) {
        for x in -self.west..=self.east {
            for y in -self.south..=self.north {
                visit(x, y);
            }
        }
    }
}

/// "WxH" as sscanf's `%dx%d` reads it, so anything may follow the height.
fn parse_view_size(text: &str) -> Option<(i32, i32)> {
    fn number(text: &str) -> Option<(i32, &str)> {
        let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
        let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
        let len = digits.bytes().take_while(u8::is_ascii_digit).count();
        if len == 0 {
            return None;
        }
        let (digits, rest) = digits.split_at(len);
        let n = digits.parse().unwrap_or(i32::MAX);
        Some((if text.starts_with('-') { -n } else { n }, rest))
    }
    let (w, rest) = number(text)?;
    Some((w, number(rest.strip_prefix('x')?)?.0))
}

struct LosPlan {
    w: i32,
    h: i32,
    max_cells: Vec<u16>,
    max_ends: Vec<usize>,
    sum_cells: Vec<u16>,
    sum_ends: Vec<usize>,
    neighbors: Vec<([u16; 8], u8)>,
}

impl LosPlan {
    fn new(area: QueryBox) -> Self {
        let (rx, ry) = (area.west, area.south);
        let (w, h) = (2 * rx + 1, 2 * ry + 1);
        let n = (w * h) as usize;
        let max_len = (rx.max(ry) + 1) as usize;
        let sum_len = (rx + ry + 1) as usize;
        let mut by_max = vec![Vec::new(); max_len];
        let mut by_sum = vec![Vec::new(); sum_len];
        let mut neighbors = Vec::with_capacity(n);
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = ((x - rx).abs(), (y - ry).abs());
                let cell = (y * w + x) as u16;
                if x - rx <= area.east && y - ry <= area.north {
                    by_max[dx.max(dy) as usize].push(cell);
                    by_sum[(dx + dy) as usize].push(cell);
                }
                let mut adj = [0u16; 8];
                let mut len = 0u8;
                for (a, b) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let (nx, ny) = (x + a, y + b);
                    if nx >= 0 && ny >= 0 && nx < w && ny < h {
                        adj[len as usize] = (ny * w + nx) as u16;
                        len += 1;
                    }
                }
                neighbors.push((adj, len));
            }
        }
        let mut max_cells = Vec::with_capacity(n);
        let mut max_ends = Vec::with_capacity(max_len);
        for ring in by_max {
            max_cells.extend_from_slice(&ring);
            max_ends.push(max_cells.len());
        }
        let mut sum_cells = Vec::with_capacity(n);
        let mut sum_ends = Vec::with_capacity(sum_len);
        for ring in by_sum {
            sum_cells.extend_from_slice(&ring);
            sum_ends.push(sum_cells.len());
        }
        Self { w, h, max_cells, max_ends, sum_cells, sum_ends, neighbors }
    }
}

struct LosEntry {
    rev: u64,
    clear: Box<[u8]>,
    seen: Rc<[bool]>,
}

struct VisualEntry {
    rev: u64,
    clear: Box<[u8]>,
    turf_opaque_raw: Box<[u8]>,
    seen: Rc<[bool]>,
    opaque: Option<Rc<[bool]>>,
    turf_opaque: Option<Rc<[bool]>>,
}

impl VisualEntry {
    #[inline]
    fn ensure_opaque(&mut self) -> Rc<[bool]> {
        if let Some(ref op) = self.opaque {
            return Rc::clone(op);
        }
        let op: Rc<[bool]> = super::stock_visibility::clear_to_opaque(&self.clear).into();
        self.opaque = Some(Rc::clone(&op));
        op
    }

    #[inline]
    fn ensure_turf_opaque(&mut self) -> Rc<[bool]> {
        if let Some(ref op) = self.turf_opaque {
            return Rc::clone(op);
        }
        let op: Rc<[bool]> = self.turf_opaque_raw.iter().map(|&b| b != 0).collect::<Vec<bool>>().into();
        self.turf_opaque = Some(Rc::clone(&op));
        op
    }

    // A turf wall and a closed door can have identical combined opacity
    // but only the wall can complete an inside corner in a ray view.
    fn matches_ray_grid(&self, clear: &[u8], turf_opaque: &[u8]) -> bool {
        self.clear.as_ref() == clear && self.turf_opaque_raw.as_ref() == turf_opaque
    }

    #[inline]
    fn sync_turf_opaque(&mut self, fresh: &[u8]) {
        if self.turf_opaque_raw.as_ref() != fresh {
            self.turf_opaque_raw = fresh.into();
            self.turf_opaque = None;
        }
    }
}

/// Generation-stamped dense 2D per-z-level opacity cache for overlapping viewers.
/// Avoids hashing `(x, y, z)` 20,000+ times per tick and resets in O(1).
#[derive(Default)]
struct OpacityGrid {
    gen: u32,
    width: i32,
    height: i32,
    planes: Vec<Vec<u32>>,
    sparse: HashMap<(i32, i32, i32), u8>,
    ty_opacity: Vec<(usize, bool)>,
    count: usize,
}

impl OpacityGrid {
    #[cfg(test)]
    #[inline]
    fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn reset_types(&mut self) {
        self.ty_opacity.clear();
    }

    #[inline]
    fn obj_opaque(&mut self, o: &Obj) -> bool {
        if let Some(v) = o.vars.get_own_sym(sym::OPACITY) {
            return v.truthy();
        }
        let ty = o.ty.index();
        let ptr = Rc::as_ptr(&o.vars.defaults) as usize;
        if let Some(&(cached_ptr, val)) = self.ty_opacity.get(ty) {
            if cached_ptr == ptr {
                return val;
            }
        }
        let val = o.vars.defaults.get(sym::OPACITY).is_some_and(Value::truthy);
        if self.ty_opacity.len() <= ty {
            self.ty_opacity.resize(ty + 1, (0, false));
        }
        self.ty_opacity[ty] = (ptr, val);
        val
    }

    #[inline]
    fn turf_opacity_bits(&mut self, vm: &Vm, turf: ObjId) -> u8 {
        let Some(t) = vm.obj(turf) else { return 0 };
        if self.obj_opaque(t) {
            return super::grid::OPACITY_TURF_BIT;
        }
        for c in t.contents.iter() {
            if let Some(o) = vm.obj(c) {
                if o.loc == Some(turf) && self.obj_opaque(o) {
                    return super::grid::OPACITY_MOVABLE_BIT;
                }
            }
        }
        0
    }

    fn clear(&mut self) {
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 || self.gen >= (1 << 30) {
            self.gen = 1;
            for plane in &mut self.planes {
                plane.fill(0);
            }
        }
        self.sparse.clear();
        self.count = 0;
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_rect(
        &mut self,
        vm: &Vm,
        cx: i32,
        cy: i32,
        cz: i32,
        rx: i32,
        ry: i32,
        out_clear: &mut Vec<u8>,
        out_turf_opaque: &mut Vec<u8>,
    ) {
        let (x0, x1) = (cx - rx, cx + rx);
        let (y0, y1) = (cy - ry, cy + ry);
        // Zero-pointer-chase SIMD fast path when TurfGrid SoA chunks are synced for `vm.opacity_rev`.
        if vm.grid.sample_clear_and_turf_rect_soa(cz, x0, x1, y0, y1, vm.opacity_rev, out_clear, out_turf_opaque) {
            self.count += ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize;
            return;
        }
        let max_w = vm.maxx.clamp(1, 512);
        let max_h = vm.maxy.clamp(1, 512);
        if x0 >= 1 && x1 <= max_w && y0 >= 1 && y1 <= max_h && (1..=64).contains(&cz) {
            if self.width != max_w || self.height != max_h {
                self.planes.clear();
                self.width = max_w;
                self.height = max_h;
                self.gen = self.gen.max(1);
            } else if self.gen == 0 || self.gen >= (1 << 30) {
                self.gen = 1;
            }
            let zi = cz as usize;
            if self.planes.len() <= zi {
                self.planes.resize_with(zi + 1, Vec::new);
            }
            let needed = (max_w * max_h) as usize;
            if self.planes[zi].len() != needed {
                self.planes[zi].resize(needed, 0);
            }
            let gen = self.gen;
            let w_u = max_w as usize;
            for y in y0..=y1 {
                let row_base = (y - 1) as usize * w_u;
                let mut row_slice: Option<Option<&[ObjId]>> = None;
                for x in x0..=x1 {
                    let idx = row_base + (x - 1) as usize;
                    let entry = self.planes[zi][idx];
                    let bits = if (entry >> 2) == gen {
                        (entry & 3) as u8
                    } else {
                        let r = *row_slice.get_or_insert_with(|| vm.grid.row_slice(y, cz));
                        let b = vm.grid.get_in_row(r, x, y, cz).map_or(0, |id| self.turf_opacity_bits(vm, id));
                        self.planes[zi][idx] = (gen << 2) | u32::from(b);
                        self.count += 1;
                        b
                    };
                    out_clear.push(u8::from(bits == 0));
                    out_turf_opaque.push(bits & super::grid::OPACITY_TURF_BIT);
                }
            }
            return;
        }
        for y in y0..=y1 {
            let row = vm.grid.row_slice(y, cz);
            for x in x0..=x1 {
                let bits = self.sample(vm, (x, y, cz), row);
                out_clear.push(u8::from(bits == 0));
                out_turf_opaque.push(bits & super::grid::OPACITY_TURF_BIT);
            }
        }
    }

    #[inline]
    fn sample(&mut self, vm: &Vm, pos: (i32, i32, i32), row: Option<&[ObjId]>) -> u8 {
        let (x, y, z) = pos;
        let max_w = vm.maxx.clamp(1, 512);
        let max_h = vm.maxy.clamp(1, 512);
        if x >= 1 && x <= max_w && y >= 1 && y <= max_h && (1..=64).contains(&z) {
            if self.width != max_w || self.height != max_h {
                self.planes.clear();
                self.width = max_w;
                self.height = max_h;
                self.gen = self.gen.max(1);
            } else if self.gen == 0 || self.gen >= (1 << 30) {
                self.gen = 1;
            }
            let zi = z as usize;
            if self.planes.len() <= zi {
                self.planes.resize_with(zi + 1, Vec::new);
            }
            let needed = (max_w * max_h) as usize;
            if self.planes[zi].len() != needed {
                self.planes[zi].resize(needed, 0);
            }
            let idx = ((y - 1) * max_w + (x - 1)) as usize;
            let entry = self.planes[zi][idx];
            if (entry >> 2) == self.gen {
                return (entry & 3) as u8;
            }
            let bits = vm.grid.get_in_row(row, x, y, z).map_or(0, |id| self.turf_opacity_bits(vm, id));
            self.planes[zi][idx] = (self.gen << 2) | u32::from(bits);
            self.count += 1;
            bits
        } else if let Some(&bits) = self.sparse.get(&pos) {
            bits
        } else {
            let bits = vm.grid.get_in_row(row, x, y, z).map_or(0, |id| self.turf_opacity_bits(vm, id));
            if self.sparse.len() < MAX_OPACITY_CELLS {
                self.sparse.insert(pos, bits);
                self.count += 1;
            }
            bits
        }
    }
}

struct BoundedLos<K: std::hash::Hash + Eq, V>(lru::LruCache<K, V>);
impl<K: std::hash::Hash + Eq, V> Default for BoundedLos<K, V> {
    fn default() -> Self {
        Self(lru::LruCache::new(4096.try_into().unwrap()))
    }
}
impl<K: std::hash::Hash + Eq, V> std::ops::Deref for BoundedLos<K, V> {
    type Target = lru::LruCache<K, V>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<K: std::hash::Hash + Eq, V> std::ops::DerefMut for BoundedLos<K, V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
fn append_ext2(mut packet: String, ext: Option<&dmrun_protocol::binary_view::ViewExtras>) -> String {
    if let Some(x) = ext {
        let mut fields = serde_json::Map::new();
        x.ext2_json(&mut fields);
        let tail = serde_json::Value::Object(fields).to_string();
        if tail.len() > 2 && packet.ends_with('}') {
            packet.pop();
            packet.push(',');
            packet.push_str(&tail[1..]);
        }
    }
    packet
}
fn changed_mask(a: &Option<Rc<[bool]>>, b: &Option<Rc<[bool]>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => !Rc::ptr_eq(a, b) && a != b,
        _ => a.is_some() != b.is_some(),
    }
}
/// Shares out the part of a tick native views may take once they do not all fit.
#[derive(Default)]
pub(crate) struct NativePace {
    view_us: f32,
}

impl NativePace {
    // The game's own work goes first, views take what it leaves within these shares of a tick.
    const TICK_FILL: f32 = 0.85;
    const LEAST: f32 = 0.3;
    const MOST: f32 = 0.65;

    #[cfg(test)]
    pub(crate) fn with_cost(view_us: f32) -> Self {
        Self { view_us }
    }

    fn capacity(&self, tick: Duration, spent: Duration) -> usize {
        if self.view_us <= 0.0 { return usize::MAX; }
        let share = (Self::TICK_FILL - spent.as_secs_f32() / tick.as_secs_f32()).clamp(Self::LEAST, Self::MOST);
        ((tick.as_secs_f32() * 1e6 * share / self.view_us) as usize).max(1)
    }

    fn record(&mut self, views: usize, spent: Duration) {
        if views == 0 { return; }
        let each = spent.as_secs_f32() * 1e6 / views as f32;
        self.view_us = if self.view_us == 0.0 {
            each
        } else if each > self.view_us {
            // Rise faster than decay so crowd/shuttle spikes engage pacing within a few ticks.
            self.view_us * 0.75 + each * 0.25
        } else {
            self.view_us * 0.95 + each * 0.05
        };
    }
}

fn paced(pending: usize, tick: u64) -> bool {
    match pending {
        0..=1 => true,
        2..=3 => tick % 2 == 0,
        _ => tick % 4 == 0,
    }
}

#[derive(Default)]
struct LosCache {
    plans: HashMap<(i32, i32), LosPlan>,
    clear: Vec<u8>,
    turf_opaque: Vec<u8>,
    vis2: Vec<i16>,
    vis: Vec<i16>,
    marked: Vec<u16>,
    cached_vm: usize,
    cached_rev: u64,
    results: BoundedLos<(i32, i32, i32, i32, i32), LosEntry>,
    visual_results: BoundedLos<(i32, i32, i32, i32, i32), VisualEntry>,
    ray_results: BoundedLos<(i32, i32, i32, i32, i32, i32, i32, i32, i32), VisualEntry>,
    opacity_pass: bool,
    sampled_revision: Option<u64>,
    opaque_cells: OpacityGrid,
    seen_visual: crate::fast::HashSet<(i32, i32, i32, i32, i32)>,
    seen_ray: crate::fast::HashSet<parallel::RayKey>,
    #[cfg(test)]
    disable_opacity_reuse: bool,
}

// The shared input is only terrain obstruction, never a viewer's LOS result.
const MAX_OPACITY_CELLS: usize = 16_384;

#[derive(Default)]
struct ViewScratch {
    atoms: Vec<Handle>,
    screen: Vec<Handle>,
    atom_patches: Vec<(usize, Handle)>,
    screen_patches: Vec<(usize, Handle)>,
    omitted: HashMap<ObjId, Handle>,
    screen_omitted: HashMap<ObjId, Handle>,
    fast_screen_hit: bool,
    atom_runs: String,
    screen_runs: String,
    atom_order: dmrun_protocol::binary_view::OrderUpdate,
    screen_order: dmrun_protocol::binary_view::OrderUpdate,
    changed_atoms: Vec<Handle>,
    changed_screen: Vec<Handle>,
    pose_deltas: Vec<rows::PoseDelta>,
    images: Vec<(ObjId, ObjId)>,
    vis_candidates: Vec<(ObjId, ObjId)>,
    targets: HashMap<ObjId, Option<(i32, i32, u8)>>,
    vis_image_parents: HashMap<ObjId, ObjId>,
    hidden: crate::fast::HashSet<ObjId>,
    hidden_vis: HashMap<ObjId, crate::fast::HashSet<ObjId>>,
    multi: crate::fast::HashSet<ObjId>,
    edge_guard: crate::fast::HashSet<ObjId>,
    screen_image_candidates: Vec<(ObjId, ObjId)>,
    unattached_screen_images: Vec<(ObjId, ObjId)>,
    screen_image_watch_objs: Vec<ObjId>,
    screen_image_watch_lists: Vec<crate::value::ListRef>,
    screen_roots: crate::fast::HashSet<ObjId>,
    screen_hidden: crate::fast::HashSet<ObjId>,
    screen_hidden_vis: HashMap<ObjId, crate::fast::HashSet<ObjId>>,
    screen_chain: Vec<ObjId>,
    screen_has_images: bool,
    removed_atoms: Vec<u32>,
    removed_screen: Vec<u32>,
    light_candidates: Vec<ObjId>,
    cached_lights: Vec<(ObjId, i32, i32, f32, dmrun_protocol::binary_view::VisibleLight)>,
    light_candidates_complete: bool,
    used_chunks: smallvec::SmallVec<[(chunk_fanout::SpatialChunkKey, u64); 9]>,
    used_chunks_complete: bool,
    had_perim_hits: bool,
}

impl ViewScratch {
    fn clear(&mut self) {
        self.atom_runs.clear();
        self.screen_runs.clear();
        self.atom_order = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
        self.screen_order = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
        self.atoms.clear();
        self.atom_patches.clear();
        self.omitted.clear();
        self.screen_omitted.clear();
        self.fast_screen_hit = false;
        self.screen.clear();
        self.screen_patches.clear();
        self.changed_atoms.clear();
        self.changed_screen.clear();
        self.pose_deltas.clear();
        self.images.clear();
        self.vis_candidates.clear();
        self.targets.clear();
        self.vis_image_parents.clear();
        self.hidden.clear();
        self.hidden_vis.clear();
        self.multi.clear();
        self.edge_guard.clear();
        self.screen_image_candidates.clear();
        self.unattached_screen_images.clear();
        self.screen_image_watch_objs.clear();
        self.screen_image_watch_lists.clear();
        self.screen_roots.clear();
        self.screen_hidden.clear();
        self.screen_hidden_vis.clear();
        self.screen_chain.clear();
        self.screen_has_images = false;
        self.removed_atoms.clear();
        self.removed_screen.clear();
        self.light_candidates.clear();
        self.cached_lights.clear();
        self.light_candidates_complete = false;
        self.used_chunks.clear();
        self.used_chunks_complete = false;
        self.had_perim_hits = false;
    }
}

#[derive(Clone, Copy)]
struct ViewSyms {
    vm_id: usize,
    type_tree_epoch: u32,
    buckled: Option<Sym>,
    buckled_mobs: Option<Sym>,
    mouse_pointer_icon: Option<Sym>,
    lighting_object: Option<Sym>,
    affected_turf: Option<Sym>,
    ty_vehicle_ridden: Option<dm::objtree::NodeIndex>,
    ty_mob_dead: Option<dm::objtree::NodeIndex>,
    ty_lighting_object: Option<dm::objtree::NodeIndex>,
}

impl ViewSyms {
    fn for_vm(vm: &Vm) -> Self {
        Self {
            vm_id: vm as *const Vm as usize,
            type_tree_epoch: vm.type_tree_epoch,
            buckled: vm.sym_opt("buckled"),
            buckled_mobs: vm.sym_opt("buckled_mobs"),
            mouse_pointer_icon: vm.sym_opt("mouse_pointer_icon"),
            lighting_object: vm.sym_opt("lighting_object"),
            affected_turf: vm.sym_opt("affected_turf"),
            ty_vehicle_ridden: vm.find_type("/obj/vehicle/ridden"),
            ty_mob_dead: vm.find_type("/mob/dead"),
            ty_lighting_object: vm.find_type("/atom/movable/lighting_object"),
        }
    }
}

// Clients with identical public windows can also share the ordered snapshot
// and, when their previous snapshot is identical, the exact outgoing packet.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Window {
    sight_flags: i32,
    center: (i32, i32, i32),
    extent: (i32, i32),
    see: u32,
    catalog: Option<std::num::NonZeroU64>,
}

struct Transition {
    before: Rc<Rows>,
    after: Rc<Rows>,
    omitted: Rc<HashMap<ObjId, Handle>>,
    old_header: Header,
    header: Header,
    delta_enabled: bool,
    replayable: bool,
    wire: Option<(bool, String)>,
}

// Computed during opacity/chunk preparation, before any client is encoded.
#[derive(Clone, Copy)]
struct Camera {
    mob: ObjId,
    eye: ObjId,
    center: (i32, i32, i32),
    extent: (i32, i32),
    shift: (i32, i32, i32, i32),
    public: Option<Window>,
}

#[derive(Default)]
struct ViewPhaseTimings {
    eye_sight_ns: u64,
    images_ns: u64,
    chunks_ns: u64,
    perim_ns: u64,
    screen_ns: u64,
    ext2_ns: u64,
    same_atoms: u32,
    same_screen: u32,
    ext_changed: u32,
    fast_skipped: u32,
    ext2_clients: u32,
    total_ext2_rows: u64,
}

#[inline]
fn profile_view_phases_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| crate::settings::env_var_os("DMRUN_PROFILE_VIEW_PHASES").is_some())
}

/// Pre-extracted `VisibleLight` descriptor cached per tile inside `ChunkPayload`.
#[derive(Clone)]
pub(super) struct CachedChunkLight {
    pub ly: u8,
    pub lx: u8,
    pub owner_id: ObjId,
    pub score: f32,
    pub light: dmrun_protocol::binary_view::VisibleLight,
}

#[derive(Clone, Copy)]
struct PerimShiftHit {
    ly: u8,
    lx: u8,
    obj_id: ObjId,
    dx: i16,
    dy: i16,
    inv_bits: u32,
}

#[derive(Clone, Copy)]
struct PerimObjEntry {
    birth: ObjId,
    rev: u32,
    shift: Option<(i16, i16, u32)>,
}

/// Per-chunk perimeter shifted-object cache for offscreen 1-tile viewport rings not
/// already covered by a current-pass `ChunkPayload`. Eliminates ~80 per-turf HashMap
/// lookups per moving client in favor of 4–6 O(1) chunk bitmask checks.
#[derive(Default)]
struct PerimChunkEntry {
    pass: u64,
    scanned_mask: [u16; super::grid::CHUNK_SIZE],
    shifted_mask: [u16; super::grid::CHUNK_SIZE],
    has_any_shifted: bool,
    shifts: smallvec::SmallVec<[PerimShiftHit; 4]>,
}

#[derive(Default)]
pub(crate) struct ViewPass {
    cameras: Vec<Option<Camera>>,
    commits: Vec<parallel::MainCommit<Option<crate::net::ViewStart>>>,
    jobs: Vec<parallel::Phase2Job>,
    row_buffers: Vec<parallel::RowBuffers>,
    preval_jobs: Vec<chunk_fanout::ChunkPrevalJob>,
    image_jobs: Vec<parallel::ImageFilterJob>,
    pre_filtered_images: Vec<Option<Vec<parallel::ImageFilterItem>>>,
    image_item_scratch: Vec<parallel::ImageFilterItem>,
    image_buf_pool: Vec<Vec<parallel::ImageFilterItem>>,
    budget: Rc<Budget>,
    clients: Vec<ObjId>,
    appearances: HashMap<ObjId, Option<Rc<str>>>,
    tiles: tiles::Tiles,
    chunks: chunk_fanout::ChunkFanoutCache,
    windows: HashMap<Window, u8>,
    transitions: HashMap<Window, Transition>,
    transition_bytes: usize,
    animated: crate::fast::HashSet<ObjId>,
    builder: rows::Builder,
    dictionary: dictionary::Dictionary,
    scratch: ViewScratch,
    multi_turfs: crate::fast::HashSet<ObjId>,
    multi_turf_chunks: crate::fast::HashSet<(i32, i32, i32)>,
    ty_opacity: Vec<(usize, bool)>,
    ty_default_light: Vec<(usize, bool)>,
    ty_default_pixel: Vec<(usize, bool)>,
    perim_chunks: HashMap<(i32, i32, i32, (u16, u16)), PerimChunkEntry>,
    perim_pass: u64,
    perim_objs: HashMap<ObjId, PerimObjEntry>,
    perim_objs_icon_size: (u16, u16),
    mob_dir_lights: HashMap<ObjId, smallvec::SmallVec<[ObjId; 2]>>,
    ext2_lights: Vec<(f32, dmrun_protocol::binary_view::VisibleLight)>,
    syms: Option<ViewSyms>,
    phase_timings: ViewPhaseTimings,
}

#[inline]
fn eval_obj_bool_var(o: &Obj, var: Sym, ty_cache: &mut Vec<(usize, bool)>) -> bool {
    if let Some(v) = o.vars.get_own_sym(var) {
        return v.truthy();
    }
    let ty = o.ty.index();
    let ptr = Rc::as_ptr(&o.vars.defaults) as usize;
    if let Some(&(cached_ptr, val)) = ty_cache.get(ty) {
        if cached_ptr == ptr {
            return val;
        }
    }
    let val = o.vars.defaults.get(var).is_some_and(Value::truthy);
    if ty_cache.len() <= ty {
        ty_cache.resize(ty + 1, (0, false));
    }
    ty_cache[ty] = (ptr, val);
    val
}

#[inline]
pub(super) fn eval_obj_has_light_power(o: &Obj, ty_cache: &mut Vec<(usize, bool)>) -> bool {
    if let Some(v) = o.vars.get_own_sym(sym::LIGHT_RANGE) {
        if !v.as_num().is_some_and(|r| r > 0.0) {
            return false;
        }
        return o
            .vars
            .get_sym(sym::LIGHT_POWER)
            .and_then(Value::as_num)
            .is_some_and(|p| p > 0.0);
    }
    if let Some(v) = o.vars.get_own_sym(sym::LIGHT_POWER) {
        if !v.as_num().is_some_and(|p| p > 0.0) {
            return false;
        }
        return o
            .vars
            .defaults
            .get(sym::LIGHT_RANGE)
            .and_then(Value::as_num)
            .is_some_and(|r| r > 0.0);
    }
    let ty = o.ty.index();
    let ptr = Rc::as_ptr(&o.vars.defaults) as usize;
    if let Some(&(cached_ptr, val)) = ty_cache.get(ty) {
        if cached_ptr == ptr {
            return val;
        }
    }
    let val = o
        .vars
        .defaults
        .get(sym::LIGHT_RANGE)
        .and_then(Value::as_num)
        .is_some_and(|r| r > 0.0)
        && o.vars
            .defaults
            .get(sym::LIGHT_POWER)
            .and_then(Value::as_num)
            .is_some_and(|p| p > 0.0);
    if ty_cache.len() <= ty {
        ty_cache.resize(ty + 1, (0, false));
    }
    ty_cache[ty] = (ptr, val);
    val
}

#[inline]
fn eval_obj_has_default_pixel(o: &Obj, ty_cache: &mut Vec<(usize, bool)>) -> bool {
    let ty = o.ty.index();
    let ptr = Rc::as_ptr(&o.vars.defaults) as usize;
    if let Some(&(cached_ptr, val)) = ty_cache.get(ty) {
        if cached_ptr == ptr {
            return val;
        }
    }
    let nz = |k: Sym| o.vars.defaults.get(k).and_then(Value::as_num).is_some_and(|n| n != 0.0);
    let val = nz(sym::PIXEL_X) || nz(sym::PIXEL_W) || nz(sym::PIXEL_Y) || nz(sym::PIXEL_Z);
    if ty_cache.len() <= ty {
        ty_cache.resize(ty + 1, (0, false));
    }
    ty_cache[ty] = (ptr, val);
    val
}

/// Scan drawn rows on one chunk tile `(ly, lx)` for pixel-shifted `Kind::Obj` atoms
/// that could project onto an adjacent viewport tile. Returns `true` if any shifted obj matched.
#[inline]
fn scan_rows_perim_shifts(
    vm: &Vm,
    rows: &[Handle],
    icon_size: (u16, u16),
    ty_default_pixel: &mut Vec<(usize, bool)>,
    ly: u8,
    lx: u8,
    out: &mut Vec<(u8, u8, i16, i16)>,
) -> bool {
    let iw = icon_size.0.max(1) as f32;
    let ih = icon_size.1.max(1) as f32;
    let half_w = iw * 0.5;
    let half_h = ih * 0.5;
    let before = out.len();
    for row in rows {
        let Some(obj) = vm.obj(row.id) else { continue };
        if obj.kind != Kind::Obj {
            continue;
        }
        if !obj.vars.may_have_own_pixel_shift() && !eval_obj_has_default_pixel(obj, ty_default_pixel) {
            continue;
        }
        let num = |k| obj.vars.get_sym(k).and_then(Value::as_num).unwrap_or(0.0);
        let ox = num(sym::PIXEL_X) + num(sym::PIXEL_W);
        let oy = num(sym::PIXEL_Y) + num(sym::PIXEL_Z);
        if ox.abs() < half_w && oy.abs() < half_h {
            continue;
        }
        let inv = obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
        if inv >= 101.0 {
            continue;
        }
        let dx = (ox / iw).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
        let dy = (oy / ih).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
        out.push((ly, lx, dx, dy));
    }
    out.len() > before
}

/// Extract a single `VisibleLight` descriptor from `(source, anchor)` at tile `(x, y)`.
#[inline]
pub(super) fn extract_light_from_pair(
    source: &Obj,
    anchor: &Obj,
    x: i32,
    y: i32,
    icon_size: (u16, u16),
    force_directional_only: bool,
) -> Option<(f32, dmrun_protocol::binary_view::VisibleLight)> {
    let power = source
        .vars
        .get_sym(sym::LIGHT_POWER)
        .and_then(Value::as_num)
        .unwrap_or_default();
    if power <= 0. {
        return None;
    }
    if source.vars.get_sym(sym::LIGHT_ON).is_some_and(|v| !v.truthy()) {
        return None;
    }
    let (w, height) = (icon_size.0 as f32, icon_size.1 as f32);
    let snum = |k: Sym| source.vars.get_sym(k).and_then(Value::as_num).unwrap_or_default();
    let radius = snum(sym::LIGHT_RANGE) * w;
    if radius <= 0. {
        return None;
    }
    let light_system = snum(sym::LIGHT_SYSTEM) as i32;
    let angle = snum(sym::LIGHT_ANGLE);
    let cone_half_deg = resolve_light_cone_half_deg(light_system, angle);
    if force_directional_only && cone_half_deg >= 180 {
        return None;
    }
    let (r, g, b) = match source.vars.get_sym(sym::LIGHT_COLOR) {
        Some(Value::Text(t)) => parse_dm_light_color(&t.flat()),
        _ => (255, 255, 255),
    };
    let anum = |k: Sym| anchor.vars.get_sym(k).and_then(Value::as_num).unwrap_or_default();
    let dir_deg = byond_dir_to_deg(anum(sym::DIR) as i32);
    // Keep wall-mounted fixtures (APCs, wall tubes, alarms with pixel_x/y = ±24..32)
    // on their open turf so they never land inside an adjacent opaque wall cell.
    let px = anum(sym::PIXEL_X).clamp(-w * 0.35, w * 0.35);
    let py = anum(sym::PIXEL_Y).clamp(-height * 0.35, height * 0.35);
    Some((
        power * radius,
        dmrun_protocol::binary_view::VisibleLight {
            x_px: (x as f32 - 0.5) * w + px + anum(sym::STEP_X),
            y_px: (y as f32 - 0.5) * height + py + anum(sym::STEP_Y),
            radius_px: radius,
            bulb_r: power,
            r,
            g,
            b,
            flags: 0,
            dir_deg,
            cone_half_deg,
        },
    ))
}

/// Pre-extract all `VisibleLight` descriptors (including mob-carried directional flashlights)
/// for drawn rows on a single chunk tile `(wx, wy)` at local offset `(ly, lx)`.
#[allow(clippy::too_many_arguments)]
fn extract_tile_chunk_lights(
    vm: &Vm,
    wx: i32,
    wy: i32,
    ly: u8,
    lx: u8,
    icon_size: (u16, u16),
    rows: &[Handle],
    ty_default_light: &mut Vec<(usize, bool)>,
    out: &mut Vec<CachedChunkLight>,
) {
    for row in rows {
        let Some(o) = vm.obj(row.id) else { continue };
        let self_lit = eval_obj_has_light_power(o, ty_default_light);
        let is_mob = o.kind == Kind::Mob;
        if !self_lit && !is_mob {
            continue;
        }
        if self_lit {
            if let Some((score, light)) = extract_light_from_pair(o, o, wx, wy, icon_size, false) {
                out.push(CachedChunkLight { ly, lx, owner_id: row.id, score, light });
            }
        }
        if is_mob {
            for child_id in o.contents.iter() {
                let Some(child) = vm.obj(child_id) else { continue };
                if !eval_obj_has_light_power(child, ty_default_light) {
                    continue;
                }
                if let Some((score, light)) = extract_light_from_pair(child, o, wx, wy, icon_size, true) {
                    out.push(CachedChunkLight { ly, lx, owner_id: row.id, score, light });
                }
            }
        }
    }
}

fn sync_grid_opacity_rect_raw(
    grid: &mut super::grid::TurfGrid,
    objs: &crate::interp::ObjTable,
    ty_cache: &mut Vec<(usize, bool)>,
    z: i32,
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    rev: u64,
) {
    grid.sync_rect_opacity(z, x0, x1, y0, y1, rev, |tid| {
        let Some(t) = objs.get(tid.0 as usize) else {
            return 0;
        };
        let mut bits = if eval_obj_bool_var(t, sym::OPACITY, ty_cache) {
            super::grid::OPACITY_TURF_BIT
        } else {
            0
        };
        for cid in t.contents.iter() {
            if let Some(o) = objs.get(cid.0 as usize) {
                if o.loc == Some(tid) && eval_obj_bool_var(o, sym::OPACITY, ty_cache) {
                    bits |= super::grid::OPACITY_MOVABLE_BIT;
                    break;
                }
            }
        }
        bits
    });
}

fn sync_grid_density_rect_raw(
    grid: &mut super::grid::TurfGrid,
    objs: &crate::interp::ObjTable,
    ty_cache: &mut Vec<(usize, bool)>,
    z: i32,
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
    rev: u64,
) {
    grid.sync_rect_density(z, x0, x1, y0, y1, rev, |tid| {
        let Some(t) = objs.get(tid.0 as usize) else {
            return 0;
        };
        let mut bits = if eval_obj_bool_var(t, sym::DENSITY, ty_cache) {
            super::grid::DENSITY_TURF_BIT
        } else {
            0
        };
        for cid in t.contents.iter() {
            if let Some(o) = objs.get(cid.0 as usize) {
                if eval_obj_bool_var(o, sym::DENSITY, ty_cache) {
                    bits |= super::grid::DENSITY_MOVABLE_BIT;
                    break;
                }
            }
        }
        bits
    });
}

impl ViewPass {
    #[inline]
    fn cached_syms(&mut self, vm: &Vm) -> ViewSyms {
        let vm_id = vm as *const Vm as usize;
        if let Some(s) = self.syms {
            if s.vm_id == vm_id && s.type_tree_epoch == vm.type_tree_epoch {
                return s;
            }
        }
        let s = ViewSyms::for_vm(vm);
        self.syms = Some(s);
        s
    }
}

#[inline]
fn push_u64(out: &mut String, mut n: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    // SAFETY: digits are ASCII.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..]) });
}

#[inline]
fn push_u32(out: &mut String, mut n: u32) {
    // Atom order writes hundreds of IDs per viewer. Emit two digits at
    // a time and keep all division in 32 bits.
    const PAIRS: [[u8; 2]; 100] = {
        let mut pairs = [[0; 2]; 100];
        let mut i = 0;
        while i < 100 {
            pairs[i] = [b'0' + i as u8 / 10, b'0' + i as u8 % 10];
            i += 1;
        }
        pairs
    };
    let mut buf = [0; 10];
    let mut start = buf.len();
    while n >= 100 {
        start -= 2;
        buf[start..start + 2].copy_from_slice(&PAIRS[(n % 100) as usize]);
        n /= 100;
    }
    start -= 2;
    buf[start..start + 2].copy_from_slice(&PAIRS[n as usize]);
    start += usize::from(n < 10);
    // SAFETY: every initialized pair contains ASCII digits.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[start..]) });
}

#[test]
fn decimal_ids_match_display_at_width_boundaries() {
    for n in (0..=9).flat_map(|power| {
        let v = 10u32.pow(power);
        [v - 1, v, v + 1]
    }).chain([u32::MAX]) {
        let mut text = String::new();
        push_u32(&mut text, n);
        assert_eq!(text, n.to_string());
    }
}

#[inline]
fn push_i32(out: &mut String, n: i32) {
    if n < 0 {
        out.push('-');
        push_u64(out, n.unsigned_abs() as u64);
    } else {
        push_u64(out, n as u64);
    }
}

#[derive(Default)]
struct ViewSpatialScratch {
    seen_multi: crate::fast::HashSet<ObjId>,
    areas: crate::fast::HashSet<ObjId>,
}

thread_local! {
    static LOS_CACHE: std::cell::RefCell<LosCache> = std::cell::RefCell::new(LosCache::default());
    static VIEW_SPATIAL_SCRATCH: std::cell::RefCell<ViewSpatialScratch> =
        std::cell::RefCell::new(ViewSpatialScratch::default());
}

#[inline]
fn with_view_spatial_scratch<R>(f: impl FnOnce(&mut ViewSpatialScratch) -> R) -> R {
    struct Guard<'a>(&'a mut ViewSpatialScratch);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            const MAX_CAP: usize = 4096;
            if self.0.seen_multi.capacity() > MAX_CAP {
                self.0.seen_multi = crate::fast::HashSet::default();
            } else {
                self.0.seen_multi.clear();
            }
            if self.0.areas.capacity() > MAX_CAP {
                self.0.areas = crate::fast::HashSet::default();
            } else {
                self.0.areas.clear();
            }
        }
    }
    VIEW_SPATIAL_SCRATCH.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let scoped = Guard(&mut guard);
            f(scoped.0)
        } else {
            let mut local = ViewSpatialScratch::default();
            f(&mut local)
        }
    })
}

// Browser wire value: zero is BYOND automatic glide speed; -1 disables tile interpolation.
fn wire_glide(atom: &Obj) -> f32 {
    if matches!(atom.vars.get_sym(sym::ANIMATE_MOVEMENT), Some(Value::Num(0.0))) {
        -1.0
    } else {
        atom.vars.get_sym(sym::GLIDE_SIZE).and_then(Value::as_num).unwrap_or(0.0).max(0.0)
    }
}

/// Visual description emitted by `missile(Type, Start, End)`.
pub(crate) struct MissileVisual {
    pub icon: String,
    pub icon_state: String,
    pub color: Option<String>,
    pub alpha: Option<f32>,
    pub pixel_x: f32,
    pub pixel_y: f32,
    pub layer: Option<f32>,
    pub plane: Option<f32>,
    pub dir: u8,
    pub start_id: ObjId,
    pub end_id: ObjId,
    pub source_obj: Option<ObjId>,
    pub start: (i32, i32, i32),
    pub end: (i32, i32, i32),
}

impl Vm {
    /// Emit a `missile(Type, Start, End)` projectile animation to all clients
    /// that can see either endpoint (WebSocket JSON and native BYOND 516 when
    /// an interned appearance is available).
    pub(crate) fn emit_missile(&self, spec: &MissileVisual) {
        if self.clients.is_empty() {
            return;
        }
        let mut ws_msg: Option<String> = None;
        for (&client_id, conn) in &self.clients {
            let in_view = self.view_contains(client_id, spec.start_id)
                || self.view_contains(client_id, spec.end_id)
                || self.view_window(client_id).is_some_and(|(_, _, (cx, cy, cz), (rx, ry))| {
                    cz == spec.start.2
                        && (((spec.start.0 - cx).abs() <= rx && (spec.start.1 - cy).abs() <= ry)
                            || ((spec.end.0 - cx).abs() <= rx && (spec.end.1 - cy).abs() <= ry))
                });
            if !in_view {
                continue;
            }
            if let Some(nv) = &conn.native {
                // Only emit native 0x0025 when the connection already has an
                // interned appearance ID for the projectile; otherwise cleanly
                // no-op so DreamSeeker never receives an unknown appearance ID.
                if let Some((_, _, _, app_id)) = spec.source_obj.and_then(|id| nv.movable_stat_info(id)) {
                    let (Ok(sx), Ok(sy), Ok(sz), Ok(ex), Ok(ey)) = (
                        u16::try_from(spec.start.0 - 1),
                        u16::try_from(spec.start.1 - 1),
                        u32::try_from(spec.start.2 - 1),
                        u16::try_from(spec.end.0 - 1),
                        u16::try_from(spec.end.1 - 1),
                    ) else {
                        continue;
                    };
                    let end_atom = nv
                        .movable_stat_info(spec.end_id)
                        .map(|(kind, id, _, _)| (if kind == 3 { 1 } else { 2 }, id));
                    let maxx = u64::from(self.maxx.max(1) as u32);
                    let maxy = u64::from(self.maxy.max(1) as u32);
                    let Some(turf_idx) = u64::from(sz)
                        .checked_mul(maxy)
                        .and_then(|v| v.checked_add(u64::from(sy)))
                        .and_then(|v| v.checked_mul(maxx))
                        .and_then(|v| v.checked_add(u64::from(sx)))
                        .and_then(|v| u32::try_from(v).ok())
                    else {
                        continue;
                    };
                    let pkt = crate::byond_media::MissilePacket {
                        app_id,
                        start_x: sx,
                        start_y: sy,
                        end_atom,
                        end_x: ex,
                        end_y: ey,
                        start_turf_ref: (1u32 << 24) | (turf_idx & 0x00ff_ffff),
                    };
                    conn.out.send_native(
                        crate::byond_media::MISSILE,
                        crate::byond_media::encode_missile(&pkt),
                    );
                }
                continue;
            }
            let wire = ws_msg.get_or_insert_with(|| {
                let mut payload = serde_json::json!({
                    "t": "missile",
                    "icon": spec.icon,
                    "icon_state": spec.icon_state,
                    "dir": spec.dir,
                    "sx": spec.start.0,
                    "sy": spec.start.1,
                    "sz": spec.start.2,
                    "ex": spec.end.0,
                    "ey": spec.end.1,
                    "ez": spec.end.2,
                });
                if let Some(color) = &spec.color {
                    payload["color"] = serde_json::json!(color);
                }
                if let Some(alpha) = spec.alpha {
                    payload["alpha"] = serde_json::json!(alpha);
                }
                if spec.pixel_x != 0.0 {
                    payload["px"] = serde_json::json!(spec.pixel_x);
                }
                if spec.pixel_y != 0.0 {
                    payload["py"] = serde_json::json!(spec.pixel_y);
                }
                if let Some(layer) = spec.layer {
                    payload["layer"] = serde_json::json!(layer);
                }
                if let Some(plane) = spec.plane {
                    payload["plane"] = serde_json::json!(plane);
                }
                payload.to_string()
            });
            let _ = conn.out.send(wire.clone());
        }
    }

    /// Emit `load_resource()` preload hints to browser WebSocket clients
    /// (`{t: "preload", file, keep_time}`) and native BYOND 516 clients
    /// (`kind = 255 / 0x00ff`, announcing late resources first if needed).
    pub(crate) fn emit_preload(&self, clients: &[ObjId], entries: &[(ResourceFile, i32)]) {
        if clients.is_empty() || entries.is_empty() {
            return;
        }
        for &client_id in clients {
            let Some(conn) = self.clients.get(&client_id) else {
                continue;
            };
            if conn.native.is_some() {
                let mut native_entries = Vec::with_capacity(entries.len());
                for (file, keep_time) in entries {
                    let normalized = file.normalized();
                    let path = normalized.as_ref();
                    let preloaded = if matches!(file, ResourceFile::Filesystem(_)) {
                        None
                    } else {
                        self.ext.native_resources.as_ref().and_then(|r| r.slot(path))
                    };
                    let slot = preloaded
                        .or_else(|| conn.out.generated_icon_slot(&self.rsc_root, path))
                        .or_else(|| self.ext.native_resources.as_ref().and_then(|r| r.slot(path)));
                    if let Some(slot) = slot {
                        native_entries.push(crate::byond_media::LoadResourceEntry {
                            slot,
                            keep_time: *keep_time,
                        });
                    }
                }
                if !native_entries.is_empty() {
                    conn.out.send_native(
                        crate::byond_media::LOAD_RESOURCE,
                        crate::byond_media::encode_load_resource(&native_entries),
                    );
                }
            } else {
                for (file, keep_time) in entries {
                    let normalized = file.normalized();
                    let msg = serde_json::json!({
                        "t": "preload",
                        "file": normalized.as_ref(),
                        "keep_time": keep_time,
                    });
                    let _ = conn.out.send(msg.to_string());
                }
            }
        }
    }

    pub(super) fn view_name<'a>(&'a self, id: ObjId, catalog: Option<&'a crate::i18n::Catalog>) -> std::borrow::Cow<'a, str> {
        let Some(obj) = self.obj(id) else { return "".into() };
        let name = match obj.vars.get_sym(sym::NAME) { Some(Value::Text(text)) => text.as_str(), _ => "" };
        crate::i18n::display_name(catalog, self.type_path(obj.ty), name, obj.initial_name.as_str())
    }
    /// Compute or reuse `ViewExtras` (`sight_solid_opaque` + `visible_lights`) for `ext2=1` clients.
    ///
    /// Returns `(ext2, changed)` and updates `snap.ext2`, `snap.ext2_opaque_key`, and
    /// `snap.ext2_lights_key` in place without redundant allocations or string hashing.
    #[allow(clippy::too_many_arguments)]
    fn update_view_extensions(
        &self,
        client: ObjId,
        eye: Eye,
        h: Header,
        rows: &[Handle],
        cached_lights: Option<&[(ObjId, i32, i32, f32, dmrun_protocol::binary_view::VisibleLight)]>,
        light_candidates: Option<&[ObjId]>,
        hidden: &crate::fast::HashSet<ObjId>,
        same_atoms: bool,
        snap: &mut ViewSnapshot,
        ty_default_light: &mut Vec<(usize, bool)>,
        mob_dir_lights: &mut HashMap<ObjId, smallvec::SmallVec<[ObjId; 2]>>,
        lights: &mut Vec<(f32, dmrun_protocol::binary_view::VisibleLight)>,
    ) -> (Option<std::sync::Arc<dmrun_protocol::binary_view::ViewExtras>>, bool) {
        use dmrun_protocol::binary_view::{BitMask, ViewExtras};
        let c = &self.clients[&client];
        if !c.out.ext2() {
            let changed = snap.ext2.is_some();
            snap.ext2 = None;
            snap.ext2_opaque_key = None;
            snap.ext2_lights_key = None;
            return (None, changed);
        }
        let carrier = self.eye_turf_carrier(eye.id);
        let q4 = |key| {
            carrier
                .and_then(|o| o.vars.get_sym(key))
                .and_then(Value::as_num)
                .map_or(0, |n| (n * 16.).round() as i32)
        };
        let ack_seq = c.last_input_seq;
        let eye_step_frac = Some([q4(sym::STEP_X), q4(sym::STEP_Y)]);
        let vp_op_hash = self.grid.viewport_opacity_rev_hash(
            eye.z,
            h.cx - h.rx,
            h.cx + h.rx,
            h.cy - h.ry,
            h.cy + h.ry,
            self.opacity_rev,
        );
        let global_light_rev = crate::interp::current_light_rev();
        let vp_light_hash = self.grid.viewport_light_rev_hash(
            eye.z,
            h.cx - h.rx,
            h.cx + h.rx,
            h.cy - h.ry,
            h.cy + h.ry,
        );
        let opaque_key = (h.cx, h.cy, eye.z, h.rx, h.ry, vp_op_hash);
        let lights_key = (
            h.cx,
            h.cy,
            eye.z,
            h.rx,
            h.ry,
            self.icon_size,
            vp_op_hash,
            global_light_rev,
            vp_light_hash,
        );

        // Zero-scan fast path: when visible atom rows, viewport, opacity, and light state
        // are all unchanged, reuse both `sight_solid_opaque` and `visible_lights` directly.
        if same_atoms && snap.ext2_lights_key == Some(lights_key) {
            if let Some(prev) = snap.ext2.as_ref() {
                if prev.ack_seq == ack_seq && prev.eye_step_frac == eye_step_frac {
                    return (Some(std::sync::Arc::clone(prev)), false);
                }
                let mut next = (**prev).clone();
                next.ack_seq = ack_seq;
                next.eye_step_frac = eye_step_frac;
                let arc = std::sync::Arc::new(next);
                snap.ext2 = Some(std::sync::Arc::clone(&arc));
                return (Some(arc), true);
            }
        }

        let icon_size = self.icon_size;
        lights.clear();
        if light_candidates.is_some() {
            if let Some(pre) = cached_lights {
                let has_hidden = !hidden.is_empty();
                lights.reserve(pre.len());
                for (owner_id, wx, wy, score, light) in pre {
                    if has_hidden && hidden.contains(owner_id) {
                        continue;
                    }
                    if self.grid.opacity_at((*wx, *wy, eye.z)) & super::grid::OPACITY_TURF_BIT != 0 {
                        continue;
                    }
                    lights.push((*score, light.clone()));
                }
            }
        }
        let need_visit = match light_candidates {
            Some(cands) => !cands.is_empty(),
            None => true,
        };
        if need_visit {
            let mut push_light = |source: &crate::interp::Obj,
                                  anchor: &crate::interp::Obj,
                                  x: i32,
                                  y: i32,
                                  force_directional_only: bool| {
                if let Some(entry) = extract_light_from_pair(source, anchor, x, y, icon_size, force_directional_only) {
                    lights.push(entry);
                }
            };
            let mut visit_atom = |id: ObjId| {
                let Some(o) = self.obj(id) else { return };
                let self_lit = eval_obj_has_light_power(o, ty_default_light);
                let is_mob = o.kind == Kind::Mob;
                if !self_lit && !is_mob {
                    return;
                }
                let Some((x, y, z)) = self.coords(id) else { return };
                if z != eye.z || (x - h.cx).abs() > h.rx || (y - h.cy).abs() > h.ry {
                    return;
                }
                // Skip lights embedded inside solid opaque wall turfs (keep open-floor lamps even if
                // the lamp object itself carries opacity=1).
                if self.grid.opacity_at((x, y, z)) & super::grid::OPACITY_TURF_BIT != 0 {
                    return;
                }
                if self_lit {
                    push_light(o, o, x, y, false);
                }
                // Handheld flashlights, headlamps, and worn suit lights live directly inside a visible
                // mob's `contents` and follow the mob's position & facing direction (`dir`).
                // Cache active directional light children per mob once per pass across all overlapping viewers.
                if is_mob {
                    let lit_children = mob_dir_lights.entry(id).or_insert_with(|| {
                        let mut found = smallvec::SmallVec::new();
                        for child_id in o.contents.iter() {
                            if let Some(child) = self.obj(child_id) {
                                if eval_obj_has_light_power(child, ty_default_light)
                                    && !child.vars.get_sym(sym::LIGHT_ON).is_some_and(|v| !v.truthy())
                                {
                                    let cnum = |k: Sym| {
                                        child.vars.get_sym(k).and_then(Value::as_num).unwrap_or_default()
                                    };
                                    if resolve_light_cone_half_deg(
                                        cnum(sym::LIGHT_SYSTEM) as i32,
                                        cnum(sym::LIGHT_ANGLE),
                                    ) < 180
                                    {
                                        found.push(child_id);
                                    }
                                }
                            }
                        }
                        found
                    });
                    for &child_id in lit_children.iter() {
                        if let Some(child) = self.obj(child_id) {
                            push_light(child, o, x, y, true);
                        }
                    }
                }
            };
            if let Some(cands) = light_candidates {
                let has_hidden = !hidden.is_empty();
                for &id in cands {
                    if has_hidden && hidden.contains(&id) {
                        continue;
                    }
                    visit_atom(id);
                }
            } else {
                for row in rows {
                    visit_atom(row.id);
                }
            }
        }
        lights.sort_by(|a, b| b.0.total_cmp(&a.0));
        lights.truncate(64);

        // Zero-allocation unchanged fast path when viewport opacity key matches and
        // resulting lights + ack/step metadata are identical to `snap.ext2`.
        let opaque_unchanged = snap.ext2_opaque_key == Some(opaque_key);
        if opaque_unchanged {
            if let Some(prev) = snap.ext2.as_ref() {
                if prev.ack_seq == ack_seq
                    && prev.eye_step_frac == eye_step_frac
                    && prev.sight_solid_opaque.is_some()
                    && prev.visible_lights.len() == lights.len()
                    && prev.visible_lights.iter().zip(lights.iter()).all(|(a, (_, b))| a == b)
                {
                    snap.ext2_lights_key = Some(lights_key);
                    return (Some(std::sync::Arc::clone(prev)), false);
                }
            }
        }

        // Reuse packed `sight_solid_opaque` BitMask across ticks whenever viewport & Z opacity
        // are unchanged; otherwise pack directly from `snap.sight_turf_opaque` (already sampled
        // during LOS for the exact same `(cx, cy, z, rx, ry)` viewport) or fast SoA row packing.
        let sight_solid_opaque = if opaque_unchanged {
            snap.ext2.as_ref().and_then(|e| e.sight_solid_opaque.clone())
        } else {
            None
        }
        .unwrap_or_else(|| {
            let total = ((2 * h.rx + 1) * (2 * h.ry + 1)) as usize;
            let nibbles = total.div_ceil(4) as u32;
            let mut bytes = vec![0u8; (nibbles as usize).div_ceil(2)];
            if let Some(turf_opaque) = snap
                .sight_turf_opaque
                .as_deref()
                .filter(|m| {
                    m.len() == total
                        && self.grid.rect_opacity_synced(
                            eye.z,
                            h.cx - h.rx,
                            h.cx + h.rx,
                            h.cy - h.ry,
                            h.cy + h.ry,
                            self.opacity_rev,
                        )
                })
            {
                for (byte_idx, chunk) in turf_opaque.chunks(8).enumerate() {
                    let mut b = 0u8;
                    for (bit, &v) in chunk.iter().enumerate() {
                        b |= u8::from(v) << bit;
                    }
                    bytes[byte_idx] = b;
                }
            } else {
                self.grid.pack_turf_opaque_rect(
                    eye.z,
                    h.cx - h.rx,
                    h.cx + h.rx,
                    h.cy - h.ry,
                    h.cy + h.ry,
                    &mut bytes,
                );
            }
            BitMask { nibbles, bytes }
        });

        let extra = ViewExtras {
            ack_seq,
            eye_step_frac,
            sight_solid_opaque: Some(sight_solid_opaque),
            visible_lights: lights.drain(..).map(|(_, l)| l).collect(),
            ..Default::default()
        };
        snap.ext2_opaque_key = Some(opaque_key);
        snap.ext2_lights_key = Some(lights_key);
        if snap.ext2.as_deref() == Some(&extra) {
            return (snap.ext2.clone(), false);
        }
        let arc = std::sync::Arc::new(extra);
        snap.ext2 = Some(std::sync::Arc::clone(&arc));
        (Some(arc), true)
    }

    /// A view size as half extents: 7 -> (7, 7), "19x15" -> (9, 7).
    pub fn view_extent(&self, v: &Value) -> Option<(i32, i32)> {
        let (x, y) = match v {
            Value::Num(n) => (*n as i32, *n as i32),
            Value::Text(t) => {
                let t = t.flat();
                match t.split_once(['x', 'X']) {
                    Some((w, h)) => ((w.trim().parse::<i32>().ok()? - 1) / 2, (h.trim().parse::<i32>().ok()? - 1) / 2),
                    None => {
                        let n = t.trim().parse::<i32>().ok()?;
                        (n, n)
                    }
                }
            }
            _ => return None,
        };
        Some((x.clamp(0, 30), y.clamp(0, 30)))
    }

    /// The tiles range(), view() and the like cover for a distance or a "WxH" size.
    pub fn query_box(&self, v: &Value) -> RtResult<QueryBox> {
        let (w, h) = match v {
            Value::Num(n) => {
                let d = (*n as i32).clamp(-1, QueryBox::MAX_SIDE);
                (2 * d + 1, 2 * d + 1)
            }
            Value::Text(t) => parse_view_size(&t.flat()).map_or_else(|| err("invalid view size"), Ok)?,
            _ => return err("invalid view size"),
        };
        Ok(QueryBox::sized(w, h))
    }

    /// The same for a call without a size: client.view, else world.view.
    pub fn default_query_box(&self, client: Option<ObjId>) -> QueryBox {
        let of = |id: ObjId| self.obj(id)?.vars.get_sym(sym::VIEW).and_then(|v| self.query_box(v).ok());
        client.and_then(of).or_else(|| of(self.world)).unwrap_or(QueryBox::around(5, 5))
    }

    pub fn world_view_extent(&self) -> (i32, i32) {
        self.obj(self.world).and_then(|w| w.vars.get_sym(sym::VIEW)).and_then(|v| self.view_extent(v)).unwrap_or((5, 5))
    }

    /// What a client sees: client.view, else world.view.
    pub fn client_view_extent(&self, client: ObjId) -> (i32, i32) {
        let v = self
            .obj(client)
            .and_then(|c| c.vars.get_sym(sym::VIEW))
            .filter(|v| matches!(v, Value::Text(_) | Value::Num(_)))
            .or_else(|| self.obj(self.world)?.vars.get_sym(sym::VIEW));
        if let (Some(v @ Value::Text(t)), Some(c)) = (v, self.clients.get(&client)) {
            let text = t.flat();
            let mut cache = c.extent_cache.borrow_mut();
            if let Some((key, extent)) = &*cache {
                if key.as_str() == &*text {
                    return *extent;
                }
            }
            if let Some(extent) = self.view_extent(v) {
                *cache = Some((text.to_string(), extent));
                return extent;
            }
        }
        v.and_then(|v| self.view_extent(v))
            .unwrap_or_else(|| self.world_view_extent())
    }

    pub fn atoms_in_rect(&self, center: ObjId, rx: i32, ry: i32) -> Vec<ObjId> {
        let mut positioned = Vec::new();
        self.atoms_in_rect_positioned(center, rx, ry, &mut positioned);
        positioned.into_iter().map(|(id, ..)| id).collect()
    }

    pub(super) fn atoms_in_rect_positioned(
        &self,
        center: ObjId,
        rx: i32,
        ry: i32,
        out: &mut Vec<(ObjId, i32, i32, u8)>,
    ) {
        self.atoms_in_bounds_positioned(center, -rx, rx, -ry, ry, out);
    }

    pub(super) fn atoms_in_bounds_positioned(
        &self,
        center: ObjId,
        min_dx: i32,
        max_dx: i32,
        min_dy: i32,
        max_dy: i32,
        out: &mut Vec<(ObjId, i32, i32, u8)>,
    ) {
        out.clear();
        let Some((cx, cy, cz)) = self.coords(center) else { return };
        let w = (max_dx - min_dx + 1).max(0) as usize;
        let h = (max_dy - min_dy + 1).max(0) as usize;
        let est = w.saturating_mul(h).min(4096);
        if out.capacity() < est {
            out.reserve(est - out.len());
        }
        let has_multi = !self.ext.bound_locs.is_empty();
        with_view_spatial_scratch(|scratch| {
            let seen_multi = &mut scratch.seen_multi;
            seen_multi.clear();
            for y in cy + min_dy..=cy + max_dy {
                let row = self.grid.row_slice(y, cz);
                for x in cx + min_dx..=cx + max_dx {
                    if let Some(t) = self.grid.get_in_row(row, x, y, cz) {
                        out.push((t, x, y, 0));
                        if let Some(o) = self.obj(t) {
                            for c in o.contents.iter() {
                                let (ax, ay) = if has_multi && self.ext.bound_locs.contains_key(&c) {
                                    if !seen_multi.insert(c) {
                                        continue;
                                    }
                                    self.coords(c).map_or((x, y), |(bx, by, _)| (bx, by))
                                } else {
                                    (x, y)
                                };
                                let rank = match self.obj(c).map(|co| co.kind) {
                                    Some(Kind::Turf) => 0,
                                    Some(Kind::Obj) => 1,
                                    _ => 2,
                                };
                                out.push((c, ax, ay, rank));
                            }
                        }
                    }
                }
            }
        });
    }

    /// DM view/range includes the center's immediate contents. If the center
    /// is inside a movable, the view is instead confined to that container.
    /// Whether a turf blocks sight: its own opacity or an opaque movable on it.
    #[inline]
    pub fn opaque_turf(&self, turf: ObjId) -> bool {
        self.turf_opacity_bits(turf) != 0
    }

    /// Separate turf opacity bitmask: `OPACITY_TURF_BIT` if the turf itself is opaque,
    /// else `OPACITY_MOVABLE_BIT` if an opaque movable is anchored here, else `0`.
    /// BYOND adds a multi-tile movable to every covered turf's contents for
    /// collisions and range queries, but only its loc contributes opacity.
    #[inline]
    fn turf_opacity_bits(&self, turf: ObjId) -> u8 {
        let Some(t) = self.obj(turf) else { return 0 };
        if t.vars.get_sym(sym::OPACITY).is_some_and(Value::truthy) {
            return super::grid::OPACITY_TURF_BIT;
        }
        if t.contents.iter().any(|c| {
            self.obj(c).is_some_and(|o| o.loc == Some(turf) && o.vars.get_sym(sym::OPACITY).is_some_and(Value::truthy))
        }) {
            super::grid::OPACITY_MOVABLE_BIT
        } else {
            0
        }
    }

    /// Synchronize the `TurfGrid` SoA `turf_opacity` plane for all 16×16 chunks intersecting
    /// `(x0..=x1, y0..=y1)` on `z` to the VM's current `opacity_rev`.
    #[allow(dead_code)]
    pub(crate) fn sync_turf_grid_opacity_rect(&mut self, z: i32, x0: i32, x1: i32, y0: i32, y1: i32) {
        let mut ty_cache = Vec::new();
        sync_grid_opacity_rect_raw(&mut self.grid, &self.objs, &mut ty_cache, z, x0, x1, y0, y1, self.opacity_rev);
    }

    /// Synchronize the `TurfGrid` SoA `turf_density` plane for all 16×16 chunks intersecting
    /// `(x0..=x1, y0..=y1)` on `z` to `density_rev`.
    #[allow(dead_code)]
    pub(crate) fn sync_turf_grid_density_rect(&mut self, z: i32, x0: i32, x1: i32, y0: i32, y1: i32, density_rev: u64) {
        let mut ty_cache = Vec::new();
        sync_grid_density_rect_raw(&mut self.grid, &self.objs, &mut ty_cache, z, x0, x1, y0, y1, density_rev);
    }

    fn sample_clear_rect(&self, cache: &mut LosCache, cx: i32, cy: i32, cz: i32, rx: i32, ry: i32) {
        // Sample storage spans Z levels. Only the result entries use per-Z revisions.
        let rev = self.opacity_rev;
        let LosCache { clear, turf_opaque, opacity_pass, sampled_revision, opaque_cells, .. } = cache;
        clear.clear();
        turf_opaque.clear();
        let cap = ((2 * rx + 1) * (2 * ry + 1)) as usize;
        clear.reserve(cap);
        turf_opaque.reserve(cap);
        if *opacity_pass {
            if *sampled_revision != Some(rev) {
                opaque_cells.clear();
                *sampled_revision = Some(rev);
            }
            opaque_cells.sample_rect(self, cx, cy, cz, rx, ry, clear, turf_opaque);
            return;
        }
        if self.grid.sample_clear_and_turf_rect_soa(cz, cx - rx, cx + rx, cy - ry, cy + ry, rev, clear, turf_opaque) {
            return;
        }
        for y in cy - ry..=cy + ry {
            let row = self.grid.row_slice(y, cz);
            for x in cx - rx..=cx + rx {
                let bits = self.grid.get_in_row(row, x, y, cz).map_or(0, |id| self.turf_opacity_bits(id));
                clear.push(u8::from(bits == 0));
                turf_opaque.push(bits & super::grid::OPACITY_TURF_BIT);
            }
        }
    }

    fn sync_los_cache_header(cache: &mut LosCache, vm_id: usize, rev: u64) {
        if cache.cached_vm != vm_id {
            cache.results.clear();
            cache.visual_results.clear();
            cache.ray_results.clear();
            cache.opaque_cells.clear();
            cache.opaque_cells.reset_types();
            cache.sampled_revision = None;
            cache.cached_vm = vm_id;
            cache.cached_rev = rev;
        } else if cache.cached_rev != rev {
            // Per-viewport opacity hashes validate `results`, `visual_results`, and `ray_results`
            // individually so an opacity edit in one chunk never wipes all 4,096 cached viewports.
            cache.cached_rev = rev;
        }
    }

    fn visual_line_of_sight_opt(&self, cx: i32, cy: i32, cz: i32, rx: i32, ry: i32, need_opaque: bool) -> (Rc<[bool]>, Option<Rc<[bool]>>) {
        let vm_id = self as *const Vm as usize;
        let rev = self.grid.viewport_opacity_rev_hash(cz, cx - rx, cx + rx, cy - ry, cy + ry, self.opacity_rev);
        let key = (cx, cy, cz, rx, ry);
        LOS_CACHE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let cache = &mut *guard;
            Self::sync_los_cache_header(cache, vm_id, self.opacity_rev);
            if let Some(entry) = cache.visual_results.get_mut(&key) {
                if entry.rev == rev {
                    let op = need_opaque.then(|| entry.ensure_opaque());
                    return (Rc::clone(&entry.seen), op);
                }
            }
            self.sample_clear_rect(cache, cx, cy, cz, rx, ry);
            if let Some(entry) = cache.visual_results.get_mut(&key) {
                if entry.clear.as_ref() == cache.clear.as_slice() {
                    entry.rev = rev;
                    entry.sync_turf_opaque(&cache.turf_opaque);
                    let op = need_opaque.then(|| entry.ensure_opaque());
                    return (Rc::clone(&entry.seen), op);
                }
            }
            let (seen, opaque): (Rc<[bool]>, Option<Rc<[bool]>>) = if !super::grid::any_zero_u8(&cache.clear) {
                (
                    vec![true; cache.clear.len()].into(),
                    need_opaque.then(|| vec![false; cache.clear.len()].into()),
                )
            } else {
                (
                    super::stock_visibility::visual_visibility(&cache.clear, rx, ry).into(),
                    need_opaque.then(|| super::stock_visibility::clear_to_opaque(&cache.clear).into()),
                )
            };

            let clear_box: Box<[u8]> = cache.clear.as_slice().into();
            let turf_opaque_box: Box<[u8]> = cache.turf_opaque.as_slice().into();
            let entry = VisualEntry {
                rev,
                clear: clear_box,
                turf_opaque_raw: turf_opaque_box,
                seen: Rc::clone(&seen),
                opaque: opaque.clone(),
                turf_opaque: None,
            };
            cache.visual_results.put(key, entry);
            (seen, opaque)
        })
    }

    /// The native client map uses a different occlusion rule from DM view().
    #[cfg_attr(not(test), allow(dead_code))]
    fn visual_line_of_sight(&self, cx: i32, cy: i32, cz: i32, rx: i32, ry: i32) -> (Rc<[bool]>, Rc<[bool]>) {
        let (seen, opaque) = self.visual_line_of_sight_opt(cx, cy, cz, rx, ry, true);
        (seen, opaque.unwrap())
    }

    fn visual_line_of_sight_seen(&self, cx: i32, cy: i32, cz: i32, rx: i32, ry: i32) -> Rc<[bool]> {
        self.visual_line_of_sight_opt(cx, cy, cz, rx, ry, false).0
    }

    fn ray_line_of_sight(
        &self,
        cx: i32,
        cy: i32,
        cz: i32,
        rx: i32,
        ry: i32,
        step: [i32; 2],
        prev_delta: [i32; 2],
    ) -> (Rc<[bool]>, Rc<[bool]>, Rc<[bool]>) {
        let vm_id = self as *const Vm as usize;
        let rev = self.grid.viewport_opacity_rev_hash(cz, cx - rx, cx + rx, cy - ry, cy + ry, self.opacity_rev);
        let (q_step, eff_prev, base_disk, err) =
            super::stock_visibility::quantize_ray_params(rx, ry, step, prev_delta);
        let key = (cx, cy, cz, rx, ry, q_step[0], q_step[1], eff_prev[0], eff_prev[1]);
        LOS_CACHE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let cache = &mut *guard;
            Self::sync_los_cache_header(cache, vm_id, self.opacity_rev);
            if let Some(entry) = cache.ray_results.get_mut(&key) {
                if entry.rev == rev {
                    let op = entry.ensure_opaque();
                    let top = entry.ensure_turf_opaque();
                    return (Rc::clone(&entry.seen), op, top);
                }
            }
            self.sample_clear_rect(cache, cx, cy, cz, rx, ry);
            if let Some(entry) = cache.ray_results.get_mut(&key) {
                if entry.matches_ray_grid(&cache.clear, &cache.turf_opaque) {
                    entry.rev = rev;
                    let op = entry.ensure_opaque();
                    let top = entry.ensure_turf_opaque();
                    return (Rc::clone(&entry.seen), op, top);
                }
            }
            let base_key = (cx, cy, cz, rx, ry, q_step[0], q_step[1], 0, 0);
            let prev_disks = super::stock_visibility::ray_prev_disks(
                &cache.clear,
                rx,
                ry,
                base_disk,
                err,
                eff_prev,
            );
            let base_visibility = || -> Rc<[bool]> {
                let mut seen = super::stock_visibility::ray_box_visibility_soft(&cache.clear, rx, ry, &[base_disk]);
                super::stock_visibility::retain_wall_corners(&mut seen, &cache.clear, &cache.turf_opaque, rx, ry);
                seen.into()
            };
            // Compute or reuse the stationary base mask `(..., 0, 0)` so the
            // tick after a move gets a 100% cache hit and pixel steps within the
            // same quantized bucket share the single conservative polar map.
            let (base_seen, opaque, turf_opaque) = if key != base_key {
                if let Some(entry) = cache.ray_results.get_mut(&base_key) {
                    if entry.rev == rev || entry.matches_ray_grid(&cache.clear, &cache.turf_opaque) {
                        entry.rev = rev;
                        let op = entry.ensure_opaque();
                        let top = entry.ensure_turf_opaque();
                        (Rc::clone(&entry.seen), op, top)
                    } else {
                        let op: Rc<[bool]> = super::stock_visibility::clear_to_opaque(&cache.clear).into();
                        let top: Rc<[bool]> = cache.turf_opaque.iter().map(|&b| b != 0).collect::<Vec<bool>>().into();
                        let seen = base_visibility();
                        *entry = VisualEntry {
                            rev,
                            clear: cache.clear.as_slice().into(),
                            turf_opaque_raw: cache.turf_opaque.as_slice().into(),
                            seen: Rc::clone(&seen),
                            opaque: Some(Rc::clone(&op)),
                            turf_opaque: Some(Rc::clone(&top)),
                        };
                        (seen, op, top)
                    }
                } else {
                    let op: Rc<[bool]> = super::stock_visibility::clear_to_opaque(&cache.clear).into();
                    let top: Rc<[bool]> = cache.turf_opaque.iter().map(|&b| b != 0).collect::<Vec<bool>>().into();
                    let seen = base_visibility();

                    cache.ray_results.put(
                        base_key,
                        VisualEntry {
                            rev,
                            clear: cache.clear.as_slice().into(),
                            turf_opaque_raw: cache.turf_opaque.as_slice().into(),
                            seen: Rc::clone(&seen),
                            opaque: Some(Rc::clone(&op)),
                            turf_opaque: Some(Rc::clone(&top)),
                        },
                    );
                    (seen, op, top)
                }
            } else {
                let op: Rc<[bool]> = super::stock_visibility::clear_to_opaque(&cache.clear).into();
                let top: Rc<[bool]> = cache.turf_opaque.iter().map(|&b| b != 0).collect::<Vec<bool>>().into();
                let seen = base_visibility();
                (seen, op, top)
            };
            let seen = if prev_disks.is_empty() {
                base_seen
            } else {
                let mut ext = base_seen.to_vec();
                super::stock_visibility::ray_box_visibility_soft_extend(&mut ext, &cache.clear, rx, ry, &prev_disks);
                super::stock_visibility::retain_wall_corners(&mut ext, &cache.clear, &cache.turf_opaque, rx, ry);
                ext.into()
            };

            let clear_box: Box<[u8]> = cache.clear.as_slice().into();
            let turf_opaque_box: Box<[u8]> = cache.turf_opaque.as_slice().into();
            cache.ray_results.put(
                key,
                VisualEntry {
                    rev,
                    clear: clear_box,
                    turf_opaque_raw: turf_opaque_box,
                    seen: Rc::clone(&seen),
                    opaque: Some(Rc::clone(&opaque)),
                    turf_opaque: Some(Rc::clone(&turf_opaque)),
                },
            );
            (seen, opaque, turf_opaque)
        })
    }

    /// Collect genuinely new/changed LOS visibility jobs on the main thread.
    fn collect_los_jobs(&self, pass: &ViewPass) -> Vec<parallel::LosJob> {
        let vm_id = self as *const Vm as usize;
        let pipeline = crate::appearance::render_pipeline();
        let mut jobs: Vec<parallel::LosJob> = Vec::new();

        LOS_CACHE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let cache = &mut *guard;
            Self::sync_los_cache_header(cache, vm_id, self.opacity_rev);
            let mut seen_visual = std::mem::take(&mut cache.seen_visual);
            let mut seen_ray = std::mem::take(&mut cache.seen_ray);
            seen_visual.clear();
            seen_ray.clear();
            let mut enqueue_visual = |cache: &mut LosCache, jobs: &mut Vec<parallel::LosJob>, key: (i32, i32, i32, i32, i32)| {
                let rev = self.grid.viewport_opacity_rev_hash(
                    key.2,
                    key.0 - key.3,
                    key.0 + key.3,
                    key.1 - key.4,
                    key.1 + key.4,
                    self.opacity_rev,
                );
                if let Some(entry) = cache.visual_results.get(&key) {
                    if entry.rev == rev {
                        return;
                    }
                }
                if !seen_visual.insert(key) {
                    return;
                }
                let (ox, oy, oz, rx, ry) = key;
                self.sample_clear_rect(cache, ox, oy, oz, rx, ry);
                if let Some(entry) = cache.visual_results.get_mut(&key) {
                    if entry.clear.as_ref() == cache.clear.as_slice() {
                        entry.rev = rev;
                        entry.sync_turf_opaque(&cache.turf_opaque);
                        return;
                    }
                }
                // All-clear grids (e.g. open space) need no visibility raytracing:
                // cache directly without waking Rayon.
                if !super::grid::any_zero_u8(&cache.clear) {
                    let seen: Rc<[bool]> = vec![true; cache.clear.len()].into();
                    cache.visual_results.put(
                        key,
                        VisualEntry {
                            rev,
                            clear: cache.clear.as_slice().into(),
                            turf_opaque_raw: cache.turf_opaque.as_slice().into(),
                            seen,
                            opaque: None,
                            turf_opaque: None,
                        },
                    );
                    return;
                }
                jobs.push(parallel::LosJob {
                    kind: parallel::LosJobKind::Visual(key),
                    clear: cache.clear.as_slice().into(),
                    turf_opaque_raw: cache.turf_opaque.as_slice().into(),
                    rx,
                    ry,
                    need_opaque: false,
                    seen: Vec::new(),
                    base_seen: None,
                    opaque: None,
                    turf_opaque: None,
                });
            };
            for (&client, &camera) in pass.clients.iter().zip(&pass.cameras) {
                let Some(Camera { mob, eye, center: center @ (cx, cy, z), extent: (rx, ry), shift, .. }) = camera else { continue };
                let conn = &self.clients[&client];
                let departing_rev = self.grid.level_opacity_revision(z, self.opacity_rev);
                // Pre-warm departing-ground visual LOS masks when opacity changed.
                if conn.out.edge_guard() {
                    if let Some(snap) = conn.last_snapshot.as_ref() {
                        if snap.opacity_revision != departing_rev
                            && !snap.departing_ground.is_empty()
                            && snap.eye.is_some_and(|e| e.z == z && e.id == eye && e.mob == mob)
                            && snap.header.rx == rx
                            && snap.header.ry == ry
                            && (snap.header.cx - cx).abs() <= 1
                            && (snap.header.cy - cy).abs() <= 1
                        {
                            enqueue_visual(cache, &mut jobs, (cx, cy, z, rx + 2, ry + 2));
                            for &(ocx, ocy) in snap.departing_ground.values() {
                                enqueue_visual(cache, &mut jobs, (ocx, ocy, z, rx + 2, ry + 2));
                            }
                        }
                    }
                }
                let flags = self.sight_flags(mob);
                if flags & BLIND != 0 {
                    continue;
                }
                let see_all_atoms = (flags & SEE_THRU != 0)
                    || (flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) == (SEE_MOBS | SEE_OBJS | SEE_TURFS);
                if see_all_atoms {
                    continue;
                }
                let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
                let perspective = self.client_perspective(client);
                let origin = if eye == mob || perspective & 1 != 0 { Some(center) } else { self.coords(mob) };
                let eye_step = self.eye_step(eye);
                // Pre-warm edge_guard visual LOS when the eye has a sub-tile step so
                // living/moving players never compute synchronous LOS on the main thread.
                let [sx, sy] = eye_step.map(i32::signum);
                if conn.out.edge_guard() && (sx != 0 || sy != 0) {
                    let guard_sight = eye == mob
                        || (origin == Some(center) && self.obj(eye).is_some_and(|o| o.cell_step));
                    if guard_sight {
                        enqueue_visual(cache, &mut jobs, (cx, cy, z, rx + sx.abs(), ry + sy.abs()));
                    }
                }
                let Some((ox, oy, oz)) = origin.filter(|&(x, y, oz)| oz == z && (x - cx).abs() <= 2 * los_rx && (y - cy).abs() <= 2 * los_ry) else {
                    continue;
                };
                // Perimeter wall-mount LOS `(los_rx + 1, los_ry + 1)` is evaluated lazily
                // per hit via `visual_visibility_point` only when `perim_hits` is non-empty.
                let use_ray = conn.out.sight_shade() && pipeline && self.eye_uses_ray_fow(mob, eye, perspective);
                let prev_delta = if use_ray {
                    conn.last_snapshot.as_ref().map_or([0, 0], |snap| {
                        self.effective_prev_eye_delta(client, snap, eye, mob, (cx, cy, z), eye_step)
                    })
                } else {
                    [0, 0]
                };
                let mob_coords = if eye == mob || perspective & 1 != 0 {
                    None
                } else {
                    Some((ox, oy, oz))
                };
                if conn.last_snapshot.as_ref().and_then(|s| s.cached_los.as_ref()).is_some_and(|c| {
                    c.matches(
                        self,
                        mob,
                        eye,
                        center,
                        los_rx,
                        los_ry,
                        eye_step,
                        prev_delta,
                        flags,
                        perspective,
                        use_ray,
                        mob_coords,
                    )
                }) {
                    continue;
                }
                if use_ray {
                    let rev = self.grid.viewport_opacity_rev_hash(
                        oz,
                        ox - los_rx,
                        ox + los_rx,
                        oy - los_ry,
                        oy + los_ry,
                        self.opacity_rev,
                    );
                    let (q_step, eff_prev, base_disk, err) =
                        super::stock_visibility::quantize_ray_params(los_rx, los_ry, eye_step, prev_delta);
                    let key = (ox, oy, oz, los_rx, los_ry, q_step[0], q_step[1], eff_prev[0], eff_prev[1]);
                    if let Some(entry) = cache.ray_results.get(&key) {
                        if entry.rev == rev {
                            continue;
                        }
                    }
                    if !seen_ray.insert(key) {
                        continue;
                    }
                    self.sample_clear_rect(cache, ox, oy, oz, los_rx, los_ry);
                    if let Some(entry) = cache.ray_results.get_mut(&key) {
                        if entry.matches_ray_grid(&cache.clear, &cache.turf_opaque) {
                            entry.rev = rev;
                            continue;
                        }
                    }
                    let base_key = (ox, oy, oz, los_rx, los_ry, q_step[0], q_step[1], 0, 0);
                    let prev_disks = super::stock_visibility::ray_prev_disks(
                        &cache.clear,
                        los_rx,
                        los_ry,
                        base_disk,
                        err,
                        eff_prev,
                    );
                    let cached_base = if key != base_key {
                        cache.ray_results.get_mut(&base_key).and_then(|entry| {
                            if entry.rev == rev || entry.matches_ray_grid(&cache.clear, &cache.turf_opaque) {
                                entry.rev = rev;
                                Some(entry.seen.to_vec())
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    jobs.push(parallel::LosJob {
                        kind: parallel::LosJobKind::Ray {
                            key,
                            base_key,
                            base_disk: cached_base.is_none().then_some(base_disk),
                            prev_disks,
                            cached_base,
                        },
                        clear: cache.clear.as_slice().into(),
                        turf_opaque_raw: cache.turf_opaque.as_slice().into(),
                        rx: los_rx,
                        ry: los_ry,
                        need_opaque: true,
                        seen: Vec::new(),
                        base_seen: None,
                        opaque: None,
                        turf_opaque: None,
                    });
                } else {
                    enqueue_visual(cache, &mut jobs, (ox, oy, oz, los_rx, los_ry));
                }
            }
            seen_visual.clear();
            seen_ray.clear();
            cache.seen_visual = seen_visual;
            cache.seen_ray = seen_ray;
        });
        jobs
    }

    fn commit_los_jobs(&self, jobs: Vec<parallel::LosJob>) {
        if jobs.is_empty() {
            return;
        }
        LOS_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            for job in jobs {
                let opaque_rc: Option<Rc<[bool]>> = job.opaque.map(Into::into);
                let turf_opaque_rc: Option<Rc<[bool]>> = job.turf_opaque.map(Into::into);
                match job.kind {
                    parallel::LosJobKind::Visual(key) => {
                        let rev = self.grid.viewport_opacity_rev_hash(
                            key.2,
                            key.0 - key.3,
                            key.0 + key.3,
                            key.1 - key.4,
                            key.1 + key.4,
                            self.opacity_rev,
                        );

                        cache.visual_results.put(
                            key,
                            VisualEntry {
                                rev,
                                clear: job.clear,
                                turf_opaque_raw: job.turf_opaque_raw,
                                seen: job.seen.into(),
                                opaque: opaque_rc,
                                turf_opaque: turf_opaque_rc,
                            },
                        );
                    }
                    parallel::LosJobKind::Ray { key, base_key, .. } => {
                        let rev = self.grid.viewport_opacity_rev_hash(
                            key.2,
                            key.0 - key.3,
                            key.0 + key.3,
                            key.1 - key.4,
                            key.1 + key.4,
                            self.opacity_rev,
                        );

                        if let Some(base_seen) = job.base_seen {
                            cache.ray_results.put(
                                base_key,
                                VisualEntry {
                                    rev,
                                    clear: job.clear.clone(),
                                    turf_opaque_raw: job.turf_opaque_raw.clone(),
                                    seen: base_seen.into(),
                                    opaque: opaque_rc.clone(),
                                    turf_opaque: turf_opaque_rc.clone(),
                                },
                            );
                        }
                        cache.ray_results.put(
                            key,
                            VisualEntry {
                                rev,
                                clear: job.clear,
                                turf_opaque_raw: job.turf_opaque_raw,
                                seen: job.seen.into(),
                                opaque: opaque_rc,
                                turf_opaque: turf_opaque_rc,
                            },
                        );
                    }
                }
            }
        });
    }

    /// Pre-Phase helper used by tests to pre-warm LOS misses in parallel.
    #[cfg(test)]
    fn precompute_los_parallel(&self, pool: &rayon::ThreadPool, pass: &ViewPass) {
        let mut jobs = self.collect_los_jobs(pass);
        if jobs.is_empty() {
            return;
        }
        parallel::run_los_jobs(pool, &mut jobs);
        self.commit_los_jobs(jobs);
    }

    /// Unified parallel Pre-Phase: executes LOS misses, cross-pass 16×16 chunk witness
    /// validation + dirty-tile discovery, and `client.images` spatial pre-filtering
    /// concurrently across `pool` in a single `pool.install` while `Vm` stays read-only.
    fn run_parallel_prephase(&self, pool: &rayon::ThreadPool, pass: &mut ViewPass) {
        let mut los_jobs = self.collect_los_jobs(pass);
        if chunk_fanout::chunk_fanout_enabled() {
            pass.chunks.collect_preval_jobs(&pass.multi_turf_chunks, &mut pass.preval_jobs);
        } else {
            pass.preval_jobs.clear();
        }

        for slot in pass.pre_filtered_images.drain(..) {
            if let Some(mut buf) = slot {
                buf.clear();
                pass.image_buf_pool.push(buf);
            }
        }
        pass.pre_filtered_images.resize_with(pass.clients.len(), || None);
        pass.image_jobs.clear();
        let has_multi_world = !pass.multi_turfs.is_empty();
        for (client_idx, (&client, &camera)) in pass.clients.iter().zip(&pass.cameras).enumerate() {
            let Some(Camera {
                center: (cx, cy, z),
                extent: (rx, ry),
                shift: (min_dx, max_dx, min_dy, max_dy),
                ..
            }) = camera
            else {
                continue;
            };
            let Some(conn) = self.clients.get(&client) else { continue };
            if conn.native.is_some() || conn.force_full {
                continue;
            }
            let Some(snap) = conn.last_snapshot.as_ref() else { continue };
            let Some(Value::List(list)) = self.obj(client).and_then(|o| o.vars.get_sym(sym::IMAGES)) else {
                continue;
            };
            let watch_ref = snap.images_watch.borrow();
            let Some(watch) = watch_ref.as_ref() else { continue };
            if !watch.valid.get()
                || watch.list.strong_count() == 0
                || watch.list.as_ptr() != Rc::as_ptr(list)
                || watch.entries.is_empty()
            {
                continue;
            }
            let reuse_buf = pass.image_buf_pool.pop().unwrap_or_default();
            pass.image_jobs.push(parallel::ImageFilterJob::new(
                client_idx,
                &watch.entries,
                z,
                cx - rx + min_dx,
                cx + rx + max_dx,
                cy - ry + min_dy,
                cy + ry + max_dy,
                has_multi_world,
                reuse_buf,
            ));
        }

        if !los_jobs.is_empty() || !pass.preval_jobs.is_empty() || !pass.image_jobs.is_empty() {
            // SAFETY: `self`, `pass.multi_turfs`, `pass.chunks`, and `self.clients[*].last_snapshot`
            // remain live and completely immutable for the synchronous duration of `run_prephase_jobs`.
            unsafe {
                parallel::run_prephase_jobs(
                    pool,
                    self,
                    &pass.multi_turfs,
                    &mut los_jobs,
                    &mut pass.preval_jobs,
                    &mut pass.image_jobs,
                );
            }
        }

        self.commit_los_jobs(los_jobs);
        if !pass.preval_jobs.is_empty() {
            pass.chunks.apply_preval_jobs(&pass.preval_jobs);
            pass.preval_jobs.clear();
        }
        for job in pass.image_jobs.drain(..) {
            pass.pre_filtered_images[job.client_idx] = Some(job.items);
        }
    }

    /// BYOND's line of sight over the tiles within rx, ry of (cx, cy, cz), as
    /// Lummox JR described view() (BYOND forum post 2130277): a diagonal
    /// shadow pass by max(dx,dy), a straight shadow pass by dx+dy, then opaque
    /// tiles between visible ones (walls and corners) become visible.
    /// Lighting is not modeled: every tile counts as lit. Row-major from
    /// the southwest corner, as wide and high as if the box was symmetric. tests/diff/view_los.dme.
    pub fn line_of_sight(&self, cx: i32, cy: i32, cz: i32, area: QueryBox) -> Rc<[bool]> {
        let (rx, ry) = (area.west, area.south);
        let (w, h) = (2 * rx + 1, 2 * ry + 1);
        let n = (w * h) as usize;
        let vm_id = self as *const Vm as usize;
        let rev = self.opacity_rev;
        let vp_rev = self.grid.viewport_opacity_rev_hash(cz, cx - rx, cx + rx, cy - ry, cy + ry, rev);
        let size = (area.west + area.east + 1, area.south + area.north + 1);
        let key = (cx, cy, cz, size.0, size.1);
        LOS_CACHE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let cache = &mut *guard;
            Self::sync_los_cache_header(cache, vm_id, rev);
            if let Some(entry) = cache.results.get_mut(&key) {
                if entry.rev == vp_rev {
                    return Rc::clone(&entry.seen);
                }
            }
            cache.clear.clear();
            if !self.grid.sample_clear_rect_soa(cz, cx - rx, cx + rx, cy - ry, cy + ry, rev, &mut cache.clear) {
                cache.clear.resize(n, 1);
                for y in 0..h {
                    let wy = cy - ry + y;
                    let row_slice = self.grid.row_slice(wy, cz);
                    let row = (y * w) as usize;
                    for x in 0..w {
                        if let Some(t) = self.grid.get_in_row(row_slice, cx - rx + x, wy, cz) {
                            if self.opaque_turf(t) {
                                cache.clear[row + x as usize] = 0;
                            }
                        }
                    }
                }
            }
            if let Some(entry) = cache.results.get_mut(&key) {
                if entry.clear.as_ref() == cache.clear.as_slice() {
                    entry.rev = vp_rev;
                    return Rc::clone(&entry.seen);
                }
            }
            if !super::grid::any_zero_u8(&cache.clear) {
                let out: Rc<[bool]> = if area.is_empty() {
                    vec![false; n].into()
                } else if area.west == area.east && area.south == area.north {
                    vec![true; n].into()
                } else {
                    let mut mask = vec![false; n];
                    for y in 0..h {
                        if y - ry > area.north {
                            continue;
                        }
                        let row = (y * w) as usize;
                        let x_end = (area.east + rx + 1).min(w).max(0) as usize;
                        mask[row..row + x_end].fill(true);
                    }
                    mask.into()
                };
                let clear_box: Box<[u8]> = cache.clear.as_slice().into();
                cache.results.put(key, LosEntry { rev: vp_rev, clear: clear_box, seen: Rc::clone(&out) });
                return out;
            }
            cache.vis2.clear();
            cache.vis2.resize(n, 0);
            cache.vis.clear();
            cache.vis.resize(n, 0);
            cache.marked.clear();
            cache.plans.entry(size).or_insert_with(|| LosPlan::new(area));

            let LosCache { plans, clear, vis2, vis, marked, .. } = &mut *cache;
            let plan = &plans[&size];
            let (pw, ph) = (plan.w, plan.h);
            let idx = |x: i32, y: i32| (y * pw + x) as usize;

            // Diagonal shadows: vis2 is the ring number reached, -1 for an opaque tile.
            let mut start = plan.max_ends[0];
            for (d, &end) in plan.max_ends.iter().enumerate().skip(1) {
                let prev = (d - 1) as i16;
                for &cell_idx in &plan.max_cells[start..end] {
                    let i = cell_idx as usize;
                    let (adj, len) = &plan.neighbors[i];
                    if adj[..*len as usize].iter().any(|&a| vis2[a as usize] == prev) {
                        vis2[i] = if clear[i] != 0 { d as i16 } else { -1 };
                    }
                }
                start = end;
            }
            // Straight shadows, limited to what the diagonal pass reached.
            let mut start = plan.sum_ends[0];
            for (d, &end) in plan.sum_ends.iter().enumerate().skip(1) {
                let prev = (d - 1) as i16;
                for &cell_idx in &plan.sum_cells[start..end] {
                    let i = cell_idx as usize;
                    let (adj, len) = &plan.neighbors[i];
                    if adj[..*len as usize].iter().any(|&a| vis[a as usize] == prev) {
                        if clear[i] == 0 {
                            vis[i] = -1;
                        } else if vis2[i] != 0 {
                            vis[i] = d as i16;
                        }
                    }
                }
                start = end;
            }
            if !area.is_empty() {
                vis[idx(rx, ry)] = 1;
            }
            // Opaque tiles between seen ones: walls (both sides seen) and corners.
            let g = |x: i32, y: i32| x >= 0 && y >= 0 && x < pw && y < ph && vis[idx(x, y)] != 0;
            let opaque = |x: i32, y: i32| x >= 0 && y >= 0 && x < pw && y < ph && clear[idx(x, y)] == 0;
            for y in 0..ph {
                for x in 0..pw {
                    let i = idx(x, y);
                    if clear[i] != 0 || vis[i] != 0 {
                        continue;
                    }
                    let wall = (g(x + 1, y) && g(x - 1, y)) || (g(x, y + 1) && g(x, y - 1));
                    let corner = [(-1, -1), (-1, 1), (1, -1), (1, 1)].iter().any(|&(a, b)| {
                        g(x + a, y + b) && g(x + a, y) && g(x, y + b) && opaque(x + a, y) && opaque(x, y + b) && !opaque(x + a, y + b)
                    });
                    if wall || corner {
                        marked.push(i as u16);
                    }
                }
            }
            for &i in marked.iter() {
                vis[i as usize] = -1;
            }
            let out: Rc<[bool]> = vis.iter().map(|&v| v != 0).collect::<Vec<bool>>().into();
            let clear_box: Box<[u8]> = cache.clear.as_slice().into();
            cache.results.put(key, LosEntry { rev: vp_rev, clear: clear_box, seen: Rc::clone(&out) });
            out
        })
    }

    /// view()/range() contents: `los` limits turfs to the line of sight
    /// (view, viewers, hearers), as opposed to range().
    pub fn atoms_in_view(&self, center: ObjId, area: QueryBox, by_column: bool, exclude_center: bool, los: bool) -> Vec<ObjId> {
        self.atoms_in_view_with_contents(center, area, by_column, exclude_center, los, true)
    }

    pub(crate) fn atoms_in_view_with_contents(
        &self,
        center: ObjId,
        area: QueryBox,
        by_column: bool,
        exclude_center: bool,
        los: bool,
        include_contents: bool,
    ) -> Vec<ObjId> {
        let Some(origin) = self.obj(center) else { return Vec::new() };
        if origin.kind == Kind::Area {
            if !include_contents {
                return Vec::new();
            }
            let mut out = Vec::with_capacity(origin.contents.len() + 1);
            out.push(center);
            out.extend(self.atom_contents(center));
            return out;
        }
        let mut out = Vec::new();
        if include_contents && !exclude_center && origin.kind != Kind::Turf {
            origin.contents.extend_into(&mut out);
        }
        let loc = origin.loc;
        if origin.kind != Kind::Turf && loc.and_then(|id| self.obj(id)).is_some_and(|obj| obj.kind != Kind::Turf) {
            let parent = loc.unwrap();
            out.push(parent);
            if let Some(obj) = self.obj(parent) {
                out.extend(obj.contents.iter().filter(|id| !exclude_center || *id != center));
            }
            return out;
        }
        let Some((cx, cy, cz)) = self.coords(center) else {
            if include_contents && !exclude_center { out.push(center); }
            return out;
        };
        // The west and south sides are never the shorter ones.
        let (rx, ry) = (area.west, area.south);
        // A mob's sight flags: SEE_THRU ignores opacity; SEE_TURFS/OBJS/MOBS see those anyway.
        let sight = self.obj(center).filter(|o| o.kind == Kind::Mob).and_then(|o| o.vars.get_sym(sym::SIGHT)).and_then(Value::as_num).unwrap_or(0.0) as i32;
        let (see_turfs, see_objs, see_mobs, see_thru) = (sight & SEE_TURFS != 0, sight & 8 != 0, sight & 4 != 0, sight & SEE_THRU != 0);
        let seen = if los && !see_thru { Some(self.line_of_sight(cx, cy, cz, area)) } else { None };
        let in_sight = |x: i32, y: i32| seen.as_ref().is_none_or(|s| s[((y - cy + ry) * (2 * rx + 1) + (x - cx + rx)) as usize]);
        let has_multi = !self.ext.bound_locs.is_empty();
        let tiles = area.clipped((cx, cy), self.maxx, self.maxy);
        let w = (tiles.west + tiles.east + 1).max(0) as usize;
        let h = (tiles.south + tiles.north + 1).max(0) as usize;
        out.reserve((w.saturating_mul(h) + 16).min(4096));
        with_view_spatial_scratch(|scratch| {
            let ViewSpatialScratch { seen_multi, areas } = scratch;
            seen_multi.clear();
            areas.clear();
            let mut last_area: Option<ObjId> = None;
            let mut add_turf = |x: i32, y: i32| {
                if !in_sight(x, y) {
                    // Out of sight: only what the mob's sight flags reveal.
                    if let Some(&turf) = self.grid.get(&(x, y, cz)).filter(|_| see_turfs || see_objs || see_mobs) {
                        if see_turfs { out.push(turf); }
                        if let Some(obj) = self.obj(turf) {
                            if !has_multi {
                                out.extend(obj.contents.iter().filter(|id| {
                                    (!exclude_center || *id != center) && self.obj(*id).is_some_and(|o| (see_objs && o.kind == Kind::Obj) || (see_mobs && o.kind == Kind::Mob))
                                }));
                            } else {
                                out.extend(obj.contents.iter().filter(|id| {
                                    (!exclude_center || *id != center)
                                        && (!self.ext.bound_locs.contains_key(id) || seen_multi.insert(*id))
                                        && self.obj(*id).is_some_and(|o| (see_objs && o.kind == Kind::Obj) || (see_mobs && o.kind == Kind::Mob))
                                }));
                            }
                        }
                    }
                    return;
                }
                if let Some(turf) = self.grid.get(&(x, y, cz)).copied() {
                    if exclude_center && turf == center { return; }
                    out.push(turf);
                    if let Some(obj) = self.obj(turf) {
                        if let Some(area) = obj.loc {
                            if last_area != Some(area) {
                                last_area = Some(area);
                                if areas.insert(area) && self.obj(area).is_some_and(|o| o.kind == Kind::Area) {
                                    out.push(area);
                                }
                            }
                        }
                        if !has_multi {
                            out.extend(obj.contents.iter().filter(|id| !exclude_center || *id != center));
                        } else {
                            out.extend(obj.contents.iter().filter(|id| {
                                (!exclude_center || *id != center) && (!self.ext.bound_locs.contains_key(id) || seen_multi.insert(*id))
                            }));
                        }
                    }
                }
            };
            if by_column {
                tiles.for_each_column(|x, y| add_turf(cx + x, cy + y));
            } else {
                tiles.for_each_ring(|x, y| add_turf(cx + x, cy + y));
            }
        });
        out
    }

    pub(super) fn client_map_positioned(
        &self,
        client: ObjId,
        atoms: &mut Vec<(ObjId, i32, i32, u8)>,
    ) -> Option<(ObjId, (i32, i32, i32), (i32, i32))> {
        let (mob, eye, center, (rx, ry)) = self.view_window(client)?;
        let view_now = self.caches.view_time.unwrap_or(self.time);
        let shift @ (min_dx, max_dx, min_dy, max_dy) = self.client_eye_tile_shift(client, self.world_icon_size(), view_now);
        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
        self.atoms_in_bounds_positioned(eye, -rx + min_dx, rx + max_dx, -ry + min_dy, ry + max_dy, atoms);
        let pipeline = crate::appearance::render_pipeline();
        let shade_enabled = self.clients.get(&client).is_some_and(|c| c.out.sight_shade());
        let eye_step = self.eye_step(eye);
        let sight = self.eye_sight(client, mob, eye, center, los_rx, los_ry, shade_enabled && pipeline, eye_step, [0, 0]);
        if !matches!(sight, EyeSight::All) { atoms.retain(|&(id, x, y, _)| sight.sees(self, id, x, y)); }
        Some((mob, center, (rx, ry)))
    }

    /// Which atoms around the eye go to a native client.
    ///
    /// A blind client (or a remote eye out of range) gets nothing. Otherwise outer turfs and occluded movables
    /// go out as well, like with DreamDaemon: DreamSeeker hides them and `native_view_ids` blocks input to them.
    /// With `strict_los` only movables the server itself sees are sent.
    pub(super) fn native_scope(&self, client: ObjId, reach: (i32, i32), window: [(i32, i32); 2], strict_los: bool) -> NativeScope {
        let nothing = NativeScope { center: (0, 0), reach, sight: ScopeSight::Blocked };
        let Some((mob, eye, center @ (cx, cy, _), (rx, ry))) = self.view_window(client) else { return nothing };
        let view_now = self.caches.view_time.unwrap_or(self.time);
        let shift @ (min_dx, max_dx, min_dy, max_dy) = self.client_eye_tile_shift(client, self.world_icon_size(), view_now);
        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
        if self.eye_sight_blocked(client, mob, eye, center, los_rx, los_ry) { return nothing; }
        let sight = if strict_los {
            let ray = crate::appearance::render_pipeline() && self.clients.get(&client).is_some_and(|c| c.out.sight_shade());
            let eye_step = self.eye_step(eye);
            let [(x0, x1), (y0, y1)] = window;
            let wide_rx = (cx - x0).max(x1 - cx).max(reach.0).max(los_rx);
            let wide_ry = (cy - y0).max(y1 - cy).max(reach.1).max(los_ry);
            ScopeSight::Strict {
                in_view: [(cx - rx + min_dx, cx + rx + max_dx), (cy - ry + min_dy, cy + ry + max_dy)],
                near: self.eye_sight(client, mob, eye, center, los_rx, los_ry, ray, eye_step, [0, 0]),
                wide: self.eye_sight(client, mob, eye, center, wide_rx, wide_ry, ray, eye_step, [0, 0]),
            }
        } else { ScopeSight::Open };
        NativeScope { center: (cx, cy), reach, sight }
    }

    /// Tiles the client's pixel offset uncovers to the left, bottom, right and top.
    pub(super) fn client_pixel_reach(&self, client: ObjId) -> [u16; 4] {
        let (width, height) = self.world_icon_size();
        let (min_x, max_x, min_y, max_y) = self.client_eye_pixel_range(client, self.caches.view_time.unwrap_or(self.time));
        [(-min_x, width), (-min_y, height), (max_x, width), (max_y, height)].map(|(pixels, icon)| {
            (pixels / f32::from(icon.max(1))).ceil().clamp(0.0, MAX_EYE_PIXEL_TILE_SHIFT as f32) as u16
        })
    }

    pub(super) fn client_map(&self, client: ObjId) -> Option<ClientMap> {
        let mut positioned = Vec::new();
        let (mob, _, extent) = self.client_map_positioned(client, &mut positioned)?;
        let eye = self.obj(client)?.vars.get_sym(sym::EYE).and_then(Value::as_ref).unwrap_or(mob);
        let atoms = positioned.into_iter().map(|(id, ..)| id).collect();
        Some(ClientMap { eye, extent, atoms })
    }

    pub(crate) fn send_views(&mut self) {
        let _ = self.send_views_for(None);
    }

    /// Unified logical frame-tick key shared across pre-tick `handle_input`,
    /// mid-tick `run_scheduler`, and end-of-tick `send_views()`.
    ///
    /// During a real tick `k` (`clock_tick` advances just before end-of-tick
    /// `send_views()` with `view_time = Some(frame_time)`), `clock_tick - view_time.is_some()`
    /// stays constant across all three phases of tick `k` and advances immediately
    /// before tick `k+1`'s input arrives. In unit tests that manually bump
    /// `tick_count` without running `vm.tick()` (`clock_tick == 0`), falls back
    /// to `tick_count`.
    #[inline]
    fn early_view_frame_tick(&self) -> u64 {
        if self.clock_tick > 0 {
            self.clock_tick.saturating_sub(u64::from(self.caches.view_time.is_some()))
        } else {
            self.tick_count
        }
    }

    #[inline]
    fn effective_prev_eye_delta(
        &self,
        client: ObjId,
        snap: &ViewSnapshot,
        eye: ObjId,
        mob: ObjId,
        center: (i32, i32, i32),
        eye_step: [i32; 2],
    ) -> [i32; 2] {
        let (cx, cy, z) = center;
        let delta = snap.eye
            .filter(|old| {
                old.id == eye
                    && old.mob == mob
                    && old.z == z
                    && (snap.header.cx - cx).abs() <= 4
                    && (snap.header.cy - cy).abs() <= 4
            })
            .map_or([0, 0], |old| [
                (snap.header.cx - cx) * 32 + old.step[0] - eye_step[0],
                (snap.header.cy - cy) * 32 + old.step[1] - eye_step[1],
            ]);
        if delta != [0, 0] {
            return delta;
        }
        self.caches.early_input_views.carried_prev_delta(
            client,
            self.early_view_frame_tick(),
            EyePose { eye, mob, center, step: eye_step },
        )
    }

    #[inline]
    pub(crate) fn early_view_pose(&self, client: ObjId) -> Option<EyePose> {
        let (mob, eye, center, _) = self.view_window(client)?;
        Some(EyePose { eye, mob, center, step: self.eye_step(eye) })
    }

    /// Snapshot a connected web client's current eye pose prior to direct input
    /// dispatch (`t:"move"`, `"cmd"`, `"command"`), returning `None` in O(1) when
    /// early flush is disabled, native, not yet past initial view, congested, or
    /// already attempted on this frame tick.
    #[inline]
    pub(crate) fn early_view_snapshot_pose(&self, client: ObjId) -> Option<EyePose> {
        if !early_input_views_active() {
            return None;
        }
        let conn = self.clients.get(&client)?;
        if conn.native.is_none()
            && conn.last_snapshot.is_some()
            && !conn.force_full
            && !conn.out.waiting_for_full()
            && conn.out.pending_views() < 2
            && conn.early_observer_sent_tick != Some(self.tick_count)
            && !self.caches.early_input_views.already_attempted(client, self.early_view_frame_tick())
        {
            self.early_view_pose(client)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn maybe_flush_early_client_view(&mut self, client: ObjId, before: Option<EyePose>) -> bool {
        let Some(before) = before else { return false };
        let Some(after) = self.early_view_pose(client) else { return false };
        if after == before {
            return false;
        }
        self.publish_early_client_view(client)
    }

    pub(crate) fn refresh_early_view_custom_eyes(&mut self) {
        let mut custom = std::mem::take(&mut self.caches.early_input_views.custom_eye_clients);
        custom.clear();
        for (&client, conn) in &self.clients {
            if conn.native.is_some() || conn.last_snapshot.is_none() {
                continue;
            }
            let Some(mob) = self.client_mob(client) else { continue };
            if let Some(eye) = self.obj(client).and_then(|o| o.vars.get_sym(sym::EYE)).and_then(Value::as_ref) {
                if eye != mob {
                    custom.push((eye, client));
                }
            }
        }
        self.caches.early_input_views.custom_eye_clients = custom;
    }

    #[inline]
    pub(crate) fn note_early_view_client(&mut self, client: ObjId) {
        if !self.caches.early_input_views.capturing_task_moves {
            return;
        }
        if self.clients.get(&client).is_some_and(|c| c.native.is_none() && c.last_snapshot.is_some()) {
            self.caches.early_input_views.mark_moved(client);
        }
    }

    #[inline]
    pub(crate) fn note_early_view_client_eye_changed(&mut self, client: ObjId) {
        if !self.caches.early_input_views.capturing_task_moves {
            return;
        }
        if !self.clients.get(&client).is_some_and(|c| c.native.is_none() && c.last_snapshot.is_some()) {
            return;
        }
        self.caches.early_input_views.mark_moved(client);
        let mob = self.client_mob(client);
        let eye = self.obj(client).and_then(|o| o.vars.get_sym(sym::EYE)).and_then(Value::as_ref);
        let custom = &mut self.caches.early_input_views.custom_eye_clients;
        custom.retain(|(_, c)| *c != client);
        if let (Some(eye), Some(mob)) = (eye, mob) {
            if eye != mob {
                custom.push((eye, client));
            }
        }
    }

    #[inline]
    pub(crate) fn note_early_view_atom_moved(&mut self, id: ObjId) {
        if !self.caches.early_input_views.capturing_task_moves {
            return;
        }
        if !self.caches.early_input_views.custom_eye_clients.is_empty() {
            let mut eye_clients: smallvec::SmallVec<[ObjId; 2]> = smallvec::SmallVec::new();
            for &(eye, client) in &self.caches.early_input_views.custom_eye_clients {
                if eye == id {
                    eye_clients.push(client);
                }
            }
            for client in eye_clients {
                self.note_early_view_client(client);
            }
        }
        let Some(o) = self.obj(id) else { return };
        if o.kind == Kind::Mob {
            if let Some(client) = o.vars.get_sym(sym::CLIENT).and_then(Value::as_ref) {
                self.note_early_view_client(client);
            }
            return;
        }
        // Vehicle / mech / pod carrying a connected player mob.
        if o.kind == Kind::Obj && !o.contents.is_empty() && o.contents.len() <= 16 {
            let mut clients: smallvec::SmallVec<[ObjId; 2]> = smallvec::SmallVec::new();
            for child in o.contents.iter() {
                if let Some(co) = self.obj(child).filter(|co| co.kind == Kind::Mob) {
                    if let Some(client) = co.vars.get_sym(sym::CLIENT).and_then(Value::as_ref) {
                        clients.push(client);
                    }
                }
            }
            for client in clients {
                self.note_early_view_client(client);
            }
        }
    }

    /// Shared load-shedding budget for speculative early input views, aligned with
    /// `input_observer_allowance()` (`avg_tick_ms <= 55%` and `avg_map_ms <= 15%`)
    /// so heavy multi-player ticks don't burn MC `TICK_USAGE` on early views.
    fn early_input_view_allowance(&self) -> Duration {
        let target_ms = self.tick_lag() * 100.0;
        if !target_ms.is_finite() || target_ms <= 0.0 {
            return Duration::ZERO;
        }
        if (self.last_tick_ms > 0.0
            && (self.last_tick_ms > target_ms * 0.75 || self.avg_tick_ms > target_ms * 0.55))
            || self.avg_map_ms > target_ms * 0.15
        {
            return Duration::ZERO;
        }
        let normal = self.caches.input_observer_steps.regular_view_cost;
        if normal >= Duration::from_secs_f32(target_ms * 0.25 / 1000.0) {
            return Duration::ZERO;
        }
        Duration::from_secs_f32((target_ms * 0.025 / 1000.0).clamp(0.000_05, 0.001_25))
    }

    pub(crate) fn flush_task_early_views(&mut self) {
        if !early_input_views_active() || !self.caches.early_input_views.has_pending_task_moves() {
            self.caches.early_input_views.clear_moved_clients();
            return;
        }
        let moved = self.caches.early_input_views.take_moved_clients();
        let base_allowance = self.early_input_view_allowance();
        if base_allowance.is_zero() {
            return;
        }
        let slice_remaining = self
            .scheduler_slice_budget()
            .saturating_sub(self.tick_start.elapsed());
        let allowance = base_allowance.min(slice_remaining);
        if allowance.is_zero() {
            return;
        }
        let frame_tick = self.early_view_frame_tick();
        let now = Instant::now();
        let mut admitted: smallvec::SmallVec<[ObjId; 8]> = smallvec::SmallVec::new();
        let mut poses: smallvec::SmallVec<[(ObjId, EyePose, [i32; 2]); 8]> = smallvec::SmallVec::new();
        for client in moved {
            if self.caches.early_input_views.already_attempted(client, frame_tick) {
                continue;
            }
            let Some(conn) = self.clients.get(&client).filter(|c| {
                c.native.is_none()
                    && !c.force_full
                    && !c.out.waiting_for_full()
                    && c.out.pending_views() < 2
                    && c.early_observer_sent_tick != Some(self.tick_count)
            }) else {
                continue;
            };
            let Some(snap) = conn.last_snapshot.as_ref() else {
                continue;
            };
            let Some(current_pose) = self.early_view_pose(client) else {
                continue;
            };
            let snap_pose = snap.eye.map(|old| EyePose {
                eye: old.id,
                mob: old.mob,
                center: (snap.header.cx, snap.header.cy, old.z),
                step: old.step,
            });
            if snap_pose == Some(current_pose) {
                continue;
            }
            let early_prev_delta = snap
                .eye
                .filter(|old| {
                    old.id == current_pose.eye
                        && old.mob == current_pose.mob
                        && old.z == current_pose.center.2
                        && (snap.header.cx - current_pose.center.0).abs() <= 4
                        && (snap.header.cy - current_pose.center.1).abs() <= 4
                })
                .map_or([0, 0], |old| [
                    (snap.header.cx - current_pose.center.0) * 32 + old.step[0] - current_pose.step[0],
                    (snap.header.cy - current_pose.center.1) * 32 + old.step[1] - current_pose.step[1],
                ]);
            let last_grant = conn.early_observer_view_order;
            self.caches.early_input_views.record_attempted(client, frame_tick);
            let Some(order) = self.caches.early_observer_budget.admit(
                frame_tick,
                last_grant,
                now,
                allowance,
                Duration::ZERO,
            ) else {
                continue;
            };
            self.clients.get_mut(&client).unwrap().early_observer_view_order = Some(order);
            admitted.push(client);
            poses.push((client, current_pose, early_prev_delta));
        }
        if admitted.is_empty() {
            return;
        }
        // Isolate profiler attribution: deduct early-view wall time from any open DM proc
        // frame (e.g. Master/RunQueue) and attribute it to `view_us` instead of `vm_us`.
        let _prof_guard = crate::profiler::enter_early_view(true);
        let vm_prof_start = (self.profile.enabled || crate::interp::proc_stats_enabled()).then(Instant::now);
        let mut sent_clients: smallvec::SmallVec<[ObjId; 8]> = smallvec::SmallVec::new();
        self.send_views_for_batch(Some(&admitted), Some(&mut sent_clients));
        let spent = now.elapsed();
        if let Some(t0) = vm_prof_start {
            let ns = t0.elapsed().as_nanos().min(u64::MAX as u128) as u64;
            self.profile.paused_ns = self.profile.paused_ns.saturating_add(ns);
        }
        self.caches.early_observer_budget.spent += spent;
        for (client, current_pose, early_prev_delta) in poses {
            if sent_clients.contains(&client) {
                self.caches
                    .early_input_views
                    .record_sent(client, frame_tick, current_pose, early_prev_delta);
            }
        }
        if !sent_clients.is_empty() {
            self.caches
                .early_input_views
                .prune_disconnected(&self.clients, frame_tick);
        }
    }

    /// Generic, zero-DM-hook early view flush for any connected web client
    /// (living mob, observer, vehicle, or custom eye) whose eye pose changed
    /// during input handling or an early scheduled task (e.g. `SSinput`).
    ///
    /// Uses the real visibility and wire snapshot pipeline, preserves server
    /// chunk/tile caches for all other clients, never fires before the client's
    /// initial snapshot, and never suppresses later same-tick scene deltas.
    pub(crate) fn publish_early_client_view(&mut self, client: ObjId) -> bool {
        if !early_input_views_active() {
            return false;
        }
        let frame_tick = self.early_view_frame_tick();
        if self.caches.early_input_views.already_attempted(client, frame_tick) {
            return false;
        }
        let Some(conn) = self.clients.get(&client).filter(|c| {
            c.native.is_none()
                && !c.force_full
                && !c.out.waiting_for_full()
                && c.out.pending_views() < 2
                && c.early_observer_sent_tick != Some(self.tick_count)
        }) else {
            return false;
        };
        let Some(snap) = conn.last_snapshot.as_ref() else {
            return false;
        };
        let Some(current_pose) = self.early_view_pose(client) else {
            return false;
        };
        let snap_pose = snap.eye.map(|old| EyePose {
            eye: old.id,
            mob: old.mob,
            center: (snap.header.cx, snap.header.cy, old.z),
            step: old.step,
        });
        if snap_pose == Some(current_pose) {
            return false;
        }
        let allowance = self.early_input_view_allowance();
        if allowance.is_zero() {
            return false;
        }
        let early_prev_delta = snap.eye
            .filter(|old| {
                old.id == current_pose.eye
                    && old.mob == current_pose.mob
                    && old.z == current_pose.center.2
                    && (snap.header.cx - current_pose.center.0).abs() <= 4
                    && (snap.header.cy - current_pose.center.1).abs() <= 4
            })
            .map_or([0, 0], |old| [
                (snap.header.cx - current_pose.center.0) * 32 + old.step[0] - current_pose.step[0],
                (snap.header.cy - current_pose.center.1) * 32 + old.step[1] - current_pose.step[1],
            ]);
        let now = Instant::now();
        let last_grant = conn.early_observer_view_order;
        self.caches.early_input_views.record_attempted(client, frame_tick);
        let Some(order) = self.caches.early_observer_budget.admit(
            frame_tick,
            last_grant,
            now,
            allowance,
            Duration::ZERO,
        ) else {
            return false;
        };
        self.clients.get_mut(&client).unwrap().early_observer_view_order = Some(order);
        let _prof_guard = crate::profiler::enter_early_view(false);
        let mut sent_clients: smallvec::SmallVec<[ObjId; 8]> = smallvec::SmallVec::new();
        self.send_views_for_batch(Some(&[client]), Some(&mut sent_clients));
        let sent = !sent_clients.is_empty();
        let spent = now.elapsed();
        self.caches.early_observer_budget.spent += spent;
        if sent {
            self.caches
                .early_input_views
                .record_sent(client, frame_tick, current_pose, early_prev_delta);
            self.caches
                .early_input_views
                .prune_disconnected(&self.clients, frame_tick);
        }
        sent
    }

    fn input_observer_allowance(&self) -> Duration {
        let target_ms = self.tick_lag() * 100.0;
        if !target_ms.is_finite() || target_ms <= 0.0 || self.last_tick_ms == 0.0
            || self.last_tick_ms > target_ms * 0.75 || self.avg_tick_ms > target_ms * 0.55
        {
            return Duration::ZERO;
        }
        // A quiet client may have a cheap cached row, while starting a
        // separate pass repeats world-wide preparation. In a busy view pass
        // reserve capacity for the remaining regular publication first.
        let normal = self.caches.input_observer_steps.regular_view_cost;
        if normal >= Duration::from_secs_f32(target_ms * 0.25 / 1000.0) {
            return Duration::ZERO;
        }
        let headroom = Duration::from_secs_f32((target_ms * 0.75 - self.avg_tick_ms) / 1000.0)
            .saturating_sub(self.tick_start.elapsed());
        headroom.min(Duration::from_secs_f32((target_ms * 0.025 / 1000.0).min(0.00125)))
    }

    /// Queue the pose actually committed by the ordinary keyboard Move.
    pub(crate) fn queue_input_observer_view(&mut self, client: ObjId, observer: ObjId) {
        if !crate::settings::input_observer_views_enabled() || self.input_observer_allowance().is_zero() { return; }
        let Some(conn) = self.clients.get(&client) else { return };
        if conn.input_observer_view_cost.is_none() { return; }
        let Some((eye, center)) = self.input_observer_eye(client, observer) else { return };
        let pending = &mut self.caches.input_observer_steps;
        if pending.tick != Some(self.clock_tick) {
            pending.tick = Some(self.clock_tick);
            pending.steps.clear();
        }
        if let Some(step) = pending.steps.iter_mut().find(|(id, ..)| *id == client) {
            *step = (client, eye, center);
        } else {
            pending.steps.push((client, eye, center));
        }
    }

    fn input_observer_eye(&self, client: ObjId, observer: ObjId) -> Option<(Eye, (i32, i32))> {
        let (mob, eye, (x, y, z), _) = self.view_window(client)?;
        if mob != observer || eye != observer { return None; }
        let body = self.obj(observer)?;
        let active = |obj: &Obj, name| self.sym_opt(name).and_then(|sym| obj.vars.get_sym(sym)).is_some_and(Value::truthy);
        if ["following", "orbiting", "observetarget"].iter().any(|&name| active(body, name))
            || active(self.obj(client)?, "movement_locked")
            || self.client_eye_pixel_bits(client) != [0, 0]
            || self.ext.animations.contains_key(&client)
            || self.sym_opt("focus").and_then(|sym| body.vars.get_sym(sym)).and_then(Value::as_ref)
                .is_some_and(|focused| focused != observer)
        { return None; }
        let (sx, sy, ..) = self.atom_bounds_i32(body);
        Some((Eye { id: eye, mob, z, step: [sx, sy], glide: 0, mount: None, pixel: [0, 0] }, (x, y)))
    }

    /// Run once after the input subsystem's ordinary movement pass.
    pub(crate) fn publish_input_observer_views(&mut self) {
        if !crate::settings::input_observer_views_enabled() { return; }
        let pending = &mut self.caches.input_observer_steps;
        let mut steps = std::mem::take(&mut pending.steps);
        if pending.tick == Some(self.clock_tick) {
            for (client, pose, center) in steps.drain(..) {
                if self.input_observer_eye(client, pose.mob) != Some((pose, center)) { continue; }
                self.publish_observer_view(client, pose.mob, None);
            }
        }
        steps.clear();
        self.caches.input_observer_steps.steps = steps;
    }

    /// Publish the real scene after an opted-in game has accepted an observer step.
    /// This uses the same visibility and wire snapshot as the regular tick.
    pub(crate) fn publish_observer_step(&mut self, client: ObjId, observer: ObjId, direction: i32) -> bool {
        if !crate::settings::early_observer_views_enabled() || !matches!(direction, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10) {
            return false;
        }
        self.publish_observer_view(client, observer, Some(direction))
    }

    fn publish_observer_view(&mut self, client: ObjId, observer: ObjId, direction: Option<i32>) -> bool {
        let frame_tick = self.early_view_frame_tick();
        if self.caches.early_input_views.already_attempted(client, frame_tick) {
            return false;
        }
        let Some(conn) = self.clients.get(&client).filter(|c| c.native.is_none() && c.out.edge_guard()
            && c.early_observer_view_tick != Some(self.tick_count)) else { return false };
        let Some(snap) = conn.last_snapshot.as_ref() else { return false };
        let Some(old) = snap.eye.filter(|old| old.id == observer && old.mob == observer) else { return false };
        let Some((mob, eye, (x, y, z), (rx, ry))) = self.view_window(client) else { return false };
        if mob != observer || eye != observer || z != old.z || (rx, ry) != (snap.header.rx, snap.header.ry)
            || self.sight_flags(mob) & BLIND != 0
            || (x - snap.header.cx).abs() > 1 || (y - snap.header.cy).abs() > 1
        {
            return false;
        }
        let Some(body) = self.obj(observer) else { return false };
        if !self.find_type("/mob/dead/observer").is_some_and(|ty| self.is_subtype(body.ty, ty))
            || !body.loc.and_then(|loc| self.obj(loc)).is_some_and(|loc| loc.kind == Kind::Turf)
        {
            return false;
        }
        let (step_x, step_y, ..) = self.atom_bounds_i32(body);
        let dx = (x - snap.header.cx) * 32 + step_x - old.step[0];
        let dy = (y - snap.header.cy) * 32 + step_y - old.step[1];
        if (dx == 0 && dy == 0) || dx.abs().max(dy.abs()) > 32
            || direction.is_some_and(|dir| (dx.signum(), dy.signum()) != super::dir_offset(dir)) {
            return false;
        }
        let pose = EyePose { eye, mob, center: (x, y, z), step: [step_x, step_y] };
        let early_prev_delta = [
            (snap.header.cx - x) * 32 + old.step[0] - step_x,
            (snap.header.cy - y) * 32 + old.step[1] - step_y,
        ];

        let now = Instant::now();
        // The original first-step path retains its own admission allowance.
        // A continuing step must fit a recently measured view cost and the
        // same tick's remaining budget before starting another build.
        let (allowance, estimate) = if direction.is_some() {
            let target_ms = self.tick_lag() * 100.0;
            if target_ms.is_finite()
                && target_ms > 0.0
                && self.last_tick_ms > 0.0
                && (self.last_tick_ms > target_ms * 0.85 || self.avg_tick_ms > target_ms * 0.75)
            {
                return false;
            }
            (Duration::from_secs_f32((self.tick_lag() / 320.0).clamp(0.000_001, 0.001)), Duration::ZERO)
        } else {
            let Some(estimate) = conn.input_observer_view_cost else { return false };
            (self.input_observer_allowance(), estimate)
        };
        let conn = self.clients.get_mut(&client).unwrap();
        conn.early_observer_view_tick = Some(self.tick_count);
        self.caches.early_input_views.record_attempted(client, frame_tick);
        let Some(order) = self.caches.early_observer_budget.admit(frame_tick, conn.early_observer_view_order, now, allowance, estimate) else {
            return false;
        };
        conn.early_observer_view_order = Some(order);
        let sent = self.send_views_for(Some(client));
        let spent = now.elapsed();
        self.caches.early_observer_budget.spent += spent;
        if sent {
            self.clients.get_mut(&client).unwrap().early_observer_sent_tick = Some(self.tick_count);
            self.caches
                .early_input_views
                .record_sent(client, frame_tick, pose, early_prev_delta);
            self.caches
                .early_input_views
                .prune_disconnected(&self.clients, frame_tick);
        }
        if direction.is_none() {
            self.clients.get_mut(&client).unwrap().input_observer_view_cost = Some(spent);
            if crate::settings::trace_input_observer_views() {
                eprintln!("[input-observer-view] tick={} peer={} work_us={}", self.tick_count, client.0, spent.as_micros());
            }
        }
        true
    }

    pub(super) fn send_views_for(&mut self, selected: Option<ObjId>) -> bool {
        match selected {
            Some(client) => {
                let mut sent: smallvec::SmallVec<[ObjId; 8]> = smallvec::SmallVec::new();
                self.send_views_for_batch(Some(&[client]), Some(&mut sent));
                !sent.is_empty()
            }
            None => self.send_views_for_batch(None, None),
        }
    }

    /// Fast-check whether an early-flushed client's scene is 100% unchanged since its
    /// same-tick early subpass, allowing end-of-tick `send_views` to skip Phase 1 and
    /// Phase 2 completely while STILL delivering any genuine post-`SSinput` deltas.
    #[allow(clippy::too_many_arguments)]
    fn try_skip_early_flushed_client(
        &mut self,
        client: ObjId,
        camera: Option<Camera>,
        pre_images: Option<&[parallel::ImageFilterItem]>,
        pass: &mut ViewPass,
        syms: ViewSyms,
        icon_size: (u16, u16),
    ) -> bool {
        let Some(Camera { mob, eye, center: (cx, cy, z), extent: (rx, ry), shift, .. }) = camera else {
            return false;
        };
        let frame_tick = self.early_view_frame_tick();
        let Some(dedup) = self.caches.early_input_views.dedup_state(client, frame_tick).cloned() else {
            return false;
        };
        let Some(conn) = self.clients.get(&client) else {
            return false;
        };
        if conn.native.is_some()
            || conn.force_full
            || conn.out.waiting_for_full()
            || conn.move_trace.is_some()
            || self.ext.animations.contains_key(&client)
        {
            return false;
        }
        let Some(snap) = conn.last_snapshot.as_ref() else {
            return false;
        };
        if snap.client_anim.is_some() || snap.screen_has_images {
            return false;
        }
        if dedup.mob != mob
            || dedup.eye != eye
            || dedup.center != (cx, cy, z)
            || dedup.extent != (rx, ry)
            || dedup.shift != shift
            || dedup.icon_size != icon_size
            || dedup.tl_bits != self.tick_lag().to_bits()
            || dedup.pipeline != crate::appearance::render_pipeline()
        {
            return false;
        }
        let Some(eye_obj) = self.obj(eye) else {
            return false;
        };
        if eye_obj.vars.rev() != dedup.eye_rev
            || wire_glide(eye_obj).to_bits() != dedup.eye_glide
            || self.eye_step(eye) != dedup.eye_step
            || self.client_eye_pixel_bits(client) != dedup.eye_pixel
        {
            return false;
        }
        if self.sight_flags(mob) != dedup.mob_sight_flags
            || self.client_perspective(client) != dedup.perspective
        {
            return false;
        }
        let see = self
            .obj(mob)
            .and_then(|o| o.vars.get_sym(sym::SEE_INVISIBLE))
            .and_then(Value::as_num)
            .unwrap_or(0.0);
        if see.to_bits() != dedup.see_bits {
            return false;
        }
        let catalog = self.catalog_for(client).map(crate::i18n::Catalog::id);
        if catalog != dedup.catalog {
            return false;
        }
        let eye_state = Eye {
            id: eye,
            mob,
            z,
            mount: None,
            glide: dedup.eye_glide,
            step: dedup.eye_step,
            pixel: dedup.eye_pixel,
        };
        let mount = self
            .eye_mount(eye_state, syms)
            .filter(|id| snap.atoms.index.contains_key(id) && !snap.edge_guard.contains(id));
        if mount != dedup.mount {
            return false;
        }
        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
        let vp_op_rev = self.grid.viewport_opacity_rev_hash(
            z,
            cx - los_rx - 2,
            cx + los_rx + 2,
            cy - los_ry - 2,
            cy + los_ry + 2,
            self.opacity_rev,
        );
        if vp_op_rev != dedup.viewport_opacity_rev
            || self.grid.level_opacity_revision(z, self.opacity_rev) != dedup.level_opacity_rev
        {
            return false;
        }
        if conn.out.ext2() {
            if conn.last_input_seq != dedup.ack_seq {
                return false;
            }
            if crate::interp::current_light_rev() != dedup.global_light_rev {
                return false;
            }
            let vp_light_hash = self
                .grid
                .viewport_light_rev_hash(z, cx - rx, cx + rx, cy - ry, cy + ry);
            if vp_light_hash != dedup.vp_light_hash {
                return false;
            }
            let carrier = self.eye_turf_carrier(eye);
            let q4 = |key| {
                carrier
                    .and_then(|o| o.vars.get_sym(key))
                    .and_then(Value::as_num)
                    .map_or(0, |n| (n * 16.).round() as i32)
            };
            if Some([q4(sym::STEP_X), q4(sym::STEP_Y)]) != dedup.eye_step_frac {
                return false;
            }
        }
        // Verify `client.images` has no visible items.
        if dedup.had_images {
            return false;
        }
        if let Some(Value::List(list)) = self.obj(client).and_then(|o| o.vars.get_sym(sym::IMAGES)) {
            if !list.borrow().items.is_empty()
                && pre_images.is_none_or(|imgs| !imgs.is_empty())
            {
                return false;
            }
        }
        // Verify HUD `client.screen` is unchanged in O(1).
        let hud_clean = match self.obj(client).and_then(|o| o.vars.get_sym(sym::SCREEN)) {
            None | Some(Value::Null) => snap.screen.order.is_empty() && snap.screen_omitted.is_empty(),
            Some(Value::List(list)) => {
                if list.borrow().items.is_empty() {
                    snap.screen.order.is_empty() && snap.screen_omitted.is_empty()
                } else if let Some(w) = snap.hud_valid.borrow().as_ref() {
                    w.icon_size == icon_size
                        && w.catalog == catalog
                        && w.list.as_ptr() == Rc::as_ptr(list)
                        && w.valid.get()
                        && see >= w.see_min
                        && (see < w.see_max_excl || w.see_max_excl == f32::INFINITY)
                        && !w.screen_has_images
                        && w.recheck_rows.is_empty()
                        && w.dead_refs.is_empty()
                        && w.dep_lists.iter().all(|v| v.get())
                        && (w.interned.is_empty()
                            || (self.interned_appearance_changes != u64::MAX
                                && (w.interned_epoch.get() == self.interned_appearance_changes
                                    || (w.interned.iter().all(|&(id, st)| {
                                        self.obj(id).is_some_and(|o| st.current_non_turf(o))
                                    }) && {
                                        w.interned_epoch.set(self.interned_appearance_changes);
                                        true
                                    }))))
                        && (w.icon_resources.is_empty()
                            || w.icon_resources.iter().all(|(id, file)| {
                                self.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)
                            }))
                } else {
                    false
                }
            }
            _ => false,
        };
        if !hud_clean {
            return false;
        }
        // Verify every visible chunk from the early flush is still `Clean` with matching `content_rev`.
        if !pass.chunks.validate_early_dedup_chunks(
            self,
            &pass.multi_turfs,
            &pass.multi_turf_chunks,
            see,
            &dedup.chunks,
            &mut pass.builder.inputs,
        ) {
            return false;
        }
        // Verify no pixel-shifted wall-mounted object appeared on the 1-tile perimeter after the early flush.
        let (min_dx, max_dx, min_dy, max_dy) = shift;
        let (left, right) = (cx - rx + min_dx, cx + rx + max_dx);
        let (bottom, top) = (cy - ry + min_dy, cy + ry + max_dy);
        if self.has_perim_shifted_hit(pass, z, left, right, bottom, top, catalog, see, icon_size) {
            return false;
        }
        #[cfg(test)]
        TEST_EARLY_DEDUP_SKIPS.with(|c| c.set(c.get() + 1));
        if profile_view_phases_enabled() {
            pass.phase_timings.fast_skipped += 1;
        }
        self.send_map_cursor(client, syms.mouse_pointer_icon);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn has_perim_shifted_hit(
        &self,
        pass: &mut ViewPass,
        z: i32,
        left: i32,
        right: i32,
        bottom: i32,
        top: i32,
        catalog: Option<std::num::NonZeroU64>,
        see: f32,
        icon_size: (u16, u16),
    ) -> bool {
        let iw = (icon_size.0.max(1)) as f32;
        let ih = (icon_size.1.max(1)) as f32;
        let half_w = iw * 0.5;
        let half_h = ih * 0.5;
        let top_y = top + 1;
        let bot_y = bottom - 1;
        let left_x = left - 1;
        let right_x = right + 1;
        let perim_pass = pass.perim_pass.max(1);
        pass.perim_pass = perim_pass;
        if pass.perim_objs_icon_size != icon_size {
            pass.perim_objs.clear();
            pass.perim_objs_icon_size = icon_size;
        }
        let fanout_on = chunk_fanout::chunk_fanout_enabled();
        let (pcx_lo, _) = super::grid::tile_to_chunk(left_x);
        let (pcx_hi, _) = super::grid::tile_to_chunk(right_x);
        let (pcy_lo, _) = super::grid::tile_to_chunk(bot_y);
        let (pcy_hi, _) = super::grid::tile_to_chunk(top_y);
        for pcy in pcy_lo..=pcy_hi {
            let cy_origin = super::grid::chunk_origin(pcy);
            let cy_end = cy_origin + (super::grid::CHUNK_SIZE as i32) - 1;
            let has_top = top_y >= cy_origin && top_y <= cy_end;
            let has_bot = bot_y >= cy_origin && bot_y <= cy_end;
            let side_y0 = cy_origin.max(bottom);
            let side_y1 = cy_end.min(top);
            for pcx in pcx_lo..=pcx_hi {
                let cx_origin = super::grid::chunk_origin(pcx);
                let cx_end = cx_origin + (super::grid::CHUNK_SIZE as i32) - 1;
                let has_left = left_x >= cx_origin && left_x <= cx_end;
                let has_right = right_x >= cx_origin && right_x <= cx_end;
                if !has_top && !has_bot && !(side_y0 <= side_y1 && (has_left || has_right)) {
                    continue;
                }
                let mut need = [0u16; super::grid::CHUNK_SIZE];
                if has_top || has_bot {
                    let hx0 = cx_origin.max(left_x);
                    let hx1 = cx_end.min(right_x);
                    if hx0 <= hx1 {
                        let hmask = chunk_fanout::span_mask((hx0 - cx_origin) as usize, (hx1 - cx_origin) as usize);
                        if has_top {
                            need[(top_y - cy_origin) as usize] |= hmask;
                        }
                        if has_bot {
                            need[(bot_y - cy_origin) as usize] |= hmask;
                        }
                    }
                }
                if side_y0 <= side_y1 && (has_left || has_right) {
                    let mut vmask = 0u16;
                    if has_left {
                        vmask |= 1u16 << ((left_x - cx_origin) as usize);
                    }
                    if has_right {
                        vmask |= 1u16 << ((right_x - cx_origin) as usize);
                    }
                    let ly0 = (side_y0 - cy_origin) as usize;
                    let ly1 = (side_y1 - cy_origin) as usize;
                    for slot in &mut need[ly0..=ly1] {
                        *slot |= vmask;
                    }
                }
                if chunk_fanout::mask_is_empty(&need) {
                    continue;
                }
                if fanout_on {
                    if let Some(payload) = pass.chunks.current_pass_payload(z, pcx, pcy, catalog, see, icon_size) {
                        let mut hit_mask = [0u16; super::grid::CHUNK_SIZE];
                        let mut any_hit = false;
                        for ly in 0..super::grid::CHUNK_SIZE {
                            let n = need[ly];
                            if n == 0 {
                                continue;
                            }
                            let covered = n & payload.populated_mask[ly] & !payload.multi_mask[ly];
                            if covered != 0 {
                                need[ly] = n & !covered;
                                if payload.has_any_perim_shifted {
                                    let h = covered & payload.perim_shifted_mask[ly];
                                    if h != 0 {
                                        hit_mask[ly] = h;
                                        any_hit = true;
                                    }
                                }
                            }
                        }
                        if any_hit {
                            for &(sly, slx, dx, dy) in payload.perim_shifts.as_ref() {
                                let ly_u = usize::from(sly);
                                if (hit_mask[ly_u] & (1u16 << slx)) == 0 {
                                    continue;
                                }
                                let px = cx_origin + i32::from(slx);
                                let py = cy_origin + i32::from(sly);
                                if (left..=right).contains(&(px + i32::from(dx)))
                                    && (bottom..=top).contains(&(py + i32::from(dy)))
                                {
                                    return true;
                                }
                            }
                        }
                        if chunk_fanout::mask_is_empty(&need) {
                            continue;
                        }
                    }
                }
                let entry = pass.perim_chunks.entry((z, pcx, pcy, icon_size)).or_default();
                if entry.pass != perim_pass {
                    entry.pass = perim_pass;
                    entry.scanned_mask = [0u16; super::grid::CHUNK_SIZE];
                    entry.shifted_mask = [0u16; super::grid::CHUNK_SIZE];
                    entry.has_any_shifted = false;
                    entry.shifts.clear();
                }
                let mut hit_mask = [0u16; super::grid::CHUNK_SIZE];
                let mut any_hit = false;
                for ly in 0..super::grid::CHUNK_SIZE {
                    let n = need[ly];
                    if n == 0 {
                        continue;
                    }
                    let mut missing = n & !entry.scanned_mask[ly];
                    if missing != 0 {
                        let wy = cy_origin + ly as i32;
                        let row_slice = self.grid.row_slice(wy, z);
                        entry.scanned_mask[ly] |= missing;
                        while missing != 0 {
                            let lx = missing.trailing_zeros() as usize;
                            let bit = 1u16 << lx;
                            missing &= missing - 1;
                            let wx = cx_origin + lx as i32;
                            let Some(turf) = self.grid.get_in_row(row_slice, wx, wy, z) else { continue };
                            let Some(turf_obj) = self.obj(turf) else { continue };
                            if turf_obj.contents.is_empty() { continue; }
                            let before = entry.shifts.len();
                            for cid in turf_obj.contents.iter() {
                                let Some(obj) = self.obj(cid) else { continue };
                                let Some((dx, dy, inv_bits)) = Self::eval_perim_obj_shift(
                                    cid,
                                    obj,
                                    iw,
                                    ih,
                                    half_w,
                                    half_h,
                                    &mut pass.ty_default_pixel,
                                    &mut pass.perim_objs,
                                ) else {
                                    continue;
                                };
                                entry.shifts.push(PerimShiftHit {
                                    ly: ly as u8,
                                    lx: lx as u8,
                                    obj_id: cid,
                                    dx,
                                    dy,
                                    inv_bits,
                                });
                            }
                            if entry.shifts.len() > before {
                                entry.shifted_mask[ly] |= bit;
                                entry.has_any_shifted = true;
                            }
                        }
                    }
                    if entry.has_any_shifted {
                        let h = n & entry.shifted_mask[ly];
                        if h != 0 {
                            hit_mask[ly] = h;
                            any_hit = true;
                        }
                    }
                }
                if any_hit {
                    for h in &entry.shifts {
                        let ly_u = usize::from(h.ly);
                        if (hit_mask[ly_u] & (1u16 << h.lx)) == 0 { continue; }
                        let px = cx_origin + i32::from(h.lx);
                        let py = cy_origin + i32::from(h.ly);
                        if (left..=right).contains(&(px + i32::from(h.dx)))
                            && (bottom..=top).contains(&(py + i32::from(h.dy)))
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn build_early_dedup_state(
        &self,
        client: ObjId,
        mob: ObjId,
        eye: ObjId,
        center: (i32, i32, i32),
        extent: (i32, i32),
        shift: (i32, i32, i32, i32),
        eye_state: Eye,
        header: Header,
        mob_sight_flags: i32,
        sight: &EyeSight,
        snap: &ViewSnapshot,
        scratch: &ViewScratch,
        icon_size: (u16, u16),
    ) -> Option<EarlyDedupState> {
        if !scratch.used_chunks_complete
            || scratch.had_perim_hits
            || !scratch.images.is_empty()
            || !snap.edge_guard.is_empty()
            || snap.client_anim.is_some()
            || snap.screen_has_images
            || self.ext.animations.contains_key(&client)
            || self.clients.get(&client).is_none_or(|c| c.move_trace.is_some())
        {
            return None;
        }
        if !matches!(sight, EyeSight::All)
            && (mob_sight_flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) != 0
        {
            return None;
        }
        let eye_rev = self.obj(eye)?.vars.rev();
        let see = self
            .obj(mob)
            .and_then(|o| o.vars.get_sym(sym::SEE_INVISIBLE))
            .and_then(Value::as_num)
            .unwrap_or(0.0);
        let (cx, cy, z) = center;
        let (rx, ry) = extent;
        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
        let vp_op_rev = self.grid.viewport_opacity_rev_hash(
            z,
            cx - los_rx - 2,
            cx + los_rx + 2,
            cy - los_ry - 2,
            cy + los_ry + 2,
            self.opacity_rev,
        );
        let carrier = self.eye_turf_carrier(eye);
        let q4 = |key| {
            carrier
                .and_then(|o| o.vars.get_sym(key))
                .and_then(Value::as_num)
                .map_or(0, |n| (n * 16.).round() as i32)
        };
        Some(EarlyDedupState {
            frame_tick: self.early_view_frame_tick(),
            mob,
            eye,
            center,
            extent,
            shift,
            eye_step: eye_state.step,
            eye_pixel: eye_state.pixel,
            eye_glide: eye_state.glide,
            eye_rev,
            mob_sight_flags,
            perspective: self.client_perspective(client),
            see_bits: see.to_bits(),
            catalog: self.catalog_for(client).map(crate::i18n::Catalog::id),
            icon_size,
            tl_bits: header.tl,
            pipeline: header.pipeline,
            mount: eye_state.mount,
            viewport_opacity_rev: vp_op_rev,
            level_opacity_rev: self.grid.level_opacity_revision(z, self.opacity_rev),
            global_light_rev: crate::interp::current_light_rev(),
            vp_light_hash: self
                .grid
                .viewport_light_rev_hash(z, cx - rx, cx + rx, cy - ry, cy + ry),
            ack_seq: self.clients[&client].last_input_seq,
            eye_step_frac: Some([q4(sym::STEP_X), q4(sym::STEP_Y)]),
            had_images: false,
            chunks: scratch.used_chunks.clone(),
        })
    }

    fn send_views_for_batch(
        &mut self,
        selected: Option<&[ObjId]>,
        mut sent_out: Option<&mut smallvec::SmallVec<[ObjId; 8]>>,
    ) -> bool {
        let is_subpass = selected.is_some();
        let measure = !is_subpass && crate::settings::input_observer_views_enabled();
        if self.clients.is_empty() {
            self.caches.view_pass = None;
            self.caches.input_observer_steps.regular_view_cost = Duration::ZERO;
            return false;
        }
        let mut any_sent = false;
        let regular_start = measure.then(Instant::now);
        let prof_phases = !is_subpass && profile_view_phases_enabled();
        let prof_t0 = prof_phases.then(Instant::now);
        #[cfg(test)]
        let profile_start = {
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            ENABLED.get_or_init(|| std::env::var_os("DMRUN_PROFILE_FANOUT").is_some()).then(Instant::now)
        };
        let mut estimated_regular_cost = Duration::ZERO;
        let reuse_opacity = match selected {
            None => self.clients.len() > 1,
            Some(batch) => batch.len() > 1,
        };
        #[cfg(test)]
        let reuse_opacity = reuse_opacity && LOS_CACHE.with(|cell| !cell.borrow().disable_opacity_reuse);
        if reuse_opacity {
            LOS_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                cache.opacity_pass = true;
                cache.sampled_revision = None;
            });
        }
        let mut storage = self.caches.view_pass.take().unwrap_or_default();
        {
            let pass = &mut *storage;
            let syms = pass.cached_syms(self);
            let icon_size = self.world_icon_size();
            // A multi-turf movable can be encountered through its anchor or
            // an overlapping turf. Keep both when scanning obscured cells, and
            // record their enclosing 16×16 chunks so unrelated chunks stay fast.
            if !self.ext.bound_locs.is_empty() {
                for (&id, extra) in &self.ext.bound_locs {
                    for &turf_id in extra {
                        if pass.multi_turfs.insert(turf_id) {
                            if let Some((x, y, z)) = self.coords(turf_id) {
                                pass.multi_turf_chunks.insert((
                                    z,
                                    super::grid::tile_to_chunk(x).0,
                                    super::grid::tile_to_chunk(y).0,
                                ));
                            }
                        }
                    }
                    if let Some(anchor) = self.obj(id).and_then(|obj| obj.loc) {
                        if pass.multi_turfs.insert(anchor) {
                            if let Some((x, y, z)) = self.coords(anchor) {
                                pass.multi_turf_chunks.insert((
                                    z,
                                    super::grid::tile_to_chunk(x).0,
                                    super::grid::tile_to_chunk(y).0,
                                ));
                            }
                        }
                    }
                }
            }
            // animate() can start an empty step without assigning any vars.
            // Invalidate only its targets before validating this pass's rows.
            if !pass.animated.is_empty() || !self.ext.animations.is_empty() {
                pass.animated.retain(|id| self.ext.animations.contains_key(id));
                for &id in self.ext.animations.keys() {
                    if pass.animated.insert(id) {
                        if let Some(o) = self.objs.get_mut(id.0 as usize) {
                            if o.kind == Kind::Appearance {
                                self.interned_appearance_changes = self.interned_appearance_changes.saturating_add(1);
                            }
                            o.vars.bump_rev();
                        }
                    }
                }
            }
            let budget = pass.budget.clone();
            match selected {
                Some(batch) => pass.clients.extend_from_slice(batch),
                None => pass.clients.extend(self.clients.keys().copied()),
            }
            static INITIAL:std::sync::LazyLock<usize>=std::sync::LazyLock::new(||crate::settings::env_var("DMRUN_INITIAL_VIEW_BUDGET").ok().and_then(|s|s.parse().ok()).unwrap_or(24).max(1));
            let mut remaining=*INITIAL;
            let due = if selected.is_some() { None } else { self.due_native_views() };
            pass.clients.retain(|id|{
                let Some(c)=self.clients.get_mut(id) else{return false};
                if c.deferring_first_view(self.time) { return false; }
                if let Some(native) = &c.native {
                    // A connection that lags behind is better served by one later view than by all of them.
                    if native.has_view() && c.out.queued_native_views() >= MAX_UNSENT_VIEWS { return false; }
                    return !native.has_view() || due.as_ref().is_none_or(|due| due.contains(id));
                }
                if c.out.waiting_for_full(){
                    c.force_full |= c.out.take_needs_full_resync();
                    return c.force_full;
                }
                // Avoid emitting a duplicate same-`wt` view packet at end-of-tick when
                // this observer already received an early view on the same tick and its
                // eye has not moved again (nor was a full resync requested).
                if selected.is_none()
                    && !c.force_full
                    && c.early_observer_sent_tick == Some(self.tick_count)
                {
                    if let Some((eye_id, mob_id, cx, cy, z, rx, ry, step, pixel)) =
                        c.last_snapshot.as_ref().and_then(|snap| {
                            snap.eye.map(|old| {
                                (
                                    old.id,
                                    old.mob,
                                    snap.header.cx,
                                    snap.header.cy,
                                    old.z,
                                    snap.header.rx,
                                    snap.header.ry,
                                    old.step,
                                    old.pixel,
                                )
                            })
                        })
                    {
                        let _ = c;
                        let eye_unchanged = self.view_window(*id).is_some_and(|(cmob, ceye, ccenter, cext)| {
                            cmob == mob_id
                                && ceye == eye_id
                                && ccenter == (cx, cy, z)
                                && cext == (rx, ry)
                                && self.eye_step(ceye) == step
                                && self.client_eye_pixel_bits(*id) == pixel
                        });
                        if eye_unchanged {
                            return false;
                        }
                    }
                }
                let c = self.clients.get_mut(id).unwrap();
                if c.last_snapshot.is_none() && selected.is_none() && c.out.is_browser_socket(){
                    if remaining==0{return false}
                    remaining-=1;
                }
                let pending = c.out.pending_views();
                let eye_snap = (2..=5).contains(&pending).then(|| {
                    c.last_snapshot.as_ref().and_then(|snap| {
                        snap.eye.map(|old| (old.mob, old.id, snap.header.cx, snap.header.cy, old.z, old.step))
                    })
                });
                let _ = c;
                if let Some(snap_eye) = eye_snap {
                    let (eye_moved, eye_jumped) = match snap_eye {
                        None => (true, true),
                        Some((old_mob, old_eye, old_cx, old_cy, old_z, old_step)) => {
                            if let Some((cur_mob, cur_eye, (cur_cx, cur_cy, cur_z), _)) = self.view_window(*id) {
                                let cur_step = self.eye_step(cur_eye);
                                let switched = cur_mob != old_mob || cur_eye != old_eye || cur_z != old_z;
                                let jumped = switched || (cur_cx - old_cx).abs() > 1 || (cur_cy - old_cy).abs() > 1;
                                let moved = jumped || cur_cx != old_cx || cur_cy != old_cy || cur_step != old_step;
                                (moved, jumped)
                            } else {
                                (true, true)
                            }
                        }
                    };
                    if eye_jumped {
                        return true;
                    }
                    if eye_moved {
                        return if pending <= 3 {
                            true
                        } else {
                            self.tick_count.wrapping_add(u64::from(id.0)) % 2 == 0
                        };
                    }
                }
                paced(pending,self.tick_count.wrapping_add(u64::from(id.0)))
            });
            let (mut native_views, mut native_spent) = (0usize, Duration::ZERO);
            let open_mirror = match selected {
                None => self.clients.values().any(|c| c.native.is_some()),
                Some(batch) => batch
                    .iter()
                    .any(|id| self.clients.get(id).is_some_and(|c| c.native.is_some())),
            };
            if open_mirror {
                let mut mirror = std::mem::take(&mut self.caches.native_mirror);
                mirror.open(self);
                self.caches.native_mirror = mirror;
            }
            let mut browser_count = 0usize;
            let opacity_rev = self.opacity_rev;
            let view_now = self.caches.view_time.unwrap_or(self.time);
            let world_map_format = self.world_map_format();
            for &client in &pass.clients {
                let is_browser = {
                    let conn = self.clients.get_mut(&client).unwrap();
                    if conn.native.is_none() {
                        if !conn.out.is_ss14() && conn.last_map_format != world_map_format {
                            conn.last_map_format = world_map_format;
                            let _ = conn.out.send(
                                serde_json::json!({"t": "map_format", "format": world_map_format}).to_string(),
                            );
                        }
                        true
                    } else {
                        false
                    }
                };
                pass.cameras.push(None);
                if is_browser {
                    browser_count += 1;
                    if let Some((mob, eye, center @ (cx, cy, z), extent @ (rx, ry))) = self.view_window(client) {
                        let shift @ (min_dx, max_dx, min_dy, max_dy) = self.client_eye_tile_shift(client, icon_size, view_now);
                        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
                        // Sync active 16×16 SoA opacity chunks once per dirty chunk for all overlapping viewers
                        // (+2 margin covers edge_guard and departing_ground visibility windows).
                        let mob_coords = (eye != mob).then(|| self.coords(mob)).flatten();
                        sync_grid_opacity_rect_raw(
                            &mut self.grid,
                            &self.objs,
                            &mut pass.ty_opacity,
                            z,
                            cx - los_rx - 2,
                            cx + los_rx + 2,
                            cy - los_ry - 2,
                            cy + los_ry + 2,
                            opacity_rev,
                        );
                        if chunk_fanout::chunk_fanout_enabled() {
                            pass.chunks.hint_viewport(z, cx - rx + min_dx, cx + rx + max_dx, cy - ry + min_dy, cy + ry + max_dy);
                        }
                        if let Some((mx, my, mz)) = mob_coords {
                            if mz == z {
                                sync_grid_opacity_rect_raw(
                                    &mut self.grid,
                                    &self.objs,
                                    &mut pass.ty_opacity,
                                    mz,
                                    mx - los_rx - 2,
                                    mx + los_rx + 2,
                                    my - los_ry - 2,
                                    my + los_ry + 2,
                                    opacity_rev,
                                );
                            }
                        }
                        let conn = &self.clients[&client];
                        let public = (!conn.out.compact_views() && !conn.out.edge_guard()
                            && !conn.out.sight_shade() && !conn.out.view_binary() && !conn.out.ext2()
                            && !conn.out.is_ss14())
                            .then(|| self.public_window(client, mob, eye, center, extent)).flatten();
                        if let Some(key) = public {
                            let count = pass.windows.entry(key).or_default();
                            *count = count.saturating_add(1);
                        }
                        *pass.cameras.last_mut().unwrap() = Some(Camera { mob, eye, center, extent, shift, public });
                    }
                }
            }
            if !is_subpass {
                // Release buffers retained for clients that have since disconnected.
                pass.row_buffers.truncate(browser_count);
            }
            let threads = if is_subpass {
                if browser_count >= 2 {
                    parallel::view_threads()
                } else {
                    1
                }
            } else if browser_count >= 4 {
                parallel::view_threads()
            } else {
                1
            };
            let parallel_pool = if threads >= 2 { parallel::pool(threads) } else { None };
            if let Some(pool) = parallel_pool {
                let prev_chunk_stats = pass.chunks.stats;
                if prof_phases {
                    pass.phase_timings = ViewPhaseTimings::default();
                }
                let prof_prep_end = prof_phases.then(Instant::now);
                // Pre-Phase (Rayon parallel): LOS misses, cross-pass chunk validation +
                // dirty-tile discovery, and client.images spatial pre-filtering.
                self.run_parallel_prephase(pool, pass);
                let prof_los_end = prof_phases.then(Instant::now);
                #[cfg(test)]
                let setup = profile_start.map(|t| t.elapsed());

                // Phase 1 (main thread): gather visible row handles & stage Phase 2 jobs.
                let mut commits = std::mem::take(&mut pass.commits);
                let mut jobs = std::mem::take(&mut pass.jobs);
                commits.reserve(browser_count);
                jobs.reserve(browser_count);
                for i in 0..pass.clients.len() {
                    let client = pass.clients[i];
                    let pre_images = pass.pre_filtered_images.get_mut(i).and_then(Option::take);
                    if self.clients[&client].native.is_some() {
                        let start = Instant::now();
                        self.send_native_view(client);
                        native_spent += start.elapsed();
                        native_views += 1;
                    } else if !is_subpass
                        && self.try_skip_early_flushed_client(
                            client,
                            pass.cameras[i],
                            pre_images.as_deref(),
                            pass,
                            syms,
                            icon_size,
                        )
                    {
                        // Early-flushed client had zero post-SSinput scene/HUD/ext2 changes.
                    } else {
                        let start = measure.then(Instant::now);
                        let transport = self.clients[&client].out.view_start();
                        if let Some(direct_sent) = self.prepare_view_job(client, transport, pass.cameras[i], pre_images.as_deref(), pass, &budget, syms, icon_size, start, is_subpass, &mut commits, &mut jobs) {
                            // Shared public window or early fallback ran directly on main thread.
                            if direct_sent {
                                any_sent = true;
                                if let Some(ref mut out) = sent_out {
                                    out.push(client);
                                }
                            }
                            self.send_map_cursor(client, syms.mouse_pointer_icon);
                            if let Some(start) = start {
                                let cost = start.elapsed() + Duration::from_micros(100);
                                estimated_regular_cost += cost;
                                let sample = &mut self.clients.get_mut(&client).unwrap().input_observer_view_cost;
                                *sample = Some(sample.map_or(cost, |old| cost.max(old.mul_f32(0.95))));
                            }
                        }
                    }
                    if let Some(mut buf) = pre_images {
                        buf.clear();
                        pass.image_buf_pool.push(buf);
                    }
                }

                // Freeze `commits` and bind read-only borrowed slices before entering Rayon.
                for (commit, job) in commits.iter().zip(jobs.iter_mut()) {
                    job.old_atoms = rows::HandleSlice::from_slice(&commit.snap.atoms.order);
                    job.incoming_atoms = rows::HandleSlice::from_slice(&commit.incoming_atoms);
                    job.atom_patches = rows::PatchSlice::from_slice(&commit.atom_patches);
                    job.old_screen = rows::HandleSlice::from_slice(&commit.snap.screen.order);
                    job.incoming_screen = rows::HandleSlice::from_slice(&commit.incoming_screen);
                    job.screen_patches = rows::PatchSlice::from_slice(&commit.screen_patches);
                    job.sight_shade = parallel::BoolSlice::from_rc(&commit.snap.sight_shade);
                    job.sight_opaque = parallel::BoolSlice::from_rc(&commit.snap.sight_opaque);
                    job.sight_turf_opaque = parallel::BoolSlice::from_rc(&commit.snap.sight_turf_opaque);
                }

                // Phase 2 (Rayon parallel): delta diff, pose deltas, order runs, dictionary & JSON wire encode.
                let prof_p1_end = prof_phases.then(Instant::now);
                #[cfg(test)]
                let gathered = profile_start.map(|t| t.elapsed());
                if !jobs.is_empty() {
                    let min_parallel = if is_subpass { 2 } else { 4 };
                    // SAFETY: `commits` is immutable and lives until Phase 3 below; workers
                    // only read `WireRow` / `bool` slices owned by `commits`.
                    unsafe {
                        parallel::run_encode_jobs(pool, &pass.dictionary, &mut jobs, min_parallel);
                    }
                }
                let prof_p2_end = prof_phases.then(Instant::now);
                let prof_jobs_n = jobs.len();

                // Phase 3 (main thread): commit snapshot state & enqueue wire buffers in deterministic order.
                #[cfg(test)]
                let encoded = profile_start.map(|t| (t.elapsed(), jobs.len()));
                for (mut commit, mut job) in commits.drain(..).zip(jobs.drain(..)) {
                    let client = commit.client;
                    let mut snap = commit.snap;
                    if !commit.same_atoms {
                        let atoms = Rc::make_mut(&mut snap.atoms);
                        if !commit.atom_patches.is_empty() {
                            for (idx, row) in commit.atom_patches.drain(..) {
                                atoms.order[idx] = row;
                            }
                        } else {
                            std::mem::swap(&mut atoms.order, &mut commit.incoming_atoms);
                            commit.incoming_atoms.clear();
                        }
                        atoms.index = job.atom_index;
                    }
                    if !commit.same_screen {
                        if !commit.screen_patches.is_empty() {
                            for (idx, row) in commit.screen_patches.drain(..) {
                                snap.screen.order[idx] = row;
                            }
                        } else {
                            std::mem::swap(&mut snap.screen.order, &mut commit.incoming_screen);
                            commit.incoming_screen.clear();
                        }
                        snap.screen.index = job.screen_index;
                        snap.rebuild_screen_fast(icon_size);
                        if job.header.pipeline && !snap.screen_has_images {
                            let catalog = self.catalog_for(client).map(crate::i18n::Catalog::id);
                            if !self.try_install_hud_watch(client, &snap, icon_size, catalog, None) {
                                snap.hud_watch_failed = true;
                            }
                        }
                    }
                    pass.row_buffers.push(parallel::RowBuffers {
                        atoms: commit.incoming_atoms,
                        atom_patches: commit.atom_patches,
                        screen: commit.incoming_screen,
                        screen_patches: commit.screen_patches,
                    });
                    snap.known_appearances = job.known_appearances;
                    snap.known_layers = job.known_layers;
                    snap.edge_guard = job.edge_guard;
                    snap.eye = Some(job.eye_state);
                    snap.client_anim = job.client_anim;
                    snap.header = job.header;
                    let c = self.clients.get_mut(&client).unwrap();
                    c.binary_seq = job.binary_seq;
                    let client_sent = match job.output.take() {
                        Some(parallel::Phase2Output::Text(is_delta, packet)) => {
                            let _ = c.out.send_view_traced(is_delta, packet, commit.transport, commit.moving);
                            true
                        }
                        Some(parallel::Phase2Output::Binary(is_delta, packet)) => {
                            let _ = c.out.send_view_binary(is_delta, packet, commit.transport, commit.moving);
                            true
                        }
                        Some(parallel::Phase2Output::Ss14(packet)) => {
                            let _ = c.out.send_ss14_view(packet);
                            true
                        }
                        None => false,
                    };
                    c.last_snapshot = Some(snap);
                    if client_sent {
                        any_sent = true;
                        if let Some(ref mut out) = sent_out {
                            out.push(client);
                        }
                        if is_subpass {
                            let mut dedup = commit.early_dedup;
                            if let Some(ref mut d) = dedup {
                                d.mount = job.eye_state.mount;
                            }
                            self.caches.early_input_views.set_dedup(client, dedup);
                        }
                    }
                    self.send_map_cursor(client, syms.mouse_pointer_icon);
                    if let Some(start) = commit.measure_start {
                        let cost = start.elapsed() + Duration::from_micros(100);
                        estimated_regular_cost += cost;
                        let sample = &mut self.clients.get_mut(&client).unwrap().input_observer_view_cost;
                        *sample = Some(sample.map_or(cost, |old| cost.max(old.mul_f32(0.95))));
                    }
                }
                #[cfg(test)]
                if let (Some(start), Some(setup), Some(gathered), Some((encoded, count))) =
                    (profile_start, setup, gathered, encoded)
                {
                    eprintln!("[fanout-us] clients={browser_count} jobs={count} setup={} gather={} encode={} commit={}",
                        setup.as_micros(), (gathered - setup).as_micros(), (encoded - gathered).as_micros(),
                        (start.elapsed() - encoded).as_micros());
                }
                let prof_p3_end = prof_phases.then(Instant::now);
                if let (Some(t0), Some(t_prep), Some(t_los), Some(t_p1), Some(t_p2), Some(t_p3)) =
                    (prof_t0, prof_prep_end, prof_los_end, prof_p1_end, prof_p2_end, prof_p3_end)
                {
                    let total_us = t_p3.duration_since(t0).as_micros();
                    if total_us >= 3_000 || self.tick_count % 20 == 0 {
                        let pt = &pass.phase_timings;
                        let st = pass.chunks.stats;
                        eprintln!(
                            "[view-phases] tick={} clients={} jobs={} skip={} tot_us={} prep={} los={} p1={} (sight={} img={} chunk={} perim={} scr={} ext2={}[n={},rows={}]) p2={} p3={} same_a={} same_s={} ext_chg={} ch_hit={} ch_reval={} ch_reb={} ch_surg={} int_ep={} op_rev={} bud_rows={} bud_mb={}",
                            self.tick_count,
                            browser_count,
                            prof_jobs_n,
                            pt.fast_skipped,
                            total_us,
                            t_prep.duration_since(t0).as_micros(),
                            t_los.duration_since(t_prep).as_micros(),
                            t_p1.duration_since(t_los).as_micros(),
                            pt.eye_sight_ns / 1000,
                            pt.images_ns / 1000,
                            pt.chunks_ns / 1000,
                            pt.perim_ns / 1000,
                            pt.screen_ns / 1000,
                            pt.ext2_ns / 1000,
                            pt.ext2_clients,
                            pt.total_ext2_rows,
                            t_p2.duration_since(t_p1).as_micros(),
                            t_p3.duration_since(t_p2).as_micros(),
                            pt.same_atoms,
                            pt.same_screen,
                            pt.ext_changed,
                            st.in_pass_hits.saturating_sub(prev_chunk_stats.in_pass_hits),
                            st.cross_pass_revalidations.saturating_sub(prev_chunk_stats.cross_pass_revalidations),
                            st.rebuilds.saturating_sub(prev_chunk_stats.rebuilds),
                            st.surgical_tile_reuses.saturating_sub(prev_chunk_stats.surgical_tile_reuses),
                            self.interned_appearance_changes,
                            self.opacity_rev,
                            budget.rows.get(),
                            budget.bytes.get() >> 20,
                        );
                    }
                }
                pass.commits = commits;
                pass.jobs = jobs;
            } else {
                // Zero-overhead direct single-threaded fast path.
                for i in 0..pass.clients.len() {
                    let client = pass.clients[i];
                    if self.clients[&client].native.is_some() {
                        let start = Instant::now();
                        self.send_native_view(client);
                        native_spent += start.elapsed();
                        native_views += 1;
                    } else if !is_subpass
                        && self.try_skip_early_flushed_client(
                            client,
                            pass.cameras[i],
                            None,
                            pass,
                            syms,
                            icon_size,
                        )
                    {
                        // Early-flushed client had zero post-SSinput scene/HUD/ext2 changes.
                    } else {
                        let start = measure.then(Instant::now);
                        let sent = self.send_view(client, pass.cameras[i], pass, &budget, syms, icon_size, is_subpass);
                        if sent {
                            any_sent = true;
                            if let Some(ref mut out) = sent_out {
                                out.push(client);
                            }
                        }
                        self.send_map_cursor(client, syms.mouse_pointer_icon);
                        if let Some(start) = start {
                            let cost = start.elapsed() + Duration::from_micros(100);
                            estimated_regular_cost += cost;
                            let sample = &mut self.clients.get_mut(&client).unwrap().input_observer_view_cost;
                            *sample = Some(sample.map_or(cost, |old| cost.max(old.mul_f32(0.95))));
                        }
                    }
                }
            }
            if self.tick_count % 1200 == 1 && crate::settings::env_var_os("DMRUN_VIEW_CACHE_STATS").is_some() {
                eprintln!("[view-cache] rows={} bytes={}", budget.rows.get(), budget.bytes.get());
            }
            self.caches.native_mirror.close();
            self.caches.native_pace.record(native_views, native_spent);
            pass.multi_turfs.clear();
            pass.multi_turf_chunks.clear();
            if selected.is_some() {
                // Early single-client observer subpass: advance per-pass validation epochs
                // without evicting other clients' cached chunks, tiles, or world rows.
                pass.tiles.finish_subpass();
                pass.chunks.finish_subpass();
                pass.builder.finish_subpass();
                pass.perim_pass = pass.perim_pass.wrapping_add(1).max(1);
            } else {
                pass.tiles.clear();
                pass.builder.finish_pass();
                pass.chunks.clear_with_budget(&budget);
                let finished_perim = pass.perim_pass;
                pass.perim_chunks.retain(|_, e| e.pass == finished_perim);
                pass.perim_pass = pass.perim_pass.wrapping_add(1).max(1);
            }
            pass.preval_jobs.clear();
            pass.image_jobs.clear();
            for slot in pass.pre_filtered_images.drain(..) {
                if let Some(mut buf) = slot {
                    buf.clear();
                    pass.image_buf_pool.push(buf);
                }
            }
            if selected.is_none() {
                pass.image_buf_pool.truncate(browser_count);
            }
            pass.image_item_scratch.clear();
            pass.transitions.clear();
            pass.windows.clear();
            pass.transition_bytes = 0;
            pass.clients.clear();
            pass.cameras.clear();
            pass.appearances.clear();
            pass.mob_dir_lights.clear();
            pass.ext2_lights.clear();
            pass.scratch.clear();
            pass.builder.inputs.clear();
            if pass.builder.buf.capacity() > 1024 * 1024 { pass.builder.buf = String::new(); }
        }
        self.caches.view_pass = Some(storage);
        if let Some(start) = regular_start {
            self.caches.input_observer_steps.regular_view_cost = start.elapsed().max(estimated_regular_cost);
        }
        if reuse_opacity {
            LOS_CACHE.with(|cell| cell.borrow_mut().opacity_pass = false);
        }
        any_sent
    }

    /// Whose turn it is, or None for everyone. Players who act or move go first and nobody waits past `MAX_WAIT` passes.
    pub(super) fn due_native_views(&mut self) -> Option<crate::fast::HashSet<ObjId>> {
        const MAX_WAIT: u8 = 8;
        let tick = Duration::from_secs_f32((self.tick_lag() * 0.1).max(0.001));
        let capacity = self.caches.native_pace.capacity(tick, self.tick_start.elapsed());
        let shown_count = self
            .clients
            .values()
            .filter(|c| {
                c.native.as_ref().is_some_and(|n| n.has_view())
                    && c.out.queued_native_views() < MAX_UNSENT_VIEWS
            })
            .count();
        if shown_count <= capacity { return None; }
        let mut queue: Vec<(std::cmp::Reverse<u8>, ObjId)> = Vec::with_capacity(shown_count);
        for (&id, c) in &self.clients {
            if c.native.as_ref().is_some_and(|n| n.has_view())
                && c.out.queued_native_views() < MAX_UNSENT_VIEWS
            {
                queue.push((std::cmp::Reverse(0), id));
            }
        }
        for (rank, id) in &mut queue {
            let center = self.view_window(*id).map(|(_, _, center, _)| center);
            let native = self.clients.get_mut(id).and_then(|c| c.native.as_mut()).unwrap();
            let waited = native.wait_turn();
            let weight = if native.acted() || native.left(center) { 3 } else if native.quiet() { 1 } else { 2 };
            *rank = std::cmp::Reverse(if waited >= MAX_WAIT { u8::MAX } else { waited * weight });
        }
        queue.sort_unstable();
        let overdue = queue.iter().take_while(|(rank, _)| rank.0 == u8::MAX).count();
        queue.truncate(capacity.max(overdue));
        Some(queue.into_iter().map(|(_, id)| {
            self.clients.get_mut(&id).and_then(|c| c.native.as_mut()).unwrap().take_turn();
            id
        }).collect())
    }

    fn send_map_cursor(&mut self, client: ObjId, cursor_sym: Option<Sym>) {
        let raw = cursor_sym.and_then(|sym| self.obj(client)?.vars.get_sym(sym));
        let icon = match raw {
            None | Some(Value::Null) => Value::Null,
            Some(v) => {
                let cloned = v.clone();
                self.icon_var_value(cloned)
            }
        };
        let text;
        let path = match &icon {
            Value::Resource(path) => path.as_ref(),
            Value::Text(value) => {
                text = value.flat();
                text.trim()
            }
            _ => "",
        };
        let cursor = (!path.is_empty()).then_some(path);
        let c = self.clients.get_mut(&client).unwrap();
        // A client can receive cursor updates before it has an eye on the map.
        let snapshot = c.last_snapshot.as_mut().unwrap_or_else(|| c.spare_snapshot.get_or_insert_with(ViewSnapshot::default));
        if snapshot.last_cursor.as_ref().is_some_and(|last| last.as_deref() == cursor) {
            return;
        }
        let msg = serde_json::json!({"t": "map_cursor", "cursor": cursor}).to_string();
        if c.out.send(msg).is_ok() {
            snapshot.last_cursor = Some(cursor.map(str::to_owned));
        }
    }

    /// Walk up a movable eye's containment chain until its immediate turf carrier
    /// (matching `pixel_ops::atom_carrier_and_turf`) so nested eyes (e.g. inside a
    /// bodybag inside a carried crate/locker) inherit their turf carrier's smooth
    /// `step_x`/`step_y`.
    fn eye_turf_carrier(&self, eye: ObjId) -> Option<&Obj> {
        let mut cur = eye;
        for _ in 0..64 {
            let o = self.obj(cur)?;
            if !o.kind.is_movable() {
                return None;
            }
            let loc_id = o.loc?;
            let loc = self.obj(loc_id)?;
            if loc.kind == Kind::Turf {
                return Some(o);
            }
            if !loc.kind.is_movable() {
                return None;
            }
            cur = loc_id;
        }
        None
    }

    fn eye_step(&self, eye: ObjId) -> [i32; 2] {
        self.eye_turf_carrier(eye).map_or([0, 0], |o| {
            let (sx, sy, ..) = self.atom_bounds_i32(o);
            [sx, sy]
        })
    }

    pub(super) fn view_window(&self, client: ObjId) -> Option<(ObjId, ObjId, (i32, i32, i32), (i32, i32))> {
        let mob = self.client_mob(client)?;
        let eye = self.obj(client)?.vars.get_sym(sym::EYE).and_then(Value::as_ref).unwrap_or(mob);
        Some((mob, eye, self.coords(eye)?, self.client_view_extent(client)))
    }

    fn client_eye_pixel(&self, client: ObjId) -> [f32; 2] {
        let Some(c) = self.obj(client) else { return [0.0, 0.0] };
        let num = |k: Sym| c.vars.get_sym(k).and_then(Value::as_num).filter(|n| n.is_finite()).unwrap_or(0.0);
        let px = num(sym::PIXEL_X) + num(sym::PIXEL_W);
        let py = num(sym::PIXEL_Y) + num(sym::PIXEL_Z);
        [
            if px.is_finite() && px != 0.0 { px } else { 0.0 },
            if py.is_finite() && py != 0.0 { py } else { 0.0 },
        ]
    }

    fn client_eye_pixel_bits(&self, client: ObjId) -> [u32; 2] {
        let [px, py] = self.client_eye_pixel(client);
        [px.to_bits(), py.to_bits()]
    }

    fn serialize_client_anim(&self, client: ObjId, now: f32) -> Option<String> {
        if !self.ext.animations.contains_key(&client) {
            return None;
        }
        let mut json = String::with_capacity(96);
        if !self.write_anim_tracks_json(&mut json, client, now, None) {
            return None;
        }
        (json.len() <= MAX_CLIENT_ANIM_BYTES).then_some(json)
    }

    /// Lowest and highest x, then y, of the client's pixel offset while its animations run.
    fn client_eye_pixel_range(&self, client: ObjId, now: f32) -> (f32, f32, f32, f32) {
        let Some(c) = self.obj(client) else { return (0.0, 0.0, 0.0, 0.0) };
        let num = |k: Sym| c.vars.get_sym(k).and_then(Value::as_num).filter(|n| n.is_finite()).unwrap_or(0.0);
        let (mut x_min, mut x_max) = { let v = num(sym::PIXEL_X); (v, v) };
        let (mut w_min, mut w_max) = { let v = num(sym::PIXEL_W); (v, v) };
        let (mut y_min, mut y_max) = { let v = num(sym::PIXEL_Y); (v, v) };
        let (mut z_min, mut z_max) = { let v = num(sym::PIXEL_Z); (v, v) };
        if let Some(tracks) = self.ext.animations.get(&client) {
            for t in tracks {
                if t.loops > 0 && t.start + t.duration() * t.loops as f32 <= now {
                    continue;
                }
                for st in &t.steps {
                    for &(k, ref from, ref to) in &st.vars {
                        for val in [from.as_f64(), to.as_f64()].into_iter().flatten() {
                            let v = val as f32;
                            if !v.is_finite() { continue; }
                            match k {
                                "x" => { x_min = x_min.min(v); x_max = x_max.max(v); }
                                "w" => { w_min = w_min.min(v); w_max = w_max.max(v); }
                                "y" => { y_min = y_min.min(v); y_max = y_max.max(v); }
                                "z" => { z_min = z_min.min(v); z_max = z_max.max(v); }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        ((x_min + w_min).min(0.0), (x_max + w_max).max(0.0), (y_min + z_min).min(0.0), (y_max + z_max).max(0.0))
    }

    pub(super) fn client_eye_tile_shift(&self, client: ObjId, icon_size: (u16, u16), now: f32) -> (i32, i32, i32, i32) {
        let (total_min_x, total_max_x, total_min_y, total_max_y) = self.client_eye_pixel_range(client, now);
        if total_min_x == 0.0 && total_max_x == 0.0 && total_min_y == 0.0 && total_max_y == 0.0 {
            return (0, 0, 0, 0);
        }
        let iw = f32::from(icon_size.0.max(1));
        let ih = f32::from(icon_size.1.max(1));
        // Only DMRun view streams can use the extra rows. DreamSeeker's
        // grid window has a separate sizing policy. Avoid another extent
        // lookup for camera shake and offsets within the existing margin.
        let limit = MAX_EYE_PIXEL_TILE_SHIFT;
        let long_pan = total_max_x.max(-total_min_x) > iw * limit as f32
            || total_max_y.max(-total_min_y) > ih * limit as f32;
        let (max_x, max_y) = if long_pan && self.clients.get(&client).is_some_and(|c| c.native.is_none()) {
            let (rx, ry) = self.client_view_extent(client);
            (eye_shift_limit(rx), eye_shift_limit(ry))
        } else {
            (limit, limit)
        };
        let dead_x = iw * EYE_PIXEL_SHIFT_DEADZONE_FRAC;
        let dead_y = ih * EYE_PIXEL_SHIFT_DEADZONE_FRAC;
        let min_dx = if total_min_x >= -dead_x {
            0
        } else {
            ((total_min_x / iw).floor() as i32).clamp(-max_x, 0)
        };
        let max_dx = if total_max_x <= dead_x {
            0
        } else {
            ((total_max_x / iw).ceil() as i32).clamp(0, max_x)
        };
        let min_dy = if total_min_y >= -dead_y {
            0
        } else {
            ((total_min_y / ih).floor() as i32).clamp(-max_y, 0)
        };
        let max_dy = if total_max_y <= dead_y {
            0
        } else {
            ((total_max_y / ih).ceil() as i32).clamp(0, max_y)
        };
        (min_dx, max_dx, min_dy, max_dy)
    }

    fn eye_mount(&self, eye: Eye, syms: ViewSyms) -> Option<ObjId> {
        if eye.id != eye.mob { return None; }
        let rider = self.obj(eye.mob)?;
        let mount = rider.vars.get_sym(syms.buckled?)?.as_ref()?;
        if mount == eye.id { return None; }
        let vehicle = self.obj(mount)?;
        let turf = rider.loc?;
        if vehicle.loc != Some(turf) || self.obj(turf)?.kind != Kind::Turf
            || !self.is_subtype(vehicle.ty, syms.ty_vehicle_ridden?) || wire_glide(vehicle) < 0.0 {
            return None;
        }
        let (sx, sy, ..) = self.atom_bounds_i32(vehicle);
        if eye.step != [sx, sy] { return None; }
        let Value::List(riders) = vehicle.vars.get_sym(syms.buckled_mobs?)? else { return None; };
        let seated = riders.borrow().items.iter().any(|v| v.as_ref() == Some(eye.mob));
        seated.then_some(mount)
    }

    fn public_window(&self, client: ObjId, mob: ObjId, eye: ObjId, center: (i32, i32, i32), extent: (i32, i32)) -> Option<Window> {
        if mob != eye { return None; }
        if self.client_eye_pixel_bits(client) != [0, 0] || self.ext.animations.contains_key(&client) {
            return None;
        }
        let c = self.obj(client)?;
        if [sym::SCREEN, sym::IMAGES].iter().any(|&k| matches!(c.vars.get_sym(k), Some(Value::List(l)) if !l.borrow().items.is_empty())) {
            return None;
        }
        let see = self.obj(mob)?.vars.get_sym(sym::SEE_INVISIBLE).and_then(Value::as_num).unwrap_or(0.0);
        let sight_flags = self.sight_flags(mob);
        if sight_flags & (BLIND | SEE_SELF) == (BLIND | SEE_SELF) { return None; }
        Some(Window { center, extent, sight_flags, see: see.to_bits(), catalog: self.catalog_for(client).map(crate::i18n::Catalog::id) })
    }

    pub(super) fn sight_flags(&self, mob: ObjId) -> i32 {
        self.obj(mob).and_then(|o| o.vars.get_sym(sym::SIGHT)).and_then(Value::as_num).unwrap_or(0.0) as i32
    }

    fn client_perspective(&self, client: ObjId) -> i32 {
        self.obj(client)
            .and_then(|o| o.vars.get_sym(sym::PERSPECTIVE))
            .and_then(Value::as_num)
            .unwrap_or(0.0) as i32
    }

    fn atom_contains(&self, container: ObjId, mut target: ObjId) -> bool {
        for _ in 0..16 {
            let Some(loc) = self.obj(target).and_then(|o| o.loc) else {
                return false;
            };
            if loc == container {
                return true;
            }
            target = loc;
        }
        false
    }

    fn eye_uses_ray_fow(&self, mob: ObjId, eye: ObjId, perspective: i32) -> bool {
        eye == mob || (perspective & 1 != 0 && self.atom_contains(eye, mob))
    }

    /// True exactly when `eye_sight` would return `EyeSight::None` (pure `BLIND`
    /// without `SEE_*` overrides, or an out-of-range / cross-Z `MOB_PERSPECTIVE` eye).
    fn eye_sight_blocked(&self, client: ObjId, mob: ObjId, eye: ObjId, center: (i32, i32, i32), rx: i32, ry: i32) -> bool {
        let flags = self.sight_flags(mob);
        let blind = flags & BLIND != 0;
        if blind && flags & BLIND_OVERRIDE_MASK == 0 {
            return true;
        }
        let see_all_atoms = (flags & SEE_THRU != 0)
            || (flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) == (SEE_MOBS | SEE_OBJS | SEE_TURFS);
        if !blind && eye == mob && see_all_atoms {
            return false;
        }
        let perspective = self.client_perspective(client);
        let origin = if eye == mob || perspective & 1 != 0 { Some(center) } else { self.coords(mob) };
        origin
            .filter(|&(x, y, z)| z == center.2 && (x - center.0).abs() <= 2 * rx && (y - center.1).abs() <= 2 * ry)
            .is_none()
    }

    #[allow(clippy::too_many_arguments)]
    fn eye_sight_cached(
        &self,
        client: ObjId,
        mob: ObjId,
        eye: ObjId,
        center: (i32, i32, i32),
        rx: i32,
        ry: i32,
        use_ray_los: bool,
        eye_step: [i32; 2],
        prev_delta: [i32; 2],
        cached: &mut Option<CachedClientLos>,
    ) -> EyeSight {
        let flags = self.sight_flags(mob);
        let perspective = self.client_perspective(client);
        let ray_fow = use_ray_los && self.eye_uses_ray_fow(mob, eye, perspective);
        let mob_coords = if eye == mob || perspective & 1 != 0 {
            None
        } else {
            self.coords(mob)
        };
        if let Some(entry) = cached.as_ref() {
            if entry.matches(
                self,
                mob,
                eye,
                center,
                rx,
                ry,
                eye_step,
                prev_delta,
                flags,
                perspective,
                ray_fow,
                mob_coords,
            ) {
                return entry.sight.to_eye_sight();
            }
        }
        let sight = self.eye_sight(client, mob, eye, center, rx, ry, use_ray_los, eye_step, prev_delta);
        let vp_opacity_rev = match &sight {
            EyeSight::Remote { x, y, rx: srx, ry: sry, los: Some(_), .. } => {
                self.grid.viewport_opacity_rev_hash(
                    center.2,
                    *x - *srx,
                    *x + *srx,
                    *y - *sry,
                    *y + *sry,
                    self.opacity_rev,
                )
            }
            _ => 0,
        };
        let (eff_step, eff_prev) = if ray_fow { (eye_step, prev_delta) } else { ([0, 0], [0, 0]) };
        *cached = Some(CachedClientLos {
            vm_id: self as *const Vm as usize,
            global_opacity_rev: std::cell::Cell::new(self.opacity_rev),
            vp_opacity_rev,
            mob,
            eye,
            center,
            los_extent: (rx, ry),
            eye_step: eff_step,
            prev_delta: eff_prev,
            sight_flags: flags,
            perspective,
            ray_fow,
            mob_coords,
            sight: CachedEyeSight::from_eye_sight(&sight),
        });
        sight
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn eval_perim_obj_shift(
        obj_id: ObjId,
        obj: &Obj,
        iw: f32,
        ih: f32,
        half_w: f32,
        half_h: f32,
        ty_default_pixel: &mut Vec<(usize, bool)>,
        perim_objs: &mut HashMap<ObjId, PerimObjEntry>,
    ) -> Option<(i16, i16, u32)> {
        if obj.kind != Kind::Obj {
            return None;
        }
        if !obj.vars.may_have_own_pixel_shift() && !eval_obj_has_default_pixel(obj, ty_default_pixel) {
            return None;
        }
        let rev = obj.vars.rev();
        if let Some(cached) = perim_objs.get(&obj_id) {
            if cached.birth == obj.birth && cached.rev == rev && rev != VarStore::LAST_REV {
                return cached.shift;
            }
        }
        let num = |k| obj.vars.get_sym(k).and_then(Value::as_num).unwrap_or(0.0);
        let ox = num(sym::PIXEL_X) + num(sym::PIXEL_W);
        let oy = num(sym::PIXEL_Y) + num(sym::PIXEL_Z);
        let shift = if ox.abs() < half_w && oy.abs() < half_h {
            None
        } else {
            let inv = obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).unwrap_or(0.0);
            if inv >= 101.0 {
                None
            } else {
                let dx = (ox / iw).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
                let dy = (oy / ih).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
                Some((dx, dy, inv.to_bits()))
            }
        };
        if rev != VarStore::LAST_REV {
            if perim_objs.len() >= 16_384 && !perim_objs.contains_key(&obj_id) {
                perim_objs.clear();
            }
            perim_objs.insert(obj_id, PerimObjEntry { birth: obj.birth, rev, shift });
        }
        shift
    }

    fn eye_sight(&self, client: ObjId, mob: ObjId, eye: ObjId, center: (i32, i32, i32), rx: i32, ry: i32, use_ray_los: bool, eye_step: [i32; 2], prev_delta: [i32; 2]) -> EyeSight {
        let flags = self.sight_flags(mob);
        let blind = flags & BLIND != 0;
        if blind && flags & BLIND_OVERRIDE_MASK == 0 { return EyeSight::None; }
        let see_all_atoms = (flags & SEE_THRU != 0)
            || (flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) == (SEE_MOBS | SEE_OBJS | SEE_TURFS);
        if !blind && eye == mob && see_all_atoms { return EyeSight::All; }
        let perspective = self.client_perspective(client);
        let origin = if eye == mob || perspective & 1 != 0 { Some(center) } else { self.coords(mob) };
        let Some((x, y, z)) = origin.filter(|&(x, y, z)| z == center.2 && (x - center.0).abs() <= 2 * rx
            && (y - center.1).abs() <= 2 * ry) else { return EyeSight::None };
        let (los, opaque, turf_opaque) = if blind || see_all_atoms {
            (None, None, None)
        } else if use_ray_los && self.eye_uses_ray_fow(mob, eye, perspective) {
            let (l, o, to) = self.ray_line_of_sight(x, y, z, rx, ry, eye_step, prev_delta);
            (Some(l), Some(o), Some(to))
        } else {
            let l = self.visual_line_of_sight_seen(x, y, z, rx, ry);
            (Some(l), None, None)
        };
        EyeSight::Remote { x, y, rx, ry, los, opaque, turf_opaque, flags, blind, mob }
    }

    fn vis_contents_is_empty(&self, id: ObjId) -> bool {
        let list = self.vis_contents_lists.get(&id).or_else(|| {
            self.obj(id)?.vars.get_sym(sym::VIS_CONTENTS).and_then(|v| {
                if let Value::List(list) = v { Some(list) } else { None }
            })
        });
        list.is_none_or(|list| list.borrow().items.is_empty())
    }

    fn edge_guard_layers_are_static(&self, obj: &Obj) -> bool {
        for sym_k in [sym::OVERLAYS, sym::UNDERLAYS] {
            let Some(Value::List(list)) = obj.vars.get_sym(sym_k) else { continue };
            for item in &list.borrow().items {
                if let Value::Ref(rid) = *item {
                    let Some(layer) = self.obj(rid) else { return false };
                    let is_appearance = layer.kind == Kind::Appearance
                        || self.has_type_flag(layer.ty, tflags::MUTABLE_APPEARANCE | tflags::IMAGE);
                    if !is_appearance
                        || layer.loc.is_some()
                        || !layer.contents.is_empty()
                        || !self.vis_contents_is_empty(rid)
                        || matches!(
                            layer.vars.get_sym(sym::RENDER_SOURCE),
                            Some(Value::Text(s)) if !s.is_empty()
                        )
                    {
                        return false;
                    }
                    for nested_k in [sym::OVERLAYS, sym::UNDERLAYS] {
                        if let Some(Value::List(nl)) = layer.vars.get_sym(nested_k) {
                            if !nl.borrow().items.is_empty() {
                                return false;
                            }
                        }
                    }
                }
            }
        }
        true
    }

    fn edge_guard_visuals_are_local(&self, id: ObjId, see: f32, syms: ViewSyms) -> bool {
        let visuals = self.vis_contents_lists.get(&id).or_else(|| {
            self.obj(id)?.vars.get_sym(sym::VIS_CONTENTS).and_then(|v| {
                if let Value::List(list) = v { Some(list) } else { None }
            })
        });
        let Some(visuals) = visuals else { return true };
        let items = visuals.borrow();
        if items.items.is_empty() {
            return true;
        }
        let Some(turf) = self.obj(id).filter(|o| o.kind == Kind::Turf) else {
            return false;
        };
        let turf_light = syms
            .lighting_object
            .and_then(|k| turf.vars.get_sym(k))
            .and_then(Value::as_ref);
        items.items.iter().all(|item| {
            let Value::Ref(child_id) = *item else { return false };
            let Some(child) = self.obj(child_id) else { return false };
            // tg represents each turf's light on that turf's appearance.
            // The lighting object must be owned by this turf and have no children.
            if Some(child.ty) == syms.ty_lighting_object {
                return turf_light == Some(child_id)
                    && child.loc.is_none()
                    && child.contents.is_empty()
                    && syms
                        .affected_turf
                        .and_then(|k| child.vars.get_sym(k))
                        .and_then(Value::as_ref)
                        == Some(id)
                    && self.vis_contents_is_empty(child_id);
            }
            // Also allow pure nullspace, non-interactive leaf visual overlays attached to a
            // turf (such as gas overlays like water_vapor/plasma/miasma or pool/liquid turf
            // overlays), while rejecting world-located objects, mobs, multi-Z lower turfs,
            // render_source mirrors, hidden overlays, and containers/nested vis_contents.
            child.kind == Kind::Obj
                && child.loc.is_none()
                && child.contents.is_empty()
                && self.vis_contents_is_empty(child_id)
                && child.vars.get_sym(sym::MOUSE_OPACITY).and_then(Value::as_num) == Some(0.0)
                && {
                    let inv = child
                        .vars
                        .get_sym(sym::INVISIBILITY)
                        .and_then(Value::as_num)
                        .unwrap_or(0.0);
                    inv < 101.0 && (inv <= 0.0 || inv <= see)
                }
                && !matches!(
                    child.vars.get_sym(sym::RENDER_SOURCE),
                    Some(Value::Text(s)) if !s.is_empty()
                )
                && self.edge_guard_layers_are_static(child)
        })
    }

    fn revoke_departing_ground(&self, snap: &mut ViewSnapshot, eye: Eye, header: Header) -> Vec<(i32, i32)> {
        let revision = self.grid.level_opacity_revision(eye.z, self.opacity_rev);
        let previous_revision = std::mem::replace(&mut snap.opacity_revision, revision);
        let old = snap.header;
        if !snap.eye.is_some_and(|e| e.z == eye.z && e.id == eye.id && e.mob == eye.mob)
            || old.rx != header.rx || old.ry != header.ry
            || (old.cx - header.cx).abs() > 1 || (old.cy - header.cy).abs() > 1
        {
            snap.departing_ground.clear();
            return Vec::new();
        }
        let (rx, ry) = (header.rx, header.ry);
        let distance = |x: i32, y: i32| ((x - header.cx).abs() - rx).max((y - header.cy).abs() - ry);
        let moved = (old.cx, old.cy) != (header.cx, header.cy);
        if moved {
            snap.departing_ground.retain(|&(x, y), _| (1..=2).contains(&distance(x, y)));
            for y in old.cy - ry - 1..=old.cy + ry + 1 {
                let row = self.grid.row_slice(y, eye.z);
                // Only the part of the old view outside the new rectangle can linger.
                let old_left = old.cx - rx - 1;
                let old_right = old.cx + rx + 1;
                let (left, right) = if (y - header.cy).abs() > ry {
                    (old_right + 1, old_right + 1)
                } else {
                    (header.cx - rx, header.cx + rx + 1)
                };
                for x in (old_left..left).chain(right..=old_right) {
                    if self.grid.get_in_row(row, x, y, eye.z).is_some_and(|id| snap.atoms.index.contains_key(&id)) {
                        snap.departing_ground.insert((x, y), (old.cx, old.cy));
                    }
                }
            }
        }
        if previous_revision == revision || snap.departing_ground.is_empty() { return Vec::new(); }
        let (lx, ly) = (rx + 2, ry + 2);
        let now = self.visual_line_of_sight_seen(header.cx, header.cy, eye.z, lx, ly);
        let at = |mask: &[bool], cx, cy, x, y| {
            mask[((y - cy + ly) * (2 * lx + 1) + x - cx + lx) as usize]
        };
        let mut revoked = Vec::new();
        let mut origin_masks: smallvec::SmallVec<[((i32, i32), Rc<[bool]>); 4]> = smallvec::SmallVec::new();
        snap.departing_ground.retain(|&(x, y), origin| {
            // A shift alone may change visibility. Recheck the original eye
            // position to tell that apart from a real change in obstruction.
            if at(&now, header.cx, header.cy, x, y) { return true; }
            let (cx, cy) = *origin;
            let old_eye = if let Some((_, mask)) = origin_masks.iter().find(|(pos, _)| *pos == (cx, cy)) {
                mask
            } else {
                let mask = self.visual_line_of_sight_seen(cx, cy, eye.z, lx, ly);
                origin_masks.push(((cx, cy), mask));
                &origin_masks.last().unwrap().1
            };
            if at(old_eye, cx, cy, x, y) { return true; }
            revoked.push((x, y));
            false
        });
        revoked.sort_unstable();
        revoked
    }

    /// Fallback target resolution for `client.images` whose `loc` was not emitted
    /// in `incoming` (e.g. an invisible `/mob/eye/camera` cursor target where
    /// `loc.invisibility > see`, or a blank-appearance marker atom).
    ///
    /// BYOND gates `client.images` by non-abstract invisibility (`<= 100`) and
    /// `loc`'s viewport/sight visibility — not `mob.see_invisible` or `loc.invisibility`.
    #[allow(clippy::too_many_arguments)]
    fn resolve_invisible_image_loc(
        &self,
        loc: ObjId,
        eye: ObjId,
        z: i32,
        left: i32,
        right: i32,
        bottom: i32,
        top: i32,
        sight: &EyeSight,
    ) -> Option<(i32, i32, u8)> {
        if matches!(sight, EyeSight::None) {
            return None;
        }
        let o = self.obj(loc)?;
        let (lx, ly, lz) = match o.kind {
            Kind::Turf => {
                let xyz = o.xyz;
                (self.grid.get(&xyz) == Some(&loc)).then_some(xyz)?
            }
            kind if kind.is_movable() => {
                // Only movables placed directly on a live turf (not hidden inside
                // another movable's contents / inventory).
                let turf_id = o.loc?;
                let turf = self.obj(turf_id).filter(|t| t.kind == Kind::Turf)?;
                let xyz = turf.xyz;
                (self.grid.get(&xyz) == Some(&turf_id)).then_some(xyz)?
            }
            _ => return None,
        };
        if lz != z || !(left..=right).contains(&lx) || !(bottom..=top).contains(&ly) {
            return None;
        }
        let rank = match o.kind {
            Kind::Turf => 0,
            Kind::Obj => 1,
            _ => 2,
        };
        let visible = loc == eye || sight.sees_atom(loc, o.kind, lx, ly);
        visible.then_some((lx, ly, rank))
    }

    /// Resolve a screen-anchored `client.images` entry's `loc` to its owning
    /// `client.screen` root, writing the ordered chain `[host, ..., loc]` into
    /// `out_chain` (0-hop `[loc]` when `loc` itself is a screen root, or up to
    /// `appearance::MAX_DEPTH` `vis_contents` hops respecting `VIS_HIDE` and
    /// abstract invisibility).
    fn resolve_screen_image_chain(
        &self,
        loc: ObjId,
        is_root: &impl Fn(ObjId) -> bool,
        out_chain: &mut Vec<ObjId>,
    ) -> bool {
        fn walk(
            vm: &Vm,
            child: ObjId,
            depth: u32,
            is_root: &impl Fn(ObjId) -> bool,
            chain: &mut Vec<ObjId>,
        ) -> bool {
            if depth == 0 {
                return false;
            }
            let Some(obj) = vm.obj(child) else { return false };
            let flags = obj.vars.get_sym(sym::VIS_FLAGS).and_then(Value::as_num).unwrap_or(0.0) as i32;
            if matches!(obj.kind, Kind::Turf | Kind::Area)
                || flags & crate::appearance::VIS_HIDE != 0
                || obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).is_some_and(|n| n >= 101.0)
            {
                return false;
            }
            if !obj.has_vis_locs {
                return false;
            }
            let Some(parents) = vm.vis_locs_lists.get(&child) else { return false };
            let parents = parents.borrow();
            for parent in parents.items.iter().filter_map(Value::as_ref) {
                if parent == child || chain.contains(&parent) {
                    continue;
                }
                let Some(parent_obj) = vm.obj(parent) else { continue };
                if parent_obj.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).is_some_and(|n| n >= 101.0) {
                    continue;
                }
                let visible_child = vm.vis_contents_lists.get(&parent).is_some_and(|list| {
                    list.borrow()
                        .items
                        .iter()
                        .filter_map(Value::as_ref)
                        .take(crate::appearance::MAX_LAYERS)
                        .any(|id| id == child)
                });
                if !visible_child {
                    continue;
                }
                chain.push(parent);
                if is_root(parent) || walk(vm, parent, depth - 1, is_root, chain) {
                    return true;
                }
                chain.pop();
            }
            false
        }

        out_chain.clear();
        if is_root(loc) {
            out_chain.push(loc);
            return true;
        }
        out_chain.push(loc);
        if walk(self, loc, crate::appearance::MAX_DEPTH, is_root, out_chain) {
            out_chain.reverse();
            return true;
        }
        out_chain.clear();
        false
    }

    fn screen_chain_anchor(&self, chain: &[ObjId]) -> Option<(i32, i32)> {
        let mut fx = 0.0_f32;
        let mut fy = 0.0_f32;
        for (i, &node) in chain.iter().enumerate() {
            let o = self.obj(node)?;
            let num = |k| o.vars.get_sym(k).and_then(Value::as_num).filter(|n| n.is_finite()).unwrap_or(0.0);
            fx += num(sym::PIXEL_X) + num(sym::PIXEL_W);
            fy += num(sym::PIXEL_Y) + num(sym::PIXEL_Z);
            if i == 0 && o.kind.is_movable() {
                fx += num(sym::STEP_X);
                fy += num(sym::STEP_Y);
            }
        }
        Some((fx.round() as i32, fy.round() as i32))
    }

    fn try_install_hud_watch(
        &self,
        client: ObjId,
        snap: &ViewSnapshot,
        icon_size: (u16, u16),
        catalog: Option<std::num::NonZeroU64>,
        screen_images_ctx: Option<(&[(ObjId, ObjId)], &[(ObjId, ObjId)], &[ObjId], &[crate::value::ListRef])>,
    ) -> bool {
        snap.hud_valid.take();
        if self.interned_appearance_changes == u64::MAX {
            return false;
        }
        if snap.screen_has_images && screen_images_ctx.is_none() {
            return false;
        }
        let Some(Value::List(list)) = self.obj(client).and_then(|o| o.vars.get_sym(sym::SCREEN)) else {
            return false;
        };
        let mut dep_lists: Vec<Rc<std::cell::Cell<bool>>> = Vec::new();
        let mut children: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let mut interned: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let mut icon_resources: Vec<(ObjId, ResourceFile)> = Vec::new();
        let mut recheck_rows: Vec<Handle> = Vec::new();
        let mut see_min = f32::NEG_INFINITY;
        let mut see_max_excl = f32::INFINITY;
        const MAX_HUD_RECHECK_ROWS: usize = 16;
        const MAX_HUD_DEAD_REFS: usize = 16;
        let allow_screen_image = snap.screen_has_images;
        for row in &snap.screen.order {
            see_min = see_min.max(row.see_range.start);
            see_max_excl = see_max_excl.min(row.see_range.end);
            if !row.extract_hud_flat_deps(
                self,
                icon_size,
                allow_screen_image,
                &mut dep_lists,
                &mut children,
                &mut interned,
                &mut icon_resources,
            ) {
                if row.is_plain_screen() && row.has_witness() && recheck_rows.len() < MAX_HUD_RECHECK_ROWS {
                    recheck_rows.push(row.clone());
                } else {
                    return false;
                }
            }
        }
        for row in snap.screen_omitted.values() {
            see_min = see_min.max(row.see_range.start);
            see_max_excl = see_max_excl.min(row.see_range.end);
            if !row.extract_hud_flat_deps(
                self,
                icon_size,
                allow_screen_image,
                &mut dep_lists,
                &mut children,
                &mut interned,
                &mut icon_resources,
            ) {
                if row.is_plain_screen() && row.has_witness() && recheck_rows.len() < MAX_HUD_RECHECK_ROWS {
                    recheck_rows.push(row.clone());
                } else {
                    return false;
                }
            }
        }
        if see_min >= see_max_excl {
            return false;
        }
        dep_lists.sort_unstable_by_key(Rc::as_ptr);
        dep_lists.dedup_by(|a, b| Rc::ptr_eq(a, b));
        children.sort_unstable_by_key(|&(id, _)| id.0);
        children.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        interned.sort_unstable_by_key(|&(id, _)| id.0);
        interned.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        icon_resources.sort_unstable_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| a.1.cmp(&b.1)));
        icon_resources.dedup();

        let valid = Rc::new(std::cell::Cell::new(true));
        let mut dead_refs: Vec<ObjId> = Vec::new();
        if let Ok(mut list_mut) = list.try_borrow_mut() {
            for id in list_mut.items.iter().filter_map(Value::as_ref) {
                if self.obj(id).is_none() {
                    if dead_refs.len() >= MAX_HUD_DEAD_REFS {
                        return false;
                    }
                    if !dead_refs.contains(&id) {
                        dead_refs.push(id);
                    }
                }
            }
            list_mut.watch_items(&valid);
            for id in list_mut.items.iter().filter_map(Value::as_ref) {
                if let Some(o) = self.obj(id) {
                    o.vars.watch_hud(&valid);
                }
            }
        } else {
            return false;
        }
        for &(cid, _) in &children {
            let Some(o) = self.obj(cid) else {
                return false;
            };
            o.vars.watch_hud(&valid);
        }
        let (screen_image_candidates, unattached_screen_images) =
            if let Some((candidates, unattached, watch_objs, watch_lists)) = screen_images_ctx {
                for &oid in watch_objs {
                    if let Some(o) = self.obj(oid) {
                        o.vars.watch_hud(&valid);
                    } else {
                        if dead_refs.len() >= MAX_HUD_DEAD_REFS {
                            return false;
                        }
                        if !dead_refs.contains(&oid) {
                            dead_refs.push(oid);
                        }
                    }
                }
                for wl in watch_lists {
                    if let Ok(mut lm) = wl.try_borrow_mut() {
                        lm.watch_items(&valid);
                    } else {
                        return false;
                    }
                }
                (candidates.to_vec(), unattached.to_vec())
            } else {
                (Vec::new(), Vec::new())
            };
        let epoch = if interned.is_empty() { 0 } else { self.interned_appearance_changes };
        snap.hud_valid.replace(Some(HudWatch {
            list: Rc::downgrade(list),
            valid,
            dep_lists,
            interned,
            interned_epoch: std::cell::Cell::new(epoch),
            icon_resources,
            recheck_rows,
            dead_refs,
            see_min,
            see_max_excl,
            screen_has_images: snap.screen_has_images,
            screen_image_candidates,
            unattached_screen_images,
            icon_size,
            catalog,
        }));
        true
    }

    fn any_screen_image_attaches(
        &self,
        candidates: &[(ObjId, ObjId)],
        is_root: &impl Fn(ObjId) -> bool,
        scratch: &mut Vec<ObjId>,
    ) -> bool {
        for &(_, loc) in candidates {
            if is_root(loc) {
                return true;
            }
            if self.obj(loc).is_some_and(|o| o.has_vis_locs)
                && self.vis_locs_lists.get(&loc).is_some_and(|l| !l.borrow().items.is_empty())
                && self.resolve_screen_image_chain(loc, is_root, scratch)
            {
                return true;
            }
        }
        false
    }

    fn capture_cached_client_image(&self, img: ObjId) -> parallel::CachedClientImage {
        let Some(img_obj) = self.obj(img) else {
            return parallel::CachedClientImage {
                img,
                img_birth: ObjId(0),
                img_rev: 0,
                loc: ObjId(0),
                loc_birth: ObjId(0),
                loc_rev: 0,
                flags: 0,
            };
        };
        let img_birth = img_obj.birth;
        let img_rev = img_obj.vars.rev();
        let mut flags = 0u8;
        if let Some(Value::Num(inv)) = img_obj.vars.get_sym(sym::INVISIBILITY) {
            if *inv > 100.0 {
                flags |= parallel::CachedClientImage::FLAG_ABSTRACT_INVIS;
            }
        }
        let Some(loc) = img_obj.vars.get_sym(sym::LOC).and_then(Value::as_ref) else {
            return parallel::CachedClientImage {
                img,
                img_birth,
                img_rev,
                loc: ObjId(0),
                loc_birth: ObjId(0),
                loc_rev: 0,
                flags,
            };
        };
        let Some(loc_obj) = self.obj(loc) else {
            return parallel::CachedClientImage {
                img,
                img_birth,
                img_rev,
                loc,
                loc_birth: ObjId(0),
                loc_rev: 0,
                flags,
            };
        };
        match loc_obj.kind {
            Kind::Turf => {
                if loc_obj.vars.get_own_sym(sym::SCREEN_LOC).is_some() {
                    flags |= parallel::CachedClientImage::FLAG_OWN_SCREEN_LOC;
                }
            }
            k if k.is_movable() => {
                if matches!(loc_obj.vars.get_own_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty()) {
                    flags |= parallel::CachedClientImage::FLAG_OWN_SCREEN_LOC
                        | parallel::CachedClientImage::FLAG_ANY_SCREEN_LOC;
                } else if matches!(loc_obj.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty()) {
                    flags |= parallel::CachedClientImage::FLAG_ANY_SCREEN_LOC;
                }
            }
            _ => {}
        }
        parallel::CachedClientImage {
            img,
            img_birth,
            img_rev,
            loc,
            loc_birth: loc_obj.birth,
            loc_rev: loc_obj.vars.rev(),
            flags,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_client_image_spatial(
        &self,
        loc: ObjId,
        flags: u8,
        z: i32,
        left: i32,
        right: i32,
        bottom: i32,
        top: i32,
        has_multi_world: bool,
    ) -> Option<bool> {
        let loc_obj = self.obj(loc)?;
        let has_vis_locs = loc_obj.has_vis_locs;
        match loc_obj.kind {
            Kind::Turf => {
                if (flags & parallel::CachedClientImage::FLAG_OWN_SCREEN_LOC) == 0 {
                    let (lx, ly, lz) = loc_obj.xyz;
                    if lz != z || lx < left - 1 || lx > right + 1 || ly < bottom - 1 || ly > top + 1 {
                        return None;
                    }
                }
            }
            k if k.is_movable() => {
                if !has_vis_locs {
                    match loc_obj.loc.and_then(|lid| self.obj(lid)) {
                        Some(parent) if parent.kind == Kind::Turf => {
                            let (lx, ly, lz) = parent.xyz;
                            let out_of_rect = lz != z
                                || ((lx < left - 1 || lx > right + 1 || ly < bottom - 1 || ly > top + 1)
                                    && (!has_multi_world || !self.ext.bound_locs.contains_key(&loc)));
                            if out_of_rect && (flags & parallel::CachedClientImage::FLAG_OWN_SCREEN_LOC) == 0 {
                                return None;
                            }
                        }
                        _ => {
                            if (flags & parallel::CachedClientImage::FLAG_ANY_SCREEN_LOC) == 0 {
                                return None;
                            }
                        }
                    }
                }
            }
            _ => {
                if !has_vis_locs {
                    return None;
                }
            }
        }
        Some(has_vis_locs)
    }

    /// Collect visible world atoms, private images, edge guards, and HUD screen
    /// rows into `pass.scratch`. Shared identically by both single-threaded and
    /// parallel view paths so wire output is guaranteed byte-for-byte identical.
    #[allow(clippy::too_many_arguments)]
    fn collect_view_inputs(
        &mut self,
        client: ObjId,
        mob: ObjId,
        eye: ObjId,
        center: (i32, i32, i32),
        extent: (i32, i32),
        shift: (i32, i32, i32, i32),
        eye_state: Eye,
        pipeline: bool,
        edge_guard: bool,
        sight: &EyeSight,
        transition_after: Option<&[Handle]>,
        pre_images: Option<&[parallel::ImageFilterItem]>,
        snap: &ViewSnapshot,
        pass: &mut ViewPass,
        budget: &Rc<Budget>,
        syms: ViewSyms,
        icon_size: (u16, u16),
    ) -> (bool, bool) {
        let (cx, cy, z) = center;
        let (rx, ry) = extent;
        let (min_dx, max_dx, min_dy, max_dy) = shift;
        let (left, right) = (cx - rx + min_dx, cx + rx + max_dx);
        let (bottom, top) = (cy - ry + min_dy, cy + ry + max_dy);
        let see = self.obj(mob).and_then(|o| o.vars.get_sym(sym::SEE_INVISIBLE)).and_then(Value::as_num).unwrap_or(0.0);
        let catalog = self.catalog_for(client).map(crate::i18n::Catalog::id);
        let want_ext2 = self.clients[&client].out.ext2();
        let prof = profile_view_phases_enabled();
        let t_img0 = prof.then(Instant::now);
        {
            let ViewPass { scratch: s, multi_turfs, image_item_scratch, .. } = pass;
            s.clear();
            if let Some(Value::List(list)) = self.obj(client).and_then(|o| o.vars.get_sym(sym::IMAGES)) {
                let has_multi_world = !multi_turfs.is_empty();
                let mut watch_guard = snap.images_watch.borrow_mut();
                let watch_valid = watch_guard.as_ref().is_some_and(|w| {
                    w.valid.get() && w.list.strong_count() > 0 && w.list.as_ptr() == Rc::as_ptr(list)
                });
                if watch_valid {
                    let watch = watch_guard.as_mut().unwrap();
                    let items: &[parallel::ImageFilterItem] = if let Some(pre) = pre_images {
                        pre
                    } else {
                        parallel::filter_cached_images_readonly(
                            self,
                            &watch.entries,
                            z,
                            left,
                            right,
                            bottom,
                            top,
                            has_multi_world,
                            image_item_scratch,
                        );
                        image_item_scratch
                    };
                    for &item in items {
                        match item {
                            parallel::ImageFilterItem::Kept { img, loc, has_vis_locs } => {
                                s.images.push((img, loc));
                                s.targets.insert(loc, None);
                                if has_vis_locs {
                                    if let Some(parents) = self.vis_locs_lists.get(&loc) {
                                        for parent in parents.borrow().items.iter().filter_map(Value::as_ref) {
                                            s.vis_candidates.push((loc, parent));
                                            s.targets.entry(parent).or_insert(None);
                                        }
                                    }
                                }
                            }
                            parallel::ImageFilterItem::NeedsRefresh(idx) => {
                                let img = watch.entries[idx].img;
                                let updated = self.capture_cached_client_image(img);
                                watch.entries[idx] = updated;
                                if (updated.flags & parallel::CachedClientImage::FLAG_ABSTRACT_INVIS) != 0
                                    || updated.loc.0 == 0
                                {
                                    continue;
                                }
                                if let Some(has_vis_locs) = self.check_client_image_spatial(
                                    updated.loc,
                                    updated.flags,
                                    z,
                                    left,
                                    right,
                                    bottom,
                                    top,
                                    has_multi_world,
                                ) {
                                    s.images.push((img, updated.loc));
                                    s.targets.insert(updated.loc, None);
                                    if has_vis_locs {
                                        if let Some(parents) = self.vis_locs_lists.get(&updated.loc) {
                                            for parent in parents.borrow().items.iter().filter_map(Value::as_ref) {
                                                s.vis_candidates.push((updated.loc, parent));
                                                s.targets.entry(parent).or_insert(None);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    *watch_guard = None;
                    let item_count = list.borrow().items.len();
                    if item_count >= 16 {
                        let mut entries = Vec::with_capacity(item_count);
                        for img in list.borrow().items.iter().filter_map(Value::as_ref) {
                            let e = self.capture_cached_client_image(img);
                            entries.push(e);
                            if (e.flags & parallel::CachedClientImage::FLAG_ABSTRACT_INVIS) != 0
                                || e.loc.0 == 0
                            {
                                continue;
                            }
                            if let Some(has_vis_locs) = self.check_client_image_spatial(
                                e.loc,
                                e.flags,
                                z,
                                left,
                                right,
                                bottom,
                                top,
                                has_multi_world,
                            ) {
                                s.images.push((img, e.loc));
                                s.targets.insert(e.loc, None);
                                if has_vis_locs {
                                    if let Some(parents) = self.vis_locs_lists.get(&e.loc) {
                                        for parent in parents.borrow().items.iter().filter_map(Value::as_ref) {
                                            s.vis_candidates.push((e.loc, parent));
                                            s.targets.entry(parent).or_insert(None);
                                        }
                                    }
                                }
                            }
                        }
                        let valid = Rc::new(std::cell::Cell::new(true));
                        if let Ok(mut list_mut) = list.try_borrow_mut() {
                            list_mut.watch_items(&valid);
                            *watch_guard = Some(ClientImagesWatch {
                                list: Rc::downgrade(list),
                                valid,
                                entries,
                            });
                        }
                    } else {
                        for img in list.borrow().items.iter().filter_map(Value::as_ref) {
                            let Some(img_obj) = self.obj(img) else { continue };
                            let Some(loc) = img_obj.vars.get_sym(sym::LOC).and_then(Value::as_ref) else {
                                continue;
                            };
                            let Some(loc_obj) = self.obj(loc) else {
                                continue;
                            };
                            // Fast O(1) spatial reject for off-screen / other-Z / nullspace images
                            // BEFORE checking `INVISIBILITY`, `SCREEN_LOC`, or `vis_locs_lists`.
                            let has_vis_locs = loc_obj.has_vis_locs;
                            match loc_obj.kind {
                                Kind::Turf => {
                                    if loc_obj.vars.get_own_sym(sym::SCREEN_LOC).is_none() {
                                        let (lx, ly, lz) = loc_obj.xyz;
                                        if lz != z || lx < left - 1 || lx > right + 1 || ly < bottom - 1 || ly > top + 1 {
                                            continue;
                                        }
                                    }
                                }
                                k if k.is_movable() => {
                                    if !has_vis_locs {
                                        match loc_obj.loc.and_then(|lid| self.obj(lid)) {
                                            Some(parent) if parent.kind == Kind::Turf => {
                                                let (lx, ly, lz) = parent.xyz;
                                                if (lz != z
                                                    || ((lx < left - 1 || lx > right + 1 || ly < bottom - 1 || ly > top + 1)
                                                        && (!has_multi_world || !self.ext.bound_locs.contains_key(&loc))))
                                                    && !matches!(loc_obj.vars.get_own_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty())
                                                {
                                                    continue;
                                                }
                                            }
                                            _ => {
                                                if !matches!(loc_obj.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty()) {
                                                    continue;
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => {
                                    if !has_vis_locs {
                                        continue;
                                    }
                                }
                            }
                            if let Some(Value::Num(inv)) = img_obj.vars.get_sym(sym::INVISIBILITY) {
                                // BYOND client.images bypass mob.see_invisible (e.g. t_ray_scan overlays
                                // copy underfloor pipes' invisibility = 100 onto images); only abstract
                                // images (invisibility > 100 / INVISIBILITY_ABSTRACT) stay hidden.
                                if *inv > 100.0 {
                                    continue;
                                }
                            }
                            s.images.push((img, loc));
                            s.targets.insert(loc, None);
                            if has_vis_locs {
                                if let Some(parents) = self.vis_locs_lists.get(&loc) {
                                    for parent in parents.borrow().items.iter().filter_map(Value::as_ref) {
                                        s.vis_candidates.push((loc, parent));
                                        s.targets.entry(parent).or_insert(None);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let s = &mut pass.scratch;
        if let Some(t) = t_img0 {
            pass.phase_timings.images_ns += t.elapsed().as_nanos() as u64;
        }
        let t_chunk0 = prof.then(Instant::now);
        let mut incoming = rows::Incoming::new(&snap.atoms.order, &mut s.atoms, &mut s.atom_patches);
        if let Some(after_order) = transition_after {
            s.light_candidates_complete = false;
            incoming.extend(after_order);
        } else if matches!(sight, EyeSight::None) {
            s.light_candidates_complete = true;
            s.used_chunks_complete = true;
        } else {
            let share_strips = pass.clients.len() > 1;
            let has_xray_flags = match sight {
                EyeSight::Remote { flags, .. } => *flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS) != 0,
                _ => false,
            };
            let xray_mobs_only = match sight {
                EyeSight::Remote { flags, .. } => (*flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) == SEE_MOBS,
                _ => false,
            };
            let self_pos = if sight.sees_self() {
                self.coords(mob).filter(|&(_, _, mz)| mz == z).map(|(mx, my, _)| (mx, my))
            } else {
                None
            };
            let has_multi_turfs = !pass.multi_turfs.is_empty();
            let (cx_lo, _) = super::grid::tile_to_chunk(left);
            let (cx_hi, _) = super::grid::tile_to_chunk(right);
            let num_cx = (cx_hi - cx_lo + 1) as usize;
            const MAX_BAND_CHUNKS: usize = 6;
            if chunk_fanout::chunk_fanout_enabled() && num_cx <= MAX_BAND_CHUNKS {
                s.light_candidates_complete = true;
                s.used_chunks_complete = true;
                let (cy_lo, _) = super::grid::tile_to_chunk(bottom);
                let (cy_hi, _) = super::grid::tile_to_chunk(top);
                let see_bits = see.to_bits();
                let fill_all = matches!(sight, EyeSight::All);
                let global_light_rev = crate::interp::current_light_rev();
                for chunk_y in cy_lo..=cy_hi {
                    let cy_origin = super::grid::chunk_origin(chunk_y);
                    let band_y0 = cy_origin.max(bottom);
                    let band_y1 = (cy_origin + (super::grid::CHUNK_SIZE as i32) - 1).min(top);

                    let mut band_chunks: [Option<Rc<chunk_fanout::ChunkPayload>>; MAX_BAND_CHUNKS] =
                        [None, None, None, None, None, None];
                    let mut band_row_vis = [[0u8; super::grid::CHUNK_SIZE]; MAX_BAND_CHUNKS];
                    let mut band_needed_masks = [[0u16; super::grid::CHUNK_SIZE]; MAX_BAND_CHUNKS];
                    let mut band_used = [[0u16; super::grid::CHUNK_SIZE]; MAX_BAND_CHUNKS];
                    let mut band_has_multi = [false; MAX_BAND_CHUNKS];
                    let mut any_band_multi = false;

                    for (ci, chunk_x) in (cx_lo..=cx_hi).enumerate() {
                        let chunk_has_multi = has_multi_turfs
                            && pass.multi_turf_chunks.contains(&(z, chunk_x, chunk_y));
                        band_has_multi[ci] = chunk_has_multi;
                        any_band_multi |= chunk_has_multi;
                        let cx_origin = super::grid::chunk_origin(chunk_x);
                        let c_left = cx_origin.max(left);
                        let c_right = (cx_origin + (super::grid::CHUNK_SIZE as i32) - 1).min(right);
                        let lx0 = (c_left - cx_origin) as usize;
                        let lx1 = (c_right - cx_origin) as usize;
                        let full_row_mask = chunk_fanout::span_mask(lx0, lx1);

                        let mut needed_mask = [0u16; super::grid::CHUNK_SIZE];
                        for y in band_y0..=band_y1 {
                            if let EyeSight::Remote { y: sy, ry: sry, .. } = sight {
                                if (y - *sy).abs() > *sry && !chunk_has_multi {
                                    continue;
                                }
                            }
                            let ly = (y - cy_origin) as usize;
                            let vis = sight.range_visibility(c_left, c_right, y);
                            band_row_vis[ci][ly] = vis;
                            if vis == 2 {
                                needed_mask[ly] = full_row_mask;
                            } else if vis == 1 {
                                let mut m = 0u16;
                                for x in c_left..=c_right {
                                    if sight.tile_fully_visible(x, y) {
                                        m |= 1u16 << ((x - cx_origin) as usize);
                                    }
                                }
                                needed_mask[ly] = m;
                            }
                        }
                        band_needed_masks[ci] = needed_mask;
                        if !chunk_fanout::mask_is_empty(&needed_mask) {
                            let key = chunk_fanout::ChunkKey {
                                z,
                                cx: chunk_x,
                                cy: chunk_y,
                                locale: catalog,
                                see_bits,
                                icon_size,
                            };
                            let chunk_light_rev = self.grid.chunk_light_rev(z, chunk_x, chunk_y);
                            band_chunks[ci] = pass.chunks.get_or_populate(
                                self,
                                &mut pass.tiles,
                                &mut pass.builder,
                                &pass.multi_turfs,
                                chunk_has_multi,
                                client,
                                key,
                                needed_mask,
                                fill_all,
                                global_light_rev,
                                chunk_light_rev,
                                &mut pass.ty_default_light,
                                &mut pass.ty_default_pixel,
                                budget,
                            );
                            if let Some(ref p) = band_chunks[ci] {
                                if s.used_chunks.len() < 9 {
                                    s.used_chunks.push((p.key.spatial(), p.content_rev));
                                } else {
                                    s.used_chunks_complete = false;
                                }
                            } else {
                                s.used_chunks_complete = false;
                            }
                        }
                    }
                    if any_band_multi {
                        s.used_chunks_complete = false;
                    }

                    for y in band_y0..=band_y1 {
                        if let EyeSight::Remote { y: sy, ry: sry, .. } = sight {
                            if (y - *sy).abs() > *sry && !any_band_multi {
                                continue;
                            }
                        }
                        let ly = (y - cy_origin) as usize;
                        let self_on_row = self_pos.is_some_and(|(_, my)| my == y);
                        for (ci, chunk_x) in (cx_lo..=cx_hi).enumerate() {
                            let chunk_has_multi = band_has_multi[ci];
                            if let EyeSight::Remote { y: sy, ry: sry, .. } = sight {
                                if (y - *sy).abs() > *sry && !chunk_has_multi {
                                    continue;
                                }
                            }
                            let cx_origin = super::grid::chunk_origin(chunk_x);
                            let c_left = cx_origin.max(left);
                            let c_right = (cx_origin + (super::grid::CHUNK_SIZE as i32) - 1).min(right);
                            let vis = band_row_vis[ci][ly];
                            if vis == 0 && !has_xray_flags && !chunk_has_multi && !self_on_row {
                                continue;
                            }
                            let payload = band_chunks[ci].as_deref();
                            let lx0 = (c_left - cx_origin) as usize;
                            let lx1 = (c_right - cx_origin) as usize;
                            let row_mask = band_needed_masks[ci][ly];
                            if vis == 2 {
                                if let Some(p) = payload.filter(|p| p.has_span(ly, lx0, lx1)) {
                                    band_used[ci][ly] |= chunk_fanout::span_mask(lx0, lx1);
                                    incoming.extend(p.row_span(ly, lx0, lx1));
                                    continue;
                                }
                            } else if vis == 1 && !has_xray_flags && !chunk_has_multi && !self_on_row {
                                if let Some(p) = payload.filter(|p| {
                                    (p.populated_mask[ly] & row_mask) == row_mask
                                        && (p.multi_mask[ly] & row_mask) == 0
                                }) {
                                    let mut rem = row_mask;
                                    while rem != 0 {
                                        let run_start = rem.trailing_zeros() as usize;
                                        let run_len = (rem >> run_start).trailing_ones() as usize;
                                        let run_end = run_start + run_len - 1;
                                        let rmask = chunk_fanout::span_mask(run_start, run_end);
                                        band_used[ci][ly] |= rmask;
                                        incoming.extend(p.row_span(ly, run_start, run_end));
                                        rem &= !rmask;
                                    }
                                    continue;
                                }
                            }
                            for x in c_left..=c_right {
                                let lx = (x - cx_origin) as usize;
                                let tile_full = (row_mask & (1u16 << lx)) != 0;
                                let is_self_tile = self_on_row && self_pos == Some((x, y));
                                if !tile_full && !has_xray_flags && !chunk_has_multi && !is_self_tile {
                                    continue;
                                }
                                if tile_full {
                                    if let Some(rows) = payload.and_then(|p| p.tile_rows(ly, lx)) {
                                        band_used[ci][ly] |= 1u16 << lx;
                                        incoming.extend(rows);
                                        continue;
                                    }
                                }
                                let Some(&turf) = self.grid.get(&(x, y, z)) else { continue };
                                s.used_chunks_complete = false;
                                if !tile_full
                                    && !has_xray_flags
                                    && !is_self_tile
                                    && (!chunk_has_multi || !pass.multi_turfs.contains(&turf))
                                {
                                    continue;
                                }
                                if !tile_full
                                    && xray_mobs_only
                                    && !is_self_tile
                                    && (!chunk_has_multi || !pass.multi_turfs.contains(&turf))
                                    && !self.obj(turf).is_some_and(|t| {
                                        t.contents
                                            .iter()
                                            .any(|cid| self.obj(cid).is_some_and(|o| o.kind == Kind::Mob))
                                    })
                                {
                                    continue;
                                }
                                let Some(tile) = pass.tiles.at_turf(self, turf, (x, y, z)) else { continue };
                                if tile_full && !tile.multi {
                                    let drawn = tile.drawn(self, &mut pass.builder, client, catalog, z, see, icon_size, budget);
                                    if want_ext2 {
                                        for row in drawn {
                                            if let Some(o) = self.obj(row.id) {
                                                if o.kind == Kind::Mob || eval_obj_has_light_power(o, &mut pass.ty_default_light) {
                                                    s.light_candidates.push(row.id);
                                                }
                                            }
                                        }
                                    }
                                    incoming.extend(drawn);
                                    continue;
                                }
                                let tile_pass = tile.pass();
                                for a in &mut tile.atoms {
                                    if a.multi && !s.multi.insert(a.id) { continue; }
                                    let self_visible = a.id == mob && sight.sees_self() && a.invisibility <= 100.0;
                                    if a.invisibility >= 101.0 || !(a.invisibility <= 0.0 || a.invisibility <= see || self_visible) { continue; }
                                    if (!tile_full || a.multi) && !sight.sees_atom(a.id, a.kind, a.x, a.y) { continue; }
                                    if let Some(row) = a.visible_row(self, &mut pass.builder, client, catalog, z, see, tile_pass, icon_size, budget) {
                                        if want_ext2 {
                                            if let Some(o) = self.obj(row.id) {
                                                if o.kind == Kind::Mob || eval_obj_has_light_power(o, &mut pass.ty_default_light) {
                                                    s.light_candidates.push(row.id);
                                                }
                                            }
                                        }
                                        incoming.push(row);
                                    }
                                }
                            }
                        }
                    }

                    if want_ext2 {
                        for (ci, chunk_x) in (cx_lo..=cx_hi).enumerate() {
                            if let Some(p) = band_chunks[ci].as_deref() {
                                if !chunk_fanout::mask_is_empty(&band_used[ci]) {
                                    let chunk_light_rev = self.grid.chunk_light_rev(z, chunk_x, chunk_y);
                                    p.collect_visible_lights(
                                        self,
                                        &mut pass.ty_default_light,
                                        global_light_rev,
                                        chunk_light_rev,
                                        &band_used[ci],
                                        cx,
                                        cy,
                                        rx,
                                        ry,
                                        &mut s.cached_lights,
                                    );
                                }
                            }
                        }
                    }
                }
            } else {
                s.light_candidates_complete = false;
                let group_lo = left.div_euclid(tiles::WIDTH);
                let group_hi = right.div_euclid(tiles::WIDTH);
                for y in bottom..=top {
                    let cy_chunk = super::grid::tile_to_chunk(y).0;
                    let row_has_multi = has_multi_turfs
                        && (cx_lo..=cx_hi).any(|cx| pass.multi_turf_chunks.contains(&(z, cx, cy_chunk)));
                    if let EyeSight::Remote { y: sy, ry: sry, .. } = sight {
                        if (y - *sy).abs() > *sry && !row_has_multi {
                            continue;
                        }
                    }
                    let self_on_row = self_pos.is_some_and(|(_, my)| my == y);
                    for group in group_lo..=group_hi {
                        let x0 = group * tiles::WIDTH;
                        let x1 = x0 + (tiles::WIDTH - 1);
                        let c_left = x0.max(left);
                        let c_right = x1.min(right);
                        let group_has_multi = row_has_multi && {
                            let (gcx0, _) = super::grid::tile_to_chunk(c_left);
                            let (gcx1, _) = super::grid::tile_to_chunk(c_right);
                            pass.multi_turf_chunks.contains(&(z, gcx0, cy_chunk))
                                || (gcx1 != gcx0 && pass.multi_turf_chunks.contains(&(z, gcx1, cy_chunk)))
                        };
                        let vis = sight.range_visibility(c_left, c_right, y);
                        if vis == 0 && !has_xray_flags && !group_has_multi && !self_on_row {
                            continue;
                        }
                        let strip_full = vis == 2;
                        if share_strips && strip_full {
                            let covered = (c_left - x0) as usize..(c_right - x0 + 1) as usize;
                            if let Some(rows) = pass.tiles.strip(self, &mut pass.builder, client, catalog, see, (x0, y, z), covered, icon_size, budget) {
                                incoming.extend(rows);
                                continue;
                            }
                        }
                        for x in c_left..=c_right {
                            let tile_full = strip_full || sight.tile_fully_visible(x, y);
                            let is_self_tile = self_on_row && self_pos == Some((x, y));
                            if !tile_full && !has_xray_flags && !group_has_multi && !is_self_tile {
                                continue;
                            }
                            let Some(&turf) = self.grid.get(&(x, y, z)) else { continue };
                            if !tile_full
                                && !has_xray_flags
                                && !is_self_tile
                                && (!group_has_multi || !pass.multi_turfs.contains(&turf))
                            {
                                continue;
                            }
                            if !tile_full
                                && xray_mobs_only
                                && !is_self_tile
                                && (!group_has_multi || !pass.multi_turfs.contains(&turf))
                                && !self.obj(turf).is_some_and(|t| {
                                    t.contents
                                        .iter()
                                        .any(|cid| self.obj(cid).is_some_and(|o| o.kind == Kind::Mob))
                                })
                            {
                                continue;
                            }
                            let Some(tile) = pass.tiles.at_turf(self, turf, (x, y, z)) else { continue };
                            if tile_full && !tile.multi {
                                let drawn = tile.drawn(self, &mut pass.builder, client, catalog, z, see, icon_size, budget);
                                incoming.extend(drawn);
                                continue;
                            }
                            let tile_pass = tile.pass();
                            for a in &mut tile.atoms {
                                if a.multi && !s.multi.insert(a.id) { continue; }
                                let self_visible = a.id == mob && sight.sees_self() && a.invisibility <= 100.0;
                                if a.invisibility >= 101.0 || !(a.invisibility <= 0.0 || a.invisibility <= see || self_visible) { continue; }
                                if (!tile_full || a.multi) && !sight.sees_atom(a.id, a.kind, a.x, a.y) { continue; }
                                if let Some(row) = a.visible_row(self, &mut pass.builder, client, catalog, z, see, tile_pass, icon_size, budget) {
                                    incoming.push(row);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(t) = t_chunk0 {
                pass.phase_timings.chunks_ns += t.elapsed().as_nanos() as u64;
            }
            let t_perim0 = prof.then(Instant::now);
            // Keep wall-mounted objects (signs, menus, posters, paintings, clocks, etc.)
            // whose logical `loc` is 1 tile outside `[left..=right, bottom..=top]` but
            // whose `pixel_x/w` or `pixel_y/z` projects their sprite back onto a visible
            // tile inside the viewport (e.g. a south-shifted `pixel_y = -32` sign on
            // `y = top + 1` mounted on the visible wall at `y = top`).
            let iw = (icon_size.0.max(1)) as f32;
            let ih = (icon_size.1.max(1)) as f32;
            let half_w = iw * 0.5;
            let half_h = ih * 0.5;
            let top_y = top + 1;
            let bot_y = bottom - 1;
            let left_x = left - 1;
            let right_x = right + 1;
            let perim_pass = pass.perim_pass.max(1);
            pass.perim_pass = perim_pass;
            if pass.perim_objs_icon_size != icon_size {
                pass.perim_objs.clear();
                pass.perim_objs_icon_size = icon_size;
            }
            let fanout_on = chunk_fanout::chunk_fanout_enabled();
            let (pcx_lo, _) = super::grid::tile_to_chunk(left_x);
            let (pcx_hi, _) = super::grid::tile_to_chunk(right_x);
            let (pcy_lo, _) = super::grid::tile_to_chunk(bot_y);
            let (pcy_hi, _) = super::grid::tile_to_chunk(top_y);
            enum PerimCandidate {
                Ready(Handle),
                Obj { obj_id: ObjId, inv_bits: u32 },
            }
            // Collect ONLY the few (typically 0–4) shifted `Kind::Obj` hits on perimeter
            // tiles projecting into `[left..=right, bottom..=top]`, bypassing `pass.tiles.at_turf`.
            let mut perim_hits: smallvec::SmallVec<[(i32, i32, u32, i32, i32, PerimCandidate); 8]> =
                smallvec::SmallVec::new();
            let mut perim_seq = 0u32;
            for pcy in pcy_lo..=pcy_hi {
                let cy_origin = super::grid::chunk_origin(pcy);
                let cy_end = cy_origin + (super::grid::CHUNK_SIZE as i32) - 1;
                let has_top = top_y >= cy_origin && top_y <= cy_end;
                let has_bot = bot_y >= cy_origin && bot_y <= cy_end;
                let side_y0 = cy_origin.max(bottom);
                let side_y1 = cy_end.min(top);
                for pcx in pcx_lo..=pcx_hi {
                    let cx_origin = super::grid::chunk_origin(pcx);
                    let cx_end = cx_origin + (super::grid::CHUNK_SIZE as i32) - 1;
                    let has_left = left_x >= cx_origin && left_x <= cx_end;
                    let has_right = right_x >= cx_origin && right_x <= cx_end;
                    if !has_top && !has_bot && !(side_y0 <= side_y1 && (has_left || has_right)) {
                        continue;
                    }
                    let mut need = [0u16; super::grid::CHUNK_SIZE];
                    if has_top || has_bot {
                        let hx0 = cx_origin.max(left_x);
                        let hx1 = cx_end.min(right_x);
                        if hx0 <= hx1 {
                            let hmask = chunk_fanout::span_mask((hx0 - cx_origin) as usize, (hx1 - cx_origin) as usize);
                            if has_top {
                                need[(top_y - cy_origin) as usize] |= hmask;
                            }
                            if has_bot {
                                need[(bot_y - cy_origin) as usize] |= hmask;
                            }
                        }
                    }
                    if side_y0 <= side_y1 && (has_left || has_right) {
                        let mut vmask = 0u16;
                        if has_left {
                            vmask |= 1u16 << ((left_x - cx_origin) as usize);
                        }
                        if has_right {
                            vmask |= 1u16 << ((right_x - cx_origin) as usize);
                        }
                        let ly0 = (side_y0 - cy_origin) as usize;
                        let ly1 = (side_y1 - cy_origin) as usize;
                        for slot in &mut need[ly0..=ly1] {
                            *slot |= vmask;
                        }
                    }
                    if chunk_fanout::mask_is_empty(&need) {
                        continue;
                    }

                    // Step 1: O(1) bitmask check against any already-validated current-pass `ChunkPayload`
                    // covering part or all of this perimeter edge (reuses already-built `Handle`s directly!).
                    if fanout_on {
                        if let Some(payload) = pass.chunks.current_pass_payload(z, pcx, pcy, catalog, see, icon_size) {
                            let mut hit_mask = [0u16; super::grid::CHUNK_SIZE];
                            let mut any_hit = false;
                            for ly in 0..super::grid::CHUNK_SIZE {
                                let n = need[ly];
                                if n == 0 {
                                    continue;
                                }
                                let covered = n & payload.populated_mask[ly] & !payload.multi_mask[ly];
                                if covered != 0 {
                                    need[ly] = n & !covered;
                                    if payload.has_any_perim_shifted {
                                        let h = covered & payload.perim_shifted_mask[ly];
                                        if h != 0 {
                                            hit_mask[ly] = h;
                                            any_hit = true;
                                        }
                                    }
                                }
                            }
                            if any_hit {
                                let mut emitted = [0u16; super::grid::CHUNK_SIZE];
                                for &(sly, slx, dx, dy) in payload.perim_shifts.as_ref() {
                                    let ly_u = usize::from(sly);
                                    let bit = 1u16 << slx;
                                    if (hit_mask[ly_u] & bit) == 0 || (emitted[ly_u] & bit) != 0 {
                                        continue;
                                    }
                                    let px = cx_origin + i32::from(slx);
                                    let py = cy_origin + i32::from(sly);
                                    if (left..=right).contains(&(px + i32::from(dx)))
                                        && (bottom..=top).contains(&(py + i32::from(dy)))
                                    {
                                        emitted[ly_u] |= bit;
                                        if let Some(rows) = payload.tile_rows(ly_u, usize::from(slx)) {
                                            for row in rows {
                                                let Some(obj) = self.obj(row.id) else { continue };
                                                let Some((rdx, rdy, _)) = Self::eval_perim_obj_shift(
                                                    row.id,
                                                    obj,
                                                    iw,
                                                    ih,
                                                    half_w,
                                                    half_h,
                                                    &mut pass.ty_default_pixel,
                                                    &mut pass.perim_objs,
                                                ) else {
                                                    continue;
                                                };
                                                let vx = px + i32::from(rdx);
                                                let vy = py + i32::from(rdy);
                                                if !(left..=right).contains(&vx) || !(bottom..=top).contains(&vy) {
                                                    continue;
                                                }
                                                perim_hits.push((px, py, perim_seq, vx, vy, PerimCandidate::Ready(row.clone())));
                                                perim_seq = perim_seq.wrapping_add(1);
                                            }
                                        }
                                    }
                                }
                            }
                            if chunk_fanout::mask_is_empty(&need) {
                                continue;
                            }
                        }
                    }

                    // Step 2: Per-chunk perimeter cache for tiles outside current-pass `ChunkPayload`s
                    // (1 chunk lookup + cached per-obj pixel shifts instead of per-turf var scans).
                    let entry = pass.perim_chunks.entry((z, pcx, pcy, icon_size)).or_default();
                    if entry.pass != perim_pass {
                        entry.pass = perim_pass;
                        entry.scanned_mask = [0u16; super::grid::CHUNK_SIZE];
                        entry.shifted_mask = [0u16; super::grid::CHUNK_SIZE];
                        entry.has_any_shifted = false;
                        entry.shifts.clear();
                    }
                    let mut hit_mask = [0u16; super::grid::CHUNK_SIZE];
                    let mut any_hit = false;
                    for ly in 0..super::grid::CHUNK_SIZE {
                        let n = need[ly];
                        if n == 0 {
                            continue;
                        }
                        let mut missing = n & !entry.scanned_mask[ly];
                        if missing != 0 {
                            let wy = cy_origin + ly as i32;
                            let row_slice = self.grid.row_slice(wy, z);
                            entry.scanned_mask[ly] |= missing;
                            while missing != 0 {
                                let lx = missing.trailing_zeros() as usize;
                                let bit = 1u16 << lx;
                                missing &= missing - 1;
                                let wx = cx_origin + lx as i32;
                                let Some(turf) = self.grid.get_in_row(row_slice, wx, wy, z) else {
                                    continue;
                                };
                                let Some(turf_obj) = self.obj(turf) else {
                                    continue;
                                };
                                if turf_obj.contents.is_empty() {
                                    continue;
                                }
                                let before = entry.shifts.len();
                                for cid in turf_obj.contents.iter() {
                                    let Some(obj) = self.obj(cid) else { continue };
                                    let Some((dx, dy, inv_bits)) = Self::eval_perim_obj_shift(
                                        cid,
                                        obj,
                                        iw,
                                        ih,
                                        half_w,
                                        half_h,
                                        &mut pass.ty_default_pixel,
                                        &mut pass.perim_objs,
                                    ) else {
                                        continue;
                                    };
                                    entry.shifts.push(PerimShiftHit {
                                        ly: ly as u8,
                                        lx: lx as u8,
                                        obj_id: cid,
                                        dx,
                                        dy,
                                        inv_bits,
                                    });
                                }
                                if entry.shifts.len() > before {
                                    entry.shifted_mask[ly] |= bit;
                                    entry.has_any_shifted = true;
                                }
                            }
                        }
                        if entry.has_any_shifted {
                            let h = n & entry.shifted_mask[ly];
                            if h != 0 {
                                hit_mask[ly] = h;
                                any_hit = true;
                            }
                        }
                    }
                    if any_hit {
                        for h in &entry.shifts {
                            let ly_u = usize::from(h.ly);
                            if (hit_mask[ly_u] & (1u16 << h.lx)) == 0 {
                                continue;
                            }
                            let px = cx_origin + i32::from(h.lx);
                            let py = cy_origin + i32::from(h.ly);
                            let vx = px + i32::from(h.dx);
                            let vy = py + i32::from(h.dy);
                            if (left..=right).contains(&vx) && (bottom..=top).contains(&vy) {
                                perim_hits.push((
                                    px,
                                    py,
                                    perim_seq,
                                    vx,
                                    vy,
                                    PerimCandidate::Obj { obj_id: h.obj_id, inv_bits: h.inv_bits },
                                ));
                                perim_seq = perim_seq.wrapping_add(1);
                            }
                        }
                    }
                }
            }
            if perim_hits.len() > 1 {
                // Preserve exact canonical `(top/bottom by px, then left/right by py)` + tile contents order.
                perim_hits.sort_unstable_by_key(|&(px, py, seq, ..)| {
                    if py == top_y {
                        (0u8, px - left_x, 0u8, seq)
                    } else if py == bot_y {
                        (0u8, px - left_x, 1u8, seq)
                    } else if px == left_x {
                        (1u8, py - bottom, 0u8, seq)
                    } else {
                        (1u8, py - bottom, 1u8, seq)
                    }
                });
            }
            s.had_perim_hits = !perim_hits.is_empty();
            if !perim_hits.is_empty() {
                let opaque_synced = match sight {
                    EyeSight::Remote { x: sx, y: sy, rx: srx, ry: sry, los: Some(_), .. } => {
                        self.grid.rect_opacity_synced(
                            z,
                            *sx - (*srx + 1),
                            *sx + (*srx + 1),
                            *sy - (*sry + 1),
                            *sy + (*sry + 1),
                            self.opacity_rev,
                        )
                    }
                    _ => false,
                };
                let mut last_loc_vis: Option<(i32, i32, bool)> = None;
                for (px, py, _, vx, vy, cand) in perim_hits {
                    let obj_id = match &cand {
                        PerimCandidate::Ready(r) => r.id,
                        PerimCandidate::Obj { obj_id, inv_bits } => {
                            let inv = f32::from_bits(*inv_bits);
                            if inv >= 101.0 || !(inv <= 0.0 || inv <= see) {
                                continue;
                            }
                            *obj_id
                        }
                    };
                    if !sight.tile_fully_visible(vx, vy) && !sight.sees_atom(obj_id, Kind::Obj, vx, vy) {
                        continue;
                    }
                    let loc_visible = if let Some((_, _, vis)) = last_loc_vis.filter(|&(lx, ly, _)| lx == px && ly == py) {
                        vis
                    } else {
                        let vis = match sight {
                            EyeSight::All => true,
                            EyeSight::None => false,
                            EyeSight::Remote { blind: true, flags, .. } => (*flags & SEE_OBJS) != 0,
                            EyeSight::Remote { flags, .. } if (*flags & (SEE_THRU | SEE_OBJS)) != 0 => true,
                            EyeSight::Remote { los: None, .. } => true,
                            EyeSight::Remote { x: sx, y: sy, rx: srx, ry: sry, los: Some(_), opaque, .. } => {
                                let (erx, ery) = (*srx + 1, *sry + 1);
                                let (dx, dy) = (px - *sx, py - *sy);
                                if dx.abs() > erx || dy.abs() > ery {
                                    false
                                } else {
                                    let w_op = (2 * *srx + 1) as usize;
                                    super::stock_visibility::visual_visibility_point(dx, dy, |tx, ty| {
                                        if let Some(op) = opaque.as_deref() {
                                            if tx.abs() <= *srx && ty.abs() <= *sry {
                                                let idx = ((ty + *sry) as usize) * w_op + (tx + *srx) as usize;
                                                return !op[idx];
                                            }
                                        }
                                        if opaque_synced {
                                            return self.grid.opacity_at((*sx + tx, *sy + ty, z)) == 0;
                                        }
                                        self.grid
                                            .get(&(*sx + tx, *sy + ty, z))
                                            .is_none_or(|&t| !self.opaque_turf(t))
                                    })
                                }
                            }
                        };
                        last_loc_vis = Some((px, py, vis));
                        vis
                    };
                    if !loc_visible {
                        continue;
                    }
                    match cand {
                        PerimCandidate::Ready(row) => {
                            if !self.ext.bound_locs.is_empty()
                                && self.ext.bound_locs.contains_key(&row.id)
                                && !s.multi.insert(row.id)
                            {
                                continue;
                            }
                            if want_ext2 && s.light_candidates_complete {
                                if let Some(o) = self.obj(row.id) {
                                    if o.kind == Kind::Mob || eval_obj_has_light_power(o, &mut pass.ty_default_light) {
                                        s.light_candidates.push(row.id);
                                    }
                                }
                            }
                            incoming.push(&row);
                        }
                        PerimCandidate::Obj { obj_id, .. } => {
                            let is_multi = !self.ext.bound_locs.is_empty() && self.ext.bound_locs.contains_key(&obj_id);
                            if is_multi && !s.multi.insert(obj_id) {
                                continue;
                            }
                            let Some(obj) = self.obj(obj_id) else { continue };
                            let stamp = proof::Stamp::of_non_turf(obj);
                            let g = wire_glide(obj);
                            let (ax, ay) = if is_multi {
                                self.coords(obj_id).map_or((px, py), |(bx, by, _)| (bx, by))
                            } else {
                                (px, py)
                            };
                            let placement = Placement::World {
                                x: ax,
                                y: ay,
                                z,
                                rank: 1,
                                glide: (g != 0.0).then(|| g.to_bits()),
                            };
                            let prev_row = snap
                                .atoms
                                .previous(obj_id, incoming.len())
                                .or_else(|| snap.omitted.get(&obj_id));
                            if let Some(row) = pass.builder.world_row(
                                self,
                                obj_id,
                                placement,
                                client,
                                see,
                                catalog,
                                stamp,
                                icon_size,
                                prev_row,
                                budget,
                            ) {
                                if row.json.is_empty() {
                                    s.omitted.insert(obj_id, row);
                                } else {
                                    if want_ext2 && s.light_candidates_complete {
                                        if let Some(o) = self.obj(row.id) {
                                            if o.kind == Kind::Mob || eval_obj_has_light_power(o, &mut pass.ty_default_light) {
                                                s.light_candidates.push(row.id);
                                            }
                                        }
                                    }
                                    incoming.push(&row);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(t) = t_perim0 {
                pass.phase_timings.perim_ns += t.elapsed().as_nanos() as u64;
            }
        }
        let t_img1 = prof.then(Instant::now);
        incoming.image_positions(&snap.atoms, &mut s.targets);
        for &(loc, parent) in &s.vis_candidates {
            if s.targets.get(&loc).is_some_and(Option::is_some) {
                continue;
            }
            if let Some(&Some(pos)) = s.targets.get(&parent) {
                s.targets.insert(loc, Some(pos));
                s.vis_image_parents.insert(loc, parent);
            }
        }
        let world_count = incoming.len();
        for &(img, loc) in &s.images {
            let (x, y, rank, loc_in_incoming) = match s.targets.get(&loc) {
                Some(&Some((x, y, rank))) => (x, y, rank, true),
                _ => {
                    let Some((x, y, rank)) = self.resolve_invisible_image_loc(loc, eye, z, left, right, bottom, top, sight) else {
                        if self.obj(loc).is_some_and(|o| {
                            o.has_vis_locs
                                || matches!(o.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty())
                        }) {
                            s.screen_image_candidates.push((img, loc));
                        }
                        continue;
                    };
                    (x, y, rank, false)
                }
            };
            let vis_parent = s.vis_image_parents.get(&loc).copied();
            let anchor_id = vis_parent.unwrap_or(loc);
            let Some(parent) = self.obj(anchor_id) else { continue };
            let num = |key| parent.vars.get_sym(key).and_then(Value::as_num).unwrap_or(0.0);
            let offset = |pixel, extra, step| num(pixel) + num(extra) + if parent.kind.is_movable() { num(step) } else { 0.0 };
            let anchor = [offset(sym::PIXEL_X, sym::PIXEL_W, sym::STEP_X), offset(sym::PIXEL_Y, sym::PIXEL_Z, sym::STEP_Y)];
            let mouse = parent.vars.get_sym(sym::MOUSE_OPACITY).and_then(Value::as_num).unwrap_or(1.0) as u8;
            let is_override = self.obj(img).and_then(|o| o.vars.get_sym(sym::OVERRIDE)).is_some_and(Value::truthy);
            let loc_plane = self.effective_image_loc_plane(loc, vis_parent);
            let loc_layer = self.effective_image_loc_layer(loc, vis_parent);
            let (loc_alpha, force_reset_alpha) = self.effective_image_loc_alpha(loc, vis_parent, loc_in_incoming, is_override);
            let pos = Placement::Image {
                x,
                y,
                z,
                rank,
                glide: wire_glide(parent).to_bits(),
                loc: anchor_id,
                anchor,
                mouse,
                loc_plane: loc_plane.to_bits(),
                loc_layer: loc_layer.to_bits(),
                loc_alpha: loc_alpha.to_bits(),
                force_reset_alpha,
            };
            if let Some(row) = pass.builder.row(self, img, pos, client, see, snap.atoms.previous(img, incoming.len()).or_else(|| snap.omitted.get(&img)), budget) {
                if row.json.is_empty() { s.omitted.insert(img, row); continue; }
                incoming.push(&row);
                if is_override {
                    if let Some(&vis_parent) = s.vis_image_parents.get(&loc) {
                        s.hidden_vis.entry(vis_parent).or_default().insert(loc);
                    } else if loc_in_incoming {
                        s.hidden.insert(loc);
                    }
                }
            }
        }
        if let Some(t) = t_img1 {
            pass.phase_timings.images_ns += t.elapsed().as_nanos() as u64;
        }
        // A sub-tile eye can expose part of the next column or row even
        // while the authoritative view rectangle remains on the same turf.
        // This strip is presentation-only and follows actual sight, not the
        // wider rectangle used by the regular world/lighting wire.
        let [sx, sy] = eye_state.step.map(i32::signum);
        // A controlled vehicle can also be the center of the authorized
        // sight window. A remote eye without that perspective never widens it.
        let guard_sight = !matches!(sight, EyeSight::Remote { blind: true, .. })
            && (eye == mob || matches!(sight, EyeSight::Remote { x, y, .. } if (*x, *y) == (cx, cy))
                && self.obj(eye).is_some_and(|o| o.cell_step));
        if edge_guard && guard_sight && !matches!(sight, EyeSight::None) && (sx != 0 || sy != 0) {
            let (lx, ly) = (rx + sx.abs(), ry + sy.abs());
            let los = (!matches!(sight, EyeSight::All))
                .then(|| self.visual_line_of_sight_seen(cx, cy, z, lx, ly));
            let direct_sight_flags = self.obj(mob).filter(|o| eye == mob && o.kind == Kind::Mob)
                .and_then(|o| o.vars.get_sym(sym::SIGHT)).and_then(Value::as_num).unwrap_or(0.0) as i32;
            // Both permissions reveal terrain behind opacity. SEE_THRU also grants
            // sight of other atoms in the normal view, never through this guard.
            let see_obscured_terrain = direct_sight_flags & (SEE_TURFS | SEE_THRU) != 0;
            let light = syms.ty_lighting_object;
            let mut append = |x: i32, y: i32| {
                if (left..=right).contains(&x) && (bottom..=top).contains(&y) { return; }
                let visible = los.as_deref().map_or(true, |los| {
                    let index = ((y - cy + ly) * (2 * lx + 1) + x - cx + lx) as usize;
                    los[index]
                });
                if !visible && !see_obscured_terrain { return; }
                let Some(tile) = pass.tiles.at(self, (x, y, z)) else { return };
                let tile_pass = tile.pass();
                for a in &mut tile.atoms {
                    if (!visible && a.rank != 0) || a.multi || a.invisibility >= 101.0 || !(a.invisibility <= 0.0 || a.invisibility <= see)
                        || a.rank != 0 && !light.is_some_and(|ty| self.obj(a.id).is_some_and(|o| o.ty == ty)) {
                        continue;
                    }
                    if !self.edge_guard_visuals_are_local(a.id, see, syms) { continue; }
                    if let Some(row) = a.visible_row(self, &mut pass.builder, client, catalog, z, see, tile_pass, icon_size, budget) {
                        s.edge_guard.insert(row.id);
                        if want_ext2 && s.light_candidates_complete {
                            if let Some(o) = self.obj(row.id) {
                                if o.kind == Kind::Mob || eval_obj_has_light_power(o, &mut pass.ty_default_light) {
                                    s.light_candidates.push(row.id);
                                }
                            }
                        }
                        incoming.push(row);
                    }
                }
            };
            if sx != 0 {
                for y in cy - ry..=cy + ry { append(cx + sx * lx, y); }
            }
            if sy != 0 {
                for x in cx - rx + sx.min(0)..=cx + rx + sx.max(0) { append(x, cy + sy * ly); }
            }
        }
        let same_atoms = incoming.finish(!s.hidden.is_empty() || !s.hidden_vis.is_empty()) && s.hidden_vis.is_empty();
        if !s.hidden_vis.is_empty() {
            let world_len = world_count.min(s.atoms.len());
            for row in s.atoms[..world_len].iter_mut() {
                if let Some(excluded) = s.hidden_vis.get(&row.id) {
                    if let Some(placement) = row.world_placement().or_else(|| {
                        self.coords(row.id).map(|(x, y, z)| Placement::World {
                            x,
                            y,
                            z,
                            rank: 1,
                            glide: self.obj(row.id).map(|o| wire_glide(o).to_bits()),
                        })
                    }) {
                        if let Some(filtered) = pass.builder.row_excluding(self, row.id, placement, client, see, excluded, budget) {
                            *row = filtered;
                        }
                    }
                }
            }
        }
        if !s.hidden.is_empty() {
            let mut n = 0;
            s.atoms.retain(|r| {
                n += 1;
                if n > world_count || !s.hidden.contains(&r.id) { return true; }
                false
            });
        }
        let t_scr0 = prof.then(Instant::now);
        // Ultra-fast flat screen HUD check: when `HudWatch` is valid (covers `client.screen`,
        // all visible/omitted/skipped HUD roots, flat child atoms/filters/matrices, watched
        // overlay/vis_contents lists, bounded animated recheck rows, screen images, and
        // interned appearances), skip touching `Row`/`Witness`/`Proof`/`Incoming` completely.
        let fast_screen_same = if pipeline {
            let hit = self.obj(client).and_then(|o| match o.vars.get_sym(sym::SCREEN) {
                Some(Value::List(list)) => {
                    if let Some(w) = snap.hud_valid.borrow().as_ref() {
                        let screen_imgs_ok = if w.screen_has_images {
                            snap.screen_has_images
                                && w.screen_image_candidates == s.screen_image_candidates
                                && (w.unattached_screen_images.is_empty()
                                    || !self.any_screen_image_attaches(
                                        &w.unattached_screen_images,
                                        &|id| snap.screen.index.contains_key(&id) || snap.screen_omitted.contains_key(&id),
                                        &mut s.screen_chain,
                                    ))
                        } else {
                            !snap.screen_has_images
                                && !self.any_screen_image_attaches(
                                    &s.screen_image_candidates,
                                    &|id| snap.screen.index.contains_key(&id) || snap.screen_omitted.contains_key(&id),
                                    &mut s.screen_chain,
                                )
                        };
                        if w.icon_size == icon_size
                            && w.catalog == catalog
                            && w.list.as_ptr() == Rc::as_ptr(list)
                            && w.valid.get()
                            && see >= w.see_min
                            && (see < w.see_max_excl || w.see_max_excl == f32::INFINITY)
                            && screen_imgs_ok
                            && w.dep_lists.iter().all(|v| v.get())
                            && (w.interned.is_empty()
                                || (self.interned_appearance_changes != u64::MAX
                                    && (w.interned_epoch.get() == self.interned_appearance_changes
                                        || (w.interned.iter().all(|&(id, st)| {
                                            self.obj(id).is_some_and(|o| st.current_non_turf(o))
                                        }) && {
                                            w.interned_epoch.set(self.interned_appearance_changes);
                                            true
                                        }))))
                            && (w.icon_resources.is_empty()
                                || w.icon_resources.iter().all(|(id, file)| {
                                    self.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)
                                }))
                            && (w.dead_refs.is_empty()
                                || w.dead_refs.iter().all(|&id| self.obj(id).is_none()))
                            && (w.recheck_rows.is_empty()
                                || w.recheck_rows.iter().all(|r| {
                                    r.screen_reusable(self, see, icon_size, &mut pass.builder.inputs)
                                }))
                        {
                            return Some(true);
                        }
                    }
                    if snap.screen_has_images
                        || !snap.screen_omitted.is_empty()
                        || snap.screen_fast_icon_size != icon_size
                        || snap.screen_fast.is_empty()
                        || snap.screen_fast.len() != snap.screen.order.len()
                        || self.any_screen_image_attaches(
                            &s.screen_image_candidates,
                            &|id| snap.screen.index.contains_key(&id) || snap.screen_omitted.contains_key(&id),
                            &mut s.screen_chain,
                        )
                    {
                        return Some(false);
                    }
                    let borrowed = list.borrow();
                    let items = &borrowed.items;
                    let mut pos = 0usize;
                    let mut see_min = f32::NEG_INFINITY;
                    let mut see_max_excl = f32::INFINITY;
                    for v in items {
                        if let Some(id) = v.as_ref() {
                            let Some(&(fid, fstamp)) = snap.screen_fast.get(pos) else {
                                return Some(false);
                            };
                            if fid != id {
                                return Some(false);
                            }
                            let row = &snap.screen.order[pos];
                            let ok = if let Some(stamp) = fstamp {
                                row.see_range.contains(&see)
                                    && self.obj(id).is_some_and(|obj| stamp.current_non_turf(obj))
                            } else {
                                row.screen_reusable(self, see, icon_size, &mut pass.builder.inputs)
                            };
                            if !ok {
                                return Some(false);
                            }
                            see_min = see_min.max(row.see_range.start);
                            see_max_excl = see_max_excl.min(row.see_range.end);
                            pos += 1;
                        }
                    }
                    drop(borrowed);
                    if pos == snap.screen_fast.len()
                        && see_min < see_max_excl
                        && snap.screen_fast.iter().all(|(_, s)| s.is_some())
                    {
                        let valid = Rc::new(std::cell::Cell::new(true));
                        list.borrow_mut().watch_items(&valid);
                        for &(id, _) in &snap.screen_fast {
                            self.obj(id)?.vars.watch_hud(&valid);
                        }
                        snap.hud_valid.replace(Some(HudWatch {
                            list: Rc::downgrade(list),
                            valid,
                            dep_lists: Vec::new(),
                            interned: Vec::new(),
                            interned_epoch: std::cell::Cell::new(0),
                            icon_resources: Vec::new(),
                            recheck_rows: Vec::new(),
                            dead_refs: Vec::new(),
                            see_min,
                            see_max_excl,
                            screen_has_images: false,
                            screen_image_candidates: Vec::new(),
                            unattached_screen_images: Vec::new(),
                            icon_size,
                            catalog,
                        }));
                    }
                    Some(pos == snap.screen_fast.len())
                }
                _ => Some(false),
            }) == Some(true);
            if hit {
                s.screen_has_images = snap.screen_has_images;
            }
            hit
        } else {
            false
        };
        s.fast_screen_hit = fast_screen_same;
        let same_screen = if fast_screen_same {
            true
        } else {
            let mut hud = rows::Incoming::new(&snap.screen.order, &mut s.screen, &mut s.screen_patches);
            // Zero-clone fast path when every screen HUD entry is revision-reusable.
            let screen_miss = self.obj(client).and_then(|o| match o.vars.get_sym(sym::SCREEN) {
                Some(Value::List(list)) => {
                    let borrowed = list.borrow();
                    let items = &borrowed.items;
                    let mut idx = 0;
                    while idx < items.len() {
                        if let Some(id) = items[idx].as_ref() {
                            if let Some(row) = snap.screen.previous(id, hud.len())
                                .filter(|row| pipeline && row.screen_reusable(self, see, icon_size, &mut pass.builder.inputs))
                            {
                                hud.push(row);
                            } else if let Some(omitted) = snap.screen_omitted.get(&id)
                                .filter(|row| pipeline && row.screen_reusable(self, see, icon_size, &mut pass.builder.inputs))
                            {
                                s.screen_omitted.insert(id, omitted.clone());
                            } else {
                                return Some((list.clone(), idx));
                            }
                        }
                        idx += 1;
                    }
                    None
                }
                _ => None,
            });
            if let Some((list, start_idx)) = screen_miss {
                for id in list.borrow().items[start_idx..].iter().filter_map(Value::as_ref) {
                    let previous = snap.screen.previous(id, hud.len());
                    if let Some(row) = previous.filter(|row| pipeline && row.screen_reusable(self, see, icon_size, &mut pass.builder.inputs)) {
                        hud.push(row);
                        continue;
                    }
                    if let Some(omitted) = snap.screen_omitted.get(&id).filter(|row| pipeline && row.screen_reusable(self, see, icon_size, &mut pass.builder.inputs)) {
                        s.screen_omitted.insert(id, omitted.clone());
                        continue;
                    }
                    let Some(o) = self.obj(id) else { continue };
                    let master = matches!(o.vars.get_sym(sym::APPEARANCE_FLAGS), Some(Value::Num(n)) if *n as i32 & 128 != 0);
                    if !master && !matches!(o.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty()) { continue; }
                    if !pipeline && o.vars.get_sym(sym::RENDER_TARGET).is_some_and(|v| !matches!(v, Value::Null) && !self.flat(v).is_empty()) { continue; }
                    if let Some(row) = pass.builder.row(self, id, Placement::Screen, client, see, previous.or_else(|| snap.screen_omitted.get(&id)), budget) {
                        if row.json.is_empty() { s.screen_omitted.insert(id, row); } else { hud.push(&row); }
                    }
                }
            }
            let screen_base_count = hud.len();
            if !s.screen_image_candidates.is_empty()
                && s.screen_image_candidates.iter().any(|&(_, loc)| {
                    self.obj(loc).is_some_and(|o| {
                        (o.has_vis_locs && self.vis_locs_lists.get(&loc).is_some_and(|l| !l.borrow().items.is_empty()))
                            || matches!(o.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty())
                    })
                })
            {
                if let Some(Value::List(list)) = self.obj(client).and_then(|o| o.vars.get_sym(sym::SCREEN)) {
                    for id in list.borrow().items.iter().filter_map(Value::as_ref) {
                        let Some(o) = self.obj(id) else { continue };
                        if !matches!(o.vars.get_sym(sym::SCREEN_LOC), Some(Value::Text(t)) if !t.is_empty()) {
                            continue;
                        }
                        if o.vars.get_sym(sym::INVISIBILITY).and_then(Value::as_num).is_some_and(|n| n >= 101.0) {
                            continue;
                        }
                        if !pipeline
                            && o.vars
                                .get_sym(sym::RENDER_TARGET)
                                .is_some_and(|v| !matches!(v, Value::Null) && !self.flat(v).is_empty())
                        {
                            continue;
                        }
                        s.screen_roots.insert(id);
                    }
                }
                if !s.screen_roots.is_empty() {
                    for i in 0..s.screen_image_candidates.len() {
                        let (img, loc) = s.screen_image_candidates[i];
                        s.screen_image_watch_objs.push(img);
                        s.screen_image_watch_objs.push(loc);
                        if let Some(vl) = self.vis_locs_lists.get(&loc) {
                            s.screen_image_watch_lists.push(vl.clone());
                        }
                        if !self.resolve_screen_image_chain(loc, &|id| s.screen_roots.contains(&id), &mut s.screen_chain) {
                            s.unattached_screen_images.push((img, loc));
                            continue;
                        }
                        for &node in &s.screen_chain {
                            s.screen_image_watch_objs.push(node);
                            if let Some(vl) = self.vis_locs_lists.get(&node) {
                                s.screen_image_watch_lists.push(vl.clone());
                            }
                            if let Some(vc) = self.vis_contents_lists.get(&node) {
                                s.screen_image_watch_lists.push(vc.clone());
                            }
                        }
                        let host = s.screen_chain[0];
                        let Some((anchor_x, anchor_y)) = self.screen_chain_anchor(&s.screen_chain) else {
                            continue;
                        };
                        let loc_plane = self.effective_screen_chain_plane(&s.screen_chain);
                        let loc_layer = self.effective_screen_chain_layer(&s.screen_chain);
                        let is_override = self
                            .obj(img)
                            .and_then(|o| o.vars.get_sym(sym::OVERRIDE))
                            .is_some_and(Value::truthy);
                        let loc_alpha = if is_override {
                            255.0
                        } else {
                            self.effective_screen_chain_alpha(&s.screen_chain)
                        };
                        let pos = Placement::ScreenImage {
                            host,
                            anchor_x,
                            anchor_y,
                            loc_plane: loc_plane.to_bits(),
                            loc_layer: loc_layer.to_bits(),
                            loc_alpha: loc_alpha.to_bits(),
                            non_override: !is_override,
                        };
                        if let Some(row) = pass.builder.row(
                            self,
                            img,
                            pos,
                            client,
                            see,
                            snap.screen.previous(img, hud.len()).or_else(|| snap.screen_omitted.get(&img)),
                            budget,
                        ) {
                            s.screen_has_images = true;
                            if row.json.is_empty() {
                                s.screen_omitted.insert(img, row);
                                continue;
                            }
                            hud.push(&row);
                            if is_override {
                                if loc == host {
                                    s.screen_hidden.insert(host);
                                } else {
                                    s.screen_hidden_vis.entry(host).or_default().insert(loc);
                                }
                            }
                        }
                    }
                }
            }
            let same_hud = hud.finish(!s.screen_hidden.is_empty() || !s.screen_hidden_vis.is_empty())
                && s.screen_hidden_vis.is_empty();
            if !s.screen_hidden_vis.is_empty() {
                let base_len = screen_base_count.min(s.screen.len());
                for row in s.screen[..base_len].iter_mut() {
                    if let Some(excluded) = s.screen_hidden_vis.get(&row.id) {
                        match pass.builder.row_excluding(self, row.id, Placement::Screen, client, see, excluded, budget) {
                            Some(filtered) if !filtered.json.is_empty() => *row = filtered,
                            _ => {
                                s.screen_hidden.insert(row.id);
                            }
                        }
                    }
                }
            }
            if !s.screen_hidden.is_empty() {
                let mut n = 0;
                s.screen.retain(|r| {
                    n += 1;
                    if n > screen_base_count || !s.screen_hidden.contains(&r.id) {
                        return true;
                    }
                    false
                });
            }
            same_hud
        };
        if let Some(t) = t_scr0 {
            pass.phase_timings.screen_ns += t.elapsed().as_nanos() as u64;
        }
        (same_atoms, same_screen)
    }

    /// Phase 1 staging for one browser client under multi-core parallel view fanout.
    /// Returns `None` if the client was queued into `(commits, jobs)` (or had no
    /// changes and was finalized immediately); returns `Some(sent)` if handled
    /// directly by `send_view` (shared public window) or had no eye, in which case
    /// the caller finishes cursor, `sent_out`, and timing.
    #[allow(clippy::too_many_arguments)]
    fn prepare_view_job<T>(
        &mut self,
        client: ObjId,
        transport: T,
        camera: Option<Camera>,
        pre_images: Option<&[parallel::ImageFilterItem]>,
        pass: &mut ViewPass,
        budget: &Rc<Budget>,
        syms: ViewSyms,
        icon_size: (u16, u16),
        measure_start: Option<Instant>,
        is_subpass: bool,
        commits: &mut Vec<parallel::MainCommit<T>>,
        jobs: &mut Vec<parallel::Phase2Job>,
    ) -> Option<bool> {
        let Some(Camera { mob, eye, center: center @ (cx, cy, z), extent: (rx, ry), shift, public }) = camera else {
            return Some(false);
        };
        let out=&self.clients[&client].out;
        let ss14 = out.is_ss14();
        let view_binary = out.view_binary();
        let supports_sight_turf = out.supports_sight_turf();
        let ws_deflate = out.ws_deflate();
        let compact = out.compact_views();
        let pose_deltas = ss14 || (compact && out.pose_deltas());
        let edge_guard = out.edge_guard();
        let shade_enabled = out.sight_shade();
        let view_now = self.caches.view_time.unwrap_or(self.time);
        let eye_pixel_bits = self.client_eye_pixel_bits(client);
        let client_anim = self.serialize_client_anim(client, view_now);
        let window = public.filter(|k| pass.windows.get(k).is_some_and(|&n| n > 1));
        if window.is_some() {
            // Preserve `Rc::ptr_eq` Transition sharing for identical public windows.
            drop(transport);
            let sent = self.send_view(client, camera, pass, budget, syms, icon_size, is_subpass);
            return Some(sent);
        }
        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
        let mut eye_state = Eye {
            id: eye,
            mob,
            z,
            mount: None,
            glide: self.obj(eye).map_or(0.0, wire_glide).to_bits(),
            step: self.eye_step(eye),
            pixel: eye_pixel_bits,
        };
        let time = Some(view_now);
        let mount = self.eye_mount(eye_state, syms);
        let mob_sight_flags = self.sight_flags(mob);
        let runs = compact && out.order_runs();
        let layer_cache = out.layer_cache();
        let c = self.clients.get_mut(&client).unwrap();
        let delta_enabled = c.delta_enabled;
        let binary_seq = c.binary_seq;
        let cursor = if std::mem::take(&mut c.force_full) || c.out.take_needs_full_resync() {
            c.last_snapshot.take().and_then(|s| s.last_cursor)
        } else {
            None
        };
        let previous = c.last_snapshot.take();
        let moving = previous.as_ref().is_none_or(|snapshot| {
            snapshot.eye.is_none_or(|old| old.id != eye_state.id || old.z != z
                || (snapshot.header.cx, snapshot.header.cy, old.step, old.pixel) != (cx, cy, eye_state.step, eye_state.pixel))
        });
        let trace_move = c.move_trace.as_mut().and_then(|trace| {
            if mob != eye { return None; }
            let from = previous.as_ref().and_then(|snap| {
                let old = snap.eye.filter(|old| old.id == mob && old.mob == mob)?;
                Some(super::move_trace::Pose { center: (snap.header.cx, snap.header.cy, old.z), step: old.step })
            });
            trace.take(self.clock_tick - u64::from(self.caches.view_time.is_some()), mob, from, super::move_trace::Pose { center, step: eye_state.step })
        });
        let first = previous.is_none();
        let mut snap = previous.or_else(|| c.spare_snapshot.take()).unwrap_or_default();
        if first {
            snap.hud_valid.take();
            snap.hud_watch_failed = false;
            snap.cached_los = None;
            snap.images_watch.take();
            snap.ext2_opaque_key = None;
            snap.ext2_lights_key = None;
        }
        if cursor.is_some() {
            snap.last_cursor = cursor;
        }
        let pipeline = crate::appearance::render_pipeline();
        let prev_eye_delta = self.effective_prev_eye_delta(client, &snap, eye_state.id, eye_state.mob, center, eye_state.step);
        let ray_fow = self.eye_uses_ray_fow(mob, eye, self.client_perspective(client));
        let prof = profile_view_phases_enabled();
        let t_sight0 = prof.then(Instant::now);
        let sight = self.eye_sight_cached(
            client,
            mob,
            eye,
            center,
            los_rx,
            los_ry,
            shade_enabled && pipeline,
            eye_state.step,
            prev_eye_delta,
            &mut snap.cached_los,
        );
        if let Some(t) = t_sight0 {
            pass.phase_timings.eye_sight_ns += t.elapsed().as_nanos() as u64;
        }
        let partial_los = match &sight {
            EyeSight::Remote { los: Some(mask), opaque: Some(op), turf_opaque: Some(top), flags, .. }
                if ray_fow && (*flags & SEE_THRU) == 0 && (*flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) != (SEE_MOBS | SEE_OBJS | SEE_TURFS) => Some((mask, op, top)),
            _ => None,
        };
        let eye_sight_flags = match &sight {
            EyeSight::Remote { flags, .. } => *flags,
            EyeSight::All => mob_sight_flags,
            EyeSight::None => mob_sight_flags | BLIND,
        };
        let (same_atoms, same_screen) = self.collect_view_inputs(
            client, mob, eye, center, (rx, ry), shift, eye_state, pipeline, edge_guard, &sight,
            None, pre_images, &snap, pass, budget, syms, icon_size,
        );
        let header = Header { cx, cy, rx, ry, tl: self.tick_lag().to_bits(), pipeline };
        let edge_forget = if edge_guard && shift == (0, 0, 0, 0) && ray_fow
            && mob_sight_flags & (BLIND | SEE_MOBS | SEE_OBJS | SEE_TURFS | SEE_THRU) == 0
        {
            self.revoke_departing_ground(&mut snap, eye_state, header)
        } else {
            snap.departing_ground.clear();
            Vec::new()
        };

        let s = &mut pass.scratch;
        snap.screen_has_images = s.screen_has_images;
        if !s.omitted.is_empty() || !snap.omitted.is_empty() {
            if Rc::strong_count(&snap.omitted) == 1 || s.omitted.len() != snap.omitted.len()
                || !s.omitted.iter().all(|(id, r)| snap.omitted.get(id).is_some_and(|old| Rc::ptr_eq(old, r))) {
                std::mem::swap(Rc::make_mut(&mut snap.omitted), &mut s.omitted);
            }
        }
        if !s.fast_screen_hit {
            let had_watch = snap.hud_valid.take().is_some();
            if had_watch || !same_screen {
                snap.hud_watch_failed = false;
            }
            std::mem::swap(&mut snap.screen_omitted, &mut s.screen_omitted);
            if same_screen && pipeline && !snap.hud_watch_failed {
                let catalog = self.catalog_for(client).map(crate::i18n::Catalog::id);
                let img_ctx = if snap.screen_has_images {
                    (s.screen_hidden.is_empty() && s.screen_hidden_vis.is_empty()).then_some((
                        s.screen_image_candidates.as_slice(),
                        s.unattached_screen_images.as_slice(),
                        s.screen_image_watch_objs.as_slice(),
                        s.screen_image_watch_lists.as_slice(),
                    ))
                } else {
                    None
                };
                if !self.try_install_hud_watch(client, &snap, icon_size, catalog, img_ctx) {
                    snap.hud_watch_failed = true;
                }
            }
        }
        let edge_changed = snap.edge_guard != s.edge_guard;
        std::mem::swap(&mut snap.edge_guard, &mut s.edge_guard);
        let enable_fog = shade_enabled && pipeline
            && !syms.ty_mob_dead.is_some_and(|dead|
                self.obj(mob).is_some_and(|o| self.is_subtype(o.ty, dead)));
        let (sight_shade, sight_opaque, sight_turf_opaque) = match partial_los {
            Some((seen, opaque, turf_opaque)) if enable_fog => {
                if los_rx == rx && los_ry == ry {
                    (Some(Rc::clone(seen)), Some(Rc::clone(opaque)), Some(Rc::clone(turf_opaque)))
                } else {
                    (
                        Some(crop_centered_mask(seen, los_rx, los_ry, rx, ry)),
                        Some(crop_centered_mask(opaque, los_rx, los_ry, rx, ry)),
                        Some(crop_centered_mask(turf_opaque, los_rx, los_ry, rx, ry)),
                    )
                }
            }
            _ => (None, None, None),
        };
        let shade_changed = changed_mask(&snap.sight_shade,&sight_shade);
        let opaque_changed = changed_mask(&snap.sight_opaque,&sight_opaque);
        let turf_opaque_changed = (!view_binary || supports_sight_turf) && changed_mask(&snap.sight_turf_opaque,&sight_turf_opaque);
        let flags_changed = snap.sight_flags != eye_sight_flags;
        let anim_changed = snap.client_anim != client_anim;
        snap.sight_shade = sight_shade;
        snap.sight_opaque = sight_opaque;
        snap.sight_turf_opaque = sight_turf_opaque;
        snap.sight_flags = eye_sight_flags;

        if same_atoms {
            eye_state.mount = mount.filter(|id| snap.atoms.index.contains_key(id) && !snap.edge_guard.contains(id));
        }
        let header_changed = header != snap.header;
        let t_ext2 = prof.then(Instant::now);
        let cached_lights = s.light_candidates_complete.then_some(s.cached_lights.as_slice());
        let light_cands = s.light_candidates_complete.then_some(s.light_candidates.as_slice());
        let (ext2, ext_changed, ext2_row_count) = if same_atoms || !s.atom_patches.is_empty() {
            // Borrow `snap.atoms` via `Rc::clone` briefly so `snap` can be updated mutably.
            let atoms_rc = Rc::clone(&snap.atoms);
            let n = light_cands.map_or(atoms_rc.order.len(), |c| c.len() + s.cached_lights.len());
            let (e, chg) = self.update_view_extensions(
                client,
                eye_state,
                header,
                &atoms_rc.order,
                cached_lights,
                light_cands,
                &s.hidden,
                same_atoms,
                &mut snap,
                &mut pass.ty_default_light,
                &mut pass.mob_dir_lights,
                &mut pass.ext2_lights,
            );
            (e, chg, n)
        } else {
            let n = light_cands.map_or(s.atoms.len(), |c| c.len() + s.cached_lights.len());
            let (e, chg) = self.update_view_extensions(
                client,
                eye_state,
                header,
                &s.atoms,
                cached_lights,
                light_cands,
                &s.hidden,
                false,
                &mut snap,
                &mut pass.ty_default_light,
                &mut pass.mob_dir_lights,
                &mut pass.ext2_lights,
            );
            (e, chg, n)
        };
        if let Some(t) = t_ext2 {
            pass.phase_timings.ext2_ns += t.elapsed().as_nanos() as u64;
            if ext2.is_some() {
                pass.phase_timings.ext2_clients += 1;
                pass.phase_timings.total_ext2_rows += ext2_row_count as u64;
            }
        }
        if prof {
            if same_atoms { pass.phase_timings.same_atoms += 1; }
            if same_screen { pass.phase_timings.same_screen += 1; }
            if ext_changed { pass.phase_timings.ext_changed += 1; }
        }
        let force_send = ext_changed || first || header_changed || edge_changed || shade_changed || opaque_changed || turf_opaque_changed || flags_changed || anim_changed || !edge_forget.is_empty();

        // Fast-skip completely unchanged clients without touching Phase 2.
        if same_atoms && same_screen && !force_send && snap.eye == Some(eye_state) {
            if prof {
                pass.phase_timings.fast_skipped += 1;
            }
            snap.eye = Some(eye_state);
            snap.client_anim = client_anim;
            snap.header = header;
            self.clients.get_mut(&client).unwrap().last_snapshot = Some(snap);
            self.send_map_cursor(client, syms.mouse_pointer_icon);
            return None;
        }

        let early_dedup = (is_subpass && !first)
            .then(|| {
                self.build_early_dedup_state(
                    client,
                    mob,
                    eye,
                    center,
                    (rx, ry),
                    shift,
                    eye_state,
                    header,
                    mob_sight_flags,
                    &sight,
                    &snap,
                    s,
                    icon_size,
                )
            })
            .flatten();

        let spare = pass.row_buffers.pop().unwrap_or_default();
        let incoming_atoms = std::mem::replace(&mut s.atoms, spare.atoms);
        let atom_patches = std::mem::replace(&mut s.atom_patches, spare.atom_patches);
        let incoming_screen = std::mem::replace(&mut s.screen, spare.screen);
        let screen_patches = std::mem::replace(&mut s.screen_patches, spare.screen_patches);

        let atom_index = if same_atoms {
            HashMap::default()
        } else {
            std::mem::take(&mut Rc::make_mut(&mut snap.atoms).index)
        };
        let screen_index = if same_screen {
            HashMap::default()
        } else {
            std::mem::take(&mut snap.screen.index)
        };
        let known_appearances = std::mem::take(&mut snap.known_appearances);
        let known_layers = std::mem::take(&mut snap.known_layers);
        let edge_guard_owned = std::mem::take(&mut snap.edge_guard);
        let old_eye = snap.eye;
        let old_header_tl = snap.header.tl;

        commits.push(parallel::MainCommit {
            client,
            snap,
            incoming_atoms,
            atom_patches,
            incoming_screen,
            screen_patches,
            same_atoms,
            same_screen,
            transport,
            moving,
            measure_start,
            early_dedup,
        });
        jobs.push(parallel::Phase2Job {
            ext2,
            old_atoms: rows::HandleSlice::empty(),
            incoming_atoms: rows::HandleSlice::empty(),
            atom_patches: rows::PatchSlice::empty(),
            old_screen: rows::HandleSlice::empty(),
            incoming_screen: rows::HandleSlice::empty(),
            screen_patches: rows::PatchSlice::empty(),
            sight_shade: None,
            sight_opaque: None,
            sight_turf_opaque: None,
            atom_index,
            screen_index,
            known_appearances,
            known_layers,
            binary_seq,
            edge_guard: edge_guard_owned,
            edge_forget,
            trace_move,
            client_anim,
            same_atoms,
            same_screen,
            first,
            delta_enabled,
            compact,
            runs,
            layer_cache,
            send_poses: pose_deltas && !first && delta_enabled,
            ss14,
            old_header_tl,
            view_binary,
            supports_sight_turf,
            ws_deflate,
            icon_size,
            force_send,
            header,
            old_eye,
            eye_state,
            mount,
            time,
            sight_flags: eye_sight_flags,
            atom_order: dmrun_protocol::binary_view::OrderUpdate::Unchanged,
            screen_order: dmrun_protocol::binary_view::OrderUpdate::Unchanged,
            output: None,
        });
        None
    }

    fn send_view(&mut self, client: ObjId, camera: Option<Camera>, pass: &mut ViewPass, budget: &Rc<Budget>, syms: ViewSyms, icon_size: (u16, u16), is_subpass: bool) -> bool {
        let transport = self.clients[&client].out.view_start();
        let Some(Camera { mob, eye, center: center @ (cx, cy, z), extent: (rx, ry), shift, public }) = camera else { return false };
        let view_now = self.caches.view_time.unwrap_or(self.time);
        let eye_pixel_bits = self.client_eye_pixel_bits(client);
        let client_anim = self.serialize_client_anim(client, view_now);
        let (los_rx, los_ry) = expanded_los_extent((rx, ry), shift);
        let mut eye_state = Eye { id: eye, mob, z, mount: None, glide: self.obj(eye).map_or(0.0, wire_glide).to_bits(), step: self.eye_step(eye), pixel: eye_pixel_bits };
        let time = Some(view_now);
        let ss14 = self.clients[&client].out.is_ss14();
        let view_binary = self.clients[&client].out.view_binary();
        let supports_sight_turf = self.clients[&client].out.supports_sight_turf();
        let ws_deflate = self.clients[&client].out.ws_deflate();
        let compact = self.clients[&client].out.compact_views();
        let pose_deltas = ss14 || (compact && self.clients[&client].out.pose_deltas());
        let edge_guard = self.clients[&client].out.edge_guard();
        let shade_enabled = self.clients[&client].out.sight_shade();
        let window = public.filter(|k| pass.windows.get(k).is_some_and(|&n| n > 1));
        let mount = self.eye_mount(eye_state, syms);
        let mob_sight_flags = self.sight_flags(mob);
        let c = self.clients.get_mut(&client).unwrap();
        let cursor = if std::mem::take(&mut c.force_full) || c.out.take_needs_full_resync() {
            c.last_snapshot.take().and_then(|s| s.last_cursor)
        } else {
            None
        };
        let previous = c.last_snapshot.take();
        let moving = previous.as_ref().is_none_or(|snapshot| {
            snapshot.eye.is_none_or(|old| old.id != eye_state.id || old.z != z ||
                (snapshot.header.cx, snapshot.header.cy, old.step, old.pixel) != (cx, cy, eye_state.step, eye_state.pixel))
        });
        let trace_move = c.move_trace.as_mut().and_then(|trace| {
            if mob != eye { return None; }
            let from = previous.as_ref().and_then(|snap| {
                let old = snap.eye.filter(|old| old.id == mob && old.mob == mob)?;
                Some(super::move_trace::Pose { center: (snap.header.cx, snap.header.cy, old.z), step: old.step })
            });
            trace.take(self.clock_tick - u64::from(self.caches.view_time.is_some()), mob, from, super::move_trace::Pose { center, step: eye_state.step })
        });
        let first = previous.is_none();
        // A spare has no row handles. Keep its vector/map allocations across
        // full resyncs, but start the new connection/locale with a full frame.
        let mut snap = previous.or_else(|| c.spare_snapshot.take()).unwrap_or_default();
        if first {
            snap.hud_valid.take();
            snap.hud_watch_failed = false;
            snap.cached_los = None;
            snap.images_watch.take();
            snap.ext2_opaque_key = None;
            snap.ext2_lights_key = None;
        }
        if cursor.is_some() {
            snap.last_cursor = cursor;
        }
        // A mount relationship is private per eye even when terrain rows can
        // be shared. When it changes without a map change, still send a view.
        let transition = window.filter(|_| mount.is_none() && snap.eye.is_none_or(|eye| eye.mount.is_none()) && client_anim.is_none() && snap.client_anim.is_none())
            .and_then(|k| pass.transitions.get(&k));
        if let Some(t) = transition.filter(|t| t.replayable && snap.eye == Some(eye_state) && !first && c.delta_enabled == t.delta_enabled && snap.screen.order.is_empty()
            && snap.header == t.old_header && Rc::ptr_eq(&t.before, &snap.atoms)
            && snap.sight_flags == mob_sight_flags) {
            if let Some((is_delta, wire)) = &t.wire {
                let _ = c.out.send_view_traced(*is_delta, with_eye(wire.clone(), eye_state, time, &snap.edge_guard, &[], None, None, snap.sight_flags, trace_move), transport, moving);
            }
            snap.omitted = t.omitted.clone();
            snap.header = t.header;
            snap.atoms = t.after.clone();
            c.last_snapshot = Some(snap);
            return t.wire.is_some();
        }
        let pipeline = crate::appearance::render_pipeline();
        let prev_eye_delta = self.effective_prev_eye_delta(client, &snap, eye_state.id, eye_state.mob, center, eye_state.step);
        let ray_fow = self.eye_uses_ray_fow(mob, eye, self.client_perspective(client));
        let prof = profile_view_phases_enabled();
        let t_sight0 = prof.then(Instant::now);
        let sight = self.eye_sight_cached(
            client,
            mob,
            eye,
            center,
            los_rx,
            los_ry,
            shade_enabled && pipeline,
            eye_state.step,
            prev_eye_delta,
            &mut snap.cached_los,
        );
        if let Some(t) = t_sight0 {
            pass.phase_timings.eye_sight_ns += t.elapsed().as_nanos() as u64;
        }
        let partial_los = match &sight {
            EyeSight::Remote { los: Some(mask), opaque: Some(op), turf_opaque: Some(top), flags, .. }
                if ray_fow && (*flags & SEE_THRU) == 0 && (*flags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) != (SEE_MOBS | SEE_OBJS | SEE_TURFS) => Some((mask, op, top)),
            _ => None,
        };
        let eye_sight_flags = match &sight {
            EyeSight::Remote { flags, .. } => *flags,
            EyeSight::All => mob_sight_flags,
            EyeSight::None => mob_sight_flags | BLIND,
        };
        let transition_after = transition.map(|t| t.after.clone());
        let (same_atoms, same_screen) = self.collect_view_inputs(
            client, mob, eye, center, (rx, ry), shift, eye_state, pipeline, edge_guard, &sight,
            transition_after.as_deref().map(|r| r.order.as_slice()), None, &snap, pass, budget, syms, icon_size,
        );
        let s = &mut pass.scratch;
        snap.screen_has_images = s.screen_has_images;
        let header = Header { cx, cy, rx, ry, tl: self.tick_lag().to_bits(), pipeline };
        let edge_forget = if edge_guard && shift == (0, 0, 0, 0) && ray_fow
            && mob_sight_flags & (BLIND | SEE_MOBS | SEE_OBJS | SEE_TURFS | SEE_THRU) == 0
        {
            self.revoke_departing_ground(&mut snap, eye_state, header)
        } else {
            snap.departing_ground.clear();
            Vec::new()
        };
        let has_transition = transition_after.is_some();
        let share = window.filter(|_| !has_transition && pass.transition_bytes < 8 * 1024 * 1024);
        let replayable = !first && snap.eye == Some(eye_state) && snap.screen.order.is_empty() && client_anim.is_none() && snap.client_anim.is_none();
        let before = share.map(|_| snap.atoms.clone());
        let runs = compact && self.clients[&client].out.order_runs();
        let compact_delta = runs && !first && self.clients[&client].delta_enabled;
        let send_poses = pose_deltas && !first && self.clients[&client].delta_enabled;
        let ss14_delta = ss14 && !first && self.clients[&client].delta_enabled;
        let pose_mode = if !send_poses {
            rows::PoseMode::None
        } else if ss14 {
            rows::PoseMode::Ss14 { tl_unchanged: snap.header.tl == header.tl }
        } else {
            rows::PoseMode::Browser
        };
        let atoms_changed = if same_atoms {
            s.atom_order = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
            s.removed_atoms.clear();
            false
        } else {
            Rc::make_mut(&mut snap.atoms).update_with_options(
                &mut s.atoms,
                &mut s.atom_patches,
                &mut s.changed_atoms,
                (!view_binary && !ss14 && compact_delta).then_some(&mut s.atom_runs),
                (view_binary && compact_delta).then_some(&mut s.atom_order),
                send_poses.then_some(&mut s.pose_deltas),
                pose_mode,
                ss14_delta.then_some(&mut s.removed_atoms),
            )
        };
        if let Some(t) = window.filter(|_| mount.is_none() && snap.eye.is_none_or(|eye| eye.mount.is_none()) && client_anim.is_none() && snap.client_anim.is_none()).and_then(|k| pass.transitions.get(&k)) {
            snap.atoms = t.after.clone();
            snap.omitted = t.omitted.clone();
        } else if !s.omitted.is_empty() || !snap.omitted.is_empty() {
            if Rc::strong_count(&snap.omitted) == 1 || s.omitted.len() != snap.omitted.len()
                || !s.omitted.iter().all(|(id, r)| snap.omitted.get(id).is_some_and(|old| Rc::ptr_eq(old, r))) {
                std::mem::swap(Rc::make_mut(&mut snap.omitted), &mut s.omitted);
            }
        }
        let screen_changed = if same_screen {
            s.screen_order = dmrun_protocol::binary_view::OrderUpdate::Unchanged;
            s.removed_screen.clear();
            false
        } else {
            snap.screen.update_with_options(
                &mut s.screen,
                &mut s.screen_patches,
                &mut s.changed_screen,
                (!view_binary && !ss14 && compact_delta).then_some(&mut s.screen_runs),
                (view_binary && compact_delta).then_some(&mut s.screen_order),
                None,
                rows::PoseMode::None,
                ss14_delta.then_some(&mut s.removed_screen),
            )
        };
        if !s.fast_screen_hit {
            let had_watch = snap.hud_valid.take().is_some();
            if had_watch || !same_screen {
                snap.hud_watch_failed = false;
            }
            std::mem::swap(&mut snap.screen_omitted, &mut s.screen_omitted);
        }
        if !same_screen {
            snap.rebuild_screen_fast(icon_size);
        }
        if !s.fast_screen_hit && pipeline && !snap.hud_watch_failed {
            let catalog = self.catalog_for(client).map(crate::i18n::Catalog::id);
            let img_ctx = if snap.screen_has_images {
                (s.screen_hidden.is_empty() && s.screen_hidden_vis.is_empty()).then_some((
                    s.screen_image_candidates.as_slice(),
                    s.unattached_screen_images.as_slice(),
                    s.screen_image_watch_objs.as_slice(),
                    s.screen_image_watch_lists.as_slice(),
                ))
            } else {
                None
            };
            if !self.try_install_hud_watch(client, &snap, icon_size, catalog, img_ctx) {
                snap.hud_watch_failed = true;
            }
        }
        let edge_changed = snap.edge_guard != s.edge_guard;
        std::mem::swap(&mut snap.edge_guard, &mut s.edge_guard);
        let enable_fog = shade_enabled && pipeline
            && !syms.ty_mob_dead.is_some_and(|dead|
                self.obj(mob).is_some_and(|o| self.is_subtype(o.ty, dead)));
        let (sight_shade, sight_opaque, sight_turf_opaque) = match partial_los {
            Some((seen, opaque, turf_opaque)) if enable_fog => {
                if los_rx == rx && los_ry == ry {
                    (Some(Rc::clone(seen)), Some(Rc::clone(opaque)), Some(Rc::clone(turf_opaque)))
                } else {
                    (
                        Some(crop_centered_mask(seen, los_rx, los_ry, rx, ry)),
                        Some(crop_centered_mask(opaque, los_rx, los_ry, rx, ry)),
                        Some(crop_centered_mask(turf_opaque, los_rx, los_ry, rx, ry)),
                    )
                }
            }
            _ => (None, None, None),
        };
        let shade_changed = changed_mask(&snap.sight_shade,&sight_shade);
        let opaque_changed = changed_mask(&snap.sight_opaque,&sight_opaque);
        let turf_opaque_changed = (!view_binary || supports_sight_turf) && changed_mask(&snap.sight_turf_opaque,&sight_turf_opaque);
        let flags_changed = snap.sight_flags != eye_sight_flags;
        let anim_changed = snap.client_anim != client_anim;
        snap.sight_shade = sight_shade;
        snap.sight_opaque = sight_opaque;
        snap.sight_turf_opaque = sight_turf_opaque;
        snap.sight_flags = eye_sight_flags;
        let replayable = replayable && !shade_changed && !opaque_changed && !turf_opaque_changed && !flags_changed && !anim_changed;
        eye_state.mount = mount.filter(|id| snap.atoms.index.contains_key(id) && !snap.edge_guard.contains(id));
        let atoms_rc = Rc::clone(&snap.atoms);
        let cached_lights = s.light_candidates_complete.then_some(s.cached_lights.as_slice());
        let light_cands = s.light_candidates_complete.then_some(s.light_candidates.as_slice());
        let (_, ext_changed) = self.update_view_extensions(
            client,
            eye_state,
            header,
            &atoms_rc.order,
            cached_lights,
            light_cands,
            &s.hidden,
            same_atoms,
            &mut snap,
            &mut pass.ty_default_light,
            &mut pass.mob_dir_lights,
            &mut pass.ext2_lights,
        );
        drop(atoms_rc);
        let c = self.clients.get_mut(&client).unwrap();
        let should_send = ext_changed || first || snap.eye != Some(eye_state) || anim_changed || header != snap.header || atoms_changed || screen_changed || edge_changed || shade_changed || opaque_changed || turf_opaque_changed || flags_changed || !edge_forget.is_empty();
        let wire = if should_send {
            let atoms = &snap.atoms.order;
            let screen = &snap.screen.order;
            let changes = (c.delta_enabled && !first).then_some((s.changed_atoms.as_slice(), s.changed_screen.as_slice()));
            if ss14 {
                let pkt = rows::encode_ss14_handles(
                    header,
                    eye_state,
                    time,
                    snap.sight_flags,
                    atoms,
                    screen,
                    changes,
                    if send_poses { &s.pose_deltas } else { &[] },
                    edge_forget,
                    std::mem::take(&mut s.removed_atoms),
                    std::mem::take(&mut s.removed_screen),
                );
                let _ = c.out.send_ss14_view(pkt);
                None
            } else if view_binary {
                let is_delta = changes.is_some();
                let mut bin_state = binary_wire::BinaryClientState {
                    seq: c.binary_seq,
                    known_appearances: std::mem::take(&mut snap.known_appearances),
                    known_layers: std::mem::take(&mut snap.known_layers),
                };
                let opts = if ws_deflate {
                    dmrun_protocol::binary_view::EncodeOptions::raw()
                } else {
                    dmrun_protocol::binary_view::EncodeOptions::auto_deflate(256)
                };
                let packet = binary_wire::encode_view_binary_with_anim(
                    header,
                    icon_size,
                    atoms,
                    screen,
                    changes,
                    std::mem::take(&mut s.atom_order),
                    std::mem::take(&mut s.screen_order),
                    if send_poses { &s.pose_deltas } else { &[] },
                    binary_wire::BinaryViewExtras {
                        ext2:snap.ext2.as_deref(),
                        eye: eye_state,
                        time,
                        edge_guard: &snap.edge_guard,
                        edge_forget: &edge_forget,
                        sight_shade: snap.sight_shade.as_deref(),
                        sight_opaque: snap.sight_opaque.as_deref(),
                        sight_turf_opaque: supports_sight_turf.then_some(snap.sight_turf_opaque.as_deref()).flatten(),
                        sight_flags: snap.sight_flags,
                        trace_move: trace_move.as_ref(),
                        compact_dict: compact,
                    },
                    client_anim.as_deref(),
                    &pass.dictionary,
                    &mut bin_state,
                    opts,
                );
                c.binary_seq = bin_state.seq;
                snap.known_appearances = bin_state.known_appearances;
                snap.known_layers = bin_state.known_layers;
                let _ = c.out.send_view_binary(is_delta, packet, transport, moving);
                None
            } else {
                let (is_delta, outgoing) = if compact {
                    (changes.is_some(), rows::encode(header, atoms, screen, changes,
                        Some(rows::CompactView { table: &pass.dictionary, known: &mut snap.known_appearances,
                            layers: c.out.layer_cache().then_some(&mut snap.known_layers),
                            runs: runs.then_some((&s.atom_runs, &s.screen_runs)),
                            poses: (send_poses && !s.pose_deltas.is_empty()).then_some(s.pose_deltas.as_slice()) })))
                } else {
                    let delta = changes.map(|changes| rows::message(header, atoms, screen, Some(changes)))
                        .filter(|d| rows::delta_is_smaller(atoms, screen, d.len()));
                    match delta {
                        Some(delta) => (true, delta),
                        None => (false, rows::message(header, atoms, screen, None)),
                    }
                };
                if share.is_some() {
                    let _ = c.out.send_view_traced(is_delta, with_eye_anim(outgoing.clone(), eye_state, time, &snap.edge_guard, &edge_forget, snap.sight_shade.as_deref(), snap.sight_opaque.as_deref(), snap.sight_turf_opaque.as_deref(), snap.sight_flags, trace_move, client_anim.as_deref()), transport, moving);
                    Some((is_delta, outgoing))
                } else {
                    let _ = c.out.send_view_traced(is_delta, append_ext2(with_eye_anim(outgoing, eye_state, time, &snap.edge_guard, &edge_forget, snap.sight_shade.as_deref(), snap.sight_opaque.as_deref(), snap.sight_turf_opaque.as_deref(), snap.sight_flags, trace_move, client_anim.as_deref()), snap.ext2.as_deref()), transport, moving);
                    None
                }
            }
        } else { None };
        if let (Some(key), Some(before)) = (share, before) {
            let bytes = wire.as_ref().map_or(0, |(_, payload)| payload.len())
                + (before.order.len() + snap.atoms.order.len()) * std::mem::size_of::<(Handle, ObjId, usize)>();
            if pass.transition_bytes + bytes <= 8 * 1024 * 1024 {
                let after = snap.atoms.clone();
                pass.transition_bytes += bytes;
                pass.transitions.insert(key, Transition { before, after, omitted: snap.omitted.clone(), old_header: snap.header, header, delta_enabled: c.delta_enabled, replayable, wire });
            }
        }
        snap.eye = Some(eye_state);
        snap.client_anim = client_anim;
        snap.header = header;
        let early_dedup = (is_subpass && should_send && !first)
            .then(|| {
                self.build_early_dedup_state(
                    client,
                    mob,
                    eye,
                    center,
                    (rx, ry),
                    shift,
                    eye_state,
                    header,
                    mob_sight_flags,
                    &sight,
                    &snap,
                    s,
                    icon_size,
                )
            })
            .flatten();
        self.clients.get_mut(&client).unwrap().last_snapshot = Some(snap);
        if is_subpass && should_send {
            self.caches.early_input_views.set_dedup(client, early_dedup);
        }
        should_send
    }
}

pub(super) struct NativeScope {
    center: (i32, i32),
    reach: (i32, i32),
    sight: ScopeSight,
}

enum ScopeSight {
    Blocked,
    Open,
    Strict { in_view: [(i32, i32); 2], near: EyeSight, wide: EyeSight },
}

impl NativeScope {
    /// The layers of a tile the client gets, see `mirror`.
    #[inline]
    pub(super) fn layers(&self, x: i32, y: i32) -> u8 {
        use super::native_view::mirror::{ALL, TURF};
        if matches!(self.sight, ScopeSight::Blocked) { return 0; }
        if (x - self.center.0).abs() > self.reach.0 || (y - self.center.1).abs() > self.reach.1 { return TURF; }
        let ScopeSight::Strict { in_view: [columns, rows], near, wide } = &self.sight else { return ALL };
        let in_view = (columns.0..=columns.1).contains(&x) && (rows.0..=rows.1).contains(&y);
        TURF | if in_view { near } else { wide }.layers(x, y)
    }
}

enum EyeSight {
    None,
    All,
    Remote {
        x: i32,
        y: i32,
        rx: i32,
        ry: i32,
        los: Option<Rc<[bool]>>,
        opaque: Option<Rc<[bool]>>,
        turf_opaque: Option<Rc<[bool]>>,
        flags: i32,
        blind: bool,
        mob: ObjId,
    },
}

impl EyeSight {
    #[inline]
    fn sees_self(&self) -> bool {
        matches!(self, Self::Remote { flags, .. } if flags & SEE_SELF != 0)
    }

    #[inline]
    fn tile_fully_visible(&self, ax: i32, ay: i32) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Remote { x, y, rx, ry, los, blind, .. } => {
                if *blind { return false; }
                let (dx, dy) = (ax - x, ay - y);
                dx.abs() <= *rx
                    && dy.abs() <= *ry
                    && los.as_deref().is_none_or(|m| m[((dy + ry) * (2 * rx + 1) + dx + rx) as usize])
            }
        }
    }

    /// Returns `0` if every tile in `[x_lo..=x_hi, ay]` is outside LOS,
    /// `2` if every tile is inside LOS, and `1` if mixed.
    #[inline]
    fn range_visibility(&self, x_lo: i32, x_hi: i32, ay: i32) -> u8 {
        match self {
            Self::All => 2,
            Self::None => 0,
            Self::Remote { x, y, rx, ry, los, blind, .. } => {
                if *blind {
                    return 0;
                }
                let dy = ay - y;
                if dy.abs() > *ry || x_hi < x - rx || x_lo > x + rx {
                    return 0;
                }
                let in_x = x_lo >= x - rx && x_hi <= x + rx;
                match los.as_deref() {
                    None => if in_x { 2 } else { 1 },
                    Some(m) => {
                        let base = ((dy + ry) * (2 * rx + 1)) as usize;
                        let cl_lo = x_lo.max(x - rx);
                        let cl_hi = x_hi.min(x + rx);
                        let lo = base + (cl_lo - (x - rx)) as usize;
                        let hi = base + (cl_hi - (x - rx)) as usize;
                        let mut any_true = false;
                        let mut all_true = in_x;
                        for &v in &m[lo..=hi] {
                            any_true |= v;
                            all_true &= v;
                        }
                        if all_true { 2 } else if any_true { 1 } else { 0 }
                    }
                }
            }
        }
    }

    #[inline]
    fn sees_atom(&self, id: ObjId, kind: Kind, ax: i32, ay: i32) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Remote { x, y, rx, ry, los, flags, blind, mob, .. } => {
                let (dx, dy) = (ax - x, ay - y);
                dx.abs() <= *rx
                    && dy.abs() <= *ry
                    && ((!blind && los.as_deref().is_none_or(|m| m[((dy + ry) * (2 * rx + 1) + dx + rx) as usize]))
                        || match kind {
                            Kind::Turf => flags & SEE_TURFS != 0,
                            Kind::Obj => flags & SEE_OBJS != 0,
                            Kind::Mob => flags & SEE_MOBS != 0 || (id == *mob && flags & SEE_SELF != 0),
                            _ => false,
                        })
            }
        }
    }

    fn layers(&self, x: i32, y: i32) -> u8 {
        use super::native_view::mirror::{ALL, MOB, OBJ, SELF};
        if self.tile_fully_visible(x, y) { return ALL; }
        let Self::Remote { x: ex, y: ey, rx, ry, flags, .. } = self else { return 0 };
        if (x - ex).abs() > *rx || (y - ey).abs() > *ry { return 0; }
        [(SEE_OBJS, OBJ), (SEE_MOBS, MOB), (SEE_SELF, SELF)].iter().filter(|(sight, _)| flags & sight != 0).map(|(_, layer)| layer).sum()
    }

    fn sees(&self, vm: &Vm, id: ObjId, ax: i32, ay: i32) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Remote { x, y, rx, ry, los, flags, blind, mob, .. } => {
                let (dx, dy) = (ax - x, ay - y);
                dx.abs() <= *rx && dy.abs() <= *ry && ((!blind && los.as_ref().is_none_or(|m| m[((dy + ry) * (2 * rx + 1) + dx + rx) as usize]))
                    || vm.obj(id).is_some_and(|o| match o.kind {
                        Kind::Turf => flags & SEE_TURFS != 0,
                        Kind::Obj => flags & SEE_OBJS != 0,
                        Kind::Mob => flags & SEE_MOBS != 0 || (id == *mob && flags & SEE_SELF != 0),
                        _ => false,
                    }))
            }
        }
    }
}

/// Changes are keyed by object ID; the order arrays retain exact rendering
/// order, including repeated IDs. Each stream starts with a full view.
#[cfg(test)]
fn view_delta(old: &serde_json::Value, new: &serde_json::Value) -> serde_json::Value {
    fn rows(old: &serde_json::Value, new: &serde_json::Value, field: &str) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
        let previous: HashMap<_, _> = old[field].as_array().into_iter().flatten()
            .filter_map(|row| Some((row.get(0)?.as_u64()?, row))).collect();
        let mut changes = Vec::new();
        let mut order = Vec::new();
        for row in new[field].as_array().into_iter().flatten() {
            if let Some(id) = row.get(0).and_then(|v| v.as_u64()) {
                order.push(serde_json::json!(id));
                if previous.get(&id).is_none_or(|old_row| *old_row != row) { changes.push(row.clone()); }
            }
        }
        (changes, order)
    }
    let (atoms, atom_order) = rows(old, new, "atoms");
    let (screen, screen_order) = rows(old, new, "screen");
    serde_json::json!({ "t": "view_delta", "cx": new["cx"], "cy": new["cy"], "rx": new["rx"], "ry": new["ry"], "tl": new["tl"],
        "pipeline": new["pipeline"], "atoms": atoms, "atom_order": atom_order,
        "screen": screen, "screen_order": screen_order })
}

#[cfg(test)]
mod view_delta_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn streams_cursor_changes_and_resets_per_browser_connection() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("cursor.dme");
        std::fs::write(&dme, "/world\n    maxx = 1\n    maxy = 1\n    maxz = 1\n").unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let login = crate::net::Login {
            key: "Cursor".into(), locale: "en".into(), address: "127.0.0.1".into(),
            token: String::new(), cid: String::new(), view_delta: true,
        };
        let connect = |vm: &mut Vm| {
            let (tx, rx) = std::sync::mpsc::channel();
            (vm.connect(&login, crate::net::WsOut::from_channel(tx)), rx)
        };
        let read_cursors = |rx: &std::sync::mpsc::Receiver<String>| {
            rx.try_iter().filter_map(|msg| serde_json::from_str::<serde_json::Value>(&msg).ok())
                .filter(|msg| msg["t"] == "map_cursor").collect::<Vec<_>>()
        };
        let (client, rx) = connect(&mut vm);
        let set_cursor = |vm: &mut Vm, value| {
            vm.set_var(&Value::Ref(client), "mouse_pointer_icon", value).unwrap();
        };
        let msg = |cursor| json!({"t": "map_cursor", "cursor": cursor});
        vm.tick();
        assert_eq!(read_cursors(&rx), [msg(serde_json::Value::Null)]);

        set_cursor(&mut vm, Value::Resource("icons\\pointer.dmi".into()));
        vm.tick();
        assert_eq!(read_cursors(&rx), [msg(json!("icons/pointer.dmi"))]);
        vm.tick();
        assert!(read_cursors(&rx).is_empty());

        set_cursor(&mut vm, Value::str("icons/alternate.dmi"));
        vm.tick();
        assert_eq!(read_cursors(&rx), [msg(json!("icons/alternate.dmi"))]);
        let icon = vm.native_icon(&[Value::Resource("icons/datum.dmi".into())]).unwrap();
        set_cursor(&mut vm, icon);
        vm.tick();
        assert_eq!(read_cursors(&rx), [msg(json!("icons/datum.dmi"))]);

        set_cursor(&mut vm, Value::Null);
        vm.tick();
        assert_eq!(read_cursors(&rx), [msg(serde_json::Value::Null)]);
        vm.tick();
        assert!(read_cursors(&rx).is_empty());

        vm.disconnect(client);
        let (_, reconnected) = connect(&mut vm);
        vm.tick();
        assert_eq!(read_cursors(&reconnected), [msg(serde_json::Value::Null)]);
    }

    #[test]
    fn riding_binding_is_only_visible_reciprocal_and_clears_on_detach() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("riding.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/mob/var/buckled
/obj/vehicle/ridden
    icon = 'mount.dmi'
    var/list/buckled_mobs = list()
/client/New()
    ..()
    var/obj/vehicle/ridden/ride = new(mob.loc)
    mob.buckled = ride
    ride.buckled_mobs += mob
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Rider".into(), locale: "en".into(), address: "127.0.0.1".into(),
            token: String::new(), cid: String::new(), view_delta: true,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let body = vm.client_mob(client).unwrap();
        let mount = vm.obj(body).unwrap().vars.get_sym(vm.sym_opt("buckled").unwrap()).unwrap().as_ref().unwrap();
        let views = || rx.try_iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| m["t"] == "view" || m["t"] == "view_delta").collect::<Vec<_>>();

        vm.tick();
        let initial = views();
        assert_eq!(initial.last().unwrap()["eyeMount"], mount.0, "{initial:?}");

        vm.set_var(&Value::Ref(mount), "invisibility", Value::Num(100.0)).unwrap();
        vm.tick();
        let hidden = views();
        assert!(hidden.last().unwrap().get("eyeMount").is_none());

        vm.set_var(&Value::Ref(mount), "invisibility", Value::Num(0.0)).unwrap();
        vm.tick();
        assert_eq!(views().last().unwrap()["eyeMount"], mount.0);

        vm.set_var(&Value::Ref(body), "buckled", Value::Null).unwrap();
        vm.tick();
        let detached = views();
        assert!(detached.last().unwrap().get("eyeMount").is_none());

        vm.set_var(&Value::Ref(body), "buckled", Value::Ref(mount)).unwrap();
        vm.tick();
        assert_eq!(views().last().unwrap()["eyeMount"], mount.0);

        vm.set_var(&Value::Ref(mount), "buckled_mobs", Value::list(vec![])).unwrap();
        vm.tick();
        assert!(views().last().unwrap().get("eyeMount").is_none());
    }

    #[test]
    fn deltas_preserve_order_changes_and_deleted_rows() {
        let old = json!({"atoms": [[1, "a"], [2, "old"], [3, "c"]], "screen": [[8, "hud"]]});
        let new = json!({"cx": 2, "cy": 3, "rx": 7, "ry": 7, "tl": 0.5, "pipeline": true,
            "atoms": [[4, "new"], [2, "changed"], [1, "a"], [2, "changed"]], "screen": []});
        let delta = view_delta(&old, &new);
        assert_eq!(delta["atom_order"], json!([4, 2, 1, 2]));
        assert_eq!(delta["atoms"], json!([[4, "new"], [2, "changed"], [2, "changed"]]));
        assert_eq!(delta["screen_order"], json!([]));
        assert_eq!(delta["screen"], json!([]));

        let rows = |field: &serde_json::Value| -> Vec<Handle> {
            field.as_array().unwrap().iter().map(|v| rows::test_row(ObjId(v[0].as_u64().unwrap() as u32), v.to_string())).collect()
        };
        let mut atoms = Rows::default();
        let mut changes = Vec::new();
        atoms.update(&mut rows(&old["atoms"]), &mut Vec::new(), &mut changes, None, None);
        atoms.update(&mut rows(&new["atoms"]), &mut Vec::new(), &mut changes, None, None);
        let header = Header { cx: 2, cy: 3, rx: 7, ry: 7, tl: 0.5_f32.to_bits(), pipeline: true };
        let wire = rows::message(header, &atoms.order, &[], Some((&changes, &[])));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&wire).unwrap(), delta);
    }

    #[test]
    fn sparse_replacements_relocate_images_and_survive_later_reordering() {
        let row = |id, x| rows::test_row(ObjId(id), format!("[{id},{x},2,1,\"\",{{}}]"));
        let mut atoms = Rows::default();
        let (mut buf, mut patches, mut changed) = (Vec::new(), Vec::new(), Vec::new());
        atoms.update(&mut vec![row(1, 1), row(2, 2)], &mut patches, &mut changed, None, None);
        let mut incoming = rows::Incoming::new(&atoms.order, &mut buf, &mut patches);
        incoming.extend(&[row(1, 7), atoms.order[1].clone()]);
        let mut targets = HashMap::default();
        targets.insert(ObjId(1), None);
        incoming.image_positions(&atoms, &mut targets);
        assert_eq!(targets[&ObjId(1)], Some((7, 2, 1)));
        assert!(!incoming.finish(false));
        assert!(buf.is_empty());
        assert!(atoms.update(&mut buf, &mut patches, &mut changed, None, None));
        assert_eq!(changed.len(), 1);

        let mut incoming = rows::Incoming::new(&atoms.order, &mut buf, &mut patches);
        incoming.extend(&[row(1, 8), row(3, 6), atoms.order[1].clone()]);
        assert!(!incoming.finish(false));
        assert!(patches.is_empty());
        assert!(atoms.update(&mut buf, &mut patches, &mut changed, None, None));
        assert_eq!(atoms.order[0].json, row(1, 8).json);
        assert_eq!(atoms.index[&ObjId(2)], 2);
    }

    #[test]
    fn shared_view_rows_keep_locale_and_private_hud_separate() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("shared.dme");
        std::fs::write(&dme, r#"
/world
    maxx = 3
    maxy = 3
    maxz = 1
/turf
    name = "floor"
    mouse_opacity = 2
/obj/private_hud
    name = "indicator"
    mouse_opacity = 2
    screen_loc = "1,1"
/mob/Login()
    ..()
    loc = locate(2, 2, 1)
"#).unwrap();
        let catalogs = dir.path().join("i18n");
        std::fs::create_dir(&catalogs).unwrap();
        std::fs::write(catalogs.join("zh-Hans.json"), r#"{"names":{"/turf":"地板"}}"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), crate::i18n::load_dir(&catalogs));
        vm.boot(&[]).unwrap();
        let join = |vm: &mut Vm, key: &str, locale: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let login = crate::net::Login {
                key: key.into(), locale: locale.into(), address: "127.0.0.1".into(),
                token: String::new(), cid: String::new(), view_delta: false,
            };
            (vm.connect(&login, crate::net::WsOut::from_channel(tx)), rx)
        };
        let (owner, owner_rx) = join(&mut vm, "Owner", "en");
        let (_, english_rx) = join(&mut vm, "Peer", "en");
        let (_, chinese_rx) = join(&mut vm, "Chinese", "zh-Hans");
        let hud = vm.instantiate(vm.find_type("/obj/private_hud").unwrap()).unwrap();
        vm.set_var(&Value::Ref(owner), "screen", Value::list(vec![Value::Ref(hud)])).unwrap();
        let view = |rx: &std::sync::mpsc::Receiver<String>| {
            rx.try_iter().filter_map(|msg| serde_json::from_str::<serde_json::Value>(&msg).ok())
                .find(|msg| msg["t"] == "view").unwrap()
        };
        let tile = *vm.grid.get(&(2, 2, 1)).unwrap();
        let name = |msg: &serde_json::Value| {
            msg["atoms"].as_array().unwrap().iter().find(|row| row[0] == tile.0).unwrap()[4].clone()
        };

        vm.send_views();
        let owner_view = view(&owner_rx);
        let english = view(&english_rx);
        let chinese = view(&chinese_rx);
        assert_eq!(owner_view["atoms"], english["atoms"]);
        assert_eq!(owner_view["mobId"], vm.client_mob(owner).unwrap().0);
        assert_ne!(english["mobId"], owner_view["mobId"]);
        assert_eq!(english["mobId"], english["eyeId"]);
        assert_eq!(name(&english), "floor");
        assert_eq!(name(&chinese), "地板");
        assert_eq!(owner_view["screen"][0][0], hud.0);
        assert_eq!(english["screen"], json!([]));
        assert_eq!(chinese["screen"], json!([]));

        vm.set_var(&Value::Ref(tile), "name", Value::str("painted floor")).unwrap();
        vm.send_views();
        for rx in [&owner_rx, &english_rx, &chinese_rx] {
            assert_eq!(name(&view(rx)), "painted floor");
        }
        vm.set_var(&Value::Ref(owner), "eye", Value::Ref(tile)).unwrap();
        vm.send_views();
        let remote = view(&owner_rx);
        assert_eq!(remote["mobId"], owner_view["mobId"]);
        assert_eq!(remote["eyeId"], tile.0);
    }

    #[test]
    fn shared_opacity_inputs_keep_each_observers_wire_identical() {
        let render = |cached: bool| {
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("opaque.dme");
            std::fs::write(&dme, r#"
/world
    maxx = 12
    maxy = 12
    maxz = 1
/turf
    name = "floor"
/obj/occluder
    opacity = 1
/obj/private_hud
    screen_loc = "1,1"
/mob/Login()
    ..()
    loc = locate(4, 5, 1)
"#).unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.boot(&[]).unwrap();
            let join = |vm: &mut Vm, key: &str, locale: &str, delta: bool| {
                let (tx, rx) = std::sync::mpsc::channel();
                let login = crate::net::Login {
                    key: key.into(), locale: locale.into(), address: "127.0.0.1".into(),
                    token: String::new(), cid: String::new(), view_delta: delta,
                };
                (vm.connect(&login, crate::net::WsOut::from_channel(tx)), rx)
            };
            let (owner, owner_rx) = join(&mut vm, "Owner", "en", false);
            let (peer, peer_rx) = join(&mut vm, "Peer", "zh-Hans", true);
            let (ghost, ghost_rx) = join(&mut vm, "Ghost", "en", true);
            let (blind, blind_rx) = join(&mut vm, "Blind", "en", false);
            let peer_mob = vm.client_mob(peer).unwrap();
            let ghost_mob = vm.client_mob(ghost).unwrap();
            let blind_mob = vm.client_mob(blind).unwrap();
            let hud = vm.instantiate(vm.find_type("/obj/private_hud").unwrap()).unwrap();
            let door = vm.instantiate(vm.find_type("/obj/occluder").unwrap()).unwrap();
            let door_turf = *vm.grid.get(&(5, 5, 1)).unwrap();
            let other_eye = *vm.grid.get(&(6, 5, 1)).unwrap();
            for (id, var, value) in [
                (door, "loc", Value::Ref(door_turf)),
                (peer_mob, "loc", Value::Ref(other_eye)),
                (ghost_mob, "sight", Value::Num(SEE_THRU as f32)),
                (blind_mob, "sight", Value::Num(BLIND as f32)),
                (owner, "screen", Value::list(vec![Value::Ref(hud)])),
            ] {
                vm.set_var(&Value::Ref(id), var, value).unwrap();
            }
            let receivers = [&owner_rx, &peer_rx, &ghost_rx, &blind_rx];
            let mut result = Vec::new();
            let mut sampled = false;
            let mut after_mutation = Vec::new();
            for open in [false, true, false] {
                LOS_CACHE.with(|c| {
                    let mut c = c.borrow_mut();
                    c.visual_results.clear();
                    c.disable_opacity_reuse = !cached;
                    c.opacity_pass = cached;
                    c.sampled_revision = None;
                });
                // Warm one observer, then mutate opacity before the next
                // overlapping observer queries the same coordinate.
                vm.visual_line_of_sight(4, 5, 1, 3, 3);
                vm.set_var(&Value::Ref(door), "opacity", Value::Num(if open { 0.0 } else { 1.0 })).unwrap();
                let (next_mask, _) = vm.visual_line_of_sight(6, 5, 1, 3, 3);
                after_mutation.push(next_mask.to_vec());
                if cached {
                    LOS_CACHE.with(|c| assert_eq!(c.borrow().sampled_revision, Some(vm.opacity_rev)));
                }
                vm.set_var(&Value::Ref(peer), "eye", if open { Value::Ref(other_eye) } else { Value::Ref(peer_mob) }).unwrap();
                vm.send_views();
                let views = receivers.map(|rx| {
                    rx.try_iter().filter_map(|wire| serde_json::from_str::<serde_json::Value>(&wire).ok())
                        .filter(|obj| matches!(obj["t"].as_str(), Some("view" | "view_delta"))).collect::<Vec<_>>()
                });
                result.push(views);
                sampled |= LOS_CACHE.with(|c| !c.borrow().opaque_cells.is_empty());
            }
            LOS_CACHE.with(|c| {
                let mut c = c.borrow_mut();
                c.disable_opacity_reuse = false;
                c.opacity_pass = false;
                c.opaque_cells.clear();
            });
            (result, after_mutation, sampled)
        };
        let (baseline, baseline_masks, _) = render(false);
        let (cached, cached_masks, sampled) = render(true);
        assert!(sampled);
        assert_ne!(baseline_masks[0], baseline_masks[1], "door mutation must change the neighboring eye");
        assert_eq!(baseline_masks, cached_masks);
        assert_eq!(baseline, cached);
        assert!(cached[0].iter().all(|wires| !wires.is_empty()));
    }

    #[test]
    fn line_of_sight_cache_reuses_static_result_and_invalidates_on_opacity_change() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("los.dme");
        std::fs::write(&dme, r#"
/turf/floor
/turf/wall
    opacity = 1
"#).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();
        let floor = vm.find_type("/turf/floor").unwrap();
        let mut mid = ObjId(0);
        for x in 1..=5 {
            for y in 1..=5 {
                let t = vm.instantiate(floor).unwrap();
                vm.obj_mut(t).unwrap().xyz = (x, y, 1);
                vm.grid.insert((x, y, 1), t);
                if x == 4 && y == 3 {
                    mid = t;
                }
            }
        }
        let first = vm.line_of_sight(3, 3, 1, QueryBox::around(2, 2));
        let second = vm.line_of_sight(3, 3, 1, QueryBox::around(2, 2));
        assert!(Rc::ptr_eq(&first, &second), "unchanged LOS should hit cache");
        // With clear (4,3), (5,3) is visible (row dy=2 => y=3, dx=4 => x=5 => index 2*5+4 = 14).
        assert!(first[14]);

        vm.set_var(&Value::Ref(mid), "opacity", Value::Num(1.0)).unwrap();
        let third = vm.line_of_sight(3, 3, 1, QueryBox::around(2, 2));
        assert!(!Rc::ptr_eq(&first, &third), "opacity mutation must invalidate LOS cache");
        assert!(!third[14], "(5,3) must now be shadowed behind (4,3)");
    }

    #[test]
    fn turf_grid_soa_syncs_turf_and_movable_opacity_density_and_chunk_revs() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("soa_vm.dme");
        std::fs::write(
            &dme,
            r#"
/world
    maxx = 20
    maxy = 20
    maxz = 1
    turf = /turf/floor
/turf/floor
    opacity = 0
    density = 0
/turf/wall
    opacity = 1
    density = 1
/obj/door
    opacity = 1
    density = 1
    bound_height = 64
/world/New()
    ..()
    new /turf/wall(locate(3, 4, 1))
"#,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let door = vm.instantiate(vm.find_type("/obj/door").unwrap()).unwrap();
        let door_turf = *vm.grid.get(&(18, 4, 1)).unwrap();
        vm.relocate(door, Some(door_turf));

        vm.sync_turf_grid_opacity_rect(1, 1, 20, 1, 20);
        vm.sync_turf_grid_density_rect(1, 1, 20, 1, 20, 1);

        // Static wall at (3, 4) -> bit 0 (turf), clear movable bit 1.
        assert_eq!(vm.grid.opacity_at((3, 4, 1)), super::super::grid::OPACITY_TURF_BIT);
        assert_eq!(vm.grid.density_at((3, 4, 1)), super::super::grid::DENSITY_TURF_BIT);
        // Floor with closed door at (18, 4) -> bit 1 (movable), clear turf bit 0.
        assert_eq!(vm.grid.opacity_at((18, 4, 1)), super::super::grid::OPACITY_MOVABLE_BIT);
        assert_eq!(vm.grid.density_at((18, 4, 1)), super::super::grid::DENSITY_MOVABLE_BIT);
        // The second tile participates in collisions but must not block the
        // view of the door itself when approached from the north.
        let extra = *vm.grid.get(&(18, 5, 1)).unwrap();
        let mut occlusion = super::OpacityGrid::default();
        assert!(vm.opaque_turf(door_turf));
        assert!(!vm.opaque_turf(extra));
        assert_ne!(occlusion.turf_opacity_bits(&vm, door_turf), 0);
        assert_eq!(occlusion.turf_opacity_bits(&vm, extra), 0);
        assert_eq!(vm.grid.opacity_at((18, 5, 1)), 0);
        assert_eq!(vm.grid.density_at((18, 5, 1)), super::super::grid::DENSITY_MOVABLE_BIT);
        // Open floor at (5, 4) -> 0.
        assert_eq!(vm.grid.opacity_at((5, 4, 1)), 0);
        assert!(vm.grid.any_opaque_in_row(1, 4, 1..21));
        assert!(!vm.grid.any_opaque_in_row(1, 4, 4..18));
        assert!(vm.grid.any_dense_in_row(1, 4, 17..21));

        let rev_c0 = vm.grid.chunk_rev(1, 0, 0);
        let rev_c1 = vm.grid.chunk_rev(1, 1, 0);
        // Open the door in chunk (1, 0): only chunk (1, 0) changes!
        vm.set_var(&Value::Ref(door), "opacity", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(door), "density", Value::Num(0.0)).unwrap();
        vm.sync_turf_grid_opacity_rect(1, 1, 20, 1, 20);
        vm.sync_turf_grid_density_rect(1, 1, 20, 1, 20, 2);

        assert_eq!(vm.grid.opacity_at((18, 4, 1)), 0);
        assert_eq!(vm.grid.density_at((18, 4, 1)), 0);
        assert_eq!(vm.grid.chunk_rev(1, 0, 0), rev_c0, "unchanged chunk (0,0) rev must stay stable");
        assert!(vm.grid.chunk_rev(1, 1, 0) > rev_c1, "door chunk (1,0) rev must bump");
    }

    #[test]
    fn missile_and_load_resource_emit_browser_and_native_wire_messages() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("shot.dmi"),
            include_bytes!("../../../tests/native/equipment.dmi"),
        )
        .unwrap();
        let dme = dir.path().join("missile_preload.dme");
        std::fs::write(
            &dme,
            r##"
/world
    maxx = 10
    maxy = 10
    maxz = 1
/obj/fireball
    icon = 'shot.dmi'
    icon_state = "flame"
    color = "#ff5500"
    alpha = 200
/mob/Login()
    ..()
    loc = locate(3, 3, 1)
"##,
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        let resources = crate::byond_resources::Resources::load(
            dir.path(),
            vec!["shot.dmi".into()],
            &dir.path().join("missile_preload.rsc"),
            false,
        )
        .unwrap();
        vm.ext.native_resources = Some(std::sync::Arc::new(resources));
        vm.boot(&[]).unwrap();

        let (ws_tx, ws_rx) = std::sync::mpsc::channel();
        let ws_login = crate::net::Login {
            key: "Viewer".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let ws_client = vm.connect(&ws_login, crate::net::WsOut::from_channel(ws_tx));

        let (far_tx, far_rx) = std::sync::mpsc::channel();
        let far_login = crate::net::Login {
            key: "FarAway".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let far_client = vm.connect(&far_login, crate::net::WsOut::from_channel(far_tx));
        let far_mob = vm.client_mob(far_client).unwrap();
        vm.relocate(far_mob, vm.grid.get(&(10, 10, 1)).copied());
        vm.set_var(&Value::Ref(far_client), "view", Value::Num(1.0)).unwrap();

        let (nat_tx, nat_rx) = std::sync::mpsc::channel();
        let nat_login = crate::net::Login {
            key: "DreamSeeker".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let nat_client = vm.connect(&nat_login, crate::net::WsOut::from_native_channel(nat_tx));

        ws_rx.try_iter().for_each(drop);
        far_rx.try_iter().for_each(drop);
        nat_rx.try_iter().for_each(drop);

        let start = *vm.grid.get(&(2, 2, 1)).unwrap();
        let end = *vm.grid.get(&(5, 4, 1)).unwrap();
        let ty = vm.find_type("/obj/fireball").unwrap();
        let mut frame = Frame::new(Value::Null, Value::Null);
        let res = vm
            .call_global_pub(
                &mut frame,
                "missile",
                vec![(None, Value::Path(ty)), (None, Value::Ref(start)), (None, Value::Ref(end))],
            )
            .unwrap();
        assert!(matches!(res, Value::Null));

        let missiles: Vec<serde_json::Value> = ws_rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| m["t"] == "missile")
            .collect();
        assert_eq!(missiles.len(), 1);
        assert_eq!(missiles[0]["icon"], "shot.dmi");
        assert_eq!(missiles[0]["icon_state"], "flame");
        assert_eq!(missiles[0]["color"], "#ff5500");
        assert_eq!(missiles[0]["alpha"], 200.0);
        assert_eq!(missiles[0]["dir"], 5); // NORTHEAST: dx=+3, dy=+2
        assert_eq!(
            (missiles[0]["sx"].as_i64(), missiles[0]["sy"].as_i64(), missiles[0]["sz"].as_i64()),
            (Some(2), Some(2), Some(1))
        );
        assert_eq!(
            (missiles[0]["ex"].as_i64(), missiles[0]["ey"].as_i64(), missiles[0]["ez"].as_i64()),
            (Some(5), Some(4), Some(1))
        );
        assert!(far_rx.try_iter().all(|s| !s.contains("\"t\":\"missile\"")));
        // Type-path missile has no interned native app_id yet: cleanly no-ops on DreamSeeker.
        assert!(nat_rx.try_iter().all(|p| !matches!(p, crate::net::WsPayload::Native(crate::byond_media::MISSILE, _))));

        // load_resource emits {t: "preload", ...} to browser and kind=255 to native DreamSeeker.
        let marker = vm
            .call_global_pub(
                &mut frame,
                "load_resource",
                vec![(None, Value::cached_resource("shot.dmi")), (None, Value::Num(600.0))],
            )
            .unwrap();
        vm.output(&Value::Ref(ws_client), &marker);
        vm.output(&Value::Ref(nat_client), &marker);

        let preloads: Vec<serde_json::Value> = ws_rx
            .try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| m["t"] == "preload")
            .collect();
        assert_eq!(preloads, [json!({"t": "preload", "file": "shot.dmi", "keep_time": 600})]);

        let native_loads: Vec<Vec<crate::byond_media::LoadResourceEntry>> = nat_rx
            .try_iter()
            .filter_map(|p| match p {
                crate::net::WsPayload::Native(crate::byond_media::LOAD_RESOURCE, body) => {
                    crate::byond_media::decode_load_resource(&body)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            native_loads,
            vec![vec![crate::byond_media::LoadResourceEntry { slot: 0, keep_time: 600 }]]
        );
    }

    #[test]
    fn blind_with_see_turfs_renders_turfs_and_client_images_for_remote_shuttle_eye() {
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("shuttle_docker_sight.dme");
        std::fs::write(
            &dme,
            concat!(
                "/world\n",
                "    maxx = 9\n",
                "    maxy = 9\n",
                "    maxz = 1\n",
                "    view = 2\n",
                "/turf\n",
                "    icon = 'floor.dmi'\n",
                "    icon_state = \"floor\"\n",
                "/turf/wall\n",
                "    opacity = 1\n",
                "    icon_state = \"wall\"\n",
                "/obj/console\n",
                "    icon = 'floor.dmi'\n",
                "    icon_state = \"box\"\n",
                "/mob\n",
                "    icon = 'floor.dmi'\n",
                "    icon_state = \"self\"\n",
                "/mob/npc\n",
                "    icon = 'floor.dmi'\n",
                "    icon_state = \"npc\"\n",
                "/mob/remote_eye\n",
                "    invisibility = 101\n",
                "/world/New()\n",
                "    new /turf/wall(locate(5, 5, 1))\n",
                "    new /obj/console(locate(6, 5, 1))\n",
                "    new /mob/npc(locate(6, 5, 1))\n",
            ),
        )
        .unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
        vm.boot(&[]).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "Pilot".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: false,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        let start_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
        let remote_turf = *vm.grid.get(&(6, 5, 1)).unwrap();
        vm.set_var(&Value::Ref(mob), "loc", Value::Ref(start_turf)).unwrap();

        let remote_eye = vm.instantiate(vm.find_type("/mob/remote_eye").unwrap()).unwrap();
        vm.set_var(&Value::Ref(remote_eye), "loc", Value::Ref(remote_turf)).unwrap();
        vm.set_var(&Value::Ref(client), "perspective", Value::Num(1.0)).unwrap(); // EYE_PERSPECTIVE
        vm.set_var(&Value::Ref(client), "eye", Value::Ref(remote_eye)).unwrap();

        // Attach a client.image to a remote turf (like shuttle_docker placement_images).
        let marker_img = vm.instantiate(vm.find_type("/image").unwrap()).unwrap();
        vm.set_var(&Value::Ref(marker_img), "icon", Value::cached_resource("floor.dmi")).unwrap();
        vm.set_var(&Value::Ref(marker_img), "icon_state", Value::str("marker")).unwrap();
        vm.set_var(&Value::Ref(marker_img), "loc", Value::Ref(remote_turf)).unwrap();
        vm.set_var(&Value::Ref(client), "images", Value::list(vec![Value::Ref(marker_img)])).unwrap();

        let drain_last_view = |rx: &std::sync::mpsc::Receiver<String>| -> serde_json::Value {
            rx.try_iter()
                .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .filter(|v| v["t"] == "view")
                .last()
                .expect("expected view packet")
        };

        // 1. Pure BLIND hides all world atoms (including turfs & client.images).
        vm.set_var(&Value::Ref(mob), "sight", Value::Num(BLIND as f32)).unwrap();
        vm.send_views();
        let blind_view = drain_last_view(&rx);
        assert_eq!(blind_view["atoms"].as_array().unwrap().len(), 0);

        // 2. BLIND | SEE_TURFS (shuttle_docker mode) renders ALL 5x5 turfs around the remote eye
        //    plus client.images anchored on those turfs, while hiding objs & mobs.
        vm.set_var(&Value::Ref(mob), "sight", Value::Num((BLIND | SEE_TURFS) as f32)).unwrap();
        vm.send_views();
        let docker_view = drain_last_view(&rx);
        let atoms = docker_view["atoms"].as_array().unwrap();
        let turf_count = atoms.iter().filter(|row| row[3].as_i64() == Some(0) && row[0].as_u64() != Some(marker_img.0 as u64)).count();
        let has_marker = atoms.iter().any(|row| row[0].as_u64() == Some(marker_img.0 as u64));
        let obj_or_mob_count = atoms.iter().filter(|row| row[3].as_i64().is_some_and(|r| r > 0) && row[0].as_u64() != Some(marker_img.0 as u64)).count();
        assert_eq!(turf_count, 25, "expected full 5x5 turf grid under BLIND|SEE_TURFS");
        assert!(has_marker, "expected shuttle placement client.image anchored on remote turf");
        assert_eq!(obj_or_mob_count, 0, "mobs and objs must remain hidden under BLIND|SEE_TURFS");
        assert!(docker_view.get("sightShade").is_none(), "BLIND|SEE_TURFS should not emit LOS fog");

        // 3. BLIND | SEE_OBJS reveals objs only (no turfs, no mobs).
        vm.set_var(&Value::Ref(mob), "sight", Value::Num((BLIND | SEE_OBJS) as f32)).unwrap();
        vm.send_views();
        let obj_view = drain_last_view(&rx);
        let obj_atoms = obj_view["atoms"].as_array().unwrap();
        assert_eq!(obj_atoms.len(), 1);
        assert_eq!(obj_atoms[0][3].as_i64(), Some(1));

        // 4. BLIND | SEE_MOBS reveals mobs only (no turfs, no objs).
        vm.set_var(&Value::Ref(mob), "sight", Value::Num((BLIND | SEE_MOBS) as f32)).unwrap();
        vm.send_views();
        let mob_view = drain_last_view(&rx);
        let mob_atoms = mob_view["atoms"].as_array().unwrap();
        assert_eq!(mob_atoms.len(), 1);
        assert_eq!(mob_atoms[0][3].as_i64(), Some(2));

        // 5. BLIND | SEE_SELF on own mob reveals only self (not turfs, objs, or other mobs).
        vm.set_var(&Value::Ref(client), "eye", Value::Ref(mob)).unwrap();
        vm.set_var(&Value::Ref(client), "perspective", Value::Num(0.0)).unwrap();
        vm.set_var(&Value::Ref(mob), "sight", Value::Num((BLIND | SEE_SELF) as f32)).unwrap();
        vm.send_views();
        let self_view = drain_last_view(&rx);
        let self_atoms = self_view["atoms"].as_array().unwrap();
        assert_eq!(self_atoms.len(), 1);
        assert_eq!(self_atoms[0][0].as_u64(), Some(mob.0 as u64));
    }

    #[test]
    fn mob_inside_container_eye_keeps_ray_fow_while_remote_camera_eye_stays_unaffected() {
        use std::net::{TcpListener, TcpStream};
        use std::sync::{atomic::AtomicU64, mpsc::channel, Arc};
        use std::time::Duration;
        use tungstenite::Message;

        for threads in [1usize, 2usize] {
            parallel::set_test_view_threads(Some(threads));
            let dir = tempfile::tempdir().unwrap();
            let dme = dir.path().join("recharger_fow.dme");
            std::fs::write(
                &dme,
                r#"
/world
    maxx = 9
    maxy = 9
    maxz = 1
    view = 2
/turf
    icon = 'floor.dmi'
    opacity = 0
/turf/wall
    icon = 'wall.dmi'
    opacity = 1
/obj/recharger
    icon = 'recharger.dmi'
/obj/inner_pod
    icon = 'pod.dmi'
/mob/remote_eye
    invisibility = 101
/mob
    icon = 'floor.dmi'
    Login()
        ..()
        loc = locate(3, 3, 1)
"#,
            )
            .unwrap();
            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, dir.path().into(), Default::default());
            vm.boot(&[]).unwrap();

            let wall_turf = *vm.grid.get(&(4, 3, 1)).unwrap();
            vm.set_var(&Value::Ref(wall_turf), "opacity", Value::Num(1.0)).unwrap();

            let center_turf = *vm.grid.get(&(3, 3, 1)).unwrap();
            let recharger = vm.instantiate(vm.find_type("/obj/recharger").unwrap()).unwrap();
            vm.relocate(recharger, Some(center_turf));
            let inner_pod = vm.instantiate(vm.find_type("/obj/inner_pod").unwrap()).unwrap();
            vm.relocate(inner_pod, Some(recharger));
            let remote_turf = *vm.grid.get(&(6, 6, 1)).unwrap();
            let remote_eye = vm.instantiate(vm.find_type("/mob/remote_eye").unwrap()).unwrap();
            vm.relocate(remote_eye, Some(remote_turf));

            let (events, recv) = channel();
            let addr = (0..5)
                .find_map(|_| {
                    let addr = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
                    crate::net::spawn_ws(addr, events.clone(), Arc::new(AtomicU64::new(1)))
                        .ok()
                        .map(|_| addr)
                })
                .expect("loopback listener");
            let timeout = Duration::from_secs(4);
            let open = |key: &str| {
                let stream = TcpStream::connect_timeout(&addr, timeout).unwrap();
                stream.set_read_timeout(Some(timeout)).unwrap();
                tungstenite::client(
                    format!("ws://{addr}/?key={key}&view=delta&sight=shade"),
                    stream,
                )
                .unwrap()
                .0
            };
            // Connect 3 clients so threads=2 exercises parallel prepare_los + prepare_client_view.
            let mut ws_borg = open("Borg");
            let mut ws_remote = open("RemoteCam");
            let mut ws_idle = open("Idle");
            let mut borg_client = None;
            let mut remote_client = None;
            for _ in 0..3 {
                let crate::net::NetEvent::Connect { login, out, .. } = recv.recv_timeout(timeout).unwrap() else {
                    panic!("expected connect");
                };
                let c = vm.connect(&login, out);
                match login.key.as_str() {
                    "Borg" => borg_client = Some(c),
                    "RemoteCam" => remote_client = Some(c),
                    _ => {}
                }
            }
            let borg_client = borg_client.expect("Borg client");
            let remote_client = remote_client.expect("RemoteCam client");
            let read_view = |ws: &mut tungstenite::WebSocket<TcpStream>| loop {
                if let Message::Text(t) = ws.read().unwrap() {
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                    if v["t"] == "view" || v["t"] == "view_delta" {
                        break v;
                    }
                }
            };

            let borg_mob = vm.client_mob(borg_client).unwrap();

            // 1. Baseline: borg standing directly on (3, 3, 1) with eye == mob.
            vm.send_views();
            let base_borg = read_view(&mut ws_borg);
            let _ = read_view(&mut ws_remote);
            let _ = read_view(&mut ws_idle);
            let expected_shade = base_borg["sightShade"].as_str().expect("baseline sightShade").to_owned();
            let expected_opaque = base_borg["sightOpaque"].as_str().expect("baseline sightOpaque").to_owned();
            assert_ne!(expected_shade, "0000000", "wall at (4, 3) must cast shadow onto (5, 3)");
            assert_ne!(expected_opaque, "0000000", "wall at (4, 3) must appear in sightOpaque");

            // 2. Borg enters /obj/recharger (client.eye = recharger, client.perspective = EYE_PERSPECTIVE = 1);
            //    remote client watches detached remote_eye (not containing mob) with EYE_PERSPECTIVE = 1.
            vm.relocate(borg_mob, Some(recharger));
            vm.set_var(&Value::Ref(borg_client), "eye", Value::Ref(recharger)).unwrap();
            vm.set_var(&Value::Ref(borg_client), "perspective", Value::Num(1.0)).unwrap();

            vm.set_var(&Value::Ref(remote_client), "eye", Value::Ref(remote_eye)).unwrap();
            vm.set_var(&Value::Ref(remote_client), "perspective", Value::Num(1.0)).unwrap();

            vm.send_views();
            let in_recharger = read_view(&mut ws_borg);
            let remote_view = read_view(&mut ws_remote);
            let _ = read_view(&mut ws_idle);
            assert_eq!(
                in_recharger["sightShade"].as_str(),
                Some(expected_shade.as_str()),
                "mob inside /obj/recharger must keep sightShade (threads={threads})"
            );
            assert_eq!(
                in_recharger["sightOpaque"].as_str(),
                Some(expected_opaque.as_str()),
                "mob inside /obj/recharger must keep sightOpaque (threads={threads})"
            );
            assert!(
                remote_view["sightShade"].is_null() && remote_view["sightOpaque"].is_null(),
                "detached remote camera eye must NOT enable ray FoW (threads={threads})"
            );

            // 3. Nested containment (mob -> inner_pod -> recharger) with eye = recharger also keeps ray FoW
            //    even when the container moves to an adjacent tile.
            vm.relocate(borg_mob, Some(inner_pod));
            assert!(vm.eye_uses_ray_fow(borg_mob, recharger, 1));
            assert!(!vm.eye_uses_ray_fow(borg_mob, recharger, 0));
            assert!(!vm.eye_uses_ray_fow(borg_mob, remote_eye, 1));
            let north_turf = *vm.grid.get(&(3, 4, 1)).unwrap();
            vm.relocate(recharger, Some(north_turf));
            vm.send_views();
            let moved_nested = read_view(&mut ws_borg);
            assert!(
                moved_nested["sightShade"].as_str().is_some_and(|s| s.len() == 7),
                "nested container eye must continue emitting sightShade after move (threads={threads})"
            );
            assert!(
                moved_nested["sightOpaque"].as_str().is_some_and(|s| s.len() == 7 && s != "0000000"),
                "nested container eye must continue emitting sightOpaque after move (threads={threads})"
            );

            let _ = ws_borg.close(None);
            let _ = ws_remote.close(None);
            let _ = ws_idle.close(None);
        }
        parallel::set_test_view_threads(None);
    }
}

#[cfg(test)]
mod wire_tests;

pub(crate) fn reset_round() {
    crate::interp::reset_huds();
    LOS_CACHE.with_borrow_mut(|x| *x = Default::default());
}

/// Persistent per-capture row cache for visual replay recording.
/// Reuses `rows::Builder` (JSON scratch buffer, surface-type cache, and same-type
/// appearance examples) plus bounded per-chunk row handles so dirty chunks only
/// re-serialize atoms whose visual state actually changed.
pub(crate) struct ReplayRowCache {
    builder: rows::Builder,
    budget: Rc<Budget>,
    vm_id: usize,
    atoms: Vec<ObjId>,
    chunks: lru::LruCache<(i32, i32, i32), HashMap<ObjId, Handle>>,
}

impl Default for ReplayRowCache {
    fn default() -> Self {
        Self {
            builder: rows::Builder::default(),
            budget: Rc::new(Budget::default()),
            vm_id: 0,
            atoms: Vec::new(),
            chunks: lru::LruCache::new(std::num::NonZeroUsize::new(256).unwrap()),
        }
    }
}

impl ReplayRowCache {
    pub(crate) fn evict(&mut self, chunk: (i32, i32, i32)) {
        self.chunks.pop(&chunk);
    }

    pub(crate) fn finish_sample(&mut self) {
        self.builder.clear_world_examples();
        self.builder.inputs.clear();
        if self.builder.buf.capacity() > 1024 * 1024 {
            self.builder.buf = String::new();
        }
    }

    pub(crate) fn replay_rows(
        &mut self,
        vm: &mut Vm,
        z: i32,
        cx: i32,
        cy: i32,
        skip_bare_space: bool,
    ) -> Vec<String> {
        let vm_id = vm as *const Vm as usize;
        if self.vm_id != vm_id {
            self.builder = rows::Builder::default();
            self.budget = Rc::new(Budget::default());
            self.chunks.clear();
            self.vm_id = vm_id;
        }
        let prev_chunk = self.chunks.pop(&(z, cx, cy)).unwrap_or_default();
        let mut next_chunk: HashMap<ObjId, Handle> =
            HashMap::with_capacity_and_hasher(prev_chunk.len(), Default::default());
        let mut rows = Vec::new();
        for y in 1 + cy * 16..=vm.maxy.min(16 + cy * 16) {
            for x in 1 + cx * 16..=vm.maxx.min(16 + cx * 16) {
                let Some(&t) = vm.grid.get(&(x, y, z)) else { continue };
                self.atoms.clear();
                let mut include_turf = true;
                if let Some(o) = vm.obj(t) {
                    if skip_bare_space && o.contents.is_empty() {
                        let tp = vm.type_path(o.ty);
                        let has_underlays = match o.vars.get_sym(sym::UNDERLAYS) {
                            None | Some(Value::Null | Value::LazyEmptyList) => false,
                            Some(Value::List(l)) => !l.borrow().items.is_empty(),
                            Some(_) => true,
                        };
                        // Omit bare empty space turfs (even when carrying static starlight/parallax
                        // overlays) on large multi-Z maps so full-round keyframes stay compact.
                        // Keep shuttle transit space turfs (`/turf/open/space/transit*`) visual.
                        if tp.starts_with("/turf/open/space")
                            && !tp.starts_with("/turf/open/space/transit")
                            && !has_underlays
                        {
                            include_turf = false;
                        }
                    }
                    if include_turf {
                        self.atoms.push(t);
                    }
                    self.atoms.extend(o.contents.iter());
                } else {
                    self.atoms.push(t);
                }
                // Spectator/replay visibility threshold: preserve normal atoms (0),
                // lighting overlays (INVISIBILITY_LIGHTING = 20), revenants (50), and
                // observer ghosts (INVISIBILITY_OBSERVER = 60), while omitting hidden
                // underfloor pipes/cables (INVISIBILITY_MAXIMUM = 100), admin-hidden
                // atoms (INVISIBILITY_ADMIN = 61), and abstract helpers (101).
                const REPLAY_MAX_INVISIBILITY: f32 = 60.0;
                for i in 0..self.atoms.len() {
                    let id = self.atoms[i];
                    let Some(o) = vm.obj(id) else { continue };
                    let rank = match o.kind {
                        Kind::Turf => 0,
                        Kind::Obj => 1,
                        Kind::Mob => 2,
                        _ => continue,
                    };
                    if rank != 0
                        && o.vars
                            .get_sym(sym::INVISIBILITY)
                            .and_then(Value::as_num)
                            .is_some_and(|inv| inv > REPLAY_MAX_INVISIBILITY)
                    {
                        continue;
                    }
                    let placement = Placement::World {
                        x,
                        y,
                        z,
                        rank,
                        glide: (rank != 0).then(|| wire_glide(o).to_bits()),
                    };
                    let prev = prev_chunk.get(&id);
                    if let Some(row) = self.builder.replay_row(vm, id, placement, vm.world, prev, &self.budget) {
                        if row.has_witness() {
                            next_chunk.insert(id, row.clone());
                        }
                        if !row.json.is_empty() {
                            rows.push(row.json.to_string());
                        }
                    }
                }
            }
        }
        if !next_chunk.is_empty() {
            self.chunks.put((z, cx, cy), next_chunk);
        }
        rows
    }
}

/// Capture world rows with the same appearance serializer as a full browser view.
/// No client screen, private images, or locale overrides participate.
/// When `skip_bare_space` is true (large multi-Z maps), bare `/turf/open/space*`
/// tiles with no contents or overlays are omitted to keep full-round replays compact.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn replay_rows(
    vm: &mut Vm,
    z: i32,
    cx: i32,
    cy: i32,
    skip_bare_space: bool,
) -> Vec<String> {
    let mut cache = ReplayRowCache::default();
    cache.replay_rows(vm, z, cx, cy, skip_bare_space)
}

#[test]
fn decimation_preserves_full_half_and_quarter_rates() {
    for (n, count) in [(0, 16), (1, 16), (2, 8), (3, 8), (4, 4), (6, 4)] {
        assert_eq!((0..16).filter(|&t| paced(n, t)).count(), count);
    }
}

#[test]
fn perimeter_wallmount_shifted_onto_edge_tile_stays_visible() {
    let src = r#"
/world
	maxx = 25
	maxy = 25
	maxz = 1
	view = 3
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/menu_sign
	icon = 't.dmi'
	icon_state = "menu"
	pixel_y = -32
/obj/north_sign
	icon = 't.dmi'
	icon_state = "north"
	pixel_y = 32
/obj/plain_crate
	icon = 't.dmi'
	icon_state = "crate"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/mob/outside_mob
	icon = 't.dmi'
	icon_state = "outside_mob"
	pixel_y = -32
/world/New()
	..()
	new /obj/menu_sign(locate(10, 14, 1))
	new /obj/north_sign(locate(10, 14, 1))
	new /obj/plain_crate(locate(10, 14, 1))
	new /mob/outside_mob(locate(10, 14, 1))
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("edge_wallmount.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let login = crate::net::Login {
        key: "EdgeTester".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: false,
    };
    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
    let mob = vm.client_mob(client).expect("mob");
    let center_turf = *vm.grid.get(&(10, 10, 1)).unwrap();
    vm.relocate(mob, Some(center_turf));
    vm.send_views();

    // Collect last view packet sent to client (view=3 -> top=13, so (10,14) is top+1).
    let mut states: Vec<String> = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&msg) else { continue };
        if v.get("t").and_then(|t| t.as_str()) == Some("view") {
            states.clear();
            if let Some(atoms) = v.get("atoms").and_then(|a| a.as_array()) {
                for row in atoms {
                    if let Some(s) = row.get(5).and_then(|a| a.get("s")).and_then(|s| s.as_str()) {
                        states.push(s.to_owned());
                    }
                }
            }
        }
    }
    assert!(
        states.iter().any(|s| s == "menu"),
        "south-shifted wallmount at top+1 projecting onto top edge must remain visible, got {states:?}"
    );
    assert!(
        !states.iter().any(|s| s == "north"),
        "north-shifted object at top+1 projecting outside viewport must NOT be included"
    );
    assert!(
        !states.iter().any(|s| s == "crate"),
        "unshifted object at top+1 must NOT be included"
    );
    assert!(
        !states.iter().any(|s| s == "outside_mob"),
        "shifted mob at top+1 must NOT be leaked through perimeter wallmount pass, got {states:?}"
    );
    assert!(
        states.iter().any(|s| s == "mob"),
        "viewer mob on center tile should remain visible, got {states:?}"
    );
}

#[test]
fn visible_light_color_and_beam_cone_rules() {
    assert_eq!(parse_dm_light_color("#ff8040"), (255, 128, 64));
    assert_eq!(parse_dm_light_color("#ff8040aa"), (255, 128, 64));
    assert_eq!(parse_dm_light_color("#f84"), (255, 136, 68));
    assert_eq!(parse_dm_light_color("#f84a"), (255, 136, 68));
    assert_eq!(parse_dm_light_color("orange"), (255, 165, 0));
    assert_eq!(parse_dm_light_color("not-a-color"), (255, 255, 255));

    // Wall light tubes (light_angle=170, STATIC_LIGHT=1) must NOT emit volumetric searchlight cones.
    assert_eq!(resolve_light_cone_half_deg(1, 170.0), 180);
    assert_eq!(resolve_light_cone_half_deg(0, 360.0), 180);
    // Genuine TGStation directional flashlights (OVERLAY_LIGHT_DIRECTIONAL=3) get a focused beam.
    assert_eq!(resolve_light_cone_half_deg(3, 360.0), 38);
    assert_eq!(resolve_light_cone_half_deg(3, 60.0), 30);
    assert_eq!(resolve_light_cone_half_deg(4, 0.0), 38);
    // Explicit narrow spotlights also emit a focused beam.
    assert_eq!(resolve_light_cone_half_deg(1, 90.0), 45);
}

#[test]
fn replay_rows_skips_bare_space_with_starlight_overlay_and_keeps_transit() {
    let src = r#"
/world
	maxx = 8
	maxy = 8
	maxz = 1
	turf = /turf/open/space/basic
/turf/open/space/basic
	icon = 'space.dmi'
	icon_state = "4"
/turf/open/space/transit/north
	icon = 'space.dmi'
	icon_state = "transit"
/obj/crate
	icon = 'crate.dmi'
	icon_state = "crate"
/world/New()
	..()
	var/turf/t1 = locate(1, 1, 1)
	t1.overlays += image('space.dmi', "starlight")
	var/turf/t2 = locate(2, 1, 1)
	new /obj/crate(t2)
	new /turf/open/space/transit/north(locate(3, 1, 1))
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("space_skip.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let rows = replay_rows(&mut vm, 1, 0, 0, true);
    assert!(
        rows.iter().any(|r| r.contains("\"transit\"")),
        "shuttle transit space turf must be preserved in replay_rows, got {rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.contains("\"crate\"")),
        "space turf with contents must be preserved in replay_rows, got {rows:?}"
    );
    assert!(
        !rows.iter().any(|r| r.contains("\"starlight\"")),
        "bare /turf/open/space/basic with starlight overlay must be omitted on large maps, got {rows:?}"
    );
}

#[test]
fn area_relocate_and_non_visual_writes_only_dirty_moved_chunk_not_entire_area() {
    let src = r#"
/world
	maxx = 48
	maxy = 48
	maxz = 1
	turf = /turf/open/space/basic
	area = /area/space
/area/space
	var/non_visual_counter = 0
/area/transit
	name = "Transit"
/turf/open/space/basic
	icon = 'space.dmi'
	icon_state = "space"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("area_dirty.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let space_area = vm
        .world_by_kind[Kind::Area as usize]
        .iter()
        .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/area/space"))
        .expect("space area");
    let transit_area = vm
        .create(vm.find_type("/area/transit").unwrap(), Vec::new(), Value::Null)
        .unwrap();
    let turf_a = *vm.grid.get(&(1, 1, 1)).unwrap(); // chunk (0, 0)

    // Enable replay recording state so dirty tracking runs.
    let _ = crate::replay_visual::configure(
        crate::replay_visual::Config {
            enabled: true,
            dir: dir.path().join("replays"),
            ..Default::default()
        },
        &[],
        dir.path(),
    );
    crate::replay_visual::begin(&mut vm).unwrap();

    let rev_0_0_before = vm.grid.chunk_rev(1, 0, 0);
    let rev_2_2_before = vm.grid.chunk_rev(1, 2, 2);

    // 1. Non-visual write on /area/space must NOT dirty distant chunk (2, 2).
    let sym_nv = vm.intern("non_visual_counter");
    vm.gc_assign_own_sym(space_area, sym_nv, Value::Num(42.0));
    assert_eq!(vm.grid.chunk_rev(1, 0, 0), rev_0_0_before);
    assert_eq!(vm.grid.chunk_rev(1, 2, 2), rev_2_2_before);

    // 2. Relocating a single turf at (1, 1) from /area/space to /area/transit must ONLY dirty
    //    chunk (0, 0) and must NEVER dirty distant chunk (2, 2).
    vm.relocate(turf_a, Some(transit_area));
    assert!(vm.grid.chunk_rev(1, 0, 0) > rev_0_0_before);
    assert_eq!(vm.grid.chunk_rev(1, 2, 2), rev_2_2_before);

    // 3. An actual visual property write (`color`) on /area/space DOES dirty its chunks.
    vm.gc_assign_own_sym(space_area, sym::COLOR, Value::str("#ff0000"));
    assert!(vm.grid.chunk_rev(1, 2, 2) > rev_2_2_before);

    let _ = crate::replay_visual::finish(&mut vm);
}

#[test]
fn ext2_light_cache_reuses_and_invalidates_on_chunk_light_write_and_mob_flashlight() {
    let src = r##"
/world
	maxx = 48
	maxy = 48
	maxz = 1
	view = 3
	mob = /mob/viewer
/atom
	var/light_range = 0
	var/light_power = 1
	var/light_on = 1
	var/light_system = 0
	var/light_angle = 0
	var/light_color = "#ffffff"
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	light_range = 4
	light_power = 2
	light_on = 1
	light_color = "#ff8040"
/obj/flashlight
	icon = 't.dmi'
	icon_state = "flash"
	light_range = 5
	light_power = 2
	light_on = 1
	light_system = 3
	light_angle = 60
	light_color = "#40c0ff"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/mob/carrier
	icon = 't.dmi'
	icon_state = "carrier"
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("ext2_lights.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let out = crate::net::WsOut::test_browser_ext2();
    let login = crate::net::Login {
        key: "LightTester".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, out);
    let mob = vm.client_mob(client).expect("mob");
    let center = *vm.grid.get(&(8, 8, 1)).unwrap();
    vm.relocate(mob, Some(center));
    // Add a second viewer so `ChunkFanoutCache` + `lights_cache` path runs.
    let login2 = crate::net::Login {
        key: "LightPeer".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "2".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client2 = vm.connect(&login2, crate::net::WsOut::test_browser_ext2());
    let mob2 = vm.client_mob(client2).expect("mob2");
    vm.relocate(mob2, Some(center));

    // Near lamp in chunk (0,0), distant lamp in chunk (2,2), carrier mob beside viewer.
    let lamp_ty = vm.find_type("/obj/lamp").unwrap();
    let flash_ty = vm.find_type("/obj/flashlight").unwrap();
    let carrier_ty = vm.find_type("/mob/carrier").unwrap();
    let near_lamp = vm.create(lamp_ty, Vec::new(), Value::Null).unwrap();
    let far_lamp = vm.create(lamp_ty, Vec::new(), Value::Null).unwrap();
    let carrier = vm.create(carrier_ty, Vec::new(), Value::Null).unwrap();
    let flash = vm.create(flash_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(near_lamp, Some(*vm.grid.get(&(9, 8, 1)).unwrap()));
    vm.relocate(far_lamp, Some(*vm.grid.get(&(40, 40, 1)).unwrap()));
    vm.relocate(carrier, Some(*vm.grid.get(&(7, 8, 1)).unwrap()));

    let step = |vm: &mut Vm| {
        for c in vm.clients.values() {
            c.out.clear_test_views();
        }
        vm.send_views();
    };

    // First pass: sees near_lamp (#ff8040).
    step(&mut vm);
    let ext_first = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().unwrap();
    assert_eq!(ext_first.visible_lights.len(), 1);
    assert_eq!((ext_first.visible_lights[0].r, ext_first.visible_lights[0].g, ext_first.visible_lights[0].b), (255, 128, 64));

    // Second unchanged pass: exact same Arc reused.
    step(&mut vm);
    let ext_same = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().unwrap();
    assert!(std::sync::Arc::ptr_eq(&ext_first, &ext_same));

    // Distant chunk light edit must NOT invalidate chunk (0,0)'s cached Arc.
    vm.gc_assign_own_sym(far_lamp, sym::LIGHT_COLOR, Value::str("#00ff00"));
    step(&mut vm);
    let ext_after_far = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().unwrap();
    assert!(std::sync::Arc::ptr_eq(&ext_first, &ext_after_far));

    // In-viewport light color edit invalidates chunk (0,0) and updates RGB immediately.
    vm.gc_assign_own_sym(near_lamp, sym::LIGHT_COLOR, Value::str("#2040ff"));
    step(&mut vm);
    let ext_blue = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().unwrap();
    assert_eq!(ext_blue.visible_lights.len(), 1);
    assert_eq!((ext_blue.visible_lights[0].r, ext_blue.visible_lights[0].g, ext_blue.visible_lights[0].b), (32, 64, 255));

    // Relocating a directional flashlight into visible carrier mob.contents emits a 2nd light.
    vm.relocate(flash, Some(carrier));
    step(&mut vm);
    let ext_two = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().unwrap();
    assert_eq!(ext_two.visible_lights.len(), 2);
    assert!(ext_two.visible_lights.iter().any(|l| l.cone_half_deg == 30 && (l.r, l.g, l.b) == (64, 192, 255)));

    // Turning off flashlight inside mob.contents immediately removes the 2nd light.
    vm.gc_assign_own_sym(flash, sym::LIGHT_ON, Value::Num(0.0));
    step(&mut vm);
    let ext_one = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().unwrap();
    assert_eq!(ext_one.visible_lights.len(), 1);

    // Re-enabling and relocating flashlight out to nullspace removes it again.
    vm.gc_assign_own_sym(flash, sym::LIGHT_ON, Value::Num(1.0));
    step(&mut vm);
    assert_eq!(vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.as_ref().unwrap().visible_lights.len(), 2);
    vm.relocate(flash, None);
    step(&mut vm);
    assert_eq!(vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.as_ref().unwrap().visible_lights.len(), 1);
}

#[test]
fn chunk_fanout_revalidates_with_omitted_atoms_and_global_interned_bump() {
    let src = r#"
/world
	maxx = 24
	maxy = 24
	maxz = 1
	view = 3
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/blank_marker
	name = "invisible marker"
/obj/prop
	icon = 't.dmi'
	icon_state = "prop"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/world/New()
	..()
	new /obj/blank_marker(locate(8, 8, 1))
	var/obj/prop/p = new /obj/prop(locate(9, 8, 1))
	p.overlays += image('t.dmi', "glow")
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("chunk_flat.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let mut clients = Vec::new();
    for i in 0..2 {
        let (tx, _rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: format!("ChunkFlat{i}"),
            locale: "en".into(),
            token: String::new(),
            cid: format!("{i}"),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let m = vm.client_mob(c).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(8 + i, 8, 1)).unwrap()));
        clients.push(c);
    }

    // Warm pass builds the chunk once for both viewers.
    vm.send_views();
    let stats1 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(stats1.rebuilds >= 1);

    // Unchanged pass: witnessed omitted blank_marker must NOT prevent cross-pass flat revalidation.
    vm.send_views();
    let stats2 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert_eq!(stats2.rebuilds, stats1.rebuilds, "omitted blank atom must not force chunk rebuild");
    assert!(stats2.cross_pass_revalidations > stats1.cross_pass_revalidations);

    // Unrelated global interned_appearance_changes bump must revalidate in place with 0 rebuilds.
    vm.interned_appearance_changes = vm.interned_appearance_changes.saturating_add(1);
    vm.send_views();
    let stats3 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert_eq!(stats3.rebuilds, stats2.rebuilds, "global interned bump must not rebuild untouched chunk");
    assert!(stats3.cross_pass_revalidations > stats2.cross_pass_revalidations);

    // Actually mutating an object in the chunk must trigger a rebuild and reflect on wire.
    let prop = vm
        .world_by_kind[Kind::Obj as usize]
        .iter()
        .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/prop"))
        .unwrap();
    vm.gc_assign_own_sym(prop, sym::ICON_STATE, Value::str("prop_alt"));
    vm.send_views();
    let stats4 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(stats4.rebuilds > stats3.rebuilds);
    let snap = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
    assert!(snap.atoms.order.iter().any(|r| r.id == prop && r.json.contains("prop_alt")));
}

#[test]
fn hud_watch_covers_overlays_vis_contents_and_omitted_screen_items() {
    let src = r#"
/world
	maxx = 16
	maxy = 16
	maxz = 1
	view = 2
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/obj/hud_btn
	icon = 't.dmi'
	icon_state = "btn"
	screen_loc = "1,1"
/obj/hud_child
	icon = 't.dmi'
	icon_state = "child_a"
/obj/hud_blank
	screen_loc = "2,1"
/client/New()
	..()
	var/obj/hud_btn/b = new /obj/hud_btn()
	var/obj/hud_child/ch = new /obj/hud_child()
	var/obj/hud_blank/bl = new /obj/hud_blank()
	b.overlays += image('t.dmi', "ov1")
	b.vis_contents += ch
	screen += b
	screen += bl
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("hud_watch.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let (tx, _rx) = std::sync::mpsc::channel();
    let login = crate::net::Login {
        key: "HudTester".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));

    let btn = vm.world_by_kind[Kind::Obj as usize]
        .iter()
        .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/hud_btn"))
        .unwrap();
    let child = vm.world_by_kind[Kind::Obj as usize]
        .iter()
        .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/hud_child"))
        .unwrap();
    let blank = vm.world_by_kind[Kind::Obj as usize]
        .iter()
        .find(|&id| vm.obj(id).is_some_and(|o| vm.type_path(o.ty) == "/obj/hud_blank"))
        .unwrap();

    // Pass 1 builds screen rows; Pass 2 confirms same_screen and installs HudWatch.
    vm.send_views();
    vm.send_views();
    assert!(
        vm.clients[&client].last_snapshot.as_ref().unwrap().hud_valid.borrow().is_some(),
        "HudWatch should install for HUDs with overlays, vis_contents, and omitted items"
    );

    // Unchanged pass + unrelated global interned bump keeps HudWatch valid.
    vm.interned_appearance_changes = vm.interned_appearance_changes.saturating_add(1);
    vm.send_views();
    assert!(
        vm.clients[&client]
            .last_snapshot
            .as_ref()
            .unwrap()
            .hud_valid
            .borrow()
            .as_ref()
            .is_some_and(|w| w.valid.get()),
        "HudWatch must remain valid across unrelated interned bumps"
    );

    // Mutating vis_contents child must invalidate HudWatch and emit updated screen row.
    vm.gc_assign_own_sym(child, sym::ICON_STATE, Value::str("child_b"));
    vm.send_views();
    let snap = vm.clients[&client].last_snapshot.as_ref().unwrap();
    assert!(
        snap.screen.order.iter().any(|r| r.id == btn && r.json.contains("child_b")),
        "mutating vis_contents child must update HUD wire"
    );

    // Giving omitted blank HUD item a visible icon must invalidate HudWatch and emit it.
    vm.send_views(); // reinstall HudWatch
    assert!(vm.clients[&client].last_snapshot.as_ref().unwrap().hud_valid.borrow().is_some());
    vm.gc_assign_own_sym(blank, sym::ICON, Value::Resource("t.dmi".into()));
    vm.gc_assign_own_sym(blank, sym::ICON_STATE, Value::str("now_visible"));
    vm.send_views();
    let snap2 = vm.clients[&client].last_snapshot.as_ref().unwrap();
    assert!(
        snap2.screen.order.iter().any(|r| r.id == blank && r.json.contains("now_visible")),
        "omitted HUD item becoming visible must invalidate HudWatch and emit"
    );
}

#[test]
fn sight_see_self_skips_occluded_tiles_while_keeping_blind_self_and_see_all_observers() {
    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 4
	mob = /mob/human
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/wall
	icon = 't.dmi'
	icon_state = "wall"
	opacity = 1
	density = 1
/obj/hidden_box
	icon = 't.dmi'
	icon_state = "hidden_box"
/mob/human
	icon = 't.dmi'
	icon_state = "human"
	sight = 32
/mob/hidden_mob
	icon = 't.dmi'
	icon_state = "hidden_mob"
/world/New()
	..()
	// Build a vertical opaque wall at x = 10 separating x = 8 (viewers) from x = 12 (hidden room).
	for(var/y = 1 to 20)
		new /turf/wall(locate(10, y, 1))
	new /obj/hidden_box(locate(12, 10, 1))
	new /mob/hidden_mob(locate(12, 11, 1))
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("sight_flags.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let mut mk = |name: &str, sight_val: i32| {
        let (tx, _rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: name.into(),
            locale: "en".into(),
            token: String::new(),
            cid: name.into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let m = vm.client_mob(c).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(8, 10, 1)).unwrap()));
        vm.gc_assign_own_sym(m, sym::SIGHT, Value::Num(sight_val as f32));
        (c, m)
    };

    let (c_human, m_human) = mk("HumanSeeSelf", SEE_SELF);
    let (c_blind, m_blind) = mk("BlindSeeSelf", BLIND | SEE_SELF);
    let (c_therm, _) = mk("ThermalMob", SEE_MOBS | SEE_SELF);
    let (c_obs, _) = mk("ObserverAll", SEE_TURFS | SEE_MOBS | SEE_OBJS | SEE_SELF);

    vm.send_views();

    let has_state = |c: ObjId, needle: &str| {
        vm.clients[&c]
            .last_snapshot
            .as_ref()
            .unwrap()
            .atoms
            .order
            .iter()
            .any(|r| r.json.contains(needle))
    };

    // 1. Living human (SEE_SELF): sees self, does NOT see occluded box or hidden mob behind wall.
    assert!(vm.clients[&c_human].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&m_human));
    assert!(!has_state(c_human, "hidden_box"));
    assert!(!has_state(c_human, "hidden_mob"));

    // 2. Blind mob (BLIND | SEE_SELF): sees ONLY itself.
    let blind_atoms = &vm.clients[&c_blind].last_snapshot.as_ref().unwrap().atoms.order;
    assert_eq!(blind_atoms.len(), 1);
    assert_eq!(blind_atoms[0].id, m_blind);

    // 3. Thermal mob (SEE_MOBS | SEE_SELF): sees hidden_mob behind wall, NOT hidden_box.
    assert!(has_state(c_therm, "hidden_mob"));
    assert!(!has_state(c_therm, "hidden_box"));

    // 4. Observer (SEE_TURFS | SEE_MOBS | SEE_OBJS | SEE_SELF): sees both hidden_box and hidden_mob.
    assert!(has_state(c_obs, "hidden_box"));
    assert!(has_state(c_obs, "hidden_mob"));
}

#[test]
fn per_chunk_multi_turfs_isolates_unrelated_chunks_and_preserves_cross_chunk_wide_atoms() {
    let src = r#"
/world
	maxx = 48
	maxy = 48
	maxz = 1
	view = 3
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/wall
	icon = 't.dmi'
	icon_state = "wall"
	opacity = 1
/obj/wide
	icon = 't.dmi'
	icon_state = "wide"
	bound_width = 64
/mob/viewer
	icon = 't.dmi'
	icon_state = "viewer"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("multi_chunk.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    // Place a vertical opaque wall at x = 16 separating chunk (0,0) from chunk (1,0),
    // with a wide movable anchored at (16, 8) (behind wall) overlapping (17, 8) (visible from x=18),
    // plus another wide movable anchored at (40, 40) in chunk (2,2).
    let wall_ty = vm.find_type("/turf/wall").unwrap();
    for y in 1..=16 {
        let _ = vm.create(wall_ty, vec![(None, Value::Ref(*vm.grid.get(&(16, y, 1)).unwrap()))], Value::Null);
    }
    let wide_ty = vm.find_type("/obj/wide").unwrap();
    let boundary_wide = vm.create(wide_ty, Vec::new(), Value::Null).unwrap();
    // Anchor at (17, 8) with bound_x = -32 -> overlaps (16, 8) (chunk 0) and (17, 8) (chunk 1),
    // while viewer is at (15, 8) looking east: (16, 8) is the visible wall edge, (17, 8) is occluded.
    vm.set_var(&Value::Ref(boundary_wide), "bound_x", Value::Num(-32.0)).unwrap();
    vm.relocate(boundary_wide, Some(*vm.grid.get(&(17, 8, 1)).unwrap()));
    assert!(
        vm.ext.bound_locs[&boundary_wide].contains(vm.grid.get(&(16, 8, 1)).unwrap()),
        "wide movable must overlap x=16 across the 16-tile chunk boundary"
    );

    let far_wide = vm.create(wide_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(far_wide, Some(*vm.grid.get(&(40, 40, 1)).unwrap()));

    let mut mk = |key: &str, pos: (i32, i32)| {
        let login = crate::net::Login {
            key: key.into(),
            locale: "en".into(),
            token: String::new(),
            cid: key.into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let c = vm.connect(&login, crate::net::WsOut::test_browser_ext2());
        let m = vm.client_mob(c).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(pos.0, pos.1, 1)).unwrap()));
        (c, m)
    };
    let (c_boundary, _) = mk("BoundaryViewer", (14, 8));
    let (c_boundary2, _) = mk("BoundaryPeer", (14, 9));
    let (c_unrelated, _) = mk("UnrelatedViewer", (6, 40));
    let (c_unrelated2, _) = mk("UnrelatedPeer", (6, 41));

    // Verify chunk mapping directly: chunk (1, 0, 0), (1, 1, 0), (1, 2, 2) have multi-turfs,
    // while unrelated chunk (1, 0, 2) does NOT.
    assert_eq!(super::grid::tile_to_chunk(16).0, 0);
    assert_eq!(super::grid::tile_to_chunk(17).0, 1);
    assert_eq!(super::grid::tile_to_chunk(40).0, 2);

    // Run single-threaded and parallel passes and verify identical visibility.
    parallel::set_test_view_threads(Some(1));
    vm.send_views();
    let single_b: Vec<ObjId> = vm.clients[&c_boundary].last_snapshot.as_ref().unwrap().atoms.order.iter().map(|r| r.id).collect();
    let single_u: Vec<ObjId> = vm.clients[&c_unrelated].last_snapshot.as_ref().unwrap().atoms.order.iter().map(|r| r.id).collect();
    assert!(
        !single_b.contains(&boundary_wide),
        "anchor at (17,8) behind opaque wall at x=16 is occluded; wait: (16,8) wall is visible so wide overlapping visible (16,8) must be checked against anchor LOS"
    );

    // Now move anchor to visible (15, 8) overlapping occluded (17, 8) via (16, 8), and verify visible.
    vm.set_var(&Value::Ref(boundary_wide), "bound_x", Value::Num(0.0)).unwrap();
    vm.relocate(boundary_wide, Some(*vm.grid.get(&(15, 8, 1)).unwrap()));
    for c in [c_boundary, c_boundary2, c_unrelated, c_unrelated2] {
        vm.clients[&c].out.clear_test_views();
    }
    vm.send_views();
    let visible_b: Vec<ObjId> = vm.clients[&c_boundary].last_snapshot.as_ref().unwrap().atoms.order.iter().map(|r| r.id).collect();
    assert!(visible_b.contains(&boundary_wide), "wide movable anchored on visible (15,8) overlapping (16,8) must be visible");

    parallel::set_test_view_threads(Some(2));
    for c in [c_boundary, c_boundary2, c_unrelated, c_unrelated2] {
        vm.clients[&c].out.clear_test_views();
    }
    vm.send_views();
    let par_b: Vec<ObjId> = vm.clients[&c_boundary].last_snapshot.as_ref().unwrap().atoms.order.iter().map(|r| r.id).collect();
    let par_u: Vec<ObjId> = vm.clients[&c_unrelated].last_snapshot.as_ref().unwrap().atoms.order.iter().map(|r| r.id).collect();
    parallel::set_test_view_threads(None);

    assert_eq!(visible_b, par_b);
    assert_eq!(single_u, par_u);
}

#[test]
fn precompute_los_parallel_warms_perimeter_and_edge_guard_and_skips_ghosts() {
    let src = r#"
/world
	maxx = 32
	maxy = 32
	maxz = 1
	view = 3
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/wall
	icon = 't.dmi'
	icon_state = "wall"
	opacity = 1
/mob/viewer
	icon = 't.dmi'
	icon_state = "viewer"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("los_precompute.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    // Put an opaque wall near (8, 8) so living viewers hit real LOS tracing,
    // and leave (24, 24) completely clear of opaque walls.
    let wall_ty = vm.find_type("/turf/wall").unwrap();
    let _ = vm.create(wall_ty, vec![(None, Value::Ref(*vm.grid.get(&(10, 8, 1)).unwrap()))], Value::Null);

    let mut mk = |key: &str, pos: (i32, i32), sight: i32, step_x: i32| {
        let login = crate::net::Login {
            key: key.into(),
            locale: "en".into(),
            token: String::new(),
            cid: key.into(),
            address: "127.0.0.1".into(),
            view_delta: false,
        };
        let c = vm.connect(&login, crate::net::WsOut::test_browser_full());
        let m = vm.client_mob(c).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(pos.0, pos.1, 1)).unwrap()));
        vm.gc_assign_own_sym(m, sym::SIGHT, Value::Num(sight as f32));
        if step_x != 0 {
            vm.gc_assign_own_sym(m, sym::STEP_X, Value::Num(step_x as f32));
        }
        (c, m)
    };

    // Living stepping viewer: needs perimeter (rx+1, ry+1) AND edge_guard (rx+1, ry).
    let (c_step, m_step) = mk("SteppingLiving", (8, 8), 0, 8);
    // Viewer with SEE_OBJS: bypasses perimeter LOS in collect_perimeter, no step.
    let (c_see_objs, m_see_objs) = mk("SeeObjsViewer", (8, 10), SEE_OBJS, 0);
    // Ghost with SEE_MOBS|SEE_OBJS|SEE_TURFS|SEE_SELF, stepping sub-tile (`step_x = 8`): needs NO LOS at all,
    // including skipping edge_guard LOS!
    let (c_ghost, m_ghost) = mk("GhostViewer", (8, 12), SEE_MOBS | SEE_OBJS | SEE_TURFS | SEE_SELF, 8);
    // Living viewer in all-clear space: cached trivially without Rayon.
    let (c_clear, m_clear) = mk("ClearViewer", (24, 24), 0, 0);

    let mut pass = ViewPass::default();
    let clients = [c_step, c_see_objs, c_ghost, c_clear];
    let mobs = [m_step, m_see_objs, m_ghost, m_clear];
    let centers = [(8, 8, 1), (8, 10, 1), (8, 12, 1), (24, 24, 1)];
    for i in 0..4 {
        pass.clients.push(clients[i]);
        pass.cameras.push(Some(Camera {
            mob: mobs[i],
            eye: mobs[i],
            center: centers[i],
            extent: (3, 3),
            shift: (0, 0, 0, 0),
            public: None,
        }));
    }
    sync_grid_opacity_rect_raw(&mut vm.grid, &vm.objs, &mut pass.ty_opacity, 1, 1, 32, 1, 32, vm.opacity_rev);

    reset_round();
    let pool = parallel::pool(2).expect("rayon pool");
    vm.precompute_los_parallel(pool, &pass);

    LOS_CACHE.with(|cell| {
        let cache = cell.borrow();
        // Stepping living player has edge_guard (4,3) pre-warmed, while perimeter (4,4)
        // is no longer unconditionally precomputed (evaluated lazily per shifted hit).
        assert!(cache.visual_results.peek(&(8, 8, 1, 4, 4)).is_none(), "perimeter expanded LOS must not be unconditionally precomputed");
        assert!(cache.visual_results.peek(&(8, 8, 1, 4, 3)).is_some(), "edge_guard LOS must be precomputed");
        // SEE_OBJS viewer skips perimeter expanded LOS.
        assert!(cache.visual_results.peek(&(8, 10, 1, 4, 4)).is_none(), "SEE_OBJS viewer must not waste perimeter LOS");
        // Ghost with SEE_MOBS|SEE_OBJS|SEE_TURFS skips all LOS, including edge_guard LOS when stepping!
        assert!(cache.visual_results.peek(&(8, 12, 1, 3, 3)).is_none(), "ghost must not precompute main LOS");
        assert!(cache.visual_results.peek(&(8, 12, 1, 4, 4)).is_none(), "ghost must not precompute perimeter LOS");
        assert!(cache.visual_results.peek(&(8, 12, 1, 4, 3)).is_none(), "stepping ghost must not precompute edge_guard LOS");
        // All-clear living player has its main (3,3) ray/visual LOS cached without perimeter waste.
        assert!(cache.visual_results.peek(&(24, 24, 1, 4, 4)).is_none(), "all-clear perimeter must not be precomputed");
    });

    // Running a full view pass for the stepping ghost must ALSO never populate edge_guard LOS on main thread.
    vm.send_views_for(Some(c_ghost));
    LOS_CACHE.with(|cell| {
        let cache = cell.borrow();
        assert!(
            cache.visual_results.peek(&(8, 12, 1, 4, 3)).is_none(),
            "stepping EyeSight::All ghost must skip edge_guard LOS in collect_view_inputs"
        );
    });
}

#[test]
fn light_var_writes_keep_global_light_rev_and_ext2_reuses_sight_turf_opaque() {
    let src = r##"
/world
	maxx = 24
	maxy = 24
	maxz = 1
	view = 3
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/wall
	icon = 't.dmi'
	icon_state = "wall"
	opacity = 1
/obj/closet
	icon = 't.dmi'
	icon_state = "closet"
	opacity = 1
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	var/light_on = 1
	var/light_power = 2
	var/light_range = 4
	var/light_color = "#ffffff"
/datum/light_holder
	var/light_power = 1
	var/light_color = "#ffffff"
/mob/viewer
	icon = 't.dmi'
	icon_state = "viewer"
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("light_and_opaque.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    // Place walls near map edge (1, 1) and interior (4, 3), plus an opaque movable closet at (3, 4).
    let wall_ty = vm.find_type("/turf/wall").unwrap();
    for pos in [(1, 1), (4, 3), (5, 3), (2, 5)] {
        let _ = vm.create(wall_ty, vec![(None, Value::Ref(*vm.grid.get(&(pos.0, pos.1, 1)).unwrap()))], Value::Null);
    }
    let closet_ty = vm.find_type("/obj/closet").unwrap();
    let closet = vm.create(closet_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(closet, Some(*vm.grid.get(&(3, 4, 1)).unwrap()));

    // 1. Verify light writes via set_var_sym / gc_assign_own_sym NEVER bump global LIGHT_REV.
    let lamp_ty = vm.find_type("/obj/lamp").unwrap();
    let on_map_lamp = vm.create(lamp_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(on_map_lamp, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));
    let nullspace_lamp = vm.create(lamp_ty, Vec::new(), Value::Null).unwrap();
    let datum_ty = vm.find_type("/datum/light_holder").unwrap();
    let light_datum = vm.create(datum_ty, Vec::new(), Value::Null).unwrap();

    let rev_before = crate::interp::current_light_rev();
    let chunk_before = vm.grid.chunk_light_rev(1, 0, 0);
    vm.set_var_sym(&Value::Ref(on_map_lamp), sym::LIGHT_COLOR, Value::str("#123456")).unwrap();
    vm.set_var_sym(&Value::Ref(on_map_lamp), sym::LIGHT_ON, Value::Num(0.0)).unwrap();
    vm.set_var_sym(&Value::Ref(nullspace_lamp), sym::LIGHT_POWER, Value::Num(5.0)).unwrap();
    vm.set_var_sym(&Value::Ref(light_datum), sym::LIGHT_POWER, Value::Num(3.0)).unwrap();
    assert_eq!(
        crate::interp::current_light_rev(),
        rev_before,
        "atom/datum light writes must not trigger world-global LIGHT_REV bumps"
    );
    assert!(
        vm.grid.chunk_light_rev(1, 0, 0) > chunk_before,
        "on-map atom light write must bump its enclosing chunk_light_rev"
    );

    // 2. Verify ext2 sight_solid_opaque packed from snap.sight_turf_opaque matches grid.opacity_at
    // bit-for-bit, including map-edge OOB cells, opaque movables (excluded), and pixel-shifted viewports.
    let login = crate::net::Login {
        key: "Ext2Opaque".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: false,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let mob = vm.client_mob(client).unwrap();
    // Stand near (2, 2) so the 7x7 viewport includes OOB coordinates (x <= 0, y <= 0),
    // walls at (1,1), (4,3), (5,3), (2,5), and the opaque movable closet at (3,4).
    vm.relocate(mob, Some(*vm.grid.get(&(2, 2, 1)).unwrap()));
    // Shift camera by +32px so los_rx != rx and sight_turf_opaque is cropped before ext2 reuse.
    vm.set_var_sym(&Value::Ref(client), sym::PIXEL_X, Value::Num(32.0)).unwrap();
    vm.send_views();

    let snap = vm.clients[&client].last_snapshot.as_ref().unwrap();
    assert!(snap.sight_turf_opaque.is_some(), "living ext2 client should have sight_turf_opaque");
    let got = snap.ext2.as_ref().unwrap().sight_solid_opaque.as_ref().unwrap();
    let h = snap.header;
    let total = ((2 * h.rx + 1) * (2 * h.ry + 1)) as usize;
    let nibbles = total.div_ceil(4) as u32;
    let mut expected = vec![0u8; (nibbles as usize).div_ceil(2)];
    let mut i = 0usize;
    for y in h.cy - h.ry..=h.cy + h.ry {
        for x in h.cx - h.rx..=h.cx + h.rx {
            if vm.grid.opacity_at((x, y, 1)) & super::grid::OPACITY_TURF_BIT != 0 {
                expected[i >> 3] |= 1u8 << (i & 7);
            }
            i += 1;
        }
    }
    assert_eq!(got.nibbles, nibbles);
    assert_eq!(got.bytes, expected, "reused sight_turf_opaque must match opacity_at bit-for-bit");
}

#[test]
fn replay_row_cache_matches_cold_replay_rows_and_reuses_unchanged_handles() {
    let src = r#"
/world
	maxx = 8
	maxy = 8
	maxz = 1
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/crate
	icon = 't.dmi'
	icon_state = "crate"
/mob/crew
	icon = 't.dmi'
	icon_state = "alive"
/world/New()
	..()
	new /obj/crate(locate(2, 2, 1))
	new /mob/crew(locate(3, 3, 1))
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("replay_cache.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let floor_id = *vm.grid.get(&(1, 1, 1)).unwrap();
    let mob_id = vm.world_by_kind[Kind::Mob as usize].iter().next().unwrap();

    let mut cache = ReplayRowCache::default();
    let first = cache.replay_rows(&mut vm, 1, 0, 0, false);
    cache.finish_sample();
    assert_eq!(first, replay_rows(&mut vm, 1, 0, 0, false));
    let floor_handle_1 = cache.chunks.peek(&(1, 0, 0)).unwrap().get(&floor_id).unwrap().clone();
    let mob_handle_1 = cache.chunks.peek(&(1, 0, 0)).unwrap().get(&mob_id).unwrap().clone();

    // Mutate only the mob's icon_state and recapture the chunk.
    vm.gc_assign_own_sym(mob_id, sym::ICON_STATE, Value::str("dead"));
    let second = cache.replay_rows(&mut vm, 1, 0, 0, false);
    cache.finish_sample();
    assert_eq!(second, replay_rows(&mut vm, 1, 0, 0, false));

    let floor_handle_2 = cache.chunks.peek(&(1, 0, 0)).unwrap().get(&floor_id).unwrap().clone();
    let mob_handle_2 = cache.chunks.peek(&(1, 0, 0)).unwrap().get(&mob_id).unwrap().clone();
    assert!(
        Rc::ptr_eq(&floor_handle_1, &floor_handle_2),
        "unchanged turf row must reuse cached Handle without re-serializing"
    );
    assert!(
        !Rc::ptr_eq(&mob_handle_1, &mob_handle_2),
        "mutated mob must produce a fresh row Handle"
    );
    assert!(mob_handle_2.json.contains("\"dead\""));
}

#[test]
fn early_observer_view_preserves_server_caches_and_skips_duplicate_same_wt_packet() {
    let src = r#"
/world
	maxx = 32
	maxy = 32
	maxz = 1
	view = 3
	turf = /turf/floor
	mob = /mob/crew
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/prop
	icon = 't.dmi'
	icon_state = "prop_a"
/mob/crew
	icon = 't.dmi'
	icon_state = "crew"
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
	see_invisible = 100
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_obs_cache.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let prop = vm.instantiate(vm.find_type("/obj/prop").unwrap()).unwrap();
    vm.relocate(prop, Some(*vm.grid.get(&(24, 24, 1)).unwrap()));

    let mk = |vm: &mut Vm, key: &str| {
        let login = crate::net::Login {
            key: key.into(),
            locale: "en".into(),
            token: String::new(),
            cid: key.into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        vm.connect(&login, crate::net::WsOut::test_browser_full())
    };
    // Living player at (6, 6) in chunk (0, 0); ghost observer at (24, 24) in chunk (1, 1).
    let c_crew = mk(&mut vm, "CrewP1");
    let m_crew = vm.client_mob(c_crew).unwrap();
    vm.relocate(m_crew, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));

    let c_ghost = mk(&mut vm, "GhostG1");
    let m_ghost = vm.instantiate(vm.find_type("/mob/dead/observer").unwrap()).unwrap();
    vm.relocate(m_ghost, Some(*vm.grid.get(&(24, 24, 1)).unwrap()));
    vm.set_var(&Value::Ref(c_ghost), "mob", Value::Ref(m_ghost)).unwrap();

    // Tick 1: warm server caches for both clients.
    vm.tick_count = 1;
    vm.send_views();
    for c in vm.clients.values() {
        c.out.clear_test_views();
    }
    let chunks_after_t1 = vm.caches.view_pass.as_ref().unwrap().chunks.len();
    assert!(chunks_after_t1 >= 2, "both crew and ghost chunks should be cached");
    let crew_reval_1 = vm.caches.view_pass.as_ref().unwrap().chunks.stats.cross_pass_revalidations;
    let ghost_seq_1 = vm.clients[&c_ghost].binary_seq;

    // Tick 2: ghost takes an early observer step mid-tick!
    vm.tick_count = 2;
    vm.time += vm.tick_lag();
    vm.relocate(m_ghost, Some(*vm.grid.get(&(25, 24, 1)).unwrap()));
    assert!(vm.publish_observer_view(c_ghost, m_ghost, Some(4)));
    vm.clients[&c_ghost].out.clear_test_views();
    let ghost_seq_early = vm.clients[&c_ghost].binary_seq;
    assert_eq!(ghost_seq_early, ghost_seq_1 + 1, "early observer view must emit one packet");
    assert_eq!(vm.clients[&c_ghost].early_observer_sent_tick, Some(2));
    // Crew's chunks from Tick 1 MUST still be cached (not wiped by early observer subpass)!
    assert!(
        vm.caches.view_pass.as_ref().unwrap().chunks.len() >= chunks_after_t1,
        "early observer subpass must not evict other clients' cached chunks"
    );

    // Mutate prop in ghost's viewport AFTER the early view, BEFORE end-of-tick 2.
    vm.gc_assign_own_sym(prop, sym::ICON_STATE, Value::str("prop_b"));
    // Leave crew's chunk untouched so crew revalidates cross-pass!
    vm.send_views();
    for c in vm.clients.values() {
        c.out.clear_test_views();
    }
    let crew_reval_2 = vm.caches.view_pass.as_ref().unwrap().chunks.stats.cross_pass_revalidations;
    assert!(
        crew_reval_2 > crew_reval_1,
        "crew must hit cross_pass_revalidations after ghost early view (no mid-tick cache wipe)"
    );
    // Ghost did NOT move again in Tick 2 -> must NOT receive a duplicate same-wt packet!
    assert_eq!(
        vm.clients[&c_ghost].binary_seq, ghost_seq_early,
        "observer must not receive a duplicate same-wt packet at end-of-tick when eye did not move again"
    );

    // Tick 3: non-moved mutation ("prop_b") MUST arrive cleanly on the next tick!
    vm.tick_count = 3;
    vm.time += vm.tick_lag();
    vm.send_views();
    for c in vm.clients.values() {
        c.out.clear_test_views();
    }
    assert_eq!(vm.clients[&c_ghost].binary_seq, ghost_seq_early + 1);
    let ghost_snap = vm.clients[&c_ghost].last_snapshot.as_ref().unwrap();
    assert!(
        ghost_snap.atoms.order.iter().any(|r| r.id == prop && r.json.contains("prop_b")),
        "mid-tick mutation skipped at end-of-tick 2 must arrive cleanly on tick 3"
    );

    // Tick 4: if the observer moves AGAIN in the same tick after an early view, end-of-tick MUST send it!
    vm.tick_count = 4;
    vm.time += vm.tick_lag();
    vm.relocate(m_ghost, Some(*vm.grid.get(&(26, 24, 1)).unwrap()));
    assert!(vm.publish_observer_view(c_ghost, m_ghost, Some(4)));
    vm.clients[&c_ghost].out.clear_test_views();
    let seq_after_early_4 = vm.clients[&c_ghost].binary_seq;
    vm.relocate(m_ghost, Some(*vm.grid.get(&(27, 24, 1)).unwrap()));
    vm.send_views();
    assert_eq!(
        vm.clients[&c_ghost].binary_seq,
        seq_after_early_4 + 1,
        "second eye move within the same tick must still publish at end-of-tick"
    );
}

#[test]
fn ghost_single_client_chunk_fanout_fill_all_abstract_guard_and_two_slot_tile_cache() {
    let src = r##"
/world
	maxx = 32
	maxy = 32
	maxz = 1
	view = 3
	turf = /turf/floor
	mob = /mob/crew
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/abstract_marker
	name = "abstract"
	invisibility = 101
/obj/ghost_only
	icon = 't.dmi'
	icon_state = "ectoplasm"
	invisibility = 60
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	var/light_on = 1
	var/light_power = 2
	var/light_range = 4
	var/light_color = "#ff8844"
/mob/crew
	icon = 't.dmi'
	icon_state = "crew"
	see_invisible = 25
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
	see_invisible = 101
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("ghost_caching.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let marker = vm.instantiate(vm.find_type("/obj/abstract_marker").unwrap()).unwrap();
    vm.relocate(marker, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));
    let ecto = vm.instantiate(vm.find_type("/obj/ghost_only").unwrap()).unwrap();
    vm.relocate(ecto, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));
    let lamp = vm.instantiate(vm.find_type("/obj/lamp").unwrap()).unwrap();
    vm.relocate(lamp, Some(*vm.grid.get(&(7, 6, 1)).unwrap()));

    // Solo 1-client ghost server (`pass.clients.len() == 1`).
    let login_g = crate::net::Login {
        key: "SoloGhost".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "g1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let c_ghost = vm.connect(&login_g, crate::net::WsOut::test_browser_full());
    let m_ghost = vm.instantiate(vm.find_type("/mob/dead/observer").unwrap()).unwrap();
    vm.relocate(m_ghost, Some(*vm.grid.get(&(5, 6, 1)).unwrap()));
    vm.set_var(&Value::Ref(c_ghost), "mob", Value::Ref(m_ghost)).unwrap();

    vm.send_views();
    vm.clients[&c_ghost].out.clear_test_views();
    {
        let pass = vm.caches.view_pass.as_ref().unwrap();
        assert!(pass.chunks.len() > 0, "solo 1-client server must use ChunkFanoutCache");
        let snap = vm.clients[&c_ghost].last_snapshot.as_ref().unwrap();
        assert!(!snap.atoms.index.contains_key(&marker), "INVISIBILITY_ABSTRACT marker must never emit");
        assert!(snap.atoms.index.contains_key(&ecto), "ghost must see invisibility=60 atom");
        assert_eq!(snap.ext2.as_ref().unwrap().visible_lights.len(), 1, "lamp must be found via light_candidates");
    }

    // Move inside chunk (0, 0) from (5,6) to (6,6): surgical rebuild must preserve the lamp's lights_cache entry!
    vm.relocate(m_ghost, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));
    vm.send_views();
    vm.clients[&c_ghost].out.clear_test_views();
    assert_eq!(
        vm.clients[&c_ghost].last_snapshot.as_ref().unwrap().ext2.as_ref().unwrap().visible_lights.len(),
        1,
        "surgical chunk rebuild must preserve lights_cache for reused tiles"
    );

    // Chunk (0, 0) covers x=1..=16 and chunk (1, 0) covers x=17..=32.
    // With view=3, at x=14 the viewport (x=11..=17) enters leading-edge chunk (1, 0) for the first time
    // and pre-populates all 256 tiles via fill_all=true.
    vm.relocate(m_ghost, Some(*vm.grid.get(&(14, 6, 1)).unwrap()));
    vm.send_views();
    vm.clients[&c_ghost].out.clear_test_views();
    let stats_pan0 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    let reval_pan0 = stats_pan0.cross_pass_revalidations;
    let rebuilds_pan0 = stats_pan0.rebuilds;
    // Now pan ghost x=15 (x=12..=18), x=16 (x=13..=19): m_ghost stays in chunk (0, 0), so chunk (0, 0)
    // rebuilds on ghost move while leading-edge chunk (1, 0) MUST cross-pass revalidate with 0 rebuilds!
    vm.relocate(m_ghost, Some(*vm.grid.get(&(15, 6, 1)).unwrap()));
    vm.send_views();
    vm.clients[&c_ghost].out.clear_test_views();
    vm.relocate(m_ghost, Some(*vm.grid.get(&(16, 6, 1)).unwrap()));
    vm.send_views();
    vm.clients[&c_ghost].out.clear_test_views();
    let stats_pan2 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(
        stats_pan2.cross_pass_revalidations >= reval_pan0 + 2,
        "leading-edge chunk (1,0) must cross-pass revalidate as EyeSight::All ghost pans into it: before={stats_pan0:?} after={stats_pan2:?}"
    );
    assert!(
        stats_pan2.rebuilds <= rebuilds_pan0 + 2,
        "only the ghost's own chunk (0,0) should rebuild per step, not leading-edge chunk (1,0): before={stats_pan0:?} after={stats_pan2:?}"
    );

    // Now add a living crew mob (`see_invisible = 25`) overlapping tile (6, 6) with the ghost (`see_invisible = 101`).
    let login_c = crate::net::Login {
        key: "LivingOverlap".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "c1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let c_crew = vm.connect(&login_c, crate::net::WsOut::test_browser_full());
    let m_crew = vm.client_mob(c_crew).unwrap();
    vm.relocate(m_crew, Some(*vm.grid.get(&(6, 7, 1)).unwrap()));
    vm.relocate(m_ghost, Some(*vm.grid.get(&(6, 5, 1)).unwrap()));
    vm.send_views();
    for c in vm.clients.values() {
        c.out.clear_test_views();
    }
    vm.send_views();
    for c in vm.clients.values() {
        c.out.clear_test_views();
    }
    let crew_snap = vm.clients[&c_crew].last_snapshot.as_ref().unwrap();
    let ghost_snap = vm.clients[&c_ghost].last_snapshot.as_ref().unwrap();
    assert!(!crew_snap.atoms.index.contains_key(&ecto), "living mob must not see invisibility=60 atom");
    assert!(ghost_snap.atoms.index.contains_key(&ecto), "ghost must see invisibility=60 atom");
    // Stationary pass with both overlapping clients must hit cross_pass_revalidations with 0 rebuilds!
    let st_a = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    vm.send_views();
    let st_b = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert_eq!(st_b.rebuilds, st_a.rebuilds, "overlapping ghost and living mob must not thrash caches");
    assert!(st_b.cross_pass_revalidations > st_a.cross_pass_revalidations);
}

#[test]
fn ext2_rejected_move_ack_seq_does_not_force_send_and_fast_solid_opaque_matches_grid() {
    let src = r##"
/world
	maxx = 12
	maxy = 12
	maxz = 1
	view = 3
	turf = /turf/floor
	mob = /mob/dead/observer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/wall
	icon = 't.dmi'
	icon_state = "wall"
	opacity = 1
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	var/light_on = 1
	var/light_power = 2
	var/light_range = 4
	var/light_color = "#ffffff"
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
	see_invisible = 100
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("ext2_ack_and_pack.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let wall_ty = vm.find_type("/turf/wall").unwrap();
    for pos in [(1, 1), (2, 4), (4, 2), (5, 5)] {
        let _ = vm.create(wall_ty, vec![(None, Value::Ref(*vm.grid.get(&(pos.0, pos.1, 1)).unwrap()))], Value::Null);
    }
    let lamp = vm.instantiate(vm.find_type("/obj/lamp").unwrap()).unwrap();
    vm.relocate(lamp, Some(*vm.grid.get(&(3, 3, 1)).unwrap()));

    let login = crate::net::Login {
        key: "Ext2Ghost".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let mob = vm.client_mob(client).unwrap();
    // Stand near (2, 2) so the 7x7 viewport includes OOB negative/zero coordinates AND interior walls.
    vm.relocate(mob, Some(*vm.grid.get(&(2, 2, 1)).unwrap()));

    vm.send_views();
    let seq1 = vm.clients[&client].binary_seq;
    let snap1 = vm.clients[&client].last_snapshot.as_ref().unwrap();
    assert!(snap1.sight_turf_opaque.is_none(), "EyeSight::All ghost takes pack_turf_opaque_rect path");
    let ext1 = snap1.ext2.as_ref().expect("ghost must still receive ext2 for GI2D");
    let got_solid = ext1.sight_solid_opaque.as_ref().expect("ghost must keep sight_solid_opaque for GI2D");
    assert_eq!(ext1.visible_lights.len(), 1);

    // Verify fast pack_turf_opaque_rect matches per-tile opacity_at bit-for-bit including OOB cells.
    let h = snap1.header;
    let total = ((2 * h.rx + 1) * (2 * h.ry + 1)) as usize;
    let nibbles = total.div_ceil(4) as u32;
    let mut expected = vec![0u8; (nibbles as usize).div_ceil(2)];
    let mut idx = 0usize;
    for y in h.cy - h.ry..=h.cy + h.ry {
        for x in h.cx - h.rx..=h.cx + h.rx {
            if vm.grid.opacity_at((x, y, 1)) & super::grid::OPACITY_TURF_BIT != 0 {
                expected[idx >> 3] |= 1u8 << (idx & 7);
            }
            idx += 1;
        }
    }
    assert_eq!(got_solid.nibbles, nibbles);
    assert_eq!(got_solid.bytes, expected);

    // A rejected move that bumps last_input_seq must still acknowledge `ack_seq` so client
    // movement prediction reconciles blocked steps immediately while reusing cached ext2 fields.
    vm.clients.get_mut(&client).unwrap().last_input_seq = Some(42);
    vm.send_views();
    assert_eq!(vm.clients[&client].binary_seq, seq1 + 1);
    let ext2 = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.as_ref().unwrap();
    assert_eq!(ext2.ack_seq, Some(42));
    assert_eq!(ext2.sight_solid_opaque.as_ref().unwrap().bytes, expected);
    assert_eq!(ext2.visible_lights.len(), 1);

    // Repeating send_views with unchanged ack_seq & world must NOT send a duplicate frame.
    vm.send_views();
    assert_eq!(vm.clients[&client].binary_seq, seq1 + 1);

    // On the next real change, the emitted delta carries ack_seq=42 plus full sight_solid_opaque & lights!
    vm.gc_assign_own_sym(lamp, sym::ICON_STATE, Value::str("lamp_dim"));
    vm.send_views();
    assert_eq!(vm.clients[&client].binary_seq, seq1 + 2);
    let ext3 = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.as_ref().unwrap();
    assert_eq!(ext3.ack_seq, Some(42));
    assert_eq!(ext3.sight_solid_opaque.as_ref().unwrap().bytes, expected);
    assert_eq!(ext3.visible_lights.len(), 1);
}

#[test]
fn moving_eye_pacing_grace_holds_full_rate_through_pending_three() {
    let src = r#"
/world
	maxx = 16
	maxy = 16
	maxz = 1
	view = 2
	turf = /turf/floor
	mob = /mob/dead/observer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("moving_pace.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let login = crate::net::Login {
        key: "PaceGhost".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "p1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(*vm.grid.get(&(4, 4, 1)).unwrap()));

    // Without draining the BrowserOut queue, each send_views() adds 1 pending view.
    // Tick 1 -> pending becomes 1; Tick 2 -> pending=2; Tick 3 -> pending=3; Tick 4 (moving!) -> pending=4!
    for (step, x) in (4..=7).enumerate() {
        vm.tick_count = (step as u64) * 2 + 1; // odd ticks so stationary paced(2..=3, odd) would drop!
        vm.relocate(mob, Some(*vm.grid.get(&(x, 4, 1)).unwrap()));
        vm.send_views();
        assert_eq!(
            vm.clients[&client].out.pending_views(),
            step + 1,
            "moving eye must sustain full 20Hz through pending <= 3 (step={step})"
        );
    }
    // At pending == 4, moving eye steps down to half rate (not immediately quarter rate)
    // and never triggers a full-resync drop until exceeding MAX_PENDING_VIEWS (12).
    assert!(!vm.clients[&client].out.waiting_for_full());
}

#[test]
fn multiz_openspace_particles_generator_and_child_animate_stay_flat_and_invalidate() {
    let run = |threads: usize| -> (Vec<Vec<String>>, u64, u64) {
        parallel::set_test_view_threads(Some(threads));
        chunk_fanout::set_test_chunk_fanout(Some(true));
        LOS_CACHE.with(|cell| *cell.borrow_mut() = LosCache::default());

        let src = r##"
/world
	maxx = 24
	maxy = 24
	maxz = 2
	view = "7x7"
	turf = /turf/floor
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/openspace
	icon = 't.dmi'
	icon_state = "open"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/obj/emitter
	icon = 't.dmi'
	icon_state = "emit"
/obj/beacon
	icon = 't.dmi'
	icon_state = "beacon"
/particles/spark
	count = 32
	spawning = 4
	lifespan = 10
/world/proc/setup_particles(obj/emitter/E)
	var/particles/spark/P = new /particles/spark()
	P.position = generator("box", list(-4, -4, 0), list(4, 4, 0))
	P.velocity = generator("sphere", 0, 2)
	P.gradient = list(0, "#ffffff", 1, "#ff8800")
	E.particles = P
	return P
/world/proc/mutate_gradient(particles/spark/P)
	P.gradient += "#00ffff"
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("multiz_part_anim.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let open_ty = vm.find_type("/turf/openspace").unwrap();
        for y in 1..=24 {
            for x in 1..=24 {
                let below = *vm.grid.get(&(x, y, 1)).unwrap();
                let old = *vm.grid.get(&(x, y, 2)).unwrap();
                let fresh = vm.instantiate(open_ty).unwrap();
                vm.replace_turf(old, fresh);
                let vc = vm.get_var(&Value::Ref(old), "vis_contents").unwrap();
                vm.call_value_method(vc, "Add", vec![Value::Ref(below)]).unwrap();
            }
        }

        // Put a particle emitter (with /generator + gradient list) and an animated beacon on Z1 under Z2 openspace.
        let emitter = vm.instantiate(vm.find_type("/obj/emitter").unwrap()).unwrap();
        vm.relocate(emitter, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));
        let p_id = vm
            .call_proc(Value::Ref(vm.world), "setup_particles", vec![(None, Value::Ref(emitter))], Value::Null)
            .unwrap()
            .as_ref()
            .expect("particles datum");

        let beacon = vm.instantiate(vm.find_type("/obj/beacon").unwrap()).unwrap();
        vm.relocate(beacon, Some(*vm.grid.get(&(10, 8, 1)).unwrap()));
        vm.ext.animations.insert(
            beacon,
            vec![crate::natives::AnimTrack {
                start: 0.0,
                loops: 1,
                parallel: false,
                steps: vec![crate::natives::AnimStep {
                    time: 5.0,
                    easing: 1,
                    vars: vec![("alpha", serde_json::json!(255.0), serde_json::json!(120.0))],
                }],
            }].into()
        );

        let beacon2 = vm.instantiate(vm.find_type("/obj/beacon").unwrap()).unwrap();
        vm.relocate(beacon2, Some(*vm.grid.get(&(9, 9, 1)).unwrap()));

        // Connect 4 Z2 viewers so threads=8 engages the full parallel Pre-Phase + Phase 2 pipeline.
        let mut clients = Vec::new();
        let mut rxs = Vec::new();
        for i in 0..4 {
            let (tx, rx) = std::sync::mpsc::channel();
            let login = crate::net::Login {
                key: format!("Z2Viewer{i}"),
                locale: "en".into(),
                token: String::new(),
                cid: format!("z2_{i}"),
                address: "127.0.0.1".into(),
                view_delta: true,
            };
            let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
            let m = vm.client_mob(c).unwrap();
            vm.relocate(m, Some(*vm.grid.get(&(8 + (i as i32) % 2, 8 + (i as i32) / 2, 2)).unwrap()));
            clients.push(c);
            rxs.push(rx);
        }

        let mut logs: Vec<Vec<String>> = vec![Vec::new(); clients.len()];
        // Drain initial handshake messages (which contain random per-connect world_cache_scope UUIDs).
        for rx in &rxs {
            for _ in rx.try_iter() {}
        }
        let drain = |rxs: &[std::sync::mpsc::Receiver<String>], logs: &mut [Vec<String>]| {
            for (rx, log) in rxs.iter().zip(logs.iter_mut()) {
                log.extend(rx.try_iter());
            }
        };

        // Tick 1: cold build.
        vm.tick_count = 1;
        vm.time = 1.0;
        vm.send_views();
        drain(&rxs, &mut logs);
        // Verify particle generator + gradient + child animation are present in Z2 viewer's snapshot.
        let z2_open_emit = *vm.grid.get(&(8, 8, 2)).unwrap();
        let z2_open_beacon = *vm.grid.get(&(10, 8, 2)).unwrap();
        let snap0 = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
        let emit_json = &*snap0.atoms.order[snap0.atoms.index[&z2_open_emit]].json;
        assert!(emit_json.contains("\"gen\":\"box\""), "particle box generator missing: {emit_json}");
        assert!(emit_json.contains("#ff8800"), "particle gradient missing: {emit_json}");
        let beacon_json = &*snap0.atoms.order[snap0.atoms.index[&z2_open_beacon]].json;
        assert!(beacon_json.contains("\"an\":["), "child animation missing under openspace: {beacon_json}");

        // Ticks 2..=3: steady state MUST incur ZERO chunk rebuilds!
        let reb_before_steady = vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds;
        let reval_before_steady = vm.caches.view_pass.as_ref().unwrap().chunks.stats.cross_pass_revalidations;
        for t in 2..=3 {
            vm.tick_count = t;
            vm.time = t as f32;
            vm.send_views();
            drain(&rxs, &mut logs);
        }
        let steady_rebuilds = vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds - reb_before_steady;
        let steady_revals =
            vm.caches.view_pass.as_ref().unwrap().chunks.stats.cross_pass_revalidations - reval_before_steady;
        assert_eq!(steady_rebuilds, 0, "steady-state multi-Z particles/anim chunk must NOT rebuild");
        assert!(steady_revals > 0, "steady-state multi-Z chunk must revalidate cross-pass");

        // Tick 4: mutate scalar particle field (`spawning = 12`).
        vm.set_var(&Value::Ref(p_id), "spawning", Value::Num(12.0)).unwrap();
        vm.tick_count = 4;
        vm.time = 4.0;
        vm.send_views();
        drain(&rxs, &mut logs);
        let snap0 = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
        let emit_json = &*snap0.atoms.order[snap0.atoms.index[&z2_open_emit]].json;
        assert!(emit_json.contains("\"spawning\":12"), "particle field mutation did not invalidate: {emit_json}");

        // Tick 5: mutate aliased particle gradient list in place (`P.gradient += "#00ffff"`).
        vm.call_proc(Value::Ref(vm.world), "mutate_gradient", vec![(None, Value::Ref(p_id))], Value::Null)
            .unwrap();
        vm.tick_count = 5;
        vm.time = 4.5;
        vm.send_views();
        drain(&rxs, &mut logs);
        let snap0 = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
        let emit_json = &*snap0.atoms.order[snap0.atoms.index[&z2_open_emit]].json;
        assert!(emit_json.contains("#00ffff"), "particle list alias mutation did not invalidate: {emit_json}");

        // Tick 6: advance `vm.time` past beacon's animation expiry (5.0 -> 6.0) without mutating any vars.
        vm.tick_count = 6;
        vm.time = 6.0;
        vm.send_views();
        drain(&rxs, &mut logs);
        let snap0 = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
        let beacon_json = &*snap0.atoms.order[snap0.atoms.index[&z2_open_beacon]].json;
        assert!(
            !beacon_json.contains("\"an\":["),
            "expired child animation must disappear on expiry tick: {beacon_json}"
        );

        // Tick 7: start a brand-new animation on previously unanimated `beacon2` under openspace.
        vm.ext.animations.insert(
            beacon2,
            vec![crate::natives::AnimTrack {
                start: 7.0,
                loops: 1,
                parallel: false,
                steps: vec![crate::natives::AnimStep {
                    time: 5.0,
                    easing: 1,
                    vars: vec![("alpha", serde_json::json!(255.0), serde_json::json!(80.0))],
                }],
            }].into()
        );
        vm.tick_count = 7;
        vm.time = 7.0;
        vm.send_views();
        drain(&rxs, &mut logs);
        let z2_open_beacon2 = *vm.grid.get(&(9, 9, 2)).unwrap();
        let snap0 = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
        let beacon2_json = &*snap0.atoms.order[snap0.atoms.index[&z2_open_beacon2]].json;
        assert!(beacon2_json.contains("\"an\":["), "new child animation must appear: {beacon2_json}");

        parallel::set_test_view_threads(None);
        chunk_fanout::set_test_chunk_fanout(None);
        (logs, steady_rebuilds, steady_revals)
    };

    let (logs_1, reb_1, reval_1) = run(1);
    let (logs_8, reb_8, reval_8) = run(8);
    assert_eq!(reb_1, 0);
    assert_eq!(reb_8, 0);
    assert!(reval_1 > 0 && reval_8 > 0);
    assert_eq!(logs_1, logs_8, "T=1 and T=8 wire streams must match byte-for-byte");
}

#[test]
fn chunk_fanout_see_invisible_interval_sharing_splits_and_coalesces_exact() {
    let run = |threads: usize, fanout: bool| -> (Vec<Vec<String>>, usize, usize, usize) {
        parallel::set_test_view_threads(Some(threads));
        chunk_fanout::set_test_chunk_fanout(Some(fanout));
        LOS_CACHE.with(|cell| *cell.borrow_mut() = LosCache::default());

        let src = r#"
/world
	maxx = 24
	maxy = 24
	maxz = 1
	view = "7x7"
	turf = /turf/floor
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/obj/phantom
	icon = 't.dmi'
	icon_state = "phantom_ghost"
	invisibility = 60
"#;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("see_invis_share.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        // Put ghost viewer FIRST (see=60) before living crew (see=0,5,15,25) AND admin (see=100)
        // so on Tick 2 when the ghost atom spawns, the ghost patches the shared chunk BEFORE crew!
        let sees = [60.0_f32, 0.0, 5.0, 15.0, 25.0, 100.0];
        let mut clients = Vec::new();
        let mut rxs = Vec::new();
        for (i, &see) in sees.iter().enumerate() {
            let (tx, rx) = std::sync::mpsc::channel();
            let login = crate::net::Login {
                key: format!("SeeClient{i}"),
                locale: "en".into(),
                token: String::new(),
                cid: format!("sc_{i}"),
                address: "127.0.0.1".into(),
                view_delta: true,
            };
            let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
            let m = vm.client_mob(c).unwrap();
            vm.relocate(m, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));
            vm.gc_assign_own_sym(m, sym::SEE_INVISIBLE, Value::Num(see));
            clients.push(c);
            rxs.push(rx);
        }

        let mut logs: Vec<Vec<String>> = vec![Vec::new(); clients.len()];
        for rx in &rxs {
            for _ in rx.try_iter() {}
        }
        let drain = |rxs: &[std::sync::mpsc::Receiver<String>], logs: &mut [Vec<String>]| {
            for (rx, log) in rxs.iter().zip(logs.iter_mut()) {
                log.extend(rx.try_iter());
            }
        };

        // Tick 1: no invisible atoms in chunk (0,0) -> all 6 viewers share ONE ChunkEntry!
        vm.tick_count = 1;
        vm.send_views();
        drain(&rxs, &mut logs);
        let chunks_t1 = vm.caches.view_pass.as_ref().unwrap().chunks.len();

        // Tick 2: spawn invisibility=60 phantom at (9, 8, 1) inside chunk (0,0).
        let phantom = vm.instantiate(vm.find_type("/obj/phantom").unwrap()).unwrap();
        vm.relocate(phantom, Some(*vm.grid.get(&(9, 8, 1)).unwrap()));
        vm.tick_count = 2;
        vm.send_views();
        drain(&rxs, &mut logs);
        let chunks_t2 = vm.caches.view_pass.as_ref().unwrap().chunks.len();
        for (i, (&c, &see)) in clients.iter().zip(&sees).enumerate() {
            let sees_phantom = vm.clients[&c]
                .last_snapshot
                .as_ref()
                .unwrap()
                .atoms
                .index
                .contains_key(&phantom);
            assert_eq!(
                sees_phantom,
                see >= 60.0,
                "viewer {i} (see={see}) phantom visibility mismatch on spawn tick"
            );
        }

        // Tick 3: move phantom completely out of chunk (0,0) to (22, 22, 1) -> chunks coalesce back!
        vm.relocate(phantom, Some(*vm.grid.get(&(22, 22, 1)).unwrap()));
        vm.tick_count = 3;
        vm.send_views();
        drain(&rxs, &mut logs);
        let chunks_t3 = vm.caches.view_pass.as_ref().unwrap().chunks.len();
        for (i, &c) in clients.iter().enumerate() {
            let sees_phantom = vm.clients[&c]
                .last_snapshot
                .as_ref()
                .unwrap()
                .atoms
                .index
                .contains_key(&phantom);
            assert!(!sees_phantom, "viewer {i} must no longer see departed phantom");
        }

        parallel::set_test_view_threads(None);
        chunk_fanout::set_test_chunk_fanout(None);
        (logs, chunks_t1, chunks_t2, chunks_t3)
    };

    let (legacy, ..) = run(1, false);
    let (fan_1, c1_1, c2_1, c3_1) = run(1, true);
    let (fan_8, c1_8, c2_8, c3_8) = run(8, true);

    assert_eq!(c1_1, 1, "all 6 varied see_invisible viewers must share 1 chunk when clear");
    assert_eq!(c2_1, 2, "invisible=60 atom must split into exactly 2 intervals ([-inf,60) and [60,+inf))");
    assert_eq!(c3_1, 1, "departed invisible atom must coalesce back to 1 shared chunk");
    assert_eq!((c1_1, c2_1, c3_1), (c1_8, c2_8, c3_8));
    assert_eq!(legacy, fan_1, "interval-shared chunk fanout must match legacy strips byte-for-byte");
    assert_eq!(fan_1, fan_8, "T=1 and T=8 interval-shared chunk fanout must match byte-for-byte");
}

#[test]
fn client_images_watch_parallel_prefilter_tracks_all_mutations_and_matches_single_thread() {
    let run = |threads: usize| -> Vec<Vec<String>> {
        parallel::set_test_view_threads(Some(threads));
        chunk_fanout::set_test_chunk_fanout(Some(true));
        LOS_CACHE.with(|cell| *cell.borrow_mut() = LosCache::default());

        let src = r#"
/world
	maxx = 40
	maxy = 40
	maxz = 2
	view = "7x7"
	turf = /turf/floor
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/obj/target
	icon = 't.dmi'
	icon_state = "box"
/obj/hud_box
	icon = 't.dmi'
	icon_state = "hud"
	screen_loc = "1,1"
/image/marker
	icon = 't.dmi'
	icon_state = "mark"
"#;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("client_img_watch.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let img_ty = vm.find_type("/image/marker").unwrap();
        let target_ty = vm.find_type("/obj/target").unwrap();
        let hud_ty = vm.find_type("/obj/hud_box").unwrap();

        let mut clients = Vec::new();
        let mut rxs = Vec::new();
        let mut tracked_imgs = Vec::new();
        let mut tracked_movs = Vec::new();
        let mut tracked_huds = Vec::new();

        for i in 0..5 {
            let (tx, rx) = std::sync::mpsc::channel();
            let login = crate::net::Login {
                key: format!("ImgClient{i}"),
                locale: "en".into(),
                token: String::new(),
                cid: format!("ic_{i}"),
                address: "127.0.0.1".into(),
                view_delta: true,
            };
            let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
            let m = vm.client_mob(c).unwrap();
            vm.relocate(m, Some(*vm.grid.get(&(10, 10, 1)).unwrap()));

            let hud = vm.instantiate(hud_ty).unwrap();
            let scr = vm.get_var(&Value::Ref(c), "screen").unwrap();
            vm.call_value_method(scr, "Add", vec![Value::Ref(hud)]).unwrap();
            tracked_huds.push(hud);

            let mov = vm.instantiate(target_ty).unwrap();
            vm.relocate(mov, Some(*vm.grid.get(&(35, 35, 1)).unwrap()));
            tracked_movs.push(mov);

            // Create 32 images per client (> 16 watch threshold) covering turf, off-screen, Z2, movable, abstract, HUD.
            let mut items = Vec::with_capacity(32);
            let mut special_offscreen_img = ObjId(0);
            let mut special_abstract_img = ObjId(0);
            for k in 0..32 {
                let img = vm.instantiate(img_ty).unwrap();
                match k {
                    0 => {
                        vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(*vm.grid.get(&(11, 10, 1)).unwrap()));
                    }
                    1 => {
                        // Initially off-screen turf; will be relocated into viewport later.
                        vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(*vm.grid.get(&(36, 36, 1)).unwrap()));
                        special_offscreen_img = img;
                    }
                    2 => {
                        // Initially abstract (invisibility=101); will become visible later.
                        vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(*vm.grid.get(&(10, 11, 1)).unwrap()));
                        vm.gc_assign_own_sym(img, sym::INVISIBILITY, Value::Num(101.0));
                        special_abstract_img = img;
                    }
                    3 => {
                        // Anchored to movable initially off-screen (35,35,1); movable will walk into (11,11,1)!
                        vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(mov));
                    }
                    4 => {
                        // Anchored to HUD element (screen_loc).
                        vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(hud));
                    }
                    _ => {
                        let z = if k % 2 == 0 { 2 } else { 1 };
                        let x = 25 + (k % 12) as i32;
                        let y = 25 + (k / 12) as i32;
                        vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(*vm.grid.get(&(x, y, z)).unwrap()));
                    }
                }
                items.push(Value::Ref(img));
            }
            let imgs_val = vm.get_var(&Value::Ref(c), "images").unwrap();
            if let Value::List(imgs) = imgs_val {
                imgs.borrow_mut().items.extend(items);
            }
            tracked_imgs.push((special_offscreen_img, special_abstract_img));
            clients.push(c);
            rxs.push(rx);
        }

        let mut logs: Vec<Vec<String>> = vec![Vec::new(); clients.len()];
        for rx in &rxs {
            for _ in rx.try_iter() {}
        }
        let drain = |rxs: &[std::sync::mpsc::Receiver<String>], logs: &mut [Vec<String>]| {
            for (rx, log) in rxs.iter().zip(logs.iter_mut()) {
                log.extend(rx.try_iter());
            }
        };

        // Tick 1: builds ClientImagesWatch.
        vm.tick_count = 1;
        vm.send_views();
        drain(&rxs, &mut logs);
        assert!(vm.clients[&clients[0]].last_snapshot.as_ref().unwrap().images_watch.borrow().is_some());

        // Tick 2: steady state (uses parallel pre-filter on T=8, read-only filter on T=1).
        vm.tick_count = 2;
        vm.send_views();
        drain(&rxs, &mut logs);

        // Tick 3: mutate img.loc into viewport AND toggle img.invisibility 101 -> 0!
        for &(off_img, abs_img) in &tracked_imgs {
            vm.gc_assign_own_sym(off_img, sym::LOC, Value::Ref(*vm.grid.get(&(12, 10, 1)).unwrap()));
            vm.gc_assign_own_sym(abs_img, sym::INVISIBILITY, Value::Num(0.0));
        }
        vm.tick_count = 3;
        vm.send_views();
        drain(&rxs, &mut logs);
        let snap0 = vm.clients[&clients[0]].last_snapshot.as_ref().unwrap();
        assert!(snap0.atoms.index.contains_key(&tracked_imgs[0].0), "moved img.loc must appear");
        assert!(snap0.atoms.index.contains_key(&tracked_imgs[0].1), "un-abstracted img must appear");

        // Tick 4: relocate movable target into viewport (WITHOUT mutating img vars!) and clear hud.screen_loc!
        for (&mov, &hud) in tracked_movs.iter().zip(&tracked_huds) {
            vm.relocate(mov, Some(*vm.grid.get(&(11, 11, 1)).unwrap()));
            vm.gc_assign_own_sym(hud, sym::SCREEN_LOC, Value::Null);
        }
        vm.tick_count = 4;
        vm.send_views();
        drain(&rxs, &mut logs);

        // Tick 5: mutate client.images list (watch_items invalidation) + add a new visible image.
        for &c in &clients {
            let extra = vm.instantiate(img_ty).unwrap();
            vm.gc_assign_own_sym(extra, sym::LOC, Value::Ref(*vm.grid.get(&(9, 10, 1)).unwrap()));
            let imgs = vm.get_var(&Value::Ref(c), "images").unwrap();
            vm.call_value_method(imgs, "Add", vec![Value::Ref(extra)]).unwrap();
        }
        vm.tick_count = 5;
        vm.send_views();
        drain(&rxs, &mut logs);

        // Tick 6: force_full resync clears images_watch and rebuilds cleanly.
        vm.clients.get_mut(&clients[0]).unwrap().force_full = true;
        vm.tick_count = 6;
        vm.send_views();
        drain(&rxs, &mut logs);

        parallel::set_test_view_threads(None);
        chunk_fanout::set_test_chunk_fanout(None);
        logs
    };

    let logs_1 = run(1);
    let logs_8 = run(8);
    assert_eq!(logs_1, logs_8, "ClientImagesWatch T=1 and T=8 wire streams must match byte-for-byte");
}

#[test]
fn early_observer_view_sheds_load_when_tick_budget_saturated() {
    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	tick_lag = 0.5
	view = "5x5"
	turf = /turf/floor
	mob = /mob/dead/observer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_shed.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let login = crate::net::Login {
        key: "ShedGhost".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "sg1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let c_ghost = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let m_ghost = vm.client_mob(c_ghost).unwrap();
    vm.relocate(m_ghost, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));

    vm.tick_count = 1;
    vm.send_views();
    vm.clients[&c_ghost].out.clear_test_views();

    // Under saturated tick load (target = 50ms, last_tick_ms = 45ms > 85%), early observer step sheds load.
    vm.tick_count = 2;
    vm.last_tick_ms = 45.0;
    vm.avg_tick_ms = 30.0;
    vm.relocate(m_ghost, Some(*vm.grid.get(&(9, 8, 1)).unwrap()));
    assert!(!vm.publish_observer_view(c_ghost, m_ghost, Some(4)));

    // Under high average tick load (avg_tick_ms = 40ms > 75%), early observer step also sheds load.
    vm.tick_count = 3;
    vm.last_tick_ms = 20.0;
    vm.avg_tick_ms = 40.0;
    assert!(!vm.publish_observer_view(c_ghost, m_ghost, Some(4)));

    // Once tick load recovers (last_tick_ms = 20ms, avg_tick_ms = 20ms), early observer step succeeds.
    vm.tick_count = 4;
    vm.last_tick_ms = 20.0;
    vm.avg_tick_ms = 20.0;
    assert!(vm.publish_observer_view(c_ghost, m_ghost, Some(4)));
}

#[test]
#[ignore = "release performance benchmark modeling Multi-Z Blueshift (34 clients, openspace vis_contents, lighting, images); run with cargo test --release -p dmrun --lib world::view::bench_multiz_blueshift_34_clients -- --ignored --nocapture"]
fn bench_multiz_blueshift_34_clients() {
    use std::time::{Duration, Instant};

    let run_scenario = |label: &str, threads: usize, with_particles_and_anim: bool, images_per_client: usize| {
        parallel::set_test_view_threads(Some(threads));
        chunk_fanout::set_test_chunk_fanout(Some(true));
        LOS_CACHE.with(|cell| *cell.borrow_mut() = LosCache::default());

        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("blueshift_bench.dme");
        std::fs::write(
            &dme,
            r##"
/world
	maxx = 128
	maxy = 128
	maxz = 4
	view = "19x15"
	turf = /turf/open/floor
	area = /area/station/hall
	mob = /mob/living/carbon/human
/area/station/hall
	name = "Deck Hallway"
/area/station/atrium
	name = "Multi-Z Atrium"
/turf/open/floor
	name = "steel floor"
	icon = 'icons/turf/floors.dmi'
	icon_state = "floor"
	var/atom/movable/lighting_object/lighting_object
/turf/closed/wall
	name = "reinforced wall"
	icon = 'icons/turf/walls.dmi'
	icon_state = "rwall"
	opacity = 1
	density = 1
/turf/open/space/openspace
	name = "open space"
	icon = 'icons/turf/space.dmi'
	icon_state = "openspace"
	var/atom/movable/lighting_object/lighting_object
/atom/movable/lighting_object
	icon = 'icons/effects/lighting.dmi'
	icon_state = "light"
	plane = 15
	layer = 10
/obj/machinery/door
	name = "airlock"
	icon = 'icons/obj/doors.dmi'
	icon_state = "closed"
	opacity = 1
	density = 1
/obj/machinery/console
	name = "console"
	icon = 'icons/obj/machines.dmi'
	icon_state = "console_on"
	var/light_on = 1
	var/light_power = 1.5
	var/light_range = 4
	var/light_color = "#66ccff"
/obj/machinery/lamp
	name = "light tube"
	icon = 'icons/obj/lighting.dmi'
	icon_state = "tube1"
	pixel_y = 24
	var/light_on = 1
	var/light_power = 2
	var/light_range = 6
	var/light_color = "#fff4dd"
/obj/structure/pipe
	name = "pipe"
	icon = 'icons/obj/pipes.dmi'
	icon_state = "pipe"
	invisibility = 100
/obj/effect/abstract_marker
	name = "marker"
	invisibility = 101
/obj/structure/sign
	name = "sign"
	icon = 'icons/obj/decals.dmi'
	icon_state = "sign"
	pixel_y = -32
/obj/item/flashlight
	name = "flashlight"
	icon = 'icons/obj/lighting.dmi'
	icon_state = "flashlight"
	var/light_on = 1
	var/light_power = 2
	var/light_range = 5
	var/light_system = 3
	var/light_angle = 70
	var/light_color = "#ffffff"
/obj/hud_btn
	name = "HUD"
	icon = 'icons/mob/screen.dmi'
	icon_state = "btn"
/obj/plane_master
	appearance_flags = 128
	plane = 15
	render_target = "*lighting"
/mob/living/carbon/human
	name = "Crewmember"
	icon = 'icons/mob/human.dmi'
	icon_state = "body"
	glide_size = 8
	plane = -2
	see_invisible = 25
/mob/dead/observer
	name = "Ghost"
	icon = 'icons/mob/mob.dmi'
	icon_state = "ghost"
	sight = 28
	see_invisible = 100
	invisibility = 60
/particles/smoke
	width = 32
	height = 32
	count = 16
	lifespan = 10
	icon = 'icons/effects/smoke.dmi'
	icon_state = "smoke"
"##,
        )
        .unwrap();

        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let openspace_ty = vm.find_type("/turf/open/space/openspace").unwrap();
        let wall_ty = vm.find_type("/turf/closed/wall").unwrap();
        let light_ty = vm.find_type("/atom/movable/lighting_object").unwrap();
        let door_ty = vm.find_type("/obj/machinery/door").unwrap();
        let console_ty = vm.find_type("/obj/machinery/console").unwrap();
        let lamp_ty = vm.find_type("/obj/machinery/lamp").unwrap();
        let pipe_ty = vm.find_type("/obj/structure/pipe").unwrap();
        let marker_ty = vm.find_type("/obj/effect/abstract_marker").unwrap();
        let sign_ty = vm.find_type("/obj/structure/sign").unwrap();
        let flashlight_ty = vm.find_type("/obj/item/flashlight").unwrap();
        let hud_ty = vm.find_type("/obj/hud_btn").unwrap();
        let pm_ty = vm.find_type("/obj/plane_master").unwrap();
        let human_ty = vm.find_type("/mob/living/carbon/human").unwrap();
        let ghost_ty = vm.find_type("/mob/dead/observer").unwrap();
        let image_ty = vm.find_type("/image").unwrap();
        let particles_ty = vm.find_type("/particles/smoke").unwrap();

        let mut doors = Vec::new();
        let mut consoles = Vec::new();
        let mut light_objs = Vec::new();
        let mut openspace_count = 0usize;

        // Populate 128x128x4 multi-Z map:
        // - Z1: station deck (rooms, walls, pipes, lamps, consoles, signs, doors)
        // - Z2..Z4: heavy openspace (~70-85% of turfs) chained via vis_contents += below
        // - Every turf in active station area gets a lighting_object with 20-float color matrix
        let mut color_template = Vec::with_capacity(20);
        for i in 0..20 {
            color_template.push(Value::Num(if i % 5 == 0 { 0.85 } else { 0.0 }));
        }

        for z in 1..=4 {
            for y in 1..=128 {
                for x in 1..=128 {
                    let is_wall = (x == 1 || y == 1 || x == 128 || y == 128)
                        || (z == 1 && ((x % 16 == 0 && y % 16 != 8) || (y % 16 == 0 && x % 16 != 8)))
                        || (z == 2 && x <= 48 && ((x % 16 == 0 && y % 16 != 8) || (y % 16 == 0 && x % 16 != 8)));
                    let is_openspace = !is_wall
                        && ((z == 2 && x > 48)
                            || (z == 3 && (x > 24 || y > 24))
                            || (z == 4 && (x > 16 || y > 16)));
                    let turf_id = if is_wall {
                        let old = *vm.grid.get(&(x, y, z)).unwrap();
                        let fresh = vm.instantiate(wall_ty).unwrap();
                        vm.replace_turf(old, fresh);
                        old
                    } else if is_openspace {
                        let old = *vm.grid.get(&(x, y, z)).unwrap();
                        openspace_count += 1;
                        let fresh = vm.instantiate(openspace_ty).unwrap();
                        vm.replace_turf(old, fresh);
                        old
                    } else {
                        *vm.grid.get(&(x, y, z)).unwrap()
                    };

                    if !is_wall {
                        // Attach lighting_object via vis_contents with 20-element color list.
                        let lo = vm.instantiate(light_ty).unwrap();
                        vm.gc_assign_own_sym(lo, sym::COLOR, Value::list(color_template.clone()));
                        let vc = vm.get_var(&Value::Ref(turf_id), "vis_contents").unwrap();
                        vm.call_value_method(vc.clone(), "Add", vec![Value::Ref(lo)]).unwrap();
                        if z <= 3 && (x % 7 == 0 && y % 7 == 0) {
                            light_objs.push(lo);
                        }
                        if is_openspace {
                            let below = *vm.grid.get(&(x, y, z - 1)).unwrap();
                            vm.call_value_method(vc, "Add", vec![Value::Ref(below)]).unwrap();
                        }
                    }

                    // Populate Z1 & Z2 station interiors with pipes, consoles, lamps, doors, signs, markers.
                    if z == 1 && !is_wall {
                        if (x + y) % 3 == 0 {
                            let p = vm.instantiate(pipe_ty).unwrap();
                            vm.relocate(p, Some(turf_id));
                        }
                        if x % 16 == 8 && y % 16 == 0 {
                            let d = vm.instantiate(door_ty).unwrap();
                            vm.relocate(d, Some(turf_id));
                            doors.push(d);
                        } else if x % 8 == 3 && y % 8 == 3 {
                            let c = vm.instantiate(console_ty).unwrap();
                            vm.relocate(c, Some(turf_id));
                            consoles.push(c);
                        } else if x % 8 == 5 && y % 8 == 5 {
                            let l = vm.instantiate(lamp_ty).unwrap();
                            vm.relocate(l, Some(turf_id));
                        } else if x % 12 == 2 && y % 12 == 2 {
                            let m = vm.instantiate(marker_ty).unwrap();
                            vm.relocate(m, Some(turf_id));
                        } else if x % 16 == 1 && y % 16 == 4 {
                            let s = vm.instantiate(sign_ty).unwrap();
                            vm.relocate(s, Some(turf_id));
                        }
                    } else if z == 2 && !is_wall && !is_openspace && x % 8 == 4 && y % 8 == 4 {
                        let c = vm.instantiate(console_ty).unwrap();
                        vm.relocate(c, Some(turf_id));
                        consoles.push(c);
                    }
                }
            }
        }

        // Optional: place particles and active animate() on Z1/Z2 consoles underneath visible openspace!
        if with_particles_and_anim {
            for (i, &c) in consoles.iter().step_by(7).take(16).enumerate() {
                if i % 2 == 0 {
                    let pt = vm.instantiate(particles_ty).unwrap();
                    vm.gc_assign_own_sym(c, sym::PARTICLES, Value::Ref(pt));
                } else {
                    vm.ext.animations.entry(c).or_default().push(crate::natives::AnimTrack {
                        start: 0.0,
                        loops: -1,
                        parallel: false,
                        steps: vec![crate::natives::AnimStep {
                            time: 10.0,
                            easing: 0,
                            vars: vec![("a", serde_json::json!(255.0), serde_json::json!(180.0))],
                        }],
                    });
                }
            }
        }

        // Connect 34 realistic clients across Z1..Z4 with varied see_invisible, overlays, HUD, and client.images.
        let num_clients = 34usize;
        let mut mobs = Vec::with_capacity(num_clients);
        let mut clients = Vec::with_capacity(num_clients);
        let mut all_mob_targets = Vec::with_capacity(num_clients + 60);

        // Spawn 60 extra NPC/simple mobs across Z1..Z3 as HUD image targets & moving crowd.
        for i in 0..60 {
            let npc = vm.instantiate(human_ty).unwrap();
            let z = 1 + (i as i32 % 3);
            let x = 20 + ((i as i32 * 13) % 88);
            let y = 20 + ((i as i32 * 19) % 88);
            if let Some(&t) = vm.grid.get(&(x, y, z)) {
                vm.relocate(npc, Some(t));
            }
            all_mob_targets.push(npc);
        }

        // Build shared pool of alt-HUD / overlay /image objects (e.g. medhud/sechud/diaghud/turf images).
        let mut shared_images = Vec::with_capacity(images_per_client);
        for i in 0..images_per_client {
            let img = vm.instantiate(image_ty).unwrap();
            vm.gc_assign_own_sym(img, sym::ICON, Value::cached_resource("icons/mob/hud.dmi"));
            vm.gc_assign_own_sym(img, sym::ICON_STATE, Value::str("hudhealth"));
            let loc = if i % 4 == 0 {
                all_mob_targets[i % all_mob_targets.len()]
            } else {
                let z = 1 + ((i as i32) % 4);
                let x = 1 + ((i as i32 * 17) % 126);
                let y = 1 + ((i as i32 * 31) % 126);
                *vm.grid.get(&(x, y, z)).unwrap()
            };
            vm.gc_assign_own_sym(img, sym::LOC, Value::Ref(loc));
            shared_images.push(Value::Ref(img));
        }

        // Place 34 players across Z1..Z4:
        // - Mix of living humans (see=0, 5, 15, 25) and ghosts (see=60, 100, sight=28).
        // - Overlap multiple players on the same Z2/Z3/Z4 openspace regions AND spread across map.
        let see_levels = [0.0f32, 5.0, 15.0, 25.0, 25.0, 25.0, 60.0, 100.0];
        let mut ghost_pairs = Vec::new();
        for i in 0..num_clients {
            let login = crate::net::Login {
                key: format!("BlueshiftP{i:02}"),
                locale: "en".into(),
                token: String::new(),
                cid: format!("c{i}"),
                address: "127.0.0.1".into(),
                view_delta: true,
            };
            let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
            let is_ghost = i % 5 == 4;
            let mob = if is_ghost {
                let g = vm.instantiate(ghost_ty).unwrap();
                vm.set_var(&Value::Ref(client), "mob", Value::Ref(g)).unwrap();
                g
            } else {
                vm.client_mob(client).unwrap()
            };
            let see = if is_ghost { if i % 2 == 0 { 60.0 } else { 100.0 } } else { see_levels[i % 6] };
            vm.gc_assign_own_sym(mob, sym::SEE_INVISIBLE, Value::Num(see));

            // Distribute across Z1(8), Z2(10), Z3(10), Z4(6) with realistic clustering over openspace atria.
            let (px, py, pz) = match i {
                0..=7 => (52 + (i as i32 % 4) * 6, 52 + (i as i32 / 4) * 8, 1),
                8..=17 => (52 + ((i - 8) as i32 % 5) * 6, 52 + ((i - 8) as i32 / 5) * 8, 2),
                18..=27 => (52 + ((i - 18) as i32 % 5) * 6, 52 + ((i - 18) as i32 / 5) * 8, 3),
                _ => (54 + ((i - 28) as i32 % 3) * 8, 54 + ((i - 28) as i32 / 3) * 8, 4),
            };
            vm.relocate(mob, vm.grid.get(&(px, py, pz)).copied());
            // Realistic 10 overlays per human + handheld flashlight.
            if !is_ghost {
                if let Ok(Value::List(ov)) = vm.get_var(&Value::Ref(mob), "overlays") {
                    let mut l = ov.borrow_mut();
                    for k in 0..10 {
                        l.items.push(Value::str(&format!("layer_{k}")));
                    }
                }
                let fl = vm.instantiate(flashlight_ty).unwrap();
                vm.relocate(fl, Some(mob));
            }
            // Realistic 18 HUD buttons + 2 plane masters.
            if let Ok(Value::List(screen)) = vm.get_var(&Value::Ref(client), "screen") {
                let mut l = screen.borrow_mut();
                for b in 0..18 {
                    let btn = vm.instantiate(hud_ty).unwrap();
                    vm.set_var(&Value::Ref(btn), "screen_loc", Value::str(&format!("{},1", b + 1))).unwrap();
                    l.items.push(Value::Ref(btn));
                }
                for _ in 0..2 {
                    let pm = vm.instantiate(pm_ty).unwrap();
                    l.items.push(Value::Ref(pm));
                }
            }
            // Populate client.images.
            if !shared_images.is_empty() {
                if let Ok(Value::List(imgs)) = vm.get_var(&Value::Ref(client), "images") {
                    imgs.borrow_mut().items.extend(shared_images.iter().cloned());
                }
            }
            if is_ghost {
                ghost_pairs.push((client, mob));
            }
            mobs.push(mob);
            clients.push(client);
        }

        let drain = |vm: &Vm| {
            for c in vm.clients.values() {
                c.out.clear_test_views();
            }
        };

        // Warmup 3 ticks (initial full frames + chunk union masks).
        for _ in 0..3 {
            vm.tick_count += 1;
            vm.time += 0.5;
            vm.send_views();
            drain(&vm);
        }

        // 1. Steady-state multi-Z (15 ticks, zero mutations).
        if let Some(vp) = vm.caches.view_pass.as_mut() {
            vp.chunks.stats = chunk_fanout::ChunkStats::default();
        }
        let steady_ticks = 15usize;
        let mut steady_samples = Vec::with_capacity(steady_ticks);
        for _ in 0..steady_ticks {
            vm.tick_count += 1;
            vm.time += 0.5;
            let t0 = Instant::now();
            vm.send_views();
            steady_samples.push(t0.elapsed());
            drain(&vm);
        }
        let steady_stats = vm.caches.view_pass.as_ref().unwrap().chunks.stats;

        // 2. Active multi-Z gameplay (25 ticks: 10 players moving incl. Z1 under openspace,
        //    8 lighting color list updates, 4 console icon_state flips, 2 door opacity toggles).
        if let Some(vp) = vm.caches.view_pass.as_mut() {
            vp.chunks.stats = chunk_fanout::ChunkStats::default();
        }
        let active_ticks = 25usize;
        let mut active_samples = Vec::with_capacity(active_ticks);
        for tick in 0..active_ticks {
            for m in 0..10 {
                let idx = (tick * 3 + m * 3) % num_clients;
                let mob = mobs[idx];
                if let Some((mx, my, mz)) = vm.coords(mob) {
                    let nx = if tick % 2 == 0 { (mx + 1).min(120) } else { (mx - 1).max(10) };
                    if let Some(&dest) = vm.grid.get(&(nx, my, mz)) {
                        vm.relocate(mob, Some(dest));
                        vm.gc_assign_own_sym(mob, sym::DIR, Value::Num(if tick % 2 == 0 { 4.0 } else { 8.0 }));
                    }
                }
            }
            for k in 0..8 {
                if let Some(&lo) = light_objs.get((tick * 5 + k * 7) % light_objs.len().max(1)) {
                    if let Some(Value::List(cl)) = vm.obj(lo).and_then(|o| o.vars.get_sym(sym::COLOR)).cloned() {
                        cl.borrow_mut().items[0] = Value::Num(0.7 + ((tick + k) % 4) as f32 * 0.08);
                    }
                }
            }
            for k in 0..4 {
                if let Some(&con) = consoles.get((tick * 3 + k * 5) % consoles.len().max(1)) {
                    let st = if (tick + k) % 2 == 0 { "console_alt" } else { "console_on" };
                    vm.gc_assign_own_sym(con, sym::ICON_STATE, Value::str(st));
                }
            }
            if !doors.is_empty() && tick % 3 == 0 {
                let d = doors[tick % doors.len()];
                let new_op = if (tick / 3) % 2 == 0 { 0.0 } else { 1.0 };
                let _ = vm.set_var(&Value::Ref(d), "opacity", Value::Num(new_op));
            }
            vm.tick_count += 1;
            vm.time += 0.5;
            let t0 = Instant::now();
            vm.send_views();
            active_samples.push(t0.elapsed());
            drain(&vm);
        }
        let active_stats = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
        let budget = vm.caches.view_pass.as_ref().unwrap().budget.clone();

        let summarize = |mut v: Vec<Duration>| -> (f64, f64, f64) {
            v.sort_unstable();
            let avg = v.iter().map(Duration::as_secs_f64).sum::<f64>() * 1e3 / v.len() as f64;
            let p50 = v[v.len() / 2].as_secs_f64() * 1e3;
            let max = v[v.len() - 1].as_secs_f64() * 1e3;
            (avg, p50, max)
        };
        let (s_avg, s_p50, s_max) = summarize(steady_samples);
        let (a_avg, a_p50, a_max) = summarize(active_samples);
        println!(
            "[{label} | T={threads} | openspace={openspace_count} | imgs/c={images_per_client} | pt_anim={with_particles_and_anim}]"
        );
        println!(
            "  STEADY : avg={s_avg:6.3} ms  p50={s_p50:6.3} ms  max={s_max:6.3} ms  (hits={} reval={} reb={} surg={})",
            steady_stats.in_pass_hits,
            steady_stats.cross_pass_revalidations,
            steady_stats.rebuilds,
            steady_stats.surgical_tile_reuses,
        );
        println!(
            "  ACTIVE : avg={a_avg:6.3} ms  p50={a_p50:6.3} ms  max={a_max:6.3} ms  (hits={} reval={} reb={} surg={} | bud_rows={} bud_mb={})",
            active_stats.in_pass_hits,
            active_stats.cross_pass_revalidations,
            active_stats.rebuilds,
            active_stats.surgical_tile_reuses,
            budget.rows.get(),
            budget.bytes.get() >> 20,
        );

        parallel::set_test_view_threads(None);
        chunk_fanout::set_test_chunk_fanout(None);
    };

    println!("\n================ MULTI-Z BLUESHIFT 34-CLIENT BENCHMARK ================");
    run_scenario("CleanMultiZ", 1, false, 1500);
    run_scenario("CleanMultiZ", 8, false, 1500);
    run_scenario("PartAnimMultiZ", 1, true, 1500);
    run_scenario("PartAnimMultiZ", 8, true, 1500);
}

#[test]
fn chunk_lights_and_perimeter_caches_stay_consistent_across_mutations_and_evictions() {
    let src = r##"
/world
	maxx = 48
	maxy = 48
	maxz = 1
	view = 4
	turf = /turf/floor
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	var/light_on = 1
	var/light_power = 2
	var/light_range = 5
	var/light_color = "#ff8844"
/obj/flashlight
	icon = 't.dmi'
	icon_state = "flash"
	var/light_on = 1
	var/light_power = 3
	var/light_range = 6
	var/light_color = "#44ccff"
	var/light_system = 3
	var/light_angle = 90
/obj/wallsign
	icon = 't.dmi'
	icon_state = "sign"
	pixel_y = -32
/mob/viewer
	icon = 't.dmi'
	icon_state = "human"
	dir = 2
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("chunk_lights_perim.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let lamp_ty = vm.find_type("/obj/lamp").unwrap();
    let flash_ty = vm.find_type("/obj/flashlight").unwrap();
    let sign_ty = vm.find_type("/obj/wallsign").unwrap();

    let lamp = vm.create(lamp_ty, Vec::new(), Value::Null).unwrap();
    let lamp_turf = *vm.grid.get(&(16, 16, 1)).unwrap();
    vm.relocate(lamp, Some(lamp_turf));

    let carrier_mob = vm.create(vm.find_type("/mob/viewer").unwrap(), Vec::new(), Value::Null).unwrap();
    vm.relocate(carrier_mob, Some(*vm.grid.get(&(17, 16, 1)).unwrap()));
    let flash = vm.create(flash_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(flash, Some(carrier_mob));

    // Perimeter sign sits at (15, 21) = 1 tile north of viewer's top edge (y=20) when viewer is at (15, 16) with view=4.
    // Its pixel_y = -32 projects onto visible tile (15, 20).
    let sign = vm.create(sign_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(sign, Some(*vm.grid.get(&(15, 21, 1)).unwrap()));

    let login = crate::net::Login {
        key: "LightPerimViewer".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(*vm.grid.get(&(15, 16, 1)).unwrap()));

    let expect_lights = |vm: &Vm, c: ObjId| -> Vec<dmrun_protocol::binary_view::VisibleLight> {
        vm.clients[&c]
            .last_snapshot
            .as_ref()
            .unwrap()
            .ext2
            .as_ref()
            .unwrap()
            .visible_lights
            .clone()
    };
    let has_atom = |vm: &Vm, c: ObjId, id: ObjId| -> bool {
        vm.clients[&c].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&id)
    };

    // Step 1: Initial view across chunk boundary (cx=0 & cx=1, cy=0 & cy=1).
    vm.send_views();
    let l1 = expect_lights(&vm, client);
    assert_eq!(l1.len(), 2, "expected both lamp and mob-carried directional flashlight");
    assert!(l1.iter().any(|l| (l.r, l.g, l.b) == (0xff, 0x88, 0x44) && l.cone_half_deg == 180));
    assert!(l1.iter().any(|l| (l.r, l.g, l.b) == (0x44, 0xcc, 0xff) && l.cone_half_deg < 180));
    assert!(has_atom(&vm, client, sign), "shifted perimeter wallsign must be visible on initial pass");

    // Step 2: Mutate lamp light_color, light_power, light_range -> chunk_light_rev invalidates cached VisibleLight.
    vm.clients[&client].out.clear_test_views();
    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_COLOR, Value::str("#112233")).unwrap();
    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_POWER, Value::Num(4.0)).unwrap();
    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_RANGE, Value::Num(7.0)).unwrap();
    vm.send_views();
    let l2 = expect_lights(&vm, client);
    let lamp_l2 = l2.iter().find(|l| l.cone_half_deg == 180).expect("lamp light");
    assert_eq!((lamp_l2.r, lamp_l2.g, lamp_l2.b), (0x11, 0x22, 0x33));
    assert!((lamp_l2.bulb_r - 4.0).abs() < 1e-4);
    assert!((lamp_l2.radius_px - 7.0 * 32.0).abs() < 1e-3);

    // Step 3: Surgical visual mutation on lamp (`pixel_x`) & mob rotation (`dir`) + viewer step!
    // Must update cached light coordinates and flashlight beam direction even without light_rev bump.
    vm.clients[&client].out.clear_test_views();
    vm.set_var_sym(&Value::Ref(lamp), sym::PIXEL_X, Value::Num(8.0)).unwrap();
    vm.set_var_sym(&Value::Ref(carrier_mob), sym::DIR, Value::Num(4.0)).unwrap(); // EAST
    vm.relocate(mob, Some(*vm.grid.get(&(16, 16, 1)).unwrap())); // step east: sign at (15, 21) still projects onto (15, 20)
    vm.send_views();
    let l3 = expect_lights(&vm, client);
    let lamp_l3 = l3.iter().find(|l| l.cone_half_deg == 180).expect("lamp after pixel_x");
    let flash_l3 = l3.iter().find(|l| l.cone_half_deg < 180).expect("flashlight after dir");
    assert!((lamp_l3.x_px - ((16.0 - 0.5) * 32.0 + 8.0)).abs() < 1e-3);
    assert_eq!(flash_l3.dir_deg, byond_dir_to_deg(4));
    assert!(has_atom(&vm, client, sign), "perimeter sign must stay visible after moving 1 tile east");

    // Step 4: Turn off lamp (`light_on = 0`) and toggle turf opacity under lamp (`opacity = 1 -> 0`).
    vm.clients[&client].out.clear_test_views();
    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_ON, Value::Num(0.0)).unwrap();
    vm.send_views();
    let l4 = expect_lights(&vm, client);
    assert_eq!(l4.len(), 1, "lamp turned off must vanish from cached chunk lights");

    vm.clients[&client].out.clear_test_views();
    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_ON, Value::Num(1.0)).unwrap();
    vm.set_var(&Value::Ref(lamp_turf), "opacity", Value::Num(1.0)).unwrap();
    vm.send_views();
    let l4_opaque = expect_lights(&vm, client);
    assert!(
        !l4_opaque.iter().any(|l| l.cone_half_deg == 180),
        "lamp embedded inside opaque wall turf must be suppressed dynamically"
    );

    vm.clients[&client].out.clear_test_views();
    vm.set_var(&Value::Ref(lamp_turf), "opacity", Value::Num(0.0)).unwrap();
    vm.send_views();
    let l4_clear = expect_lights(&vm, client);
    assert!(
        l4_clear.iter().any(|l| l.cone_half_deg == 180),
        "lamp must reappear immediately when turf opacity clears"
    );

    // Step 5: Shift perimeter sign `pixel_y` back to 0 (no longer projects onto viewport) -> must disappear!
    vm.clients[&client].out.clear_test_views();
    vm.set_var_sym(&Value::Ref(sign), sym::PIXEL_Y, Value::Num(0.0)).unwrap();
    vm.send_views();
    assert!(!has_atom(&vm, client, sign), "unshifted perimeter sign must disappear");

    // Shift it back to -32 -> must reappear immediately!
    vm.clients[&client].out.clear_test_views();
    vm.set_var_sym(&Value::Ref(sign), sym::PIXEL_Y, Value::Num(-32.0)).unwrap();
    vm.send_views();
    assert!(has_atom(&vm, client, sign), "re-shifted perimeter sign must reappear");

    // Step 6A: Idle-chunk retention — teleport viewer far away to (42, 42) for 1 pass (chunks
    // (0..=1, 0..=1) stay idle-retained!), mutate lamp + flashlight + sign while idle, then
    // teleport back to (15, 16) and verify 100% fresh consistency!
    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(42, 42, 1)).unwrap()));
    vm.send_views();
    assert!(expect_lights(&vm, client).is_empty());
    assert!(!has_atom(&vm, client, sign));

    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_COLOR, Value::str("#00ff99")).unwrap();
    vm.relocate(flash, None); // carrier drops flashlight while chunk is idle-retained
    let sign2 = vm.create(sign_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(sign2, Some(*vm.grid.get(&(14, 21, 1)).unwrap()));
    vm.relocate(sign, None); // remove old sign while idle-retained

    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(15, 16, 1)).unwrap()));
    vm.send_views();
    let l6 = expect_lights(&vm, client);
    assert_eq!(l6.len(), 1, "dropped flashlight must stay gone after idle-retained chunk return");
    assert_eq!((l6[0].r, l6[0].g, l6[0].b), (0x00, 0xff, 0x99));
    assert!(!has_atom(&vm, client, sign), "removed perimeter sign must stay gone after idle return");
    assert!(has_atom(&vm, client, sign2), "newly placed perimeter sign must appear after idle return");

    // Step 6B: Hard eviction — teleport away again, evict all idle chunks via TTL=0, mutate
    // lamp + sign2 while genuinely evicted, then return and verify cold rebuild consistency!
    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(42, 42, 1)).unwrap()));
    vm.send_views();
    {
        let pass = vm.caches.view_pass.as_mut().unwrap();
        let budget = pass.budget.clone();
        pass.chunks.evict_idle_for_test(
            &budget,
            0,
            chunk_fanout::SOFT_MAX_CHUNKS,
            chunk_fanout::SOFT_MAX_BUDGET_BYTES,
        );
    }
    vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_COLOR, Value::str("#aa33ff")).unwrap();
    vm.relocate(sign2, None);

    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(15, 16, 1)).unwrap()));
    vm.send_views();
    let l6b = expect_lights(&vm, client);
    assert_eq!(l6b.len(), 1);
    assert_eq!((l6b[0].r, l6b[0].g, l6b[0].b), (0xaa, 0x33, 0xff));
    assert!(!has_atom(&vm, client, sign2), "removed sign2 must stay gone after full chunk eviction");
}

#[test]
fn chunk_fanout_idle_retention_reuses_reentered_chunks_and_evicts_by_ttl_and_budget() {
    let src = r##"
/world
	maxx = 80
	maxy = 80
	maxz = 1
	view = 4
	turf = /turf/floor
	mob = /mob/walker
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/crate
	icon = 't.dmi'
	icon_state = "crate"
/mob/walker
	icon = 't.dmi'
	icon_state = "human"
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("idle_chunk_retention.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();
    chunk_fanout::set_test_chunk_fanout(Some(true));

    let crate_ty = vm.find_type("/obj/crate").unwrap();
    let crate_a = vm.create(crate_ty, Vec::new(), Value::Null).unwrap();
    vm.relocate(crate_a, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));

    let login = crate::net::Login {
        key: "IdleRetentionWalker".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let mob = vm.client_mob(client).unwrap();

    // 1. Warm room A at (14, 8) with view=4 (x=10..=18, y=4..=12) -> populates chunk (0, 0)
    //    (contains the walking mob) AND clean adjacent chunk (1, 0) (contains only static turfs).
    vm.relocate(mob, Some(*vm.grid.get(&(14, 8, 1)).unwrap()));
    vm.send_views();
    assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 2);

    // 2. Walk to room B at (40, 40) -> chunk (2, 2) active, chunks (0, 0) & (1, 0) retained idle for 10 ticks!
    vm.relocate(mob, Some(*vm.grid.get(&(40, 40, 1)).unwrap()));
    for _ in 0..10 {
        vm.clients[&client].out.clear_test_views();
        vm.send_views();
    }
    assert_eq!(
        vm.caches.view_pass.as_ref().unwrap().chunks.len(),
        3,
        "chunks (0,0) & (1,0) must stay idle-retained across 10 untouched passes"
    );

    // 3. Return to room A at (14, 8):
    //    - Clean chunk (1, 0) must hit `cross_pass_revalidations` with 0 rebuilds!
    //    - Chunk (0, 0) (where the returning mob landed on 1 tile) must surgically patch ONLY
    //      that 1 tile and reuse all other ~62 clean tiles (`surgical_tile_reuses`)!
    let stats_before_return = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(14, 8, 1)).unwrap()));
    vm.send_views();
    let stats_after_return = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(
        stats_after_return.cross_pass_revalidations > stats_before_return.cross_pass_revalidations,
        "returning to idle-retained clean chunk (1,0) must revalidate cross-pass without rebuilding"
    );
    assert_eq!(
        stats_after_return.rebuilds,
        stats_before_return.rebuilds + 1,
        "only the 1 chunk where the returning mob landed may surgically patch (clean chunk must have 0 rebuilds)"
    );
    assert!(
        stats_after_return.surgical_tile_reuses >= stats_before_return.surgical_tile_reuses + 50,
        "returning mob chunk must surgically reuse untouched tiles instead of cold-rebuilding"
    );

    // 4. Visit room C at (72, 72) (chunk (4, 4)) so we now have 4 chunks:
    //    oldest idle = (2, 2), newer idle = (0, 0) & (1, 0), active = (4, 4).
    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(72, 72, 1)).unwrap()));
    vm.send_views();
    assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 4);

    // 5. Soft chunk-count cap eviction: enforce soft_max_chunks = 3 -> oldest idle chunk (2, 2)
    //    is evicted, active chunk (4, 4) and newer idle chunks (0, 0) & (1, 0) remain!
    {
        let pass = vm.caches.view_pass.as_mut().unwrap();
        let budget = pass.budget.clone();
        pass.chunks.evict_idle_for_test(
            &budget,
            chunk_fanout::IDLE_CHUNK_TTL_PASSES,
            3,
            chunk_fanout::SOFT_MAX_BUDGET_BYTES,
        );
        assert_eq!(pass.chunks.len(), 3, "soft_max_chunks=3 must evict oldest idle chunk only");
    }

    // Verify active chunk (4, 4) survived soft_max_chunks eviction (0 rebuilds on next view).
    let reb_before_active = vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds;
    vm.clients[&client].out.clear_test_views();
    vm.send_views();
    assert_eq!(
        vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds,
        reb_before_active,
        "active chunk (4,4) must survive soft_max_chunks eviction"
    );

    // 6. Soft byte-budget pressure eviction: soft_max_bytes = 1 (and even soft_max_chunks = 0)
    //    must evict remaining idle chunks (0, 0) & (1, 0) while NEVER evicting active chunk (4, 4)!
    assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 3);
    {
        let pass = vm.caches.view_pass.as_mut().unwrap();
        let budget = pass.budget.clone();
        assert!(budget.bytes.get() > 1);
        pass.chunks.evict_idle_for_test(&budget, chunk_fanout::IDLE_CHUNK_TTL_PASSES, 0, 1);
        assert_eq!(
            pass.chunks.len(),
            1,
            "budget/count pressure must evict all idle chunks while never evicting active current-pass chunks"
        );
    }
    let reb_after_pressure = vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds;
    vm.clients[&client].out.clear_test_views();
    vm.send_views();
    assert_eq!(
        vm.caches.view_pass.as_ref().unwrap().chunks.stats.rebuilds,
        reb_after_pressure,
        "active chunk (4,4) must remain cached with 0 rebuilds after budget pressure"
    );

    // 7. Real TTL expiry: warm (8, 8), move to (40, 40), advance IDLE_CHUNK_TTL_PASSES + 1
    //    real passes -> idle chunk (0, 0) expires while active chunk (2, 2) stays!
    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));
    vm.send_views();
    vm.clients[&client].out.clear_test_views();
    vm.relocate(mob, Some(*vm.grid.get(&(40, 40, 1)).unwrap()));
    vm.send_views();
    assert!(vm.caches.view_pass.as_ref().unwrap().chunks.len() >= 2);
    for _ in 0..=chunk_fanout::IDLE_CHUNK_TTL_PASSES {
        vm.clients[&client].out.clear_test_views();
        vm.send_views();
    }
    assert_eq!(
        vm.caches.view_pass.as_ref().unwrap().chunks.len(),
        1,
        "idle chunk must expire once idle age exceeds IDLE_CHUNK_TTL_PASSES while active chunk stays"
    );

    chunk_fanout::set_test_chunk_fanout(None);
}

#[cfg(test)]
struct TestEarlyInputViewsGuard;

#[cfg(test)]
impl TestEarlyInputViewsGuard {
    fn set(enabled: bool) -> Self {
        set_test_early_input_views_enabled(Some(enabled));
        Self
    }
}

#[cfg(test)]
impl Drop for TestEarlyInputViewsGuard {
    fn drop(&mut self) {
        set_test_early_input_views_enabled(None);
    }
}

#[test]
fn early_input_view_flushes_observer_in_scheduled_task_before_slow_task_and_delivers_later_delta() {
    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 4
	tick_lag = 0.5
	turf = /turf/floor
	mob = /mob/dead/observer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/prop
	icon = 't.dmi'
	icon_state = "prop_a"
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
	see_invisible = 100
/mob/dead/observer/Login()
	..()
	loc = locate(5, 5, 1)
/proc/schedule_move_then_slow(client/C, obj/prop/P, mutate_prop, run_slow)
	// Task 1 (e.g. SSinput keyLoop): moves the observer on the next tick.
	spawn(0)
		C.mob.Move(get_step(C.mob, EAST), EAST)
		if(!run_slow)
			C << "solo_task_done"
	// Task 2 (e.g. slower SSair/SSmachinery): runs AFTER Task 1 in the SAME tick.
	if(run_slow)
		spawn(0)
			C << (mutate_prop ? "slow_task_mutated" : "slow_task_unchanged")
			if(mutate_prop)
				P.icon_state = "prop_b"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_sched_obs.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let prop = vm.instantiate(vm.find_type("/obj/prop").unwrap()).unwrap();
    vm.relocate(prop, Some(*vm.grid.get(&(7, 5, 1)).unwrap()));

    let (tx, rx) = std::sync::mpsc::channel();
    let login = crate::net::Login {
        key: "SchedGhost".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "sg_sched".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));

    let drain_events = |rx: &std::sync::mpsc::Receiver<String>| -> Vec<serde_json::Value> {
        rx.try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| matches!(m["t"].as_str(), Some("view" | "view_delta" | "msg")))
            .collect()
    };

    // Tick 1: establish initial snapshot at (5, 5).
    vm.tick_start = Instant::now();
    vm.tick();
    let init = drain_events(&rx);
    assert_eq!(init.iter().filter(|m| m["t"] == "view").count(), 1);

    // Tick 2: Task 1 moves observer (5,5)->(6,5), then Task 2 runs in the SAME tick,
    // emits "slow_task_mutated", and mutates `prop` to "prop_b".
    // Early view MUST arrive BEFORE "slow_task_mutated", AND end-of-tick `send_views()`
    // MUST emit a clean delta containing "prop_b" AFTER "slow_task_mutated"!
    vm.call_proc(
        Value::Global,
        "schedule_move_then_slow",
        vec![
            (None, Value::Ref(client)),
            (None, Value::Ref(prop)),
            (None, Value::Num(1.0)),
            (None, Value::Num(1.0)),
        ],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    let evs = drain_events(&rx);
    assert_eq!(
        evs.len(),
        3,
        "expected [early_view, slow_task_mutated_msg, eot_prop_delta], got: {evs:?}"
    );
    assert!(matches!(evs[0]["t"].as_str(), Some("view" | "view_delta")));
    assert_eq!((evs[0]["cx"].as_i64(), evs[0]["cy"].as_i64()), (Some(6), Some(5)));
    assert_eq!(evs[1]["t"], "msg");
    assert!(evs[1]["text"].as_str().unwrap_or("").contains("slow_task_mutated"));
    assert_eq!(evs[2]["t"], "view_delta");
    assert!(
        evs[2].to_string().contains("prop_b"),
        "end-of-tick delta must contain the mid-tick prop mutation: {}",
        evs[2]
    );

    // Tick 3: Task 1 moves observer (6,5)->(7,5), then Task 2 runs WITHOUT changing the scene.
    // Early view MUST arrive BEFORE "slow_task_unchanged", and end-of-tick MUST emit ZERO duplicates!
    vm.call_proc(
        Value::Global,
        "schedule_move_then_slow",
        vec![
            (None, Value::Ref(client)),
            (None, Value::Ref(prop)),
            (None, Value::Num(0.0)),
            (None, Value::Num(1.0)),
        ],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    let evs = drain_events(&rx);
    assert_eq!(
        evs.len(),
        2,
        "expected [early_view, slow_task_unchanged_msg] with ZERO trailing duplicate view, got: {evs:?}"
    );
    assert!(matches!(evs[0]["t"].as_str(), Some("view" | "view_delta")));
    assert_eq!((evs[0]["cx"].as_i64(), evs[0]["cy"].as_i64()), (Some(7), Some(5)));
    assert_eq!(evs[1]["t"], "msg");
    assert!(evs[1]["text"].as_str().unwrap_or("").contains("slow_task_unchanged"));

    // Tick 4: Task 1 is the ONLY due task (no subsequent slow task queued).
    // Early flush must be skipped (zero wasted work) and regular end-of-tick sends the view!
    vm.call_proc(
        Value::Global,
        "schedule_move_then_slow",
        vec![
            (None, Value::Ref(client)),
            (None, Value::Ref(prop)),
            (None, Value::Num(0.0)),
            (None, Value::Num(0.0)),
        ],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    let evs = drain_events(&rx);
    assert_eq!(
        evs.len(),
        2,
        "expected [solo_task_done_msg, eot_view] when no other task follows, got: {evs:?}"
    );
    assert_eq!(evs[0]["t"], "msg");
    assert!(evs[0]["text"].as_str().unwrap_or("").contains("solo_task_done"));
    assert!(matches!(evs[1]["t"].as_str(), Some("view" | "view_delta")));
    assert_eq!((evs[1]["cx"].as_i64(), evs[1]["cy"].as_i64()), (Some(8), Some(5)));
}

#[test]
fn early_input_view_flushes_master_waitfor_false_ssinput_before_ssair() {
    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 4
	tick_lag = 0.5
	turf = /turf/floor
	mob = /mob/crew
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/prop
	icon = 't.dmi'
	icon_state = "prop_a"
/mob/crew
	icon = 't.dmi'
	icon_state = "crew"
/mob/crew/Login()
	..()
	loc = locate(5, 5, 1)
/proc/ss_input_ignite(client/C)
	set waitfor = FALSE
	C.mob.Move(get_step(C.mob, EAST), EAST)
/proc/ss_air_ignite(client/C, obj/prop/P)
	set waitfor = FALSE
	C << "ssair_ran"
	P.icon_state = "prop_b"
/proc/start_master_tick(client/C, obj/prop/P)
	spawn(0)
		ss_input_ignite(C)
		ss_air_ignite(C, P)
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_master_waitfor.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let prop = vm.instantiate(vm.find_type("/obj/prop").unwrap()).unwrap();
    vm.relocate(prop, Some(*vm.grid.get(&(7, 5, 1)).unwrap()));

    let (tx, rx) = std::sync::mpsc::channel();
    let login = crate::net::Login {
        key: "MasterCrew".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "mc1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));

    let drain_events = |rx: &std::sync::mpsc::Receiver<String>| -> Vec<serde_json::Value> {
        rx.try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| matches!(m["t"].as_str(), Some("view" | "view_delta" | "msg")))
            .collect()
    };

    vm.tick_start = Instant::now();
    vm.tick();
    drain_events(&rx);

    vm.call_proc(
        Value::Global,
        "start_master_tick",
        vec![(None, Value::Ref(client)), (None, Value::Ref(prop))],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    let evs = drain_events(&rx);
    assert_eq!(
        evs.len(),
        3,
        "Master waitfor=FALSE SSinput must flush BEFORE SSair runs and end-of-tick must send SSair's delta: {evs:?}"
    );
    assert!(matches!(evs[0]["t"].as_str(), Some("view" | "view_delta")));
    assert_eq!((evs[0]["cx"].as_i64(), evs[0]["cy"].as_i64()), (Some(6), Some(5)));
    assert_eq!(evs[1]["t"], "msg");
    assert!(evs[1]["text"].as_str().unwrap_or("").contains("ssair_ran"));
    assert_eq!(evs[2]["t"], "view_delta");
    assert!(evs[2].to_string().contains("prop_b"));
}

#[test]
fn early_input_view_deduplicates_with_legacy_observer_hooks() {
    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 4
	tick_lag = 0.5
	turf = /turf/floor
	mob = /mob/dead/observer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/dead/observer
	icon = 't.dmi'
	icon_state = "ghost"
	sight = 28
/mob/dead/observer/Login()
	..()
	loc = locate(5, 5, 1)
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_dedup.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let login = crate::net::Login {
        key: "DedupGhost".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "dg1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let mob = vm.client_mob(client).unwrap();

    // Tick 1: warm snapshot.
    vm.tick_start = Instant::now();
    vm.tick();
    vm.clients[&client].out.clear_test_views();
    vm.clients.get_mut(&client).unwrap().input_observer_view_cost = Some(Duration::from_micros(50));

    // Tick 2: Legacy `publish_observer_view` runs FIRST -> generic `publish_early_client_view`
    // must deduplicate cleanly and emit ZERO extra packets!
    let seq_before_t2 = vm.clients[&client].binary_seq;
    vm.relocate(mob, Some(*vm.grid.get(&(6, 5, 1)).unwrap()));
    assert!(vm.publish_observer_view(client, mob, Some(4)));
    assert_eq!(vm.clients[&client].binary_seq, seq_before_t2 + 1);
    vm.clients[&client].out.clear_test_views();
    // Even if eye moves again on the same tick, generic early flush is deduplicated.
    vm.relocate(mob, Some(*vm.grid.get(&(7, 5, 1)).unwrap()));
    assert!(!vm.publish_early_client_view(client));
    assert_eq!(vm.clients[&client].binary_seq, seq_before_t2 + 1);
    // Regular tick finishes Tick 2 and publishes the second move at (7, 5).
    vm.tick_start = Instant::now();
    vm.tick();
    vm.clients[&client].out.clear_test_views();
    assert_eq!(vm.clients[&client].binary_seq, seq_before_t2 + 2);

    // Tick 3: Generic Path A (`handle_input` `t:"move"`) runs FIRST -> legacy
    // `publish_observer_view` (both `Some(dir)` step and `None` input-observer pass)
    // must deduplicate cleanly and end-of-tick must emit ZERO duplicates!
    let seq_before_t3 = vm.clients[&client].binary_seq;
    vm.tick_start = Instant::now();
    vm.handle_input(client, r#"{"t":"move","dir":4}"#);
    assert_eq!(vm.coords(mob), Some((8, 5, 1)));
    assert_eq!(
        vm.clients[&client].binary_seq,
        seq_before_t3 + 1,
        "generic Path A must flush once"
    );
    vm.clients[&client].out.clear_test_views();
    assert!(!vm.publish_observer_view(client, mob, Some(4)));
    assert!(!vm.publish_observer_view(client, mob, None));
    assert_eq!(vm.clients[&client].binary_seq, seq_before_t3 + 1);
    vm.tick();
    assert_eq!(
        vm.clients[&client].binary_seq,
        seq_before_t3 + 1,
        "end-of-tick must emit zero duplicate frames after generic flush"
    );
}

#[test]
fn early_input_view_opt_out_disables_generic_flush() {
    assert!(!crate::settings::parse_early_input_views_enabled(Some("0")));
    let _guard = TestEarlyInputViewsGuard::set(false);

    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 4
	tick_lag = 0.5
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob
	icon = 't.dmi'
	icon_state = "crew"
/mob/Login()
	..()
	loc = locate(5, 5, 1)
/proc/schedule_move_and_slow(client/C)
	spawn(0)
		C.mob.Move(get_step(C.mob, EAST), EAST)
	spawn(0)
		C << "slow_task_marker"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_opt_out.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let login = crate::net::Login {
        key: "OptOut".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "oo1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));

    let drain_events = |rx: &std::sync::mpsc::Receiver<String>| -> Vec<serde_json::Value> {
        rx.try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| matches!(m["t"].as_str(), Some("view" | "view_delta" | "msg")))
            .collect()
    };

    // Tick 1: initial view.
    vm.tick_start = Instant::now();
    vm.tick();
    drain_events(&rx);

    // Path A disabled: `handle_input` `t:"move"` emits ZERO early view packets.
    vm.tick_start = Instant::now();
    vm.handle_input(client, r#"{"t":"move","dir":4}"#);
    assert!(
        drain_events(&rx).is_empty(),
        "DMRUN_EARLY_INPUT_VIEW=0 must disable direct input early flush"
    );
    vm.tick();
    let eot = drain_events(&rx);
    assert_eq!(eot.len(), 1);
    assert_eq!((eot[0]["cx"].as_i64(), eot[0]["cy"].as_i64()), (Some(6), Some(5)));

    // Path B disabled: slow task message arrives BEFORE the regular end-of-tick view.
    vm.call_proc(
        Value::Global,
        "schedule_move_and_slow",
        vec![(None, Value::Ref(client))],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    let evs = drain_events(&rx);
    assert_eq!(evs.len(), 2, "expected [slow_task_marker, eot_view], got: {evs:?}");
    assert_eq!(evs[0]["t"], "msg");
    assert!(evs[0]["text"].as_str().unwrap_or("").contains("slow_task_marker"));
    assert!(matches!(evs[1]["t"].as_str(), Some("view" | "view_delta")));
    assert_eq!((evs[1]["cx"].as_i64(), evs[1]["cy"].as_i64()), (Some(7), Some(5)));
}

#[test]
fn early_input_view_sheds_load_caps_crowd_and_preserves_peer_caches() {
    let src = r#"
/world
	maxx = 40
	maxy = 40
	maxz = 1
	view = 3
	tick_lag = 0.5
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob
	icon = 't.dmi'
	icon_state = "crew"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_crowd.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let mut clients = Vec::new();
    for i in 0..12 {
        let login = crate::net::Login {
            key: format!("Crowd{i}"),
            locale: "en".into(),
            token: String::new(),
            cid: format!("c{i}"),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let c = vm.connect(&login, crate::net::WsOut::test_browser_full());
        let m = vm.client_mob(c).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(6 + (i % 4) * 8, 6 + (i / 4) * 8, 1)).unwrap()));
        clients.push((c, m));
    }

    // Warm caches for all 12 clients.
    vm.tick_count = 1;
    vm.send_views();
    for (c, _) in &clients {
        vm.clients[c].out.clear_test_views();
    }
    let chunks_warm = vm.caches.view_pass.as_ref().unwrap().chunks.len();
    assert!(chunks_warm >= 2);

    // Saturated tick load sheds early flush completely.
    vm.tick_count = 2;
    vm.last_tick_ms = 45.0; // > 85% of 50ms
    vm.avg_tick_ms = 20.0;
    let (c0, m0) = clients[0];
    vm.relocate(m0, Some(*vm.grid.get(&(7, 6, 1)).unwrap()));
    assert!(!vm.publish_early_client_view(c0));

    // Recovered load: move all 12 clients on the same tick; at most 8 may flush early,
    // peer chunk caches must stay intact, and end-of-tick delivers every remaining client.
    vm.tick_count = 3;
    vm.last_tick_ms = 10.0;
    vm.avg_tick_ms = 10.0;
    let mut early_grants = 0usize;
    let mut seqs_before = Vec::with_capacity(clients.len());
    for &(c, m) in &clients {
        seqs_before.push(vm.clients[&c].binary_seq);
        let (x, y, z) = vm.coords(m).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(x + 1, y, z)).unwrap()));
        if vm.publish_early_client_view(c) {
            early_grants += 1;
        }
    }
    assert!(early_grants >= 1 && early_grants <= 8, "expected 1..=8 early grants, got {early_grants}");
    assert!(
        vm.caches.view_pass.as_ref().unwrap().chunks.len() >= chunks_warm,
        "early subpasses must preserve peer chunk caches"
    );
    for (c, _) in &clients {
        vm.clients[c].out.clear_test_views();
    }
    vm.send_views();
    for (&(c, _), seq_before) in clients.iter().zip(seqs_before) {
        assert_eq!(
            vm.clients[&c].binary_seq,
            seq_before + 1,
            "every moved client must receive exactly 1 total update across early + end-of-tick"
        );
    }
}

#[test]
fn early_input_view_batches_throttles_and_dedups_end_of_tick() {
    let src = r#"
/world
	maxx = 40
	maxy = 20
	maxz = 1
	view = 4
	tick_lag = 0.5
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/prop
	icon = 't.dmi'
	icon_state = "prop_a"
/mob
	icon = 't.dmi'
	icon_state = "crew"
/proc/ssinput_move_all(list/clients)
	set waitfor = FALSE
	for(var/client/C in clients)
		C.mob.Move(get_step(C.mob, EAST), EAST)
/proc/ssair_nop(list/clients)
	set waitfor = FALSE
	for(var/client/C in clients)
		C << "ssair_nop"
/proc/ssair_mutate(list/clients, obj/prop/P)
	set waitfor = FALSE
	P.icon_state = "prop_b"
	for(var/client/C in clients)
		C << "ssair_mutated"
/proc/run_master_nop(list/clients)
	spawn(0)
		ssinput_move_all(clients)
		ssair_nop(clients)
/proc/run_master_mutate(list/clients, obj/prop/P)
	spawn(0)
		ssinput_move_all(clients)
		ssair_mutate(clients, P)
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("early_batch.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let prop = vm.instantiate(vm.find_type("/obj/prop").unwrap()).unwrap();
    vm.relocate(prop, Some(*vm.grid.get(&(8, 10, 1)).unwrap()));

    let mut clients = Vec::new();
    let mut rxs = Vec::new();
    for i in 0..3 {
        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: format!("BatchCrew{i}"),
            locale: "en".into(),
            token: String::new(),
            cid: format!("bc{i}"),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let c = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let m = vm.client_mob(c).unwrap();
        vm.relocate(m, Some(*vm.grid.get(&(6, 8 + i * 2, 1)).unwrap()));
        clients.push(c);
        rxs.push(rx);
    }
    let client_list = Value::list(clients.iter().copied().map(Value::Ref).collect());
    let drain = |rx: &std::sync::mpsc::Receiver<String>| -> Vec<serde_json::Value> {
        rx.try_iter()
            .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|m| matches!(m["t"].as_str(), Some("view" | "view_delta" | "msg")))
            .collect()
    };

    // Warm snapshot on Tick 1.
    vm.tick_start = Instant::now();
    vm.tick();
    for rx in &rxs {
        drain(rx);
    }

    // 1. Batched early flush + end-of-tick deduplication when post-SSinput scene is unchanged:
    //    All 3 moved clients flush in ONE single `chunks.pass` epoch (NOT 3), BEFORE `ssair_nop`,
    //    and end-of-tick skips redundant re-encoding via `try_skip_early_flushed_client`!
    let pass_before = vm.caches.view_pass.as_ref().unwrap().chunks.pass();
    let dedup_before = TEST_EARLY_DEDUP_SKIPS.with(std::cell::Cell::get);
    vm.call_proc(
        Value::Global,
        "run_master_nop",
        vec![(None, client_list.clone())],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    let pass_after = vm.caches.view_pass.as_ref().unwrap().chunks.pass();
    let dedup_after = TEST_EARLY_DEDUP_SKIPS.with(std::cell::Cell::get);
    // Exactly 1 early batch subpass + 1 regular end-of-tick pass = +2 (NOT +4!).
    assert_eq!(
        pass_after - pass_before,
        2,
        "3 moved clients must share ONE batched early subpass (+1) plus end-of-tick (+1), got +{}",
        pass_after - pass_before
    );
    assert!(
        dedup_after >= dedup_before + 3,
        "all 3 unchanged early-flushed clients must skip redundant end-of-tick encoding (skips={})",
        dedup_after - dedup_before
    );
    for (i, rx) in rxs.iter().enumerate() {
        let evs = drain(rx);
        assert_eq!(evs.len(), 2, "client {i}: expected [early_view, ssair_nop] with NO duplicate eot view, got {evs:?}");
        assert!(matches!(evs[0]["t"].as_str(), Some("view" | "view_delta")));
        assert_eq!(evs[1]["t"], "msg");
    }

    // 2. Genuine post-SSinput delta (`ssair_mutate` changes visible prop `icon_state`):
    //    Early flush runs BEFORE `ssair_mutate`, AND end-of-tick MUST NOT skip — it delivers `prop_b`!
    vm.call_proc(
        Value::Global,
        "run_master_mutate",
        vec![(None, client_list.clone()), (None, Value::Ref(prop))],
        Value::Null,
    )
    .unwrap();
    vm.tick_start = Instant::now();
    vm.tick();
    for (i, rx) in rxs.iter().enumerate() {
        let evs = drain(rx);
        assert_eq!(evs.len(), 3, "client {i}: expected [early_view, ssair_mutated, eot_delta], got {evs:?}");
        assert!(matches!(evs[0]["t"].as_str(), Some("view" | "view_delta")));
        assert_eq!(evs[1]["t"], "msg");
        assert_eq!(evs[2]["t"], "view_delta");
        assert!(evs[2].to_string().contains("prop_b"));
    }

    // 3. Throttling aligned with `input_observer_allowance()`:
    //    `avg_map_ms > target_ms * 0.15` OR `avg_tick_ms > target_ms * 0.55` sheds early flush.
    vm.last_tick_ms = 10.0;
    vm.avg_tick_ms = 10.0;
    vm.avg_map_ms = 10.0; // > 15% of 50ms (= 7.5ms)
    assert!(vm.early_input_view_allowance().is_zero());
    vm.avg_map_ms = 2.0;
    vm.avg_tick_ms = 30.0; // > 55% of 50ms (= 27.5ms)
    assert!(vm.early_input_view_allowance().is_zero());
    vm.avg_tick_ms = 20.0; // <= 55% and avg_map_ms <= 15%
    assert!(!vm.early_input_view_allowance().is_zero());
}

#[test]
fn chunk_fanout_in_place_expansion_preserves_witnesses_lights_and_perim_shifts() {
    let src = r#"
/world
	maxx = 32
	maxy = 32
	maxz = 1
	view = 3
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/turf/wall
	icon = 't.dmi'
	icon_state = "wall"
	opacity = 1
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	light_range = 3
	light_power = 2
/obj/wallmount
	icon = 't.dmi'
	icon_state = "poster"
	pixel_y = 24
/mob
	icon = 't.dmi'
	icon_state = "crew"
/world/New()
	..()
	// Walled chunk (cx=0, cy=0 -> tiles 1..=16): vertical wall at x=8 with doorway at y=5.
	for(var/y = 1 to 16)
		if(y != 5)
			new /turf/wall(locate(8, y, 1))
	new /obj/lamp(locate(5, 5, 1))
	new /obj/wallmount(locate(6, 5, 1))
	new /obj/lamp(locate(10, 5, 1))
/mob/Login()
	..()
	loc = locate(5, 5, 1)
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("chunk_expand.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let login = crate::net::Login {
        key: "Expander".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "ex1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
    let mob = vm.client_mob(client).unwrap();

    // Tick 1 at (5, 5): populates only tiles 2..=8 inside walled chunk (0, 0).
    vm.tick_count = 1;
    vm.send_views();
    let _ = rx.try_iter().count();
    let stats_t1 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert_eq!(stats_t1.in_place_expansions, 0);

    // Tick 2 at (6, 5): reveals x=9 inside the SAME walled chunk (0, 0) -> triggers in-place expansion!
    vm.tick_count = 2;
    vm.relocate(mob, Some(*vm.grid.get(&(6, 5, 1)).unwrap()));
    vm.send_views();
    let msg_fanout = rx
        .try_iter()
        .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .find(|m| matches!(m["t"].as_str(), Some("view" | "view_delta")))
        .expect("fanout view message");
    let stats_t2 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(
        stats_t2.in_place_expansions >= 1,
        "walled chunk tile expansion must happen in-place without swap_remove + full rebuild: {stats_t2:?}"
    );
    assert!(
        stats_t2.surgical_tile_reuses > stats_t1.surgical_tile_reuses,
        "clean tiles inside expanded chunk must be reused surgically: {stats_t1:?} -> {stats_t2:?}"
    );

    // Tick 3 at (7, 5): reveals x=10 (including second lamp) -> expands in-place again AND
    // matches legacy non-fanout byte-for-byte!
    vm.tick_count = 3;
    vm.relocate(mob, Some(*vm.grid.get(&(7, 5, 1)).unwrap()));
    vm.send_views();
    let stats_t3 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
    assert!(stats_t3.in_place_expansions > stats_t2.in_place_expansions);
    let _ = msg_fanout;

    // Compare full frame against legacy non-fanout to guarantee exact parity.
    vm.clients.get_mut(&client).unwrap().force_full = true;
    vm.tick_count = 4;
    vm.send_views();
    let full_fanout: String = rx
        .try_iter()
        .find(|s| s.contains("\"t\":\"view\""))
        .expect("fanout full frame");

    chunk_fanout::set_test_chunk_fanout(Some(false));
    vm.clients.get_mut(&client).unwrap().force_full = true;
    vm.tick_count = 5;
    vm.send_views();
    chunk_fanout::set_test_chunk_fanout(None);
    let full_legacy: String = rx
        .try_iter()
        .find(|s| s.contains("\"t\":\"view\""))
        .expect("legacy full frame");
    assert_eq!(
        full_fanout, full_legacy,
        "in-place expanded chunk must produce byte-for-byte identical wire output to legacy"
    );
}

#[test]
fn pose_only_row_fast_path_reuses_pose_base_and_invalidates_on_bytecode_visual_edits() {
    // Hard layout invariants (Obj 80 B, Value 16 B, ObjPage::slots offset 0).
    assert_eq!(std::mem::size_of::<crate::interp::Obj>(), 80);
    assert_eq!(std::mem::size_of::<crate::value::Value>(), 16);

    let src = r#"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 4
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/obj/item/crate
	icon = 't.dmi'
	icon_state = "crate"
/obj/vis_badge
	icon = 't.dmi'
	icon_state = "badge"
	vis_flags = 4
/mob/walker
	icon = 't.dmi'
	icon_state = "crew"
	glide_size = 8
/mob/walker/New()
	..()
	var/mutable_appearance/hat = new()
	hat.icon = 't.dmi'
	hat.icon_state = "hat"
	overlays += hat
/mob/walker/proc/set_injured()
	icon_state = "injured"
/mob/walker/proc/step_pose(sx, sy, d, gs)
	step_x = sx
	step_y = sy
	dir = d
	glide_size = gs
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("pose_fast.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.vm_enabled = true;
    vm.boot(&[]).unwrap();

    let walker = vm.instantiate(vm.find_type("/mob/walker").unwrap()).unwrap();
    vm.relocate(walker, Some(*vm.grid.get(&(6, 5, 1)).unwrap()));
    let crate_obj = vm.instantiate(vm.find_type("/obj/item/crate").unwrap()).unwrap();
    vm.relocate(crate_obj, Some(*vm.grid.get(&(7, 5, 1)).unwrap()));
    let vis_mob = vm.instantiate(vm.find_type("/mob/walker").unwrap()).unwrap();
    vm.relocate(vis_mob, Some(*vm.grid.get(&(6, 6, 1)).unwrap()));
    let badge = vm.instantiate(vm.find_type("/obj/vis_badge").unwrap()).unwrap();
    let vc = vm.get_var(&Value::Ref(vis_mob), "vis_contents").unwrap();
    vm.call_value_method(vc, "Add", vec![Value::Ref(badge)]).unwrap();

    let login = crate::net::Login {
        key: "PoseWatcher".into(),
        locale: "en".into(),
        token: String::new(),
        cid: "pw1".into(),
        address: "127.0.0.1".into(),
        view_delta: true,
    };
    let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
    let eye_mob = vm.client_mob(client).unwrap();
    vm.relocate(eye_mob, Some(*vm.grid.get(&(5, 5, 1)).unwrap()));

    // Tick 1: warm rows & arm POSE_CHAIN_BIT.
    vm.tick_count = 1;
    vm.send_views();
    vm.clients[&client].out.clear_test_views();
    assert!(vm.obj(walker).unwrap().vars.pose_chain_intact());
    assert!(vm.pose_base_rev.contains_key(&walker));
    let walker_row_t1 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == walker)
        .unwrap()
        .clone();

    let crate_row_t1 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == crate_obj)
        .unwrap()
        .clone();

    // Tick 2: Pose-only mutation via compiled DM bytecode (`step_x`, `step_y`, `dir`, `glide_size`)
    // plus tile crossing (`relocate`) on crate_obj (surface:true)!
    let hits_before = rows::POSE_FAST_HITS.with(std::cell::Cell::get);
    vm.call_proc(
        Value::Ref(walker),
        "step_pose",
        vec![
            (None, Value::Num(8.0)),
            (None, Value::Num(4.0)),
            (None, Value::Num(4.0)),
            (None, Value::Num(12.0)),
        ],
        Value::Null,
    )
    .unwrap();
    vm.relocate(crate_obj, Some(*vm.grid.get(&(7, 6, 1)).unwrap()));
    assert!(vm.obj(walker).unwrap().vars.pose_chain_intact());
    assert!(vm.obj(crate_obj).unwrap().vars.pose_chain_intact());

    vm.tick_count = 2;
    vm.send_views();
    vm.clients[&client].out.clear_test_views();
    let hits_after = rows::POSE_FAST_HITS.with(std::cell::Cell::get);
    assert!(
        hits_after >= hits_before + 2,
        "expected pose-only fast path hits on walker + crate_obj, got +{}",
        hits_after - hits_before
    );
    let walker_row_t2 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == walker)
        .unwrap()
        .clone();
    let crate_row_t2 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == crate_obj)
        .unwrap()
        .clone();
    assert!(
        std::sync::Arc::ptr_eq(&walker_row_t1.wire.pose_base, &walker_row_t2.wire.pose_base),
        "pose-only update must preserve shared pose_base Arc"
    );
    assert!(
        std::sync::Arc::ptr_eq(&crate_row_t1.wire.app_cache, &crate_row_t2.wire.app_cache),
        "tile-crossing relocate without dir/step change must reuse app_cache Arc verbatim"
    );
    let ptr_eq_before = rows::POSE_DELTA_PTR_EQ_HITS.with(std::cell::Cell::get);
    let wp = walker_row_t1.wire.pose_delta(&walker_row_t2.wire).expect("walker pose_delta");
    assert_eq!((wp.sx, wp.sy, wp.dir), (8, 4, 4));
    let cp = crate_row_t1.wire.pose_delta(&crate_row_t2.wire).expect("crate pose_delta");
    assert_eq!((cp.x, cp.y), (7, 6));
    let ptr_eq_after = rows::POSE_DELTA_PTR_EQ_HITS.with(std::cell::Cell::get);
    assert_eq!(
        ptr_eq_after - ptr_eq_before,
        2,
        "WireRow::pose_delta must resolve both walker and crate via O(1) Arc::ptr_eq"
    );

    // Tick 3: GLIDE_SIZE-only change keeps `app_cache` identical (`Arc::ptr_eq`) too!
    vm.gc_assign_own_sym(walker, sym::GLIDE_SIZE, Value::Num(16.0));
    vm.tick_count = 3;
    vm.send_views();
    vm.clients[&client].out.clear_test_views();
    let walker_row_t3 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == walker)
        .unwrap()
        .clone();
    assert!(
        std::sync::Arc::ptr_eq(&walker_row_t2.wire.app_cache, &walker_row_t3.wire.app_cache),
        "GLIDE_SIZE-only mutation must reuse app_cache Arc verbatim"
    );

    // Tick 4: Non-pose visual edit (`icon_state = "injured"`) via COMPILED BYTECODE (`vm_exec.rs`)
    // MUST clear `POSE_CHAIN_BIT` and emit the new icon_state!
    vm.call_proc(Value::Ref(walker), "set_injured", vec![], Value::Null)
        .unwrap();
    assert!(
        !vm.obj(walker).unwrap().vars.pose_chain_intact(),
        "bytecode non-pose visual write must clear POSE_CHAIN_BIT!"
    );
    // Also change `dir` on `vis_mob` (which has `vis_contents` inheriting dir) -> must update child `"d"`!
    vm.gc_assign_own_sym(vis_mob, sym::DIR, Value::Num(8.0));
    vm.tick_count = 4;
    vm.send_views();
    let walker_row_t4 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == walker)
        .unwrap()
        .clone();
    assert!(
        walker_row_t4.json.contains("\"s\":\"injured\""),
        "walker row must reflect bytecode icon_state edit: {}",
        walker_row_t4.json
    );
    assert!(
        !std::sync::Arc::ptr_eq(&walker_row_t3.wire.pose_base, &walker_row_t4.wire.pose_base),
        "non-pose visual edit must allocate a fresh pose_base Arc"
    );
    let vis_row_t4 = vm.clients[&client]
        .last_snapshot
        .as_ref()
        .unwrap()
        .atoms
        .order
        .iter()
        .find(|r| r.id == vis_mob)
        .unwrap()
        .clone();
    // Child badge inherits `dir = 8` via VIS_INHERIT_DIR.
    assert!(
        vis_row_t4.json.contains("\"s\":\"badge\",\"d\":8"),
        "vis_contents child with VIS_INHERIT_DIR must receive updated dir=8: {}",
        vis_row_t4.json
    );
}

#[test]
fn los_cache_results_validates_per_viewport_without_global_wipe() {
    let src = r#"
/world
	maxx = 60
	maxy = 60
	maxz = 1
	turf = /turf/floor
/turf/floor
	icon = 't.dmi'
	opacity = 0
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("los_vp.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    // Populate `LOS_CACHE.results` for two distant viewports: Room A at (8, 8) and Room B at (50, 50).
    let area = QueryBox { west: 4, east: 4, south: 4, north: 4 };
    let seen_a1 = vm.line_of_sight(8, 8, 1, area);
    let seen_b1 = vm.line_of_sight(50, 50, 1, area);
    let w = 9usize;
    assert!(seen_b1[4 * w + 6], "tile (52, 50) initially visible from (50, 50)");

    // Mutate opacity inside Room B at (51, 50), bumping global `vm.opacity_rev`.
    let wall_turf = *vm.grid.get(&(51, 50, 1)).unwrap();
    vm.set_var_sym(&Value::Ref(wall_turf), sym::OPACITY, Value::Num(1.0))
        .unwrap();

    // Room A's viewport opacity hash is unchanged: `LOS_CACHE.results` MUST return the exact
    // same `Rc<[bool]>` without wiping or recomputing!
    let seen_a2 = vm.line_of_sight(8, 8, 1, area);
    assert!(
        Rc::ptr_eq(&seen_a1, &seen_a2),
        "distant opacity bump must NOT wipe or recompute unaffected LOS_CACHE.results entry"
    );

    // Room B's viewport changed: `LOS_CACHE.results` MUST recompute and occlude (52, 50) behind (51, 50)!
    let seen_b2 = vm.line_of_sight(50, 50, 1, area);
    assert!(!Rc::ptr_eq(&seen_b1, &seen_b2));
    assert!(seen_b2[4 * w + 5], "wall itself at (51, 50) is visible");
    assert!(!seen_b2[4 * w + 6], "tile (52, 50) behind opaque (51, 50) must be occluded");

    // Toggle an unrelated tile inside Room B's chunk on and off so `vp_rev` changes while
    // `clear` stays identical to `seen_b2`: fallback `clear` memcmp must reuse `seen_b2`!
    let dummy_turf = *vm.grid.get(&(50, 50, 1)).unwrap();
    vm.set_var_sym(&Value::Ref(dummy_turf), sym::OPACITY, Value::Num(1.0))
        .unwrap();
    vm.set_var_sym(&Value::Ref(dummy_turf), sym::OPACITY, Value::Num(0.0))
        .unwrap();
    let seen_b3 = vm.line_of_sight(50, 50, 1, area);
    assert!(
        Rc::ptr_eq(&seen_b2, &seen_b3),
        "no-op opacity toggle with identical clear grid must reuse cached LOS_CACHE.results via clear equality"
    );
}

#[test]
fn los_all_clear_fast_path_matches_even_odd_and_empty_boxes_and_ext2_reuses_arc_on_unrelated_move() {
    let src = r##"
/world
	maxx = 25
	maxy = 25
	maxz = 1
	turf = /turf/floor
	mob = /mob/watcher
/atom
	var/light_range = 0
	var/light_power = 1
	var/light_on = 1
	var/light_system = 0
	var/light_angle = 0
	var/light_color = "#ffffff"
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
	opacity = 0
/mob/watcher
	icon = 't.dmi'
	icon_state = "mob"
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	light_range = 4
	light_power = 2
	light_on = 1
	light_color = "#ffeeaa"
/obj/crate
	icon = 't.dmi'
	icon_state = "crate"
"##;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("view_fast_paths.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    // 1. All-clear LOS fast path for odd symmetric, zero, empty, and asymmetric even QueryBoxes.
    let sym4 = vm.line_of_sight(12, 12, 1, QueryBox::around(4, 4));
    assert_eq!(sym4.len(), 9 * 9);
    assert!(sym4.iter().all(|&v| v));

    let zero = vm.line_of_sight(12, 12, 1, QueryBox::around(0, 0));
    assert_eq!(&*zero, &[true]);

    let empty = vm.line_of_sight(12, 12, 1, QueryBox::sized(0, 0));
    assert_eq!(&*empty, &[false]);

    // Even "2x2": west=1, east=0, south=1, north=0 -> 3x3 grid with only x in 0..=1, y in 0..=1 visible.
    let even = vm.line_of_sight(12, 12, 1, QueryBox::sized(2, 2));
    assert_eq!(
        &*even,
        &[
            true, true, false,
            true, true, false,
            false, false, false,
        ]
    );

    // 2. ext2 zero-alloc unchanged fast path: moving an unlit crate in view sets `same_atoms = false`,
    // yet `snap.ext2` must keep the exact same `Arc` pointer without reallocating BitMask or lights.
    let out = crate::net::WsOut::test_browser_ext2();
    let client = vm.connect(
        &crate::net::Login {
            key: "Ext2Fast".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: String::new(),
            view_delta: true,
        },
        out,
    );
    let mob = vm.client_mob(client).expect("mob");
    vm.relocate(mob, Some(*vm.grid.get(&(12, 12, 1)).unwrap()));

    let lamp = vm.create(vm.find_type("/obj/lamp").unwrap(), Vec::new(), Value::Null).unwrap();
    vm.relocate(lamp, Some(*vm.grid.get(&(13, 12, 1)).unwrap()));
    let crate_obj = vm.create(vm.find_type("/obj/crate").unwrap(), Vec::new(), Value::Null).unwrap();
    vm.relocate(crate_obj, Some(*vm.grid.get(&(11, 12, 1)).unwrap()));

    vm.tick_count = 1;
    vm.clients[&client].out.clear_test_views();
    vm.send_views();
    let ext1 = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().expect("ext2 built");
    assert_eq!(ext1.visible_lights.len(), 1);

    // Move unlit crate inside viewport -> `same_atoms == false`, but opacity & lights unchanged -> exact Arc reuse!
    vm.relocate(crate_obj, Some(*vm.grid.get(&(10, 12, 1)).unwrap()));
    vm.tick_count = 2;
    vm.clients[&client].out.clear_test_views();
    vm.send_views();
    let ext2 = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().expect("ext2 reused");
    assert!(
        std::sync::Arc::ptr_eq(&ext1, &ext2),
        "moving an unlit atom must reuse snap.ext2 Arc without rebuilding BitMask or lights"
    );

    // Moving the lamp itself MUST rebuild ext2 with the new light position!
    vm.relocate(lamp, Some(*vm.grid.get(&(14, 12, 1)).unwrap()));
    vm.tick_count = 3;
    vm.clients[&client].out.clear_test_views();
    vm.send_views();
    let ext3 = vm.clients[&client].last_snapshot.as_ref().unwrap().ext2.clone().expect("ext2 updated");
    assert!(!std::sync::Arc::ptr_eq(&ext2, &ext3));
    assert_ne!(ext2.visible_lights[0].x_px, ext3.visible_lights[0].x_px);
}

#[test]
fn hud_watch_fast_skips_with_dead_refs_and_screen_images_and_invalidates_cleanly() {
    let src = r#"
/world
	maxx = 16
	maxy = 16
	maxz = 1
	view = "7x7"
	turf = /turf/floor
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/obj/hud_root
	icon = 't.dmi'
	icon_state = "hud"
	screen_loc = "1,1"
/obj/hud_secret
	icon = 't.dmi'
	icon_state = "secret"
	screen_loc = "2,1"
	invisibility = 50
/obj/hud_child
	icon = 't.dmi'
	icon_state = "child"
/image/hud_mark
	icon = 't.dmi'
	icon_state = "mark1"
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("hud_watch_fast.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let client = vm.connect(
        &crate::net::Login {
            key: "HudWatchTest".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: "hw_1".into(),
            view_delta: true,
        },
        crate::net::WsOut::from_channel(tx),
    );
    let mob = vm.client_mob(client).unwrap();
    vm.relocate(mob, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));

    let hud_root = vm.instantiate(vm.find_type("/obj/hud_root").unwrap()).unwrap();
    let hud_secret = vm.instantiate(vm.find_type("/obj/hud_secret").unwrap()).unwrap();
    let hud_dead = vm.instantiate(vm.find_type("/obj/hud_root").unwrap()).unwrap();
    let hud_holder = vm.instantiate(vm.find_type("/obj/hud_child").unwrap()).unwrap();
    let hud_child = vm.instantiate(vm.find_type("/obj/hud_child").unwrap()).unwrap();
    // Pre-attach hud_child under hud_holder (not yet on client.screen) so hud_child has vis_locs
    // and lands in `unattached_screen_images`.
    let holder_vc = vm.get_var(&Value::Ref(hud_holder), "vis_contents").unwrap();
    vm.call_value_method(holder_vc, "Add", vec![Value::Ref(hud_child)]).unwrap();
    let scr = vm.get_var(&Value::Ref(client), "screen").unwrap();
    vm.call_value_method(scr.clone(), "Add", vec![Value::Ref(hud_root)])
        .unwrap();
    // Put a turf carrying hud_secret (invisibility=50) into hud_root.vis_contents
    // so hud_root's see_range narrows to `..50.0` (camera/minimap HUD pattern).
    let cam_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
    vm.relocate(hud_secret, Some(cam_turf));
    let root_vc = vm.get_var(&Value::Ref(hud_root), "vis_contents").unwrap();
    vm.call_value_method(root_vc.clone(), "Add", vec![Value::Ref(cam_turf)]).unwrap();
    vm.delete(hud_dead).unwrap();
    if let Value::List(list) = scr {
        list.borrow_mut().items.push(Value::Ref(hud_dead));
    }

    let img_attached = vm.instantiate(vm.find_type("/image/hud_mark").unwrap()).unwrap();
    vm.gc_assign_own_sym(img_attached, sym::LOC, Value::Ref(hud_root));
    let img_unattached = vm.instantiate(vm.find_type("/image/hud_mark").unwrap()).unwrap();
    vm.gc_assign_own_sym(img_unattached, sym::LOC, Value::Ref(hud_child));
    let imgs = vm.get_var(&Value::Ref(client), "images").unwrap();
    vm.call_value_method(imgs, "Add", vec![Value::Ref(img_attached), Value::Ref(img_unattached)])
        .unwrap();

    let drain_views = |rx: &std::sync::mpsc::Receiver<String>| -> Vec<String> {
        rx.try_iter().filter(|m| m.contains("\"t\":\"view")).collect()
    };

    // Tick 1: initial view installs HudWatch (including dead_refs + screen_has_images + unattached_screen_images)
    vm.tick_count = 1;
    for _ in rx.try_iter() {}
    vm.send_views();
    let t1 = drain_views(&rx);
    assert_eq!(t1.len(), 1);
    assert!(!t1[0].contains("\"secret\""), "invisible vis_contents child must be hidden at see_invisible=0");
    {
        let snap = vm.clients[&client].last_snapshot.as_ref().unwrap();
        assert!(snap.screen_has_images);
        let w = snap.hud_valid.borrow();
        let watch = w.as_ref().expect("HudWatch must install with dead_refs and screen images");
        assert_eq!(watch.dead_refs, vec![hud_dead]);
        assert!(watch.screen_has_images);
        assert_eq!(watch.unattached_screen_images, vec![(img_unattached, hud_child)]);
        assert_eq!(watch.see_max_excl, 50.0);
    }

    // Tick 2: stationary tick hits HudWatch fast-skip (zero views sent, watch preserved!)
    vm.tick_count = 2;
    vm.send_views();
    assert_eq!(drain_views(&rx).len(), 0, "stationary tick must fast-skip");
    assert!(vm.clients[&client].last_snapshot.as_ref().unwrap().screen_has_images);

    // Tick 3: mutate attached screen image's icon_state -> invalidates HudWatch and sends delta!
    vm.gc_assign_own_sym(img_attached, sym::ICON_STATE, Value::str("mark2"));
    vm.tick_count = 3;
    vm.send_views();
    let t3 = drain_views(&rx);
    assert_eq!(t3.len(), 1);
    assert!(t3[0].contains("mark2"), "attached screen image update must invalidate HudWatch");

    // Tick 4: attach hud_holder to hud_root.vis_contents (2-hop chain hud_root -> hud_holder -> hud_child)!
    vm.call_value_method(root_vc, "Add", vec![Value::Ref(hud_holder)]).unwrap();
    vm.tick_count = 4;
    vm.send_views();
    let t4 = drain_views(&rx);
    assert_eq!(t4.len(), 1);
    assert!(
        vm.clients[&client].last_snapshot.as_ref().unwrap().screen.index.contains_key(&img_unattached),
        "newly vis_contents-attached screen image must appear in screen"
    );

    // Tick 5: raise mob.see_invisible to 60 -> crosses hud_secret's invisibility=50 see_range!
    vm.gc_assign_own_sym(mob, sym::SEE_INVISIBLE, Value::Num(60.0));
    vm.tick_count = 5;
    vm.send_views();
    let t5 = drain_views(&rx);
    assert_eq!(t5.len(), 1);
    assert!(
        t5[0].contains("\"secret\""),
        "raising see_invisible past hud_secret invisibility must invalidate HudWatch and reveal secret vis_contents"
    );
}

#[test]
fn cached_client_los_and_perim_direct_cache_stay_consistent_across_opacity_and_shift_changes() {
    let src = r#"
/world
	maxx = 40
	maxy = 40
	maxz = 1
	view = "7x7"
	turf = /turf/floor
	mob = /mob/viewer
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
	opacity = 0
/mob/viewer
	icon = 't.dmi'
	icon_state = "mob"
/obj/poster
	icon = 't.dmi'
	icon_state = "poster"
	pixel_y = -32
/obj/door
	icon = 't.dmi'
	icon_state = "door"
	opacity = 0
"#;
    let dir = tempfile::tempdir().unwrap();
    let dme = dir.path().join("los_perim_cache.dme");
    std::fs::write(&dme, src).unwrap();
    let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
    let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
    vm.headless = true;
    vm.boot(&[]).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let client = vm.connect(
        &crate::net::Login {
            key: "PerimLosSs14".into(),
            locale: "en".into(),
            address: "127.0.0.1".into(),
            token: String::new(),
            cid: "pl_1".into(),
            view_delta: true,
        },
        crate::net::WsOut::from_ss14(tx, true),
    );
    let mob = vm.client_mob(client).unwrap();
    // Viewport for 7x7 around (10, 10) is x in 7..=13, y in 7..=13.
    // Top perimeter turf is y = 14 -> poster at (10, 14) with pixel_y = -32 shifts visually to (10, 13)!
    vm.relocate(mob, Some(*vm.grid.get(&(10, 10, 1)).unwrap()));
    let poster = vm.instantiate(vm.find_type("/obj/poster").unwrap()).unwrap();
    vm.relocate(poster, Some(*vm.grid.get(&(10, 14, 1)).unwrap()));
    let door = vm.instantiate(vm.find_type("/obj/door").unwrap()).unwrap();
    vm.relocate(door, Some(*vm.grid.get(&(10, 12, 1)).unwrap()));

    let drain_ss14_views = |rx: &std::sync::mpsc::Receiver<crate::net::WsPayload>| -> usize {
        rx.try_iter()
            .filter(|p| matches!(p, crate::net::WsPayload::Ss14View(_)))
            .count()
    };

    // Tick 1: poster is visible via Step 2 perim direct cache, CachedClientLos populated
    vm.tick_count = 1;
    for _ in rx.try_iter() {}
    vm.send_views();
    assert_eq!(drain_ss14_views(&rx), 1);
    assert!(vm.clients[&client].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&poster));
    assert!(vm.clients[&client].last_snapshot.as_ref().unwrap().cached_los.is_some());

    // Tick 2: bump opacity far away at (35, 35, 1) -> distant opacity change must reuse CachedClientLos & skip!
    let far_turf = *vm.grid.get(&(35, 35, 1)).unwrap();
    vm.set_var_sym(&Value::Ref(far_turf), sym::OPACITY, Value::Num(1.0)).unwrap();
    vm.tick_count = 2;
    vm.send_views();
    assert_eq!(drain_ss14_views(&rx), 0, "distant opacity change + Step 2 perim hit must keep same_atoms=true and skip");

    // Tick 3: close obstructing door at (10, 12) (opacity=1) -> hides poster at (10, 14) behind it!
    vm.set_var_sym(&Value::Ref(door), sym::OPACITY, Value::Num(1.0)).unwrap();
    vm.tick_count = 3;
    vm.send_views();
    assert_eq!(drain_ss14_views(&rx), 1);
    assert!(
        !vm.clients[&client].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&poster),
        "closing opaque door must invalidate CachedClientLos and occlude perimeter poster"
    );

    // Tick 4: open door (opacity=0) -> poster reappears!
    vm.set_var_sym(&Value::Ref(door), sym::OPACITY, Value::Num(0.0)).unwrap();
    vm.tick_count = 4;
    vm.send_views();
    assert_eq!(drain_ss14_views(&rx), 1);
    assert!(vm.clients[&client].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&poster));

    // Tick 5: clear poster's pixel_y -> 0 -> perim_objs rev invalidates and poster leaves view!
    vm.gc_assign_own_sym(poster, sym::PIXEL_Y, Value::Num(0.0));
    vm.tick_count = 5;
    vm.send_views();
    assert_eq!(drain_ss14_views(&rx), 1);
    assert!(
        !vm.clients[&client].last_snapshot.as_ref().unwrap().atoms.index.contains_key(&poster),
        "clearing pixel_y on perimeter obj must invalidate perim_objs cache"
    );
}
