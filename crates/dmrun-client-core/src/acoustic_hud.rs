//! Coarse directional hints for sounds the listener can already hear.
//! The caller controls presentation (including skipping cues in Off mode).

use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_PI_4;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcousticHudMode {
    #[default]
    Off,
    Minimal,
    Accessibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcousticCategory {
    Footstep,
    Machinery,
    Alarm,
    Impact,
    Speech,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AcousticPulse {
    /// Clockwise from north (0) through northwest (7).
    pub sector: u8,
    pub intensity: u8,
    /// Higher values indicate a wider, softer arc.
    pub diffusion: u8,
    pub category: AcousticCategory,
    pub started_ms: u64,
    pub duration_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ActiveAcousticArc {
    pub sector: u8,
    pub intensity: u8,
    pub diffusion: u8,
    pub category: AcousticCategory,
    /// Unit fade envelope, independent of intensity.
    pub alpha: f32,
}

#[derive(Debug, Default, Clone)]
pub struct AcousticHudState {
    sectors: [Option<AcousticPulse>; 8],
}

impl AcousticHudState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.sectors.fill(None);
    }

    /// Use listener-relative world axes (+x east, +y north), final audible
    /// gain and a monotonic clock. UI and music must set bus_eligible to false.
    #[allow(clippy::too_many_arguments)]
    pub fn push_spatial(
        &mut self,
        dx: f32,
        dy: f32,
        gain: f32,
        wall_hits: u8,
        vacuum: bool,
        bus_eligible: bool,
        category: AcousticCategory,
        now_ms: u64,
    ) -> Option<AcousticPulse> {
        if !bus_eligible
            || !gain.is_finite()
            || gain < 0.03
            || !dx.is_finite()
            || !dy.is_finite()
            || (dx == 0.0 && dy == 0.0)
        {
            return None;
        }

        let sector = ((dx.atan2(dy) / FRAC_PI_4).round() as i32).rem_euclid(8) as u8;
        let slot = &mut self.sectors[sector as usize];
        let intensity = (gain.min(1.0) * 255.0).round() as u8;
        // Reserve the last 63 levels for vacuum even through many walls.
        let diffusion = wall_hits.min(6) * 32 + u8::from(vacuum) * 63;
        let mut pulse = AcousticPulse {
            sector,
            intensity,
            diffusion,
            category,
            started_ms: now_ms,
            duration_ms: 350 + 550 * u32::from(intensity) / 255,
        };
        if let Some(previous) = *slot {
            let elapsed = now_ms.checked_sub(previous.started_ms)?;
            if elapsed <= 100 && previous.intensity > intensity {
                pulse = AcousticPulse {
                    started_ms: now_ms,
                    ..previous
                };
            }
        }
        *slot = Some(pulse);
        Some(pulse)
    }

    /// Sample in sector order. Expired slots are reused on the next push.
    pub fn active_pulses(&self, now_ms: u64) -> Vec<ActiveAcousticArc> {
        self.sectors
            .iter()
            .flatten()
            .filter_map(|p| {
                let age = now_ms.checked_sub(p.started_ms)?;
                if age >= u64::from(p.duration_ms) {
                    return None;
                }
                let remaining = 1.0 - age as f32 / p.duration_ms as f32;
                Some(ActiveAcousticArc {
                    sector: p.sector,
                    intensity: p.intensity,
                    diffusion: p.diffusion,
                    category: p.category,
                    alpha: remaining * remaining * (3.0 - 2.0 * remaining),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AcousticCategory::*;

    const DIRECTIONS: [(f32, f32); 8] = [
        (0., 1.),
        (1., 1.),
        (1., 0.),
        (1., -1.),
        (0., -1.),
        (-1., -1.),
        (-1., 0.),
        (-1., 1.),
    ];

    #[test]
    fn sectors_run_clockwise_and_round_to_nearest() {
        let mut hud = AcousticHudState::new();
        for (i, (x, y)) in DIRECTIONS.into_iter().enumerate() {
            let p = hud
                .push_spatial(x, y, 0.5, 0, false, true, Alarm, 0)
                .unwrap();
            assert_eq!(p.sector as usize, i);
        }
        for (x, expected) in [(-0.42, 7), (-0.41, 0), (0.41, 0), (0.42, 1)] {
            let p = hud
                .push_spatial(x, 1., 0.5, 0, false, true, Alarm, 1)
                .unwrap();
            assert_eq!(p.sector, expected);
        }
    }

    #[test]
    fn merge_refreshes_the_strongest_cue_through_100_ms() {
        let mut hud = AcousticHudState::new();
        let mut push = |gain, time, category| {
            hud.push_spatial(1., 0., gain, 0, false, true, category, time)
                .unwrap()
        };
        let strong = push(1., 0, Alarm);
        let merged = push(0.1, 100, Footstep);
        assert_eq!(
            merged,
            AcousticPulse {
                started_ms: 100,
                ..strong
            }
        );
        let fresh = push(0.1, 201, Footstep);
        assert!(fresh.intensity < merged.intensity);
        assert_eq!(fresh.category, Footstep);
        assert_eq!(push(1., 202, Alarm).intensity, 255);
        assert_eq!(hud.active_pulses(202).len(), 1);
    }

    #[test]
    fn smooth_fade_expires_at_duration() {
        let mut hud = AcousticHudState::new();
        for gain in [0.03, 0.5, 1.] {
            let p = hud
                .push_spatial(0., 1., gain, 0, false, true, Speech, 0)
                .unwrap();
            assert!((350..=900).contains(&p.duration_ms));
            let end = u64::from(p.duration_ms);
            assert_eq!(hud.active_pulses(0)[0].alpha, 1.);
            let mut prev = 1.;
            for ms in 1..end {
                let alpha = hud.active_pulses(ms)[0].alpha;
                assert!(alpha > 0. && alpha < prev);
                prev = alpha;
            }
            assert!(hud.active_pulses(end).is_empty());
            hud.reset();
        }
    }

    #[test]
    fn walls_and_vacuum_widen_arcs_without_overflow() {
        let mut hud = AcousticHudState::new();
        let mut width = |walls, vacuum| {
            hud.push_spatial(1., 1., 1., walls, vacuum, true, Machinery, 0)
                .unwrap()
                .diffusion
        };
        assert!(width(1, false) > width(0, false));
        for n in 1..=u8::MAX {
            assert!(width(n, false) >= width(n - 1, false));
            assert!(width(n, true) > width(n, false));
        }
    }

    #[test]
    fn flood_stays_bounded_and_reset_clears_all_sectors() {
        let mut hud = AcousticHudState::new();
        for i in 0..1000 {
            let (x, y) = DIRECTIONS[i % 8];
            hud.push_spatial(x, y, 1., 0, false, true, Impact, i as u64);
        }
        let arcs = hud.active_pulses(999);
        assert_eq!(arcs.len(), 8);
        for (i, arc) in arcs.iter().enumerate() {
            assert_eq!(arc.sector as usize, i);
        }
        hud.reset();
        assert!(hud.active_pulses(999).is_empty());
    }

    #[test]
    fn suppressed_cues_leave_no_hints() {
        let mut hud = AcousticHudState::new();
        for (x, y, gain, eligible) in [
            (1., 1., 1., false), // UI and music
            (0., 0., 1., true),
            (1., 1., 0., true),
            (1., 1., 0.029, true),
            (1., 1., f32::NAN, true),
            (f32::INFINITY, 1., 1., true),
        ] {
            assert!(hud
                .push_spatial(x, y, gain, 0, false, eligible, Other, 0)
                .is_none());
        }
        assert!(hud.active_pulses(0).is_empty());
    }
}
