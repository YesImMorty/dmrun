/// BYOND 2D affine matrix `[a, b, c, d, e, f]` where `x' = a*x + b*y + c`, `y' = d*x + e*y + f`.
pub type Affine2D = [f32; 6];

pub const AFFINE_IDENTITY: Affine2D = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// Apply `child`, then `parent`, matching `client/src/transform.ts`.
#[inline]
pub fn compose_transform(child: Affine2D, parent: Affine2D) -> Affine2D {
    let [a, b, c, d, e, f] = child;
    let [g, h, i, j, k, l] = parent;
    [
        g * a + h * d,
        g * b + h * e,
        g * c + h * f + i,
        j * a + k * d,
        j * b + k * e,
        j * c + k * f + l,
    ]
}

/// Map a canvas point (relative to sprite center, +Y up) back into source icon space.
#[inline]
pub fn inverse_point(m: Affine2D, x: f32, y: f32) -> Option<[f32; 2]> {
    let [a, b, c, d, e, f] = m;
    let det = a * e - b * d;
    if det.abs() < 1e-10 {
        return None;
    }
    let rx = x - c;
    let ry = y - f;
    Some([(e * rx - b * ry) / det, (a * ry - d * rx) / det])
}
