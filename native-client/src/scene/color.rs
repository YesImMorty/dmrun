use crate::protocol::{WireColor, WireColorEntry};

/// Row-major BYOND 4×5 color matrix (4 input rows × 4 output channels + 1 constant row).
pub type ColorMatrix = [f32; 20];

pub const COLOR_IDENTITY: ColorMatrix = [
    1.0, 0.0, 0.0, 0.0, // R row
    0.0, 1.0, 0.0, 0.0, // G row
    0.0, 0.0, 1.0, 0.0, // B row
    0.0, 0.0, 0.0, 1.0, // A row
    0.0, 0.0, 0.0, 0.0, // Constant offset row
];

pub fn parse_hex_color(value: &str) -> Option<Vec<f32>> {
    let raw = value.strip_prefix('#').unwrap_or(value);
    if !matches!(raw.len(), 3 | 4 | 6 | 8) || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let expanded: String = if raw.len() <= 4 {
        raw.chars().flat_map(|c| [c, c]).collect()
    } else {
        raw.to_string()
    };
    let mut out = Vec::with_capacity(expanded.len() / 2);
    for pair in expanded.as_bytes().chunks_exact(2) {
        let s = std::str::from_utf8(pair).ok()?;
        let byte = u8::from_str_radix(s, 16).ok()?;
        out.push(f32::from(byte) / 255.0);
    }
    Some(out)
}

pub fn parse_color(color: &WireColor) -> Option<ColorMatrix> {
    match color {
        WireColor::Hex(s) => {
            let rgba = parse_hex_color(s)?;
            let mut m = COLOR_IDENTITY;
            for (i, &c) in rgba.iter().take(4).enumerate() {
                m[i * 4 + i] = c;
            }
            Some(m)
        }
        WireColor::Matrix(entries) => {
            let mut m = COLOR_IDENTITY;
            if entries.iter().all(|e| matches!(e, WireColorEntry::Num(_))) {
                let nums: Vec<f32> = entries
                    .iter()
                    .map(|e| match e {
                        WireColorEntry::Num(v) => *v,
                        _ => 0.0,
                    })
                    .collect();
                match nums.len() {
                    9..=12 => {
                        for (i, &v) in nums.iter().enumerate() {
                            let row = if i < 9 { i / 3 } else { 4 };
                            let col = i % 3;
                            m[row * 4 + col] = v;
                        }
                        Some(m)
                    }
                    16..=20 => {
                        for (i, &v) in nums.iter().enumerate() {
                            m[i] = v;
                        }
                        Some(m)
                    }
                    _ => None,
                }
            } else if (3..=5).contains(&entries.len()) {
                for (row, entry) in entries.iter().enumerate() {
                    match entry {
                        WireColorEntry::Null => continue,
                        WireColorEntry::Str(s) => {
                            let rgba = parse_hex_color(s)?;
                            for col in 0..4 {
                                m[row * 4 + col] = rgba.get(col).copied().unwrap_or(0.0);
                            }
                        }
                        WireColorEntry::Num(_) => return None,
                    }
                }
                Some(m)
            } else {
                None
            }
        }
    }
}

/// Compose a chain of color matrices sequentially (`first`, then `second`, ...).
pub fn compose_color_matrices(matrices: &[ColorMatrix]) -> ColorMatrix {
    let mut acc = COLOR_IDENTITY;
    for next in matrices {
        let prev = acc;
        let mut out = [0.0f32; 20];
        for r in 0..4 {
            for c in 0..4 {
                out[r * 4 + c] = prev[r * 4] * next[c]
                    + prev[r * 4 + 1] * next[4 + c]
                    + prev[r * 4 + 2] * next[8 + c]
                    + prev[r * 4 + 3] * next[12 + c];
            }
        }
        for c in 0..4 {
            out[16 + c] = prev[16] * next[c]
                + prev[17] * next[4 + c]
                + prev[18] * next[8 + c]
                + prev[19] * next[12 + c]
                + next[16 + c];
        }
        acc = out;
    }
    acc
}

/// Apply a BYOND color matrix to a single straight-alpha RGBA8 pixel.
pub fn apply_color_matrix_rgba(px: &mut [u8; 4], m: &ColorMatrix) {
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;
    let a = f32::from(px[3]) / 255.0;
    let nr = (r * m[0] + g * m[4] + b * m[8] + a * m[12] + m[16]).clamp(0.0, 1.0);
    let ng = (r * m[1] + g * m[5] + b * m[9] + a * m[13] + m[17]).clamp(0.0, 1.0);
    let nb = (r * m[2] + g * m[6] + b * m[10] + a * m[14] + m[18]).clamp(0.0, 1.0);
    let na = (r * m[3] + g * m[7] + b * m[11] + a * m[15] + m[19]).clamp(0.0, 1.0);
    px[0] = (nr * 255.0).round() as u8;
    px[1] = (ng * 255.0).round() as u8;
    px[2] = (nb * 255.0).round() as u8;
    px[3] = (na * 255.0).round() as u8;
}
