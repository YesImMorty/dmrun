//! Engine-native sprite-pixel alpha-mask, transform-aware AABB/ray-hit, and
//! oversized-transform tracking primitives for pixel movement and projectiles.

use crate::icons::AlphaMask;
use crate::interp::*;
use crate::value::*;
use super::matrix::Mat;

pub(crate) const MAT_IDENTITY: Mat = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

#[inline]
pub(crate) fn mat_is_non_identity(m: Mat) -> bool {
    m[0] != 1.0 || m[1] != 0.0 || m[2] != 0.0 || m[3] != 0.0 || m[4] != 1.0 || m[5] != 0.0
}

#[inline]
pub(crate) fn mat_is_oversized(m: Mat) -> bool {
    m[0].hypot(m[3]) > 1.25
        || m[1].hypot(m[4]) > 1.25
        || m[2].abs() > 8.0
        || m[5].abs() > 8.0
}

#[inline]
pub(crate) fn obj_num(o: &Obj, sym: Sym) -> f64 {
    o.vars
        .get_sym(sym)
        .and_then(Value::as_num)
        .filter(|v| v.is_finite())
        .map_or(0.0, f64::from)
}

#[inline]
fn arg_finite_f64(a: &[Value], i: usize) -> Option<f64> {
    a.get(i)
        .and_then(Value::as_num)
        .filter(|v| v.is_finite())
        .map(f64::from)
}

#[inline]
pub(crate) fn boxes_overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

/// Shrink an AABB inward by half a tile `(tw/2, th/2)` clamped to its center,
/// converting a visual/bounds AABB into the tile-center-equivalent core box so
/// touching 1x1 tiles measure `tw` pixels apart while oversized bodies expand
/// their core continuously past 1x1.
#[inline]
pub(crate) fn shrunk_core_aabb(aabb: [f64; 4], tw: f64, th: f64) -> [f64; 4] {
    let cx = (aabb[0] + aabb[2]) * 0.5;
    let cy = (aabb[1] + aabb[3]) * 0.5;
    let ehw = ((aabb[2] - aabb[0]) * 0.5 - tw * 0.5).max(0.0);
    let ehh = ((aabb[3] - aabb[1]) * 0.5 - th * 0.5).max(0.0);
    [cx - ehw, cy - ehh, cx + ehw, cy + ehh]
}

/// Chebyshev (L-infinity) edge-to-edge gap between two axis-aligned boxes (`0.0` when overlapping).
#[inline]
pub(crate) fn aabb_cheb_dist(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dx = if b[0] > a[2] {
        b[0] - a[2]
    } else if a[0] > b[2] {
        a[0] - b[2]
    } else {
        0.0
    };
    let dy = if b[1] > a[3] {
        b[1] - a[3]
    } else if a[1] > b[3] {
        a[1] - b[3]
    } else {
        0.0
    };
    dx.max(dy)
}

#[inline]
fn transform_aabb(base: [f64; 2], local: [f64; 4], m: Mat, max_half: f64) -> [f64; 4] {
    let [base_x, base_y] = base;
    let [lx1, ly1, lx2, ly2] = local;
    let (lx1, lx2) = if lx1 <= lx2 { (lx1, lx2) } else { (lx2, lx1) };
    let (ly1, ly2) = if ly1 <= ly2 { (ly1, ly2) } else { (ly2, ly1) };
    if !mat_is_non_identity(m) {
        return [base_x + lx1, base_y + ly1, base_x + lx2, base_y + ly2];
    }
    let a = f64::from(m[0]);
    let b = f64::from(m[1]);
    let c = f64::from(m[2]);
    let d = f64::from(m[3]);
    let e = f64::from(m[4]);
    let f = f64::from(m[5]);
    let lcx = (lx1 + lx2) * 0.5;
    let lcy = (ly1 + ly2) * 0.5;
    let lhw = (lx2 - lx1) * 0.5;
    let lhh = (ly2 - ly1) * 0.5;
    let tcx = base_x + a * lcx + b * lcy + c;
    let tcy = base_y + d * lcx + e * lcy + f;
    let max_h = max_half.max(1.0);
    let thw = (a.abs() * lhw + b.abs() * lhh).clamp(1.0, max_h);
    let thh = (d.abs() * lhw + e.abs() * lhh).clamp(1.0, max_h);
    [tcx - thw, tcy - thh, tcx + thw, tcy + thh]
}

const DIR_NORTH: i32 = 1;
const DIR_SOUTH: i32 = 2;
const DIR_EAST: i32 = 4;
const DIR_WEST: i32 = 8;

#[inline]
fn aabb_nearest_face_normal(x0: f64, y0: f64, xmin: f64, ymin: f64, xmax: f64, ymax: f64) -> (f64, f64) {
    let d_left = (x0 - xmin).abs();
    let d_right = (xmax - x0).abs();
    let d_bot = (y0 - ymin).abs();
    let d_top = (ymax - y0).abs();
    if d_left <= d_right && d_left <= d_bot && d_left <= d_top {
        (-1.0, 0.0)
    } else if d_right <= d_bot && d_right <= d_top {
        (1.0, 0.0)
    } else if d_bot <= d_top {
        (0.0, -1.0)
    } else {
        (0.0, 1.0)
    }
}

#[inline]
fn aabb_nearest_unmasked_face_normal(
    x0: f64,
    y0: f64,
    xmin: f64,
    ymin: f64,
    xmax: f64,
    ymax: f64,
    ghost_mask: i32,
) -> (f64, f64) {
    let candidates = [
        ((x0 - xmin).abs(), -1.0, 0.0, DIR_WEST),
        ((xmax - x0).abs(), 1.0, 0.0, DIR_EAST),
        ((y0 - ymin).abs(), 0.0, -1.0, DIR_SOUTH),
        ((ymax - y0).abs(), 0.0, 1.0, DIR_NORTH),
    ];
    let mut best: Option<(f64, f64, f64)> = None;
    for (dist, nx, ny, bit) in candidates {
        if (ghost_mask & bit) != 0 {
            continue;
        }
        if best.is_none_or(|(bd, _, _)| dist < bd) {
            best = Some((dist, nx, ny));
        }
    }
    if let Some((_, nx, ny)) = best {
        (nx, ny)
    } else {
        aabb_nearest_face_normal(x0, y0, xmin, ymin, xmax, ymax)
    }
}

/// Exact Liang-Barsky 2D segment-vs-AABB intersection for `t in [0, 1]`.
/// Returns `Some((t_enter, t_exit, nx, ny))` with outward AABB face normal `(±1, 0)` or `(0, ±1)`.
fn ray_aabb_hit_with_normal(seg: [f64; 4], aabb: [f64; 4]) -> Option<(f64, f64, f64, f64)> {
    let [x0, y0, x1, y1] = seg;
    let [ax1, ay1, ax2, ay2] = aabb;
    let (xmin, xmax) = if ax1 <= ax2 { (ax1, ax2) } else { (ax2, ax1) };
    let (ymin, ymax) = if ay1 <= ay2 { (ay1, ay2) } else { (ay2, ay1) };
    let dx = x1 - x0;
    let dy = y1 - y0;
    if dx.abs() < 1e-12 && dy.abs() < 1e-12 {
        if x0 >= xmin && x0 <= xmax && y0 >= ymin && y0 <= ymax {
            let (nx, ny) = aabb_nearest_face_normal(x0, y0, xmin, ymin, xmax, ymax);
            return Some((0.0, 0.0, nx, ny));
        }
        return None;
    }

    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;
    let mut hit_nx = 0.0_f64;
    let mut hit_ny = 0.0_f64;
    let mut hit_face = false;

    if dx.abs() < 1e-12 {
        if x0 < xmin || x0 > xmax {
            return None;
        }
    } else {
        let inv_dx = 1.0 / dx;
        let (tx1, tx2, nx_enter) = if dx > 0.0 {
            ((xmin - x0) * inv_dx, (xmax - x0) * inv_dx, -1.0)
        } else {
            ((xmax - x0) * inv_dx, (xmin - x0) * inv_dx, 1.0)
        };
        if tx1 > t_min {
            t_min = tx1;
            hit_nx = nx_enter;
            hit_ny = 0.0;
            hit_face = true;
        }
        if tx2 < t_max {
            t_max = tx2;
        }
        if t_min > t_max {
            return None;
        }
    }

    if dy.abs() < 1e-12 {
        if y0 < ymin || y0 > ymax {
            return None;
        }
    } else {
        let inv_dy = 1.0 / dy;
        let (ty1, ty2, ny_enter) = if dy > 0.0 {
            ((ymin - y0) * inv_dy, (ymax - y0) * inv_dy, -1.0)
        } else {
            ((ymax - y0) * inv_dy, (ymin - y0) * inv_dy, 1.0)
        };
        if ty1 > t_min {
            t_min = ty1;
            hit_nx = 0.0;
            hit_ny = ny_enter;
            hit_face = true;
        }
        if ty2 < t_max {
            t_max = ty2;
        }
        if t_min > t_max {
            return None;
        }
    }

    if !hit_face {
        // Segment starts on or strictly inside the AABB: return the outward normal of
        // the nearest face to `(x0, y0)` so rays originating inside thin directional
        // border slabs pointing away never get a fake opposing normal.
        let (nx, ny) = aabb_nearest_face_normal(x0, y0, xmin, ymin, xmax, ymax);
        hit_nx = nx;
        hit_ny = ny;
    }

    Some((t_min, t_max, hit_nx, hit_ny))
}

/// Exact analytical swept circle `(cx, cy) -> (cx + dx, cy + dy)` of `radius > 0`
/// against AABB `[x1, y1, x2, y2]` with optional BYOND cardinal `ghost_mask`.
/// Returns `Some([toi, nx, ny, hit_kind])` where `hit_kind` is `0.0` (face),
/// `1.0` (corner), or `2.0` (initial overlap).
fn sweep_circle_aabb(
    cx: f64,
    cy: f64,
    dx: f64,
    dy: f64,
    radius: f64,
    aabb: [f64; 4],
    ghost_mask: i32,
) -> Option<[f64; 4]> {
    if radius <= 0.0 {
        return None;
    }
    let [ax1, ay1, ax2, ay2] = aabb;
    let (xmin, xmax) = if ax1 <= ax2 { (ax1, ax2) } else { (ax2, ax1) };
    let (ymin, ymax) = if ay1 <= ay2 { (ay1, ay2) } else { (ay2, ay1) };

    let qx = cx.clamp(xmin, xmax);
    let qy = cy.clamp(ymin, ymax);
    let ox = cx - qx;
    let oy = cy - qy;
    let dist_sq = ox * ox + oy * oy;
    let r_sq = radius * radius;
    let eps_sq = (r_sq * 1e-6).min(1e-6);

    // 1. Initial overlap check (`dist_sq < r^2 - 1e-6`).
    if dist_sq < r_sq - eps_sq {
        let (nx, ny) = if dist_sq > 1e-12 {
            let inv_d = 1.0 / dist_sq.sqrt();
            let mut nx = ox * inv_d;
            let mut ny = oy * inv_d;
            if ghost_mask != 0 {
                if ox < 0.0 && (ghost_mask & DIR_WEST) != 0 {
                    nx = 0.0;
                } else if ox > 0.0 && (ghost_mask & DIR_EAST) != 0 {
                    nx = 0.0;
                }
                if oy < 0.0 && (ghost_mask & DIR_SOUTH) != 0 {
                    ny = 0.0;
                } else if oy > 0.0 && (ghost_mask & DIR_NORTH) != 0 {
                    ny = 0.0;
                }
                let nlen = nx.hypot(ny);
                if nlen <= 1e-6 {
                    return None;
                }
                nx /= nlen;
                ny /= nlen;
            }
            (nx, ny)
        } else {
            aabb_nearest_unmasked_face_normal(cx, cy, xmin, ymin, xmax, ymax, ghost_mask)
        };
        if dx * nx + dy * ny > 1e-6 {
            return None;
        }
        return Some([0.0, nx, ny, 2.0]);
    }

    let a = dx * dx + dy * dy;
    if a < 1e-24 {
        return None;
    }

    let mut best: Option<[f64; 4]> = None;
    let mut consider_face = |t: f64, nx: f64, ny: f64| {
        if best.is_none_or(|prev| t < prev[0]) {
            best = Some([t, nx, ny, 0.0]);
        }
    };

    // 2. Check the 4 outer face slabs (skipping faces masked by `ghost_mask`).
    // West face: x = xmin - radius, normal (-1, 0), requires vel · (-1, 0) = -dx < -1e-9 => dx > 1e-9.
    if (ghost_mask & DIR_WEST) == 0 && dx > 1e-9 {
        let plane = xmin - radius;
        if cx <= plane {
            let t = (plane - cx) / dx;
            if t <= 1.0 {
                let hy = cy + dy * t;
                if hy >= ymin && hy <= ymax {
                    consider_face(t.max(0.0), -1.0, 0.0);
                }
            }
        } else if (cx - plane) <= 1e-5 && cy >= ymin && cy <= ymax {
            consider_face(0.0, -1.0, 0.0);
        }
    }
    // East face: x = xmax + radius, normal (1, 0), requires dx < -1e-9.
    if (ghost_mask & DIR_EAST) == 0 && dx < -1e-9 {
        let plane = xmax + radius;
        if cx >= plane {
            let t = (plane - cx) / dx;
            if t <= 1.0 {
                let hy = cy + dy * t;
                if hy >= ymin && hy <= ymax {
                    consider_face(t.max(0.0), 1.0, 0.0);
                }
            }
        } else if (plane - cx) <= 1e-5 && cy >= ymin && cy <= ymax {
            consider_face(0.0, 1.0, 0.0);
        }
    }
    // South face: y = ymin - radius, normal (0, -1), requires dy > 1e-9.
    if (ghost_mask & DIR_SOUTH) == 0 && dy > 1e-9 {
        let plane = ymin - radius;
        if cy <= plane {
            let t = (plane - cy) / dy;
            if t <= 1.0 {
                let hx = cx + dx * t;
                if hx >= xmin && hx <= xmax {
                    consider_face(t.max(0.0), 0.0, -1.0);
                }
            }
        } else if (cy - plane) <= 1e-5 && cx >= xmin && cx <= xmax {
            consider_face(0.0, 0.0, -1.0);
        }
    }
    // North face: y = ymax + radius, normal (0, 1), requires dy < -1e-9.
    if (ghost_mask & DIR_NORTH) == 0 && dy < -1e-9 {
        let plane = ymax + radius;
        if cy >= plane {
            let t = (plane - cy) / dy;
            if t <= 1.0 {
                let hx = cx + dx * t;
                if hx >= xmin && hx <= xmax {
                    consider_face(t.max(0.0), 0.0, 1.0);
                }
            }
        } else if (plane - cy) <= 1e-5 && cx >= xmin && cx <= xmax {
            consider_face(0.0, 0.0, 1.0);
        }
    }

    // 3. Check the 4 corner circles of radius `radius` in their outer Voronoi quadrants.
    let corners = [
        (xmin, ymax, -1.0, 1.0, DIR_WEST, DIR_NORTH), // NW
        (xmax, ymax, 1.0, 1.0, DIR_EAST, DIR_NORTH),  // NE
        (xmin, ymin, -1.0, -1.0, DIR_WEST, DIR_SOUTH), // SW
        (xmax, ymin, 1.0, -1.0, DIR_EAST, DIR_SOUTH), // SE
    ];
    for (kx, ky, h_nx, v_ny, h_bit, v_bit) in corners {
        let h_ghost = (ghost_mask & h_bit) != 0;
        let v_ghost = (ghost_mask & v_bit) != 0;
        if h_ghost && v_ghost {
            continue;
        }
        let rx = cx - kx;
        let ry = cy - ky;
        let half_b = rx * dx + ry * dy;
        if half_b >= 0.0 {
            continue;
        }
        let c = rx * rx + ry * ry - r_sq;
        let t = if c <= 0.0 {
            if c < -eps_sq - 1e-9 {
                continue;
            }
            0.0
        } else {
            let disc = half_b * half_b - a * c;
            if disc < 0.0 {
                continue;
            }
            let t_hit = (-half_b - disc.sqrt()) / a;
            if t_hit > 1.0 {
                continue;
            }
            t_hit.max(0.0)
        };
        let hx = rx + dx * t;
        let hy = ry + dy * t;
        let hlen = hx.hypot(hy);
        if hlen <= 1e-12 {
            continue;
        }
        let rnx = hx / hlen;
        let rny = hy / hlen;
        // Restrict to this corner's outer Voronoi quadrant on the Minkowski boundary.
        if rnx * h_nx < -1e-9 || rny * v_ny < -1e-9 {
            continue;
        }
        let (nx, ny) = if h_ghost {
            (0.0, v_ny)
        } else if v_ghost {
            (h_nx, 0.0)
        } else {
            (rnx, rny)
        };
        if dx * nx + dy * ny >= -1e-9 {
            continue;
        }
        let better = match best {
            None => true,
            Some(prev) => {
                if prev[3] == 0.0 {
                    t < prev[0] - 1e-12
                } else {
                    t < prev[0]
                }
            }
        };
        if better {
            best = Some([t, nx, ny, 1.0]);
        }
    }

    best
}

/// Exact analytical swept circle `(cx, cy, r1)` moving by `(dx, dy)` against
/// static circle `(ox, oy, r2)`. Returns `Some([toi, nx, ny, hit_kind])` where
/// `hit_kind` is `1.0` (moving hit) or `2.0` (initial overlap).
#[allow(clippy::too_many_arguments)]
fn sweep_circle_circle(
    cx: f64,
    cy: f64,
    dx: f64,
    dy: f64,
    r1: f64,
    ox: f64,
    oy: f64,
    r2: f64,
) -> Option<[f64; 4]> {
    if r1 < 0.0 || r2 < 0.0 {
        return None;
    }
    let r_sum = r1 + r2;
    if r_sum <= 0.0 {
        return None;
    }
    let rx = cx - ox;
    let ry = cy - oy;
    let dist_sq = rx * rx + ry * ry;
    let r_sq = r_sum * r_sum;
    let eps_sq = (r_sq * 1e-6).min(1e-6);

    if dist_sq < r_sq - eps_sq {
        let (nx, ny) = if dist_sq > 1e-12 {
            let inv_d = 1.0 / dist_sq.sqrt();
            (rx * inv_d, ry * inv_d)
        } else {
            let vlen = dx.hypot(dy);
            if vlen > 1e-12 {
                (dx / vlen, dy / vlen)
            } else {
                (1.0, 0.0)
            }
        };
        if dx * nx + dy * ny > 1e-6 {
            return None;
        }
        return Some([0.0, nx, ny, 2.0]);
    }

    let a = dx * dx + dy * dy;
    if a < 1e-24 {
        return None;
    }
    let half_b = rx * dx + ry * dy;
    if half_b >= 0.0 {
        return None;
    }
    let c = dist_sq - r_sq;
    let t = if c <= 0.0 {
        0.0
    } else {
        let disc = half_b * half_b - a * c;
        if disc < 0.0 {
            return None;
        }
        let t_hit = (-half_b - disc.sqrt()) / a;
        if t_hit > 1.0 {
            return None;
        }
        t_hit.max(0.0)
    };
    let hx = rx + dx * t;
    let hy = ry + dy * t;
    let hlen = hx.hypot(hy);
    if hlen <= 1e-12 {
        return None;
    }
    let nx = hx / hlen;
    let ny = hy / hlen;
    if dx * nx + dy * ny >= -1e-9 {
        return None;
    }
    Some([t, nx, ny, 1.0])
}

#[inline]
fn mask_rect_any_set(mask: &AlphaMask, x_lo: i32, y_lo: i32, x_hi: i32, y_hi: i32) -> bool {
    let w = mask.w as usize;
    let x_lo_0 = (x_lo - 1) as usize;
    let x_hi_0 = (x_hi - 1) as usize;
    for py in y_lo..=y_hi {
        let row_base = (py as usize - 1) * w;
        let start_bit = row_base + x_lo_0;
        let end_bit = row_base + x_hi_0;
        let w0 = start_bit >> 6;
        let w1 = end_bit >> 6;
        let lo_mask = !0u64 << (start_bit & 63);
        let hi_mask = !0u64 >> (63 - (end_bit & 63));
        if w0 == w1 {
            if (mask.bits[w0] & lo_mask & hi_mask) != 0 {
                return true;
            }
        } else {
            if (mask.bits[w0] & lo_mask) != 0 {
                return true;
            }
            for &word in &mask.bits[(w0 + 1)..w1] {
                if word != 0 {
                    return true;
                }
            }
            if (mask.bits[w1] & hi_mask) != 0 {
                return true;
            }
        }
    }
    false
}

#[inline]
fn cell_hits(mask: &AlphaMask, bbox: [u16; 4], ix: i32, iy: i32, rad_x: i32, rad_y: i32) -> bool {
    if rad_x == 0 && rad_y == 0 {
        return u16::try_from(ix)
            .ok()
            .zip(u16::try_from(iy).ok())
            .is_some_and(|(bx, by)| mask.get(bx, by));
    }
    let [bx1, by1, bx2, by2] = bbox;
    let x_lo = (ix - rad_x).max(i32::from(bx1));
    let x_hi = (ix + rad_x).min(i32::from(bx2));
    let y_lo = (iy - rad_y).max(i32::from(by1));
    let y_hi = (iy + rad_y).min(i32::from(by2));
    if x_lo > x_hi || y_lo > y_hi {
        return false;
    }
    mask_rect_any_set(mask, x_lo, y_lo, x_hi, y_hi)
}

#[inline]
fn forward_normal(lnx: f64, lny: f64, a: f64, b: f64, d: f64, e: f64, det: f64) -> (f64, f64) {
    // Inverse-transpose of linear part L = [[a, b], [d, e]] is (1/det) * [[e, -d], [-b, a]].
    // Preserving sign(det) keeps outward normals opposing incoming rays under negative-scale flips.
    let sign = if det < 0.0 { -1.0 } else { 1.0 };
    let wnx = (e * lnx - d * lny) * sign;
    let wny = (-b * lnx + a * lny) * sign;
    let len = wnx.hypot(wny);
    if len > 1e-9 {
        (wnx / len, wny / len)
    } else {
        (0.0, 1.0)
    }
}

fn sprite_box_overlap_mask(
    mask: &AlphaMask,
    bbox: [u16; 4],
    pivot_x: f64,
    pivot_y: f64,
    mat: Mat,
    query: [f64; 4],
) -> bool {
    let w = f64::from(mask.w);
    let h = f64::from(mask.h);
    let hw = w * 0.5;
    let hh = h * 0.5;
    let [bx1, by1, bx2, by2] = bbox;

    let lx1 = f64::from(bx1 - 1) - hw;
    let ly1 = f64::from(by1 - 1) - hh;
    let lx2 = f64::from(bx2) - hw;
    let ly2 = f64::from(by2) - hh;

    let broad = transform_aabb([pivot_x, pivot_y], [lx1, ly1, lx2, ly2], mat, 2048.0);
    if !boxes_overlap(query, broad) {
        return false;
    }

    let ox1 = query[0].max(broad[0]);
    let oy1 = query[1].max(broad[1]);
    let ox2 = query[2].min(broad[2]);
    let oy2 = query[3].min(broad[3]);
    if ox1 >= ox2 || oy1 >= oy2 {
        return false;
    }

    let a = f64::from(mat[0]);
    let b = f64::from(mat[1]);
    let c = f64::from(mat[2]);
    let d = f64::from(mat[3]);
    let e = f64::from(mat[4]);
    let f = f64::from(mat[5]);
    let det = a * e - b * d;
    if det.abs() < 1e-4 {
        return false;
    }
    let inv_det = 1.0 / det;

    let ux1 = ox1 - pivot_x - c;
    let uy1 = oy1 - pivot_y - f;
    let ux2 = ox2 - pivot_x - c;
    let uy2 = oy2 - pivot_y - f;

    let c1x = (e * ux1 - b * uy1) * inv_det + hw;
    let c1y = (a * uy1 - d * ux1) * inv_det + hh;
    let c2x = (e * ux2 - b * uy1) * inv_det + hw;
    let c2y = (a * uy1 - d * ux2) * inv_det + hh;
    let c3x = (e * ux1 - b * uy2) * inv_det + hw;
    let c3y = (a * uy2 - d * ux1) * inv_det + hh;
    let c4x = (e * ux2 - b * uy2) * inv_det + hw;
    let c4y = (a * uy2 - d * ux2) * inv_det + hh;

    let min_sx = c1x.min(c2x).min(c3x).min(c4x);
    let max_sx = c1x.max(c2x).max(c3x).max(c4x);
    let min_sy = c1y.min(c2y).min(c3y).min(c4y);
    let max_sy = c1y.max(c2y).max(c3y).max(c4y);
    if max_sx <= 0.0 || min_sx >= w || max_sy <= 0.0 || min_sy >= h {
        return false;
    }

    let ix_min = ((min_sx + 1e-5).floor() as i32 + 1).max(i32::from(bx1));
    let ix_max = ((max_sx - 1e-5).floor() as i32 + 1).min(i32::from(bx2));
    let iy_min = ((min_sy + 1e-5).floor() as i32 + 1).max(i32::from(by1));
    let iy_max = ((max_sy - 1e-5).floor() as i32 + 1).min(i32::from(by2));
    if ix_min > ix_max || iy_min > iy_max {
        return false;
    }

    let is_rotated = b != 0.0 || d != 0.0;
    if !is_rotated {
        return mask_rect_any_set(mask, ix_min, iy_min, ix_max, iy_max);
    }
    let cell_hx = (a.abs() + b.abs()) * 0.5;
    let cell_hy = (d.abs() + e.abs()) * 0.5;
    let mask_w = mask.w as usize;
    let x_lo_0 = (ix_min - 1) as usize;
    let x_hi_0 = (ix_max - 1) as usize;

    for iy in iy_min..=iy_max {
        let ly = f64::from(iy) - 0.5 - hh;
        let b_ly = b * ly;
        let e_ly = e * ly;
        let row_base = (iy as usize - 1) * mask_w;
        let start_bit = row_base + x_lo_0;
        let end_bit = row_base + x_hi_0;
        let w0 = start_bit >> 6;
        let w1 = end_bit >> 6;
        let lo_mask = !0u64 << (start_bit & 63);
        let hi_mask = !0u64 >> (63 - (end_bit & 63));
        for wi in w0..=w1 {
            let mut word = mask.bits[wi];
            if wi == w0 {
                word &= lo_mask;
            }
            if wi == w1 {
                word &= hi_mask;
            }
            while word != 0 {
                let bit = word.trailing_zeros() as usize;
                word &= word - 1;
                let ix = ((wi << 6) + bit) - row_base + 1;
                let lx = (ix as f64) - 0.5 - hw;
                let wx = pivot_x + a * lx + b_ly + c;
                let wy = pivot_y + d * lx + e_ly + f;
                if wx + cell_hx > ox1 && wx - cell_hx < ox2 && wy + cell_hy > oy1 && wy - cell_hy < oy2 {
                    return true;
                }
            }
        }
    }
    false
}

fn sprite_ray_hit_mask(
    mask: &AlphaMask,
    bbox: [u16; 4],
    pivot: [f64; 2],
    mat: Mat,
    seg: [f64; 4],
    pad: f64,
) -> Option<[f64; 5]> {
    let [pivot_x, pivot_y] = pivot;
    let [x0, y0, x1, y1] = seg;
    let w = f64::from(mask.w);
    let h = f64::from(mask.h);
    let hw = w * 0.5;
    let hh = h * 0.5;
    let [bx1, by1, bx2, by2] = bbox;

    let a = f64::from(mat[0]);
    let b = f64::from(mat[1]);
    let c = f64::from(mat[2]);
    let d = f64::from(mat[3]);
    let e = f64::from(mat[4]);
    let f = f64::from(mat[5]);
    let det = a * e - b * d;
    if det.abs() < 1e-4 {
        return None;
    }
    let inv_det = 1.0 / det;

    let inv_pt = |wx: f64, wy: f64| -> (f64, f64) {
        let ux = wx - pivot_x - c;
        let uy = wy - pivot_y - f;
        ((e * ux - b * uy) * inv_det + hw, (a * uy - d * ux) * inv_det + hh)
    };
    let (sx0, sy0) = inv_pt(x0, y0);
    let (sx1, sy1) = inv_pt(x1, y1);
    let sdx = sx1 - sx0;
    let sdy = sy1 - sy0;

    let scale_x = a.hypot(d).max(1e-4);
    let scale_y = b.hypot(e).max(1e-4);
    let lpad_x = if pad > 0.0 { pad / scale_x } else { 0.0 };
    let lpad_y = if pad > 0.0 { pad / scale_y } else { 0.0 };
    let rad_x = if pad > 0.0 && lpad_x >= 0.5 {
        (lpad_x.min(64.0).round() as i32).clamp(1, 64)
    } else {
        0
    };
    let rad_y = if pad > 0.0 && lpad_y >= 0.5 {
        (lpad_y.min(64.0).round() as i32).clamp(1, 64)
    } else {
        0
    };

    let clip_gx_min = i32::from(bx1) - 1 - rad_x;
    let clip_gx_max = i32::from(bx2) - 1 + rad_x;
    let clip_gy_min = i32::from(by1) - 1 - rad_y;
    let clip_gy_max = i32::from(by2) - 1 + rad_y;
    let clip_xmin = f64::from(clip_gx_min);
    let clip_ymin = f64::from(clip_gy_min);
    let clip_xmax = f64::from(clip_gx_max + 1);
    let clip_ymax = f64::from(clip_gy_max + 1);

    let (t_enter, t_exit, enter_lnx, enter_lny) =
        ray_aabb_hit_with_normal([sx0, sy0, sx1, sy1], [clip_xmin, clip_ymin, clip_xmax, clip_ymax])?;

    if sdx.abs() < 1e-12 && sdy.abs() < 1e-12 {
        let gx = (sx0.floor() as i32).clamp(clip_gx_min, clip_gx_max);
        let gy = (sy0.floor() as i32).clamp(clip_gy_min, clip_gy_max);
        if cell_hits(mask, bbox, gx + 1, gy + 1, rad_x, rad_y) {
            let (nx, ny) = forward_normal(enter_lnx, enter_lny, a, b, d, e, det);
            return Some([0.0, x0, y0, nx, ny]);
        }
        return None;
    }

    let px_start = (sx0 + sdx * t_enter).clamp(clip_xmin, clip_xmax);
    let py_start = (sy0 + sdy * t_enter).clamp(clip_ymin, clip_ymax);

    let (mut gx, step_x, t_delta_x, mut t_next_x) = if sdx > 1e-12 {
        let g = (px_start.floor() as i32).clamp(clip_gx_min, clip_gx_max);
        (g, 1i32, 1.0 / sdx, ((f64::from(g + 1) - sx0) / sdx).max(t_enter))
    } else if sdx < -1e-12 {
        let g = ((px_start.ceil() as i32) - 1).clamp(clip_gx_min, clip_gx_max);
        (g, -1i32, -1.0 / sdx, ((f64::from(g) - sx0) / sdx).max(t_enter))
    } else {
        let g = (px_start.floor() as i32).clamp(clip_gx_min, clip_gx_max);
        (g, 0i32, f64::INFINITY, f64::INFINITY)
    };

    let (mut gy, step_y, t_delta_y, mut t_next_y) = if sdy > 1e-12 {
        let g = (py_start.floor() as i32).clamp(clip_gy_min, clip_gy_max);
        (g, 1i32, 1.0 / sdy, ((f64::from(g + 1) - sy0) / sdy).max(t_enter))
    } else if sdy < -1e-12 {
        let g = ((py_start.ceil() as i32) - 1).clamp(clip_gy_min, clip_gy_max);
        (g, -1i32, -1.0 / sdy, ((f64::from(g) - sy0) / sdy).max(t_enter))
    } else {
        let g = (py_start.floor() as i32).clamp(clip_gy_min, clip_gy_max);
        (g, 0i32, f64::INFINITY, f64::INFINITY)
    };

    let mut t = t_enter;
    let mut lnx = enter_lnx;
    let mut lny = enter_lny;
    let max_steps = ((clip_gx_max - clip_gx_min + 2).max(0) as usize)
        .saturating_add((clip_gy_max - clip_gy_min + 2).max(0) as usize)
        .saturating_add(4);

    for _ in 0..max_steps {
        if t > t_exit + 1e-9
            || gx < clip_gx_min
            || gx > clip_gx_max
            || gy < clip_gy_min
            || gy > clip_gy_max
        {
            break;
        }
        if cell_hits(mask, bbox, gx + 1, gy + 1, rad_x, rad_y) {
            let t_hit = t.clamp(0.0, 1.0);
            let hx = x0 + (x1 - x0) * t_hit;
            let hy = y0 + (y1 - y0) * t_hit;
            let (nx, ny) = forward_normal(lnx, lny, a, b, d, e, det);
            return Some([t_hit, hx, hy, nx, ny]);
        }
        if t_next_x < t_next_y {
            t = t_next_x;
            t_next_x += t_delta_x;
            gx += step_x;
            lnx = -f64::from(step_x);
            lny = 0.0;
        } else if t_next_y < t_next_x {
            t = t_next_y;
            t_next_y += t_delta_y;
            gy += step_y;
            lnx = 0.0;
            lny = -f64::from(step_y);
        } else {
            if !t_next_x.is_finite() {
                break;
            }
            t = t_next_x;
            t_next_x += t_delta_x;
            t_next_y += t_delta_y;
            gx += step_x;
            gy += step_y;
            lnx = -f64::from(step_x);
            lny = -f64::from(step_y);
        }
    }
    None
}

thread_local! {
    static OVERSIZED_QUERY_SEEN: std::cell::RefCell<crate::fast::HashSet<ObjId>> =
        std::cell::RefCell::new(crate::fast::HashSet::default());
}

#[inline]
fn with_oversized_seen<R>(f: impl FnOnce(&mut crate::fast::HashSet<ObjId>) -> R) -> R {
    struct Guard<'a>(&'a mut crate::fast::HashSet<ObjId>);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if self.0.capacity() > 4096 {
                *self.0 = crate::fast::HashSet::default();
            } else {
                self.0.clear();
            }
        }
    }
    OVERSIZED_QUERY_SEEN.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let scoped = Guard(&mut guard);
            f(scoped.0)
        } else {
            let mut local = crate::fast::HashSet::default();
            f(&mut local)
        }
    })
}

impl Vm {
    #[inline]
    fn obj_transform_mat(&self, o: &Obj) -> Mat {
        match o.vars.get_sym(sym::TRANSFORM) {
            Some(v) if self.is_matrix(v) => self.mat_of(v.as_ref().unwrap()),
            _ => MAT_IDENTITY,
        }
    }

    #[inline]
    fn obj_pixel_offset(o: &Obj) -> (f64, f64) {
        (
            obj_num(o, sym::PIXEL_X) + obj_num(o, sym::PIXEL_W),
            obj_num(o, sym::PIXEL_Y) + obj_num(o, sym::PIXEL_Z),
        )
    }

    /// Compute the conservative tile reach (`1..=16`) for a live movable atom if its
    /// transform, bounds, or multi-tile icon (`w > 32 || h >= 64`) extends beyond a
    /// single 32×32 tile, or `None` if it is single-tile (including 32×48 2.5D props).
    pub(crate) fn oversized_reach_tiles(&self, id: ObjId) -> Option<i32> {
        let o = self.obj(id)?;
        if !o.kind.is_movable() {
            return None;
        }
        let m = match o.vars.get_sym(sym::TRANSFORM) {
            Some(v) if self.is_matrix(v) => self.mat_of(v.as_ref().unwrap()),
            _ => MAT_IDENTITY,
        };
        let mat_over = mat_is_oversized(m);

        let bw = o
            .vars
            .get_sym(sym::BOUND_WIDTH)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(32.0, f64::from);
        let bh = o
            .vars
            .get_sym(sym::BOUND_HEIGHT)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(32.0, f64::from);
        let bounds_over = bw > 32.0 || bh > 32.0;

        let icon_size = o
            .vars
            .get_sym(sym::ICON)
            .and_then(|icon_val| self.icon_val_size_fast(icon_val));
        let icon_over = icon_size.is_some_and(|(w, h)| w > 32 || h >= 64);

        if !mat_over && !bounds_over && !icon_over {
            return None;
        }

        let (iw, ih) = match icon_size {
            Some((w, h)) => (f64::from(w.max(32)), f64::from(h.max(32))),
            None => (32.0, 32.0),
        };
        let half_w = iw * 0.5;
        let half_h = ih * 0.5;
        let pivot_dx = (iw - 32.0) * 0.5;
        let pivot_dy = (ih - 32.0) * 0.5;

        let a = if m[0].is_finite() { f64::from(m[0]).abs() } else { 1.0 };
        let b = if m[1].is_finite() { f64::from(m[1]).abs() } else { 0.0 };
        let c = if m[2].is_finite() { f64::from(m[2]) } else { 0.0 };
        let d = if m[3].is_finite() { f64::from(m[3]).abs() } else { 0.0 };
        let e = if m[4].is_finite() { f64::from(m[4]).abs() } else { 1.0 };
        let f = if m[5].is_finite() { f64::from(m[5]) } else { 0.0 };

        let px = obj_num(o, sym::PIXEL_X) + obj_num(o, sym::PIXEL_W);
        let py = obj_num(o, sym::PIXEL_Y) + obj_num(o, sym::PIXEL_Z);

        let sprite_dx = (pivot_dx + px + c).abs() + (a * half_w + b * half_h);
        let sprite_dy = (pivot_dy + py + f).abs() + (d * half_w + e * half_h);

        let bx = obj_num(o, sym::BOUND_X);
        let by = obj_num(o, sym::BOUND_Y);
        let bound_dx = (bx - 16.0).abs().max((bx + bw - 16.0).abs());
        let bound_dy = (by - 16.0).abs().max((by + bh - 16.0).abs());

        let max_px = sprite_dx.max(sprite_dy).max(bound_dx).max(bound_dy).min(512.0);
        Some(((max_px / 32.0).ceil() as i32).clamp(1, 16))
    }

    pub(crate) fn clear_oversized_entries(&mut self) {
        self.ext.oversized_entries.clear();
        self.ext.oversized_by_z.clear();
        self.ext.oversized_chunks.clear();
    }

    pub(crate) fn remove_oversized_entry(&mut self, id: ObjId) {
        let Some(old) = self.ext.oversized_entries.remove(&id) else {
            return;
        };
        if let Some(z_set) = self.ext.oversized_by_z.get_mut(&old.z) {
            z_set.remove(&id);
            if z_set.is_empty() {
                self.ext.oversized_by_z.remove(&old.z);
            }
        }
        if let Some(z_chunks) = self.ext.oversized_chunks.get_mut(&old.z) {
            for cy in old.min_cy..=old.max_cy {
                for cx in old.min_cx..=old.max_cx {
                    if let Some(bucket) = z_chunks.get_mut(&(cx, cy)) {
                        if let Some(pos) = bucket.iter().position(|&v| v == id) {
                            bucket.swap_remove(pos);
                        }
                        if bucket.is_empty() {
                            z_chunks.remove(&(cx, cy));
                        }
                    }
                }
            }
            if z_chunks.is_empty() {
                self.ext.oversized_chunks.remove(&old.z);
            }
        }
    }

    pub(crate) fn upsert_oversized_entry(
        &mut self,
        id: ObjId,
        z: i32,
        x: i32,
        y: i32,
        reach_tiles: i32,
    ) {
        let next = crate::natives::state::OversizedEntry::new(z, x, y, reach_tiles);
        if let Some(cur) = self.ext.oversized_entries.get_mut(&id) {
            if *cur == next {
                return;
            }
            if cur.z == next.z
                && cur.min_cx == next.min_cx
                && cur.max_cx == next.max_cx
                && cur.min_cy == next.min_cy
                && cur.max_cy == next.max_cy
            {
                *cur = next;
                return;
            }
            let old = *cur;
            *cur = next;
            if old.z != next.z {
                if let Some(z_set) = self.ext.oversized_by_z.get_mut(&old.z) {
                    z_set.remove(&id);
                    if z_set.is_empty() {
                        self.ext.oversized_by_z.remove(&old.z);
                    }
                }
                self.ext.oversized_by_z.entry(next.z).or_default().insert(id);
            }
            if let Some(z_chunks) = self.ext.oversized_chunks.get_mut(&old.z) {
                for cy in old.min_cy..=old.max_cy {
                    for cx in old.min_cx..=old.max_cx {
                        if let Some(bucket) = z_chunks.get_mut(&(cx, cy)) {
                            if let Some(pos) = bucket.iter().position(|&v| v == id) {
                                bucket.swap_remove(pos);
                            }
                            if bucket.is_empty() {
                                z_chunks.remove(&(cx, cy));
                            }
                        }
                    }
                }
                if z_chunks.is_empty() {
                    self.ext.oversized_chunks.remove(&old.z);
                }
            }
            let z_chunks = self.ext.oversized_chunks.entry(next.z).or_default();
            for cy in next.min_cy..=next.max_cy {
                for cx in next.min_cx..=next.max_cx {
                    z_chunks.entry((cx, cy)).or_default().push(id);
                }
            }
            return;
        }
        self.ext.oversized_entries.insert(id, next);
        self.ext.oversized_by_z.entry(next.z).or_default().insert(id);
        let z_chunks = self.ext.oversized_chunks.entry(next.z).or_default();
        for cy in next.min_cy..=next.max_cy {
            for cx in next.min_cx..=next.max_cx {
                z_chunks.entry((cx, cy)).or_default().push(id);
            }
        }
    }

    /// Fast-path coordinate/chunk update when an already-indexed oversized movable moves
    /// onto another turf without modifying its transform, icon, or bounds.
    #[inline]
    pub(crate) fn move_oversized_entry(&mut self, id: ObjId, x: i32, y: i32, z: i32) {
        if let Some(&cur) = self.ext.oversized_entries.get(&id) {
            if cur.z == z && cur.x == x && cur.y == y {
                return;
            }
            self.upsert_oversized_entry(id, z, x, y, cur.reach_tiles);
        }
    }

    /// Update the oversized-atom registry whenever a movable's `transform`, `icon`, bounds, or placement changes.
    #[inline]
    pub(crate) fn sync_oversized_transform(&mut self, id: ObjId) {
        let turf_xyz = self
            .obj(id)
            .filter(|o| o.kind.is_movable())
            .and_then(|o| o.loc)
            .and_then(|loc_id| self.obj(loc_id))
            .filter(|loc| loc.kind == Kind::Turf)
            .map(|loc| loc.xyz);
        if let Some((x, y, z)) = turf_xyz {
            if let Some(reach_tiles) = self.oversized_reach_tiles(id) {
                self.upsert_oversized_entry(id, z, x, y, reach_tiles);
                return;
            }
        }
        if !self.ext.oversized_entries.is_empty() {
            self.remove_oversized_entry(id);
        }
    }

    /// Walk up an atom's containment chain (up to 8 hops, matching `dmrun_pixel_carrier`)
    /// to find `(carrier_id, turf_xyz)`.
    pub(crate) fn atom_carrier_and_turf(&self, id: ObjId) -> Option<(ObjId, (i32, i32, i32))> {
        let o = self.obj(id)?;
        if !o.kind.is_atom() || o.kind == Kind::Area {
            return None;
        }
        if o.kind == Kind::Turf {
            return Some((id, o.xyz));
        }
        let mut carrier = id;
        for _ in 0..8 {
            let cur = self.obj(carrier)?;
            let loc_id = cur.loc?;
            let loc = self.obj(loc_id)?;
            if loc.kind == Kind::Turf {
                return Some((carrier, loc.xyz));
            }
            if !loc.kind.is_atom() || loc.kind == Kind::Area {
                return None;
            }
            carrier = loc_id;
        }
        let cur = self.obj(carrier)?;
        let loc_id = cur.loc?;
        let loc = self.obj(loc_id)?;
        if loc.kind == Kind::Turf {
            return Some((carrier, loc.xyz));
        }
        let xyz = self.coords(carrier)?;
        Some((carrier, xyz))
    }

    fn atom_world_center(&self, id: ObjId) -> Option<(f64, f64)> {
        let (carrier_id, (tx, ty, _)) = self.atom_carrier_and_turf(id)?;
        let carrier = self.obj(carrier_id)?;
        let (sx, sy) = if carrier.kind.is_movable() {
            (obj_num(carrier, sym::STEP_X), obj_num(carrier, sym::STEP_Y))
        } else {
            (0.0, 0.0)
        };
        Some((f64::from(tx - 1) * 32.0 + sx, f64::from(ty - 1) * 32.0 + sy))
    }

    /// Fast world-pixel AABB `[x1, y1, x2, y2]` for hot spatial queries (`get_dist`, `range`/`view`)
    /// using cached icon dimensions, `bound_width/height`, `pixel_x/y`, and `transform` with zero
    /// DMI alpha-mask lookups or allocations.
    pub(crate) fn atom_fast_bounds_aabb(&self, id: ObjId, cx: f64, cy: f64, tw: f64, th: f64) -> [f64; 4] {
        let half_tw = tw * 0.5;
        let half_th = th * 0.5;
        let Some(obj) = self.obj(id) else {
            return [cx - half_tw, cy - half_th, cx + half_tw, cy + half_th];
        };
        if obj.kind == Kind::Turf {
            return [cx - half_tw, cy - half_th, cx + half_tw, cy + half_th];
        }
        let mat = self.obj_transform_mat(obj);
        let bw = obj
            .vars
            .get_sym(sym::BOUND_WIDTH)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(tw, f64::from);
        let bh = obj
            .vars
            .get_sym(sym::BOUND_HEIGHT)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(th, f64::from);
        if bw > tw || bh > th {
            let bx = obj_num(obj, sym::BOUND_X);
            let by = obj_num(obj, sym::BOUND_Y);
            let lx1 = -half_tw + bx;
            let ly1 = -half_th + by;
            return transform_aabb([cx, cy], [lx1, ly1, lx1 + bw, ly1 + bh], mat, 512.0);
        }
        let (px, py) = Self::obj_pixel_offset(obj);
        let (iw, ih) = obj
            .vars
            .get_sym(sym::ICON)
            .and_then(|v| self.icon_val_size_fast(v))
            .map_or((tw, th), |(w, h)| (f64::from(w).max(tw), f64::from(h).max(th)));
        let hw = iw * 0.5;
        let hh = ih * 0.5;
        let pivot_x = cx - half_tw + hw + px;
        let pivot_y = cy - half_th + hh + py;
        transform_aabb([pivot_x, pivot_y], [-hw, -hh, hw, hh], mat, 512.0)
    }

    fn obj_alpha_mask(&self, id: ObjId, o: &Obj) -> Option<std::rc::Rc<AlphaMask>> {
        let icon_val = o.vars.get_sym(sym::ICON)?;
        if matches!(icon_val, Value::Null) {
            return None;
        }
        let state = match o.vars.get_sym(sym::ICON_STATE) {
            Some(Value::Text(t)) => t.as_str(),
            _ => "",
        };
        if state.is_empty() && self.is_subtype_path(id, "/mob/living/carbon/human") {
            return None;
        }
        let dir = o
            .vars
            .get_sym(sym::DIR)
            .and_then(Value::as_num)
            .map(|d| d as i32)
            .filter(|&d| d > 0)
            .unwrap_or(2);
        self.alpha_mask_for(icon_val, state, dir, 1)
    }

    /// `dmrun_native_icon_alpha_box(icon_val, state, dir = 2, frame = 1)`
    pub(crate) fn native_icon_alpha_box(&self, a: &[Value]) -> Value {
        let Some(icon_val) = a.first() else { return Value::Null };
        if matches!(icon_val, Value::Null) {
            return Value::Null;
        }
        let state = match a.get(1) {
            Some(Value::Text(t)) => t.as_str(),
            _ => "",
        };
        let dir = a
            .get(2)
            .and_then(Value::as_num)
            .map(|d| d as i32)
            .filter(|&d| d > 0)
            .unwrap_or(2);
        let frame = a
            .get(3)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map(|v| v.max(1.0) as usize)
            .unwrap_or(1);
        let Some(mask) = self.alpha_mask_for(icon_val, state, dir, frame) else {
            return Value::Null;
        };
        let Some([min_x, min_y, max_x, max_y]) = mask.bbox else {
            return Value::Null;
        };
        Value::list(vec![
            Value::Num(f32::from(min_x)),
            Value::Num(f32::from(min_y)),
            Value::Num(f32::from(max_x)),
            Value::Num(f32::from(max_y)),
            Value::Num(f32::from(mask.w)),
            Value::Num(f32::from(mask.h)),
        ])
    }

    /// `dmrun_native_atom_transform_box(atom, lx1, ly1, lx2, ly2, include_pixel_offset = 1, max_half = 512, cx_override = null, cy_override = null)`
    pub(crate) fn native_atom_transform_box(&self, a: &[Value]) -> Value {
        let Some(id) = a.first().and_then(Value::as_ref) else { return Value::Null };
        let Some(obj) = self.obj(id) else { return Value::Null };
        if !obj.kind.is_atom() {
            return Value::Null;
        }
        let (Some(lx1), Some(ly1), Some(lx2), Some(ly2)) = (
            arg_finite_f64(a, 1),
            arg_finite_f64(a, 2),
            arg_finite_f64(a, 3),
            arg_finite_f64(a, 4),
        ) else {
            return Value::Null;
        };
        let include_pixel_offset = a.get(5).is_none_or(Value::truthy);
        let max_half = arg_finite_f64(a, 6)
            .filter(|&v| v > 0.0)
            .unwrap_or(512.0);
        let cx_override = arg_finite_f64(a, 7);
        let cy_override = arg_finite_f64(a, 8);

        let (cx, cy) = match (cx_override, cy_override) {
            (Some(x), Some(y)) => (x, y),
            (ox, oy) => {
                let Some((wx, wy)) = self.atom_world_center(id) else { return Value::Null };
                (ox.unwrap_or(wx), oy.unwrap_or(wy))
            }
        };
        let (px, py) = if include_pixel_offset {
            Self::obj_pixel_offset(obj)
        } else {
            (0.0, 0.0)
        };
        let mat = self.obj_transform_mat(obj);
        let [rx1, ry1, rx2, ry2] = transform_aabb([cx + px, cy + py], [lx1, ly1, lx2, ly2], mat, max_half);
        Value::list(vec![
            Value::Num(rx1 as f32),
            Value::Num(ry1 as f32),
            Value::Num(rx2 as f32),
            Value::Num(ry2 as f32),
        ])
    }

    /// `dmrun_native_sprite_box_overlap(atom, x1, y1, x2, y2, radius_fallback = 10)`
    pub(crate) fn native_sprite_box_overlap(&self, a: &[Value]) -> Value {
        let Some(id) = a.first().and_then(Value::as_ref) else { return Value::bool(false) };
        let Some(obj) = self.obj(id) else { return Value::bool(false) };
        if !obj.kind.is_atom() {
            return Value::bool(false);
        }
        let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
            arg_finite_f64(a, 1),
            arg_finite_f64(a, 2),
            arg_finite_f64(a, 3),
            arg_finite_f64(a, 4),
        ) else {
            return Value::bool(false);
        };
        if x1 >= x2 || y1 >= y2 {
            return Value::bool(false);
        }
        let radius_fallback = arg_finite_f64(a, 5)
            .filter(|&v| v >= 0.0)
            .unwrap_or(10.0);
        let Some((cx, cy)) = self.atom_world_center(id) else {
            return Value::bool(false);
        };
        let query = [x1, y1, x2, y2];
        if obj.kind == Kind::Turf {
            return Value::bool(boxes_overlap(query, [cx - 16.0, cy - 16.0, cx + 16.0, cy + 16.0]));
        }

        let (px, py) = Self::obj_pixel_offset(obj);
        let mat = self.obj_transform_mat(obj);
        if let Some(mask) = self.obj_alpha_mask(id, obj) {
            if let Some(bbox) = mask.bbox {
                let pivot_x = cx - 16.0 + f64::from(mask.w) * 0.5 + px;
                let pivot_y = cy - 16.0 + f64::from(mask.h) * 0.5 + py;
                return Value::bool(sprite_box_overlap_mask(&mask, bbox, pivot_x, pivot_y, mat, query));
            }
        }
        let fallback_box = transform_aabb(
            [cx + px, cy + py],
            [-radius_fallback, -radius_fallback, radius_fallback, radius_fallback],
            mat,
            2048.0,
        );
        Value::bool(boxes_overlap(query, fallback_box))
    }

    /// `dmrun_native_sprite_ray_hit(atom, x0, y0, x1, y1, pad = 2, radius_fallback = 10)`
    pub(crate) fn native_sprite_ray_hit(&self, a: &[Value]) -> Value {
        let Some(id) = a.first().and_then(Value::as_ref) else { return Value::Null };
        let Some(obj) = self.obj(id) else { return Value::Null };
        if !obj.kind.is_atom() {
            return Value::Null;
        }
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
            arg_finite_f64(a, 1),
            arg_finite_f64(a, 2),
            arg_finite_f64(a, 3),
            arg_finite_f64(a, 4),
        ) else {
            return Value::Null;
        };
        let pad = arg_finite_f64(a, 5)
            .filter(|&v| v >= 0.0)
            .unwrap_or(2.0);
        let radius_fallback = arg_finite_f64(a, 6)
            .filter(|&v| v >= 0.0)
            .unwrap_or(10.0);
        let Some((cx, cy)) = self.atom_world_center(id) else {
            return Value::Null;
        };

        if obj.kind == Kind::Turf {
            let Some((t, _, nx, ny)) = ray_aabb_hit_with_normal(
                [x0, y0, x1, y1],
                [cx - 16.0 - pad, cy - 16.0 - pad, cx + 16.0 + pad, cy + 16.0 + pad],
            ) else {
                return Value::Null;
            };
            let hx = x0 + (x1 - x0) * t;
            let hy = y0 + (y1 - y0) * t;
            return Value::list(vec![
                Value::Num(t as f32),
                Value::Num(hx as f32),
                Value::Num(hy as f32),
                Value::Num(nx as f32),
                Value::Num(ny as f32),
            ]);
        }

        let (px, py) = Self::obj_pixel_offset(obj);
        let mat = self.obj_transform_mat(obj);
        if let Some(mask) = self.obj_alpha_mask(id, obj) {
            if let Some(bbox) = mask.bbox {
                let pivot = [cx - 16.0 + f64::from(mask.w) * 0.5 + px, cy - 16.0 + f64::from(mask.h) * 0.5 + py];
                let Some([t, hx, hy, nx, ny]) =
                    sprite_ray_hit_mask(&mask, bbox, pivot, mat, [x0, y0, x1, y1], pad)
                else {
                    return Value::Null;
                };
                return Value::list(vec![
                    Value::Num(t as f32),
                    Value::Num(hx as f32),
                    Value::Num(hy as f32),
                    Value::Num(nx as f32),
                    Value::Num(ny as f32),
                ]);
            }
        }

        let fb = transform_aabb(
            [cx + px, cy + py],
            [-radius_fallback, -radius_fallback, radius_fallback, radius_fallback],
            mat,
            2048.0,
        );
        let Some((t, _, nx, ny)) = ray_aabb_hit_with_normal(
            [x0, y0, x1, y1],
            [fb[0] - pad, fb[1] - pad, fb[2] + pad, fb[3] + pad],
        ) else {
            return Value::Null;
        };
        let hx = x0 + (x1 - x0) * t;
        let hy = y0 + (y1 - y0) * t;
        Value::list(vec![
            Value::Num(t as f32),
            Value::Num(hx as f32),
            Value::Num(hy as f32),
            Value::Num(nx as f32),
            Value::Num(ny as f32),
        ])
    }

    #[inline]
    fn is_live_turf_movable_on_z(&self, id: ObjId, z: i32) -> bool {
        self.obj(id).is_some_and(|o| {
            o.kind.is_movable()
                && o.loc.is_some_and(|loc_id| {
                    self.obj(loc_id).is_some_and(|l| l.kind == Kind::Turf && l.xyz.2 == z)
                })
        })
    }

    /// `dmrun_native_oversized_atoms(z)`
    /// `dmrun_native_oversized_atoms(z, min_tx, min_ty, max_tx, max_ty)`
    pub(crate) fn native_oversized_atoms(&mut self, a: &[Value]) -> Value {
        let Some(z) = a
            .first()
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map(|v| v as i32)
        else {
            return Value::list(Vec::new());
        };
        if self.ext.oversized_entries.is_empty() {
            return Value::list(Vec::new());
        }

        // 5-arg spatial AABB query: dmrun_native_oversized_atoms(z, min_tx, min_ty, max_tx, max_ty)
        if a.len() >= 5 {
            let (Some(min_x), Some(min_y), Some(max_x), Some(max_y)) = (
                arg_finite_f64(a, 1),
                arg_finite_f64(a, 2),
                arg_finite_f64(a, 3),
                arg_finite_f64(a, 4),
            ) else {
                return Value::list(Vec::new());
            };
            let min_tx = min_x.floor().clamp(-100_000_000.0, 100_000_000.0) as i32;
            let min_ty = min_y.floor().clamp(-100_000_000.0, 100_000_000.0) as i32;
            let max_tx = max_x.ceil().clamp(-100_000_000.0, 100_000_000.0) as i32;
            let max_ty = max_y.ceil().clamp(-100_000_000.0, 100_000_000.0) as i32;
            if min_tx > max_tx || min_ty > max_ty {
                return Value::list(Vec::new());
            }

            let Some(z_chunks) = self.ext.oversized_chunks.get(&z) else {
                return Value::list(Vec::new());
            };
            if z_chunks.is_empty() {
                return Value::list(Vec::new());
            }

            let q_min_cx = min_tx >> 4;
            let q_max_cx = max_tx >> 4;
            let q_min_cy = min_ty >> 4;
            let q_max_cy = max_ty >> 4;
            let span_cx = i64::from(q_max_cx) - i64::from(q_min_cx) + 1;
            let span_cy = i64::from(q_max_cy) - i64::from(q_min_cy) + 1;
            let query_chunk_count = span_cx.saturating_mul(span_cy);

            let mut out = Vec::new();
            let mut stale: smallvec::SmallVec<[ObjId; 4]> = smallvec::SmallVec::new();

            if query_chunk_count > (z_chunks.len() as i64).saturating_mul(2).max(16) {
                if let Some(z_set) = self.ext.oversized_by_z.get(&z) {
                    for &id in z_set {
                        let Some(&entry) = self.ext.oversized_entries.get(&id) else {
                            stale.push(id);
                            continue;
                        };
                        if !entry.overlaps_tile_aabb(min_tx, min_ty, max_tx, max_ty) {
                            continue;
                        }
                        if self.is_live_turf_movable_on_z(id, z) {
                            out.push(Value::Ref(id));
                        } else {
                            stale.push(id);
                        }
                    }
                }
            } else {
                let multi_chunk_query = q_min_cx != q_max_cx || q_min_cy != q_max_cy;
                with_oversized_seen(|seen_multi| {
                    seen_multi.clear();
                    for cy in q_min_cy..=q_max_cy {
                        for cx in q_min_cx..=q_max_cx {
                            let Some(bucket) = z_chunks.get(&(cx, cy)) else {
                                continue;
                            };
                            for &id in bucket {
                                let Some(&entry) = self.ext.oversized_entries.get(&id) else {
                                    stale.push(id);
                                    continue;
                                };
                                if !entry.overlaps_tile_aabb(min_tx, min_ty, max_tx, max_ty) {
                                    continue;
                                }
                                if multi_chunk_query
                                    && entry.spans_multiple_chunks()
                                    && !seen_multi.insert(id)
                                {
                                    continue;
                                }
                                if self.is_live_turf_movable_on_z(id, z) {
                                    out.push(Value::Ref(id));
                                } else {
                                    stale.push(id);
                                }
                            }
                        }
                    }
                });
            }

            for id in stale {
                self.remove_oversized_entry(id);
            }
            return Value::list(out);
        }

        // 1-arg whole-Z query: dmrun_native_oversized_atoms(z)
        let Some(z_set) = self.ext.oversized_by_z.get(&z) else {
            return Value::list(Vec::new());
        };
        let mut out = Vec::with_capacity(z_set.len());
        let mut stale: smallvec::SmallVec<[ObjId; 4]> = smallvec::SmallVec::new();
        for &id in z_set {
            if self.is_live_turf_movable_on_z(id, z) {
                out.push(Value::Ref(id));
            } else {
                stale.push(id);
            }
        }
        for id in stale {
            self.remove_oversized_entry(id);
        }
        Value::list(out)
    }

    /// `dmrun_native_sweep_circle_aabb(cx, cy, dx, dy, radius, x1, y1, x2, y2, ghost_mask = 0)`
    pub(crate) fn native_sweep_circle_aabb(&self, a: &[Value]) -> Value {
        let (
            Some(cx),
            Some(cy),
            Some(dx),
            Some(dy),
            Some(radius),
            Some(x1),
            Some(y1),
            Some(x2),
            Some(y2),
        ) = (
            arg_finite_f64(a, 0),
            arg_finite_f64(a, 1),
            arg_finite_f64(a, 2),
            arg_finite_f64(a, 3),
            arg_finite_f64(a, 4),
            arg_finite_f64(a, 5),
            arg_finite_f64(a, 6),
            arg_finite_f64(a, 7),
            arg_finite_f64(a, 8),
        )
        else {
            return Value::Null;
        };
        let ghost_mask = a
            .get(9)
            .and_then(Value::as_num)
            .filter(|v| v.is_finite())
            .map_or(0, |v| v as i32);
        let Some([toi, nx, ny, hit_kind]) =
            sweep_circle_aabb(cx, cy, dx, dy, radius, [x1, y1, x2, y2], ghost_mask)
        else {
            return Value::Null;
        };
        Value::list(vec![
            Value::Num(toi as f32),
            Value::Num(nx as f32),
            Value::Num(ny as f32),
            Value::Num(hit_kind as f32),
        ])
    }

    /// `dmrun_native_sweep_circle_circle(cx, cy, dx, dy, r1, ox, oy, r2)`
    pub(crate) fn native_sweep_circle_circle(&self, a: &[Value]) -> Value {
        let (Some(cx), Some(cy), Some(dx), Some(dy), Some(r1), Some(ox), Some(oy), Some(r2)) = (
            arg_finite_f64(a, 0),
            arg_finite_f64(a, 1),
            arg_finite_f64(a, 2),
            arg_finite_f64(a, 3),
            arg_finite_f64(a, 4),
            arg_finite_f64(a, 5),
            arg_finite_f64(a, 6),
            arg_finite_f64(a, 7),
        ) else {
            return Value::Null;
        };
        let Some([toi, nx, ny, hit_kind]) = sweep_circle_circle(cx, cy, dx, dy, r1, ox, oy, r2)
        else {
            return Value::Null;
        };
        Value::list(vec![
            Value::Num(toi as f32),
            Value::Num(nx as f32),
            Value::Num(ny as f32),
            Value::Num(hit_kind as f32),
        ])
    }

    /// `dmrun_native_ray_aabb(x0, y0, x1, y1, bx1, by1, bx2, by2)`
    pub(crate) fn native_ray_aabb(&self, a: &[Value]) -> Value {
        let (Some(x0), Some(y0), Some(x1), Some(y1), Some(bx1), Some(by1), Some(bx2), Some(by2)) = (
            arg_finite_f64(a, 0),
            arg_finite_f64(a, 1),
            arg_finite_f64(a, 2),
            arg_finite_f64(a, 3),
            arg_finite_f64(a, 4),
            arg_finite_f64(a, 5),
            arg_finite_f64(a, 6),
            arg_finite_f64(a, 7),
        ) else {
            return Value::Null;
        };
        let Some((t, _, nx, ny)) = ray_aabb_hit_with_normal([x0, y0, x1, y1], [bx1, by1, bx2, by2])
        else {
            return Value::Null;
        };
        let hx = x0 + (x1 - x0) * t;
        let hy = y0 + (y1 - y0) * t;
        Value::list(vec![
            Value::Num(t as f32),
            Value::Num(hx as f32),
            Value::Num(hy as f32),
            Value::Num(nx as f32),
            Value::Num(ny as f32),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::{Icon, Sprite, RGBA};
    use std::rc::Rc;

    const SOLID: RGBA = RGBA { r: 255, g: 220, b: 0, a: 255 };
    const CLEAR: RGBA = RGBA { r: 0, g: 0, b: 0, a: 0 };

    fn make_sprite(w: u32, h: u32, dirs: usize, frames: usize, fill: impl Fn(usize, usize, u32, u32) -> bool) -> Sprite {
        let mut images = Vec::with_capacity(dirs * frames);
        for f in 0..frames {
            for d in 0..dirs {
                let mut pixels = vec![CLEAR; (w * h) as usize];
                for by in 1..=h {
                    for bx in 1..=w {
                        if fill(d, f, bx, by) {
                            pixels[((h - by) * w + (bx - 1)) as usize] = SOLID;
                        }
                    }
                }
                images.push(Rc::new(pixels));
            }
        }
        Sprite {
            w,
            h,
            dirs,
            frames,
            delays: Vec::new(),
            movement: false,
            loop_count: 0,
            rewind: false,
            images,
        }
    }

    fn write_test_dmi(path: &std::path::Path, w: u32, h: u32, states: Vec<(&str, Sprite)>) {
        let icon = Icon {
            w,
            h,
            states: states.into_iter().map(|(n, s)| (n.to_owned(), s)).collect(),
        };
        crate::icons::write_dmi(path, &icon).unwrap();
    }

    fn setup_vm(root: &std::path::Path, code: &str) -> Vm {
        let dme = root.join("pixel_ops_test.dme");
        std::fs::write(&dme, code).unwrap();
        let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
        let mut vm = Vm::new(ctx, tree, root.to_path_buf(), Default::default());
        vm.boot(&[]).unwrap();
        vm
    }

    fn list_nums(v: &Value) -> Vec<f32> {
        let Value::List(l) = v else { panic!("expected list, got {v:?}") };
        l.borrow().items.iter().map(|x| x.as_num().expect("expected num")).collect()
    }

    fn list_refs(v: &Value) -> Vec<ObjId> {
        let Value::List(l) = v else { panic!("expected list, got {v:?}") };
        l.borrow().items.iter().map(|x| x.as_ref().expect("expected ref")).collect()
    }

    fn call_global(vm: &mut Vm, name: &str, args: &[Value]) -> Value {
        let mut f = Frame::new(Value::Null, Value::Null);
        vm.native_global_pos(&mut f, name, args).unwrap()
    }

    #[test]
    fn feature_probe_is_backwards_compatible() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/var/global/probe_zero
/var/global/probe_ver
/var/global/probe_other
/world/New()
    probe_zero = dmrun_pixel_movement_enabled()
    probe_ver = dmrun_pixel_movement_enabled("pixel_ops_version")
    probe_other = dmrun_pixel_movement_enabled("something_else")
"#,
        );
        let get = |vm: &mut Vm, name: &str| {
            let sym = vm.syms.get(name).unwrap();
            vm.get_global_sym(sym).unwrap().unwrap()
        };
        let expected_enabled = Value::bool(crate::world::player_pixel_movement_enabled());
        assert_eq!(get(&mut vm, "probe_zero").as_num(), expected_enabled.as_num());
        assert_eq!(get(&mut vm, "probe_ver").as_num(), Some(5.0));
        assert_eq!(get(&mut vm, "probe_other").as_num(), expected_enabled.as_num());
    }

    #[test]
    fn icon_alpha_box_supports_1dir_fallback_frames_empty_and_invalidation() {
        let root = tempfile::tempdir().unwrap();
        let dmi_path = root.path().join("sprites.dmi");
        // 32x32 icon with:
        // - "banana": 1-dir, opaque at x=10..=20, y=5..=12
        // - "empty": 1-dir, 100% transparent
        // - "fourdir": 4-dir, each dir has distinct pixel
        // - "anim": 1-dir, 2 frames
        let banana = make_sprite(32, 32, 1, 1, |_, _, bx, by| (10..=20).contains(&bx) && (5..=12).contains(&by));
        let empty = make_sprite(32, 32, 1, 1, |_, _, _, _| false);
        let fourdir = make_sprite(32, 32, 4, 1, |d, _, bx, by| match d {
            0 => bx == 2 && by == 3,   // SOUTH (dir=2)
            1 => bx == 30 && by == 31, // NORTH (dir=1)
            2 => bx == 25 && by == 16, // EAST  (dir=4)
            _ => bx == 4 && by == 16,  // WEST  (dir=8)
        });
        let anim = make_sprite(32, 32, 1, 2, |_, f, bx, by| {
            if f == 0 { bx == 5 && by == 5 } else { bx == 28 && by == 29 }
        });
        write_test_dmi(&dmi_path, 32, 32, vec![
            ("banana", banana),
            ("empty", empty),
            ("fourdir", fourdir),
            ("anim", anim),
        ]);

        let mut vm = setup_vm(root.path(), "/world\n    maxx = 5\n    maxy = 5\n    maxz = 1\n");
        let icon_val = Value::Resource(ResourceFile::Filesystem(dmi_path.to_string_lossy().into_owned().into()));

        // 1-dir sprite queried with dir = EAST (4) must automatically fall back to dir = 0 (SOUTH).
        let box_east = call_global(&mut vm, "dmrun_native_icon_alpha_box", &[
            icon_val.clone(),
            Value::str("banana"),
            Value::Num(4.0),
            Value::Num(1.0),
        ]);
        assert_eq!(list_nums(&box_east), vec![10.0, 5.0, 20.0, 12.0, 32.0, 32.0]);

        // Repeat call hits AlphaMask cache with zero syscalls and returns identical Rc<AlphaMask>.
        let m1 = vm.alpha_mask_for(&icon_val, "banana", 4, 1).unwrap();
        let m2 = vm.alpha_mask_for(&icon_val, "banana", 2, 1).unwrap();
        assert!(Rc::ptr_eq(&m1, &m2));

        // 4-dir sprite distinguishes SOUTH / NORTH / EAST / WEST.
        assert_eq!(
            list_nums(&call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val.clone(), Value::str("fourdir"), Value::Num(1.0)])),
            vec![30.0, 31.0, 30.0, 31.0, 32.0, 32.0]
        );
        assert_eq!(
            list_nums(&call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val.clone(), Value::str("fourdir"), Value::Num(4.0)])),
            vec![25.0, 16.0, 25.0, 16.0, 32.0, 32.0]
        );

        // Multi-frame selection (1-based) and out-of-range frame -> null.
        assert_eq!(
            list_nums(&call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val.clone(), Value::str("anim"), Value::Num(2.0), Value::Num(2.0)])),
            vec![28.0, 29.0, 28.0, 29.0, 32.0, 32.0]
        );
        assert!(matches!(
            call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val.clone(), Value::str("anim"), Value::Num(2.0), Value::Num(3.0)]),
            Value::Null
        ));

        // 100% transparent state and missing state both return null.
        assert!(matches!(
            call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val.clone(), Value::str("empty")]),
            Value::Null
        ));
        assert!(matches!(
            call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val.clone(), Value::str("missing")]),
            Value::Null
        ));

        // Rewriting DMI via write_dmi (which calls icons::invalidate) cleanly invalidates cache.
        let updated = make_sprite(32, 32, 1, 1, |_, _, bx, by| bx == 1 && by == 32);
        write_test_dmi(&dmi_path, 32, 32, vec![("banana", updated)]);
        let after = call_global(&mut vm, "dmrun_native_icon_alpha_box", &[icon_val, Value::str("banana"), Value::Num(4.0)]);
        assert_eq!(list_nums(&after), vec![1.0, 32.0, 1.0, 32.0, 32.0, 32.0]);
    }

    #[test]
    fn atom_transform_box_identity_scale_rotation_offsets_carrier_and_overrides() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 10
    maxy = 10
    maxz = 1
/obj/carrier
/obj/item
"#,
        );
        let turf = *vm.grid.get(&(3, 4, 1)).unwrap(); // cx = 2*32 = 64, cy = 3*32 = 96
        let carrier_ty = vm.find_type("/obj/carrier").unwrap();
        let item_ty = vm.find_type("/obj/item").unwrap();
        let carrier = vm.instantiate(carrier_ty).unwrap();
        let item = vm.instantiate(item_ty).unwrap();
        vm.relocate(carrier, Some(turf));
        vm.relocate(item, Some(carrier));
        vm.set_var(&Value::Ref(carrier), "step_x", Value::Num(5.0)).unwrap();
        vm.set_var(&Value::Ref(carrier), "step_y", Value::Num(-3.0)).unwrap();
        vm.set_var(&Value::Ref(item), "pixel_x", Value::Num(4.0)).unwrap();
        vm.set_var(&Value::Ref(item), "pixel_w", Value::Num(2.0)).unwrap();
        vm.set_var(&Value::Ref(item), "pixel_y", Value::Num(-1.0)).unwrap();
        vm.set_var(&Value::Ref(item), "pixel_z", Value::Num(-4.0)).unwrap();

        // Identity transform, include_pixel_offset = 1 (default):
        // cx = 64 + 5 = 69, px = 6 => base_x = 75
        // cy = 96 - 3 = 93, py = -5 => base_y = 88
        let b1 = call_global(&mut vm, "dmrun_native_atom_transform_box", &[
            Value::Ref(item), Value::Num(-7.0), Value::Num(-14.0), Value::Num(7.0), Value::Num(8.0),
        ]);
        assert_eq!(list_nums(&b1), vec![68.0, 74.0, 82.0, 96.0]);

        // include_pixel_offset = 0 excludes pixel_x/w/y/z.
        let b2 = call_global(&mut vm, "dmrun_native_atom_transform_box", &[
            Value::Ref(item), Value::Num(-7.0), Value::Num(-14.0), Value::Num(7.0), Value::Num(8.0), Value::Num(0.0),
        ]);
        assert_eq!(list_nums(&b2), vec![62.0, 79.0, 76.0, 101.0]);

        // 10x scale + translation [10, 0, 20, 0, 10, -10] with cx_override=100, cy_override=200, include_pixel_offset=0:
        // local [-10, -5, 10, 5] -> lcx=0, lcy=0, lhw=10, lhh=5
        // tcx = 100 + 20 = 120, tcy = 200 - 10 = 190, thw = 100, thh = 50
        let big = vm.new_matrix([10.0, 0.0, 20.0, 0.0, 10.0, -10.0]).unwrap();
        vm.set_var(&Value::Ref(item), "transform", big).unwrap();
        let b3 = call_global(&mut vm, "dmrun_native_atom_transform_box", &[
            Value::Ref(item),
            Value::Num(-10.0), Value::Num(-5.0), Value::Num(10.0), Value::Num(5.0),
            Value::Num(0.0),
            Value::Num(512.0),
            Value::Num(100.0),
            Value::Num(200.0),
        ]);
        assert_eq!(list_nums(&b3), vec![20.0, 140.0, 220.0, 240.0]);

        // max_half clamps huge transforms.
        let b4 = call_global(&mut vm, "dmrun_native_atom_transform_box", &[
            Value::Ref(item),
            Value::Num(-10.0), Value::Num(-5.0), Value::Num(10.0), Value::Num(5.0),
            Value::Num(0.0),
            Value::Num(40.0),
            Value::Num(100.0),
            Value::Num(200.0),
        ]);
        assert_eq!(list_nums(&b4), vec![80.0, 150.0, 160.0, 230.0]);

        // 45-degree rotation of [-10..10] x [-10..10] gives half-extent 10*sqrt(2) ~= 14.1421.
        let rot = vm.new_matrix(crate::natives::matrix::mat_turn(45.0)).unwrap();
        vm.set_var(&Value::Ref(item), "transform", rot).unwrap();
        let b5 = list_nums(&call_global(&mut vm, "dmrun_native_atom_transform_box", &[
            Value::Ref(item),
            Value::Num(-10.0), Value::Num(-10.0), Value::Num(10.0), Value::Num(10.0),
            Value::Num(0.0),
            Value::Num(512.0),
            Value::Num(0.0),
            Value::Num(0.0),
        ]));
        let expected_h = 10.0 * std::f32::consts::SQRT_2;
        assert!((b5[0] + expected_h).abs() < 1e-3);
        assert!((b5[1] + expected_h).abs() < 1e-3);
        assert!((b5[2] - expected_h).abs() < 1e-3);
        assert!((b5[3] - expected_h).abs() < 1e-3);
    }

    #[test]
    fn sprite_box_overlap_covers_curved_pixels_10x_scale_45deg_flip_64px_1dir_and_fallback() {
        let root = tempfile::tempdir().unwrap();
        let dmi32 = root.path().join("curve32.dmi");
        let dmi64 = root.path().join("big64.dmi");

        // Curved banana-like arc in 32x32: 1-dir sprite, opaque in a quarter-ring around (16.5, 16.5),
        // specifically opaque only in the upper-right arc (bx >= 18 && by >= 18 && r in [7..12]),
        // leaving the upper-right corner (29..32, 29..32) and lower-left quadrant transparent!
        let curve = make_sprite(32, 32, 1, 1, |_, _, bx, by| {
            let dx = bx as f64 - 16.5;
            let dy = by as f64 - 16.5;
            let r = dx.hypot(dy);
            dx > 0.0 && dy > 0.0 && (7.0..=11.0).contains(&r)
        });
        // Vertical bar on the LEFT side (bx = 4..=6, by = 10..=22) for flip and rotation checks.
        let left_bar = make_sprite(32, 32, 1, 1, |_, _, bx, by| (4..=6).contains(&bx) && (10..=22).contains(&by));
        let empty = make_sprite(32, 32, 1, 1, |_, _, _, _| false);
        write_test_dmi(&dmi32, 32, 32, vec![("curve", curve), ("bar", left_bar), ("empty", empty)]);

        // 64x64 sprite with a single 4x4 opaque square at top-right (bx=61..=64, by=61..=64).
        let big64 = make_sprite(64, 64, 1, 1, |_, _, bx, by| bx >= 61 && by >= 61);
        write_test_dmi(&dmi64, 64, 64, vec![("corner", big64)]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 10
    maxy = 10
    maxz = 1
/obj/hazard
/mob/living/carbon/human
"#,
        );
        let turf = *vm.grid.get(&(1, 1, 1)).unwrap(); // cx = 0, cy = 0
        let haz_ty = vm.find_type("/obj/hazard").unwrap();
        let haz = vm.instantiate(haz_ty).unwrap();
        vm.relocate(haz, Some(turf));

        let rsc32 = Value::Resource(ResourceFile::Filesystem(dmi32.to_string_lossy().into_owned().into()));
        let rsc64 = Value::Resource(ResourceFile::Filesystem(dmi64.to_string_lossy().into_owned().into()));
        vm.set_var(&Value::Ref(haz), "icon", rsc32.clone()).unwrap();
        vm.set_var(&Value::Ref(haz), "icon_state", Value::str("curve")).unwrap();
        // Set dir = EAST (4) on this 1-dir sprite to verify automatic dir=0 fallback!
        vm.set_var(&Value::Ref(haz), "dir", Value::Num(4.0)).unwrap();

        let overlaps = |vm: &mut Vm, atom: ObjId, x1: f32, y1: f32, x2: f32, y2: f32, fb: f32| -> bool {
            call_global(vm, "dmrun_native_sprite_box_overlap", &[
                Value::Ref(atom), Value::Num(x1), Value::Num(y1), Value::Num(x2), Value::Num(y2), Value::Num(fb),
            ]).truthy()
        };

        // Transparent corner inside bbox (world [12..15] x [12..15] -> px 29..31, 29..31) must MISS,
        // while opaque curved pixel (world [6..8] x [6..8] -> px 23..24, 23..24, r ~= 9.2) must HIT!
        assert!(!overlaps(&mut vm, haz, 12.0, 12.0, 15.0, 15.0, 10.0), "transparent corner must miss");
        assert!(overlaps(&mut vm, haz, 6.0, 6.0, 8.0, 8.0, 10.0), "opaque curved pixel must hit");

        // 10x scale on curved sprite: opaque arc at local [6..8]x[6..8] maps to world [60..80]x[60..80],
        // transparent corner [12..15]x[12..15] maps to [120..150]x[120..150].
        let scale10 = vm.new_matrix([10.0, 0.0, 0.0, 0.0, 10.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(haz), "transform", scale10).unwrap();
        assert!(!overlaps(&mut vm, haz, 120.0, 120.0, 150.0, 150.0, 10.0), "10x transparent corner must miss");
        assert!(overlaps(&mut vm, haz, 60.0, 60.0, 80.0, 80.0, 10.0), "10x opaque arc must hit");

        // Negative scale horizontal flip on "bar" (local x in [-13..-10], y in [-7..6]):
        // flipped to world x in [+10..+13], y in [-7..6]!
        vm.set_var(&Value::Ref(haz), "icon_state", Value::str("bar")).unwrap();
        let flip_x = vm.new_matrix([-1.0, 0.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(haz), "transform", flip_x).unwrap();
        assert!(!overlaps(&mut vm, haz, -13.0, -2.0, -10.0, 2.0, 10.0), "original left side must miss after X flip");
        assert!(overlaps(&mut vm, haz, 10.5, -2.0, 12.5, 2.0, 10.0), "flipped right side must hit after X flip");

        // 45-degree clockwise rotation of "bar" (local center at (-11.5, 0)):
        // Under mat_turn(45): wx = c*(-11.5) + s*0 = -8.13, wy = -s*(-11.5) + c*0 = +8.13!
        let rot45 = vm.new_matrix(crate::natives::matrix::mat_turn(45.0)).unwrap();
        vm.set_var(&Value::Ref(haz), "transform", rot45).unwrap();
        assert!(overlaps(&mut vm, haz, -9.0, 7.0, -7.0, 9.0, 10.0), "45-deg rotated bar must hit rotated pos");
        // Lower-left (-8.13, -8.13) is inside the rotated broadphase AABB but empty in rotated sprite!
        assert!(!overlaps(&mut vm, haz, -9.0, -9.0, -7.0, -7.0, 10.0), "45-deg rotated empty corner must miss");

        // 64x64 icon pivot: turf (1,1) -> cx=0, cy=0 -> pivot = (16, 16).
        // Opaque pixels 61..=64 span [44..48] x [44..48] at identity,
        // and under 2x scale around pivot (16, 16) span [16 + 2*28 .. 16 + 2*32] = [72..80] x [72..80]!
        vm.set_var(&Value::Ref(haz), "icon", rsc64).unwrap();
        vm.set_var(&Value::Ref(haz), "icon_state", Value::str("corner")).unwrap();
        vm.set_var(&Value::Ref(haz), "transform", Value::Null).unwrap();
        assert!(overlaps(&mut vm, haz, 45.0, 45.0, 47.0, 47.0, 10.0), "64x64 corner at identity");
        assert!(!overlaps(&mut vm, haz, 0.0, 0.0, 10.0, 10.0, 10.0), "64x64 transparent center");
        let scale2 = vm.new_matrix([2.0, 0.0, 0.0, 0.0, 2.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(haz), "transform", scale2).unwrap();
        assert!(overlaps(&mut vm, haz, 73.0, 73.0, 79.0, 79.0, 10.0), "64x64 2x around pivot (16,16)");
        assert!(!overlaps(&mut vm, haz, 45.0, 45.0, 47.0, 47.0, 10.0), "64x64 old pos empty after 2x scale");

        // Turf overlap uses [-16..+16] around turf center (0, 0).
        assert!(overlaps(&mut vm, turf, 15.0, 15.0, 17.0, 17.0, 10.0));
        assert!(!overlaps(&mut vm, turf, 16.0, 0.0, 20.0, 5.0, 10.0), "flush edge does not overlap");

        // Blank icon_state human falls back to [-radius_fallback..+radius_fallback].
        let hum_ty = vm.find_type("/mob/living/carbon/human").unwrap();
        let hum = vm.instantiate(hum_ty).unwrap();
        vm.relocate(hum, Some(turf));
        vm.set_var(&Value::Ref(hum), "icon", rsc32.clone()).unwrap();
        vm.set_var(&Value::Ref(hum), "icon_state", Value::str("")).unwrap();
        assert!(overlaps(&mut vm, hum, 8.0, 8.0, 12.0, 12.0, 10.0));
        assert!(!overlaps(&mut vm, hum, 11.0, 11.0, 15.0, 15.0, 10.0));

        // 100% transparent icon state also falls back to [-radius_fallback..+radius_fallback].
        vm.set_var(&Value::Ref(haz), "icon", rsc32).unwrap();
        vm.set_var(&Value::Ref(haz), "icon_state", Value::str("empty")).unwrap();
        vm.set_var(&Value::Ref(haz), "transform", Value::Null).unwrap();
        assert!(overlaps(&mut vm, haz, 5.0, 5.0, 8.0, 8.0, 10.0));
        assert!(!overlaps(&mut vm, haz, 11.0, 11.0, 14.0, 14.0, 10.0));
    }

    #[test]
    fn sprite_ray_hit_normals_gaps_rotations_flips_and_fallbacks() {
        let root = tempfile::tempdir().unwrap();
        let dmi_path = root.path().join("ray.dmi");
        // Two solid pillars separated by a transparent gap:
        // Left pillar: bx in 6..=10, by in 6..=26
        // Right pillar: bx in 22..=26, by in 6..=26
        // Gap between them: bx in 11..=21 (11px wide!)
        let pillars = make_sprite(32, 32, 1, 1, |_, _, bx, by| {
            (6..=26).contains(&by) && ((6..=10).contains(&bx) || (22..=26).contains(&bx))
        });
        // Solid square in center: bx in 11..=22, by in 11..=22 (local [-6..+6] x [-6..+6])
        let square = make_sprite(32, 32, 1, 1, |_, _, bx, by| {
            (11..=22).contains(&bx) && (11..=22).contains(&by)
        });
        // Also an unnamed "" state that is solid everywhere, to prove /mob/living/carbon/human
        // with blank icon_state STILL uses fallback rather than base "" pixels!
        let full_unnamed = make_sprite(32, 32, 1, 1, |_, _, _, _| true);
        write_test_dmi(&dmi_path, 32, 32, vec![
            ("pillars", pillars),
            ("square", square),
            ("", full_unnamed),
        ]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/target
/mob/living/carbon/human
"#,
        );
        let turf = *vm.grid.get(&(1, 1, 1)).unwrap(); // cx = 0, cy = 0
        let obj_ty = vm.find_type("/obj/target").unwrap();
        let target = vm.instantiate(obj_ty).unwrap();
        vm.relocate(target, Some(turf));
        let rsc = Value::Resource(ResourceFile::Filesystem(dmi_path.to_string_lossy().into_owned().into()));
        vm.set_var(&Value::Ref(target), "icon", rsc.clone()).unwrap();
        vm.set_var(&Value::Ref(target), "icon_state", Value::str("pillars")).unwrap();

        let ray = |vm: &mut Vm, atom: ObjId, x0: f32, y0: f32, x1: f32, y1: f32, pad: f32, fb: f32| -> Option<Vec<f32>> {
            let v = call_global(vm, "dmrun_native_sprite_ray_hit", &[
                Value::Ref(atom), Value::Num(x0), Value::Num(y0), Value::Num(x1), Value::Num(y1), Value::Num(pad), Value::Num(fb),
            ]);
            if matches!(v, Value::Null) { None } else { Some(list_nums(&v)) }
        };

        // 1. Vertical ray straight through the transparent gap (x = 0, y = -20 -> +20) must MISS!
        assert!(ray(&mut vm, target, 0.0, -20.0, 0.0, 20.0, 0.0, 10.0).is_none(), "ray through transparent gap must miss (pad=0)");
        assert!(ray(&mut vm, target, 0.0, -20.0, 0.0, 20.0, 2.0, 10.0).is_none(), "ray through wide transparent gap must miss (pad=2)");

        // 2. Horizontal ray from left (-20, 0) -> (+20, 0) with pad=0 hits left pillar at x = -11 (bx=6 -> sx=5 -> wx=-11) with normal (-1, 0)!
        let hit = ray(&mut vm, target, -20.0, 0.0, 20.0, 0.0, 0.0, 10.0).expect("must hit left pillar");
        assert!((hit[0] - 0.225).abs() < 1e-3, "t={}", hit[0]);
        assert!((hit[1] - (-11.0)).abs() < 1e-3, "hx={}", hit[1]);
        assert!((hit[2] - 0.0).abs() < 1e-3, "hy={}", hit[2]);
        assert!((hit[3] - (-1.0)).abs() < 1e-3, "nx={}", hit[3]);
        assert!((hit[4] - 0.0).abs() < 1e-3, "ny={}", hit[4]);

        // 3. 45-degree rotated square: ray from NW (-20, +20) -> (0, 0) hits flat rotated face with normal (-sqrt(2)/2, +sqrt(2)/2)!
        vm.set_var(&Value::Ref(target), "icon_state", Value::str("square")).unwrap();
        let rot45 = vm.new_matrix(crate::natives::matrix::mat_turn(45.0)).unwrap();
        vm.set_var(&Value::Ref(target), "transform", rot45).unwrap();
        let rhit = ray(&mut vm, target, -20.0, 20.0, 0.0, 0.0, 0.0, 10.0).expect("must hit 45-deg rotated square");
        let s2 = std::f32::consts::FRAC_1_SQRT_2;
        assert!((rhit[3] - (-s2)).abs() < 1e-3, "rotated nx={}", rhit[3]);
        assert!((rhit[4] - s2).abs() < 1e-3, "rotated ny={}", rhit[4]);
        assert!((rhit[3].hypot(rhit[4]) - 1.0).abs() < 1e-3, "normal must be unit length");

        // 4. Negative-scale X flip: ray from left (-20, 0) -> (+20, 0) must still produce outward normal (-1, 0)!
        let flip_x = vm.new_matrix([-1.0, 0.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(target), "transform", flip_x).unwrap();
        let fhit = ray(&mut vm, target, -20.0, 0.0, 20.0, 0.0, 0.0, 10.0).expect("must hit flipped square");
        assert!((fhit[3] - (-1.0)).abs() < 1e-3, "flipped nx must oppose ray: {}", fhit[3]);
        assert!((fhit[4] - 0.0).abs() < 1e-3, "flipped ny={}", fhit[4]);

        // 5. /mob/living/carbon/human with blank icon_state falls back to [-radius_fallback..+radius_fallback] expanded by pad
        //    (even though state "" exists and fills the full 32x32!).
        let hum_ty = vm.find_type("/mob/living/carbon/human").unwrap();
        let hum = vm.instantiate(hum_ty).unwrap();
        vm.relocate(hum, Some(turf));
        vm.set_var(&Value::Ref(hum), "icon", rsc).unwrap();
        vm.set_var(&Value::Ref(hum), "icon_state", Value::str("")).unwrap();
        // radius_fallback = 8, pad = 2 -> fallback box [-10..+10] x [-10..+10].
        // Ray at y = 13 misses [-10..+10] (whereas 32x32 "" state would hit at [-16..+16]!).
        assert!(ray(&mut vm, hum, -20.0, 13.0, 20.0, 13.0, 2.0, 8.0).is_none());
        // Ray at y = 0 hits x = -10 with normal (-1, 0).
        let hhit = ray(&mut vm, hum, -20.0, 0.0, 20.0, 0.0, 2.0, 8.0).expect("human fallback hit");
        assert!((hhit[1] - (-10.0)).abs() < 1e-3, "hx={}", hhit[1]);
        assert!((hhit[3] - (-1.0)).abs() < 1e-3, "nx={}", hhit[3]);
        assert!((hhit[4] - 0.0).abs() < 1e-3, "ny={}", hhit[4]);

        // 6. Turf ray hit uses [-16 - pad .. +16 + pad] with exact AABB face normal (0, -1) from bottom.
        let thit = ray(&mut vm, turf, 0.0, -30.0, 0.0, 30.0, 2.0, 10.0).expect("turf hit");
        assert!((thit[2] - (-18.0)).abs() < 1e-3, "turf hy={}", thit[2]);
        assert!((thit[3] - 0.0).abs() < 1e-3);
        assert!((thit[4] - (-1.0)).abs() < 1e-3);
    }

    #[test]
    fn oversized_atoms_registry_tracks_direct_writes_animate_updates_removal_and_gc_prune() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 2
/obj/prop
/obj/container
"#,
        );
        let z1_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
        let z2_turf = *vm.grid.get(&(2, 2, 2)).unwrap();
        let prop_ty = vm.find_type("/obj/prop").unwrap();
        let cont_ty = vm.find_type("/obj/container").unwrap();

        let a = vm.instantiate(prop_ty).unwrap();
        let b = vm.instantiate(prop_ty).unwrap();
        let c = vm.instantiate(prop_ty).unwrap();
        let cont = vm.instantiate(cont_ty).unwrap();
        vm.relocate(a, Some(z1_turf));
        vm.relocate(b, Some(z1_turf));
        vm.relocate(c, Some(z2_turf));
        vm.relocate(cont, Some(z1_turf));

        // Initially empty.
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());

        // Scale > 1.25 registers `a`.
        let m_scale = vm.new_matrix([2.0, 0.0, 0.0, 0.0, 2.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(a), "transform", m_scale).unwrap();
        assert!(vm.ext.oversized_entries.contains_key(&a));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![a]);
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(2.0)])).is_empty());

        // Translation > 8px via animate() registers `b`.
        let m_shift = vm.new_matrix([1.0, 0.0, 12.0, 0.0, 1.0, 0.0]).unwrap();
        let mut frame = Frame::new(Value::Null, Value::Null);
        vm.native_animate(
            &mut frame,
            vec![
                (None, Value::Ref(b)),
                (Some("transform".into()), m_shift),
                (Some("time".into()), Value::Num(2.0)),
            ],
        ).unwrap();
        assert!(vm.ext.oversized_entries.contains_key(&b));
        let mut z1 = list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)]));
        z1.sort_by_key(|id| id.0);
        assert_eq!(z1, vec![a, b]);

        // Oversized atom on z=2 only appears for z=2.
        let m_z2 = vm.new_matrix([1.5, 0.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(c), "transform", m_z2).unwrap();
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(2.0)])), vec![c]);

        // Moving `b` inside a container (loc is no longer a /turf) immediately unindexes it.
        vm.relocate(b, Some(cont));
        assert!(!vm.ext.oversized_entries.contains_key(&b));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![a]);
        // Moving `b` back onto z1_turf restores it.
        vm.relocate(b, Some(z1_turf));
        assert!(vm.ext.oversized_entries.contains_key(&b));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).len(), 2);

        // Shrinking `a` back to identity (<= 1.25 and <= 8px) removes `a` from registry immediately.
        let m_small = vm.new_matrix([1.0, 0.0, 4.0, 0.0, 1.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(a), "transform", m_small).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&a));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![b]);

        // Deleting `b` removes it from registry.
        vm.delete(b).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&b));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());

        // Lazy pruning: inject a dead ObjId directly into the index,
        // and verify dmrun_native_oversized_atoms prunes it cleanly without disturbing z=2.
        vm.upsert_oversized_entry(ObjId(999_999), 1, 2, 2, 1);
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());
        assert!(!vm.ext.oversized_entries.contains_key(&ObjId(999_999)));
        assert!(!vm.ext.oversized_by_z.contains_key(&1));
        assert!(!vm.ext.oversized_chunks.contains_key(&1));
        assert!(vm.ext.oversized_entries.contains_key(&c));
    }

    #[test]
    fn oversized_atoms_tracks_large_icons_bounds_copy_appearance_and_nullspace() {
        let root = tempfile::tempdir().unwrap();
        let big_path = root.path().join("big64.dmi");
        let small_path = root.path().join("small32.dmi");
        let big_sprite = make_sprite(64, 64, 1, 1, |_, _, bx, by| bx == 32 && by == 32);
        let small_sprite = make_sprite(32, 32, 1, 1, |_, _, bx, by| bx == 16 && by == 16);
        write_test_dmi(&big_path, 64, 64, vec![("idle", big_sprite)]);
        write_test_dmi(&small_path, 32, 32, vec![("idle", small_sprite)]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/big_default
    icon = 'big64.dmi'
    icon_state = "idle"
/obj/small_default
    icon = 'small32.dmi'
    icon_state = "idle"
"#,
        );
        let z1_turf = *vm.grid.get(&(2, 2, 1)).unwrap();
        let big_ty = vm.find_type("/obj/big_default").unwrap();
        let small_ty = vm.find_type("/obj/small_default").unwrap();

        // 1) 64x64 icon movable with identity transform appears in dmrun_native_oversized_atoms(1).
        let big = vm.instantiate(big_ty).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&big), "unplaced atom must not be indexed");
        vm.relocate(big, Some(z1_turf));
        assert!(vm.ext.oversized_entries.contains_key(&big));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![big]);

        // 2) 32x32 icon movable with identity transform does NOT appear.
        let small = vm.instantiate(small_ty).unwrap();
        vm.relocate(small, Some(z1_turf));
        assert!(!vm.ext.oversized_entries.contains_key(&small));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![big]);

        // 3) Resetting transform to identity on a 64x64 icon movable must NOT falsely drop it.
        let scaled = vm.new_matrix([2.0, 0.0, 0.0, 0.0, 2.0, 0.0]).unwrap();
        let ident = vm.new_matrix(MAT_IDENTITY).unwrap();
        vm.set_var(&Value::Ref(big), "transform", scaled.clone()).unwrap();
        vm.set_var(&Value::Ref(big), "transform", ident.clone()).unwrap();
        assert!(vm.ext.oversized_entries.contains_key(&big));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![big]);

        // 4) Moving big to loc = null removes it; moving back restores it.
        vm.relocate(big, None);
        assert!(!vm.ext.oversized_entries.contains_key(&big));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());
        vm.relocate(big, Some(z1_turf));
        assert!(vm.ext.oversized_entries.contains_key(&big));

        // 5) Changing big's icon back to 32x32 (with identity transform) removes it.
        let small_rsc = Value::Resource(ResourceFile::Filesystem("small32.dmi".into()));
        vm.set_var(&Value::Ref(big), "icon", small_rsc).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&big));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());

        // 6) copy_appearance_vars syncs oversized transform onto dst (and clearing removes it).
        let src_scaled = vm.instantiate(small_ty).unwrap();
        vm.set_var(&Value::Ref(src_scaled), "transform", scaled).unwrap();
        vm.copy_appearance_vars(src_scaled, small, &[]).unwrap();
        assert!(vm.ext.oversized_entries.contains_key(&small));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![small]);

        let src_plain = vm.instantiate(small_ty).unwrap();
        vm.copy_appearance_vars(src_plain, small, &[]).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&small));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());

        // 7) bound_width > 32 includes a 32x32 identity movable; restoring to 32 removes it.
        vm.set_var(&Value::Ref(small), "bound_width", Value::Num(64.0)).unwrap();
        assert!(vm.ext.oversized_entries.contains_key(&small));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![small]);
        vm.set_var(&Value::Ref(small), "bound_width", Value::Num(32.0)).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&small));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());
    }

    #[test]
    fn zero_syscall_disk_ttl_and_zero_matrix_allocation_on_queries() {
        let root = tempfile::tempdir().unwrap();
        let dmi_path = root.path().join("ttl_zero_alloc.dmi");
        let dot = make_sprite(32, 32, 1, 1, |_, _, bx, by| bx == 16 && by == 16);
        write_test_dmi(&dmi_path, 32, 32, vec![("dot", dot)]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/dot
"#,
        );
        let turf = *vm.grid.get(&(1, 1, 1)).unwrap();
        let dot_ty = vm.find_type("/obj/dot").unwrap();
        let obj = vm.instantiate(dot_ty).unwrap();
        vm.relocate(obj, Some(turf));
        let path_str = dmi_path.to_string_lossy().into_owned();
        let rsc = Value::Resource(ResourceFile::Filesystem(path_str.clone().into()));
        vm.set_var(&Value::Ref(obj), "icon", rsc.clone()).unwrap();
        vm.set_var(&Value::Ref(obj), "icon_state", Value::str("dot")).unwrap();

        // Warm cache from disk.
        let first = call_global(&mut vm, "dmrun_native_icon_alpha_box", &[rsc.clone(), Value::str("dot")]);
        assert_eq!(list_nums(&first), vec![16.0, 16.0, 16.0, 16.0, 32.0, 32.0]);

        // Delete backing file without calling icons::invalidate: within 2s TTL, repeated query
        // hits memory with zero stat() syscalls and still resolves cleanly!
        std::fs::remove_file(&dmi_path).unwrap();
        let cached = call_global(&mut vm, "dmrun_native_icon_alpha_box", &[rsc.clone(), Value::str("dot")]);
        assert_eq!(list_nums(&cached), vec![16.0, 16.0, 16.0, 16.0, 32.0, 32.0]);

        // Verify zero /matrix (or any Obj) allocations on identity & transformed queries.
        let objs_before = vm.objs.len();
        let _ = call_global(&mut vm, "dmrun_native_atom_transform_box", &[
            Value::Ref(obj), Value::Num(-8.0), Value::Num(-8.0), Value::Num(8.0), Value::Num(8.0),
        ]);
        assert!(call_global(&mut vm, "dmrun_native_sprite_box_overlap", &[
            Value::Ref(obj), Value::Num(-1.0), Value::Num(-1.0), Value::Num(0.0), Value::Num(0.0),
        ]).truthy());
        let ray_hit = call_global(&mut vm, "dmrun_native_sprite_ray_hit", &[
            Value::Ref(obj), Value::Num(-5.0), Value::Num(-0.5), Value::Num(5.0), Value::Num(-0.5), Value::Num(0.0),
        ]);
        assert!(!matches!(ray_hit, Value::Null));
        assert_eq!(vm.objs.len(), objs_before, "identity queries must allocate zero /matrix objects");

        // Also verify 1-pixel neighborhood padding at 1x vs exact at 10x scale.
        // At 1x scale, pixel (16,16) is [-1..0] x [-1..0]. Ray at y = +0.5 misses with pad=0, hits with pad=2.
        assert!(matches!(
            call_global(&mut vm, "dmrun_native_sprite_ray_hit", &[
                Value::Ref(obj), Value::Num(-5.0), Value::Num(0.5), Value::Num(5.0), Value::Num(0.5), Value::Num(0.0),
            ]),
            Value::Null
        ));
        assert!(!matches!(
            call_global(&mut vm, "dmrun_native_sprite_ray_hit", &[
                Value::Ref(obj), Value::Num(-5.0), Value::Num(0.5), Value::Num(5.0), Value::Num(0.5), Value::Num(2.0),
            ]),
            Value::Null
        ));
        // At 10x scale, pixel (16,16) is [-10..0] x [-10..0]. Ray at y = +5 misses even with pad=2 (lpad = 0.2 < 0.5).
        let scale10 = vm.new_matrix([10.0, 0.0, 0.0, 0.0, 10.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(obj), "transform", scale10).unwrap();
        let objs_after_mat = vm.objs.len();
        assert!(matches!(
            call_global(&mut vm, "dmrun_native_sprite_ray_hit", &[
                Value::Ref(obj), Value::Num(-20.0), Value::Num(5.0), Value::Num(20.0), Value::Num(5.0), Value::Num(2.0),
            ]),
            Value::Null
        ));
        let hit10 = list_nums(&call_global(&mut vm, "dmrun_native_sprite_ray_hit", &[
            Value::Ref(obj), Value::Num(-20.0), Value::Num(-5.0), Value::Num(20.0), Value::Num(-5.0), Value::Num(2.0),
        ]));
        assert!((hit10[1] - (-10.0)).abs() < 1e-3);
        assert!((hit10[3] - (-1.0)).abs() < 1e-3);
        assert_eq!(vm.objs.len(), objs_after_mat, "transformed queries must allocate zero /matrix objects");

        // Explicit hot-reload invalidation drops cached entry immediately.
        crate::icons::invalidate(&path_str);
        assert!(matches!(
            call_global(&mut vm, "dmrun_native_icon_alpha_box", &[rsc, Value::str("dot")]),
            Value::Null
        ));
    }

    #[test]
    fn dm_scripts_call_all_primitives_in_tree_walker_and_bytecode_vm() {
        for bytecode in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dmi_path = root.path().join("dm_ops.dmi");
            let sprite = make_sprite(32, 32, 1, 1, |_, _, bx, by| {
                (12..=20).contains(&bx) && (12..=20).contains(&by)
            });
            write_test_dmi(&dmi_path, 32, 32, vec![("box", sprite)]);

            let dme = root.path().join("dm_ops.dme");
            std::fs::write(
                &dme,
                r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/test_item
    icon = 'dm_ops.dmi'
    icon_state = "box"
/var/global/res_ver
/var/global/res_alpha_w
/var/global/res_box_x1
/var/global/res_overlap_hit
/var/global/res_overlap_miss
/var/global/res_ray_nx
/var/global/res_oversized_len
/var/global/res_oversized_aabb_hit
/var/global/res_oversized_aabb_miss
/var/global/res_after_reset_len
/var/global/res_sweep_aabb_toi
/var/global/res_sweep_aabb_nx
/var/global/res_sweep_circle_toi
/var/global/res_ray_aabb_t
/var/global/res_ray_aabb_nx
/var/global/res_pixel_shift_hit
/world/New()
    res_ver = dmrun_pixel_movement_enabled("pixel_ops_version")
    var/obj/test_item/I = new(locate(1, 1, 1))
    I.dir = EAST
    var/list/ab = dmrun_native_icon_alpha_box(I.icon, I.icon_state, I.dir, 1)
    res_alpha_w = ab[3] - ab[1] + 1
    var/list/tb = dmrun_native_atom_transform_box(I, -5, -5, 5, 5)
    res_box_x1 = tb[1]
    res_overlap_hit = dmrun_native_sprite_box_overlap(I, -2, -2, 2, 2)
    res_overlap_miss = dmrun_native_sprite_box_overlap(I, 10, 10, 14, 14)
    var/list/rh = dmrun_native_sprite_ray_hit(I, -20, 0, 20, 0, 0)
    res_ray_nx = rh[4]
    var/matrix/M = matrix()
    M.Scale(3)
    I.transform = M
    var/list/ov1 = dmrun_native_oversized_atoms(1)
    res_oversized_len = ov1.len
    var/list/ov_hit = dmrun_native_oversized_atoms(1, 1, 1, 2, 2)
    res_oversized_aabb_hit = ov_hit.len
    var/list/ov_miss = dmrun_native_oversized_atoms(1, 5, 5, 5, 5)
    res_oversized_aabb_miss = ov_miss.len
    I.pixel_x = 128
    var/list/ov_shift = dmrun_native_oversized_atoms(1, 5, 1, 5, 1)
    res_pixel_shift_hit = ov_shift.len
    I.pixel_x = 0
    var/obj/test_item/J = new(locate(1, 1, 1))
    I.appearance = J.appearance
    var/list/ov2 = dmrun_native_oversized_atoms(1)
    res_after_reset_len = ov2.len
    var/list/sa = dmrun_native_sweep_circle_aabb(0, 16, 40, 0, 10, 32, 0, 64, 32, 0)
    res_sweep_aabb_toi = sa[1]
    res_sweep_aabb_nx = sa[2]
    var/list/sc = dmrun_native_sweep_circle_circle(0, 0, 40, 0, 10, 30, 0, 10)
    res_sweep_circle_toi = sc[1]
    var/list/ra = dmrun_native_ray_aabb(0, 16, 40, 16, 20, 0, 40, 32)
    res_ray_aabb_t = ra[1]
    res_ray_aabb_nx = ra[4]
"#,
            )
            .unwrap();

            let (ctx, tree, _) = crate::load(&dme, false, None).unwrap();
            let mut vm = Vm::new(ctx, tree, root.path().to_path_buf(), Default::default());
            vm.vm_enabled = bytecode;
            vm.resource_ref_string(&"dm_ops.dmi".into());
            vm.boot(&[]).unwrap();

            let mut num = |name: &str| {
                let sym = vm.syms.get(name).unwrap();
                vm.get_global_sym(sym).unwrap().unwrap().as_num().unwrap()
            };
            assert_eq!(num("res_ver"), 5.0, "bytecode={bytecode}");
            assert_eq!(num("res_alpha_w"), 9.0, "bytecode={bytecode}");
            assert_eq!(num("res_box_x1"), -5.0, "bytecode={bytecode}");
            assert_eq!(num("res_overlap_hit"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_overlap_miss"), 0.0, "bytecode={bytecode}");
            assert_eq!(num("res_ray_nx"), -1.0, "bytecode={bytecode}");
            assert_eq!(num("res_oversized_len"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_oversized_aabb_hit"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_oversized_aabb_miss"), 0.0, "bytecode={bytecode}");
            assert_eq!(num("res_pixel_shift_hit"), 1.0, "bytecode={bytecode}");
            assert_eq!(num("res_after_reset_len"), 0.0, "bytecode={bytecode}");
            assert!((num("res_sweep_aabb_toi") - 0.55).abs() < 1e-4, "bytecode={bytecode}");
            assert_eq!(num("res_sweep_aabb_nx"), -1.0, "bytecode={bytecode}");
            assert!((num("res_sweep_circle_toi") - 0.25).abs() < 1e-4, "bytecode={bytecode}");
            assert!((num("res_ray_aabb_t") - 0.5).abs() < 1e-4, "bytecode={bytecode}");
            assert_eq!(num("res_ray_aabb_nx"), -1.0, "bytecode={bytecode}");
        }
    }

    #[test]
    fn oversized_atoms_excludes_25d_vertical_art_and_indexes_true_multitile_icons() {
        let root = tempfile::tempdir().unwrap();
        let dmi_32x48 = root.path().join("prop_32x48.dmi");
        let dmi_32x34 = root.path().join("table_32x34.dmi");
        let dmi_64x64 = root.path().join("mech_64x64.dmi");
        let dmi_64x32 = root.path().join("wide_64x32.dmi");
        let dmi_32x64 = root.path().join("tall_32x64.dmi");

        write_test_dmi(&dmi_32x48, 32, 48, vec![("idle", make_sprite(32, 48, 1, 1, |_, _, bx, by| bx == 16 && by == 16))]);
        write_test_dmi(&dmi_32x34, 32, 34, vec![("idle", make_sprite(32, 34, 1, 1, |_, _, bx, by| bx == 16 && by == 16))]);
        write_test_dmi(&dmi_64x64, 64, 64, vec![("idle", make_sprite(64, 64, 1, 1, |_, _, bx, by| bx == 32 && by == 32))]);
        write_test_dmi(&dmi_64x32, 64, 32, vec![("idle", make_sprite(64, 32, 1, 1, |_, _, bx, by| bx == 32 && by == 16))]);
        write_test_dmi(&dmi_32x64, 32, 64, vec![("idle", make_sprite(32, 64, 1, 1, |_, _, bx, by| bx == 16 && by == 32))]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 10
    maxy = 10
    maxz = 1
/obj/railing
    icon = 'prop_32x48.dmi'
/obj/fancy_table
    icon = 'table_32x34.dmi'
/obj/mech
    icon = 'mech_64x64.dmi'
/obj/wide
    icon = 'wide_64x32.dmi'
/obj/tall
    icon = 'tall_32x64.dmi'
"#,
        );
        let turf = *vm.grid.get(&(4, 4, 1)).unwrap();

        let railing = vm.instantiate(vm.find_type("/obj/railing").unwrap()).unwrap();
        let table = vm.instantiate(vm.find_type("/obj/fancy_table").unwrap()).unwrap();
        let mech = vm.instantiate(vm.find_type("/obj/mech").unwrap()).unwrap();
        let wide = vm.instantiate(vm.find_type("/obj/wide").unwrap()).unwrap();
        let tall = vm.instantiate(vm.find_type("/obj/tall").unwrap()).unwrap();

        for id in [railing, table, mech, wide, tall] {
            vm.relocate(id, Some(turf));
        }

        // Single-tile 2.5D vertical props (32x48, 32x34) must NOT be indexed when untransformed.
        assert!(!vm.ext.oversized_entries.contains_key(&railing), "32x48 must not be indexed");
        assert!(!vm.ext.oversized_entries.contains_key(&table), "32x34 must not be indexed");
        // True multi-tile icons (64x64, 64x32, 32x64) MUST be indexed.
        assert!(vm.ext.oversized_entries.contains_key(&mech), "64x64 must be indexed");
        assert!(vm.ext.oversized_entries.contains_key(&wide), "64x32 must be indexed");
        assert!(vm.ext.oversized_entries.contains_key(&tall), "32x64 must be indexed");

        let mut found = list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)]));
        found.sort_by_key(|id| id.0);
        let mut expected = vec![mech, wide, tall];
        expected.sort_by_key(|id| id.0);
        assert_eq!(found, expected);

        // Transforming a 32x48 prop (e.g. 2x scale) DOES index it; resetting removes it.
        let scale2 = vm.new_matrix([2.0, 0.0, 0.0, 0.0, 2.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(railing), "transform", scale2).unwrap();
        assert!(vm.ext.oversized_entries.contains_key(&railing));
        vm.set_var(&Value::Ref(railing), "transform", Value::Null).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&railing));
    }

    #[test]
    fn oversized_atoms_excludes_contained_movables_until_placed_on_turf() {
        let root = tempfile::tempdir().unwrap();
        let dmi_64 = root.path().join("big64_contained.dmi");
        write_test_dmi(&dmi_64, 64, 64, vec![("idle", make_sprite(64, 64, 1, 1, |_, _, bx, by| bx == 32 && by == 32))]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 10
    maxy = 10
    maxz = 1
/obj/locker
/mob/holder
/obj/giant_item
    icon = 'big64_contained.dmi'
"#,
        );
        let turf = *vm.grid.get(&(5, 5, 1)).unwrap();
        let locker = vm.instantiate(vm.find_type("/obj/locker").unwrap()).unwrap();
        let holder = vm.instantiate(vm.find_type("/mob/holder").unwrap()).unwrap();
        let item = vm.instantiate(vm.find_type("/obj/giant_item").unwrap()).unwrap();
        vm.relocate(locker, Some(turf));
        vm.relocate(holder, Some(turf));

        // Inside a locker: never indexed, even if transform changes while contained.
        vm.relocate(item, Some(locker));
        assert!(!vm.ext.oversized_entries.contains_key(&item));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());
        let scale3 = vm.new_matrix([3.0, 0.0, 0.0, 0.0, 3.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(item), "transform", scale3).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&item));

        // Transferred from locker to mob hands: still not on a turf -> never indexed.
        vm.relocate(item, Some(holder));
        assert!(!vm.ext.oversized_entries.contains_key(&item));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());

        // Dropped from mob onto a turf: immediately indexed in both 1-arg and 5-arg queries.
        vm.relocate(item, Some(turf));
        assert!(vm.ext.oversized_entries.contains_key(&item));
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])), vec![item]);
        assert_eq!(
            list_refs(&call_global(
                &mut vm,
                "dmrun_native_oversized_atoms",
                &[Value::Num(1.0), Value::Num(4.0), Value::Num(4.0), Value::Num(6.0), Value::Num(6.0)],
            )),
            vec![item]
        );

        // Picked back up into locker: immediately removed from entries, per-Z set, and chunks.
        vm.relocate(item, Some(locker));
        assert!(!vm.ext.oversized_entries.contains_key(&item));
        assert!(vm.ext.oversized_by_z.is_empty());
        assert!(vm.ext.oversized_chunks.is_empty());
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());
        assert!(list_refs(&call_global(
            &mut vm,
            "dmrun_native_oversized_atoms",
            &[Value::Num(1.0), Value::Num(4.0), Value::Num(4.0), Value::Num(6.0), Value::Num(6.0)],
        )).is_empty());
    }

    #[test]
    fn oversized_atoms_spatial_chunks_update_on_move_and_deduplicate_multichunk_giants() {
        let root = tempfile::tempdir().unwrap();
        let dmi_64 = root.path().join("mover64.dmi");
        write_test_dmi(&dmi_64, 64, 64, vec![("idle", make_sprite(64, 64, 1, 1, |_, _, bx, by| bx == 32 && by == 32))]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 48
    maxy = 48
    maxz = 2
/obj/mover64
    icon = 'mover64.dmi'
/obj/giant
"#,
        );
        let query_aabb = |vm: &mut Vm, z: i32, x1: i32, y1: i32, x2: i32, y2: i32| -> Vec<ObjId> {
            list_refs(&call_global(
                vm,
                "dmrun_native_oversized_atoms",
                &[
                    Value::Num(z as f32),
                    Value::Num(x1 as f32),
                    Value::Num(y1 as f32),
                    Value::Num(x2 as f32),
                    Value::Num(y2 as f32),
                ],
            ))
        };

        let t_old = *vm.grid.get(&(3, 3, 1)).unwrap();
        let t_new = *vm.grid.get(&(36, 36, 1)).unwrap();
        let t_z2 = *vm.grid.get(&(36, 36, 2)).unwrap();
        let t_boundary = *vm.grid.get(&(16, 16, 1)).unwrap();

        let mover = vm.instantiate(vm.find_type("/obj/mover64").unwrap()).unwrap();
        vm.relocate(mover, Some(t_old));
        assert_eq!(query_aabb(&mut vm, 1, 1, 1, 5, 5), vec![mover]);
        assert!(query_aabb(&mut vm, 1, 34, 34, 38, 38).is_empty());

        // Delete backing DMI and invalidate cache to prove queries never re-invoke icon_val_size_fast.
        let path_str = dmi_64.to_string_lossy().into_owned();
        std::fs::remove_file(&dmi_64).unwrap();
        crate::icons::invalidate(&path_str);

        // Moving mover across chunk boundaries (chunk (0,0) -> chunk (2,2)) updates cached coords and chunks
        // without re-reading the deleted icon file.
        vm.relocate(mover, Some(t_new));
        let entry = vm.ext.oversized_entries[&mover];
        assert_eq!((entry.x, entry.y, entry.z), (36, 36, 1));
        assert!(query_aabb(&mut vm, 1, 1, 1, 5, 5).is_empty(), "must not remain in old chunk");
        assert_eq!(query_aabb(&mut vm, 1, 34, 34, 38, 38), vec![mover], "must be found in new chunk");

        // Moving mover across Z-levels (z=1 -> z=2) updates both per-Z set and chunks cleanly.
        vm.relocate(mover, Some(t_z2));
        assert!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(1.0)])).is_empty());
        assert!(query_aabb(&mut vm, 1, 34, 34, 38, 38).is_empty());
        assert_eq!(list_refs(&call_global(&mut vm, "dmrun_native_oversized_atoms", &[Value::Num(2.0)])), vec![mover]);
        assert_eq!(query_aabb(&mut vm, 2, 34, 34, 38, 38), vec![mover]);

        // Multi-chunk giant: 8x scale at chunk corner (16, 16, 1) spans chunks (0,0), (1,0), (0,1), (1,1).
        let giant = vm.instantiate(vm.find_type("/obj/giant").unwrap()).unwrap();
        vm.relocate(giant, Some(t_boundary));
        let scale8 = vm.new_matrix([8.0, 0.0, 0.0, 0.0, 8.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(giant), "transform", scale8).unwrap();
        let g_entry = vm.ext.oversized_entries[&giant];
        assert!(g_entry.reach_tiles >= 4, "8x scale must reach >= 4 tiles, got {}", g_entry.reach_tiles);
        assert!(g_entry.spans_multiple_chunks(), "giant at (16,16) must span multiple 16x16 chunks");
        assert_eq!((g_entry.min_cx, g_entry.max_cx, g_entry.min_cy, g_entry.max_cy), (0, 1, 0, 1));

        // Multi-chunk query overlapping all 4 chunks returns giant exactly once (no duplicates).
        assert_eq!(query_aabb(&mut vm, 1, 10, 10, 22, 22), vec![giant]);
        // Single-tile queries at edges of reach hit; far away misses.
        assert_eq!(query_aabb(&mut vm, 1, 12, 12, 12, 12), vec![giant]);
        assert_eq!(query_aabb(&mut vm, 1, 20, 20, 20, 20), vec![giant]);
        assert!(query_aabb(&mut vm, 1, 35, 35, 45, 45).is_empty());
        // Huge query box falls back cleanly without duplicates or slow chunk scanning.
        assert_eq!(query_aabb(&mut vm, 1, 1, 1, 10000, 10000), vec![giant]);
        // Inverted AABB returns empty.
        assert!(query_aabb(&mut vm, 1, 20, 20, 10, 10).is_empty());

        // Updating bound_x on an already-oversized atom expands its cached reach and spatial chunks.
        vm.set_var(&Value::Ref(giant), "transform", Value::Null).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&giant));
        vm.set_var(&Value::Ref(giant), "bound_width", Value::Num(64.0)).unwrap();
        let bw_reach = vm.ext.oversized_entries[&giant].reach_tiles;
        vm.set_var(&Value::Ref(giant), "bound_x", Value::Num(160.0)).unwrap();
        let bx_entry = vm.ext.oversized_entries[&giant];
        assert!(bx_entry.reach_tiles > bw_reach, "bound_x offset must widen reach");
        assert_eq!(query_aabb(&mut vm, 1, 22, 16, 22, 16), vec![giant]);
    }

    #[test]
    fn sprite_ray_hit_dilated_pad_8_and_16() {
        let root = tempfile::tempdir().unwrap();
        let dmi_path = root.path().join("dilated.dmi");
        // Single opaque pixel at (16, 16) -> local cell sx in [15..16], sy in [15..16]
        // -> world [-1..0] x [-1..0] at turf (1, 1, 1) (cx = 0, cy = 0).
        let dot = make_sprite(32, 32, 1, 1, |_, _, bx, by| bx == 16 && by == 16);
        // Wide 96x32 sprite with single pixel at far right (90, 16) to exercise multi-u64-word row scan.
        let wide_dot = make_sprite(96, 32, 1, 1, |_, _, bx, by| bx == 90 && by == 16);
        write_test_dmi(&dmi_path, 32, 32, vec![("dot", dot)]);
        let wide_path = root.path().join("dilated_wide.dmi");
        write_test_dmi(&wide_path, 96, 32, vec![("wide", wide_dot)]);

        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 5
    maxy = 5
    maxz = 1
/obj/pin
"#,
        );
        let turf = *vm.grid.get(&(1, 1, 1)).unwrap();
        let pin = vm.instantiate(vm.find_type("/obj/pin").unwrap()).unwrap();
        vm.relocate(pin, Some(turf));
        let rsc = Value::Resource(ResourceFile::Filesystem(dmi_path.to_string_lossy().into_owned().into()));
        vm.set_var(&Value::Ref(pin), "icon", rsc).unwrap();
        vm.set_var(&Value::Ref(pin), "icon_state", Value::str("dot")).unwrap();

        let ray = |vm: &mut Vm, x0: f32, y0: f32, x1: f32, y1: f32, pad: f32| -> Option<Vec<f32>> {
            let v = call_global(vm, "dmrun_native_sprite_ray_hit", &[
                Value::Ref(pin), Value::Num(x0), Value::Num(y0), Value::Num(x1), Value::Num(y1), Value::Num(pad), Value::Num(10.0),
            ]);
            if matches!(v, Value::Null) { None } else { Some(list_nums(&v)) }
        };

        // At pad=8 (rad=8), dilated box around [-1..0] x [-1..0] is [-9..+8] x [-9..+8].
        // Ray at y = 7.5 must HIT at x = -9; ray at y = 9.5 must MISS!
        let h8 = ray(&mut vm, -30.0, 7.5, 30.0, 7.5, 8.0).expect("pad=8 must hit at y=7.5");
        assert!((h8[1] - (-9.0)).abs() < 1e-3, "pad=8 hx={}", h8[1]);
        assert!((h8[3] - (-1.0)).abs() < 1e-3, "pad=8 nx={}", h8[3]);
        assert!((h8[4] - 0.0).abs() < 1e-3, "pad=8 ny={}", h8[4]);
        assert!(ray(&mut vm, -30.0, 9.5, 30.0, 9.5, 8.0).is_none(), "pad=8 must miss at y=9.5");

        // At pad=16 (rad=16), dilated box around [-1..0] x [-1..0] is [-17..+16] x [-17..+16].
        // Ray at y = 15.5 must HIT at x = -17; ray at y = 17.5 must MISS!
        let h16 = ray(&mut vm, -40.0, 15.5, 40.0, 15.5, 16.0).expect("pad=16 must hit at y=15.5");
        assert!((h16[1] - (-17.0)).abs() < 1e-3, "pad=16 hx={}", h16[1]);
        assert!((h16[3] - (-1.0)).abs() < 1e-3, "pad=16 nx={}", h16[3]);
        assert!(ray(&mut vm, -40.0, 17.5, 40.0, 17.5, 16.0).is_none(), "pad=16 must miss at y=17.5");

        // Multi-u64-word row scan (96px wide sprite, pixel at bx=90 -> world x in [73..74], y in [-1..0]).
        let wide_rsc = Value::Resource(ResourceFile::Filesystem(wide_path.to_string_lossy().into_owned().into()));
        vm.set_var(&Value::Ref(pin), "icon", wide_rsc).unwrap();
        vm.set_var(&Value::Ref(pin), "icon_state", Value::str("wide")).unwrap();
        // With pad=16, dilated box around [73..74] x [-1..0] is [57..90] x [-17..16].
        let hw = ray(&mut vm, 0.0, 14.5, 100.0, 14.5, 16.0).expect("wide pad=16 must hit");
        assert!((hw[1] - 57.0).abs() < 1e-3, "wide hx={}", hw[1]);
        assert!(ray(&mut vm, 0.0, 18.0, 100.0, 18.0, 16.0).is_none(), "wide pad=16 must miss at y=18");
    }

    #[test]
    fn mat_is_oversized_uses_l2_scale_and_pixel_offset_reach() {
        // Pure 45°, 135°, 225°, 315° rotations at 1x scale MUST NOT be oversized (L2 == 1.0 <= 1.25).
        for deg in [15.0, 45.0, 90.0, 135.0, 180.0, 225.0, 315.0] {
            let rot = crate::natives::matrix::mat_turn(deg);
            assert!(!mat_is_oversized(rot), "{deg}° 1x rotation must NOT be oversized");
        }
        // 1.25x scale boundary is NOT oversized; 1.3x scale IS oversized (including when rotated 45°).
        assert!(!mat_is_oversized([1.25, 0.0, 0.0, 0.0, 1.25, 0.0]));
        assert!(mat_is_oversized([1.3, 0.0, 0.0, 0.0, 1.0, 0.0]));
        assert!(mat_is_oversized([1.0, 0.0, 0.0, 0.0, 1.3, 0.0]));
        let rot45_scaled = crate::natives::matrix::mat_mul(
            crate::natives::matrix::mat_turn(45.0),
            [1.3, 0.0, 0.0, 0.0, 1.3, 0.0],
        );
        assert!(mat_is_oversized(rot45_scaled), "45° rotated 1.3x scale must be oversized");
        // Translation > 8px IS oversized.
        assert!(!mat_is_oversized([1.0, 0.0, 8.0, 0.0, 1.0, -8.0]));
        assert!(mat_is_oversized([1.0, 0.0, 8.5, 0.0, 1.0, 0.0]));
        assert!(mat_is_oversized([1.0, 0.0, 0.0, 0.0, 1.0, -8.5]));

        // Verify in live VM: 45°-rotated 1x prop stays out of oversized_entries;
        // 1.3x scaled prop enters oversized_entries and large pixel_x/w/y/z widens reach & chunks.
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(
            root.path(),
            r#"
/world
    maxx = 30
    maxy = 30
    maxz = 1
/obj/prop
"#,
        );
        let turf = *vm.grid.get(&(10, 10, 1)).unwrap();
        let prop = vm.instantiate(vm.find_type("/obj/prop").unwrap()).unwrap();
        vm.relocate(prop, Some(turf));

        let m_rot = vm.new_matrix(crate::natives::matrix::mat_turn(45.0)).unwrap();
        vm.set_var(&Value::Ref(prop), "transform", m_rot).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&prop), "45° 1x item must not enter oversized_entries");

        // Changing pixel_x on a non-oversized atom must not insert it into oversized_entries.
        vm.set_var(&Value::Ref(prop), "pixel_x", Value::Num(128.0)).unwrap();
        assert!(!vm.ext.oversized_entries.contains_key(&prop));
        vm.set_var(&Value::Ref(prop), "pixel_x", Value::Num(0.0)).unwrap();

        // Scaling to 2x enters oversized_entries with reach = 1 tile; adding pixel_x + pixel_w = 160 expands reach!
        let m_scale = vm.new_matrix([2.0, 0.0, 0.0, 0.0, 2.0, 0.0]).unwrap();
        vm.set_var(&Value::Ref(prop), "transform", m_scale).unwrap();
        let r_base = vm.ext.oversized_entries[&prop].reach_tiles;
        assert_eq!(r_base, 1);
        vm.set_var(&Value::Ref(prop), "pixel_x", Value::Num(96.0)).unwrap();
        vm.set_var(&Value::Ref(prop), "pixel_w", Value::Num(64.0)).unwrap();
        let r_shifted = vm.ext.oversized_entries[&prop].reach_tiles;
        assert!(r_shifted >= 6, "pixel_x+pixel_w=160 with 2x scale must reach >= 6 tiles, got {r_shifted}");
        let found = list_refs(&call_global(
            &mut vm,
            "dmrun_native_oversized_atoms",
            &[Value::Num(1.0), Value::Num(16.0), Value::Num(10.0), Value::Num(16.0), Value::Num(10.0)],
        ));
        assert_eq!(found, vec![prop]);
    }

    #[test]
    fn sweep_circle_aabb_faces_corners_ghost_seams_overlaps_and_zero_delta() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(root.path(), "/world\n    maxx = 5\n    maxy = 5\n    maxz = 1\n");
        let sweep = |vm: &mut Vm,
                     cx: f32,
                     cy: f32,
                     dx: f32,
                     dy: f32,
                     r: f32,
                     x1: f32,
                     y1: f32,
                     x2: f32,
                     y2: f32,
                     ghost: i32|
         -> Option<Vec<f32>> {
            let v = call_global(vm, "dmrun_native_sweep_circle_aabb", &[
                Value::Num(cx), Value::Num(cy), Value::Num(dx), Value::Num(dy), Value::Num(r),
                Value::Num(x1), Value::Num(y1), Value::Num(x2), Value::Num(y2), Value::Num(ghost as f32),
            ]);
            if matches!(v, Value::Null) { None } else { Some(list_nums(&v)) }
        };

        // 1. Cardinal face hits on all 4 sides of [32, 32, 64, 64], radius = 10.
        // West face at x = 22.
        let hw = sweep(&mut vm, 0.0, 48.0, 40.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("west hit");
        assert!((hw[0] - 0.55).abs() < 1e-4 && hw[1] == -1.0 && hw[2] == 0.0 && hw[3] == 0.0, "{hw:?}");
        // East face at x = 74.
        let he = sweep(&mut vm, 100.0, 48.0, -40.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("east hit");
        assert!((he[0] - 0.65).abs() < 1e-4 && he[1] == 1.0 && he[2] == 0.0 && he[3] == 0.0, "{he:?}");
        // South face at y = 22.
        let hs = sweep(&mut vm, 48.0, 0.0, 0.0, 40.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("south hit");
        assert!((hs[0] - 0.55).abs() < 1e-4 && hs[1] == 0.0 && hs[2] == -1.0 && hs[3] == 0.0, "{hs:?}");
        // North face at y = 74.
        let hn = sweep(&mut vm, 48.0, 100.0, 0.0, -40.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("north hit");
        assert!((hn[0] - 0.65).abs() < 1e-4 && hn[1] == 0.0 && hn[2] == 1.0 && hn[3] == 0.0, "{hn:?}");

        // 2. Oblique Voronoi corner deflection (SW corner (32, 32), radius = 10, diagonal approach).
        let hc = sweep(&mut vm, 22.0, 22.0, 10.0, 10.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("SW corner hit");
        let exp_t = 1.0 - std::f32::consts::FRAC_1_SQRT_2;
        let s2 = std::f32::consts::FRAC_1_SQRT_2;
        assert!((hc[0] - exp_t).abs() < 1e-4, "corner toi={}", hc[0]);
        assert!((hc[1] + s2).abs() < 1e-4 && (hc[2] + s2).abs() < 1e-4, "corner normal={hc:?}");
        assert_eq!(hc[3], 1.0, "corner hit_kind must be 1");

        // Oblique horizontal graze on NW corner (32, 64) at y = 70 (6px above corner, 4px below top of Minkowski):
        // hits corner at x = 32 - 8 = 24 (t = 0.2) with radial normal (-0.8, 0.6)!
        let hnw = sweep(&mut vm, 20.0, 70.0, 20.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("NW oblique hit");
        assert!((hnw[0] - 0.2).abs() < 1e-4 && (hnw[1] - (-0.8)).abs() < 1e-4 && (hnw[2] - 0.6).abs() < 1e-4 && hnw[3] == 1.0);

        // 3. Ghost-vertex suppression along flat multi-tile wall seams!
        // Tile B = [32, 32, 64, 64] with solid neighbor to its WEST (ghost_mask = WEST = 8).
        // (a) Direct approach to ghosted WEST face slab is skipped!
        assert!(sweep(&mut vm, 0.0, 48.0, 40.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST).is_none());
        // Even near corner (y = 58, strictly below y2=64) approaching ghosted WEST face must NOT catch buried NW corner arc!
        assert!(sweep(&mut vm, 0.0, 58.0, 40.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST).is_none());
        // (b) Parallel slide along north face (y = 73.99, tiny float sink, dx = +20, dy = 0) MUST NOT snag on NW ghost seam!
        assert!(sweep(&mut vm, 20.0, 73.99, 20.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST).is_none());
        // (c) Diagonal move INTO north wall across NW ghost seam clamps corner normal to pure north (0, 1)!
        let h_seam = sweep(&mut vm, 20.0, 76.0, 20.0, -6.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST)
            .expect("diagonal into north seam must still hit");
        assert_eq!((h_seam[1], h_seam[2]), (0.0, 1.0), "WEST ghost on NW corner must clamp normal to (0, 1): {h_seam:?}");
        // (d) Symmetrically, NORTH ghost on NW corner clamps diagonal hit to pure west (-1, 0)!
        let h_vseam = sweep(&mut vm, 20.0, 76.0, 6.0, -20.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_NORTH)
            .expect("diagonal into west seam must still hit");
        assert_eq!((h_vseam[1], h_vseam[2]), (-1.0, 0.0), "NORTH ghost on NW corner must clamp normal to (-1, 0): {h_vseam:?}");
        // (e) NE corner with EAST ghost clamps to (0, 1); SE corner with SOUTH ghost clamps to (1, 0); SW with WEST clamps to (0, -1).
        let h_ne = sweep(&mut vm, 76.0, 76.0, -20.0, -6.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_EAST).expect("NE seam");
        assert_eq!((h_ne[1], h_ne[2]), (0.0, 1.0), "NE+EAST ghost: {h_ne:?}");
        let h_se = sweep(&mut vm, 76.0, 20.0, -6.0, 20.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_SOUTH).expect("SE seam");
        assert_eq!((h_se[1], h_se[2]), (1.0, 0.0), "SE+SOUTH ghost: {h_se:?}");
        let h_sw = sweep(&mut vm, 20.0, 20.0, 20.0, 6.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST).expect("SW seam");
        assert_eq!((h_sw[1], h_sw[2]), (0.0, -1.0), "SW+WEST ghost: {h_sw:?}");
        // (f) Inner concave corners (both adjacent faces ghosted): buried behind the two adjacent solid tiles,
        // so both sweep and initial overlap skip them (matching pure DM), while the adjacent tiles' unghosted faces block.
        assert!(sweep(&mut vm, 20.0, 76.0, 12.0, -4.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST | DIR_NORTH).is_none());
        assert!(sweep(&mut vm, 20.0, 76.0, 12.0, -12.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST | DIR_NORTH).is_none());
        assert!(sweep(&mut vm, 76.0, 76.0, -12.0, -12.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_EAST | DIR_NORTH).is_none());
        assert!(sweep(&mut vm, 20.0, 20.0, 12.0, 12.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST | DIR_SOUTH).is_none());
        assert!(sweep(&mut vm, 76.0, 20.0, -12.0, 12.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_EAST | DIR_SOUTH).is_none());
        // Initial overlap in buried NW concave corner (dist = sqrt(50) < 10) also returns None.
        for (dx, dy) in [(5.0, -5.0), (5.0, 0.0), (0.0, -5.0), (-5.0, 5.0), (0.0, 0.0)] {
            assert!(
                sweep(&mut vm, 27.0, 69.0, dx, dy, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST | DIR_NORTH).is_none(),
                "buried concave initial overlap must return None for ({dx}, {dy})"
            );
        }
        // Adjacent L-wall tiles still cleanly block the same diagonal approach with unghosted faces (no leak).
        // West neighbor [0, 32, 32, 64] (ghost EAST) blocks south on north face; North neighbor [32, 64, 64, 96] (ghost SOUTH) blocks east on west face.
        let l_north = sweep(&mut vm, 20.0, 76.0, 12.0, -12.0, 10.0, 0.0, 32.0, 32.0, 64.0, DIR_EAST).expect("L-wall west neighbor north face blocks");
        assert_eq!((l_north[1], l_north[2]), (0.0, 1.0));
        let l_west = sweep(&mut vm, 20.0, 76.0, 12.0, -12.0, 10.0, 32.0, 64.0, 64.0, 96.0, DIR_SOUTH).expect("L-wall north neighbor west face blocks");
        assert_eq!((l_west[1], l_west[2]), (-1.0, 0.0));

        // 4. Initial overlap: escape vs deepening vs ghosted flat faces vs single-ghosted corner vs interior start.
        // Overlapping west face at (25, 48) (dist=7 < r=10): moving west (-5, 0) escapes -> Null!
        assert!(sweep(&mut vm, 25.0, 48.0, -5.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).is_none());
        // Moving east (+5, 0) deepens -> (0, -1, 0, 2)!
        let ov_deep = sweep(&mut vm, 25.0, 48.0, 5.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("overlap deepen");
        assert_eq!(ov_deep, vec![0.0, -1.0, 0.0, 2.0]);
        // Overlapping a GHOSTED flat face returns None on all 4 sides (no snagging across internal wall seams).
        for (dx, dy) in [(5.0, 0.0), (-5.0, 0.0), (0.0, 5.0), (0.0, -5.0), (0.0, 0.0)] {
            assert!(sweep(&mut vm, 25.0, 48.0, dx, dy, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST).is_none());
            assert!(sweep(&mut vm, 71.0, 48.0, dx, dy, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_EAST).is_none());
            assert!(sweep(&mut vm, 48.0, 25.0, dx, dy, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_SOUTH).is_none());
            assert!(sweep(&mut vm, 48.0, 71.0, dx, dy, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_NORTH).is_none());
        }
        // Unghosted flat face (other 3 faces ghosted): still blocks inward & parallel, allows outward escape.
        let unghosted_west_mask = DIR_NORTH | DIR_SOUTH | DIR_EAST;
        assert_eq!(
            sweep(&mut vm, 25.0, 48.0, 5.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, unghosted_west_mask),
            Some(vec![0.0, -1.0, 0.0, 2.0])
        );
        assert_eq!(
            sweep(&mut vm, 25.0, 48.0, 0.0, 5.0, 10.0, 32.0, 32.0, 64.0, 64.0, unghosted_west_mask),
            Some(vec![0.0, -1.0, 0.0, 2.0])
        );
        assert!(sweep(&mut vm, 25.0, 48.0, -5.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, unghosted_west_mask).is_none());
        // Single-ghosted corner initial overlap: NW corner with WEST ghost clamps normal to pure north (0, 1).
        assert_eq!(
            sweep(&mut vm, 27.0, 69.0, 0.0, -5.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST),
            Some(vec![0.0, 0.0, 1.0, 2.0])
        );
        assert!(sweep(&mut vm, 27.0, 69.0, 0.0, 5.0, 10.0, 32.0, 32.0, 64.0, 64.0, DIR_WEST).is_none());
        // Center strictly inside box near top edge (48, 62): moving north escapes, moving south deepens with (0, 1, 2).
        assert!(sweep(&mut vm, 48.0, 62.0, 0.0, 5.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).is_none());
        let ov_in = sweep(&mut vm, 48.0, 62.0, 0.0, -5.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("interior deepen");
        assert_eq!(ov_in, vec![0.0, 0.0, 1.0, 2.0]);

        // 5. Zero-delta move: outside -> Null; overlapping -> initial overlap (0, nx, ny, 2).
        assert!(sweep(&mut vm, 0.0, 48.0, 0.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).is_none());
        let z_ov = sweep(&mut vm, 25.0, 48.0, 0.0, 0.0, 10.0, 32.0, 32.0, 64.0, 64.0, 0).expect("zero-delta overlap");
        assert_eq!(z_ov, vec![0.0, -1.0, 0.0, 2.0]);
    }

    #[test]
    fn sweep_circle_circle_head_on_glancing_miss_and_overlap() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(root.path(), "/world\n    maxx = 5\n    maxy = 5\n    maxz = 1\n");
        let sweep = |vm: &mut Vm, cx: f32, cy: f32, dx: f32, dy: f32, r1: f32, ox: f32, oy: f32, r2: f32| -> Option<Vec<f32>> {
            let v = call_global(vm, "dmrun_native_sweep_circle_circle", &[
                Value::Num(cx), Value::Num(cy), Value::Num(dx), Value::Num(dy),
                Value::Num(r1), Value::Num(ox), Value::Num(oy), Value::Num(r2),
            ]);
            if matches!(v, Value::Null) { None } else { Some(list_nums(&v)) }
        };

        // 1. Head-on hit: (0,0,r=8) -> (+30,0) vs (30,0,r=8), R=16 -> hits at x=14 (t = 14/30), normal (-1, 0), kind 1.
        let h1 = sweep(&mut vm, 0.0, 0.0, 30.0, 0.0, 8.0, 30.0, 0.0, 8.0).expect("head-on hit");
        assert!((h1[0] - 14.0 / 30.0).abs() < 1e-4 && h1[1] == -1.0 && h1[2] == 0.0 && h1[3] == 1.0, "{h1:?}");

        // 2. Glancing hit: (0,10,r=8) -> (+30,0) vs (30,0,r=8), R=16 -> hits at x = 30 - sqrt(156).
        let h2 = sweep(&mut vm, 0.0, 10.0, 30.0, 0.0, 8.0, 30.0, 0.0, 8.0).expect("glancing hit");
        let sx = 156.0_f32.sqrt();
        assert!((h2[0] - (30.0 - sx) / 30.0).abs() < 1e-4, "glancing toi={}", h2[0]);
        assert!((h2[1] - (-sx / 16.0)).abs() < 1e-4 && (h2[2] - (10.0 / 16.0)).abs() < 1e-4, "glancing n={h2:?}");
        assert_eq!(h2[3], 1.0);

        // 3. Tangent graze and wide miss and short-segment miss.
        assert!(sweep(&mut vm, 0.0, 16.0, 30.0, 0.0, 8.0, 30.0, 0.0, 8.0).is_none(), "tangent graze must miss");
        assert!(sweep(&mut vm, 0.0, 17.0, 30.0, 0.0, 8.0, 30.0, 0.0, 8.0).is_none(), "wide miss");
        assert!(sweep(&mut vm, 0.0, 0.0, 10.0, 0.0, 8.0, 30.0, 0.0, 8.0).is_none(), "too short to reach");

        // 4. Overlap escape vs deepening vs concentric.
        // At (20, 0) vs (30, 0), dist=10 < R=16, outward normal = (-1, 0).
        assert!(sweep(&mut vm, 20.0, 0.0, -5.0, 0.0, 8.0, 30.0, 0.0, 8.0).is_none(), "moving outward escapes");
        let deep = sweep(&mut vm, 20.0, 0.0, 5.0, 0.0, 8.0, 30.0, 0.0, 8.0).expect("deepening overlap");
        assert_eq!(deep, vec![0.0, -1.0, 0.0, 2.0]);
        // Concentric moving in any cardinal or diagonal direction escapes freely (returns None, matching pure DM).
        for (dx, dy) in [
            (5.0, 0.0),
            (-5.0, 0.0),
            (0.0, 5.0),
            (0.0, -5.0),
            (3.0, 4.0),
            (-3.0, 4.0),
            (3.0, -4.0),
            (-3.0, -4.0),
        ] {
            assert!(
                sweep(&mut vm, 30.0, 0.0, dx, dy, 8.0, 30.0, 0.0, 8.0).is_none(),
                "concentric circle moving ({dx}, {dy}) must escape"
            );
        }
        // Concentric stationary -> fallback normal (1, 0), kind 2.
        let conc_0 = sweep(&mut vm, 30.0, 0.0, 0.0, 0.0, 8.0, 30.0, 0.0, 8.0).expect("concentric zero");
        assert_eq!(conc_0, vec![0.0, 1.0, 0.0, 2.0]);
    }

    #[test]
    fn ray_aabb_face_hits_misses_and_interior_nearest_face_normal() {
        let root = tempfile::tempdir().unwrap();
        let mut vm = setup_vm(root.path(), "/world\n    maxx = 5\n    maxy = 5\n    maxz = 1\n");
        let ray = |vm: &mut Vm, x0: f32, y0: f32, x1: f32, y1: f32, bx1: f32, by1: f32, bx2: f32, by2: f32| -> Option<Vec<f32>> {
            let v = call_global(vm, "dmrun_native_ray_aabb", &[
                Value::Num(x0), Value::Num(y0), Value::Num(x1), Value::Num(y1),
                Value::Num(bx1), Value::Num(by1), Value::Num(bx2), Value::Num(by2),
            ]);
            if matches!(v, Value::Null) { None } else { Some(list_nums(&v)) }
        };

        // 1. Cardinal face hits on [10, 20, 30, 40].
        let hl = ray(&mut vm, 0.0, 30.0, 20.0, 30.0, 10.0, 20.0, 30.0, 40.0).expect("left face");
        assert_eq!(hl, vec![0.5, 10.0, 30.0, -1.0, 0.0]);
        let hr = ray(&mut vm, 50.0, 30.0, 10.0, 30.0, 10.0, 20.0, 30.0, 40.0).expect("right face");
        assert_eq!(hr, vec![0.5, 30.0, 30.0, 1.0, 0.0]);
        let hb = ray(&mut vm, 20.0, 0.0, 20.0, 40.0, 10.0, 20.0, 30.0, 40.0).expect("bottom face");
        assert_eq!(hb, vec![0.5, 20.0, 20.0, 0.0, -1.0]);
        let ht = ray(&mut vm, 20.0, 60.0, 20.0, 20.0, 10.0, 20.0, 30.0, 40.0).expect("top face");
        assert_eq!(ht, vec![0.5, 20.0, 40.0, 0.0, 1.0]);

        // 2. Misses (parallel outside, stops short, oblique miss).
        assert!(ray(&mut vm, 0.0, 50.0, 40.0, 50.0, 10.0, 20.0, 30.0, 40.0).is_none());
        assert!(ray(&mut vm, 0.0, 30.0, 9.0, 30.0, 10.0, 20.0, 30.0, 40.0).is_none());
        assert!(ray(&mut vm, 0.0, 0.0, 5.0, 50.0, 10.0, 20.0, 30.0, 40.0).is_none());

        // 3. Interior start inside a thin 2px EAST directional border slab [30, 0, 32, 32]:
        // Starting at (31.6, 16) (closest to right face x=32) pointing EAST (away!) must yield (+1, 0),
        // NOT a fake opposing (-1, 0) normal!
        let thin_east = ray(&mut vm, 31.6, 16.0, 60.0, 16.0, 30.0, 0.0, 32.0, 32.0).expect("interior east");
        assert_eq!(thin_east, vec![0.0, 31.6, 16.0, 1.0, 0.0]);
        // Starting at (30.4, 16) (closest to left face x=30) pointing WEST (away!) must yield (-1, 0)!
        let thin_west = ray(&mut vm, 30.4, 16.0, 0.0, 16.0, 30.0, 0.0, 32.0, 32.0).expect("interior west");
        assert_eq!(thin_west, vec![0.0, 30.4, 16.0, -1.0, 0.0]);
        // Thin 2px NORTH slab [0, 30, 32, 32]: starting at (16, 31.7) pointing NORTH yields (0, 1)!
        let thin_north = ray(&mut vm, 16.0, 31.7, 16.0, 60.0, 0.0, 30.0, 32.0, 32.0).expect("interior north");
        assert_eq!(thin_north, vec![0.0, 16.0, 31.7, 0.0, 1.0]);
        // Zero-length segment inside matches nearest-face normal; outside returns Null.
        let z_in = ray(&mut vm, 31.6, 16.0, 31.6, 16.0, 30.0, 0.0, 32.0, 32.0).expect("zero inside");
        assert_eq!(z_in, vec![0.0, 31.6, 16.0, 1.0, 0.0]);
        assert!(ray(&mut vm, 40.0, 16.0, 40.0, 16.0, 30.0, 0.0, 32.0, 32.0).is_none());
    }

    #[test]
    fn word_scanned_sprite_box_overlap_matches_pixel_oracle_across_sizes_and_rotations() {
        // Exhaustive pixel-by-pixel reference oracle matching the pre-optimization loop verbatim.
        fn oracle_overlap(
            mask: &AlphaMask,
            bbox: [u16; 4],
            pivot_x: f64,
            pivot_y: f64,
            mat: Mat,
            query: [f64; 4],
        ) -> bool {
            let w = f64::from(mask.w);
            let h = f64::from(mask.h);
            let hw = w * 0.5;
            let hh = h * 0.5;
            let [bx1, by1, bx2, by2] = bbox;
            let lx1 = f64::from(bx1 - 1) - hw;
            let ly1 = f64::from(by1 - 1) - hh;
            let lx2 = f64::from(bx2) - hw;
            let ly2 = f64::from(by2) - hh;
            let broad = transform_aabb([pivot_x, pivot_y], [lx1, ly1, lx2, ly2], mat, 2048.0);
            if !boxes_overlap(query, broad) {
                return false;
            }
            let ox1 = query[0].max(broad[0]);
            let oy1 = query[1].max(broad[1]);
            let ox2 = query[2].min(broad[2]);
            let oy2 = query[3].min(broad[3]);
            if ox1 >= ox2 || oy1 >= oy2 {
                return false;
            }
            let (a, b, c, d, e, f) = (
                f64::from(mat[0]), f64::from(mat[1]), f64::from(mat[2]),
                f64::from(mat[3]), f64::from(mat[4]), f64::from(mat[5]),
            );
            let det = a * e - b * d;
            if det.abs() < 1e-4 {
                return false;
            }
            let inv_det = 1.0 / det;
            let (ux1, uy1, ux2, uy2) = (ox1 - pivot_x - c, oy1 - pivot_y - f, ox2 - pivot_x - c, oy2 - pivot_y - f);
            let c1x = (e * ux1 - b * uy1) * inv_det + hw;
            let c1y = (a * uy1 - d * ux1) * inv_det + hh;
            let c2x = (e * ux2 - b * uy1) * inv_det + hw;
            let c2y = (a * uy1 - d * ux2) * inv_det + hh;
            let c3x = (e * ux1 - b * uy2) * inv_det + hw;
            let c3y = (a * uy2 - d * ux1) * inv_det + hh;
            let c4x = (e * ux2 - b * uy2) * inv_det + hw;
            let c4y = (a * uy2 - d * ux2) * inv_det + hh;
            let min_sx = c1x.min(c2x).min(c3x).min(c4x);
            let max_sx = c1x.max(c2x).max(c3x).max(c4x);
            let min_sy = c1y.min(c2y).min(c3y).min(c4y);
            let max_sy = c1y.max(c2y).max(c3y).max(c4y);
            if max_sx <= 0.0 || min_sx >= w || max_sy <= 0.0 || min_sy >= h {
                return false;
            }
            let ix_min = ((min_sx + 1e-5).floor() as i32 + 1).max(i32::from(bx1));
            let ix_max = ((max_sx - 1e-5).floor() as i32 + 1).min(i32::from(bx2));
            let iy_min = ((min_sy + 1e-5).floor() as i32 + 1).max(i32::from(by1));
            let iy_max = ((max_sy - 1e-5).floor() as i32 + 1).min(i32::from(by2));
            if ix_min > ix_max || iy_min > iy_max {
                return false;
            }
            let is_rotated = b != 0.0 || d != 0.0;
            let cell_hx = (a.abs() + b.abs()) * 0.5;
            let cell_hy = (d.abs() + e.abs()) * 0.5;
            for iy in iy_min..=iy_max {
                let ly = f64::from(iy) - 0.5 - hh;
                for ix in ix_min..=ix_max {
                    if !mask.get_unchecked_1based(ix as u16, iy as u16) {
                        continue;
                    }
                    if !is_rotated {
                        return true;
                    }
                    let lx = f64::from(ix) - 0.5 - hw;
                    let wx = pivot_x + a * lx + b * ly + c;
                    let wy = pivot_y + d * lx + e * ly + f;
                    if wx + cell_hx > ox1 && wx - cell_hx < ox2 && wy + cell_hy > oy1 && wy - cell_hy < oy2 {
                        return true;
                    }
                }
            }
            false
        }

        // Test sizes crossing 64-bit word boundaries (32x32, 37x29, 70x70, 128x64).
        let mats: [Mat; 5] = [
            MAT_IDENTITY,
            [2.0, 0.0, 3.5, 0.0, 1.5, -2.0],
            [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            [0.70710677, -0.70710677, 1.5, 0.70710677, 0.70710677, -1.5],
            [0.5, 1.2, -4.0, -0.8, 0.6, 2.0],
        ];
        for (w, h) in [(32u16, 32u16), (37, 29), (70, 70), (128, 64)] {
            let total = usize::from(w) * usize::from(h);
            let mut bits = vec![0u64; total.div_ceil(64)];
            let (mut bx1, mut by1, mut bx2, mut by2) = (w, h, 1u16, 1u16);
            for y in 1..=h {
                for x in 1..=w {
                    // Sparse diagonal + hollow ring + isolated corner pixels spanning multiple u64 words.
                    let on = (x == y) || (x + y == w) || (x == 3 && y == h - 2) || (x == w - 1 && y == 2);
                    if on {
                        let idx = (usize::from(y) - 1) * usize::from(w) + (usize::from(x) - 1);
                        bits[idx >> 6] |= 1u64 << (idx & 63);
                        bx1 = bx1.min(x);
                        by1 = by1.min(y);
                        bx2 = bx2.max(x);
                        by2 = by2.max(y);
                    }
                }
            }
            let bbox = [bx1, by1, bx2, by2];
            let mask = AlphaMask { w, h, bbox: Some(bbox), bits };
            for mat in mats {
                for qy in (-40..=40).step_by(13) {
                    for qx in (-40..=40).step_by(13) {
                        let query = [f64::from(qx), f64::from(qy), f64::from(qx) + 7.5, f64::from(qy) + 6.5];
                        let got = sprite_box_overlap_mask(&mask, bbox, 0.0, 0.0, mat, query);
                        let exp = oracle_overlap(&mask, bbox, 0.0, 0.0, mat, query);
                        assert_eq!(got, exp, "mismatch for {w}x{h} mat={mat:?} query={query:?}");
                    }
                }
            }
        }
    }
}
