//! 16×16 spatial chunk zero-copy fan-out cache (`ChunkFanoutCache`).
//!
//! Partitions each Z-level into `16×16` tile chunks keyed by `(z, cx, cy, locale, icon_size)`
//! with exact `[see_min, see_max_excl)` visibility-interval sharing so living crew (`see=0..45`)
//! and ghosts (`see=60/100`) share identical `Rc<ChunkPayload>`s whenever no invisible atom
//! splits their sight range.
//!
//! Each `ChunkEntry` keeps per-tile `TileWitness` slots and deduplicated `chunk_areas` so:
//! - Cross-pass validation runs completely read-only (safe to fan out across Rayon workers
//!   in Pre-Phase alongside LOS and client image filtering) and outputs an exact per-tile
//!   `dirty_mask: [u16; 16]`.
//! - When 1–3 tiles mutate in a 256-tile multi-Z openspace chunk, `patch_dirty_tiles()`
//!   updates ONLY those dirty tiles in place and splices bulk clean `Handle` runs into a
//!   new `ChunkPayload` with zero witness copying, zero `dedup_*` sorting, and preserved
//!   `lights_cache`.
//!
//! Offscreen or occluded tiles are never serialized: `populated_mask` tracks only tiles
//! actually requested by at least one viewer.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use super::super::grid::{chunk_origin, CHUNK_SIZE};
use super::*;

const MAX_CHUNKS: usize = 2048;
/// Retain genuinely warm/active chunks (touched across `>= HOT_CHUNK_TOUCH_THRESHOLD`
/// distinct full passes) for up to 15 s at 20 Hz so crew walking back into recently
/// visited rooms/departments reuse clean tiles instead of paying cold rebuild spikes.
pub(super) const IDLE_CHUNK_TTL_PASSES: u64 = 300;
/// Fast expiry (~3 s at 20 Hz) for cold low-touch chunks (e.g. rapid multi-Z ghost
/// teleport churn) so transient chunks release their `Row` and `TileWitness` memory
/// promptly instead of hoarding tens of MiB across subsequent ticks.
pub(super) const COLD_IDLE_CHUNK_TTL_PASSES: u64 = 60;
/// Minimum distinct full-pass touches required for a chunk to graduate from cold TTL
/// (`COLD_IDLE_CHUNK_TTL_PASSES`) to hot TTL (`IDLE_CHUNK_TTL_PASSES`).
const HOT_CHUNK_TOUCH_THRESHOLD: u16 = 4;
/// Soft upper bound on retained chunk entries before idle entries are evicted (coldest first).
pub(super) const SOFT_MAX_CHUNKS: usize = 256;
/// Soft upper bound on cached row bytes (`24 MiB` of the `96 MiB` global cap)
/// before idle chunk entries are evicted (coldest first).
pub(super) const SOFT_MAX_BUDGET_BYTES: usize = rows::CACHE_BYTES / 4;
const MAX_NON_FLAT_TILES_PER_CHUNK: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct ChunkKey {
    pub z: i32,
    pub cx: i32,
    pub cy: i32,
    pub locale: Option<std::num::NonZeroU64>,
    pub see_bits: u32,
    pub icon_size: (u16, u16),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct SpatialChunkKey {
    pub z: i32,
    pub cx: i32,
    pub cy: i32,
    pub locale: Option<std::num::NonZeroU64>,
    pub icon_size: (u16, u16),
}

impl ChunkKey {
    #[inline]
    pub(super) fn spatial(self) -> SpatialChunkKey {
        SpatialChunkKey {
            z: self.z,
            cx: self.cx,
            cy: self.cy,
            locale: self.locale,
            icon_size: self.icon_size,
        }
    }
}

/// Bitmask with bits `lx0..=lx1` set (`0 <= lx0 <= lx1 < 16`).
#[inline]
pub(super) const fn span_mask(lx0: usize, lx1: usize) -> u16 {
    let count = lx1 - lx0 + 1;
    let bits: u32 = if count >= CHUNK_SIZE { 0xFFFF } else { (1u32 << count) - 1 };
    (bits << lx0) as u16
}

/// Returns `true` iff every bit set in `needed` is also set in `have`.
#[inline]
fn masks_cover(have: &[u16; 16], needed: &[u16; 16]) -> bool {
    let mut miss = 0u16;
    for ly in 0..CHUNK_SIZE {
        miss |= needed[ly] & !have[ly];
    }
    miss == 0
}

/// Returns `true` iff every row mask is zero.
#[inline]
pub(super) fn mask_is_empty(mask: &[u16; 16]) -> bool {
    let mut any = 0u16;
    for &m in mask {
        any |= m;
    }
    any == 0
}

/// Immutable 16×16 spatial chunk tile-row bundle shared zero-copy across overlapping viewers.
pub(super) struct ChunkPayload {
    pub key: ChunkKey,
    #[allow(dead_code)]
    pub grid_chunk_rev: u64,
    #[allow(dead_code)]
    pub content_rev: u64,
    /// Bit `lx` of `populated_mask[ly]` is 1 iff tile `(cx*16+1+lx, cy*16+1+ly)` is present in `rows`.
    pub populated_mask: [u16; CHUNK_SIZE],
    /// Bit `lx` of `multi_mask[ly]` is 1 iff that tile contains a multi-turf movable (`bound_locs`).
    pub multi_mask: [u16; CHUNK_SIZE],
    /// Start index into `rows` for each local row `ly in 0..16`.
    pub row_starts: [u32; CHUNK_SIZE],
    /// Exclusive end index into `rows` for tile `(lx, ly)`.
    /// Any contiguous horizontal span `lx0..=lx1` on row `ly` is `&rows[start..end]`.
    pub tile_ends: [[u32; CHUNK_SIZE]; CHUNK_SIZE],
    /// Row-major handles across all populated non-multi tiles in this chunk.
    /// Stored as `Vec<Handle>` so exclusive `Rc::get_mut` surgical patches can overwrite
    /// same-length dirty tiles in-place or move-splice clean handles with zero `Rc` refcount churn.
    pub rows: Vec<Handle>,
    /// Bit `lx` of `perim_shifted_mask[ly]` is 1 iff populated non-multi tile `(lx, ly)`
    /// contains at least one drawn `Kind::Obj` with a pixel shift `>= half tile` that
    /// could project onto an adjacent viewport tile.
    pub perim_shifted_mask: [u16; CHUNK_SIZE],
    /// O(1) whole-chunk flag: `true` iff any bit in `perim_shifted_mask` is set.
    pub has_any_perim_shifted: bool,
    /// Pre-collected `(ly, lx, dx_tiles, dy_tiles)` for tiles in `perim_shifted_mask`.
    /// Shared via `Rc` so unchanged surgical patches never reallocate or copy it.
    pub perim_shifts: Rc<[(u8, u8, i16, i16)]>,
    /// Lock-free / zero-borrow mirror of `lights_cache` revision `(global_light_rev, chunk_light_rev)`.
    lights_revs: Cell<(u64, u64)>,
    /// True iff `lights_cache` currently holds at least one `CachedChunkLight`.
    lights_non_empty: Cell<bool>,
    /// Lazily populated per-chunk pre-extracted `VisibleLight` descriptors (including
    /// mob-carried directional flashlights), keyed by `(global_light_rev, chunk_light_rev)`
    /// and shared across all viewers & movement steps.
    lights_cache: std::cell::RefCell<(u64, u64, Vec<super::CachedChunkLight>)>,
}

impl ChunkPayload {
    /// Returns `true` when every tile in `lx0..=lx1` on local row `ly` is populated and has no multi-turf atom.
    #[inline]
    pub fn has_span(&self, ly: usize, lx0: usize, lx1: usize) -> bool {
        let mask = span_mask(lx0, lx1);
        (self.populated_mask[ly] & mask) == mask && (self.multi_mask[ly] & mask) == 0
    }

    /// Zero-copy slice of all visible atom handles across tiles `lx0..=lx1` on local row `ly`.
    #[inline]
    pub fn row_span(&self, ly: usize, lx0: usize, lx1: usize) -> &[Handle] {
        debug_assert!(self.has_span(ly, lx0, lx1));
        let start = if lx0 == 0 { self.row_starts[ly] } else { self.tile_ends[ly][lx0 - 1] } as usize;
        let end = self.tile_ends[ly][lx1] as usize;
        &self.rows[start..end]
    }

    /// Zero-copy slice of visible atom handles for a single tile `(lx, ly)` when populated and non-multi.
    #[inline]
    pub fn tile_rows(&self, ly: usize, lx: usize) -> Option<&[Handle]> {
        let bit = 1u16 << lx;
        if (self.populated_mask[ly] & bit) == 0 || (self.multi_mask[ly] & bit) != 0 {
            return None;
        }
        let start = if lx == 0 { self.row_starts[ly] } else { self.tile_ends[ly][lx - 1] } as usize;
        let end = self.tile_ends[ly][lx] as usize;
        Some(&self.rows[start..end])
    }

    /// Append pre-extracted `VisibleLight` descriptors from this chunk whose tile bit is
    /// set in `used_mask` and whose world coordinate lies inside `[cx-rx..=cx+rx, cy-ry..=cy+ry]`.
    /// Evaluates light vars at most once per `(global_light_rev, chunk_light_rev)` across all
    /// viewers and tile steps instead of re-reading 6 DM vars per light on every movement step.
    #[allow(clippy::too_many_arguments)]
    pub fn collect_visible_lights(
        &self,
        vm: &Vm,
        ty_default_light: &mut Vec<(usize, bool)>,
        global_light_rev: u64,
        chunk_light_rev: u64,
        used_mask: &[u16; CHUNK_SIZE],
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        out: &mut Vec<(ObjId, i32, i32, f32, dmrun_protocol::binary_view::VisibleLight)>,
    ) {
        let base_x = chunk_origin(self.key.cx);
        let base_y = chunk_origin(self.key.cy);
        let min_x = cx.saturating_sub(rx);
        let max_x = cx.saturating_add(rx);
        let min_y = cy.saturating_sub(ry);
        let max_y = cy.saturating_add(ry);
        if max_x < base_x
            || min_x >= base_x + CHUNK_SIZE as i32
            || max_y < base_y
            || min_y >= base_y + CHUNK_SIZE as i32
        {
            return;
        }
        let revs = self.lights_revs.get();
        if revs.0 == global_light_rev && revs.1 == chunk_light_rev {
            if !self.lights_non_empty.get() {
                return;
            }
            let cache = self.lights_cache.borrow();
            for entry in &cache.2 {
                if (used_mask[usize::from(entry.ly)] & (1u16 << entry.lx)) == 0 {
                    continue;
                }
                let wx = base_x + i32::from(entry.lx);
                let wy = base_y + i32::from(entry.ly);
                if wx < min_x || wx > max_x || wy < min_y || wy > max_y {
                    continue;
                }
                out.push((entry.owner_id, wx, wy, entry.score, entry.light.clone()));
            }
            return;
        }
        let mut cache = self.lights_cache.borrow_mut();
        if cache.0 != global_light_rev || cache.1 != chunk_light_rev {
            cache.2.clear();
            for ly in 0..CHUNK_SIZE {
                let mut mask = self.populated_mask[ly] & !self.multi_mask[ly];
                if mask == 0 {
                    continue;
                }
                let wy = base_y + ly as i32;
                while mask != 0 {
                    let lx = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let start = if lx == 0 { self.row_starts[ly] } else { self.tile_ends[ly][lx - 1] } as usize;
                    let end = self.tile_ends[ly][lx] as usize;
                    if start == end {
                        continue;
                    }
                    super::extract_tile_chunk_lights(
                        vm,
                        base_x + lx as i32,
                        wy,
                        ly as u8,
                        lx as u8,
                        self.key.icon_size,
                        &self.rows[start..end],
                        ty_default_light,
                        &mut cache.2,
                    );
                }
            }
            cache.0 = global_light_rev;
            cache.1 = chunk_light_rev;
            self.lights_revs.set((global_light_rev, chunk_light_rev));
            self.lights_non_empty.set(!cache.2.is_empty());
        }
        for entry in &cache.2 {
            if (used_mask[usize::from(entry.ly)] & (1u16 << entry.lx)) == 0 {
                continue;
            }
            let wx = base_x + i32::from(entry.lx);
            let wy = base_y + i32::from(entry.ly);
            if wx < min_x || wx > max_x || wy < min_y || wy > max_y {
                continue;
            }
            out.push((entry.owner_id, wx, wy, entry.score, entry.light.clone()));
        }
    }
}

/// Compact movable-contents witness per tile: zero heap allocation for 0 or 1
/// movables (walls, space, empty/single-prop floors) and exact-sized slice for 2+.
enum TileMovables {
    Empty,
    One(ObjId, proof::Stamp),
    Many(Box<[(ObjId, proof::Stamp)]>),
}

impl TileMovables {
    #[inline]
    fn matches_contents(&self, vm: &Vm, contents: &crate::interp::ObjContents) -> bool {
        match self {
            Self::Empty => contents.is_empty(),
            Self::One(eid, estamp) => {
                if contents.len() != 1 {
                    return false;
                }
                let Some(cid) = contents.iter().next() else {
                    return false;
                };
                if cid != *eid {
                    return false;
                }
                vm.obj(cid).is_some_and(|o| estamp.current_non_turf(o))
            }
            Self::Many(expected) => {
                if contents.len() != expected.len() {
                    return false;
                }
                for (cid, &(eid, estamp)) in contents.iter().zip(expected.iter()) {
                    if cid != eid {
                        return false;
                    }
                    let Some(o) = vm.obj(cid) else {
                        return false;
                    };
                    if !estamp.current_non_turf(o) {
                        return false;
                    }
                }
                true
            }
        }
    }

    /// Update in-place from `tile.atoms[1..]`, reusing an existing `Many` heap slice
    /// whenever the movable count is unchanged (common on dynamic lighting / var updates).
    fn update_from_atoms(&mut self, atoms: &[tiles::Candidate]) -> bool {
        for a in atoms {
            if !a.stamp.reusable() {
                return false;
            }
        }
        match atoms {
            [] => *self = Self::Empty,
            [a] => *self = Self::One(a.id, a.stamp),
            many => {
                if let Self::Many(existing) = self {
                    if existing.len() == many.len() {
                        for (dst, a) in existing.iter_mut().zip(many.iter()) {
                            *dst = (a.id, a.stamp);
                        }
                        return true;
                    }
                }
                let mut v = Vec::with_capacity(many.len());
                for a in many {
                    v.push((a.id, a.stamp));
                }
                *self = Self::Many(v.into_boxed_slice());
            }
        }
        true
    }
}

/// General multi-dependency flat storage for tiles with openspace `turf_children`,
/// multiple children/overlays, or dynamic `/icon` resources.
struct FullTileDeps {
    lists: smallvec::SmallVec<[Rc<Cell<bool>>; 2]>,
    /// Packed `(children..., interned...)`: `&stamps[..children_len]` are direct children
    /// and `&stamps[children_len..]` are interned `Kind::Appearance` overlays.
    stamps: Box<[(ObjId, proof::Stamp)]>,
    children_len: u32,
    turf_children: Box<[proof::TurfChildDep]>,
    icons: Box<[(ObjId, ResourceFile)]>,
}

/// Inline-optimized per-tile flat dependency storage: avoids ALL heap allocations and
/// pointer chases for the common SS13 floor tile (0–1 list + 1 `lighting_object` child
/// or 1 interned overlay), falling back to `Full` only for multi-dep tiles and reusing
/// `Full`'s buffers in-place across surgical tile patches.
enum TileDeps {
    None,
    OneList(Rc<Cell<bool>>),
    OneChild {
        list: Option<Rc<Cell<bool>>>,
        child: (ObjId, proof::Stamp),
    },
    OneInterned {
        list: Option<Rc<Cell<bool>>>,
        interned: (ObjId, proof::Stamp),
    },
    Full(Box<FullTileDeps>),
}

impl TileDeps {
    fn update_from_flat(
        &mut self,
        t_lists: &[Rc<Cell<bool>>],
        t_children: &[(ObjId, proof::Stamp)],
        t_turf_children: &[proof::TurfChildDep],
        t_interned: &[(ObjId, proof::Stamp)],
        t_icons: &[(ObjId, ResourceFile)],
    ) {
        if t_lists.is_empty()
            && t_children.is_empty()
            && t_turf_children.is_empty()
            && t_interned.is_empty()
            && t_icons.is_empty()
        {
            *self = Self::None;
            return;
        }
        if t_turf_children.is_empty() && t_icons.is_empty() && t_lists.len() <= 1 {
            if t_children.is_empty() && t_interned.is_empty() {
                *self = Self::OneList(Rc::clone(&t_lists[0]));
                return;
            }
            if t_children.len() == 1 && t_interned.is_empty() {
                *self = Self::OneChild {
                    list: t_lists.first().cloned(),
                    child: t_children[0],
                };
                return;
            }
            if t_children.is_empty() && t_interned.len() == 1 {
                *self = Self::OneInterned {
                    list: t_lists.first().cloned(),
                    interned: t_interned[0],
                };
                return;
            }
        }
        let total_stamps = t_children.len() + t_interned.len();
        let c_len = t_children.len();
        if let Self::Full(full) = self {
            full.lists.clear();
            full.lists.extend(t_lists.iter().cloned());
            if full.stamps.len() == total_stamps {
                full.stamps[..c_len].copy_from_slice(t_children);
                full.stamps[c_len..].copy_from_slice(t_interned);
            } else {
                let mut s = Vec::with_capacity(total_stamps);
                s.extend_from_slice(t_children);
                s.extend_from_slice(t_interned);
                full.stamps = s.into_boxed_slice();
            }
            full.children_len = c_len as u32;
            if t_turf_children.is_empty() {
                if !full.turf_children.is_empty() {
                    full.turf_children = Box::new([]);
                }
            } else if full.turf_children.len() == t_turf_children.len() {
                full.turf_children.clone_from_slice(t_turf_children);
            } else {
                full.turf_children = t_turf_children.to_vec().into_boxed_slice();
            }
            if t_icons.is_empty() {
                if !full.icons.is_empty() {
                    full.icons = Box::new([]);
                }
            } else if full.icons.len() == t_icons.len() {
                full.icons.clone_from_slice(t_icons);
            } else {
                full.icons = t_icons.to_vec().into_boxed_slice();
            }
            return;
        }
        let mut lists = smallvec::SmallVec::with_capacity(t_lists.len());
        lists.extend(t_lists.iter().cloned());
        let mut stamps = Vec::with_capacity(total_stamps);
        stamps.extend_from_slice(t_children);
        stamps.extend_from_slice(t_interned);
        *self = Self::Full(Box::new(FullTileDeps {
            lists,
            stamps: stamps.into_boxed_slice(),
            children_len: c_len as u32,
            turf_children: t_turf_children.to_vec().into_boxed_slice(),
            icons: t_icons.to_vec().into_boxed_slice(),
        }));
    }
}

const TW_FLAT_OK: u8 = 1 << 0;
const TW_HAS_INTERNED: u8 = 1 << 1;

/// Self-contained per-tile witness allowing O(dirty_tiles) in-place surgical updates
/// without copying or sorting untouched tiles' witnesses.
struct TileWitness {
    turf_id: ObjId,
    turf_stamp: proof::Stamp,
    movables: TileMovables,
    see_min: f32,
    see_max_excl: f32,
    flags: u8,
    deps: TileDeps,
}

impl TileWitness {
    #[inline]
    fn tile_flat_ok(&self) -> bool {
        (self.flags & TW_FLAT_OK) != 0
    }

    #[inline]
    fn has_interned(&self) -> bool {
        (self.flags & TW_HAS_INTERNED) != 0
    }
}

#[derive(Clone, Copy)]
pub(super) enum PreValidation {
    Unchecked,
    Clean {
        new_interned_epoch: Option<u64>,
    },
    DirtyTiles {
        dirty_mask: [u16; CHUNK_SIZE],
        areas_ok: bool,
    },
    FullRebuild,
}

pub(super) struct ChunkEntry {
    pass: u64,
    full_pass: u64,
    /// Number of distinct full passes on which this chunk was actively used.
    /// Chunks below `HOT_CHUNK_TOUCH_THRESHOLD` expire via `COLD_IDLE_CHUNK_TTL_PASSES`
    /// and are evicted first under memory/count pressure.
    active_passes: u16,
    grid_chunk_rev: u64,
    content_rev: u64,
    /// Exact `[see_min, see_max_excl)` interval of `see_invisible` values that produce
    /// identical rows for every populated non-multi tile in this chunk.
    see_min: f32,
    see_max_excl: f32,
    built_see_bits: u32,
    /// True iff every populated non-multi tile in `payload` has a valid per-tile witness
    /// (empty grid slots, flat `TileWitness`, or bounded visible-only non-flat `TileWitness`).
    flat_valid: bool,
    flat_interned_epoch: Cell<u64>,
    has_any_interned: bool,
    non_flat_count: u16,
    /// Deduplicated `(area_id, area_rev)` across all populated turfs in this chunk (typically 1–4).
    chunk_areas: smallvec::SmallVec<[(ObjId, u32); 4]>,
    /// Multi-turf tiles excluded into `payload.multi_mask`.
    multi_tiles: Vec<ObjId>,
    /// Dense `16×16` per-tile witnesses (`None` for unpopulated, multi, or empty grid slots).
    tile_witnesses: Box<[Option<TileWitness>; CHUNK_SIZE * CHUNK_SIZE]>,
    /// Pre-validation result produced in parallel Pre-Phase (valid when `preval_pass == cache.pass`).
    preval_pass: u64,
    preval: PreValidation,
    payload: Rc<ChunkPayload>,
}

/// Reusable scratch buffers owned by `ChunkFanoutCache` to eliminate per-patch heap
/// allocations across surgical tile updates and move-splices.
struct PatchScratch {
    dirty_built_rows: Vec<Handle>,
    /// `(ly, lx, r0, r1, tile_rows_identical)`
    dirty_spans: Vec<(u8, u8, u32, u32, bool)>,
    dirty_perim_shifts: Vec<(u8, u8, i16, i16)>,
    merged_perim: Vec<(u8, u8, i16, i16)>,
    dirty_lights: Vec<super::CachedChunkLight>,
    merged_lights: Vec<super::CachedChunkLight>,
    /// Empty spare `Vec<Handle>` recycled across move-splices (always `len() == 0` when idle).
    rows_spare: Vec<Handle>,
    /// Shared zero-allocation empty perimeter shifts slice.
    empty_perim_shifts: Rc<[(u8, u8, i16, i16)]>,
}

impl Default for PatchScratch {
    fn default() -> Self {
        Self {
            dirty_built_rows: Vec::new(),
            dirty_spans: Vec::new(),
            dirty_perim_shifts: Vec::new(),
            merged_perim: Vec::new(),
            dirty_lights: Vec::new(),
            merged_lights: Vec::new(),
            rows_spare: Vec::new(),
            empty_perim_shifts: Rc::from([]),
        }
    }
}

fn empty_tile_witnesses() -> Box<[Option<TileWitness>; CHUNK_SIZE * CHUNK_SIZE]> {
    let mut v = Vec::with_capacity(CHUNK_SIZE * CHUNK_SIZE);
    v.resize_with(CHUNK_SIZE * CHUNK_SIZE, || None);
    v.into_boxed_slice().try_into().ok().unwrap()
}

#[inline]
fn record_area(areas: &mut smallvec::SmallVec<[(ObjId, u32); 4]>, pair: Option<(ObjId, u32)>) {
    let Some((aid, rev)) = pair else { return };
    for &(existing_id, existing_rev) in areas.iter() {
        if existing_id == aid {
            if existing_rev == rev {
                return;
            }
            break;
        }
    }
    areas.push((aid, rev));
}

/// Populate or update `slot` in-place directly from `tile.atoms` (which `Tiles::at_turf`
/// already populated with fresh `Stamp`s on this pass), reusing existing `TileMovables`
/// and `TileDeps::Full` heap buffers whenever lengths match.
/// Returns `true` iff `slot` now holds a valid `Some(TileWitness)`.
fn update_tile_witness(
    slot: &mut Option<TileWitness>,
    vm: &Vm,
    turf_id: ObjId,
    tile: &tiles::Tile,
    non_flat_count: usize,
) -> bool {
    let Some(t_obj) = vm.obj(turf_id) else {
        *slot = None;
        return false;
    };
    if tile.atoms.len() != 1 + t_obj.contents.len() || tile.atoms[0].id != turf_id {
        *slot = None;
        return false;
    }
    let turf_stamp = tile.atoms[0].stamp;
    if !turf_stamp.reusable() {
        *slot = None;
        return false;
    }
    let mov_atoms = &tile.atoms[1..];
    debug_assert!(turf_stamp == proof::Stamp::of(vm, t_obj));
    debug_assert!(t_obj.contents.iter().zip(mov_atoms.iter()).all(|(cid, a)| {
        cid == a.id && vm.obj(cid).is_some_and(|co| a.stamp == proof::Stamp::of_non_turf(co))
    }));
    let (see_min, see_max_excl) = tile.see_bounds();
    let flat_deps = tile.flat_deps();
    let can_witness = flat_deps.is_some()
        || (!tile.drawn_has_omitted() && non_flat_count < MAX_NON_FLAT_TILES_PER_CHUNK);
    if !can_witness {
        *slot = None;
        return false;
    }

    if let Some(tw) = slot.as_mut() {
        if !tw.movables.update_from_atoms(mov_atoms) {
            *slot = None;
            return false;
        }
        tw.turf_id = turf_id;
        tw.turf_stamp = turf_stamp;
        tw.see_min = see_min;
        tw.see_max_excl = see_max_excl;
        if let Some((t_lists, t_children, t_turf_children, t_interned, t_icons)) = flat_deps {
            tw.flags = TW_FLAT_OK | if !t_interned.is_empty() { TW_HAS_INTERNED } else { 0 };
            tw.deps
                .update_from_flat(t_lists, t_children, t_turf_children, t_interned, t_icons);
        } else {
            tw.flags = 0;
            tw.deps = TileDeps::None;
        }
        return true;
    }

    let mut movables = TileMovables::Empty;
    if !movables.update_from_atoms(mov_atoms) {
        return false;
    }
    let mut deps = TileDeps::None;
    let flags = if let Some((t_lists, t_children, t_turf_children, t_interned, t_icons)) = flat_deps {
        deps.update_from_flat(t_lists, t_children, t_turf_children, t_interned, t_icons);
        TW_FLAT_OK | if !t_interned.is_empty() { TW_HAS_INTERNED } else { 0 }
    } else {
        0
    };
    *slot = Some(TileWitness {
        turf_id,
        turf_stamp,
        movables,
        see_min,
        see_max_excl,
        flags,
        deps,
    });
    true
}

impl ChunkEntry {
    #[inline]
    fn mark_touched(&mut self, pass: u64, full_pass: u64) {
        if self.full_pass != full_pass {
            self.active_passes = self.active_passes.saturating_add(1);
            self.full_pass = full_pass;
        }
        self.pass = pass;
    }

    #[inline]
    fn is_hot(&self) -> bool {
        self.active_passes >= HOT_CHUNK_TOUCH_THRESHOLD
    }

    #[inline]
    fn effective_idle_ttl(&self, max_idle_ttl: u64) -> u64 {
        if self.is_hot() {
            max_idle_ttl
        } else {
            max_idle_ttl.min(COLD_IDLE_CHUNK_TTL_PASSES)
        }
    }

    #[inline]
    fn matches_see(&self, see: f32) -> bool {
        if self.flat_valid {
            see >= self.see_min && (see < self.see_max_excl || self.see_max_excl == f32::INFINITY)
        } else {
            see.to_bits() == self.built_see_bits
        }
    }

    #[inline]
    fn tile_valid_readonly(
        &self,
        vm: &Vm,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        areas_ok: bool,
        interned_changed: bool,
        ly: usize,
        lx: usize,
        scratch: &mut Vec<proof::Input>,
    ) -> bool {
        let local_idx = ly * CHUNK_SIZE + lx;
        let Some(tw) = self.tile_witnesses[local_idx].as_ref() else {
            // Caller verified `self.flat_valid && grid_chunk_rev == current`, so `None`
            // on a populated non-multi tile means an empty out-of-bounds grid slot.
            return true;
        };
        if chunk_has_multi && multi_turfs.contains(&tw.turf_id) {
            return false;
        }
        let Some(t) = vm.obj(tw.turf_id) else {
            return false;
        };
        if areas_ok {
            if !tw.turf_stamp.current_turf_with_checked_area(vm, t) {
                return false;
            }
        } else if !tw.turf_stamp.current(vm, t) {
            return false;
        }
        if !tw.movables.matches_contents(vm, &t.contents) {
            return false;
        }
        if tw.tile_flat_ok() {
            match &tw.deps {
                TileDeps::None => true,
                TileDeps::OneList(v) => v.get(),
                TileDeps::OneChild {
                    list,
                    child: (id, stamp),
                } => {
                    list.as_ref().is_none_or(|v| v.get())
                        && vm.obj(*id).is_some_and(|o| stamp.current_non_turf(o))
                }
                TileDeps::OneInterned {
                    list,
                    interned: (id, stamp),
                } => {
                    list.as_ref().is_none_or(|v| v.get())
                        && (!interned_changed
                            || vm.obj(*id).is_some_and(|o| stamp.current_non_turf(o)))
                }
                TileDeps::Full(deps) => {
                    if !deps.lists.iter().all(|v| v.get()) {
                        return false;
                    }
                    let c_len = deps.children_len as usize;
                    if !deps.stamps[..c_len]
                        .iter()
                        .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
                    {
                        return false;
                    }
                    if !deps.turf_children.iter().all(|tc| tc.current(vm)) {
                        return false;
                    }
                    if interned_changed
                        && !deps.stamps[c_len..]
                            .iter()
                            .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
                    {
                        return false;
                    }
                    if !deps.icons.is_empty()
                        && !deps.icons.iter().all(|(id, file)| {
                            vm.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)
                        })
                    {
                        return false;
                    }
                    true
                }
            }
        } else {
            let Some(rows) = self.payload.tile_rows(ly, lx) else {
                return false;
            };
            let icon_size = self.payload.key.icon_size;
            rows.iter()
                .all(|row| row.world_deps_valid_readonly(vm, icon_size, scratch))
        }
    }

    /// Strict read-only cross-pass validation and per-tile dirty discovery.
    ///
    /// Performs ZERO mutations to `Vm`, `ChunkEntry`, `VarLayout`, or any `Cell`,
    /// making it completely data-race-free to run in parallel across Rayon workers.
    pub(super) fn validate_or_diff_readonly(
        &self,
        vm: &Vm,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        scratch: &mut Vec<proof::Input>,
    ) -> PreValidation {
        if !self.flat_valid || self.grid_chunk_rev == 0 {
            return PreValidation::FullRebuild;
        }
        let key = self.payload.key;
        if self.grid_chunk_rev != vm.grid.view_chunk_rev(key.z, key.cx, key.cy) {
            return PreValidation::FullRebuild;
        }
        if !self.multi_tiles.is_empty()
            && (!chunk_has_multi || !self.multi_tiles.iter().all(|id| multi_turfs.contains(id)))
        {
            return PreValidation::FullRebuild;
        }
        let interned_changed = if self.has_any_interned {
            if vm.interned_appearance_changes == u64::MAX {
                return PreValidation::FullRebuild;
            }
            self.flat_interned_epoch.get() != vm.interned_appearance_changes
        } else {
            false
        };
        let areas_ok = self.chunk_areas.iter().all(|&(aid, rev)| {
            vm.obj(aid)
                .is_some_and(|a| a.kind == Kind::Area && a.vars.rev() == rev)
        });

        let mut dirty_mask = [0u16; CHUNK_SIZE];
        let mut any_dirty = false;
        for ly in 0..CHUNK_SIZE {
            let mut mask = self.payload.populated_mask[ly] & !self.payload.multi_mask[ly];
            while mask != 0 {
                let lx = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if !self.tile_valid_readonly(
                    vm,
                    multi_turfs,
                    chunk_has_multi,
                    areas_ok,
                    interned_changed,
                    ly,
                    lx,
                    scratch,
                ) {
                    dirty_mask[ly] |= 1u16 << lx;
                    any_dirty = true;
                }
            }
        }
        if !any_dirty {
            let new_interned_epoch = interned_changed.then_some(vm.interned_appearance_changes);
            PreValidation::Clean { new_interned_epoch }
        } else {
            PreValidation::DirtyTiles {
                dirty_mask,
                areas_ok,
            }
        }
    }

    /// Recompute aggregate chunk metadata (`chunk_areas`, `see_min`, `see_max_excl`,
    /// `has_any_interned`, `non_flat_count`) from dense per-tile witnesses.
    fn recompute_aggregates(&mut self, rebuild_areas: bool) {
        if rebuild_areas {
            self.chunk_areas.clear();
        }
        let mut see_min = f32::NEG_INFINITY;
        let mut see_max_excl = f32::INFINITY;
        let mut has_any_interned = false;
        let mut non_flat_count = 0u16;
        for ly in 0..CHUNK_SIZE {
            let mut mask = self.payload.populated_mask[ly] & !self.payload.multi_mask[ly];
            while mask != 0 {
                let lx = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if let Some(tw) = self.tile_witnesses[ly * CHUNK_SIZE + lx].as_ref() {
                    if rebuild_areas {
                        record_area(&mut self.chunk_areas, tw.turf_stamp.area_pair());
                    }
                    if tw.see_min > see_min {
                        see_min = tw.see_min;
                    }
                    if tw.see_max_excl < see_max_excl {
                        see_max_excl = tw.see_max_excl;
                    }
                    has_any_interned |= tw.has_interned();
                    if !tw.tile_flat_ok() {
                        non_flat_count = non_flat_count.saturating_add(1);
                    }
                }
            }
        }
        self.has_any_interned = has_any_interned;
        self.non_flat_count = non_flat_count;
        if usize::from(non_flat_count) > MAX_NON_FLAT_TILES_PER_CHUNK {
            self.flat_valid = false;
        }
        if self.flat_valid {
            self.see_min = see_min;
            self.see_max_excl = see_max_excl;
        } else {
            // Unwitnessed tile present: pin to exact `built_see_bits`.
            self.see_min = f32::INFINITY;
            self.see_max_excl = f32::NEG_INFINITY;
        }
    }

    /// In-place surgical patch & tile-mask expansion for an existing `ChunkEntry`:
    /// - Rebuilds only tiles in `dirty_mask` (mutated) and `missing_mask` (newly revealed).
    /// - Mutates `ChunkPayload` in place via `Rc::get_mut` when exclusively owned (99.9%+ of
    ///   calls): same-length tile updates (e.g. dynamic lighting flicker) overwrite only changed
    ///   handles with ZERO allocations and ZERO clean-tile `Rc` refcount traffic; length-changing
    ///   updates move-splice clean handles with ZERO clean-tile `Rc::clone`/`Rc::drop`.
    /// - Skips `perim_shifts` rescanning on turf-only dirty tiles and skips the 256-tile
    ///   `recompute_aggregates` sweep whenever bounds & flags update incrementally.
    #[allow(clippy::too_many_arguments)]
    fn patch_dirty_tiles(
        &mut self,
        vm: &mut Vm,
        tiles: &mut tiles::Tiles,
        builder: &mut rows::Builder,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        client: ObjId,
        see: f32,
        pass: u64,
        full_pass: u64,
        dirty_mask: [u16; CHUNK_SIZE],
        missing_mask: [u16; CHUNK_SIZE],
        areas_ok: bool,
        global_light_rev: u64,
        chunk_light_rev: u64,
        ty_default_light: &mut Vec<(usize, bool)>,
        ty_default_pixel: &mut Vec<(usize, bool)>,
        budget: &Rc<Budget>,
        scratch: &mut PatchScratch,
        stats: &mut ChunkStats,
    ) {
        let key = self.payload.key;
        let base_x = chunk_origin(key.cx);
        let base_y = chunk_origin(key.cy);

        let old_populated_mask = self.payload.populated_mask;
        let old_multi_mask = self.payload.multi_mask;
        let mut new_populated_mask = old_populated_mask;
        let mut patch_mask = [0u16; CHUNK_SIZE];
        let mut expanding = false;
        for ly in 0..CHUNK_SIZE {
            debug_assert_eq!(dirty_mask[ly] & missing_mask[ly], 0);
            debug_assert_eq!(old_populated_mask[ly] & missing_mask[ly], 0);
            if missing_mask[ly] != 0 {
                expanding = true;
                new_populated_mask[ly] |= missing_mask[ly];
            }
            patch_mask[ly] = dirty_mask[ly] | missing_mask[ly];
        }
        if expanding {
            stats.in_place_expansions += 1;
        }

        scratch.dirty_built_rows.clear();
        scratch.dirty_spans.clear();
        scratch.dirty_perim_shifts.clear();
        scratch.dirty_lights.clear();

        let mut new_multi_mask = old_multi_mask;
        let mut perim_dirty_mask = [0u16; CHUNK_SIZE];
        let mut all_rows_identical = !expanding;
        let mut all_same_row_len = true;
        let mut exact_rows_delta = 0isize;
        let mut need_rebuild_areas = !areas_ok;
        let mut clean_reused = 0u64;
        let mut cur_non_flat = usize::from(self.non_flat_count);

        let prev_see_min = self.see_min;
        let prev_see_max_excl = self.see_max_excl;
        let mut inc_see_min = self.see_min;
        let mut inc_see_max_excl = self.see_max_excl;
        let mut inc_has_any_interned = self.has_any_interned;
        let mut need_full_aggregates = !self.flat_valid;

        for ly in 0..CHUNK_SIZE {
            let clean_bits = old_populated_mask[ly] & !old_multi_mask[ly] & !dirty_mask[ly];
            clean_reused += u64::from(clean_bits.count_ones());

            let mut pm = patch_mask[ly];
            if pm == 0 {
                continue;
            }
            let wy = base_y + ly as i32;
            let row_slice = vm.grid.row_slice(wy, key.z);
            let mut turfs = [None; CHUNK_SIZE];
            let mut active = pm;
            while active != 0 {
                let lx = active.trailing_zeros() as usize;
                turfs[lx] = vm.grid.get_in_row(row_slice, base_x + lx as i32, wy, key.z);
                active &= active - 1;
            }
            while pm != 0 {
                let lx = pm.trailing_zeros() as usize;
                let bit = 1u16 << lx;
                pm &= pm - 1;
                let local_idx = ly * CHUNK_SIZE + lx;
                let wx = base_x + lx as i32;
                let r0 = scratch.dirty_built_rows.len();
                let old_s = if lx == 0 {
                    self.payload.row_starts[ly]
                } else {
                    self.payload.tile_ends[ly][lx - 1]
                } as usize;
                let old_e = self.payload.tile_ends[ly][lx] as usize;
                let old_len = old_e - old_s;

                let old_tw_meta = self.tile_witnesses[local_idx].as_ref().map(|w| {
                    (w.tile_flat_ok(), w.has_interned(), w.see_min, w.see_max_excl)
                });
                let old_was_non_flat = old_tw_meta.is_some_and(|(flat_ok, ..)| !flat_ok);

                let mut tile_rows_identical = false;
                let mut non_turf_identical = false;

                if let Some(turf_id) = turfs[lx] {
                    if let Some(tile) = tiles.at_turf(vm, turf_id, (wx, wy, key.z)) {
                        if tile.multi || (chunk_has_multi && multi_turfs.contains(&turf_id)) {
                            new_multi_mask[ly] |= bit;
                            self.multi_tiles.push(turf_id);
                            self.tile_witnesses[local_idx] = None;
                            if old_was_non_flat {
                                cur_non_flat = cur_non_flat.saturating_sub(1);
                            }
                            all_rows_identical = false;
                        } else {
                            let old_rows = self.payload.tile_rows(ly, lx);
                            let drawn = tile.drawn_with_hints(
                                vm,
                                builder,
                                client,
                                key.locale,
                                key.z,
                                see,
                                key.icon_size,
                                old_rows,
                                budget,
                            );
                            if let Some(prev_r) = old_rows {
                                if prev_r.len() == drawn.len() {
                                    if prev_r.is_empty() {
                                        tile_rows_identical = true;
                                        non_turf_identical = true;
                                    } else if Rc::ptr_eq(&prev_r[0], &drawn[0]) {
                                        let rest_same = prev_r[1..]
                                            .iter()
                                            .zip(&drawn[1..])
                                            .all(|(a, b)| Rc::ptr_eq(a, b));
                                        tile_rows_identical = rest_same;
                                        non_turf_identical = rest_same;
                                    } else if prev_r[0].id == turf_id && drawn[0].id == turf_id {
                                        // Turf row changed (e.g. SS13 lighting_object color flicker);
                                        // if all movable rows are pointer-identical, `scan_rows_perim_shifts`
                                        // (which ignores `Kind::Turf`) cannot produce a different result.
                                        non_turf_identical = prev_r[1..]
                                            .iter()
                                            .zip(&drawn[1..])
                                            .all(|(a, b)| Rc::ptr_eq(a, b));
                                    }
                                }
                            }
                            if !tile_rows_identical {
                                all_rows_identical = false;
                            }
                            scratch.dirty_built_rows.extend_from_slice(drawn);

                            let eff_non_flat = cur_non_flat.saturating_sub(usize::from(old_was_non_flat));
                            if update_tile_witness(
                                &mut self.tile_witnesses[local_idx],
                                vm,
                                turf_id,
                                tile,
                                eff_non_flat,
                            ) {
                                let tw = self.tile_witnesses[local_idx].as_ref().unwrap();
                                if !need_rebuild_areas {
                                    if let Some((aid, rev)) = tw.turf_stamp.area_pair() {
                                        if !self.chunk_areas.iter().any(|&(ea, er)| ea == aid && er == rev) {
                                            need_rebuild_areas = true;
                                        }
                                    }
                                }
                                cur_non_flat = eff_non_flat + usize::from(!tw.tile_flat_ok());
                            } else {
                                cur_non_flat = eff_non_flat;
                                self.flat_valid = false;
                            }
                        }
                    } else {
                        self.tile_witnesses[local_idx] = None;
                        if old_was_non_flat {
                            cur_non_flat = cur_non_flat.saturating_sub(1);
                        }
                        if self.payload.tile_rows(ly, lx).is_some_and(|r| r.is_empty()) {
                            tile_rows_identical = true;
                            non_turf_identical = true;
                        } else {
                            all_rows_identical = false;
                        }
                    }
                } else {
                    self.tile_witnesses[local_idx] = None;
                    if old_was_non_flat {
                        cur_non_flat = cur_non_flat.saturating_sub(1);
                    }
                    if self.payload.tile_rows(ly, lx).is_some_and(|r| r.is_empty()) {
                        tile_rows_identical = true;
                        non_turf_identical = true;
                    } else {
                        all_rows_identical = false;
                    }
                }

                if !non_turf_identical {
                    perim_dirty_mask[ly] |= bit;
                }

                let (new_see_min, new_see_max_excl, new_has_interned) =
                    if let Some(tw) = self.tile_witnesses[local_idx].as_ref() {
                        if tw.see_min > inc_see_min {
                            inc_see_min = tw.see_min;
                        }
                        if tw.see_max_excl < inc_see_max_excl {
                            inc_see_max_excl = tw.see_max_excl;
                        }
                        inc_has_any_interned |= tw.has_interned();
                        (tw.see_min, tw.see_max_excl, tw.has_interned())
                    } else {
                        (f32::NEG_INFINITY, f32::INFINITY, false)
                    };
                if !need_full_aggregates {
                    if let Some((_, old_hi, old_smin, old_smax)) = old_tw_meta {
                        if (old_smin == prev_see_min && new_see_min < old_smin)
                            || (old_smax == prev_see_max_excl && new_see_max_excl > old_smax)
                            || (old_hi && !new_has_interned)
                        {
                            need_full_aggregates = true;
                        }
                    }
                }

                let r1 = scratch.dirty_built_rows.len();
                let new_len = r1 - r0;
                all_same_row_len &= old_len == new_len;
                exact_rows_delta += new_len as isize - old_len as isize;
                scratch
                    .dirty_spans
                    .push((ly as u8, lx as u8, r0 as u32, r1 as u32, tile_rows_identical));
            }
        }

        stats.surgical_tile_reuses += clean_reused;
        self.mark_touched(pass, full_pass);
        self.built_see_bits = see.to_bits();
        if !mask_is_empty(&dirty_mask) {
            self.content_rev = self.content_rev.wrapping_add(1).max(1);
        }
        self.preval = PreValidation::Unchecked;
        self.preval_pass = u64::MAX;

        let payload_changed = !all_rows_identical
            || new_multi_mask != old_multi_mask
            || new_populated_mask != old_populated_mask;

        if !payload_changed {
            if let Some(payload) = Rc::get_mut(&mut self.payload) {
                payload.content_rev = self.content_rev;
                payload.key.see_bits = see.to_bits();
            }
        } else if let Some(payload) = Rc::get_mut(&mut self.payload) {
            // Fast Path (exclusive owner — 99.9%+ of surgical patches):
            // 1. Incrementally update `perim_shifts` ONLY if a tile with changed non-turf rows
            //    either previously had a shifted object or newly gained one.
            if !mask_is_empty(&perim_dirty_mask) {
                let mut new_perim_shifted_mask = payload.perim_shifted_mask;
                let mut any_old_shifted = false;
                for &(dly, dlx, r0, r1, _) in &scratch.dirty_spans {
                    let ly_u = usize::from(dly);
                    let bit = 1u16 << dlx;
                    if (perim_dirty_mask[ly_u] & bit) == 0 {
                        continue;
                    }
                    any_old_shifted |= (payload.perim_shifted_mask[ly_u] & bit) != 0;
                    if (new_multi_mask[ly_u] & bit) == 0
                        && super::scan_rows_perim_shifts(
                            vm,
                            &scratch.dirty_built_rows[r0 as usize..r1 as usize],
                            key.icon_size,
                            ty_default_pixel,
                            dly,
                            dlx,
                            &mut scratch.dirty_perim_shifts,
                        )
                    {
                        new_perim_shifted_mask[ly_u] |= bit;
                    } else {
                        new_perim_shifted_mask[ly_u] &= !bit;
                    }
                }
                if any_old_shifted || !scratch.dirty_perim_shifts.is_empty() {
                    scratch.merged_perim.clear();
                    let new_shifts = scratch.dirty_perim_shifts.as_slice();
                    let mut new_idx = 0usize;
                    for &old_s in payload.perim_shifts.as_ref() {
                        if (perim_dirty_mask[usize::from(old_s.0)] & (1u16 << old_s.1)) != 0 {
                            continue;
                        }
                        let okey = (old_s.0, old_s.1);
                        while new_idx < new_shifts.len()
                            && (new_shifts[new_idx].0, new_shifts[new_idx].1) < okey
                        {
                            scratch.merged_perim.push(new_shifts[new_idx]);
                            new_idx += 1;
                        }
                        scratch.merged_perim.push(old_s);
                    }
                    if new_idx < new_shifts.len() {
                        scratch.merged_perim.extend_from_slice(&new_shifts[new_idx..]);
                    }
                    payload.perim_shifted_mask = new_perim_shifted_mask;
                    payload.has_any_perim_shifted = !scratch.merged_perim.is_empty();
                    payload.perim_shifts = if scratch.merged_perim.is_empty() {
                        Rc::clone(&scratch.empty_perim_shifts)
                    } else {
                        Rc::from(scratch.merged_perim.as_slice())
                    };
                }
            }

            // 2. Incrementally update `lights_cache` in place (moving clean entries without cloning
            //    and preserving `Vec` capacity even when light revisions invalidate the cache).
            {
                let cache = payload.lights_cache.get_mut();
                if global_light_rev != 0
                    && cache.0 == global_light_rev
                    && cache.1 == chunk_light_rev
                {
                    let mut lights_dirty_mask = [0u16; CHUNK_SIZE];
                    for &(dly, dlx, r0, r1, identical) in &scratch.dirty_spans {
                        if identical {
                            continue;
                        }
                        let ly_u = usize::from(dly);
                        let bit = 1u16 << dlx;
                        lights_dirty_mask[ly_u] |= bit;
                        if (new_multi_mask[ly_u] & bit) == 0 && r0 < r1 {
                            super::extract_tile_chunk_lights(
                                vm,
                                base_x + i32::from(dlx),
                                base_y + i32::from(dly),
                                dly,
                                dlx,
                                key.icon_size,
                                &scratch.dirty_built_rows[r0 as usize..r1 as usize],
                                ty_default_light,
                                &mut scratch.dirty_lights,
                            );
                        }
                    }
                    let any_old_dirty = cache.2.iter().any(|e| {
                        (lights_dirty_mask[usize::from(e.ly)] & (1u16 << e.lx)) != 0
                    });
                    if any_old_dirty || !scratch.dirty_lights.is_empty() {
                        scratch.merged_lights.clear();
                        let mut new_iter = scratch.dirty_lights.drain(..).peekable();
                        for old_entry in cache.2.drain(..) {
                            if (lights_dirty_mask[usize::from(old_entry.ly)]
                                & (1u16 << old_entry.lx))
                                != 0
                            {
                                continue;
                            }
                            let okey = (old_entry.ly, old_entry.lx);
                            while let Some(ne) = new_iter.peek() {
                                if (ne.ly, ne.lx) < okey {
                                    scratch.merged_lights.push(new_iter.next().unwrap());
                                } else {
                                    break;
                                }
                            }
                            scratch.merged_lights.push(old_entry);
                        }
                        scratch.merged_lights.extend(new_iter);
                        std::mem::swap(&mut cache.2, &mut scratch.merged_lights);
                        payload.lights_non_empty.set(!cache.2.is_empty());
                    }
                } else {
                    cache.0 = 0;
                    cache.1 = 0;
                    cache.2.clear();
                    payload.lights_revs.set((0, 0));
                    payload.lights_non_empty.set(false);
                }
            }

            // 3. Update `payload.rows`:
            //    - Same-length fast path (e.g. dynamic lighting flicker / var mutations): overwrite
            //      ONLY changed slots in place with ZERO allocations and ZERO clean-tile `Rc` ops!
            //    - General length-changing path (e.g. mob walking / tile expansion): move-splice
            //      clean handles from `old_rows.drain(..)` with ZERO clean-tile `Rc::clone`/`Rc::drop`!
            if all_same_row_len {
                let mut dirty_iter = scratch.dirty_built_rows.drain(..);
                for &(dly, dlx, r0, r1, identical) in &scratch.dirty_spans {
                    let count = (r1 - r0) as usize;
                    if identical {
                        for _ in 0..count {
                            dirty_iter.next();
                        }
                        continue;
                    }
                    let ly = usize::from(dly);
                    let lx = usize::from(dlx);
                    let s = if lx == 0 {
                        payload.row_starts[ly]
                    } else {
                        payload.tile_ends[ly][lx - 1]
                    } as usize;
                    for slot in &mut payload.rows[s..s + count] {
                        let new_h = dirty_iter.next().unwrap();
                        if !Rc::ptr_eq(slot, &new_h) {
                            *slot = new_h;
                        }
                    }
                }
            } else {
                let exact_len = (payload.rows.len() as isize + exact_rows_delta) as usize;
                let mut old_rows = std::mem::take(&mut payload.rows);
                let old_row_starts = payload.row_starts;
                let old_tile_ends = payload.tile_ends;

                let mut rows_out = if scratch.rows_spare.capacity() >= exact_len
                    && scratch.rows_spare.capacity() <= exact_len.max(64) * 2
                {
                    let mut v = std::mem::take(&mut scratch.rows_spare);
                    v.clear();
                    v
                } else {
                    Vec::with_capacity(exact_len)
                };

                let mut row_starts = [0u32; CHUNK_SIZE];
                let mut tile_ends = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
                let mut dirty_cursor = 0usize;
                {
                    let mut old_drain = old_rows.drain(..);
                    let mut dirty_drain = scratch.dirty_built_rows.drain(..);
                    for ly in 0..CHUNK_SIZE {
                        row_starts[ly] = rows_out.len() as u32;
                        let pm = patch_mask[ly];
                        if pm == 0 {
                            let old_s = old_row_starts[ly] as usize;
                            let old_e = old_tile_ends[ly][CHUNK_SIZE - 1] as usize;
                            let delta = rows_out.len() as i64 - old_s as i64;
                            rows_out.extend(old_drain.by_ref().take(old_e - old_s));
                            if delta == 0 {
                                tile_ends[ly] = old_tile_ends[ly];
                            } else {
                                for lx in 0..CHUNK_SIZE {
                                    tile_ends[ly][lx] = (old_tile_ends[ly][lx] as i64 + delta) as u32;
                                }
                            }
                            continue;
                        }
                        let mut lx = 0usize;
                        while lx < CHUNK_SIZE {
                            let bit = 1u16 << lx;
                            if (pm & bit) != 0 {
                                let (dly, dlx, r0, r1, _) = scratch.dirty_spans[dirty_cursor];
                                debug_assert_eq!((usize::from(dly), usize::from(dlx)), (ly, lx));
                                dirty_cursor += 1;
                                let old_s = if lx == 0 {
                                    old_row_starts[ly]
                                } else {
                                    old_tile_ends[ly][lx - 1]
                                } as usize;
                                let old_e = old_tile_ends[ly][lx] as usize;
                                for _ in 0..(old_e - old_s) {
                                    old_drain.next();
                                }
                                rows_out.extend(dirty_drain.by_ref().take((r1 - r0) as usize));
                                tile_ends[ly][lx] = rows_out.len() as u32;
                                lx += 1;
                            } else {
                                let run_start = lx;
                                while lx < CHUNK_SIZE && (pm & (1u16 << lx)) == 0 {
                                    lx += 1;
                                }
                                let run_end = lx - 1;
                                let old_s = if run_start == 0 {
                                    old_row_starts[ly]
                                } else {
                                    old_tile_ends[ly][run_start - 1]
                                } as usize;
                                let old_e = old_tile_ends[ly][run_end] as usize;
                                let delta = rows_out.len() as i64 - old_s as i64;
                                rows_out.extend(old_drain.by_ref().take(old_e - old_s));
                                for c in run_start..=run_end {
                                    tile_ends[ly][c] = (old_tile_ends[ly][c] as i64 + delta) as u32;
                                }
                            }
                        }
                    }
                    debug_assert!(old_drain.next().is_none());
                    debug_assert!(dirty_drain.next().is_none());
                }
                debug_assert_eq!(rows_out.len(), exact_len);
                payload.rows = rows_out;
                payload.row_starts = row_starts;
                payload.tile_ends = tile_ends;
                if old_rows.capacity() <= 4096 && old_rows.capacity() > scratch.rows_spare.capacity() {
                    scratch.rows_spare = old_rows;
                }
            }

            payload.key.see_bits = see.to_bits();
            payload.grid_chunk_rev = self.grid_chunk_rev;
            payload.content_rev = self.content_rev;
            payload.populated_mask = new_populated_mask;
            payload.multi_mask = new_multi_mask;
        } else {
            // Fallback when another `Rc<ChunkPayload>` clone is currently live: build a fresh
            // `ChunkPayload` with exact-sized `rows_out`, sharing `perim_shifts` when unchanged.
            let old_payload = Rc::clone(&self.payload);

            let (perim_shifted_mask, has_any_perim_shifted, perim_shifts) =
                if mask_is_empty(&perim_dirty_mask) {
                    (
                        old_payload.perim_shifted_mask,
                        old_payload.has_any_perim_shifted,
                        Rc::clone(&old_payload.perim_shifts),
                    )
                } else {
                    let mut new_mask = old_payload.perim_shifted_mask;
                    let mut any_old_shifted = false;
                    for &(dly, dlx, r0, r1, _) in &scratch.dirty_spans {
                        let ly_u = usize::from(dly);
                        let bit = 1u16 << dlx;
                        if (perim_dirty_mask[ly_u] & bit) == 0 {
                            continue;
                        }
                        any_old_shifted |= (old_payload.perim_shifted_mask[ly_u] & bit) != 0;
                        if (new_multi_mask[ly_u] & bit) == 0
                            && super::scan_rows_perim_shifts(
                                vm,
                                &scratch.dirty_built_rows[r0 as usize..r1 as usize],
                                key.icon_size,
                                ty_default_pixel,
                                dly,
                                dlx,
                                &mut scratch.dirty_perim_shifts,
                            )
                        {
                            new_mask[ly_u] |= bit;
                        } else {
                            new_mask[ly_u] &= !bit;
                        }
                    }
                    if !any_old_shifted && scratch.dirty_perim_shifts.is_empty() {
                        (
                            old_payload.perim_shifted_mask,
                            old_payload.has_any_perim_shifted,
                            Rc::clone(&old_payload.perim_shifts),
                        )
                    } else {
                        scratch.merged_perim.clear();
                        let new_shifts = scratch.dirty_perim_shifts.as_slice();
                        let mut new_idx = 0usize;
                        for &old_s in old_payload.perim_shifts.as_ref() {
                            if (perim_dirty_mask[usize::from(old_s.0)] & (1u16 << old_s.1)) != 0 {
                                continue;
                            }
                            let okey = (old_s.0, old_s.1);
                            while new_idx < new_shifts.len()
                                && (new_shifts[new_idx].0, new_shifts[new_idx].1) < okey
                            {
                                scratch.merged_perim.push(new_shifts[new_idx]);
                                new_idx += 1;
                            }
                            scratch.merged_perim.push(old_s);
                        }
                        if new_idx < new_shifts.len() {
                            scratch.merged_perim.extend_from_slice(&new_shifts[new_idx..]);
                        }
                        let has_any = !scratch.merged_perim.is_empty();
                        let rc = if has_any {
                            Rc::from(scratch.merged_perim.as_slice())
                        } else {
                            Rc::clone(&scratch.empty_perim_shifts)
                        };
                        (new_mask, has_any, rc)
                    }
                };

            let (lights_revs, lights_non_empty, lights_cache) = {
                let old_cache = old_payload.lights_cache.borrow();
                if global_light_rev != 0
                    && old_cache.0 == global_light_rev
                    && old_cache.1 == chunk_light_rev
                {
                    let mut lights_dirty_mask = [0u16; CHUNK_SIZE];
                    for &(dly, dlx, r0, r1, identical) in &scratch.dirty_spans {
                        if identical {
                            continue;
                        }
                        let ly_u = usize::from(dly);
                        let bit = 1u16 << dlx;
                        lights_dirty_mask[ly_u] |= bit;
                        if (new_multi_mask[ly_u] & bit) == 0 && r0 < r1 {
                            super::extract_tile_chunk_lights(
                                vm,
                                base_x + i32::from(dlx),
                                base_y + i32::from(dly),
                                dly,
                                dlx,
                                key.icon_size,
                                &scratch.dirty_built_rows[r0 as usize..r1 as usize],
                                ty_default_light,
                                &mut scratch.dirty_lights,
                            );
                        }
                    }
                    let mut merged = Vec::with_capacity(old_cache.2.len() + scratch.dirty_lights.len());
                    let mut new_iter = scratch.dirty_lights.drain(..).peekable();
                    for old_entry in &old_cache.2 {
                        if (lights_dirty_mask[usize::from(old_entry.ly)] & (1u16 << old_entry.lx))
                            != 0
                        {
                            continue;
                        }
                        let okey = (old_entry.ly, old_entry.lx);
                        while let Some(ne) = new_iter.peek() {
                            if (ne.ly, ne.lx) < okey {
                                merged.push(new_iter.next().unwrap());
                            } else {
                                break;
                            }
                        }
                        merged.push(old_entry.clone());
                    }
                    merged.extend(new_iter);
                    let non_empty = !merged.is_empty();
                    (
                        Cell::new((global_light_rev, chunk_light_rev)),
                        Cell::new(non_empty),
                        std::cell::RefCell::new((global_light_rev, chunk_light_rev, merged)),
                    )
                } else {
                    (
                        Cell::new((0, 0)),
                        Cell::new(false),
                        std::cell::RefCell::new((0, 0, Vec::new())),
                    )
                }
            };

            let exact_len = (old_payload.rows.len() as isize + exact_rows_delta) as usize;
            let mut rows_out = Vec::with_capacity(exact_len);
            let mut row_starts = [0u32; CHUNK_SIZE];
            let mut tile_ends = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
            let mut dirty_cursor = 0usize;
            {
                let mut dirty_drain = scratch.dirty_built_rows.drain(..);
                for ly in 0..CHUNK_SIZE {
                    row_starts[ly] = rows_out.len() as u32;
                    let pm = patch_mask[ly];
                    if pm == 0 {
                        let old_s = old_payload.row_starts[ly] as usize;
                        let old_e = old_payload.tile_ends[ly][CHUNK_SIZE - 1] as usize;
                        let delta = rows_out.len() as i64 - old_s as i64;
                        rows_out.extend_from_slice(&old_payload.rows[old_s..old_e]);
                        if delta == 0 {
                            tile_ends[ly] = old_payload.tile_ends[ly];
                        } else {
                            for lx in 0..CHUNK_SIZE {
                                tile_ends[ly][lx] = (old_payload.tile_ends[ly][lx] as i64 + delta) as u32;
                            }
                        }
                        continue;
                    }
                    let mut lx = 0usize;
                    while lx < CHUNK_SIZE {
                        let bit = 1u16 << lx;
                        if (pm & bit) != 0 {
                            let (dly, dlx, r0, r1, _) = scratch.dirty_spans[dirty_cursor];
                            debug_assert_eq!((usize::from(dly), usize::from(dlx)), (ly, lx));
                            dirty_cursor += 1;
                            rows_out.extend(dirty_drain.by_ref().take((r1 - r0) as usize));
                            tile_ends[ly][lx] = rows_out.len() as u32;
                            lx += 1;
                        } else {
                            let run_start = lx;
                            while lx < CHUNK_SIZE && (pm & (1u16 << lx)) == 0 {
                                lx += 1;
                            }
                            let run_end = lx - 1;
                            let old_s = if run_start == 0 {
                                old_payload.row_starts[ly]
                            } else {
                                old_payload.tile_ends[ly][run_start - 1]
                            } as usize;
                            let old_e = old_payload.tile_ends[ly][run_end] as usize;
                            let delta = rows_out.len() as i64 - old_s as i64;
                            rows_out.extend_from_slice(&old_payload.rows[old_s..old_e]);
                            for c in run_start..=run_end {
                                tile_ends[ly][c] = (old_payload.tile_ends[ly][c] as i64 + delta) as u32;
                            }
                        }
                    }
                }
            }

            self.payload = Rc::new(ChunkPayload {
                key: ChunkKey { see_bits: see.to_bits(), ..key },
                grid_chunk_rev: self.grid_chunk_rev,
                content_rev: self.content_rev,
                populated_mask: new_populated_mask,
                multi_mask: new_multi_mask,
                row_starts,
                tile_ends,
                rows: rows_out,
                perim_shifted_mask,
                has_any_perim_shifted,
                perim_shifts,
                lights_revs,
                lights_non_empty,
                lights_cache,
            });
        }

        // Never retain `Handle`s in scratch past this patch so dropped rows return to `Budget` immediately.
        scratch.dirty_built_rows.clear();

        if !need_rebuild_areas
            && !need_full_aggregates
            && self.flat_valid
            && cur_non_flat <= MAX_NON_FLAT_TILES_PER_CHUNK
        {
            self.see_min = inc_see_min;
            self.see_max_excl = inc_see_max_excl;
            self.has_any_interned = inc_has_any_interned;
            self.non_flat_count = cur_non_flat as u16;
            #[cfg(debug_assertions)]
            {
                let mut exp_min = f32::NEG_INFINITY;
                let mut exp_max = f32::INFINITY;
                let mut exp_int = false;
                let mut exp_nf = 0u16;
                for ly in 0..CHUNK_SIZE {
                    let mut mask = self.payload.populated_mask[ly] & !self.payload.multi_mask[ly];
                    while mask != 0 {
                        let lx = mask.trailing_zeros() as usize;
                        mask &= mask - 1;
                        if let Some(tw) = self.tile_witnesses[ly * CHUNK_SIZE + lx].as_ref() {
                            if tw.see_min > exp_min {
                                exp_min = tw.see_min;
                            }
                            if tw.see_max_excl < exp_max {
                                exp_max = tw.see_max_excl;
                            }
                            exp_int |= tw.has_interned();
                            if !tw.tile_flat_ok() {
                                exp_nf = exp_nf.saturating_add(1);
                            }
                        }
                    }
                }
                debug_assert_eq!(self.see_min.to_bits(), exp_min.to_bits());
                debug_assert_eq!(self.see_max_excl.to_bits(), exp_max.to_bits());
                debug_assert_eq!(self.has_any_interned, exp_int);
                debug_assert_eq!(self.non_flat_count, exp_nf);
            }
        } else {
            self.recompute_aggregates(need_rebuild_areas);
        }
        self.flat_interned_epoch
            .set(if self.has_any_interned { vm.interned_appearance_changes } else { 0 });
    }
}

/// Self-contained read-only chunk pre-validation task for Rayon workers.
pub(super) struct ChunkPrevalJob {
    pub spatial_key: SpatialChunkKey,
    pub entry_idx: usize,
    entry: *const ChunkEntry,
    pub chunk_has_multi: bool,
    pub result: PreValidation,
}

// SAFETY: `entry` points into `ChunkFanoutCache::chunks` which stays pinned and immutable
// on the main thread for the entire synchronous `pool.install` call; `validate_or_diff_readonly`
// reads only immutable `Vm` and `ChunkEntry` fields without touching `VarLayout` or any `Cell`.
unsafe impl Send for ChunkPrevalJob {}
unsafe impl Sync for ChunkPrevalJob {}

impl ChunkPrevalJob {
    #[inline]
    pub(super) unsafe fn run(
        &mut self,
        vm: &Vm,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        scratch: &mut Vec<proof::Input>,
    ) {
        self.result = (&*self.entry).validate_or_diff_readonly(vm, multi_turfs, self.chunk_has_multi, scratch);
    }
}

/// Observability counters for chunk fan-out reuse.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct ChunkStats {
    pub in_pass_hits: u64,
    pub cross_pass_revalidations: u64,
    pub rebuilds: u64,
    pub surgical_tile_reuses: u64,
    pub in_place_expansions: u64,
}

#[cfg(test)]
thread_local! {
    static TEST_CHUNK_FANOUT_ENABLED: Cell<Option<bool>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(super) fn set_test_chunk_fanout(enabled: Option<bool>) {
    TEST_CHUNK_FANOUT_ENABLED.with(|c| c.set(enabled));
}

#[inline]
pub(super) fn chunk_fanout_enabled() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_CHUNK_FANOUT_ENABLED.with(Cell::get) {
        return v;
    }
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::settings::env_var_os("DMRUN_CHUNK_FANOUT").is_none_or(|v| v != "0"))
}

/// Tracks whether all cached spatial keys share a single `(locale, icon_size)`,
/// enabling O(|active_viewports|) `collect_preval_jobs` instead of scanning cold chunks.
#[derive(Clone, Copy, Default)]
enum MetaMode {
    #[default]
    Empty,
    Single(Option<std::num::NonZeroU64>, (u16, u16)),
    Mixed,
}

/// Cross-pass 16×16 spatial chunk cache owned by `ViewPass`.
#[derive(Default)]
pub(super) struct ChunkFanoutCache {
    chunks: HashMap<SpatialChunkKey, smallvec::SmallVec<[ChunkEntry; 2]>>,
    entry_count: usize,
    meta_mode: MetaMode,
    /// Per-pass union of active viewer viewport rectangles per `(z, cx, cy)`.
    /// Used on cold clear chunks to build the full visible union ONCE for all viewers,
    /// and to select active chunks for parallel Pre-Phase validation.
    viewport_hints: HashMap<(i32, i32, i32), [u16; CHUNK_SIZE]>,
    pass: u64,
    full_pass: u64,
    scratch: PatchScratch,
    pub stats: ChunkStats,
}

impl ChunkFanoutCache {
    /// Record an active viewer's viewport rectangle so clear chunks build once for all overlapping viewers.
    pub fn hint_viewport(&mut self, z: i32, left: i32, right: i32, bottom: i32, top: i32) {
        if right < left || top < bottom {
            return;
        }
        let (cx_lo, _) = super::super::grid::tile_to_chunk(left);
        let (cx_hi, _) = super::super::grid::tile_to_chunk(right);
        let (cy_lo, _) = super::super::grid::tile_to_chunk(bottom);
        let (cy_hi, _) = super::super::grid::tile_to_chunk(top);
        for cy in cy_lo..=cy_hi {
            let cy_o = chunk_origin(cy);
            let y0 = cy_o.max(bottom);
            let y1 = (cy_o + (CHUNK_SIZE as i32) - 1).min(top);
            let ly0 = (y0 - cy_o) as usize;
            let ly1 = (y1 - cy_o) as usize;
            for cx in cx_lo..=cx_hi {
                let cx_o = chunk_origin(cx);
                let x0 = cx_o.max(left);
                let x1 = (cx_o + (CHUNK_SIZE as i32) - 1).min(right);
                let rmask = span_mask((x0 - cx_o) as usize, (x1 - cx_o) as usize);
                let entry = self.viewport_hints.entry((z, cx, cy)).or_insert([0u16; CHUNK_SIZE]);
                for slot in &mut entry[ly0..=ly1] {
                    *slot |= rmask;
                }
            }
        }
    }

    /// Collect read-only validation jobs for all cached chunks overlapping any active viewer.
    pub fn collect_preval_jobs(
        &self,
        multi_turf_chunks: &crate::fast::HashSet<(i32, i32, i32)>,
        out: &mut Vec<ChunkPrevalJob>,
    ) {
        out.clear();
        if self.chunks.is_empty() || self.viewport_hints.is_empty() {
            return;
        }
        let pass = self.pass;
        let has_any_multi = !multi_turf_chunks.is_empty();
        if let MetaMode::Single(locale, icon_size) = self.meta_mode {
            if self.viewport_hints.len() < self.chunks.len() {
                for &(z, cx, cy) in self.viewport_hints.keys() {
                    let skey = SpatialChunkKey {
                        z,
                        cx,
                        cy,
                        locale,
                        icon_size,
                    };
                    let Some(entries) = self.chunks.get(&skey) else {
                        continue;
                    };
                    let chunk_has_multi = has_any_multi && multi_turf_chunks.contains(&(z, cx, cy));
                    for (idx, entry) in entries.iter().enumerate() {
                        if entry.pass != pass && entry.preval_pass != pass {
                            out.push(ChunkPrevalJob {
                                spatial_key: skey,
                                entry_idx: idx,
                                entry: entry as *const ChunkEntry,
                                chunk_has_multi,
                                result: PreValidation::Unchecked,
                            });
                        }
                    }
                }
                return;
            }
        }
        for (&skey, entries) in &self.chunks {
            if !self.viewport_hints.contains_key(&(skey.z, skey.cx, skey.cy)) {
                continue;
            }
            let chunk_has_multi = has_any_multi && multi_turf_chunks.contains(&(skey.z, skey.cx, skey.cy));
            for (idx, entry) in entries.iter().enumerate() {
                if entry.pass != pass && entry.preval_pass != pass {
                    out.push(ChunkPrevalJob {
                        spatial_key: skey,
                        entry_idx: idx,
                        entry: entry as *const ChunkEntry,
                        chunk_has_multi,
                        result: PreValidation::Unchecked,
                    });
                }
            }
        }
    }

    /// Store completed parallel pre-validation results back into their entries.
    pub fn apply_preval_jobs(&mut self, jobs: &[ChunkPrevalJob]) {
        let pass = self.pass;
        for job in jobs {
            if let Some(entries) = self.chunks.get_mut(&job.spatial_key) {
                if let Some(entry) = entries.get_mut(job.entry_idx) {
                    entry.preval = job.result;
                    entry.preval_pass = pass;
                }
            }
        }
    }

    /// Advance the in-pass epoch after an early single-client observer subpass
    /// without evicting other clients' cached chunks.
    pub fn finish_subpass(&mut self) {
        self.viewport_hints.clear();
        self.pass = self.pass.checked_add(1).expect("chunk fanout pass overflow");
    }

    /// Retain active current-pass chunks and recently idle chunks with two-tier adaptive aging
    /// (`COLD_IDLE_CHUNK_TTL_PASSES` for low-touch chunks, `IDLE_CHUNK_TTL_PASSES` for hot
    /// multi-pass chunks), coalescing subsumed `see_invisible` intervals, and evicting cold
    /// idle chunks before hot idle chunks (oldest first within each tier) when
    /// `entry_count > SOFT_MAX_CHUNKS` or `budget.bytes > SOFT_MAX_BUDGET_BYTES`.
    pub fn clear_with_budget(&mut self, budget: &Budget) {
        self.clear_with_limits(budget, IDLE_CHUNK_TTL_PASSES, SOFT_MAX_CHUNKS, SOFT_MAX_BUDGET_BYTES);
    }

    pub(super) fn clear_with_limits(
        &mut self,
        budget: &Budget,
        idle_ttl: u64,
        soft_max_chunks: usize,
        soft_max_bytes: usize,
    ) {
        let finished_full = self.full_pass;
        let mut kept = 0usize;
        let mut idle_count = 0usize;
        self.chunks.retain(|_, entries| {
            if entries.len() == 1 {
                let e = &entries[0];
                if e.full_pass == finished_full {
                    kept += 1;
                    return true;
                }
                let ttl = e.effective_idle_ttl(idle_ttl);
                if finished_full.saturating_sub(e.full_pass) <= ttl {
                    kept += 1;
                    idle_count += 1;
                    return true;
                }
                entries.clear();
                return false;
            }
            let mut active_ranges: smallvec::SmallVec<[(f32, f32); 4]> = smallvec::SmallVec::new();
            for e in entries.iter() {
                if e.full_pass == finished_full {
                    active_ranges.push((e.see_min, e.see_max_excl));
                }
            }
            entries.retain(|entry| {
                if entry.full_pass == finished_full {
                    return true;
                }
                let ttl = entry.effective_idle_ttl(idle_ttl);
                if finished_full.saturating_sub(entry.full_pass) > ttl {
                    return false;
                }
                // Evict stale idle intervals subsumed/overlapped by a current-pass entry
                // so `see_invisible` splits still coalesce back immediately.
                let keep = !active_ranges
                    .iter()
                    .any(|&(amin, amax)| entry.see_min < amax && amin < entry.see_max_excl);
                if keep {
                    idle_count += 1;
                }
                keep
            });
            kept += entries.len();
            !entries.is_empty()
        });
        self.entry_count = kept;

        if idle_count > 0 && (self.entry_count > soft_max_chunks || budget.bytes.get() > soft_max_bytes) {
            // Collect idle entries only (`entry.full_pass < finished_full`); never evict active
            // current-pass entries. Evict cold (low-touch) idle chunks before hot idle chunks,
            // oldest first within each tier, until within both soft caps.
            let mut idle: Vec<(bool, u64, SpatialChunkKey, u32, u32, u32)> =
                Vec::with_capacity(idle_count);
            for (&skey, entries) in &self.chunks {
                for entry in entries {
                    if entry.full_pass < finished_full {
                        idle.push((
                            entry.is_hot(),
                            entry.full_pass,
                            skey,
                            entry.see_min.to_bits(),
                            entry.see_max_excl.to_bits(),
                            entry.built_see_bits,
                        ));
                    }
                }
            }
            idle.sort_unstable_by_key(|&(is_hot, fp, ..)| (is_hot, fp));
            for (_, idle_fp, skey, min_bits, max_bits, built_see) in idle {
                if self.entry_count <= soft_max_chunks && budget.bytes.get() <= soft_max_bytes {
                    break;
                }
                let mut remove_bucket = false;
                if let Some(entries) = self.chunks.get_mut(&skey) {
                    if let Some(pos) = entries.iter().position(|e| {
                        e.full_pass == idle_fp
                            && e.see_min.to_bits() == min_bits
                            && e.see_max_excl.to_bits() == max_bits
                            && e.built_see_bits == built_see
                    }) {
                        entries.swap_remove(pos);
                        self.entry_count -= 1;
                    }
                    remove_bucket = entries.is_empty();
                }
                if remove_bucket {
                    self.chunks.remove(&skey);
                }
            }
        }

        if self.chunks.is_empty() {
            self.meta_mode = MetaMode::Empty;
        }
        if self.chunks.capacity() > self.chunks.len().saturating_mul(4).max(256) {
            self.chunks.shrink_to(self.chunks.len().saturating_mul(2).max(128));
        }
        self.viewport_hints.clear();
        self.pass = self.pass.checked_add(1).expect("chunk fanout pass overflow");
        self.full_pass = self.full_pass.checked_add(1).expect("chunk fanout full_pass overflow");
    }

    #[cfg(test)]
    pub(super) fn evict_idle_for_test(
        &mut self,
        budget: &Budget,
        idle_ttl: u64,
        soft_max_chunks: usize,
        soft_max_bytes: usize,
    ) {
        self.full_pass = self.full_pass.saturating_sub(1);
        self.clear_with_limits(budget, idle_ttl, soft_max_chunks, soft_max_bytes);
    }

    /// Borrow an already-validated current-pass `ChunkPayload` for `(z, cx, cy, locale, icon_size)`
    /// matching `see` without populating any new tiles (used by O(1) perimeter shifted-object lookup).
    #[inline]
    pub fn current_pass_payload(
        &self,
        z: i32,
        cx: i32,
        cy: i32,
        locale: Option<std::num::NonZeroU64>,
        see: f32,
        icon_size: (u16, u16),
    ) -> Option<&ChunkPayload> {
        let skey = SpatialChunkKey { z, cx, cy, locale, icon_size };
        let pass = self.pass;
        self.chunks
            .get(&skey)?
            .iter()
            .find(|e| e.pass == pass && e.matches_see(see))
            .map(|e| e.payload.as_ref())
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entry_count
    }

    #[cfg(test)]
    pub(super) fn pass(&self) -> u64 {
        self.pass
    }

    /// Validate that every chunk in `expected_chunks` still exists in `self`, matches `see`,
    /// retains the exact `content_rev` captured during an early view subpass, and passes
    /// read-only witness validation as `Clean` (consuming any parallel Pre-Phase result).
    /// When ALL chunks are clean, marks them touched on `(self.pass, self.full_pass)` so
    /// end-of-tick `clear_with_budget` keeps them active.
    pub fn validate_early_dedup_chunks(
        &mut self,
        vm: &Vm,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        multi_turf_chunks: &crate::fast::HashSet<(i32, i32, i32)>,
        see: f32,
        expected_chunks: &[(SpatialChunkKey, u64)],
        scratch: &mut Vec<proof::Input>,
    ) -> bool {
        let pass = self.pass;
        let full_pass = self.full_pass;
        let has_any_multi = !multi_turf_chunks.is_empty();
        // First pass: verify every chunk is strictly clean before mutating `pass`/`full_pass`.
        let mut verified: smallvec::SmallVec<[(SpatialChunkKey, usize, Option<u64>, bool); 9]> =
            smallvec::SmallVec::new();
        for &(skey, expected_rev) in expected_chunks {
            if has_any_multi && multi_turf_chunks.contains(&(skey.z, skey.cx, skey.cy)) {
                return false;
            }
            let Some(entries) = self.chunks.get(&skey) else {
                return false;
            };
            let Some((idx, entry)) = entries
                .iter()
                .enumerate()
                .find(|(_, e)| e.matches_see(see) && e.content_rev == expected_rev)
            else {
                return false;
            };
            if entry.pass == pass {
                verified.push((skey, idx, None, false));
                continue;
            }
            let preval = if entry.preval_pass == pass {
                entry.preval
            } else {
                entry.validate_or_diff_readonly(vm, multi_turfs, false, scratch)
            };
            match preval {
                PreValidation::Clean { new_interned_epoch } => {
                    verified.push((skey, idx, new_interned_epoch, true));
                }
                _ => return false,
            }
        }
        // All chunks verified clean: mark them active on this full pass.
        for (skey, idx, new_epoch, revalidated) in verified {
            if let Some(entry) = self.chunks.get_mut(&skey).and_then(|v| v.get_mut(idx)) {
                if let Some(ep) = new_epoch {
                    entry.flat_interned_epoch.set(ep);
                }
                entry.mark_touched(pass, full_pass);
                if revalidated {
                    self.stats.cross_pass_revalidations += 1;
                } else {
                    self.stats.in_pass_hits += 1;
                }
            }
        }
        true
    }

    /// Obtain an immutable `Rc<ChunkPayload>` covering every tile bit set in `needed_mask`.
    ///
    /// - Fast path 1 (in-pass hit): `entry.pass == self.pass` and `populated_mask` already covers
    ///   `needed_mask` -> single-lookup O(1) `Rc::clone` with zero VM inspection.
    /// - Fast path 2 (cross-pass flat witness hit): consumes parallel pre-validation result (or
    ///   validates inline on `T=1`), reuses exact `Rc<ChunkPayload>` with zero rebuild.
    /// - Fast path 3 (in-place surgical patch): when only a subset of tiles changed
    ///   (`PreValidation::DirtyTiles`) or new tiles need expansion, patches ONLY those tiles in
    ///   place via `Rc::get_mut` with zero witness copying or clean-tile refcount churn.
    /// - Cold build / full rebuild path: populates tiles while moving clean existing witnesses.
    #[allow(clippy::too_many_arguments)]
    pub fn get_or_populate(
        &mut self,
        vm: &mut Vm,
        tiles: &mut tiles::Tiles,
        builder: &mut rows::Builder,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        client: ObjId,
        key: ChunkKey,
        needed_mask: [u16; CHUNK_SIZE],
        fill_all: bool,
        global_light_rev: u64,
        chunk_light_rev: u64,
        ty_default_light: &mut Vec<(usize, bool)>,
        ty_default_pixel: &mut Vec<(usize, bool)>,
        budget: &Rc<Budget>,
    ) -> Option<Rc<ChunkPayload>> {
        if mask_is_empty(&needed_mask) {
            return None;
        }
        let pass = self.pass;
        let full_pass = self.full_pass;
        let see = f32::from_bits(key.see_bits);
        let skey = key.spatial();

        let mut prev: Option<ChunkEntry> = None;

        // Single HashMap lookup into the spatial bucket (fast-paths the 99% 1-entry case).
        if let Some(entries) = self.chunks.get_mut(&skey) {
            let best: Option<(usize, bool)> = if entries.len() == 1 {
                let e = &entries[0];
                e.matches_see(see)
                    .then(|| (0, masks_cover(&e.payload.populated_mask, &needed_mask)))
            } else {
                let mut best_match: Option<(usize, bool, (bool, bool, bool, bool))> = None;
                for (i, e) in entries.iter().enumerate() {
                    if !e.matches_see(see) {
                        continue;
                    }
                    let cov = masks_cover(&e.payload.populated_mask, &needed_mask);
                    let in_pass = e.pass == pass;
                    let score = (
                        in_pass && cov,
                        in_pass,
                        cov,
                        e.preval_pass == pass && matches!(e.preval, PreValidation::Clean { .. }),
                    );
                    if best_match.is_none_or(|(_, _, prev_score)| score > prev_score) {
                        best_match = Some((i, cov, score));
                    }
                }
                best_match.map(|(i, cov, _)| (i, cov))
            };

            if let Some((idx, covered)) = best {
                let entry = &mut entries[idx];
                if entry.pass == pass && covered {
                    entry.mark_touched(pass, full_pass);
                    self.stats.in_pass_hits += 1;
                    return Some(Rc::clone(&entry.payload));
                }

                let compute_missing = |populated: &[u16; CHUNK_SIZE],
                                       vm: &Vm,
                                       hints: &HashMap<(i32, i32, i32), [u16; CHUNK_SIZE]>|
                 -> [u16; CHUNK_SIZE] {
                    let mut target = if fill_all { [0xFFFF; CHUNK_SIZE] } else { needed_mask };
                    if !fill_all
                        && vm.grid.chunk_has_opaque(key.z, key.cx, key.cy, vm.opacity_rev)
                            == Some(false)
                    {
                        if let Some(hint) = hints.get(&(key.z, key.cx, key.cy)) {
                            for ly in 0..CHUNK_SIZE {
                                target[ly] |= hint[ly];
                            }
                        }
                    }
                    let mut missing = [0u16; CHUNK_SIZE];
                    for ly in 0..CHUNK_SIZE {
                        missing[ly] = target[ly] & !populated[ly];
                    }
                    missing
                };

                let mut in_place_patch: Option<([u16; CHUNK_SIZE], [u16; CHUNK_SIZE], bool)> = None;
                if entry.pass == pass {
                    let missing =
                        compute_missing(&entry.payload.populated_mask, vm, &self.viewport_hints);
                    in_place_patch = Some(([0u16; CHUNK_SIZE], missing, true));
                } else {
                    let preval = if entry.preval_pass == pass {
                        std::mem::replace(&mut entry.preval, PreValidation::Unchecked)
                    } else {
                        entry.validate_or_diff_readonly(
                            vm,
                            multi_turfs,
                            chunk_has_multi,
                            &mut builder.inputs,
                        )
                    };
                    match preval {
                        PreValidation::Clean { new_interned_epoch } => {
                            if let Some(ep) = new_interned_epoch {
                                entry.flat_interned_epoch.set(ep);
                            }
                            if covered {
                                entry.mark_touched(pass, full_pass);
                                self.stats.cross_pass_revalidations += 1;
                                return Some(Rc::clone(&entry.payload));
                            }
                            let missing = compute_missing(
                                &entry.payload.populated_mask,
                                vm,
                                &self.viewport_hints,
                            );
                            in_place_patch = Some(([0u16; CHUNK_SIZE], missing, true));
                        }
                        PreValidation::DirtyTiles {
                            dirty_mask,
                            areas_ok,
                            ..
                        } => {
                            let missing = if covered {
                                [0u16; CHUNK_SIZE]
                            } else {
                                compute_missing(
                                    &entry.payload.populated_mask,
                                    vm,
                                    &self.viewport_hints,
                                )
                            };
                            in_place_patch = Some((dirty_mask, missing, areas_ok));
                        }
                        PreValidation::Unchecked | PreValidation::FullRebuild => {}
                    }
                }

                if let Some((dirty_mask, missing_mask, areas_ok)) = in_place_patch {
                    // Fast Path 3: In-place surgical patch and/or tile expansion — zero `swap_remove`,
                    // zero full 256-slot rebuild, preserving clean `TileWitness`es, `lights_cache`,
                    // and `perim_shifts`!
                    self.stats.rebuilds += 1;
                    entry.patch_dirty_tiles(
                        vm,
                        tiles,
                        builder,
                        multi_turfs,
                        chunk_has_multi,
                        client,
                        see,
                        pass,
                        full_pass,
                        dirty_mask,
                        missing_mask,
                        areas_ok,
                        global_light_rev,
                        chunk_light_rev,
                        ty_default_light,
                        ty_default_pixel,
                        budget,
                        &mut self.scratch,
                        &mut self.stats,
                    );
                    return Some(Rc::clone(&entry.payload));
                }

                // Full rebuild needed: remove stale entry right here without a second HashMap probe.
                prev = Some(entries.swap_remove(idx));
                self.entry_count -= 1;
            } else if self.entry_count >= MAX_CHUNKS {
                return None;
            }
        } else if self.entry_count >= MAX_CHUNKS {
            return None;
        }

        // Cold build or full rebuild (`grid_chunk_rev` changed or unwitnessed chunk).
        self.stats.rebuilds += 1;
        let entry = self.build_entry(
            vm,
            tiles,
            builder,
            multi_turfs,
            chunk_has_multi,
            client,
            key,
            needed_mask,
            fill_all,
            global_light_rev,
            chunk_light_rev,
            ty_default_light,
            ty_default_pixel,
            budget,
            prev,
        );
        let payload = Rc::clone(&entry.payload);
        match self.meta_mode {
            MetaMode::Empty => self.meta_mode = MetaMode::Single(skey.locale, skey.icon_size),
            MetaMode::Single(loc, sz) if loc == skey.locale && sz == skey.icon_size => {}
            _ => self.meta_mode = MetaMode::Mixed,
        }
        self.chunks.entry(skey).or_default().push(entry);
        self.entry_count += 1;
        Some(payload)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_entry(
        &mut self,
        vm: &mut Vm,
        tiles: &mut tiles::Tiles,
        builder: &mut rows::Builder,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        client: ObjId,
        key: ChunkKey,
        needed_mask: [u16; CHUNK_SIZE],
        fill_all: bool,
        global_light_rev: u64,
        chunk_light_rev: u64,
        ty_default_light: &mut Vec<(usize, bool)>,
        ty_default_pixel: &mut Vec<(usize, bool)>,
        budget: &Rc<Budget>,
        mut prev: Option<ChunkEntry>,
    ) -> ChunkEntry {
        let pass = self.pass;
        let full_pass = self.full_pass;
        let grid_chunk_rev = vm.grid.view_chunk_rev(key.z, key.cx, key.cy);
        let base_x = chunk_origin(key.cx);
        let base_y = chunk_origin(key.cy);
        let see = f32::from_bits(key.see_bits);

        let mut target_mask = if fill_all { [0xFFFF; CHUNK_SIZE] } else { needed_mask };
        if !fill_all {
            if let Some(ref old) = prev {
                if full_pass.saturating_sub(old.full_pass)
                    <= old.effective_idle_ttl(IDLE_CHUNK_TTL_PASSES)
                {
                    for ly in 0..CHUNK_SIZE {
                        target_mask[ly] |= old.payload.populated_mask[ly];
                    }
                }
            }
            if vm.grid.chunk_has_opaque(key.z, key.cx, key.cy, vm.opacity_rev) == Some(false) {
                if let Some(hint) = self.viewport_hints.get(&(key.z, key.cx, key.cy)) {
                    for ly in 0..CHUNK_SIZE {
                        target_mask[ly] |= hint[ly];
                    }
                }
            }
        }

        // Determine per-tile reusability from `prev` (used when `FullRebuild` replaces a chunk).
        let (prev_areas_ok, prev_interned_changed) = if let Some(ref old) = prev {
            let areas_ok = old.chunk_areas.iter().all(|&(aid, rev)| {
                vm.obj(aid)
                    .is_some_and(|a| a.kind == Kind::Area && a.vars.rev() == rev)
            });
            let int_chg = old.has_any_interned
                && (vm.interned_appearance_changes == u64::MAX
                    || old.flat_interned_epoch.get() != vm.interned_appearance_changes);
            (areas_ok, int_chg)
        } else {
            (false, false)
        };

        let mut rows_out: Vec<Handle> = Vec::with_capacity(
            prev.as_ref().map_or(256, |p| p.payload.rows.len().max(64)),
        );
        let mut row_starts = [0u32; CHUNK_SIZE];
        let mut tile_ends = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
        let mut multi_mask = [0u16; CHUNK_SIZE];
        let mut reused_mask = [0u16; CHUNK_SIZE];
        let mut built_non_multi_mask = [0u16; CHUNK_SIZE];

        let mut flat_valid = grid_chunk_rev != 0;
        let mut multi_tiles: Vec<ObjId> = Vec::new();
        let mut tile_witnesses = empty_tile_witnesses();
        let mut non_flat_count = 0usize;

        for ly in 0..CHUNK_SIZE {
            row_starts[ly] = rows_out.len() as u32;
            let rmask = target_mask[ly];
            if rmask == 0 {
                tile_ends[ly].fill(rows_out.len() as u32);
                continue;
            }
            let wy = base_y + ly as i32;
            let row_slice = vm.grid.row_slice(wy, key.z);
            let mut turfs = [None; CHUNK_SIZE];
            let mut active = rmask;
            while active != 0 {
                let lx = active.trailing_zeros() as usize;
                turfs[lx] = vm.grid.get_in_row(row_slice, base_x + lx as i32, wy, key.z);
                active &= active - 1;
            }
            for lx in 0..CHUNK_SIZE {
                let bit = 1u16 << lx;
                if (rmask & bit) == 0 {
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                }
                let wx = base_x + lx as i32;
                let local_idx = ly * CHUNK_SIZE + lx;
                let Some(turf_id) = turfs[lx] else {
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                };

                // Surgical reuse: move `TileWitness` directly out of `prev` with ZERO cloning!
                let can_reuse = prev.as_ref().is_some_and(|old| {
                    if (old.payload.populated_mask[ly] & bit) == 0
                        || (old.payload.multi_mask[ly] & bit) != 0
                    {
                        return false;
                    }
                    let Some(tw) = old.tile_witnesses[local_idx].as_ref() else {
                        return false;
                    };
                    if tw.turf_id != turf_id {
                        return false;
                    }
                    if old.built_see_bits != key.see_bits
                        && !(see >= tw.see_min
                            && (see < tw.see_max_excl || tw.see_max_excl == f32::INFINITY))
                    {
                        return false;
                    }
                    if vm.interned_appearance_changes == u64::MAX && tw.has_interned() {
                        return false;
                    }
                    old.tile_valid_readonly(
                        vm,
                        multi_turfs,
                        chunk_has_multi,
                        prev_areas_ok,
                        prev_interned_changed,
                        ly,
                        lx,
                        &mut builder.inputs,
                    )
                });
                if can_reuse {
                    reused_mask[ly] |= bit;
                    let old = prev.as_mut().unwrap();
                    let old_rows = old.payload.tile_rows(ly, lx).unwrap();
                    rows_out.extend_from_slice(old_rows);
                    self.stats.surgical_tile_reuses += 1;
                    let tw = old.tile_witnesses[local_idx].take().unwrap();
                    if !tw.tile_flat_ok() {
                        non_flat_count += 1;
                    }
                    tile_witnesses[local_idx] = Some(tw);
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                }

                // Fresh / dirty tile build via `Tiles` + `Builder`.
                if let Some(tile) = tiles.at_turf(vm, turf_id, (wx, wy, key.z)) {
                    if tile.multi || (chunk_has_multi && multi_turfs.contains(&turf_id)) {
                        multi_mask[ly] |= bit;
                        multi_tiles.push(turf_id);
                        tile_ends[ly][lx] = rows_out.len() as u32;
                        continue;
                    }
                    let old_tile_rows = prev.as_ref().and_then(|old| old.payload.tile_rows(ly, lx));
                    let drawn = tile.drawn_with_hints(
                        vm,
                        builder,
                        client,
                        key.locale,
                        key.z,
                        see,
                        key.icon_size,
                        old_tile_rows,
                        budget,
                    );
                    rows_out.extend_from_slice(drawn);
                    built_non_multi_mask[ly] |= bit;

                    if update_tile_witness(
                        &mut tile_witnesses[local_idx],
                        vm,
                        turf_id,
                        tile,
                        non_flat_count,
                    ) {
                        if !tile_witnesses[local_idx].as_ref().unwrap().tile_flat_ok() {
                            non_flat_count += 1;
                        }
                    } else {
                        flat_valid = false;
                    }
                }
                tile_ends[ly][lx] = rows_out.len() as u32;
            }
        }

        let content_rev = prev.as_ref().map_or(1, |p| p.content_rev.wrapping_add(1).max(1));
        let active_passes = prev
            .as_ref()
            .map_or(1, |p| p.active_passes.saturating_add(u16::from(p.full_pass != full_pass)));
        let payload = if let Some(old) = prev.as_ref().filter(|p| {
            p.payload.populated_mask == target_mask
                && p.payload.multi_mask == multi_mask
                && p.payload.row_starts == row_starts
                && p.payload.tile_ends == tile_ends
                && p.payload.rows.len() == rows_out.len()
                && p.payload.rows.iter().zip(rows_out.iter()).all(|(a, b)| Rc::ptr_eq(a, b))
        }) {
            Rc::clone(&old.payload)
        } else {
            if rows_out.capacity() > rows_out.len() + rows_out.len() / 4 + 32 {
                rows_out.shrink_to_fit();
            }
            // Build per-chunk perimeter shifted-object bitmask & shift list, copying clean
            // reused tiles verbatim from `prev` and scanning only freshly built tiles.
            let mut perim_shifted_mask = [0u16; CHUNK_SIZE];
            self.scratch.merged_perim.clear();
            {
                let old_shifts = prev.as_ref().map(|p| p.payload.perim_shifts.as_ref()).unwrap_or(&[]);
                let old_has_any = prev.as_ref().is_some_and(|p| p.payload.has_any_perim_shifted);
                let mut old_idx = 0usize;
                for ly in 0..CHUNK_SIZE {
                    let mut active = (reused_mask[ly] | built_non_multi_mask[ly]) & !multi_mask[ly];
                    while active != 0 {
                        let lx = active.trailing_zeros() as usize;
                        let bit = 1u16 << lx;
                        active &= active - 1;
                        let key_pos = (ly as u8, lx as u8);
                        if old_has_any {
                            while old_idx < old_shifts.len()
                                && (old_shifts[old_idx].0, old_shifts[old_idx].1) < key_pos
                            {
                                old_idx += 1;
                            }
                        }
                        if (reused_mask[ly] & bit) != 0 {
                            if old_has_any {
                                let before = self.scratch.merged_perim.len();
                                while old_idx < old_shifts.len()
                                    && (old_shifts[old_idx].0, old_shifts[old_idx].1) == key_pos
                                {
                                    self.scratch.merged_perim.push(old_shifts[old_idx]);
                                    old_idx += 1;
                                }
                                if self.scratch.merged_perim.len() > before {
                                    perim_shifted_mask[ly] |= bit;
                                }
                            }
                        } else {
                            let start = if lx == 0 { row_starts[ly] } else { tile_ends[ly][lx - 1] } as usize;
                            let end = tile_ends[ly][lx] as usize;
                            if super::scan_rows_perim_shifts(
                                vm,
                                &rows_out[start..end],
                                key.icon_size,
                                ty_default_pixel,
                                ly as u8,
                                lx as u8,
                                &mut self.scratch.merged_perim,
                            ) {
                                perim_shifted_mask[ly] |= bit;
                            }
                        }
                    }
                }
            }
            let has_any_perim_shifted = !self.scratch.merged_perim.is_empty();
            let perim_shifts = if has_any_perim_shifted {
                Rc::from(self.scratch.merged_perim.as_slice())
            } else {
                Rc::clone(&self.scratch.empty_perim_shifts)
            };

            let (lights_revs, lights_non_empty, lights_cache) = prev
                .as_ref()
                .and_then(|old| {
                    let old_cache = old.payload.lights_cache.borrow();
                    if global_light_rev == 0
                        || old_cache.0 != global_light_rev
                        || old_cache.1 != chunk_light_rev
                    {
                        return None;
                    }
                    let old_entries = old_cache.2.as_slice();
                    let mut merged = Vec::with_capacity(old_entries.len().max(8));
                    let mut old_idx = 0usize;
                    for ly in 0..CHUNK_SIZE {
                        let mut active = (reused_mask[ly] | built_non_multi_mask[ly]) & !multi_mask[ly];
                        while active != 0 {
                            let lx = active.trailing_zeros() as usize;
                            let bit = 1u16 << lx;
                            active &= active - 1;
                            let key_pos = (ly as u8, lx as u8);
                            while old_idx < old_entries.len()
                                && (old_entries[old_idx].ly, old_entries[old_idx].lx) < key_pos
                            {
                                old_idx += 1;
                            }
                            if (reused_mask[ly] & bit) != 0 {
                                while old_idx < old_entries.len()
                                    && (old_entries[old_idx].ly, old_entries[old_idx].lx) == key_pos
                                {
                                    merged.push(old_entries[old_idx].clone());
                                    old_idx += 1;
                                }
                            } else {
                                let start = if lx == 0 {
                                    row_starts[ly]
                                } else {
                                    tile_ends[ly][lx - 1]
                                } as usize;
                                let end = tile_ends[ly][lx] as usize;
                                super::extract_tile_chunk_lights(
                                    vm,
                                    base_x + lx as i32,
                                    base_y + ly as i32,
                                    ly as u8,
                                    lx as u8,
                                    key.icon_size,
                                    &rows_out[start..end],
                                    ty_default_light,
                                    &mut merged,
                                );
                            }
                        }
                    }
                    let non_empty = !merged.is_empty();
                    Some((
                        Cell::new((global_light_rev, chunk_light_rev)),
                        Cell::new(non_empty),
                        std::cell::RefCell::new((global_light_rev, chunk_light_rev, merged)),
                    ))
                })
                .unwrap_or_else(|| {
                    (
                        Cell::new((0, 0)),
                        Cell::new(false),
                        std::cell::RefCell::new((0, 0, Vec::new())),
                    )
                });

            Rc::new(ChunkPayload {
                key,
                grid_chunk_rev,
                content_rev,
                populated_mask: target_mask,
                multi_mask,
                row_starts,
                tile_ends,
                rows: rows_out,
                perim_shifted_mask,
                has_any_perim_shifted,
                perim_shifts,
                lights_revs,
                lights_non_empty,
                lights_cache,
            })
        };

        let mut entry = ChunkEntry {
            pass,
            full_pass,
            active_passes,
            grid_chunk_rev,
            content_rev,
            see_min: f32::NEG_INFINITY,
            see_max_excl: f32::INFINITY,
            built_see_bits: key.see_bits,
            flat_valid,
            flat_interned_epoch: Cell::new(0),
            has_any_interned: false,
            non_flat_count: non_flat_count.min(usize::from(u16::MAX)) as u16,
            chunk_areas: smallvec::SmallVec::new(),
            multi_tiles,
            tile_witnesses,
            preval_pass: u64::MAX,
            preval: PreValidation::Unchecked,
            payload,
        };
        entry.recompute_aggregates(true);
        entry
            .flat_interned_epoch
            .set(if entry.has_any_interned { vm.interned_appearance_changes } else { 0 });
        entry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FanoutTestGuard;
    impl Drop for FanoutTestGuard {
        fn drop(&mut self) {
            set_test_chunk_fanout(None);
        }
    }

    #[test]
    fn tile_witness_layout_stays_compact() {
        assert!(
            std::mem::size_of::<TileMovables>() <= 32,
            "TileMovables grew unexpectedly: {} B",
            std::mem::size_of::<TileMovables>()
        );
        assert!(
            std::mem::size_of::<TileDeps>() <= 40,
            "TileDeps grew unexpectedly: {} B",
            std::mem::size_of::<TileDeps>()
        );
        assert!(
            std::mem::size_of::<Option<TileWitness>>() <= 112,
            "Option<TileWitness> grew unexpectedly: {} B",
            std::mem::size_of::<Option<TileWitness>>()
        );
    }

    #[test]
    fn cold_vs_hot_chunk_adaptive_ttl_and_tiered_pressure_eviction() {
        let _guard = FanoutTestGuard;
        set_test_chunk_fanout(Some(true));

        let src = r##"
/world
	maxx = 96
	maxy = 96
	maxz = 1
	view = 3
	turf = /turf/floor
	mob = /mob/walker
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/walker
	icon = 't.dmi'
	icon_state = "human"
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("cold_hot_evict.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let login = crate::net::Login {
            key: "AdaptiveTTL".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "1".into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
        let mob = vm.client_mob(client).unwrap();

        // 1. Warm hot room A at (8, 8) (chunk (0,0)) across HOT_CHUNK_TOUCH_THRESHOLD distinct passes.
        vm.relocate(mob, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));
        for _ in 0..HOT_CHUNK_TOUCH_THRESHOLD {
            vm.clients[&client].out.clear_test_views();
            vm.send_views();
        }
        assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 1);

        // 2. Visit cold room B at (40, 40) (chunk (2,2)) for ONLY 1 pass (like a teleporting ghost).
        vm.relocate(mob, Some(*vm.grid.get(&(40, 40, 1)).unwrap()));
        vm.clients[&client].out.clear_test_views();
        vm.send_views();
        assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 2);

        // 3. Move to active room C at (72, 72) (chunk (4,4)) so we have 3 chunks:
        //    - (0, 0): HOT idle (older full_pass!)
        //    - (2, 2): COLD idle (NEWER full_pass!)
        //    - (4, 4): ACTIVE
        vm.relocate(mob, Some(*vm.grid.get(&(72, 72, 1)).unwrap()));
        vm.clients[&client].out.clear_test_views();
        vm.send_views();
        assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 3);

        // 4. Tiered soft-cap pressure (soft_max_chunks = 2): MUST evict COLD (2,2) FIRST
        //    even though HOT (0,0) has an OLDER `full_pass`!
        {
            let pass = vm.caches.view_pass.as_mut().unwrap();
            let budget = pass.budget.clone();
            pass.chunks.evict_idle_for_test(
                &budget,
                IDLE_CHUNK_TTL_PASSES,
                2,
                SOFT_MAX_BUDGET_BYTES,
            );
            assert_eq!(pass.chunks.len(), 2);
            let hot_key = SpatialChunkKey {
                z: 1,
                cx: 0,
                cy: 0,
                locale: None,
                icon_size: (32, 32),
            };
            let cold_key = SpatialChunkKey {
                z: 1,
                cx: 2,
                cy: 2,
                locale: None,
                icon_size: (32, 32),
            };
            // Verify cold chunk (2,2) was evicted while hot chunk (0,0) survived.
            assert!(
                pass.chunks.chunks.keys().any(|k| (k.z, k.cx, k.cy) == (hot_key.z, hot_key.cx, hot_key.cy)),
                "hot idle chunk (0,0) must outlive cold idle chunk (2,2) under soft-cap pressure"
            );
            assert!(
                !pass.chunks.chunks.keys().any(|k| (k.z, k.cx, k.cy) == (cold_key.z, cold_key.cx, cold_key.cy)),
                "cold single-visit chunk (2,2) must be evicted first under soft-cap pressure"
            );
        }

        // 5. Adaptive TTL: re-visit cold room B (2,2) for 1 pass, then park in room C (4,4)
        //    for COLD_IDLE_CHUNK_TTL_PASSES + 1 passes.
        //    - Cold chunk (2,2) MUST expire by COLD_IDLE_CHUNK_TTL_PASSES + 1 and drop budget!
        //    - Hot chunk (0,0) MUST STILL SURVIVE because COLD_IDLE_CHUNK_TTL_PASSES < IDLE_CHUNK_TTL_PASSES!
        vm.relocate(mob, Some(*vm.grid.get(&(40, 40, 1)).unwrap()));
        vm.clients[&client].out.clear_test_views();
        vm.send_views();
        let rows_with_cold = vm.caches.view_pass.as_ref().unwrap().budget.rows.get();
        assert_eq!(vm.caches.view_pass.as_ref().unwrap().chunks.len(), 3);

        vm.relocate(mob, Some(*vm.grid.get(&(72, 72, 1)).unwrap()));
        for _ in 0..=(COLD_IDLE_CHUNK_TTL_PASSES + 1) {
            vm.clients[&client].out.clear_test_views();
            vm.send_views();
        }
        {
            let pass = vm.caches.view_pass.as_ref().unwrap();
            assert_eq!(
                pass.chunks.len(),
                2,
                "cold chunk (2,2) must expire after COLD_IDLE_CHUNK_TTL_PASSES while hot (0,0) & active (4,4) remain"
            );
            assert!(
                pass.budget.rows.get() < rows_with_cold,
                "expiring cold chunk must immediately release Witness rows back to Budget: before={rows_with_cold} after={}",
                pass.budget.rows.get()
            );
            assert!(
                pass.chunks.chunks.keys().any(|k| (k.z, k.cx, k.cy) == (1, 0, 0)),
                "hot chunk (0,0) must still be retained past COLD_IDLE_CHUNK_TTL_PASSES"
            );
        }

        // 6. Hot chunk (0,0) eventually expires once idle age exceeds IDLE_CHUNK_TTL_PASSES.
        for _ in 0..=(IDLE_CHUNK_TTL_PASSES - COLD_IDLE_CHUNK_TTL_PASSES) {
            vm.clients[&client].out.clear_test_views();
            vm.send_views();
        }
        assert_eq!(
            vm.caches.view_pass.as_ref().unwrap().chunks.len(),
            1,
            "hot chunk (0,0) must expire once idle age exceeds IDLE_CHUNK_TTL_PASSES"
        );
    }

    #[test]
    fn surgical_in_place_patch_correctness_and_payload_reuse() {
        let _guard = FanoutTestGuard;
        set_test_chunk_fanout(Some(true));

        let src = r##"
/world
	maxx = 32
	maxy = 32
	maxz = 1
	view = 7
	turf = /turf/floor
	mob = /mob/crew
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
	var/atom/movable/lighting_object/lighting_object
/atom/movable/lighting_object
	icon = 't.dmi'
	icon_state = "light"
	plane = 15
	color = "#808080"
/obj/cable
	icon = 't.dmi'
	icon_state = "cable"
/obj/pipe
	icon = 't.dmi'
	icon_state = "pipe"
/obj/lamp
	icon = 't.dmi'
	icon_state = "lamp"
	var/light_on = 1
	var/light_power = 2
	var/light_range = 4
	var/light_color = "#ffaa44"
/obj/sign
	icon = 't.dmi'
	icon_state = "sign"
	pixel_y = 24
/obj/ghost_only
	icon = 't.dmi'
	icon_state = "ecto"
	invisibility = 60
/mob/crew
	icon = 't.dmi'
	icon_state = "crew"
	see_invisible = 25
/world/New()
	..()
	for(var/x = 1 to 16)
		for(var/y = 1 to 16)
			var/turf/floor/T = locate(x, y, 1)
			var/atom/movable/lighting_object/L = new
			T.lighting_object = L
			T.vis_contents += L
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("surgical_patch.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let cable_ty = vm.find_type("/obj/cable").unwrap();
        let pipe_ty = vm.find_type("/obj/pipe").unwrap();
        let lamp_ty = vm.find_type("/obj/lamp").unwrap();
        let sign_ty = vm.find_type("/obj/sign").unwrap();
        let ghost_ty = vm.find_type("/obj/ghost_only").unwrap();

        // Populate chunk (0,0) (tiles 1..=16) with cables, pipes, lamps, signs, and overlays.
        let t_multi_prop = *vm.grid.get(&(7, 8, 1)).unwrap();
        let cable = vm.instantiate(cable_ty).unwrap();
        let pipe = vm.instantiate(pipe_ty).unwrap();
        vm.relocate(cable, Some(t_multi_prop));
        vm.relocate(pipe, Some(t_multi_prop));
        if let Ok(Value::List(ov)) = vm.get_var(&Value::Ref(t_multi_prop), "overlays") {
            let mut l = ov.borrow_mut();
            l.items.push(Value::str("dirt"));
            l.items.push(Value::str("scuff"));
        }

        let lamp = vm.instantiate(lamp_ty).unwrap();
        vm.relocate(lamp, Some(*vm.grid.get(&(6, 8, 1)).unwrap()));
        let sign = vm.instantiate(sign_ty).unwrap();
        vm.relocate(sign, Some(*vm.grid.get(&(9, 8, 1)).unwrap()));
        let ecto = vm.instantiate(ghost_ty).unwrap();
        vm.relocate(ecto, Some(*vm.grid.get(&(10, 8, 1)).unwrap()));

        let (tx, rx) = std::sync::mpsc::channel();
        let login = crate::net::Login {
            key: "SurgicalTester".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "s1".into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let client = vm.connect(&login, crate::net::WsOut::from_channel(tx));
        let mob = vm.client_mob(client).unwrap();
        vm.relocate(mob, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));

        let assert_matches_legacy = |vm: &mut Vm, rx: &std::sync::mpsc::Receiver<String>, label: &str| {
            let _ = rx.try_iter().count();
            vm.clients.get_mut(&client).unwrap().force_full = true;
            set_test_chunk_fanout(Some(true));
            vm.send_views();
            let fanout_msg = rx
                .try_iter()
                .find(|s| s.contains("\"t\":\"view\""))
                .expect("fanout full frame");

            vm.clients.get_mut(&client).unwrap().force_full = true;
            set_test_chunk_fanout(Some(false));
            vm.send_views();
            let legacy_msg = rx
                .try_iter()
                .find(|s| s.contains("\"t\":\"view\""))
                .expect("legacy full frame");
            set_test_chunk_fanout(Some(true));

            assert_eq!(
                fanout_msg, legacy_msg,
                "chunk fanout diverged from legacy after {label}"
            );
        };

        // Tick 1: initial build of chunk (0,0).
        vm.send_views();
        let _ = rx.try_iter().count();

        let payload_ptr_before = {
            let pass = vm.caches.view_pass.as_ref().unwrap();
            let entry = pass
                .chunks
                .chunks
                .iter()
                .find(|(k, _)| (k.z, k.cx, k.cy) == (1, 0, 0))
                .expect("chunk (0,0) must be cached")
                .1
                .first()
                .unwrap();
            Rc::as_ptr(&entry.payload)
        };

        // Step A: Turf-only lighting_object color flicker (same-length in-place patch,
        // skips `perim_shifts` scan and reuses the EXACT same `ChunkPayload` allocation via `Rc::get_mut`!).
        let light_obj_a = vm
            .get_var(&Value::Ref(t_multi_prop), "lighting_object")
            .unwrap()
            .as_ref()
            .unwrap();
        let light_obj_b = vm
            .get_var(&Value::Ref(*vm.grid.get(&(8, 9, 1)).unwrap()), "lighting_object")
            .unwrap()
            .as_ref()
            .unwrap();
        vm.set_var(&Value::Ref(light_obj_a), "color", Value::str("#ff0044"))
            .unwrap();
        vm.set_var(&Value::Ref(light_obj_b), "color", Value::str("#00ccff"))
            .unwrap();
        let stats_before_a = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
        vm.send_views();
        let stats_after_a = vm.caches.view_pass.as_ref().unwrap().chunks.stats;
        assert_eq!(stats_after_a.rebuilds, stats_before_a.rebuilds + 1);
        assert!(
            stats_after_a.surgical_tile_reuses >= stats_before_a.surgical_tile_reuses + 200,
            "turf lighting flicker must surgically reuse >=200 clean tiles: {stats_before_a:?} -> {stats_after_a:?}"
        );
        let payload_ptr_after_a = {
            let pass = vm.caches.view_pass.as_ref().unwrap();
            let entry = pass
                .chunks
                .chunks
                .iter()
                .find(|(k, _)| (k.z, k.cx, k.cy) == (1, 0, 0))
                .unwrap()
                .1
                .first()
                .unwrap();
            assert!(
                entry.payload.has_any_perim_shifted,
                "sign perim_shifts must stay intact across turf-only lighting flicker"
            );
            Rc::as_ptr(&entry.payload)
        };
        assert_eq!(
            payload_ptr_before, payload_ptr_after_a,
            "exclusive surgical patch must mutate ChunkPayload in place via Rc::get_mut without allocating a new Rc"
        );
        assert_matches_legacy(&mut vm, &rx, "turf lighting flicker");

        // Step B: Mob walks from (8,8) to (8,9) (length-changing move-splice across two rows!).
        vm.relocate(mob, Some(*vm.grid.get(&(8, 9, 1)).unwrap()));
        vm.send_views();
        assert_matches_legacy(&mut vm, &rx, "mob step across rows");

        // Step C: Dynamic lamp color flicker + wall-mounted sign removed & re-placed.
        vm.set_var_sym(&Value::Ref(lamp), sym::LIGHT_COLOR, Value::str("#33ff88"))
            .unwrap();
        vm.relocate(sign, None);
        vm.send_views();
        {
            let pass = vm.caches.view_pass.as_ref().unwrap();
            let entry = pass
                .chunks
                .chunks
                .iter()
                .find(|(k, _)| (k.z, k.cx, k.cy) == (1, 0, 0))
                .unwrap()
                .1
                .first()
                .unwrap();
            assert!(
                !entry.payload.has_any_perim_shifted,
                "removing the only shifted sign must clear has_any_perim_shifted"
            );
        }
        assert_matches_legacy(&mut vm, &rx, "lamp color flicker + sign removal");

        // Step D: Remove invisible ghost_only atom (relaxes `see_max_excl` from 60 -> +inf,
        // exercising incremental-aggregate fallback to full recomputation!).
        vm.relocate(ecto, None);
        vm.send_views();
        {
            let pass = vm.caches.view_pass.as_ref().unwrap();
            let entry = pass
                .chunks
                .chunks
                .iter()
                .find(|(k, _)| (k.z, k.cx, k.cy) == (1, 0, 0))
                .unwrap()
                .1
                .first()
                .unwrap();
            assert_eq!(
                entry.see_max_excl,
                f32::INFINITY,
                "removing invisibility=60 atom must relax chunk see_max_excl back to +inf"
            );
        }
        assert_matches_legacy(&mut vm, &rx, "invisibility atom removal");
    }

    #[test]
    fn surgical_dynamic_lighting_churn_keeps_budget_and_reuses_stable() {
        let _guard = FanoutTestGuard;
        set_test_chunk_fanout(Some(true));

        let src = r##"
/world
	maxx = 20
	maxy = 20
	maxz = 1
	view = 7
	turf = /turf/floor
	mob = /mob/crew
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
	var/atom/movable/lighting_object/lighting_object
/atom/movable/lighting_object
	icon = 't.dmi'
	icon_state = "light"
	plane = 15
	color = "#606060"
/mob/crew
	icon = 't.dmi'
	icon_state = "crew"
/world/New()
	..()
	for(var/x = 1 to 16)
		for(var/y = 1 to 16)
			var/turf/floor/T = locate(x, y, 1)
			var/atom/movable/lighting_object/L = new
			T.lighting_object = L
			T.vis_contents += L
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("lighting_churn.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let login = crate::net::Login {
            key: "FlickerViewer".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "f1".into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
        let mob = vm.client_mob(client).unwrap();
        vm.relocate(mob, Some(*vm.grid.get(&(8, 8, 1)).unwrap()));

        // Collect 36 lighting_objects inside chunk (0,0) to flicker every tick.
        let mut flicker_lights = Vec::with_capacity(36);
        for x in 3..9 {
            for y in 3..9 {
                let t = *vm.grid.get(&(x, y, 1)).unwrap();
                let lo = vm
                    .get_var(&Value::Ref(t), "lighting_object")
                    .unwrap()
                    .as_ref()
                    .unwrap();
                flicker_lights.push(lo);
            }
        }

        // Warmup tick.
        vm.send_views();
        vm.clients[&client].out.clear_test_views();
        let rows_after_warmup = vm.caches.view_pass.as_ref().unwrap().budget.rows.get();
        let stats0 = vm.caches.view_pass.as_ref().unwrap().chunks.stats;

        let palette = ["#ff4422", "#ffaa44", "#44aaff", "#88ff66"];
        for tick in 0..40usize {
            let color = palette[tick % palette.len()];
            for &lo in &flicker_lights {
                vm.set_var(&Value::Ref(lo), "color", Value::str(color))
                    .unwrap();
            }
            vm.send_views();
            vm.clients[&client].out.clear_test_views();
        }

        let pass = vm.caches.view_pass.as_ref().unwrap();
        let stats1 = pass.chunks.stats;
        let rows_after_churn = pass.budget.rows.get();
        assert_eq!(
            stats1.rebuilds,
            stats0.rebuilds + 40,
            "each flicker tick should surgically patch only the 1 dirty chunk"
        );
        assert!(
            stats1.surgical_tile_reuses >= stats0.surgical_tile_reuses + 40 * 180,
            "untouched tiles must be surgically reused every tick: {stats0:?} -> {stats1:?}"
        );
        assert!(
            rows_after_churn <= rows_after_warmup + 40,
            "surgical patching must not leak Witness rows into Budget: warmup={rows_after_warmup} after={rows_after_churn}"
        );
    }

    #[test]
    fn single_meta_preval_collection_matches_mixed_locale() {
        let _guard = FanoutTestGuard;
        set_test_chunk_fanout(Some(true));

        let src = r##"
/world
	maxx = 64
	maxy = 64
	maxz = 1
	view = 3
	turf = /turf/floor
	mob = /mob/walker
/turf/floor
	icon = 't.dmi'
	icon_state = "floor"
/mob/walker
	icon = 't.dmi'
	icon_state = "human"
"##;
        let dir = tempfile::tempdir().unwrap();
        let dme = dir.path().join("preval_meta.dme");
        std::fs::write(&dme, src).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, dir.path().to_path_buf(), Default::default());
        vm.headless = true;
        vm.boot(&[]).unwrap();

        let login = crate::net::Login {
            key: "PrevalWalker".into(),
            locale: "en".into(),
            token: String::new(),
            cid: "p1".into(),
            address: "127.0.0.1".into(),
            view_delta: true,
        };
        let client = vm.connect(&login, crate::net::WsOut::test_browser_full());
        let mob = vm.client_mob(client).unwrap();

        // Populate 3 distinct chunks so `chunks.len() > viewport_hints.len()`.
        for &(x, y) in &[(8, 8), (24, 24), (40, 40)] {
            vm.relocate(mob, Some(*vm.grid.get(&(x, y, 1)).unwrap()));
            vm.send_views();
            vm.clients[&client].out.clear_test_views();
        }
        let pass = vm.caches.view_pass.as_mut().unwrap();
        assert_eq!(pass.chunks.len(), 3);
        assert!(matches!(pass.chunks.meta_mode, MetaMode::Single(_, _)));

        // Hint only chunk (0,0) -> Single fast path must collect ONLY that 1 chunk!
        pass.chunks.hint_viewport(1, 5, 11, 5, 11);
        let empty_multi = crate::fast::HashSet::default();
        let mut jobs = Vec::new();
        pass.chunks.collect_preval_jobs(&empty_multi, &mut jobs);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].spatial_key.z, jobs[0].spatial_key.cx, jobs[0].spatial_key.cy), (1, 0, 0));

        // Force Mixed mode and confirm identical result.
        pass.chunks.meta_mode = MetaMode::Mixed;
        let mut jobs_mixed = Vec::new();
        pass.chunks.collect_preval_jobs(&empty_multi, &mut jobs_mixed);
        assert_eq!(jobs_mixed.len(), 1);
        assert_eq!(jobs_mixed[0].spatial_key, jobs[0].spatial_key);
    }
}
