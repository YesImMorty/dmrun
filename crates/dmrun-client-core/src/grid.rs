//! Bottom-up, least-significant-bit first sight masks shared by the three grid consumers.

/// Bound allocation even for untrusted view dimensions (4 MiB RGBA8).
const MAX_CELLS: usize = 1 << 20;

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Layout {
    pub cols: usize,
    pub rows: usize,
}

impl Layout {
    pub fn new(rx: i32, ry: i32) -> Option<Self> {
        let diameter = |r| usize::try_from(r).ok()?.checked_mul(2)?.checked_add(1);
        let cols = diameter(rx)?;
        let rows = diameter(ry)?;
        (cols.checked_mul(rows)? <= MAX_CELLS).then_some(Self { cols, rows })
    }

    pub fn len(self) -> usize {
        self.cols * self.rows
    }

    pub fn mask(self, hex: Option<&str>) -> Option<&[u8]> {
        hex.filter(|s| s.len() == self.len().div_ceil(4))
            .map(str::as_bytes)
    }

    pub fn index(self, center: (i32, i32), x: i32, y: i32) -> Option<usize> {
        let col = i64::from(x) - i64::from(center.0) + (self.cols / 2) as i64;
        let row = i64::from(y) - i64::from(center.1) + (self.rows / 2) as i64;
        if !(0..self.cols as i64).contains(&col) || !(0..self.rows as i64).contains(&row) {
            return None;
        }
        Some(row as usize * self.cols + col as usize)
    }
}

pub(crate) fn bit(bytes: &[u8], index: usize) -> bool {
    let Some(&byte) = bytes.get(index / 4) else {
        return false;
    };
    let nibble = match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0,
    };
    nibble & (1 << (index % 4)) != 0
}

#[derive(Debug, Default, Clone)]
pub(crate) struct BitGrid {
    layout: Layout,
    center: (i32, i32),
    bits: Vec<u8>,
}

impl BitGrid {
    pub fn new(
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        mask: Option<&str>,
        fallback: Option<&str>,
    ) -> Self {
        let layout = Layout::new(rx, ry).unwrap_or_default();
        let mut grid = Self {
            layout,
            center: (cx, cy),
            bits: vec![0; layout.len().div_ceil(8)],
        };
        if let Some(bytes) = layout.mask(mask).or_else(|| layout.mask(fallback)) {
            for i in 0..layout.len() {
                if bit(bytes, i) {
                    grid.bits[i / 8] |= 1 << (i % 8);
                }
            }
        }
        grid
    }

    pub fn get(&self, x: i32, y: i32) -> Option<bool> {
        let i = self.layout.index(self.center, x, y)?;
        Some(self.bits[i / 8] & (1 << (i % 8)) != 0)
    }

    pub fn set(&mut self, x: i32, y: i32, value: bool) {
        if let Some(i) = self.layout.index(self.center, x, y) {
            let mask = 1 << (i % 8);
            if value {
                self.bits[i / 8] |= mask
            } else {
                self.bits[i / 8] &= !mask
            }
        }
    }

    pub fn count(&self) -> usize {
        self.bits.iter().map(|b| b.count_ones() as usize).sum()
    }
}
