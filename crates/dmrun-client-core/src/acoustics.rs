//! Allocation-free per-cue acoustics over predecoded 2D sight and vacuum masks.

use crate::grid::BitGrid;
use serde::{Deserialize, Serialize};

pub const CLEAR_LOWPASS_HZ: f32 = 22_000.0;
pub const SINGLE_WALL_LOWPASS_HZ: f32 = 900.0;
pub const DOUBLE_WALL_LOWPASS_HZ: f32 = 480.0;
pub const HEAVY_WALL_LOWPASS_HZ: f32 = 260.0;
pub const VACUUM_LOWPASS_HZ: f32 = 350.0;

#[derive(Debug, Default, Clone)]
pub struct AcousticGrid {
    opaque: BitGrid,
    vacuum: BitGrid,
}

impl AcousticGrid {
    pub fn new(cx: i32, cy: i32, rx: i32, ry: i32) -> Self {
        Self::from_masks(cx, cy, rx, ry, None, None, None)
    }

    /// Vacuum/open-space flags have the same bottom-up hex layout as sight.
    pub fn from_masks(
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        sight_turf_opaque: Option<&str>,
        sight_opaque: Option<&str>,
        vacuum: Option<&str>,
    ) -> Self {
        Self {
            opaque: BitGrid::new(cx, cy, rx, ry, sight_turf_opaque, sight_opaque),
            vacuum: BitGrid::new(cx, cy, rx, ry, vacuum, None),
        }
    }

    pub fn set_opaque(&mut self, x: i32, y: i32, value: bool) {
        self.opaque.set(x, y, value);
    }
    pub fn set_vacuum(&mut self, x: i32, y: i32, value: bool) {
        self.vacuum.set(x, y, value);
    }
    pub fn is_opaque(&self, x: i32, y: i32) -> bool {
        self.opaque.get(x, y).unwrap_or(false)
    }
    pub fn is_vacuum(&self, x: i32, y: i32) -> bool {
        self.vacuum.get(x, y).unwrap_or(false)
    }

    /// Center-to-center DDA. Cross multiply boundary times (odd half-steps)
    /// to hit exact corners symmetrically, including shallow slopes. Native
    /// bounds the traversal to 128 crossings for distant/off-map emitters.
    pub fn raycast_occlusion(&self, lx: i32, ly: i32, sx: i32, sy: i32) -> (u32, bool) {
        let mut vacuum = self.is_vacuum(lx, ly) || self.is_vacuum(sx, sy);
        let mut walls = 0;
        let (dx, dy) = (u64::from(sx.abs_diff(lx)), u64::from(sy.abs_diff(ly)));
        let (step_x, step_y) = (sx.cmp(&lx) as i32, sy.cmp(&ly) as i32);
        let (mut tx, mut ty) = (dy, dx);
        let (mut x, mut y) = (lx, ly);
        for _ in 0..128 {
            if (x, y) == (sx, sy) {
                break;
            }
            let cross_x = tx <= ty;
            let cross_y = ty <= tx;
            if cross_x && cross_y && self.is_opaque(x + step_x, y) && self.is_opaque(x, y + step_y)
            {
                walls += 1;
            }
            if cross_x {
                x += step_x;
                tx += 2 * dy;
            }
            if cross_y {
                y += step_y;
                ty += 2 * dx;
            }
            if (x, y) == (sx, sy) {
                break;
            }
            walls += u32::from(self.is_opaque(x, y));
            vacuum |= self.is_vacuum(x, y);
        }
        (walls, vacuum)
    }

    fn enclosure(&self, listener: (i32, i32), emitter: (i32, i32)) -> f32 {
        let (mut walls, mut samples) = (0u32, 0u32);
        for (x, y) in [listener, emitter] {
            for dy in -2..=2 {
                for dx in -2..=2 {
                    if (dx, dy) == (0, 0) {
                        continue;
                    }
                    let (Some(x), Some(y)) = (x.checked_add(dx), y.checked_add(dy)) else {
                        continue;
                    };
                    if let Some(wall) = self.opaque.get(x, y) {
                        samples += 1;
                        walls += u32::from(wall);
                    }
                }
            }
        }
        if samples == 0 {
            0.25
        } else {
            (walls as f32 / samples as f32 * 2.4).min(1.0)
        }
    }
}

#[derive(Debug, Copy, Clone, Deserialize)]
#[serde(default)]
pub struct AcousticSettings {
    pub occlusion_strength: f32,
    pub reverb_amount: f32,
}

impl Default for AcousticSettings {
    fn default() -> Self {
        Self {
            occlusion_strength: 1.0,
            reverb_amount: 0.35,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SpatialAcoustics {
    pub lowpass_cutoff_hz: f32,
    /// Includes distance, wall and vacuum attenuation.
    pub occlusion_gain: f32,
    pub reverb_mix: f32,
    pub pan_l: f32,
    pub pan_r: f32,
    pub wall_hits: u32,
}

pub fn compute_spatial_acoustics(
    grid: &AcousticGrid,
    listener: (i32, i32),
    emitter: (i32, i32),
    falloff: f32,
) -> SpatialAcoustics {
    compute_with_settings(
        grid,
        listener,
        emitter,
        falloff,
        AcousticSettings::default(),
    )
}

pub fn compute_with_settings(
    grid: &AcousticGrid,
    listener: (i32, i32),
    emitter: (i32, i32),
    falloff: f32,
    settings: AcousticSettings,
) -> SpatialAcoustics {
    let (lx, ly) = listener;
    let (sx, sy) = emitter;
    let dx = (i64::from(sx) - i64::from(lx)) as f32;
    let dy = (i64::from(sy) - i64::from(ly)) as f32;
    let dist = dx.hypot(dy);
    let pan = (dx / (dist + 1.5)).clamp(-1.0, 1.0);
    let (pan_r, pan_l) = ((pan + 1.0) * std::f32::consts::FRAC_PI_4).sin_cos();
    let (wall_hits, vacuum) = grid.raycast_occlusion(lx, ly, sx, sy);
    let falloff = if falloff > 0.0 { falloff } else { 1.0 };
    let dist_gain = (1.0 / (1.0 + (dist / (3.0 * falloff)).powf(1.35))).clamp(0.04, 1.0);
    let strength = settings.occlusion_strength.clamp(0.0, 1.0);
    let target = match wall_hits {
        0 => CLEAR_LOWPASS_HZ,
        1 => SINGLE_WALL_LOWPASS_HZ,
        2 => DOUBLE_WALL_LOWPASS_HZ,
        _ => HEAVY_WALL_LOWPASS_HZ,
    };
    let mut cutoff = if wall_hits == 0 || strength == 1.0 {
        target
    } else {
        (CLEAR_LOWPASS_HZ.ln() * (1.0 - strength) + target.ln() * strength).exp()
    };
    let raw_gain = 0.42_f32.powi(wall_hits.min(6) as i32);
    let wall_gain = (1.0 - strength * (1.0 - raw_gain)).clamp(0.05, 1.0);
    let mut gain = dist_gain * wall_gain;
    let reverb_mix = if vacuum {
        let attenuation = if dist <= 1.5 { 0.18 } else { 0.04 };
        gain *= 1.0 - strength * (1.0 - attenuation);
        cutoff = cutoff.min(VACUUM_LOWPASS_HZ);
        0.0
    } else {
        settings.reverb_amount.clamp(0.0, 1.0)
            * (0.08 + 0.34 * (dist / 10.0).min(1.0))
            * (0.45 + 0.55 * grid.enclosure(listener, emitter))
    };
    SpatialAcoustics {
        lowpass_cutoff_hz: cutoff,
        occlusion_gain: gain,
        reverb_mix,
        // Native uses unity gain at center (constant total power of two).
        pan_l: pan_l.max(0.0) * std::f32::consts::SQRT_2,
        pan_r: pan_r.max(0.0) * std::f32::consts::SQRT_2,
        wall_hits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_vertical_endpoint_and_corner_hits() {
        let mut g = AcousticGrid::new(0, 0, 4, 4);
        for (x, y) in [(0, 0), (1, 0), (0, 1), (2, 2)] {
            g.set_opaque(x, y, true);
        }
        assert_eq!(g.raycast_occlusion(0, 0, 2, 0), (1, false));
        assert_eq!(g.raycast_occlusion(0, 2, 0, 0), (1, false));
        assert_eq!(g.raycast_occlusion(0, 0, 2, 2), (1, false));
        assert_eq!(g.raycast_occlusion(2, 2, 0, 0), (1, false));
        g.set_opaque(1, 0, false);
        assert_eq!(g.raycast_occlusion(0, 0, 2, 2), (0, false));
        assert_eq!(g.raycast_occlusion(0, 0, 0, 0), (0, false));
    }

    #[test]
    fn asymmetric_slope_dda_is_reversible() {
        let mut g = AcousticGrid::new(0, 0, 9, 9);
        for x in -9..=9 {
            for y in -9..=9 {
                g.set_opaque(x, y, (3 * x + y) % 5 == 1);
                g.set_vacuum(x, y, (x + 2 * y) % 7 == 3);
            }
        }
        for x in -9..=9 {
            for y in -9..=9 {
                assert_eq!(
                    g.raycast_occlusion(-4, 1, x, y),
                    g.raycast_occlusion(x, y, -4, 1)
                );
            }
        }
    }

    #[test]
    fn smoke_fallback_vacuum_and_enclosure() {
        let mut g = AcousticGrid::from_masks(0, 0, 1, 1, Some("000"), Some("010"), None);
        let sample = |grid: &AcousticGrid| compute_spatial_acoustics(grid, (-1, 0), (1, 0), 1.);
        let clear = sample(&g);
        assert_eq!(clear.wall_hits, 0);
        for x in -1..=1 {
            for y in [-1, 1] {
                g.set_opaque(x, y, true);
            }
        }
        assert!(sample(&g).reverb_mix > clear.reverb_mix);
        let legacy = AcousticGrid::from_masks(0, 0, 1, 1, None, Some("010"), Some("010"));
        let vacuum = sample(&legacy);
        assert_eq!(vacuum.wall_hits, 1);
        assert_eq!(vacuum.reverb_mix, 0.);
        assert_eq!(vacuum.lowpass_cutoff_hz, VACUUM_LOWPASS_HZ);
        assert!(vacuum.occlusion_gain < clear.occlusion_gain * 0.04);
        g.set_vacuum(1, 0, true);
        assert_eq!(g.raycast_occlusion(1, 0, 1, 0), (0, true));
        assert_eq!(g.raycast_occlusion(0, 0, 1, 0), (0, true));
    }

    #[test]
    fn walls_muffle_distance_attenuates_and_power_is_constant() {
        let mut g = AcousticGrid::new(0, 0, 5, 5);
        let sample = |grid: &AcousticGrid, x, falloff| {
            compute_spatial_acoustics(grid, (0, 0), (x, 0), falloff)
        };
        let left = sample(&g, -4, 1.);
        let right = sample(&g, 4, 1.);
        assert!((left.pan_l - right.pan_r).abs() < 1e-6);
        assert!(left.pan_l > left.pan_r);
        assert!(sample(&g, 4, 2.).occlusion_gain > right.occlusion_gain);
        for x in -5..=5 {
            let p = sample(&g, x, 0.);
            assert!((p.pan_l * p.pan_l + p.pan_r * p.pan_r - 2.).abs() < 1e-6);
        }
        let mut gain = right.occlusion_gain;
        for (x, hz) in [(1, 900.), (2, 480.), (3, 260.)] {
            g.set_opaque(x, 0, true);
            let p = sample(&g, 4, 1.);
            assert_eq!(p.lowpass_cutoff_hz, hz);
            assert!(p.occlusion_gain < gain);
            gain = p.occlusion_gain;
        }
    }

    #[test]
    fn off_map_cues_are_bounded() {
        let g = AcousticGrid::default();
        let p = compute_spatial_acoustics(&g, (i32::MIN, i32::MAX), (i32::MAX, i32::MIN), 0.);
        assert_eq!(p.wall_hits, 0);
        assert_eq!(p.occlusion_gain, 0.04);
        assert!(p.pan_l.is_finite());
    }
}
