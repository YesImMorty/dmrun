use std::ops::{Add, Div, Mul, Sub};

/// Standard BYOND tile size in logical world pixels.
pub const TILE_LOGICAL: LogicalPx = LogicalPx(32.0);

/// Display scale factor (`physical_pixels / logical_pixels`), always clamped `>= 0.5`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct DpiScale(f32);

impl DpiScale {
    pub const ONE: Self = Self(1.0);

    pub fn new(scale: f32) -> Self {
        Self(if scale.is_finite() && scale >= 0.5 {
            scale
        } else {
            1.0
        })
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// Logical CSS/world pixel coordinate.
///
/// Strong newtype preventing accidental mixing with `PhysicalPx` (Bug 1 invariant:
/// GPU shaders such as 2D DDA Fog-of-War MUST receive explicit `LogicalVec2` dimensions,
/// never raw backing texture `PhysicalPx` dimensions!).
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct LogicalPx(pub f32);

/// Physical framebuffer / backing texture pixel coordinate.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct PhysicalPx(pub f32);

impl LogicalPx {
    #[inline]
    pub fn to_physical(self, scale: DpiScale) -> PhysicalPx {
        PhysicalPx(self.0 * scale.get())
    }

    #[inline]
    pub fn get(self) -> f32 {
        self.0
    }
}

impl PhysicalPx {
    #[inline]
    pub fn to_logical(self, scale: DpiScale) -> LogicalPx {
        LogicalPx(self.0 / scale.get())
    }

    #[inline]
    pub fn get(self) -> f32 {
        self.0
    }

    #[inline]
    pub fn round_u32(self) -> u32 {
        self.0.round().max(1.0) as u32
    }
}

impl Add for LogicalPx {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for LogicalPx {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Mul<f32> for LogicalPx {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self(self.0 * rhs)
    }
}

impl Div<f32> for LogicalPx {
    type Output = Self;
    fn div(self, rhs: f32) -> Self {
        Self(self.0 / rhs)
    }
}

impl Add for PhysicalPx {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for PhysicalPx {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Mul<f32> for PhysicalPx {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self(self.0 * rhs)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LogicalVec2 {
    pub x: LogicalPx,
    pub y: LogicalPx,
}

impl LogicalVec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            x: LogicalPx(x),
            y: LogicalPx(y),
        }
    }

    #[inline]
    pub fn to_physical(self, scale: DpiScale) -> PhysicalVec2 {
        PhysicalVec2 {
            x: self.x.to_physical(scale),
            y: self.y.to_physical(scale),
        }
    }

    #[inline]
    pub fn raw(self) -> [f32; 2] {
        [self.x.0, self.y.0]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhysicalVec2 {
    pub x: PhysicalPx,
    pub y: PhysicalPx,
}

impl PhysicalVec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            x: PhysicalPx(x),
            y: PhysicalPx(y),
        }
    }

    #[inline]
    pub fn to_logical(self, scale: DpiScale) -> LogicalVec2 {
        LogicalVec2 {
            x: self.x.to_logical(scale),
            y: self.y.to_logical(scale),
        }
    }

    #[inline]
    pub fn dimensions_u32(self) -> (u32, u32) {
        (self.x.round_u32(), self.y.round_u32())
    }

    #[inline]
    pub fn raw(self) -> [f32; 2] {
        [self.x.0, self.y.0]
    }
}
