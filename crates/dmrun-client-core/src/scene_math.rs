//! Straight-alpha BYOND appearance, depth, affine and fog math.

use crate::{
    compose_affine,
    grid::{bit, Layout},
    AFFINE_IDENTITY, TILE_SIZE_PX,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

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
        .then_with(|| a.sub.total_cmp(&b.sub))
        .then_with(|| a.seq.cmp(&b.seq))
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
}
