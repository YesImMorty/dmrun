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
/// Retain untouched chunks for up to 30 s at 20 Hz so moving players walking back
/// into recently visited rooms/departments reuse clean tiles instead of paying
/// cold 16–18 chunk rebuild spikes.
pub(super) const IDLE_CHUNK_TTL_PASSES: u64 = 600;
/// Soft upper bound on retained chunk entries before oldest idle entries are evicted.
pub(super) const SOFT_MAX_CHUNKS: usize = 512;
/// Soft upper bound on cached row bytes (`64 MiB` of the `96 MiB` global cap)
/// before oldest idle chunk entries are evicted.
pub(super) const SOFT_MAX_BUDGET_BYTES: usize = rows::CACHE_BYTES * 2 / 3;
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
    fn spatial(self) -> SpatialChunkKey {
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
    for ly in 0..CHUNK_SIZE {
        if (have[ly] & needed[ly]) != needed[ly] {
            return false;
        }
    }
    true
}

/// Returns `true` iff every row mask is zero.
#[inline]
pub(super) fn mask_is_empty(mask: &[u16; 16]) -> bool {
    mask.iter().all(|&m| m == 0)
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
    /// Immutable row-major handles across all populated non-multi tiles in this chunk.
    pub rows: Box<[Handle]>,
    /// Bit `lx` of `perim_shifted_mask[ly]` is 1 iff populated non-multi tile `(lx, ly)`
    /// contains at least one drawn `Kind::Obj` with a pixel shift `>= half tile` that
    /// could project onto an adjacent viewport tile.
    pub perim_shifted_mask: [u16; CHUNK_SIZE],
    /// O(1) whole-chunk flag: `true` iff any bit in `perim_shifted_mask` is set.
    pub has_any_perim_shifted: bool,
    /// Pre-collected `(ly, lx, dx_tiles, dy_tiles)` for tiles in `perim_shifted_mask`.
    /// Empty (zero heap allocation) on chunks with no shifted wall-mounted objects.
    pub perim_shifts: Box<[(u8, u8, i16, i16)]>,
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
        let mut cache = self.lights_cache.borrow_mut();
        if cache.0 != global_light_rev || cache.1 != chunk_light_rev {
            cache.2.clear();
            for ly in 0..CHUNK_SIZE {
                let mut mask = self.populated_mask[ly] & !self.multi_mask[ly];
                while mask != 0 {
                    let lx = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let start = if lx == 0 { self.row_starts[ly] } else { self.tile_ends[ly][lx - 1] } as usize;
                    let end = self.tile_ends[ly][lx] as usize;
                    super::extract_tile_chunk_lights(
                        vm,
                        base_x + lx as i32,
                        base_y + ly as i32,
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
        }
        for entry in &cache.2 {
            if (used_mask[usize::from(entry.ly)] & (1u16 << entry.lx)) == 0 {
                continue;
            }
            let wx = base_x + i32::from(entry.lx);
            let wy = base_y + i32::from(entry.ly);
            if (wx - cx).abs() > rx || (wy - cy).abs() > ry {
                continue;
            }
            out.push((entry.owner_id, wx, wy, entry.score, entry.light.clone()));
        }
    }
}

/// Compact per-tile flat dependency storage, heap-allocated only for tiles that
/// actually have lists, children, multi-Z `turf_children`, interned overlays, or icons.
struct TileDeps {
    lists: Box<[Rc<Cell<bool>>]>,
    children: Box<[(ObjId, proof::Stamp)]>,
    turf_children: Box<[proof::TurfChildDep]>,
    interned: Box<[(ObjId, proof::Stamp)]>,
    icons: Box<[(ObjId, ResourceFile)]>,
}

/// Self-contained per-tile witness allowing O(dirty_tiles) in-place surgical updates
/// without copying or sorting untouched tiles' witnesses.
struct TileWitness {
    turf_id: ObjId,
    turf_stamp: proof::Stamp,
    movables: smallvec::SmallVec<[(ObjId, proof::Stamp); 1]>,
    see_min: f32,
    see_max_excl: f32,
    tile_flat_ok: bool,
    has_interned: bool,
    deps: Option<Box<TileDeps>>,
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

fn build_tile_witness(
    vm: &Vm,
    turf_id: ObjId,
    tile: &tiles::Tile,
    non_flat_count: usize,
) -> Option<TileWitness> {
    let t_obj = vm.obj(turf_id)?;
    let turf_stamp = proof::Stamp::of(vm, t_obj);
    if !turf_stamp.reusable() {
        return None;
    }
    let mut movables: smallvec::SmallVec<[(ObjId, proof::Stamp); 1]> =
        smallvec::SmallVec::with_capacity(t_obj.contents.len());
    for cid in t_obj.contents.iter() {
        let co = vm.obj(cid)?;
        let st = proof::Stamp::of_non_turf(co);
        if !st.reusable() {
            return None;
        }
        movables.push((cid, st));
    }
    let (see_min, see_max_excl) = tile.see_bounds();
    if let Some((t_lists, t_children, t_turf_children, t_interned, t_icons)) = tile.flat_deps() {
        let has_interned = !t_interned.is_empty();
        let deps = (!t_lists.is_empty()
            || !t_children.is_empty()
            || !t_turf_children.is_empty()
            || has_interned
            || !t_icons.is_empty())
        .then(|| {
            Box::new(TileDeps {
                lists: t_lists.to_vec().into_boxed_slice(),
                children: t_children.to_vec().into_boxed_slice(),
                turf_children: t_turf_children.to_vec().into_boxed_slice(),
                interned: t_interned.to_vec().into_boxed_slice(),
                icons: t_icons.to_vec().into_boxed_slice(),
            })
        });
        return Some(TileWitness {
            turf_id,
            turf_stamp,
            movables,
            see_min,
            see_max_excl,
            tile_flat_ok: true,
            has_interned,
            deps,
        });
    }
    if !tile.drawn_has_omitted() && non_flat_count < MAX_NON_FLAT_TILES_PER_CHUNK {
        return Some(TileWitness {
            turf_id,
            turf_stamp,
            movables,
            see_min,
            see_max_excl,
            tile_flat_ok: false,
            has_interned: false,
            deps: None,
        });
    }
    None
}

impl ChunkEntry {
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
        if t.contents.len() != tw.movables.len() {
            return false;
        }
        for (cid, &(eid, estamp)) in t.contents.iter().zip(tw.movables.iter()) {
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
        if tw.tile_flat_ok {
            if let Some(deps) = tw.deps.as_deref() {
                if !deps.lists.iter().all(|v| v.get()) {
                    return false;
                }
                if !deps
                    .children
                    .iter()
                    .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
                {
                    return false;
                }
                if !deps.turf_children.iter().all(|tc| tc.current(vm)) {
                    return false;
                }
                if interned_changed
                    && tw.has_interned
                    && !deps
                        .interned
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
            }
            true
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
                    has_any_interned |= tw.has_interned;
                    if !tw.tile_flat_ok {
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

    /// In-place surgical patch for an existing `ChunkEntry` whose `populated_mask` already
    /// covers `needed_mask` and only the bits in `dirty_mask` changed.
    ///
    /// Never copies, clones, drops, or sorts witnesses for any untouched tile.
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
        areas_ok: bool,
        global_light_rev: u64,
        chunk_light_rev: u64,
        ty_default_light: &mut Vec<(usize, bool)>,
        ty_default_pixel: &mut Vec<(usize, bool)>,
        budget: &Rc<Budget>,
        stats: &mut ChunkStats,
    ) {
        let key = self.payload.key;
        let base_x = chunk_origin(key.cx);
        let base_y = chunk_origin(key.cy);

        let old_payload = Rc::clone(&self.payload);
        let mut new_multi_mask = old_payload.multi_mask;
        let mut dirty_built_rows: Vec<Handle> = Vec::with_capacity(32);
        let mut dirty_spans: smallvec::SmallVec<[(u8, u8, usize, usize); 16]> = smallvec::SmallVec::new();
        let mut all_rows_identical = true;
        let mut need_rebuild_areas = !areas_ok;
        let mut clean_reused = 0u64;

        for ly in 0..CHUNK_SIZE {
            let clean_bits = old_payload.populated_mask[ly] & !old_payload.multi_mask[ly] & !dirty_mask[ly];
            clean_reused += u64::from(clean_bits.count_ones());

            let mut dm = dirty_mask[ly];
            if dm == 0 {
                continue;
            }
            let wy = base_y + ly as i32;
            let row_slice = vm.grid.row_slice(wy, key.z);
            let mut turfs = [None; CHUNK_SIZE];
            let mut active = dm;
            while active != 0 {
                let lx = active.trailing_zeros() as usize;
                turfs[lx] = vm.grid.get_in_row(row_slice, base_x + lx as i32, wy, key.z);
                active &= active - 1;
            }
            while dm != 0 {
                let lx = dm.trailing_zeros() as usize;
                let bit = 1u16 << lx;
                dm &= dm - 1;
                let local_idx = ly * CHUNK_SIZE + lx;
                let wx = base_x + lx as i32;
                let r0 = dirty_built_rows.len();

                let Some(turf_id) = turfs[lx] else {
                    self.tile_witnesses[local_idx] = None;
                    if old_payload.tile_rows(ly, lx).is_some_and(|r| !r.is_empty()) {
                        all_rows_identical = false;
                    }
                    dirty_spans.push((ly as u8, lx as u8, r0, r0));
                    continue;
                };

                if let Some(tile) = tiles.at_turf(vm, turf_id, (wx, wy, key.z)) {
                    if tile.multi || (chunk_has_multi && multi_turfs.contains(&turf_id)) {
                        new_multi_mask[ly] |= bit;
                        self.multi_tiles.push(turf_id);
                        self.tile_witnesses[local_idx] = None;
                        all_rows_identical = false;
                        dirty_spans.push((ly as u8, lx as u8, r0, r0));
                        continue;
                    }
                    let old_rows = old_payload.tile_rows(ly, lx);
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
                    if all_rows_identical {
                        let same = old_rows.is_some_and(|prev_r| {
                            prev_r.len() == drawn.len()
                                && prev_r.iter().zip(drawn.iter()).all(|(a, b)| Rc::ptr_eq(a, b))
                        });
                        if !same {
                            all_rows_identical = false;
                        }
                    }
                    dirty_built_rows.extend_from_slice(drawn);

                    let old_was_non_flat = self.tile_witnesses[local_idx]
                        .as_ref()
                        .is_some_and(|w| !w.tile_flat_ok);
                    let eff_non_flat = usize::from(self.non_flat_count) - usize::from(old_was_non_flat);
                    if let Some(tw) = build_tile_witness(vm, turf_id, tile, eff_non_flat) {
                        if !need_rebuild_areas {
                            if let Some((aid, rev)) = tw.turf_stamp.area_pair() {
                                if !self.chunk_areas.iter().any(|&(ea, er)| ea == aid && er == rev) {
                                    need_rebuild_areas = true;
                                }
                            }
                        }
                        self.tile_witnesses[local_idx] = Some(tw);
                    } else {
                        self.tile_witnesses[local_idx] = None;
                        self.flat_valid = false;
                    }
                } else {
                    self.tile_witnesses[local_idx] = None;
                    if old_payload.tile_rows(ly, lx).is_some_and(|r| !r.is_empty()) {
                        all_rows_identical = false;
                    }
                }
                let r1 = dirty_built_rows.len();
                dirty_spans.push((ly as u8, lx as u8, r0, r1));
            }
        }

        stats.surgical_tile_reuses += clean_reused;
        self.pass = pass;
        self.full_pass = full_pass;
        self.built_see_bits = see.to_bits();
        self.content_rev = self.content_rev.wrapping_add(1).max(1);
        self.preval = PreValidation::Unchecked;
        self.preval_pass = u64::MAX;

        if !all_rows_identical || new_multi_mask != old_payload.multi_mask {
            let mut rows_out = Vec::with_capacity(old_payload.rows.len() + 16);
            let mut row_starts = [0u32; CHUNK_SIZE];
            let mut tile_ends = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
            let mut dirty_cursor = 0usize;

            for ly in 0..CHUNK_SIZE {
                row_starts[ly] = rows_out.len() as u32;
                let dm = dirty_mask[ly];
                if dm == 0 {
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
                    if (dm & bit) != 0 {
                        let (dly, dlx, r0, r1) = dirty_spans[dirty_cursor];
                        debug_assert_eq!((usize::from(dly), usize::from(dlx)), (ly, lx));
                        dirty_cursor += 1;
                        rows_out.extend_from_slice(&dirty_built_rows[r0..r1]);
                        tile_ends[ly][lx] = rows_out.len() as u32;
                        lx += 1;
                    } else {
                        let run_start = lx;
                        while lx < CHUNK_SIZE && (dm & (1u16 << lx)) == 0 {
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

            // Incrementally update `perim_shifted_mask` and `perim_shifts`: copy clean tile
            // entries verbatim and scan only the dirty non-multi tiles in row-major order.
            let mut perim_shifted_mask = old_payload.perim_shifted_mask;
            let mut perim_shifts_vec: Vec<(u8, u8, i16, i16)> = Vec::new();
            {
                let old_shifts = old_payload.perim_shifts.as_ref();
                let mut old_idx = 0usize;
                for &(dly, dlx, r0, r1) in &dirty_spans {
                    let dkey = (dly, dlx);
                    while old_idx < old_shifts.len()
                        && (old_shifts[old_idx].0, old_shifts[old_idx].1) < dkey
                    {
                        perim_shifts_vec.push(old_shifts[old_idx]);
                        old_idx += 1;
                    }
                    while old_idx < old_shifts.len()
                        && (old_shifts[old_idx].0, old_shifts[old_idx].1) == dkey
                    {
                        old_idx += 1;
                    }
                    let ly_u = usize::from(dly);
                    let bit = 1u16 << dlx;
                    if (new_multi_mask[ly_u] & bit) == 0
                        && super::scan_rows_perim_shifts(
                            vm,
                            &dirty_built_rows[r0..r1],
                            key.icon_size,
                            ty_default_pixel,
                            dly,
                            dlx,
                            &mut perim_shifts_vec,
                        )
                    {
                        perim_shifted_mask[ly_u] |= bit;
                    } else {
                        perim_shifted_mask[ly_u] &= !bit;
                    }
                }
                if old_idx < old_shifts.len() {
                    perim_shifts_vec.extend_from_slice(&old_shifts[old_idx..]);
                }
            }
            let has_any_perim_shifted = !perim_shifts_vec.is_empty();

            // Incrementally preserve pre-extracted `lights_cache`: copy clean tile descriptors
            // verbatim and re-extract only the dirty non-multi tiles in row-major `(ly, lx)` order.
            let lights_cache = {
                let old_cache = old_payload.lights_cache.borrow();
                if global_light_rev != 0
                    && old_cache.0 == global_light_rev
                    && old_cache.1 == chunk_light_rev
                {
                    let old_entries = old_cache.2.as_slice();
                    let mut merged = Vec::with_capacity(old_entries.len().max(8));
                    let mut old_idx = 0usize;
                    for &(dly, dlx, r0, r1) in &dirty_spans {
                        let dkey = (dly, dlx);
                        while old_idx < old_entries.len()
                            && (old_entries[old_idx].ly, old_entries[old_idx].lx) < dkey
                        {
                            merged.push(old_entries[old_idx].clone());
                            old_idx += 1;
                        }
                        while old_idx < old_entries.len()
                            && (old_entries[old_idx].ly, old_entries[old_idx].lx) == dkey
                        {
                            old_idx += 1;
                        }
                        if (new_multi_mask[usize::from(dly)] & (1u16 << dlx)) == 0 {
                            super::extract_tile_chunk_lights(
                                vm,
                                base_x + i32::from(dlx),
                                base_y + i32::from(dly),
                                dly,
                                dlx,
                                key.icon_size,
                                &dirty_built_rows[r0..r1],
                                ty_default_light,
                                &mut merged,
                            );
                        }
                    }
                    if old_idx < old_entries.len() {
                        merged.extend_from_slice(&old_entries[old_idx..]);
                    }
                    std::cell::RefCell::new((global_light_rev, chunk_light_rev, merged))
                } else {
                    std::cell::RefCell::new((0, 0, Vec::new()))
                }
            };

            self.payload = Rc::new(ChunkPayload {
                key: ChunkKey { see_bits: see.to_bits(), ..key },
                grid_chunk_rev: self.grid_chunk_rev,
                content_rev: self.content_rev,
                populated_mask: old_payload.populated_mask,
                multi_mask: new_multi_mask,
                row_starts,
                tile_ends,
                rows: rows_out.into_boxed_slice(),
                perim_shifted_mask,
                has_any_perim_shifted,
                perim_shifts: perim_shifts_vec.into_boxed_slice(),
                lights_cache,
            });
        }

        self.recompute_aggregates(need_rebuild_areas);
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

/// Cross-pass 16×16 spatial chunk cache owned by `ViewPass`.
#[derive(Default)]
pub(super) struct ChunkFanoutCache {
    chunks: HashMap<SpatialChunkKey, smallvec::SmallVec<[ChunkEntry; 2]>>,
    entry_count: usize,
    /// Per-pass union of active viewer viewport rectangles per `(z, cx, cy)`.
    /// Used on cold clear chunks to build the full visible union ONCE for all viewers,
    /// and to select active chunks for parallel Pre-Phase validation.
    viewport_hints: HashMap<(i32, i32, i32), [u16; CHUNK_SIZE]>,
    pass: u64,
    full_pass: u64,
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

    /// Retain active current-pass chunks and recently idle chunks (up to `IDLE_CHUNK_TTL_PASSES`),
    /// coalescing any idle entry whose `see_invisible` interval is now overlapped by a fresher
    /// active entry in the same spatial bucket, and evicting the oldest idle chunks first when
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
        self.chunks.retain(|_, entries| {
            if entries.len() == 1 {
                let e = &entries[0];
                let keep = e.full_pass == finished_full
                    || finished_full.saturating_sub(e.full_pass) <= idle_ttl;
                if keep {
                    kept += 1;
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
                if finished_full.saturating_sub(entry.full_pass) > idle_ttl {
                    return false;
                }
                // Evict stale idle intervals subsumed/overlapped by a current-pass entry
                // so `see_invisible` splits still coalesce back immediately.
                !active_ranges
                    .iter()
                    .any(|&(amin, amax)| entry.see_min < amax && amin < entry.see_max_excl)
            });
            kept += entries.len();
            !entries.is_empty()
        });
        self.entry_count = kept;

        if self.entry_count > soft_max_chunks || budget.bytes.get() > soft_max_bytes {
            // Collect idle entries only (`entry.full_pass < finished_full`); never evict active
            // current-pass entries. Evict oldest idle entries first until within both soft caps.
            let mut idle: Vec<(u64, SpatialChunkKey, u32, u32)> = Vec::new();
            for (&skey, entries) in &self.chunks {
                for entry in entries {
                    if entry.full_pass < finished_full {
                        idle.push((
                            entry.full_pass,
                            skey,
                            entry.see_min.to_bits(),
                            entry.see_max_excl.to_bits(),
                        ));
                    }
                }
            }
            idle.sort_unstable_by_key(|&(fp, ..)| fp);
            for (idle_fp, skey, min_bits, max_bits) in idle {
                if self.entry_count <= soft_max_chunks && budget.bytes.get() <= soft_max_bytes {
                    break;
                }
                let mut remove_bucket = false;
                if let Some(entries) = self.chunks.get_mut(&skey) {
                    if let Some(pos) = entries.iter().position(|e| {
                        e.full_pass == idle_fp
                            && e.see_min.to_bits() == min_bits
                            && e.see_max_excl.to_bits() == max_bits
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

    /// Obtain an immutable `Rc<ChunkPayload>` covering every tile bit set in `needed_mask`.
    ///
    /// - Fast path 1 (in-pass hit): `entry.pass == self.pass` and `populated_mask` already covers
    ///   `needed_mask` -> O(1) `Rc::clone` with zero VM inspection.
    /// - Fast path 2 (cross-pass flat witness hit): consumes parallel pre-validation result (or
    ///   validates inline on `T=1`), reuses exact `Rc<ChunkPayload>` with zero rebuild.
    /// - Fast path 3 (in-place surgical patch): when `populated_mask` covers `needed_mask` and
    ///   only a subset of tiles changed (`PreValidation::DirtyTiles`), patches ONLY those dirty
    ///   tiles in place with zero witness copying or sorting!
    /// - Expansion / cold build path: populates newly visible tiles while moving clean existing
    ///   `TileWitness`es in-place with zero cloning.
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

        // Search existing entries in this spatial bucket for one matching `see`.
        let match_idx = self.chunks.get(&skey).and_then(|entries| {
            entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.matches_see(see))
                .max_by_key(|(_, e)| {
                    (
                        e.pass == pass && masks_cover(&e.payload.populated_mask, &needed_mask),
                        e.pass == pass,
                        masks_cover(&e.payload.populated_mask, &needed_mask),
                        matches!(e.preval, PreValidation::Clean { .. }) && e.preval_pass == pass,
                    )
                })
                .map(|(i, _)| i)
        });

        let mut prev_tiles_valid = false;
        let mut prev_dirty: Option<([u16; CHUNK_SIZE], bool)> = None;

        if let Some(idx) = match_idx {
            let entry = &mut self.chunks.get_mut(&skey).unwrap()[idx];
            let covered = masks_cover(&entry.payload.populated_mask, &needed_mask);
            if entry.pass == pass {
                if covered {
                    entry.full_pass = full_pass;
                    self.stats.in_pass_hits += 1;
                    return Some(Rc::clone(&entry.payload));
                }
                prev_tiles_valid = true;
            } else {
                let preval = if entry.preval_pass == pass {
                    std::mem::replace(&mut entry.preval, PreValidation::Unchecked)
                } else {
                    entry.validate_or_diff_readonly(vm, multi_turfs, chunk_has_multi, &mut builder.inputs)
                };
                match preval {
                    PreValidation::Clean { new_interned_epoch } => {
                        if let Some(ep) = new_interned_epoch {
                            entry.flat_interned_epoch.set(ep);
                        }
                        if covered {
                            entry.pass = pass;
                            entry.full_pass = full_pass;
                            self.stats.cross_pass_revalidations += 1;
                            return Some(Rc::clone(&entry.payload));
                        }
                        prev_tiles_valid = true;
                    }
                    PreValidation::DirtyTiles {
                        dirty_mask,
                        areas_ok,
                        ..
                    } => {
                        if covered {
                            // Fast Path 3: In-place surgical patch of ONLY the dirty tiles!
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
                                areas_ok,
                                global_light_rev,
                                chunk_light_rev,
                                ty_default_light,
                                ty_default_pixel,
                                budget,
                                &mut self.stats,
                            );
                            return Some(Rc::clone(&entry.payload));
                        }
                        prev_dirty = Some((dirty_mask, areas_ok));
                    }
                    PreValidation::Unchecked | PreValidation::FullRebuild => {}
                }
            }
        } else if self.entry_count >= MAX_CHUNKS {
            return None;
        }

        // Cold build or mask expansion (moving clean witnesses from `prev` in place!).
        self.stats.rebuilds += 1;
        let prev = match_idx.map(|idx| {
            let entries = self.chunks.get_mut(&skey).unwrap();
            let removed = entries.swap_remove(idx);
            self.entry_count -= 1;
            removed
        });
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
            prev_tiles_valid,
            prev_dirty,
            global_light_rev,
            chunk_light_rev,
            ty_default_light,
            ty_default_pixel,
            budget,
            prev,
        );
        let payload = Rc::clone(&entry.payload);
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
        prev_tiles_valid: bool,
        prev_dirty: Option<([u16; CHUNK_SIZE], bool)>,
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
                if full_pass.saturating_sub(old.full_pass) <= IDLE_CHUNK_TTL_PASSES {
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

        // Determine per-tile reusability from `prev` (either pre-computed `prev_tiles_valid` /
        // `prev_dirty`, or per-tile check for `FullRebuild`).
        let (prev_areas_ok, prev_interned_changed) = if let Some(ref old) = prev {
            let areas_ok = prev_tiles_valid
                || prev_dirty.is_some_and(|(_, a)| a)
                || old.chunk_areas.iter().all(|&(aid, rev)| {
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
                        && !(see >= tw.see_min && (see < tw.see_max_excl || tw.see_max_excl == f32::INFINITY))
                    {
                        return false;
                    }
                    if prev_tiles_valid {
                        return true;
                    }
                    if let Some((dirty_mask, _)) = prev_dirty {
                        return (dirty_mask[ly] & bit) == 0;
                    }
                    if vm.interned_appearance_changes == u64::MAX && tw.has_interned {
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
                    if !tw.tile_flat_ok {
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

                    if let Some(tw) = build_tile_witness(vm, turf_id, tile, non_flat_count) {
                        if !tw.tile_flat_ok {
                            non_flat_count += 1;
                        }
                        tile_witnesses[local_idx] = Some(tw);
                    } else {
                        flat_valid = false;
                    }
                }
                tile_ends[ly][lx] = rows_out.len() as u32;
            }
        }

        let content_rev = prev.as_ref().map_or(1, |p| p.content_rev.wrapping_add(1).max(1));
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
            // Build per-chunk perimeter shifted-object bitmask & shift list, copying clean
            // reused tiles verbatim from `prev` and scanning only freshly built tiles.
            let mut perim_shifted_mask = [0u16; CHUNK_SIZE];
            let mut perim_shifts_vec: Vec<(u8, u8, i16, i16)> = Vec::new();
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
                                let before = perim_shifts_vec.len();
                                while old_idx < old_shifts.len()
                                    && (old_shifts[old_idx].0, old_shifts[old_idx].1) == key_pos
                                {
                                    perim_shifts_vec.push(old_shifts[old_idx]);
                                    old_idx += 1;
                                }
                                if perim_shifts_vec.len() > before {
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
                                &mut perim_shifts_vec,
                            ) {
                                perim_shifted_mask[ly] |= bit;
                            }
                        }
                    }
                }
            }
            let has_any_perim_shifted = !perim_shifts_vec.is_empty();

            let lights_cache = prev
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
                    Some(std::cell::RefCell::new((global_light_rev, chunk_light_rev, merged)))
                })
                .unwrap_or_else(|| std::cell::RefCell::new((0, 0, Vec::new())));

            Rc::new(ChunkPayload {
                key,
                grid_chunk_rev,
                content_rev,
                populated_mask: target_mask,
                multi_mask,
                row_starts,
                tile_ends,
                rows: rows_out.into_boxed_slice(),
                perim_shifted_mask,
                has_any_perim_shifted,
                perim_shifts: perim_shifts_vec.into_boxed_slice(),
                lights_cache,
            })
        };

        let mut entry = ChunkEntry {
            pass,
            full_pass,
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
