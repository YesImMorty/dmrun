//! Geometric tile visibility for the native client's map presentation.
//! Input is a centered, row-major rectangle: zero blocks sight, nonzero is clear.
//! Sight flags, illumination and the visibility of individual atoms are applied by the caller.

use super::grid::{any_zero_u8, TurfGrid};

/// Auto-vectorized conversion from row-major `clear` (`0` = opaque, nonzero = clear)
/// to boolean `opaque` mask (`true` = opaque).
#[inline]
pub(super) fn clear_to_opaque(clear: &[u8]) -> Vec<bool> {
    let mut out = vec![false; clear.len()];
    for (dst, &src) in out.iter_mut().zip(clear) {
        *dst = src == 0;
    }
    out
}

/// SIMD-friendly check for whether every boolean in `slice` is `true`.
#[inline]
fn all_true(slice: &[bool]) -> bool {
    // SAFETY: `bool` has the exact layout of `u8` with values `0` (`false`) or `1` (`true`).
    let bytes = unsafe { std::slice::from_raw_parts(slice.as_ptr() as *const u8, slice.len()) };
    !any_zero_u8(bytes)
}

/// Trace between tile centers, stopping at the first opaque intermediate tile.
/// Crossing a corner goes between its two neighboring tiles. Either side may
/// be grazed individually, but a pair of opaque neighbors closes the gap.
pub(super) fn visual_visibility(clear: &[u8], rx: i32, ry: i32) -> Vec<bool> {
    let width = 2 * rx + 1;
    let height = 2 * ry + 1;
    let len = (width * height) as usize;
    debug_assert_eq!(clear.len(), len);
    let clear = &clear[..len];
    if !any_zero_u8(clear) {
        return vec![true; len];
    }
    let center = ry * width + rx;
    let mut visible = vec![false; len];
    visible[center as usize] = true;

    // Fast O(rx + ry) sweeps for the 4 cardinal axes.
    for step_x in [-1i32, 1] {
        let mut cell = center;
        for _ in 1..=rx {
            cell += step_x;
            visible[cell as usize] = true;
            if clear[cell as usize] == 0 {
                break;
            }
        }
    }
    for step_y in [-width, width] {
        let mut cell = center;
        for _ in 1..=ry {
            cell += step_y;
            visible[cell as usize] = true;
            if clear[cell as usize] == 0 {
                break;
            }
        }
    }
    // Fast O(min(rx, ry)) sweeps for the 4 main diagonals (|x| == |y|).
    let diag_max = rx.min(ry);
    for step_x in [-1i32, 1] {
        for step_y in [-width, width] {
            let mut cell = center;
            for _ in 1..=diag_max {
                if clear[(cell + step_x) as usize] == 0 && clear[(cell + step_y) as usize] == 0 {
                    break;
                }
                cell += step_x + step_y;
                visible[cell as usize] = true;
                if clear[cell as usize] == 0 {
                    break;
                }
            }
        }
    }

    // General off-axis cells (x != 0, y != 0, |x| != |y|).
    for y in -ry..=ry {
        if y == 0 {
            continue;
        }
        let step_y = y.signum() * width;
        let dy = y.abs();
        let dy2 = 2 * dy;
        let row_target = center + y * width;
        for x in -rx..=rx {
            let dx = x.abs();
            if dx == 0 || dx == dy {
                continue;
            }
            let target = row_target + x;
            let step_x = x.signum();
            // In units of 1/(2*abs(x*y)), these are the distances to the
            // first vertical and horizontal boundaries. No floating-point ties.
            let dx2 = 2 * dx;
            let (mut next_x, mut next_y) = (dy, dx);
            let mut cell = center;
            let seen = loop {
                if cell == target {
                    break true;
                }
                if next_x < next_y {
                    cell += step_x;
                    next_x += dy2;
                } else if next_x > next_y {
                    cell += step_y;
                    next_y += dx2;
                } else {
                    if clear[(cell + step_x) as usize] == 0
                        && clear[(cell + step_y) as usize] == 0
                    {
                        break false;
                    }
                    cell += step_x + step_y;
                    next_x += dy2;
                    next_y += dx2;
                }
                if cell != target && clear[cell as usize] == 0 {
                    break false;
                }
            };
            visible[target as usize] = seen;
        }
    }
    visible
}

/// Sample a centered rectangle directly from a synced `TurfGrid` SoA opacity plane
/// and compute `visual_visibility` without touching `Obj`/`VarStore`.
#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub(super) fn visual_visibility_from_soa(
    grid: &TurfGrid,
    cx: i32,
    cy: i32,
    cz: i32,
    rx: i32,
    ry: i32,
    opacity_rev: u64,
    clear_scratch: &mut Vec<u8>,
) -> Option<Vec<bool>> {
    clear_scratch.clear();
    if !grid.sample_clear_rect_soa(cz, cx - rx, cx + rx, cy - ry, cy + ry, opacity_rev, clear_scratch) {
        return None;
    }
    Some(visual_visibility(clear_scratch, rx, ry))
}

#[inline]
fn ray_clear(
    clear: &[u8],
    width: i32,
    height: i32,
    ox: f32,
    oy: f32,
    tx: f32,
    ty: f32,
    stop_x: i32,
    stop_y: i32,
) -> bool {
    let wf = width as f32 - 0.001;
    let hf = height as f32 - 0.001;
    let orig_x = ox.clamp(0.001, wf);
    let orig_y = oy.clamp(0.001, hf);
    let dest_x = tx.clamp(0.001, wf);
    let dest_y = ty.clamp(0.001, hf);
    let dx = dest_x - orig_x;
    let dy = dest_y - orig_y;
    let mut cx = orig_x.floor() as i32;
    let mut cy = orig_y.floor() as i32;
    if cx == stop_x && cy == stop_y {
        return true;
    }
    let w_u = width as u32;
    let h_u = height as u32;
    if (cx as u32) >= w_u || (cy as u32) >= h_u {
        return false;
    }
    let step_x: i32 = if dx >= 0.0 { 1 } else { -1 };
    let step_y: i32 = if dy >= 0.0 { 1 } else { -1 };
    let inv_x = if dx.abs() > 1e-5 { 1.0 / dx } else { 1e6 };
    let inv_y = if dy.abs() > 1e-5 { 1.0 / dy } else { 1e6 };
    let t_delta_x = inv_x.abs();
    let t_delta_y = inv_y.abs();
    let next_x = if dx >= 0.0 { (cx + 1) as f32 } else { cx as f32 };
    let next_y = if dy >= 0.0 { (cy + 1) as f32 } else { cy as f32 };
    let mut t_max_x = ((next_x - orig_x) * inv_x).abs();
    let mut t_max_y = ((next_y - orig_y) * inv_y).abs();
    let max_steps = (width + height + 8) as usize;
    // Peel s = 0 (skip opacity check on origin cell) so the hot loop has no `s > 0` branch.
    if t_max_x >= 1.0 && t_max_y >= 1.0 {
        return true;
    }
    if (t_max_x - t_max_y).abs() < 1e-5 {
        let nx = cx + step_x;
        let ny = cy + step_y;
        let bx = (nx as u32) < w_u && clear[(cy * width + nx) as usize] == 0;
        let by = (ny as u32) < h_u && clear[(ny * width + cx) as usize] == 0;
        if bx && by {
            return false;
        }
    }
    if t_max_x < t_max_y {
        t_max_x += t_delta_x;
        cx += step_x;
    } else {
        t_max_y += t_delta_y;
        cy += step_y;
    }
    for _ in 1..max_steps {
        if cx == stop_x && cy == stop_y {
            return true;
        }
        if (cx as u32) >= w_u || (cy as u32) >= h_u {
            return false;
        }
        if clear[(cy * width + cx) as usize] == 0 {
            return false;
        }
        if t_max_x >= 1.0 && t_max_y >= 1.0 {
            return true;
        }
        if (t_max_x - t_max_y).abs() < 1e-5 {
            let nx = cx + step_x;
            let ny = cy + step_y;
            let bx = (nx as u32) < w_u && clear[(cy * width + nx) as usize] == 0;
            let by = (ny as u32) < h_u && clear[(ny * width + cx) as usize] == 0;
            if bx && by {
                return false;
            }
        }
        if t_max_x < t_max_y {
            t_max_x += t_delta_x;
            cx += step_x;
        } else {
            t_max_y += t_delta_y;
            cy += step_y;
        }
    }
    false
}

/// Mark all cells reachable from `origins` via 4-connected steps through
/// `clear[cell] != 0` cells (the origin cell itself is always seeded even if
/// opaque, matching `ray_clear`'s `s = 0` skip). Because `ray_clear` only ever
/// steps 4-connected through `clear != 0` cells, any target/stop cell not
/// marked reachable is guaranteed to return `false` for every origin in `origins`.
fn mark_reachable_from_origins(
    clear: &[u8],
    width: i32,
    height: i32,
    origins: &[(f32, f32)],
    reachable: &mut [bool],
    queue: &mut Vec<(u32, u16, u16)>,
) {
    let wf = width as f32 - 0.001;
    let hf = height as f32 - 0.001;
    let w = width as usize;
    let h = height as usize;
    queue.clear();
    for &(ox, oy) in origins {
        let cx = (ox.clamp(0.001, wf).floor() as i32).clamp(0, width - 1) as usize;
        let cy = (oy.clamp(0.001, hf).floor() as i32).clamp(0, height - 1) as usize;
        let idx = cy * w + cx;
        if !reachable[idx] {
            reachable[idx] = true;
            queue.push((idx as u32, cx as u16, cy as u16));
        }
    }
    let mut head = 0usize;
    while head < queue.len() {
        let (u32_idx, ux16, uy16) = queue[head];
        head += 1;
        let u = u32_idx as usize;
        let ux = ux16 as usize;
        let uy = uy16 as usize;
        if ux > 0 {
            let v = u - 1;
            if clear[v] != 0 && !reachable[v] {
                reachable[v] = true;
                queue.push((v as u32, ux16 - 1, uy16));
            }
        }
        if ux + 1 < w {
            let v = u + 1;
            if clear[v] != 0 && !reachable[v] {
                reachable[v] = true;
                queue.push((v as u32, ux16 + 1, uy16));
            }
        }
        if uy > 0 {
            let v = u - w;
            if clear[v] != 0 && !reachable[v] {
                reachable[v] = true;
                queue.push((v as u32, ux16, uy16 - 1));
            }
        }
        if uy + 1 < h {
            let v = u + w;
            if clear[v] != 0 && !reachable[v] {
                reachable[v] = true;
                queue.push((v as u32, ux16, uy16 + 1));
            }
        }
    }
}

/// Extend an existing visibility mask with sub-tile DDA rays from `origins`
/// only on cells that are currently `false`. Bit-exact with testing `origins`
/// inside `ray_box_visibility_soft`.
pub(super) fn ray_box_visibility_soft_extend(
    visible: &mut [bool],
    clear: &[u8],
    rx: i32,
    ry: i32,
    origins: &[(f32, f32)],
) {
    if origins.is_empty() {
        return;
    }
    let width = 2 * rx + 1;
    let height = 2 * ry + 1;
    let len = (width * height) as usize;
    debug_assert_eq!(clear.len(), len);
    debug_assert_eq!(visible.len(), len);
    let clear = &clear[..len];
    let visible = &mut visible[..len];
    for &(eye_x, eye_y) in origins {
        let eye_cell_x = (eye_x.floor() as i32).clamp(0, width - 1);
        let eye_cell_y = (eye_y.floor() as i32).clamp(0, height - 1);
        visible[(eye_cell_y * width + eye_cell_x) as usize] = true;
    }
    if all_true(visible) {
        return;
    }
    let mut stack_reach = [false; 1024];
    let mut heap_reach;
    let reachable: &mut [bool] = if len <= stack_reach.len() {
        &mut stack_reach[..len]
    } else {
        heap_reach = vec![false; len];
        &mut heap_reach[..]
    };
    let mut queue = Vec::with_capacity(len.min(512));
    mark_reachable_from_origins(clear, width, height, origins, reachable, &mut queue);

    let w = width as usize;
    for gy in 0..height {
        let row = (gy * width) as usize;
        for gx in 0..width {
            let idx = row + gx as usize;
            if visible[idx] {
                continue;
            }
            if clear[idx] != 0 {
                if !reachable[idx] {
                    continue;
                }
                let fx = gx as f32;
                let fy = gy as f32;
                let samples = [
                    (fx + 0.5, fy + 0.5),
                    (fx + 0.03, fy + 0.03),
                    (fx + 0.97, fy + 0.03),
                    (fx + 0.03, fy + 0.97),
                    (fx + 0.97, fy + 0.97),
                ];
                if origins.iter().any(|&(eye_x, eye_y)| {
                    samples
                        .iter()
                        .any(|&(tx, ty)| ray_clear(clear, width, height, eye_x, eye_y, tx, ty, gx, gy))
                }) {
                    visible[idx] = true;
                }
            } else {
                // Skip walls completely surrounded by unreachable cells.
                let any_adj = (gx > 0 && reachable[idx - 1])
                    || (gx + 1 < width && reachable[idx + 1])
                    || (gy > 0 && reachable[idx - w])
                    || (gy + 1 < height && reachable[idx + w]);
                if !any_adj {
                    continue;
                }
                let mut wall_seen = false;
                for &(eye_x, eye_y) in origins {
                    let sx = if eye_x <= gx as f32 {
                        -1
                    } else if eye_x >= (gx + 1) as f32 {
                        1
                    } else {
                        0
                    };
                    let sy = if eye_y <= gy as f32 {
                        -1
                    } else if eye_y >= (gy + 1) as f32 {
                        1
                    } else {
                        0
                    };
                    let nx = gx + sx;
                    let ny = gy + sy;
                    let open_x = sx != 0
                        && nx >= 0
                        && nx < width
                        && reachable[row + nx as usize]
                        && clear[row + nx as usize] != 0;
                    let open_y = sy != 0
                        && ny >= 0
                        && ny < height
                        && reachable[(ny * width + gx) as usize]
                        && clear[(ny * width + gx) as usize] != 0;
                    if open_x {
                        let tx = gx as f32 + if sx < 0 { -0.02 } else { 1.02 };
                        let fy = gy as f32;
                        for ty in [fy + 0.05, fy + 0.5, fy + 0.95] {
                            if ray_clear(clear, width, height, eye_x, eye_y, tx, ty, nx, gy) {
                                wall_seen = true;
                                break;
                            }
                        }
                    }
                    if !wall_seen && open_y {
                        let ty = gy as f32 + if sy < 0 { -0.02 } else { 1.02 };
                        let fx = gx as f32;
                        for tx in [fx + 0.05, fx + 0.5, fx + 0.95] {
                            if ray_clear(clear, width, height, eye_x, eye_y, tx, ty, gx, ny) {
                                wall_seen = true;
                                break;
                            }
                        }
                    }
                    if wall_seen {
                        break;
                    }
                }
                if wall_seen {
                    visible[idx] = true;
                }
            }
        }
    }
}

/// Conservative sub-tile ray-box visibility for SS14 ray fog-of-war:
/// keeps a tile in `visible` if ANY sub-tile corner/face sample has an
/// unblocked continuous DDA ray from ANY of `origins`, so items on partially
/// lit tiles or newly swept glide paths are sent to the GPU shader without
/// exposing missing black tiles during fast movement.
pub(super) fn ray_box_visibility_soft(
    clear: &[u8],
    rx: i32,
    ry: i32,
    origins: &[(f32, f32)],
) -> Vec<bool> {
    let width = 2 * rx + 1;
    let height = 2 * ry + 1;
    let len = (width * height) as usize;
    debug_assert_eq!(clear.len(), len);
    let clear = &clear[..len];
    if !any_zero_u8(clear) {
        return vec![true; len];
    }
    let mut visible = visual_visibility(clear, rx, ry);
    ray_box_visibility_soft_extend(&mut visible, clear, rx, ry, origins);
    visible
}

#[cfg(test)]
pub(super) fn ray_box_visibility(
    clear: &[u8],
    rx: i32,
    ry: i32,
    eye_x: f32,
    eye_y: f32,
) -> Vec<bool> {
    ray_box_visibility_soft(clear, rx, ry, &[(eye_x, eye_y)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_native_packets_for_forty_eight_held_out_rectangles() {
        let data = include_str!("../../../tests/native/stock-visibility/geometry-golden.txt");
        let blocks = data.split("\n\n").skip(1);
        let mut checked = 0;
        for block in blocks {
            let mut lines = block.lines();
            let Some(header) = lines.next() else { continue };
            let mut fields = header.split_whitespace();
            let name = fields.next().unwrap();
            let rx: i32 = fields.next().unwrap().parse().unwrap();
            let ry: i32 = fields.next().unwrap().parse().unwrap();
            let cells: Vec<_> = lines.flat_map(str::bytes).collect();
            let clear: Vec<_> = cells
                .iter()
                .map(|c| u8::from(!matches!(c, b'+' | b'#')))
                .collect();
            let mask = visual_visibility(&clear, rx, ry);
            for (i, (&c, &seen)) in cells.iter().zip(&mask).enumerate() {
                if c != b'~' {
                    assert_eq!(seen, matches!(c, b'+' | b'@'), "{name}, cell {i}");
                }
            }
            checked += 1;
        }
        assert_eq!(checked, 48);
    }

    #[test]
    fn a_wall_is_visible_and_single_corners_are_open_but_double_corners_are_sealed() {
        for sx in [-1, 1] {
            for sy in [-1, 1] {
                let idx = |x: i32, y: i32| ((3 + y) * 11 + 5 + x) as usize;
                let mut cells = vec![1; 77];
                cells[idx(0, 0)] = 0;
                cells[idx(sx, 0)] = 0;
                let seen = visual_visibility(&cells, 5, 3);
                assert!(seen[idx(0, 0)] && seen[idx(sx, 0)] && seen[idx(2 * sx, 2 * sy)]);
                assert!(!seen[idx(2 * sx, 0)] && !seen[idx(3 * sx, sy)]);
                cells[idx(0, sy)] = 0;
                let seen = visual_visibility(&cells, 5, 3);
                assert!(!seen[idx(sx, sy)] && !seen[idx(2 * sx, 2 * sy)]);
            }
        }
    }

    #[test]
    fn ray_box_visibility_hides_blocked_tiles_and_reveals_partially_lit_corners() {
        // 5x5 grid with observer at (2.5, 2.5) and one opaque wall at (3, 2).
        let (rx, ry) = (2, 2);
        let idx = |x: i32, y: i32| (y * 5 + x) as usize;
        let mut clear = vec![1u8; 25];
        clear[idx(3, 2)] = 0;

        let seen = ray_box_visibility(&clear, rx, ry, 2.5, 2.5);
        assert!(seen[idx(3, 2)], "opaque wall's exposed front face should be visible");
        assert!(!seen[idx(4, 2)], "tile directly behind opaque wall must remain occluded");
        assert!(!seen[idx(4, 1)], "all of (4,1) lies in (3,2)'s shadow from center (2.5,2.5)");

        // Sub-tile eye step downward (-0.4 tiles) brings (4,1)'s bottom edge into view.
        let shifted = ray_box_visibility(&clear, rx, ry, 2.5, 2.1);
        assert!(shifted[idx(4, 1)], "shifted sub-tile eye should see past wall edge into (4,1)");
        assert!(!shifted[idx(4, 2)], "directly occluded (4,2) still remains hidden");

        // A wall 2 tiles east at (6, 4) (in a 9x9 grid, eye at (4.5, 4.5))
        // blocks center-to-center LOS to (8, 5), even though the diagonal ray
        // past (6.0, 5.0) lights the upper portion of (8, 5).
        let (prx, pry) = (4, 4);
        let pw = 2 * prx + 1;
        let pidx = |x: i32, y: i32| (y * pw + x) as usize;
        let mut far_wall = vec![1u8; (pw * pw) as usize];
        far_wall[pidx(6, 4)] = 0;
        let stock = visual_visibility(&far_wall, prx, pry);
        let ray = ray_box_visibility(&far_wall, prx, pry, 4.5, 4.5);
        assert!(!stock[pidx(8, 5)], "stock center-to-center LOS occludes (8,5) behind (6,4)");
        assert!(ray[pidx(8, 5)], "ray-box LOS must reveal partially lit (8,5) to GPU shader");
        assert!(!ray[pidx(8, 4)], "directly occluded (8,4) behind (6,4) stays hidden");
    }

    #[test]
    fn ray_box_visibility_soft_retains_prev_eye_and_aperture_tiles() {
        // 7x7 grid with opaque walls at (4, 3) and (4, 4).
        let (rx, ry) = (3, 3);
        let width = 2 * rx + 1;
        let idx = |x: i32, y: i32| (y * width + x) as usize;
        let mut clear = vec![1u8; (width * width) as usize];
        clear[idx(4, 3)] = 0;
        clear[idx(4, 4)] = 0;

        // From curr_eye (3.5, 3.5), (5, 3) is directly behind (4, 3).
        // With prev_eye (3.5, 2.5) included in soft origins, (5, 3)'s exposed
        // lower corner is retained so eyeGlide cannot flash missing black tiles,
        // while doubly-blocked (5, 4) stays occluded.
        let curr_only = ray_box_visibility(&clear, rx, ry, 3.5, 3.5);
        assert!(!curr_only[idx(5, 3)], "from curr_eye alone (5,3) is occluded behind (4,3)");
        assert!(!curr_only[idx(5, 4)], "from curr_eye alone (5,4) is occluded");

        let with_prev = ray_box_visibility_soft(&clear, rx, ry, &[(3.5, 3.5), (3.5, 2.5)]);
        assert!(with_prev[idx(5, 3)], "soft union with prev_eye must retain (5,3)");
        assert!(!with_prev[idx(5, 4)], "doubly-blocked (5,4) must stay hidden");
    }

    /// Unpruned brute-force reference implementation of `ray_box_visibility_soft`
    /// used to verify that 4-connected reachability BFS pruning and base+extend
    /// union decomposition are 100% bit-exact.
    fn ray_box_visibility_soft_reference(
        clear: &[u8],
        rx: i32,
        ry: i32,
        origins: &[(f32, f32)],
    ) -> Vec<bool> {
        let width = 2 * rx + 1;
        let height = 2 * ry + 1;
        let mut visible = visual_visibility(clear, rx, ry);
        for &(eye_x, eye_y) in origins {
            let eye_cell_x = (eye_x.floor() as i32).clamp(0, width - 1);
            let eye_cell_y = (eye_y.floor() as i32).clamp(0, height - 1);
            visible[(eye_cell_y * width + eye_cell_x) as usize] = true;
        }
        for gy in 0..height {
            let row = (gy * width) as usize;
            for gx in 0..width {
                let idx = row + gx as usize;
                if visible[idx] {
                    continue;
                }
                if clear[idx] != 0 {
                    let fx = gx as f32;
                    let fy = gy as f32;
                    let samples = [
                        (fx + 0.5, fy + 0.5),
                        (fx + 0.03, fy + 0.03),
                        (fx + 0.97, fy + 0.03),
                        (fx + 0.03, fy + 0.97),
                        (fx + 0.97, fy + 0.97),
                    ];
                    if origins.iter().any(|&(eye_x, eye_y)| {
                        samples
                            .iter()
                            .any(|&(tx, ty)| ray_clear(clear, width, height, eye_x, eye_y, tx, ty, gx, gy))
                    }) {
                        visible[idx] = true;
                    }
                } else {
                    let mut wall_seen = false;
                    for &(eye_x, eye_y) in origins {
                        let sx = if eye_x <= gx as f32 { -1 } else if eye_x >= (gx + 1) as f32 { 1 } else { 0 };
                        let sy = if eye_y <= gy as f32 { -1 } else if eye_y >= (gy + 1) as f32 { 1 } else { 0 };
                        let nx = gx + sx;
                        let ny = gy + sy;
                        let open_x = sx != 0 && nx >= 0 && nx < width && clear[row + nx as usize] != 0;
                        let open_y = sy != 0 && ny >= 0 && ny < height && clear[(ny * width + gx) as usize] != 0;
                        if open_x {
                            let tx = gx as f32 + if sx < 0 { -0.02 } else { 1.02 };
                            let fy = gy as f32;
                            for ty in [fy + 0.05, fy + 0.5, fy + 0.95] {
                                if ray_clear(clear, width, height, eye_x, eye_y, tx, ty, nx, gy) {
                                    wall_seen = true;
                                    break;
                                }
                            }
                        }
                        if !wall_seen && open_y {
                            let ty = gy as f32 + if sy < 0 { -0.02 } else { 1.02 };
                            let fx = gx as f32;
                            for tx in [fx + 0.05, fx + 0.5, fx + 0.95] {
                                if ray_clear(clear, width, height, eye_x, eye_y, tx, ty, gx, ny) {
                                    wall_seen = true;
                                    break;
                                }
                            }
                        }
                        if wall_seen {
                            break;
                        }
                    }
                    if wall_seen {
                        visible[idx] = true;
                    }
                }
            }
        }
        visible
    }

    #[test]
    fn bfs_pruned_and_extended_ray_visibility_matches_reference_bit_for_bit() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..300 {
            let rx = [2, 4, 6, 9][case % 4];
            let ry = [2, 3, 5, 7][(case / 4) % 4];
            let width = 2 * rx + 1;
            let height = 2 * ry + 1;
            let len = (width * height) as usize;
            let density = [0, 15, 35, 55, 80, 100][case % 6];
            let mut clear = vec![1u8; len];
            for cell in &mut clear {
                if (next_u64() % 100) < density {
                    *cell = 0;
                }
            }
            // Occasionally seal off a room or make center opaque.
            if case % 5 == 0 {
                let cx = rx as usize;
                let cy = ry as usize;
                clear[cy * width as usize + cx] = 0;
            }
            let step_x = ((next_u64() % 33) as i32 - 16) as f32 / 32.0;
            let step_y = ((next_u64() % 33) as i32 - 16) as f32 / 32.0;
            let ex = (rx as f32 + 0.5 + step_x).clamp(0.01, width as f32 - 0.01);
            let ey = (ry as f32 + 0.5 + step_y).clamp(0.01, height as f32 - 0.01);
            let mut base = vec![(ex, ey)];
            for (dx, dy) in [(0.2, 0.0), (-0.2, 0.0), (0.0, 0.2), (0.0, -0.2), (0.14, 0.14), (-0.14, -0.14)] {
                let px = (ex + dx).clamp(0.01, width as f32 - 0.01);
                let py = (ey + dy).clamp(0.01, height as f32 - 0.01);
                base.push((px, py));
            }
            let prev = vec![
                ((ex + 0.8).clamp(0.01, width as f32 - 0.01), (ey - 0.6).clamp(0.01, height as f32 - 0.01)),
                ((ex + 0.4).clamp(0.01, width as f32 - 0.01), (ey - 0.3).clamp(0.01, height as f32 - 0.01)),
            ];
            let mut all = base.clone();
            all.extend_from_slice(&prev);

            let expected = ray_box_visibility_soft_reference(&clear, rx, ry, &all);
            let actual = ray_box_visibility_soft(&clear, rx, ry, &all);
            assert_eq!(actual, expected, "BFS-pruned mismatch on case {case}");

            let mut decomposed = ray_box_visibility_soft(&clear, rx, ry, &base);
            ray_box_visibility_soft_extend(&mut decomposed, &clear, rx, ry, &prev);
            assert_eq!(decomposed, expected, "base+extend mismatch on case {case}");
        }
    }

    fn visual_visibility_reference(clear: &[u8], rx: i32, ry: i32) -> Vec<bool> {
        let width = 2 * rx + 1;
        let height = 2 * ry + 1;
        let len = (width * height) as usize;
        let clear = &clear[..len];
        let center = ry * width + rx;
        let mut visible = Vec::with_capacity(len);
        for y in -ry..=ry {
            let step_y = y.signum() * width;
            let dy = y.abs();
            let dy2 = 2 * dy;
            let row_target = center + y * width;
            for x in -rx..=rx {
                let target = row_target + x;
                let step_x = x.signum();
                let dx = x.abs();
                let dx2 = 2 * dx;
                let (mut next_x, mut next_y) = (dy, dx);
                let mut cell = center;
                let seen = loop {
                    if cell == target {
                        break true;
                    }
                    if next_x < next_y {
                        cell += step_x;
                        next_x += dy2;
                    } else if next_x > next_y {
                        cell += step_y;
                        next_y += dx2;
                    } else {
                        if clear[(cell + step_x) as usize] == 0 && clear[(cell + step_y) as usize] == 0 {
                            break false;
                        }
                        cell += step_x + step_y;
                        next_x += dy2;
                        next_y += dx2;
                    }
                    if cell != target && clear[cell as usize] == 0 {
                        break false;
                    }
                };
                visible.push(seen);
            }
        }
        visible
    }

    #[test]
    fn fast_visual_visibility_and_soa_path_match_reference_across_500_random_grids() {
        use crate::value::ObjId;

        let mut seed: u64 = 0x517c_c1b7_2722_0a95;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..500 {
            let rx = [0, 1, 2, 5, 7, 9][case % 6];
            let ry = [0, 1, 3, 5, 7][case % 5];
            let w = 2 * rx + 1;
            let h = 2 * ry + 1;
            let len = (w * h) as usize;
            let density = [0, 10, 30, 60, 90, 100][case % 6];
            let mut clear = vec![1u8; len];
            for cell in &mut clear {
                if (next_u64() % 100) < density {
                    *cell = 0;
                }
            }
            let expected = visual_visibility_reference(&clear, rx, ry);
            let actual = visual_visibility(&clear, rx, ry);
            assert_eq!(actual, expected, "visual_visibility mismatch on case {case} ({rx}x{ry})");

            // Also verify direct TurfGrid SoA -> visual_visibility_from_soa parity.
            if case < 40 && rx > 0 && ry > 0 {
                let mut grid = TurfGrid::default();
                for gy in 0..h {
                    for gx in 0..w {
                        let id = ObjId((gy * w + gx + 1) as u32);
                        grid.insert((gx + 1, gy + 1, 1), id);
                    }
                }
                grid.sync_rect_opacity(1, 1, w, 1, h, 7, |id| {
                    let idx = (id.0 - 1) as usize;
                    u8::from(clear[idx] == 0)
                });
                let mut scratch = Vec::new();
                let soa = visual_visibility_from_soa(&grid, rx + 1, ry + 1, 1, rx, ry, 7, &mut scratch)
                    .expect("synced SoA rect must succeed");
                assert_eq!(soa, expected, "visual_visibility_from_soa mismatch on case {case}");
                assert_eq!(clear_to_opaque(&scratch), clear.iter().map(|&c| c == 0).collect::<Vec<_>>());
            }
        }
    }
}
