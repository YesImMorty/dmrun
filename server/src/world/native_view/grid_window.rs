// DreamSeeker caches a rectangle within a z level, in zero-based coordinates.
use std::collections::BTreeMap;

use super::{encode_runs, push_u16, push_u32, T_TURF_GRID};

const T_TURF_SCROLL: u16 = 20;
const T_AREA_GRID: u16 = 32;
const T_TURF_PATCH: u16 = 241;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct GridWindow {
    pub origin: [u16; 3],
    pub size: [u16; 2],
}

/// Cells the client keeps past the margin on every side.
const BUFFER: u16 = 4;

pub(super) fn outer_size(radius: u16, margins: [u16; 2]) -> u16 {
    [radius, radius, margins[0], margins[1], 2 * BUFFER + 1].into_iter().fold(0, u16::saturating_add)
}

impl GridWindow {
    /// `margins` are left, bottom, right and top.
    pub fn new(world: [u16; 2], radius: [u16; 2], center: [u16; 3], margins: [u16; 4]) -> Self {
        let size = [0, 1].map(|i| world[i].min(outer_size(radius[i], [margins[i], margins[i + 2]])));
        let [x, y] = [0, 1].map(|i| {
            [1, radius[i], margins[i], BUFFER].into_iter().fold(center[i], u16::saturating_sub)
                .min(world[i] - size[i])
        });
        Self {
            origin: [x, y, center[2].saturating_sub(1)],
            size,
        }
    }

    // DreamDaemon recentres once the inner margin would leave the rectangle.
    pub fn follow(previous: Option<&Self>, world: [u16; 2], radius: [u16; 2], center: [u16; 3], margins: [u16; 4]) -> Self {
        let fresh = Self::new(world, radius, center, margins);
        match previous {
            Some(old) if old.size == fresh.size && old.origin[2] == fresh.origin[2]
                && old.holds(world, radius, center, margins) => old.clone(),
            _ => fresh,
        }
    }

    fn holds(&self, world: [u16; 2], radius: [u16; 2], center: [u16; 3], margins: [u16; 4]) -> bool {
        (0..2).all(|i| {
            let c = i32::from(center[i]) - 1;
            let reach = |margin: u16| i32::from(radius[i]) + i32::from(margin);
            let low = (c - reach(margins[i])).max(0);
            let high = (c + reach(margins[i + 2])).min(i32::from(world[i]) - 1);
            let origin = i32::from(self.origin[i]);
            low >= origin && high < origin + i32::from(self.size[i])
        })
    }

    pub fn index(&self, x: i32, y: i32) -> Option<u32> {
        let [dx, dy] = [
            x - 1 - i32::from(self.origin[0]),
            y - 1 - i32::from(self.origin[1]),
        ];
        if (0..i32::from(self.size[0])).contains(&dx) && (0..i32::from(self.size[1])).contains(&dy)
        {
            Some(dy as u32 * u32::from(self.size[0]) + dx as u32)
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        usize::from(self.size[0]) * usize::from(self.size[1])
    }

    /// The inclusive one-based world rectangle, as `[(x0, x1), (y0, y1)]`.
    pub fn bounds(&self) -> [(i32, i32); 2] {
        [0, 1].map(|i| {
            let low = i32::from(self.origin[i]) + 1;
            (low, low + i32::from(self.size[i]) - 1)
        })
    }

    pub fn world_index(&self, cell: usize) -> (i32, i32) {
        let width = usize::from(self.size[0]);
        ((cell % width) as i32 + 1 + i32::from(self.origin[0]), (cell / width) as i32 + 1 + i32::from(self.origin[1]))
    }
}

/// Turf and area ids per cell, plus the area table, as last sent to the client.
pub(super) struct Cells {
    pub window: GridWindow,
    pub turfs: Vec<u32>,
    pub areas: Vec<u32>,
    pub area_apps: BTreeMap<u32, u32>,
}

impl Cells {
    pub fn new(window: GridWindow) -> Self {
        let len = window.len();
        Self { window, turfs: vec![0; len], areas: vec![0; len], area_apps: BTreeMap::new() }
    }
}

/// The whole grid (97) goes only when the client cannot reuse its cache: a recentre sends the uncovered cells (20), other changes a patch (241).
pub(super) fn update(previous: Option<&Cells>, current: &Cells, world: [u16; 2], frames: &mut Vec<(u16, Vec<u8>)>) {
    let reusable = previous.filter(|old| {
        old.window.size == current.window.size && old.window.origin[2] == current.window.origin[2]
    });
    match reusable.and_then(|old| incremental(old, current, world)) {
        Some(patch) if patch.is_empty() => {}
        Some(patch) => {
            let full = full(current);
            frames.extend(if size(&patch) < size(&full) { patch } else { full });
        }
        None => frames.extend(full(current)),
    }
}

// None when the change cannot be expressed against the client's cache.
fn incremental(old: &Cells, current: &Cells, world: [u16; 2]) -> Option<Vec<(u16, Vec<u8>)>> {
    let mut uncovered = Vec::new();
    let mut changed = Vec::new();
    for cell in 0..current.window.len() {
        let (x, y) = current.window.world_index(cell);
        match old.window.index(x, y) {
            None => uncovered.push(cell),
            Some(o) if (old.turfs[o as usize], old.areas[o as usize]) != (current.turfs[cell], current.areas[cell]) => changed.push(cell),
            Some(_) => {}
        }
    }
    // The client adds area table entries, so only new or changed ones are sent.
    let mut table: Vec<_> = current.area_apps.iter().filter(|&(k, v)| old.area_apps.get(k) != Some(v))
        .map(|(&k, &v)| (k, v)).collect();
    if table.len() >= usize::from(u16::MAX) || changed.len() > usize::from(u16::MAX) {
        return None;
    }
    let mut frames = Vec::new();
    if !uncovered.is_empty() {
        let mut turfs = Vec::new();
        for v in current.window.origin { push_u16(&mut turfs, v); }
        turfs.extend(encode_runs(&uncovered.iter().map(|&c| current.turfs[c]).collect::<Vec<_>>()));
        frames.push((T_TURF_SCROLL, turfs));
        let mut areas = encode_runs(&uncovered.iter().map(|&c| current.areas[c]).collect::<Vec<_>>());
        push_area_table(&mut areas, &std::mem::take(&mut table));
        frames.push((T_AREA_GRID, areas));
    }
    if !changed.is_empty() || !table.is_empty() {
        frames.push((T_TURF_PATCH, encode_patch(current, &changed, &table, world)?));
    }
    Some(frames)
}

// The turf ids are world cell indices, the same references a turf has elsewhere on the wire.
fn encode_patch(current: &Cells, changed: &[usize], table: &[(u32, u32)], world: [u16; 2]) -> Option<Vec<u8>> {
    let mut b = Vec::with_capacity(2 + changed.len() * 6);
    push_u16(&mut b, changed.len() as u16);
    let level = u64::from(current.window.origin[2]) * u64::from(world[1]);
    let width = u64::from(world[0]);
    for &cell in changed {
        let (x, y) = current.window.world_index(cell);
        let idx = (level + u64::try_from(y - 1).ok()?)
            .checked_mul(width)?
            .checked_add(u64::try_from(x - 1).ok()?)?;
        push_u32(&mut b, u32::try_from(idx).ok()?);
    }
    b.extend(encode_runs(&changed.iter().map(|&c| current.turfs[c]).collect::<Vec<_>>()));
    b.extend(encode_runs(&changed.iter().map(|&c| current.areas[c]).collect::<Vec<_>>()));
    if !table.is_empty() {
        push_area_table(&mut b, table);
    }
    Some(b)
}

fn full(current: &Cells) -> Vec<(u16, Vec<u8>)> {
    let mut turfs = Vec::new();
    for v in current.window.origin { push_u16(&mut turfs, v); }
    turfs.extend(encode_runs(&current.turfs));
    let mut areas = encode_runs(&current.areas);
    let table: Vec<_> = std::iter::once((0, 0)).chain(current.area_apps.iter().map(|(&k, &v)| (k, v))).collect();
    push_area_table(&mut areas, &table);
    vec![(T_TURF_GRID, turfs), (T_AREA_GRID, areas)]
}

fn push_area_table(b: &mut Vec<u8>, entries: &[(u32, u32)]) {
    push_u16(b, entries.len() as u16);
    for &(slot, appearance) in entries {
        push_u32(b, slot);
        push_u32(b, appearance);
    }
}

fn size(frames: &[(u16, Vec<u8>)]) -> usize {
    frames.iter().map(|(_, body)| body.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: [u16; 4] = [2; 4];

    #[test]
    fn stock_large_map_turf_block() {
        // DD 516's 80x55 world, 7x7 view and captured type-97 header.
        let grid = GridWindow::new([80, 55], [3, 3], [39, 25, 1], STILL);
        assert_eq!(grid.origin, [29, 15, 0]);
        assert_eq!(grid.size, [19, 19]);
        assert_eq!(grid.index(30, 16), Some(0));
        assert_eq!(grid.index(48, 34), Some(360));
        assert_eq!(grid.index(49, 34), None);
        assert_eq!(
            encode_runs(&[0; 361]),
            [0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 103]
        );
    }

    #[test]
    fn clamps_at_map_edges_and_preserves_level() {
        let grid = GridWindow::new([15, 240], [6, 7], [2, 239, 4], STILL);
        assert_eq!(grid.origin, [0, 213, 3]);
        assert_eq!(grid.size, [15, 27]);
        assert_eq!(grid.index(15, 240), Some(404));
    }

    fn follow_path(world: [u16; 2], start: [u16; 3], steps: &[(i16, i16)]) -> Vec<(usize, [u16; 3])> {
        let mut window = GridWindow::follow(None, world, [7, 7], start, STILL);
        let mut at = start;
        let mut moves = Vec::new();
        for (n, &(dx, dy)) in steps.iter().enumerate() {
            at = [at[0].wrapping_add_signed(dx), at[1].wrapping_add_signed(dy), at[2]];
            let next = GridWindow::follow(Some(&window), world, [7, 7], at, STILL);
            if next != window { moves.push((n + 1, next.origin)); }
            window = next;
        }
        moves
    }

    #[test]
    fn recentres_where_dream_daemon_516_does() {
        // DD 516.1689, view 7, 70x70 world: seven steps each north, north-east and south-west from 20,20, then a jump.
        let mut steps = vec![(0, 1); 7];
        steps.extend([(1, 1); 7]);
        steps.extend([(-1, -1); 7]);
        let moves = follow_path([70, 70], [20, 20, 1], &steps);
        assert_eq!(moves, [(5, [6, 11, 0]), (10, [9, 16, 0])]);
        let window = GridWindow::follow(None, [70, 70], [7, 7], [20, 27, 1], STILL);
        assert_eq!(GridWindow::follow(Some(&window), [70, 70], [7, 7], [50, 50, 1], STILL).origin, [36, 36, 0]);
        // The 60x40 capture walked east from 20,20 and recentred at 25 and 30.
        assert_eq!(follow_path([60, 40], [20, 20, 1], &[(1, 0); 12]), [(5, [11, 6, 0]), (10, [16, 6, 0])]);
    }

    #[test]
    fn edge_of_the_map_keeps_the_clamped_window() {
        let window = GridWindow::new([30, 30], [7, 7], [28, 28, 1], STILL);
        assert_eq!(window.origin, [3, 3, 0]);
        assert_eq!(GridWindow::follow(Some(&window), [30, 30], [7, 7], [30, 30, 1], STILL), window);
    }

    // DreamDaemon 516.1689, 100x100 world, view 4: client.pixel_x 70, then -70, then pixel_x 300 with pixel_y -300.
    #[test]
    fn a_pixel_offset_widens_the_window_on_the_side_it_slides_to() {
        let window = |margins| {
            let w = GridWindow::new([100, 100], [4, 4], [50, 50, 1], margins);
            (w.origin, w.size)
        };
        assert_eq!(window([2, 2, 5, 2]), ([39, 39, 0], [24, 21]));
        assert_eq!(window([5, 2, 2, 2]), ([36, 39, 0], [24, 21]));
        assert_eq!(window([2, 12, 12, 2]), ([39, 29, 0], [31, 31]));
    }

    #[test]
    fn a_pixel_offset_view_recentres_before_it_slides_past_the_cache() {
        let slid = [2, 2, 5, 2];
        let window = GridWindow::new([70, 70], [7, 7], [20, 20, 1], slid);
        assert_eq!(GridWindow::follow(Some(&window), [70, 70], [7, 7], [24, 20, 1], slid), window);
        assert_eq!(GridWindow::follow(Some(&window), [70, 70], [7, 7], [25, 20, 1], slid).origin, [11, 6, 0]);
    }

    fn labelled(window: GridWindow) -> Cells {
        let mut cells = Cells::new(window);
        for cell in 0..cells.turfs.len() {
            let (x, y) = cells.window.world_index(cell);
            cells.turfs[cell] = (x * 100 + y) as u32;
        }
        cells
    }

    fn decode_runs(mut b: &[u8], len: usize) -> (Vec<u32>, &[u8]) {
        let mut out = Vec::new();
        while out.len() < len {
            let v = u32::from_le_bytes(b[..4].try_into().unwrap());
            b = &b[4..];
            if v == u32::MAX {
                let last = *out.last().unwrap();
                out.extend(std::iter::repeat_n(last, usize::from(b[0]) + 1));
                b = &b[1..];
            } else {
                out.push(v);
            }
        }
        (out, b)
    }

    #[test]
    fn diagonal_recentre_sends_the_uncovered_cells_in_scanline_order() {
        // DD 516.1689 moved from 6,11 to 9,16 and sent 201 cells: T34_17 T35_17 T36_17 T34_18 first, row 43 last.
        let world = [70, 70];
        let old = labelled(GridWindow { origin: [6, 11, 0], size: [27, 27] });
        let new = labelled(GridWindow { origin: [9, 16, 0], size: [27, 27] });
        let mut frames = Vec::new();
        update(Some(&old), &new, world, &mut frames);
        assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [20, 32]);
        assert_eq!(&frames[0].1[..6], [9, 0, 16, 0, 0, 0]);
        let (cells, rest) = decode_runs(&frames[0].1[6..], 201);
        assert!(rest.is_empty());
        assert_eq!(cells[..4], [3417, 3517, 3617, 3418]);
        assert_eq!(cells[66], 1039);
        assert_eq!(cells[200], 3643);
        assert_eq!(frames[1].1, hex("00000000ffffffffc70000"));
    }

    #[test]
    fn straight_recentre_matches_the_captured_area_strip() {
        let old = labelled(GridWindow { origin: [6, 6, 0], size: [27, 27] });
        let new = labelled(GridWindow { origin: [11, 6, 0], size: [27, 27] });
        let mut frames = Vec::new();
        update(Some(&old), &new, [60, 40], &mut frames);
        let (cells, _) = decode_runs(&frames[0].1[6..], 135);
        assert_eq!(cells[..6], [3407, 3507, 3607, 3707, 3807, 3408]);
        assert_eq!(frames[1].1, hex("00000000ffffffff850000"));
    }

    #[test]
    fn turf_changes_inside_the_window_match_the_captured_patch() {
        // DD 516.1689 renamed 19,18 and 21,21 in a 70x70 world.
        let window = GridWindow { origin: [6, 6, 0], size: [27, 27] };
        let old = Cells::new(window.clone());
        let mut new = Cells::new(window.clone());
        new.turfs[window.index(19, 18).unwrap() as usize] = 0x132c;
        new.turfs[window.index(21, 21).unwrap() as usize] = 0x132b;
        let mut frames = Vec::new();
        update(Some(&old), &new, [70, 70], &mut frames);
        assert_eq!(frames, [(241, hex("0200b80400008c0500002c1300002b13000000000000ffffffff00"))]);
        let mut renamed = Cells::new(window.clone());
        renamed.turfs[window.index(22, 20).unwrap() as usize] = 0x1329;
        frames.clear();
        update(Some(&old), &renamed, [70, 70], &mut frames);
        assert_eq!(frames, [(241, hex("0100470500002913000000000000"))]);
    }

    #[test]
    fn repeated_appearances_and_new_areas_match_the_captured_patches() {
        // DD 516.1689 named five turfs "SAME", then moved 18,19 and 19,19 into a new area with appearance 0x132a.
        let window = GridWindow { origin: [6, 6, 0], size: [27, 27] };
        let old = Cells::new(window.clone());
        let mut same = Cells::new(window.clone());
        for (x, y) in [(21, 20), (22, 20), (23, 20), (24, 20), (30, 22)] {
            same.turfs[window.index(x, y).unwrap() as usize] = 0x1329;
        }
        let mut frames = Vec::new();
        update(Some(&old), &same, [70, 70], &mut frames);
        assert_eq!(frames, [(241, hex("050046050000470500004805000049050000db05000029130000ffffffff0300000000ffffffff03"))]);
        let mut area = Cells::new(window.clone());
        for (x, y, app) in [(18, 19, 0xe28), (19, 19, 0xe27)] {
            let cell = window.index(x, y).unwrap() as usize;
            (area.turfs[cell], area.areas[cell]) = (app, 1);
        }
        area.area_apps.insert(1, 0x132a);
        frames.clear();
        update(Some(&old), &area, [70, 70], &mut frames);
        assert_eq!(frames, [(241, hex("0200fd040000fe040000280e0000270e000001000000ffffffff000100010000002a130000"))]);
    }

    #[test]
    fn unchanged_cells_send_nothing_and_a_bare_area_change_sends_no_cells() {
        let window = GridWindow { origin: [6, 6, 0], size: [27, 27] };
        let old = labelled(window.clone());
        let mut frames = Vec::new();
        update(Some(&old), &labelled(window.clone()), [70, 70], &mut frames);
        assert!(frames.is_empty());
        let mut areas = labelled(window);
        areas.area_apps.insert(5, 9);
        update(Some(&old), &areas, [70, 70], &mut frames);
        // DD 516.1689, an overlay added to an area.
        assert_eq!(frames, [(241, hex("000001000500000009000000"))]);
    }

    #[test]
    fn a_recentre_carries_only_new_area_entries() {
        let old = labelled(GridWindow { origin: [6, 6, 0], size: [27, 27] });
        let mut new = labelled(GridWindow { origin: [7, 6, 0], size: [27, 27] });
        new.area_apps.insert(5, 9);
        let mut frames = Vec::new();
        update(Some(&old), &new, [60, 40], &mut frames);
        assert_eq!(frames[1], (32, hex("00000000ffffffff1901000500000009000000")));
    }

    #[test]
    fn patch_index_u32_overflow_falls_back_to_full_grid() {
        let overflow_window = GridWindow { origin: [0, 0, 1100], size: [4, 4] };
        let old = Cells::new(overflow_window.clone());
        let mut new = Cells::new(overflow_window);
        new.turfs[0] = 42;
        let mut frames = Vec::new();
        update(Some(&old), &new, [2000, 2000], &mut frames);
        assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [T_TURF_GRID, T_AREA_GRID]);

        let fits_window = GridWindow { origin: [0, 0, 1000], size: [4, 4] };
        let old = Cells::new(fits_window.clone());
        let mut new = Cells::new(fits_window);
        new.turfs[0] = 42;
        frames.clear();
        update(Some(&old), &new, [2000, 2000], &mut frames);
        assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [T_TURF_PATCH]);
        let cell_id = u32::from_le_bytes(frames[0].1[2..6].try_into().unwrap());
        assert_eq!(cell_id, 4_000_000_000);
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }
}
