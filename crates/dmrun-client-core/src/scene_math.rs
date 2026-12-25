//! Straight-alpha BYOND appearance, depth, affine and fog math.

use crate::{
    compose_affine,
    grid::{bit, Layout},
    AFFINE_IDENTITY, TILE_SIZE_PX,
};
use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

pub const COLOR_IDENTITY: [f32; 20] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0.,
];

/// BYOND uses four input rows and a final bias row. Match the RGBA8 filter's
/// half-byte transparency threshold unless a later pass needs invisible RGB.
pub fn apply_color_matrix_clamped(
    rgba: [f32; 4],
    m: &[f32; 20],
    preserve_transparent: bool,
) -> [f32; 4] {
    let [r, g, b, a] = rgba;
    let out = std::array::from_fn(|i| {
        (r * m[i] + g * m[i + 4] + b * m[i + 8] + a * m[i + 12] + m[i + 16]).clamp(0.0, 1.0)
    });
    if !preserve_transparent && out[3] < 0.5 / 255.0 {
        [0.0; 4]
    } else {
        out
    }
}

/// Each pass clamps independently. A single precomposed matrix loses cutoffs.
pub fn apply_color_matrix_chain(
    rgba: [f32; 4],
    matrices: &[[f32; 20]],
    preserve_transparent: bool,
) -> [f32; 4] {
    matrices.iter().fold(rgba, |pixel, m| {
        apply_color_matrix_clamped(pixel, m, preserve_transparent)
    })
}

pub const BACKGROUND_LAYER: f32 = 20_000.0;
pub const TOPDOWN_LAYER: f32 = 10_000.0;
pub const EFFECTS_LAYER: f32 = 5_000.0;
pub const SIDE_MAP: i32 = 2;

pub fn infer_side_map(layers: impl IntoIterator<Item = f32>) -> bool {
    layers
        .into_iter()
        .any(|l| (TOPDOWN_LAYER..BACKGROUND_LAYER).contains(&l))
}

pub fn side_map_row(side_y: f32) -> i32 {
    ((side_y + TILE_SIZE_PX / 2.0) / TILE_SIZE_PX).floor() as i32
}

pub fn side_map_step_row(ty: i32, step_y: f32) -> i32 {
    ty.saturating_add(side_map_row(step_y))
}

/// Pixel offsets must strictly exceed half a tile in either direction.
pub fn side_map_offset_row(base_row: i32, pixel_y: f32) -> i32 {
    let extra = (pixel_y.abs() - TILE_SIZE_PX / 2.0).max(0.0);
    base_row.saturating_add((pixel_y.signum() * (extra / TILE_SIZE_PX).ceil()) as i32)
}

/// Use Web's Math.round rule at negative half pixels.
pub fn side_map_glide_row_delta(glide_y: f32) -> i32 {
    ((glide_y + 0.5).floor() / TILE_SIZE_PX).floor() as i32
}

fn band(layer: f32, screen: bool) -> (bool, i64, bool) {
    let foreground = layer < BACKGROUND_LAYER;
    let relative = if foreground {
        layer
    } else {
        layer - BACKGROUND_LAYER
    };
    (
        foreground,
        (relative / EFFECTS_LAYER).floor() as i64,
        screen,
    )
}

pub fn compare_layers(a: f32, b: f32, screen_a: bool, screen_b: bool) -> Ordering {
    band(a, screen_a)
        .cmp(&band(b, screen_b))
        .then_with(|| a.total_cmp(&b))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Depth {
    pub plane: i32,
    pub layer: f32,
    /// Absolute-layer appearance stack order: keeps an atom's float-layer
    /// underlays/overlays grouped with that atom before subsequent same-layer
    /// atoms or `vis_contents` children.
    pub stack_seq: u64,
    pub sub: f64,
    pub screen: bool,
    pub side_y: Option<f32>,
    pub side_row: Option<i32>,
    pub seq: u64,
}

/// Farther north draws first. Within a physical row, layer precedes precise Y.
/// Supply side_y consistently for all ordinary world members of a SIDE_MAP sort.
pub fn compare_depth(a: &Depth, b: &Depth, ignore_side: bool) -> Ordering {
    let key = band(a.layer, a.screen);
    let order = a
        .plane
        .cmp(&b.plane)
        .then_with(|| key.cmp(&band(b.layer, b.screen)));
    if order != Ordering::Equal {
        return order;
    }
    let mut order = a.layer.total_cmp(&b.layer);
    if !ignore_side && !a.screen && key.0 && key.1 <= 0 {
        if let (Some(ay), Some(by)) = (a.side_y, b.side_y) {
            let ar = a.side_row.unwrap_or_else(|| side_map_row(ay));
            let br = b.side_row.unwrap_or_else(|| side_map_row(by));
            order = br.cmp(&ar).then(order).then_with(|| by.total_cmp(&ay));
        }
    }
    order
        .then_with(|| a.stack_seq.cmp(&b.stack_seq))
        .then_with(|| a.sub.total_cmp(&b.sub))
        .then_with(|| a.seq.cmp(&b.seq))
}

/// Minimal metadata required by [`resolve_side_map_overlaps`] to enforce BYOND 516's
/// physical-Y interval overlap rules after baseline `compare_depth` sorting.
#[derive(Debug, Clone, Copy)]
pub struct SideMapOverlapKey {
    pub plane: i32,
    pub layer: f32,
    pub screen: bool,
    pub side_y: Option<f32>,
    pub side_phys_y: Option<f32>,
    pub vis_x: f32,
    pub vis_y: f32,
}

impl SideMapOverlapKey {
    #[inline]
    fn eligible(&self) -> bool {
        !self.screen
            && self.layer < BACKGROUND_LAYER
            && (self.layer / EFFECTS_LAYER).floor() as i64 <= 0
            && self.side_y.is_some()
    }
}

/// Resolve BYOND 516 `SIDE_MAP` physical-Y interval overlaps within each contiguous
/// `(plane, band <= 0, !screen, !background)` run of an already baseline-sorted slice.
///
/// Matches `client/src/layer.ts::resolveSideMapOverlaps` bit-for-bit.
pub fn resolve_side_map_overlaps<T>(items: &mut [T], key_fn: impl Fn(&T) -> SideMapOverlapKey) {
    let n = items.len();
    if n <= 1 {
        return;
    }

    let keys: Vec<SideMapOverlapKey> = items.iter().map(&key_fn).collect();
    let mut start = 0usize;
    while start < n {
        if !keys[start].eligible() {
            start += 1;
            continue;
        }
        let run_plane = keys[start].plane;
        let run_band = (keys[start].layer / EFFECTS_LAYER).floor() as i64;
        let mut end = start + 1;
        while end < n
            && keys[end].eligible()
            && keys[end].plane == run_plane
            && (keys[end].layer / EFFECTS_LAYER).floor() as i64 == run_band
        {
            end += 1;
        }
        let m = end - start;
        if m > 1 {
            let first_layer = keys[start].layer;
            let mut has_multi_layer = false;
            let mut has_fractional = false;
            let mut phys_y = Vec::with_capacity(m);
            for k in 0..m {
                let key = keys[start + k];
                let py = key.side_phys_y.or(key.side_y).unwrap_or(0.0);
                phys_y.push(py);
                if !has_multi_layer && key.layer != first_layer {
                    has_multi_layer = true;
                }
                if !has_fractional {
                    let rem = (py % TILE_SIZE_PX).abs();
                    if rem > 1e-4 && (rem - TILE_SIZE_PX).abs() > 1e-4 {
                        has_fractional = true;
                    }
                }
            }
            if has_multi_layer && has_fractional {
                let mut cols: HashMap<i32, Vec<usize>> = HashMap::new();
                for k in 0..m {
                    let col = (keys[start + k].vis_x / TILE_SIZE_PX).floor() as i32;
                    cols.entry(col).or_default().push(k);
                }

                let mut adj: Vec<Vec<usize>> = vec![Vec::new(); m];

                for i in 0..m {
                    let ki = keys[start + i];
                    let pi = phys_y[i];
                    let col = (ki.vis_x / TILE_SIZE_PX).floor() as i32;
                    for dc in -1..=1 {
                        let Some(bucket) = cols.get(&(col + dc)) else {
                            continue;
                        };
                        for &j in bucket {
                            if j <= i {
                                continue;
                            }
                            let kj = keys[start + j];
                            if (ki.vis_x - kj.vis_x).abs() >= TILE_SIZE_PX {
                                continue;
                            }
                            if (ki.vis_y - kj.vis_y).abs() >= TILE_SIZE_PX {
                                continue;
                            }
                            let pj = phys_y[j];
                            let dp = pi - pj;
                            let i_before_j = if dp.abs() >= TILE_SIZE_PX {
                                dp > 0.0
                            } else if ki.layer != kj.layer {
                                ki.layer < kj.layer
                            } else if pi != pj {
                                pi > pj
                            } else {
                                let syi = ki.side_y.unwrap_or(0.0);
                                let syj = kj.side_y.unwrap_or(0.0);
                                if syi != syj {
                                    syi > syj
                                } else {
                                    true
                                }
                            };
                            if i_before_j {
                                adj[i].push(j);
                            } else {
                                adj[j].push(i);
                            }
                        }
                    }
                }

                // Iterative Tarjan SCC condensation: topologically orders SCCs by each
                // component's minimum baseline index, and breaks multi-node overlap cycles
                // locally via Kahn's algorithm picking the lowest layer first.
                let mut index_counter = 0u32;
                let mut indices = vec![u32::MAX; m];
                let mut lowlink = vec![0u32; m];
                let mut on_stack = vec![false; m];
                let mut tarjan_stack: Vec<usize> = Vec::with_capacity(m);
                let mut call_stack: Vec<(usize, usize)> = Vec::new();
                let mut comp_of = vec![usize::MAX; m];
                let mut sccs: Vec<Vec<usize>> = Vec::with_capacity(m);
                let mut scc_min: Vec<usize> = Vec::with_capacity(m);

                for start_v in 0..m {
                    if indices[start_v] != u32::MAX {
                        continue;
                    }
                    indices[start_v] = index_counter;
                    lowlink[start_v] = index_counter;
                    index_counter += 1;
                    on_stack[start_v] = true;
                    tarjan_stack.push(start_v);
                    call_stack.push((start_v, 0));

                    while let Some((u, ei)) = call_stack.last_mut() {
                        let u = *u;
                        let e = *ei;
                        if e < adj[u].len() {
                            *ei = e + 1;
                            let v = adj[u][e];
                            if indices[v] == u32::MAX {
                                indices[v] = index_counter;
                                lowlink[v] = index_counter;
                                index_counter += 1;
                                on_stack[v] = true;
                                tarjan_stack.push(v);
                                call_stack.push((v, 0));
                            } else if on_stack[v] {
                                lowlink[u] = lowlink[u].min(indices[v]);
                            }
                        } else {
                            call_stack.pop();
                            if let Some(&(parent, _)) = call_stack.last() {
                                lowlink[parent] = lowlink[parent].min(lowlink[u]);
                            }
                            if lowlink[u] == indices[u] {
                                let cid = sccs.len();
                                let mut members = Vec::new();
                                loop {
                                    let w = tarjan_stack.pop().unwrap();
                                    on_stack[w] = false;
                                    comp_of[w] = cid;
                                    members.push(w);
                                    if w == u {
                                        break;
                                    }
                                }
                                let min_base = if members.len() > 1 {
                                    members.sort_unstable();
                                    let min_idx = members[0];
                                    let k = members.len();
                                    let mut local_in_deg = vec![0u32; k];
                                    let mut local_adj: Vec<Vec<usize>> = vec![Vec::new(); k];
                                    for (li, &node) in members.iter().enumerate() {
                                        for &nbr in &adj[node] {
                                            if comp_of[nbr] == cid {
                                                if let Ok(lj) = members.binary_search(&nbr) {
                                                    local_adj[li].push(lj);
                                                    local_in_deg[lj] += 1;
                                                }
                                            }
                                        }
                                    }
                                    let mut emitted = vec![false; k];
                                    let mut ordered = Vec::with_capacity(k);
                                    for _ in 0..k {
                                        let chosen = (0..k)
                                            .find(|&li| !emitted[li] && local_in_deg[li] == 0)
                                            .unwrap_or_else(|| {
                                                let mut best = 0usize;
                                                let mut found = false;
                                                for li in 0..k {
                                                    if emitted[li] {
                                                        continue;
                                                    }
                                                    if !found {
                                                        best = li;
                                                        found = true;
                                                        continue;
                                                    }
                                                    let nu = members[li];
                                                    let nb = members[best];
                                                    let ku = keys[start + nu];
                                                    let kb = keys[start + nb];
                                                    let pu = phys_y[nu];
                                                    let pb = phys_y[nb];
                                                    let syu = ku.side_y.unwrap_or(0.0);
                                                    let syb = kb.side_y.unwrap_or(0.0);
                                                    let better = if ku.layer != kb.layer {
                                                        ku.layer < kb.layer
                                                    } else if pu != pb {
                                                        pu > pb
                                                    } else if syu != syb {
                                                        syu > syb
                                                    } else {
                                                        nu < nb
                                                    };
                                                    if better {
                                                        best = li;
                                                    }
                                                }
                                                best
                                            });
                                        emitted[chosen] = true;
                                        ordered.push(members[chosen]);
                                        for &next_lj in &local_adj[chosen] {
                                            if !emitted[next_lj] {
                                                local_in_deg[next_lj] -= 1;
                                            }
                                        }
                                    }
                                    members = ordered;
                                    min_idx
                                } else {
                                    members[0]
                                };
                                sccs.push(members);
                                scc_min.push(min_base);
                            }
                        }
                    }
                }

                let num_sccs = sccs.len();
                let mut scc_adj: Vec<Vec<usize>> = vec![Vec::new(); num_sccs];
                let mut scc_in_deg: Vec<u32> = vec![0; num_sccs];
                for u in 0..m {
                    let cu = comp_of[u];
                    for &v in &adj[u] {
                        let cv = comp_of[v];
                        if cu != cv {
                            scc_adj[cu].push(cv);
                            scc_in_deg[cv] += 1;
                        }
                    }
                }

                let mut heap: BinaryHeap<Reverse<(usize, usize)>> = BinaryHeap::new();
                for (cid, &deg) in scc_in_deg.iter().enumerate() {
                    if deg == 0 {
                        heap.push(Reverse((scc_min[cid], cid)));
                    }
                }

                let mut order = Vec::with_capacity(m);
                while let Some(Reverse((_, cid))) = heap.pop() {
                    for &v in &sccs[cid] {
                        order.push(v);
                    }
                    for &next_cid in &scc_adj[cid] {
                        scc_in_deg[next_cid] -= 1;
                        if scc_in_deg[next_cid] == 0 {
                            heap.push(Reverse((scc_min[next_cid], next_cid)));
                        }
                    }
                }
                debug_assert_eq!(order.len(), m);

                // Reorder `items[start..end]` in-place by applying permutation `order`.
                let mut pos_of: Vec<usize> = (0..m).collect();
                let mut elem_at: Vec<usize> = (0..m).collect();
                for dest in 0..m {
                    let want = order[dest];
                    let src = pos_of[want];
                    if src != dest {
                        items.swap(start + dest, start + src);
                        let moved = elem_at[dest];
                        elem_at.swap(dest, src);
                        pos_of[want] = dest;
                        pos_of[moved] = src;
                    }
                }
            }
        }
        start = end;
    }
}

/// BYOND's [a,b,c,d,e,f] in upward-Y sprite coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform2D(pub [f32; 6]);

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform2D {
    pub const IDENTITY: Self = Self(AFFINE_IDENTITY);

    /// Apply self first, then parent.
    pub fn compose(self, parent: Self) -> Self {
        Self(compose_affine(self.0, parent.0))
    }

    pub fn transform_point(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + b * y + c, d * x + e * y + f]
    }

    pub fn inverse_point(self, x: f32, y: f32) -> Option<[f32; 2]> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * e - b * d;
        if !det.is_finite() || det.abs() < 1e-10 {
            return None;
        }
        let (x, y) = (x - c, y - f);
        Some([(e * x - b * y) / det, (a * y - d * x) / det])
    }

    pub fn canvas_transform(self) -> [f32; 6] {
        let [a, b, c, d, e, f] = self.0;
        [a, -d, -b, e, c, -f]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FogGrid {
    pub cols: u32,
    pub rows: u32,
    /// Bottom-up RGBA8 with any opacity, turf opacity, sight shade, and opaque alpha.
    pub rgba: Vec<u8>,
}

pub fn build_fog_grid(
    sight_shade: Option<&str>,
    sight_opaque: Option<&str>,
    sight_turf_opaque: Option<&str>,
    rx: i32,
    ry: i32,
) -> Option<FogGrid> {
    let layout = Layout::new(rx, ry)?;
    let opaque = layout.mask(sight_opaque)?;
    let turf = layout.mask(sight_turf_opaque).unwrap_or(opaque);
    let shade = match sight_shade {
        Some(_) => layout.mask(sight_shade)?,
        None => &[],
    };
    let mut rgba = Vec::with_capacity(layout.len() * 4);
    for i in 0..layout.len() {
        rgba.extend_from_slice(&[
            255 * bit(opaque, i) as u8,
            255 * bit(turf, i) as u8,
            255 * bit(shade, i) as u8,
            255,
        ]);
    }
    Some(FogGrid {
        cols: layout.cols as u32,
        rows: layout.rows as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_pairs_clamp_each_pass() {
        let mut cut = COLOR_IDENTITY;
        cut[16..19].fill(-0.2);
        let mut lift = COLOR_IDENTITY;
        lift[16..19].fill(0.2);
        let px = [0., 0.1, 0.5, 1.];
        assert_eq!(
            apply_color_matrix_chain(px, &[cut, lift], false),
            [0.2, 0.2, 0.5, 1.]
        );
        assert_eq!(apply_color_matrix_chain(px, &[], false), px);
        assert_eq!(
            apply_color_matrix_chain([1.; 4], &[lift, cut], false),
            [0.8, 0.8, 0.8, 1.]
        );
    }

    #[test]
    fn emissive_rgb_survives_zero_alpha_until_a_later_pass_reads_it() {
        let mut mask = COLOR_IDENTITY;
        mask[15] = 0.;
        let mut reveal = COLOR_IDENTITY;
        reveal[3] = 1.; // red -> alpha
        let px = [0.8, 0.5, 0., 1.];
        assert_eq!(
            apply_color_matrix_chain(px, &[mask, reveal], true),
            [0.8, 0.5, 0., 0.8]
        );
        assert_eq!(
            apply_color_matrix_chain(px, &[mask, reveal], false),
            [0.; 4]
        );
        assert_eq!(
            apply_color_matrix_clamped([1., 1., 1., 0.001], &COLOR_IDENTITY, false),
            [0.; 4]
        );
    }

    #[test]
    fn side_map_half_tile_rules_and_depth_bands() {
        assert_eq!(side_map_step_row(10, -16.), 10);
        assert_eq!(side_map_step_row(10, 16.), 11);
        for sign in [-1, 1] {
            assert_eq!(side_map_offset_row(10, sign as f32 * 16.), 10);
            assert_eq!(side_map_offset_row(10, sign as f32 * 17.), 10 + sign);
        }
        assert_eq!(side_map_glide_row_delta(-0.5), 0);
        assert_eq!(side_map_glide_row_delta(-0.6), -1);
        assert_eq!(side_map_glide_row_delta(31.5), 1);
        assert_eq!(side_map_offset_row(i32::MAX, 32.), i32::MAX);
        assert!(infer_side_map([2., TOPDOWN_LAYER]));
        assert!(!infer_side_map([EFFECTS_LAYER, BACKGROUND_LAYER]));
        assert!(compare_layers(BACKGROUND_LAYER, 1., true, false).is_lt());
        assert!(compare_layers(1., 2., true, false).is_gt());
        assert!(compare_layers(1., EFFECTS_LAYER, true, false).is_lt());
        let north = Depth {
            layer: 4.,
            side_y: Some(64.),
            ..Default::default()
        };
        let south = Depth {
            layer: 2.,
            side_y: Some(32.),
            ..Default::default()
        };
        assert!(compare_depth(&north, &south, false).is_lt());
        assert!(compare_depth(&north, &south, true).is_gt());
        assert!(compare_depth(
            &north,
            &Depth {
                side_row: Some(2),
                ..south
            },
            false
        )
        .is_gt());
        assert!(compare_depth(
            &north,
            &Depth {
                side_y: Some(60.),
                ..north
            },
            false
        )
        .is_lt());
        // Within equal plane/layer, stack_seq precedes sub so an atom's float-layer
        // overlay (sub > 0) draws BEFORE subsequent same-layer atoms or vis_contents.
        let frame_overlay = Depth {
            plane: 40,
            layer: 3.0,
            stack_seq: 1,
            sub: 199.0,
            screen: true,
            seq: 2,
            ..Default::default()
        };
        let completion_child = Depth {
            plane: 40,
            layer: 3.0,
            stack_seq: 3,
            sub: 0.0,
            screen: true,
            seq: 3,
            ..Default::default()
        };
        assert!(compare_depth(&frame_overlay, &completion_child, false).is_lt());
        let same_stack_base = Depth {
            sub: 0.0,
            seq: 1,
            ..frame_overlay
        };
        assert!(compare_depth(&same_stack_base, &frame_overlay, false).is_lt());
    }

    #[test]
    fn affine_child_parent_and_hit_test_round_trip() {
        let translate = Transform2D([1., 0., 2., 0., 1., 3.]);
        let rotate = Transform2D([0., -1., 0., 1., 0., 0.]);
        let composed = translate.compose(rotate);
        assert_eq!(composed.transform_point(3., 5.), [-8., 5.]);
        assert_eq!(composed.inverse_point(-8., 5.), Some([3., 5.]));
        assert_eq!(composed.canvas_transform(), [0., -1., 1., 0., -3., -2.]);
        assert_eq!(Transform2D([0.; 6]).inverse_point(1., 1.), None);
    }

    #[test]
    fn fog_channels_are_bottom_up_low_bit_first() {
        let g = build_fog_grid(Some("101"), Some("8A0"), Some("800"), 1, 1).unwrap();
        assert_eq!((g.cols, g.rows, g.rgba.len()), (3, 3, 36));
        assert_eq!(&g.rgba[..4], &[0, 0, 255, 255]);
        assert_eq!(&g.rgba[12..16], &[255, 255, 0, 255]);
        assert_eq!(&g.rgba[20..24], &[255, 0, 0, 255]);
        assert_eq!(&g.rgba[32..], &[0, 0, 255, 255]);
        assert_eq!(
            build_fog_grid(None, Some("1"), Some(""), 0, 0)
                .unwrap()
                .rgba,
            [255, 255, 0, 255]
        );
        assert!(build_fog_grid(None, None, None, 1, 1).is_none());
        assert!(build_fog_grid(Some("0"), Some("000"), None, 1, 1).is_none());
        assert!(build_fog_grid(None, Some("0"), None, -1, 1).is_none());
        assert!(build_fog_grid(None, Some("0"), None, i32::MAX, i32::MAX).is_none());
    }

    #[test]
    fn resolve_side_map_overlaps_robotics_lab_column_and_local_cycle_breaking() {
        #[derive(Clone)]
        struct Entry {
            name: &'static str,
            depth: Depth,
            key: SideMapOverlapKey,
        }
        let mk = |name: &'static str, tx: i32, ty: i32, py: f32, pz: f32, layer: f32, seq: u64| {
            let side_y = (ty as f32) * TILE_SIZE_PX + py;
            let side_row = side_map_offset_row(ty, py);
            Entry {
                name,
                depth: Depth {
                    plane: -4,
                    layer,
                    stack_seq: seq,
                    sub: 0.0,
                    screen: false,
                    side_y: Some(side_y),
                    side_row: Some(side_row),
                    seq,
                },
                key: SideMapOverlapKey {
                    plane: -4,
                    layer,
                    screen: false,
                    side_y: Some(side_y),
                    side_phys_y: Some(side_y),
                    vis_x: (tx as f32) * TILE_SIZE_PX,
                    vis_y: (ty as f32) * TILE_SIZE_PX + py + pz,
                },
            }
        };

        // 1) Robotics Lab table column (177, 120..123) + unrelated southern column (180, 118..110):
        //    prox_121 (vis_y=3876) and table_120 (vis_y=3840) are 36px >= 32px apart, so NO spurious
        //    3-cycle forms; plasteel_120 draws AFTER table_120, item_122(py=-6) draws AFTER both
        //    table_122 and table_121, and table_120 is NEVER pushed past southern rows!
        let mut items = vec![
            mk("table_123", 177, 123, 0.0, 0.0, 2.8, 1),
            mk("table_122", 177, 122, 0.0, 0.0, 2.8, 2),
            mk("item_122", 177, 122, -6.0, 0.0, 3.0, 3),
            mk("table_121", 177, 121, 0.0, 0.0, 2.8, 4),
            mk("prox_121", 177, 121, 4.0, 0.0, 3.0, 5),
            mk("table_120", 177, 120, 0.0, 0.0, 2.8, 6),
            mk("sniffer_120", 177, 120, 5.0, 0.0, 2.9, 7),
            mk("plasteel_120", 177, 120, 0.0, 0.0, 3.0, 8),
            mk("other_118", 180, 118, 0.0, 0.0, 2.8, 9),
            mk("other_110", 180, 110, 0.0, 0.0, 2.8, 10),
        ];
        items.sort_by(|a, b| compare_depth(&a.depth, &b.depth, false));
        resolve_side_map_overlaps(&mut items, |e| e.key);
        let names: Vec<&str> = items.iter().map(|e| e.name).collect();
        let pos = |n: &str| names.iter().position(|&x| x == n).unwrap();
        assert!(
            pos("table_120") < pos("plasteel_120"),
            "plasteel_120 must draw AFTER table_120, got {names:?}"
        );
        assert!(
            pos("table_122") < pos("item_122") && pos("table_121") < pos("item_122"),
            "item_122(py=-6) must draw AFTER both table_122 and table_121, got {names:?}"
        );
        assert!(
            pos("plasteel_120") < pos("other_118") && pos("other_118") < pos("other_110"),
            "column (177, 120) must not be deferred past southern rows, got {names:?}"
        );

        // 2) True visual-overlap 3-cycle (shifted_mob_121(pz=-4) -> table_120 -> overhang_121(py=-12) -> shifted_mob_121):
        //    Tarjan SCC breaks the cycle LOCALLY right at row 121..120 without deferring table_120
        //    past southern rows, and plasteel_120 STILL draws after table_120.
        let mut cyc = vec![
            mk("overhang_121", 177, 121, -12.0, 0.0, 3.0, 1),
            mk("shifted_mob_121", 177, 121, 0.0, -4.0, 4.0, 2),
            mk("table_120", 177, 120, 0.0, 0.0, 2.8, 3),
            mk("plasteel_120", 177, 120, 0.0, 0.0, 3.0, 4),
            mk("other_118", 180, 118, 0.0, 0.0, 2.8, 5),
            mk("other_110", 180, 110, 0.0, 0.0, 2.8, 6),
        ];
        cyc.sort_by(|a, b| compare_depth(&a.depth, &b.depth, false));
        resolve_side_map_overlaps(&mut cyc, |e| e.key);
        let cnames: Vec<&str> = cyc.iter().map(|e| e.name).collect();
        let cpos = |n: &str| cnames.iter().position(|&x| x == n).unwrap();
        assert!(
            cpos("table_120") < cpos("plasteel_120"),
            "plasteel_120 must still draw AFTER table_120 in cyclic column, got {cnames:?}"
        );
        assert!(
            cpos("table_120") < cpos("overhang_121"),
            "overhang_121 (L=3.0) must draw AFTER table_120 (L=2.8) when breaking 3-cycle by lowest layer, got {cnames:?}"
        );
        assert!(
            cpos("plasteel_120") < cpos("other_118") && cpos("other_118") < cpos("other_110"),
            "true 3-cycle must break locally before southern rows, got {cnames:?}"
        );

        // 2b) Feedback #299 (post299.png): stepped human next to vertically stacked tables
        //     creates 3-cycle pizzabox(3.0) -> stepped_human(4.0) -> table_lower(2.8) -> pizzabox(3.0).
        //     Local Kahn cycle breaking inside the Tarjan SCC emits table_lower (L=2.8) first so
        //     pizzabox draws ON TOP of both tables and behind the stepped human.
        let stepped_human = {
            let ty = 11;
            let step_x = -6.0f32;
            let step_y = -15.0f32;
            let side_y = (ty as f32) * TILE_SIZE_PX + step_y;
            let side_row = side_map_step_row(ty, step_y);
            let side_phys_y = (side_row as f32) * TILE_SIZE_PX;
            Entry {
                name: "stepped_human",
                depth: Depth {
                    plane: -4,
                    layer: 4.0,
                    stack_seq: 4,
                    sub: 0.0,
                    screen: false,
                    side_y: Some(side_y),
                    side_row: Some(side_row),
                    seq: 4,
                },
                key: SideMapOverlapKey {
                    plane: -4,
                    layer: 4.0,
                    screen: false,
                    side_y: Some(side_y),
                    side_phys_y: Some(side_phys_y),
                    vis_x: 11.0 * TILE_SIZE_PX + step_x,
                    vis_y: (ty as f32) * TILE_SIZE_PX + step_y,
                },
            }
        };
        let mut seam = vec![
            mk("table_upper", 10, 11, 0.0, 0.0, 2.8, 1),
            mk("pizzabox", 10, 11, -14.0, 0.0, 3.0, 2),
            mk("table_lower", 10, 10, 0.0, 0.0, 2.8, 3),
            stepped_human,
        ];
        seam.sort_by(|a, b| compare_depth(&a.depth, &b.depth, false));
        resolve_side_map_overlaps(&mut seam, |e| e.key);
        let snames: Vec<&str> = seam.iter().map(|e| e.name).collect();
        assert_eq!(
            snames,
            vec!["table_upper", "table_lower", "pizzabox", "stepped_human"],
            "#299: pizzabox on table seam must draw above both tables and behind stepped human"
        );

        // 3) 64x64 sprite with pixel_z = -16 has |vis_y_a - vis_y_b| = 16 < 32 and still resolves
        //    cleanly behind southern table, southern cup, and southern closed airlock.
        let mut tall = vec![
            mk("mob_64", 10, 11, 0.0, -16.0, 4.0, 1),
            mk("table_s", 10, 10, 0.0, 0.0, 2.8, 2),
            mk("cup_s", 10, 10, -4.0, 0.0, 3.0, 3),
            mk("door_s", 10, 10, 0.0, 0.0, 3.1, 4),
        ];
        tall.sort_by(|a, b| compare_depth(&a.depth, &b.depth, false));
        resolve_side_map_overlaps(&mut tall, |e| e.key);
        let tnames: Vec<&str> = tall.iter().map(|e| e.name).collect();
        assert_eq!(
            tnames,
            vec!["mob_64", "table_s", "cup_s", "door_s"],
            "64x64 pixel_z=-16 mob must stay behind southern table, cup, and door"
        );
    }
}
