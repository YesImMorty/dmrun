//! Pixel magnifier geometry in viewport pixels, with the origin at top left.

use serde::{Deserialize, Serialize};

const GAP: f32 = 24.0;
const MIN_SIZE: u32 = 128;
const MAX_SIZE: u32 = 224;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensConfig {
    pub enabled: bool,
    pub zoom: u8,
    pub size_px: u32,
}

impl Default for LensConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            zoom: 3,
            size_px: 160,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LensLayout {
    pub lens_x: f32,
    pub lens_y: f32,
    pub lens_size: f32,
    pub src_x: f32,
    pub src_y: f32,
    pub src_size: f32,
    /// Normalized cursor position in the clamped source rectangle.
    pub cursor_u: f32,
    pub cursor_v: f32,
}

/// Prefer the upper right, flipping independently on each axis. Only one
/// axis needs the full gap to keep the cursor clear. Hide the lens when
/// even the minimum size cannot fit. Use nearest filtering on the source
/// rectangle, retaining fractional edges so 160 pixels can scale at exactly 3x.
pub fn compute_lens_layout(
    cursor_x: f32,
    cursor_y: f32,
    viewport_w: f32,
    viewport_h: f32,
    cfg: LensConfig,
) -> Option<LensLayout> {
    if !cfg.enabled
        || !viewport_w.is_finite()
        || !viewport_h.is_finite()
        || !(0.0..=viewport_w).contains(&cursor_x)
        || !(0.0..=viewport_h).contains(&cursor_y)
    {
        return None;
    }

    let clearance = cursor_x
        .max(viewport_w - cursor_x)
        .max(cursor_y)
        .max(viewport_h - cursor_y);
    let lens_size = (cfg.size_px.clamp(MIN_SIZE, MAX_SIZE) as f32)
        .min(viewport_w)
        .min(viewport_h)
        .min(clearance - GAP)
        .floor();
    if lens_size < MIN_SIZE as f32 {
        return None;
    }

    let src_size = lens_size / f32::from(cfg.zoom.clamp(2, 4));
    let axis = |cursor: f32, extent: f32, prefer_after: bool| {
        let before = cursor - GAP - lens_size;
        let after = cursor + GAP;
        let limit = extent - lens_size;
        let origin = if (prefer_after && after <= limit) || before < 0.0 {
            after.min(limit)
        } else {
            before
        };
        let src = (cursor - src_size * 0.5).clamp(0.0, extent - src_size);
        let uv = ((cursor - src) / src_size).clamp(0.0, 1.0);
        (origin, src, uv)
    };
    let (lens_x, src_x, cursor_u) = axis(cursor_x, viewport_w, true);
    let (lens_y, src_y, cursor_v) = axis(cursor_y, viewport_h, false);
    Some(LensLayout {
        lens_x,
        lens_y,
        lens_size,
        src_x,
        src_y,
        src_size,
        cursor_u,
        cursor_v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> LensConfig {
        LensConfig {
            enabled: true,
            ..LensConfig::default()
        }
    }

    #[test]
    fn centered_cursor_gets_upper_right_lens_at_exact_zoom() {
        let l = compute_lens_layout(400., 300., 800., 600., enabled()).unwrap();
        assert_eq!((l.lens_x, l.lens_y, l.lens_size), (424., 116., 160.));
        assert_eq!(l.src_size * 3., l.lens_size);
        assert!((l.cursor_u - 0.5).abs() < 1e-6);
        assert!((l.cursor_v - 0.5).abs() < 1e-6);
    }

    #[test]
    fn all_corners_flip_and_keep_the_cursor_in_the_source() {
        for (x, y, lx, ly) in [
            (0., 0., 24., 24.),
            (800., 0., 616., 24.),
            (0., 600., 24., 416.),
            (800., 600., 616., 416.),
        ] {
            let l = compute_lens_layout(x, y, 800., 600., enabled()).unwrap();
            assert_eq!((l.lens_x, l.lens_y), (lx, ly));
            assert!((l.cursor_u - x / 800.).abs() < 1e-6);
            assert!((l.cursor_v - y / 600.).abs() < 1e-6);
            assert_eq!(l.src_x + l.cursor_u * l.src_size, x);
            assert_eq!(l.src_y + l.cursor_v * l.src_size, y);
        }
    }

    #[test]
    fn disabled_invalid_and_tiny_viewports_hide_lens() {
        assert!(compute_lens_layout(1., 1., 800., 600., LensConfig::default()).is_none());
        for (x, w) in [
            (0., 0.),
            (32., 64.),
            (100., 200.),
            (-1., 800.),
            (f32::NAN, 800.),
            (1., f32::INFINITY),
        ] {
            assert!(compute_lens_layout(x, x, w, w, enabled()).is_none());
        }
        let l = compute_lens_layout(0., 0., 152., 128., enabled()).unwrap();
        assert_eq!(l.lens_size, 128.);
    }

    #[test]
    fn clamps_settings_and_never_covers_cursor_or_clips() {
        for (zoom, size_px, expected_zoom, expected_size) in
            [(0, 0, 2., 128_f32), (5, 300, 4., 224.)]
        {
            let cfg = LensConfig {
                enabled: true,
                zoom,
                size_px,
            };
            for (w, h) in [(800., 160.), (160., 800.), (800., 600.)] {
                for i in 0..=20 {
                    for j in 0..=20 {
                        let (x, y) = (w * i as f32 / 20., h * j as f32 / 20.);
                        let l = compute_lens_layout(x, y, w, h, cfg).unwrap();
                        let size = l.lens_size;
                        assert_eq!(size, expected_size.min(w).min(h));
                        assert_eq!(size, l.src_size * expected_zoom);
                        assert!(l.lens_x >= 0. && l.lens_x + size <= w);
                        assert!(l.lens_y >= 0. && l.lens_y + size <= h);
                        assert!(l.src_x >= 0. && l.src_x + l.src_size <= w);
                        assert!(l.src_y >= 0. && l.src_y + l.src_size <= h);
                        assert!(
                            x + GAP <= l.lens_x
                                || y + GAP <= l.lens_y
                                || x >= l.lens_x + size + GAP
                                || y >= l.lens_y + size + GAP
                        );
                    }
                }
            }
        }
    }
}
