//! Source-pixel coordinates measured with the 516.1689 icon.Turn API.
//! Each entry describes geometry only and can be shared by all states and worlds.
use std::io::Read;
use std::sync::OnceLock;

const ANGLES: usize = 719;
const ENTRIES: usize = 6 * ANGLES;
const DATA: &[u8] = include_bytes!("../../assets/icon-turn-5161689.bin");
type Map = Box<[u16]>;
static MAPS: [OnceLock<Map>; ENTRIES] = [const { OnceLock::new() }; ENTRIES];

pub(super) fn coordinates(side: u32, angle: f32) -> Option<&'static [u16]> {
    if !(2..=64).contains(&side)
        || !side.is_power_of_two()
        || angle.fract() != 0.0
        || !(-359.0..=359.0).contains(&angle)
    {
        return None;
    }
    // -45 and 315 have different tie-breaking on stock. Index the signed angle.
    let index = (side.ilog2() as usize - 1) * ANGLES + (angle as i32 + 359) as usize;
    Some(MAPS[index].get_or_init(|| decode(index, side as usize)))
}

fn decode(index: usize, side: usize) -> Map {
    let offsets = &DATA[4..4 + 4 * (ENTRIES + 1)];
    let payload = &DATA[4 + offsets.len()..];
    let offset = |i: usize| u32::from_le_bytes(offsets[i * 4..][..4].try_into().unwrap()) as usize;
    let compressed = &payload[offset(index)..offset(index + 1)];
    let mut deltas = vec![0; side * side * 2];
    flate2::read::ZlibDecoder::new(compressed)
        .read_exact(&mut deltas)
        .expect("compiled icon.Turn coordinate map");
    let mut source = 0u16;
    deltas
        .chunks_exact(2)
        .map(|v| {
            source = source.wrapping_add(u16::from_le_bytes([v[0], v[1]]));
            source
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_compiled_coordinate_selects_a_pixel_or_transparency() {
        assert_eq!(DATA.get(..4), Some(&b"DMT1"[..]));
        for index in 0..ENTRIES {
            let side = 2 << (index / ANGLES);
            let pixels = decode(index, side);
            assert!(pixels
                .iter()
                .all(|&p| p == u16::MAX || usize::from(p) < side * side));
        }
    }
}
