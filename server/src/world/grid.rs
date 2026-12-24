//! Direct coordinate lookup and Struct-of-Arrays (SoA) spatial planes for ordinary map tiles,
//! including dynamically grown Z-levels and 16×16 spatial chunk revision tracking.
use std::ops::Range;

use crate::fast::HashMap;
use crate::value::ObjId;

type Position = (i32, i32, i32);

/// Maximum direct-indexed X/Y coordinate (1-based inclusive).
const MAX_DIRECT_XY: usize = 1024;
/// Maximum direct-indexed Z coordinate (1-based inclusive).
const MAX_DIRECT_Z: usize = 128;

/// Log2 of the spatial chunk edge length (`16 = 1 << 4`).
pub const CHUNK_SHIFT: u32 = 4;
/// Edge length of a spatial chunk in tiles (`16×16 = 256` tiles).
pub const CHUNK_SIZE: usize = 1 << CHUNK_SHIFT;

/// Bit 0 of `turf_opacity`: the turf atom itself has truthy `opacity`.
pub const OPACITY_TURF_BIT: u8 = 1 << 0;
/// Bit 1 of `turf_opacity`: at least one movable in `turf.contents` has truthy `opacity`.
pub const OPACITY_MOVABLE_BIT: u8 = 1 << 1;

/// Bit 0 of `turf_density`: the turf atom itself has truthy `density`.
pub const DENSITY_TURF_BIT: u8 = 1 << 0;
/// Bit 1 of `turf_density`: at least one movable in `turf.contents` has truthy `density`.
pub const DENSITY_MOVABLE_BIT: u8 = 1 << 1;

/// Map a 1-based world coordinate (`x` or `y`) to `(chunk_coord, local_offset_0_to_15)`.
/// Chunk `0` covers tiles `1..=16`, chunk `1` covers `17..=32`, and off-map `0` maps to `(-1, 15)`.
#[inline]
pub fn tile_to_chunk(coord: i32) -> (i32, usize) {
    let shifted = coord - 1;
    (shifted.div_euclid(CHUNK_SIZE as i32), shifted.rem_euclid(CHUNK_SIZE as i32) as usize)
}

/// First 1-based world tile coordinate covered by `chunk_coord`.
#[inline]
pub fn chunk_origin(chunk_coord: i32) -> i32 {
    chunk_coord * (CHUNK_SIZE as i32) + 1
}

/// SIMD-accelerated check for whether any byte in `slice` is nonzero (e.g., any opaque or dense tile).
#[inline]
pub fn any_nonzero_u8(slice: &[u8]) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_setzero_si128, __m128i};
        let len = slice.len();
        let ptr = slice.as_ptr();
        let mut i = 0usize;
        // SAFETY: SSE2 is guaranteed on x86_64; every unaligned 16-byte load is within `0..len`.
        unsafe {
            let zero = _mm_setzero_si128();
            while i + 16 <= len {
                let v = _mm_loadu_si128(ptr.add(i) as *const __m128i);
                let eq = _mm_cmpeq_epi8(v, zero);
                if _mm_movemask_epi8(eq) != 0xFFFF {
                    return true;
                }
                i += 16;
            }
        }
        for &b in &slice[i..] {
            if b != 0 {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let mut chunks = slice.chunks_exact(16);
        for chunk in &mut chunks {
            let mut acc = 0u8;
            for &b in chunk {
                acc |= b;
            }
            if acc != 0 {
                return true;
            }
        }
        chunks.remainder().iter().any(|&b| b != 0)
    }
}

/// SIMD-accelerated check for whether any byte in `slice` is zero (e.g., any blocked cell in a `clear` mask).
#[inline]
pub fn any_zero_u8(slice: &[u8]) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_setzero_si128, __m128i};
        let len = slice.len();
        let ptr = slice.as_ptr();
        let mut i = 0usize;
        // SAFETY: SSE2 is guaranteed on x86_64; every unaligned 16-byte load is within `0..len`.
        unsafe {
            let zero = _mm_setzero_si128();
            while i + 16 <= len {
                let v = _mm_loadu_si128(ptr.add(i) as *const __m128i);
                let eq = _mm_cmpeq_epi8(v, zero);
                if _mm_movemask_epi8(eq) != 0 {
                    return true;
                }
                i += 16;
            }
        }
        for &b in &slice[i..] {
            if b == 0 {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let mut chunks = slice.chunks_exact(16);
        for chunk in &mut chunks {
            let mut has_zero = false;
            for &b in chunk {
                has_zero |= b == 0;
            }
            if has_zero {
                return true;
            }
        }
        chunks.remainder().contains(&0)
    }
}

/// SIMD-accelerated transform from contiguous SoA `turf_opacity` bytes (`0` = clear, nonzero = opaque)
/// into visibility `clear` bytes (`1` = clear, `0` = opaque).
#[cfg(test)]
#[inline]
pub fn opacity_to_clear_u8(src: &[u8], dst: &mut [u8]) {
    // SAFETY: initialized u8 can be viewed as MaybeUninit<u8>. The kernel
    // only writes initialized bytes, even if the length assertion fails.
    let dst = unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast(), dst.len()) };
    write_clear(src, dst);
}

#[inline]
fn write_clear(src: &[u8], dst: &mut [std::mem::MaybeUninit<u8>]) {
    assert_eq!(src.len(), dst.len());
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{
            _mm_and_si128, _mm_cmpeq_epi8, _mm_loadu_si128, _mm_set1_epi8, _mm_setzero_si128, _mm_storeu_si128,
            __m128i,
        };
        let len = src.len();
        let sp = src.as_ptr();
        let dp = dst.as_mut_ptr();
        let mut i = 0usize;
        // SAFETY: SSE2 is guaranteed on x86_64; `src.len() == dst.len()` and every 16-byte access is in-bounds.
        unsafe {
            let zero = _mm_setzero_si128();
            let ones = _mm_set1_epi8(1);
            while i + 16 <= len {
                let v = _mm_loadu_si128(sp.add(i) as *const __m128i);
                let clear = _mm_and_si128(_mm_cmpeq_epi8(v, zero), ones);
                _mm_storeu_si128(dp.add(i) as *mut __m128i, clear);
                i += 16;
            }
        }
        for (d, &s) in dst[i..].iter_mut().zip(&src[i..]) {
            d.write(u8::from(s == 0));
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        for (d, &s) in dst.iter_mut().zip(src) {
            d.write(u8::from(s == 0));
        }
    }
}

/// SIMD-accelerated transform from contiguous SoA `turf_opacity` bytes
/// into turf-only opacity bytes (`1` = turf itself has `opacity`, `0` = transparent turf).
#[cfg(test)]
#[inline]
pub fn opacity_to_turf_opaque_u8(src: &[u8], dst: &mut [u8]) {
    // SAFETY: initialized u8 can be viewed as MaybeUninit<u8>. The kernel
    // only writes initialized bytes, even if the length assertion fails.
    let dst = unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast(), dst.len()) };
    write_turf_opaque(src, dst);
}

#[inline]
fn write_turf_opaque(src: &[u8], dst: &mut [std::mem::MaybeUninit<u8>]) {
    assert_eq!(src.len(), dst.len());
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_mm_and_si128, _mm_loadu_si128, _mm_set1_epi8, _mm_storeu_si128, __m128i};
        let len = src.len();
        let sp = src.as_ptr();
        let dp = dst.as_mut_ptr();
        let mut i = 0usize;
        // SAFETY: SSE2 is guaranteed on x86_64; `src.len() == dst.len()` and every 16-byte access is in-bounds.
        unsafe {
            let mask = _mm_set1_epi8(OPACITY_TURF_BIT as i8);
            while i + 16 <= len {
                let v = _mm_loadu_si128(sp.add(i) as *const __m128i);
                let turf = _mm_and_si128(v, mask);
                _mm_storeu_si128(dp.add(i) as *mut __m128i, turf);
                i += 16;
            }
        }
        for (d, &s) in dst[i..].iter_mut().zip(&src[i..]) {
            d.write(s & OPACITY_TURF_BIT);
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        for (d, &s) in dst.iter_mut().zip(src) {
            d.write(s & OPACITY_TURF_BIT);
        }
    }
}

/// Contiguous Struct-of-Arrays (SoA) storage for a single Z-level.
///
/// Cells are indexed row-major by `(y - 1) * stride + (x - 1)` where `stride` is a
/// power-of-two multiple of `CHUNK_SIZE` (`16..=1024`), making horizontal row slices
/// contiguous and cache-line / SIMD aligned.
struct ZLevelSoa {
    stride: usize,
    stride_shift: u32,
    rows: usize,
    used_maxx: usize,
    used_maxy: usize,
    chunks_x: usize,
    chunks_y: usize,
    turf_ids: Vec<ObjId>,
    turf_opacity: Vec<u8>,
    turf_density: Vec<u8>,
    chunk_rev: Vec<u64>,
    view_chunk_rev: Vec<u64>,
    chunk_light_rev: Vec<u64>,
    chunk_opacity_rev: Vec<u64>,
    chunk_opacity_edit_rev: Vec<u64>,
    last_opacity_edit: u64,
    chunk_density_rev: Vec<u64>,
}

impl ZLevelSoa {
    fn new(min_x: usize, min_y: usize) -> Self {
        let stride = min_x.max(CHUNK_SIZE).next_power_of_two().min(MAX_DIRECT_XY);
        let rows = min_y.max(CHUNK_SIZE).next_power_of_two().min(MAX_DIRECT_XY);
        let stride_shift = stride.trailing_zeros();
        let len = stride * rows;
        let chunks_x = stride >> CHUNK_SHIFT;
        let chunks_y = rows >> CHUNK_SHIFT;
        let num_chunks = chunks_x * chunks_y;
        Self {
            stride,
            stride_shift,
            rows,
            used_maxx: 0,
            used_maxy: 0,
            chunks_x,
            chunks_y,
            turf_ids: vec![ObjId(0); len],
            turf_opacity: vec![0; len],
            turf_density: vec![0; len],
            chunk_rev: vec![1; num_chunks],
            view_chunk_rev: vec![1; num_chunks],
            chunk_light_rev: vec![1; num_chunks],
            last_opacity_edit: 0,
            chunk_opacity_rev: vec![0; num_chunks],
            chunk_opacity_edit_rev: vec![1; num_chunks],
            chunk_density_rev: vec![0; num_chunks],
        }
    }

    fn grow_to(&mut self, req_x: usize, req_y: usize) {
        if req_x <= self.stride && req_y <= self.rows {
            return;
        }
        let new_stride = req_x.max(self.stride).next_power_of_two().min(MAX_DIRECT_XY);
        let new_rows = req_y.max(self.rows).next_power_of_two().min(MAX_DIRECT_XY);
        let new_shift = new_stride.trailing_zeros();
        let new_len = new_stride * new_rows;
        let new_cx = new_stride >> CHUNK_SHIFT;
        let new_cy = new_rows >> CHUNK_SHIFT;
        let new_num_chunks = new_cx * new_cy;

        let mut turf_ids = vec![ObjId(0); new_len];
        let mut turf_opacity = vec![0u8; new_len];
        let mut turf_density = vec![0u8; new_len];

        let copy_rows = self.used_maxy.min(self.rows);
        let copy_cols = self.used_maxx.min(self.stride);
        if copy_cols > 0 {
            for y in 0..copy_rows {
                let src = y << self.stride_shift;
                let dst = y << new_shift;
                turf_ids[dst..dst + copy_cols].copy_from_slice(&self.turf_ids[src..src + copy_cols]);
                turf_opacity[dst..dst + copy_cols].copy_from_slice(&self.turf_opacity[src..src + copy_cols]);
                turf_density[dst..dst + copy_cols].copy_from_slice(&self.turf_density[src..src + copy_cols]);
            }
        }

        let mut chunk_rev = vec![1u64; new_num_chunks];
        let mut view_chunk_rev = vec![1u64; new_num_chunks];
        let mut chunk_light_rev = vec![1u64; new_num_chunks];
        let mut chunk_opacity_rev = vec![0u64; new_num_chunks];
        let mut chunk_opacity_edit_rev = vec![1u64; new_num_chunks];
        let mut chunk_density_rev = vec![0u64; new_num_chunks];
        for cy in 0..self.chunks_y {
            let src = cy * self.chunks_x;
            let dst = cy * new_cx;
            chunk_rev[dst..dst + self.chunks_x].copy_from_slice(&self.chunk_rev[src..src + self.chunks_x]);
            view_chunk_rev[dst..dst + self.chunks_x]
                .copy_from_slice(&self.view_chunk_rev[src..src + self.chunks_x]);
            chunk_light_rev[dst..dst + self.chunks_x]
                .copy_from_slice(&self.chunk_light_rev[src..src + self.chunks_x]);
            chunk_opacity_rev[dst..dst + self.chunks_x]
                .copy_from_slice(&self.chunk_opacity_rev[src..src + self.chunks_x]);
            chunk_opacity_edit_rev[dst..dst + self.chunks_x]
                .copy_from_slice(&self.chunk_opacity_edit_rev[src..src + self.chunks_x]);
            chunk_density_rev[dst..dst + self.chunks_x]
                .copy_from_slice(&self.chunk_density_rev[src..src + self.chunks_x]);
        }

        self.stride = new_stride;
        self.stride_shift = new_shift;
        self.rows = new_rows;
        self.chunks_x = new_cx;
        self.chunks_y = new_cy;
        self.turf_ids = turf_ids;
        self.turf_opacity = turf_opacity;
        self.turf_density = turf_density;
        self.chunk_rev = chunk_rev;
        self.view_chunk_rev = view_chunk_rev;
        self.chunk_light_rev = chunk_light_rev;
        self.chunk_opacity_rev = chunk_opacity_rev;
        self.chunk_opacity_edit_rev = chunk_opacity_edit_rev;
        self.chunk_density_rev = chunk_density_rev;
    }

    #[inline]
    fn cell_idx(&self, x1: usize, y1: usize) -> usize {
        ((y1 - 1) << self.stride_shift) | (x1 - 1)
    }

    #[inline]
    fn chunk_idx(&self, cx: usize, cy: usize) -> usize {
        cy * self.chunks_x + cx
    }

    #[inline]
    fn bump_chunk_for_tile(&mut self, x1: usize, y1: usize) {
        let cx = (x1 - 1) >> CHUNK_SHIFT;
        let cy = (y1 - 1) >> CHUNK_SHIFT;
        let ci = self.chunk_idx(cx, cy);
        self.chunk_rev[ci] = self.chunk_rev[ci].wrapping_add(1).max(1);
    }

    #[inline]
    fn bump_view_chunk_for_tile(&mut self, x1: usize, y1: usize) {
        let cx = (x1 - 1) >> CHUNK_SHIFT;
        let cy = (y1 - 1) >> CHUNK_SHIFT;
        let ci = self.chunk_idx(cx, cy);
        self.view_chunk_rev[ci] = self.view_chunk_rev[ci].wrapping_add(1).max(1);
    }

    #[inline]
    fn bump_chunk_opacity_edit_for_tile(&mut self, x1: usize, y1: usize) {
        let cx = (x1 - 1) >> CHUNK_SHIFT;
        let cy = (y1 - 1) >> CHUNK_SHIFT;
        let ci = self.chunk_idx(cx, cy);
        self.chunk_opacity_edit_rev[ci] = self.chunk_opacity_edit_rev[ci].wrapping_add(1).max(1);
    }

    #[inline]
    fn bump_chunk_light_for_tile(&mut self, x1: usize, y1: usize) {
        let cx = (x1 - 1) >> CHUNK_SHIFT;
        let cy = (y1 - 1) >> CHUNK_SHIFT;
        let ci = self.chunk_idx(cx, cy);
        self.chunk_light_rev[ci] = self.chunk_light_rev[ci].wrapping_add(1).max(1);
    }
}

#[derive(Default)]
pub struct TurfGrid {
    // Local edits clear only their 16x16 chunks. A revision change not
    // recorded here (map reload, restore) invalidates every chunk.
    local_revision: u64,
    base_revision: u64,
    // 0-based by `(z - 1)`; `None` means no direct tile has been inserted on that Z-level.
    levels: Vec<Option<ZLevelSoa>>,
    // Unusual DMM coordinates must not force huge largely empty allocations.
    sparse: HashMap<Position, ObjId>,
}

impl TurfGrid {
    fn opacity_epoch(&self, revision: u64) -> u64 {
        if self.local_revision == revision { self.base_revision } else { revision }
    }

    pub(crate) fn level_opacity_revision(&self, z: i32, revision: u64) -> u64 {
        if !self.sparse.is_empty() { return revision; }
        self.opacity_epoch(revision).max(self.level(z).map_or(0, |l| l.last_opacity_edit))
    }

    pub(crate) fn invalidate_opacity(&mut self, (x, y, z): Position, revision: u64) {
        if self.local_revision != revision {
            self.base_revision = self.opacity_epoch(revision.wrapping_sub(1)).max(1);
            self.local_revision = revision;
        }
        if !Self::direct((x,y,z)) { return; }
        let Some(level) = self.level_mut(z) else { return };
        level.last_opacity_edit = revision;
        let (x,y) = (x as usize, y as usize);
        if x <= level.stride && y <= level.rows {
            let ci = level.chunk_idx((x-1) >> CHUNK_SHIFT, (y-1) >> CHUNK_SHIFT);
            level.chunk_opacity_rev[ci] = 0;
            level.chunk_opacity_edit_rev[ci] = level.chunk_opacity_edit_rev[ci].wrapping_add(1).max(1);
        }
    }


    #[inline]
    fn direct((x, y, z): Position) -> bool {
        (1..=MAX_DIRECT_XY as i32).contains(&x)
            && (1..=MAX_DIRECT_XY as i32).contains(&y)
            && (1..=MAX_DIRECT_Z as i32).contains(&z)
    }

    #[inline]
    fn level(&self, z: i32) -> Option<&ZLevelSoa> {
        if !(1..=MAX_DIRECT_Z as i32).contains(&z) {
            return None;
        }
        self.levels.get((z - 1) as usize)?.as_ref()
    }

    #[inline]
    fn level_mut(&mut self, z: i32) -> Option<&mut ZLevelSoa> {
        if !(1..=MAX_DIRECT_Z as i32).contains(&z) {
            return None;
        }
        self.levels.get_mut((z - 1) as usize)?.as_mut()
    }

    #[inline]
    pub fn get(&self, pos: &Position) -> Option<&ObjId> {
        let (x, y, z) = *pos;
        if Self::direct(*pos) {
            let level = self.level(z)?;
            let (xu, yu) = (x as usize, y as usize);
            if xu > level.used_maxx || yu > level.used_maxy {
                return None;
            }
            let id = &level.turf_ids[level.cell_idx(xu, yu)];
            (id.0 != 0).then_some(id)
        } else {
            self.sparse.get(pos)
        }
    }

    /// Borrow a dense 0-based turf row for `(y, z)` covering `x = 1..=used_maxx`
    /// so rectangle scans avoid repeating level/row bounds checks per tile.
    /// Entries with `id.0 == 0` are absent; index `(x - 1)` holds coordinate `x`.
    #[inline]
    pub(crate) fn row_slice(&self, y: i32, z: i32) -> Option<&[ObjId]> {
        if !(1..=MAX_DIRECT_XY as i32).contains(&y) {
            return None;
        }
        let level = self.level(z)?;
        let yu = y as usize;
        if yu > level.used_maxy || level.used_maxx == 0 {
            return None;
        }
        let start = (yu - 1) << level.stride_shift;
        Some(&level.turf_ids[start..start + level.used_maxx])
    }

    /// Look up `(x, y, z)` using a pre-fetched dense row slice for `(y, z)`.
    #[inline]
    pub(crate) fn get_in_row(&self, row: Option<&[ObjId]>, x: i32, y: i32, z: i32) -> Option<ObjId> {
        if (1..=MAX_DIRECT_XY as i32).contains(&x) {
            if let Some(r) = row {
                let id = *r.get((x - 1) as usize)?;
                return (id.0 != 0).then_some(id);
            }
            if !self.sparse.is_empty()
                && (!(1..=MAX_DIRECT_XY as i32).contains(&y) || !(1..=MAX_DIRECT_Z as i32).contains(&z))
            {
                return self.sparse.get(&(x, y, z)).copied();
            }
            None
        } else if !self.sparse.is_empty() {
            self.sparse.get(&(x, y, z)).copied()
        } else {
            None
        }
    }

    pub fn insert(&mut self, pos: Position, tile: ObjId) {
        if !Self::direct(pos) {
            self.sparse.insert(pos, tile);
            return;
        }
        let (xu, yu, zu) = (pos.0 as usize, pos.1 as usize, pos.2 as usize);
        let zi = zu - 1;
        if zi >= self.levels.len() {
            self.levels.resize_with(zi + 1, || None);
        }
        let level = self.levels[zi].get_or_insert_with(|| ZLevelSoa::new(xu, yu));
        level.grow_to(xu, yu);
        let idx = level.cell_idx(xu, yu);
        level.turf_ids[idx] = tile;
        level.turf_opacity[idx] = 0;
        level.turf_density[idx] = 0;
        if xu > level.used_maxx {
            level.used_maxx = xu;
        }
        if yu > level.used_maxy {
            level.used_maxy = yu;
        }
        let cx = (xu - 1) >> CHUNK_SHIFT;
        let cy = (yu - 1) >> CHUNK_SHIFT;
        let ci = level.chunk_idx(cx, cy);
        level.chunk_rev[ci] = level.chunk_rev[ci].wrapping_add(1).max(1);
        level.view_chunk_rev[ci] = level.view_chunk_rev[ci].wrapping_add(1).max(1);
        level.chunk_opacity_rev[ci] = 0;
        level.chunk_opacity_edit_rev[ci] = level.chunk_opacity_edit_rev[ci].wrapping_add(1).max(1);
        level.chunk_density_rev[ci] = 0;
    }

    pub fn remove(&mut self, pos: Position) {
        if !Self::direct(pos) {
            self.sparse.remove(&pos);
        } else if self.get(&pos).is_some() {
            self.insert(pos, ObjId(0));
        }
    }

    /// Release Z-level allocations above `maxz` after `world.maxz` shrinks.
    pub fn truncate_z(&mut self, maxz: i32) {
        let keep = maxz.max(0) as usize;
        if self.levels.len() > keep {
            self.levels.truncate(keep);
        }
        if !self.sparse.is_empty() {
            self.sparse.retain(|&(_, _, z), _| z <= maxz);
        }
    }

    /// O(1) update of a tile's SoA opacity bitmask (bit 0 = turf opaque, bit 1 = has opaque movable).
    /// Bumps the enclosing 16×16 chunk's `chunk_rev` when the stored value changes.
    #[inline]
    pub fn set_opacity_bits(&mut self, pos: Position, bits: u8) {
        if !Self::direct(pos) {
            return;
        }
        let (xu, yu, z) = (pos.0 as usize, pos.1 as usize, pos.2);
        let Some(level) = self.level_mut(z) else { return };
        if xu > level.used_maxx || yu > level.used_maxy {
            return;
        }
        let idx = level.cell_idx(xu, yu);
        if level.turf_opacity[idx] != bits {
            level.turf_opacity[idx] = bits;
            level.bump_chunk_for_tile(xu, yu);
            level.bump_chunk_opacity_edit_for_tile(xu, yu);
        }
    }

    /// Convenience O(1) setter taking `(turf_opaque, movable_opaque)`.
    #[inline]
    pub fn set_turf_opacity(&mut self, pos: Position, turf_opaque: bool, movable_opaque: bool) {
        let bits = (if turf_opaque { OPACITY_TURF_BIT } else { 0 })
            | (if movable_opaque { OPACITY_MOVABLE_BIT } else { 0 });
        self.set_opacity_bits(pos, bits);
    }

    /// O(1) update of a tile's SoA density bitmask (bit 0 = turf dense, bit 1 = has dense movable).
    /// Bumps the enclosing 16×16 chunk's `chunk_rev` when the stored value changes.
    #[inline]
    pub fn set_density_bits(&mut self, pos: Position, bits: u8) {
        if !Self::direct(pos) {
            return;
        }
        let (xu, yu, z) = (pos.0 as usize, pos.1 as usize, pos.2);
        let Some(level) = self.level_mut(z) else { return };
        if xu > level.used_maxx || yu > level.used_maxy {
            return;
        }
        let idx = level.cell_idx(xu, yu);
        if level.turf_density[idx] != bits {
            level.turf_density[idx] = bits;
            level.bump_chunk_for_tile(xu, yu);
        }
    }

    /// Convenience O(1) setter taking `(turf_dense, movable_dense)`.
    #[inline]
    pub fn set_turf_density(&mut self, pos: Position, turf_dense: bool, movable_dense: bool) {
        let bits = (if turf_dense { DENSITY_TURF_BIT } else { 0 })
            | (if movable_dense { DENSITY_MOVABLE_BIT } else { 0 });
        self.set_density_bits(pos, bits);
    }

    /// O(1) opacity bitmask lookup for a single direct tile (`0` when absent or clear).
    #[inline]
    pub fn opacity_at(&self, pos: Position) -> u8 {
        if !Self::direct(pos) {
            return 0;
        }
        let Some(level) = self.level(pos.2) else { return 0 };
        let (xu, yu) = (pos.0 as usize, pos.1 as usize);
        if xu > level.used_maxx || yu > level.used_maxy {
            return 0;
        }
        level.turf_opacity[level.cell_idx(xu, yu)]
    }

    /// O(1) density bitmask lookup for a single direct tile (`0` when absent or non-dense).
    #[inline]
    pub fn density_at(&self, pos: Position) -> u8 {
        if !Self::direct(pos) {
            return 0;
        }
        let Some(level) = self.level(pos.2) else { return 0 };
        let (xu, yu) = (pos.0 as usize, pos.1 as usize);
        if xu > level.used_maxx || yu > level.used_maxy {
            return 0;
        }
        level.turf_density[level.cell_idx(xu, yu)]
    }

    /// Contiguous SoA `turf_opacity` row slice for `z`, `y`, and 1-based half-open `x_range` (`x0..x1`).
    /// Returns `None` if `z`, `y`, or `x_range` falls outside the allocated direct grid.
    #[inline]
    pub fn opacity_row(&self, z: i32, y: i32, x_range: Range<i32>) -> Option<&[u8]> {
        let level = self.level(z)?;
        if !(1..=level.used_maxy as i32).contains(&y) {
            return None;
        }
        if x_range.start >= x_range.end {
            return Some(&[]);
        }
        if x_range.start < 1 || x_range.end > (level.used_maxx as i32) + 1 {
            return None;
        }
        let row_base = ((y as usize) - 1) << level.stride_shift;
        let lo = row_base + (x_range.start as usize) - 1;
        let hi = row_base + (x_range.end as usize) - 1;
        Some(&level.turf_opacity[lo..hi])
    }

    /// Contiguous SoA `turf_density` row slice for `z`, `y`, and 1-based half-open `x_range` (`x0..x1`).
    #[inline]
    pub fn density_row(&self, z: i32, y: i32, x_range: Range<i32>) -> Option<&[u8]> {
        let level = self.level(z)?;
        if !(1..=level.used_maxy as i32).contains(&y) {
            return None;
        }
        if x_range.start >= x_range.end {
            return Some(&[]);
        }
        if x_range.start < 1 || x_range.end > (level.used_maxx as i32) + 1 {
            return None;
        }
        let row_base = ((y as usize) - 1) << level.stride_shift;
        let lo = row_base + (x_range.start as usize) - 1;
        let hi = row_base + (x_range.end as usize) - 1;
        Some(&level.turf_density[lo..hi])
    }

    /// SIMD-accelerated scan returning `true` if any tile in `(z, y, x_range)` is opaque.
    #[inline]
    pub fn any_opaque_in_row(&self, z: i32, y: i32, x_range: Range<i32>) -> bool {
        let Some(level) = self.level(z) else { return false };
        if !(1..=level.used_maxy as i32).contains(&y) || x_range.start >= x_range.end {
            return false;
        }
        let x0 = x_range.start.max(1);
        let x1 = x_range.end.min((level.used_maxx as i32) + 1);
        if x0 >= x1 {
            return false;
        }
        let row_base = ((y as usize) - 1) << level.stride_shift;
        any_nonzero_u8(&level.turf_opacity[row_base + (x0 as usize - 1)..row_base + (x1 as usize - 1)])
    }

    /// Pack `OPACITY_TURF_BIT` across `[x_lo..=x_hi, y_lo..=y_hi]` on `z` directly
    /// into a row-major little-endian bitmask (`out_bytes` must be zero-initialized).
    ///
    /// Performs a single `level(z)` lookup and scans contiguous SoA opacity row slices,
    /// skipping all-clear rows via SIMD `any_nonzero_u8`.
    pub fn pack_turf_opaque_rect(
        &self,
        z: i32,
        x_lo: i32,
        x_hi: i32,
        y_lo: i32,
        y_hi: i32,
        out_bytes: &mut [u8],
    ) {
        if x_lo > x_hi || y_lo > y_hi {
            return;
        }
        let Some(level) = self.level(z) else { return };
        let cy0 = y_lo.max(1);
        let cy1 = y_hi.min(level.used_maxy as i32);
        let cx0 = x_lo.max(1);
        let cx1 = x_hi.min(level.used_maxx as i32);
        if cy0 > cy1 || cx0 > cx1 {
            return;
        }
        let row_width = (x_hi - x_lo + 1) as usize;
        let x_pad = (cx0 - x_lo) as usize;
        let x_start = (cx0 as usize) - 1;
        let x_end = cx1 as usize;
        for y in cy0..=cy1 {
            let row_base = ((y as usize) - 1) << level.stride_shift;
            let row = &level.turf_opacity[row_base + x_start..row_base + x_end];
            if !any_nonzero_u8(row) {
                continue;
            }
            let bit_base = ((y - y_lo) as usize) * row_width + x_pad;
            for (dx, &bits) in row.iter().enumerate() {
                if bits & OPACITY_TURF_BIT != 0 {
                    let i = bit_base + dx;
                    out_bytes[i >> 3] |= 1u8 << (i & 7);
                }
            }
        }
    }

    /// SIMD-accelerated scan returning `true` if any tile in `(z, y, x_range)` is dense.
    #[inline]
    pub fn any_dense_in_row(&self, z: i32, y: i32, x_range: Range<i32>) -> bool {
        let Some(level) = self.level(z) else { return false };
        if !(1..=level.used_maxy as i32).contains(&y) || x_range.start >= x_range.end {
            return false;
        }
        let x0 = x_range.start.max(1);
        let x1 = x_range.end.min((level.used_maxx as i32) + 1);
        if x0 >= x1 {
            return false;
        }
        let row_base = ((y as usize) - 1) << level.stride_shift;
        any_nonzero_u8(&level.turf_density[row_base + (x0 as usize - 1)..row_base + (x1 as usize - 1)])
    }

    /// Read the 16×16 spatial chunk revision for `(z, cx, cy)` where `cx = (x-1) >> 4`, `cy = (y-1) >> 4`.
    #[inline]
    pub fn chunk_rev(&self, z: i32, cx: i32, cy: i32) -> u64 {
        let Some(level) = self.level(z) else { return 0 };
        if cx < 0 || cy < 0 {
            return 0;
        }
        let (cxu, cyu) = (cx as usize, cy as usize);
        if cxu >= level.chunks_x || cyu >= level.chunks_y {
            return 0;
        }
        level.chunk_rev[level.chunk_idx(cxu, cyu)]
    }

    /// Bump the revision of the 16×16 spatial chunk enclosing `pos`.
    #[inline]
    pub fn bump_chunk_rev(&mut self, pos: Position) {
        if !Self::direct(pos) {
            return;
        }
        let (xu, yu, z) = (pos.0 as usize, pos.1 as usize, pos.2);
        let Some(level) = self.level_mut(z) else { return };
        if xu <= level.stride && yu <= level.rows {
            level.bump_chunk_for_tile(xu, yu);
        }
    }

    /// Read the 16×16 spatial chunk occupancy revision for `(z, cx, cy)`.
    /// Unlike `chunk_rev` (which also tracks visual replay dirtying), this only
    /// bumps when turf-grid occupancy changes so nested replay dirtying never
    /// evicts `ChunkFanoutCache`.
    #[inline]
    pub fn view_chunk_rev(&self, z: i32, cx: i32, cy: i32) -> u64 {
        let Some(level) = self.level(z) else { return 0 };
        if cx < 0 || cy < 0 {
            return 0;
        }
        let (cxu, cyu) = (cx as usize, cy as usize);
        if cxu >= level.chunks_x || cyu >= level.chunks_y {
            return 0;
        }
        level.view_chunk_rev[level.chunk_idx(cxu, cyu)]
    }

    /// Bump the turf-grid occupancy revision of the 16×16 spatial chunk enclosing `pos`.
    #[allow(dead_code)]
    #[inline]
    pub fn bump_view_chunk_rev(&mut self, pos: Position) {
        if !Self::direct(pos) {
            return;
        }
        let (xu, yu, z) = (pos.0 as usize, pos.1 as usize, pos.2);
        let Some(level) = self.level_mut(z) else { return };
        if xu <= level.stride && yu <= level.rows {
            level.bump_view_chunk_for_tile(xu, yu);
        }
    }

    /// Order-sensitive mix of the global opacity epoch and `chunk_opacity_edit_rev`
    /// across every 16×16 chunk overlapping `[x0..=x1, y0..=y1]` on Z-level `z`.
    /// Changes iff a global opacity invalidation occurred (map reload / hot reload /
    /// sparse coordinates) or an overlapping chunk had an opacity edit.
    #[inline]
    pub fn viewport_opacity_rev_hash(
        &self,
        z: i32,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        opacity_rev: u64,
    ) -> u64 {
        let epoch = if !self.sparse.is_empty() {
            opacity_rev
        } else {
            self.opacity_epoch(opacity_rev)
        };
        let mut h = 0xcbf29ce484222325u64 ^ epoch;
        h = h.wrapping_mul(0x100000001b3);
        let Some(level) = self.level(z) else {
            return h;
        };
        if x1 < 1 || y1 < 1 || x0 > x1 || y0 > y1 || level.chunks_x == 0 || level.chunks_y == 0 {
            return h;
        }
        let cx_lo = tile_to_chunk(x0.max(1)).0 as usize;
        let cx_hi = tile_to_chunk(x1).0 as usize;
        let cy_lo = tile_to_chunk(y0.max(1)).0 as usize;
        let cy_hi = tile_to_chunk(y1).0 as usize;
        let cx_end = cx_hi.min(level.chunks_x - 1);
        let cy_end = cy_hi.min(level.chunks_y - 1);
        if cx_lo > cx_end || cy_lo > cy_end {
            return h;
        }
        for cy in cy_lo..=cy_end {
            let row = cy * level.chunks_x;
            for cx in cx_lo..=cx_end {
                h ^= level.chunk_opacity_edit_rev[row + cx];
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    /// Read the 16×16 spatial chunk light revision for `(z, cx, cy)`.
    #[inline]
    pub fn chunk_light_rev(&self, z: i32, cx: i32, cy: i32) -> u64 {
        let Some(level) = self.level(z) else { return 0 };
        if cx < 0 || cy < 0 {
            return 0;
        }
        let (cxu, cyu) = (cx as usize, cy as usize);
        if cxu >= level.chunks_x || cyu >= level.chunks_y {
            return 0;
        }
        level.chunk_light_rev[level.chunk_idx(cxu, cyu)]
    }

    /// Bump the light revision of the 16×16 spatial chunk enclosing `pos`, falling back
    /// to global `bump_light_rev()` for out-of-bounds / sparse coordinates.
    #[inline]
    pub fn bump_chunk_light_rev(&mut self, pos: Position) {
        if Self::direct(pos) {
            let (xu, yu, z) = (pos.0 as usize, pos.1 as usize, pos.2);
            if let Some(level) = self.level_mut(z) {
                if xu <= level.stride && yu <= level.rows {
                    level.bump_chunk_light_for_tile(xu, yu);
                    return;
                }
            }
        }
        crate::interp::bump_light_rev();
    }

    /// Order-sensitive mix of `chunk_light_rev` across every 16×16 chunk overlapping
    /// `[x0..=x1, y0..=y1]` on Z-level `z`. Changes iff a light inside that viewport's
    /// enclosing chunks mutated.
    #[inline]
    pub fn viewport_light_rev_hash(&self, z: i32, x0: i32, x1: i32, y0: i32, y1: i32) -> u64 {
        let Some(level) = self.level(z) else { return 0 };
        let cx_lo = tile_to_chunk(x0).0.max(0) as usize;
        let cx_hi = tile_to_chunk(x1).0.max(0) as usize;
        let cy_lo = tile_to_chunk(y0).0.max(0) as usize;
        let cy_hi = tile_to_chunk(y1).0.max(0) as usize;
        let cx_end = cx_hi.min(level.chunks_x.saturating_sub(1));
        let cy_end = cy_hi.min(level.chunks_y.saturating_sub(1));
        if cx_lo > cx_end || cy_lo > cy_end || level.chunks_x == 0 || level.chunks_y == 0 {
            return 0;
        }
        let mut h = 0xcbf29ce484222325u64;
        for cy in cy_lo..=cy_end {
            let row = cy * level.chunks_x;
            for cx in cx_lo..=cx_end {
                h ^= level.chunk_light_rev[row + cx];
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    /// Number of allocated 16×16 chunks `(chunks_x, chunks_y)` on Z-level `z`.
    #[inline]
    pub fn chunk_dims(&self, z: i32) -> Option<(usize, usize)> {
        let level = self.level(z)?;
        Some((level.chunks_x, level.chunks_y))
    }

    /// Returns `Some(true)` if any tile in chunk `(z, cx, cy)` is opaque, `Some(false)` if
    /// all tiles in the chunk are clear (and synced at `opacity_rev`), or `None` if unsynced/OOB.
    #[inline]
    pub fn chunk_has_opaque(&self, z: i32, cx: i32, cy: i32, opacity_rev: u64) -> Option<bool> {
        let opacity_rev = self.opacity_epoch(opacity_rev);
        if opacity_rev == 0 || !self.sparse.is_empty() || cx < 0 || cy < 0 {
            return None;
        }
        let level = self.level(z)?;
        let (cxu, cyu) = (cx as usize, cy as usize);
        if cxu >= level.chunks_x || cyu >= level.chunks_y {
            return None;
        }
        let ci = level.chunk_idx(cxu, cyu);
        if level.chunk_opacity_rev[ci] != opacity_rev {
            return None;
        }
        let x_start = cxu << CHUNK_SHIFT;
        let y_start = cyu << CHUNK_SHIFT;
        let x_end = (x_start + CHUNK_SIZE).min(level.used_maxx);
        let y_end = (y_start + CHUNK_SIZE).min(level.used_maxy);
        if x_start >= x_end || y_start >= y_end {
            return Some(false);
        }
        for y in y_start..y_end {
            let row = y << level.stride_shift;
            if any_nonzero_u8(&level.turf_opacity[row + x_start..row + x_end]) {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Lazily synchronize a single 16×16 chunk's `turf_opacity` slice to `opacity_rev`.
    /// Only evaluates tiles if `chunk_opacity_rev != opacity_rev`. Returns `true` if any tile changed.
    pub fn sync_chunk_opacity(
        &mut self,
        z: i32,
        cx: i32,
        cy: i32,
        opacity_rev: u64,
        mut eval_tile: impl FnMut(ObjId) -> u8,
    ) -> bool {
        let opacity_rev = self.opacity_epoch(opacity_rev);
        if opacity_rev == 0 || cx < 0 || cy < 0 {
            return false;
        }
        let Some(level) = self.level_mut(z) else { return false };
        let (cxu, cyu) = (cx as usize, cy as usize);
        if cxu >= level.chunks_x || cyu >= level.chunks_y {
            return false;
        }
        let ci = level.chunk_idx(cxu, cyu);
        if level.chunk_opacity_rev[ci] == opacity_rev {
            return false;
        }
        let x_start = cxu << CHUNK_SHIFT;
        let y_start = cyu << CHUNK_SHIFT;
        let x_end = (x_start + CHUNK_SIZE).min(level.used_maxx);
        let y_end = (y_start + CHUNK_SIZE).min(level.used_maxy);
        let mut changed = false;
        for y in y_start..y_end {
            let row = y << level.stride_shift;
            for x in x_start..x_end {
                let idx = row + x;
                let id = level.turf_ids[idx];
                let bits = if id.0 == 0 { 0 } else { eval_tile(id) };
                if level.turf_opacity[idx] != bits {
                    level.turf_opacity[idx] = bits;
                    changed = true;
                }
            }
        }
        level.chunk_opacity_rev[ci] = opacity_rev;
        if changed {
            level.chunk_rev[ci] = level.chunk_rev[ci].wrapping_add(1).max(1);
        }
        changed
    }

    /// Synchronize all 16×16 chunks intersecting `(x0..=x1, y0..=y1)` on level `z` to `opacity_rev`.
    pub fn sync_rect_opacity(
        &mut self,
        z: i32,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        opacity_rev: u64,
        mut eval_tile: impl FnMut(ObjId) -> u8,
    ) {
        if opacity_rev == 0 || x1 < x0 || y1 < y0 {
            return;
        }
        let Some(level) = self.level(z) else { return };
        if level.used_maxx == 0 || level.used_maxy == 0 {
            return;
        }
        let cl_x0 = x0.max(1);
        let cl_x1 = x1.min(level.used_maxx as i32);
        let cl_y0 = y0.max(1);
        let cl_y1 = y1.min(level.used_maxy as i32);
        if cl_x0 > cl_x1 || cl_y0 > cl_y1 {
            return;
        }
        let cx0 = (cl_x0 - 1) >> CHUNK_SHIFT;
        let cx1 = (cl_x1 - 1) >> CHUNK_SHIFT;
        let cy0 = (cl_y0 - 1) >> CHUNK_SHIFT;
        let cy1 = (cl_y1 - 1) >> CHUNK_SHIFT;
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                self.sync_chunk_opacity(z, cx, cy, opacity_rev, &mut eval_tile);
            }
        }
    }

    /// Lazily synchronize a single 16×16 chunk's `turf_density` slice to `density_rev`.
    pub fn sync_chunk_density(
        &mut self,
        z: i32,
        cx: i32,
        cy: i32,
        density_rev: u64,
        mut eval_tile: impl FnMut(ObjId) -> u8,
    ) -> bool {
        if density_rev == 0 || cx < 0 || cy < 0 {
            return false;
        }
        let Some(level) = self.level_mut(z) else { return false };
        let (cxu, cyu) = (cx as usize, cy as usize);
        if cxu >= level.chunks_x || cyu >= level.chunks_y {
            return false;
        }
        let ci = level.chunk_idx(cxu, cyu);
        if level.chunk_density_rev[ci] == density_rev {
            return false;
        }
        let x_start = cxu << CHUNK_SHIFT;
        let y_start = cyu << CHUNK_SHIFT;
        let x_end = (x_start + CHUNK_SIZE).min(level.used_maxx);
        let y_end = (y_start + CHUNK_SIZE).min(level.used_maxy);
        let mut changed = false;
        for y in y_start..y_end {
            let row = y << level.stride_shift;
            for x in x_start..x_end {
                let idx = row + x;
                let id = level.turf_ids[idx];
                let bits = if id.0 == 0 { 0 } else { eval_tile(id) };
                if level.turf_density[idx] != bits {
                    level.turf_density[idx] = bits;
                    changed = true;
                }
            }
        }
        level.chunk_density_rev[ci] = density_rev;
        if changed {
            level.chunk_rev[ci] = level.chunk_rev[ci].wrapping_add(1).max(1);
        }
        changed
    }

    /// Synchronize all 16×16 chunks intersecting `(x0..=x1, y0..=y1)` on level `z` to `density_rev`.
    pub fn sync_rect_density(
        &mut self,
        z: i32,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        density_rev: u64,
        mut eval_tile: impl FnMut(ObjId) -> u8,
    ) {
        if density_rev == 0 || x1 < x0 || y1 < y0 {
            return;
        }
        let Some(level) = self.level(z) else { return };
        if level.used_maxx == 0 || level.used_maxy == 0 {
            return;
        }
        let cl_x0 = x0.max(1);
        let cl_x1 = x1.min(level.used_maxx as i32);
        let cl_y0 = y0.max(1);
        let cl_y1 = y1.min(level.used_maxy as i32);
        if cl_x0 > cl_x1 || cl_y0 > cl_y1 {
            return;
        }
        let cx0 = (cl_x0 - 1) >> CHUNK_SHIFT;
        let cx1 = (cl_x1 - 1) >> CHUNK_SHIFT;
        let cy0 = (cl_y0 - 1) >> CHUNK_SHIFT;
        let cy1 = (cl_y1 - 1) >> CHUNK_SHIFT;
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                self.sync_chunk_density(z, cx, cy, density_rev, &mut eval_tile);
            }
        }
    }

    /// Returns `true` when every 16×16 chunk overlapping `(x0..=x1, y0..=y1)` on level `z`
    /// is already synchronized to `opacity_rev` and no sparse coordinates exist.
    #[inline]
    pub fn rect_opacity_synced(&self, z: i32, x0: i32, x1: i32, y0: i32, y1: i32, opacity_rev: u64) -> bool {
        let opacity_rev = self.opacity_epoch(opacity_rev);
        if opacity_rev == 0 || !self.sparse.is_empty() || !(1..=MAX_DIRECT_Z as i32).contains(&z) {
            return false;
        }
        if x1 < x0 || y1 < y0 {
            return true;
        }
        let Some(level) = self.level(z) else {
            return true;
        };
        if level.used_maxx == 0 || level.used_maxy == 0 {
            return true;
        }
        let cl_x0 = x0.max(1);
        let cl_x1 = x1.min(level.used_maxx as i32);
        let cl_y0 = y0.max(1);
        let cl_y1 = y1.min(level.used_maxy as i32);
        if cl_x0 > cl_x1 || cl_y0 > cl_y1 {
            return true;
        }
        let cx0 = ((cl_x0 - 1) >> CHUNK_SHIFT) as usize;
        let cx1 = ((cl_x1 - 1) >> CHUNK_SHIFT) as usize;
        let cy0 = ((cl_y0 - 1) >> CHUNK_SHIFT) as usize;
        let cy1 = ((cl_y1 - 1) >> CHUNK_SHIFT) as usize;
        for cy in cy0..=cy1 {
            let row = cy * level.chunks_x;
            for cx in cx0..=cx1 {
                if level.chunk_opacity_rev[row + cx] != opacity_rev {
                    return false;
                }
            }
        }
        true
    }

    /// Fast SIMD-vectorized sampling of a row-major `clear` rectangle (`1` = clear, `0` = opaque)
    /// directly from the contiguous `turf_opacity` SoA plane.
    ///
    /// Returns `true` and appends `(x1 - x0 + 1) * (y1 - y0 + 1)` bytes to `out` when the
    /// rectangle is synced at `opacity_rev`; returns `false` without mutating `out` otherwise.
    pub fn sample_clear_rect_soa(
        &self,
        z: i32,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        opacity_rev: u64,
        out: &mut Vec<u8>,
    ) -> bool {
        if !self.rect_opacity_synced(z, x0, x1, y0, y1, opacity_rev) {
            return false;
        }
        if x1 < x0 || y1 < y0 {
            return true;
        }
        let width = (x1 - x0 + 1) as usize;
        let height = (y1 - y0 + 1) as usize;
        out.reserve(width * height);

        let Some(level) = self.level(z) else {
            out.resize(out.len() + width * height, 1);
            return true;
        };
        let max_x = level.used_maxx as i32;
        let max_y = level.used_maxy as i32;
        let cl_x0 = x0.max(1);
        let cl_x1 = x1.min(max_x);
        if cl_x0 > cl_x1 || max_y == 0 {
            out.resize(out.len() + width * height, 1);
            return true;
        }
        let left_pad = (cl_x0 - x0) as usize;
        let span = (cl_x1 - cl_x0 + 1) as usize;
        let right_pad = (x1 - cl_x1) as usize;
        debug_assert_eq!(left_pad + span + right_pad, width);

        let x_start_idx = (cl_x0 - 1) as usize;
        for y in y0..=y1 {
            if y < 1 || y > max_y {
                out.resize(out.len() + width, 1);
                continue;
            }
            if left_pad > 0 {
                out.resize(out.len() + left_pad, 1);
            }
            let row_base = ((y - 1) as usize) << level.stride_shift;
            let src = &level.turf_opacity[row_base + x_start_idx..row_base + x_start_idx + span];
            let dst_start = out.len();
            write_clear(src, &mut out.spare_capacity_mut()[..span]);
            // SAFETY: the kernel initialized the entire reserved span.
            unsafe { out.set_len(dst_start + span); }
            if right_pad > 0 {
                out.resize(out.len() + right_pad, 1);
            }
        }
        true
    }

    /// Fast SIMD-vectorized sampling of both row-major `clear` (`1` = clear, `0` = opaque)
    /// and `turf_opaque` (`1` = turf itself has `opacity`, `0` = turf is transparent or OOB)
    /// directly from the contiguous `turf_opacity` SoA plane.
    ///
    /// Returns `true` and appends `(x1 - x0 + 1) * (y1 - y0 + 1)` bytes to each output
    /// buffer when synced at `opacity_rev`; returns `false` without mutating either otherwise.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_clear_and_turf_rect_soa(
        &self,
        z: i32,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        opacity_rev: u64,
        out_clear: &mut Vec<u8>,
        out_turf_opaque: &mut Vec<u8>,
    ) -> bool {
        if !self.rect_opacity_synced(z, x0, x1, y0, y1, opacity_rev) {
            return false;
        }
        if x1 < x0 || y1 < y0 {
            return true;
        }
        let width = (x1 - x0 + 1) as usize;
        let height = (y1 - y0 + 1) as usize;
        let total = width * height;
        out_clear.reserve(total);
        out_turf_opaque.reserve(total);

        let Some(level) = self.level(z) else {
            out_clear.resize(out_clear.len() + total, 1);
            out_turf_opaque.resize(out_turf_opaque.len() + total, 0);
            return true;
        };
        let max_x = level.used_maxx as i32;
        let max_y = level.used_maxy as i32;
        let cl_x0 = x0.max(1);
        let cl_x1 = x1.min(max_x);
        if cl_x0 > cl_x1 || max_y == 0 {
            out_clear.resize(out_clear.len() + total, 1);
            out_turf_opaque.resize(out_turf_opaque.len() + total, 0);
            return true;
        }
        let left_pad = (cl_x0 - x0) as usize;
        let span = (cl_x1 - cl_x0 + 1) as usize;
        let right_pad = (x1 - cl_x1) as usize;
        debug_assert_eq!(left_pad + span + right_pad, width);

        let x_start_idx = (cl_x0 - 1) as usize;
        for y in y0..=y1 {
            if y < 1 || y > max_y {
                out_clear.resize(out_clear.len() + width, 1);
                out_turf_opaque.resize(out_turf_opaque.len() + width, 0);
                continue;
            }
            if left_pad > 0 {
                out_clear.resize(out_clear.len() + left_pad, 1);
                out_turf_opaque.resize(out_turf_opaque.len() + left_pad, 0);
            }
            let row_base = ((y - 1) as usize) << level.stride_shift;
            let src = &level.turf_opacity[row_base + x_start_idx..row_base + x_start_idx + span];
            let dst_clear = out_clear.len();
            write_clear(src, &mut out_clear.spare_capacity_mut()[..span]);
            // SAFETY: the kernel initialized the entire reserved span.
            unsafe { out_clear.set_len(dst_clear + span); }
            let dst_turf = out_turf_opaque.len();
            write_turf_opaque(src, &mut out_turf_opaque.spare_capacity_mut()[..span]);
            // SAFETY: the kernel initialized the entire reserved span.
            unsafe { out_turf_opaque.set_len(dst_turf + span); }
            if right_pad > 0 {
                out_clear.resize(out_clear.len() + right_pad, 1);
                out_turf_opaque.resize(out_turf_opaque.len() + right_pad, 0);
            }
        }
        true
    }

    pub fn first_matching(&self, matches: impl Fn(ObjId) -> bool) -> Option<ObjId> {
        let mut dense = None;
        'outer: for (zi, level) in self.levels.iter().enumerate() {
            let Some(level) = level.as_ref() else { continue };
            let z = (zi + 1) as i32;
            for yi in 0..level.used_maxy {
                let row_base = yi << level.stride_shift;
                let row = &level.turf_ids[row_base..row_base + level.used_maxx];
                for (xi, &id) in row.iter().enumerate() {
                    if id.0 != 0 && matches(id) {
                        dense = Some(((z, (yi + 1) as i32, (xi + 1) as i32), id));
                        break 'outer;
                    }
                }
            }
        }
        self.sparse
            .iter()
            .filter(|(_, id)| matches(**id))
            .map(|(&(x, y, z), &id)| ((z, y, x), id))
            .chain(dense)
            .min_by_key(|(key, _)| *key)
            .map(|(_, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_edit_skips_unrelated_chunks_and_z_levels() {
        let mut grid = TurfGrid::default();
        for (id, x, z) in [(1, 1, 1), (2, 17, 1), (3, 1, 2)] {
            grid.insert((x, 1, z), ObjId(id));
            grid.sync_chunk_opacity(z, (x-1)/16, 0, 4, |_| 0);
        }
        grid.invalidate_opacity((1,1,1), 5);
        assert_eq!(grid.level_opacity_revision(2, 5), 4);
        assert!(!grid.rect_opacity_synced(1, 1, 1, 1, 1, 5));
        assert!(grid.rect_opacity_synced(1, 17, 17, 1, 1, 5));
        assert!(grid.rect_opacity_synced(2, 1, 1, 1, 1, 5));
        grid.sync_chunk_opacity(2, 0, 0, 5, |_| panic!("unrelated Z rescan"));
        assert!(!grid.rect_opacity_synced(2, 1, 1, 1, 1, 6));
    }

    #[test]
    fn sparse_rows_and_overwritten_tiles_follow_coordinate_order() {
        let mut grid = TurfGrid::default();
        grid.insert((8, 2, 1), ObjId(1));
        grid.insert((60000, 1, 1), ObjId(2));
        grid.insert((60000, 1, 1), ObjId(3));
        grid.insert((1, 1, 15000), ObjId(4));

        assert_eq!(grid.get(&(7, 2, 1)), None);
        assert_eq!(grid.get(&(60000, 1, 1)), Some(&ObjId(3)));
        assert_eq!(grid.first_matching(|_| true), Some(ObjId(3)));
        assert_eq!(grid.first_matching(|id| id != ObjId(3)), Some(ObjId(1)));
    }

    #[test]
    fn soa_planes_grow_dynamically_preserve_opacity_density_and_chunk_revs() {
        let mut grid = TurfGrid::default();
        for y in 1..=20 {
            for x in 1..=35 {
                let id = ObjId(((y - 1) * 35 + x) as u32);
                grid.insert((x, y, 1), id);
                if (x + y) % 5 == 0 {
                    grid.set_turf_opacity((x, y, 1), true, false);
                } else if (x * y) % 7 == 0 {
                    grid.set_turf_opacity((x, y, 1), false, true);
                }
                if x % 4 == 0 {
                    grid.set_turf_density((x, y, 1), true, (y % 3) == 0);
                }
            }
        }

        // Verify dynamic growth preserved all coordinates, opacity, and density bits.
        for y in 1..=20 {
            let op_row = grid.opacity_row(1, y, 1..36).expect("opacity row");
            let dn_row = grid.density_row(1, y, 1..36).expect("density row");
            assert_eq!(op_row.len(), 35);
            assert_eq!(dn_row.len(), 35);
            for x in 1..=35 {
                let expected_id = ObjId(((y - 1) * 35 + x) as u32);
                assert_eq!(grid.get(&(x, y, 1)), Some(&expected_id));
                let expected_op = if (x + y) % 5 == 0 {
                    OPACITY_TURF_BIT
                } else if (x * y) % 7 == 0 {
                    OPACITY_MOVABLE_BIT
                } else {
                    0
                };
                assert_eq!(op_row[(x - 1) as usize], expected_op);
                let expected_dn = if x % 4 == 0 {
                    DENSITY_TURF_BIT | (u8::from((y % 3) == 0) << 1)
                } else {
                    0
                };
                assert_eq!(dn_row[(x - 1) as usize], expected_dn);
            }
        }

        // Verify chunk_rev bumps only for the mutated 16×16 chunk.
        let r00 = grid.chunk_rev(1, 0, 0);
        let r10 = grid.chunk_rev(1, 1, 0);
        grid.set_turf_opacity((17, 1, 1), true, true);
        assert_eq!(grid.chunk_rev(1, 0, 0), r00, "unrelated chunk (0,0) must not bump");
        assert!(grid.chunk_rev(1, 1, 0) > r10, "mutated chunk (1,0) must bump");

        // Verify SIMD row queries & clear-rect conversion match scalar ground truth across edge padding.
        assert!(grid.any_opaque_in_row(1, 1, 1..36));
        assert!(grid.any_dense_in_row(1, 1, 1..36));
        assert!(!grid.any_dense_in_row(1, 1, 1..4));

        grid.sync_rect_opacity(1, 1, 35, 1, 20, 42, |id| {
            let idx = (id.0 - 1) as i32;
            let x = (idx % 35) + 1;
            let y = (idx / 35) + 1;
            if (x + y) % 5 == 0 {
                OPACITY_TURF_BIT
            } else if (x * y) % 7 == 0 {
                OPACITY_MOVABLE_BIT
            } else {
                0
            }
        });
        assert!(grid.rect_opacity_synced(1, -2, 38, -1, 22, 42));
        let mut out = Vec::new();
        assert!(grid.sample_clear_rect_soa(1, -2, 38, -1, 22, 42, &mut out));
        let mut out_clear = Vec::new();
        let mut out_turf = Vec::new();
        assert!(grid.sample_clear_and_turf_rect_soa(1, -2, 38, -1, 22, 42, &mut out_clear, &mut out_turf));
        assert_eq!(out_clear, out);
        let w = 41usize;
        let h = 24usize;
        assert_eq!(out.len(), w * h);
        assert_eq!(out_turf.len(), w * h);
        for ry in 0..h {
            let wy = -1 + ry as i32;
            for rx in 0..w {
                let wx = -2 + rx as i32;
                let (expected_clear, expected_turf) = if (1..=35).contains(&wx) && (1..=20).contains(&wy) {
                    let is_turf = (wx + wy) % 5 == 0;
                    let is_mov = !is_turf && (wx * wy) % 7 == 0;
                    (u8::from(!is_turf && !is_mov), u8::from(is_turf))
                } else {
                    (1, 0)
                };
                assert_eq!(out[ry * w + rx], expected_clear, "clear mismatch at ({wx},{wy})");
                assert_eq!(out_turf[ry * w + rx], expected_turf, "turf mismatch at ({wx},{wy})");
            }
        }
    }

    #[test]
    fn simd_u8_helpers_match_scalar_for_all_lengths_and_positions() {
        for len in 0..=80 {
            let zeros = vec![0u8; len];
            assert!(!any_nonzero_u8(&zeros));
            assert_eq!(any_zero_u8(&zeros), len > 0);

            let ones = vec![1u8; len];
            assert_eq!(any_nonzero_u8(&ones), len > 0);
            assert!(!any_zero_u8(&ones));

            for pos in 0..len {
                let mut v = vec![0u8; len];
                v[pos] = 2;
                assert!(any_nonzero_u8(&v), "len={len} pos={pos}");
                let mut clear = vec![9u8; len];
                opacity_to_clear_u8(&v, &mut clear);
                let mut turf_op = vec![9u8; len];
                opacity_to_turf_opaque_u8(&v, &mut turf_op);
                for (i, (&c, &t)) in clear.iter().zip(&turf_op).enumerate() {
                    assert_eq!(c, u8::from(i != pos), "len={len} pos={pos} i={i}");
                    assert_eq!(t, 0, "movable-only bit must yield turf_opaque=0 len={len} pos={pos} i={i}");
                }
                v[pos] = OPACITY_TURF_BIT | OPACITY_MOVABLE_BIT;
                opacity_to_turf_opaque_u8(&v, &mut turf_op);
                for (i, &t) in turf_op.iter().enumerate() {
                    assert_eq!(t, u8::from(i == pos), "turf bit mismatch len={len} pos={pos} i={i}");
                }

                let mut mostly_one = vec![1u8; len];
                mostly_one[pos] = 0;
                assert!(any_zero_u8(&mostly_one), "len={len} pos={pos}");
            }
        }
    }
}
