//! 16×16 spatial chunk zero-copy fan-out cache (`ChunkFanoutCache`).
//!
//! Partitions each Z-level into `16×16` tile chunks keyed by `(z, cx, cy, locale, see, icon_size)`.
//! When 50–400 players crowd the same station hall, bar, or shuttle, each visible chunk is
//! validated and bundled ONCE into an immutable `Rc<ChunkPayload>` (with per-tile row offsets,
//! flat dependency witness, and lazy per-row binary caches), and every
//! overlapping viewer extracts zero-copy `&[Handle]` horizontal spans directly in exact
//! row-major `(y, x)` wire order.
//!
//! Offscreen or occluded tiles are never serialized: `populated_mask` tracks only tiles
//! actually requested by at least one viewer.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use super::super::grid::{chunk_origin, CHUNK_SIZE};
use super::*;

const MAX_CHUNKS: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct ChunkKey {
    pub z: i32,
    pub cx: i32,
    pub cy: i32,
    pub locale: Option<std::num::NonZeroU64>,
    pub see_bits: u32,
    pub icon_size: (u16, u16),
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
    /// Lazily populated per-chunk index of `(ly, lx, ObjId)` for rows that are light
    /// emitters (`light_power > 0`) or `Kind::Mob` (potential handheld lights),
    /// keyed by `(global_light_rev, chunk_light_rev)` and shared across all viewers & ticks.
    lights_cache: std::cell::RefCell<(u64, u64, Vec<(u8, u8, ObjId)>)>,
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

    /// Append every light-emitting or mob `ObjId` in this chunk whose tile bit is set in `used_mask`.
    /// Scans `self.rows` at most once per `(global_light_rev, chunk_light_rev)` across all viewers.
    pub fn collect_light_candidates(
        &self,
        vm: &Vm,
        ty_default_light: &mut Vec<(usize, bool)>,
        global_light_rev: u64,
        chunk_light_rev: u64,
        used_mask: &[u16; CHUNK_SIZE],
        out: &mut Vec<ObjId>,
    ) {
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
                    for row in &self.rows[start..end] {
                        if let Some(o) = vm.obj(row.id) {
                            if o.kind == Kind::Mob || super::eval_obj_has_light_power(o, ty_default_light) {
                                cache.2.push((ly as u8, lx as u8, row.id));
                            }
                        }
                    }
                }
            }
            cache.0 = global_light_rev;
            cache.1 = chunk_light_rev;
        }
        for &(ly, lx, id) in &cache.2 {
            if (used_mask[usize::from(ly)] & (1u16 << lx)) != 0 {
                out.push(id);
            }
        }
    }
}

const MAX_NON_FLAT_TILES_PER_CHUNK: usize = 64;

#[derive(Clone, Copy)]
struct TurfWitness {
    turf_id: ObjId,
    turf_stamp: proof::Stamp,
    contents_len: u32,
    mov_start: u32,
    mov_len: u16,
    tile_flat_ok: bool,
    lists_start: u32,
    lists_len: u16,
    children_start: u32,
    children_len: u16,
    turf_children_start: u32,
    turf_children_len: u16,
    interned_start: u32,
    interned_len: u16,
    icons_start: u32,
    icons_len: u16,
}

fn dedup_turf_children(src: &[proof::TurfChildDep]) -> Vec<proof::TurfChildDep> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<proof::TurfChildDep> = src.to_vec();
    out.sort_unstable_by_key(|tc| tc.id.0);
    out.dedup_by(|a, b| a == b);
    out
}

fn dedup_lists(src: &[Rc<Cell<bool>>]) -> Vec<Rc<Cell<bool>>> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Rc<Cell<bool>>> = src.to_vec();
    out.sort_unstable_by_key(Rc::as_ptr);
    out.dedup_by(|a, b| Rc::ptr_eq(a, b));
    out
}

fn dedup_stamps(src: &[(ObjId, proof::Stamp)]) -> Vec<(ObjId, proof::Stamp)> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(ObjId, proof::Stamp)> = src.to_vec();
    out.sort_unstable_by_key(|&(id, _)| id.0);
    out.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    out
}

fn dedup_icon_resources(src: &[(ObjId, ResourceFile)]) -> Vec<(ObjId, ResourceFile)> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(ObjId, ResourceFile)> = src.to_vec();
    out.sort_unstable_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| a.1.cmp(&b.1)));
    out.dedup();
    out
}

struct ChunkEntry {
    pass: u64,
    full_pass: u64,
    grid_chunk_rev: u64,
    content_rev: u64,
    /// Cross-pass chunk witness covering all populated tiles in `payload`.
    flat_valid: bool,
    flat_interned_epoch: Cell<u64>,
    /// Deduplicated chunk-level flat deps for O(unique) cross-pass `validate_flat`.
    chunk_lists: Vec<Rc<Cell<bool>>>,
    chunk_children: Vec<(ObjId, proof::Stamp)>,
    chunk_turf_children: Vec<proof::TurfChildDep>,
    chunk_interned: Vec<(ObjId, proof::Stamp)>,
    chunk_icon_resources: Vec<(ObjId, ResourceFile)>,
    /// Per-tile flat dep storage for zero-pointer-chase surgical reuse when a chunk rebuilds.
    tile_lists: Vec<Rc<Cell<bool>>>,
    tile_children: Vec<(ObjId, proof::Stamp)>,
    tile_turf_children: Vec<proof::TurfChildDep>,
    tile_interned: Vec<(ObjId, proof::Stamp)>,
    tile_icon_resources: Vec<(ObjId, ResourceFile)>,
    /// Multi-turf tiles excluded into `payload.multi_mask` (validated without poisoning the chunk).
    multi_tiles: Vec<ObjId>,
    /// Bounded set of visible-only non-flat tiles (e.g. active animation) validated per-row.
    non_flat_tiles: Vec<(u8, u8)>,
    /// Dense index from `ly * 16 + lx` into `turf_witnesses` (`u16::MAX` if empty or unpopulated).
    tile_witness_idx: [u16; CHUNK_SIZE * CHUNK_SIZE],
    turf_witnesses: Vec<TurfWitness>,
    movable_witnesses: Vec<(ObjId, proof::Stamp)>,
    payload: Rc<ChunkPayload>,
}

impl ChunkEntry {
    #[inline]
    fn chunk_deps_ok(&self, vm: &Vm) -> bool {
        if !self.chunk_interned.is_empty() {
            if vm.interned_appearance_changes == u64::MAX {
                return false;
            }
            if self.flat_interned_epoch.get() != vm.interned_appearance_changes {
                if !self
                    .chunk_interned
                    .iter()
                    .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
                {
                    return false;
                }
                self.flat_interned_epoch.set(vm.interned_appearance_changes);
            }
        }
        self.chunk_lists.iter().all(|v| v.get())
            && self
                .chunk_children
                .iter()
                .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
            && self.chunk_turf_children.iter().all(|tc| tc.current(vm))
            && (self.chunk_icon_resources.is_empty()
                || self.chunk_icon_resources.iter().all(|(id, file)| {
                    vm.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)
                }))
    }

    /// Validate an entire chunk across ticks without touching `Tiles` or `Builder`.
    fn validate_flat(
        &self,
        vm: &Vm,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        builder_inputs: &mut Vec<proof::Input>,
    ) -> bool {
        if !self.flat_valid || self.grid_chunk_rev == 0 {
            return false;
        }
        let key = self.payload.key;
        if self.grid_chunk_rev != vm.grid.view_chunk_rev(key.z, key.cx, key.cy) {
            return false;
        }
        if !self.chunk_deps_ok(vm) {
            return false;
        }
        let has_multi = chunk_has_multi;
        if !self.multi_tiles.is_empty()
            && (!has_multi || !self.multi_tiles.iter().all(|id| multi_turfs.contains(id)))
        {
            return false;
        }
        for tw in &self.turf_witnesses {
            if has_multi && multi_turfs.contains(&tw.turf_id) {
                return false;
            }
            let Some(t) = vm.obj(tw.turf_id) else {
                return false;
            };
            if !tw.turf_stamp.current(vm, t) {
                return false;
            }
            if t.contents.len() != tw.contents_len as usize {
                return false;
            }
            let ms = tw.mov_start as usize;
            let ml = tw.mov_len as usize;
            let expected = &self.movable_witnesses[ms..ms + ml];
            for (cid, &(eid, estamp)) in t.contents.iter().zip(expected.iter()) {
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
        }
        if !self.non_flat_tiles.is_empty() {
            let icon_size = key.icon_size;
            for &(ly, lx) in &self.non_flat_tiles {
                let Some(rows) = self.payload.tile_rows(usize::from(ly), usize::from(lx)) else {
                    return false;
                };
                if !rows.iter().all(|row| row.world_deps_valid(vm, icon_size, builder_inputs)) {
                    return false;
                }
            }
        }
        true
    }

    /// Check whether a single previously populated tile `(ly, lx)` is completely unchanged
    /// and its retained `Handle`s in `self.payload` can be reused directly without `Tiles`/`Builder`.
    fn tile_reusable(
        &self,
        vm: &Vm,
        builder_inputs: &mut Vec<proof::Input>,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        chunk_has_multi: bool,
        ly: usize,
        lx: usize,
        turf_id: ObjId,
        deps_already_valid: bool,
    ) -> bool {
        let bit = 1u16 << lx;
        if (self.payload.populated_mask[ly] & bit) == 0 || (self.payload.multi_mask[ly] & bit) != 0 {
            return false;
        }
        let local_idx = ly * CHUNK_SIZE + lx;
        let wi = self.tile_witness_idx[local_idx];
        if wi == u16::MAX {
            // Previously empty turf slot — still reusable iff turf_id is still absent (0).
            return turf_id.0 == 0;
        }
        let tw = &self.turf_witnesses[usize::from(wi)];
        if tw.turf_id != turf_id {
            return false;
        }
        if chunk_has_multi && multi_turfs.contains(&turf_id) {
            return false;
        }
        let Some(t) = vm.obj(turf_id) else {
            return false;
        };
        if !tw.turf_stamp.current(vm, t) || t.contents.len() != tw.contents_len as usize {
            return false;
        }
        let ms = tw.mov_start as usize;
        let ml = tw.mov_len as usize;
        let expected = &self.movable_witnesses[ms..ms + ml];
        for (cid, &(eid, estamp)) in t.contents.iter().zip(expected.iter()) {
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
            if deps_already_valid {
                return true;
            }
            let ls = tw.lists_start as usize;
            let ll = tw.lists_len as usize;
            if !self.tile_lists[ls..ls + ll].iter().all(|v| v.get()) {
                return false;
            }
            let cs = tw.children_start as usize;
            let cl = tw.children_len as usize;
            if !self.tile_children[cs..cs + cl]
                .iter()
                .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
            {
                return false;
            }
            let tcs = tw.turf_children_start as usize;
            let tcl = tw.turf_children_len as usize;
            if tcl != 0 && !self.tile_turf_children[tcs..tcs + tcl].iter().all(|tc| tc.current(vm)) {
                return false;
            }
            let is = tw.interned_start as usize;
            let il = tw.interned_len as usize;
            if il != 0 {
                if vm.interned_appearance_changes == u64::MAX {
                    return false;
                }
                if self.flat_interned_epoch.get() != vm.interned_appearance_changes
                    && !self.tile_interned[is..is + il]
                        .iter()
                        .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
                {
                    return false;
                }
            }
            let ics = tw.icons_start as usize;
            let icl = tw.icons_len as usize;
            if icl != 0
                && !self.tile_icon_resources[ics..ics + icl].iter().all(|(id, file)| {
                    vm.ext.icons.get(id).and_then(|i| i.ready_resource()) == Some(file)
                })
            {
                return false;
            }
            return true;
        }
        let Some(old_rows) = self.payload.tile_rows(ly, lx) else {
            return false;
        };
        let icon_size = self.payload.key.icon_size;
        old_rows.iter().all(|row| row.world_deps_valid(vm, icon_size, builder_inputs))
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
    chunks: HashMap<ChunkKey, ChunkEntry>,
    /// Per-pass union of active viewer viewport rectangles per `(z, cx, cy)`.
    /// Used on cold clear chunks to build the full visible union ONCE for all viewers.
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

    /// Advance the in-pass epoch after an early single-client observer subpass
    /// without evicting other clients' cached chunks.
    pub fn finish_subpass(&mut self) {
        self.viewport_hints.clear();
        self.pass = self.pass.checked_add(1).expect("chunk fanout pass overflow");
    }

    /// Evict chunks untouched during the finished full tick pass and advance both counters.
    pub fn clear(&mut self) {
        let finished_full = self.full_pass;
        self.chunks.retain(|_, entry| entry.full_pass == finished_full);
        self.viewport_hints.clear();
        self.pass = self.pass.checked_add(1).expect("chunk fanout pass overflow");
        self.full_pass = self.full_pass.checked_add(1).expect("chunk fanout full_pass overflow");
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Obtain an immutable `Rc<ChunkPayload>` covering every tile bit set in `needed_mask`.
    ///
    /// - Fast path 1 (in-pass hit): `entry.pass == self.pass` and `populated_mask` already covers
    ///   `needed_mask` -> O(1) `Rc::clone` with zero VM inspection.
    /// - Fast path 2 (cross-pass flat witness hit): chunk was populated on a previous pass,
    ///   `populated_mask` covers `needed_mask`, and `validate_flat` succeeds -> O(chunk) sequential
    ///   check, reuses the exact same `Rc<ChunkPayload>` with zero rebuild.
    /// - Rebuild / expansion path: when `fill_all` is true (`EyeSight::All`), pre-populates the
    ///   full 16×16 chunk once so panning ghosts never rebuild on every leading-edge step; also
    ///   surgically reuses unchanged tiles and preserves `lights_cache` entries for reused tiles!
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
        budget: &Rc<Budget>,
    ) -> Option<Rc<ChunkPayload>> {
        if mask_is_empty(&needed_mask) {
            return None;
        }
        let pass = self.pass;
        let full_pass = self.full_pass;

        // Fast path 1 & 2: existing cache entry already covers `needed_mask`.
        let mut prev_tiles_valid = false;
        if let Some(entry) = self.chunks.get_mut(&key) {
            let covered = masks_cover(&entry.payload.populated_mask, &needed_mask);
            if entry.pass == pass {
                if covered {
                    entry.full_pass = full_pass;
                    self.stats.in_pass_hits += 1;
                    return Some(Rc::clone(&entry.payload));
                }
                prev_tiles_valid = true;
            } else if entry.validate_flat(vm, multi_turfs, chunk_has_multi, &mut builder.inputs) {
                if covered {
                    entry.pass = pass;
                    entry.full_pass = full_pass;
                    self.stats.cross_pass_revalidations += 1;
                    return Some(Rc::clone(&entry.payload));
                }
                prev_tiles_valid = true;
            }
        } else if self.chunks.len() >= MAX_CHUNKS {
            return None;
        }

        // Rebuild / grow chunk payload cleanly on demand.
        self.stats.rebuilds += 1;
        let prev = self.chunks.remove(&key);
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
            global_light_rev,
            chunk_light_rev,
            ty_default_light,
            budget,
            prev,
        );
        let payload = Rc::clone(&entry.payload);
        self.chunks.insert(key, entry);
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
        global_light_rev: u64,
        chunk_light_rev: u64,
        ty_default_light: &mut Vec<(usize, bool)>,
        budget: &Rc<Budget>,
        prev: Option<ChunkEntry>,
    ) -> ChunkEntry {
        let pass = self.pass;
        let full_pass = self.full_pass;
        let grid_chunk_rev = vm.grid.view_chunk_rev(key.z, key.cx, key.cy);
        let base_x = chunk_origin(key.cx);
        let base_y = chunk_origin(key.cy);
        let see = f32::from_bits(key.see_bits);

        // For `EyeSight::All` (unoccluded ghosts), pre-populate all in-bounds tiles of the
        // 16×16 chunk once so panning across the chunk hits Fast Path 1/2 with 0 rebuilds.
        // Otherwise union previous populated mask (from same or preceding full tick) and
        // viewport hints on clear chunks.
        let mut target_mask = if fill_all { [0xFFFF; CHUNK_SIZE] } else { needed_mask };
        if !fill_all {
            if let Some(ref old) = prev {
                if old.full_pass == full_pass || old.full_pass.saturating_add(1) == full_pass {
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

        // Check whether previous entry's global flat deps (lists/children/interned) are intact so
        // surgical tile reuse can skip per-tile dep checks on unchanged flat tiles.
        let prev_deps_all_ok = prev_tiles_valid || prev.as_ref().is_some_and(|old| old.chunk_deps_ok(vm));

        let mut rows_out: Vec<Handle> = Vec::with_capacity(
            prev.as_ref().map_or(256, |p| p.payload.rows.len().max(64)),
        );
        let mut row_starts = [0u32; CHUNK_SIZE];
        let mut tile_ends = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
        let mut multi_mask = [0u16; CHUNK_SIZE];
        let mut reused_mask = [0u16; CHUNK_SIZE];
        let mut built_non_multi_mask = [0u16; CHUNK_SIZE];

        let mut flat_valid = grid_chunk_rev != 0;
        let mut tile_lists: Vec<Rc<Cell<bool>>> = Vec::new();
        let mut tile_children: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let mut tile_turf_children: Vec<proof::TurfChildDep> = Vec::new();
        let mut tile_interned: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let mut tile_icon_resources: Vec<(ObjId, ResourceFile)> = Vec::new();
        let mut multi_tiles: Vec<ObjId> = Vec::new();
        let mut non_flat_tiles: Vec<(u8, u8)> = Vec::new();
        let mut tile_witness_idx = [u16::MAX; CHUNK_SIZE * CHUNK_SIZE];
        let mut turf_witnesses: Vec<TurfWitness> = Vec::new();
        let mut movable_witnesses: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let has_multi_chunk = chunk_has_multi;

        for ly in 0..CHUNK_SIZE {
            row_starts[ly] = rows_out.len() as u32;
            let rmask = target_mask[ly];
            if rmask == 0 {
                tile_ends[ly].fill(rows_out.len() as u32);
                continue;
            }
            let wy = base_y + ly as i32;
            // Drawing can mutably borrow the VM. Snapshot just the active
            // IDs on the stack before releasing the immutable grid borrow.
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
                let Some(turf_id) = turfs[lx] else {
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                };

                // Surgical reuse: if this tile existed in `prev` and is completely untouched,
                // reuse its retained `Handle`s directly without invoking `Tiles`/`Builder`.
                let reused = prev.as_ref().is_some_and(|old| {
                    let local_idx = ly * CHUNK_SIZE + lx;
                    if prev_tiles_valid
                        && (old.payload.populated_mask[ly] & bit) != 0
                        && (old.payload.multi_mask[ly] & bit) == 0
                        && old.tile_witness_idx[local_idx] != u16::MAX
                        && old.turf_witnesses[usize::from(old.tile_witness_idx[local_idx])].turf_id == turf_id
                    {
                        return true;
                    }
                    old.tile_reusable(vm, &mut builder.inputs, multi_turfs, has_multi_chunk, ly, lx, turf_id, prev_deps_all_ok)
                });
                if reused {
                    reused_mask[ly] |= bit;
                    let old = prev.as_ref().unwrap();
                    let old_rows = old.payload.tile_rows(ly, lx).unwrap();
                    rows_out.extend_from_slice(old_rows);
                    self.stats.surgical_tile_reuses += 1;

                    let local_idx = ly * CHUNK_SIZE + lx;
                    let old_wi = usize::from(old.tile_witness_idx[local_idx]);
                    let old_tw = old.turf_witnesses[old_wi];
                    let mov_start = movable_witnesses.len() as u32;
                    let old_ms = old_tw.mov_start as usize;
                    let old_ml = old_tw.mov_len as usize;
                    movable_witnesses.extend_from_slice(&old.movable_witnesses[old_ms..old_ms + old_ml]);

                    let (
                        lists_start,
                        lists_len,
                        children_start,
                        children_len,
                        turf_children_start,
                        turf_children_len,
                        interned_start,
                        interned_len,
                        icons_start,
                        icons_len,
                    ) = if old_tw.tile_flat_ok {
                        let ls = tile_lists.len() as u32;
                        let ols = old_tw.lists_start as usize;
                        let oll = old_tw.lists_len as usize;
                        tile_lists.extend_from_slice(&old.tile_lists[ols..ols + oll]);

                        let cs = tile_children.len() as u32;
                        let ocs = old_tw.children_start as usize;
                        let ocl = old_tw.children_len as usize;
                        tile_children.extend_from_slice(&old.tile_children[ocs..ocs + ocl]);

                        let tcs = tile_turf_children.len() as u32;
                        let otcs = old_tw.turf_children_start as usize;
                        let otcl = old_tw.turf_children_len as usize;
                        tile_turf_children.extend_from_slice(&old.tile_turf_children[otcs..otcs + otcl]);

                        let is = tile_interned.len() as u32;
                        let ois = old_tw.interned_start as usize;
                        let oil = old_tw.interned_len as usize;
                        tile_interned.extend_from_slice(&old.tile_interned[ois..ois + oil]);

                        let ics = tile_icon_resources.len() as u32;
                        let oics = old_tw.icons_start as usize;
                        let oicl = old_tw.icons_len as usize;
                        tile_icon_resources.extend_from_slice(&old.tile_icon_resources[oics..oics + oicl]);

                        (
                            ls,
                            old_tw.lists_len,
                            cs,
                            old_tw.children_len,
                            tcs,
                            old_tw.turf_children_len,
                            is,
                            old_tw.interned_len,
                            ics,
                            old_tw.icons_len,
                        )
                    } else {
                        if non_flat_tiles.len() < MAX_NON_FLAT_TILES_PER_CHUNK {
                            non_flat_tiles.push((ly as u8, lx as u8));
                        } else {
                            flat_valid = false;
                        }
                        (0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
                    };
                    tile_witness_idx[local_idx] = turf_witnesses.len() as u16;
                    turf_witnesses.push(TurfWitness {
                        turf_id,
                        turf_stamp: old_tw.turf_stamp,
                        contents_len: old_tw.contents_len,
                        mov_start,
                        mov_len: old_tw.mov_len,
                        tile_flat_ok: old_tw.tile_flat_ok,
                        lists_start,
                        lists_len,
                        children_start,
                        children_len,
                        turf_children_start,
                        turf_children_len,
                        interned_start,
                        interned_len,
                        icons_start,
                        icons_len,
                    });
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                }

                // Fresh / dirty tile build via existing `Tiles` + `Builder` (guarantees identical rows).
                if let Some(tile) = tiles.at_turf(vm, turf_id, (wx, wy, key.z)) {
                    if tile.multi || (has_multi_chunk && multi_turfs.contains(&turf_id)) {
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

                    // Record per-tile witness for future cross-pass chunk validation & surgical reuse.
                    let mut recorded_witness = false;
                    if let Some(t_obj) = vm.obj(turf_id) {
                        let turf_stamp = proof::Stamp::of(vm, t_obj);
                        if turf_stamp.reusable() {
                            let mov_start = movable_witnesses.len() as u32;
                            let mut mov_ok = true;
                            let mut mov_count = 0usize;
                            for cid in t_obj.contents.iter() {
                                if let Some(co) = vm.obj(cid) {
                                    let st = proof::Stamp::of_non_turf(co);
                                    if st.reusable() && mov_count < usize::from(u16::MAX) {
                                        movable_witnesses.push((cid, st));
                                        mov_count += 1;
                                        continue;
                                    }
                                }
                                mov_ok = false;
                                break;
                            }
                            if mov_ok && mov_count == t_obj.contents.len() {
                                if let Some((t_lists, t_children, t_turf_children, t_interned, t_icons)) =
                                    tile.flat_deps()
                                {
                                    if t_lists.len() <= usize::from(u16::MAX)
                                        && t_children.len() <= usize::from(u16::MAX)
                                        && t_turf_children.len() <= usize::from(u16::MAX)
                                        && t_interned.len() <= usize::from(u16::MAX)
                                        && t_icons.len() <= usize::from(u16::MAX)
                                    {
                                        let lists_start = tile_lists.len() as u32;
                                        tile_lists.extend_from_slice(t_lists);
                                        let children_start = tile_children.len() as u32;
                                        tile_children.extend_from_slice(t_children);
                                        let turf_children_start = tile_turf_children.len() as u32;
                                        tile_turf_children.extend_from_slice(t_turf_children);
                                        let interned_start = tile_interned.len() as u32;
                                        tile_interned.extend_from_slice(t_interned);
                                        let icons_start = tile_icon_resources.len() as u32;
                                        tile_icon_resources.extend_from_slice(t_icons);
                                        let local_idx = ly * CHUNK_SIZE + lx;
                                        tile_witness_idx[local_idx] = turf_witnesses.len() as u16;
                                        turf_witnesses.push(TurfWitness {
                                            turf_id,
                                            turf_stamp,
                                            contents_len: mov_count as u32,
                                            mov_start,
                                            mov_len: mov_count as u16,
                                            tile_flat_ok: true,
                                            lists_start,
                                            lists_len: t_lists.len() as u16,
                                            children_start,
                                            children_len: t_children.len() as u16,
                                            turf_children_start,
                                            turf_children_len: t_turf_children.len() as u16,
                                            interned_start,
                                            interned_len: t_interned.len() as u16,
                                            icons_start,
                                            icons_len: t_icons.len() as u16,
                                        });
                                        recorded_witness = true;
                                    }
                                } else if !tile.drawn_has_omitted()
                                    && non_flat_tiles.len() < MAX_NON_FLAT_TILES_PER_CHUNK
                                {
                                    // Visible-only non-flat tile (e.g. animated atom or Proof::Graph):
                                    // validate just this tile per-row without poisoning the other 255 tiles.
                                    non_flat_tiles.push((ly as u8, lx as u8));
                                    let local_idx = ly * CHUNK_SIZE + lx;
                                    tile_witness_idx[local_idx] = turf_witnesses.len() as u16;
                                    turf_witnesses.push(TurfWitness {
                                        turf_id,
                                        turf_stamp,
                                        contents_len: mov_count as u32,
                                        mov_start,
                                        mov_len: mov_count as u16,
                                        tile_flat_ok: false,
                                        lists_start: 0,
                                        lists_len: 0,
                                        children_start: 0,
                                        children_len: 0,
                                        turf_children_start: 0,
                                        turf_children_len: 0,
                                        interned_start: 0,
                                        interned_len: 0,
                                        icons_start: 0,
                                        icons_len: 0,
                                    });
                                    recorded_witness = true;
                                }
                            }
                            if !recorded_witness {
                                movable_witnesses.truncate(mov_start as usize);
                            }
                        }
                    }
                    if !recorded_witness {
                        flat_valid = false;
                    }
                }
                tile_ends[ly][lx] = rows_out.len() as u32;
            }
        }

        let chunk_lists = dedup_lists(&tile_lists);
        let chunk_children = dedup_stamps(&tile_children);
        let chunk_turf_children = dedup_turf_children(&tile_turf_children);
        let chunk_interned = dedup_stamps(&tile_interned);
        let chunk_icon_resources = dedup_icon_resources(&tile_icon_resources);
        let flat_interned_epoch = Cell::new(if chunk_interned.is_empty() { 0 } else { vm.interned_appearance_changes });

        let content_rev = prev.as_ref().map_or(1, |p| p.content_rev.wrapping_add(1).max(1));
        // Reuse previous Rc<ChunkPayload> if masks, offsets, and every Handle pointer match identically.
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
            // Preserve `lights_cache` entries for surgically reused tiles and incrementally
            // scan only freshly built non-multi tiles in exact row-major `(ly, lx)` order.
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
                                && (old_entries[old_idx].0, old_entries[old_idx].1) < key_pos
                            {
                                old_idx += 1;
                            }
                            if (reused_mask[ly] & bit) != 0 {
                                while old_idx < old_entries.len()
                                    && (old_entries[old_idx].0, old_entries[old_idx].1) == key_pos
                                {
                                    merged.push(old_entries[old_idx]);
                                    old_idx += 1;
                                }
                            } else {
                                let start = if lx == 0 {
                                    row_starts[ly]
                                } else {
                                    tile_ends[ly][lx - 1]
                                } as usize;
                                let end = tile_ends[ly][lx] as usize;
                                for row in &rows_out[start..end] {
                                    if let Some(o) = vm.obj(row.id) {
                                        if o.kind == Kind::Mob
                                            || super::eval_obj_has_light_power(o, ty_default_light)
                                        {
                                            merged.push((ly as u8, lx as u8, row.id));
                                        }
                                    }
                                }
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
                lights_cache,
            })
        };

        ChunkEntry {
            pass,
            full_pass,
            grid_chunk_rev,
            content_rev,
            flat_valid,
            flat_interned_epoch,
            chunk_lists,
            chunk_children,
            chunk_turf_children,
            chunk_interned,
            chunk_icon_resources,
            tile_lists,
            tile_children,
            tile_turf_children,
            tile_interned,
            tile_icon_resources,
            multi_tiles,
            non_flat_tiles,
            tile_witness_idx,
            turf_witnesses,
            movable_witnesses,
            payload,
        }
    }
}
