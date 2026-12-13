// DreamSeeker caches a rectangle within a z level, in zero-based coordinates.
#[derive(Debug, Eq, Hash, PartialEq)]
pub(super) struct GridWindow {
    pub origin: [u16; 3],
    pub size: [u16; 2],
}

pub(super) fn outer_size(radius: u16, margin: u16) -> u16 {
    radius
        .saturating_add(margin)
        .saturating_mul(2)
        .saturating_add(9)
}

impl GridWindow {
    pub fn new(world: [u16; 2], radius: [u16; 2], center: [u16; 3], margin: u16) -> Self {
        let size = [0, 1].map(|i| world[i].min(outer_size(radius[i], margin)));
        let [x, y] = [0, 1].map(|i| {
            center[i]
                .saturating_sub(1)
                .saturating_sub(size[i] / 2)
                .min(world[i] - size[i])
        });
        Self {
            origin: [x, y, center[2].saturating_sub(1)],
            size,
        }
    }

    pub fn index(&self, x: i32, y: i32) -> Option<u32> {
        let [dx, dy] = [
            x - 1 - i32::from(self.origin[0]),
            y - 1 - i32::from(self.origin[1]),
        ];
        if (0..i32::from(self.size[0])).contains(&dx) && (0..i32::from(self.size[1])).contains(&dy)
        {
            Some(dy as u32 * u32::from(self.size[0]) + dx as u32)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_large_map_turf_block() {
        // DD 516's 80x55 world, 7x7 view and captured type-97 header.
        let grid = GridWindow::new([80, 55], [3, 3], [39, 25, 1], 2);
        assert_eq!(grid.origin, [29, 15, 0]);
        assert_eq!(grid.size, [19, 19]);
        assert_eq!(grid.index(30, 16), Some(0));
        assert_eq!(grid.index(48, 34), Some(360));
        assert_eq!(grid.index(49, 34), None);
        assert_eq!(
            super::super::encode_turf_grid(19, 19, &[]),
            [0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 103]
        );
    }

    #[test]
    fn clamps_at_map_edges_and_preserves_level() {
        let grid = GridWindow::new([15, 240], [6, 7], [2, 239, 4], 2);
        assert_eq!(grid.origin, [0, 213, 3]);
        assert_eq!(grid.size, [15, 27]);
        assert_eq!(grid.index(15, 240), Some(404));
    }
}
