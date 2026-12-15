//! Order references are indices into the previous frame only. Compact poses
//! replace tile and step coordinates while preserving appearance pixel offsets.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OrderRun {
    Id(u64),
    /// Wire tuple [start, length].
    Range(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderError {
    InvalidRange {
        start: usize,
        len: usize,
        previous_len: usize,
    },
    TooLarge,
}

/// Limit expansion of repeated overlapping runs to 8 MiB of object IDs.
pub const MAX_ORDER_IDS: usize = 1 << 20;

pub fn expand_order_rle(previous: &[u64], runs: &[OrderRun]) -> Result<Vec<u64>, OrderError> {
    // Validate the complete stream before allocating or copying any output.
    let mut count = 0usize;
    for &run in runs {
        let len = match run {
            OrderRun::Id(_) => 1,
            OrderRun::Range(start, len) => {
                if len == 0 || len > previous.len().saturating_sub(start) {
                    return Err(OrderError::InvalidRange {
                        start,
                        len,
                        previous_len: previous.len(),
                    });
                }
                len
            }
        };
        count = count
            .checked_add(len)
            .filter(|&n| n <= MAX_ORDER_IDS)
            .ok_or(OrderError::TooLarge)?;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| OrderError::TooLarge)?;
    for &run in runs {
        match run {
            OrderRun::Id(id) => out.push(id),
            OrderRun::Range(start, len) => out.extend_from_slice(&previous[start..start + len]),
        }
    }
    Ok(out)
}

/// Missing runs select the legacy order. Explicit null reuses the previous order.
pub fn resolve_order(
    previous: &[u64],
    runs: Option<Option<&[OrderRun]>>,
    legacy: &[u64],
) -> Result<Vec<u64>, OrderError> {
    let source = match runs {
        Some(Some(runs)) => return expand_order_rle(previous, runs),
        Some(None) => previous,
        None => legacy,
    };
    if source.len() > MAX_ORDER_IDS {
        return Err(OrderError::TooLarge);
    }
    Ok(source.to_vec())
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "WirePose", into = "WirePose")]
pub struct PoseDelta {
    pub id: u64,
    pub x: i32,
    pub y: i32,
    pub sx: f32,
    pub sy: f32,
    pub dir: u8,
    pub glide: f32,
}

type WirePose = (u64, i32, i32, f32, f32, u8, f32);

impl From<WirePose> for PoseDelta {
    fn from((id, x, y, sx, sy, dir, glide): WirePose) -> Self {
        Self {
            id,
            x,
            y,
            sx,
            sy,
            dir,
            glide,
        }
    }
}

impl From<PoseDelta> for WirePose {
    fn from(p: PoseDelta) -> Self {
        (p.id, p.x, p.y, p.sx, p.sy, p.dir, p.glide)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub x: i32,
    pub y: i32,
    pub pixel_x: Option<f32>,
    pub pixel_y: Option<f32>,
    pub step: Option<[f32; 2]>,
    pub dir: u8,
    pub glide: Option<f32>,
}

/// Apply to the row selected by delta.id. A zero step or offset clears its field.
pub fn apply_pose_delta(previous: Pose, delta: PoseDelta) -> Pose {
    let [sx, sy] = previous.step.unwrap_or_default();
    let x = previous.pixel_x.unwrap_or_default() - sx + delta.sx;
    let y = previous.pixel_y.unwrap_or_default() - sy + delta.sy;
    Pose {
        x: delta.x,
        y: delta.y,
        pixel_x: (x != 0.0).then_some(x),
        pixel_y: (y != 0.0).then_some(y),
        step: (delta.sx != 0.0 || delta.sy != 0.0).then_some([delta.sx, delta.sy]),
        dir: delta.dir,
        glide: (delta.glide != 0.0).then_some(delta.glide),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_runs_reference_only_the_previous_frame() {
        let prev = [12, 30, 90];
        let runs: Vec<OrderRun> = serde_json::from_str("[[1,2],11,[0,2],90]").unwrap();
        assert_eq!(
            expand_order_rle(&prev, &runs).unwrap(),
            [30, 90, 11, 12, 30, 90]
        );
        assert_eq!(resolve_order(&prev, None, &[7]).unwrap(), [7]);
        assert_eq!(resolve_order(&prev, Some(None), &[7]).unwrap(), prev);
        assert!(resolve_order(&prev, Some(Some(&[])), &[7])
            .unwrap()
            .is_empty());
        assert_eq!(
            expand_order_rle(&[], &[OrderRun::Id(u64::MAX)]).unwrap(),
            [u64::MAX]
        );
    }

    #[test]
    fn invalid_order_ranges_never_overflow_or_amplify_unboundedly() {
        for (start, len) in [
            (0, 0),
            (0, 4),
            (1, 3),
            (3, 1),
            (usize::MAX, 2),
            (2, usize::MAX),
        ] {
            assert!(matches!(
                expand_order_rle(&[1, 2, 3], &[OrderRun::Range(start, len)]),
                Err(OrderError::InvalidRange { .. })
            ));
        }
        assert_eq!(
            expand_order_rle(&[0; 1024], &[OrderRun::Range(0, 1024); 1025]),
            Err(OrderError::TooLarge)
        );
        assert!(serde_json::from_str::<OrderRun>("[-1,1]").is_err());
        assert!(serde_json::from_str::<OrderRun>("[0,1.5]").is_err());
    }

    #[test]
    fn compact_pose_replaces_step_without_accumulating_pixel_drift() {
        let old = Pose {
            pixel_x: Some(7.),
            pixel_y: Some(-3.),
            step: Some([5., -3.]),
            ..Default::default()
        };
        let d: PoseDelta = serde_json::from_str("[9,11,2,-2,1.5,5,8]").unwrap();
        let p = apply_pose_delta(old, d);
        assert_eq!((p.x, p.y, p.dir, p.glide), (11, 2, 5, Some(8.)));
        assert_eq!((p.pixel_x, p.pixel_y), (None, Some(1.5)));
        assert_eq!(apply_pose_delta(p, d), p);
        let stopped = apply_pose_delta(
            p,
            PoseDelta {
                sx: 0.,
                sy: 0.,
                glide: 0.,
                ..d
            },
        );
        assert_eq!(
            (
                stopped.pixel_x,
                stopped.pixel_y,
                stopped.step,
                stopped.glide
            ),
            (Some(2.), None, None, None)
        );
    }
}
