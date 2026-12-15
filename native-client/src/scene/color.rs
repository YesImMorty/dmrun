use crate::protocol::{WireColor, WireColorEntry};

/// Row-major BYOND 4×5 color matrix (4 input rows × 4 output channels + 1 constant row).
pub type ColorMatrix = [f32; 20];

pub use dmrun_client_core::scene_math::COLOR_IDENTITY;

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
    apply_color_chain_rgba(px, std::slice::from_ref(m));
}

/// Clamp every straight-alpha stage, retaining invisible RGB until final quantization.
pub fn apply_color_chain_rgba(px: &mut [u8; 4], matrices: &[ColorMatrix]) {
    let rgba = px.map(|v| f32::from(v) / 255.);
    *px = dmrun_client_core::scene_math::apply_color_matrix_chain(rgba, matrices, true)
        .map(|v| (v * 255.).round() as u8);
}

#[test]
fn cutoff_stages_cannot_be_folded() {
    let mut low = COLOR_IDENTITY;
    let mut high = COLOR_IDENTITY;
    low[16] = -0.2;
    high[16] = 0.2;
    let mut px = [0; 4];
    apply_color_chain_rgba(&mut px, &[low, high]);
    assert_eq!(px, [51, 0, 0, 0]);
}
