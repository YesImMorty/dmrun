//! Pure math & GPU uniform builders for all 14 BYOND plane/sprite appearance filters.
//!
//! Matches `client/src/gpu-types.ts` & `client/src/gl-compositor.ts` formulas 1:1.

use crate::protocol::{AppearanceFilter, ThresholdValue, WireColor};
use crate::render::pipeline::{ColorFilterUniformRaw, PostUniformRaw};
use crate::scene::color::{parse_color, parse_hex_color};
use crate::scene::transform::Affine2D;

/// Separable Gaussian blur parameters for `fs_blur_separable` & `fs_drop_shadow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaussianKernelParams {
    pub radius: u32,
    pub ratio: f32,
    pub total_weight: f32,
}

/// Compute separable Gaussian kernel constants matching `client/src/gpu-types.ts::blurKernel`.
pub fn compute_gaussian_kernel(size_px: f32) -> GaussianKernelParams {
    let s = size_px.max(0.0);
    if s < 0.05 {
        return GaussianKernelParams {
            radius: 0,
            ratio: 1.0,
            total_weight: 1.0,
        };
    }
    // BYOND Gaussian blur `size` ≈ 2 * sigma; cover ~2.5 sigma clamped to shader loop bound (32).
    let sigma = (s * 0.5).max(0.35);
    let radius = ((sigma * 2.5).ceil() as u32).clamp(1, 32);
    let ratio = (-1.0 / (2.0 * sigma * sigma)).exp();
    let step_ratio = ratio * ratio;
    let mut r = ratio;
    let mut w = 1.0f32;
    let mut total = 1.0f32;
    for _ in 1..=radius {
        w *= r;
        r *= step_ratio;
        total += 2.0 * w;
    }
    GaussianKernelParams {
        radius,
        ratio,
        total_weight: total,
    }
}

/// Parse an optional BYOND filter `color` (hex string or matrix) into straight RGBA `[0..1]`.
pub fn parse_filter_rgba(color: Option<&WireColor>, default: [f32; 4]) -> [f32; 4] {
    let Some(c) = color else {
        return default;
    };
    match c {
        WireColor::Hex(s) => {
            if let Some(v) = parse_hex_color(s) {
                return [
                    v.first().copied().unwrap_or(default[0]),
                    v.get(1).copied().unwrap_or(default[1]),
                    v.get(2).copied().unwrap_or(default[2]),
                    v.get(3).copied().unwrap_or(default[3]),
                ];
            }
            default
        }
        WireColor::Matrix(_) => {
            if let Some(m) = parse_color(c) {
                [
                    (m[0] + m[16]).clamp(0.0, 1.0),
                    (m[5] + m[17]).clamp(0.0, 1.0),
                    (m[10] + m[18]).clamp(0.0, 1.0),
                    (m[15] + m[19]).clamp(0.0, 1.0),
                ]
            } else {
                default
            }
        }
    }
}

/// Parse BYOND bloom `threshold` (`ThresholdValue::Color` or `ThresholdValue::Num`) into RGB `[0..1]`.
pub fn parse_bloom_threshold(f: &AppearanceFilter) -> [f32; 3] {
    let Some(val) = &f.threshold else {
        return [0.0, 0.0, 0.0];
    };
    match val {
        ThresholdValue::Color(c) => {
            let rgba = parse_filter_rgba(Some(c), [0.0, 0.0, 0.0, 1.0]);
            [rgba[0], rgba[1], rgba[2]]
        }
        ThresholdValue::Num(n) => {
            // Numeric thresholds are packed colors, even when the high bytes are zero.
            let rgb = n.abs() as u32;
            [16, 8, 0].map(|shift| ((rgb >> shift) & 255u32) as f32 / 255.)
        }
    }
}

/// Invert the linear 2×2 part `[a, b, d, e]` of a BYOND 2D affine transform `[a, b, c, d, e, f]`.
/// Returns `[inv_a, inv_b, inv_d, inv_e]` (identity if singular).
pub fn invert_linear_2x2(tr: Affine2D) -> [f32; 4] {
    let [a, b, _c, d, e, _f] = tr;
    let det = a * e - b * d;
    if det.abs() < 1e-6 || !det.is_finite() {
        return [1.0, 0.0, 0.0, 1.0];
    }
    let inv = 1.0 / det;
    [e * inv, -b * inv, -d * inv, a * inv]
}

/// Build a `ColorFilterUniformRaw` from a BYOND `"color"` filter (supporting `space`: 0=RGB, 1=HSV, 2=HSL, 3=HCY).
pub fn build_color_filter_uniform(f: &AppearanceFilter) -> Option<ColorFilterUniformRaw> {
    let mat = f.color.as_ref().and_then(parse_color)?;
    let space = u32::from(f.space.unwrap_or(0));
    Some(ColorFilterUniformRaw::from_byond_matrix(&mat, space))
}

/// Build `PostUniformRaw` for a `blur` filter axis pass (`axis = 0` horizontal, `1` vertical).
pub fn build_blur_uniform(
    logical_size: [f32; 2],
    kernel: GaussianKernelParams,
    axis: u8,
) -> PostUniformRaw {
    PostUniformRaw {
        logical_size,
        offset_xy: [0.0, 0.0],
        p0: [
            kernel.radius as f32,
            kernel.ratio,
            kernel.total_weight,
            f32::from(axis),
        ],
        p1: [0.0; 4],
        color: [1.0; 4],
    }
}

/// Build `PostUniformRaw` for a `drop_shadow` pass (`mode`: 0=dilate, 1=H blur, 2=V blur+composite).
pub fn build_drop_shadow_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    kernel: GaussianKernelParams,
    mode: u8,
    radius_override: Option<u32>,
) -> PostUniformRaw {
    let color = parse_filter_rgba(f.color.as_ref(), [0.0, 0.0, 0.0, 0.5]);
    let flags = f.flags.unwrap_or(0);
    let shadow_only = (flags & 1) != 0;
    PostUniformRaw {
        logical_size,
        offset_xy: [f.x.unwrap_or(0.0), f.y.unwrap_or(0.0)],
        p0: [
            radius_override.unwrap_or(kernel.radius) as f32,
            kernel.ratio,
            kernel.total_weight,
            f32::from(mode),
        ],
        p1: [if shadow_only { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        color,
    }
}

/// Build `PostUniformRaw` for an `outline` filter.
pub fn build_outline_uniform(logical_size: [f32; 2], f: &AppearanceFilter) -> PostUniformRaw {
    let radius = f.size.unwrap_or(1.0).round().clamp(1.0, 16.0);
    let flags = f.flags.unwrap_or(0);
    let color = parse_filter_rgba(f.color.as_ref(), [0.0, 0.0, 0.0, 1.0]);
    PostUniformRaw {
        logical_size,
        offset_xy: [0.0, 0.0],
        p0: [radius, flags as f32, 0.0, 0.0],
        p1: [0.0; 4],
        color,
    }
}

/// Compute the offset from viewport center (`logical_size * 0.5`) to an optional sprite-local
/// `filter_origin` (`group.pivot`). Plane masters pass `None` (`[0.0, 0.0]`), anchoring spatial
/// filters on viewport center; sprite/group filters pass `Some(group.pivot)`, anchoring spatial
/// filters on the sprite's own center instead of viewport center.
#[inline]
pub fn filter_origin_shift(
    logical_size: [f32; 2],
    filter_origin: Option<[f32; 2]>,
) -> [f32; 2] {
    match filter_origin {
        Some(origin) => [
            origin[0] - logical_size[0] * 0.5,
            origin[1] - logical_size[1] * 0.5,
        ],
        None => [0.0, 0.0],
    }
}

/// Build `PostUniformRaw` for `alpha` mask filter (`fs_alpha_mask`).
/// Pass `origin_shift` for `icon=` masks so sprite-local masks center on `group.pivot`,
/// and `[0.0, 0.0]` for viewport-aligned `render_source` masks.
pub fn build_alpha_mask_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    mask_size: [f32; 2],
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    let flags = f.flags.unwrap_or(0);
    let inverse = (flags & 1) != 0;
    let swap = (flags & 2) != 0;
    PostUniformRaw {
        logical_size,
        offset_xy: [
            origin_shift[0] + f.x.unwrap_or(0.0),
            origin_shift[1] + f.y.unwrap_or(0.0),
        ],
        p0: [
            if inverse { 1.0 } else { 0.0 },
            if swap { 1.0 } else { 0.0 },
            mask_size[0].max(1.0),
            mask_size[1].max(1.0),
        ],
        p1: [0.0; 4],
        color: [1.0; 4],
    }
}

/// Build `PostUniformRaw` for `rays` filter.
pub fn build_rays_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    is_plane: bool,
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    let color = parse_filter_rgba(f.color.as_ref(), [1.0, 1.0, 1.0, 1.0]);
    let flags = f.flags.unwrap_or(3);
    PostUniformRaw {
        logical_size,
        offset_xy: [
            origin_shift[0] + f.x.unwrap_or(0.0),
            origin_shift[1] + f.y.unwrap_or(0.0),
        ],
        p0: [
            f.size.unwrap_or(16.0).max(1.0),
            f.density.unwrap_or(10.0).max(1.0),
            match &f.threshold {
                Some(ThresholdValue::Num(n)) => n.clamp(0.0, 0.999),
                _ => 0.5,
            },
            f.offset.unwrap_or(0.0),
        ],
        p1: [
            flags as f32,
            f.factor.unwrap_or(0.0),
            if is_plane { 1.0 } else { 0.0 },
            0.0,
        ],
        color,
    }
}

/// Build `PostUniformRaw` for `wave` filter.
pub fn build_wave_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    PostUniformRaw {
        logical_size,
        offset_xy: origin_shift,
        p0: [
            f.x.unwrap_or(0.0),
            f.y.unwrap_or(0.0),
            f.size.unwrap_or(1.0),
            f.offset.unwrap_or(0.0),
        ],
        p1: [f.flags.unwrap_or(0) as f32, 0.0, 0.0, 0.0],
        color: [1.0; 4],
    }
}

/// Build `PostUniformRaw` for `ripple` filter.
pub fn build_ripple_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    PostUniformRaw {
        logical_size,
        offset_xy: [
            origin_shift[0] + f.x.unwrap_or(0.0),
            origin_shift[1] + f.y.unwrap_or(0.0),
        ],
        p0: [
            f.size.unwrap_or(1.0),
            f.repeat.unwrap_or(2.0).max(0.01),
            f.radius.unwrap_or(0.0),
            f.falloff.unwrap_or(1.0).max(0.0),
        ],
        p1: [f.flags.unwrap_or(0) as f32, 0.0, 0.0, 0.0],
        color: [1.0; 4],
    }
}

/// Build `PostUniformRaw` for `angular_blur` (0), `radial_blur` (1), or `motion_blur` (2).
/// `origin_shift` applies only to spatial-center modes (`angular_blur`, `radial_blur`);
/// `motion_blur` (`mode == 2`) uses `offset_xy` strictly as a velocity vector.
pub fn build_directional_blur_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    mode: u8,
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    let shift = if mode == 2 { [0.0, 0.0] } else { origin_shift };
    PostUniformRaw {
        logical_size,
        offset_xy: [
            shift[0] + f.x.unwrap_or(0.0),
            shift[1] + f.y.unwrap_or(0.0),
        ],
        p0: [f.size.unwrap_or(1.0), f32::from(mode), 0.0, 0.0],
        p1: [0.0; 4],
        color: [1.0; 4],
    }
}

/// Build `PostUniformRaw` for `displace` filter.
/// Pass `origin_shift` for `icon=` maps and `[0.0, 0.0]` for viewport-aligned `render_source`.
pub fn build_displace_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    mask_size: [f32; 2],
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    PostUniformRaw {
        logical_size,
        offset_xy: [
            origin_shift[0] + f.x.unwrap_or(0.0),
            origin_shift[1] + f.y.unwrap_or(0.0),
        ],
        p0: [
            f.size.unwrap_or(1.0),
            f.flags.unwrap_or(0) as f32,
            mask_size[0].max(1.0),
            mask_size[1].max(1.0),
        ],
        p1: [0.0; 4],
        color: [1.0; 4],
    }
}

/// Build `PostUniformRaw` for `layer` filter.
/// Pass `origin_shift` for `icon=` layers and `[0.0, 0.0]` for viewport-aligned `render_source`.
pub fn build_layer_filter_uniform(
    logical_size: [f32; 2],
    f: &AppearanceFilter,
    layer_size: [f32; 2],
    origin_shift: [f32; 2],
) -> PostUniformRaw {
    let tr = f.transform.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let inv = invert_linear_2x2(tr);
    let color = parse_filter_rgba(f.color.as_ref(), [1.0, 1.0, 1.0, 1.0]);
    let blend = f.blend_mode.unwrap_or(0);
    let underlay = (f.flags.unwrap_or(0) & 2) != 0;
    PostUniformRaw {
        logical_size,
        offset_xy: [
            origin_shift[0] + f.x.unwrap_or(0.0) + tr[2],
            origin_shift[1] + f.y.unwrap_or(0.0) + tr[5],
        ],
        p0: inv,
        p1: [
            layer_size[0].max(1.0),
            layer_size[1].max(1.0),
            f32::from(blend),
            if underlay { 1.0 } else { 0.0 },
        ],
        color,
    }
}

/// Build `PostUniformRaw` for `fs_transformed_relay`.
pub fn build_transformed_relay_uniform(
    logical_size: [f32; 2],
    offset_xy: [f32; 2],
    pivot: [f32; 2],
    transform: Option<Affine2D>,
    alpha: f32,
) -> PostUniformRaw {
    build_transformed_relay_uniform_aa(logical_size, offset_xy, pivot, transform, alpha, false)
}

/// Build `PostUniformRaw` for `fs_transformed_relay` with optional analytical pixel-art AA.
pub fn build_transformed_relay_uniform_aa(
    logical_size: [f32; 2],
    offset_xy: [f32; 2],
    pivot: [f32; 2],
    transform: Option<Affine2D>,
    alpha: f32,
    pixel_art_aa: bool,
) -> PostUniformRaw {
    let tr = transform.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let inv = invert_linear_2x2(tr);
    PostUniformRaw {
        logical_size,
        offset_xy: [offset_xy[0] + tr[2], offset_xy[1] + tr[5]],
        p0: inv,
        p1: [
            pivot[0],
            pivot[1],
            alpha.clamp(0.0, 1.0),
            if pixel_art_aa { 1.0 } else { 0.0 },
        ],
        color: [1.0; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaussian_kernel_weights_normalize_and_scale() {
        let k0 = compute_gaussian_kernel(0.0);
        assert_eq!(k0.radius, 0);
        assert_eq!(k0.total_weight, 1.0);

        let k4 = compute_gaussian_kernel(4.0);
        assert!(k4.radius >= 3 && k4.radius <= 32);
        assert!(k4.total_weight > 1.0);
        assert!(k4.ratio > 0.0 && k4.ratio < 1.0);
    }

    #[test]
    fn invert_linear_2x2_inverts_90_degree_rotation() {
        let rot90: Affine2D = [0.0, -1.0, 5.0, 1.0, 0.0, -3.0];
        let inv = invert_linear_2x2(rot90);
        assert!((inv[0] - 0.0).abs() < 1e-5);
        assert!((inv[1] - 1.0).abs() < 1e-5);
        assert!((inv[2] + 1.0).abs() < 1e-5);
        assert!((inv[3] - 0.0).abs() < 1e-5);
    }

    #[test]
    fn color_filter_uniform_preserves_color_space_code() {
        let f = AppearanceFilter {
            filter_type: Some("color".into()),
            color: Some(WireColor::Hex("#ff8040".into())),
            space: Some(2), // HSL
            ..Default::default()
        };
        let u = build_color_filter_uniform(&f).expect("valid color filter");
        assert!((u.params[0] - 2.0).abs() < 1e-5);
        assert!((u.cm0[0] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn spatial_filter_uniforms_anchor_on_sprite_origin_not_viewport_center() {
        let logical = [480.0, 480.0];
        let pivot = [80.0, 144.0];
        let shift = filter_origin_shift(logical, Some(pivot));
        assert_eq!(shift, [-160.0, -96.0]);
        assert_eq!(filter_origin_shift(logical, None), [0.0, 0.0]);

        let f_xy = AppearanceFilter {
            x: Some(4.0),
            y: Some(-6.0),
            size: Some(32.0),
            ..Default::default()
        };
        assert_eq!(
            build_rays_uniform(logical, &f_xy, false, shift).offset_xy,
            [-156.0, -102.0]
        );
        assert_eq!(
            build_alpha_mask_uniform(logical, &f_xy, [32.0, 32.0], shift).offset_xy,
            [-156.0, -102.0]
        );
        assert_eq!(
            build_alpha_mask_uniform(logical, &f_xy, logical, [0.0, 0.0]).offset_xy,
            [4.0, -6.0]
        );
        assert_eq!(
            build_displace_uniform(logical, &f_xy, [32.0, 32.0], shift).offset_xy,
            [-156.0, -102.0]
        );
        assert_eq!(
            build_layer_filter_uniform(logical, &f_xy, [32.0, 32.0], shift).offset_xy,
            [-156.0, -102.0]
        );
        assert_eq!(
            build_ripple_uniform(logical, &f_xy, shift).offset_xy,
            [-156.0, -102.0]
        );
        assert_eq!(
            build_wave_uniform(logical, &f_xy, shift).offset_xy,
            [-160.0, -96.0]
        );
        assert_eq!(
            build_directional_blur_uniform(logical, &f_xy, 0, shift).offset_xy,
            [-156.0, -102.0]
        );
        assert_eq!(
            build_directional_blur_uniform(logical, &f_xy, 1, shift).offset_xy,
            [-156.0, -102.0]
        );
        // motion_blur (mode 2) encodes velocity in offset_xy and MUST NOT add origin_shift!
        assert_eq!(
            build_directional_blur_uniform(logical, &f_xy, 2, shift).offset_xy,
            [4.0, -6.0]
        );
    }
}

#[test]
fn packed_bloom_threshold_preserves_leading_zeroes() {
    for (n, expected) in [
        (255., [0., 0., 1.]),
        (-65535., [0., 1., 1.]),
        (16711680., [1., 0., 0.]),
    ] {
        let f = AppearanceFilter {
            threshold: Some(ThresholdValue::Num(n)),
            ..Default::default()
        };
        assert_eq!(parse_bloom_threshold(&f), expected);
    }
}
