//! 16×16 spatial chunk zero-copy fan-out cache (`ChunkFanoutCache`).
//!
//! Partitions each Z-level into `16×16` tile chunks keyed by `(z, cx, cy, locale, see, icon_size)`.
//! When 50–400 players crowd the same station hall, bar, or shuttle, each visible chunk is
//! validated and bundled ONCE into an immutable `Arc<ChunkPayload>` (with per-tile row offsets,
//! flat dependency witness, and lazily pre-encoded `DMRB` v1 binary chunk bytes), and every
//! overlapping viewer extracts zero-copy `&[Handle]` horizontal spans directly in exact
//! row-major `(y, x)` wire order.
//!
//! Offscreen or occluded tiles are never serialized: `populated_mask` tracks only tiles
//! actually requested by at least one viewer.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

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
    /// Lazily pre-encoded `DMRB` v1 binary chunk row bytes (`Send + Sync`), built once per dirty chunk.
    pub binary_rows: OnceLock<Arc<[u8]>>,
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

    /// Lazily encode this chunk's rows into compact `DMRB` v1 binary chunk bytes once per dirty chunk.
    #[allow(dead_code)]
    pub fn preencoded_binary(&self, dict: &dictionary::Dictionary) -> Arc<[u8]> {
        Arc::clone(self.binary_rows.get_or_init(|| {
            let ox = chunk_origin(self.key.cx);
            let oy = chunk_origin(self.key.cy);
            Arc::from(super::binary_wire::encode_chunk_handles(ox, oy, &self.rows, dict))
        }))
    }
}

#[derive(Clone, Copy)]
struct TurfWitness {
    turf_id: ObjId,
    turf_stamp: proof::Stamp,
    contents_len: u32,
    mov_start: u32,
    mov_len: u16,
    tile_flat_ok: bool,
}

struct ChunkEntry {
    pass: u64,
    grid_chunk_rev: u64,
    content_rev: u64,
    /// Cross-pass flat chunk witness covering all populated tiles in `payload`.
    flat_valid: bool,
    flat_interned_epoch: Option<u64>,
    flat_lists: Vec<Rc<Cell<bool>>>,
    flat_children: Vec<(ObjId, proof::Stamp)>,
    /// Dense index from `ly * 16 + lx` into `turf_witnesses` (`u16::MAX` if empty or unpopulated).
    tile_witness_idx: [u16; CHUNK_SIZE * CHUNK_SIZE],
    turf_witnesses: Vec<TurfWitness>,
    movable_witnesses: Vec<(ObjId, proof::Stamp)>,
    payload: Arc<ChunkPayload>,
}

impl ChunkEntry {
    /// Validate an entire chunk across ticks without touching `Tiles` or `Builder`.
    fn validate_flat(&self, vm: &Vm, multi_turfs: &crate::fast::HashSet<ObjId>) -> bool {
        if !self.flat_valid || self.grid_chunk_rev == 0 {
            return false;
        }
        let key = self.payload.key;
        if self.grid_chunk_rev != vm.grid.chunk_rev(key.z, key.cx, key.cy) {
            return false;
        }
        if let Some(epoch) = self.flat_interned_epoch {
            if epoch != vm.interned_appearance_changes || epoch == u64::MAX {
                return false;
            }
        }
        if !self.flat_lists.iter().all(|v| v.get()) {
            return false;
        }
        if !self.flat_children.iter().all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o))) {
            return false;
        }
        let has_multi = !multi_turfs.is_empty();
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
        true
    }

    /// Check whether a single previously populated tile `(ly, lx)` is completely unchanged
    /// and its retained `Handle`s in `self.payload` can be reused directly without `Tiles`/`Builder`.
    fn tile_reusable(
        &self,
        vm: &Vm,
        builder_inputs: &mut Vec<proof::Input>,
        multi_turfs: &crate::fast::HashSet<ObjId>,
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
        if tw.turf_id != turf_id || !tw.tile_flat_ok {
            return false;
        }
        if !multi_turfs.is_empty() && multi_turfs.contains(&turf_id) {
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
        if deps_already_valid {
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

    /// Evict chunks untouched during the finished pass and advance the pass counter.
    pub fn clear(&mut self) {
        let finished = self.pass;
        self.chunks.retain(|_, entry| entry.pass == finished);
        self.viewport_hints.clear();
        self.pass = self.pass.checked_add(1).expect("chunk fanout pass overflow");
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Obtain an immutable `Arc<ChunkPayload>` covering every tile bit set in `needed_mask`.
    ///
    /// - Fast path 1 (in-pass hit): `entry.pass == self.pass` and `populated_mask` already covers
    ///   `needed_mask` -> O(1) `Arc::clone` with zero VM inspection.
    /// - Fast path 2 (cross-pass flat witness hit): chunk was populated on the previous pass,
    ///   `populated_mask` covers `needed_mask`, and `validate_flat` succeeds -> O(chunk) sequential
    ///   check, reuses the exact same `Arc<ChunkPayload>` (including `binary_rows`) with zero rebuild.
    /// - Rebuild path: refreshes ONLY dirty or newly requested tiles (surgically reusing unchanged
    ///   tiles' `Handle`s from the previous payload!), builds ONE `Arc<ChunkPayload>` for all viewers.
    #[allow(clippy::too_many_arguments)]
    pub fn get_or_populate(
        &mut self,
        vm: &mut Vm,
        tiles: &mut tiles::Tiles,
        builder: &mut rows::Builder,
        multi_turfs: &crate::fast::HashSet<ObjId>,
        client: ObjId,
        key: ChunkKey,
        needed_mask: [u16; CHUNK_SIZE],
        budget: &Rc<Budget>,
    ) -> Option<Arc<ChunkPayload>> {
        if mask_is_empty(&needed_mask) {
            return None;
        }
        let pass = self.pass;

        // Fast path 1 & 2: existing cache entry already covers `needed_mask`.
        if let Some(entry) = self.chunks.get_mut(&key) {
            if entry.pass == pass && masks_cover(&entry.payload.populated_mask, &needed_mask) {
                self.stats.in_pass_hits += 1;
                return Some(Arc::clone(&entry.payload));
            }
            if entry.pass != pass
                && masks_cover(&entry.payload.populated_mask, &needed_mask)
                && entry.validate_flat(vm, multi_turfs)
            {
                entry.pass = pass;
                self.stats.cross_pass_revalidations += 1;
                return Some(Arc::clone(&entry.payload));
            }
        } else if self.chunks.len() >= MAX_CHUNKS {
            return None;
        }

        // Rebuild / grow chunk payload cleanly on demand.
        self.stats.rebuilds += 1;
        let prev = self.chunks.remove(&key);
        let entry = self.build_entry(vm, tiles, builder, multi_turfs, client, key, needed_mask, budget, prev);
        let payload = Arc::clone(&entry.payload);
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
        client: ObjId,
        key: ChunkKey,
        needed_mask: [u16; CHUNK_SIZE],
        budget: &Rc<Budget>,
        prev: Option<ChunkEntry>,
    ) -> ChunkEntry {
        let pass = self.pass;
        let grid_chunk_rev = vm.grid.chunk_rev(key.z, key.cx, key.cy);
        let base_x = chunk_origin(key.cx);
        let base_y = chunk_origin(key.cy);
        let see = f32::from_bits(key.see_bits);

        // Union previous populated mask (from same pass or immediately preceding pass) with newly
        // requested mask so dirty-chunk rebuilds materialize the hall ONCE for all 50–400 viewers.
        // On cold clear chunks (no opaque tiles), also include the pass's viewport union hint so
        // even Tick 0 builds each clear chunk literally once!
        let mut target_mask = needed_mask;
        if let Some(ref old) = prev {
            if old.pass == pass || old.pass.saturating_add(1) == pass {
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

        // Check whether previous entry's global flat deps (lists/children/interned) are intact so
        // surgical tile reuse can skip `world_deps_valid` on unchanged tiles.
        let prev_deps_all_ok = prev.as_ref().is_some_and(|old| {
            old.flat_valid
                && old
                    .flat_interned_epoch
                    .is_none_or(|e| e == vm.interned_appearance_changes && e != u64::MAX)
                && old.flat_lists.iter().all(|v| v.get())
                && old
                    .flat_children
                    .iter()
                    .all(|&(id, stamp)| vm.obj(id).is_some_and(|o| stamp.current_non_turf(o)))
        });

        let mut rows_out: Vec<Handle> = Vec::with_capacity(
            prev.as_ref().map_or(256, |p| p.payload.rows.len().max(64)),
        );
        let mut row_starts = [0u32; CHUNK_SIZE];
        let mut tile_ends = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
        let mut multi_mask = [0u16; CHUNK_SIZE];

        let mut flat_valid = grid_chunk_rev != 0;
        let mut flat_has_interned = false;
        let mut flat_lists: Vec<Rc<Cell<bool>>> = Vec::new();
        let mut flat_children: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let mut tile_witness_idx = [u16::MAX; CHUNK_SIZE * CHUNK_SIZE];
        let mut turf_witnesses: Vec<TurfWitness> = Vec::new();
        let mut movable_witnesses: Vec<(ObjId, proof::Stamp)> = Vec::new();
        let has_multi_world = !multi_turfs.is_empty();

        for ly in 0..CHUNK_SIZE {
            row_starts[ly] = rows_out.len() as u32;
            let rmask = target_mask[ly];
            if rmask == 0 {
                tile_ends[ly].fill(rows_out.len() as u32);
                continue;
            }
            let wy = base_y + ly as i32;
            for lx in 0..CHUNK_SIZE {
                let bit = 1u16 << lx;
                if (rmask & bit) == 0 {
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                }
                let wx = base_x + lx as i32;
                let turf_opt = {
                    let row_slice = vm.grid.row_slice(wy, key.z);
                    vm.grid.get_in_row(row_slice, wx, wy, key.z)
                };
                let Some(turf_id) = turf_opt else {
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                };

                // Surgical reuse: if this tile existed in `prev` and is completely untouched,
                // reuse its retained `Handle`s directly without invoking `Tiles`/`Builder`.
                let reused = prev.as_ref().is_some_and(|old| {
                    old.tile_reusable(vm, &mut builder.inputs, multi_turfs, ly, lx, turf_id, prev_deps_all_ok)
                });
                if reused {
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

                    let mut tile_flat_ok = old_tw.tile_flat_ok;
                    if flat_valid && tile_flat_ok {
                        for row in old_rows {
                            if !row.extract_flat_deps(
                                vm,
                                key.icon_size,
                                &mut flat_lists,
                                &mut flat_children,
                                &mut flat_has_interned,
                            ) {
                                tile_flat_ok = false;
                                flat_valid = false;
                                break;
                            }
                        }
                    }
                    tile_witness_idx[local_idx] = turf_witnesses.len() as u16;
                    turf_witnesses.push(TurfWitness {
                        turf_id,
                        turf_stamp: old_tw.turf_stamp,
                        contents_len: old_tw.contents_len,
                        mov_start,
                        mov_len: old_tw.mov_len,
                        tile_flat_ok,
                    });
                    tile_ends[ly][lx] = rows_out.len() as u32;
                    continue;
                }

                // Fresh / dirty tile build via existing `Tiles` + `Builder` (guarantees identical rows).
                if let Some(tile) = tiles.at_turf(vm, turf_id, (wx, wy, key.z)) {
                    if tile.multi || (has_multi_world && multi_turfs.contains(&turf_id)) {
                        multi_mask[ly] |= bit;
                        flat_valid = false;
                        tile_ends[ly][lx] = rows_out.len() as u32;
                        continue;
                    }
                    let drawn = tile.drawn(vm, builder, client, key.locale, key.z, see, key.icon_size, budget);
                    rows_out.extend_from_slice(drawn);

                    // Record per-tile witness for future cross-pass chunk validation & surgical reuse.
                    let mut tile_flat_ok = false;
                    if let Some((t_epoch, t_lists, t_children)) = tile.flat_deps() {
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
                                    tile_flat_ok = true;
                                    if t_epoch.is_some() {
                                        flat_has_interned = true;
                                    }
                                    flat_lists.extend_from_slice(t_lists);
                                    flat_children.extend_from_slice(t_children);
                                    let local_idx = ly * CHUNK_SIZE + lx;
                                    tile_witness_idx[local_idx] = turf_witnesses.len() as u16;
                                    turf_witnesses.push(TurfWitness {
                                        turf_id,
                                        turf_stamp,
                                        contents_len: mov_count as u32,
                                        mov_start,
                                        mov_len: mov_count as u16,
                                        tile_flat_ok: true,
                                    });
                                } else {
                                    movable_witnesses.truncate(mov_start as usize);
                                }
                            }
                        }
                    }
                    if !tile_flat_ok {
                        flat_valid = false;
                    }
                }
                tile_ends[ly][lx] = rows_out.len() as u32;
            }
        }

        // Deduplicate list watchers so chunk validation checks each aliased list only once.
        if flat_valid && flat_lists.len() > 1 {
            flat_lists.sort_unstable_by_key(Rc::as_ptr);
            flat_lists.dedup_by(|a, b| Rc::ptr_eq(a, b));
        } else if !flat_valid {
            flat_lists.clear();
            flat_children.clear();
        }
        let flat_interned_epoch = (flat_valid && flat_has_interned).then_some(vm.interned_appearance_changes);

        let content_rev = prev.as_ref().map_or(1, |p| p.content_rev.wrapping_add(1).max(1));
        // Reuse previous Arc<ChunkPayload> if masks, offsets, and every Handle pointer match identically.
        let payload = if let Some(old) = prev.filter(|p| {
            p.payload.populated_mask == target_mask
                && p.payload.multi_mask == multi_mask
                && p.payload.row_starts == row_starts
                && p.payload.tile_ends == tile_ends
                && p.payload.rows.len() == rows_out.len()
                && p.payload.rows.iter().zip(rows_out.iter()).all(|(a, b)| Rc::ptr_eq(a, b))
        }) {
            old.payload
        } else {
            Arc::new(ChunkPayload {
                key,
                grid_chunk_rev,
                content_rev,
                populated_mask: target_mask,
                multi_mask,
                row_starts,
                tile_ends,
                rows: rows_out.into_boxed_slice(),
                binary_rows: OnceLock::new(),
            })
        };

        ChunkEntry {
            pass,
            grid_chunk_rev,
            content_rev,
            flat_valid,
            flat_interned_epoch,
            flat_lists,
            flat_children,
            tile_witness_idx,
            turf_witnesses,
            movable_witnesses,
            payload,
        }
    }
}
