pub type Affine2D = [f32; 6];
pub use dmrun_client_core::{AFFINE_IDENTITY, compose_affine as compose_transform};

/// Map a canvas point (relative to sprite center, +Y up) back into source icon space.
#[inline]
pub fn inverse_point(m: Affine2D, x: f32, y: f32) -> Option<[f32; 2]> {
    dmrun_client_core::scene_math::Transform2D(m).inverse_point(x, y)
}
